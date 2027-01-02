//! Restart checkpoints (milestone 3 of the simulation roadmap): a run restored from a checkpoint
//! and stepped on is the run that was never stopped, bit for bit. See `docs/TAKE_CHECKPOINTS.md`.
//!
//! ```sh
//! cargo test --test take_checkpoints
//! ```
//!
//! The scene, at 240 Hz: a ground, a stack of four boxes, a pane of glass standing on its own (a
//! static breakable), a stone block that breaks, three balls, a pendulum on a motored joint and
//! two boxes welded together. The balls are sent off by
//! inputs in the run's input log, each with a little of the run's random numbers in it: one into
//! the stack at tick 100, one through the pane at tick 700, one into the block at tick 950. The
//! pane's shards go after a second, so the block's pieces are given the ids they left.
//!
//! What "the same" means here: the same build, on the same machine, in one process.

use mira::{
    app::{App, Stage},
    ecs::{Entity, IntoSystems, Query, Res, ResMut},
    glam::Vec3,
    physics::{
        breakable::{Breakable, Piece, Stuff},
        Collider, Joint, JointKind, JointMotor, PhysicsPlugin, PhysicsWorld, RigidBody, STEP,
    },
    sim::{SimClock, SimRng},
    take::{
        checkpoint::{checkpoints_path, keep_checkpoints, read_all, resume_at, write_all, Checkpoint, CheckpointError},
        InputLog,
    },
    time::TimePlugin,
    transform::{GlobalTransform, Interpolate, Name, Transform, TransformPlugin},
};

const HZ: u32 = 240;
const END: u64 = 1200;

/// Sends a body off: its name, and the velocity it is given (before a little jitter).
fn launch(log: &mut InputLog, tick: u64, name: &str, velocity: Vec3) {
    let mut data: Vec<u8> = velocity.to_array().iter().flat_map(|n| n.to_le_bytes()).collect();
    data.extend_from_slice(name.as_bytes());
    log.record(tick, "launch", data);
}

/// Reads the inputs of the tick being stepped: each launch gives its body a velocity, and a
/// jitter drawn from the run's random numbers.
fn play_inputs(clock: Res<SimClock>, log: Res<InputLog>, mut random: ResMut<SimRng>, mut bodies: Query<(&Name, &mut RigidBody)>) {
    for data in log.kind_at(clock.tick(), "launch") {
        let number = |i: usize| f32::from_le_bytes(data[i * 4..i * 4 + 4].try_into().unwrap());
        let velocity = Vec3::new(number(0), number(1), number(2));
        let name = std::str::from_utf8(&data[12..]).unwrap();
        let jitter = Vec3::new(random.next_f32() - 0.5, random.next_f32() - 0.5, random.next_f32() - 0.5) * 0.2;
        for (body_name, mut body) in &mut bodies {
            if body_name.0 == name {
                body.linear_velocity = velocity + jitter;
                body.wake();
            }
        }
    }
}

fn the_inputs() -> InputLog {
    let mut log = InputLog::default();
    launch(&mut log, 100, "ball into the stack", Vec3::new(8.0, 1.0, 0.0));
    launch(&mut log, 700, "ball through the pane", Vec3::new(0.0, 1.0, 9.0));
    launch(&mut log, 950, "ball into the block", Vec3::new(0.0, 0.5, -10.0));
    launch(&mut log, 640, "pendulum", Vec3::new(0.0, 0.0, 4.0));
    launch(&mut log, 760, "welded", Vec3::new(0.0, 5.0, 0.0));
    log
}

/// The engine and the static scene: what a run and its restart both build.
fn engine() -> App {
    let mut app = App::new();
    app.add_plugins(TimePlugin).add_plugins(TransformPlugin).add_plugins(PhysicsPlugin);
    app.set_tick_rate(HZ);
    app.add_systems(Stage::FixedUpdate, play_inputs.before(STEP));
    let ground = Transform::IDENTITY;
    app.world.spawn((ground, GlobalTransform(ground.matrix()), Collider::ground(), Name::new("ground")));
    // The pane stands on its own: a static breakable, and a collider the step finds by its
    // GlobalTransform, which a headless run must be given.
    let pane = Transform::from_xyz(6.0, 0.75, 4.0);
    app.world.spawn((pane, GlobalTransform(pane.matrix()), Breakable { linger: 0.5, ..Breakable::pane() }, Name::new("pane")));
    app
}

