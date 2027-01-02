//! People on foot: whoever walks, runs, jumps and climbs stairs on two legs.
//!
//! Put a [`Walker`] on an entity and it is one: it is given a [`CharacterController`], a
//! collider and a plain figure where it has none of its own, stands on whatever is solid, and
//! goes where its [`WalkerControls`] say. A [`PlayerWalker`] beside it gives it to the player.
//!
//! The character controller is what is moved through the world, stopped by walls and dropped off
//! edges, as any other is. What is here comes before it and after it. Before: how someone sets
//! off, stops, turns and gathers for a jump ([`Mover`]), from what is asked. After: where each
//! foot goes and how the rest of the body follows ([`body`]), from where the controller got to.
//! What comes of that is shown by the plain figure, by the parts of a game's own
//! ([`WalkerPart`]), or by the bones of a model that has them (`look.rs`).

pub(crate) mod body;
pub(crate) mod curves;
mod look;
mod player;
pub(crate) mod shape;
#[cfg(test)]
mod tests;

use std::f32::consts::PI;

use glam::{Quat, Vec2, Vec3};

pub(crate) use look::{pose_rigs, Led};
pub use player::PlayerWalker;

use super::{query, shape::Aabb, CharacterController, Collider, ColliderRecord, PhysicsSettings, PhysicsWorld, RigidBody};
use crate::{
    app::{App, Plugin, Stage},
    ecs::{Component, Entity, World},
    feature::Feature,
    noise::{lerp, smoothstep},
    reflect::Reflect,
    render::Color,
    time::FixedTime,
    transform::{GlobalTransform, Interpolate, Placing, Transform, Within},
    voxel::{BlockRegistry, VoxelWorld},
    water::{wades, InWater},
};
use body::{ahead_of, turn_between, Body, Build, Footfall, Ground, Manner, Moved, Pose, There, DEEP};

/// How tall the plain figure is in the measure the walk is reckoned in.
const TALL: f32 = 1.78;

/// Makes its entity a person on foot, who faces -Z. The entity's place is the middle of their
/// height, as a [`CharacterController`]'s is.
#[derive(Clone, Debug, PartialEq, Reflect)]
#[reflect(name = "mira.Walker", default)]
pub struct Walker {
    /// How tall they are, in metres, and how far round them walls are kept.
    pub height: f32,
    pub radius: f32,
    /// How fast the player walks them, and runs, in metres a second. Nothing takes them faster
    /// than they run.
    pub walk_speed: f32,
    pub run_speed: f32,
    /// How hard they push off and how hard they stop, in metres a second, each second.
    pub starting: f32,
    pub stopping: f32,
    /// How fast they turn, in radians a second. Running, they turn slower.
    pub turning: f32,
    /// How high a jump from standing takes them, in metres; 0 for one who can't.
    pub jump_height: f32,
    /// The highest step they take without a jump.
    pub step_height: f32,
    /// How far they go down on their knees when they land, against most people.
    pub landing: f32,
    /// How much their arms swing, and how much they lean into it, against most people.
    pub arm_swing: f32,
    pub lean: f32,
    /// Whether they are drawn as a plain figure while they have no look of their own: no mesh
    /// or model on them, and none on anything just below them.
    pub plain: bool,
    /// What colour that is.
    pub color: Color,
    /// Which bone of their model is which part, for a model whose bones go by other names than
    /// the usual ones. One given no name is left to the model's own clips.
    pub bones: Vec<WalkerBone>,
}

impl Component for Walker {}

impl Default for Walker {
    fn default() -> Self {
        Self {
            height: TALL,
            radius: 0.28,
            walk_speed: 1.55,
            run_speed: 4.4,
            starting: 6.0,
            stopping: 8.5,
            turning: 6.5,
            jump_height: 0.6,
            step_height: 0.35,
            landing: 1.0,
            arm_swing: 1.0,
            lean: 1.0,
            plain: true,
            color: Color::rgb(0.62, 0.41, 0.22),
            bones: Vec::new(),
        }
    }
}

/// A part of a body that a walk moves.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Reflect)]
#[reflect(name = "mira.BodyPart")]
pub enum BodyPart {
    /// Begins between the hips and turns with them.
    #[default]
    Hips,
    Waist,
    Chest,
    /// Begins where the skull sits on the neck.
    Head,
    LeftUpperArm,
    LeftForearm,
    LeftHand,
    RightUpperArm,
    RightForearm,
    RightHand,
    LeftThigh,
    LeftShin,
    /// Begins at the ankle.
    LeftFoot,
    RightThigh,
    RightShin,
    RightFoot,
    /// Begin at the ball of the foot.
    LeftToes,
    RightToes,
}

/// Which bone of a model is which part of the body.
#[derive(Clone, Debug, Default, PartialEq, Reflect)]
#[reflect(name = "mira.WalkerBone", default)]
pub struct WalkerBone {
    pub part: BodyPart,
    /// The bone's name in the model; nothing to leave that part to the model's clips.
    pub bone: String,
}

/// Makes its entity, just below a walker, one of its parts: it is put where that part is, and
/// turns with it. The entity's own size is kept. A part is modelled as it is on someone who
/// stands straight and faces -Z with their arms hanging, about the joint it begins at.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Reflect)]
#[reflect(name = "mira.WalkerPart", default)]
pub struct WalkerPart {
    pub part: BodyPart,
}

