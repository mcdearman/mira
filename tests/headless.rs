//! A scene run without a window, a graphics card or any assets, on the simulation clock: the
//! five checks of milestone 1 in `docs/SIMULATION_CLOCK.md`.
//!
//! ```sh
//! cargo test --test headless
//! ```
//!
//! The fixture is two bodies and no floor. One slides at 2 m/s with nothing acting on it. The
//! other is pushed at set ticks, by amounts drawn from the run's seeded random numbers, so
//! that inputs and random state both have to line up for two runs to agree.
//!
//! What "agree" means here: the same build, on the same machine, in one process. Nothing
//! here checks that another platform gets the same bits.

use std::time::Duration;

use mira::{
    app::{App, Stage},
    ecs::{Component, Entity, IntoSystems, Query, Res, ResMut, With},
    glam::Vec3,
    live::Live,
    physics::{Collider, PhysicsPlugin, PhysicsSettings, RigidBody, STEP},
    sim::{FrameRate, SimClock, SimRng},
    time::{FixedTime, Time, TimePlugin},
    transform::{Interpolate, Transform, TransformPlugin},
};

const HZ: u32 = 240;

#[derive(Clone, Copy, Debug, Default)]
struct Slider;
impl Component for Slider {}

#[derive(Clone, Copy, Debug, Default)]
struct Pushed;
impl Component for Pushed {}

/// Every tick's state, in order, as the fixed stages left it: `(tick, slider x, pushed body)`.
#[derive(Default)]
struct Record(Vec<(u64, f32, [f32; 6])>);

/// The inputs of a tick: a push at every 97th tick, its size drawn from the run's random
/// numbers. Read from the tick being stepped, so no frame rate can move it.
fn push_at_set_ticks(clock: Res<SimClock>, mut random: ResMut<SimRng>, mut bodies: Query<&mut RigidBody, With<Pushed>>) {
    if clock.tick() % 97 != 13 {
        return;
    }
    let push = Vec3::new(random.next_f32() - 0.5, random.next_f32(), random.next_f32() - 0.5) * 400.0;
    for mut body in &mut bodies {
        body.apply_impulse(push);
    }
}

fn record(clock: Res<SimClock>, sliders: Query<&Transform, With<Slider>>, pushed: Query<(&Transform, &RigidBody), With<Pushed>>, mut record: ResMut<Record>) {
    let x = sliders.iter().next().map_or(f32::NAN, |t| t.translation.x);
    let body = pushed.iter().next().map_or([f32::NAN; 6], |(t, b)| {
        let (p, v) = (t.translation, b.linear_velocity);
        [p.x, p.y, p.z, v.x, v.y, v.z]
    });
    // Stepping from tick N makes the state of tick N + 1.
    record.0.push((clock.tick() + 1, x, body));
}

struct Fixture {
    app: App,
    slider: Entity,
}

fn fixture() -> Fixture {
    let mut app = App::new();
    app.add_plugins(TimePlugin).add_plugins(TransformPlugin).add_plugins(PhysicsPlugin);
    app.set_tick_rate(HZ);
    app.insert_resource(SimRng::new(7));
    app.insert_resource(PhysicsSettings { gravity: Vec3::ZERO, ..Default::default() });
    app.init_resource::<Record>();
    app.add_systems(Stage::FixedUpdate, push_at_set_ticks.before(STEP));
    app.add_systems(Stage::FixedLast, record);
    let mut body = RigidBody::dynamic();
    body.linear_velocity = Vec3::new(2.0, 0.0, 0.0);
    body.linear_damping = 0.0;
    let slider = app.world.spawn((Transform::from_xyz(0.0, 0.0, 0.0), body, Collider::sphere(0.25), Slider, Interpolate::default()));
    let mut pushed = RigidBody::dynamic();
    pushed.linear_damping = 0.1;
    app.world.spawn((Transform::from_xyz(0.0, 0.0, 50.0), pushed, Collider::sphere(0.5), Pushed));
    Fixture { app, slider }
}