/// The whole scene at tick 0, with its bodies and inputs.
fn scene() -> App {
    let mut app = engine();
    app.insert_resource(SimRng::new(2027));
    app.insert_resource(the_inputs());
    for k in 0..4 {
        let at = Transform::from_xyz(0.0, 0.5 + k as f32 * 1.01, 0.0);
        app.world.spawn((at, RigidBody::dynamic().with_density(150.0), Collider::cuboid(Vec3::splat(0.5)), Name::new(format!("box {k}"))));
    }
    let block = Transform::from_xyz(-4.0, 0.4, 3.0);
    let stone = Breakable { stuff: Stuff::Stone, strength: 300.0, size: Vec3::splat(0.8), again: 1, linger: 1.0, ..Breakable::default() };
    app.world.spawn((block, stone, Name::new("block")));
    let ball = |x: f32, z: f32| (Transform::from_xyz(x, 0.3, z), RigidBody::dynamic(), Collider::sphere(0.3), Interpolate::default());
    app.world.spawn((ball(-4.0, 0.0), Name::new("ball into the stack")));
    app.world.spawn((ball(6.0, 0.0), Name::new("ball through the pane")));
    app.world.spawn((ball(-4.0, 7.0), Name::new("ball into the block")));
    // A pendulum hung from the world by a joint of its own entity, with a motor (so the solver
    // warm starts it); and two boxes welded together, the weld on the second.
    let bob = app.world.spawn((Transform::from_xyz(3.0, 2.0, -3.0), RigidBody::dynamic(), Collider::sphere(0.2), Name::new("pendulum")));
    let hang = Joint { a: bob, b: None, anchor_a: Vec3::new(0.0, 1.0, 0.0), anchor_b: Vec3::new(3.0, 3.0, -3.0), kind: JointKind::Ball };
    app.world.spawn((hang, JointMotor { strength: 2.0, quickness: 4.0, ..JointMotor::default() }));
    let first = app.world.spawn((Transform::from_xyz(-3.0, 0.25, -3.0), RigidBody::dynamic(), Collider::cuboid(Vec3::splat(0.25)), Name::new("welded")));
    let weld = Joint { a: first, b: None, anchor_a: Vec3::new(0.5, 0.0, 0.0), anchor_b: Vec3::ZERO, kind: JointKind::Fixed };
    let second = app.world.spawn((Transform::from_xyz(-2.5, 0.25, -3.0), RigidBody::dynamic(), Collider::cuboid(Vec3::splat(0.25))));
    app.world.insert(second, Joint { b: Some(second), ..weld });
    app
}

/// Every body's place, turn and velocities, bit for bit, by entity.
fn bodies(app: &mut App) -> Vec<(Entity, [u32; 13])> {
    let mut all: Vec<(Entity, [u32; 13])> = app
        .world
        .query::<(Entity, &Transform, &RigidBody)>()
        .iter()
        .map(|(e, t, b)| {
            let mut n = [0u32; 13];
            let numbers = [t.translation.to_array().as_slice(), &t.rotation.to_array(), &b.linear_velocity.to_array(), &b.angular_velocity.to_array()].concat();
            for (out, x) in n.iter_mut().zip(numbers) {
                *out = x.to_bits();
            }
            (e, n)
        })
        .collect();
    all.sort_by_key(|(e, _)| *e);
    all
}

/// How far apart two runs' bodies are: the most any number differs by, and the bodies one has
/// that the other has not.
fn difference(a: &[(Entity, [u32; 13])], b: &[(Entity, [u32; 13])]) -> (f32, usize) {
    let mut most = 0.0f32;
    let mut missing = 0;
    for (e, x) in a {
        match b.iter().find(|(f, _)| f == e) {
            Some((_, y)) => {
                for (p, q) in x.iter().zip(y) {
                    most = most.max((f32::from_bits(*p) - f32::from_bits(*q)).abs());
                }
            }
            None => missing += 1,
        }
    }
    (most, missing + b.iter().filter(|(f, _)| !a.iter().any(|(e, _)| e == f)).count())
}

fn pieces(app: &App) -> usize {
    app.world.storage::<Piece>().map_or(0, |set| set.len())
}

fn sleeping(app: &App) -> usize {
    app.world.storage::<RigidBody>().map_or(0, |set| set.entities().iter().filter(|e| app.world.get::<RigidBody>(**e).unwrap().is_sleeping()).count())
}

