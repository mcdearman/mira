//! Rigid body physics: bodies that fall, collide, bounce, slide, roll, stack and sleep; joints
//! that hold them together; ray casts and overlap queries; a character controller that walks
//! and slides along the world; and fluids (see `fluid`).
//!
//! Put a `Collider` on an entity to make it solid. Add a `RigidBody` to make it move: dynamic
//! bodies are moved by forces and collisions; kinematic ones by setting their velocity, pushing
//! dynamic ones aside and never pushed back. Colliders without a body are static. A body under a
//! `Parent` is moved in the world and its `Transform` written back in its parent's space. Add
//! `Interpolate` for smooth drawing between steps: it changes only what is drawn.
//!
//! Who writes a body's `Transform` (see `docs/RIGID_BODIES.md`): before the tick, whatever
//! animates a kinematic body says where it is to be with a [`KinematicTarget`] (in the set
//! [`TARGETS`]); the tick moves it there and every dynamic body to where the solver takes it;
//! drawing blends between ticks only in `GlobalTransform`. [`RigidBody::release`] lets an
//! animated body go with the pose and velocity it had.
//!
//! Each fixed step gathers every collider, finds candidate pairs by sweep and prune along X,
//! finds contacts (see `collide`), and solves contacts and joints together with sequential
//! impulses, warm started from the last step, with Coulomb friction and restitution.

pub mod blast;
pub mod breakable;
mod collide;
pub mod convex;
mod debug;
pub(crate) mod field;
pub mod fluid;
pub mod ragdoll;
pub mod soft;
pub mod vehicle;
pub mod wind;
pub mod walker;
mod query;
pub(crate) mod things;
mod shape;
#[cfg(test)]
mod field_tests;
#[cfg(test)]
mod tests;

use std::{
    collections::HashMap,
    f32::consts::{PI, TAU},
};

use glam::{Mat3, Quat, Vec3};

pub use debug::PhysicsDebug;
pub use field::{Block, Field, BLOCK};
pub use collide::{closest_on_segment, closest_on_triangle, closest_segments, Manifold, MARGIN};
pub use query::{CharacterController, RayHit};
pub use convex::ConvexHull;
pub use shape::{ray_triangle, Aabb, Iso, Shape, TriMesh};
pub use soft::{Anchor, Soft, SoftSettings};
pub use wind::{Air, Wind, WindKind, WindShape, WindZone};

use crate::{
    app::{App, Plugin, Stage},
    ecs::{Component, Entity, IntoSystems, Query, Res, ResMut, Without},
    reflect::Reflect,
    time::FixedTime,
    transform::{GlobalTransform, Parent, Placed, Transform, Within},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Reflect)]
#[reflect(name = "mira.BodyKind")]
pub enum BodyKind {
    /// Moved by gravity, forces and collisions.
    Dynamic,
    /// Moved only by its velocity, which the game sets; pushes dynamic bodies, never pushed.
    Kinematic,
}

/// Makes a collider's entity move. The entity's `Transform` is the body's position and
/// orientation; its centre of mass is at the entity's origin.
#[derive(Clone, Debug, Reflect)]
#[reflect(name = "mira.RigidBody", default)]
pub struct RigidBody {
    pub kind: BodyKind,
    pub linear_velocity: Vec3,
    pub angular_velocity: Vec3,
    /// Kilograms; 0 to work it out from the collider's volume and `density`.
    pub mass: f32,
    /// Kilograms per cubic metre, when `mass` is 0. Water is 1000, wood about 600, stone 2500.
    pub density: f32,
    /// Fraction of velocity lost each second, to air and the like.
    pub linear_damping: f32,
    pub angular_damping: f32,
    pub gravity_scale: f32,
    /// Keeps it upright (characters, animals).
    pub lock_rotation: bool,
    /// For a kinematic body the game moves by setting its `Transform` (a walker steered by
    /// its own code): its velocity is measured from how far it moved each step, so what it
    /// bumps into is pushed as hard as it was hit.
    pub follows_transform: bool,
    #[reflect(skip)]
    last_position: Option<Vec3>,
    #[reflect(skip)]
    force: Vec3,
    #[reflect(skip)]
    torque: Vec3,
    #[reflect(skip)]
    impulse: Vec3,
    #[reflect(skip)]
    angular_impulse: Vec3,
    #[reflect(skip)]
    idle: f32,
    #[reflect(skip)]
    sleeping: bool,
    /// Where it was when it went to sleep: moved from there by the game, it wakes.
    #[reflect(skip)]
    slept_at: Option<(Vec3, Quat)>,
}

impl Component for RigidBody {}

impl Default for RigidBody {
    fn default() -> Self {
        Self::dynamic()
    }
}

impl RigidBody {
    pub fn dynamic() -> Self {
        Self {
            kind: BodyKind::Dynamic,
            linear_velocity: Vec3::ZERO,
            angular_velocity: Vec3::ZERO,
            mass: 0.0,
            density: 1000.0,
            linear_damping: 0.02,
            angular_damping: 0.05,
            gravity_scale: 1.0,
            lock_rotation: false,
            follows_transform: false,
            last_position: None,
            force: Vec3::ZERO,
            torque: Vec3::ZERO,
            impulse: Vec3::ZERO,
            angular_impulse: Vec3::ZERO,
            idle: 0.0,
            sleeping: false,
            slept_at: None,
        }
    }

    pub fn kinematic() -> Self {
        Self { kind: BodyKind::Kinematic, ..Self::dynamic() }
    }

    /// A kinematic body moved by setting its `Transform` (see `follows_transform`).
    pub fn animated() -> Self {
        Self { follows_transform: true, ..Self::kinematic() }
    }

    pub fn with_mass(mut self, mass: f32) -> Self {
        self.mass = mass;
        self
    }

    pub fn with_density(mut self, density: f32) -> Self {
        self.density = density;
        self
    }

    pub fn with_velocity(mut self, v: Vec3) -> Self {
        self.linear_velocity = v;
        self
    }

    /// A force (newtons) through the centre of mass for the next step.
    pub fn apply_force(&mut self, force: Vec3) {
        self.force += force;
        self.wake();
    }

    pub fn apply_torque(&mut self, torque: Vec3) {
        self.torque += torque;
        self.wake();
    }

    /// A sudden push (newton-seconds) through the centre of mass.
    pub fn apply_impulse(&mut self, impulse: Vec3) {
        self.impulse += impulse;
        self.wake();
    }

    /// A sudden push (newton-seconds) at `offset` from the centre of mass, in world space: it
    /// moves the body and turns it, as a rope pulling on a corner does.
    pub fn apply_impulse_at(&mut self, impulse: Vec3, offset: Vec3) {
        self.impulse += impulse;
        self.angular_impulse += offset.cross(impulse);
        self.wake();
    }

    /// A force and a turning that are there all the while, as water's are: it may still come to rest.
    pub(crate) fn bear(&mut self, force: Vec3, torque: Vec3) {
        self.force += force;
        self.torque += torque;
    }

    pub fn wake(&mut self) {
        self.sleeping = false;
        self.idle = 0.0;
        self.slept_at = None;
    }

    /// Lets an animated (kinematic) body go: from the next tick it is dynamic, starting from
    /// where the last tick left it with the velocity and spin that took it there. A body moved
    /// by a [`KinematicTarget`] keeps both exactly; one moved by its `Transform`
    /// (`follows_transform`) keeps its measured velocity, and no spin, as that isn't measured.
    pub fn release(&mut self) {
        self.kind = BodyKind::Dynamic;
        self.follows_transform = false;
        self.last_position = None;
        self.wake();
    }

    pub fn is_sleeping(&self) -> bool {
        self.sleeping
    }
}

/// What an entity collides as: one or more shapes, placed relative to the entity.
#[derive(Clone, Debug, Reflect)]
#[reflect(name = "mira.Collider")]
pub struct Collider {
    pub shapes: Vec<(Iso, Shape)>,
    pub friction: f32,
    /// Bounciness, 0 to 1.
    pub restitution: f32,
    /// Detects overlaps (see `PhysicsWorld::sensor_overlaps`) without colliding.
    pub sensor: bool,
    /// Collision layers: two colliders collide if each one's `layers` meets the other's `mask`.
    pub layers: u32,
    pub mask: u32,
}

impl Component for Collider {}

/// A collider that a feature worked out for its entity from its settings, and will again: solid
/// as any other that stays where it is, and in no scene that is saved.
#[derive(Clone, Debug)]
pub(crate) struct Grown {
    pub collider: Collider,
    /// Where it is in the world, whatever its entity is under and however that is turned.
    pub at: Vec3,
}

impl Component for Grown {}