fn clock(app: &App) -> &SimClock {
    app.world.resource::<SimClock>()
}

fn slider_x(app: &App, slider: Entity) -> f32 {
    app.world.get::<Transform>(slider).unwrap().translation.x
}

/// The state of a tick, from a run's record.
fn at(record: &Record, tick: u64) -> (f32, [f32; 6]) {
    let &(_, x, body) = record.0.iter().find(|(t, ..)| *t == tick).unwrap_or_else(|| panic!("tick {tick} was not recorded"));
    (x, body)
}

fn bits(state: (f32, [f32; 6])) -> Vec<u32> {
    std::iter::once(state.0).chain(state.1).map(f32::to_bits).collect()
}

/// Check 1: A body at x = 0 moving at 2 m/s is at x = 20 m after 2,400 ticks at 240 Hz, run with
/// no window and no frames at all.
#[test]
fn headless_execution() {
    let Fixture { mut app, slider } = fixture();
    let stepped = app.run_to_tick(2400);
    assert_eq!(stepped, 2400);
    assert_eq!(clock(&app).tick(), 2400);
    assert_eq!(clock(&app).seconds(), 10.0);
    let x = slider_x(&app, slider);
    // f32 positions summed 2,400 times: a millimetre is far more than they drift.
    assert!((x - 20.0).abs() < 1e-3, "x = {x}");
    // No frame ran: the frame clock never moved.
    assert_eq!(app.world.resource::<Time>().frame_count(), 0);
}

/// Check 2: Frames of 30, 60 and 144 a second, fed the same tick-indexed inputs, reach the same
/// state at the same tick, bit for bit; and so does the headless runner.
#[test]
fn frame_independence() {
    const TICK: u64 = 600;
    let mut runs = Vec::new();
    for fps in [30u64, 60, 144] {
        let Fixture { mut app, .. } = fixture();
        app.world.resource_mut::<Time>().set_fixed_step(Some(Duration::from_nanos(1_000_000_000 / fps)));
        // 240 Hz at 30 frames a second is eight ticks a frame: the catch-up limit must not bite.
        app.world.resource_mut::<FixedTime>().max_steps = 16;
        while clock(&app).tick() < TICK {
            app.update();
        }
        assert_eq!(app.world.resource::<FixedTime>().dropped_ticks(), 0, "{fps} fps dropped ticks");
        runs.push((fps, bits(at(app.world.resource::<Record>(), TICK))));
    }
    let Fixture { mut app, .. } = fixture();
    app.run_to_tick(TICK);
    let headless = bits(at(app.world.resource::<Record>(), TICK));
    for (fps, state) in &runs {
        assert_eq!(state, &headless, "{fps} fps differs from the headless run at tick {TICK}");
    }
    // The pushes did happen: the pushed body moved.
    let (_, body) = at(app.world.resource::<Record>(), TICK);
    assert!(Vec3::new(body[3], body[4], body[5]).length() > 0.1, "{body:?}");
}

/// Check 3: Paused, frames advance no ticks; a single step advances one; reset puts back the first
/// state, clock and random numbers, and the run from there is the same run again.
#[test]
fn pause_step_and_reset() {
    let Fixture { mut app, slider } = fixture();
    app.world.resource_mut::<Time>().set_fixed_step(Some(Duration::from_millis(16)));
    app.keep_start();
    let random_at_start = app.world.resource::<SimRng>().clone();

    app.world.resource_mut::<Live>().pause();
    for _ in 0..10 {
        app.update();
    }
    assert_eq!(clock(&app).tick(), 0, "a paused game stepped");

    app.world.resource_mut::<Live>().step_ticks(1);
    app.update();
    assert_eq!(clock(&app).tick(), 1, "one step is one tick");
    app.update();
    assert_eq!(clock(&app).tick(), 1, "paused again after the step");

    app.world.resource_mut::<Live>().resume();
    while clock(&app).tick() < 500 {
        app.update();
    }
    let first = bits(at(app.world.resource::<Record>(), 500));
    assert_ne!(app.world.resource::<SimRng>(), &random_at_start, "the pushes drew no random numbers");

    app.reset();
    assert_eq!(clock(&app).tick(), 0);
    assert_eq!(slider_x(&app, slider), 0.0);
    assert_eq!(app.world.resource::<SimRng>(), &random_at_start);
    assert_eq!(app.world.resource::<FixedTime>().overstep_fraction(), 0.0);

    app.world.resource_mut::<Record>().0.clear();
    app.run_to_tick(500);
    assert_eq!(bits(at(app.world.resource::<Record>(), 500)), first, "the run after reset differs");
}

