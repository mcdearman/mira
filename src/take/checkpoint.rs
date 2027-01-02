//! Restart checkpoints: the whole of a run's state at a tick, to resume from or branch a new take.
//! Kept apart from the playback cache. See `docs/TAKE_CHECKPOINTS.md`.
//!
//! A checkpoint holds what the simulation goes on from: the clock and its rate, the run's random
//! numbers, the physics settings, every rigid body whole (its pose, its velocities and the
//! solver's own state of it, its collider, its last two simulated poses), what breaks and the
//! pieces of what broke, the joints, the solver's warm starts, the inputs still to be read, and
//! which entity ids are in use and in what order each kind of thing is walked. Restored into an
//! app whose static scene was built the same way, and stepped, it goes on bit for bit as the run
//! it was taken from.
//!
//! The file, byte by byte, little-endian throughout:
//!
//! ```text
//! "MIRACHKP"                 8 bytes
//! format version             u32
//! solver version             string (u32 length, UTF-8)
//! tick u64, hz u32
//! random numbers             u8 (0 none, 1 some), seed u64, state u64
//! physics settings           u8, gravity 3 f32, iterations u32
//! entity ids                 slot count u32, each generation u32 and alive u8; free count
//!                            u32, each slot u32
//! bodies                     count u32, each: entity u64, then its parts (see `put_body`)
//! breakables                 count u32, each: entity u64, breakable and breaking, each u8 then
//!                            its numbers
//! joints                     count u32, each: entity u64, joint, motor u8 then its numbers
//! statics                    count u32, each: entity u64, transform, global transform, collider
//!                            and name, each u8 then its numbers
//! warm starts                contacts, welds, joints, last world (see `put_warm`)
//! walk orders                count u32, each: component name string, count u32, entities u64
//! inputs                     count u32, each: tick u64, kind string, data (u32 length, bytes)
//! ```
//!
//! A file of several checkpoints ([`write_all`]) is `"MIRACHKS"`, the format version, a count
//! u32, and each checkpoint as above with its length (u64) before it.

use std::{
    collections::HashSet,
    io::{Read, Write},
    path::{Path, PathBuf},
};

use glam::{Quat, Vec3};

use super::inputs::{Input, InputLog};
use crate::{
    app::App,
    ecs::{Allocation, Component, Entity, World},
    physics::{
        breakable::{Breakable, Breaking, Piece, Stuff},
        convex::{ConvexHull, HullParts},
        BodyKind, BodySolverState, Collider, Iso, Joint, JointKind, JointMotor, PhysicsSettings, PhysicsWorld, RigidBody, Shape,
        WarmStarts,
    },
    reflect::NotSaved,
    sim::{SimClock, SimRng},
    time::FixedTime,
    transform::{GlobalTransform, Interpolate, Name, Transform},
};

/// The version of the checkpoint file layout. A reader refuses any other.
pub const CHECKPOINT_VERSION: u32 = 1;

const MAGIC: &[u8; 8] = b"MIRACHKP";
const MAGIC_SET: &[u8; 8] = b"MIRACHKS";

/// A run's whole state at a tick, to go on from. See the module.
#[derive(Clone, Debug, PartialEq)]
pub struct Checkpoint {
    tick: u64,
    hz: u32,
    solver: String,
    random: Option<SimRng>,
    settings: Option<PhysicsSettings>,
    allocation: Allocation,
    bodies: Vec<BodyState>,
    breakables: Vec<BreakableState>,
    joints: Vec<JointState>,
    statics: Vec<StaticState>,
    warm: WarmStarts,
    orders: Vec<(String, Vec<Entity>)>,
    inputs: InputLog,
}

/// One rigid body, whole.
#[derive(Clone, Debug)]
pub struct BodyState {
    pub entity: Entity,
    pub transform: Option<Transform>,
    /// With the solver's own state of it (asleep, still for how long, pushes waiting).
    pub body: RigidBody,
    pub collider: Option<Collider>,
    pub interpolate: Option<Interpolate>,
    pub name: Option<Name>,
    pub piece: Option<Piece>,
    pub not_saved: bool,
}

impl PartialEq for BodyState {
    fn eq(&self, other: &Self) -> bool {
        // Compared as the file keeps them, bit for bit.
        let (mut a, mut b) = (Vec::new(), Vec::new());
        put_body(&mut a, self);
        put_body(&mut b, other);
        a == b
    }
}

/// A collider with no body: where it is and what it is. One of triangles or of worked-out ground
/// is not kept (`collider` none): the scene it is restored into has to have it.
#[derive(Clone, Debug)]
pub struct StaticState {
    pub entity: Entity,
    pub transform: Option<Transform>,
    pub global: Option<GlobalTransform>,
    pub collider: Option<Collider>,
    pub name: Option<Name>,
}

impl PartialEq for StaticState {
    fn eq(&self, other: &Self) -> bool {
        let (mut a, mut b) = (Vec::new(), Vec::new());
        put_static(&mut a, self);
        put_static(&mut b, other);
        a == b
    }
}

/// What breaks, and how far it has got: a body's or a static thing's.
#[derive(Clone, Debug, PartialEq)]
pub struct BreakableState {
    pub entity: Entity,
    pub breakable: Option<Breakable>,
    /// Its `Breaking`: how old it is, and for a piece which of its faces were cut.
    pub breaking: Option<(f32, Vec<bool>)>,
}

/// One joint.
#[derive(Clone, Debug)]
pub struct JointState {
    pub entity: Entity,
    pub joint: Joint,
    pub motor: Option<JointMotor>,
}

impl PartialEq for JointState {
    fn eq(&self, other: &Self) -> bool {
        let (mut a, mut b) = (Vec::new(), Vec::new());
        put_joint(&mut a, self);
        put_joint(&mut b, other);
        a == b
    }
}

/// Why a checkpoint could not be made, read, written or restored.
#[derive(Debug)]
pub enum CheckpointError {
    Io(std::io::Error),
    /// Not a checkpoint file.
    NotACheckpoint,
    /// A checkpoint of another format version than [`CHECKPOINT_VERSION`].
    Version(u32),
    /// Made by another solver ([`super::SOLVER_VERSION`]): it would not go on the same.
    Solver(String),
    /// The numbers don't add up.
    Corrupt(&'static str),
    /// A body has something a checkpoint can't keep (a collider of triangles or of worked-out
    /// ground).
    Unsupported(String),
    /// The world it is restored into can't take it.
    Restore(String),
    /// No checkpoint at or before the tick asked for.
    NoneBefore(u64),
}

impl std::fmt::Display for CheckpointError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(e) => write!(f, "checkpoint file: {e}"),
            Self::NotACheckpoint => write!(f, "not a checkpoint file"),
            Self::Version(v) => write!(f, "checkpoint format version {v}, this build reads {CHECKPOINT_VERSION}"),
            Self::Solver(s) => write!(f, "checkpoint made by solver {s}, this build is {}", super::SOLVER_VERSION),
            Self::Corrupt(what) => write!(f, "checkpoint corrupt: {what}"),
            Self::Unsupported(what) => write!(f, "can't keep in a checkpoint: {what}"),
            Self::Restore(what) => write!(f, "can't restore the checkpoint: {what}"),
            Self::NoneBefore(tick) => write!(f, "no checkpoint at or before tick {tick}"),
        }
    }
}

