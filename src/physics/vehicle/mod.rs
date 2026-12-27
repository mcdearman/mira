//! Vehicles on wheels: cars, vans, buses, whatever has axles.
//!
//! Put a [`Vehicle`] on an entity and it is one: it is given a body, a collider and a plain look
//! where it has none of its own, stands on its springs on whatever is solid, and goes where its
//! [`VehicleControls`] say. A [`PlayerDriver`] beside it gives it to the player.
//!
//! Its body is one of the physics' rigid bodies, which looks after its weight and its bumping
//! into things. What is here is everything between it and the ground: a spring at each wheel, the
//! grip of the tyres, the engine and the brakes. Nothing makes one fall over but that: a tyre
//! pulls sideways at the ground, the weight is above it, and past a certain pull the inner wheels
//! come up. [`Vehicle::steadiness`] is a hand on the roof against it.

mod look;
mod shape;
#[cfg(test)]
mod tests;

use glam::{Quat, Vec2, Vec3};

use super::{query, shape::Aabb, BodyKind, Collider, ColliderRecord, Grown, Iso, PhysicsSettings, PhysicsWorld, RigidBody, Shape};
use crate::{
    actions::Actions,
    app::{App, Plugin, Stage},
    ecs::{Component, Entity, Query, Res, World},
    feature::Feature,
    gamepad::{PadAxis, PadButton},
    ground::Grounds,
    input::KeyCode,
    reflect::Reflect,
    render::Color,
    time::FixedTime,
    transform::{Interpolate, Parent, Placing, Transform},
};

/// What springs are made for where nobody has said, in metres a second a second.
const GRAVITY: f32 = 9.81;

/// The most axles one is given.
pub const MOST_AXLES: usize = 8;

/// Two wheels, one either side.
#[derive(Clone, Copy, Debug, PartialEq, Reflect)]
#[reflect(name = "mira.Axle", default)]
pub struct Axle {
    /// How far behind the middle of the weight it is, in metres: a front axle's is below nought.
    pub z: f32,
    /// From the middle of one wheel to the middle of the other.
    pub track: f32,
    pub steers: bool,
    pub drives: bool,
    /// Whether the handbrake holds it.
    pub handbrake: bool,
}

impl Default for Axle {
    fn default() -> Self {
        Self { z: 1.3, track: 1.56, steers: false, drives: true, handbrake: true }
    }
}

impl Axle {
    pub fn front(z: f32, track: f32) -> Self {
        Self { z, track, steers: true, drives: false, handbrake: false }
    }

    pub fn rear(z: f32, track: f32) -> Self {
        Self { z, track, steers: false, drives: true, handbrake: true }
    }

    pub fn driven(mut self) -> Self {
        self.drives = true;
        self
    }
}

/// Makes its entity a vehicle, which faces -Z. The entity's place is the middle of its weight.
/// As it comes it is a car; [`Vehicle::van`] and [`Vehicle::bus`] are others to start from.
#[derive(Clone, Debug, PartialEq, Reflect)]
#[reflect(name = "mira.Vehicle", default)]
pub struct Vehicle {
    /// How wide, high and long it is, in metres, its height from the ground.
    pub size: Vec3,
    /// From the ground to the underside of the body.
    pub clearance: f32,
    /// Kilograms.
    pub mass: f32,
    /// How high above the ground the middle of the weight is. High ones tip over.
    pub weight_height: f32,
    /// How far in front of the middle of its length the weight is.
    pub weight_forward: f32,
    pub axles: Vec<Axle>,
    pub wheel_radius: f32,
    pub wheel_width: f32,
    /// Watts at the wheels, and the most they push with, in newtons.
    pub power: f32,
    pub pull: f32,
    /// The fastest its engine takes it, in metres a second.
    pub top_speed: f32,
    /// How hard the engine holds it back once the throttle is let go, as a part of the weight on
    /// the wheels that it drives.
    pub engine_brake: f32,
    /// How far the front wheels turn, in radians, and how fast they get there, a second. The
    /// faster it goes, the less far they are turned.
    pub lock: f32,
    pub steering: f32,
    /// The body on its springs: bounces a second, how much of that is taken out (1: all of it),
    /// and how far a wheel rises before it comes up against its stop, in metres.
    pub bounce: f32,
    pub damping: f32,
    pub travel: f32,
    /// Bars across each axle against leaning, as a part of the springs' own stiffness.
    pub anti_roll: f32,
    /// How well its tyres hold, against a common car's.
    pub grip: f32,
    /// How much a hand on the roof keeps it upright: 0 not at all, 1 it hardly ever falls over.
    pub steadiness: f32,
    /// Whether it is drawn as a plain one of its size while it has no model of its own: no mesh
    /// or model on it, and none on anything just below it.
    pub plain: bool,
    /// What colour that is.
    pub paint: Color,
}

impl Component for Vehicle {}

impl Default for Vehicle {
    fn default() -> Self {
        Self::car()
    }
}

impl Vehicle {
    /// A common car, quick and forgiving.
    pub fn car() -> Self {
        Self {
            size: Vec3::new(1.84, 1.46, 4.4),
            clearance: 0.2,
            mass: 1_400.0,
            weight_height: 0.54,
            weight_forward: 0.1,
            axles: vec![Axle::front(-1.28, 1.58).driven(), Axle::rear(1.4, 1.58)],
            wheel_radius: 0.33,
            wheel_width: 0.22,
            power: 130_000.0,
            pull: 9_500.0,
            top_speed: 55.0,
            engine_brake: 0.02,
            lock: 0.6,
            steering: 3.2,
            bounce: 1.6,
            damping: 0.36,
            travel: 0.14,
            anti_roll: 0.5,
            grip: 1.05,
            steadiness: 0.5,
            plain: true,
            paint: Color::rgb(0.5, 0.045, 0.03),
        }
    }

