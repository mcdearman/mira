//! River: a spring high on a hill, a pond held back by a stone dam, a brook that spills from the
//! dam's notch and runs down its valley over a fall, and a lake at the bottom. All of it is water
//! that flows (`Lake { flows: true }` and `Spring`, see docs/WATER.md): it runs where the ground
//! lets it, carries what floats on it, heaps up before whoever wades and pushes them along.
//!
//! ```text
//! cargo run --release -p river
//! cargo run --release -p river -- film frames 24     # 24 seconds of pictures, at 30 a second
//! cargo run --release -p river -- picture river.png   # one picture, and stop
//! cargo run --release -p river -- bench               # frame rates, and stop
//! ```
//!
//! Walk with W A S D, run with Shift, jump with Space; the camera follows, turned with the arrow
//! keys or the mouse. E throws a log into the water ahead, R breaks the dam, F2 takes a picture.

use std::{path::PathBuf, time::Duration};

use mira::{
    physics::walker::Walker,
    prelude::*,
    render::{Screenshot, Waves},
};

/// Where the bed of the valley runs, across `x`, for each place along `z`.
fn middle(z: f32) -> f32 {
    5.0 * (z / 16.0).sin()
}

/// Where the dam stands, and the fall; the pond above the dam and the lake at the bottom.
const DAM: f32 = -50.0;
const FALL: f32 = -28.0;
const POND: f32 = -62.0;
const LAKE: Vec2 = Vec2::new(0.0, 32.0);
const LAKE_WIDE: f32 = 16.0;
/// How high the dam stands over the bed at its foot, and how deep its notch is cut.
const DAM_HIGH: f32 = 2.6;
const NOTCH: f32 = 0.45;
/// How long and thick a log is.
const LOG: Vec3 = Vec3::new(1.8, 0.28, 0.28);

/// The land: a hillside going down toward +z, with a valley down it that has a groove in its
/// bed, a step that the brook falls over, a hollow above the dam and a bowl at the bottom.
fn height(p: Vec2) -> f32 {
    let (x, z) = (p.x, p.y);
    let across = x - middle(z);
    // Down the hill, and less steep toward the bottom.
    let mut h = 0.09 * (40.0 - z).max(0.0) - 0.02 * (z - 40.0).max(0.0);
    // The valley's sides, and the groove in its bed.
    h += 0.03 * across.abs() * across.abs().min(10.0) - 1.7 * (-(across / 3.0).powi(2)).exp();
    // The step of the fall: all that is above it stands higher.
    h += 2.6 * smooth((z - FALL) / -0.7);
    // A hollow over which the pond stands, above the dam.
    let pond = Vec2::new(across * 0.8, z - POND).length();
    h -= 1.6 * (1.0 - (pond / 11.0).powi(2)).max(0.0);
    // The bowl of the lake.
    let lake = (p - LAKE).length();
    h -= 3.2 * (1.0 - (lake / LAKE_WIDE).powi(2)).max(0.0).powf(0.7);
    h
}