impl std::error::Error for CheckpointError {}

impl From<std::io::Error> for CheckpointError {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}

/// What a restore did to the world beyond putting the checkpoint's state in.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Restored {
    /// The tick the world is now at.
    pub tick: u64,
    /// Entities the world had that the run had not at that tick (a wall that had broken): gone.
    pub despawned: usize,
    /// Entity ids the run had in use that the checkpoint keeps nothing of (what is only looked
    /// at, as a piece's mesh): in use here too, with nothing on them, so that the ids handed out
    /// next are the run's.
    pub kept_empty: usize,
    /// Static colliders the run had that this world has not: its scene was not built the same
    /// way, and the run will not go on the same.
    pub missing_statics: Vec<Entity>,
}

/// What resuming did: which checkpoint it started from, and how many ticks it ran after it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Resumed {
    pub from_tick: u64,
    pub ran: u64,
    pub restored: Restored,
}

/// The components whose order matters to how a step goes: queries walk them in it, and what is
/// walked first is solved first, broken first, gone first.
const ORDERED: [&str; 10] =
    ["RigidBody", "Collider", "Transform", "GlobalTransform", "Interpolate", "Joint", "JointMotor", "Breakable", "Breaking", "Piece"];

fn order_of<C: Component>(world: &World) -> Vec<Entity> {
    world.storage::<C>().map_or(Vec::new(), |set| set.entities().to_vec())
}

fn orders(world: &World) -> Vec<(String, Vec<Entity>)> {
    let lists = [
        order_of::<RigidBody>(world),
        order_of::<Collider>(world),
        order_of::<Transform>(world),
        order_of::<GlobalTransform>(world),
        order_of::<Interpolate>(world),
        order_of::<Joint>(world),
        order_of::<JointMotor>(world),
        order_of::<Breakable>(world),
        order_of::<Breaking>(world),
        order_of::<Piece>(world),
    ];
    ORDERED.iter().zip(lists).map(|(name, list)| ((*name).to_owned(), list)).collect()
}

fn reorder(world: &mut World, name: &str, order: &[Entity]) {
    match name {
        "RigidBody" => world.reorder::<RigidBody>(order),
        "Collider" => world.reorder::<Collider>(order),
        "Transform" => world.reorder::<Transform>(order),
        "GlobalTransform" => world.reorder::<GlobalTransform>(order),
        "Interpolate" => world.reorder::<Interpolate>(order),
        "Joint" => world.reorder::<Joint>(order),
        "JointMotor" => world.reorder::<JointMotor>(order),
        "Breakable" => world.reorder::<Breakable>(order),
        "Breaking" => world.reorder::<Breaking>(order),
        "Piece" => world.reorder::<Piece>(order),
        _ => {}
    }
}

fn copy_piece(p: &Piece) -> Piece {
    Piece::with_still(p.age, p.linger, p.litres, p.reach, p.still())
}

impl Checkpoint {
    /// The state of `world` as it is now. Take it between ticks (after `App::step_tick` or
    /// `App::run_to_tick`), never from inside a system.
    pub fn capture(world: &World) -> Result<Self, CheckpointError> {
        let clock = world.get_resource::<SimClock>().copied().unwrap_or_default();
        let mut bodies = Vec::new();
        for entity in order_of::<RigidBody>(world) {
            let body = world.get::<RigidBody>(entity).expect("in its own set").clone();
            let collider = world.get::<Collider>(entity).cloned();
            if collider.as_ref().is_some_and(|c| c.shapes.iter().any(|(_, shape)| matches!(shape, Shape::TriMesh(_) | Shape::Field(_)))) {
                let name = world.get::<Name>(entity).map_or(format!("{entity:?}"), |n| n.0.clone());
                return Err(CheckpointError::Unsupported(format!("body {name} has a collider of triangles or worked-out ground")));
            }
            bodies.push(BodyState {
                entity,
                transform: world.get::<Transform>(entity).copied(),
                body,
                collider,
                interpolate: world.get::<Interpolate>(entity).copied(),
                name: world.get::<Name>(entity).cloned(),
                piece: world.get::<Piece>(entity).map(copy_piece),
                not_saved: world.has::<NotSaved>(entity),
            });
        }
        let statics = order_of::<Collider>(world)
            .into_iter()
            .filter(|e| !world.has::<RigidBody>(*e))
            .map(|entity| {
                let collider = world.get::<Collider>(entity).filter(|c| c.shapes.iter().all(|(_, shape)| !matches!(shape, Shape::TriMesh(_) | Shape::Field(_)))).cloned();
                StaticState { entity, transform: world.get::<Transform>(entity).copied(), global: world.get::<GlobalTransform>(entity).copied(), collider, name: world.get::<Name>(entity).cloned() }
            })
            .collect();
        let mut breaking_ones = order_of::<Breakable>(world);
        breaking_ones.extend(order_of::<Breaking>(world).into_iter().filter(|e| !world.has::<Breakable>(*e)));
        let breakables = breaking_ones
            .into_iter()
            .map(|entity| BreakableState {
                entity,
                breakable: world.get::<Breakable>(entity).cloned(),
                breaking: world.get::<Breaking>(entity).map(|b| (b.age, b.cut.clone())),
            })
            .collect();
        let joints = order_of::<Joint>(world)
            .into_iter()
            .map(|entity| JointState { entity, joint: *world.get::<Joint>(entity).expect("in its own set"), motor: world.get::<JointMotor>(entity).copied() })
            .collect();
        Ok(Self {
            tick: clock.tick(),
            hz: clock.hz(),
            solver: super::SOLVER_VERSION.to_owned(),
            random: world.get_resource::<SimRng>().cloned(),
            settings: world.get_resource::<PhysicsSettings>().copied(),
            allocation: world.entity_allocation(),
            bodies,
            breakables,
            joints,
            statics,
            warm: world.get_resource::<PhysicsWorld>().map(PhysicsWorld::warm_starts).unwrap_or_default(),
            orders: orders(world),
            inputs: world.get_resource::<InputLog>().map(|log| log.from_tick(clock.tick())).unwrap_or_default(),
        })
    }

