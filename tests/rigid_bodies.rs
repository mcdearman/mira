//! Rigid bodies on the simulation clock, run without a window, a graphics card or any assets:
//! the checks of milestone 2 in `docs/RIGID_BODIES.md`.
//!
//! ```sh
//! cargo test --test rigid_bodies
//! ```
//!
//! Every check runs at 240 ticks a second with the solver's default settings (12 passes a
//! step, contact margin 2 cm) unless it says otherwise, and states its tolerance where it
//! asserts. "The same" means the same build on the same machine, in one process.

use std::time::Duration;

use mira::{
    app::{App, Stage},
    ecs::{Component, Entity, IntoSystems, Query, Res},
    glam::{Quat, Vec3},
    physics::{Collider, KinematicTarget, PhysicsPlugin, PhysicsSettings, RigidBody, TARGETS},
    sim::SimClock,
    time::{Time, TimePlugin},
    transform::{GlobalTransform, Interpolate, Parent, Transform, TransformPlugin},
};

const HZ: u32 = 240;
const DT: f32 = 1.0 / HZ as f32;
const G: f32 = -9.81;

fn world() -> App {
    let mut app = App::new();
    app.add_plugins(TimePlugin).add_plugins(TransformPlugin).add_plugins(PhysicsPlugin);
    app.set_tick_rate(HZ);
    app
}

/// A body with nothing slowing it: no damping, so its motion can be compared with the sums.
fn undamped(mut body: RigidBody) -> RigidBody {
    body.linear_damping = 0.0;
    body.angular_damping = 0.0;
    body
}

fn at(app: &App, entity: Entity) -> Transform {
    *app.world.get::<Transform>(entity).expect("a transform")
}

fn body(app: &App, entity: Entity) -> RigidBody {
    app.world.get::<RigidBody>(entity).expect("a body").clone()
}

// ---- Free fall.

/// Dropped from rest 100 m up, a ball falls as the step integrates it (semi-implicit Euler:
/// velocity first, then position), to 2 mm of its sum (f32 rounding over 720 steps) after one, two and three seconds, and to
/// within that scheme's known lag behind the exact fall, g·dt·t/2 (2 cm after a second at
/// 240 Hz), plus 1 mm.
#[test]
fn free_fall_matches_the_analytic_answer() {
    let mut app = world();
    let ball = app.world.spawn((Transform::from_xyz(0.0, 100.0, 0.0), undamped(RigidBody::dynamic()), Collider::sphere(0.1)));
    for seconds in [1u64, 2, 3] {
        let n = seconds * HZ as u64;
        app.run_to_tick(n);
        let t = n as f32 * DT;
        let y = at(&app, ball).translation.y;
        let v = body(&app, ball).linear_velocity.y;
        // After n ticks: v = g·n·dt, y = y0 + g·dt²·n(n+1)/2.
        let n = n as f32;
        let stepped = 100.0 + G * DT * DT * n * (n + 1.0) / 2.0;
        let exact = 100.0 + G * t * t / 2.0;
        assert!((y - stepped).abs() < 2e-3, "y {y} against the stepped sum {stepped} after {seconds} s");
        assert!((v - G * t).abs() < 1e-3, "v {v} against {} after {seconds} s", G * t);
        let lag = (G * DT * t / 2.0).abs();
        assert!((y - exact).abs() <= lag + 1e-3, "y {y} is {} from the exact {exact}, more than the lag {lag}", (y - exact).abs());
        let sideways = at(&app, ball).translation.x.hypot(at(&app, ball).translation.z);
        assert_eq!(sideways, 0.0, "a ball dropped straight falls straight");
    }
}

// ---- A stack settling on a floor.

