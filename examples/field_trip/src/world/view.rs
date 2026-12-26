//! For looking at the land by itself, with boxes for whatever stands on it.
//!
//! ```text
//! field_trip land out.png x y z yaw pitch   # y metres above the ground, angles in degrees
//! field_trip land out.png x y z yaw pitch smoke  # and everything that can be let off
//! field_trip land-run folder                # a box drives over a field (or `wheat`, `corn`, `stubble`, `road`), leaving its marks
//! ```

use std::{path::PathBuf, time::Duration};

use mira::{
    glam::{EulerRot, Quat, Vec2, Vec3},
    prelude::*,
    render::Screenshot,
};

use super::{
    chunks::Chunks,
    crops::{moved, Crops},
    dust::Dust,
    props::{Pieces, PropModels, Props},
    tracks::Tracks,
    Focus,
};
use crate::land::{self, Ground};

const FRAME: f32 = 1.0 / 60.0;

/// Boxes, cones and drums for everything, the size the real things are.
fn stand_ins(meshes: &mut Assets<Mesh>) -> PropModels {
    let mut piece = |mesh: Mesh, rgb: (f32, f32, f32)| (meshes.add(mesh), Material { color: Color::rgb(rgb.0, rgb.1, rgb.2), roughness: 0.9, ..Default::default() });
    let block = |x: f32, y: f32, z: f32| Mesh::rounded_box(Vec3::new(x, y, z), 0.02);
    let standing = |mesh: Mesh, high: f32| moved(mesh, Vec3::Y * high);
    let mut tree = |wide: f32, tall: f32, green: (f32, f32, f32)| -> [Pieces; 2] {
        let mut crown = |sectors, stacks| {
            let mut mesh = Mesh::uv_sphere(1.0, sectors, stacks);
            for vertex in &mut mesh.vertices {
                let [x, y, z] = vertex.position;
                let lump = 1.0 + 0.14 * (x * 7.0 + y * 3.0).sin() * (z * 6.0).cos();
                vertex.position = [x * wide * lump, (y + 1.0) * tall * 0.4 * lump + tall * 0.2, z * wide * lump];
            }
            piece(mesh, green)
        };
        let (near, far) = (crown(20, 14), crown(9, 6));
        [vec![piece(standing(Mesh::frustum(0.28, 0.18, tall * 0.5, 8), tall * 0.25), (0.12, 0.09, 0.06)), near], vec![far]]
    };
    let trees = [tree(2.6, 8.0, (0.07, 0.1, 0.03)), tree(3.4, 7.0, (0.1, 0.12, 0.035)), tree(1.7, 10.0, (0.055, 0.085, 0.03))];
    let mut pole = Mesh::frustum(0.16, 0.12, 9.0, 8);
    pole = standing(pole, 4.5);
    pole.append(&block(2.2, 0.12, 0.12), Mat4::from_translation(Vec3::Y * 8.4));
    let mut drum = Mesh::default();
    drum.append(&Mesh::frustum(0.75, 0.75, 1.3, 20), Mat4::from_rotation_translation(Quat::from_rotation_z(std::f32::consts::FRAC_PI_2), Vec3::Y * 0.75));
    let mut fence = Mesh::default();
    for x in [-2.0, 0.0] {
        fence.append(&block(0.12, 1.3, 0.12), Mat4::from_translation(Vec3::new(x, 0.6, 0.0)));
    }
    for y in [0.5, 1.0] {
        fence.append(&block(4.0, 0.12, 0.05), Mat4::from_translation(Vec3::new(0.0, y, 0.0)));
    }
    let mut sign = standing(block(0.07, 2.2, 0.07), 1.1);
    sign.append(&block(1.3, 0.8, 0.04), Mat4::from_translation(Vec3::Y * 2.0));
    PropModels {
        pole: vec![piece(pole, (0.14, 0.1, 0.07))],
        trees,
        bale: vec![piece(drum, (0.55, 0.42, 0.2))],
        barn: vec![piece(standing(block(9.0, 7.0, 15.0), 3.5), (0.28, 0.06, 0.04))],
        silo: vec![piece(standing(Mesh::frustum(3.0, 3.0, 13.0, 24), 6.5), (0.6, 0.6, 0.58))],
        house: vec![piece(standing(block(8.0, 6.0, 11.0), 3.0), (0.66, 0.63, 0.56))],
        fence: vec![piece(fence, (0.5, 0.48, 0.44))],
        sign: vec![piece(sign, (0.05, 0.2, 0.09))],
        wire_at: [Vec3::new(-1.0, 8.5, 0.0), Vec3::new(1.0, 8.5, 0.0)],
    }
}