impl Collider {
    pub fn new(shape: Shape) -> Self {
        Self { shapes: vec![(Iso::IDENTITY, shape)], friction: 0.6, restitution: 0.1, sensor: false, layers: 1, mask: u32::MAX }
    }

    pub fn sphere(radius: f32) -> Self {
        Self::new(Shape::sphere(radius))
    }

    pub fn cuboid(half: Vec3) -> Self {
        Self::new(Shape::cuboid(half))
    }

    /// A capsule standing `height` tall.
    pub fn capsule(height: f32, radius: f32) -> Self {
        Self::new(Shape::capsule(height, radius))
    }

    pub fn ground() -> Self {
        Self::new(Shape::ground())
    }

    pub fn trimesh(mesh: TriMesh) -> Self {
        Self::new(Shape::TriMesh(std::sync::Arc::new(mesh)))
    }

    /// Several shapes as one.
    pub fn compound(shapes: Vec<(Iso, Shape)>) -> Self {
        Self { shapes, ..Self::new(Shape::sphere(0.0)) }
    }

    /// Moves the (single) shape off the entity's origin.
    pub fn at(mut self, offset: Vec3) -> Self {
        for (iso, _) in &mut self.shapes {
            iso.position += offset;
        }
        self
    }

    pub fn with_friction(mut self, friction: f32) -> Self {
        self.friction = friction;
        self
    }

    pub fn with_restitution(mut self, restitution: f32) -> Self {
        self.restitution = restitution;
        self
    }

    pub fn as_sensor(mut self) -> Self {
        self.sensor = true;
        self
    }

    pub fn with_layers(mut self, layers: u32, mask: u32) -> Self {
        self.layers = layers;
        self.mask = mask;
        self
    }

    fn mass_properties(&self, density: f32) -> (f32, Vec3) {
        let mut mass = 0.0;
        let mut inertia = Vec3::ZERO;
        for (iso, shape) in &self.shapes {
            let (volume, unit) = shape.mass_properties();
            let m = volume * density;
            let r = Mat3::from_quat(iso.rotation);
            // The shape's inertia turned into the body's axes (diagonal kept), moved by the
            // parallel axis theorem.
            let local = Vec3::new(
                (r.x_axis * r.x_axis * unit).element_sum(),
                (r.y_axis * r.y_axis * unit).element_sum(),
                (r.z_axis * r.z_axis * unit).element_sum(),
            );
            let d = iso.position;
            inertia += local * density + m * Vec3::new(d.y * d.y + d.z * d.z, d.x * d.x + d.z * d.z, d.x * d.x + d.y * d.y);
            mass += m;
        }
        (mass, inertia)
    }
}

#[derive(Clone, Copy, Debug, Reflect)]
#[reflect(name = "mira.JointKind")]
pub enum JointKind {
    /// The anchors held together; free to turn any way.
    Ball,
    /// The anchors held together, turning only about `axis` (in each body's own space), within
    /// `limits` (radians) if given.
    Hinge { axis_a: Vec3, axis_b: Vec3, limits: Option<(f32, f32)> },
    /// The anchors kept between `min` and `max` apart: a rod when equal, a rope when min is 0.
    Distance { min: f32, max: f32 },
    /// Welded: the anchors held together and the relative orientation kept.
    Fixed,
    /// A shoulder or a hip: the anchors held together, `axis_b` (in b's own space) kept within
    /// `swing` radians of `axis_a` (in a's), and b turned about it no further than `twist`
    /// (radians, least and most) from how it is when the two bodies are turned alike. With a
    /// cone about a's axis and b's axis down the limb, b swings as it likes inside the cone.
    Socket { axis_a: Vec3, axis_b: Vec3, swing: f32, twist: (f32, f32) },
}

/// Turns a joint's second body toward a turn relative to its first, as a muscle does: put it
/// beside a [`Joint`]. With no quickness it only holds the joint still, as stiffness does.
///
/// A joint with one, even one of no strength, also starts each step pushing as it ended the
/// last, which is steadier for what bears a weight or lies at rest on its joints, as a ragdoll
/// does. One without starts each step afresh, so that a scene saved and loaded again goes on
/// exactly as it would have.
#[derive(Clone, Copy, Debug, PartialEq, Reflect)]
#[reflect(name = "mira.JointMotor", default)]
pub struct JointMotor {
    /// How b is to be turned in a's own space: none, to be turned as a is.
    pub target: Quat,
    /// The most it can turn with, in newton-metres; nought for none.
    pub strength: f32,
    /// How fast it closes what lies between, each second: 10 takes a tenth of a second.
    pub quickness: f32,
}

impl Component for JointMotor {}

impl Default for JointMotor {
    fn default() -> Self {
        Self { target: Quat::IDENTITY, strength: 0.0, quickness: 0.0 }
    }
}

impl JointMotor {
    /// As a step takes it: a turn that is one, and numbers in reason.
    fn within_reason(&self) -> Option<Self> {
        let number = |value: f32, most: f32| if value.is_finite() { value.clamp(0.0, most) } else { 0.0 };
        let strength = number(self.strength, 1e7);
        let length = self.target.length();
        let target = if length.is_finite() && length > 1e-6 { self.target / length } else { Quat::IDENTITY };
        (strength > 0.0).then_some(Self { target, strength, quickness: number(self.quickness, 200.0) })
    }
}

/// Joins two bodies (or a body to the world, with `b` none). Anchors are in each body's own
/// space; with no `b`, `anchor_b` is a point in the world. Two bodies joined to each other do
/// not collide with each other, and sleep and wake together.
#[derive(Clone, Copy, Debug, Reflect)]
#[reflect(name = "mira.Joint")]
pub struct Joint {
    pub a: Entity,
    pub b: Option<Entity>,
    pub anchor_a: Vec3,
    pub anchor_b: Vec3,
    pub kind: JointKind,
}

impl Component for Joint {}

/// A contact this step, for sounds, splashes and game logic.
#[derive(Clone, Copy, Debug)]
pub struct ContactReport {
    pub a: Entity,
    pub b: Entity,
    pub point: Vec3,
    /// From `a` toward `b`.
    pub normal: Vec3,
    /// Newton-seconds pushed apart this step.
    pub impulse: f32,
}

/// How the physics steps: gravity and the solver's passes. The one place they are kept, read
/// and set by name (`mira.PhysicsSettings`) by an agent, a script, a scene, the engine app's
/// world settings, and the game's own code alike. Values past reason are taken as far as
/// reason goes when a step reads them.
#[derive(Clone, Copy, Debug, PartialEq, Reflect)]
#[reflect(name = "mira.PhysicsSettings", default)]
pub struct PhysicsSettings {
    /// Metres a second, each second. At most 10,000 is taken; what is no number is not.
    pub gravity: Vec3,
    /// Solver passes each step, 1 to 64; more make stacks stiffer.
    pub iterations: usize,
}

impl Default for PhysicsSettings {
    fn default() -> Self {
        Self { gravity: Vec3::new(0.0, -9.81, 0.0), iterations: 12 }
    }
}

/// How fast what is found inside another is pushed out of it, at most, in metres a second: one
/// put deep in the ground comes up out of it, and is not thrown.
pub const MOST_PUSH_OUT: f32 = 5.0;

/// The most solver passes a step makes.
pub const MOST_ITERATIONS: usize = 64;
/// The strongest gravity taken, in metres a second each second: past it, steps can't hold
/// bodies together, and what is worked out comes to no number.
pub const MOST_GRAVITY: f32 = 10_000.0;

impl PhysicsSettings {
    /// As a step takes them: gravity a number and at most [`MOST_GRAVITY`] (the default's,
    /// if no number), passes 1 to [`MOST_ITERATIONS`].
    pub fn within_reason(&self) -> Self {
        // Scaled by its biggest part before it is measured: the length of a vector of 1e30 is
        // a number, but not its square.
        let longest = self.gravity.abs().max_element();
        let gravity = match self.gravity.is_finite() {
            true if longest > MOST_GRAVITY => (self.gravity / longest).normalize() * MOST_GRAVITY,
            true => self.gravity.clamp_length_max(MOST_GRAVITY),
            false => Self::default().gravity,
        };
        Self { gravity, iterations: self.iterations.clamp(1, MOST_ITERATIONS) }
    }

    /// The settings a world has, or the defaults where it has none.
    pub(crate) fn of(settings: Option<&PhysicsSettings>) -> Self {
        settings.copied().unwrap_or_default().within_reason()
    }
}