/// Four half-metre crates put down 2 mm apart above the ground settle in a column and sleep:
/// each ends within 2.5 cm of resting on the one below (the solver keeps bodies up to its 2 cm
/// margin apart), within 1 cm of the column sideways (the top one drifts about 6 mm as the
/// solver takes contact points in turn), turned less than a degree, and still.
#[test]
fn a_stack_settles_on_the_floor() {
    let mut app = world();
    app.world.spawn((Transform::IDENTITY, Collider::ground()));
    let half = 0.25;
    let crates: Vec<Entity> = (0..4)
        .map(|i| {
            let y = half + i as f32 * (2.0 * half + 0.002) + 0.002;
            app.world.spawn((Transform::from_xyz(0.0, y, 0.0), RigidBody::dynamic(), Collider::cuboid(Vec3::splat(half))))
        })
        .collect();
    app.run_to_tick(5 * HZ as u64);
    let mut below = 0.0;
    for (i, &c) in crates.iter().enumerate() {
        let place = at(&app, c);
        let resting = below + half;
        assert!((place.translation.y - resting).abs() < 0.025, "crate {i} at y {} rests at {resting}", place.translation.y);
        assert!(place.translation.x.hypot(place.translation.z) < 0.01, "crate {i} slid {:?}", place.translation);
        assert!(place.rotation.angle_between(Quat::IDENTITY) < 1f32.to_radians(), "crate {i} turned");
        let b = body(&app, c);
        assert!(b.is_sleeping() || b.linear_velocity.length() < 0.01, "crate {i} still moving at {}", b.linear_velocity);
        below = place.translation.y + half;
    }
}

// ---- A moving platform carrying a body.

#[derive(Clone, Copy, Debug)]
struct Lift {
    from: Vec3,
    speed: Vec3,
    starts: u64,
}
impl Component for Lift {}

/// How far a lift has gone `t` seconds after it starts, at `speed` 1: it speeds up at 1 m/s²
/// for a second (gently enough for friction to carry what is on it), then goes on at 1 m/s.
fn gone(t: f32) -> f32 {
    if t < 1.0 { 0.5 * t * t } else { t - 0.5 }
}

/// What animation does for a kinematic body: says where it is to be at the end of the tick.
fn drive_lifts(clock: Res<SimClock>, mut lifts: Query<(&Lift, &mut KinematicTarget)>) {
    for (lift, mut target) in &mut lifts {
        let t = (clock.tick() + 1).saturating_sub(lift.starts) as f32 * DT;
        target.position = lift.from + lift.speed * gone(t);
    }
}

fn platform(app: &mut App, from: Vec3, speed: Vec3, starts: u64) -> Entity {
    app.add_systems(Stage::FixedUpdate, drive_lifts.in_set(TARGETS));
    app.world
        .spawn((
            Transform::from_translation(from),
            RigidBody::kinematic(),
            Collider::cuboid(Vec3::new(2.0, 0.1, 2.0)),
            KinematicTarget::at(from, Quat::IDENTITY),
            Lift { from, speed, starts },
        ))

}

/// A crate settles on a platform for a second and falls asleep; then the platform carries it
/// along, speeding up to 1 m/s and going on at that, 1.5 m in two seconds. The crate wakes and
/// goes with it, to 1 cm, at its speed, to 1 cm/s, and stays on top, to 2.5 mm.
#[test]
fn a_moving_platform_carries_a_body() {
    let mut app = world();
    let lift = platform(&mut app, Vec3::new(0.0, 1.0, 0.0), Vec3::new(1.0, 0.0, 0.0), HZ as u64);
    let on = app.world.spawn((Transform::from_xyz(0.0, 1.0 + 0.1 + 0.25 + 0.002, 0.0), RigidBody::dynamic(), Collider::cuboid(Vec3::splat(0.25))));
    app.run_to_tick(HZ as u64);
    let settled = at(&app, on).translation;
    app.run_to_tick(3 * HZ as u64);
    let carried = at(&app, on).translation - settled;
    let moved = at(&app, lift).translation - Vec3::new(0.0, 1.0, 0.0);
    assert!((moved - Vec3::new(1.5, 0.0, 0.0)).length() < 1e-4, "the platform is where it was sent: {moved}");
    assert!((carried - moved).length() < 0.01, "carried {carried} as the platform moved {moved}");
    let speed = body(&app, on).linear_velocity;
    assert!((speed - Vec3::X).length() < 0.01, "going at {speed} on a platform going at 1 m/s");
    assert!(carried.y.abs() < 0.0025, "rose or sank {} on the platform", carried.y);
}