/// Check 4: A stalled frame steps at most `max_steps` ticks and counts the whole ticks it let go;
/// the headless runner asked for the same span visits every tick.
#[test]
fn stall() {
    let Fixture { mut app, .. } = fixture();
    app.world.resource_mut::<FixedTime>().max_steps = 8;
    app.world.resource_mut::<Time>().set_fixed_step(Some(Duration::from_secs(2)));
    app.update();
    assert_eq!(clock(&app).tick(), 8, "a two-second frame steps at most eight ticks");
    let fixed = app.world.resource::<FixedTime>();
    // A 240 Hz tick is 4,166,667 ns to the nanosecond, so two seconds hold 479 whole ticks
    // and a little: 8 run, 471 let go and counted, and less than a tick kept.
    assert_eq!(fixed.dropped_ticks(), 471);
    assert!(fixed.overstep_fraction() < 1.0);

    let Fixture { mut app, .. } = fixture();
    assert_eq!(app.run_to_tick(480), 480);
    let ticks: Vec<u64> = app.world.resource::<Record>().0.iter().map(|(t, ..)| *t).collect();
    assert_eq!(ticks, (1..=480).collect::<Vec<_>>(), "the headless runner skipped or repeated a tick");
}

/// Check 5: A 24 fps shot of ten seconds at 240 Hz samples ticks 0, 10, .. 2,390 and ends at 2,400;
/// reading a sample, however often, changes neither the simulation nor its random numbers.
#[test]
fn sampling() {
    let Fixture { mut app, slider } = fixture();
    let rate = FrameRate::new(24, 1);
    for frame in 0..240u64 {
        let sample = clock(&app).sample_frame(frame, rate);
        assert_eq!(sample.tick, frame * 10);
        assert_eq!(sample.fraction, 0.0);
        app.run_to_tick(sample.tick);
        let before = (app.world.resource::<Record>().0.len(), app.world.resource::<SimRng>().clone(), slider_x(&app, slider), clock(&app).tick());
        let read: Vec<Transform> = (0..3).map(|_| mira::sim::sampled_transform(&app.world, slider, sample).unwrap()).collect();
        assert!(read.windows(2).all(|pair| pair[0] == pair[1]));
        assert!((read[0].translation.x - sample.tick as f32 * 2.0 / HZ as f32).abs() < 1e-3);
        let after = (app.world.resource::<Record>().0.len(), app.world.resource::<SimRng>().clone(), slider_x(&app, slider), clock(&app).tick());
        assert_eq!(before, after, "reading a sample changed the simulation");
    }
    app.run_to_tick(2400);
    assert_eq!(clock(&app).tick(), 2400);

    // A frame rate that is not whole: 23.976 (24000/1001) lands between ticks, and each frame's
    // tick comes from its index, not from adding up a rounded frame length.
    let ntsc = FrameRate::new(24_000, 1001);
    let sample = clock(&app).sample_frame(239, ntsc);
    // 239 * 1001 / 24000 s * 240 Hz = 2392.39 ticks.
    assert_eq!(sample.tick, 2392);
    assert!((sample.fraction - 0.39).abs() < 1e-9, "{}", sample.fraction);
    // Between the last two ticks: the pose half way between them.
    let mid = clock(&app).sample_seconds(2399.5 / HZ as f64);
    assert_eq!((mid.tick, mid.fraction), (2399, 0.5));
    let x = mira::sim::sampled_transform(&app.world, slider, mid).unwrap().translation.x;
    assert!((x - 2399.5 * 2.0 / HZ as f32).abs() < 1e-3, "{x}");
    // A moment no longer held is not made up.
    assert!(mira::sim::sampled_transform(&app.world, slider, clock(&app).sample_seconds(1.0)).is_none());
}

