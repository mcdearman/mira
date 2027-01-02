//! Takes baked from a real run and played back with no solver: milestone 3's core in
//! `docs/TAKES.md`.
//!
//! ```sh
//! cargo test --test takes
//! ```
//!
//! The fixture is a floor, a box dropped on a box, two balls rolled into each other, a ball
//! that is taken away partway through, one that is put in partway through, and one that jumps.
//! It runs at 240 Hz with no window, as `tests/headless.rs` does.
//!
//! What "the same" means here: the same build, on the same machine, in one process.

use std::{path::PathBuf, sync::Arc, time::Duration};

use mira::{
    app::{App, Stage},
    ecs::{Entity, IntoSystems, World},
    glam::{Quat, Vec3},
    physics::{Collider, PhysicsPlugin, PhysicsWorld, RigidBody, STEP},
    render::{Camera, DirectionalLight, Material, PointLight, ResetHistory},
    sim::{FrameRate, Sample, SimClock, SimRng},
    take::{Baker, Playback, PlaybackStats, Proxy, Take, TakePlugin, Teleported, BAKE},
    time::{Time, TimePlugin},
    transform::{GlobalTransform, Interpolate, Name, Transform, TransformPlugin},
};

const HZ: u32 = 240;
/// Two seconds.
const END: u64 = 480;
/// Stepping from this tick takes the doomed ball away: it is gone at the tick after.
const DOOM: u64 = 150;
/// Stepping from this tick puts the late ball in.
const BIRTH: u64 = 200;
/// Stepping from this tick moves the jumper ten metres up at once.
const JUMP: u64 = 250;

/// Every tick's settled transform of every body, by name: `(tick, name, transform)`.
#[derive(Default)]
struct Live(Vec<(u64, String, Transform)>);

fn record(world: &mut World) {
    let tick = world.resource::<SimClock>().tick() + 1;
    let mut now: Vec<(u64, String, Transform)> =
        world.query::<(&Name, &Transform, &RigidBody)>().iter().map(|(n, t, _)| (tick, n.0.clone(), *t)).collect();
    world.resource_mut::<Live>().0.append(&mut now);
}

fn named(world: &mut World, name: &str) -> Option<Entity> {
    world.query::<(Entity, &Name)>().iter().find(|(_, n)| n.0 == name).map(|(e, _)| e)
}

/// The inputs of the run, by tick: a ball taken away, one put in, one moved by a jump.
fn script(world: &mut World) {
    let tick = world.resource::<SimClock>().tick();
    if tick == DOOM {
        let doomed = named(world, "doomed").unwrap();
        world.despawn(doomed);
    }
    if tick == BIRTH {
        let mut body = RigidBody::dynamic();
        body.linear_velocity = Vec3::new(0.0, 0.0, -2.0);
        world.spawn((Transform::from_xyz(-4.0, 1.0, 4.0), body, Collider::sphere(0.3), Name::new("late")));
    }
    if tick == JUMP {
        let jumper = named(world, "jumper").unwrap();
        world.get_mut::<Transform>(jumper).unwrap().translation.y += 10.0;
        world.insert(jumper, Teleported);
        // The other way to say so: the engine's own reset of what is blended.
        let hopper = named(world, "hopper").unwrap();
        world.get_mut::<Transform>(hopper).unwrap().translation.y += 10.0;
        world.get_mut::<Interpolate>(hopper).unwrap().reset();
    }
}

/// What the scene is made of, and things that don't change the run.
#[derive(Clone, Copy)]
struct Scene {
    top_mass: f32,
    seed: u64,
    ground_y: f32,
    camera_first: bool,
    lights: bool,
    look: bool,
}

const SCENE: Scene = Scene { top_mass: 0.0, seed: 7, ground_y: 0.0, camera_first: false, lights: false, look: false };