/// A picture to be taken: on which frame of the run, from where, looking how.
struct Shot {
    path: PathBuf,
    frame: u32,
    from: Box<dyn Fn(Vec3, Vec3) -> (Vec3, Quat) + Send + Sync>,
}

struct Began(std::time::Instant);

/// What is being looked at, and how far it has got.
struct Viewing {
    shots: Vec<Shot>,
    /// Frames of the run since the land was ready.
    frame: u32,
    waited: u32,
    /// Boxes that drive: where each begins, its way, and how it weaves.
    drivers: Vec<Driver>,
    /// Let off everything that smokes.
    smoking: bool,
    slowest: Duration,
    all: Duration,
    /// When each frame that was drawn began.
    drawn: Vec<std::time::Instant>,
}

/// Everything the dust can do, in a row across the view.
fn let_off(world: &mut World, eye: Vec3, turn: Quat, frame: u32) {
    let (ahead, side) = (turn * Vec3::NEG_Z, turn * Vec3::X);
    let place = |n: f32| {
        let at = eye + ahead * 13.0 + side * (n - 3.5) * 2.9;
        Vec3::new(at.x, land::height(at.x, at.z), at.z)
    };
    world.resource_scope(|world, dust: &mut Dust| {
        let particles = world.resource_mut::<Particles>();
        dust.smoke_plume(particles, place(0.0) + Vec3::Y, Vec3::ZERO, 1.0, FRAME);
        dust.smoke_plume(particles, place(1.0) + Vec3::Y, Vec3::ZERO, 0.1, FRAME);
        dust.flare_smoke(particles, place(2.0), FRAME);
        dust.wheel(particles, place(3.0), side * 3.0, Ground::Tarmac, 1.0, FRAME);
        dust.wheel(particles, place(6.0), side * 6.0, Ground::Mud, 1.0, FRAME);
        if frame.is_multiple_of(16) {
            dust.spark(particles, place(4.0) + Vec3::Y, side * 6.0, 24);
            dust.glass(particles, place(5.0) + Vec3::Y * 1.6, side);
        }
        if frame % 60 == 20 {
            dust.dirt_burst(particles, place(7.0), Ground::Soil, 1.0);
        }
        dust.muzzle(particles, place(3.5) + Vec3::Y * 2.4, side);
    });
}

struct Driver {
    at: Vec2,
    heading: f32,
    speed: f32,
    weave: f32,
    long: f32,
    entity: Option<Entity>,
}

fn app(viewing: Viewing, focus: Focus) -> App {
    let mut app = App::new();
    let size = |name: &str, or: u32| std::env::var(name).ok().and_then(|n| n.parse().ok()).unwrap_or(or);
    app.insert_resource(WindowSettings { title: "Field Trip: the land".into(), width: size("WIDE", 1280), height: size("TALL", 720), ..Default::default() })
        .insert_resource(RayTracingSettings { enabled: false, ..Default::default() })
        .insert_resource(Multisampling(false))
        .insert_resource(focus);
    super::light(&mut app);
    app.add_plugins(DefaultPlugins);
    // Either side of the world's own systems, for how long they take.
    app.add_systems(Stage::PostUpdate, |world: &mut World| world.insert_resource(Began(std::time::Instant::now())));
    app.add_plugins(super::plugin);
    app.add_systems(Stage::PostUpdate, |world: &mut World| {
        let took = world.resource::<Began>().0.elapsed();
        let viewing = world.resource_mut::<Viewing>();
        if viewing.frame > 1 {
            viewing.all += took;
            viewing.slowest = viewing.slowest.max(took);
        }
    });
    app.insert_resource(viewing);
    app.world.resource_mut::<Time>().set_fixed_step(Some(Duration::from_secs_f32(FRAME)));
    app.add_systems(Stage::Startup, |world: &mut World| {
        let models = stand_ins(world.resource_mut::<Assets<Mesh>>());
        world.insert_resource(models);
        world.spawn((Transform::IDENTITY, Camera { fov_y: 52f32.to_radians(), near: 0.15, active: false, ..Default::default() }));
    });
    app.add_systems(Stage::Update, look);
    app
}