impl Component for WalkerPart {}

/// What whoever steers a walker wants of them, each step until it is changed. Laid out as eight
/// 32-bit numbers in this order, for plugins.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Reflect)]
#[reflect(name = "mira.WalkerControls", default)]
pub struct WalkerControls {
    /// Which way to go in the world: only the direction counts, and not how far it points up.
    pub direction: Vec3,
    /// How fast, in metres a second.
    pub speed: f32,
    /// Which way to look in the world; nothing for ahead.
    pub look: Vec3,
    /// Past a half, they jump, once: it goes back below before they jump again.
    pub jump: f32,
}

impl Component for WalkerControls {}

/// What a walker is doing: worked out each step, to be read. Scenes don't keep it.
#[derive(Clone, Debug, Default, Reflect)]
#[reflect(name = "mira.WalkerState", default)]
pub struct WalkerState {
    /// On their feet, and not in the air.
    pub afoot: bool,
    /// Metres a second over what they stand on.
    pub speed: f32,
    /// How long they have been in the air, in seconds.
    pub airborne: f32,
    /// How far through a stride they are, 0 to 1 from one landing of the left foot to its next.
    pub stride: f32,
    pub left: FootState,
    pub right: FootState,
}

impl Component for WalkerState {}

/// A foot, and the last time it came down.
#[derive(Clone, Copy, Debug, Default, Reflect)]
#[reflect(name = "mira.FootState", default)]
pub struct FootState {
    /// On the ground.
    pub down: bool,
    /// How many times it has come down: one that has grown since it was last looked at is a step
    /// to be heard, or to leave a print.
    pub falls: u32,
    /// Where it last came down, in the world, and how hard: about a third for a step at a walk, 1
    /// at a run, and more after a fall.
    pub at: Vec3,
    pub strength: f32,
    /// What it came down on.
    pub on: Option<Entity>,
}

/// What a walker's controller and collider were last made from. They are kept in step with its
/// settings for as long as they are still what these made, and are the game's own once they are
/// not. Saved beside them, so that they are known again in a scene that is loaded.
#[derive(Clone, Copy, Debug, Default, PartialEq, Reflect)]
#[reflect(name = "mira.WalkerBody", default)]
pub struct WalkerBody {
    height: f32,
    radius: f32,
    step_height: f32,
}

impl Component for WalkerBody {}

impl WalkerBody {
    fn collider(&self) -> Collider {
        Collider::capsule(self.height, self.radius).with_friction(0.4).with_restitution(0.0)
    }
}

/// A walker's settings as a step takes them: numbers, all of them, and none past reason.
struct Set {
    body: WalkerBody,
    walk_speed: f32,
    run_speed: f32,
    starting: f32,
    stopping: f32,
    turning: f32,
    jump_height: f32,
    manner: Manner,
}

impl Set {
    fn of(walker: &Walker) -> Self {
        let usual = Walker::default();
        let within = |value: f32, least: f32, most: f32, otherwise: f32| if value.is_nan() { otherwise } else { value.clamp(least, most) };
        let height = within(walker.height, 0.2, 50.0, usual.height);
        let run_speed = within(walker.run_speed, 0.0, 40.0, usual.run_speed);
        Self {
            body: WalkerBody {
                height,
                radius: within(walker.radius, 0.02, height * 0.5, usual.radius),
                step_height: within(walker.step_height, 0.0, height, usual.step_height),
            },
            walk_speed: within(walker.walk_speed, 0.0, 40.0, usual.walk_speed),
            run_speed,
            starting: within(walker.starting, 0.1, 200.0, usual.starting),
            stopping: within(walker.stopping, 0.1, 200.0, usual.stopping),
            turning: within(walker.turning, 0.1, 60.0, usual.turning),
            jump_height: within(walker.jump_height, 0.0, 100.0, usual.jump_height),
            manner: Manner { arms: within(walker.arm_swing, 0.0, 3.0, 1.0), lean: within(walker.lean, 0.0, 3.0, 1.0), landing: within(walker.landing, 0.0, 3.0, 1.0) },
        }
    }

    /// The fastest they go.
    fn most(&self) -> f32 {
        self.run_speed.max(self.walk_speed)
    }
}

/// How someone goes about it: what is asked of them, made into how fast they go and which way
/// they face. In the measure of the walk, where a second is as long as their legs make it.
#[derive(Clone, Copy, Debug, Default)]
struct Mover {
    velocity: Vec2,
    facing: f32,
    /// Where they mean to face.
    meant: f32,
    turning: f32,
    /// Seconds into the crouch before a jump.
    crouch: Option<f32>,
}