fn build(scene: Scene) -> App {
    let mut app = App::new();
    app.add_plugins(TimePlugin).add_plugins(TransformPlugin).add_plugins(PhysicsPlugin).add_plugins(TakePlugin);
    app.set_tick_rate(HZ);
    app.insert_resource(SimRng::new(scene.seed));
    app.init_resource::<Live>();
    app.add_systems(Stage::FixedUpdate, script.before(STEP));
    app.add_systems(Stage::FixedLast, record.after(BAKE));
    let world = &mut app.world;
    if scene.camera_first {
        world.spawn((Transform::from_xyz(0.0, 3.0, 10.0), Camera::default(), Name::new("camera")));
    }
    // The floor: a static collider, placed where the step looks for it.
    let floor = Transform::from_xyz(0.0, scene.ground_y, 0.0);
    world.spawn((floor, GlobalTransform(floor.matrix()), Collider::ground(), Name::new("floor")));
    world.spawn((Transform::from_xyz(0.0, 0.55, 0.0), RigidBody::dynamic(), Collider::cuboid(Vec3::splat(0.5)), Name::new("bottom")));
    let mut top = RigidBody::dynamic();
    top.mass = scene.top_mass;
    // Turned about the upright, so it lands flat and stays up on the bottom box.
    let mut tilted = Transform::from_xyz(0.05, 3.0, -0.05);
    tilted.rotation = Quat::from_rotation_y(0.5);
    let top = world.spawn((tilted, top, Collider::cuboid(Vec3::splat(0.4)), Name::new("top"), Interpolate::default()));
    if scene.look {
        world.insert(top, Material { roughness: 0.2, ..Default::default() });
    }
    for (name, x, v) in [("left", -3.0, 5.0), ("right", 3.0, -5.0)] {
        let mut ball = RigidBody::dynamic();
        ball.linear_velocity = Vec3::new(v, 0.0, 0.0);
        world.spawn((Transform::from_xyz(x, 0.5, 3.0), ball, Collider::sphere(0.5), Name::new(name)));
    }
    world.spawn((Transform::from_xyz(0.0, 2.0, 6.0), RigidBody::dynamic(), Collider::sphere(0.25), Name::new("doomed")));
    world.spawn((Transform::from_xyz(5.0, 1.0, 0.0), RigidBody::dynamic(), Collider::sphere(0.25), Name::new("jumper"), Interpolate::default()));
    world.spawn((Transform::from_xyz(-5.0, 1.0, 0.0), RigidBody::dynamic(), Collider::sphere(0.25), Name::new("hopper"), Interpolate::default()));
    if !scene.camera_first {
        world.spawn((Transform::from_xyz(0.0, 3.0, 10.0), Camera::default(), Name::new("camera")));
    }
    if scene.lights {
        world.spawn((Transform::default(), DirectionalLight::default()));
        world.spawn((Transform::from_xyz(1.0, 4.0, 1.0), PointLight::default()));
    }
    app
}

fn temp(name: &str) -> PathBuf {
    let dir = mira::private_temp::private_temp(&format!("mira-takes-{}", std::process::id())).unwrap();
    dir.join(name)
}

/// Bakes the fixture, sampling every `every` ticks, writing to `path` as it goes.
fn bake(every: u32, path: &PathBuf) -> (Take, App) {
    let mut app = build(SCENE);
    let fingerprint = Baker::fingerprint_of(&mut app.world, b"script v1");
    app.insert_resource(Baker::new(HZ, every, 60, fingerprint).writing_to(path));
    Baker::begin(&mut app.world);
    app.run_to_tick(END);
    let take = app.world.remove_resource::<Baker>().unwrap().finish().unwrap();
    (take, app)
}

fn key_of(take: &Take, name: &str) -> u32 {
    take.tracks.iter().find(|t| t.name.as_deref() == Some(name)).unwrap_or_else(|| panic!("no track {name}")).key
}

fn bits(t: &Transform) -> [u32; 10] {
    let [a, b, c] = t.translation.to_array();
    let [d, e, f, g] = t.rotation.to_array();
    let [h, i, j] = t.scale.to_array();
    [a, b, c, d, e, f, g, h, i, j].map(f32::to_bits)
}

fn moment(tick: u64, fraction: f64) -> Sample {
    Sample { tick, fraction }
}