fn look(world: &mut World) {
    world.resource_scope(|world, viewing: &mut Viewing| {
        if !super::ready(world) {
            viewing.waited += 1;
            std::thread::sleep(Duration::from_millis(5));
            return;
        }
        if viewing.frame == 0 {
            let chunks = world.resource::<Chunks>();
            println!("the land was ready after {} frames; {} pieces, {:.2} ms each to make, {:.2} the longest", viewing.waited, chunks.took.0, chunks.took.1 / chunks.took.0.max(1) as f32, chunks.took.2);
        }
        viewing.frame += 1;
        let mut bus = world.resource::<Focus>().at;
        let mut going = Vec3::ZERO;
        for (n, driver) in viewing.drivers.iter_mut().enumerate() {
            let turn = driver.weave * (viewing.frame as f32 * FRAME * 0.9 + n as f32).sin();
            driver.heading += turn * FRAME;
            let way = Vec2::new(driver.heading.cos(), driver.heading.sin());
            driver.at += way * driver.speed * FRAME;
            let (high, up) = land::ground(driver.at.x, driver.at.y);
            let (at, ahead) = (Vec3::new(driver.at.x, high, driver.at.y), Vec3::new(way.x, 0.0, way.y));
            let side = ahead.cross(Vec3::Y);
            let velocity = ahead * driver.speed;
            if n == 0 {
                (bus, going) = (at, ahead);
            }
            let slide = (turn.abs() * 1.6).min(1.0) * 0.6;
            for (wheel, (along, out)) in [(-0.36, -1.0), (-0.36, 1.0), (0.32, -1.0), (0.32, 1.0)].into_iter().enumerate() {
                let place = at - ahead * along * driver.long + side * out * 0.95;
                let spot = land::spot(place.x, place.z);
                let place = Vec3::new(place.x, land::height(place.x, place.z), place.z);
                let wide = if driver.long > 8.0 { 0.42 } else { 0.24 };
                world.resource_mut::<Tracks>().press((n * 8 + wheel) as u64, place, side, wide, slide, spot.ground);
                world.resource_scope(|world, dust: &mut Dust| dust.wheel(world.resource_mut::<Particles>(), place, velocity, spot.ground, slide, FRAME));
            }
            world.resource_mut::<Crops>().trample(driver.at, 1.2);
            let turned = Quat::from_rotation_arc(Vec3::Y, up) * Quat::from_rotation_y((-ahead.x).atan2(-ahead.z));
            let tall = if driver.long > 8.0 { 2.6 } else { 1.2 };
            let place = Transform::from_translation(at + Vec3::Y * (tall * 0.5 + 0.4)).with_rotation(turned);
            match driver.entity {
                Some(entity) => _ = world.insert(entity, place),
                None => {
                    let mesh = world.resource_mut::<Assets<Mesh>>().add(Mesh::rounded_box(Vec3::new(if tall > 2.0 { 2.5 } else { 1.9 }, tall, driver.long), 0.2));
                    let color = if tall > 2.0 { Color::rgb(0.75, 0.38, 0.02) } else { Color::rgb(0.04, 0.04, 0.045) };
                    driver.entity = Some(world.spawn((place, Mesh3d(mesh), Material { color, roughness: 0.4, ..Default::default() })));
                }
            }
        }

        // The camera is awake only for the frames a picture is blended from: the rest are
        // quick, which on a card of software is most of the time there is.
        let shot = viewing.shots.first();
        let (eye, turn) = shot.map_or((bus, Quat::IDENTITY), |shot| (shot.from)(bus, going));
        world.insert_resource(Focus { at: bus, eye });
        if viewing.smoking {
            let_off(world, eye, turn, viewing.frame);
        }
        let awake = shot.is_some_and(|shot| viewing.frame + 10 >= shot.frame);
        if awake {
            viewing.drawn.push(std::time::Instant::now());
        }
        for (mut camera, mut at) in &mut world.query::<(&mut Camera, &mut Transform)>() {
            camera.active = awake;
            *at = Transform::from_translation(eye).with_rotation(turn);
        }
        let Some(shot) = shot else {
            if world.resource::<Screenshot>().path.is_none() {
                report(world, viewing);
                world.resource_mut::<Events<AppExit>>().send(AppExit);
            }
            return;
        };
        if viewing.frame >= shot.frame {
            let path = shot.path.clone();
            world.resource_mut::<Screenshot>().request(path);
            viewing.shots.remove(0);
        }
    });
}