/// Settings, and what the last step found: contacts, sensor overlaps, and every collider, for
/// queries.
#[derive(Default)]
pub struct PhysicsWorld {
    pub contacts: Vec<ContactReport>,
    pub sensor_overlaps: Vec<(Entity, Entity)>,
    pub(crate) colliders: Vec<ColliderRecord>,
    cache: HashMap<(Entity, Entity, u32), Vec<CachedPoint>>,
    /// Each weld's relative orientation when it was first seen, which it keeps.
    weld_rest: HashMap<Entity, Quat>,
    /// What each joint pushed with last step, which this one starts from.
    joint_cache: HashMap<Entity, JointWarm>,
    /// What last step had to rest on: when it changes (a floor despawned, gravity turned),
    /// what sleeps wakes to find out whether it still rests. None before the first step, so that
    /// what is put down asleep stays asleep.
    last_world: Option<(usize, Vec3)>,
    /// How many times the solver has stepped.
    steps: u64,
}

impl PhysicsWorld {
    /// How many times the solver has stepped this world: none while a take only plays back.
    pub fn steps(&self) -> u64 {
        self.steps
    }
}

// ---- Restart checkpoints (`take::checkpoint`): the solver's own state, read and put back
// whole, so that a run restored from one goes on as the run it was taken from.

/// What a body keeps from one step to the next that its public fields don't show.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct BodySolverState {
    pub last_position: Option<Vec3>,
    pub force: Vec3,
    pub torque: Vec3,
    pub impulse: Vec3,
    pub angular_impulse: Vec3,
    pub idle: f32,
    pub sleeping: bool,
    pub slept_at: Option<(Vec3, Quat)>,
}

impl RigidBody {
    pub(crate) fn solver_state(&self) -> BodySolverState {
        let Self { last_position, force, torque, impulse, angular_impulse, idle, sleeping, slept_at, .. } = *self;
        BodySolverState { last_position, force, torque, impulse, angular_impulse, idle, sleeping, slept_at }
    }

    pub(crate) fn set_solver_state(&mut self, state: BodySolverState) {
        let BodySolverState { last_position, force, torque, impulse, angular_impulse, idle, sleeping, slept_at } = state;
        (self.last_position, self.force, self.torque, self.impulse, self.angular_impulse) = (last_position, force, torque, impulse, angular_impulse);
        (self.idle, self.sleeping, self.slept_at) = (idle, sleeping, slept_at);
    }
}

/// A contact's warm start: the pair and which of their shapes, and each point's `local`, normal
/// impulse and two tangent impulses.
pub(crate) type WarmContact = ((Entity, Entity, u32), Vec<[f32; 6]>);

/// What the solver starts its next step from, sorted so that it reads the same however its maps
/// are laid out: each contact's points (`local`, normal impulse, two tangent impulses), each
/// weld's rest, each warmed joint's impulses (point, angular, three limits, motor), and what the
/// last step had to rest on.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct WarmStarts {
    pub contacts: Vec<WarmContact>,
    pub welds: Vec<(Entity, Quat)>,
    pub joints: Vec<(Entity, [f32; 12])>,
    pub last_world: Option<(usize, Vec3)>,
}

impl PhysicsWorld {
    pub(crate) fn warm_starts(&self) -> WarmStarts {
        let mut contacts: Vec<_> = self
            .cache
            .iter()
            .map(|(key, points)| (*key, points.iter().map(|p| [p.local.x, p.local.y, p.local.z, p.normal, p.tangent[0], p.tangent[1]]).collect()))
            .collect();
        contacts.sort_by_key(|(key, _)| *key);
        let mut welds: Vec<_> = self.weld_rest.iter().map(|(joint, rest)| (*joint, *rest)).collect();
        welds.sort_by_key(|(joint, _)| *joint);
        let mut joints: Vec<_> = self
            .joint_cache
            .iter()
            .map(|(joint, w)| {
                let (p, a, l, m) = (w.point, w.angular, w.limits, w.motor);
                (*joint, [p.x, p.y, p.z, a.x, a.y, a.z, l[0], l[1], l[2], m.x, m.y, m.z])
            })
            .collect();
        joints.sort_by_key(|(joint, _)| *joint);
        WarmStarts { contacts, welds, joints, last_world: self.last_world }
    }

    /// Puts back what [`PhysicsWorld::warm_starts`] read, in place of what this world had.
    pub(crate) fn set_warm_starts(&mut self, warm: &WarmStarts) {
        self.cache = warm
            .contacts
            .iter()
            .map(|(key, points)| (*key, points.iter().map(|p| CachedPoint { local: Vec3::new(p[0], p[1], p[2]), normal: p[3], tangent: [p[4], p[5]] }).collect()))
            .collect();
        self.weld_rest = warm.welds.iter().copied().collect();
        self.joint_cache = warm
            .joints
            .iter()
            .map(|(joint, f)| {
                let warm = JointWarm { point: Vec3::new(f[0], f[1], f[2]), angular: Vec3::new(f[3], f[4], f[5]), limits: [f[6], f[7], f[8]], motor: Vec3::new(f[9], f[10], f[11]) };
                (*joint, warm)
            })
            .collect();
        self.last_world = warm.last_world;
    }
}

// ---- End of restart checkpoint state.

/// One collider as the last step saw it: its shape, where it was and what it is like.
#[derive(Clone, Debug)]
pub struct ColliderRecord {
    pub entity: Entity,
    pub shape: Shape,
    pub iso: Iso,
    pub aabb: Aabb,
    pub body: Option<usize>,
    pub friction: f32,
    pub restitution: f32,
    pub sensor: bool,
    pub layers: u32,
    pub mask: u32,
    /// Which of its entity's shapes.
    pub part: u32,
}

#[derive(Clone, Copy, Debug)]
struct CachedPoint {
    local: Vec3,
    normal: f32,
    tangent: [f32; 2],
}

struct Body {
    kind: BodyKind,
    position: Vec3,
    rotation: Quat,
    v: Vec3,
    w: Vec3,
    inv_mass: f32,
    inv_inertia: Mat3,
    sleeping: bool,
    follows: bool,
    /// What gravity would have given it this step, had it been awake: given it if it is woken.
    held: Vec3,
    /// Whether it turns, and how far it is moved besides its velocity, to hold its joints.
    turns: bool,
    shift: Vec3,
    /// How long it has been still.
    idle: f32,
    /// Where a kinematic body is to end the tick, exactly.
    goal: Option<(Vec3, Quat)>,
    /// Woken this step by a kinematic body moving against it.
    stirred: bool,
}

impl Body {
    fn is_static(&self) -> bool {
        self.inv_mass == 0.0
    }

    /// Woken in the middle of a step. Before its contacts are found, it falls as one awake
    /// would (`falls`); once they have been found without it (a sleeper's contacts with what is
    /// still are not looked for), it is given no gravity this step, which nothing would hold up.
    fn rouse(&mut self, falls: bool) {
        if self.sleeping {
            self.sleeping = false;
            if falls {
                self.v += self.held;
            }
        }
    }
}

/// The name of the event native plugins read to learn of contacts (`MiraContact` in mira.h).
pub const CONTACT_EVENT: &str = "mira.Contact";

/// Publishes each step's contacts as events, so plugins in any language can react to them.
fn publish_contacts(world: Res<PhysicsWorld>, mut events: ResMut<crate::plugin::PluginEvents>) {
    let Some(id) = events.id(CONTACT_EVENT) else {
        return;
    };
    for contact in &world.contacts {
        // Laid out as `MiraContact`: two entities, a point, a normal, an impulse, padding.
        let mut bytes = [0u8; 48];
        bytes[0..8].copy_from_slice(&contact.a.to_bits().to_ne_bytes());
        bytes[8..16].copy_from_slice(&contact.b.to_bits().to_ne_bytes());
        let floats = contact
            .point
            .to_array()
            .into_iter()
            .chain(contact.normal.to_array())
            .chain([contact.impulse]);
        for (i, value) in floats.enumerate() {
            bytes[16 + i * 4..20 + i * 4].copy_from_slice(&value.to_ne_bytes());
        }
        events.send(id, &bytes);
    }
}

pub struct PhysicsPlugin;

