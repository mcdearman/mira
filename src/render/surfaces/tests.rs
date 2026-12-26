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

/// Goes on until nothing is being made and everything wears what it was last asked to.
fn settle_all(app: &mut App) {
    (0..6).for_each(|_| settle(app));
}

fn wears(app: &App, thing: Entity, name: &str) -> bool {
    let picture = app.world.get::<Material>(thing).and_then(|material| material.base_color_texture);
    let there = picture.is_some_and(|picture| app.world.resource::<Assets<Image>>().get(picture).is_some());
    there && app.world.resource::<AssetServer>().name_of(picture.unwrap()) == Some(name) && app.world.has::<Surface>(thing)
}

#[test]
fn unloading_what_is_unused_leaves_what_is_being_made() {
    let mut app = app();
    let thing = app.world.spawn(plain(64));
    app.update();
    AssetServer::unload_unused(&mut app.world);
    settle(&mut app);
    assert!(wears(&app, thing, "made:limestone:0:64:color"));
    // In use they stay, and made of something else they go.
    assert_eq!(AssetServer::unload_unused(&mut app.world), 0);
    app.world.get_mut::<MadeOf>(thing).unwrap().what = "soil".into();
    settle(&mut app);
    assert_eq!(AssetServer::unload_unused(&mut app.world), 3);
    app.world.get_mut::<MadeOf>(thing).unwrap().what = "limestone".into();
    settle(&mut app);
    assert!(wears(&app, thing, "made:limestone:0:64:color"), "and they are made again");
}

#[test]
fn stepping_back_to_before_its_pictures_were_there_does_not_undress_it() {
    use crate::live::History;
    let mut app = app();
    app.world.init_resource::<History>();
    let thing = app.world.spawn(plain(64));
    app.update();
    History::snapshot(&mut app.world);
    assert!(!app.world.has::<Surface>(thing));
    settle(&mut app);
    History::rewind_to(&mut app.world, u64::MAX).unwrap();
    assert!(!app.world.has::<Surface>(thing));
    settle(&mut app);
    assert!(wears(&app, thing, "made:limestone:0:64:color"));
}

#[test]
fn stepping_back_to_the_moment_a_setting_was_changed_shows_the_change() {
    use crate::live::History;
    let mut app = app();
    app.world.init_resource::<History>();
    let thing = app.world.spawn(plain(64));
    settle(&mut app);
    app.world.get_mut::<MadeOf>(thing).unwrap().tint = Color::rgb(0.2, 0.3, 0.4);
    History::snapshot(&mut app.world);
    settle(&mut app);
    History::rewind_to(&mut app.world, u64::MAX).unwrap();
    settle(&mut app);
    assert_eq!(app.world.get::<Material>(thing).unwrap().color.g, 0.3);
}

/// What Undo does with a component that was added: it is taken off again.
#[test]
fn taken_off_it_gives_back_what_was_there() {
    let mut app = app();
    let bricks = app.world.resource_mut::<Assets<Image>>().add(Image::from_rgba(1, 1, vec![9; 4], true));
    let before = Material { color: Color::rgb(0.9, 0.1, 0.1), base_color_texture: Some(bricks), roughness: 0.3, metallic: 0.7, normal_strength: 2.0, alpha_cutoff: Some(0.5), ..Default::default() };
    let own = app.world.resource_mut::<Assets<Mesh>>().add(Mesh::cube(1.0));
    let painted = app.world.spawn((Mesh3d(own), before));
    let empty = app.world.spawn(Transform::IDENTITY);
    for thing in [painted, empty] {
        app.world.insert(thing, plain(32));
    }
    settle(&mut app);
    // While it is dressed, how high it stands doesn't cut holes in it.
    assert!(wears(&app, painted, "made:limestone:0:32:color") && app.world.get::<Material>(painted).unwrap().alpha_cutoff.is_none());
    // One thing and then another makes no difference to what was there first.
    app.world.get_mut::<MadeOf>(painted).unwrap().what = "wood".into();
    settle(&mut app);
    for thing in [painted, empty] {
        app.world.remove::<MadeOf>(thing);
    }
    app.update();
    assert_eq!(format!("{:?}", app.world.get::<Material>(painted).unwrap()), format!("{before:?}"));
    assert!(app.world.get::<Mesh3d>(painted).is_some_and(|mesh| mesh.0 == own));
    assert!(!app.world.has::<Mesh3d>(empty), "the block it was given goes with it");
}

