//! For looking at the models while they are made:
//! `field_trip models out.png [name] [degrees round] [degrees up] [metres away]`.

use std::path::PathBuf;

use mira::{prelude::*, render::Screenshot};

use super::*;
use crate::powers::Power;

/// The pieces, where they stand.
type Set = Vec<(Pieces, Transform)>;

/// A vehicle on its wheels with its beacons on it, as the game would put it together.
fn on_wheels(car: Car, spec: &crate::specs::Spec) -> Set {
    let mut set = Vec::new();
    for axle in spec.axles {
        for side in [1.0f32, -1.0] {
            let wheel = car.wheel_twin.as_ref().filter(|_| axle.twin).unwrap_or(&car.wheel);
            let turn = if side < 0.0 { std::f32::consts::PI } else { 0.0 } + if axle.steers { 0.25 } else { 0.0 };
            set.push((wheel.clone(), Transform::from_translation(Vec3::new(axle.half_track * side, spec.wheel_radius, axle.z)).with_rotation(Quat::from_rotation_y(turn))));
        }
    }
    for b in &car.beacons {
        set.push((vec![beacon_lens(b.red)], Transform::from_translation(b.at).with_scale(b.half)));
    }
    set.push((car.body, Transform::IDENTITY));
    set
}

fn set(name: &str) -> Set {
    use crate::specs::*;
    let at = |p: Pieces| vec![(p, Transform::IDENTITY)];
    let by = |x: f32, y: f32, z: f32| Transform::from_translation(Vec3::new(x, y, z));
    match name {
        "bus" | "flagged" => {
            let mut all = on_wheels(bus(), &BUS);
            if name == "bus" {
                return all;
            }
            let (pole, foot, _) = flag_pole();
            all.push((pole, Transform::from_translation(foot)));
            all
        }
        "wreck" => {
            let mut car = bus();
            for (mesh, _) in &mut car.body {
                dent(mesh, Vec3::new(1.2, 1.3, 2.0), Vec3::new(-0.4, 0.0, 0.1), 1.2);
                dent(mesh, Vec3::new(0.9, 1.1, -4.7), Vec3::new(-0.2, 0.0, 0.35), 0.9);
            }
            on_wheels(car, &BUS)
        }
        "cruiser" => on_wheels(cruiser(), &CRUISER),
        "pickup" => on_wheels(pickup(), &PICKUP),
        "armour" => {
            let mut all = on_wheels(armour(), &ARMOUR);
            all.push((turret(), Transform::from_translation(TURRET_AT)));
            all
        }
        "barn" => at(barn()),
        "silo" => at(silo()),
        "house" => at(house()),
        "trees" => (0..3).flat_map(|k| [(tree(k, false), by(k as f32 * 9.0 - 9.0, 0.0, 0.0)), (tree(k, true), by(k as f32 * 9.0 - 9.0, 0.0, 11.0))]).collect(),
        "small" => {
            let mut all = vec![
                (spike_strip(), by(0.0, 0.0, -1.5)), (officer(), by(-2.2, 0.0, 0.0)), (sign(), by(2.4, 0.0, 0.0)), (bale(), by(0.4, 0.75, 0.6)), (fence(), by(-1.0, 0.0, 2.2)),
                (flare(), by(-1.2, 0.0, -0.4)), (turret(), by(4.2, 0.0, 1.0)),
            ];
            all.extend(debris().into_iter().enumerate().map(|(i, p)| (p, by(i as f32 * 1.1 - 2.8, 0.35, -2.8))));
            all
        }
        "pole" => at(pole()),
        "prizes" => Power::ALL.into_iter().enumerate().map(|(i, kind)| (gear::prize(kind), by(i as f32 * 3.6 - 3.6, 1.4, 0.0))).collect(),
        "geared" => {
            let mut all = set("bus");
            all.extend([(gear::bottles(), Transform::IDENTITY), (gear::blade(), Transform::IDENTITY)]);
            all.extend(gear::JETS.map(|at| (gear::flame(), Transform::from_translation(at).with_scale(Vec3::new(1.0, 1.0, 2.0)))));
            for axle in BUS.axles {
                for side in [1.0f32, -1.0] {
                    let turn = Quat::from_rotation_y(if side < 0.0 { std::f32::consts::PI } else { 0.0 });
                    all.push((gear::bands(axle.twin), Transform::from_translation(Vec3::new(axle.half_track * side, BUS.wheel_radius, axle.z)).with_rotation(turn)));
                }
            }
            all
        }
        _ => {
            let mut all = Vec::new();
            for (i, name) in ["cruiser", "bus", "pickup", "armour"].into_iter().enumerate() {
                let x = [-4.0, 0.0, 4.0, 8.0][i];
                all.extend(set(name).into_iter().map(|(p, t)| (p, Transform { translation: t.translation + Vec3::X * x, ..t })));
            }
            all.push((tree(0, false), by(-9.0, 0.0, 9.0)));
            all.push((barn(), by(12.0, 0.0, 24.0)));
            all.push((silo(), by(3.0, 0.0, 24.0)));
            all.push((house(), by(-10.0, 0.0, 26.0)));
            all
        }
    }
}