// ---- What the simulation reads from outside its bodies: the wind, and fixed colliders.

mod windy_and_grounded {
    use std::time::Duration;

    use mira::{
        app::{App, Stage},
        ecs::{Query, Res, ResMut},
        glam::Vec3,
        physics::{soft::cloth::{Cloth, ClothState}, Air, Collider, PhysicsPlugin, RigidBody, Wind},
        sim::SimClock,
        time::{FixedTime, Time, TimePlugin},
        transform::{Transform, TransformPlugin},
    };

    const HZ: u32 = 240;

    /// Each tick: the wind the step blew at a fixed place, and every cloth point and body.
    #[derive(Default)]
    struct Seen(Vec<(u64, Vec<u32>)>);

    fn see(clock: Res<SimClock>, air: Res<Air>, cloths: Query<&ClothState>, bodies: Query<(&Transform, &RigidBody)>, mut seen: ResMut<Seen>) {
        let mut bits: Vec<u32> = air.now(Vec3::new(3.0, 4.0, 0.0)).to_array().into_iter().map(f32::to_bits).collect();
        for cloth in &cloths {
            bits.extend(cloth.points.iter().flat_map(|p| p.to_array()).map(f32::to_bits));
        }
        for (place, body) in &bodies {
            bits.extend(place.translation.to_array().into_iter().chain(body.linear_velocity.to_array()).map(f32::to_bits));
        }
        seen.0.push((clock.tick() + 1, bits));
    }

    /// A gusty day, a flag on its pole, and a box dropped on the ground.
    fn scene() -> App {
        let mut app = App::new();
        app.add_plugins(TimePlugin).add_plugins(TransformPlugin).add_plugins(PhysicsPlugin);
        app.set_tick_rate(HZ);
        app.init_resource::<Seen>();
        app.add_systems(Stage::FixedLast, see);
        app.world.spawn((Transform::IDENTITY, Collider::ground()));
        app.world.spawn(Wind { speed: 9.0, toward: 90.0, gusts: 0.9, turbulence: 0.6, ..Wind::default() });
        app.world.spawn((Transform::from_xyz(-3.0, 0.0, 0.0), Cloth::flag()));
        app.world.spawn((Transform::from_xyz(4.0, 1.5, 2.0), RigidBody::dynamic(), Collider::cuboid(Vec3::splat(0.3))));
        app
    }

    fn at(app: &App, tick: u64) -> Vec<u32> {
        app.world.resource::<Seen>().0.iter().find(|(t, _)| *t == tick).unwrap_or_else(|| panic!("tick {tick} not seen")).1.clone()
    }

    /// The wind's gusts are timed by the simulation's ticks: a gusty scene with a flag and a box
    /// on the ground is the same, bit for bit, at 30, 60 and 144 frames a second and headless.
    #[test]
    fn a_windy_scene_is_the_same_at_every_frame_rate_and_headless() {
        const TICK: u64 = 480;
        let mut headless = scene();
        headless.run_to_tick(TICK);
        let want = at(&headless, TICK);
        for fps in [30u64, 60, 144] {
            let mut app = scene();
            app.world.resource_mut::<Time>().set_fixed_step(Some(Duration::from_nanos(1_000_000_000 / fps)));
            app.world.resource_mut::<FixedTime>().max_steps = 16;
            while app.world.resource::<SimClock>().tick() < TICK {
                app.update();
            }
            assert!(at(&app, TICK) == want, "{fps} fps differs from the headless run at tick {TICK}");
        }
        // The gusts did change over the run: the air at the same place differs from the start.
        assert_ne!(at(&headless, 1)[..3], want[..3], "the wind never changed");
    }