/// The baked pose at every tick is the live transform at that tick, bit for bit; the balls hit
/// each other and the top box lands on the bottom one; the file reads back as the take.
#[test]
fn a_bake_keeps_every_tick_as_it_was() {
    let path = temp("every tick.take");
    let (take, app) = bake(1, &path);
    assert!(take.header.complete);
    assert_eq!((take.header.first_tick, take.header.last_tick, take.header.hz), (0, END, HZ));
    assert_eq!(Take::read(&path).unwrap(), take, "the file is not the take");

    let live = &app.world.resource::<Live>().0;
    assert!(live.len() > 5 * END as usize);
    for (tick, name, transform) in live {
        let key = key_of(&take, name);
        let frame = take.frame(*tick).unwrap_or_else(|| panic!("no frame at {tick}"));
        let (_, pose) = frame.poses.iter().find(|(k, _)| *k == key).unwrap_or_else(|| panic!("{name} not at {tick}"));
        assert_eq!(bits(&pose.transform()), bits(transform), "{name} at tick {tick}");
        assert_eq!(bits(&take.sample(key, moment(*tick, 0.0)).unwrap()), bits(transform), "{name} sampled at {tick}");
    }
    // Tick 0 is the scene as it was set up.
    let top = take.frame(0).unwrap().poses.iter().find(|(k, _)| *k == key_of(&take, "top")).unwrap().1;
    assert_eq!(top.translation, Vec3::new(0.05, 3.0, -0.05));

    // It was a real run: the balls met and bounced back, the top box came to rest up on the
    // bottom one, and nothing fell through the floor.
    let at_end = |name: &str| take.sample_pose(key_of(&take, name), moment(END, 0.0)).unwrap();
    let left = at_end("left");
    assert!(left.translation.x < 0.0 && left.linear_velocity.x < 4.0, "left ball: {left:?}");
    let top = at_end("top");
    assert!(top.translation.y > 1.2 && top.translation.y < 2.2, "top box: {top:?}");
    for (_, name, t) in live {
        assert!(t.translation.y > 0.0, "{name} went through the floor: {t:?}");
    }
    let _ = std::fs::remove_file(&path);
}

/// The same run baked twice is the same take, keys and all.
#[test]
fn the_same_run_bakes_the_same_take() {
    let (a, _) = bake(1, &temp("same a.take"));
    let (b, _) = bake(1, &temp("same b.take"));
    assert_eq!(a, b);
    let _ = std::fs::remove_file(temp("same a.take"));
    let _ = std::fs::remove_file(temp("same b.take"));
}

/// A body taken away is gone from the tick it went; one put in is born at the tick it came; a
/// jump is kept as a teleport and its marker taken off.
#[test]
fn boundaries_are_kept_at_their_ticks() {
    let path = temp("boundaries.take");
    let (take, mut app) = bake(1, &path);
    let doomed = &take.tracks[key_of(&take, "doomed") as usize];
    assert_eq!((doomed.born, doomed.gone), (0, Some(DOOM + 1)));
    let late = &take.tracks[key_of(&take, "late") as usize];
    assert_eq!((late.born, late.gone), (BIRTH + 1, None));
    let (doomed, late, jumper) = (doomed.key, late.key, key_of(&take, "jumper"));
    assert!(take.sample(doomed, moment(DOOM, 0.5)).is_some());
    assert!(take.sample(doomed, moment(DOOM + 1, 0.0)).is_none());
    assert!(take.frame(DOOM + 1).unwrap().poses.iter().all(|(k, _)| *k != doomed));
    assert!(take.sample(late, moment(BIRTH, 0.999)).is_none());
    assert!(take.sample(late, moment(BIRTH + 1, 0.0)).is_some());
    // The late ball is the last track: keys are given in the order bodies are first seen.
    assert_eq!(late as usize, take.tracks.len() - 1);

    for tick in 0..=END {
        let teleport = take.sample_pose(jumper, moment(tick, 0.0)).unwrap().teleport;
        assert_eq!(teleport, tick == JUMP + 1, "tick {tick}");
    }
    let before = take.sample(jumper, moment(JUMP, 0.0)).unwrap();
    let mid = take.sample(jumper, moment(JUMP, 0.5)).unwrap();
    assert_eq!(bits(&mid), bits(&before), "blended into a jump");
    let after = take.sample(jumper, moment(JUMP + 1, 0.0)).unwrap();
    assert!(after.translation.y - before.translation.y > 9.0);
    assert_eq!(app.world.query::<&Teleported>().iter().count(), 0, "the marker stayed");
    let hopper = key_of(&take, "hopper");
    for tick in 0..=END {
        let teleport = take.sample_pose(hopper, moment(tick, 0.0)).unwrap().teleport;
        assert_eq!(teleport, tick == JUMP + 1, "hopper, tick {tick}");
    }
    let _ = std::fs::remove_file(&path);
}