impl Mover {
    /// Sets off, stops and turns by one step, on foot.
    fn on_foot(&mut self, dt: f32, wish: Vec2, slope: f32, starting: f32, stopping: f32, turning: f32) {
        let speed = self.velocity.length();
        // People slow down on a stair, and go a little quicker down a hill.
        let slower = 1.0 / (1.0 + if slope > 0.0 { 2.0 * slope } else { -1.1 * slope });
        let mut want = wish * slower;
        // One who means to go the other way brakes first, and one who turns sharply slows.
        if speed > 1.8 && want != Vec2::ZERO {
            want *= lerp(0.45, 1.0, smoothstep(-0.2, 0.75, want.normalize().dot(self.velocity / speed)));
        }
        // From a stand one turns first, most of the way, and then goes.
        let aside = turn_between(self.facing, wish.x.atan2(wish.y)).abs();
        if speed < 1.0 && wish != Vec2::ZERO {
            want *= lerp(1.0, 0.16, smoothstep(1.0, 1.9, aside));
        }
        if self.crouch.is_some() {
            want *= 0.9;
        }
        // The feet push so hard and no harder, and the push itself takes a moment to come.
        let gives = want.dot(self.velocity) < self.velocity.length_squared();
        let need = (want - self.velocity) * if gives { 9.0 * (stopping / 8.5).max(0.4) } else { 6.5 * (starting / 6.0).max(0.4) };
        let hardest = if gives { stopping * lerp(0.65, 1.0, smoothstep(1.5, 3.5, speed)) } else { starting };
        self.velocity += (need.clamp_length_max(hardest) * dt).clamp_length_max((want - self.velocity).length());
        if wish == Vec2::ZERO && self.velocity.length() < 0.06 {
            self.velocity = Vec2::ZERO;
        }
        self.face(dt, wish, turning);
    }

    /// With nothing to push against but the air.
    fn aloft(&mut self, dt: f32, wish: Vec2, turning: f32) {
        if wish != Vec2::ZERO {
            self.velocity += (wish - self.velocity).clamp_length_max(3.5) * dt;
        }
        self.crouch = None;
        self.face(dt, Vec2::ZERO, turning);
    }

    /// Turns to face the way they go: the hips after the head and the chest.
    fn face(&mut self, dt: f32, wish: Vec2, turning: f32) {
        let (go, speed) = (self.velocity, self.velocity.length());
        if wish.length() > 0.1 {
            // At speed the way one goes is the way one faces; from a stand, the way one means to.
            let means = wish.normalize();
            let blend = if speed > 0.1 { means.lerp(go / speed, smoothstep(1.6, 3.2, speed)) } else { means };
            self.meant = if blend.length() > 0.05 { blend.x.atan2(blend.y) } else { self.meant };
        } else if speed > 0.5 {
            self.meant = go.x.atan2(go.y);
        }
        let left = turn_between(self.facing, self.meant);
        let quick = lerp(9.5, 8.0, smoothstep(2.0, 4.0, speed)) * (turning / 6.5).clamp(0.3, 3.0);
        let most = turning * lerp(1.0, 0.7, smoothstep(1.0, 4.0, speed));
        self.turning += (left * quick * quick - 2.0 * quick * self.turning) * dt.min(0.4 / quick);
        self.turning = self.turning.clamp(-most, most);
        self.facing = turn_between(0.0, self.facing + self.turning * dt);
    }
}

/// A step's pose, and where the feet were in the world and which way it faced.
#[derive(Clone, Copy)]
struct Posed {
    pose: Pose,
    feet: Vec3,
    facing: f32,
}

/// Everything a walker is besides its settings: kept while it is one, and not saved.
struct Figure {
    mover: Mover,
    body: Body,
    /// How many metres one is, in the measure of the walk.
    size: f32,
    /// The last two steps, which the frames between are drawn from.
    was: Posed,
    now: Posed,
    /// What is drawn this frame.
    shown: Pose,
    /// Where its feet were after the last step; none before the first.
    stood: Option<Vec3>,
    /// Put where it stands (by the game, or for the first time) and not stepped since: it stands
    /// on nothing it has found, so it is over no bump and between no two stairs.
    put: bool,
    /// The way it was turned then.
    turned: Quat,
    /// What was last asked of the controller, and what someone else then asked of it: whatever
    /// steers a character does so by that, and is heard.
    written: Option<Vec3>,
    steered: Vec3,
    /// What it stands on, and where that was: it is taken along, and goes on so in the air.
    on: Option<(Entity, Vec3, Quat)>,
    ride: Vec2,
    /// Which way it was last asked to go, and how fast.
    wants: Vec2,
    /// Where to go, its middle being over an edge.
    slips: Vec2,
    /// Whether a jump was asked for last step, and for how long one asked for is still meant.
    asked: bool,
    meant: f32,
}

/// Taken out while a step works on it, and put back.
struct Kept(Option<Box<Figure>>);

impl Component for Kept {}

fn figure(world: &World, entity: Entity) -> Option<&Figure> {
    world.get::<Kept>(entity)?.0.as_deref()
}

fn figure_mut(world: &mut World, entity: Entity) -> Option<&mut Figure> {
    world.get_mut::<Kept>(entity)?.0.as_deref_mut()
}

/// Works on a walker's figure with the world at hand.
fn with_figure(world: &mut World, entity: Entity, work: impl FnOnce(&mut World, &mut Figure)) {
    let Some(mut figure) = world.get_mut::<Kept>(entity).and_then(|kept| kept.0.take()) else { return };
    work(world, &mut figure);
    if let Some(kept) = world.get_mut::<Kept>(entity) {
        kept.0 = Some(figure);
    }
}

impl Figure {
    /// One second, and one metre a second, in the measure of the walk.
    fn second(&self) -> f32 {
        self.size.sqrt().recip()
    }