fn smooth(t: f32) -> f32 {
    let t = (t * 0.5 + 0.5).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The lowest of the groove's bed about a place along the valley.
fn bed(z: f32) -> f32 {
    (-8..=8).map(|k| height(Vec2::new(middle(z) + k as f32 * 0.25, z))).fold(f32::MAX, f32::min)
}

/// The three stones of the dam: two that stand full height, and one between them that is lower,
/// for the notch. Taken away when it breaks.
#[derive(Component)]
struct Dam;

/// What the game is doing: as it is played, or a film or a picture for whoever asked.
#[derive(Clone, Debug, PartialEq)]
enum Doing {
    Play,
    Film { folder: PathBuf, seconds: f32, shot: u32 },
    Picture(PathBuf),
    Bench { from: Option<std::time::Instant>, frames: u32, took: Vec<f32> },
}

struct Game {
    doing: Doing,
    broken: bool,
    thrown: u32,
    looks: Option<Handle<Mesh>>,
}

fn build(mut commands: Commands, mut server: ResMut<AssetServer>, mut meshes: ResMut<Assets<Mesh>>, mut game: ResMut<Game>) {
    commands.spawn((Transform::IDENTITY, Land { clearing: 0.0, far: 260.0, ..Land::new("valley") }));
    commands.spawn(Sky { hour: 13.4, wind: 3.5, ..Sky::default() });
    if std::env::var_os("RIVER_PLAIN").is_none() {
        commands.spawn((Transform::IDENTITY, Grass::default()));
    }

    // The pond above the dam, filled to the dam's notch; the spring that feeds it; and the lake
    // at the bottom of the valley. All of them flow.
    let foot = bed(DAM - 1.2);
    let notch = foot + DAM_HIGH - NOTCH;
    let pond_bed = bed(DAM - 2.5);
    commands.spawn((Transform::from_xyz(middle(DAM - 2.5), pond_bed, DAM - 2.5), Name::new("Pond"), Lake { kind: "clear".into(), across: 44.0, deep: notch - pond_bed - 0.02, bank: String::new(), flows: true, ..Lake::default() }));
    let spring = Vec2::new(middle(-84.0), -84.0);
    commands.spawn((Transform::from_xyz(spring.x, height(spring), spring.y), Name::new("Spring"), Spring { rate: 1.1, wide: 1.2, reach: 60.0, kind: "clear".into() }));
    // As deep as its rim lets it be: the lowest of the ground just round the bowl, where the
    // valley goes on below it.
    // A second spring just below the dam, so that a brook runs over the fall from the first.
    let below = Vec2::new(middle(DAM + 4.0), DAM + 4.0);
    commands.spawn((Transform::from_xyz(below.x, height(below), below.y), Name::new("Spring below the dam"), Spring { rate: 0.7, wide: 1.0, reach: 60.0, kind: "clear".into() }));
    let lake_bed = height(LAKE);
    let rim = (0..96).map(|k| LAKE + Vec2::from_angle(k as f32 / 96.0 * std::f32::consts::TAU) * (LAKE_WIDE + 1.5)).map(|p| (-4..=4).map(|j| height(p + Vec2::new(j as f32 * 0.5, 0.0))).fold(f32::MAX, f32::min)).fold(f32::MAX, f32::min);
    commands.spawn((Transform::from_xyz(LAKE.x, lake_bed, LAKE.y), Name::new("Lake"), Lake { across: 46.0, deep: (rim - lake_bed - 0.25).max(0.5), bank: String::new(), flows: true, ..Lake::default() }));

    // The dam, of stone across the valley.
    let stone = Material { color: Color::rgb(0.3, 0.28, 0.25), roughness: 0.9, ..Default::default() };
    let block = server.cube(&mut meshes, 1.0);
    let at = middle(DAM);
    for (from, to, high) in [(-9.0, -0.9, DAM_HIGH), (0.9, 9.0, DAM_HIGH), (-0.9, 0.9, DAM_HIGH - NOTCH)] {
        let wide: f32 = to - from;
        let size = Vec3::new(wide, high + 2.0, 0.9);
        let middle_of = Vec3::new(at + (from + to) * 0.5, foot + high - size.y * 0.5, DAM);
        commands.spawn((Transform::from_translation(middle_of).with_scale(size), Mesh3d(block), stone, Collider::cuboid(size * 0.5), Dam, Name::new("Dam")));
    }

    // Logs afloat on the pond, and the one to throw.
    game.looks = Some(block);
    let bark = Material { color: Color::rgb(0.33, 0.24, 0.16), roughness: 0.85, ..Default::default() };
    for (k, along) in [-58.0f32, -61.0, -64.5, -67.0].into_iter().enumerate() {
        let x = middle(along) + (k as f32 - 1.5) * 1.4;
        let turn = Quat::from_rotation_y(k as f32 * 0.9);
        commands.spawn((Transform::from_xyz(x, notch + 0.3, along).with_rotation(turn).with_scale(LOG), Mesh3d(block), bark, RigidBody::dynamic().with_density(520.0), Collider::cuboid(LOG * 0.5), Name::new("Log")));
    }

    // Whoever walks here, beside the brook below the fall, looking up at it.
    let here = Vec2::new(middle(-16.0) + 3.2, -16.0);
    let player = PlayerWalker { camera: !matches!(game.doing, Doing::Film { .. } | Doing::Picture(_)), ..Default::default() };
    commands.spawn((Transform::from_xyz(here.x, height(here) + 1.0, here.y).with_rotation(Quat::from_rotation_y(0.2)), Walker::default(), player, Name::new("Walker")));
    commands.spawn((Transform::from_xyz(here.x + 2.0, height(here) + 3.0, here.y + 6.0).looking_at(Vec3::new(middle(FALL), bed(FALL), FALL), Vec3::Y), Camera { fov_y: 0.95, near: 0.1, ..Default::default() }));
}

/// E throws a log into the water ahead, and R breaks the dam.
fn keys(mut commands: Commands, keys: Res<ButtonInput<KeyCode>>, mut game: ResMut<Game>, walkers: Query<&Transform, With<PlayerWalker>>, dam: Query<Entity, With<Dam>>, time: Res<Time>, mut shot: ResMut<Screenshot>) {
    if keys.just_pressed(KeyCode::KeyR) {
        breaks(&mut commands, &mut game, &dam);
    }
    if keys.just_pressed(KeyCode::KeyE) {
        if let Some(at) = walkers.iter().next() {
            let ahead = at.rotation * Vec3::NEG_Z;
            let from = at.translation + ahead * 1.2 + Vec3::Y * 0.9;
            throw(&mut commands, &mut game, from, ahead * 5.0 + Vec3::Y * 2.0);
        }
    }
    if keys.just_pressed(KeyCode::F2) {
        let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(PathBuf::from);
        let folder = home.map(|home| home.join("Pictures")).filter(|folder| folder.is_dir()).unwrap_or_default();
        shot.request(folder.join(format!("River {}.png", time.frame_count())));
    }
}

fn breaks(commands: &mut Commands, game: &mut Game, dam: &Query<Entity, With<Dam>>) {
    if game.broken {
        return;
    }
    game.broken = true;
    for stone in dam.iter() {
        commands.despawn(stone);
    }
}

/// A log, thrown from a place.
fn log(thrown: &mut u32, looks: Option<Handle<Mesh>>, from: Vec3, velocity: Vec3) -> Option<(Transform, Mesh3d, Material, RigidBody, Collider, Name)> {
    *thrown += 1;
    let bark = Material { color: Color::rgb(0.36, 0.27, 0.18), roughness: 0.85, ..Default::default() };
    let mut body = RigidBody::dynamic().with_density(520.0);
    body.linear_velocity = velocity;
    let turn = Quat::from_rotation_y(*thrown as f32 * 1.3);
    Some((Transform::from_translation(from).with_rotation(turn).with_scale(LOG), Mesh3d(looks?), bark, body, Collider::cuboid(LOG * 0.5), Name::new("Log")))
}

fn throw(commands: &mut Commands, game: &mut Game, from: Vec3, velocity: Vec3) {
    if let Some(log) = log(&mut game.thrown, game.looks, from, velocity) {
        commands.spawn(log);
    }
}

/// Where the camera is in a film, at a time, and what it looks at: the brook over the fall, the
/// dam as it breaks, the flood going down the valley, and the lake as it comes in.
fn shot_at(t: f32) -> (Vec3, Vec3) {
    let at = |z: f32, aside: f32, up: f32| Vec3::new(middle(z) + aside, height(Vec2::new(middle(z) + aside, z)) + up, z);
    let look = |z: f32, up: f32| Vec3::new(middle(z), bed(z) + up, z);
    let keys: [(f32, Vec3, Vec3); 8] = [
        (0.0, at(FALL + 7.0, 3.5, 1.4), look(FALL - 0.5, 0.6)),
        (5.0, at(FALL + 5.0, -3.0, 1.8), look(FALL - 2.0, 0.4)),
        (8.0, at(DAM + 11.0, 5.0, 2.4), look(DAM, 1.4)),
        (12.0, at(DAM + 12.0, 6.0, 3.0), look(DAM + 3.0, 0.6)),
        (15.0, at(FALL + 3.0, 6.5, 2.8), look(FALL - 1.0, 0.5)),
        (19.0, at(6.0, 7.5, 3.0), look(-2.0, 0.2)),
        (23.0, Vec3::new(LAKE.x + 14.0, height(LAKE + Vec2::new(14.0, -9.0)) + 3.5, LAKE.y - 9.0), Vec3::new(LAKE.x - 2.0, height(LAKE) + 2.4, LAKE.y)),
        (30.0, Vec3::new(LAKE.x + 16.0, height(LAKE + Vec2::new(16.0, -3.0)) + 4.0, LAKE.y - 3.0), Vec3::new(LAKE.x - 4.0, height(LAKE) + 2.4, LAKE.y - 6.0)),
    ];
    let k = keys.iter().rposition(|(from, _, _)| *from <= t).unwrap_or(0).min(keys.len() - 2);
    let (a, b) = (keys[k], keys[k + 1]);
    let s = ((t - a.0) / (b.0 - a.0)).clamp(0.0, 1.0);
    let s = s * s * (3.0 - 2.0 * s);
    (a.1.lerp(b.1, s), a.2.lerp(b.2, s))
}

/// When the dam breaks in a film, and when logs are thrown in above the fall.
const BREAKS: f32 = 10.0;
const THROWN: [f32; 3] = [1.0, 2.5, 4.0];

/// For a film, a picture or a bench: what the camera does, when the dam breaks and what is
/// thrown in, and when it is done.
fn conduct(world: &mut World) {
    let t = world.resource::<Time>().elapsed_secs();
    let frame = world.resource::<Time>().frame_count();
    let mut game = world.remove_resource::<Game>().expect("the game");
    // Some seconds for the land and the water to be made, and for the brook to come down to the
    // lake, before anything is seen.
    let settle = if matches!(game.doing, Doing::Film { .. }) { 17.0 } else { 4.0 };
    if std::env::var_os("RIVER_SAY").is_some() && frame.is_multiple_of(60) {
        let mut line = format!("t {t:.1}:");
        for z in (-88..=44).step_by(8) {
            let z = z as f32;
            let p = Vec3::new(middle(z), bed(z), z);
            let level = mira::water::at(world, p);
            let moving = mira::water::moving(world, p);
            line += &match level {
                Some(level) => format!(" {z}:{:.2}/{:.1}", level - p.y, moving.length()),
                None => format!(" {z}:-"),
            };
        }
        println!("{line}");
    }
    match &mut game.doing {
        Doing::Play => {}
        Doing::Film { folder, seconds, shot } => {
            let t = t - settle;
            // Nobody sees it drawn while it settles, so it may be drawn small.
            world.resource_mut::<PostProcess>().render_scale = if t >= -0.5 { 1.0 } else { 0.2 };
            if t >= 0.0 {
                let (from, to) = shot_at(t);
                set_camera(world, from, to);
                let dt = world.resource::<Time>().delta_secs();
                for when in THROWN {
                    if t >= when && t - dt < when {
                        let z = FALL - 9.0 - when;
                        let from = Vec3::new(middle(z) + 2.5, bed(z) + 1.4, z);
                        if let Some(log) = log(&mut game.thrown, game.looks, from, Vec3::new(-2.0, 1.0, 1.0)) {
                            world.spawn(log);
                        }
                    }
                }
                if t >= BREAKS && !game.broken {
                    game.broken = true;
                    let stones: Vec<Entity> = world.query_filtered::<Entity, With<Dam>>().iter().collect();
                    stones.into_iter().for_each(|stone| {
                        world.despawn(stone);
                    });
                }
                if world.resource::<Screenshot>().path.is_none() {
                    *shot += 1;
                    let path = folder.join(format!("{:05}.png", *shot));
                    world.resource_mut::<Screenshot>().request(path);
                }
                if t > *seconds {
                    world.resource_mut::<Events<AppExit>>().send(AppExit);
                }
            } else {
                let (from, to) = shot_at(0.0);
                set_camera(world, from, to);
            }
        }
        Doing::Picture(path) => {
            let (from, to) = shot_at(0.0);
            set_camera(world, from, to);
            if t > settle + 6.0 && frame.is_multiple_of(2) && world.resource::<Screenshot>().path.is_none() {
                if path.as_os_str().is_empty() {
                    world.resource_mut::<Events<AppExit>>().send(AppExit);
                } else {
                    world.resource_mut::<Screenshot>().request(std::mem::take(path));
                }
            }
        }
        Doing::Bench { from, frames, took } => {
            if t > settle + 4.0 {
                let since = from.get_or_insert_with(std::time::Instant::now);
                *frames += 1;
                took.push(world.resource::<Time>().delta_secs());
                if since.elapsed().as_secs_f32() > 20.0 {
                    let each = since.elapsed().as_secs_f32() / *frames as f32;
                    took.sort_by(f32::total_cmp);
                    let at = |part: f32| took.get((took.len() as f32 * part) as usize).map_or(0.0, |took| took * 1000.0);
                    let size = world.get_resource::<Window>().map_or(Default::default(), |w| w.size());
                    println!("BENCH river: {:.1} frames a second, {:.2} ms, at {}x{}; half take under {:.1} ms, nine in ten under {:.1} ms", 1.0 / each, each * 1000.0, size.x, size.y, at(0.5), at(0.9));
                    world.resource_mut::<Events<AppExit>>().send(AppExit);
                }
            }
        }
    }
    world.insert_resource(game);
}

fn set_camera(world: &mut World, from: Vec3, to: Vec3) {
    let cameras: Vec<Entity> = world.query_filtered::<Entity, With<Camera>>().iter().collect();
    for camera in cameras {
        if let Some(at) = world.get_mut::<Transform>(camera) {
            *at = Transform::from_translation(from).looking_at(to, Vec3::Y);
        }
    }
}

fn main() -> anyhow::Result<()> {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).init();
    let words: Vec<String> = std::env::args().skip(1).collect();
    let doing = match words.first().map(String::as_str) {
        None => Doing::Play,
        Some("film") => Doing::Film { folder: words.get(1).map_or("frames".into(), PathBuf::from), seconds: words.get(2).and_then(|s| s.parse().ok()).unwrap_or(24.0), shot: 0 },
        Some("picture") => Doing::Picture(words.get(1).map_or("river.png".into(), PathBuf::from)),
        Some("bench") => Doing::Bench { from: None, frames: 0, took: Vec::new() },
        Some(other) => anyhow::bail!("don't know {other}: try film, picture, bench or no words at all"),
    };
    if let Doing::Film { folder, .. } = &doing {
        std::fs::create_dir_all(folder)?;
    }
    let number = |name: &str, or: u32| std::env::var(name).ok().and_then(|v| v.parse().ok()).unwrap_or(or);
    let offline = matches!(doing, Doing::Film { .. } | Doing::Picture(_));
    let mut app = App::new();
    app.insert_resource(WindowSettings { title: "River".into(), width: number("WIDE", 1440), height: number("TALL", 810), vsync: !offline && !matches!(doing, Doing::Bench { .. }), ..Default::default() })
        .insert_resource(RayTracingSettings { enabled: false, ..Default::default() })
        .insert_resource(Multisampling(false))
        .insert_resource(PostProcess { taa: true, ..Default::default() })
        .insert_resource(Waves { wind: 2.5, ..Default::default() })
        .insert_resource(Game { doing, broken: false, thrown: 0, looks: None })
        .add_land("valley", |place: Vec2, _: u32| height(place))
        .add_plugins(DefaultPlugins)
        .add_plugins(PhysicsPlugin)
        .add_systems(Stage::Startup, build)
        .add_systems(Stage::Update, keys)
        .add_systems(Stage::First, conduct);
    if offline {
        // Each frame is a thirtieth of a second, however long it takes to draw.
        app.world.resource_mut::<Time>().set_fixed_step(Some(Duration::from_secs_f64(1.0 / 30.0)));
    }
    app.run()
}