impl Plugin for PhysicsPlugin {
    fn build(&self, app: &mut App) {
        if let Err(err) = app
            .world
            .resource_mut::<crate::plugin::PluginEvents>()
            .register(CONTACT_EVENT, 48)
        {
            log::error!("{err}");
        }
        app.register_type::<RigidBody>()
            .register_type::<Collider>()
            .register_type::<Joint>()
            .register_type::<JointMotor>()
            .register_type::<KinematicTarget>()
            .register_type::<CharacterController>();
        app.add_plugins(vehicle::VehiclePlugin).add_plugins(walker::WalkerPlugin).add_plugins(crate::land::LandPlugin).add_plugins(crate::grass::GrassPlugin).add_plugins(crate::water::WaterPlugin);
        app.init_resource::<PhysicsDebug>()
            .register_resource_type::<PhysicsDebug>()
            .init_resource::<PhysicsSettings>()
            .register_resource_type::<PhysicsSettings>();
        app.init_resource::<PhysicsWorld>()
            .reset_on_restart::<PhysicsWorld>()
            .add_systems(
                Stage::FixedUpdate,
                (wind::blow, vehicle::drive, crate::water::bear, step.in_set(STEP).after(TARGETS).run_if(crate::ecs::not(crate::ecs::resource_exists::<crate::take::Playback>)), publish_contacts, walker::think, query::move_characters, walker::walk, fluid::step_water, fluid::step_particles),
            )
            .add_systems(Stage::PostUpdate, (fluid::update_fluid_meshes, debug::draw));
        app.register_type::<Wind>().register_type::<WindZone>().init_resource::<Air>();
        app.add_feature(crate::feature::Feature::new("Wind", "The day's wind, which flags, ropes, smoke and dust all go with: how fast, which way, how gusty. With none, the sky's wind blows, or a light breeze.").with(Wind::default()))
            .add_feature(crate::feature::Feature::new("Fan", "Air blown along its forward, four metres of it, over and above the day's wind: a fan, a draught through a door.").with(WindZone::fan()).lifted(1.5));
        // What bends, swings, breaks and burns: each its own plugin, after the step.
        app.add_plugins(soft::SoftPlugin);
    }
}

impl PhysicsWorld {
    /// Every collider as the last step saw it, for what steps after it (ropes and cloth, say).
    pub fn colliders(&self) -> &[ColliderRecord] {
        &self.colliders
    }
}

/// The set the rigid-body step is in, for what steps after it in `Stage::FixedUpdate`.
pub const STEP: &str = "mira.physics.step";

/// The set in `Stage::FixedUpdate` where animation, scripts and the game say where kinematic
/// bodies are to be this tick ([`KinematicTarget`]). The step runs after it.
pub const TARGETS: &str = "mira.physics.targets";

/// Where a kinematic body is to be at the end of this tick, in the world, whatever it hangs
/// under. Written before the step (in [`TARGETS`]); the step moves the body exactly there and
/// gives it the velocity and spin that took it there, so what it pushes is pushed as hard as it
/// was hit, and so that [`RigidBody::release`] lets it go at that speed. A target left as it is
/// holds the body there, still. Dynamic bodies don't read it.
#[derive(Clone, Copy, Debug, PartialEq, Reflect)]
#[reflect(name = "mira.KinematicTarget", default)]
pub struct KinematicTarget {
    pub position: Vec3,
    pub rotation: Quat,
}

impl Component for KinematicTarget {}

impl Default for KinematicTarget {
    fn default() -> Self {
        Self { position: Vec3::ZERO, rotation: Quat::IDENTITY }
    }
}

impl KinematicTarget {
    pub fn at(position: Vec3, rotation: Quat) -> Self {
        Self { position, rotation }
    }
}

impl RigidBody {
    /// Its mass in kilograms with this collider, as a step works it out.
    pub fn mass_with(&self, collider: &Collider) -> f32 {
        if self.mass > 0.0 { self.mass } else { collider.mass_properties(self.density).0 }
    }
}

/// Constraint rows for one contact point.
struct ContactPoint {
    ra: Vec3,
    rb: Vec3,
    normal_mass: f32,
    tangent_mass: [f32; 2],
    target: f32,
    normal_impulse: f32,
    tangent_impulse: [f32; 2],
    local: Vec3,
    world: Vec3,
}

struct ContactConstraint {
    a: Option<usize>,
    b: Option<usize>,
    normal: Vec3,
    tangents: [Vec3; 2],
    friction: f32,
    points: Vec<ContactPoint>,
    key: (Entity, Entity, u32),
    entities: (Entity, Entity),
}

