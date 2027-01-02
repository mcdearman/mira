//! The first cinematic demo of takes (milestone 3 of the simulation roadmap): a small stone
//! façade of a Paris street, pre-fractured into convex pieces, released by a scripted charge,
//! baked for ten seconds with no window, then played back by another process from the file with
//! no solver running: two cameras, cut between, scrubbed back and forth.
//!
//! ```sh
//! cargo run --release --example takes_facade -- --bake facade.mtake
//! cargo run --release --example takes_facade -- --check facade.mtake
//! cargo run --release --example takes_facade -- --play facade.mtake
//! cargo run --release --example takes_facade -- --play facade.mtake --pictures frames/
//! ```
//!
//! `--bake` runs the scene headless at 240 ticks a second for 2,400 ticks (`--ticks n` for
//! another span) and writes the take. `--check` loads the take twice, plays it headless in two
//! orders (straight through, and scrubbed: 180, 60, 200, 100, then backward), and checks that
//! every piece is where the take says, bit for bit, in both; that playback stepped the solver
//! not once; and that the renderer was told to forget its history at each jump and cut.
//! `--play` builds only the street and houses (no bodies), loads the take and draws it: the
//! wide shot, a cut to the low one, and the scrub. With `--pictures <dir>`, each of those frames
//! is saved (`wide/`, `low/`, `seek/`), at 24 frames a second of the take; `--stills` saves only
//! a few of each. See `docs/TAKES.md`.

mod facade;
mod scene;

use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

use anyhow::{bail, Context};
use mira::{
    app::{App, AppExit, DefaultPlugins, Stage},
    ecs::{Entity, Events, IntoSystems, World},
    glam::Vec3,
    live::Live,
    physics::{PhysicsPlugin, PhysicsWorld, STEP},
    render::{Environment, PostProcess, RayTracingSettings, ResetHistory, Screenshot, ShadowSettings},
    sim::{FrameRate, Sample, SimClock, SimRng},
    take::{Baker, Playback, PlaybackStats, Proxy, SharedTake, Take, TakePlugin},
    time::{Time, TimePlugin},
    transform::{Name, Transform, TransformPlugin},
    window::WindowSettings,
};

use crate::{
    facade::Plan,
    scene::{Release, HZ, SEED},
};

/// Ten seconds of it.
const TICKS: u64 = 2400;
/// A sample every fourth tick (60 a second): the take blends between them.
const SAMPLE_EVERY: u32 = 4;
/// A chunk a second.
const CHUNK_TICKS: u32 = 240;
/// The film's rate.
const FILM: FrameRate = FrameRate { num: 24, den: 1 };
/// The scrub: frames shown out of order, to prove seeking.
const SCRUB: [u64; 4] = [180, 60, 200, 100];

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let value = |flag: &str| args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1)).cloned();
    if let Some(path) = value("--bake") {
        env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).init();
        let ticks = value("--ticks").map(|t| t.parse()).transpose()?.unwrap_or(TICKS);
        return bake_to(Path::new(&path), ticks);
    }
    if let Some(path) = value("--check") {
        env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).init();
        return check(Path::new(&path));
    }
    if let Some(path) = value("--play") {
        let pictures = value("--pictures").map(PathBuf::from);
        let size = value("--size").unwrap_or_else(|| "960x540".into());
        let (w, h) = size.split_once('x').context("--size is WIDTHxHEIGHT")?;
        return play(Path::new(&path), pictures, args.iter().any(|a| a == "--stills"), (w.parse()?, h.parse()?));
    }
    bail!("takes_facade: --bake <file> [--ticks n] | --check <file> | --play <file> [--pictures <dir>] [--stills] [--size WxH]")
}

// ---- Baking.