    /// A delivery van: tall, slower to turn, and it leans.
    pub fn van() -> Self {
        Self {
            size: Vec3::new(2.05, 2.55, 5.9),
            clearance: 0.24,
            mass: 2_600.0,
            weight_height: 0.86,
            weight_forward: 0.35,
            axles: vec![Axle::front(-1.55, 1.74).driven(), Axle { drives: false, ..Axle::rear(2.1, 1.74) }],
            wheel_radius: 0.36,
            wheel_width: 0.24,
            power: 115_000.0,
            pull: 12_000.0,
            top_speed: 42.0,
            engine_brake: 0.02,
            lock: 0.62,
            steering: 2.4,
            bounce: 1.5,
            damping: 0.32,
            travel: 0.17,
            anti_roll: 0.45,
            grip: 0.98,
            steadiness: 0.35,
            plain: true,
            paint: Color::rgb(0.72, 0.73, 0.72),
        }
    }

    /// A full-size bus, with nothing to keep it from falling over but the driver.
    pub fn bus() -> Self {
        Self {
            size: Vec3::new(2.44, 3.15, 10.6),
            clearance: 0.45,
            mass: 10_400.0,
            weight_height: 1.28,
            weight_forward: -0.4,
            axles: vec![Axle::front(-3.7, 2.04), Axle::rear(2.5, 1.86)],
            wheel_radius: 0.5,
            wheel_width: 0.28,
            power: 215_000.0,
            pull: 46_000.0,
            top_speed: 32.0,
            engine_brake: 0.02,
            lock: 0.62,
            steering: 1.5,
            bounce: 1.25,
            damping: 0.24,
            travel: 0.2,
            anti_roll: 0.35,
            grip: 0.92,
            steadiness: 0.0,
            plain: true,
            paint: Color::rgb(0.85, 0.42, 0.02),
        }
    }
}

impl Vehicle {
    /// Where a wheel's hub is at rest, from the middle of the weight. Each axle has its left wheel
    /// and then its right. One past the most there may be ([`MOST_AXLES`]) is where the last is.
    pub fn hub(&self, wheel: usize) -> Vec3 {
        Set::of(self, GRAVITY).hub(wheel.min(MOST_AXLES * 2 - 1)).1
    }

    /// How far below its place at rest a wheel hangs with nothing under it, in metres, its springs
    /// being those of [`forces`](Self::forces): made for 9.81 m/s² down.
    pub fn hang(&self) -> f32 {
        Set::of(self, GRAVITY).sag
    }

    /// The force on a vehicle in a step, and how that turns it: its springs, its tyres, its engine
    /// and the air.
    ///
    /// For a game that would rather find for itself what the wheels stand on, whose ground is no
    /// collider or whose tyres are each their own. Its entity then has no [`Vehicle`] on it, or
    /// it would be driven twice. `stands` has a place for every wheel, and `state` is kept from
    /// one step to the next. A step of no time, or a body whose place or speed is no number, has
    /// no force on it; a wheel that stands on what is no number is in the air.
    pub fn forces(&self, place: &Transform, body: &RigidBody, stands: &[Option<Stand>], controls: &VehicleControls, state: &mut VehicleState, dt: f32) -> (Vec3, Vec3) {
        let mut set = Set::of(self, GRAVITY);
        if body.mass > 0.0 && body.mass.is_finite() {
            set.mass = body.mass;
        }
        let wheels = set.count * 2;
        state.wheels.resize(wheels, WheelState::default());
        let sound = place.translation.is_finite() && place.rotation.is_normalized() && body.linear_velocity.is_finite() && body.angular_velocity.is_finite();
        if !sound || !dt.is_finite() || dt <= 0.0 {
            return (Vec3::ZERO, Vec3::ZERO);
        }
        let all: [Option<Stand>; MOST_AXLES * 2] = std::array::from_fn(|n| stands.get(n).copied().flatten().filter(Stand::is_finite));
        forces(place, body, &set, &all[..wheels], &controls.within_reason(), state, dt, |_, _| {})
    }
}

/// What whoever drives a vehicle wants of it, each step until it is changed. Laid out as four
/// 32-bit numbers in this order, for plugins.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Reflect)]
#[reflect(name = "mira.VehicleControls", default)]
pub struct VehicleControls {
    /// 1 is all the engine has. Below nought slows it, and backs it up once it has stopped.
    pub throttle: f32,
    /// -1 is full left and 1 full right.
    pub steer: f32,
    /// 0 to 1, on every wheel.
    pub brake: f32,
    /// Past a half, the axles it holds are locked.
    pub handbrake: f32,
}

impl Component for VehicleControls {}

/// What a vehicle is doing: worked out each step, to be read. Scenes don't keep it.
#[derive(Clone, Debug, Default, Reflect)]
#[reflect(name = "mira.VehicleState", default)]
pub struct VehicleState {
    /// Metres a second the way it faces; less than nought backing up.
    pub speed: f32,
    /// How far the wheels that steer are turned, in radians, right more than nought.
    pub steer: f32,
    /// For each axle, front to back as they are given, its left wheel and then its right.
    pub wheels: Vec<WheelState>,
    /// What it was last asked for: asleep, it wakes when that changes.
    #[reflect(skip)]
    asked: VehicleControls,
    /// Its owner has been told that it cannot drive where it is.
    #[reflect(skip)]
    told: bool,
}

impl Component for VehicleState {}