#[allow(clippy::type_complexity)]
#[allow(clippy::too_many_arguments)]
fn step(
    fixed: Res<FixedTime>,
    settings: Option<Res<PhysicsSettings>>,
    mut world: ResMut<PhysicsWorld>,
    placed: Placed,
    mut bodies: Query<(Entity, &mut Transform, &mut RigidBody, &Collider, Option<&Parent>, Option<&KinematicTarget>)>,
    statics: Query<(Entity, &Transform, &GlobalTransform, Option<&Parent>, &Collider), Without<RigidBody>>,
    grown: Query<(Entity, &Grown)>,
    joints: Query<(Entity, &Joint, Option<&JointMotor>)>,
) {
    world.steps += 1;
    let dt = fixed.timestep_secs();
    let settings = PhysicsSettings::of(settings.as_deref());
    let gravity = settings.gravity;
    // Fewer things to rest on, or gravity another way: everything asleep wakes and looks.
    let statics_now = statics.iter().count() + grown.iter().count();
    let changed_under = world.last_world.is_some_and(|(had, pulled)| statics_now < had || gravity != pulled);
    world.last_world = Some((statics_now, gravity));

    // ---- Gather.
    let mut list: Vec<Body> = Vec::new();
    let mut index: HashMap<Entity, usize> = HashMap::new();
    let mut records: Vec<ColliderRecord> = Vec::new();
    // The space each body's `Transform` is in, to write back to.
    let mut spaces: Vec<Within> = Vec::new();
    for (entity, mut transform, mut body, collider, parent, target) in &mut bodies {
        // A rotation that is not one (all zeros, or scaled) is made one.
        let length = transform.rotation.length();
        if !(length.is_finite() && (length - 1.0).abs() < 1e-3) {
            transform.rotation = if length.is_finite() && length > 1e-6 { transform.rotation / length } else { Quat::IDENTITY };
        }
        // Asleep, and given a velocity or moved by the game, or with the world changed under
        // it: awake.
        if body.sleeping {
            let moved = body.slept_at.is_some_and(|(at, facing)| {
                // Turned by a sixth of a degree or more: the angle between a turn and itself can come
                // to more than nothing where its length is not quite one.
                at.distance_squared(transform.translation) > 1e-8 || facing.dot(transform.rotation).abs() < 0.999_999
            });
            if changed_under || moved || body.linear_velocity != Vec3::ZERO || body.angular_velocity != Vec3::ZERO {
                body.wake();
            }
        }
        let (mass, inertia) = if body.mass > 0.0 {
            let (m0, i0) = collider.mass_properties(1.0);
            let scale = if m0 > 0.0 { body.mass / m0 } else { 0.0 };
            (body.mass, i0 * scale)
        } else {
            collider.mass_properties(body.density)
        };
        let dynamic = body.kind == BodyKind::Dynamic && mass > 0.0;
        let inv_mass = if dynamic { 1.0 / mass } else { 0.0 };
        let inv_inertia_local = if dynamic && !body.lock_rotation { inertia.max(Vec3::splat(1e-6)).recip() } else { Vec3::ZERO };
        let mut v = body.linear_velocity;
        let mut w = body.angular_velocity;
        if dynamic && !body.sleeping {
            v += (gravity * body.gravity_scale + body.force * inv_mass) * dt + body.impulse * inv_mass;
            let turns = Mat3::from_quat(transform.rotation);
            w += turns * (inv_inertia_local * (transform.rotation.inverse() * (body.torque * dt + body.angular_impulse)));
            v *= (1.0 - body.linear_damping * dt).max(0.0);
            w *= (1.0 - body.angular_damping * dt).max(0.0);
        }
        body.force = Vec3::ZERO;
        body.torque = Vec3::ZERO;
        body.impulse = Vec3::ZERO;
        body.angular_impulse = Vec3::ZERO;
        let targeted = target.filter(|_| body.kind == BodyKind::Kinematic);
        let follows = body.kind == BodyKind::Kinematic && body.follows_transform && targeted.is_none();
        // Wherever it hangs, it moves in the world; and nowhere until where that is is known.
        let Some(within) = Within::of(parent, &placed) else { continue };
        let (at, turn) = (within.out(transform.translation), within.turn_out(transform.rotation));
        let mut goal = None;
        if let Some(target) = targeted {
            // Exactly there by the end of the tick, at the speed and spin that take it there.
            let rotation = target.rotation.normalize();
            let rotation = if rotation.is_finite() { rotation } else { turn };
            let position = if target.position.is_finite() { target.position } else { at };
            let mut turning = rotation * turn.inverse();
            if turning.w < 0.0 {
                turning = -turning;
            }
            v = (position - at) / dt;
            w = if body.lock_rotation { Vec3::ZERO } else { turning.to_scaled_axis() / dt };
            body.linear_velocity = v;
            body.angular_velocity = w;
            body.last_position = None;
            goal = Some((position, if body.lock_rotation { turn } else { rotation }));
        }
        if follows {
            // Smoothed, as the game may move it once for several steps (or several for one).
            let measured = body.last_position.map_or(Vec3::ZERO, |last| (at - last) / dt);
            let measured = if measured.length() > 30.0 { Vec3::ZERO } else { measured };
            v = body.linear_velocity * 0.5 + measured * 0.5;
            body.linear_velocity = v;
            body.last_position = Some(at);
            w = Vec3::ZERO;
        }
        let i = list.len();
        index.insert(entity, i);
        spaces.push(within);
        let r = Mat3::from_quat(turn);
        list.push(Body {
            kind: body.kind,
            position: at,
            rotation: turn,
            v,
            w,
            inv_mass,
            inv_inertia: r * Mat3::from_diagonal(inv_inertia_local) * r.transpose(),
            sleeping: body.sleeping && body.kind == BodyKind::Dynamic,
            follows,
            held: if dynamic && body.sleeping { gravity * body.gravity_scale * dt } else { Vec3::ZERO },
            turns: !body.lock_rotation,
            shift: Vec3::ZERO,
            idle: body.idle,
            goal,
            stirred: false,
        });
        let base = Iso::new(at, turn);
        push_records(&mut records, entity, collider, &base, Some(i), v, dt);
    }
    for (entity, transform, global, parent, collider) in &statics {
        let base = if parent.is_some() {
            let (_, rotation, translation) = global.0.to_scale_rotation_translation();
            Iso::new(translation, rotation)
        } else {
            Iso::new(transform.translation, transform.rotation)
        };
        push_records(&mut records, entity, collider, &base, None, Vec3::ZERO, dt);
    }
    for (entity, Grown { collider, at }) in &grown {
        push_records(&mut records, entity, collider, &Iso::new(*at, Quat::IDENTITY), None, Vec3::ZERO, dt);
    }

    // Bodies joined to each other are one thing: what wakes one wakes the rest, and they don't
    // collide.
    let mut joined: Vec<(usize, usize)> = Vec::new();
    for (_, joint, _) in &joints {
        if let (Some(&a), Some(&b)) = (index.get(&joint.a), joint.b.and_then(|b| index.get(&b))) {
            joined.push((a, b));
        }
    }
    let unjoined: std::collections::HashSet<(Entity, Entity)> = joints
        .iter()
        .filter_map(|(_, joint, _)| joint.b.map(|b| if joint.a < b { (joint.a, b) } else { (b, joint.a) }))
        .collect();
    wake_together(&mut list, &joined, true);

    // ---- Broad phase: sweep and prune along X.
    let mut order: Vec<usize> = (0..records.len()).collect();
    order.sort_by(|&a, &b| records[a].aabb.min.x.total_cmp(&records[b].aabb.min.x));
    let mut pairs = Vec::new();
    // Half spaces and worked-out ground span everything; keep them out of the sweep.
    let (planes, sweep): (Vec<usize>, Vec<usize>) = order.into_iter().partition(|&i| records[i].shape.is_endless());
    for (k, &i) in sweep.iter().enumerate() {
        for &j in &sweep[k + 1..] {
            if records[j].aabb.min.x > records[i].aabb.max.x {
                break;
            }
            if records[i].aabb.overlaps(&records[j].aabb) {
                pairs.push((i, j));
            }
        }
        for &p in &planes {
            pairs.push((i, p));
        }
    }

    // ---- Narrow phase.
    world.sensor_overlaps.clear();
    let mut manifolds: Vec<(usize, usize, Manifold)> = Vec::new();
    let mut scratch = Vec::new();
    for (i, j) in pairs {
        let (ra, rb) = (&records[i], &records[j]);
        if ra.entity == rb.entity || (ra.body.is_none() && rb.body.is_none()) {
            continue;
        }
        if ra.layers & rb.mask == 0 || rb.layers & ra.mask == 0 {
            continue;
        }
        if !unjoined.is_empty() && unjoined.contains(&if ra.entity < rb.entity { (ra.entity, rb.entity) } else { (rb.entity, ra.entity) }) {
            continue;
        }
        // Static: no body, or a dynamic one with no mass. Resting: static, asleep, or a
        // kinematic body standing still.
        let fixed = |r: &ColliderRecord| r.body.is_none_or(|b| list[b].is_static() && list[b].kind == BodyKind::Dynamic);
        let resting = |r: &ColliderRecord| {
            r.body.is_none_or(|b| {
                let x = &list[b];
                x.sleeping || (x.kind == BodyKind::Dynamic && x.is_static()) || (x.kind == BodyKind::Kinematic && x.v == Vec3::ZERO && x.w == Vec3::ZERO)
            })
        };
        let (static_a, static_b, asleep_a, asleep_b) = (fixed(ra), fixed(rb), resting(ra), resting(rb));
        if (static_a && static_b) || (asleep_a && asleep_b && !ra.sensor && !rb.sensor) {
            continue;
        }
        // Only something that can be pushed makes a contact worth solving: a kinematic body
        // passes through statics and other kinematics (though sensors still notice it).
        let pushable = |r: &ColliderRecord| r.body.is_some_and(|b| list[b].inv_mass > 0.0);
        if !pushable(ra) && !pushable(rb) && !ra.sensor && !rb.sensor {
            continue;
        }
        scratch.clear();
        collide::contact(&ra.shape, &ra.iso, &rb.shape, &rb.iso, &mut scratch);
        if scratch.is_empty() {
            continue;
        }
        if ra.sensor || rb.sensor {
            if scratch.iter().any(|m| m.points.iter().any(|p| p.1 > 0.0)) {
                let (s, o) = if ra.sensor { (ra.entity, rb.entity) } else { (rb.entity, ra.entity) };
                world.sensor_overlaps.push((s, o));
            }
            continue;
        }
        for m in scratch.drain(..) {
            manifolds.push((i, j, m));
        }
    }

    // A sleeping body touched by a moving one wakes: moving of itself, not by the pull of this
    // step's gravity, or what rests awake on a sleeper wakes it.
    let moving = |b: &Body| if b.kind == BodyKind::Dynamic && b.inv_mass > 0.0 { b.v - gravity * dt } else { b.v };
    for (i, j, _) in &manifolds {
        let (bi, bj) = (records[*i].body, records[*j].body);
        for (x, y) in [(bi, bj), (bj, bi)] {
            if let (Some(x), Some(y)) = (x, y) {
                if list[x].sleeping && !list[y].sleeping && (moving(&list[y]).length() + list[y].w.length()) > 0.05 {
                    list[x].rouse(false);
                    // A kinematic body moving under or against it (a platform, a lift, a door)
                    // keeps it awake, though this step gives it nothing to hold it by: it has
                    // no weight on what carries it until the next.
                    list[x].stirred |= list[y].kind == BodyKind::Kinematic;
                }
            }
        }
    }

    // ---- Prepare contacts, warm started from last step's impulses.
    let mut constraints: Vec<ContactConstraint> = Vec::with_capacity(manifolds.len());
    let mut new_cache: HashMap<(Entity, Entity, u32), Vec<CachedPoint>> = HashMap::new();
    for (i, j, m) in manifolds {
        let (ra, rb) = (&records[i], &records[j]);
        let (a, b) = (ra.body, rb.body);
        let key = (ra.entity, rb.entity, ra.part * 1024 + rb.part);
        let cached = world.cache.get(&key);
        let n = m.normal;
        let t1 = if n.x.abs() < 0.57 { n.cross(Vec3::X) } else { n.cross(Vec3::Y) }.normalize();
        let t2 = n.cross(t1);
        let friction = (ra.friction * rb.friction).sqrt();
        let restitution = ra.restitution.max(rb.restitution);
        let mut points = Vec::with_capacity(m.points.len());
        for (p, depth) in m.points {
            let (pa, qa) = a.map_or((p, Quat::IDENTITY), |a| (list[a].position, list[a].rotation));
            let pb = b.map_or(p, |b| list[b].position);
            let (ra_v, rb_v) = (p - pa, p - pb);
            let velocity_at = |body: Option<usize>, r: Vec3| body.map_or(Vec3::ZERO, |b| list[b].v + list[b].w.cross(r));
            let vn = (velocity_at(b, rb_v) - velocity_at(a, ra_v)).dot(n);
            let mass_along = |dir: Vec3| {
                let term = |body: Option<usize>, r: Vec3| {
                    body.map_or(0.0, |b| list[b].inv_mass + (list[b].inv_inertia * r.cross(dir)).cross(r).dot(dir))
                };
                let k = term(a, ra_v) + term(b, rb_v);
                if k > 0.0 { 1.0 / k } else { 0.0 }
            };
            // Push apart what overlaps, a little at a time; let what's apart approach.
            let mut target = if depth > 0.005 { (0.2 / dt * (depth - 0.005)).min(MOST_PUSH_OUT) } else if depth < 0.0 { depth / dt } else { 0.0 };
            if vn < -1.0 {
                target = target.max(-restitution * vn);
            }
            let local = qa.inverse() * (p - pa);
            let warm = cached
                .and_then(|c| c.iter().find(|c| c.local.distance(local) < 0.05))
                .copied()
                .unwrap_or(CachedPoint { local, normal: 0.0, tangent: [0.0; 2] });
            points.push(ContactPoint {
                ra: ra_v,
                rb: rb_v,
                normal_mass: mass_along(n),
                tangent_mass: [mass_along(t1), mass_along(t2)],
                target,
                normal_impulse: warm.normal * 0.9,
                tangent_impulse: [warm.tangent[0] * 0.9, warm.tangent[1] * 0.9],
                local,
                world: p,
            });
        }
        constraints.push(ContactConstraint { a, b, normal: n, tangents: [t1, t2], friction, points, key, entities: (ra.entity, rb.entity) });
    }
    for c in &constraints {
        for p in &c.points {
            let impulse = c.normal * p.normal_impulse + c.tangents[0] * p.tangent_impulse[0] + c.tangents[1] * p.tangent_impulse[1];
            apply(&mut list, c.a, -impulse, p.ra);
            apply(&mut list, c.b, impulse, p.rb);
        }
    }

    // ---- Joints. One to the world keeps its body awake; two bodies asleep together are left.
    wake_together(&mut list, &joined, false);
    let rests = &mut world.weld_rest;
    rests.retain(|joint, _| joints.get(*joint).is_some());
    for (_, joint, _) in &joints {
        if let (Some(&a), None) = (index.get(&joint.a), joint.b) {
            list[a].rouse(false);
        }
    }
    let mut joint_rows: Vec<JointRow> = joints
        .iter()
        .filter_map(|(entity, j, motor)| JointRow::new(j, motor, entity, rests, &index, &list, dt))
        .filter(|row| !row.a.is_some_and(|a| list[a].sleeping) || !row.b.is_some_and(|b| list[b].sleeping))
        .collect();
    // Those with motors are warm started, as contacts are: what bears a weight, or lies at rest,
    // holds it from the first pass, and the same way each step.
    for row in &mut joint_rows {
        if let Some(warm) = world.joint_cache.get(&row.entity) {
            row.warm(warm, &mut list);
        }
    }

    // ---- Solve.
    for _ in 0..settings.iterations {
        for row in &mut joint_rows {
            row.solve(&mut list);
        }
        for c in &mut constraints {
            for p in &mut c.points {
                let rel = |list: &[Body]| {
                    let va = c.a.map_or(Vec3::ZERO, |a| list[a].v + list[a].w.cross(p.ra));
                    let vb = c.b.map_or(Vec3::ZERO, |b| list[b].v + list[b].w.cross(p.rb));
                    vb - va
                };
                // Friction first, bounded by last pass's normal impulse.
                for k in 0..2 {
                    let t = c.tangents[k];
                    let vt = rel(&list).dot(t);
                    let limit = c.friction * p.normal_impulse;
                    let new = (p.tangent_impulse[k] - vt * p.tangent_mass[k]).clamp(-limit, limit);
                    let delta = new - p.tangent_impulse[k];
                    p.tangent_impulse[k] = new;
                    apply(&mut list, c.a, -t * delta, p.ra);
                    apply(&mut list, c.b, t * delta, p.rb);
                }
                let vn = rel(&list).dot(c.normal);
                let new = (p.normal_impulse - (vn - p.target) * p.normal_mass).max(0.0);
                let delta = new - p.normal_impulse;
                p.normal_impulse = new;
                apply(&mut list, c.a, -c.normal * delta, p.ra);
                apply(&mut list, c.b, c.normal * delta, p.rb);
            }
        }
    }

    // ---- Remember impulses; report contacts.
    world.joint_cache = joint_rows.iter().filter(|row| row.warmed).map(|row| (row.entity, row.kept())).collect();
    world.contacts.clear();
    for c in &constraints {
        let mut total = 0.0;
        let mut point = Vec3::ZERO;
        // Two things may touch in more ways than one: on a slope and the level beside it.
        new_cache.entry(c.key).or_default().extend(c.points.iter().map(|p| {
            total += p.normal_impulse;
            point += p.world;
            CachedPoint { local: p.local, normal: p.normal_impulse, tangent: p.tangent_impulse }
        }));
        if !c.points.is_empty() {
            world.contacts.push(ContactReport {
                a: c.entities.0,
                b: c.entities.1,
                point: point / c.points.len() as f32,
                normal: c.normal,
                impulse: total,
            });
        }
    }
    world.cache = new_cache;

    // What a step's passes could not quite hold together is put together where it ends.
    hold_joints(&mut list, &joint_rows, dt);
    // What has been still long enough may sleep; what is joined, only all together.
    let mut ready: Vec<bool> = list.iter().map(|b| b.v.length() < 0.06 && b.w.length() < 0.08 && b.idle + dt > 0.6).collect();
    for _ in 0..=joined.len() {
        let mut changed = false;
        for &(a, b) in &joined {
            if ready[a] != ready[b] {
                (ready[a], ready[b], changed) = (false, false, true);
            }
        }
        if !changed {
            break;
        }
    }

    let mut in_joint = vec![false; list.len()];
    for &(a, b) in &joined {
        (in_joint[a], in_joint[b]) = (true, true);
    }

    // ---- Integrate positions and write back.
    for (entity, mut transform, mut body, ..) in &mut bodies {
        let Some(&i) = index.get(&entity) else { continue };
        let b = &list[i];
        let within = spaces[i];
        if b.sleeping {
            body.sleeping = true;
            continue;
        }
        // Woken this step with what it is joined to: awake, until all of them may sleep. (One
        // woken only by a touch it hardly felt sleeps on, as it would have.)
        if body.sleeping && in_joint[i] {
            (body.sleeping, body.slept_at) = (false, None);
        }
        // Woken by something animated moving against it: awake, and still for no time yet.
        if body.sleeping && b.stirred {
            (body.sleeping, body.slept_at, body.idle) = (false, None, 0.0);
        }
        let moving = (b.kind == BodyKind::Kinematic && !b.follows) || b.inv_mass > 0.0;
        if !moving {
            continue;
        }
        // Moved in the world, and written back in the space it hangs in.
        let (mut at, mut turn) = (b.position + (b.v * dt + b.shift), b.rotation);
        if b.w.length_squared() > 1e-12 && !body.lock_rotation {
            let spin = Quat::from_scaled_axis(b.w * dt);
            turn = (spin * turn).normalize();
        }
        if let Some(goal) = b.goal {
            (at, turn) = goal;
        }
        transform.translation = within.back(at);
        transform.rotation = within.turn_back(turn);
        if b.kind == BodyKind::Dynamic {
            body.linear_velocity = b.v;
            body.angular_velocity = if body.lock_rotation { Vec3::ZERO } else { b.w };
            // Sleep when it has been still a while.
            if b.v.length() < 0.06 && b.w.length() < 0.08 {
                body.idle += dt;
                if body.idle > 0.6 && ready[i] {
                    body.sleeping = true;
                    body.linear_velocity = Vec3::ZERO;
                    body.angular_velocity = Vec3::ZERO;
                    body.slept_at = Some((transform.translation, transform.rotation));
                }
            } else {
                body.idle = 0.0;
                body.sleeping = false;
            }
        }
    }

    // Keep the colliders (where they now are) for queries.
    for r in &mut records {
        if let Some(b) = r.body {
            let body = &list[b];
            let moved = if (body.kind == BodyKind::Kinematic && !body.follows) || body.inv_mass > 0.0 { body.v * dt + body.shift } else { Vec3::ZERO };
            r.iso.position += moved;
            r.aabb = r.shape.aabb(&r.iso);
        }
    }
    world.colliders = records;
}