/// The headless world the take is baked from: the set's colliders, the façade's pieces, the
/// release on the clock. No window, no graphics, nothing drawn.
fn bake_app(plan: &Plan, release: &Release) -> App {
    let mut app = App::new();
    app.add_plugins(TimePlugin).add_plugins(TransformPlugin).add_plugins(PhysicsPlugin).add_plugins(TakePlugin);
    app.set_tick_rate(HZ);
    app.insert_resource(SimRng::new(SEED));
    app.insert_resource(release.clone());
    app.add_systems(Stage::FixedUpdate, scene::release.before(STEP));
    scene::build_set(&mut app.world, plan, true, false);
    scene::spawn_pieces(&mut app.world, plan);
    app
}

/// What the run reads besides its bodies: the release, and the set they land on.
fn inputs(plan: &Plan, release: &Release) -> Vec<u8> {
    let mut out = release.bytes();
    out.extend(scene::set_bytes(plan));
    out
}

/// Bakes `ticks` ticks of the scene, writing the take to `path` as it goes if there is one.
/// Gives the take, and the app as the bake left it.
fn bake(plan: &Plan, release: &Release, ticks: u64, path: Option<&Path>) -> anyhow::Result<(Take, App)> {
    let mut app = bake_app(plan, release);
    let fingerprint = Baker::fingerprint_of(&mut app.world, &inputs(plan, release));
    let mut baker = Baker::new(HZ, SAMPLE_EVERY, CHUNK_TICKS, fingerprint);
    if let Some(path) = path {
        baker = baker.writing_to(path);
    }
    app.insert_resource(baker);
    Baker::begin(&mut app.world);
    app.run_to_tick(ticks);
    let baker = app.world.remove_resource::<Baker>().context("the baker went")?;
    Ok((baker.finish()?, app))
}

fn bake_to(path: &Path, ticks: u64) -> anyhow::Result<()> {
    let (plan, release) = (Plan::film(), Release::film());
    let started = Instant::now();
    let (take, app) = bake(&plan, &release, ticks, Some(path))?;
    let took = started.elapsed();
    let size = std::fs::metadata(path)?.len();
    let moved = travel(&take);
    let far = moved.iter().filter(|d| **d > 0.5).count();
    let furthest = moved.iter().copied().fold(0.0f32, f32::max);
    println!("baked {} ticks at {} Hz ({} s) in {:.1} s ({:.0} ticks a second)", ticks, HZ, ticks as f64 / f64::from(HZ), took.as_secs_f64(), ticks as f64 / took.as_secs_f64());
    println!("  tracks: {}  chunks: {}  samples: every {} ticks, {} frames", take.tracks.len(), take.chunks.len(), take.header.sample_every, take.chunks.iter().map(|c| c.frames.len()).sum::<usize>());
    println!("  file: {} ({:.1} MB)  complete: {}", path.display(), size as f64 / 1e6, take.header.complete);
    println!("  fingerprint: {:016x}  solver steps: {}", take.header.fingerprint, app.world.resource::<PhysicsWorld>().steps());
    println!("  released at tick {}: {far} of {} pieces moved more than half a metre, the furthest {furthest:.1} m", release.tick, moved.len());
    Ok(())
}

/// How far each track ended up from where it started.
fn travel(take: &Take) -> Vec<f32> {
    let (first, last) = (Sample { tick: take.header.first_tick, fraction: 0.0 }, Sample { tick: take.header.last_tick, fraction: 0.0 });
    (0..take.tracks.len() as u32).filter_map(|key| Some(take.sample(key, first)?.translation.distance(take.sample(key, last)?.translation))).collect()
}

// ---- Playing back, headless.