    /// Headless, with no frame ever run, a box dropped on the ground lands on it and stays.
    #[test]
    fn a_headless_body_lands_on_the_ground_and_stays() {
        let mut app = App::new();
        app.add_plugins(TimePlugin).add_plugins(TransformPlugin).add_plugins(PhysicsPlugin);
        app.set_tick_rate(HZ);
        app.world.spawn((Transform::IDENTITY, Collider::ground()));
        let body = app.world.spawn((Transform::from_xyz(0.0, 2.0, 0.0), RigidBody::dynamic(), Collider::cuboid(Vec3::splat(0.25))));
        app.run_to_tick(3 * HZ as u64);
        let y = app.world.get::<Transform>(body).unwrap().translation.y;
        assert!((y - 0.25).abs() < 0.02, "the box is at y = {y}, not resting on the ground");
        app.run_to_tick(6 * HZ as u64);
        let later = app.world.get::<Transform>(body).unwrap().translation.y;
        assert!((later - y).abs() < 1e-3, "the box moved from {y} to {later} at rest");
        assert_eq!(app.world.resource::<Time>().frame_count(), 0);
    }

    /// A game's very first frame: a floor put down before the run holds up what rests on it
    /// from the frame's first tick. Sixteen ticks in one frame, with no floor, would let a box
    /// resting on it fall 2 cm and gather 0.65 m/s before the next frame found the floor.
    #[test]
    fn the_first_frames_ticks_see_the_floor() {
        let mut app = App::new();
        app.add_plugins(TimePlugin).add_plugins(TransformPlugin).add_plugins(PhysicsPlugin);
        app.set_tick_rate(HZ);
        app.world.resource_mut::<FixedTime>().max_steps = 16;
        // A frame of 67 ms: 16 ticks and a little over.
        app.world.resource_mut::<Time>().set_fixed_step(Some(Duration::from_millis(67)));
        app.world.spawn((Transform::IDENTITY, Collider::ground()));
        let body = app.world.spawn((Transform::from_xyz(0.0, 0.25, 0.0), RigidBody::dynamic(), Collider::cuboid(Vec3::splat(0.25))));
        app.update();
        assert_eq!(app.world.resource::<SimClock>().tick(), 16, "one frame of 16 ticks");
        let y = app.world.get::<Transform>(body).unwrap().translation.y;
        let fall = app.world.get::<RigidBody>(body).unwrap().linear_velocity.y;
        assert!((y - 0.25).abs() < 0.005 && fall > -0.05, "the box is at y = {y}, going {fall} m/s: the floor wasn't there");
    }
}

/// Actors and navigators walk on the simulation's ticks: a walk comes out the same at any frame
/// rate, and in a run with no frames at all.
mod walking {
    use std::time::Duration;

    use mira::{
        actor::{Actor, ActorPlugin, Beat, Mark},
        app::{App, Stage},
        ecs::{Entity, Query, Res, ResMut, With},
        glam::{Vec2, Vec3},
        nav::{NavGrid, NavPlugin, Navigator},
        physics::{CharacterController, Collider, PhysicsPlugin},
        sim::SimClock,
        time::{FixedTime, Time, TimePlugin},
        transform::{Name, Transform, TransformPlugin},
    };

    const HZ: u32 = 60;
    /// Fifteen seconds: long enough for everyone to get where they are going.
    const TICK: u64 = 900;

    /// Each tick: where everyone who walks is, and which way they face.
    #[derive(Default)]
    struct Seen(Vec<(u64, Vec<u32>)>);

    fn see(clock: Res<SimClock>, walkers: Query<&Transform, With<Navigator>>, actors: Query<&Transform, With<Actor>>, mut seen: ResMut<Seen>) {
        let bits = walkers
            .iter()
            .chain(actors.iter())
            .flat_map(|at| at.translation.to_array().into_iter().chain(at.rotation.to_array()))
            .map(f32::to_bits)
            .collect();
        seen.0.push((clock.tick() + 1, bits));
    }

    struct Scene {
        app: App,
        actor: Entity,
        passers: [Entity; 2],
        driven: Entity,
    }