fn temp(name: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!("mira-take-checkpoints-{}-{name}", std::process::id()))
}

/// The uninterrupted run, with a checkpoint kept at each of `at` as it passes, and what happened
/// at each.
struct Run {
    checkpoints: Vec<Checkpoint>,
    end: Vec<(Entity, [u32; 13])>,
}

fn run_keeping(at: &[u64]) -> Run {
    let mut app = scene();
    let mut checkpoints = Vec::new();
    for &tick in at {
        app.run_to_tick(tick);
        checkpoints.push(Checkpoint::capture(&app.world).unwrap());
    }
    app.run_to_tick(END);
    Run { checkpoints, end: bodies(&mut app) }
}

/// Restores `checkpoint` (through a file) into an app with only the engine and the static scene
/// built, and runs it to the end.
fn restart(checkpoint: &Checkpoint, name: &str) -> (App, Vec<(Entity, [u32; 13])>) {
    let path = temp(name);
    checkpoint.write(&path).unwrap();
    let read = Checkpoint::read(&path).unwrap();
    std::fs::remove_file(&path).ok();
    assert_eq!(&read, checkpoint, "the file did not give back the checkpoint");
    let mut app = engine();
    let restored = read.restore(&mut app).unwrap();
    assert_eq!(restored.tick, checkpoint.tick());
    assert!(restored.missing_statics.is_empty(), "{restored:?}");
    app.run_to_tick(END);
    let end = bodies(&mut app);
    (app, end)
}

/// A checkpoint at tick 600 (the stack mostly asleep, the inputs at 700 and 950 still to come), restored
/// into a fresh app and run to 1,200, is the uninterrupted run, every body bit for bit: the pane
/// shattered and its shards gone, the block broken, its pieces under the same ids.
#[test]
fn a_restart_from_a_checkpoint_is_the_run_bit_for_bit() {
    let mut app = scene();
    app.run_to_tick(600);
    assert!(sleeping(&app) >= 3, "the block and the stack should be mostly asleep at 600: {} asleep", sleeping(&app));
    let checkpoint = Checkpoint::capture(&app.world).unwrap();
    assert_eq!(checkpoint.joints().len(), 2);
    assert_eq!(checkpoint.warm_joints(), (1, 1), "the motored joint warm starts, the weld keeps its rest");
    assert_eq!(checkpoint.inputs().len(), 4, "the launches at 640, 700, 760 and 950 are still to come");
    app.run_to_tick(END);
    let whole = bodies(&mut app);
    // What the inputs after 600 did: the pane is gone, and so are its shards; the block broke.
    let named = |app: &App, name: &str| app.world.storage::<Name>().unwrap().entities().iter().any(|e| app.world.get::<Name>(*e).unwrap().0 == name);
    assert!(!named(&app, "pane"), "the pane should have shattered");
    assert!(!named(&app, "block"), "the block should have broken");
    assert!(pieces(&app) > 0, "the block's pieces should still be there");

    let (restarted, end) = restart(&checkpoint, "600");
    assert_eq!(difference(&whole, &end), (0.0, 0), "the restart differs");
    assert_eq!(end, whole);
    assert_eq!(pieces(&restarted), pieces(&app));
    assert_eq!(restarted.world.resource::<SimRng>(), app.world.resource::<SimRng>());
    assert_eq!(restarted.world.entity_allocation(), app.world.entity_allocation(), "the restart handed out other ids");
    // Some of the block's pieces took ids the pane's shards left: the ids handed out after the
    // restart had to be the run's for them to be the same entities.
    let pieces_of_block = restarted.world.storage::<Piece>().unwrap().entities().to_vec();
    assert!(pieces_of_block.iter().any(|e| e.generation() > 0), "{pieces_of_block:?}");
}

/// Rewound in place: the run at 1,200 restored to its own checkpoint at 600 (what broke since is
/// put back, what it broke into is gone) goes on to the same 1,200 again.
#[test]
fn a_run_rewound_in_place_goes_on_the_same() {
    let mut app = scene();
    app.run_to_tick(600);
    let checkpoint = Checkpoint::capture(&app.world).unwrap();
    app.run_to_tick(END);
    let first = bodies(&mut app);
    let restored = checkpoint.restore(&mut app).unwrap();
    assert!(restored.despawned > 0, "the pieces made after 600 should be gone: {restored:?}");
    assert!(restored.missing_statics.is_empty(), "the pane should be back: {restored:?}");
    assert_eq!(app.world.resource::<SimClock>().tick(), 600);
    app.run_to_tick(END);
    assert_eq!(bodies(&mut app), first);
}