/// A traced reflection of it, and the light it throws on what is by it, are worked out from the
/// material's values and its colour picture alone. A thing said to be metal is dark there.
#[test]
fn only_what_is_metal_says_it_is() {
    let mut app = app();
    let [stone, bronze] = ["limestone", "bronze"].map(|what| app.world.spawn(MadeOf { detail: 32, ..MadeOf::new(what) }));
    settle(&mut app);
    let metal = |thing| app.world.get::<Material>(thing).unwrap().metallic;
    assert!(metal(stone) == 0.0 && metal(bronze) > 0.6, "{} {}", metal(stone), metal(bronze));
}

/// Dragging a number about in the editor asks for a new one each frame.
#[test]
fn asked_for_many_one_after_another_it_makes_few_and_ends_with_the_last() {
    let mut app = app();
    let thing = app.world.spawn(plain(64));
    for seed in 0..40 {
        app.world.get_mut::<MadeOf>(thing).unwrap().seed = seed;
        // As a frame does, but for pictures arriving.
        app.update();
        assert!(app.world.resource::<AssetServer>().loading() <= 3, "{}", app.world.resource::<AssetServer>().loading());
    }
    settle_all(&mut app);
    assert!(wears(&app, thing, "made:limestone:39:64:color"));
    // Taken off while another is made, nothing comes back.
    app.world.get_mut::<MadeOf>(thing).unwrap().what = "sand".into();
    app.update();
    app.world.remove::<MadeOf>(thing);
    settle_all(&mut app);
    assert!(!app.world.has::<Surface>(thing) && app.world.get::<Material>(thing).unwrap().base_color_texture.is_none());
}

#[test]
fn a_recipe_put_in_place_of_another_is_seen_on_what_is_made_of_it() {
    let mut app = app();
    let flat = |red: f32, across: f32| move |size, _| Maps::make(size, across, 0.002, move |_| Texel { color: rgb(red, 0.1, 0.05), height: 0.5, rough: 0.9, metal: 0.0 });
    let thing = app.world.spawn(MadeOf { detail: 32, ..MadeOf::new("rust") });
    let other = app.world.spawn(plain(32));
    settle(&mut app);
    // It was not there when it was first asked for.
    app.add_surface("rust", flat(1.0, 1.0));
    settle_all(&mut app);
    let seen = |app: &App| {
        let material = app.world.get::<Material>(thing).unwrap();
        (app.world.resource::<Assets<Image>>().get(material.base_color_texture.unwrap()).unwrap().data[0], material.flow.x)
    };
    assert_eq!(seen(&app), (255, 1.0));
    app.world.get_mut::<Material>(other).unwrap().color = Color::BLACK;
    app.add_surface("rust", flat(0.0, 2.0));
    settle_all(&mut app);
    assert_eq!(seen(&app), (0, 0.5));
    assert_eq!(app.world.get::<Material>(other).unwrap().color, Color::BLACK, "what is made of something else is left be");
}

/// Two are made at once, and the first asked for may be the last to come.
#[test]
fn an_older_recipes_pictures_do_not_come_after_a_newer_ones() {
    let mut app = app();
    let flat = |red: f32, wait: u64| {
        move |size, _| {
            if size > 16 {
                std::thread::sleep(std::time::Duration::from_millis(wait));
            }
            Maps::make(size, 1.0, 0.002, move |_| Texel { color: rgb(red, 0.1, 0.05), height: 0.5, rough: 0.9, metal: 0.0 })
        }
    };
    app.add_surface("rust", flat(0.0, 600));
    let thing = app.world.spawn(MadeOf { detail: 32, ..MadeOf::new("rust") });
    app.update();
    app.add_surface("rust", flat(1.0, 0));
    settle_all(&mut app);
    let picture = app.world.get::<Material>(thing).unwrap().base_color_texture.unwrap();
    assert_eq!(app.world.resource::<Assets<Image>>().get(picture).unwrap().data[0], 255);
    assert_eq!(app.world.resource::<AssetServer>().loading(), 0);
}