    /// The tick it was taken at: the next tick stepped from it is this one.
    pub fn tick(&self) -> u64 {
        self.tick
    }

    /// Ticks a second of the run.
    pub fn hz(&self) -> u32 {
        self.hz
    }

    pub fn bodies(&self) -> &[BodyState] {
        &self.bodies
    }

    pub fn breakables(&self) -> &[BreakableState] {
        &self.breakables
    }

    pub fn joints(&self) -> &[JointState] {
        &self.joints
    }

    pub fn statics(&self) -> &[StaticState] {
        &self.statics
    }

    /// How many contacts the solver will warm start from.
    pub fn warm_contacts(&self) -> usize {
        self.warm.contacts.len()
    }

    /// How many joints the solver will warm start, and how many welds keep a rest it found.
    pub fn warm_joints(&self) -> (usize, usize) {
        (self.warm.joints.len(), self.warm.welds.len())
    }

    /// The inputs still to be read, from its tick on.
    pub fn inputs(&self) -> &InputLog {
        &self.inputs
    }

    /// Changes the inputs from its tick on, to branch a new take: restored, the run reads these.
    pub fn set_inputs(&mut self, inputs: InputLog) {
        self.inputs = inputs.from_tick(self.tick);
    }

    /// Puts the checkpoint's state into `app`, whose static scene was built as the run's was:
    /// its clock, random numbers, settings, bodies, breakables, joints, warm starts, inputs,
    /// entity ids and walk orders. Entities the run had not at the checkpoint's tick are
    /// despawned; bodies the run had are put back under the same ids, made where this world
    /// has none. Starts the app first if it hasn't been. Stepped from here, it goes on as the run.
    pub fn restore(&self, app: &mut App) -> Result<Restored, CheckpointError> {
        app.startup();
        let mut restored = Restored { tick: self.tick, ..Restored::default() };
        let world = &mut app.world;

        // ---- Entities: the run's ids, and only those.
        let extra: Vec<Entity> = world.entities_snapshot().into_iter().filter(|e| !self.allocation.contains(*e)).collect();
        for entity in extra {
            if world.despawn(entity) {
                restored.despawned += 1;
            }
        }
        let mut filled: HashSet<Entity> = world.entities_snapshot().into_iter().collect();
        world.set_entity_allocation(self.allocation.clone()).map_err(|e| CheckpointError::Restore(e.to_string()))?;

        // ---- Bodies.
        let bodies: HashSet<Entity> = self.bodies.iter().map(|b| b.entity).collect();
        for entity in order_of::<RigidBody>(world) {
            if !bodies.contains(&entity) {
                world.remove::<RigidBody>(entity);
            }
        }
        for b in &self.bodies {
            put_or_remove(world, b.entity, b.transform);
            put_or_remove(world, b.entity, b.collider.clone());
            world.insert(b.entity, b.body.clone());
            put_or_remove(world, b.entity, b.interpolate);
            put_or_remove(world, b.entity, b.name.clone());
            put_or_remove(world, b.entity, b.not_saved.then_some(NotSaved));
            put_or_remove(world, b.entity, b.piece.as_ref().map(copy_piece));
            filled.insert(b.entity);
        }

        // ---- Colliders with no body: put back as they were, those of triangles or ground left to
        // the scene; one the run no longer had, taken off.
        let statics: HashSet<Entity> = self.statics.iter().map(|s| s.entity).collect();
        for entity in order_of::<Collider>(world) {
            if !bodies.contains(&entity) && !statics.contains(&entity) {
                world.remove::<Collider>(entity);
            }
        }
        for s in &self.statics {
            if let Some(collider) = &s.collider {
                if let Some(transform) = s.transform {
                    world.insert(s.entity, transform);
                }
                if let Some(global) = s.global {
                    world.insert(s.entity, global);
                }
                if let Some(name) = &s.name {
                    world.insert(s.entity, name.clone());
                }
                world.insert(s.entity, collider.clone());
                filled.insert(s.entity);
            } else if world.has::<Collider>(s.entity) {
                filled.insert(s.entity);
            }
        }

        // ---- What breaks. Its breaking state before it, so that one new here is given nothing.
        let breakables: HashSet<Entity> = self.breakables.iter().map(|b| b.entity).collect();
        for entity in order_of::<Breakable>(world).into_iter().chain(order_of::<Breaking>(world)) {
            if !breakables.contains(&entity) {
                world.remove::<Breakable>(entity);
                world.remove::<Breaking>(entity);
            }
        }
        for b in &self.breakables {
            match (&b.breaking, world.get_mut::<Breaking>(b.entity)) {
                // How it looks is kept where it is; only what the step reads is put back.
                (Some((age, cut)), Some(had)) => (had.age, had.cut, had.hit) = (*age, cut.clone(), None),
                (breaking, _) => {
                    let breaking = breaking.as_ref().map(|(age, cut)| Breaking { age: *age, cut: cut.clone(), ..Breaking::default() });
                    put_or_remove(world, b.entity, breaking);
                }
            }
            put_or_remove(world, b.entity, b.breakable.clone());
            filled.insert(b.entity);
        }

        // ---- Joints.
        let joints: HashSet<Entity> = self.joints.iter().map(|j| j.entity).collect();
        for entity in order_of::<Joint>(world) {
            if !joints.contains(&entity) {
                world.remove::<Joint>(entity);
                world.remove::<JointMotor>(entity);
            }
        }
        for j in &self.joints {
            world.insert(j.entity, j.joint);
            put_or_remove(world, j.entity, j.motor);
            filled.insert(j.entity);
        }

        // ---- The order each kind is walked in.
        for (name, order) in &self.orders {
            reorder(world, name, order);
        }
        if let Some((_, colliders)) = self.orders.iter().find(|(name, _)| name == "Collider") {
            restored.missing_statics = colliders.iter().copied().filter(|e| !bodies.contains(e) && !world.has::<Collider>(*e)).collect();
        }
        restored.kept_empty = self.allocation.alive().filter(|e| !filled.contains(e)).count();

        // ---- The clock, random numbers, settings, the solver's warm starts, inputs.
        app.set_tick_rate(self.hz);
        let world = &mut app.world;
        world.insert_resource(SimClock::at(self.tick, self.hz));
        match &self.random {
            Some(random) => world.insert_resource(random.clone()),
            None => {
                world.remove_resource::<SimRng>();
            }
        }
        if let Some(settings) = self.settings {
            world.insert_resource(settings);
        }
        let mut physics = PhysicsWorld::default();
        physics.set_warm_starts(&self.warm);
        world.insert_resource(physics);
        world.insert_resource(self.inputs.clone());
        if let Some(fixed) = world.get_resource_mut::<FixedTime>() {
            fixed.clear();
        }
        Ok(restored)
    }