#[derive(Clone, Copy, Debug, Default, Reflect)]
#[reflect(name = "mira.WheelState", default)]
pub struct WheelState {
    pub touching: bool,
    /// Newtons on the ground.
    pub load: f32,
    /// How much it slides, 0 to 1.
    pub slide: f32,
    /// How fast it turns, radians a second, and how far round it has come.
    pub spin: f32,
    pub turned: f32,
    /// How far its hub is above its place at rest, in metres.
    pub up: f32,
    /// Where it touches, or did last.
    pub at: Vec3,
    /// What holds it where it stands: ahead and aside, in newtons.
    #[reflect(skip)]
    held: Vec2,
    /// What it stands on, and where that was: asleep, it wakes when that moves or goes.
    #[reflect(skip)]
    on: Option<(Entity, Vec3, Quat)>,
}

/// What a vehicle's collider and its body's mass were last made from. They are kept in step with
/// its settings for as long as they are still what these made, and are the game's own once they
/// are not. Saved beside them, so that they are known again in a scene that is loaded.
#[derive(Clone, Copy, Debug, Default, PartialEq, Reflect)]
#[reflect(name = "mira.VehicleBody", default)]
pub struct VehicleBody {
    size: Vec3,
    clearance: f32,
    mass: f32,
    weight_height: f32,
    weight_forward: f32,
}

impl Component for VehicleBody {}

impl VehicleBody {
    fn of(set: &Set) -> Self {
        Self { size: set.size, clearance: set.clearance, mass: set.mass, weight_height: set.weight_height, weight_forward: set.weight_forward }
    }

    /// The body as things bump into it: low and broad below, and narrower above.
    fn collider(&self) -> Collider {
        let (low, high) = (self.clearance, self.size.y);
        let waist = low + (high - low) * 0.55;
        let block = |low: f32, high: f32, long: f32, wide: f32| {
            let half = Vec3::new(self.size.x * wide, high - low, self.size.z * long) * 0.5;
            (Iso::new(Vec3::new(0.0, (low + high) * 0.5 - self.weight_height, self.weight_forward), Quat::IDENTITY), Shape::cuboid(half.max(Vec3::splat(0.01))))
        };
        // A long one is as long above as below; a car's cabin is shorter than it.
        let cabin = if self.size.z > self.size.x * 2.6 { 0.98 } else { 0.62 };
        Collider::compound(vec![block(low, waist, 1.0, 1.0), block(waist, high, cabin, 0.9)]).with_friction(0.25).with_restitution(0.08)
    }
}

/// Keeps a vehicle's collider and its mass as its settings have them, where they are its own to
/// keep. Done each frame as well as each step, so that one changed while the game stands still is
/// saved as it was made.
fn fit(world: &mut World, entity: Entity) {
    let Some(vehicle) = world.get::<Vehicle>(entity) else { return };
    let now = VehicleBody::of(&Set::of(vehicle, GRAVITY));
    let was = world.get::<VehicleBody>(entity).copied().unwrap_or(now);
    // A body that doesn't say what it weighs weighs what the vehicle does.
    if let Some(body) = world.get_mut::<RigidBody>(entity).filter(|body| body.mass == 0.0 || body.mass == was.mass && now.mass != was.mass) {
        body.mass = now.mass;
    }
    if was == now {
        return;
    }
    if world.get::<Collider>(entity).is_some_and(|own| own.to_value() == was.collider().to_value()) {
        world.insert(entity, now.collider());
    }
    world.insert(entity, now);
}

/// What a collider is like to drive on. What doesn't say is a good road.
#[derive(Clone, Copy, Debug, PartialEq, Reflect)]
#[reflect(name = "mira.Footing", default)]
pub struct Footing {
    /// The most a tyre holds, as a part of its load, and what it holds once it slides.
    pub grip: f32,
    pub sliding: f32,
    /// How far a tyre must slip aside before it holds its most, as the slope of its angle: small
    /// on a road, which bites at once, and large on what gives way.
    pub slip: f32,
    /// What holds back a wheel that rolls or is dragged along, as a part of its load.
    pub drag: f32,
}

impl Component for Footing {}

impl Default for Footing {
    fn default() -> Self {
        Self::road()
    }
}

impl Footing {
    const fn new(grip: f32, sliding: f32, slip: f32, drag: f32) -> Self {
        Self { grip, sliding, slip, drag }
    }

    pub const fn road() -> Self {
        Self::new(0.94, 0.76, 0.11, 0.012)
    }

    pub const fn gravel() -> Self {
        Self::new(0.62, 0.55, 0.2, 0.025)
    }

    pub const fn grass() -> Self {
        Self::new(0.58, 0.46, 0.2, 0.05)
    }

    pub const fn sand() -> Self {
        Self::new(0.55, 0.5, 0.3, 0.16)
    }

    pub const fn mud() -> Self {
        Self::new(0.42, 0.34, 0.34, 0.16)
    }

    pub const fn ice() -> Self {
        Self::new(0.12, 0.08, 0.08, 0.006)
    }
}

/// Makes its entity, just below a vehicle, one of its wheels: it is put where the wheel is, and
/// steers and rolls with it. The entity's own size is kept. A wheel is modelled with its axle
/// along X.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Reflect)]
#[reflect(name = "mira.VehicleWheel", default)]
pub struct VehicleWheel {
    /// Which: each axle in the order they are given, its left wheel and then its right.
    pub wheel: u32,
}

impl Component for VehicleWheel {}

/// Gives the player the wheel of the vehicle it is on, by named actions ([`Actions`]): two axes
/// and a button. A name nothing is bound to as the vehicle arrives is given the usual keys and
/// the usual parts of a controller; one a game has bound is left as it is.
#[derive(Clone, Debug, PartialEq, Reflect)]
#[reflect(name = "mira.PlayerDriver", default)]
pub struct PlayerDriver {
    /// W and S, up and down, the triggers.
    pub drive: String,
    /// A and D, left and right, the left stick.
    pub steer: String,
    /// Space, or the controller's lower button.
    pub handbrake: String,
}

impl Component for PlayerDriver {}

impl Default for PlayerDriver {
    fn default() -> Self {
        Self { drive: "drive".into(), steer: "steer".into(), handbrake: "handbrake".into() }
    }
}