    /// Where a joint is, or anything told of the body, about the entity's own place.
    fn local(&self, p: Vec3, height: f32) -> Vec3 {
        let p = p * self.size;
        Vec3::new(-p.x, p.y - height * 0.5, -p.z)
    }

    /// Measured anew, by its height or by the bones of its model.
    fn measure(&mut self, build: Build, size: f32) {
        if self.size != size || self.body.build != build {
            self.body.measured(build, self.size / size);
            self.size = size;
        }
    }

    fn stand_at(&mut self, feet: Vec3, facing: f32) {
        self.mover = Mover { facing, meant: facing, ..Default::default() };
        // By where they stand, so that no two breathe and fidget together.
        let seed = facing + feet.x * 3.7 + feet.z * 5.3;
        self.body = Body::new(self.body.build.clone(), feet / self.size, facing, seed.rem_euclid(90.0));
        self.now = Posed { pose: self.body.pose(0.0), feet, facing };
        (self.was, self.shown) = (self.now, self.now.pose);
        (self.stood, self.on, self.ride, self.slips) = (Some(feet), None, Vec2::ZERO, Vec2::ZERO);
        self.put = true;
    }
}

/// A walker's legs, each its hip, its knee and its sole, and their hips, in the world and as they
/// are drawn; and how large they are against most people.
pub(crate) struct Limbs {
    pub legs: [[Vec3; 3]; 2],
    pub hips: Vec3,
    pub size: f32,
}

pub(crate) fn limbs(world: &World, entity: Entity) -> Option<Limbs> {
    let (figure, own) = (figure(world, entity)?, world.get::<GlobalTransform>(entity)?.0);
    let height = world.get::<CharacterController>(entity)?.height;
    let place = |p: Vec3| own.transform_point3(figure.local(p, height));
    let joint = |bone: usize| place(figure.shown.place[bone]);
    let sole = |k: usize| place(figure.shown.place[body::LEG[k] + 2] + Vec3::Y * figure.body.build.ball.y);
    let limbs = Limbs { legs: [0, 1].map(|k| [joint(body::LEG[k]), joint(body::LEG[k] + 1), sole(k)]), hips: joint(body::HIPS), size: figure.size };
    limbs.hips.is_finite().then_some(limbs)
}

/// Each of a walker's bones in the world at the last two steps, where it begins and how it is
/// turned from how it was made (facing +Z); what the body measures, and how many metres one of
/// that is. For a ragdoll to take over from.
pub(crate) struct Bones {
    pub was: [(Vec3, Quat); body::BONES],
    pub now: [(Vec3, Quat); body::BONES],
    pub build: Build,
    pub size: f32,
}

pub(crate) fn bones(world: &World, entity: Entity) -> Option<Bones> {
    let figure = figure(world, entity)?;
    figure.stood?;
    let out = |posed: &Posed| {
        let turn = Quat::from_rotation_y(posed.facing);
        std::array::from_fn(|b| (posed.feet + turn * posed.pose.place[b] * figure.size, turn * posed.pose.turn[b]))
    };
    Some(Bones { was: out(&figure.was), now: out(&figure.now), build: figure.body.build.clone(), size: figure.size })
}

/// Has a walker stand anew where it is next step, as one put there by the game: one who gets up.
pub(crate) fn stand_anew(world: &mut World, entity: Entity) {
    if let Some(figure) = figure_mut(world, entity) {
        figure.stood = None;
    }
}

/// Which way an entity turned so faces, in the measure of the walk, and back.
fn facing_of(turn: Quat) -> f32 {
    let ahead = turn * Vec3::NEG_Z;
    if ahead.x.abs() + ahead.z.abs() > 1e-4 { ahead.x.atan2(ahead.z) } else { 0.0 }
}

fn turn_of(facing: f32) -> Quat {
    Quat::from_rotation_y(facing + PI)
}

fn level(v: Vec3) -> Vec2 {
    Vec2::new(v.x, v.z)
}

/// The ground as the physics knows it, about one walker, in the measure of its walk.
struct Under<'a> {
    near: Vec<&'a ColliderRecord>,
    voxels: Option<(&'a VoxelWorld, &'a BlockRegistry)>,
    size: f32,
    /// How far above its feet the ground may be, in metres.
    step: f32,
}

impl<'a> Under<'a> {
    fn new(world: &'a World, entity: Entity, feet: Vec3, size: f32, step: f32) -> Self {
        let (wide, high) = (1.6 * size, step + 0.1 * size);
        let bounds = Aabb { min: feet - Vec3::new(wide, (DEEP + 0.5) * size, wide), max: feet + Vec3::new(wide, high, wide) };
        let layers = world.get::<Collider>(entity).map_or((1, u32::MAX), |own| (own.layers, own.mask));
        let near = world.get_resource::<PhysicsWorld>().map_or(Vec::new(), |physics| physics.near(&bounds, layers, |other| other == entity));
        let voxels = world.get_resource::<VoxelWorld>().zip(world.get_resource::<BlockRegistry>());
        Self { near, voxels, size, step }
    }