fn report(world: &mut World, viewing: &Viewing) {
    let (pieces, triangles) = world.resource::<Chunks>().drawn();
    let (lengths, ribbons) = world.resource::<Tracks>().count();
    println!(
        "{} frames; the world's part of one {:.2} ms, at most {:.2}; {pieces} pieces of land with {triangles} triangles; {} crop entities; {} things standing; {lengths} lengths of track in {ribbons} meshes; {} particles; {} entities",
        viewing.frame,
        viewing.all.as_secs_f32() * 1000.0 / viewing.frame.max(1) as f32,
        viewing.slowest.as_secs_f32() * 1000.0,
        world.resource::<Crops>().standing(),
        world.resource::<Props>().len(),
        world.resource::<Particles>().len(),
        world.entity_count(),
    );
    // What is asked of the card: a draw for each mesh in each material there is.
    let mut draws = std::collections::HashSet::new();
    for (mesh, lods) in world.query::<(Option<&Mesh3d>, Option<&Lods>)>().iter() {
        draws.extend(mesh.map(|mesh| mesh.0));
        draws.extend(lods.iter().flat_map(|lods| lods.0.iter().map(|level| level.mesh)));
    }
    let mut frames: Vec<f32> = viewing.drawn.windows(2).map(|pair| (pair[1] - pair[0]).as_secs_f32() * 1000.0).collect();
    frames.sort_by(f32::total_cmp);
    println!("{} draws; a frame drawn in {:.0} ms, half the time", draws.len(), frames.get(frames.len() / 2).copied().unwrap_or(0.0));
}

/// `land out.png x y z yaw pitch`
pub fn still(args: &[String]) -> anyhow::Result<()> {
    let path = args.first().map_or("land.png", |path| path.as_str());
    let number = |n: usize, or: f32| args.get(n).and_then(|n| n.parse().ok()).unwrap_or(or);
    let (x, z) = (number(1, 0.0), number(3, 200.0));
    let eye = Vec3::new(x, land::height(x, z) + number(2, 2.0), z);
    let turn = Quat::from_euler(EulerRot::YXZ, number(4, 0.0).to_radians(), number(5, -8.0).to_radians(), 0.0);
    println!("{:?}", land::spot(x, z));
    let shot = Shot { path: path.into(), frame: 90, from: Box::new(move |_, _| (eye, turn)) };
    let smoking = args.get(6).is_some();
    app(Viewing { shots: vec![shot], frame: 0, waited: 0, drivers: Vec::new(), smoking, slowest: Duration::ZERO, all: Duration::ZERO, drawn: Vec::new() }, Focus { at: eye, eye }).run()
}