#[test]
fn a_recipe_that_always_fails_stops_nothing() {
    let mut app = app();
    app.add_surface("broken", |_, _| panic!("on purpose"));
    let broken = app.world.spawn(MadeOf { detail: 32, ..MadeOf::new("broken") });
    settle_all(&mut app);
    assert!(app.world.get::<Material>(broken).unwrap().base_color_texture.is_none());
    // Something that is not broken, it is made of.
    app.world.get_mut::<MadeOf>(broken).unwrap().what = "salt".into();
    settle_all(&mut app);
    assert!(wears(&app, broken, "made:salt:0:32:color"));
}

#[test]
fn a_picture_is_the_same_one_however_it_is_asked_for() {
    let mut app = app();
    app.add_surface(" c# ", |size, _| Maps::make(size, 1.0, 0.002, |_| Texel { color: Vec3::ONE, height: 0.5, rough: 0.9, metal: 0.0 }));
    app.world.resource_scope(|world, server: &mut AssetServer| {
        let images = world.resource_mut::<Assets<Image>>();
        let known = server.made_image(images, "made:wood:7:32:color").unwrap();
        // Numbers may be written in more ways than one.
        assert_eq!(server.made_image(images, "made:wood:007:0032:color").unwrap(), known);
        // What a script asks for its pictures by.
        assert_eq!(server.load_image(images, "made:wood:7:32:color"), known);
        let normal = server.load_image(images, "made:slate:7:32:normal");
        server.wait(images);
        assert!(images.get(normal).is_some_and(|image| image.width == 32));
        assert!(server.made_image(images, "made:cheese:7:32:color").is_err());
    });
    let odd = AssetServer::resolve(&mut app.world, "image", "made:c#:0:32:color").unwrap();
    app.world.resource_scope(|world, server: &mut AssetServer| server.wait(world.resource_mut::<Assets<Image>>()));
    assert!(app.world.resource::<Assets<Image>>().get(Handle::from_id(odd)).is_some());
}