    /// How high the ground is at a place, and what it is, in metres; or whether what is there is
    /// a wall.
    fn meet(&self, at: Vec2, height: f32) -> Result<(f32, Option<Entity>), There> {
        let deep = DEEP * self.size;
        let from = Vec3::new(at.x, height + self.step, at.y);
        let far = self.step + deep;
        let hit = query::first_met(self.near.iter().copied(), from, Vec3::NEG_Y, far);
        // Begun inside something solid, or met on its steep side: no floor.
        if hit.is_some_and(|hit| hit.distance <= 1e-5) {
            return Err(There::Wall);
        }
        let hit = hit.filter(|hit| hit.normal.y > 0.35);
        let block = match self.voxels {
            Some((world, registry)) => {
                let solid = |cell: glam::IVec3| world.get_block(cell).is_some_and(|id| registry.is_solid(id));
                let top = from.floor().as_ivec3();
                if solid(top) {
                    return Err(There::Wall);
                }
                let cells = (far.ceil() as i32 + 1).min(64);
                (1..=cells).map(|down| top - glam::IVec3::Y * down).find(|cell| solid(*cell)).map(|cell| cell.y as f32 + 1.0).filter(|high| *high >= height - deep)
            }
            None => None,
        };
        match (hit, block) {
            (Some(hit), Some(block)) if block > hit.point.y => Ok((block, None)),
            (Some(hit), _) => Ok((hit.point.y, Some(hit.entity))),
            (None, Some(high)) => Ok((high, None)),
            (None, None) => Err(There::Nothing),
        }
    }
}

impl Ground for Under<'_> {
    fn there(&self, at: Vec2, height: f32) -> There {
        self.meet(at * self.size, height * self.size).map_or_else(|none| none, |(high, _)| There::Floor(high / self.size))
    }
}

/// Where something is in the world, and how it is turned there, whatever it is under.
fn place_of(world: &World, entity: Entity) -> Option<(Vec3, Quat)> {
    let (place, within) = (world.get::<Transform>(entity)?, Within::at(world, entity)?);
    Some((within.out(place.translation), within.turn_out(place.rotation)))
}

/// Keeps a walker's controller and collider as its settings have them, where they are its own to
/// keep, its feet staying where they are. Done each frame as well as each step, so that one
/// changed while the game stands still is seen, and saved, as it was made.
fn fit(world: &mut World, entity: Entity) {
    let Some(walker) = world.get::<Walker>(entity) else { return };
    // Under something that has only just come: no saying yet which way is up.
    let Some(within) = Within::at(world, entity) else { return };
    let set = Set::of(walker);
    let now = set.body;
    let was = world.get::<WalkerBody>(entity).copied().unwrap_or(now);
    if was != now {
        if world.get::<Collider>(entity).is_some_and(|own| own.to_value() == was.collider().to_value()) {
            world.insert(entity, now.collider());
        }
        let mut higher = 0.0;
        if let Some(own) = world.get_mut::<CharacterController>(entity).filter(|own| own.height == was.height && own.radius == was.radius) {
            higher = (now.height - was.height) * 0.5;
            (own.height, own.radius) = (now.height, now.radius);
            if own.step_height == was.step_height {
                own.step_height = now.step_height;
            }
        }
        if higher != 0.0 {
            let higher = within.back(Vec3::Y * higher) - within.back(Vec3::ZERO);
            if let Some(at) = world.get_mut::<Transform>(entity) {
                at.translation += higher;
            }
            if let Some(between) = world.get_mut::<Interpolate>(entity) {
                between.shift(higher);
            }
        }
        world.insert(entity, now);
    }
    let build = look::build(world, entity, now.height);
    if let Some(figure) = figure_mut(world, entity) {
        figure.body.manner = set.manner;
        figure.measure(build.0, build.1);
    }
}

/// Gives a new walker what it lacks.
fn arrive(world: &mut World, entity: Entity) {
    let Some(walker) = world.get::<Walker>(entity).cloned() else { return };
    let set = Set::of(&walker);
    let made = set.body;
    if !world.has::<Transform>(entity) {
        world.insert(entity, Transform::from_xyz(0.0, made.height * 0.5, 0.0));
    }
    if !world.has::<CharacterController>(entity) {
        world.insert(entity, CharacterController { step_height: made.step_height, ..CharacterController::new(made.height, made.radius) });
    }
    if !world.has::<Collider>(entity) {
        world.insert(entity, made.collider());
    }
    // Moved by the controller, it is a body to all else: what stands on it is told, and no one
    // takes it for the ground.
    if !world.has::<RigidBody>(entity) {
        world.insert(entity, RigidBody::animated());
    }
    // One that is there already was saved with it, or is another walker's that it was.
    if !world.has::<WalkerBody>(entity) {
        world.insert(entity, made);
    }
    if !world.has::<Interpolate>(entity) {
        world.insert(entity, Interpolate::default());
    }
    if !world.has::<WalkerControls>(entity) {
        world.insert(entity, WalkerControls::default());
    }
    let build = Build::default();
    let mut body = Body::new(build, Vec3::ZERO, 0.0, 0.0);
    let posed = Posed { pose: body.pose(0.0), feet: Vec3::ZERO, facing: 0.0 };
    let figure = Figure {
        mover: Mover::default(),
        body,
        size: made.height / TALL,
        was: posed,
        now: posed,
        shown: posed.pose,
        stood: None,
        put: true,
        turned: Quat::IDENTITY,
        written: None,
        steered: Vec3::ZERO,
        on: None,
        ride: Vec2::ZERO,
        wants: Vec2::ZERO,
        slips: Vec2::ZERO,
        asked: false,
        meant: 0.0,
    };
    world.insert(entity, (WalkerState::default(), Kept(Some(Box::new(figure))), look::Look::default()));
    fit(world, entity);
}