/// A platform lifting what stands on it, speeding up to 0.5 m/s, raises it with it: 0.75 m in
/// two seconds, to 1 cm.
#[test]
fn a_lifting_platform_raises_a_body() {
    let mut app = world();
    platform(&mut app, Vec3::ZERO, Vec3::new(0.0, 0.5, 0.0), HZ as u64);
    let on = app.world.spawn((Transform::from_xyz(0.0, 0.1 + 0.25 + 0.002, 0.0), RigidBody::dynamic(), Collider::cuboid(Vec3::splat(0.25))));
    app.run_to_tick(HZ as u64);
    let settled = at(&app, on).translation;
    app.run_to_tick(3 * HZ as u64);
    let raised = at(&app, on).translation - settled;
    assert!((raised.y - 0.75).abs() < 0.01 && raised.x.hypot(raised.z) < 0.01, "raised {raised} as the platform rose 0.75 m");
}

// ---- Who writes each transform.

#[derive(Clone, Copy, Debug)]
struct Spinner {
    velocity: Vec3,
    spin: Vec3,
}
impl Component for Spinner {}

fn drive_spinners(clock: Res<SimClock>, mut spinners: Query<(&Spinner, &mut KinematicTarget)>) {
    let t = (clock.tick() + 1) as f32 * DT;
    for (spinner, mut target) in &mut spinners {
        target.position = spinner.velocity * t;
        target.rotation = Quat::from_scaled_axis(spinner.spin * t);
    }
}

/// Animation sets the target before the tick and the tick ends with the kinematic body exactly
/// there (1e-5 m, 1e-5 rad), with the velocities that took it there in its `RigidBody`.
#[test]
fn a_kinematic_body_ends_each_tick_on_its_target() {
    let mut app = world();
    app.add_systems(Stage::FixedUpdate, drive_spinners.in_set(TARGETS));
    let spinner = Spinner { velocity: Vec3::new(3.0, 0.0, 1.0), spin: Vec3::new(0.0, 0.0, 2.0) };
    let thing = app
        .world
        .spawn((Transform::IDENTITY, RigidBody::kinematic(), Collider::cuboid(Vec3::splat(0.2)), KinematicTarget::default(), spinner))
        ;
    for tick in [1u64, 30, 60] {
        app.run_to_tick(tick);
        let t = tick as f32 * DT;
        let place = at(&app, thing);
        assert!((place.translation - spinner.velocity * t).length() < 1e-5, "at {} at tick {tick}", place.translation);
        assert!(place.rotation.angle_between(Quat::from_scaled_axis(spinner.spin * t)) < 1e-5, "turned wrong at tick {tick}");
        let b = body(&app, thing);
        assert!((b.linear_velocity - spinner.velocity).length() < 1e-3, "v {}", b.linear_velocity);
        assert!((b.angular_velocity - spinner.spin).length() < 1e-3, "w {}", b.angular_velocity);
    }
}

/// An animated body let go keeps the pose it was let go in and the velocity it had: the first
/// free tick starts from there and goes on at that speed and spin (to 1e-3), with nothing else
/// acting on it.
#[test]
fn a_released_body_keeps_its_pose_and_velocity() {
    let mut app = world();
    app.insert_resource(PhysicsSettings { gravity: Vec3::ZERO, ..Default::default() });
    app.add_systems(Stage::FixedUpdate, drive_spinners.in_set(TARGETS));
    let spinner = Spinner { velocity: Vec3::new(3.0, 0.0, 0.0), spin: Vec3::new(0.0, 0.0, 2.0) };
    let thing = app
        .world
        .spawn((Transform::IDENTITY, undamped(RigidBody::kinematic()), Collider::cuboid(Vec3::splat(0.2)), KinematicTarget::default(), spinner))
        ;
    app.run_to_tick(60);
    let released = at(&app, thing);
    app.world.get_mut::<RigidBody>(thing).expect("a body").release();
    app.world.remove::<Spinner>(thing);
    let b = body(&app, thing);
    assert_eq!(b.kind, mira::physics::BodyKind::Dynamic);
    app.run_to_tick(61);
    let after = at(&app, thing);
    let b = body(&app, thing);
    assert!((b.linear_velocity - spinner.velocity).length() < 1e-3, "v after release {}", b.linear_velocity);
    assert!((b.angular_velocity - spinner.spin).length() < 1e-3, "w after release {}", b.angular_velocity);
    assert!((after.translation - (released.translation + spinner.velocity * DT)).length() < 1e-4, "jumped from {} to {}", released.translation, after.translation);
    let turned = (after.rotation * released.rotation.inverse()).to_scaled_axis();
    assert!((turned - spinner.spin * DT).length() < 1e-3, "turned {turned} in the first free tick");
}

