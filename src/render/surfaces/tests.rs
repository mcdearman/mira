use glam::Vec3;

use super::{maps::rgb, *};
use crate::{
    reflect::{Scene, TypeRegistry},
    transform::{Name, TransformPlugin},
};

/// Numbers of a picture, to tell whether it is still the same one.
fn sum(maps: &Maps) -> u64 {
    maps.texels.iter().fold(0u64, |sum, t| {
        let parts = [t.color.x, t.color.y, t.color.z, t.height, t.rough, t.metal];
        parts.iter().fold(sum, |sum, n| sum.rotate_left(5).wrapping_mul(0x100_0000_01b3) ^ (n * 4096.0).round() as i64 as u64)
    })
}

#[test]
fn every_surface_goes_on_from_one_edge_to_the_other_and_stays_in_range() {
    for (name, recipe) in recipes() {
        for seed in [0, 7, u32::MAX] {
            let maps = recipe.make(256, seed);
            assert!(maps.across > 0.0 && maps.relief > 0.0 && maps.texels.len() == 256 * 256);
            for t in &maps.texels {
                assert!(t.color.is_finite() && t.color.min_element() >= 0.0 && t.color.max_element() <= 1.3, "{name}: {}", t.color);
                assert!((0.0..=1.0).contains(&t.height) && (0.0..=1.0).contains(&t.rough) && (0.0..=1.0).contains(&t.metal), "{name}");
            }
            let n = maps.size as usize;
            let high = |x: usize, y: usize| maps.texels[(y % n) * n + x % n].height;
            let step = |x: usize, across: bool| (0..n).map(|k| if across { (high(x + 1, k) - high(x, k)).abs() } else { (high(k, x + 1) - high(k, x)).abs() }).sum::<f32>() / n as f32;
            for across in [true, false] {
                let within = (0..n - 1).map(|x| step(x, across)).fold(0.0, f32::max);
                let seam = step(n - 1, across);
                assert!(seam <= within * 1.5 + 0.01, "{name}, {seed}: {seam} at the edge, {within} at most within");
            }
        }
    }
}

#[test]
fn a_seed_is_another_piece_and_the_same_seed_the_same_one() {
    for (name, recipe) in recipes() {
        let [a, b, again] = [0, 1, 0].map(|seed| sum(&recipe.make(64, seed)));
        assert!(a == again && a != b, "{name}");
    }
}

/// A few texels of each as Parallax's own files gave them, where these came from, so that it may
/// move over and look as it did: how high, and how red.
const KEPT: [[(f32, f32); 3]; 8] = [
    [(0.5478, 0.3840), (0.5782, 0.3828), (0.5386, 0.3681)],
    [(0.4204, 0.1761), (0.8219, 0.3491), (1.0, 0.2190)],
    [(0.7797, 0.0694), (0.5107, 0.0417), (0.2410, 0.0637)],
    [(0.3943, 0.6129), (0.3968, 0.6233), (0.5645, 0.6017)],
    [(0.6693, 0.1266), (0.6823, 0.1277), (0.6844, 0.1462)],
    [(0.9653, 0.2797), (0.9671, 0.3034), (0.9696, 0.2524)],
    [(0.4366, 0.7134), (0.5132, 0.7469), (0.5181, 0.7371)],
    [(0.2090, 0.4626), (0.5302, 0.7276), (0.4465, 0.5725)],
];

#[test]
fn the_time_ships_surfaces_are_as_they_were_there() {
    let made = [stone::limestone(64, 0), stone::gneiss(64, rgb(0.3, 0.29, 0.28), rgb(0.1, 0.1, 0.1), 205), stone::basalt(64, 0), stone::travertine(64, 0), stuff::walnut(64, 0), stuff::canvas(64, 0), stuff::ice(64, 0.72, 0), stuff::salt(64, 0)];
    for (maps, kept) in made.iter().zip(KEPT) {
        let found = [77, 1931, 4000].map(|n| (maps.texels[n].height, maps.texels[n].color.x));
        for (a, b) in found.iter().zip(kept) {
            assert!((a.0 - b.0).abs() < 1e-3 && (a.1 - b.1).abs() < 1e-3, "{found:?}");
        }
    }
}