/// A headless playback of `take`: the set (no bodies), the simulation paused, the take's
/// stand-ins put in place each frame. Frames are a 24th of a second of wall time each.
fn playback_app(take: SharedTake, plan: &Plan) -> App {
    let mut app = App::new();
    app.add_plugins(TimePlugin).add_plugins(TransformPlugin).add_plugins(PhysicsPlugin).add_plugins(TakePlugin);
    app.set_tick_rate(take.header.hz);
    app.world.resource_mut::<Time>().set_fixed_step(Some(Duration::from_secs_f64(1.0 / 24.0)));
    app.world.resource_mut::<Live>().pause();
    scene::build_set(&mut app.world, plan, true, false);
    let mut playback = Playback::new(take);
    playback.dress = false;
    app.insert_resource(playback);
    app
}

/// Every stand-in's pose, by key, as bits.
type Poses = Vec<(u32, [u32; 10])>;

fn bits(t: &Transform) -> [u32; 10] {
    let (p, q, s) = (t.translation, t.rotation, t.scale);
    [p.x, p.y, p.z, q.x, q.y, q.z, q.w, s.x, s.y, s.z].map(f32::to_bits)
}

/// Shows the moment `sample` for one frame, and reads back where every stand-in was put.
fn show(app: &mut App, sample: Sample) -> Poses {
    app.world.resource_mut::<Playback>().seek(sample);
    app.update();
    let mut poses: Poses = app.world.query::<(&Proxy, &Transform)>().iter().map(|(p, t)| (p.key, bits(t))).collect();
    poses.sort_by_key(|(k, _)| *k);
    poses
}

/// Where the take itself says every track is at `sample`, as bits.
fn expected(take: &Take, sample: Sample) -> Poses {
    take.sample_all(sample).iter().map(|(k, t)| (*k, bits(t))).collect()
}

/// What a check found.
#[derive(Debug, Default)]
struct Checked {
    frames_compared: usize,
    mismatched: usize,
    steps: u64,
    resets: u64,
    resets_expected: u64,
    flagged: bool,
}

/// How many times a playback that shows `frames` in this order should reset the renderer's
/// history: each step back, or forward by more than a frame.
fn jumps(frames: &[u64]) -> u64 {
    frames.windows(2).filter(|w| w[1] < w[0] || w[1] > w[0] + 1).count() as u64
}

/// Plays the take in `order` (frames of a 24 fps shot) on its own app, and gives every frame's
/// poses by frame, with what the check found.
fn play_in_order(take: &SharedTake, plan: &Plan, order: &[u64]) -> (Vec<(u64, Poses)>, Checked) {
    let mut app = playback_app(take.clone(), plan);
    let clock = SimClock::new(take.header.hz);
    let mut out = Vec::with_capacity(order.len());
    let mut checked = Checked { resets_expected: jumps(order), flagged: true, ..Default::default() };
    for (i, &frame) in order.iter().enumerate() {
        let jump = i > 0 && (frame < order[i - 1] || frame > order[i - 1] + 1);
        app.world.insert_resource(ResetHistory(false));
        let poses = show(&mut app, clock.sample_frame(frame, FILM));
        // A jump tells the renderer to forget; a frame that follows on does not.
        checked.flagged &= app.world.resource::<ResetHistory>().0 == jump;
        out.push((frame, poses));
    }
    checked.steps = app.world.resource::<PhysicsWorld>().steps();
    checked.resets = app.world.resource::<PlaybackStats>().history_resets;
    (out, checked)
}

/// A camera cut on a frame that follows on: the renderer forgets all the same.
fn cut_resets(take: &SharedTake, plan: &Plan) -> bool {
    let mut app = playback_app(take.clone(), plan);
    let clock = SimClock::new(take.header.hz);
    show(&mut app, clock.sample_frame(10, FILM));
    let before = app.world.resource::<PlaybackStats>().history_resets;
    app.world.insert_resource(ResetHistory(false));
    app.world.resource_mut::<Playback>().cut();
    show(&mut app, clock.sample_frame(11, FILM));
    let cut = app.world.resource::<ResetHistory>().0 && app.world.resource::<PlaybackStats>().history_resets == before + 1;
    app.world.insert_resource(ResetHistory(false));
    show(&mut app, clock.sample_frame(12, FILM));
    cut && !app.world.resource::<ResetHistory>().0 && app.world.resource::<PhysicsWorld>().steps() == 0
}