/// Binds what a new driver goes by, where nothing is.
fn seated(world: &mut World, entity: Entity) {
    let Some(driver) = world.get::<PlayerDriver>(entity).cloned() else { return };
    let Some(actions) = world.get_resource_mut::<Actions>() else { return };
    let free = |actions: &Actions, axis: &str| actions.axis_bindings(axis).is_empty() && actions.stick_bindings(axis).is_empty();
    if free(actions, &driver.drive) {
        actions.bind_axis(&driver.drive, KeyCode::KeyS, KeyCode::KeyW).bind_axis(&driver.drive, KeyCode::ArrowDown, KeyCode::ArrowUp);
        actions.bind_axis(&driver.drive, PadButton::LeftTrigger, PadButton::RightTrigger);
    }
    if free(actions, &driver.steer) {
        actions.bind_axis(&driver.steer, KeyCode::KeyA, KeyCode::KeyD).bind_axis(&driver.steer, KeyCode::ArrowLeft, KeyCode::ArrowRight);
        actions.bind_stick(&driver.steer, PadAxis::LeftX);
    }
    if actions.bindings(&driver.handbrake).is_empty() {
        actions.bind(&driver.handbrake, KeyCode::Space).bind(&driver.handbrake, PadButton::South);
    }
}

fn steer_by_hand(actions: Option<Res<Actions>>, mut driven: Query<(&PlayerDriver, &mut VehicleControls)>) {
    let Some(actions) = actions else { return };
    for (driver, mut controls) in &mut driven {
        let handbrake = if actions.pressed(&driver.handbrake) { 1.0 } else { 0.0 };
        *controls = VehicleControls { throttle: actions.value(&driver.drive), steer: actions.value(&driver.steer), brake: 0.0, handbrake };
    }
}

/// Gives a new vehicle what it lacks.
fn arrive(world: &mut World, entity: Entity) {
    let Some(vehicle) = world.get::<Vehicle>(entity).cloned() else { return };
    let set = Set::of(&vehicle, GRAVITY);
    if !world.has::<Transform>(entity) {
        world.insert(entity, Transform::from_xyz(0.0, set.weight_height + 0.2, 0.0));
    }
    let made = VehicleBody::of(&set);
    if !world.has::<Collider>(entity) {
        world.insert(entity, made.collider());
    }
    if !world.has::<RigidBody>(entity) {
        let mut body = RigidBody::dynamic().with_mass(set.mass);
        (body.angular_damping, body.linear_damping) = (0.35, 0.0);
        world.insert(entity, body);
    }
    // One that is there already was saved with it, or is another vehicle's that it was.
    if !world.has::<VehicleBody>(entity) {
        world.insert(entity, made);
    }
    fit(world, entity);
    if !world.has::<Interpolate>(entity) {
        world.insert(entity, Interpolate::default());
    }
    if !world.has::<VehicleControls>(entity) {
        world.insert(entity, VehicleControls::default());
    }
    world.insert(entity, (VehicleState::default(), look::Look::default()));
}

fn leave(world: &mut World, entity: Entity) {
    look::take_off(world, entity);
    world.remove::<VehicleState>(entity);
    world.remove::<VehicleControls>(entity);
}

/// A driver who leaves lets go of everything.
fn unseated(world: &mut World, entity: Entity) {
    if let Some(controls) = world.get_mut::<VehicleControls>(entity) {
        *controls = VehicleControls::default();
    }
}

/// Every frame, before it is worked out where things are.
fn follow(world: &mut World) {
    for entity in all(world) {
        fit(world, entity);
    }
    look::follow(world);
}

fn all(world: &World) -> Vec<Entity> {
    world.storage::<Vehicle>().map_or(Vec::new(), |all| all.entities().to_vec())
}

pub(super) struct VehiclePlugin;

impl Plugin for VehiclePlugin {
    fn build(&self, app: &mut App) {
        app.register_type::<Vehicle>()
            .register_type::<Footing>()
            .register_unsaved_type::<VehicleControls>()
            .register_unsaved_type::<VehicleState>()
            .register_type::<VehicleBody>()
            .register_type::<VehicleWheel>()
            .register_type::<PlayerDriver>()
            .on_add::<Vehicle>(arrive)
            .on_remove::<Vehicle>(leave)
            .on_add::<PlayerDriver>(seated)
            .on_remove::<PlayerDriver>(unseated)
            .init_resource::<Placing>()
            .add_systems(Stage::PreUpdate, steer_by_hand);
        app.world.resource_mut::<Placing>().0.push(follow);
        app.world.export_component::<VehicleControls>("mira.VehicleControls");
        let feature = |name: &str, about: &str, vehicle: Vehicle| {
            let lift = vehicle.weight_height + 0.05;
            Feature::new(name, about).with(vehicle).with_first(PlayerDriver::default()).lifted(lift).leaning()
        };
        app.add_feature(feature("Car", "A car that is quick and forgiving. The first one put down is the player's to drive (W A S D and Space, or a controller); the rest go by their mira.VehicleControls.", Vehicle::car()))
            .add_feature(feature("Van", "A tall delivery van that leans in its turns.", Vehicle::van()))
            .add_feature(feature("Bus", "A full-size bus: slow to turn, and it falls over if it is thrown about.", Vehicle::bus()));
    }
}

/// A vehicle's settings as a step takes them: numbers, all of them, and none past reason.
struct Set {
    size: Vec3,
    clearance: f32,
    mass: f32,
    weight_height: f32,
    weight_forward: f32,
    /// Each axle, and what part of the mass each of its wheels carries at rest.
    axles: [(Axle, f32); MOST_AXLES],
    count: usize,
    radius: f32,
    power: f32,
    pull: f32,
    top_speed: f32,
    engine_brake: f32,
    lock: f32,
    steering: f32,
    /// How stiff the springs are for each kilogram on them, and how far they give under gravity.
    stiff: f32,
    sag: f32,
    damping: f32,
    travel: f32,
    anti_roll: f32,
    grip: f32,
    steadiness: f32,
}