    /// Writes it to `path`.
    pub fn write(&self, path: impl AsRef<Path>) -> Result<(), CheckpointError> {
        std::fs::write(path, self.to_bytes())?;
        Ok(())
    }

    /// Reads one from `path`. Refuses another format version or solver.
    pub fn read(path: impl AsRef<Path>) -> Result<Self, CheckpointError> {
        let mut bytes = Vec::new();
        std::fs::File::open(path)?.read_to_end(&mut bytes)?;
        Self::from_bytes(&bytes)
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(MAGIC);
        u32_(&mut out, CHECKPOINT_VERSION);
        string(&mut out, &self.solver);
        u64_(&mut out, self.tick);
        u32_(&mut out, self.hz);
        option(&mut out, self.random.as_ref(), |out, r| {
            u64_(out, r.seed());
            u64_(out, r.state());
        });
        option(&mut out, self.settings.as_ref(), |out, s| {
            vec3(out, s.gravity);
            u32_(out, s.iterations as u32);
        });
        let a = &self.allocation;
        u32_(&mut out, a.generations.len() as u32);
        for (generation, alive) in a.generations.iter().zip(&a.alive) {
            u32_(&mut out, *generation);
            out.push(u8::from(*alive));
        }
        u32_(&mut out, a.free.len() as u32);
        for slot in &a.free {
            u32_(&mut out, *slot);
        }
        u32_(&mut out, self.bodies.len() as u32);
        for b in &self.bodies {
            put_body(&mut out, b);
        }
        u32_(&mut out, self.breakables.len() as u32);
        for b in &self.breakables {
            put_breakable(&mut out, b);
        }
        u32_(&mut out, self.joints.len() as u32);
        for j in &self.joints {
            put_joint(&mut out, j);
        }
        u32_(&mut out, self.statics.len() as u32);
        for s in &self.statics {
            put_static(&mut out, s);
        }
        put_warm(&mut out, &self.warm);
        u32_(&mut out, self.orders.len() as u32);
        for (name, order) in &self.orders {
            string(&mut out, name);
            u32_(&mut out, order.len() as u32);
            for e in order {
                u64_(&mut out, e.to_bits());
            }
        }
        u32_(&mut out, self.inputs.len() as u32);
        for input in self.inputs.entries() {
            u64_(&mut out, input.tick);
            string(&mut out, &input.kind);
            u32_(&mut out, input.data.len() as u32);
            out.extend_from_slice(&input.data);
        }
        out
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self, CheckpointError> {
        let mut r = Reader { bytes, at: 0 };
        if r.take(8).ok() != Some(&MAGIC[..]) {
            return Err(CheckpointError::NotACheckpoint);
        }
        let version = r.u32()?;
        if version != CHECKPOINT_VERSION {
            return Err(CheckpointError::Version(version));
        }
        let solver = r.string()?;
        if solver != super::SOLVER_VERSION {
            return Err(CheckpointError::Solver(solver));
        }
        let tick = r.u64()?;
        let hz = r.u32()?;
        let random = r.option(|r| Ok(SimRng::resumed(r.u64()?, r.u64()?)))?;
        let settings = r.option(|r| Ok(PhysicsSettings { gravity: r.vec3()?, iterations: r.u32()? as usize }))?;
        let mut allocation = Allocation::default();
        for _ in 0..r.count()? {
            allocation.generations.push(r.u32()?);
            allocation.alive.push(r.flag()?);
        }
        for _ in 0..r.count()? {
            allocation.free.push(r.u32()?);
        }
        if !allocation.is_sound() {
            return Err(CheckpointError::Corrupt("entity ids"));
        }
        let bodies = (0..r.count()?).map(|_| get_body(&mut r)).collect::<Result<_, _>>()?;
        let breakables = (0..r.count()?).map(|_| get_breakable(&mut r)).collect::<Result<_, _>>()?;
        let joints = (0..r.count()?).map(|_| get_joint(&mut r)).collect::<Result<_, _>>()?;
        let statics = (0..r.count()?).map(|_| get_static(&mut r)).collect::<Result<_, _>>()?;
        let warm = get_warm(&mut r)?;
        let mut orders = Vec::new();
        for _ in 0..r.count()? {
            let name = r.string()?;
            let order = (0..r.count()?).map(|_| r.entity()).collect::<Result<_, _>>()?;
            orders.push((name, order));
        }
        let mut inputs = Vec::new();
        for _ in 0..r.count()? {
            let tick = r.u64()?;
            let kind = r.string()?;
            let n = r.count()? as usize;
            inputs.push(Input { tick, kind, data: r.take(n)?.to_vec() });
        }
        if r.at != bytes.len() {
            return Err(CheckpointError::Corrupt("bytes after the end"));
        }
        Ok(Self { tick, hz, solver, random, settings, allocation, bodies, breakables, joints, statics, warm, orders, inputs: InputLog::from_entries(inputs) })
    }
}

fn put_or_remove<C: Component>(world: &mut World, entity: Entity, value: Option<C>) {
    match value {
        Some(value) => {
            world.insert(entity, value);
        }
        None => {
            if world.has::<C>(entity) {
                world.remove::<C>(entity);
            }
        }
    }
}

/// Steps `app` to `to_tick`, keeping a checkpoint at every tick that is a whole number of `every`
/// (the one it is at included, and `to_tick` if it is one). Whatever else steps with the ticks
/// (a [`super::Baker`]) goes on as it would.
pub fn keep_checkpoints(app: &mut App, to_tick: u64, every: u64) -> Result<Vec<Checkpoint>, CheckpointError> {
    let every = every.max(1);
    app.startup();
    app.world.init_resource::<SimClock>();
    let mut kept = Vec::new();
    loop {
        let tick = app.world.resource::<SimClock>().tick();
        if tick.is_multiple_of(every) {
            kept.push(Checkpoint::capture(&app.world)?);
        }
        if tick >= to_tick {
            return Ok(kept);
        }
        app.step_tick();
    }
}

/// Puts `app` at `tick`: restores the latest of `checkpoints` at or before it and steps the rest,
/// the restored inputs read as the run read them.
pub fn resume_at(app: &mut App, tick: u64, checkpoints: &[Checkpoint]) -> Result<Resumed, CheckpointError> {
    let from = checkpoints.iter().filter(|c| c.tick <= tick).max_by_key(|c| c.tick).ok_or(CheckpointError::NoneBefore(tick))?;
    let restored = from.restore(app)?;
    let ran = app.run_to_tick(tick);
    Ok(Resumed { from_tick: from.tick, ran, restored })
}

/// Where a take's checkpoints are kept: beside it, never inside it. `shot.take` keeps them in
/// `shot.checkpoints`.
pub fn checkpoints_path(take: impl AsRef<Path>) -> PathBuf {
    take.as_ref().with_extension("checkpoints")
}

/// Writes several checkpoints to one file.
pub fn write_all(path: impl AsRef<Path>, checkpoints: &[Checkpoint]) -> Result<(), CheckpointError> {
    let mut file = std::io::BufWriter::new(std::fs::File::create(path)?);
    file.write_all(MAGIC_SET)?;
    file.write_all(&CHECKPOINT_VERSION.to_le_bytes())?;
    file.write_all(&(checkpoints.len() as u32).to_le_bytes())?;
    for c in checkpoints {
        let bytes = c.to_bytes();
        file.write_all(&(bytes.len() as u64).to_le_bytes())?;
        file.write_all(&bytes)?;
    }
    file.flush()?;
    Ok(())
}

/// Reads what [`write_all`] wrote.
pub fn read_all(path: impl AsRef<Path>) -> Result<Vec<Checkpoint>, CheckpointError> {
    let mut bytes = Vec::new();
    std::fs::File::open(path)?.read_to_end(&mut bytes)?;
    let mut r = Reader { bytes: &bytes, at: 0 };
    if r.take(8).ok() != Some(&MAGIC_SET[..]) {
        return Err(CheckpointError::NotACheckpoint);
    }
    let version = r.u32()?;
    if version != CHECKPOINT_VERSION {
        return Err(CheckpointError::Version(version));
    }
    let mut out = Vec::new();
    for _ in 0..r.count()? {
        let n = usize::try_from(r.u64()?).map_err(|_| CheckpointError::Corrupt("length"))?;
        out.push(Checkpoint::from_bytes(r.take(n)?)?);
    }
    if r.at != bytes.len() {
        return Err(CheckpointError::Corrupt("bytes after the end"));
    }
    Ok(out)
}

// ---- Bytes.

fn u32_(out: &mut Vec<u8>, n: u32) {
    out.extend_from_slice(&n.to_le_bytes());
}

fn u64_(out: &mut Vec<u8>, n: u64) {
    out.extend_from_slice(&n.to_le_bytes());
}

fn f32_(out: &mut Vec<u8>, n: f32) {
    out.extend_from_slice(&n.to_bits().to_le_bytes());
}

fn vec3(out: &mut Vec<u8>, v: Vec3) {
    for n in v.to_array() {
        f32_(out, n);
    }
}

fn quat(out: &mut Vec<u8>, q: Quat) {
    for n in q.to_array() {
        f32_(out, n);
    }
}

fn string(out: &mut Vec<u8>, s: &str) {
    u32_(out, s.len() as u32);
    out.extend_from_slice(s.as_bytes());
}

fn transform(out: &mut Vec<u8>, t: &Transform) {
    vec3(out, t.translation);
    quat(out, t.rotation);
    vec3(out, t.scale);
}

fn option<T>(out: &mut Vec<u8>, value: Option<T>, put: impl FnOnce(&mut Vec<u8>, T)) {
    match value {
        Some(value) => {
            out.push(1);
            put(out, value);
        }
        None => out.push(0),
    }
}

fn put_shape(out: &mut Vec<u8>, shape: &Shape) {
    match shape {
        Shape::Sphere { radius } => {
            out.push(0);
            f32_(out, *radius);
        }
        Shape::Cuboid { half } => {
            out.push(1);
            vec3(out, *half);
        }
        Shape::Capsule { half_height, radius } => {
            out.push(2);
            f32_(out, *half_height);
            f32_(out, *radius);
        }
        Shape::HalfSpace { normal } => {
            out.push(3);
            vec3(out, *normal);
        }
        Shape::Convex(hull) => {
            out.push(4);
            let p = hull.parts();
            u32_(out, p.points.len() as u32);
            for v in &p.points {
                vec3(out, *v);
            }
            u32_(out, p.faces.len() as u32);
            for (normal, offset, start, count) in &p.faces {
                vec3(out, *normal);
                f32_(out, *offset);
                u32_(out, *start);
                u32_(out, *count);
            }
            u32_(out, p.rings.len() as u32);
            for i in &p.rings {
                u32_(out, *i);
            }
            u32_(out, p.edges.len() as u32);
            for (a, b, faces, turn) in &p.edges {
                u32_(out, *a);
                u32_(out, *b);
                u32_(out, faces[0]);
                u32_(out, faces[1]);
                vec3(out, *turn);
            }
            vec3(out, p.middle);
            f32_(out, p.radius);
        }
        // Refused when the checkpoint is taken.
        Shape::TriMesh(_) | Shape::Field(_) => out.push(255),
    }
}

fn put_collider(out: &mut Vec<u8>, c: &Collider) {
    u32_(out, c.shapes.len() as u32);
    for (iso, shape) in &c.shapes {
        vec3(out, iso.position);
        quat(out, iso.rotation);
        put_shape(out, shape);
    }
    f32_(out, c.friction);
    f32_(out, c.restitution);
    out.push(u8::from(c.sensor));
    u32_(out, c.layers);
    u32_(out, c.mask);
}

fn put_body(out: &mut Vec<u8>, b: &BodyState) {
    u64_(out, b.entity.to_bits());
    option(out, b.transform.as_ref(), transform);
    let body = &b.body;
    out.push(match body.kind {
        BodyKind::Dynamic => 0,
        BodyKind::Kinematic => 1,
    });
    vec3(out, body.linear_velocity);
    vec3(out, body.angular_velocity);
    for n in [body.mass, body.density, body.linear_damping, body.angular_damping, body.gravity_scale] {
        f32_(out, n);
    }
    out.push(u8::from(body.lock_rotation));
    out.push(u8::from(body.follows_transform));
    let s = body.solver_state();
    option(out, s.last_position, vec3);
    for v in [s.force, s.torque, s.impulse, s.angular_impulse] {
        vec3(out, v);
    }
    f32_(out, s.idle);
    out.push(u8::from(s.sleeping));
    option(out, s.slept_at, |out, (at, facing)| {
        vec3(out, at);
        quat(out, facing);
    });
    option(out, b.collider.as_ref(), put_collider);
    match b.interpolate.map(|i| i.steps()) {
        None => out.push(0),
        Some(None) => out.push(1),
        Some(Some((previous, current))) => {
            out.push(2);
            transform(out, &previous);
            transform(out, &current);
        }
    }
    option(out, b.name.as_ref(), |out, name| string(out, &name.0));
    out.push(u8::from(b.not_saved));
    option(out, b.piece.as_ref(), |out, p| {
        for n in [p.age, p.linger, p.litres, p.reach] {
            f32_(out, n);
        }
        let (at, facing, still) = p.still();
        vec3(out, at);
        quat(out, facing);
        f32_(out, still);
    });
}

fn put_static(out: &mut Vec<u8>, s: &StaticState) {
    u64_(out, s.entity.to_bits());
    option(out, s.transform.as_ref(), transform);
    option(out, s.global.as_ref(), |out, g| {
        for n in g.0.to_cols_array() {
            f32_(out, n);
        }
    });
    option(out, s.collider.as_ref(), put_collider);
    option(out, s.name.as_ref(), |out, name| string(out, &name.0));
}

fn stuff_byte(stuff: Stuff) -> u8 {
    match stuff {
        Stuff::Glass => 0,
        Stuff::Wood => 1,
        Stuff::Stone => 2,
        Stuff::Brick => 3,
    }
}

fn put_breakable(out: &mut Vec<u8>, b: &BreakableState) {
    u64_(out, b.entity.to_bits());
    option(out, b.breakable.as_ref(), |out, b| {
        out.push(stuff_byte(b.stuff));
        f32_(out, b.strength);
        u32_(out, b.pieces);
        u32_(out, b.again);
        f32_(out, b.linger);
        vec3(out, b.size);
        f32_(out, b.hollow);
        out.push(u8::from(b.moves));
        out.push(u8::from(b.plain));
    });
    option(out, b.breaking.as_ref(), |out, (age, cut)| {
        f32_(out, *age);
        u32_(out, cut.len() as u32);
        out.extend(cut.iter().map(|c| u8::from(*c)));
    });
}

fn put_joint(out: &mut Vec<u8>, j: &JointState) {
    u64_(out, j.entity.to_bits());
    let joint = &j.joint;
    u64_(out, joint.a.to_bits());
    option(out, joint.b, |out, b| u64_(out, b.to_bits()));
    vec3(out, joint.anchor_a);
    vec3(out, joint.anchor_b);
    match joint.kind {
        JointKind::Ball => out.push(0),
        JointKind::Hinge { axis_a, axis_b, limits } => {
            out.push(1);
            vec3(out, axis_a);
            vec3(out, axis_b);
            option(out, limits, |out, (lo, hi)| {
                f32_(out, lo);
                f32_(out, hi);
            });
        }
        JointKind::Distance { min, max } => {
            out.push(2);
            f32_(out, min);
            f32_(out, max);
        }
        JointKind::Fixed => out.push(3),
        JointKind::Socket { axis_a, axis_b, swing, twist } => {
            out.push(4);
            vec3(out, axis_a);
            vec3(out, axis_b);
            f32_(out, swing);
            f32_(out, twist.0);
            f32_(out, twist.1);
        }
    }
    option(out, j.motor.as_ref(), |out, m| {
        quat(out, m.target);
        f32_(out, m.strength);
        f32_(out, m.quickness);
    });
}

fn put_warm(out: &mut Vec<u8>, w: &WarmStarts) {
    u32_(out, w.contacts.len() as u32);
    for ((a, b, parts), points) in &w.contacts {
        u64_(out, a.to_bits());
        u64_(out, b.to_bits());
        u32_(out, *parts);
        u32_(out, points.len() as u32);
        for p in points {
            for n in p {
                f32_(out, *n);
            }
        }
    }
    u32_(out, w.welds.len() as u32);
    for (joint, rest) in &w.welds {
        u64_(out, joint.to_bits());
        quat(out, *rest);
    }
    u32_(out, w.joints.len() as u32);
    for (joint, numbers) in &w.joints {
        u64_(out, joint.to_bits());
        for n in numbers {
            f32_(out, *n);
        }
    }
    option(out, w.last_world, |out, (statics, gravity)| {
        u64_(out, statics as u64);
        vec3(out, gravity);
    });
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

/// The most of anything a reader takes from a count before it believes it.
const MOST: u32 = 1 << 24;

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], CheckpointError> {
        let end = self.at.checked_add(n).filter(|&end| end <= self.bytes.len()).ok_or(CheckpointError::Corrupt("cut short"))?;
        let out = &self.bytes[self.at..end];
        self.at = end;
        Ok(out)
    }