fn app() -> App {
    let mut app = App::new();
    app.add_plugins(crate::time::TimePlugin).add_plugins(TransformPlugin).add_plugins(crate::physics::PhysicsPlugin);
    app.init_resource::<Assets<Mesh>>().init_resource::<Assets<Image>>().init_resource::<AssetServer>().add_plugins(SurfacesPlugin);
    app.register_type::<Mesh3d>().register_type::<Material>().register_type::<Surface>();
    app.world.resource_mut::<AssetServer>().cache = false;
    app
}

fn plain(detail: u32) -> MadeOf {
    MadeOf { detail, ..Default::default() }
}

/// Goes on until everything asked for is made and worn.
fn settle(app: &mut App) {
    app.update();
    app.world.resource_scope(|world, server: &mut AssetServer| server.wait(world.resource_mut::<Assets<Image>>()));
    app.update();
}

#[test]
fn one_component_is_enough() {
    let mut app = app();
    let thing = app.world.spawn(plain(64));
    app.update();
    // Before its pictures are there it is a block of about the right colour, and not metal.
    assert!(app.world.has::<Mesh3d>(thing) && app.world.has::<Transform>(thing));
    let early = *app.world.get::<Material>(thing).unwrap();
    assert!(early.metallic == 0.0 && early.base_color_texture.is_none() && early.color.r > 0.1 && early.color.r < 0.6, "{early:?}");
    settle(&mut app);
    let material = *app.world.get::<Material>(thing).unwrap();
    let images = app.world.resource::<Assets<Image>>();
    for picture in [material.base_color_texture, material.normal_texture, material.metallic_roughness_texture] {
        assert_eq!(images.get(picture.unwrap()).unwrap().width, 64);
    }
    assert!((material.flow.x - 1.0 / 2.4).abs() < 1e-4, "limestone is 2.4 m across");
    assert_eq!(app.world.get::<Surface>(thing).unwrap().shader, SHADER);
    // And two of the same share their pictures.
    let other = app.world.spawn(plain(64));
    settle(&mut app);
    assert_eq!(app.world.get::<Material>(other).unwrap().base_color_texture, material.base_color_texture);
}

#[test]
fn it_follows_its_settings_and_goes_when_they_go() {
    let mut app = app();
    let thing = app.world.spawn((plain(64), Material { weathering: 0.4, ..Default::default() }));
    settle(&mut app);
    let first = *app.world.get::<Material>(thing).unwrap();
    assert_eq!(first.weathering, 0.4, "what it doesn't deal with is left");
    let made = app.world.get_mut::<MadeOf>(thing).unwrap();
    (made.what, made.across, made.tint) = ("bronze".into(), 3.0, Color::rgb(0.5, 0.6, 0.7));
    app.update();
    // The old look stays until the new one is there.
    assert_eq!(app.world.get::<Material>(thing).unwrap().base_color_texture, first.base_color_texture);
    settle(&mut app);
    let now = *app.world.get::<Material>(thing).unwrap();
    assert!(now.base_color_texture != first.base_color_texture && (now.flow.x - 1.0 / 3.0).abs() < 1e-5 && now.color.g == 0.6);
    // Changed by the game afterwards, it is not changed back.
    app.world.get_mut::<Material>(thing).unwrap().emissive = Color::rgb(1.0, 0.0, 0.0);
    app.update();
    assert_eq!(app.world.get::<Material>(thing).unwrap().emissive.r, 1.0);
    app.world.remove::<MadeOf>(thing);
    app.update();
    let after = *app.world.get::<Material>(thing).unwrap();
    assert!(after.base_color_texture.is_none() && after.metallic == 0.0 && after.weathering == 0.4 && !app.world.has::<Surface>(thing));
}

