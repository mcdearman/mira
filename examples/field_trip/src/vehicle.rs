//! How a vehicle stands, rolls, slides and falls over.
//!
//! Its body is one of the engine's rigid bodies, which looks after its weight and its bumping
//! into things. What is here is everything between it and the ground: four sprung wheels, the
//! grip of their tyres, the engine and the brakes, and the hull scraping along when the wheels
//! are no longer underneath.
//!
//! Nothing makes the bus fall over but this: a tyre pulls sideways at the ground, the weight is
//! well above it, and past a certain pull the inner wheels come up. On tarmac the tyres can
//! pull that hard, and on dry soil they give way first.

use mira::{
    glam::{Quat, Vec2, Vec3},
    physics::{Collider, Iso, RigidBody, Shape},
    prelude::*,
};

use crate::{
    land::{self, Ground},
    specs::Spec,
};

const GRAVITY: f32 = 9.81;
/// Steps of the physics in a second.
pub const STEPS: f64 = 120.0;

/// What whoever drives it wants.
#[derive(Clone, Copy, Debug, Default)]
pub struct Input {
    /// 1 is all the engine has; below nought is the brake, and backing up once it has stopped.
    pub throttle: f32,
    /// 1 is full right.
    pub steer: f32,
    pub handbrake: bool,
    /// The nitro, if there is any.
    pub boost: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct Wheel {
    /// 1 is a whole tyre and 0 a burst one; the second is the other of a pair.
    pub tyres: [f32; 2],
    /// Where the hub is above its place at rest, in metres.
    pub up: f32,
    /// How far round it has turned, and how fast it turns, radians a second.
    pub turned: f32,
    pub spin: f32,
    /// Newtons on the ground.
    pub load: f32,
    /// Where it touches, or would.
    pub at: Vec3,
    pub touching: bool,
    /// How much it slides, 0 to 1.
    pub slide: f32,
    pub ground: Ground,
    was: f32,
}

impl Wheel {
    /// How much of its rubber is left, one tyre or two.
    pub fn whole(&self, twin: bool) -> f32 {
        if twin { (self.tyres[0] + self.tyres[1]) * 0.5 } else { self.tyres[0] }
    }
}

/// A vehicle. The entity's `Transform` is at the middle of its weight.
#[derive(Component, Clone, Debug)]
pub struct Vehicle {
    pub spec: &'static Spec,
    pub input: Input,
    /// How far the front wheels are turned, in radians, right more than nought.
    pub steer: f32,
    /// Front left, front right, back left, back right.
    pub wheels: [Wheel; 4],
    /// 1 is as it was made; at nought it gives nothing.
    pub engine: f32,
    /// What part of its power it is let have, and the fastest it is let go.
    pub might: f32,
    pub most: f32,
    /// What pushes it from behind and not through its wheels, in metres a second a second.
    pub jet: f32,
    /// How hard the hull is dragging: metres a second, where it touches and on what.
    pub scrape: f32,
    pub scraped: (Vec3, Ground),
    /// How hard it last came down on its springs, metres a second; taken by whoever hears it.
    pub landed: f32,
    airborne: f32,
}

impl Vehicle {
    pub fn new(spec: &'static Spec) -> Self {
        let wheel = Wheel { tyres: [1.0; 2], up: 0.0, turned: 0.0, spin: 0.0, load: 0.0, at: Vec3::ZERO, touching: false, slide: 0.0, ground: Ground::Soil, was: 0.0 };
        Self { spec, input: Input::default(), steer: 0.0, wheels: [wheel; 4], engine: 1.0, might: 1.0, most: 60.0, jet: 0.0, scrape: 0.0, scraped: (Vec3::ZERO, Ground::Soil), landed: 0.0, airborne: 0.0 }
    }

    /// Which axle a wheel is on, and where its hub is at rest, from the middle of the weight.
    pub fn hub(&self, wheel: usize) -> (usize, Vec3) {
        let axle = wheel / 2;
        let a = self.spec.axles[axle];
        let side = if wheel.is_multiple_of(2) { -1.0 } else { 1.0 };
        (axle, Vec3::new(a.half_track * side, self.spec.wheel_radius - self.spec.weight_at, a.z))
    }