    fn u8(&mut self) -> Result<u8, CheckpointError> {
        Ok(self.take(1)?[0])
    }

    fn flag(&mut self) -> Result<bool, CheckpointError> {
        match self.u8()? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(CheckpointError::Corrupt("a flag that is neither 0 nor 1")),
        }
    }

    fn u32(&mut self) -> Result<u32, CheckpointError> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().expect("four bytes")))
    }

    fn count(&mut self) -> Result<u32, CheckpointError> {
        let n = self.u32()?;
        if n > MOST {
            return Err(CheckpointError::Corrupt("a count past reason"));
        }
        Ok(n)
    }

    fn u64(&mut self) -> Result<u64, CheckpointError> {
        Ok(u64::from_le_bytes(self.take(8)?.try_into().expect("eight bytes")))
    }

    fn f32(&mut self) -> Result<f32, CheckpointError> {
        Ok(f32::from_bits(self.u32()?))
    }

    fn vec3(&mut self) -> Result<Vec3, CheckpointError> {
        Ok(Vec3::new(self.f32()?, self.f32()?, self.f32()?))
    }

    fn quat(&mut self) -> Result<Quat, CheckpointError> {
        Ok(Quat::from_xyzw(self.f32()?, self.f32()?, self.f32()?, self.f32()?))
    }

    fn entity(&mut self) -> Result<Entity, CheckpointError> {
        Ok(Entity::from_bits(self.u64()?))
    }

    fn string(&mut self) -> Result<String, CheckpointError> {
        let n = self.count()? as usize;
        String::from_utf8(self.take(n)?.to_vec()).map_err(|_| CheckpointError::Corrupt("a string that is not UTF-8"))
    }

    fn transform(&mut self) -> Result<Transform, CheckpointError> {
        Ok(Transform { translation: self.vec3()?, rotation: self.quat()?, scale: self.vec3()? })
    }

    fn option<T>(&mut self, get: impl FnOnce(&mut Self) -> Result<T, CheckpointError>) -> Result<Option<T>, CheckpointError> {
        if self.flag()? { get(self).map(Some) } else { Ok(None) }
    }
}