/// Pictures that scripts make are named `made:` too, and a scene may be loaded before the
/// script has made one: what else the material says is not lost for it. Nor for a recipe that
/// is added later.
#[test]
fn a_picture_not_made_yet_does_not_lose_a_scenes_material() {
    let mut app = app();
    for name in ["made:bricks", "made:rust:0:32:color"] {
        let scene = Scene::from_json(&format!(r#"{{"version": 1, "entities": [{{"id": 1, "components": {{"mira.Material": {{"roughness": 0.25, "base_color_texture": {{"$asset": "image", "name": "{name}"}}}}}}}}]}}"#)).unwrap();
        let spawned = app.world.resource_scope(|world, registry: &mut TypeRegistry| scene.spawn(world, registry));
        assert!(spawned.skipped.is_empty(), "{:?}", spawned.skipped);
        assert_eq!(app.world.get::<Material>(spawned.entities[0]).unwrap().roughness, 0.25);
    }
    app.add_surface("rust", |size, _| Maps::make(size, 1.0, 0.002, |_| Texel { color: Vec3::ONE, height: 0.5, rough: 0.9, metal: 0.0 }));
    settle(&mut app);
    let server = app.world.resource::<AssetServer>();
    let rust = server.find::<Image>("made:rust:0:32:color").unwrap();
    assert!(app.world.resource::<Assets<Image>>().get(rust).is_some());
}

/// No one machine builds them all: a device traces rays or does not, and a frame has several
/// samples to a pixel or one.
#[test]
fn its_shader_is_sound_in_every_variant() {
    use wgpu::naga::valid::{Capabilities, ValidationFlags, Validator};
    let mut library = crate::render::ShaderLibrary::engine();
    library.add(SHADER, crate::shader!("made.wgsl"));
    let source = format!("{}\n#import {SHADER}\n", crate::shader!("../mesh.wgsl").embedded);
    for defines in [&["SURFACE"][..], &["SURFACE", "MSAA"], &["SURFACE", "RAY_TRACING"], &["SURFACE", "MSAA", "RAY_TRACING"]] {
        let whole = library.compose(&source, defines).unwrap_or_else(|mistake| panic!("{defines:?}: {mistake}"));
        let module = wgpu::naga::front::wgsl::parse_str(&whole).unwrap_or_else(|wrong| panic!("{defines:?}:\n{}", wrong.emit_to_string(&whole)));
        if let Err(wrong) = Validator::new(ValidationFlags::all(), Capabilities::all()).validate(&module) {
            panic!("{defines:?}:\n{}", wrong.emit_to_string(&whole));
        }
    }
}

/// A frame of what the app shows. Needs a graphics card, if only one of software.
fn picture(app: &mut App, called: &str) -> image::RgbaImage {
    let path = std::env::temp_dir().join(format!("mira-surfaces-{}-{called}.png", std::process::id()));
    let _ = std::fs::remove_file(&path);
    (0..3).for_each(|_| app.update());
    app.world.resource_mut::<crate::render::Screenshot>().request(&path);
    for _ in 0..500 {
        app.update();
        if let Ok(picture) = image::open(&path) {
            let _ = std::fs::remove_file(&path);
            return picture.to_rgba8();
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("no picture was saved");
}

/// How far apart two pictures are, on the average, of 255.
fn apart(a: &image::RgbaImage, b: &image::RgbaImage) -> f64 {
    a.iter().zip(b.iter()).map(|(a, b)| a.abs_diff(*b) as f64).sum::<f64>() / a.len() as f64
}

/// It has no use for a mesh's texture coordinates, so however they lie it looks the same.
#[test]
fn how_a_meshs_own_pictures_would_lie_makes_no_difference() {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let Ok(adapter) = pollster::block_on(instance.request_adapter(&Default::default())) else { return };
    let Ok((device, queue)) = pollster::block_on(adapter.request_device(&Default::default())) else { return };
    let mut app = App::new();
    app.add_plugins(crate::prelude::DefaultPlugins);
    app.world.resource_mut::<AssetServer>().cache = false;
    // Deep pits, a quarter of it, so that the shade in them is most of what is seen.
    app.add_surface("pitted", |size, _| {
        Maps::make(size, 0.5, 0.001, |p| {
            let pit = (p * 8.0).fract().max_element() < 0.5;
            Texel { color: Vec3::splat(0.6), height: if pit { 0.0 } else { 1.0 }, rough: 0.9, metal: 0.0 }
        })
    });
    app.host(device, queue, wgpu::TextureFormat::Rgba8UnormSrgb, 320, 240);
    let from = Transform::from_xyz(1.0, 0.9, 1.4).looking_at(Vec3::ZERO, Vec3::Y);
    app.world.spawn((from, crate::render::Camera::default()));
    let laid = Mesh::cube(1.0);
    let mut other = laid.clone();
    for vertex in &mut other.vertices {
        vertex.uv = [0.03, 0.03];
    }
    let [laid, other] = [laid, other].map(|mesh| app.world.resource_mut::<Assets<Mesh>>().add(mesh));
    let thing = app.world.spawn((Mesh3d(laid), MadeOf { detail: 256, ..MadeOf::new("pitted") }));
    (0..3).for_each(|_| settle(&mut app));
    assert!(wears(&app, thing, "made:pitted:0:256:color"));
    let one = picture(&mut app, "one");
    app.world.insert(thing, Mesh3d(other));
    let two = picture(&mut app, "two");
    app.world.remove::<Mesh3d>(thing);
    let none = picture(&mut app, "none");
    assert!(apart(&one, &none) > 5.0, "it is seen: {}", apart(&one, &none));
    assert!(apart(&one, &two) < 0.5, "{}", apart(&one, &two));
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