    pub fn flats(&self) -> usize {
        self.wheels.iter().enumerate().map(|(n, w)| w.tyres[..if self.spec.axles[n / 2].twin { 2 } else { 1 }].iter().filter(|t| **t <= 0.0).count()).sum()
    }
}

/// What an entity needs to be a vehicle, standing at a place and facing along `heading`
/// (radians clockwise from north, which is -Z).
pub fn bundle(spec: &'static Spec, at: Vec2, heading: f32, speed: f32) -> (Transform, RigidBody, Collider, Vehicle, Interpolate) {
    let (high, up) = land::ground(at.x, at.y);
    let turn = Quat::from_rotation_arc(Vec3::Y, up) * Quat::from_rotation_y(-heading);
    let transform = Transform::from_translation(Vec3::new(at.x, high + spec.weight_at + 0.02, at.y)).with_rotation(turn);
    let mut body = RigidBody::dynamic().with_mass(spec.mass).with_velocity(turn * Vec3::NEG_Z * speed);
    (body.angular_damping, body.linear_damping) = (0.35, 0.0);
    (transform, body, collider(spec), Vehicle::new(spec), Interpolate::default())
}

/// The hull as things bump into it: a long box, and for the bus its nose lower than its back.
fn collider(spec: &Spec) -> Collider {
    let block = |front: f32, back: f32, low: f32, high: f32| {
        let half = Vec3::new(spec.width * 0.5, (high - low) * 0.5, (back - front) * 0.5);
        (Iso::new(Vec3::new(0.0, (high + low) * 0.5 - spec.weight_at, (front + back) * 0.5), Quat::IDENTITY), Shape::cuboid(half))
    };
    let shapes = if spec.name == "bus" {
        vec![block(spec.front, spec.front + 1.9, spec.clearance, 1.75), block(spec.front + 1.9, spec.back, spec.clearance, spec.height)]
    } else {
        // Low and broad below, narrower above, so that cars slide under a bus's side.
        let waist = spec.clearance + (spec.height - spec.clearance) * 0.58;
        vec![block(spec.front, spec.back, spec.clearance, waist), block(spec.front * 0.35, spec.back * 0.8, waist, spec.height)]
    };
    Collider::compound(shapes).with_friction(0.25).with_restitution(0.08)
}

/// The points of the hull that may touch the ground, from the middle of the weight.
fn hull(spec: &Spec) -> impl Iterator<Item = Vec3> + '_ {
    let along = ((spec.length() / 2.2).round() as usize).max(2);
    (0..=along).flat_map(move |n| {
        let z = spec.front + spec.length() * n as f32 / along as f32;
        let nose = spec.name == "bus" && z < spec.front + 1.8;
        let top = if nose { 1.75 } else { spec.height };
        let inset = if nose { 0.12 } else { 0.0 };
        [-1.0, 1.0].into_iter().flat_map(move |side| {
            [spec.clearance, (spec.clearance + top) * 0.5, top].map(|y| Vec3::new((spec.width * 0.5 - inset) * side, y - spec.weight_at, z))
        })
    })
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

/// One step for every vehicle: before the engine's own, which moves them.
pub fn drive(fixed: Res<FixedTime>, mut vehicles: Query<(&Transform, &mut RigidBody, &mut Vehicle)>) {
    let dt = fixed.timestep_secs();
    for (transform, mut body, mut vehicle) in &mut vehicles {
        step(transform, &mut body, &mut vehicle, dt);
    }
}

fn step(transform: &Transform, body: &mut RigidBody, vehicle: &mut Vehicle, dt: f32) {
    let spec = vehicle.spec;
    let (at, turn) = (transform.translation, transform.rotation);
    let (v, w) = (body.linear_velocity, body.angular_velocity);
    if !at.is_finite() || !v.is_finite() {
        return;
    }
    let up = turn * Vec3::Y;
    let speed = v.dot(turn * Vec3::NEG_Z);
    let mut force = Vec3::ZERO;
    let mut torque = Vec3::ZERO;
    let mut push = |f: Vec3, r: Vec3| {
        force += f;
        torque += r.cross(f);
    };

    // The wheel is turned as fast as it can be, and less far the faster it goes: a driver
    // would not, and neither do these.
    let asked = vehicle.input.steer.clamp(-1.0, 1.0) * spec.lock / (1.0 + (speed.abs() / 14.0).powi(2));
    let most = spec.steering * spec.lock * dt;
    vehicle.steer += (asked - vehicle.steer).clamp(-most, most);

    // ---- The springs: how far each wheel is pressed up, from the ground under it.
    let sag = GRAVITY / (std::f32::consts::TAU * spec.bounce).powi(2);
    let length = spec.axles[1].z - spec.axles[0].z;
    let share = [spec.axles[1].z / length * 0.5, -spec.axles[0].z / length * 0.5];
    let mut pressed = [0.0f32; 4];
    let mut normals = [Vec3::Y; 4];
    let mut feet = [Vec3::ZERO; 4];
    let was_down = vehicle.wheels.iter().any(|wheel| wheel.touching);
    for n in 0..4 {
        let (axle, hub) = vehicle.hub(n);
        let twin = spec.axles[axle].twin;
        let wheel = &mut vehicle.wheels[n];
        // Let right down, the bottom of the tyre is this far below the hub's place at rest.
        let flat = if twin { if wheel.tyres.iter().all(|t| *t <= 0.0) { 0.1 } else { 0.0 } } else if wheel.tyres[0] <= 0.0 { 0.12 } else { 0.0 };
        let foot = hub - Vec3::Y * (spec.wheel_radius - flat + sag);
        let place = at + turn * foot;
        let spot = land::spot(place.x, place.z);
        let (high, normal) = land::ground(place.x, place.z);
        let high = high + land::bumps(place.x, place.z, &spot);
        // How far the ground is up past the foot, along the leg.
        let lean = up.dot(normal);
        let deep = if lean > 0.35 { ((high - place.y) * normal.y / lean).min(sag + spec.travel * 2.2) } else { 0.0 };
        wheel.touching = deep > 0.0;
        wheel.ground = spot.ground;
        wheel.up = (deep - sag).clamp(-sag, spec.travel);
        pressed[n] = deep.max(0.0);
        normals[n] = normal;
        feet[n] = turn * foot + up * pressed[n];
        wheel.at = at + feet[n];
    }

    let mass_on = |n: usize| spec.mass * share[n / 2];
    let mut loads = [0.0f32; 4];
    for n in 0..4 {
        if pressed[n] <= 0.0 {
            vehicle.wheels[n].was = 0.0;
            vehicle.wheels[n].load = 0.0;
            continue;
        }
        let k = mass_on(n) * GRAVITY / sag;
        let damp = 2.0 * spec.damping * (k * mass_on(n)).sqrt();
        let closing = (-(v + w.cross(feet[n])).dot(normals[n])).clamp(-6.0, 6.0);
        // Past its travel a spring comes up against its stop.
        let stop = (pressed[n] - sag - spec.travel).max(0.0) * k * 7.0;
        let bar = (pressed[n] - pressed[n ^ 1]) * k * spec.anti_roll;
        let load = (pressed[n] * k + stop + bar + damp * closing * if stop > 0.0 { 2.0 } else { 1.0 }).clamp(0.0, mass_on(n) * GRAVITY * 7.0);
        loads[n] = load;
        vehicle.wheels[n].load = load;
    }

    // ---- The tyres.
    let touching_drive = (0..4).filter(|n| spec.axles[n / 2].drives && loads[*n] > 0.0).count().max(1) as f32;
    let throttle = vehicle.input.throttle.clamp(-1.0, 1.0);
    let going = if vehicle.engine > 0.0 { vehicle.might * (0.45 + 0.55 * vehicle.engine) } else { 0.0 };
    let braking = throttle < 0.0 && speed > 0.6 || throttle > 0.0 && speed < -0.6;
    // The gears' pull lessens as it nears the fastest it may go.
    let near_most = ((vehicle.most - speed.abs()) / 1.5).clamp(0.0, 1.0);
    let pull = if braking || throttle == 0.0 {
        0.0
    } else if throttle > 0.0 {
        throttle * going * (spec.power / speed.abs().max(3.0)).min(spec.pull) * near_most
    } else {
        throttle * going * spec.pull * 0.5 * ((8.0 - speed.abs()) / 2.0).clamp(0.0, 1.0)
    };
    for n in 0..4 {
        let axle = spec.axles[n / 2];
        let wheel = &mut vehicle.wheels[n];
        let load = loads[n];
        let locked = vehicle.input.handbrake && n >= 2;
        if load <= 0.0 {
            // In the air it spins up, or stops.
            let wants = if locked { 0.0 } else if axle.drives && throttle > 0.0 { 60.0 * throttle * going } else { wheel.spin };
            wheel.spin += (wants - wheel.spin) * (dt * 5.0).min(1.0);
            wheel.turned = (wheel.turned + wheel.spin * dt) % std::f32::consts::TAU;
            wheel.slide = 0.0;
            continue;
        }
        let normal = normals[n];
        let angle = if axle.steers { vehicle.steer } else { 0.0 };
        let ahead = turn * Vec3::new(angle.sin(), 0.0, -angle.cos());
        let ahead = (ahead - normal * ahead.dot(normal)).normalize_or(Vec3::NEG_Z);
        let side = ahead.cross(normal);
        let slip = v + w.cross(feet[n]);
        let (along, across) = (slip.dot(ahead), slip.dot(side));
        let feel = wheel.ground.feel();
        let left = wheel.whole(axle.twin);
        // A burst tyre grips badly, and drags; one of a pair, less so.
        let rubber = if axle.twin { 0.72 + 0.28 * left } else { 0.5 + 0.5 * left.min(1.0) };
        let grip = feel.grip * spec.grip * rubber;
        let sliding = feel.sliding / feel.grip;
        let drag = feel.drag + (1.0 - left) * if axle.twin { 0.05 } else { 0.24 };
        // A force that would more than stop it in a step or two is not a hold but a shake.
        let enough = load / GRAVITY / dt * 0.35;
        let still = |speed: f32, most: f32| -speed.signum() * most.min(speed.abs() * enough);

        let (mut fore, aside, slid);
        if locked {
            let speed = along.hypot(across).max(1e-3);
            let f = (load * grip * sliding).min(speed * enough);
            (fore, aside) = (-along / speed * f, -across / speed * f);
            slid = (speed / 6.0).min(1.0);
            wheel.spin = 0.0;
        } else {
            let angle_slip = across.abs() / (along.abs() + 1.2) / feel.slip;
            let mut want = if braking { still(along, load * grip * 0.85 * throttle.abs()) } else if axle.drives { pull / touching_drive } else { 0.0 };
            let most = load * grip;
            let spun = (want.abs() / most - 1.0).max(0.0);
            if want.abs() > most {
                want = want.signum() * most * (1.0 - (1.0 - sliding) * (spun * 2.0).min(1.0));
            }
            let room = (1.0 - (want / most).powi(2)).max(0.09).sqrt();
            fore = want;
            aside = still(across, most * room * hold(angle_slip, sliding));
            slid = ((angle_slip - 0.9) / 2.2).clamp(0.0, 1.0).max((spun * 1.5).min(1.0)) * (along.hypot(across) / 4.0).min(1.0).max((spun * 1.5).min(1.0));
            let rolling = along / spec.wheel_radius + if spun > 0.0 { want.signum() * (spun * 14.0).min(24.0) } else { 0.0 };
            wheel.spin += (rolling - wheel.spin) * (dt * 14.0).min(1.0);
        }
        fore += still(along, load * drag);
        wheel.slide += (slid - wheel.slide) * (dt * 16.0).min(1.0);
        wheel.turned = (wheel.turned + wheel.spin * dt) % std::f32::consts::TAU;
        push(normal * load + ahead * fore + side * aside, feet[n]);
    }

    // ---- Coming down.
    if vehicle.wheels.iter().any(|wheel| wheel.touching) {
        if !was_down && vehicle.airborne > 0.12 {
            vehicle.landed = vehicle.landed.max((-v.y).max(0.0));
        }
        vehicle.airborne = 0.0;
    } else {
        vehicle.airborne += dt;
    }

    // ---- The air, which is a wall to something as square as a bus.
    push(-v * v.length() * 0.6 * 0.6 * spec.width * spec.height, Vec3::ZERO);

    // ---- And what is bolted to the back, level with the bumper: under the middle of the weight,
    // so the nose comes up.
    if vehicle.jet > 0.0 {
        push(turn * Vec3::NEG_Z * vehicle.jet * spec.mass, turn * Vec3::new(0.0, 0.85 - spec.weight_at, spec.back));
    }

    // ---- The hull on the ground.
    vehicle.scrape *= 1.0 - (dt * 10.0).min(1.0);
    let lowest = spec.length().max(spec.height) + 1.0;
    if at.y - land::height(at.x, at.z) < lowest {
        let k = spec.mass * GRAVITY / 0.09;
        let damp = 2.0 * 0.5 * (k * spec.mass * 0.2).sqrt();
        for point in hull(spec) {
            let r = turn * point;
            let place = at + r;
            let (high, normal) = land::ground(place.x, place.z);
            let deep = (high - place.y) * normal.y;
            if deep <= 0.0 {
                continue;
            }
            let slip = v + w.cross(r);
            let press = (deep.min(0.5) * k - slip.dot(normal) * damp).clamp(0.0, spec.mass * GRAVITY * 3.0);
            let along = slip - normal * slip.dot(normal);
            let speed = along.length();
            let ground = land::spot(place.x, place.z).ground;
            let rub = if ground == Ground::Tarmac { 0.42 } else { 0.62 };
            let f = (press * rub).min(speed * spec.mass * 0.1 / dt * 0.35);
            push(normal * press - along.normalize_or_zero() * f, r);
            if speed > vehicle.scrape {
                (vehicle.scrape, vehicle.scraped) = (speed, (place, ground));
            }
        }
    }

    body.apply_force(force);
    body.apply_torque(torque);
}

/// How far a vehicle leans, in radians: right side down is more than nought, and past a
/// quarter turn it is on its way to its roof.
pub fn lean(turn: Quat) -> f32 {
    let (right, up) = (turn * Vec3::X, turn * Vec3::Y);
    let ahead = turn * Vec3::NEG_Z;
    // The level line across it, with which its own is compared.
    let level = Vec3::new(-ahead.z, 0.0, ahead.x).normalize_or(Vec3::X);
    (-right.y).atan2(right.dot(level)).clamp(-std::f32::consts::PI, std::f32::consts::PI) * if up.y >= -1.0 { 1.0 } else { 0.0 }
}

/// Which way it faces, in radians clockwise from north.
pub fn heading(turn: Quat) -> f32 {
    let ahead = turn * Vec3::NEG_Z;
    ahead.x.atan2(-ahead.z)
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::specs::{ARMOUR, BUS, CRUISER, PICKUP};
    use mira::{physics::PhysicsPlugin, time::TimePlugin, transform::TransformPlugin};

    /// The physics alone, with no window.
    pub fn app() -> App {
        let mut app = App::new();
        app.add_plugins(TimePlugin).add_plugins(TransformPlugin).insert_resource(FixedTime::from_hz(STEPS));
        app.add_systems(Stage::FixedUpdate, drive).add_plugins(PhysicsPlugin);
        app.world.resource_mut::<Time>().set_fixed_step(Some(std::time::Duration::from_secs_f64(1.0 / 60.0)));
        app
    }

    pub fn run(app: &mut App, seconds: f32, mut each: impl FnMut(&mut World, f32)) {
        for n in 0..(seconds * 60.0) as usize {
            each(&mut app.world, n as f32 / 60.0);
            app.update();
        }
    }

    fn put(app: &mut App, spec: &'static Spec, at: Vec2, heading: f32, speed: f32) -> Entity {
        app.world.spawn(bundle(spec, at, heading, speed))
    }

    fn state(app: &App, e: Entity) -> (Vec3, f32, f32) {
        let (t, b) = (app.world.get::<Transform>(e).unwrap(), app.world.get::<RigidBody>(e).unwrap());
        (t.translation, b.linear_velocity.length(), lean(t.rotation))
    }

    fn input(world: &mut World, e: Entity, throttle: f32, steer: f32) {
        world.get_mut::<Vehicle>(e).unwrap().input = Input { throttle, steer, ..Default::default() };
    }

    /// The middle of a good straight stretch of road and the way it goes, and of a soil field.
    pub fn road() -> (Vec2, f32) {
        let along = 0.5 * land::SECTION;
        let way = land::north(0).toward(along);
        (land::north(0).at(along), way.x.atan2(-way.y))
    }

    pub fn soil() -> Vec2 {
        for n in 0..4000 {
            let at = Vec2::new((n % 63) as f32 * 31.0, (n / 63) as f32 * 31.0) - Vec2::splat(900.0);
            let all = (0..36).all(|k| {
                let out = Vec2::from_angle(k as f32 * 0.7) * (k as f32 * 2.6);
                land::spot(at.x + out.x, at.y + out.y).ground == Ground::Soil
            });
            if all {
                return at;
            }
        }
        panic!("no open field");
    }

    #[test]
    fn everything_stands_still_on_its_wheels() {
        for spec in [&BUS, &CRUISER, &PICKUP, &ARMOUR] {
            let mut app = app();
            let (at, heading) = road();
            let e = put(&mut app, spec, at, heading, 0.0);
            run(&mut app, 4.0, |_, _| {});
            let (place, speed, lean) = state(&app, e);
            assert!(speed < 0.25, "{} creeps at {speed}", spec.name);
            assert!(lean.abs() < 0.08, "{} leans {lean}", spec.name);
            let high = place.y - land::height(place.x, place.z);
            assert!((high - spec.weight_at).abs() < 0.08, "{} sits at {high}, not {}", spec.name, spec.weight_at);
            assert!(app.world.get::<Vehicle>(e).unwrap().wheels.iter().all(|w| w.touching));
        }
    }

    /// Keeps a vehicle on north road 0.
    fn keep_to_road(world: &mut World, e: Entity, throttle: f32) {
        let t = *world.get::<Transform>(e).unwrap();
        let line = land::north(0);
        let ahead = t.translation + t.forward() * 14.0;
        let off = line.off(Vec2::new(ahead.x, ahead.z));
        let north = t.forward().z < 0.0;
        input(world, e, throttle, (off * if north { -0.12 } else { 0.12 }).clamp(-1.0, 1.0));
    }

    #[test]
    fn the_bus_is_quicker_on_a_road_than_in_a_field() {
        let mut app = app();
        let (at, heading) = road();
        let e = put(&mut app, &BUS, at, heading, 0.0);
        let mut at_10 = 0.0;
        run(&mut app, 24.0, |world, t| {
            keep_to_road(world, e, 1.0);
            if t < 10.0 {
                at_10 = world.get::<RigidBody>(e).unwrap().linear_velocity.length();
            }
        });
        let (_, on_road, lean) = state(&app, e);
        assert!(lean.abs() < 0.3);
        assert!((13.0..24.0).contains(&at_10), "{at_10} after ten seconds");
        assert!((24.0..36.0).contains(&on_road), "{on_road} on the road");
        let mut app = self::app();
        let e = put(&mut app, &BUS, soil(), 0.0, 0.0);
        run(&mut app, 9.0, |world, _| input(world, e, 1.0, 0.25));
        let (_, in_field, _) = state(&app, e);
        assert!(in_field < on_road * 0.75 && in_field > 7.0, "{in_field} in a field");
    }

    /// Turns hard at a speed and says how far it leant, and how it ended.
    fn swerve(spec: &'static Spec, at: Vec2, heading: f32, speed: f32) -> (f32, f32) {
        let mut app = app();
        let e = put(&mut app, spec, at, heading, speed);
        let mut most = 0.0f32;
        run(&mut app, 5.0, |world, t| {
            // One way and then the other, as someone would who had left it late.
            input(world, e, 0.3, if t < 1.3 { 1.0 } else { -1.0 });
            most = most.max(lean(world.get::<Transform>(e).unwrap().rotation).abs());
        });
        (most, state(&app, e).2.abs())
    }

    #[test]
    fn a_hard_swerve_at_speed_puts_the_bus_over_and_a_slow_one_does_not() {
        let (at, heading) = road();
        let (most, end) = swerve(&BUS, at, heading, 24.0);
        assert!(end > 1.0, "leant {most} and ended at {end}");
        let (most, _) = swerve(&BUS, at, heading, 9.0);
        assert!(most < 0.4, "leant {most} at a crawl");
        // A car stays on its wheels.
        let (most, _) = swerve(&CRUISER, at, heading, 24.0);
        assert!(most < 0.5, "the car leant {most}");
    }

    #[test]
    fn on_loose_soil_the_bus_slides_before_it_tips() {
        let (most, end) = swerve(&BUS, soil(), 0.4, 14.0);
        assert!(most < 0.6 && end < 0.4, "leant {most}, ended {end}");
    }

    #[test]
    fn a_burst_front_tyre_pulls_to_its_side() {
        let turned = |burst: Option<usize>| {
            let mut app = app();
            let e = put(&mut app, &BUS, soil(), 0.0, 14.0);
            if let Some(n) = burst {
                app.world.get_mut::<Vehicle>(e).unwrap().wheels[n].tyres = [0.0; 2];
            }
            run(&mut app, 2.5, |world, _| input(world, e, 0.5, 0.0));
            heading(app.world.get::<Transform>(e).unwrap().rotation)
        };
        let straight = turned(None);
        assert!(turned(Some(0)) < straight - 0.02 && turned(Some(1)) > straight + 0.02, "{} {straight} {}", turned(Some(0)), turned(Some(1)));
    }

    #[test]
    fn it_comes_to_rest_upside_down_and_does_not_sink_or_fly() {
        for turn in [1.6, 3.1] {
            let mut app = app();
            let at = soil();
            let e = put(&mut app, &BUS, at, 0.0, 12.0);
            {
                let t = app.world.get_mut::<Transform>(e).unwrap();
                t.translation.y += 2.5;
                t.rotation *= Quat::from_rotation_z(turn);
            }
            run(&mut app, 9.0, |_, _| {});
            let (place, speed, lean) = state(&app, e);
            let high = place.y - land::height(place.x, place.z);
            assert!(speed < 0.3, "still going at {speed}");
            assert!((0.7..2.4).contains(&high), "{high} above the ground");
            assert!(lean.abs() > 1.0, "{lean}");
        }
    }

    #[test]
    fn a_long_slow_frame_does_not_throw_it_about() {
        let mut app = app();
        app.world.resource_mut::<Time>().set_fixed_step(Some(std::time::Duration::from_millis(100)));
        let e = put(&mut app, &BUS, soil(), 0.0, 15.0);
        for _ in 0..60 {
            input(&mut app.world, e, 1.0, 0.3);
            app.update();
            let (place, speed, _) = state(&app, e);
            assert!(speed < 40.0 && (place.y - land::height(place.x, place.z)).abs() < 5.0);
        }
    }

    #[test]
    fn leaning_right_is_more_than_nought() {
        for heading in [0.0, 1.0, 3.0, -2.0] {
            let turn = Quat::from_rotation_y(-heading) * Quat::from_rotation_z(-0.3);
            assert!((lean(turn) - 0.3).abs() < 1e-3, "{}", lean(turn));
            assert!((self::heading(turn) - heading).abs() < 1e-3);
        }
        assert!((lean(Quat::from_rotation_z(3.0)).abs() - 3.0).abs() < 0.01);
    }
}