/// A dynamic body under a parent falls in the world, not in its parent's space: under a parent
/// turned a quarter round, a ball still falls straight down, to 1e-3 m of a root ball beside it.
#[test]
fn a_parented_body_falls_in_the_world() {
    let mut app = world();
    let parent = app.world.spawn(Transform { translation: Vec3::new(10.0, 0.0, 0.0), rotation: Quat::from_rotation_z(std::f32::consts::FRAC_PI_2), scale: Vec3::ONE });
    // Locally 20 m out along the parent's x, which is straight up in the world: (10, 20, 0).
    let child = app.world.spawn((Transform::from_xyz(20.0, 0.0, 0.0), Parent(parent), undamped(RigidBody::dynamic()), Collider::sphere(0.1)));
    let root = app.world.spawn((Transform::from_xyz(-10.0, 20.0, 0.0), undamped(RigidBody::dynamic()), Collider::sphere(0.1)));
    app.run_to_tick(HZ as u64);
    let place = app.world.get::<Transform>(parent).expect("the parent").matrix() * at(&app, child).matrix();
    let world = place.w_axis.truncate();
    let beside = at(&app, root).translation;
    assert!((world - (beside + Vec3::new(20.0, 0.0, 0.0))).length() < 1e-3, "the parented ball is at {world}, the root one at {beside}");
}

#[derive(Clone, Copy, Debug)]
struct Drawn;
impl Component for Drawn {}

/// Drawing blends between ticks only where it is drawn: with frames that fall between ticks,
/// an interpolated body's `Transform` is still the pose the last tick left, and its
/// `GlobalTransform` is the blend of the last two.
#[test]
fn drawing_writes_only_what_is_drawn() {
    let mut app = world();
    app.set_tick_rate(60);
    app.insert_resource(PhysicsSettings { gravity: Vec3::ZERO, ..Default::default() });
    let mut moving = undamped(RigidBody::dynamic());
    moving.linear_velocity = Vec3::new(6.0, 0.0, 0.0);
    let thing = app.world.spawn((Transform::IDENTITY, moving, Collider::sphere(0.1), Interpolate::default(), Drawn));
    // 40 frames a second against 60 ticks: each frame ends part of the way into a tick.
    app.world.resource_mut::<Time>().set_fixed_step(Some(Duration::from_secs_f64(1.0 / 40.0)));
    let mut blended = 0;
    for _ in 0..20 {
        app.update();
        let steps = app.world.get::<Interpolate>(thing).and_then(Interpolate::steps);
        let Some((previous, current)) = steps else { continue };
        let place = at(&app, thing);
        assert_eq!(place.translation, current.translation, "the Transform is the simulated pose");
        let drawn = app.world.get::<GlobalTransform>(thing).expect("drawn").0.w_axis.x;
        assert!(drawn >= previous.translation.x - 1e-6 && drawn <= current.translation.x + 1e-6, "drawn at {drawn}, between {} and {}", previous.translation.x, current.translation.x);
        if (drawn - current.translation.x).abs() > 1e-4 {
            blended += 1;
        }
    }
    assert!(blended > 5, "drawing blended between ticks in only {blended} frames");
}