fn get_shape(r: &mut Reader) -> Result<Shape, CheckpointError> {
    Ok(match r.u8()? {
        0 => Shape::Sphere { radius: r.f32()? },
        1 => Shape::Cuboid { half: r.vec3()? },
        2 => Shape::Capsule { half_height: r.f32()?, radius: r.f32()? },
        3 => Shape::HalfSpace { normal: r.vec3()? },
        4 => {
            let points = (0..r.count()?).map(|_| r.vec3()).collect::<Result<_, _>>()?;
            let faces = (0..r.count()?).map(|_| Ok((r.vec3()?, r.f32()?, r.u32()?, r.u32()?))).collect::<Result<_, CheckpointError>>()?;
            let rings = (0..r.count()?).map(|_| r.u32()).collect::<Result<_, _>>()?;
            let edges = (0..r.count()?).map(|_| Ok((r.u32()?, r.u32()?, [r.u32()?, r.u32()?], r.vec3()?))).collect::<Result<_, CheckpointError>>()?;
            let parts = HullParts { points, faces, rings, edges, middle: r.vec3()?, radius: r.f32()? };
            Shape::Convex(std::sync::Arc::new(ConvexHull::from_parts(parts).ok_or(CheckpointError::Corrupt("a hull whose indices are out of range"))?))
        }
        _ => return Err(CheckpointError::Corrupt("a shape of no known kind")),
    })
}