/// Sampling every fourth tick keeps those ticks as they were and blends between them; what went
/// is still gone from the tick it went.
#[test]
fn a_bake_sampled_every_few_ticks() {
    let path = temp("every fourth.take");
    let (take, app) = bake(4, &path);
    assert_eq!(take.header.sample_every, 4);
    assert_eq!(take.header.chunk_ticks, 60);
    // Ticks 0..480 in eight whole chunks, and tick 480 alone in a ninth.
    assert_eq!(take.chunks.len(), 9);
    assert!(take.chunks.iter().all(|c| c.end - c.start == 60));
    assert!(take.chunks[..8].iter().all(|c| c.frames.len() == 15));
    assert_eq!(take.chunks[8].frames.iter().map(|f| f.tick).collect::<Vec<_>>(), [END]);
    assert!(take.chunks.iter().flat_map(|c| &c.frames).all(|f| f.tick % 4 == 0));
    for (tick, name, transform) in &app.world.resource::<Live>().0 {
        let key = key_of(&take, name);
        let Some(sampled) = take.sample(key, moment(*tick, 0.0)) else {
            // Born between samples: there from the first sample after.
            assert_eq!(name, "late");
            assert!(*tick < take.tracks[key as usize].born);
            continue;
        };
        if tick % 4 == 0 {
            assert_eq!(bits(&sampled), bits(transform), "{name} at {tick}");
        } else if !["jumper", "hopper"].contains(&name.as_str()) || !(JUMP..JUMP + 4).contains(tick) {
            // A blend of the samples either side: near the live pose, not on it.
            assert!((sampled.translation - transform.translation).length() < 0.05, "{name} at {tick}: {sampled:?} {transform:?}");
        }
    }
    assert_eq!(take.tracks[key_of(&take, "doomed") as usize].gone, Some(DOOM + 1));
    assert_eq!(take.tracks[key_of(&take, "late") as usize].born, 204);
    assert_eq!(Take::read(&path).unwrap(), take);
    let _ = std::fs::remove_file(&path);
    // A jump between samples (at tick 251) is kept for the next sample, 252, by marker or reset.
    for name in ["jumper", "hopper"] {
        let key = key_of(&take, name);
        let jumps: Vec<u64> = take.chunks.iter().flat_map(|c| &c.frames).filter(|f| f.pose(key).is_some_and(|p| p.teleport)).map(|f| f.tick).collect();
        assert_eq!(jumps, [252], "{name}");
    }
}

/// A take written as it bakes is there, marked incomplete, with every chunk filled so far, when
/// the bake never finishes.
#[test]
fn a_bake_cut_short_keeps_what_it_had() {
    let path = temp("cut short.take");
    let _ = std::fs::remove_file(&path);
    let mut app = build(SCENE);
    app.insert_resource(Baker::new(HZ, 1, 60, 1).writing_to(&path));
    Baker::begin(&mut app.world);
    app.run_to_tick(59);
    assert!(!path.exists(), "written before a chunk was full");
    app.run_to_tick(200);
    // The app "closes" here: the baker is never finished.
    let baker = app.world.remove_resource::<Baker>().unwrap();
    let read = Take::read(&path).unwrap();
    assert!(!read.header.complete);
    assert_eq!(read.chunks.iter().map(|c| (c.start, c.end)).collect::<Vec<_>>(), [(0, 60), (60, 120), (120, 180)]);
    assert_eq!(read.chunks, baker.take().chunks);
    assert_eq!(read.header.last_tick, 179);
    let first_track = key_of(&read, "top");
    assert_eq!(bits(&read.sample(first_track, moment(100, 0.0)).unwrap()), bits(&baker.take().sample(first_track, moment(100, 0.0)).unwrap()));
    assert!(read.sample(first_track, moment(190, 0.0)).is_none(), "made up what it doesn't have");
    let _ = std::fs::remove_file(&path);
}