impl Set {
    fn of(vehicle: &Vehicle, gravity: f32) -> Self {
        let car = Vehicle::car();
        let within = |value: f32, least: f32, most: f32, otherwise: f32| if value.is_nan() { otherwise } else { value.clamp(least, most) };
        let size = Vec3::from_array(std::array::from_fn(|n| within(vehicle.size[n], 0.1, 100.0, car.size[n])));
        let mass = within(vehicle.mass, 1.0, 1e6, car.mass);
        let radius = within(vehicle.wheel_radius, 0.02, 10.0, car.wheel_radius);
        let mut axles = [(Axle::default(), 0.0); MOST_AXLES];
        let count = vehicle.axles.len().min(MOST_AXLES);
        for (to, from) in axles.iter_mut().zip(&vehicle.axles) {
            to.0 = Axle { z: within(from.z, -50.0, 50.0, 0.0), track: within(from.track, 0.05, 20.0, 1.5), ..*from };
        }
        // What each axle carries: together the whole weight, balanced about its middle, and
        // beyond that as evenly as can be.
        let (n, sum, squares) = axles[..count].iter().fold((0.0, 0.0, 0.0), |(n, sum, squares), (axle, _)| (n + 1.0, sum + axle.z, squares + axle.z * axle.z));
        let spread = n * squares - sum * sum;
        for (axle, share) in &mut axles[..count] {
            let part = if spread > 1e-3 { (squares - sum * axle.z) / spread } else { 1.0 / n };
            *share = part.max(0.05 / n) * 0.5;
        }
        // No more than ten bounces a second: a step can't follow stiffer springs.
        let turning = std::f32::consts::TAU * within(vehicle.bounce, 0.3, 4.0, car.bounce);
        let stiff = turning * turning;
        Self {
            size,
            clearance: within(vehicle.clearance, 0.0, size.y * 0.9, car.clearance),
            mass,
            weight_height: within(vehicle.weight_height, 0.0, size.y * 2.0, car.weight_height),
            weight_forward: within(vehicle.weight_forward, -size.z * 0.5, size.z * 0.5, 0.0),
            axles,
            count,
            radius,
            power: within(vehicle.power, 0.0, 1e9, car.power),
            pull: within(vehicle.pull, 0.0, mass * 100.0, car.pull),
            top_speed: within(vehicle.top_speed, 0.0, 300.0, car.top_speed),
            engine_brake: within(vehicle.engine_brake, 0.0, 5.0, car.engine_brake),
            lock: within(vehicle.lock, 0.0, 1.4, car.lock),
            steering: within(vehicle.steering, 0.0, 100.0, car.steering),
            stiff,
            sag: (gravity / stiff).min(1.0),
            damping: within(vehicle.damping, 0.0, 1.0, car.damping),
            travel: within(vehicle.travel, 0.0, 5.0, car.travel),
            anti_roll: within(vehicle.anti_roll, 0.0, 2.0, car.anti_roll),
            grip: within(vehicle.grip, 0.0, 10.0, car.grip),
            steadiness: within(vehicle.steadiness, 0.0, 1.0, 0.0),
        }
    }

    /// Which axle a wheel is on, and where its hub is at rest, from the middle of the weight.
    fn hub(&self, wheel: usize) -> (Axle, Vec3) {
        let axle = self.axles[wheel / 2].0;
        let side = if wheel.is_multiple_of(2) { -0.5 } else { 0.5 };
        (axle, Vec3::new(axle.track * side, self.radius - self.weight_height, axle.z))
    }
}

/// What a wheel stands on. A vehicle finds this out for itself; a game whose ground is solid only
/// to its own reckoning says it, for [`Vehicle::forces`].
#[derive(Clone, Copy, Debug)]
pub struct Stand {
    /// How far the wheel is pressed up from hanging free, in metres.
    pub pressed: f32,
    pub normal: Vec3,
    /// Where it touches, from the middle of the weight and along the scene's own axes.
    pub foot: Vec3,
    /// What it is like there, for this wheel: one whose tyre is worn or burst holds less.
    pub footing: Footing,
    /// How fast what it stands on is moving there.
    pub moving: Vec3,
}

impl Stand {
    /// Whether it is all numbers. Its footing need not be: that is put within reason.
    fn is_finite(&self) -> bool {
        self.pressed.is_finite() && self.normal.is_finite() && self.foot.is_finite() && self.moving.is_finite()
    }
}

/// What a wheel stands on that is in the world: which thing, and whether it can be pushed.
#[derive(Clone, Copy)]
struct Met {
    stand: Stand,
    what: Entity,
    gives: bool,
}

/// How a tyre's hold goes with its slip, both as parts of what they are at their best: it
/// grows, comes to the top, and falls away to what it holds when sliding.
fn hold(slip: f32, sliding: f32) -> f32 {
    if slip < 1.0 {
        (slip * std::f32::consts::FRAC_PI_2).sin()
    } else {
        let gone = ((slip - 1.0) / 3.0).min(1.0);
        1.0 + (sliding - 1.0) * gone * gone * (3.0 - 2.0 * gone)
    }
}