fn push_records(records: &mut Vec<ColliderRecord>, entity: Entity, collider: &Collider, base: &Iso, body: Option<usize>, v: Vec3, dt: f32) {
    for (part, (offset, shape)) in collider.shapes.iter().enumerate() {
        let iso = base.mul(offset);
        let mut aabb = shape.aabb(&iso).expand(MARGIN);
        // Reach ahead along the way it's moving, so fast bodies find what they're about to hit.
        let ahead = v * dt;
        aabb = Aabb { min: aabb.min.min(aabb.min + ahead), max: aabb.max.max(aabb.max + ahead) };
        records.push(ColliderRecord {
            entity,
            shape: shape.clone(),
            iso,
            aabb,
            body,
            friction: collider.friction,
            restitution: collider.restitution,
            sensor: collider.sensor,
            layers: collider.layers,
            mask: collider.mask,
            part: part as u32,
        });
    }
}

fn apply(list: &mut [Body], body: Option<usize>, impulse: Vec3, r: Vec3) {
    if let Some(b) = body {
        let b = &mut list[b];
        if b.inv_mass == 0.0 {
            return;
        }
        b.v += impulse * b.inv_mass;
        b.w += b.inv_inertia * r.cross(impulse);
    }
}

/// How far apart a joint's anchors may end a step before they are put back together: more than
/// the passes leave them at rest, so that what lies still is not moved.
const JOINT_SLOP: f32 = 0.02;