/// The report of a whole check: two loads of the file, two orders, the same poses.
struct Report {
    same_file: bool,
    forward: Checked,
    scrubbed: Checked,
    cut: bool,
    subframes: usize,
}

impl Report {
    fn passed(&self) -> bool {
        let good = |c: &Checked| c.mismatched == 0 && c.steps == 0 && c.resets == c.resets_expected && c.flagged;
        self.same_file && good(&self.forward) && good(&self.scrubbed) && self.cut
    }
}

fn check_takes(first: Take, second: Take, plan: &Plan) -> Report {
    let same_file = first == second;
    let (first, second): (SharedTake, SharedTake) = (Arc::new(first), Arc::new(second));
    let clock = SimClock::new(first.header.hz);
    let frames = (first.header.last_tick * 24 / u64::from(first.header.hz)).max(1);
    let forward_order: Vec<u64> = (0..frames).collect();
    let mut scrub_order: Vec<u64> = SCRUB.iter().copied().filter(|f| *f < frames).collect();
    scrub_order.extend((0..frames).rev());
    let (forward, mut a) = play_in_order(&first, plan, &forward_order);
    let (scrubbed, mut b) = play_in_order(&second, plan, &scrub_order);
    // Every frame of the second, against the first at the same frame and the take itself.
    for (frame, poses) in &scrubbed {
        let want = &forward[*frame as usize].1;
        b.frames_compared += 1;
        if poses != want || *poses != expected(&first, clock.sample_frame(*frame, FILM)) {
            b.mismatched += 1;
        }
    }
    for (frame, poses) in &forward {
        a.frames_compared += 1;
        if *poses != expected(&second, clock.sample_frame(*frame, FILM)) {
            a.mismatched += 1;
        }
    }
    // Moments between samples (a shutter's) agree between the two loads too.
    let mut subframes = 0;
    for frame in [frames / 8, frames / 2, frames.saturating_sub(2)] {
        for s in mira::take::shutter_samples(&clock, frame, FILM, 180.0, 5) {
            if expected(&first, s) == expected(&second, s) && !expected(&first, s).is_empty() {
                subframes += 1;
            }
        }
    }
    Report { same_file, forward: a, scrubbed: b, cut: cut_resets(&first, plan), subframes }
}

fn check(path: &Path) -> anyhow::Result<()> {
    let started = Instant::now();
    let (first, second) = (Take::read(path)?, Take::read(path)?);
    println!("take {}: {} tracks, ticks {}..={} at {} Hz, complete: {}, fingerprint {:016x}", path.display(), first.tracks.len(), first.header.first_tick, first.header.last_tick, first.header.hz, first.header.complete, first.header.fingerprint);
    let report = check_takes(first, second, &Plan::film());
    let say = |name: &str, c: &Checked| {
        println!("  {name}: {} frames compared, {} differ; solver steps {}; history resets {} (expected {}); reset flagged at each jump and no other frame: {}", c.frames_compared, c.mismatched, c.steps, c.resets, c.resets_expected, c.flagged);
    };
    println!("  two loads of the file are the same take: {}", report.same_file);
    say("straight through", &report.forward);
    say("scrubbed 180, 60, 200, 100, then backward", &report.scrubbed);
    println!("  a camera cut resets the history, and the next frame doesn't: {}", report.cut);
    println!("  shutter samples between ticks agree between loads: {} of 15", report.subframes);
    println!("  checked in {:.1} s", started.elapsed().as_secs_f64());
    if !report.passed() {
        bail!("the check failed");
    }
    println!("PASS: identical poses at matching timestamps across loads and seek orders; no solver steps during playback");
    Ok(())
}

// ---- Playing back, drawn.

/// Which camera a shot is from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Which {
    Wide,
    Low,
}