/// One step for every vehicle: before the physics' own, which moves them.
pub(super) fn drive(world: &mut World) {
    let vehicles = all(world);
    if vehicles.is_empty() {
        return;
    }
    let Some(dt) = world.get_resource::<FixedTime>().map(FixedTime::timestep_secs) else { return };
    let gravity = PhysicsSettings::of(world.get_resource::<PhysicsSettings>()).gravity.length();
    for entity in vehicles {
        fit(world, entity);
        let Some(controls) = world.get::<VehicleControls>(entity).copied().map(VehicleControls::within_reason) else { continue };
        let below = world.has::<Parent>(entity);
        let Some(mut state) = world.get_mut::<VehicleState>(entity).map(std::mem::take) else { continue };
        if below && !std::mem::replace(&mut state.told, true) {
            log::warn!("vehicle {entity:?} is below another entity: bodies move only at the top of the scene, so it will not drive");
        }
        let changed = std::mem::replace(&mut state.asked, controls) != controls;
        let roused = changed || controls.throttle != 0.0 || state.wheels.iter().any(|wheel| wheel.on.is_some_and(|on| gone_from(world, on)));
        let (mut resting, mut sleeping) = (false, true);
        if let Some(body) = world.get_mut::<RigidBody>(entity) {
            if body.sleeping && roused {
                body.wake();
            }
            (resting, sleeping) = (body.idle > 0.0, body.sleeping);
        }
        let Some(mut set) = world.get::<Vehicle>(entity).filter(|_| !sleeping && !below).map(|vehicle| Set::of(vehicle, gravity)) else {
            if let Some(kept) = world.get_mut::<VehicleState>(entity) {
                *kept = state;
            }
            continue;
        };
        // Its springs are for what it does weigh, should its body be the game's own.
        if let Some(body) = world.get::<RigidBody>(entity).filter(|body| body.mass > 0.0 && body.mass.is_finite()) {
            set.mass = body.mass;
        }
        let moved = step(world, entity, &set, &controls, &mut state, dt);
        if let Some(kept) = world.get_mut::<VehicleState>(entity) {
            *kept = state;
        }
        let Some((force, torque, pushed)) = moved else { continue };
        // Not by `apply_force`, which wakes: a parked one must be let fall asleep.
        if let Some(body) = world.get_mut::<RigidBody>(entity) {
            body.force += force;
            body.torque += torque;
        }
        for (on, force, at) in pushed {
            let Some(middle) = world.get::<Transform>(on).map(|t| t.translation) else { continue };
            if let Some(body) = world.get_mut::<RigidBody>(on) {
                if !resting {
                    body.wake();
                }
                body.force += force;
                body.torque += (at - middle).cross(force);
            }
        }
    }
}

impl VehicleControls {
    fn within_reason(self) -> Self {
        let within = |value: f32, least: f32| if value.is_nan() { 0.0 } else { value.clamp(least, 1.0) };
        Self { throttle: within(self.throttle, -1.0), steer: within(self.steer, -1.0), brake: within(self.brake, 0.0), handbrake: within(self.handbrake, 0.0) }
    }
}

/// Whether what a wheel stands on is no longer where it was.
fn gone_from(world: &World, (on, at, turn): (Entity, Vec3, Quat)) -> bool {
    !(world.has::<Collider>(on) || world.has::<Grown>(on)) || world.get::<Transform>(on).is_none_or(|now| now.translation.distance_squared(at) > 1e-8 || now.rotation.dot(turn).abs() < 1.0 - 1e-7)
}

/// What the ground is under a wheel, along the leg it hangs on. The wheel is felt with at its
/// front, its bottom and its back, so that it rolls up a kerb and doesn't fall into a crack.
fn stand(world: &World, near: &[&ColliderRecord], set: &Set, hub: Vec3, at: Vec3, turn: Quat) -> Option<Met> {
    let up = turn * Vec3::Y;
    let reach = set.radius * 2.0 + set.sag;
    let mut best: Option<(f32, super::RayHit)> = None;
    for along in [0.0f32, -0.6, 0.6] {
        // How much higher the wheel's edge is there than at its bottom.
        let higher = set.radius * (1.0 - (1.0 - along * along).sqrt());
        let from = at + turn * (hub + Vec3::new(0.0, set.radius, along * set.radius));
        let Some(hit) = query::first_met(near.iter().copied(), from, -up, reach - higher) else { continue };
        // A wall is not stood on.
        if hit.normal.dot(up) < 0.35 {
            continue;
        }
        let pressed = reach - higher - hit.distance;
        if best.is_none_or(|(most, _)| pressed > most + 1e-4) {
            best = Some((pressed, hit));
        }
    }
    let (pressed, hit) = best?;
    let pressed = pressed.min(set.sag + set.travel * 2.2);
    if pressed <= 0.0 {
        return None;
    }
    let body = world.get::<RigidBody>(hit.entity);
    let moving = match (body, world.get::<Transform>(hit.entity)) {
        (Some(body), Some(place)) => body.linear_velocity + body.angular_velocity.cross(hit.point - place.translation),
        _ => Vec3::ZERO,
    };
    let foot = turn * (hub - Vec3::Y * (set.radius + set.sag - pressed));
    Some(Met {
        stand: Stand { pressed, normal: hit.normal, foot, footing: footing(world, &hit), moving },
        what: hit.entity,
        gives: body.is_some_and(|body| body.kind == BodyKind::Dynamic),
    })
}

/// What is driven on where a wheel stands: as whatever it is says, or as the ground there is, where
/// that is worked out and of more than one kind.
fn footing(world: &World, hit: &super::RayHit) -> Footing {
    let own = world.get::<Footing>(hit.entity).copied();
    let of_ground = || {
        let ground = world.get_resource::<Grounds>().filter(|_| world.has::<Grown>(hit.entity))?;
        Some(ground.at(Vec2::new(hit.point.x, hit.point.z))?.kind.footing())
    };
    own.or_else(of_ground).unwrap_or_default()
}