fn get_collider(r: &mut Reader) -> Result<Collider, CheckpointError> {
    let shapes = (0..r.count()?).map(|_| Ok((Iso::new(r.vec3()?, r.quat()?), get_shape(r)?))).collect::<Result<_, CheckpointError>>()?;
    Ok(Collider { shapes, friction: r.f32()?, restitution: r.f32()?, sensor: r.flag()?, layers: r.u32()?, mask: r.u32()? })
}

fn get_body(r: &mut Reader) -> Result<BodyState, CheckpointError> {
    let entity = r.entity()?;
    let transform = r.option(Reader::transform)?;
    let kind = match r.u8()? {
        0 => BodyKind::Dynamic,
        1 => BodyKind::Kinematic,
        _ => return Err(CheckpointError::Corrupt("a body of no known kind")),
    };
    let mut body = RigidBody::dynamic();
    body.kind = kind;
    body.linear_velocity = r.vec3()?;
    body.angular_velocity = r.vec3()?;
    (body.mass, body.density, body.linear_damping, body.angular_damping, body.gravity_scale) = (r.f32()?, r.f32()?, r.f32()?, r.f32()?, r.f32()?);
    body.lock_rotation = r.flag()?;
    body.follows_transform = r.flag()?;
    let state = BodySolverState {
        last_position: r.option(Reader::vec3)?,
        force: r.vec3()?,
        torque: r.vec3()?,
        impulse: r.vec3()?,
        angular_impulse: r.vec3()?,
        idle: r.f32()?,
        sleeping: r.flag()?,
        slept_at: r.option(|r| Ok((r.vec3()?, r.quat()?)))?,
    };
    body.set_solver_state(state);
    let collider = r.option(get_collider)?;
    let interpolate = match r.u8()? {
        0 => None,
        1 => Some(Interpolate::default()),
        2 => {
            let mut i = Interpolate::default();
            i.set_steps(Some((r.transform()?, r.transform()?)));
            Some(i)
        }
        _ => return Err(CheckpointError::Corrupt("interpolation of no known kind")),
    };
    let name = r.option(|r| r.string().map(Name))?;
    let not_saved = r.flag()?;
    let piece = r.option(|r| {
        let (age, linger, litres, reach) = (r.f32()?, r.f32()?, r.f32()?, r.f32()?);
        Ok(Piece::with_still(age, linger, litres, reach, (r.vec3()?, r.quat()?, r.f32()?)))
    })?;
    Ok(BodyState { entity, transform, body, collider, interpolate, name, piece, not_saved })
}

fn get_static(r: &mut Reader) -> Result<StaticState, CheckpointError> {
    let entity = r.entity()?;
    let transform = r.option(Reader::transform)?;
    let global = r.option(|r| {
        let mut m = [0.0; 16];
        for n in &mut m {
            *n = r.f32()?;
        }
        Ok(GlobalTransform(glam::Mat4::from_cols_array(&m)))
    })?;
    let collider = r.option(get_collider)?;
    let name = r.option(|r| r.string().map(Name))?;
    Ok(StaticState { entity, transform, global, collider, name })
}

fn get_breakable(r: &mut Reader) -> Result<BreakableState, CheckpointError> {
    let entity = r.entity()?;
    let breakable = r.option(|r| {
        let stuff = match r.u8()? {
            0 => Stuff::Glass,
            1 => Stuff::Wood,
            2 => Stuff::Stone,
            3 => Stuff::Brick,
            _ => return Err(CheckpointError::Corrupt("stuff of no known kind")),
        };
        Ok(Breakable {
            stuff,
            strength: r.f32()?,
            pieces: r.u32()?,
            again: r.u32()?,
            linger: r.f32()?,
            size: r.vec3()?,
            hollow: r.f32()?,
            moves: r.flag()?,
            plain: r.flag()?,
        })
    })?;
    let breaking = r.option(|r| {
        let age = r.f32()?;
        let cut = (0..r.count()?).map(|_| r.flag()).collect::<Result<_, _>>()?;
        Ok((age, cut))
    })?;
    Ok(BreakableState { entity, breakable, breaking })
}

fn get_joint(r: &mut Reader) -> Result<JointState, CheckpointError> {
    let entity = r.entity()?;
    let a = r.entity()?;
    let b = r.option(Reader::entity)?;
    let (anchor_a, anchor_b) = (r.vec3()?, r.vec3()?);
    let kind = match r.u8()? {
        0 => JointKind::Ball,
        1 => JointKind::Hinge { axis_a: r.vec3()?, axis_b: r.vec3()?, limits: r.option(|r| Ok((r.f32()?, r.f32()?)))? },
        2 => JointKind::Distance { min: r.f32()?, max: r.f32()? },
        3 => JointKind::Fixed,
        4 => JointKind::Socket { axis_a: r.vec3()?, axis_b: r.vec3()?, swing: r.f32()?, twist: (r.f32()?, r.f32()?) },
        _ => return Err(CheckpointError::Corrupt("a joint of no known kind")),
    };
    let motor = r.option(|r| Ok(JointMotor { target: r.quat()?, strength: r.f32()?, quickness: r.f32()? }))?;
    Ok(JointState { entity, joint: Joint { a, b, anchor_a, anchor_b, kind }, motor })
}