fn leave(world: &mut World, entity: Entity) {
    look::take_off(world, entity);
    world.remove::<Kept>(entity);
    world.remove::<WalkerState>(entity);
    world.remove::<WalkerControls>(entity);
    // Left as it was asked to go, it would go on for ever.
    if let Some(controller) = world.get_mut::<CharacterController>(entity) {
        controller.desired_velocity = Vec3::ZERO;
    }
}

fn all(world: &World) -> Vec<Entity> {
    world.storage::<Walker>().map_or(Vec::new(), |all| all.entities().to_vec())
}

impl WalkerControls {
    /// How fast to go in the world, level; and which way to look, if that is said.
    fn within_reason(&self, most: f32) -> (Vec2, Option<Vec3>, bool) {
        let finite = |v: Vec3| if v.is_finite() { v } else { Vec3::ZERO };
        let speed = if self.speed.is_nan() { 0.0 } else { self.speed.clamp(0.0, most) };
        let way = level(finite(self.direction));
        (way / way.length().max(1e-6) * if way.length() > 1e-3 { speed } else { 0.0 }, Some(finite(self.look).normalize_or_zero()).filter(|look| *look != Vec3::ZERO), self.jump > 0.5)
    }
}

/// The half of a step that comes before the characters are moved: how each means to go.
pub(super) fn think(world: &mut World) {
    let walkers = all(world);
    if walkers.is_empty() {
        return;
    }
    let Some(dt) = world.get_resource::<FixedTime>().map(FixedTime::timestep_secs).filter(|dt| *dt > 0.0) else { return };
    let gravity = -PhysicsSettings::of(world.get_resource::<PhysicsSettings>()).gravity.y;
    for entity in walkers {
        fit(world, entity);
        // Down, a ragdoll has them.
        if super::ragdoll::is_down(world, entity) {
            continue;
        }
        let Some(set) = world.get::<Walker>(entity).map(Set::of) else { continue };
        with_figure(world, entity, |world, figure| think_one(world, entity, &set, figure, dt, gravity));
    }
}

fn think_one(world: &mut World, entity: Entity, set: &Set, figure: &mut Figure, dt: f32, gravity: f32) {
    let Some((at, turned)) = place_of(world, entity) else { return };
    let Some(controller) = world.get::<CharacterController>(entity).cloned() else { return };
    let feet = at - Vec3::Y * controller.height * 0.5;
    // Put somewhere else by the game, or here for the first time: they stand there.
    if !feet.is_finite() {
        return;
    }
    if figure.stood.is_none_or(|stood| stood.distance(feet) > 0.5) {
        figure.stand_at(feet, facing_of(turned));
    } else if figure.turned.dot(turned).abs() < 1.0 - 1e-5 {
        let facing = facing_of(turned);
        (figure.mover.facing, figure.mover.meant, figure.mover.turning) = (facing, facing, 0.0);
    }

    // What they stand on has gone somewhere: they go with it, and so do their feet.
    // Off it, they go on as it took them until they are down again.
    if figure.on.is_some() || figure.body.afoot() {
        figure.ride = Vec2::ZERO;
    }
    let mut sinks = 0.0f32;
    if let Some((on, was, turn)) = figure.on {
        match place_of(world, on) {
            Some((now, turned)) if now.distance(was) < 2.0 => {
                let turn = (turned * turn.inverse()).normalize();
                if now != was || turn.dot(Quat::IDENTITY).abs() < 1.0 - 1e-9 {
                    let gone = (now + turn * (feet - was) - feet) / dt;
                    (figure.ride, sinks) = (level(gone), gone.y.min(0.0));
                    figure.body.carry(turn, was / figure.size, (now - was) / figure.size);
                    let ahead = turn * Vec3::Z;
                    let yaw = ahead.x.atan2(ahead.z);
                    figure.mover.facing += yaw;
                    figure.mover.meant += yaw;
                }
            }
            _ => figure.on = None,
        }
    }

    // What is asked, by whoever asks it last: these controls, or anything that steers a
    // character by its controller.
    let controls = world.get::<WalkerControls>(entity).copied().unwrap_or_default();
    let (mut wish, look, mut jump) = controls.within_reason(set.most());
    if figure.written.is_some_and(|written| written != controller.desired_velocity) {
        let steered = controller.desired_velocity;
        figure.steered = if steered.is_finite() { steered } else { Vec3::ZERO };
    }
    if wish != Vec2::ZERO {
        figure.steered = Vec3::ZERO;
    } else {
        wish = level(figure.steered).clamp_length_max(set.most());
    }
    jump |= controller.jump;
    if jump && !figure.asked {
        figure.meant = 0.15;
    }
    figure.asked = jump;
    // Water holds them back, the more the deeper they are in it.
    if let Some(water) = world.get::<InWater>(entity) {
        wish = wish.clamp_length_max(wades(water.deep / controller.height, controller.height));
    }

    figure.wants = wish;

    let second = figure.second();
    let (step, wish) = (dt * second, wish * second);
    let afoot = figure.body.afoot();
    let mover = &mut figure.mover;
    let mut leaps = None;
    if afoot {
        let slope = figure.body.slope;
        mover.on_foot(step, wish, slope, set.starting, set.stopping, set.turning / second);
        // A jump: down on the knees first, and longer from a stand.
        if figure.meant > 0.0 && set.jump_height > 0.0 {
            mover.crouch.get_or_insert(0.0);
            figure.meant = 0.0;
        }
        if let Some(t) = mover.crouch {
            let speed = mover.velocity.length();
            let long = lerp(0.17, 0.06, smoothstep(1.0, 3.0, speed));
            // And not from the air between two steps of a stair.
            let ready = t + step >= long && controller.grounded;
            mover.crouch = (!ready).then_some(t + step);
            if ready {
                // Half a step's fall more, which the first step takes.
                leaps = Some((2.0 * gravity.max(0.0) * set.jump_height).sqrt() * lerp(1.0, 0.913, smoothstep(1.0, 3.5, speed)) + gravity * dt * 0.5);
            }
        }
    } else {
        mover.aloft(step, wish, set.turning / second);
    }
    figure.meant = (figure.meant - dt).max(0.0);

    // Where they look, over the way they face.
    let gaze = look.map_or(Vec2::ZERO, |look| Vec2::new(turn_between(figure.mover.facing, look.x.atan2(look.z)), look.y.clamp(-1.0, 1.0).asin()));
    figure.body.look(gaze);
    let going = figure.mover.velocity / second + figure.ride + figure.slips;
    let asks = Vec3::new(going.x, 0.0, going.y);
    figure.written = Some(asks);
    if let Some(controller) = world.get_mut::<CharacterController>(entity) {
        controller.desired_velocity = asks;
        controller.jump = leaps.is_some();
        // Down with it, and not left to fall after it. What takes them up lifts them itself.
        if sinks < 0.0 {
            controller.vertical_velocity = controller.vertical_velocity.min(sinks);
        }
        if let Some(speed) = leaps {
            controller.jump_speed = speed;
        }
    }
}