/// A checkpoint taken mid-contact (the ball in the stack, the solver warm started), one while the
/// stack sleeps, and one with the pane's shards flying and fading: each restart is the run.
#[test]
fn restarts_mid_contact_asleep_and_mid_break_are_the_run() {
    let run = run_keeping(&[208, 690, 815]);
    let [contact, asleep, breaking] = &run.checkpoints[..] else { unreachable!() };
    assert!(contact.warm_contacts() > 4, "mid-contact: {} contacts warm", contact.warm_contacts());
    assert!(contact.bodies().iter().filter(|b| b.body.linear_velocity.length() > 0.5).count() >= 2, "mid-contact: the ball and the boxes it hit should be moving");
    assert!(asleep.bodies().iter().filter(|b| b.body.is_sleeping()).count() >= 6, "at 690 the stack, the block and the first ball sleep");
    assert!(breaking.bodies().iter().any(|b| b.piece.is_some()), "the pane's shards should be flying at 815");
    for (checkpoint, name) in [(contact, "contact"), (asleep, "asleep"), (breaking, "breaking")] {
        let (app, end) = restart(checkpoint, name);
        let (most, missing) = difference(&run.end, &end);
        assert_eq!((most, missing), (0.0, 0), "the restart from {name} (tick {}) differs", checkpoint.tick());
        assert_eq!(end, run.end);
        drop(app);
    }
}

/// What the checkpoint keeps is what the run needs: restarted mid-contact without the solver's
/// warm starts, the run goes another way. (So the check above is worth something.)
#[test]
fn a_restart_without_the_warm_starts_goes_another_way() {
    let run = run_keeping(&[208]);
    let mut app = engine();
    run.checkpoints[0].restore(&mut app).unwrap();
    app.world.insert_resource(PhysicsWorld::default());
    app.run_to_tick(END);
    let (most, _) = difference(&run.end, &bodies(&mut app));
    assert!(most > 0.0, "forgetting the warm starts changed nothing");
}

/// Resuming at a tick no checkpoint was kept at starts from the latest before it and steps the
/// rest: at 1,000 from 900 is the run at 1,000; at 299 from 0; with none before, an error.
#[test]
fn resume_at_starts_from_the_nearest_earlier_checkpoint() {
    let mut app = scene();
    let kept = keep_checkpoints(&mut app, END, 300).unwrap();
    assert_eq!(kept.iter().map(Checkpoint::tick).collect::<Vec<_>>(), vec![0, 300, 600, 900, 1200]);

    // Kept beside the take, never in it.
    let take = temp("shot.take");
    let path = checkpoints_path(&take);
    assert_eq!(path.extension().unwrap(), "checkpoints");
    write_all(&path, &kept).unwrap();
    let kept = read_all(&path).unwrap();
    std::fs::remove_file(&path).ok();

    for (at, from) in [(1000, 900), (299, 0), (600, 600)] {
        let mut whole = scene();
        whole.run_to_tick(at);
        let mut resumed = engine();
        let how = resume_at(&mut resumed, at, &kept).unwrap();
        assert_eq!((how.from_tick, how.ran), (from, at - from), "resuming at {at}");
        assert_eq!(bodies(&mut resumed), bodies(&mut whole), "resumed at {at} from {from}");
    }
    assert!(matches!(resume_at(&mut engine(), 250, &kept[1..]), Err(CheckpointError::NoneBefore(250))));
}

/// Branching a new take: the same checkpoint with other inputs after it goes another way, and
/// the run it came from is not touched.
#[test]
fn a_checkpoint_with_other_inputs_branches() {
    let run = run_keeping(&[600]);
    let mut branch = run.checkpoints[0].clone();
    let mut inputs = InputLog::default();
    launch(&mut inputs, 700, "ball through the pane", Vec3::new(0.0, 6.0, 1.0));
    branch.set_inputs(inputs);
    let mut app = engine();
    branch.restore(&mut app).unwrap();
    app.run_to_tick(END);
    let (most, _) = difference(&run.end, &bodies(&mut app));
    assert!(most > 0.0, "other inputs should make another run");
    // The block was never hit in the branch.
    assert!(app.world.storage::<Name>().unwrap().entities().iter().any(|e| app.world.get::<Name>(*e).unwrap().0 == "block"));
}