impl Footing {
    fn within_reason(self) -> Self {
        let within = |value: f32, least: f32, most: f32, otherwise: f32| if value.is_nan() { otherwise } else { value.clamp(least, most) };
        let road = Self::road();
        let grip = within(self.grip, 0.01, 10.0, road.grip);
        Self { grip, sliding: within(self.sliding, 0.0, grip, grip * 0.8), slip: within(self.slip, 0.01, 5.0, road.slip), drag: within(self.drag, 0.0, 5.0, road.drag) }
    }
}

type Pushed = Vec<(Entity, Vec3, Vec3)>;

/// The force on a vehicle in a step, how that turns it, and what it does to what it stands on.
fn step(world: &World, entity: Entity, set: &Set, controls: &VehicleControls, state: &mut VehicleState, dt: f32) -> Option<(Vec3, Vec3, Pushed)> {
    let (transform, body) = (world.get::<Transform>(entity)?, world.get::<RigidBody>(entity)?);
    let (at, turn) = (transform.translation, transform.rotation);
    if !at.is_finite() || !body.linear_velocity.is_finite() || !body.angular_velocity.is_finite() || !turn.is_normalized() {
        return None;
    }
    let wheels = set.count * 2;
    state.wheels.resize(wheels, WheelState::default());

    let mine = |other: Entity| other == entity || world.get::<Parent>(other).is_some_and(|parent| parent.0 == entity);
    let legs = (0..wheels).flat_map(|n| {
        let hub = set.hub(n).1;
        [hub + Vec3::Y * set.radius, hub - Vec3::Y * (set.radius + set.sag)].map(|end| at + turn * end)
    });
    let bounds = Aabb::from_points(legs).expand(set.radius);
    let touches = world.get::<Collider>(entity).map_or((1, u32::MAX), |own| (own.layers, own.mask));
    let near = world.get_resource::<PhysicsWorld>()?.near(&bounds, touches, mine);
    let mut mets: [Option<Met>; MOST_AXLES * 2] = [None; MOST_AXLES * 2];
    let mut stands: [Option<Stand>; MOST_AXLES * 2] = [None; MOST_AXLES * 2];
    for n in 0..wheels {
        mets[n] = stand(world, &near, set, set.hub(n).1, at, turn);
        stands[n] = mets[n].map(|met| met.stand);
        state.wheels[n].on = mets[n].and_then(|met| world.get::<Transform>(met.what).map(|place| (met.what, place.translation, place.rotation)));
    }
    let mut pushed = Pushed::new();
    let (force, torque) = forces(transform, body, set, &stands[..wheels], controls, state, dt, |n, f| {
        if let (Some(met), Some(stand)) = (mets[n].filter(|met| met.gives), &stands[n]) {
            pushed.push((met.what, -f, at + stand.foot));
        }
    });
    Some((force, torque, pushed))
}