fn get_warm(r: &mut Reader) -> Result<WarmStarts, CheckpointError> {
    let mut w = WarmStarts::default();
    for _ in 0..r.count()? {
        let key = (r.entity()?, r.entity()?, r.u32()?);
        let points = (0..r.count()?)
            .map(|_| Ok([r.f32()?, r.f32()?, r.f32()?, r.f32()?, r.f32()?, r.f32()?]))
            .collect::<Result<_, CheckpointError>>()?;
        w.contacts.push((key, points));
    }
    for _ in 0..r.count()? {
        w.welds.push((r.entity()?, r.quat()?));
    }
    for _ in 0..r.count()? {
        let joint = r.entity()?;
        let mut numbers = [0.0; 12];
        for n in &mut numbers {
            *n = r.f32()?;
        }
        w.joints.push((joint, numbers));
    }
    w.last_world = r.option(|r| Ok((usize::try_from(r.u64()?).map_err(|_| CheckpointError::Corrupt("a count past reason"))?, r.vec3()?)))?;
    Ok(w)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{physics::PhysicsPlugin, time::TimePlugin, transform::TransformPlugin};

    fn little_app() -> App {
        let mut app = App::new();
        app.add_plugins(TimePlugin).add_plugins(TransformPlugin).add_plugins(PhysicsPlugin);
        app.set_tick_rate(120);
        app.insert_resource(SimRng::new(11));
        app.world.spawn((Transform::IDENTITY, GlobalTransform::default(), Collider::ground()));
        app.world.spawn((Transform::from_xyz(0.0, 0.5, 0.0), RigidBody::dynamic(), Collider::cuboid(Vec3::splat(0.5)), Interpolate::default()));
        let hull = ConvexHull::cuboid(Vec3::splat(0.4)).centred().0;
        app.world.spawn((Transform::from_xyz(0.1, 1.6, 0.0), RigidBody::dynamic(), Collider::new(Shape::convex(hull)), Name::new("hull")));
        app
    }

    fn state(app: &mut App) -> Vec<(Entity, Vec<u32>)> {
        app.world
            .query::<(Entity, &Transform, &RigidBody)>()
            .iter()
            .map(|(e, t, b)| {
                let numbers = [t.translation.to_array().as_slice(), &t.rotation.to_array(), &b.linear_velocity.to_array(), &b.angular_velocity.to_array()].concat();
                (e, numbers.iter().map(|n| n.to_bits()).collect())
            })
            .collect()
    }

    #[test]
    fn a_checkpoint_reads_back_as_it_was_written() {
        let mut app = little_app();
        app.world.init_resource::<InputLog>();
        app.world.resource_mut::<InputLog>().record(50, "push", [1, 2, 3]);
        app.world.resource_mut::<InputLog>().record(10, "old", []);
        app.run_to_tick(30);
        let checkpoint = Checkpoint::capture(&app.world).unwrap();
        assert_eq!(checkpoint.tick(), 30);
        assert_eq!(checkpoint.bodies().len(), 2);
        // Only the inputs still to come.
        assert_eq!(checkpoint.inputs().len(), 1);
        assert!(checkpoint.warm_contacts() > 0, "the bodies should be touching");
        let back = Checkpoint::from_bytes(&checkpoint.to_bytes()).unwrap();
        assert_eq!(back, checkpoint);
        assert_eq!(back.to_bytes(), checkpoint.to_bytes());
    }

    #[test]
    fn a_reader_refuses_another_magic_version_or_solver() {
        let mut app = little_app();
        app.run_to_tick(3);
        let bytes = Checkpoint::capture(&app.world).unwrap().to_bytes();
        let mut wrong = bytes.clone();
        wrong[0] = b'X';
        assert!(matches!(Checkpoint::from_bytes(&wrong), Err(CheckpointError::NotACheckpoint)));
        assert!(matches!(Checkpoint::from_bytes(b"MIRATAKE\x01\0\0\0"), Err(CheckpointError::NotACheckpoint)));
        let mut later = bytes.clone();
        later[8..12].copy_from_slice(&(CHECKPOINT_VERSION + 1).to_le_bytes());
        assert!(matches!(Checkpoint::from_bytes(&later), Err(CheckpointError::Version(v)) if v == CHECKPOINT_VERSION + 1));
        let mut other = bytes.clone();
        // The solver version's first letter, after magic, version and its length.
        other[16] = b'X';
        assert!(matches!(Checkpoint::from_bytes(&other), Err(CheckpointError::Solver(_))));
        assert!(matches!(Checkpoint::from_bytes(&bytes[..bytes.len() - 1]), Err(CheckpointError::Corrupt(_))));
    }

    #[test]
    fn a_restored_run_goes_on_bit_for_bit() {
        let mut whole = little_app();
        whole.run_to_tick(40);
        let checkpoint = Checkpoint::from_bytes(&Checkpoint::capture(&whole.world).unwrap().to_bytes()).unwrap();
        whole.run_to_tick(160);
        let mut resumed = little_app();
        let restored = checkpoint.restore(&mut resumed).unwrap();
        assert_eq!(restored, Restored { tick: 40, ..Restored::default() });
        resumed.run_to_tick(160);
        assert_eq!(state(&mut resumed), state(&mut whole));
    }

    /// Despawned out of the order they were made in, bodies are walked in another order than a
    /// world built afresh walks them; restored, they are walked as the run walked them.
    #[test]
    fn a_restore_walks_bodies_in_the_runs_order() {
        let build = || {
            let mut app = App::new();
            app.add_plugins(TimePlugin).add_plugins(TransformPlugin).add_plugins(PhysicsPlugin);
            let bodies: Vec<Entity> = (0..6).map(|k| app.world.spawn((Transform::from_xyz(k as f32 * 3.0, 1.0, 0.0), RigidBody::dynamic(), Collider::sphere(0.5)))).collect();
            (app, bodies)
        };
        let (mut run, bodies) = build();
        // Left as 4, 5, 2, 3; a restore that only despawned them (0 first) would leave 5, 4, 2, 3.
        run.world.despawn(bodies[1]);
        run.world.despawn(bodies[0]);
        let checkpoint = Checkpoint::capture(&run.world).unwrap();
        let (mut fresh, _) = build();
        checkpoint.restore(&mut fresh).unwrap();
        assert_eq!(order_of::<RigidBody>(&fresh.world), order_of::<RigidBody>(&run.world));
        assert_eq!(order_of::<Collider>(&fresh.world), order_of::<Collider>(&run.world));
    }
}