/// The half of a step that comes after the characters are moved: where the feet go, and how the
/// rest of the body follows.
pub(super) fn walk(world: &mut World) {
    let walkers = all(world);
    if walkers.is_empty() {
        return;
    }
    let Some(dt) = world.get_resource::<FixedTime>().map(FixedTime::timestep_secs).filter(|dt| *dt > 0.0) else { return };
    for entity in walkers {
        if super::ragdoll::is_down(world, entity) {
            continue;
        }
        let Some(set) = world.get::<Walker>(entity).map(Set::of) else { continue };
        with_figure(world, entity, |world, figure| walk_one(world, entity, &set, figure, dt));
    }
}

fn walk_one(world: &mut World, entity: Entity, set: &Set, figure: &mut Figure, dt: f32) {
    let Some((place, _)) = place_of(world, entity) else { return };
    let Some(controller) = world.get::<CharacterController>(entity).cloned() else { return };
    let Some(before) = figure.stood else { return };
    let feet = place - Vec3::Y * controller.height * 0.5;
    if !feet.is_finite() {
        return;
    }
    let (size, second) = (figure.size, figure.second());
    let ground = Under::new(world, entity, feet, size, controller.step_height.max(0.05) + 0.02);
    let went = (level(feet - before) / dt - figure.ride) * second;

    // On their feet, where there is something beneath the middle of them. A controller is round,
    // and will stand with its middle over an edge; a person doesn't.
    let beneath = ground.meet(level(feet), feet.y).ok();
    figure.slips = Vec2::ZERO;
    let mut afoot = controller.grounded;
    if afoot && beneath.is_none() {
        let around: Vec<(Vec2, bool)> = (0..8).map(|n| Vec2::from_angle(n as f32 * PI / 4.0)).map(|way| (way, ground.meet(level(feet) + way * controller.radius * 0.8, feet.y).is_ok())).collect();
        let held: Vec2 = around.iter().filter(|(_, held)| *held).map(|(way, _)| *way).sum();
        // But one who is on their way to where it is held gets up there.
        let getting_up = held.length() > 0.1 && figure.wants.dot(held) > 0.0;
        if !getting_up && around.iter().any(|(_, held)| *held) {
            afoot = false;
            let away = if held.length() > 0.1 { -held.normalize() } else { ahead_of(figure.mover.facing) };
            // Unless they are off that way already.
            figure.slips = away * (0.9 - figure.mover.velocity.dot(away) / second).max(0.0);
        }
    } else if !afoot && controller.vertical_velocity <= 0.0 && figure.body.afoot() {
        // Over a bump, or from one step of a stair down to the next, where the controller is a
        // moment on nothing. One only just put down stands where they were put only if the
        // ground is there, or was as the step began (a lift going down): put higher, they fall,
        // and land on it.
        let gone_down = |on: Option<Entity>| on.and_then(|on| world.get::<RigidBody>(on)).map_or(0.0, |under| (-under.linear_velocity.y * dt).max(0.0));
        let reach = if figure.put { beneath.map_or(0.0, |(_, on)| gone_down(on)) + 0.02 } else { controller.step_height + 0.02 };
        afoot = beneath.is_some_and(|(high, _)| feet.y - high < reach);
    }
    figure.put = false;
    let landed = afoot && !figure.body.afoot();
    let hit = -figure.body.climbing();

    let mover = figure.mover;
    let moved = Moved {
        at: feet / size,
        facing: mover.facing,
        meant: mover.meant,
        turning: mover.turning,
        velocity: mover.velocity,
        went,
        climb: controller.vertical_velocity * second,
        afoot,
        crouching: mover.crouch.is_some(),
    };
    let falls = figure.body.step(dt * second, &moved, &ground);
    let pose = figure.body.pose(dt * second);
    let on: Vec<Option<Entity>> = falls.iter().map(|fall| ground.meet(level(fall.at * size), fall.at.y * size).ok().and_then(|(_, on)| on)).collect();
    drop(ground);
    figure.was = figure.now;
    figure.now = Posed { pose, feet, facing: figure.body.facing };
    figure.on = beneath.and_then(|(_, on)| on).filter(|_| afoot).and_then(|on| place_of(world, on).map(|(at, turn)| (on, at, turn)));
    figure.stood = Some(feet);

    // What a wall took from them is gone, and a heavy landing costs them some of their way.
    let mover = &mut figure.mover;
    mover.velocity = mover.velocity.clamp_length_max(went.length() + 0.4);
    if landed {
        mover.velocity *= 1.0 - (0.09 * set.manner.landing * (hit - 3.0)).clamp(0.0, 0.75);
    }
    figure.turned = turn_of(mover.facing);
    let turned = Within::at(world, entity).map_or(figure.turned, |within| within.turn_back(figure.turned));
    if let Some(at) = world.get_mut::<Transform>(entity) {
        at.rotation = turned;
    }
    if let Some(state) = world.get_mut::<WalkerState>(entity) {
        state.afoot = afoot;
        state.speed = went.length() / second;
        state.airborne = if afoot { 0.0 } else { state.airborne + dt };
        state.stride = figure.body.phase();
        for (k, foot) in [&mut state.left, &mut state.right].into_iter().enumerate() {
            foot.down = afoot && figure.body.feet[k].swing.is_none();
            for (fall, on) in falls.iter().zip(&on) {
                let own = if fall.landing { figure.body.feet[k].at } else { fall.at };
                if fall.landing || fall.left == (k == 0) {
                    heard(foot, fall, own * size, *on);
                }
            }
        }
    }
}

