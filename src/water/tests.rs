use std::{sync::Arc, time::Duration};

use super::*;
use crate::{
    grass::{Grass, GrassState},
    ground::{self, Ground, GroundKind},
    land::Land,
    physics::{
        vehicle::{Vehicle, VehicleControls, VehicleState},
        walker::{Walker, WalkerControls, WalkerState},
        CharacterController, PhysicsPlugin, PhysicsWorld,
    },
    reflect::{json, Scene, TypeRegistry},
    render::{Ripples, Vertex},
    time::{Time, TimePlugin},
    transform::TransformPlugin,
};

/// The physics, and what is drawn with nothing to draw it.
fn app() -> App {
    let mut app = App::new();
    app.add_plugins(TimePlugin).add_plugins(TransformPlugin).add_plugins(PhysicsPlugin).init_resource::<Assets<Mesh>>();
    app.world.resource_mut::<Time>().set_fixed_step(Some(Duration::from_secs_f64(1.0 / 60.0)));
    app
}

fn level(app: &mut App) -> Entity {
    app.world.spawn((Transform::IDENTITY, Collider::ground()))
}

fn state(app: &App, lake: Entity) -> LakeState {
    app.world.get::<LakeState>(lake).expect("its state").clone()
}

/// Until what is wanted is so, for no longer than a minute.
fn until(app: &mut App, what: &str, mut so: impl FnMut(&App) -> bool) {
    let since = Instant::now();
    loop {
        app.update();
        if so(app) {
            return;
        }
        assert!(since.elapsed().as_secs() < 300, "never {what}");
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn put(app: &mut App, at: Vec3, set: Lake) -> Entity {
    let lake = app.world.spawn((Transform::from_translation(at), set));
    until(app, "ready", |app| state(app, lake).ready);
    lake
}

fn run(app: &mut App, seconds: f32) {
    (0..(seconds * 60.0) as u32).for_each(|_| app.update());
}

fn place(app: &App, entity: Entity) -> Vec3 {
    app.world.get::<Transform>(entity).unwrap().translation
}

/// How high the water stands at a place, seen from the height of the ground.
fn water(app: &App, x: f32, z: f32) -> Option<f32> {
    at(&app.world, Vec3::new(x, ground::at(&app.world, Vec2::new(x, z)).map_or(0.0, |here| here.height), z))
}

fn sheets(app: &mut App) -> Vec<(Vec3, Mesh)> {
    let all: Vec<(Vec3, Water)> = app.world.query::<(&Transform, &Water)>().iter().map(|(at, water)| (at.translation, *water)).collect();
    all.into_iter().map(|(at, water)| (at, app.world.resource::<Assets<Mesh>>().get(water.mesh).expect("its mesh").clone())).collect()
}

/// Whether any of a sheet is over a place.
fn over(sheet: &(Vec3, Mesh), x: f32, z: f32) -> bool {
    let at = |n: &u32| Vec3::from(sheet.1.vertices[*n as usize].position) + sheet.0;
    sheet.1.indices.chunks(3).any(|t| crate::physics::ray_triangle(Vec3::new(x, 900.0, z), Vec3::NEG_Y, at(&t[0]), at(&t[1]), at(&t[2])).is_some())
}

fn solid(app: &App, x: f32, z: f32) -> f32 {
    app.world.resource::<PhysicsWorld>().raycast(Vec3::new(x, 50.0, z), Vec3::NEG_Y, 100.0, None).expect("ground").point.y
}

/// A dish of ground sixty metres across, with nothing beyond it.
struct Dish;

impl Ground for Dish {
    fn height(&self, place: Vec2) -> Option<f32> {
        (place.length() < 30.0).then(|| place.length_squared() * 0.02)
    }

    fn kind(&self, _: Vec2) -> (GroundKind, f32) {
        (GroundKind::Grass, 1.0)
    }
}

// ---- One component is enough.

#[test]
fn one_empty_component_set_by_name_is_a_pond_with_a_bank_on_a_plain_level() {
    let mut app = app();
    level(&mut app);
    let lake = app.world.spawn(Transform::from_xyz(3.0, 0.0, -2.0));
    let value = json::parse("{}").unwrap();
    app.world.resource_scope(|world, registry: &mut TypeRegistry| (registry.get("mira.Lake").unwrap().insert)(world, lake, &value).unwrap());
    assert_eq!(*app.world.get::<Lake>(lake).unwrap(), Lake::default());
    until(&mut app, "ready", |app| state(app, lake).ready);
    app.update();
    let own = state(&app, lake);
    assert!(own.banked && (own.level - 0.6).abs() < 1e-4 && (own.deepest - 0.6).abs() < 1e-3, "{own:?}");
    assert_eq!(water(&app, 3.0, -2.0), Some(own.level));
    assert_eq!(water(&app, 11.0, -2.0), Some(own.level));
    assert_eq!(water(&app, 17.0, -2.0), None);
    // Whichever way one goes there is a crest to go over, and level ground beyond it.
    for turn in 0..16 {
        let way = Vec2::from_angle(turn as f32 * 0.4);
        let high = |far: f32| solid(&app, 3.0 + way.x * far, -2.0 + way.y * far);
        let highest = (0..80).map(|n| high(8.0 + n as f32 * 0.1)).fold(0.0, f32::max);
        assert!((0.7..0.8).contains(&highest), "{highest}");
        assert!(high(0.5) < 0.05 && high(20.0).abs() < 1e-3);
    }
    let sheets = sheets(&mut app);
    assert!(sheets.len() == 1 && over(&sheets[0], 3.0, -2.0) && over(&sheets[0], 12.0, -2.0) && !over(&sheets[0], 17.0, -2.0));
}

#[test]
fn it_is_among_what_can_be_put_down_and_costs_a_game_without_nothing() {
    let mut app = app();
    level(&mut app);
    app.init_resource::<Ripples>();
    let ball = app.world.spawn((Transform::from_xyz(0.0, 3.0, 0.0), RigidBody::dynamic(), Collider::sphere(0.4)));
    run(&mut app, 0.5);
    assert!(!app.world.contains_resource::<Waters>() && !app.world.contains_resource::<Looked>() && !app.world.has::<InWater>(ball));
    assert!(app.world.resource::<Ripples>().told().0.is_empty() && app.world.resource::<Ripples>().about.is_none());
    let lake = crate::feature::place(&mut app.world, "water", Vec3::new(1.0, 0.0, 2.0)).unwrap();
    assert!(app.world.has::<Lake>(lake) && place(&app, lake) == Vec3::new(1.0, 0.0, 2.0));
}

#[test]
fn put_down_under_a_hill_it_is_on_the_hill() {
    let mut app = app();
    app.add_land("slope", |place: Vec2, _: u32| place.x * 0.12);
    app.world.spawn((Transform::IDENTITY, Land { clearing: 0.0, far: 200.0, ..Land::new("slope") }));
    app.update();
    let lake = crate::feature::place(&mut app.world, "Water", Vec3::new(40.0, 0.0, 0.0)).unwrap();
    assert!((place(&app, lake).y - 4.8).abs() < 1e-3, "{}", place(&app, lake));
}

#[test]
fn a_scene_keeps_its_settings_and_nothing_it_has_worked_out() {
    let mut app = app();
    level(&mut app);
    let set = Lake { across: 14.0, deep: 0.7, kind: "clear".into(), ..Lake::default() };
    put(&mut app, Vec3::ZERO, set.clone());
    let save = |world: &World| Scene::capture(world, world.resource::<TypeRegistry>()).to_json();
    let saved = save(&app.world);
    assert!(saved.contains("mira.Lake\"") && !saved.contains("LakeState") && !saved.contains("sheet") && !saved.contains("bank\"}") && saved.matches("mira.Transform").count() == 2, "{saved}");
    let mut other = self::app();
    let scene = Scene::from_json(&saved).unwrap();
    other.world.resource_scope(|world, registry: &mut TypeRegistry| scene.spawn(world, registry));
    let lake = other.world.query::<(Entity, &Lake)>().iter().map(|(entity, set)| (entity, set.clone())).next().unwrap();
    assert_eq!(lake.1, set);
    until(&mut other, "ready", |app| state(app, lake.0).ready);
    assert_eq!(water(&other, 0.0, 0.0), water(&app, 0.0, 0.0));
    assert_eq!(save(&other.world), saved);
}

#[test]
fn taken_away_it_leaves_nothing() {
    for whole in [false, true] {
        let mut app = app();
        level(&mut app);
        app.init_resource::<Ripples>();
        let crate_ = app.world.spawn((Transform::from_xyz(0.0, 0.8, 0.0), RigidBody::dynamic().with_density(400.0), Collider::cuboid(Vec3::splat(0.3))));
        let there = app.world.entity_count();
        let lake = put(&mut app, Vec3::ZERO, Lake::default());
        run(&mut app, 1.0);
        assert!(app.world.entity_count() == there + 4 && app.world.has::<InWater>(crate_));
        // It may have come to rest already.
        app.world.get_mut::<RigidBody>(crate_).unwrap().apply_impulse(Vec3::X * 60.0);
        until(&mut app, "stirred", |app| app.world.resource::<Ripples>().about.is_some());
        // In the middle of being made over, too.
        app.world.get_mut::<Lake>(lake).unwrap().across = 12.0;
        app.update();
        if whole {
            app.world.despawn(lake);
        } else {
            app.world.remove::<Lake>(lake);
        }
        app.update();
        assert_eq!(app.world.entity_count(), there + usize::from(!whole));
        assert!(app.world.resource::<Assets<Mesh>>().is_empty() && !app.world.has::<InWater>(crate_));
        assert!(!app.world.contains_resource::<Waters>() && app.world.resource::<Ripples>().about.is_none());
        assert_eq!((water(&app, 0.0, 0.0), ground::at(&app.world, Vec2::ZERO).unwrap().water), (None, None));
        run(&mut app, 2.0);
        assert!((place(&app, crate_).y - 0.3).abs() < 0.03 && solid(&app, 12.4, 0.0).abs() < 1e-3, "what floated lies on the ground");
    }
}

// ---- Where it goes.

#[test]
fn in_a_hollow_it_fills_what_is_lower_and_needs_no_bank() {
    let mut app = app();
    app.world.resource_mut::<Grounds>().put("dish", Arc::new(Dish));
    let lake = put(&mut app, Vec3::ZERO, Lake { across: 50.0, deep: 2.0, ..Lake::default() });
    assert!(!state(&app, lake).banked);
    // The shore is ten metres off.
    for turn in 0..12 {
        let way = Vec2::from_angle(turn as f32 * 0.53);
        assert_eq!(water(&app, way.x * 9.7, way.y * 9.7), Some(2.0));
        assert_eq!(water(&app, way.x * 11.2, way.y * 11.2), None);
    }
    let here = |x: f32| ground::at(&app.world, Vec2::new(x, 0.0)).unwrap();
    assert!(here(5.0).water == Some(2.0) && here(5.0).height == 0.5 && here(5.0).grass == 0.0, "{:?}", here(5.0));
    assert!(here(12.0).water.is_none() && here(12.0).grass == 1.0, "{:?}", here(12.0));
    let sheets = sheets(&mut app);
    assert!(over(&sheets[0], 9.9, 0.0), "to the very shore");
    // As red as it is deep.
    let deepest = sheets[0].1.vertices.iter().map(|corner| corner.color[0]).fold(0.0, f32::max);
    assert!((deepest - 2.0).abs() < 0.02 && sheets[0].1.vertices.iter().any(|corner| corner.color[0] < 0.0));
}

#[test]
fn walls_hold_it_however_thin_and_it_does_not_come_out_beyond_them() {
    let mut app = app();
    level(&mut app);
    // Eight metres by five, of boards as thin as a hand is broad, on a floor a metre up; and a block that
    // stands in it.
    app.world.spawn((Transform::from_xyz(0.0, 0.5, 0.0), Collider::cuboid(Vec3::new(4.0, 0.5, 2.5))));
    for (at, half) in [((4.05, 0.0), (0.05, 2.6)), ((-4.05, 0.0), (0.05, 2.6)), ((0.0, 2.55), (4.1, 0.05)), ((0.0, -2.55), (4.1, 0.05))] {
        app.world.spawn((Transform::from_xyz(at.0, 1.0, at.1), Collider::cuboid(Vec3::new(half.0, 1.0, half.1))));
    }
    app.world.spawn((Transform::from_xyz(0.0, 2.0, 0.0), Collider::cuboid(Vec3::new(0.5, 1.0, 0.5))));
    let lake = put(&mut app, Vec3::new(0.0, 1.0, 0.0), Lake { deep: 0.7, ..Lake::default() });
    let own = state(&app, lake);
    assert!(!own.banked && (own.deepest - 0.7).abs() < 1e-3, "{own:?}");
    let sheet = sheets(&mut app).remove(0);
    for (x, z) in [(3.5, 2.1), (-3.8, -2.3), (1.0, 0.0), (0.0, 1.5)] {
        assert!(water(&app, x, z) == Some(1.7) && over(&sheet, x, z), "{x} {z}");
    }
    for (x, z) in [(4.4, 0.0), (0.0, 3.0), (-4.3, 0.0), (0.0, -2.9), (6.0, 6.0)] {
        assert!(water(&app, x, z).is_none(), "{x} {z}");
        assert!(!over(&sheet, x, z), "{x} {z}");
    }
}

#[test]
fn on_a_hillside_it_has_a_dam_below_and_a_shore_above() {
    let mut app = app();
    app.add_land("slope", |place: Vec2, _: u32| place.x * 0.12);
    app.world.spawn((Transform::IDENTITY, Land { clearing: 0.0, far: 200.0, ..Land::new("slope") }));
    app.update();
    let lake = put(&mut app, Vec3::new(40.0, 4.8, 0.0), Lake { deep: 0.9, ..Lake::default() });
    app.update();
    assert!(state(&app, lake).banked);
    let level = state(&app, lake).level;
    let along = |from: f32, to: f32| (0..60).map(|n| solid(&app, 40.0 + from + (to - from) * n as f32 / 60.0, 0.0)).fold(0.0, f32::max);
    assert!(along(-15.0, -8.0) > level + 0.1, "a dam where the hill goes down");
    assert!((solid(&app, 52.0, 0.0) - 52.0 * 0.12).abs() < 0.05, "and the hill as it was where it goes up");
    assert_eq!((water(&app, 48.0, 0.0), water(&app, 25.0, 0.0)), (None, None));
}

#[test]
fn what_is_built_in_it_or_taken_away_is_heeded() {
    let mut app = app();
    level(&mut app);
    let lake = put(&mut app, Vec3::ZERO, Lake { across: 16.0, ..Lake::default() });
    let sheet = |app: &mut App| sheets(app).remove(0);
    let whole = sheet(&mut app).1.indices.len();
    // An island.
    let block = app.world.spawn((Transform::from_xyz(3.0, 0.5, 0.0), Collider::cuboid(Vec3::new(1.5, 1.0, 1.5))));
    until(&mut app, "built round", |app| water(app, 3.0, 0.0).is_none());
    assert!(sheet(&mut app).1.indices.len() < whole && water(&app, 0.0, 0.0).is_some());
    app.world.despawn(block);
    until(&mut app, "filled again", |app| water(app, 3.0, 0.0).is_some());
    assert!(state(&app, lake).ready);
}

#[test]
fn two_of_them_have_each_their_own_level_and_one_may_go() {
    let mut app = app();
    level(&mut app);
    let low = put(&mut app, Vec3::ZERO, Lake { across: 12.0, ..Lake::default() });
    let high = put(&mut app, Vec3::new(40.0, 0.0, 0.0), Lake { across: 12.0, deep: 1.6, ..Lake::default() });
    assert_eq!((water(&app, 0.0, 0.0), water(&app, 40.0, 0.0), water(&app, 20.0, 0.0)), (Some(0.6), Some(1.6), None));
    assert_eq!(sheets(&mut app).len(), 2);
    app.world.despawn(low);
    app.update();
    assert_eq!((water(&app, 0.0, 0.0), water(&app, 40.0, 0.0)), (None, Some(1.6)));
    assert!(sheets(&mut app).len() == 1 && state(&app, high).ready);
}

#[test]
fn settings_past_reason_are_brought_within_it() {
    let mut app = app();
    level(&mut app);
    let odd = [0.0, -3.0, f32::NAN, f32::INFINITY, f32::MIN, 1e30, 1e-30];
    for (n, a) in odd.into_iter().enumerate() {
        for b in odd {
            let color = Color { r: a, g: b, b: -1.0, a: 1.0 };
            let set = Lake { across: a, deep: b, rough: a, clear: b, shallow: color, bottomless: color, kind: if n % 2 == 0 { "Sea ".into() } else { "mud".into() }, ..Lake::default() };
            let lake = put(&mut app, Vec3::ZERO, set);
            for (at, mesh) in sheets(&mut app) {
                assert!(at.is_finite() && mesh.vertices.iter().all(|corner: &Vertex| Vec3::from(corner.position).is_finite() && corner.color[0].is_finite()), "{a} {b}");
            }
            let drawn = app.world.query::<&Water>().iter().next().copied();
            assert!(drawn.is_none_or(|water| [water.absorbs, water.scatters].iter().all(|c| c.to_vec3().is_finite() && c.to_vec3().min_element() >= 0.0) && water.waves.is_finite()), "{drawn:?}");
            app.world.despawn(lake);
            app.update();
        }
    }
    // The least there is, and the most.
    let least = put(&mut app, Vec3::ZERO, Lake { across: 0.01, ..Lake::default() });
    assert!(state(&app, least).level.is_finite());
    let most = put(&mut app, Vec3::new(500.0, 0.0, 0.0), Lake { across: 1e9, ..Lake::default() });
    assert!(state(&app, most).millis < 20_000.0 && sheets(&mut app).iter().all(|sheet| sheet.1.vertices.len() < 40_000));
    assert_eq!(water(&app, 1200.0, 0.0), Some(0.6));
}

#[test]
fn it_is_changed_as_its_settings_are_while_the_game_stands_still() {
    let mut app = app();
    level(&mut app);
    app.init_resource::<crate::live::Live>();
    app.update();
    app.world.resource_mut::<crate::live::Live>().paused = true;
    let lake = put(&mut app, Vec3::ZERO, Lake::default());
    let mesh = |app: &mut App| app.world.query::<&Water>().iter().next().copied().unwrap();
    let green = mesh(&mut app);
    app.world.get_mut::<Lake>(lake).unwrap().kind = "clear".into();
    app.update();
    let clear = mesh(&mut app);
    assert!(clear.absorbs != green.absorbs && clear.mesh == green.mesh);
    app.world.get_mut::<Lake>(lake).unwrap().deep = 0.4;
    until(&mut app, "lower", |app| water(app, 0.0, 0.0) == Some(0.4));
    app.world.get_mut::<Transform>(lake).unwrap().translation.x = 100.0;
    until(&mut app, "there", |app| water(app, 100.0, 0.0) == Some(0.4));
    assert_eq!(water(&app, 0.0, 0.0), None);
    app.world.get_mut::<Lake>(lake).unwrap().bank = String::new();
    until(&mut app, "without a bank", |app| !state(app, lake).banked);
    assert!(app.world.storage::<Grown>().is_none_or(|all| all.entities().is_empty()));
    // And a colour of the game's own, under a metre of it.
    app.world.get_mut::<Lake>(lake).unwrap().shallow = Color::rgb(0.5, 0.2, 0.1);
    app.update();
    let own = mesh(&mut app);
    let through = |a: f32, b: f32| (-2.0 * (a + b)).exp();
    assert!((through(own.absorbs.r, own.scatters.r) - 0.5).abs() < 1e-3 && (through(own.absorbs.b, own.scatters.b) - 0.1).abs() < 1e-3);
}

// ---- The sea.

#[test]
fn islands_have_a_sea_that_goes_along_with_whoever_looks() {
    let mut app = app();
    let land = app.world.spawn((Transform::from_xyz(0.0, 5.0, 0.0), Land { far: 800.0, ..Land::new("islands") }));
    let camera = app.world.spawn((Transform::from_xyz(0.0, 20.0, 0.0), Camera::default()));
    let sea = |app: &mut App| app.world.query::<(Entity, &Lake)>().iter().map(|(entity, _)| entity).collect::<Vec<_>>();
    until(&mut app, "a sea", |app| app.world.storage::<LakeState>().is_some_and(|all| all.entities().iter().any(|entity| state(app, *entity).ready)));
    assert_eq!(sea(&mut app).len(), 1);
    let sheet = sheets(&mut app).remove(0);
    let stands = 5.0 - 2.2;
    assert!((sheet.0.y - stands).abs() < 1e-3);
    // Far out, and not on the island one starts on.
    let deep = |app: &App, x: f32| at(&app.world, Vec3::new(x, stands, 0.0));
    assert_eq!(deep(&app, 0.0), None);
    let out = (0..400).map(|n| n as f32 * 25.0).find(|x| ground::at(&app.world, Vec2::new(*x, 0.0)).unwrap().height < stands - 5.0).expect("the sea is somewhere");
    assert_eq!(deep(&app, out), Some(stands));
    app.world.get_mut::<Transform>(camera).unwrap().translation.x = out;
    until(&mut app, "come along", |app| app.world.storage::<Works>().is_some_and(|all| all.entities().iter().any(|entity| (all.get(*entity).unwrap().at.x - out).abs() < 16.0)));
    app.update();
    let sheet = sheets(&mut app).remove(0);
    assert!(over(&sheet, out, 0.0) && over(&sheet, out + 700.0, 500.0));
    // As deep under whoever looks as it is.
    let under = sheet.1.vertices.iter().min_by(|a, b| Vec3::from(a.position).length().total_cmp(&Vec3::from(b.position).length())).unwrap();
    let floor = ground::at(&app.world, Vec2::new(sheet.0.x, sheet.0.z)).unwrap().height;
    assert!((under.color[0] - (stands - floor)).abs() < 0.05, "{} {}", under.color[0], stands - floor);
    // Another land has none.
    app.world.get_mut::<Land>(land).unwrap().style = "hills".into();
    until(&mut app, "dry", |app| app.world.storage::<Lake>().is_none_or(|all| all.entities().is_empty()));
    assert!(sheets(&mut app).is_empty() && deep(&app, out).is_none());
}

#[test]
fn a_sea_put_down_by_hand_is_everywhere_that_is_lower() {
    let mut app = app();
    level(&mut app);
    put(&mut app, Vec3::new(0.0, 1.5, 0.0), Lake::sea());
    assert_eq!((water(&app, 0.0, 0.0), water(&app, 5000.0, -300.0)), (Some(1.5), Some(1.5)));
    let sheet = sheets(&mut app).remove(0);
    assert!(over(&sheet, 900.0, 900.0) && sheet.1.vertices.iter().any(|corner| (corner.color[0] - 1.5).abs() < 1e-3));
}

// ---- What is in it.

fn block(app: &mut App, at: Vec3, density: f32) -> Entity {
    app.world.spawn((Transform::from_translation(at), RigidBody::dynamic().with_density(density), Collider::cuboid(Vec3::new(0.4, 0.25, 0.3))))
}

#[test]
fn what_is_light_floats_as_deep_as_it_is_heavy_and_comes_to_rest() {
    let mut app = app();
    level(&mut app);
    put(&mut app, Vec3::ZERO, Lake { deep: 2.0, ..Lake::default() });
    for (n, density) in [120.0, 500.0, 850.0].into_iter().enumerate() {
        let own = block(&mut app, Vec3::new(n as f32 * 1.6 - 1.6, 2.6, 0.0), density);
        // Not flat on it, and it rights itself.
        app.world.get_mut::<Transform>(own).unwrap().rotation = glam::Quat::from_rotation_x(0.5);
        run(&mut app, 12.0);
        let (at, up) = (place(&app, own), app.world.get::<Transform>(own).unwrap().up());
        let wanted = 2.0 + 0.25 - 0.5 * density / 1000.0;
        assert!((at.y - wanted).abs() < 0.03 && up.y.abs() > 0.99, "{density}: {} and not {wanted}, {up}", at.y);
        assert!(app.world.get::<RigidBody>(own).unwrap().is_sleeping(), "{density} at rest");
        let water = app.world.get::<InWater>(own).unwrap();
        assert!((water.deep - 0.5 * density / 1000.0).abs() < 0.04, "{water:?}");
    }
}

#[test]
fn what_is_heavy_sinks_and_slower_than_through_air() {
    let mut app = app();
    level(&mut app);
    put(&mut app, Vec3::ZERO, Lake { across: 40.0, deep: 9.0, ..Lake::default() });
    let stone = block(&mut app, Vec3::new(0.0, 8.5, 0.0), 2500.0);
    run(&mut app, 1.0);
    let fell = 8.5 - place(&app, stone).y;
    assert!((0.8..3.6).contains(&fell), "{fell} m in a second, and 4.9 through air");
    run(&mut app, 8.0);
    assert!((place(&app, stone).y - 0.27).abs() < 0.06 && app.world.get::<RigidBody>(stone).unwrap().is_sleeping(), "{}", place(&app, stone));
}

#[test]
fn whatever_falls_into_it_stays_within_reason() {
    let mut app = app();
    level(&mut app);
    put(&mut app, Vec3::ZERO, Lake { deep: 3.0, ..Lake::default() });
    for (n, density) in [0.5, 5.0, 60.0, 1000.0, 9000.0].into_iter().enumerate() {
        for size in [0.02, 0.4, 2.0] {
            let own = app.world.spawn((Transform::from_xyz(n as f32 * 1.1 - 2.0, 5.0, size), RigidBody::dynamic().with_density(density).with_velocity(Vec3::new(3.0, -40.0, 0.0)), Collider::sphere(size)));
            for _ in 0..240 {
                app.update();
                let (at, body) = (place(&app, own), app.world.get::<RigidBody>(own).unwrap());
                assert!(at.is_finite() && at.y < 12.0 && body.linear_velocity.length() < 60.0, "{density} {size}: {at} {}", body.linear_velocity);
            }
            app.world.despawn(own);
        }
    }
}

fn walker(app: &mut App, at: Vec3, along: Vec3, speed: f32) -> Entity {
    let who = app.world.spawn((Transform::from_translation(at), Walker::default()));
    app.world.insert(who, WalkerControls { direction: along, speed, ..Default::default() });
    who
}

#[test]
fn one_who_wades_goes_slower_the_deeper_it_is() {
    let mut speeds = Vec::new();
    for deep in [0.0, 0.25, 0.6, 1.1] {
        let mut app = app();
        level(&mut app);
        if deep > 0.0 {
            put(&mut app, Vec3::ZERO, Lake { across: 60.0, deep, ..Lake::default() });
        }
        let who = walker(&mut app, Vec3::new(-10.0, 0.95, 0.0), Vec3::X, 4.4);
        run(&mut app, 2.0);
        let first = place(&app, who);
        run(&mut app, 2.0);
        assert!(app.world.get::<WalkerState>(who).unwrap().afoot && (place(&app, who).y - 0.89).abs() < 0.1, "{deep}: on the bottom, {}", place(&app, who));
        speeds.push((place(&app, who).x - first.x) / 2.0);
    }
    assert!(speeds[0] > 4.2 && speeds[1] < 3.9 && speeds.windows(2).all(|two| two[1] < two[0] * 0.92) && speeds[3] > 0.6, "{speeds:?}");
}

#[test]
fn one_who_is_out_of_their_depth_is_held_up_goes_on_and_comes_out() {
    let mut app = app();
    level(&mut app);
    // A bank sloping three in ten, and three metres of water.
    put(&mut app, Vec3::ZERO, Lake { across: 40.0, deep: 3.0, ..Lake::default() });
    let who = walker(&mut app, Vec3::new(0.0, 6.0, 0.0), Vec3::X, 0.0);
    run(&mut app, 6.0);
    let head = place(&app, who).y + 0.89;
    assert!((head - 3.0 - 0.25).abs() < 0.12, "their head is out: {head}");
    assert!(!app.world.get::<WalkerState>(who).unwrap().afoot);
    app.world.get_mut::<WalkerControls>(who).unwrap().speed = 1.5;
    run(&mut app, 45.0);
    let at = place(&app, who);
    assert!(at.x > 20.0 && app.world.get::<WalkerState>(who).unwrap().afoot && !app.world.has::<InWater>(who), "out over the bank: {at}");
}

#[test]
fn one_comes_up_the_side_of_a_pool_that_is_no_step_over_it_and_not_up_a_cliff() {
    for (rim, out) in [(2.2, true), (4.5, false)] {
        let mut app = app();
        level(&mut app);
        for (at, half) in [((5.5, 0.0), (1.5, 7.0)), ((-5.5, 0.0), (1.5, 7.0)), ((0.0, 5.5), (4.0, 1.5)), ((0.0, -5.5), (4.0, 1.5))] {
            app.world.spawn((Transform::from_xyz(at.0, rim * 0.5, at.1), Collider::cuboid(Vec3::new(half.0, rim * 0.5, half.1))));
        }
        put(&mut app, Vec3::ZERO, Lake { deep: 2.0, ..Lake::pool() });
        let who = walker(&mut app, Vec3::new(0.0, 2.5, 0.0), Vec3::X, 1.5);
        let mut highest = 0.0f32;
        run(&mut app, 1.0);
        for _ in 0..60 * 9 {
            app.update();
            highest = highest.max(place(&app, who).y - 0.89);
            if place(&app, who).x > 5.5 {
                break;
            }
        }
        assert_eq!(place(&app, who).x > 5.0, out, "{rim}: {}", place(&app, who));
        assert!(highest < if out { 3.0 } else { 1.0 }, "{highest}");
    }
}

#[test]
fn a_games_own_controller_is_held_up_and_back_too() {
    let mut app = app();
    level(&mut app);
    put(&mut app, Vec3::ZERO, Lake { across: 60.0, deep: 3.0, ..Lake::default() });
    let who = app.world.spawn((Transform::from_xyz(-12.0, 3.0, 0.0), CharacterController { desired_velocity: Vec3::X * 5.0, ..CharacterController::new(1.8, 0.3) }));
    run(&mut app, 4.0);
    let at = place(&app, who);
    assert!((at.y - 0.9 - (3.0 - 1.8 * FLOATS)).abs() < 0.1 && (-12.0 + 2.0..-12.0 + 8.0).contains(&at.x), "{at}");
    assert_eq!(app.world.get::<CharacterController>(who).unwrap().desired_velocity, Vec3::X * 5.0, "what the game asks is the game's");
}

#[test]
fn a_car_drives_through_it_and_out_and_is_held_back() {
    let through = |wet: bool| {
        let mut app = app();
        level(&mut app);
        if wet {
            put(&mut app, Vec3::ZERO, Lake { across: 30.0, deep: 0.6, ..Lake::default() });
        }
        let car = app.world.spawn((Transform::from_xyz(0.0, 0.6, 24.0), Vehicle::car()));
        app.world.insert(car, VehicleControls { throttle: 0.6, ..Default::default() });
        let (mut slowest, mut lowest, mut time) = (f32::MAX, 1.0f32, 0.0);
        for n in 0..60 * 25 {
            app.update();
            let own = *app.world.get::<Transform>(car).unwrap();
            lowest = lowest.min(own.up().y);
            if own.translation.z.abs() < 8.0 {
                slowest = slowest.min(app.world.get::<VehicleState>(car).unwrap().speed);
            }
            if own.translation.z < -20.0 {
                time = n as f32 / 60.0;
                break;
            }
        }
        (slowest, lowest, time, place(&app, car))
    };
    let (dry, wet) = (through(false), through(true));
    println!("dry {dry:?}\nwet {wet:?}");
    assert!(wet.2 > 0.0 && wet.2 > dry.2 + 0.7 && wet.1 > 0.8, "{wet:?} against {dry:?}");
    assert!(wet.0 < dry.0 * 0.75 && wet.0 > 1.0, "{wet:?} against {dry:?}");
}

/// Its nose does not dig into the foot of the bank, nor its belly hang on the crest, however it
/// comes: straight, or aslant and at some speed.
#[test]
fn a_car_goes_up_the_bank_and_over_it_without_a_blow() {
    for (deep, aslant, speed) in [(0.6, 0.0, 9.0), (1.0, 0.0, 5.0), (1.0, 0.7, 9.0), (1.0, 0.7, 3.0)] {
        let mut app = app();
        level(&mut app);
        put(&mut app, Vec3::ZERO, Lake { across: 40.0, deep, ..Lake::default() });
        let way = Vec3::new(f32::sin(aslant), 0.0, -f32::cos(aslant));
        // Aslant, it goes by twelve metres from the middle.
        let from = way * -34.0 + Vec3::new(-way.z, 0.0, way.x) * if aslant > 0.0 { 12.0 } else { 0.0 } + Vec3::Y * 0.55;
        let car = app.world.spawn((Transform::from_translation(from).looking_at(from + way, Vec3::Y), Vehicle::car()));
        app.update();
        app.world.get_mut::<RigidBody>(car).unwrap().linear_velocity = way * speed;
        app.world.insert(car, VehicleControls { throttle: 0.4, ..Default::default() });
        let (mut crest, mut least) = (0.0f32, f32::MAX);
        for _ in 0..60 * 12 {
            let was = app.world.get::<VehicleState>(car).unwrap().speed;
            app.update();
            crest = crest.max(place(&app, car).y);
            if app.world.get::<InWater>(car).is_some_and(|water| water.deep > 0.25) {
                break;
            }
            let now = app.world.get::<VehicleState>(car).unwrap().speed;
            assert!(now > was - 0.9, "{deep} {aslant} {speed}: from {was} to {now} at a stroke, at {}", place(&app, car));
            least = least.min(now);
        }
        assert!(app.world.has::<InWater>(car) && least > speed * 0.4 && crest > deep + 0.4, "{deep} {aslant} {speed}: {least} m/s at the least, at {}", place(&app, car));
    }
}

#[test]
fn a_car_in_deep_water_goes_down_and_not_away() {
    let mut app = app();
    level(&mut app);
    put(&mut app, Vec3::ZERO, Lake { across: 50.0, deep: 5.0, ..Lake::default() });
    let car = app.world.spawn((Transform::from_xyz(0.0, 6.0, 0.0), Vehicle::car()));
    run(&mut app, 12.0);
    let own = *app.world.get::<Transform>(car).unwrap();
    assert!(own.translation.y < 0.7 && own.up().y > 0.9 && own.translation.length() < 6.0, "{own:?}");
}

// ---- What they do to it.

#[test]
fn whatever_moves_in_it_is_told_to_the_ripples_and_nothing_else_is() {
    let mut app = app();
    level(&mut app);
    app.init_resource::<Ripples>();
    put(&mut app, Vec3::ZERO, Lake { deep: 0.6, across: 40.0, ..Lake::default() });
    app.world.spawn((Transform::from_xyz(0.0, 2.0, 8.0), Camera::default()));
    let who = walker(&mut app, Vec3::new(-2.0, 1.0, 2.0), Vec3::X, 1.2);
    let car = app.world.spawn((Transform::from_xyz(0.0, 0.6, -2.0), Vehicle::car()));
    app.world.insert(car, VehicleControls { throttle: 0.7, ..Default::default() });
    let float = block(&mut app, Vec3::new(3.0, 1.6, 3.0), 300.0);
    // One beside the pond, and one a long way off in it.
    let beside = walker(&mut app, Vec3::new(0.0, 0.95, 26.0), Vec3::X, 1.2);
    let mut near = [0; 3];
    let mut splashes = 0;
    for frame in 0..150 {
        app.world.resource_mut::<Ripples>().forget();
        app.update();
        let (pushes, struck) = app.world.resource::<Ripples>().told();
        splashes += struck.len();
        assert!(pushes.iter().all(|push| (push.0.y - 0.6).abs() < 1e-4 && push.1 > 0.0 && push.2 > 0.0 && push.3.length() < 40.0));
        assert!(struck.iter().all(|at| (at.y - 0.6).abs() < 1e-4));
        for (count, entity) in near.iter_mut().zip([who, car, float]) {
            let at = place(&app, entity).with_y(0.6);
            *count += u32::from(frame > 30 && pushes.iter().any(|push| push.0.distance(at) < 2.4));
        }
        let off = place(&app, beside).with_y(0.6);
        assert!(!pushes.iter().any(|push| push.0.distance(off) < 2.0));
    }
    assert!(near.iter().all(|count| *count > 60), "{near:?}");
    assert!(splashes > 4, "{splashes}");
    let about = app.world.resource::<Ripples>().about.expect("where they are");
    assert!((about.y - 0.6).abs() < 1e-4, "{about}");
    // A game that has said where the ripples are has its way.
    app.world.resource_mut::<Ripples>().about = Some(Vec3::new(1.0, 2.0, 3.0));
    run(&mut app, 0.2);
    assert_eq!(app.world.resource::<Ripples>().about, Some(Vec3::new(1.0, 2.0, 3.0)));
}

#[test]
fn it_goes_by_the_wind_of_the_sky_unless_the_game_has_its_own() {
    let mut app = app();
    level(&mut app);
    app.init_resource::<Waves>();
    app.world.spawn(Sky { wind: 9.0, wind_toward: 90.0, north: 0.0, ..Sky::default() });
    put(&mut app, Vec3::ZERO, Lake::default());
    let waves = *app.world.resource::<Waves>();
    assert!(waves.wind == 9.0 && waves.toward.distance(Vec2::X) < 1e-4, "{waves:?}");
    app.world.resource_mut::<Waves>().wind = 1.0;
    run(&mut app, 0.2);
    assert_eq!(app.world.resource::<Waves>().wind, 1.0);
}

#[test]
fn grass_does_not_grow_in_it_and_grows_up_its_bank() {
    for land in [false, true] {
        let mut app = app();
        if land {
            app.world.spawn((Transform::IDENTITY, Land { far: 300.0, clearing: 60.0, ..Land::new("plains") }));
        } else {
            level(&mut app);
        }
        app.world.spawn((Transform::from_xyz(0.0, 1.7, 0.0), Camera::default()));
        let grass = app.world.spawn((Transform::IDENTITY, Grass { across: 60.0, far: 40.0, ..Grass::default() }));
        let ready = |app: &App| app.world.get::<GrassState>(grass).unwrap().ready;
        until(&mut app, "ready", ready);
        let thick = |app: &App, x: f32| crate::grass::thick_at(&app.world, grass, Vec2::new(x, 0.0));
        assert!(thick(&app, 2.0) > 0.5, "land {land}: a meadow before");
        put(&mut app, Vec3::ZERO, Lake::default());
        until(&mut app, "mown", |app| ready(app) && thick(app, 2.0) == 0.0);
        assert!(thick(&app, 22.0) > 0.5, "land {land}: and still one round it");
        assert!(!land || thick(&app, 14.5) > 0.3, "{}", thick(&app, 14.5));
    }
}

/// What the page in `docs/` says it costs: `cargo test --release --lib water::tests::what_it_costs -- --ignored --nocapture`.
#[test]
#[ignore = "it measures, and says what it finds"]
fn what_it_costs() {
    let mut app = app();
    level(&mut app);
    app.init_resource::<Ripples>();
    app.world.spawn((Transform::from_xyz(0.0, 2.0, 8.0), Camera::default()));
    let bodies: Vec<Entity> = (0..100).map(|n| block(&mut app, Vec3::new((n % 10) as f32 * 1.6 - 7.0, 1.5, (n / 10) as f32 * 1.6 - 7.0), 400.0)).collect();
    let spent = |app: &mut App, what: &str| {
        let since = Instant::now();
        for _ in 0..600 {
            for body in &bodies {
                app.world.get_mut::<RigidBody>(*body).unwrap().wake();
            }
            app.update();
        }
        println!("{what}: {:.3} ms a frame", since.elapsed().as_secs_f32() / 0.6);
    };
    spent(&mut app, "a hundred blocks, with none");
    let lake = put(&mut app, Vec3::ZERO, Lake { across: 26.0, ..Lake::default() });
    println!("made in {} ms", state(&app, lake).millis);
    let mut bearing = Duration::ZERO;
    let mut stirring = Duration::ZERO;
    for _ in 0..600 {
        app.update();
        bodies.iter().for_each(|body| app.world.get_mut::<RigidBody>(*body).unwrap().wake());
        let since = Instant::now();
        touch::bear(&mut app.world);
        bearing += since.elapsed();
        let since = Instant::now();
        touch::stir(&mut app.world);
        stirring += since.elapsed();
        app.world.resource_mut::<Ripples>().forget();
    }
    println!("bearing a hundred up {:.3} ms, stirring {:.3} ms", bearing.as_secs_f32() / 0.6, stirring.as_secs_f32() / 0.6);
    spent(&mut app, "a hundred blocks afloat");

    // The sea, as one goes along by it at 35 m/s.
    let mut app = self::app();
    let land = app.world.spawn((Transform::IDENTITY, Land::new("islands")));
    let camera = app.world.spawn((Transform::from_xyz(0.0, 20.0, 0.0), Camera::default()));
    until(&mut app, "land", |app| app.world.get::<crate::land::LandState>(land).unwrap().ready);
    let (mut longest, mut all) = (0.0f32, Duration::ZERO);
    for _ in 0..600 {
        app.world.get_mut::<Transform>(camera).unwrap().translation.x += 35.0 / 60.0;
        app.update();
        let since = Instant::now();
        follow(&mut app.world);
        all += since.elapsed();
        longest = longest.max(app.world.query::<&LakeState>().iter().map(|state| state.millis).fold(0.0, f32::max));
        std::thread::sleep(Duration::from_millis(4));
    }
    println!("the sea: {:.3} ms a frame, {longest:.1} ms on its thread every 16 m at the most", all.as_secs_f32() / 0.6);
}

/// A slab on the level, its top so high, with walls a metre and a half over that.
fn basin(app: &mut App, top: f32) {
    app.world.spawn((Transform::from_xyz(0.0, top - 0.2, 0.0), Collider::cuboid(Vec3::new(4.0, 0.2, 4.0))));
    for (x, z, half) in [(4.1, 0.0, (0.1, 4.2)), (-4.1, 0.0, (0.1, 4.2)), (0.0, 4.1, (4.2, 0.1)), (0.0, -4.1, (4.2, 0.1))] {
        app.world.spawn((Transform::from_xyz(x, top + 0.65, z), Collider::cuboid(Vec3::new(half.0, 0.85, half.1))));
    }
}

#[test]
fn whoever_is_beneath_a_raised_pool_is_not_in_it() {
    let mut app = app();
    level(&mut app);
    basin(&mut app, 3.2);
    put(&mut app, Vec3::new(0.0, 3.2, 0.0), Lake { deep: 0.9, ..Lake::pool() });
    let high = |x: f32, y: f32| at(&app.world, Vec3::new(x, y, 0.3));
    for x in [0.0, 2.0, -3.7, 3.9] {
        assert!(high(x, 0.0).is_none() && high(x, 1.8).is_none() && high(x, 3.2).is_some() && high(x, 9.0).is_some(), "{x}");
    }
    let who = walker(&mut app, Vec3::new(1.0, 0.95, 0.0), Vec3::X, 0.0);
    let body = block(&mut app, Vec3::new(-1.0, 0.8, 0.0), 300.0);
    let afloat = block(&mut app, Vec3::new(-1.0, 4.5, 2.0), 300.0);
    run(&mut app, 4.0);
    assert!((place(&app, who).y - 0.89).abs() < 0.05 && !app.world.has::<InWater>(who), "{}", place(&app, who));
    assert!((place(&app, body).y - 0.25).abs() < 0.03 && !app.world.has::<InWater>(body), "{}", place(&app, body));
    assert!((place(&app, afloat).y - 4.2).abs() < 0.05 && app.world.has::<InWater>(afloat), "{}", place(&app, afloat));
}

#[test]
fn where_two_go_over_one_another_it_is_as_deep_as_the_higher() {
    for deep in [[0.6, 2.4], [2.4, 0.6]] {
        let mut app = app();
        level(&mut app);
        for deep in deep {
            put(&mut app, Vec3::ZERO, Lake { deep, across: 30.0, ..Lake::default() });
        }
        for y in [0.1, 0.5, 0.7, 1.4, 1.6, 2.3, 3.0] {
            assert_eq!(at(&app.world, Vec3::new(0.0, y, 0.0)), Some(2.4), "{y}");
        }
        // From the bottom of it to the top.
        let own = block(&mut app, Vec3::new(0.0, 0.7, 0.0), 300.0);
        run(&mut app, 8.0);
        assert!((place(&app, own).y - 2.5).abs() < 0.05, "{}", place(&app, own));
    }
}

#[test]
fn what_is_taken_up_out_of_it_is_no_longer_in_it() {
    let mut app = app();
    level(&mut app);
    put(&mut app, Vec3::ZERO, Lake { deep: 1.0, ..Lake::default() });
    let blocks: [Entity; 3] = std::array::from_fn(|n| block(&mut app, Vec3::new(n as f32 * 1.5, 1.2, 0.0), 300.0));
    let who = app.world.spawn((Transform::from_xyz(-3.0, 1.0, 0.0), CharacterController::new(1.8, 0.3)));
    let all = [blocks[0], blocks[1], blocks[2], who];
    run(&mut app, 0.5);
    assert!(all.iter().all(|one| app.world.has::<InWater>(*one)));
    // Held in a hand, set down as a thing that stays, let through, and someone who only stands.
    app.world.get_mut::<RigidBody>(blocks[0]).unwrap().kind = crate::physics::BodyKind::Kinematic;
    app.world.remove::<RigidBody>(blocks[1]);
    app.world.remove::<Collider>(blocks[2]);
    app.world.remove::<CharacterController>(who);
    all.iter().for_each(|one| app.world.get_mut::<Transform>(*one).unwrap().translation.y = 20.0);
    run(&mut app, 0.1);
    assert_eq!(all.map(|one| app.world.has::<InWater>(one)), [false; 4]);
}

#[test]
fn it_is_known_to_be_there_whichever_came_first() {
    for sea in [false, true] {
        for first in [false, true] {
            let mut app = app();
            let set = if sea { Lake { deep: 2.0, ..Lake::sea() } } else { Lake { across: 50.0, deep: 2.0, ..Lake::default() } };
            let dish = |app: &mut App| app.world.resource_mut::<Grounds>().put("dish", Arc::new(Dish));
            if !first {
                dish(&mut app);
            }
            let lake = put(&mut app, Vec3::ZERO, set);
            if first {
                dish(&mut app);
                until(&mut app, "in the dish", |app| state(app, lake).ready && !state(app, lake).banked);
            }
            let here = ground::at(&app.world, Vec2::new(3.0, 0.0)).unwrap();
            assert!(here.water == Some(2.0) && here.grass == 0.0 && (here.height - 0.18).abs() < 1e-3, "sea {sea}, first {first}: {here:?}");
        }
    }
}

#[test]
fn gone_before_it_was_ever_there_it_leaves_nothing_either() {
    let mut app = app();
    level(&mut app);
    let lake = app.world.spawn((Transform::IDENTITY, Lake::default()));
    app.update();
    assert!(app.world.contains_resource::<Looked>());
    app.world.despawn(lake);
    app.update();
    assert!(!app.world.contains_resource::<Looked>() && !app.world.contains_resource::<Waters>());
}

#[test]
fn its_bank_is_solid_where_it_is_and_not_in_what_is_beside_it_or_beneath() {
    let mut app = app();
    level(&mut app);
    // A mesa with a pond on it and a roof beside that, and a pond on an upper floor.
    app.world.spawn((Transform::from_xyz(0.0, 2.5, 0.0), Collider::cuboid(Vec3::new(20.0, 2.5, 20.0))));
    app.world.spawn((Transform::from_xyz(30.0, 3.0, 0.0), Collider::cuboid(Vec3::new(4.0, 0.1, 4.0))));
    app.world.spawn((Transform::from_xyz(100.0, 3.0, 0.0), Collider::cuboid(Vec3::new(26.0, 0.1, 26.0))));
    for at in [Vec3::new(0.0, 5.0, 0.0), Vec3::new(100.0, 3.1, 0.0)] {
        let lake = put(&mut app, at, Lake::default());
        assert!(state(&app, lake).banked);
    }
    for x in [30.0, 103.0, 112.5] {
        let who = walker(&mut app, Vec3::new(x, 0.95, 0.0), Vec3::X, 0.0);
        let ball = app.world.spawn((Transform::from_xyz(x + 1.0, 0.5, 1.0), RigidBody::dynamic(), Collider::sphere(0.3)));
        let crate_ = block(&mut app, Vec3::new(x - 1.0, 0.5, 1.0), 1500.0);
        run(&mut app, 2.0);
        for (one, high) in [(who, 0.89), (ball, 0.3), (crate_, 0.25)] {
            assert!((place(&app, one).y - high).abs() < 0.05, "{x}: {}", place(&app, one));
        }
    }
    // One sees across beneath the floor, and up to it.
    let along = |from: Vec3, way: Vec3| app.world.resource::<PhysicsWorld>().raycast(from, way, 60.0, None).map(|hit| hit.point);
    assert!(along(Vec3::new(70.0, 1.9, -5.0), Vec3::X).is_none_or(|at| at.x > 110.0), "{:?}", along(Vec3::new(70.0, 1.9, -5.0), Vec3::X));
    assert!((along(Vec3::new(105.0, 1.0, -5.0), Vec3::Y).unwrap().y - 2.9).abs() < 1e-3);
    // And beside the wall of a thing there is no slope up it.
    assert!(solid(&app, 34.1, 0.0).abs() < 1e-3 && solid(&app, 30.0, 4.2).abs() < 1e-3);
    // The bank itself is there for all that.
    let highest = (0..60).map(|n| solid(&app, 108.0 + n as f32 * 0.1, 0.0)).fold(0.0, f32::max);
    assert!((highest - 3.87).abs() < 0.05, "{highest}");
}

#[test]
fn what_stands_in_it_or_over_it_has_no_earth_heaped_up_it() {
    let mut app = app();
    level(&mut app);
    // A pillar, and a landing stage a hand over the water.
    app.world.spawn((Transform::from_xyz(4.0, 2.0, 0.0), Collider::cuboid(Vec3::new(0.6, 2.0, 0.6))));
    app.world.spawn((Transform::from_xyz(-4.0, 1.07, 0.0), Collider::cuboid(Vec3::new(1.0, 0.03, 1.0))));
    let lake = put(&mut app, Vec3::ZERO, Lake { deep: 1.0, ..Lake::default() });
    app.update();
    assert!(state(&app, lake).banked);
    let bank = app.world.get::<Works>(lake).unwrap().bank.unwrap().1;
    let mesh = app.world.resource::<Assets<Mesh>>().get(bank).unwrap().clone();
    let high = |x: f32, z: f32| {
        let at = |n: &u32| Vec3::from(mesh.vertices[*n as usize].position) + Vec3::Y;
        mesh.indices.chunks(3).filter_map(|t| crate::physics::ray_triangle(Vec3::new(x, 900.0, z), Vec3::NEG_Y, at(&t[0]), at(&t[1]), at(&t[2]))).map(|far| 900.0 - far.0).fold(f32::MIN, f32::max)
    };
    for x in [3.35, 3.2, 3.0, 4.7, 5.0, -2.95, -2.7, -5.1, -5.4] {
        assert!((solid(&app, x, 0.0) - 0.02).abs() < 0.01, "{x}: {}", solid(&app, x, 0.0));
        assert!(high(x, 0.013) < 0.1, "{x}: seen at {}", high(x, 0.013));
    }
    assert!((solid(&app, 4.0, 0.0) - 4.0).abs() < 1e-3 && (solid(&app, -4.0, 0.0) - 1.1).abs() < 1e-3);
}

#[test]
fn on_the_entity_of_a_land_it_leaves_that_solid() {
    let mut app = app();
    app.add_land("dished", |place: Vec2, _: u32| (place.length_squared() * 0.02).min(5.0));
    let land = app.world.spawn((Transform::IDENTITY, Land { clearing: 0.0, far: 200.0, ..Land::new("dished") }));
    app.update();
    let whole = |app: &mut App, what: &str| {
        run(app, 0.1);
        let high = [solid(app, 5.0, 0.0), solid(app, 14.0, 0.0), solid(app, 60.0, 0.0)];
        assert!((high[0] - 0.5).abs() < 0.05 && (high[1] - 3.92).abs() < 0.05 && (high[2] - 5.0).abs() < 1e-3, "{what}: {high:?}");
    };
    whole(&mut app, "before");
    app.world.insert(land, Lake { deep: 1.0, across: 40.0, ..Lake::default() });
    until(&mut app, "ready", |app| state(app, land).ready);
    whole(&mut app, "with a lake in its hollow");
    app.world.insert(land, Lake { deep: 6.0, across: 20.0, ..Lake::default() });
    until(&mut app, "with a bank", |app| state(app, land).ready && state(app, land).banked);
    run(&mut app, 0.1);
    assert!((solid(&app, 60.0, 0.0) - 5.0).abs() < 1e-3 && solid(&app, 10.0, 0.0) > 5.5);
    app.world.insert(land, Lake::sea());
    until(&mut app, "a sea", |app| state(app, land).ready);
    whole(&mut app, "with a sea");
    app.world.remove::<Lake>(land);
    whole(&mut app, "without");
}

#[test]
fn what_is_drawn_of_it_comes_back_when_it_is_taken_away_by_itself() {
    let mut app = app();
    level(&mut app);
    let lake = put(&mut app, Vec3::ZERO, Lake::default());
    let there = app.world.entity_count();
    let parts = |app: &mut App| app.world.query::<(Entity, &Name)>().iter().filter(|(_, name)| name.0.starts_with("Water's")).map(|(entity, _)| entity).collect::<Vec<_>>();
    for part in parts(&mut app) {
        app.world.despawn(part);
        until(&mut app, "there again", |app| app.world.entity_count() == there && state(app, lake).ready);
        assert_eq!((sheets(&mut app).len(), app.world.resource::<Assets<Mesh>>().len()), (1, 2));
        run(&mut app, 0.1);
        assert!(solid(&app, 12.4, 0.0) > 0.5);
    }
}

#[test]
fn where_no_bottom_is_known_it_does_not_seem_shallow() {
    // As in a world of blocks, or over a hole that is only seen.
    let mut app = app();
    put(&mut app, Vec3::ZERO, Lake { deep: 0.0, ..Lake::pool() });
    let sheet = sheets(&mut app).remove(0).1;
    let deep = |corner: &Vertex| corner.color[0];
    assert!(sheet.vertices.iter().filter(|corner| Vec3::from(corner.position).length() < 8.0).all(|corner| deep(corner) > 20.0), "{}", sheet.vertices.iter().map(deep).fold(0.0, f32::max));
}

#[test]
fn a_house_beside_it_or_half_in_it_stays_dry_and_has_no_bank_in_it() {
    let mut app = app();
    level(&mut app);
    // Walls ten centimetres thick: one house where the crest would be, and one at the foot of the bank.
    let house = |app: &mut App, at: Vec3| {
        for (x, z, half) in [(3.0, 0.0, (0.05, 3.05)), (-3.0, 0.0, (0.05, 3.05)), (0.0, 3.0, (3.05, 0.05)), (0.0, -3.0, (3.05, 0.05))] {
            app.world.spawn((Transform::from_translation(at + Vec3::new(x, 1.5, z)), Collider::cuboid(Vec3::new(half.0, 1.5, half.1))));
        }
    };
    house(&mut app, Vec3::new(13.0, 0.0, 0.0));
    house(&mut app, Vec3::new(0.0, 0.0, 16.5));
    let lake = put(&mut app, Vec3::ZERO, Lake { deep: 0.9, ..Lake::default() });
    app.update();
    assert!(state(&app, lake).banked && water(&app, 9.5, 0.0) == Some(0.9));
    let bank = app.world.get::<Works>(lake).unwrap().bank.unwrap().1;
    let mesh = app.world.resource::<Assets<Mesh>>().get(bank).unwrap().clone();
    let seen = |x: f32, z: f32| {
        let at = |n: &u32| Vec3::from(mesh.vertices[*n as usize].position) + Vec3::Y * 0.9;
        mesh.indices.chunks(3).filter_map(|t| crate::physics::ray_triangle(Vec3::new(x, 900.0, z), Vec3::NEG_Y, at(&t[0]), at(&t[1]), at(&t[2]))).map(|far| 900.0 - far.0).fold(-1.0, f32::max)
    };
    for n in 0..29 {
        for k in 0..29 {
            let (x, z) = (n as f32 * 0.2 - 2.8, k as f32 * 0.2 - 2.8);
            for (x, z) in [(13.0 + x, z), (x, 16.5 + z)] {
                assert!(solid(&app, x, z).abs() < 1e-3 && water(&app, x, z).is_none(), "{x} {z}: {}", solid(&app, x, z));
                // What is seen goes in strides, and may cut a corner.
                assert!(seen(x, z) < 0.03 || n.min(k) < 3 || n.max(k) > 25, "{x} {z}: seen at {}", seen(x, z));
                assert!(ground::at(&app.world, Vec2::new(x, z)).unwrap().height.abs() < 1e-3);
            }
        }
    }
    // And everywhere else it is held as it was.
    for turn in [0.7, 1.0, 2.2, 3.0, 4.0, 5.0] {
        let way = Vec2::from_angle(turn);
        let highest = (0..80).map(|n| 8.0 + n as f32 * 0.1).map(|far| solid(&app, way.x * far, way.y * far)).fold(0.0, f32::max);
        assert!((1.0..1.1).contains(&highest), "{turn}: {highest}");
    }
}

#[test]
fn a_tree_on_its_bank_leaves_no_gap_behind_it() {
    let mut app = app();
    level(&mut app);
    let high = |app: &App| -> Vec<f32> { (0..40).map(|n| solid(app, 9.0 + n as f32 * 0.2, 0.0)).collect() };
    let lake = put(&mut app, Vec3::ZERO, Lake::default());
    app.update();
    let before = high(&app);
    let crest = 9.0 + 0.2 * (0..40).max_by(|a, b| before[*a].total_cmp(&before[*b])).unwrap() as f32;
    app.world.spawn((Transform::from_xyz(crest + 0.3, 3.0, 0.0), Collider::capsule(6.0, 0.3)));
    run(&mut app, 0.1);
    // Until it has been heeded, and that is made.
    let since = Instant::now();
    while since.elapsed().as_secs_f32() < 1.2 {
        app.update();
        std::thread::sleep(Duration::from_millis(5));
    }
    until(&mut app, "ready", |app| state(app, lake).ready);
    app.update();
    let behind = high(&app);
    assert!(behind.iter().any(|high| *high > 4.0), "the tree");
    for (n, (a, b)) in before.iter().zip(&behind).enumerate() {
        assert!((a - b).abs() < 0.03 || *b > 4.0, "{n}: {a} and {b}");
    }
}

// ---- Water that flows.

fn flowing(app: &App, lake: Entity) -> bool {
    app.world.has::<stream::Stream>(lake)
}

/// How high the water stands most and least over a stretch, where there is any.
fn highest_and_lowest(app: &App, from: Vec2, to: Vec2) -> (f32, f32) {
    let (mut high, mut low) = (f32::MIN, f32::MAX);
    for z in 0..=20 {
        for x in 0..=20 {
            let p = from + (to - from) * Vec2::new(x as f32, z as f32) / 20.0;
            if let Some(level) = water(app, p.x, p.y) {
                high = high.max(level);
                low = low.min(level);
            }
        }
    }
    (high, low)
}

#[test]
fn a_lake_that_flows_lies_as_still_as_one_that_does_not() {
    let mut app = app();
    level(&mut app);
    let lake = put(&mut app, Vec3::ZERO, Lake { deep: 1.0, flows: true, ..Lake::default() });
    until(&mut app, "flowing", |app| flowing(app, lake));
    let own = state(&app, lake);
    run(&mut app, 6.0);
    let (high, low) = highest_and_lowest(&app, Vec2::splat(-6.0), Vec2::splat(6.0));
    assert!((high - own.level).abs() < 0.01 && (low - own.level).abs() < 0.01, "{low} to {high}, and not {}", own.level);
    assert!(moving(&app.world, Vec3::new(1.0, own.level - 0.5, 2.0)).length() < 0.01);
    // It is drawn as it stands, by a sheet of its own.
    let drawn = sheets(&mut app);
    assert!(drawn.iter().any(|sheet| over(sheet, 0.0, 0.0) && !sheet.1.vertices.is_empty()), "no sheet over it");
}

#[test]
fn what_falls_into_water_that_flows_sends_waves_out_and_floats() {
    let mut app = app();
    level(&mut app);
    let lake = put(&mut app, Vec3::ZERO, Lake { deep: 1.2, across: 20.0, flows: true, ..Lake::default() });
    until(&mut app, "flowing", |app| flowing(app, lake));
    let still = state(&app, lake).level;
    let crate_ = app.world.spawn((Transform::from_xyz(0.0, still + 1.5, 0.0), RigidBody::dynamic().with_density(500.0), Collider::cuboid(Vec3::new(0.6, 0.3, 0.6))));
    let mut highest = f32::MIN;
    for _ in 0..90 {
        app.update();
        highest = highest.max(highest_and_lowest(&app, Vec2::new(1.5, -3.0), Vec2::new(4.0, 3.0)).0);
    }
    assert!(highest > still + 0.01, "the water about it rose no higher than {highest}, from {still}");
    run(&mut app, 20.0);
    let middle = place(&app, crate_);
    { let f = &app.world.get::<stream::Stream>(lake).unwrap().flow; let (x, z) = f.square(Vec2::new(middle.x, middle.z)).unwrap(); for dz in -3i32..=3 { let row: Vec<String> = (-3i32..=3).map(|dx| { let n = f.at((x as i32 + dx) as usize, (z as i32 + dz) as usize); format!("{:.3}/{:.2}/{:.2}", f.surface(n), f.depth[n], f.taken[n]) }).collect(); eprintln!("DBG {}", row.join(" ")); } }
    // It floats half under, as wood that is half as heavy as water.
    let there = at(&app.world, middle).unwrap_or(f32::MIN);
    assert!((middle.y - there).abs() < 0.06 && (there - still).abs() < 0.08, "{middle} on water at {there}, from {still}");
    assert!(app.world.get::<InWater>(crate_).is_some());
}

#[test]
fn a_spring_on_a_hillside_runs_down_it_and_bears_things_along() {
    let mut app = app();
    // A hillside that goes down toward -x, with a groove down it.
    app.add_land("valley", |place: Vec2, _: u32| place.x * 0.08 + (place.y.abs() - 3.0).min(0.0) * 0.25);
    app.world.spawn((Transform::IDENTITY, Land { clearing: 0.0, far: 120.0, ..Land::new("valley") }));
    app.update();
    let top = ground::at(&app.world, Vec2::new(24.0, 0.0)).unwrap().height;
    let spring = app.world.spawn((Transform::from_xyz(24.0, top, 0.0), Spring { rate: 0.6, reach: 60.0, ..Spring::default() }));
    until(&mut app, "a stream", |app| app.world.has::<stream::Stream>(spring));
    run(&mut app, 25.0);
    let below = ground::at(&app.world, Vec2::new(4.0, 0.0)).unwrap().height;
    let there = at(&app.world, Vec3::new(4.0, below, 0.0));
    assert!(there.is_some_and(|level| level > below + 0.01), "no water came down, {there:?} over {below}");
    let flow = moving(&app.world, Vec3::new(10.0, ground::at(&app.world, Vec2::new(10.0, 0.0)).unwrap().height, 0.0));
    assert!(flow.x < -0.2, "it goes {flow} down the hill");
    // And it keeps to its groove.
    let beside = ground::at(&app.world, Vec2::new(10.0, 7.0)).unwrap().height;
    assert!(at(&app.world, Vec3::new(10.0, beside, 7.0)).is_none(), "it spilled out of its groove");

    // A ball that floats, put in it, goes down with it.
    let from = Vec3::new(14.0, ground::at(&app.world, Vec2::new(14.0, 0.0)).unwrap().height + 0.05, 0.0);
    let ball = app.world.spawn((Transform::from_translation(from), RigidBody::dynamic().with_density(300.0), Collider::sphere(0.12)));
    run(&mut app, 3.0);
    let to = place(&app, ball);
    assert!(to.x < from.x - 1.0, "it went from {from} to {to}");
    assert!(app.world.get::<InWater>(ball).is_some_and(|water| water.moving.x < -0.1), "{:?}", app.world.get::<InWater>(ball));
}

#[test]
fn walls_that_hold_water_that_flows_let_it_out_where_one_is_taken_away() {
    let mut app = app();
    level(&mut app);
    app.world.spawn((Transform::from_xyz(0.0, 0.5, 0.0), Collider::cuboid(Vec3::new(4.0, 0.5, 2.5))));
    let mut walls = Vec::new();
    for (at, half) in [((4.05, 0.0), (0.05, 2.6)), ((-4.05, 0.0), (0.05, 2.6)), ((0.0, 2.55), (4.1, 0.05)), ((0.0, -2.55), (4.1, 0.05))] {
        walls.push(app.world.spawn((Transform::from_xyz(at.0, 1.0, at.1), Collider::cuboid(Vec3::new(half.0, 1.0, half.1)))));
    }
    let lake = put(&mut app, Vec3::new(0.0, 1.0, 0.0), Lake { deep: 0.7, flows: true, ..Lake::default() });
    until(&mut app, "flowing", |app| flowing(app, lake));
    run(&mut app, 3.0);
    for (x, z) in [(3.5, 2.1), (-3.8, -2.3), (1.0, 0.0)] {
        assert!(water(&app, x, z).is_some_and(|level| (level - 1.7).abs() < 0.01), "{x} {z}: {:?}", water(&app, x, z));
    }
    for (x, z) in [(4.4, 0.0), (0.0, 3.0), (-4.3, 0.0), (6.0, 6.0)] {
        assert!(water(&app, x, z).is_none(), "out at {x} {z}");
    }
    // The wall on the right goes: the water runs out over the floor's edge and down onto the ground.
    app.world.despawn(walls[0]);
    // What is built or taken away is looked for every so often, as the game goes.
    let wall = Vec2::new(4.05, 0.0);
    until(&mut app, "the wall gone from under the water", |app| app.world.get::<stream::Stream>(lake).is_some_and(|stream| stream.flow.square(wall).is_some_and(|(x, z)| stream.flow.bed[stream.flow.at(x, z)] < 1.5)));
    run(&mut app, 8.0);
    assert!(water(&app, -3.0, 0.0).is_none_or(|level| level < 1.6), "it stayed in: {:?}", water(&app, -3.0, 0.0));
    assert!(water(&app, 5.5, 0.0).is_some(), "none ran out");
}

#[test]
fn a_spring_in_a_lake_that_flows_fills_it_and_a_drain_empties_it() {
    let mut app = app();
    level(&mut app);
    let lake = put(&mut app, Vec3::ZERO, Lake { deep: 0.8, across: 16.0, flows: true, ..Lake::default() });
    until(&mut app, "flowing", |app| flowing(app, lake));
    let still = state(&app, lake).level;
    let spring = app.world.spawn((Transform::from_xyz(0.0, 0.0, 0.0), Spring { rate: 2.0, ..Spring::default() }));
    run(&mut app, 10.0);
    // It has none of its own.
    assert!(!app.world.has::<stream::Stream>(spring));
    let risen = water(&app, 3.0, 0.0).unwrap();
    assert!(risen > still + 0.03, "{risen} from {still}");
    app.world.get_mut::<Spring>(spring).unwrap().rate = -4.0;
    run(&mut app, 10.0);
    assert!(water(&app, 3.0, 0.0).is_none_or(|level| level < risen - 0.05));
}

#[test]
fn who_wades_in_a_current_is_borne_along_by_it() {
    let mut app = app();
    app.add_land("valley", |place: Vec2, _: u32| place.x * 0.05 + (place.y.abs() - 4.0).min(0.0) * 0.3);
    app.world.spawn((Transform::IDENTITY, Land { clearing: 0.0, far: 120.0, ..Land::new("valley") }));
    app.update();
    let top = ground::at(&app.world, Vec2::new(26.0, 0.0)).unwrap().height;
    let spring = app.world.spawn((Transform::from_xyz(26.0, top, 0.0), Spring { rate: 6.0, wide: 2.0, reach: 64.0, ..Spring::default() }));
    until(&mut app, "a stream", |app| app.world.has::<stream::Stream>(spring));
    run(&mut app, 20.0);
    let ground_there = ground::at(&app.world, Vec2::new(12.0, 0.0)).unwrap().height;
    let who = app.world.spawn((Transform::from_xyz(12.0, ground_there + 0.95, 0.0), CharacterController::new(1.8, 0.3)));
    run(&mut app, 2.0);
    let went = place(&app, who);
    assert!(app.world.get::<InWater>(who).is_some(), "not in it");
    assert!(went.x < 11.7, "stood where it was, at {went}");
}

#[test]
fn a_scene_keeps_springs_and_whether_lakes_flow() {
    let mut app = app();
    level(&mut app);
    app.world.spawn((Transform::from_xyz(2.0, 0.0, 0.0), Spring { rate: 0.2, ..Spring::default() }));
    app.world.spawn((Transform::IDENTITY, Lake { flows: true, ..Lake::default() }));
    app.update();
    let saved = Scene::capture(&app.world, app.world.resource::<TypeRegistry>()).to_json();
    assert!(saved.contains("mira.Spring") && saved.contains("\"flows\": true") && !saved.contains("Flowing water"), "{saved}");
}