/// Where a step leaves a joint's anchors further apart than its passes could close, as one that
/// bears a weight on an impact may, moves its bodies (only, not turning them) so that they are
/// no further apart than [`JOINT_SLOP`], each the more the lighter it is.
fn hold_joints(list: &mut [Body], rows: &[JointRow], dt: f32) {
    let ends = |body: &Body| {
        let turn = if body.turns && body.w.length_squared() > 1e-12 { (Quat::from_scaled_axis(body.w * dt) * body.rotation).normalize() } else { body.rotation };
        (body.position + body.v * dt + body.shift, turn)
    };
    let moves = |body: &Body| if body.sleeping || body.kind != BodyKind::Dynamic { 0.0 } else { body.inv_mass };
    for _ in 0..4 {
        let mut held = true;
        for row in rows.iter().filter(|row| !matches!(row.kind, JointKind::Distance { .. })) {
            let Some(a) = row.a else { continue };
            let (pa, qa) = ends(&list[a]);
            let at_b = match row.b {
                Some(b) => {
                    let (pb, qb) = ends(&list[b]);
                    pb + qb * row.local.1
                }
                None => row.local.1,
            };
            let apart = at_b - (pa + qa * row.local.0);
            let far = apart.length();
            let (wa, wb) = (moves(&list[a]), row.b.map_or(0.0, |b| moves(&list[b])));
            if !far.is_finite() || far <= JOINT_SLOP || wa + wb <= 0.0 {
                continue;
            }
            held = false;
            let close = apart * (1.0 - JOINT_SLOP / far) / (wa + wb);
            list[a].shift += close * wa;
            if let Some(b) = row.b {
                list[b].shift -= close * wb;
            }
        }
        if held {
            break;
        }
    }
}

/// Wakes every body joined, by however many joints, to one that is awake.
fn wake_together(list: &mut [Body], joined: &[(usize, usize)], falls: bool) {
    // Each pass wakes one more joint along every chain; a chain is no longer than its joints.
    for _ in 0..=joined.len() {
        let mut woke = false;
        for &(a, b) in joined {
            if list[a].sleeping != list[b].sleeping {
                list[a].rouse(falls);
                list[b].rouse(falls);
                woke = true;
            }
        }
        if !woke {
            return;
        }
    }
}

fn skew(v: Vec3) -> Mat3 {
    Mat3::from_cols(Vec3::new(0.0, v.z, -v.y), Vec3::new(-v.z, 0.0, v.x), Vec3::new(v.y, -v.x, 0.0))
}

/// What a joint pushed with, in all its rows, to start the next step from.
#[derive(Clone, Copy, Default)]
struct JointWarm {
    point: Vec3,
    angular: Vec3,
    limits: [f32; 3],
    motor: Vec3,
}

/// One joint's rows in the solver.
struct JointRow {
    entity: Entity,
    /// Whether it starts from where it ended last step.
    warmed: bool,
    /// What its anchors, and its turning, have been pushed with this step.
    point_impulse: Vec3,
    angular_impulse: Vec3,
    a: Option<usize>,
    b: Option<usize>,
    ra: Vec3,
    rb: Vec3,
    kind: JointKind,
    /// Positional error to correct, per second.
    bias: Vec3,
    point_mass: Mat3,
    /// For hinges and welds: angular error and axes.
    angular_bias: Vec3,
    hinge_axis: Vec3,
    angular_mass: Mat3,
    distance_dir: Vec3,
    distance_target: Option<f32>,
    /// The anchors as they were given: in each body's own space, b's in the world with no b.
    local: (Vec3, Vec3),
    /// For sockets, the cone; and how far it turns each way, a socket's twist or a hinge's.
    swing: Option<Limit>,
    stops: [Option<Limit>; 2],
    motor: Option<Motor>,
}

/// A turning that one way is held back at an angle: a socket's cone, or the end of its twist.
struct Limit {
    /// Turning b about it, and a the other way, goes further past.
    axis: Vec3,
    /// The fastest it may turn that way, in radians a second: back toward the limit, as much as
    /// it is past it, or up to it, as much as it is short.
    bound: f32,
    mass: f32,
    /// What it has pushed back with, this step.
    impulse: f32,
}

impl Limit {
    fn new(axis: Vec3, past: f32, angular: Mat3, dt: f32) -> Option<Self> {
        // Far inside, nothing could come of it this step.
        if past.is_nan() || past <= -0.4 {
            return None;
        }
        let k = axis.dot(angular * axis);
        let bound = if past > 0.0 { -past * 0.2 / dt } else { -past / dt };
        (k > 1e-12).then_some(Self { axis, bound, mass: 1.0 / k, impulse: 0.0 })
    }

    fn solve(&mut self, dw: Vec3) -> Vec3 {
        let lambda = -(dw.dot(self.axis) - self.bound) * self.mass;
        let new = (self.impulse + lambda).min(0.0);
        let delta = new - self.impulse;
        self.impulse = new;
        self.axis * delta
    }
}

/// A joint's motor, as a step solves it.
struct Motor {
    /// How fast b is to turn against a, and the most it may be pushed with.
    wanted: Vec3,
    most: f32,
    impulse: Vec3,
}