/// The springs, the tyres, the engine and the air. `each` is told what every wheel that touches
/// is pushed with.
#[allow(clippy::too_many_arguments)]
fn forces(transform: &Transform, body: &RigidBody, set: &Set, stands: &[Option<Stand>], controls: &VehicleControls, state: &mut VehicleState, dt: f32, mut each: impl FnMut(usize, Vec3)) -> (Vec3, Vec3) {
    let (at, turn) = (transform.translation, transform.rotation);
    let (v, w) = (body.linear_velocity, body.angular_velocity);
    let up = turn * Vec3::Y;
    let forward = turn * Vec3::NEG_Z;
    let mut force = Vec3::ZERO;
    let mut torque = Vec3::ZERO;
    let wheels = stands.len();

    let (mut ground, mut carried, mut down) = (Vec3::ZERO, Vec3::ZERO, 0.0f32);
    for spot in stands.iter().flatten() {
        ground += spot.normal;
        carried += spot.moving;
        down += 1.0;
    }
    let carried = if down > 0.0 { carried / down } else { Vec3::ZERO };
    let speed = (v - carried).dot(forward);
    state.speed = speed;

    // The wheel is turned as fast as it can be, and less far the faster it goes: a driver
    // would not, and neither do these.
    let asked = controls.steer * set.lock / (1.0 + (speed.abs() / 14.0).powi(2));
    let most = set.steering * set.lock * dt;
    state.steer += (asked - state.steer).clamp(-most, most);

    // ---- How hard each wheel is pressed on what it stands on.
    let mut loads = [0.0f32; MOST_AXLES * 2];
    for n in 0..wheels {
        let mass = set.mass * set.axles[n / 2].1;
        let wheel = &mut state.wheels[n];
        let Some(spot) = &stands[n] else {
            (wheel.touching, wheel.load, wheel.up, wheel.held) = (false, 0.0, -set.sag, Vec2::ZERO);
            continue;
        };
        let k = mass * set.stiff;
        let damp = 2.0 * set.damping * mass * set.stiff.sqrt();
        let closing = (-(v + w.cross(spot.foot) - spot.moving).dot(spot.normal)).clamp(-6.0, 6.0);
        // Past its travel a spring comes up against its stop.
        let past = (spot.pressed - set.sag - set.travel).max(0.0);
        let bar = (spot.pressed - stands[n ^ 1].map_or(0.0, |other| other.pressed)) * k * set.anti_roll;
        let load = (spot.pressed * k + past * k * 7.0 + bar + damp * closing * if past > 0.0 { 2.0 } else { 1.0 }).clamp(0.0, mass * 9.81 * 7.0);
        loads[n] = load;
        (wheel.touching, wheel.load, wheel.at) = (true, load, at + spot.foot);
        wheel.up = (spot.pressed - set.sag).clamp(-set.sag, set.travel);
    }

    // ---- The tyres.
    let pullers = (0..wheels).filter(|n| set.axles[n / 2].0.drives && loads[*n] > 0.0).count().max(1) as f32;
    let throttle = controls.throttle;
    let against = throttle < 0.0 && speed > 0.6 || throttle > 0.0 && speed < -0.6;
    let brake = controls.brake.max(if against { throttle.abs() } else { 0.0 });
    // The gears' pull lessens as it nears the fastest it may go.
    let near = ((set.top_speed - speed.abs()) / 1.5).clamp(0.0, 1.0);
    let pull = if against || brake > 0.0 {
        0.0
    } else if throttle > 0.0 {
        throttle * (set.power / speed.abs().max(3.0)).min(set.pull) * near
    } else {
        throttle * set.pull * 0.5 * ((8.0 - speed.abs()) / 2.0).clamp(0.0, 1.0)
    };
    for n in 0..wheels {
        let (axle, _) = set.hub(n);
        let wheel = &mut state.wheels[n];
        let locked = controls.handbrake > 0.5 && axle.handbrake;
        let load = loads[n];
        let Some(spot) = stands[n].filter(|_| load > 0.0) else {
            // In the air it spins up, or stops.
            let gives = if throttle > 0.0 { set.pull.min(set.power) } else { set.pull };
            let races = if gives > 0.0 { 60.0 * throttle } else { 0.0 };
            let wants = if locked || brake > 0.5 { 0.0 } else if axle.drives && throttle != 0.0 { races } else { wheel.spin };
            wheel.spin += (wants - wheel.spin) * (dt * 5.0).min(1.0);
            wheel.turned = (wheel.turned + wheel.spin * dt) % std::f32::consts::TAU;
            wheel.slide = 0.0;
            continue;
        };
        let normal = spot.normal;
        let angle = if axle.steers { state.steer } else { 0.0 };
        let ahead = turn * Vec3::new(angle.sin(), 0.0, -angle.cos());
        let ahead = (ahead - normal * ahead.dot(normal)).normalize_or(forward);
        let side = ahead.cross(normal);
        let slip = v + w.cross(spot.foot) - spot.moving;
        let (along, across) = (slip.dot(ahead), slip.dot(side));
        let footing = spot.footing.within_reason();
        let grip = footing.grip * set.grip;
        let sliding = (footing.sliding / footing.grip).min(1.0);
        // A force that would more than stop it in a step or two is not a hold but a shake.
        let enough = load / 9.81 / dt * 0.35;
        // Standing, what holds it is what is needed to: that is found bit by bit, and kept, or it
        // would creep down any slope.
        let slow = along.abs() < 0.5 && across.abs() < 0.5;
        if !slow {
            wheel.held = Vec2::ZERO;
        }
        let still = |speed: f32, most: f32, held: &mut f32| {
            if slow {
                *held = (*held - speed * enough * 0.2).clamp(-most, most);
            }
            (*held - speed * enough).clamp(-most, most)
        };

        let (mut fore, mut aside);
        let slid;
        if locked {
            let speed = along.hypot(across);
            if slow {
                let most = load * grip;
                (fore, aside) = (still(along, most, &mut wheel.held.x), still(across, most, &mut wheel.held.y));
                let all = fore.hypot(aside);
                if all > most {
                    (fore, aside) = (fore / all * most, aside / all * most);
                }
            } else {
                // Straight against the way it slides, whichever way it is turned.
                let f = (load * grip * sliding).min(speed * enough);
                (fore, aside) = (-along / speed * f, -across / speed * f);
            }
            slid = (speed / 6.0).min(1.0);
            wheel.spin = 0.0;
        } else {
            let slant = across.abs() / (along.abs() + 1.2) / footing.slip;
            let most = load * grip;
            let mut want = if brake > 0.0 { still(along, most * 0.85 * brake, &mut wheel.held.x) } else if axle.drives { pull / pullers } else { 0.0 };
            let spun = (want.abs() / most.max(1e-3) - 1.0).max(0.0);
            if want.abs() > most {
                want = want.signum() * most * (1.0 - (1.0 - sliding) * (spun * 2.0).min(1.0));
            }
            let room = (1.0 - (want / most.max(1e-3)).powi(2)).max(0.09).sqrt();
            fore = want;
            aside = still(across, most * room * if slow { 1.0 } else { hold(slant, sliding) }, &mut wheel.held.y);
            let spinning = (spun * 1.5).min(1.0);
            // Aside or round: a wheel that spins under one standing still slides little yet.
            slid = ((slant - 0.9) / 2.2).clamp(0.0, 1.0).max(spinning) * (along.hypot(across) / 4.0).min(1.0).max(spinning);
            let rolling = along / set.radius + if spun > 0.0 { want.signum() * (spun * 14.0).min(24.0) } else { 0.0 };
            wheel.spin += (rolling - wheel.spin) * (dt * 14.0).min(1.0);
        }
        // What holds back anything that rolls or is dragged through it, and with the engine let go,
        // that too.
        let drag = load * (footing.drag + if axle.drives && throttle == 0.0 && !locked { set.engine_brake } else { 0.0 });
        if throttle == 0.0 && brake == 0.0 && !locked {
            fore += still(along, drag, &mut wheel.held.x);
        } else {
            fore += (-along * enough).clamp(-drag, drag);
        }
        wheel.slide += (slid - wheel.slide) * (dt * 16.0).min(1.0);
        wheel.turned = (wheel.turned + wheel.spin * dt) % std::f32::consts::TAU;
        let f = normal * load + ahead * fore + side * aside;
        force += f;
        torque += spot.foot.cross(f);
        each(n, f);
    }

    // ---- A hand on the roof, that lets go of what is over already.
    let level = ground.normalize_or(Vec3::Y);
    if set.steadiness > 0.0 && up.dot(level) > 0.3 {
        let leaning = up.cross(level).dot(forward);
        let rolling = w.dot(forward);
        torque += forward * (leaning * 9.0 - rolling * 2.2) * set.mass * set.size.x * set.size.x * set.steadiness;
    }

    // ---- The air.
    force -= v * v.length() * 0.36 * set.size.x * (set.size.y - set.clearance);
    (force, torque)
}