/// `land-run folder [ground]`
pub fn run(args: &[String]) -> anyhow::Result<()> {
    let folder = PathBuf::from(args.first().map_or("land-run", |path| path.as_str()));
    std::fs::create_dir_all(&folder)?;
    let ground = match args.get(1).map(|word| word.as_str()) {
        Some("wheat") => Ground::Wheat,
        Some("corn") => Ground::Corn,
        Some("stubble") => Ground::Stubble,
        Some("road") => Ground::Tarmac,
        _ => Ground::Soil,
    };
    let (from, heading) = open_way(ground);
    let after = |back: f32, aside: f32, speed: f32, weave: f32| {
        let way = Vec2::new(heading.cos(), heading.sin());
        Driver { at: from - way * back + way.perp() * aside, heading, speed, weave, long: if back == 0.0 { 10.6 } else { 4.9 }, entity: None }
    };
    let shot = |name: &str, frame, from: Box<dyn Fn(Vec3, Vec3) -> (Vec3, Quat) + Send + Sync>| Shot { path: folder.join(name), frame, from };
    let looking = |at: Vec3, to: Vec3| (at, Transform::from_translation(at).looking_at(to, Vec3::Y).rotation);
    let shots = vec![
        shot("behind.png", 330, Box::new(move |bus, way| looking(bus - way * 15.0 + Vec3::Y * 5.6, bus + way * 6.0 + Vec3::Y * 1.6))),
        shot("beside.png", 345, Box::new(move |bus, way| looking(bus + way * 22.0 + way.cross(Vec3::Y) * 17.0 + Vec3::Y * 2.2, bus - way * 8.0 + Vec3::Y * 2.0))),
        shot("helicopter.png", 360, Box::new(move |bus, way| {
            let out = (way * 0.55 + way.cross(Vec3::Y) * 0.83).normalize();
            looking(bus + out * 156.0 + Vec3::Y * 90.0, bus - way * 14.0)
        })),
        shot("above.png", 375, Box::new(move |bus, way| looking(bus - way * 60.0 + way.cross(Vec3::Y) * 60.0 + Vec3::Y * 150.0, bus - way * 40.0))),
    ];
    // What is left behind, from where it began, once the dust has gone.
    let way = Vec2::new(heading.cos(), heading.sin());
    let begun = from - way * 6.0 + way.perp() * 3.0;
    let begun = Vec3::new(begun.x, land::height(begun.x, begun.y) + 3.4, begun.y);
    let mut shots = shots;
    shots.push(shot("left.png", 800, Box::new(move |_, _| looking(begun, begun + Vec3::new(way.x, -0.22, way.y)))));
    let drivers = vec![after(0.0, 0.0, 30.0, 0.22), after(24.0, 5.0, 30.0, 0.3), after(34.0, -7.0, 30.0, 0.25), after(55.0, 2.0, 30.5, 0.35)];
    let at = Vec3::new(from.x, land::height(from.x, from.y), from.y);
    app(Viewing { shots, frame: 0, waited: 0, drivers, smoking: false, slowest: Duration::ZERO, all: Duration::ZERO, drawn: Vec::new() }, Focus { at, eye: at }).run()
}

/// Somewhere to begin, and a way to go, with most of two hundred metres of this ground ahead.
fn open_way(ground: Ground) -> (Vec2, f32) {
    let mut best = (0, Vec2::ZERO, 0.0);
    for n in 0..4000 {
        let at = Vec2::new(land::chance(n, 1, 55) - 0.5, land::chance(n, 2, 55) - 0.5) * 4000.0;
        let heading = land::chance(n, 3, 55) * std::f32::consts::TAU;
        let way = Vec2::new(heading.cos(), heading.sin());
        let count = (0..40).filter(|k| {
            let at = at + way * (*k as f32 * 5.0 - 10.0);
            land::spot(at.x, at.y).ground == ground
        });
        let count = count.count();
        if count > best.0 {
            best = (count, at, heading);
        }
    }
    (best.1, best.2)
}