impl JointRow {
    #[allow(clippy::too_many_arguments)]
    fn new(j: &Joint, motor: Option<&JointMotor>, entity: Entity, rests: &mut HashMap<Entity, Quat>, index: &HashMap<Entity, usize>, list: &[Body], dt: f32) -> Option<Self> {
        let a = Some(*index.get(&j.a)?);
        let b = match j.b {
            Some(e) => Some(*index.get(&e)?),
            None => None,
        };
        let (pa, qa) = (list[a?].position, list[a?].rotation);
        let ra = qa * j.anchor_a;
        let (pb, qb) = b.map_or((Vec3::ZERO, Quat::IDENTITY), |b| (list[b].position, list[b].rotation));
        let rb = if b.is_some() { qb * j.anchor_b } else { Vec3::ZERO };
        let world_a = pa + ra;
        let world_b = if b.is_some() { pb + rb } else { j.anchor_b };
        let error = world_b - world_a;
        let inv_i = |body: Option<usize>| body.map_or(Mat3::ZERO, |b| list[b].inv_inertia);
        let inv_m = |body: Option<usize>| body.map_or(0.0, |b| list[b].inv_mass);
        let k = Mat3::from_diagonal(Vec3::splat(inv_m(a) + inv_m(b))) - skew(ra) * inv_i(a) * skew(ra) - skew(rb) * inv_i(b) * skew(rb);
        let point_mass = if k.determinant().abs() > 1e-12 { k.inverse() } else { Mat3::ZERO };
        let angular = inv_i(a) + inv_i(b);
        let angular_mass = if angular.determinant().abs() > 1e-12 { angular.inverse() } else { Mat3::ZERO };
        let mut row = JointRow {
            entity,
            warmed: motor.is_some() && !matches!(j.kind, JointKind::Distance { .. }),
            point_impulse: Vec3::ZERO,
            angular_impulse: Vec3::ZERO,
            a,
            b,
            ra,
            rb,
            kind: j.kind,
            bias: error * (0.2 / dt),
            point_mass,
            angular_bias: Vec3::ZERO,
            hinge_axis: Vec3::ZERO,
            angular_mass,
            distance_dir: Vec3::ZERO,
            distance_target: None,
            local: (j.anchor_a, j.anchor_b),
            swing: None,
            stops: [None, None],
            motor: None,
        };
        if let Some(motor) = motor.and_then(JointMotor::within_reason) {
            // What lies between how b is turned and how it is to be, in the world.
            let mut off = qb * (qa * motor.target).inverse();
            if off.w < 0.0 {
                off = -off;
            }
            let wanted = (-off.to_scaled_axis() * motor.quickness).clamp_length_max(50.0);
            row.motor = wanted.is_finite().then_some(Motor { wanted, most: motor.strength * dt, impulse: Vec3::ZERO });
        }
        match j.kind {
            JointKind::Hinge { axis_a, axis_b, limits } => {
                // An axis that is no direction (zero, or not a number) makes no hinge.
                let (Some(wa), Some(wb)) = ((qa * axis_a).try_normalize(), (qb * axis_b).try_normalize()) else {
                    log::error!("a hinge has an axis that is no direction ({axis_a}, {axis_b}); it holds nothing");
                    return None;
                };
                row.hinge_axis = wa;
                // Turn the axes back into line.
                row.angular_bias = wa.cross(wb) * (0.2 / dt);
                if let Some((lo, hi)) = limits {
                    // The angle about the axis between a direction across it on each body: on
                    // b, the one a's is when b's axis is turned onto a's, so that the two are
                    // across the hinge, and the same, when it is at nought, whatever ways the
                    // axes were given.
                    let across = axis_a.any_orthonormal_vector();
                    let refa = qa * across;
                    let refb = qb * (Quat::from_rotation_arc(axis_a.normalize(), axis_b.normalize()) * across);
                    let angle = wa.dot(refa.cross(refb)).atan2(refa.dot(refb));
                    row.stops = [Limit::new(wa, angle - hi, angular, dt), Limit::new(-wa, lo - angle, angular, dt)];
                }
            }
            JointKind::Fixed => {
                // Kept as it was when the weld was first seen.
                let now = qb * qa.inverse();
                let rest = *rests.entry(entity).or_insert(now);
                let (axis, angle) = (now * rest.inverse()).to_axis_angle();
                let angle = if angle > std::f32::consts::PI { angle - std::f32::consts::TAU } else { angle };
                row.angular_bias = axis * angle * (0.2 / dt);
            }
            JointKind::Distance { min, max } => {
                let d = error.length();
                row.distance_dir = if d > 1e-6 { error / d } else { Vec3::Y };
                row.distance_target = if d > max { Some(d - max) } else if d < min { Some(d - min) } else { None };
            }
            JointKind::Socket { axis_a, axis_b, swing, twist } => {
                let (Some(na), Some(nb)) = (axis_a.try_normalize(), axis_b.try_normalize()) else {
                    log::error!("a socket has an axis that is no direction ({axis_a}, {axis_b}); it holds nothing");
                    return None;
                };
                let (wa, wb) = (qa * na, qb * nb);
                let number = |x: f32, otherwise: f32| if x.is_finite() { x } else { otherwise };
                let swing = number(swing, PI).clamp(0.0, PI);
                let (lo, hi) = (number(twist.0, -PI), number(twist.1, PI));
                let (lo, hi) = (lo.min(hi).max(-PI), hi.max(lo).min(PI));
                // How far b's axis is out from a's, and about what.
                let out = wa.cross(wb);
                if let Some(about) = out.try_normalize() {
                    row.swing = Limit::new(about, out.length().atan2(wa.dot(wb)) - swing, angular, dt);
                }
                // The twist: b's way across its axis, its axis turned back onto a's, against a's.
                let across = na.any_orthonormal_vector();
                let refa = qa * across;
                let refb = Quat::from_rotation_arc(wb, wa) * (qb * (Quat::from_rotation_arc(na, nb) * across));
                let angle = wa.dot(refa.cross(refb)).atan2(refa.dot(refb));
                let about = (wa + wb).normalize_or(wa);
                if hi - lo < TAU - 1e-3 {
                    row.stops = [Limit::new(about, angle - hi, angular, dt), Limit::new(-about, lo - angle, angular, dt)];
                }
            }
            JointKind::Ball => {}
        }
        Some(row)
    }

    /// Pushes as hard as it ended last step, a little less.
    fn warm(&mut self, warm: &JointWarm, list: &mut [Body]) {
        if !self.warmed {
            return;
        }
        const KEPT: f32 = 0.9;
        let (point, mut angular) = (warm.point * KEPT, warm.angular * KEPT);
        (self.point_impulse, self.angular_impulse) = (point, angular);
        let [low, high] = &mut self.stops;
        for (limit, was) in [&mut self.swing, low, high].into_iter().zip(warm.limits) {
            if let Some(limit) = limit {
                limit.impulse = (was * KEPT).min(0.0);
                angular += limit.axis * limit.impulse;
            }
        }
        if let Some(motor) = &mut self.motor {
            motor.impulse = (warm.motor * KEPT).clamp_length_max(motor.most);
            angular += motor.impulse;
        }
        if (point + angular).is_finite() {
            self.push(list, point, angular);
        }
    }

    fn kept(&self) -> JointWarm {
        let limit = |limit: &Option<Limit>| limit.as_ref().map_or(0.0, |limit| limit.impulse);
        JointWarm {
            point: self.point_impulse,
            angular: self.angular_impulse,
            limits: [limit(&self.swing), limit(&self.stops[0]), limit(&self.stops[1])],
            motor: self.motor.as_ref().map_or(Vec3::ZERO, |motor| motor.impulse),
        }
    }

    fn velocity(&self, list: &[Body]) -> (Vec3, Vec3) {
        let va = self.a.map_or(Vec3::ZERO, |a| list[a].v + list[a].w.cross(self.ra));
        let vb = self.b.map_or(Vec3::ZERO, |b| list[b].v + list[b].w.cross(self.rb));
        let wa = self.a.map_or(Vec3::ZERO, |a| list[a].w);
        let wb = self.b.map_or(Vec3::ZERO, |b| list[b].w);
        (vb - va, wb - wa)
    }

    fn push(&self, list: &mut [Body], impulse: Vec3, angular: Vec3) {
        if let Some(a) = self.a {
            let b = &mut list[a];
            b.v -= impulse * b.inv_mass;
            b.w -= b.inv_inertia * (self.ra.cross(impulse) + angular);
        }
        if let Some(bi) = self.b {
            let b = &mut list[bi];
            b.v += impulse * b.inv_mass;
            b.w += b.inv_inertia * (self.rb.cross(impulse) + angular);
        }
    }

    fn solve(&mut self, list: &mut [Body]) {
        match self.kind {
            JointKind::Distance { .. } => {
                let Some(err) = self.distance_target else { return };
                let (dv, _) = self.velocity(list);
                let n = self.distance_dir;
                let k = self.distance_mass(list, n);
                let lambda = -(dv.dot(n) + err * 10.0) * k;
                // A rope only pulls; a strut only pushes.
                let lambda = if err > 0.0 { lambda.min(0.0) } else { lambda.max(0.0) };
                self.push(list, n * lambda, Vec3::ZERO);
            }
            _ => {
                let (dv, dw) = self.velocity(list);
                let impulse = self.point_mass * -(dv + self.bias);
                self.point_impulse += impulse;
                self.push(list, impulse, Vec3::ZERO);
                match self.kind {
                    JointKind::Hinge { .. } => {
                        // Stop any turning off the axis.
                        let (_, dw) = self.velocity(list);
                        let off = dw - self.hinge_axis * dw.dot(self.hinge_axis);
                        let angular = self.angular_mass * -(off + self.angular_bias);
                        self.angular_impulse += angular;
                        self.push(list, Vec3::ZERO, angular);
                    }
                    JointKind::Fixed => {
                        let angular = self.angular_mass * -(dw + self.angular_bias);
                        self.angular_impulse += angular;
                        self.push(list, Vec3::ZERO, angular);
                    }
                    _ => {}
                }
                let mut limits = [self.swing.take(), self.stops[0].take(), self.stops[1].take()];
                for limit in limits.iter_mut().flatten() {
                    let (_, dw) = self.velocity(list);
                    let angular = limit.solve(dw);
                    self.push(list, Vec3::ZERO, angular);
                }
                [self.swing, self.stops[0], self.stops[1]] = limits;
                if let Some(mut motor) = self.motor.take() {
                    let (_, dw) = self.velocity(list);
                    let new = (motor.impulse + self.angular_mass * (motor.wanted - dw)).clamp_length_max(motor.most);
                    self.push(list, Vec3::ZERO, new - motor.impulse);
                    motor.impulse = new;
                    self.motor = Some(motor);
                }
            }
        }
    }

    fn distance_mass(&self, list: &[Body], n: Vec3) -> f32 {
        let term = |body: Option<usize>, r: Vec3| body.map_or(0.0, |b| list[b].inv_mass + (list[b].inv_inertia * r.cross(n)).cross(r).dot(n));
        let k = term(self.a, self.ra) + term(self.b, self.rb);
        if k > 0.0 { 1.0 / k } else { 0.0 }
    }
}