struct Picture {
    path: PathBuf,
    frame: u32,
}

pub fn run(mut args: impl Iterator<Item = String>) {
    let path = PathBuf::from(args.next().unwrap_or_else(|| "models.png".into()));
    let name = args.next().unwrap_or_default();
    let numbers: Vec<f32> = args.filter_map(|a| a.parse().ok()).collect();
    if name == "flag" {
        let flag = flag_picture();
        std::fs::write(&path, flag.data).expect("the picture's pixels");
        return println!("{} by {}", flag.width, flag.height);
    }
    let set = set(&name);
    let points = || set.iter().flat_map(|(p, t)| p.iter().flat_map(move |(m, _)| m.vertices.iter().map(move |v| t.translation + t.rotation * (Vec3::from(v.position) * t.scale))));
    let (lo, hi) = points().fold((Vec3::MAX, Vec3::MIN), |(lo, hi), p| (lo.min(p), hi.max(p)));
    let number = |i: usize, or: f32| numbers.get(i).copied().unwrap_or(or);
    let (round, up) = (number(0, 35.0).to_radians(), number(1, 14.0).to_radians());
    let away = number(2, (hi - lo).length() * 1.05);
    let target = Vec3::new((lo.x + hi.x) * 0.5, (lo.y + hi.y) * 0.45, (lo.z + hi.z) * 0.5);
    let eye = target + Vec3::new(round.sin() * up.cos(), up.sin(), -round.cos() * up.cos()) * away;
    let environment = Environment::clear_sky(Vec3::new(0.55, 0.62, -0.5).normalize());
    let mut app = App::new();
    app.insert_resource(WindowSettings { title: "models".into(), width: 1280, height: 720, ..Default::default() })
        .insert_resource(RayTracingSettings { enabled: false, ..Default::default() })
        .insert_resource(Multisampling(false))
        .insert_resource(environment)
        .add_plugins(DefaultPlugins)
        .insert_resource(Picture { path, frame: 0 })
        .add_systems(Stage::Update, take);
    let mut set = Some(set);
    app.add_systems(Stage::Startup, move |world: &mut World| {
        let sun = world.resource::<Environment>().sun_light();
        world.spawn(sun);
        world.spawn((Transform::from_translation(eye).looking_at(target, Vec3::Y), Camera { fov_y: 0.6, active: true, ..Default::default() }));
        let ground = world.resource_mut::<Assets<Mesh>>().add(Mesh::plane(400.0));
        if name == "flagged" {
            // The flag hung flat, to see it by its pole: the game's own one waves.
            let mut cloth = Mesh::default();
            let (_, foot, top) = flag_pole();
            cloth.push_quad(foot + top + Vec3::new(0.0, -1.375, 2.6), Vec3::X, Vec3::Z * -2.6, Vec3::Y * 1.375);
            let cloth = world.resource_mut::<Assets<Mesh>>().add(cloth);
            let picture = world.resource_mut::<Assets<Image>>().add(flag_picture());
            world.spawn((Transform::IDENTITY, Mesh3d(cloth), Material { base_color_texture: Some(picture), ..Default::default() }));
        }
        world.spawn((Transform::IDENTITY, Mesh3d(ground), Material { color: Color::hex(0xa39a72), roughness: 0.95, ..Default::default() }));
        let mut total = 0;
        let leaves = world.resource_mut::<Assets<Image>>().add(leaf_picture());
        for (pieces, at) in set.take().into_iter().flatten() {
            // Only a tree's second piece lets light through.
            let tree = pieces.get(1).is_some_and(|(_, look)| look.translucency > 0.0);
            let pieces = if tree { leafed(pieces, leaves) } else { pieces };
            for (mesh, material) in pieces {
                total += mesh.indices.len() / 3;
                let mesh = world.resource_mut::<Assets<Mesh>>().add(mesh);
                world.spawn((at, Mesh3d(mesh), material));
            }
        }
        println!("{total} triangles");
    });
    if let Err(err) = app.run() {
        eprintln!("{err:#}");
    }
}

fn take(mut picture: ResMut<Picture>, mut screenshot: ResMut<Screenshot>, mut exit: EventWriter<AppExit>) {
    picture.frame += 1;
    match picture.frame {
        24 => screenshot.request(picture.path.clone()),
        26.. if screenshot.path.is_none() => exit.send(AppExit),
        _ => {}
    }
}