/// An app that only plays a take back: no bodies, the solver's plugin there, frames running
/// ticks. Each seek is shown by the next frame.
fn player(take: Take) -> App {
    let mut app = App::new();
    app.add_plugins(TimePlugin).add_plugins(TransformPlugin).add_plugins(PhysicsPlugin).add_plugins(TakePlugin);
    app.set_tick_rate(HZ);
    // Every frame owes ticks, so the fixed stages do run: the solver must still not.
    app.world.resource_mut::<Time>().set_fixed_step(Some(Duration::from_millis(16)));
    let mut playback = Playback::new(Arc::new(take));
    playback.dress = false;
    app.insert_resource(playback);
    app
}

/// Where each proxy is now, by key.
fn proxies(app: &mut App) -> Vec<(u32, Transform)> {
    let mut shown: Vec<(u32, Transform)> = app.world.query::<(&Proxy, &Transform)>().iter().map(|(p, t)| (p.key, *t)).collect();
    shown.sort_by_key(|(k, _)| *k);
    shown
}

/// A seek, whether to cut first, and whether the renderer should forget its history.
struct Step {
    at: Sample,
    cut: bool,
    reset: bool,
}

fn steps() -> Vec<Step> {
    let rate = FrameRate::new(24, 1);
    let clock = SimClock::new(HZ);
    let mut steps = Vec::new();
    let mut go = |at: Sample, cut: bool, reset: bool| steps.push(Step { at, cut, reset });
    // Forward a frame at a time (ten ticks), then a little further between ticks.
    for frame in 0..5 {
        go(clock.sample_frame(frame, rate), false, false);
    }
    go(moment(45, 0.5), false, false);
    // Back: a jump.
    go(moment(12, 0.25), false, true);
    go(moment(22, 0.25), false, false);
    // Forward past the doomed ball's going and the late ball's coming: a jump.
    for frame in [15, 16] {
        go(clock.sample_frame(frame, rate), false, frame == 15);
    }
    go(moment(DOOM + 1, 0.0), false, true);
    go(moment(BIRTH, 0.5), false, true);
    go(moment(BIRTH + 1, 0.0), false, false);
    go(moment(JUMP, 0.5), false, true);
    go(moment(JUMP + 1, 0.0), false, false);
    // A camera cut with the moment moving on as ever: history goes.
    go(moment(JUMP + 5, 0.0), true, true);
    go(moment(JUMP + 10, 0.0), false, false);
    // Back past the births and goings, then forward again to the end.
    go(moment(100, 0.75), false, true);
    go(moment(110, 0.5), false, false);
    go(moment(END, 0.0), false, true);
    steps
}

/// Playback puts every proxy where the take has it, at every moment sought, forward, back and
/// forward again; a second load of the file shows the same, bit for bit; history is forgotten
/// at jumps and cuts and not at small steps; proxies come and go at births and goings; and the
/// solver never steps.
#[test]
fn playback_shows_the_take_with_no_solver() {
    let path = temp("playback.take");
    let (baked, _) = bake(1, &path);
    drop(baked);
    let take = Take::read(&path).unwrap();
    let doomed = key_of(&take, "doomed");
    let late = key_of(&take, "late");

    let mut runs = Vec::new();
    for _load in 0..2 {
        let take = Take::read(&path).unwrap();
        let mut app = player(take.clone());
        let mut shown = Vec::new();
        let mut resets = 0;
        for (i, step) in steps().into_iter().enumerate() {
            {
                let playback = app.world.resource_mut::<Playback>();
                if step.cut {
                    playback.cut();
                }
                playback.seek(step.at);
            }
            app.update();
            let now = proxies(&mut app);
            let want = take.sample_all(step.at);
            assert_eq!(now.iter().map(|(k, _)| *k).collect::<Vec<_>>(), want.iter().map(|(k, _)| *k).collect::<Vec<_>>(), "step {i}: proxies");
            for ((key, t), (_, w)) in now.iter().zip(&want) {
                assert_eq!(bits(t), bits(w), "step {i}: track {key}");
            }
            let at = step.at.tick as f64 + step.at.fraction;
            assert_eq!(now.iter().any(|(k, _)| *k == doomed), at < (DOOM + 1) as f64, "step {i}: doomed ball");
            assert_eq!(now.iter().any(|(k, _)| *k == late), at >= (BIRTH + 1) as f64, "step {i}: late ball");
            let playback = app.world.resource::<Playback>();
            for (key, _) in &now {
                assert!(playback.proxy(*key).is_some());
            }
            resets += u64::from(step.reset);
            assert_eq!(app.world.resource::<PlaybackStats>().history_resets, resets, "step {i} at {at}");
            if step.reset {
                assert!(app.world.resource::<ResetHistory>().0, "step {i}: no reset asked of the renderer");
                app.world.resource_mut::<ResetHistory>().0 = false;
            }
            shown.push(now);
        }
        assert_eq!(app.world.resource::<PlaybackStats>().frames, steps().len() as u64);
        assert!(app.world.resource::<SimClock>().tick() > 0, "no tick ran, so the solver was never tempted");
        assert_eq!(app.world.resource::<PhysicsWorld>().steps(), 0, "the solver stepped during playback");
        runs.push(shown);
    }
    let bits_of = |run: &Vec<Vec<(u32, Transform)>>| run.iter().map(|s| s.iter().map(|(k, t)| (*k, bits(t))).collect::<Vec<_>>()).collect::<Vec<_>>();
    assert_eq!(bits_of(&runs[0]), bits_of(&runs[1]), "a second load shows something else");
    let _ = std::fs::remove_file(&path);
}