fn heard(foot: &mut FootState, fall: &Footfall, at: Vec3, on: Option<Entity>) {
    foot.falls = foot.falls.wrapping_add(1);
    (foot.at, foot.strength, foot.on) = (at, fall.hard, on);
}

/// Every frame, before it is worked out where things are.
fn follow(world: &mut World) {
    for entity in all(world) {
        fit(world, entity);
        let part = match world.has::<Interpolate>(entity) {
            true => world.get_resource::<FixedTime>().map_or(1.0, FixedTime::overstep_fraction),
            false => 1.0,
        };
        // By a scene that was put back, say, while the game stands still.
        let put_anew = world.get::<Interpolate>(entity).is_some_and(Interpolate::is_new);
        let Some((at, turned)) = place_of(world, entity) else { continue };
        let height = world.get::<CharacterController>(entity).map_or(TALL, |own| own.height);
        // Down, or getting up: as the ragdoll has them.
        let held = super::ragdoll::held(world, entity);
        if let Some(figure) = figure_mut(world, entity) {
            // Not yet stepped, or the game stands still: they stand where they were put.
            if (figure.stood.is_none() || put_anew) && held.is_none() {
                figure.stand_at(at - Vec3::Y * height * 0.5, facing_of(turned));
                figure.stood = None;
            }
            let own = figure.was.pose.toward(&figure.now.pose, part);
            figure.shown = held.map_or(own, |held| held.was.toward(&held.now, part).toward(&own, held.risen));
        }
    }
    look::follow(world);
    player::follow(world);
}

pub(super) struct WalkerPlugin;

impl Plugin for WalkerPlugin {
    fn build(&self, app: &mut App) {
        app.register_type::<Walker>()
            .register_unsaved_type::<WalkerControls>()
            .register_unsaved_type::<WalkerState>()
            .register_type::<WalkerBody>()
            .register_type::<WalkerPart>()
            .register_type::<PlayerWalker>()
            .on_add::<Walker>(arrive)
            .on_remove::<Walker>(leave)
            .on_add::<PlayerWalker>(player::given)
            .on_remove::<PlayerWalker>(player::taken)
            .init_resource::<Placing>()
            .add_systems(Stage::PreUpdate, player::steer);
        app.world.resource_mut::<Placing>().0.push(follow);
        app.world.export_component::<WalkerControls>("mira.WalkerControls");
        app.add_feature(
            Feature::new("Person", "Someone on foot, who walks, runs, jumps and takes stairs as people do. The first one put down is the player's (W A S D, Shift to run, Space to jump, or a controller); the rest go by their mira.WalkerControls.")
                .with(Walker::default())
                .with_first(PlayerWalker::default())
                .lifted(TALL * 0.5 + 0.01),
        );
    }
}