struct Shot {
    camera: Which,
    frame: u64,
    save: Option<PathBuf>,
}

/// Runs the playback's shots, one a frame: seeks, cuts, and pictures.
struct Director {
    shots: std::collections::VecDeque<Shot>,
    /// Frames drawn before the first shot, while surfaces are made and shadows settle.
    warmup: u32,
    showing: Option<Which>,
    waiting: bool,
    saved: u64,
    started: Option<Instant>,
}

fn shots(frames: u64, pictures: Option<&Path>, stills: bool) -> std::collections::VecDeque<Shot> {
    let save = |dir: &str, frame: u64| pictures.map(|p| p.join(dir).join(format!("f{frame:04}.png")));
    let chosen: Vec<u64> = if stills { [0, 48, 60, 72, 96, 144, 239].into_iter().filter(|f| *f < frames).collect() } else { (0..frames).collect() };
    let mut out = std::collections::VecDeque::new();
    for (camera, dir) in [(Which::Wide, "wide"), (Which::Low, "low")] {
        for &frame in &chosen {
            out.push_back(Shot { camera, frame, save: save(dir, frame) });
        }
    }
    for frame in SCRUB {
        out.push_back(Shot { camera: Which::Wide, frame, save: pictures.map(|p| p.join("seek").join(format!("wide-f{frame:04}.png"))) });
    }
    out
}

fn direct(world: &mut World) {
    let Some(mut director) = world.remove_resource::<Director>() else { return };
    direct_with(world, &mut director);
    world.insert_resource(director);
}

fn direct_with(world: &mut World, director: &mut Director) {
    let cameras = *world.resource::<scene::Cameras>();
    let entity = |which: Which| -> Entity {
        match which {
            Which::Wide => cameras.wide,
            Which::Low => cameras.low,
        }
    };
    if director.warmup > 0 {
        director.warmup -= 1;
        if let Some(first) = director.shots.front() {
            world.resource_mut::<Playback>().seek_frame(first.frame, FILM);
        }
        return;
    }
    if world.resource::<Screenshot>().path.is_some() {
        return;
    }
    if director.waiting {
        director.waiting = false;
        director.saved += 1;
    }
    let started = *director.started.get_or_insert_with(Instant::now);
    let Some(shot) = director.shots.pop_front() else {
        let steps = world.resource::<PhysicsWorld>().steps();
        let stats = *world.resource::<PlaybackStats>();
        let seconds = started.elapsed().as_secs_f64();
        println!("played {} frames ({} saved) in {seconds:.1} s: {:.2} frames a second", stats.frames, director.saved, stats.frames as f64 / seconds.max(1e-9));
        println!("  history resets (cuts and jumps): {}; solver steps during playback: {steps}", stats.history_resets);
        if steps != 0 {
            eprintln!("playback stepped the solver");
        }
        world.resource_mut::<Events<AppExit>>().send(AppExit);
        return;
    };
    if director.showing != Some(shot.camera) {
        scene::switch_to(world, entity(shot.camera));
        if director.showing.is_some() {
            world.resource_mut::<Playback>().cut();
        }
        director.showing = Some(shot.camera);
    }
    world.resource_mut::<Playback>().seek_frame(shot.frame, FILM);
    if let Some(path) = shot.save {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        world.resource_mut::<Screenshot>().request(path);
        director.waiting = true;
    }
}

/// The light of a Paris afternoon, from the square's sky: the sun low over the street to the
/// right, raking across the front so every course and joint throws a shadow.
fn environment() -> anyhow::Result<Environment> {
    let sky = Path::new(env!("CARGO_MANIFEST_DIR")).join("res/paris/sky/sky_4k.hdr");
    let bytes = std::fs::read(&sky).with_context(|| format!("reading {}", sky.display()))?;
    let toward = Vec3::new(0.72, 0.0, 0.69).normalize();
    let mut environment = Environment::from_hdr_with_sun(&bytes, toward)?;
    let elevation = 30f32.to_radians();
    environment.sun_direction = toward * elevation.cos() + Vec3::Y * elevation.sin();
    environment.sun_illuminance *= Vec3::new(1.0, 0.9, 0.76);
    Ok(environment)
}