/// With no take playing, the same app's solver does step: what holds it is the playback.
#[test]
fn without_playback_the_solver_steps() {
    let mut app = build(SCENE);
    app.run_to_tick(10);
    assert_eq!(app.world.resource::<PhysicsWorld>().steps(), 10);
}

fn fingerprint(scene: Scene, inputs: &[u8]) -> u64 {
    let mut app = build(scene);
    Baker::fingerprint_of(&mut app.world, inputs)
}

/// The same scene has the same fingerprint; a body's mass, the floor, the seed or the inputs
/// change it; a camera, lights or a look do not.
#[test]
fn a_fingerprint_covers_what_the_simulation_reads() {
    let base = fingerprint(SCENE, b"script v1");
    assert_eq!(fingerprint(SCENE, b"script v1"), base);
    assert_ne!(fingerprint(Scene { top_mass: 3.0, ..SCENE }, b"script v1"), base, "mass");
    assert_ne!(fingerprint(Scene { seed: 8, ..SCENE }, b"script v1"), base, "seed");
    assert_ne!(fingerprint(Scene { ground_y: 0.01, ..SCENE }, b"script v1"), base, "floor");
    assert_ne!(fingerprint(SCENE, b"script v2"), base, "inputs");
    assert_eq!(fingerprint(Scene { camera_first: true, ..SCENE }, b"script v1"), base, "a camera");
    assert_eq!(fingerprint(Scene { lights: true, ..SCENE }, b"script v1"), base, "lights");
    assert_eq!(fingerprint(Scene { look: true, ..SCENE }, b"script v1"), base, "a material");

    // The take knows what it was baked from.
    let path = temp("fingerprint.take");
    let (take, _) = bake(1, &path);
    assert!(take.matches(base));
    assert!(Take::read(&path).unwrap().matches(base));
    assert!(!take.matches(fingerprint(Scene { top_mass: 3.0, ..SCENE }, b"script v1")));
    let _ = std::fs::remove_file(&path);
}

/// Shutter samples of a frame read the take at each moment the shutter is open.
#[test]
fn shutter_samples_read_the_take() {
    let path = temp("shutter.take");
    let (take, _) = bake(1, &path);
    let clock = SimClock::new(HZ);
    let left = key_of(&take, "left");
    let samples = mira::take::shutter_samples(&clock, 2, FrameRate::new(24, 1), 180.0, 4);
    let xs: Vec<f32> = samples.iter().map(|s| take.sample(left, *s).unwrap().translation.x).collect();
    // Rolling right at about 5 m/s: each sample further on than the last, the whole spread
    // about the five ticks the shutter is open.
    assert!(xs.windows(2).all(|w| w[1] > w[0]), "{xs:?}");
    let spread = xs[3] - xs[0];
    let expected = 5.0 * 3.75 / HZ as f32;
    assert!((spread - expected).abs() < 0.2 * expected, "{spread} vs {expected}");
    let _ = std::fs::remove_file(&path);
}