#[test]
fn what_makes_no_sense_is_said_or_put_right() {
    let mut app = app();
    let odd = app.world.spawn(MadeOf { across: f32::NAN, relief: f32::INFINITY, roughness: -3.0, detail: 33, tint: Color::rgb(f32::NAN, 0.5, 0.5), ..Default::default() });
    let unknown = app.world.spawn((MadeOf::new("cheese"), Material { roughness: 0.123, ..Default::default() }));
    settle(&mut app);
    let material = app.world.get::<Material>(odd).unwrap();
    assert!(material.flow.is_finite() && material.normal_strength.is_finite() && material.roughness == 0.0 && material.color.r == 1.0);
    assert_eq!(app.world.get::<Material>(unknown).unwrap().roughness, 0.123, "it is left as it was");
    // Put right, it is dressed.
    *app.world.get_mut::<MadeOf>(unknown).unwrap() = plain(32);
    settle(&mut app);
    assert!(app.world.has::<Surface>(unknown));
}

#[test]
fn a_games_own_recipe_is_one_like_any_other_and_a_broken_one_stops_nothing() {
    let mut app = app();
    app.add_surface("rust", |size, _| Maps::make(size, 1.5, 0.002, |_| Texel { color: rgb(0.3, 0.1, 0.05), height: 0.5, rough: 0.9, metal: 0.0 }));
    app.add_surface("broken", |size, _| if size > 16 { panic!("on purpose") } else { Maps::make(size, 1.0, 0.1, |_| Texel { color: Vec3::ONE, height: 0.0, rough: 1.0, metal: 0.0 }) });
    let rust = app.world.spawn(MadeOf { detail: 32, ..MadeOf::new("rust") });
    let broken = app.world.spawn(MadeOf { detail: 32, ..MadeOf::new("broken") });
    settle(&mut app);
    let images = app.world.resource::<Assets<Image>>();
    let picture = images.get(app.world.get::<Material>(rust).unwrap().base_color_texture.unwrap()).unwrap();
    assert_eq!(picture.data[..3], [148, 90, 65]);
    assert!(app.world.get::<Material>(broken).unwrap().base_color_texture.is_none());
}

#[test]
fn a_scene_keeps_it_by_name() {
    let mut app = app();
    let thing = app.world.spawn((Name::new("Wall"), MadeOf { seed: 3, ..plain(64) }));
    settle(&mut app);
    let _ = thing;
    let saved = Scene::capture(&app.world, app.world.resource::<TypeRegistry>()).to_json();
    assert!(saved.contains("made:limestone:3:64:color") && saved.contains("shape:block:1"), "{saved}");
    let mut other = self::app();
    let scene = Scene::from_json(&saved).unwrap();
    other.world.resource_scope(|world, registry: &mut TypeRegistry| {
        let spawned = scene.spawn(world, registry);
        assert!(spawned.skipped.is_empty(), "{:?}", spawned.skipped);
    });
    settle(&mut other);
    let wall = other.world.storage::<MadeOf>().unwrap().entities()[0];
    assert_eq!(other.world.get::<MadeOf>(wall).unwrap().seed, 3);
    let color = other.world.get::<Material>(wall).unwrap().base_color_texture.unwrap();
    assert_eq!(other.world.resource::<Assets<Image>>().get(color).unwrap().width, 64);
}

#[test]
fn names_of_pictures_are_read_as_they_are_written() {
    let made = MadeName { what: "my:own rock".into(), seed: 12, size: 512 };
    assert_eq!(MadeName::read(&made.of("finish")), Some(made));
    for wrong in ["made:", "made:rock:0:512", "made:rock:0:500:color", "made:rock:-1:512:color", "made:rock:0:512:smell", "made:rock:0:65536:color", "rock:0:512:color"] {
        assert_eq!(MadeName::read(wrong), None, "{wrong}");
    }
}

/// How long each takes to make: `cargo test --release --lib how_long -- --ignored --nocapture`.
#[test]
#[ignore = "a measurement"]
fn how_long_each_takes() {
    for (name, recipe) in recipes() {
        let started = std::time::Instant::now();
        let made = recipe.make(1024, 0);
        let texels = started.elapsed();
        let _ = made.pictures();
        println!("{name}: {texels:.0?} and {:.0?} for its pictures", started.elapsed() - texels);
    }
}