fn play(path: &Path, pictures: Option<PathBuf>, stills: bool, (width, height): (u32, u32)) -> anyhow::Result<()> {
    let take: SharedTake = Arc::new(Take::read(path)?);
    println!("take {}: {} tracks, ticks {}..={} at {} Hz, fingerprint {:016x}", path.display(), take.tracks.len(), take.header.first_tick, take.header.last_tick, take.header.hz, take.header.fingerprint);
    let frames = (take.header.last_tick * 24 / u64::from(take.header.hz)).max(1);
    let director = Director { shots: shots(frames, pictures.as_deref(), stills), warmup: 40, showing: None, waiting: false, saved: 0, started: None };
    let mut app = App::new();
    app.insert_resource(WindowSettings { title: "mira — a take of a Paris façade".into(), width, height, ..Default::default() })
        .insert_resource(environment()?)
        .insert_resource(ShadowSettings { resolution: 2048, max_distance: 40.0, first_split: 6.0, ..Default::default() })
        .insert_resource(RayTracingSettings { enabled: false, ..Default::default() })
        .insert_resource(PostProcess { exposure: 1.0, vignette: 0.25, contrast: 1.15, saturation: 1.05, ..Default::default() })
        .add_plugins(DefaultPlugins)
        .add_plugins(PhysicsPlugin)
        .add_plugins(TakePlugin);
    app.set_tick_rate(take.header.hz);
    app.insert_resource(Playback::new(take));
    app.insert_resource(director);
    app.add_systems(Stage::Startup, set_up_playback);
    app.add_systems(Stage::PreUpdate, (direct, scene::restyle).chain());
    app.run()
}