    /// A floor twenty metres square with a wall across the middle and a gap at the left end. An actor
    /// crosses to a mark beyond the wall after a pause and with a stop on the way; two walkers
    /// walk at each other along one line and pass; one with a character controller (moved by the
    /// physics step) goes round the wall.
    fn scene() -> Scene {
        let mut app = App::new();
        app.add_plugins(TimePlugin).add_plugins(TransformPlugin).add_plugins(PhysicsPlugin).add_plugins(NavPlugin).add_plugins(ActorPlugin);
        app.set_tick_rate(HZ);
        app.init_resource::<Seen>();
        app.add_systems(Stage::FixedLast, see);
        let mut grid = NavGrid::flat(Vec2::ZERO, 1.0, 20, 20, 0.0);
        for x in 3..20 {
            grid.set((x, 10), None);
        }
        app.world.insert_resource(grid);
        app.world.spawn((Transform::IDENTITY, Collider::ground()));
        app.world.spawn((Name::new("window"), Mark::default(), Transform::from_xyz(5.5, 0.0, 16.5)));
        let actor = app.world.spawn((
            Name::new("Marcus"),
            Actor::new("A senator").with_walk_speed(1.3),
            Beat { pause: 0.4, stops: 1, pace: 1.5, ..Beat::go_to("window") },
            Transform::from_xyz(5.5, 0.0, 3.5),
        ));
        let walker = |app: &mut App, from: Vec3, to: Vec3| {
            let mut nav = Navigator::new(1.7);
            nav.go_to(to);
            app.world.spawn((Transform::from_translation(from), nav))
        };
        let (left, right) = (Vec3::new(2.5, 0.0, 6.5), Vec3::new(17.5, 0.0, 6.5));
        let passers = [walker(&mut app, left, right), walker(&mut app, right, left)];
        let mut nav = Navigator::new(3.0);
        nav.go_to(Vec3::new(8.5, 0.9, 15.5));
        let driven = app.world.spawn((Transform::from_xyz(8.5, 0.9, 4.5), nav, CharacterController::new(1.8, 0.3)));
        Scene { app, actor, passers, driven }
    }

    fn at(app: &App, tick: u64) -> Vec<u32> {
        app.world.resource::<Seen>().0.iter().find(|(t, _)| *t == tick).unwrap_or_else(|| panic!("tick {tick} not seen")).1.clone()
    }

    /// An actor and three navigators end in the same place, facing the same way, bit for bit,
    /// at 30, 60 and 144 frames a second and headless; and they did get where they were going.
    #[test]
    fn a_walk_is_the_same_at_every_frame_rate_and_headless() {
        let Scene { app: mut headless, actor, passers, driven } = scene();
        headless.run_to_tick(TICK);
        let want = at(&headless, TICK);
        for fps in [30u64, 60, 144] {
            let mut app = scene().app;
            app.world.resource_mut::<Time>().set_fixed_step(Some(Duration::from_nanos(1_000_000_000 / fps)));
            app.world.resource_mut::<FixedTime>().max_steps = 16;
            while app.world.resource::<SimClock>().tick() < TICK {
                app.update();
            }
            assert!(at(&app, TICK) == want, "{fps} fps differs from the headless run at tick {TICK}");
        }
        let world = &headless.world;
        assert_eq!(world.resource::<Time>().frame_count(), 0, "headless ran no frame");
        let place = |entity: Entity| world.get::<Transform>(entity).unwrap().translation;
        assert!(Vec2::new(place(actor).x - 5.5, place(actor).z - 16.5).length() < 0.3, "the actor ended at {}", place(actor));
        assert_eq!(world.get::<Actor>(actor).unwrap().phase(), "there");
        for passer in passers {
            assert!(world.get::<Navigator>(passer).unwrap().arrived, "a passer ended at {}", place(passer));
        }
        let driven_at = place(driven);
        assert!(Vec2::new(driven_at.x - 8.5, driven_at.z - 15.5).length() < 0.5, "the driven walker ended at {driven_at}");
    }
}