/// The set, the cameras and the sun; the simulation held still for the whole playback.
fn set_up_playback(world: &mut World) {
    scene::build_set(world, &Plan::film(), true, true);
    scene::spawn_cameras(world);
    let sun = world.resource::<Environment>().sun_light();
    world.spawn((sun, Name::new("Sun")));
    world.resource_mut::<Live>().pause();
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A short bake of the small façade: released at tick 60, baked to tick 240.
    fn short() -> (Plan, Release) {
        (Plan::small(), Release { tick: 60, at: Vec3::new(0.0, 0.9, -0.8), strength: 6000.0, radius: 4.0, lift: 0.3 })
    }

    fn short_bake(path: Option<&Path>) -> (Take, App) {
        let (plan, release) = short();
        bake(&plan, &release, 240, path).expect("baking")
    }

    #[test]
    fn a_bake_keeps_every_piece_and_lets_them_go_at_the_release() {
        let (take, mut app) = short_bake(None);
        let pieces = app.world.storage::<scene::FacadePiece>().map_or(0, |s| s.entities().len());
        assert!(pieces > 10, "{pieces} pieces");
        assert_eq!(take.tracks.len(), pieces, "a track for each piece, and none for the set");
        assert!(take.header.complete);
        assert_eq!((take.header.first_tick, take.header.last_tick, take.header.hz), (0, 240, HZ));
        // Held still until the release, and then let go.
        let at = |key: u32, tick: u64| take.sample(key, Sample { tick, fraction: 0.0 }).unwrap().translation;
        let still = (0..pieces as u32).all(|k| at(k, 0) == at(k, 60));
        assert!(still, "a piece moved before the release");
        let moved = (0..pieces as u32).filter(|k| at(*k, 0).distance(at(*k, 240)) > 0.05).count();
        assert!(moved > pieces / 4, "only {moved} of {pieces} pieces moved");
        // What the take says at its last tick is where the bodies are.
        for track in &take.tracks {
            let name = track.name.clone().unwrap();
            let transform = app.world.query::<(&Name, &Transform)>().iter().find(|(n, _)| n.0 == name).map(|(_, t)| *t).unwrap();
            assert_eq!(bits(&transform), bits(&take.sample(track.key, Sample { tick: 240, fraction: 0.0 }).unwrap()), "{name}");
        }
    }

    #[test]
    fn the_same_scene_bakes_the_same_take() {
        let (a, _) = short_bake(None);
        let (b, _) = short_bake(None);
        assert_eq!(a, b);
        let (plan, release) = short();
        let moved = Release { tick: 61, ..release.clone() };
        let mut one = bake_app(&plan, &release);
        let mut other = bake_app(&plan, &moved);
        assert_ne!(Baker::fingerprint_of(&mut one.world, &inputs(&plan, &release)), Baker::fingerprint_of(&mut other.world, &inputs(&plan, &moved)), "the release is in the fingerprint");
        let mut same = bake_app(&plan, &release);
        let wider = Plan { bay: plan.bay + 0.1, ..plan.clone() };
        assert_ne!(inputs(&plan, &release), inputs(&wider, &release), "the set is in the fingerprint");
        assert_eq!(Baker::fingerprint_of(&mut one.world, &inputs(&plan, &release)), Baker::fingerprint_of(&mut same.world, &inputs(&plan, &release)));
    }

    #[test]
    fn a_take_written_and_read_again_plays_back_the_same_in_any_order() {
        let path = std::env::temp_dir().join(format!("takes_facade_test_{}.mtake", std::process::id()));
        let (baked, _) = short_bake(Some(&path));
        let (first, second) = (Take::read(&path).unwrap(), Take::read(&path).unwrap());
        assert_eq!(first, baked, "the file holds the take as baked");
        let report = check_takes(first, second, &Plan::small());
        let _ = std::fs::remove_file(&path);
        assert!(report.same_file);
        for c in [&report.forward, &report.scrubbed] {
            assert_eq!(c.mismatched, 0, "{c:?}");
            assert_eq!(c.steps, 0, "playback stepped the solver");
            assert_eq!(c.resets, c.resets_expected, "{c:?}");
            assert!(c.flagged, "{c:?}");
            assert!(c.frames_compared >= 24);
        }
        assert!(report.cut);
        assert_eq!(report.subframes, 15);
        assert!(report.passed());
    }

    /// What is drawn is where the take says in the same frame: each stand-in's world matrix
    /// follows its pose before the frame is drawn, and not a frame late.
    #[test]
    fn the_drawn_place_follows_the_seek_in_the_same_frame() {
        let (take, _) = short_bake(None);
        let take: SharedTake = Arc::new(take);
        let mut app = playback_app(take.clone(), &Plan::small());
        let clock = SimClock::new(take.header.hz);
        for frame in [20, 2, 21, 5] {
            show(&mut app, clock.sample_frame(frame, FILM));
            let late: Vec<u32> = app
                .world
                .query::<(&Proxy, &Transform, &mira::transform::GlobalTransform)>()
                .iter()
                .filter(|(_, t, g)| g.0.w_axis.truncate().distance(t.translation) > 1e-5)
                .map(|(p, ..)| p.key)
                .collect();
            assert!(late.is_empty(), "frame {frame}: {} stand-ins drawn where they were a frame before", late.len());
        }
    }

    #[test]
    fn the_scrub_jumps_where_it_should() {
        assert_eq!(jumps(&[0, 1, 2, 3]), 0);
        assert_eq!(jumps(&[180, 60, 200, 100, 9, 8]), 5);
        let s = shots(240, Some(Path::new("out")), false);
        assert_eq!(s.len(), 240 * 2 + 4);
        assert_eq!(s.iter().filter(|s| s.camera == Which::Low).count(), 240);
    }
}
