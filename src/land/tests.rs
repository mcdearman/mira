use std::time::Duration;

use glam::Quat;

use super::*;
use crate::{
    ground,
    ground::GroundKind,
    noise::Dice,
    physics::{
        vehicle::{Footing, Vehicle, VehicleControls, VehicleState},
        CharacterController, PhysicsPlugin, PhysicsWorld,
    },
    reflect::{Scene, TypeRegistry},
    time::TimePlugin,
    transform::TransformPlugin,
};

const STYLES: [&str; 6] = ["dunes", "hills", "islands", "mesas", "mountains", "plains"];

/// The physics, with somewhere to put meshes and nothing to draw them with.
fn app() -> App {
    let mut app = App::new();
    app.add_plugins(TimePlugin).add_plugins(TransformPlugin).add_plugins(PhysicsPlugin).init_resource::<Assets<Mesh>>();
    app.world.resource_mut::<Time>().set_fixed_step(Some(Duration::from_secs_f64(1.0 / 60.0)));
    app
}

/// Land made no further than a test has time for.
fn small(style: &str) -> Land {
    Land { style: style.into(), far: 700.0, ..Default::default() }
}

fn camera(app: &mut App, at: Vec3) -> Entity {
    app.world.spawn((Transform::from_translation(at), Camera::default()))
}

fn state(app: &App, land: Entity) -> LandState {
    app.world.get::<LandState>(land).unwrap().clone()
}

fn until_ready(app: &mut App, land: Entity) {
    for _ in 0..20_000 {
        app.update();
        if state(app, land).ready {
            return;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    panic!("never ready: {:?}", state(app, land));
}

fn high(app: &App, x: f32, z: f32) -> f32 {
    ground::at(&app.world, Vec2::new(x, z)).expect("ground everywhere").height
}

/// The pieces that are drawn: where each is in the world, and its mesh.
fn drawn(app: &App) -> Vec<(Vec3, &Mesh)> {
    let meshes = app.world.resource::<Assets<Mesh>>();
    app.world
        .storage::<Mesh3d>()
        .into_iter()
        .flat_map(|all| all.entities().iter().copied())
        .filter(|entity| app.world.get::<Surface>(*entity).is_some_and(|surface| surface.shader == look::SHADER))
        // Not those that are giving way to others.
        .filter(|entity| app.world.get::<Material>(*entity).unwrap().translucency < 2.0)
        .map(|entity| (app.world.get::<GlobalTransform>(entity).unwrap().translation(), meshes.get(app.world.get::<Mesh3d>(entity).unwrap().0).expect("a mesh that is there")))
        .collect()
}

/// How wide a piece is, without its skirt.
fn wide(mesh: &Mesh) -> f32 {
    mesh.vertices[pieces::corner(&Cut::default(), 64, 64)].position[0]
}

fn over(pieces: &[(Vec3, &Mesh)], place: Vec2) -> usize {
    pieces.iter().filter(|(at, mesh)| place.x >= at.x && place.x < at.x + wide(mesh) && place.y >= at.z && place.y < at.z + wide(mesh)).count()
}

#[test]
fn land_put_down_is_solid_at_once_and_everywhere() {
    let mut app = app();
    app.world.spawn(Land::default());
    app.world.insert_resource(PhysicsWorld::default());
    // Before it has been in the world for as much as a frame.
    let far = high(&app, 7_000.0, -3_000.0);
    let balls = [Vec3::new(0.0, 1.0, 0.0), Vec3::new(7_000.0, far + 1.0, -3_000.0)].map(|at| app.world.spawn((Transform::from_translation(at), RigidBody::dynamic(), Collider::sphere(0.4))));
    for _ in 0..180 {
        app.update();
        for ball in balls {
            let at = app.world.get::<Transform>(ball).unwrap().translation;
            assert!(at.y > high(&app, at.x, at.z) + 0.3, "{at}");
        }
    }
    assert!((app.world.get::<Transform>(balls[0]).unwrap().translation - Vec3::new(0.0, 0.4, 0.0)).length() < 0.02, "level where it was put down");
}

#[test]
fn every_style_keeps_within_what_it_says_and_is_unlike_the_others() {
    let mut profiles: Vec<Vec<f32>> = Vec::new();
    let app = app();
    let shapes = app.world.resource::<LandShapes>().clone();
    assert_eq!(shapes.names().collect::<Vec<_>>(), STYLES);
    for style in STYLES {
        for seed in 0..6 {
            let land = Land { seed: seed * 7 + 1, ..Land::new(style) }.sound();
            let country = land.country(shapes.get(style).unwrap());
            let lie = country.lie;
            let mut dice = Dice::new(seed);
            let (mut low, mut top, mut steepest) = (0.0f32, 0.0f32, 0.0f32);
            let mut there = Vec::new();
            for _ in 0..3000 {
                let place = Vec2::new(dice.between(-1.0, 1.0), dice.between(-1.0, 1.0)) * 6000.0;
                let high = country.height(place);
                assert_eq!(high, country.height(place), "the same every time");
                assert!(high.is_finite() && high <= country.shape.highest(&lie), "{high} at {place} is higher than {style} says");
                (low, top) = (low.min(high), top.max(high));
                steepest = steepest.max((country.height(place + Vec2::X * 2.0) - high).abs() / 2.0);
                let up = Vec3::new(country.height(place - Vec2::X) - country.height(place + Vec2::X), 2.0, country.height(place - Vec2::Y) - country.height(place + Vec2::Y)).normalize();
                let cover = country.cover(Vec3::new(place.x, high, place.y), up);
                assert!((0.0..=1.0).contains(&cover.steep) && (0.0..=1.0).contains(&cover.third));
                there.push(high);
            }
            // It goes up and down about as far as it says it does.
            let range = top - low;
            assert!(range > lie.high * 0.55 && range < lie.high * 2.4 + 32.0, "{style} {seed}: {low} to {top} for {}", lie.high);
            let floor = country.shape.water(&lie).unwrap_or(-lie.high * 1.2 - 3.0) - 60.0;
            assert!(low > floor, "{style} {seed}: {low}");
            println!("{style} {seed}: {low:.1} to {top:.1}, steepest {steepest:.2}");
            for (other, had) in profiles.iter().enumerate() {
                let same = had.iter().zip(&there).filter(|(a, b)| (*a - *b).abs() < 0.05).count();
                assert!(same < 300, "{style} {seed} is much like {other}: {same}");
            }
            profiles.push(there);
        }
    }
}

#[test]
fn whatever_its_settings_none_of_it_is_higher_than_it_says() {
    // A ray that comes from above that begins there, and would miss what stands over it.
    let shapes = LandShapes::default();
    let mut wrong = Vec::new();
    for style in STYLES {
        for high in [0.0, 1.0, 9000.0] {
            for broad in [0.0, 4.0, 3000.0] {
                for rough in [0.0, 4.0, 10.0] {
                    let land = Land { high, broad, rough, clearing: 0.0, seed: 7, ..Land::new(style) }.sound();
                    let country = land.country(shapes.get(style).unwrap());
                    let says = country.shape.highest(&country.lie);
                    let mut dice = Dice::new(1);
                    let top = (0..4000).map(|_| country.height(Vec2::new(dice.between(-1.0, 1.0), dice.between(-1.0, 1.0)) * 6000.0)).fold(f32::MIN, f32::max);
                    if top > says {
                        wrong.push(format!("{style} high {high} broad {broad} rough {rough}: {top} and says {says}"));
                    }
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn round_where_it_was_put_down_it_is_level_and_rises_without_a_step() {
    let mut app = app();
    for style in STYLES {
        for seed in [3, 4] {
            let land = app.world.spawn((Transform::from_xyz(400.0, 12.0, -90.0), Land { clearing: 40.0, seed, ..Land::new(style) }));
            for n in 0..200 {
                let away = Vec2::from_angle(n as f32) * n as f32 * 0.2;
                let here = ground::at(&app.world, Vec2::new(400.0, -90.0) + away * 0.95).unwrap();
                assert!((here.height - 12.0).abs() < 1e-3 && here.water.is_none(), "{style}: {here:?}");
            }
            for n in 0..64 {
                let way = Vec2::from_angle(n as f32 * 0.0982);
                let just = |away: f32| high(&app, 400.0 + way.x * away, -90.0 + way.y * away);
                assert!((just(46.0) - 12.0).abs() < 1.0, "{style} steps up at the edge of the clearing: {}", just(46.0));
            }
            app.world.despawn(land);
        }
    }
    // With none, the middle is as its shape has it.
    app.world.spawn(Land { clearing: 0.0, seed: 5, ..Default::default() });
    assert!((0..20).any(|n| high(&app, n as f32, 0.0).abs() > 0.5));
}

#[test]
fn a_seed_is_other_land_and_the_same_seed_the_same() {
    let mut app = app();
    let mut of = |seed: u32| {
        let land = app.world.spawn(Land { seed, ..Default::default() });
        let heights: Vec<f32> = (0..60).map(|n| high(&app, n as f32 * 41.0 - 900.0, 700.0)).collect();
        app.world.despawn(land);
        heights
    };
    assert_eq!(of(4), of(4));
    let (one, two) = (of(4), of(5));
    assert!(one.iter().zip(&two).filter(|(a, b)| (**a - **b).abs() > 1.0).count() > 45);
}

#[test]
fn what_is_drawn_near_by_is_what_is_stood_on() {
    let mut app = app();
    let land = app.world.spawn((Transform::from_xyz(3.0, -5.0, 8.0), small("hills")));
    let from = Vec3::new(400.0, 60.0, 300.0);
    camera(&mut app, from);
    until_ready(&mut app, land);
    let mut checked = 0;
    for (at, mesh) in drawn(&app).into_iter().filter(|(_, mesh)| wide(mesh) == 128.0) {
        for triangle in mesh.indices.as_chunks::<3>().0.iter().step_by(97) {
            let [a, b, c] = triangle.map(|n| Vec3::from(mesh.vertices[n as usize].position) + at);
            let middle = (a + b + c) / 3.0;
            if over(&[(at, mesh)], Vec2::new(middle.x, middle.z)) == 0 {
                continue;
            }
            let here = ground::at(&app.world, Vec2::new(middle.x, middle.z)).unwrap();
            assert!((here.height - middle.y).abs() < 2e-3, "{} drawn and {} stood on", middle.y, here.height);
            assert!(here.normal.dot((b - a).cross(c - a).normalize()) > 0.9999);
            let hit = app.world.resource::<PhysicsWorld>().raycast(middle + Vec3::Y * 3.0, Vec3::NEG_Y, 10.0, None).unwrap();
            assert!(hit.entity == land && (hit.point.y - middle.y).abs() < 2e-3);
            checked += 1;
        }
    }
    assert!(checked > 800, "{checked}");
}

/// Follows a way at a speed with a camera, and sees that nothing is ever missing.
fn follows(app: &mut App, way: impl Fn(f32) -> Vec3, frames: usize, mut goes_on: impl FnMut(&mut App, usize) -> bool) -> u32 {
    let camera = app.world.storage::<Camera>().unwrap().entities()[0];
    let land = app.world.storage::<Land>().unwrap().entities()[0];
    let mut dice = Dice::new(11);
    let (mut most, mut behind) = (0, 0);
    for frame in 0..frames {
        let at = way(frame as f32 / 60.0);
        app.world.get_mut::<Transform>(camera).unwrap().translation = at;
        if !goes_on(app, frame) {
            break;
        }
        app.update();
        // A quarter of the time there really is between frames, and as much more as pieces take
        // longer to make unoptimized, as the suite is run.
        std::thread::sleep(Duration::from_millis(if cfg!(debug_assertions) { 30 } else { 4 }));
        // With the rest of the suite beside it the threads may be long about something else. Then
        // it stands and waits: what is asked for is there within a dozen frames otherwise.
        let making = |app: &App| app.world.get::<Works>(land).unwrap().layer.pieces.making();
        behind = if making(app) == 0 { 0 } else { behind + 1 };
        if behind > 12 {
            wait(app, "made", |app| making(app) == 0);
            behind = 0;
        }
        let far = app.world.get::<Land>(land).unwrap().far;
        let pieces = drawn(app);
        for _ in 0..25 {
            let place = Vec2::new(at.x, at.z) + Vec2::from_angle(dice.between(0.0, std::f32::consts::TAU)) * dice.unit().sqrt() * far * 0.95;
            assert_eq!(over(&pieces, place), 1, "over {place} on frame {frame}");
        }
        most = most.max(state(app, land).kept);
    }
    most
}

#[test]
fn nothing_is_ever_missing_however_fast_one_goes() {
    for (speed, up) in [(35.0, 3.0), (100.0, 60.0)] {
        let mut app = app();
        let land = app.world.spawn(small("hills"));
        camera(&mut app, Vec3::new(0.0, up, 0.0));
        until_ready(&mut app, land);
        let most = follows(&mut app, |t| Vec3::new(0.6, 0.0, 0.8) * speed * t + Vec3::Y * up, 400, |_, _| true);
        assert!(most < 330, "{most} pieces kept at {speed}");
        let near = drawn(&app).into_iter().filter(|(_, mesh)| wide(mesh) == 128.0).count();
        assert!(near > 0, "fine ground keeps up");
        // Those that give way to others are gone once they have.
        wait(&mut app, "of only those that are drawn", |app| {
            let pieces = state(app, land).pieces as usize;
            (app.world.storage::<Surface>().unwrap().entities().len(), drawn(app).len()) == (pieces, pieces)
        });
    }
}

#[test]
fn other_settings_take_the_place_of_the_old_ones_whole() {
    let mut app = app();
    let land = app.world.spawn(small("hills"));
    camera(&mut app, Vec3::new(500.0, 40.0, 300.0));
    until_ready(&mut app, land);
    let asked = Vec2::new(520.0, 330.0);
    let old = high(&app, asked.x, asked.y);
    let before = state(&app, land);
    let ball = app.world.spawn((Transform::from_xyz(asked.x, old + 1.0, asked.y), RigidBody::dynamic(), Collider::sphere(0.5)));
    app.world.get_mut::<Land>(land).unwrap().style = "plains".into();
    let mut changed = None;
    follows(&mut app, |_| Vec3::new(500.0, 40.0, 300.0), 2000, |app, frame| {
        // What is stood on is what is drawn, all the while.
        let now = high(app, asked.x, asked.y);
        if changed.is_none() && now != old {
            changed = Some((frame, now));
            assert!(state(app, land).ready, "all of it at once");
        }
        let (at, mesh) = drawn(app).into_iter().find(|(at, mesh)| wide(mesh) == 128.0 && over(&[(*at, mesh)], asked) == 1).expect("fine ground under it");
        let (i, j) = (((asked.x - at.x) / 2.0) as usize, ((asked.y - at.z) / 2.0) as usize);
        let nearest = mesh.vertices[pieces::corner(&Cut::default(), i as i32, j as i32)].position[1] + at.y;
        assert!((nearest - now).abs() < 3.0, "{nearest} drawn and {now} stood on, on frame {frame}");
        changed.is_none_or(|(when, _)| frame < when + 60)
    });
    let (frame, now) = changed.expect("it changed");
    assert!(frame > 1, "it is made first");
    assert_eq!(state(&app, land).pieces, before.pieces);
    for _ in 0..240 {
        app.update();
    }
    let rests = app.world.get::<Transform>(ball).unwrap().translation;
    let over = rests.y - high(&app, rests.x, rests.z);
    assert!((0.3..0.8).contains(&over), "the ball is on the new ground, or has climbed out onto it: {rests}, {now}");
    // And none of the old is left behind.
    let kept = state(&app, land).kept as usize;
    assert_eq!(app.world.resource::<Assets<Mesh>>().len(), kept);
}

#[test]
fn a_slider_that_is_pulled_shows_something_and_ends_where_it_was_let_go() {
    let mut app = app();
    let land = app.world.spawn(Land { far: 200.0, ..Default::default() });
    camera(&mut app, Vec3::new(0.0, 4.0, 0.0));
    until_ready(&mut app, land);
    let (mut seen, mut n) = (Vec::new(), 0);
    // However slow the machine is, or busy with the rest of the suite.
    let since = Instant::now();
    while since.elapsed() < Duration::from_secs(300) {
        n += 1;
        app.world.get_mut::<Land>(land).unwrap().high = 20.0 + n as f32 * 0.1;
        app.update();
        std::thread::sleep(Duration::from_millis(5));
        assert!(state(&app, land).pieces > 0);
        let now = high(&app, 300.0, 40.0);
        if seen.last() != Some(&now) {
            seen.push(now);
        }
        if seen.len() > 3 {
            break;
        }
    }
    assert!(seen.len() > 3, "it is seen to change as it is pulled: {}", seen.len());
    app.world.get_mut::<Land>(land).unwrap().high = 419.0;
    until_ready(&mut app, land);
    app.update();
    until_ready(&mut app, land);
    let ends = high(&app, 300.0, 40.0);
    app.world.despawn(land);
    app.world.spawn(Land { far: 200.0, high: 419.0, ..Default::default() });
    assert_eq!(ends, high(&app, 300.0, 40.0));
}

#[test]
fn it_is_made_while_the_game_stands_still() {
    let mut app = app();
    app.init_resource::<crate::live::Live>();
    let land = app.world.spawn(Land { far: 200.0, ..Default::default() });
    camera(&mut app, Vec3::new(0.0, 4.0, 0.0));
    app.world.resource_mut::<crate::live::Live>().paused = true;
    until_ready(&mut app, land);
    let was = high(&app, 300.0, 40.0);
    app.world.get_mut::<Land>(land).unwrap().seed = 9;
    until_ready(&mut app, land);
    assert_ne!(high(&app, 300.0, 40.0), was);
}

#[test]
fn a_scene_keeps_its_settings_and_nothing_else_of_it() {
    let mut app = app();
    let land = app.world.spawn((Transform::from_xyz(10.0, 2.0, 0.0), Name::new("Country"), Land { seed: 8, far: 300.0, ..Land::new("mesas") }));
    camera(&mut app, Vec3::new(0.0, 9.0, 0.0));
    until_ready(&mut app, land);
    let heights = |app: &App| (0..50).map(|n| high(app, n as f32 * 37.0, 90.0)).collect::<Vec<_>>();
    let was = heights(&app);
    let scene = Scene::capture(&app.world, app.world.resource::<TypeRegistry>());
    assert_eq!(scene.entities.len(), 2, "the land and the camera");
    let kept: Vec<&str> = scene.entities.iter().find(|saved| saved.id == land.to_bits()).unwrap().components.iter().map(|(name, _)| name.as_str()).collect();
    assert!(kept.len() == 3 && ["mira.Land", "mira.Transform", "mira.Name"].iter().all(|name| kept.contains(name)), "{kept:?}");

    let mut again = self::app();
    let spawned = again.world.resource_scope(|world, registry: &mut TypeRegistry| scene.spawn(world, registry));
    assert!(spawned.skipped.is_empty(), "{:?}", spawned.skipped);
    assert_eq!(heights(&again), was);
}

#[test]
fn taken_away_it_leaves_nothing() {
    for whole in [true, false] {
        let mut app = app();
        camera(&mut app, Vec3::new(0.0, 9.0, 0.0));
        app.update();
        let there = app.world.entity_count();
        let land = app.world.spawn(small("islands"));
        until_ready(&mut app, land);
        assert!(app.world.entity_count() > there + 10);
        // In the middle of being made over, too.
        app.world.get_mut::<Land>(land).unwrap().style = "dunes".into();
        app.update();
        if whole {
            app.world.despawn(land);
        } else {
            app.world.remove::<Land>(land);
        }
        app.update();
        assert_eq!(app.world.entity_count(), there + usize::from(!whole));
        assert_eq!(app.world.resource::<Assets<Mesh>>().len(), 0);
        assert_eq!(ground::at(&app.world, Vec2::ZERO), None);
        let ball = app.world.spawn((Transform::from_xyz(0.0, 1.0, 0.0), RigidBody::dynamic(), Collider::sphere(0.4)));
        for _ in 0..60 {
            app.update();
        }
        assert!(app.world.get::<Transform>(ball).unwrap().translation.y < -2.0, "it falls");
    }
}

/// A road over a dyke, with a lake beside it.
struct Dyke;

impl LandShape for Dyke {
    fn height(&self, place: Vec2, lie: &Lie) -> f32 {
        lie.high * (1.0 - (place.x.abs() / 10.0).min(1.0))
    }

    fn cover(&self, place: Vec3, _: Vec3, _: &Lie) -> Cover {
        Cover { steep: 0.0, third: if place.x.abs() < 2.0 { 1.0 } else { 0.0 } }
    }

    fn water(&self, _: &Lie) -> Option<f32> {
        Some(1.0)
    }

    fn usual(&self) -> Usual {
        Usual { high: 6.0, third: "rock", ..Default::default() }
    }
}

#[test]
fn a_games_own_shape_is_land_like_any_other() {
    let mut app = app();
    app.add_land("furrows", |place: Vec2, seed: u32| (place.x * 0.4).sin() * 0.5 + seed as f32);
    app.add_land("dyke", Dyke);
    let land = app.world.spawn(Land { seed: 3, clearing: 0.0, far: 200.0, ..Land::new("Furrows") });
    camera(&mut app, Vec3::new(0.0, 9.0, 0.0));
    until_ready(&mut app, land);
    assert!((high(&app, 4.0, 70.0) - (1.6f32.sin() * 0.5 + 3.0)).abs() < 1e-4);
    *app.world.get_mut::<Land>(land).unwrap() = Land { clearing: 0.0, far: 200.0, ..Land::new("dyke") };
    app.update();
    until_ready(&mut app, land);
    let road = ground::at(&app.world, Vec2::new(0.0, 50.0)).unwrap();
    assert!((road.height, road.kind, road.water, road.grass) == (6.0, GroundKind::Rock, None, 0.0), "{road:?}");
    let bank = ground::at(&app.world, Vec2::new(6.0, 50.0)).unwrap();
    assert!(bank.kind == GroundKind::Grass && bank.grass == 1.0 && (bank.height - 2.4).abs() < 1e-3);
    let lake = ground::at(&app.world, Vec2::new(40.0, 50.0)).unwrap();
    assert!(lake.water == Some(1.0) && lake.grass == 0.0);
}

#[test]
fn a_style_there_is_none_of_is_hills() {
    let mut app = app();
    let named = app.world.spawn(Land::new("downs"));
    let one = high(&app, 900.0, 80.0);
    app.world.despawn(named);
    app.world.spawn(Land::default());
    assert_eq!(one, high(&app, 900.0, 80.0));
}

#[test]
fn it_goes_where_its_entity_goes_and_heeds_no_turning() {
    let mut app = app();
    let land = app.world.spawn(Land { far: 200.0, ..Default::default() });
    camera(&mut app, Vec3::new(0.0, 9.0, 0.0));
    until_ready(&mut app, land);
    let was = high(&app, 300.0, 40.0);
    let at = drawn(&app).iter().map(|(at, _)| at.y).fold(0.0, f32::max);
    assert_eq!(at, 0.0);
    *app.world.get_mut::<Transform>(land).unwrap() = Transform::from_xyz(50.0, 7.0, -4.0).with_rotation(Quat::from_rotation_y(1.0)).with_scale(Vec3::splat(3.0));
    app.update();
    assert!((high(&app, 350.0, 36.0) - was - 7.0).abs() < 1e-3);
    app.update();
    assert!(drawn(&app).iter().all(|(at, _)| at.y == 7.0), "what is drawn went along");
    // Under another entity it is where that puts it.
    let shelf = app.world.spawn(Transform::from_xyz(0.0, 100.0, 0.0));
    app.world.insert(land, Parent(shelf));
    app.update();
    assert!((high(&app, 350.0, 36.0) - was - 107.0).abs() < 1e-3);
}

#[test]
fn one_who_is_put_somewhere_else_has_ground_there_to_stand_on_and_soon_to_see() {
    let mut app = app();
    let land = app.world.spawn(small("hills"));
    let camera = camera(&mut app, Vec3::new(0.0, 9.0, 0.0));
    until_ready(&mut app, land);
    let to = Vec2::new(-9_000.0, 4_000.0);
    let up = high(&app, to.x, to.y);
    let ball = app.world.spawn((Transform::from_xyz(to.x, up + 0.5, to.y), RigidBody::dynamic(), Collider::sphere(0.5)));
    app.world.get_mut::<Transform>(camera).unwrap().translation = Vec3::new(to.x, up + 2.0, to.y);
    // By the clock and not by frames: a busy machine makes as many frames and less land in one.
    let since = Instant::now();
    loop {
        app.update();
        let at = app.world.get::<Transform>(ball).unwrap().translation;
        assert!(at.y > high(&app, at.x, at.z) + 0.3);
        if over(&drawn(&app), to) == 1 {
            break;
        }
        assert!(since.elapsed() < Duration::from_secs(300), "nothing to see");
        std::thread::sleep(Duration::from_millis(4));
    }
}

#[test]
fn a_ball_a_car_and_a_walker_keep_to_it_for_a_minute() {
    for style in ["hills", "mountains", "dunes"] {
        let mut app = app();
        app.world.spawn(Land { rough: 0.6, high: if style == "mountains" { 200.0 } else { 0.0 }, ..Land::new(style) });
        let ball = app.world.spawn((Transform::from_xyz(-6.0, 1.0, 0.0), RigidBody::dynamic().with_velocity(Vec3::new(-20.0, 0.0, 9.0)), Collider::sphere(0.5)));
        let car = app.world.spawn((Transform::from_xyz(0.0, 0.7, 0.0), Vehicle { steadiness: 1.0, ..Vehicle::car() }));
        let walker = app.world.spawn((Transform::from_xyz(6.0, 0.95, 0.0), CharacterController::new(1.8, 0.35)));
        let (mut fastest, mut grounded, mut wheels) = (0.0f32, 0, 0);
        for step in 0..3600 {
            let turn = (step as f32 / 240.0).sin() * 0.12;
            *app.world.get_mut::<VehicleControls>(car).unwrap() = VehicleControls { throttle: 1.0, steer: turn, ..Default::default() };
            app.world.get_mut::<CharacterController>(walker).unwrap().desired_velocity = Vec3::new(6.0, 0.0, 6.0);
            app.update();
            for (who, least) in [(ball, 0.3), (car, 0.15), (walker, 0.7)] {
                let at = app.world.get::<Transform>(who).unwrap().translation;
                assert!(at.is_finite() && at.y > high(&app, at.x, at.z) + least, "{who:?} is in the ground of {style} at {at}, step {step}: {}", high(&app, at.x, at.z));
            }
            fastest = fastest.max(app.world.get::<RigidBody>(car).unwrap().linear_velocity.length());
            let feet = app.world.get::<Transform>(walker).unwrap().translation;
            grounded += u32::from(feet.y - 0.9 < high(&app, feet.x, feet.z) + 0.15);
            wheels += app.world.get::<VehicleState>(car).unwrap().wheels.iter().filter(|wheel| wheel.touching).count();
        }
        let went = |who: Entity| app.world.get::<Transform>(who).unwrap().translation.length();
        println!("{style}: the car went {:.0} m, {fastest:.0} m/s at the most, {wheels} of 14400 wheels on the ground; the walker {:.0} m, {grounded} of 3600 steps on it", went(car), went(walker));
        assert!(went(car) > 250.0 && went(walker) > 200.0 && grounded > 3000, "{} {} {grounded}", went(car), went(walker));
    }
}

#[test]
fn a_car_feels_what_the_ground_is() {
    let mut app = app();
    let grip = |app: &mut App, ground: &str, own: Option<Footing>| {
        let land = app.world.spawn(Land { clearing: 400.0, level_ground: ground.into(), ..Default::default() });
        if let Some(own) = own {
            app.world.insert(land, own);
        }
        let car = app.world.spawn((Transform::from_xyz(0.0, 0.7, 0.0), Vehicle::car()));
        for _ in 0..240 {
            *app.world.get_mut::<VehicleControls>(car).unwrap() = VehicleControls { throttle: 1.0, ..Default::default() };
            app.update();
        }
        let went = app.world.get::<Transform>(car).unwrap().translation.length();
        app.world.despawn(car);
        app.world.despawn(land);
        went
    };
    let (rock, ice, iced) = (grip(&mut app, "rock", None), grip(&mut app, "ice", None), grip(&mut app, "rock", Some(Footing::ice())));
    assert!(rock > ice * 2.0, "{rock} m on rock, {ice} m on ice");
    assert!((iced - ice).abs() < 1.0, "what its entity says goes before what it is: {iced} {ice}");
}

#[test]
fn it_is_kept_round_whatever_asks_and_not_round_a_camera_that_is_off() {
    let mut app = app();
    let land = app.world.spawn(Land { far: 200.0, ..Default::default() });
    app.world.spawn((Transform::from_xyz(4000.0, 5.0, 0.0), Camera { active: false, ..Default::default() }));
    for _ in 0..30 {
        app.update();
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(drawn(&app).is_empty() && !state(&app, land).ready);
    app.world.spawn((Transform::from_xyz(-3000.0, 5.0, 50.0), LandViewer));
    until_ready(&mut app, land);
    let pieces = drawn(&app);
    assert_eq!((over(&pieces, Vec2::new(-3000.0, 50.0)), over(&pieces, Vec2::new(4000.0, 0.0))), (1, 0));
}

#[test]
fn it_is_put_down_by_its_name() {
    let mut app = app();
    let land = crate::feature::place(&mut app.world, "land", Vec3::new(1.0, 2.0, 3.0)).unwrap();
    assert!(app.world.has::<Land>(land) && high(&app, 1.0, 3.0) == 2.0);
}

#[test]
fn settings_past_reason_are_brought_within_it() {
    let mut app = app();
    for wild in [
        Land { high: f32::NAN, broad: f32::INFINITY, rough: -3.0, clearing: f32::NAN, far: f32::INFINITY, squares: 0.0, detail: f32::NAN, ..Default::default() },
        Land { high: -5.0, broad: 1e-9, rough: 1e9, clearing: -1.0, far: 0.0, squares: 1e9, detail: 1e9, ..Default::default() },
    ] {
        let land = app.world.spawn((Transform::from_xyz(f32::NAN, 0.0, 0.0), wild));
        app.update();
        assert!(high(&app, 100.0, 100.0).is_finite());
        app.world.despawn(land);
    }
}

/// A slope that goes down along X and then as far up again, over and over.
fn ramps(place: Vec2, _: u32) -> f32 {
    ((place.x / 40.0 + 0.5).rem_euclid(2.0) - 1.0).abs() * 18.0
}

#[test]
fn one_who_walks_or_runs_is_on_the_ground_up_down_and_across() {
    use crate::physics::walker::{Walker, WalkerControls, WalkerState};
    for (style, way) in [("ramps", Vec3::X), ("ramps", Vec3::NEG_X), ("ramps", Vec3::Z), ("hills", Vec3::X), ("hills", Vec3::Z), ("dunes", Vec3::new(0.86, 0.0, 0.51))] {
        for speed in [1.4, 5.0] {
            let mut app = app();
            app.add_land("ramps", ramps);
            app.world.spawn(Land { clearing: 0.0, ..Land::new(style) });
            let on = |app: &App, x: f32, z: f32, lift: f32| Vec3::new(x, high(app, x, z) + lift, z);
            let at = [on(&app, 3.0, 3.0, 0.95), on(&app, 3.0, 9.0, 0.95)];
            let plain = app.world.spawn((Transform::from_translation(at[0]), CharacterController::new(1.8, 0.35)));
            let person = app.world.spawn((Transform::from_translation(at[1]), Walker::default()));
            for _ in 0..30 {
                app.update();
            }
            let (mut off, mut furthest) = ([0; 3], 0.0f32);
            let steps = 1200;
            for _ in 0..steps {
                app.world.get_mut::<CharacterController>(plain).unwrap().desired_velocity = way * speed;
                *app.world.get_mut::<WalkerControls>(person).unwrap() = WalkerControls { direction: way, speed, ..Default::default() };
                app.update();
                off[0] += u32::from(!app.world.get::<CharacterController>(plain).unwrap().grounded);
                off[1] += u32::from(!app.world.get::<CharacterController>(person).unwrap().grounded);
                let state = app.world.get::<WalkerState>(person).unwrap();
                off[2] += u32::from(!state.afoot);
                for foot in [&state.left, &state.right] {
                    if foot.down && foot.falls > 0 {
                        furthest = furthest.max((foot.at.y - high(&app, foot.at.x, foot.at.z)).abs());
                    }
                }
            }
            let went = [plain, person].map(|who| app.world.get::<Transform>(who).unwrap().translation.distance(at[usize::from(who == person)]));
            println!("{style} {way} at {speed}: off the ground {off:?} of {steps} steps, a foot {furthest} m from it, went {went:?}");
            assert!(off.iter().all(|off| *off <= steps / 200), "{style} {way} at {speed}: off the ground {off:?} of {steps} steps");
            assert!(furthest < 0.06, "{style} {way} at {speed}: a foot is set down {furthest} m from the ground");
            assert!(went.iter().all(|went| *went > speed * 20.0 * 0.4), "{went:?}");
        }
    }
}

#[test]
fn one_who_stands_on_a_hill_stays_where_they_are() {
    use crate::physics::walker::Walker;
    let mut app = app();
    app.add_land("ramps", ramps);
    app.world.spawn(Land { clearing: 0.0, ..Land::new("ramps") });
    let at = |x: f32, z: f32| Vec3::new(x, ramps(Vec2::new(x, z), 0) + 1.0, z);
    // On a slope, and at the bottom of two.
    let mut stand = |x: f32| [app.world.spawn((Transform::from_translation(at(x, 0.0)), CharacterController::new(1.8, 0.35))), app.world.spawn((Transform::from_translation(at(x, 5.0)), Walker::default()))];
    let all = [stand(5.0), stand(20.0)].concat();
    for _ in 0..60 {
        app.update();
    }
    let place = |app: &App| all.iter().map(|who| app.world.get::<Transform>(*who).unwrap().translation).collect::<Vec<_>>();
    let was = place(&app);
    for _ in 0..1200 {
        app.update();
        let on: Vec<bool> = all.iter().map(|who| app.world.get::<CharacterController>(*who).unwrap().grounded).collect();
        assert!(on == [true; 4], "{on:?} at {:?}", place(&app));
    }
    let crept: Vec<f32> = was.iter().zip(place(&app)).map(|(was, now)| was.distance(now)).collect();
    assert!(crept.iter().all(|crept| *crept < 0.05), "in twenty seconds they crept {crept:?} m");
}

#[test]
fn a_shape_added_or_changed_after_land_was_made_of_it_is_taken_up() {
    let mut app = app();
    // As in a scene that is loaded before the game has added what it is made of.
    let land = app.world.spawn(Land { clearing: 0.0, ..Land::new("shelf") });
    app.update();
    app.add_land("shelf", |_: Vec2, _: u32| 7.0);
    app.update();
    assert_eq!(high(&app, 50.0, 20.0), 7.0);
    app.add_land("shelf", |_: Vec2, _: u32| 9.0);
    app.update();
    assert_eq!(high(&app, 50.0, 20.0), 9.0);
    // Others added are nothing to it.
    let was = app.world.get::<Works>(land).unwrap().layer.field.clone();
    app.add_land("other", |_: Vec2, _: u32| 1.0);
    app.update();
    assert!(Arc::ptr_eq(&was, &app.world.get::<Works>(land).unwrap().layer.field));
}

#[test]
fn nothing_is_missing_while_its_pieces_become_of_another_size() {
    for change in [Land { squares: 1.3, far: 350.0, ..small("hills") }, Land { squares: 3.0, far: 350.0, ..small("hills") }, Land { far: 210.0, ..small("hills") }, Land { far: 350.0, detail: 1.6, ..small("hills") }] {
        let mut app = app();
        let land = app.world.spawn(Land { far: 350.0, ..small("hills") });
        let eye = Vec3::new(500.0, 40.0, 300.0);
        camera(&mut app, eye);
        until_ready(&mut app, land);
        *app.world.get_mut::<Land>(land).unwrap() = change.clone();
        let mut dice = Dice::new(3);
        let (mut after, since) = (0, Instant::now());
        while since.elapsed() < Duration::from_secs(300) {
            app.update();
            std::thread::sleep(Duration::from_millis(3));
            let pieces = drawn(&app);
            for _ in 0..25 {
                let place = Vec2::new(eye.x, eye.z) + Vec2::from_angle(dice.between(0.0, std::f32::consts::TAU)) * dice.unit().sqrt() * 200.0;
                // While one fades into another both are there, and the points of each are shared out.
                assert!(over(&pieces, place) == 1, "{} over {place}, {after} frames after it changed to {change:?}", over(&pieces, place));
            }
            // Nor do they begin as nothing, with none that goes beneath them.
            let all = app.world.storage::<Surface>().unwrap().entities().to_vec();
            let faint = all.iter().filter(|entity| (0.0001..0.5).contains(&app.world.get::<Material>(**entity).unwrap().translucency)).count();
            let going = all.iter().filter(|entity| app.world.get::<Material>(**entity).unwrap().translucency >= 2.0).count();
            assert!(faint == 0 || going > 0, "{faint} pieces come from nothing, {after} frames after");
            after += usize::from(app.world.get::<Works>(land).unwrap().next.is_none());
            if after > 30 {
                break;
            }
        }
        assert!(after > 30, "it was never changed to {change:?}");
    }
}

#[test]
fn settings_changed_with_nobody_looking_are_heeded_too() {
    let mut app = app();
    let land = app.world.spawn(Land { far: 200.0, ..Default::default() });
    let camera = camera(&mut app, Vec3::new(0.0, 4.0, 0.0));
    until_ready(&mut app, land);
    let was = high(&app, 300.0, 40.0);
    app.world.despawn(camera);
    app.world.get_mut::<Land>(land).unwrap().seed = 5;
    let since = Instant::now();
    while high(&app, 300.0, 40.0) == was {
        assert!(since.elapsed() < Duration::from_secs(300), "it is as it was");
        app.update();
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn what_is_flung_out_of_all_reason_harms_nothing() {
    let mut app = app();
    let land = app.world.spawn(Land { far: 200.0, ..Default::default() });
    for at in [Vec3::new(1e6, 5.0, -2e6), Vec3::new(3e9, 5.0, 0.0), Vec3::new(-8e9, 5.0, 8e9), Vec3::new(1e12, 0.0, 0.0), Vec3::new(1e30, 1e30, -1e30)] {
        app.world.spawn((Transform::from_translation(at), RigidBody::dynamic(), Collider::sphere(0.5)));
        app.world.spawn((Transform::from_translation(at), RigidBody::dynamic(), Collider::cuboid(Vec3::ONE)));
        app.world.spawn((Transform::from_translation(at), CharacterController::new(1.8, 0.35)));
        app.world.spawn((Transform::from_translation(at + Vec3::Y * 3.0), LandViewer));
        assert!(high(&app, at.x, at.z).is_finite());
        for _ in 0..3 {
            app.update();
        }
    }
    assert!(app.world.has::<Works>(land));
}

#[test]
fn a_ray_without_an_end_ends() {
    let mut app = app();
    app.world.spawn(Land { clearing: 1000.0, ..Land::new("plains") });
    app.add_land("open", |_: Vec2, _: u32| 0.0);
    app.world.spawn((Transform::from_xyz(0.0, -50.0, 0.0), Land::new("open")));
    app.update();
    app.update();
    let physics = app.world.resource::<PhysicsWorld>();
    for far in [1e7, f32::MAX, f32::INFINITY] {
        for way in [Vec3::X, Vec3::new(1.0, 0.0001, 0.3), Vec3::new(1.0, 1e-9, 1e-9), Vec3::Y] {
            let since = Instant::now();
            // Whether it meets anything is as it may be; that it is told is not.
            let hit = physics.raycast(Vec3::new(0.0, 12.0, 0.0), way, far, None);
            println!("{way} to {far}: {:?} in {:.0?}", hit.map(|hit| hit.distance), since.elapsed());
            assert!(since.elapsed() < Duration::from_secs(4), "{way} to {far} took {:?}", since.elapsed());
        }
    }
}

/// The same with pictures to be made and somewhere to keep them.
fn app_with_pictures() -> App {
    let mut app = app();
    app.init_resource::<Assets<crate::render::Image>>().init_resource::<crate::asset_server::AssetServer>();
    // So that their colours can be read back.
    app.world.resource_mut::<crate::asset_server::AssetServer>().compress = false;
    app
}

/// One colour all over, and no more to make than there has to be.
fn all_of(red: f32) -> impl Fn(u32, u32) -> crate::render::surfaces::Maps + Send + Sync + 'static {
    use crate::render::surfaces::{Maps, Texel};
    move |_, _| Maps::make(16, 1.0, 0.01, |_| Texel { color: Vec3::new(red, 0.0, 0.0), height: 0.5, rough: 0.8, metal: 0.0 })
}

/// How red the pictures are that the pieces drawn have for their level ground.
fn redness(app: &App) -> Vec<u8> {
    let images = app.world.resource::<Assets<crate::render::Image>>();
    let mut all: Vec<u8> = app.world.storage::<Surface>().unwrap().entities().iter().map(|piece| images.get(app.world.get::<Material>(*piece).unwrap().base_color_texture.unwrap()).expect("a picture that is there").data[0]).collect();
    all.dedup();
    all
}

fn wait(app: &mut App, what: &str, mut done: impl FnMut(&App) -> bool) {
    // As patient as the whole suite, run at once on a slow machine, needs.
    let since = Instant::now();
    while since.elapsed() < Duration::from_secs(300) {
        app.update();
        if done(app) {
            return;
        }
        std::thread::sleep(Duration::from_millis(3));
    }
    panic!("never {what}");
}

#[test]
fn a_recipe_added_or_changed_after_land_was_made_of_it_is_taken_up() {
    let mut app = app_with_pictures();
    for name in ["rock", "soil"] {
        app.add_surface(name, all_of(0.2));
    }
    app.add_surface("moss", all_of(0.1));
    let land = app.world.spawn(Land { far: 200.0, level_ground: "moss".into(), ..Default::default() });
    camera(&mut app, Vec3::new(0.0, 4.0, 0.0));
    until_ready(&mut app, land);
    let was = redness(&app);
    app.add_surface("moss", all_of(0.9));
    wait(&mut app, "made of the new", |app| {
        assert!(!drawn(app).is_empty(), "it is seen all the while");
        redness(app)[0] > was[0]
    });
    assert_eq!(redness(&app).len(), 1);
    // And one that there was none of when it was asked for.
    app.world.get_mut::<Land>(land).unwrap().level_ground = "lichen".into();
    app.update();
    until_ready(&mut app, land);
    let was = redness(&app);
    app.add_surface("lichen", all_of(0.4));
    wait(&mut app, "made of lichen", |app| redness(app) != was);
    assert_eq!(app.world.resource::<Assets<crate::render::Image>>().len(), 4, "none of the old are kept");
    app.world.despawn(land);
    app.update();
    assert_eq!(app.world.resource::<Assets<crate::render::Image>>().len(), 0);
}

#[test]
fn land_whose_recipe_or_surface_is_wrong_can_still_be_seen() {
    struct Wrong;
    impl LandShape for Wrong {
        fn height(&self, _: Vec2, _: &Lie) -> f32 {
            2.0
        }
        fn usual(&self) -> Usual {
            Usual { level: "gras", steep: "", third: "soli", ..Default::default() }
        }
    }
    let mut app = app_with_pictures();
    app.add_land("wrong", Wrong);
    app.add_surface("broken", |_, _| panic!("as a game's own may"));
    camera(&mut app, Vec3::new(0.0, 4.0, 0.0));
    for land in [Land { far: 200.0, ..Land::new("wrong") }, Land { far: 200.0, level_ground: "broken".into(), ..Default::default() }] {
        let land = app.world.spawn(land);
        wait(&mut app, "seen", |app| state(app, land).ready && !drawn(app).is_empty());
        assert!(app.world.get::<Works>(land).unwrap().look.is_some());
        // Nor is what it is changed to waited for in vain.
        app.world.get_mut::<Land>(land).unwrap().steep_ground = "broken".into();
        app.world.get_mut::<Land>(land).unwrap().seed = 2;
        app.update();
        wait(&mut app, "changed", |app| state(app, land).ready);
        app.world.despawn(land);
    }
}

#[test]
fn what_is_put_down_on_land_stands_on_it_and_not_in_a_hill() {
    let mut app = app();
    app.world.spawn(Land { seed: 3, ..Default::default() });
    let (mut hills, mut far) = (0, 0.0f32);
    for n in 0..12 {
        let place = Vec2::from_angle(n as f32) * 700.0;
        let ground = high(&app, place.x, place.y);
        // As a script or an agent does, who knows no better than that the ground is about nought.
        for name in ["Car", "Person"] {
            let thing = crate::feature::place(&mut app.world, name, Vec3::new(place.x, 0.0, place.y)).unwrap();
            let at = app.world.get::<Transform>(thing).unwrap().translation;
            assert!(at.y > ground, "a {name} is put {} m in the ground", ground - at.y);
            if ground < -1.0 {
                assert!(at.y < 2.0, "nor is it moved from where it was asked for over the ground");
            } else {
                hills += 1;
                for _ in 0..60 {
                    app.update();
                    let at = app.world.get::<Transform>(thing).unwrap().translation;
                    far = far.max(at.y - high(&app, at.x, at.z));
                    assert!(at.y > high(&app, at.x, at.z) + 0.1, "{name}: {at}");
                }
            }
            app.world.despawn(thing);
        }
    }
    assert!(hills > 6 && far < 2.6, "{hills} on hills, {far} m over them at the most");
}

#[test]
fn what_is_put_down_in_the_moment_land_was_set_stands_on_it_as_it_was_set() {
    // As a script does when it begins: the land, its settings, and what is on it.
    let mut app = app();
    camera(&mut app, Vec3::Y * 5.0);
    let land = crate::feature::place(&mut app.world, "Land", Vec3::ZERO).unwrap();
    *app.world.get_mut::<Land>(land).unwrap() = Land { seed: 9, far: 200.0, ..Land::new("mesas") };
    app.world.get_mut::<Transform>(land).unwrap().translation.y = 30.0;
    let person = crate::feature::place(&mut app.world, "Person", Vec3::new(800.0, 0.0, 300.0)).unwrap();
    let feet = app.world.get::<Transform>(person).unwrap().translation.y - 0.9;
    app.update();
    assert!((feet - high(&app, 800.0, 300.0)).abs() < 0.05, "put at {feet} where the ground is at {}", high(&app, 800.0, 300.0));
}

#[test]
fn a_car_put_down_on_a_hillside_stands_there_on_its_wheels() {
    let mut app = app();
    app.world.spawn(Land { seed: 3, ..Default::default() });
    app.update();
    let mut fallen = Vec::new();
    let all = (0..60).map(|n| Vec2::from_angle(n as f32) * (300.0 + 30.0 * n as f32)).chain([Vec2::new(7992.05, 3995.61)]);
    for (n, place) in all.enumerate() {
        let here = ground::at(&app.world, place).unwrap();
        // Steeper than that it would not stay however it was put there.
        if here.normal.y < 0.8 {
            continue;
        }
        let ground = crate::transform::Transform { rotation: Quat::from_rotation_y(n as f32), ..Transform::from_xyz(place.x, -1000.0, place.y) };
        let car = crate::feature::place_turned(&mut app.world, "Car", ground).unwrap();
        let facing = app.world.get::<Transform>(car).unwrap().rotation * Vec3::NEG_Z;
        assert!(Vec2::new(facing.x, facing.z).normalize().dot(Vec2::new(-(n as f32).sin(), -(n as f32).cos())) > 0.9, "it faces the way it was asked to");
        let (mut leans, mut hops) = (0.0f32, 0.0f32);
        for _ in 0..60 {
            app.update();
            let now = *app.world.get::<Transform>(car).unwrap();
            let there = ground::at(&app.world, Vec2::new(now.translation.x, now.translation.z)).unwrap();
            leans = leans.max((now.rotation * Vec3::Y).angle_between(here.normal).to_degrees());
            hops = hops.max(now.translation.y - there.height);
        }
        if leans > 25.0 || hops > 1.4 {
            fallen.push(format!("{n}, on a slope of {:.0} degrees: {leans:.0} from it and {hops:.1} m over it", here.normal.angle_between(Vec3::Y).to_degrees()));
        }
        app.world.despawn(car);
    }
    assert!(fallen.is_empty(), "{fallen:#?}");
}

#[test]
fn what_is_left_on_a_hill_comes_to_rest_and_stays_there() {
    let mut app = app();
    app.add_land("ramps", |place: Vec2, seed: u32| ramps(place, seed) * 0.5);
    let land = app.world.spawn(Land { clearing: 0.0, ..Land::new("ramps") });
    // At 13 degrees: on a slope, over a crest and in a trough, and on the edges of squares and blocks.
    let mut all = Vec::new();
    for x in [5.0, 32.0, 20.0, 60.0] {
        let at = |z: f32, up: f32| Transform::from_xyz(x, ramps(Vec2::new(x, z), 0) * 0.5 + up, z);
        all.push(("box", app.world.spawn((at(0.0, 0.8), RigidBody::dynamic(), Collider::cuboid(Vec3::new(0.5, 0.4, 0.6))))));
        all.push(("car", app.world.spawn((at(8.0, 0.9), Vehicle::car()))));
        // A stack of three.
        for n in 0..3 {
            all.push(("box in a stack", app.world.spawn((at(16.0, 0.7 + 0.85 * n as f32), RigidBody::dynamic(), Collider::cuboid(Vec3::splat(0.4))))));
        }
    }
    for _ in 0..600 {
        app.update();
    }
    let place = |app: &App| all.iter().map(|(_, who)| app.world.get::<Transform>(*who).unwrap().translation).collect::<Vec<_>>();
    let was = place(&app);
    for _ in 0..1800 {
        app.update();
    }
    for ((what, who), (was, now)) in all.iter().zip(was.iter().zip(place(&app))) {
        println!("{what} from {was} went {} asleep {}", was.distance(now), app.world.get::<RigidBody>(*who).unwrap().is_sleeping());
    }
    for ((what, who), (was, now)) in all.iter().zip(was.iter().zip(place(&app))) {
        assert!(was.distance(now) < 0.02 && app.world.get::<RigidBody>(*who).unwrap().is_sleeping(), "the {what} at {was} went {} m in half a minute", was.distance(now));
    }
    // Ground that goes from under them is felt by all of them.
    app.add_land("ramps", |place: Vec2, seed: u32| ramps(place, seed) * 0.5 - 3.0);
    for _ in 0..240 {
        app.update();
    }
    for ((what, _), (was, now)) in all.iter().zip(was.iter().zip(place(&app))) {
        assert!((was.y - now.y - 3.0).abs() < 0.5, "the {what} was at {was} and is at {now}");
    }
    app.world.despawn(land);
}

#[test]
fn two_lands_are_each_their_own() {
    let mut app = app();
    app.add_land("low", |_: Vec2, _: u32| 1.0);
    app.add_land("high", |place: Vec2, _: u32| if place.x > 0.0 { 5.0 } else { -5.0 });
    let (low, up) = (app.world.spawn(Land { clearing: 0.0, far: 200.0, ..Land::new("low") }), app.world.spawn(Land { clearing: 0.0, far: 200.0, ..Land::new("high") }));
    camera(&mut app, Vec3::new(0.0, 8.0, 0.0));
    until_ready(&mut app, low);
    until_ready(&mut app, up);
    assert_eq!((high(&app, 50.0, 0.0), high(&app, -50.0, 0.0)), (5.0, 1.0), "the higher of the two is stood on");
    let balls = [50.0, -50.0].map(|x| app.world.spawn((Transform::from_xyz(x, 7.0, 0.0), RigidBody::dynamic(), Collider::sphere(0.5))));
    for _ in 0..240 {
        app.update();
    }
    let rests = |app: &App| balls.map(|ball| app.world.get::<Transform>(ball).unwrap().translation.y);
    assert!((rests(&app)[0] - 5.5).abs() < 0.05 && (rests(&app)[1] - 1.5).abs() < 0.05, "{:?}", rests(&app));
    let pieces = state(&app, low).pieces;
    app.world.despawn(up);
    for _ in 0..240 {
        app.update();
    }
    assert!((rests(&app)[0] - 1.5).abs() < 0.05, "what stood on the one that went is on the other: {:?}", rests(&app));
    assert_eq!((state(&app, low).pieces, drawn(&app).len() as u32), (pieces, pieces));
}

#[test]
fn taken_off_and_put_back_and_stepped_back_over_it_is_as_it_was() {
    use crate::live::History;
    let mut app = app();
    app.init_resource::<crate::live::Live>().init_resource::<History>();
    let land = app.world.spawn((Transform::from_xyz(0.0, 3.0, 0.0), Land { seed: 5, far: 200.0, ..Default::default() }));
    camera(&mut app, Vec3::new(0.0, 9.0, 0.0));
    until_ready(&mut app, land);
    // Coarser pieces that came first may still be giving way to finer ones.
    wait(&mut app, "all of it up", |app| app.world.storage::<Mesh3d>().unwrap().entities().len() as u32 == state(app, land).pieces);
    let (was, there) = (high(&app, 300.0, 40.0), app.world.entity_count());
    let whole = |app: &App| (high(app, 300.0, 40.0), app.world.entity_count(), app.world.resource::<Assets<Mesh>>().len() as u32 == state(app, app.world.storage::<Land>().unwrap().entities()[0]).kept);
    History::snapshot(&mut app.world);
    let frame = app.world.resource::<Time>().frame_count();
    // Changed since, taken off since, and gone since.
    for how in 0..3 {
        let land = app.world.storage::<Land>().unwrap().entities()[0];
        match how {
            0 => app.world.get_mut::<Land>(land).unwrap().style = "dunes".into(),
            1 => drop(app.world.remove::<Land>(land)),
            _ => drop(app.world.despawn(land)),
        }
        app.update();
        app.update();
        History::rewind_to(&mut app.world, frame).expect("a moment to go back to");
        let land = app.world.storage::<Land>().unwrap().entities()[0];
        app.update();
        until_ready(&mut app, land);
        wait(&mut app, "whole", |app| app.world.entity_count() == there);
        assert_eq!(whole(&app), (was, there, true), "{how}");
    }
}

/// How far, on a picture 1080 points high that takes in 60 degrees, the ground jumps where a
/// piece is swapped for finer ones: `cargo test --release --lib land_jumps -- --ignored --nocapture`.
#[test]
#[ignore = "a measurement"]
fn land_jumps() {
    let shapes = LandShapes::default();
    for style in STYLES {
        for detail in [1.0, 1.5, 2.0] {
            let land = Land { detail, ..Land::new(style) }.sound();
            let (country, cut) = (land.country(shapes.get(style).unwrap()), Cut::out_to(land.far, land.squares, land.detail));
            let mut dice = Dice::new(5);
            let mut told = Vec::new();
            for level in 1..cut.levels() {
                let (step, away) = (cut.step * (1 << level) as f32, cut.nearer_than[level as usize]);
                let mut jumps: Vec<f32> = (0..4000)
                    .map(|_| {
                        let at = (Vec2::new(dice.between(-9000.0, 9000.0), dice.between(-9000.0, 9000.0)) / step).floor() * step;
                        // The middle of a square's side, where the finer one has a corner and the
                        // coarser one a straight line.
                        let between = (country.height(at) + country.height(at + Vec2::X * step)) * 0.5;
                        (country.height(at + Vec2::X * step * 0.5) - between).abs() / away * 935.0
                    })
                    .collect();
                jumps.sort_by(f32::total_cmp);
                told.push(format!("{away:.0} m: {:.1} {:.1}", jumps[2000], jumps[3800]));
            }
            println!("{style} at {detail}: {}", told.join(", "));
        }
    }
}

/// What it costs: `cargo test --release --lib land_costs -- --ignored --nocapture`.
#[test]
#[ignore = "a measurement"]
fn land_costs() {
    for style in STYLES {
        let mut app = app();
        let land = app.world.spawn(Land::new(style));
        camera(&mut app, Vec3::new(0.0, 3.0, 0.0));
        let since = std::time::Instant::now();
        until_ready(&mut app, land);
        let (first, whole) = (state(&app, land), since.elapsed());
        let camera = app.world.storage::<Camera>().unwrap().entities()[0];
        let (mut works, mut frames) = (Vec::new(), 0);
        for frame in 0..60 * 20 {
            app.world.get_mut::<Transform>(camera).unwrap().translation = Vec3::new(0.6, 0.0, 0.8) * 35.0 * frame as f32 / 60.0 + Vec3::Y * 40.0;
            let since = std::time::Instant::now();
            follow(&mut app.world);
            works.push(since.elapsed().as_secs_f64() * 1000.0);
            app.update();
            frames += 1;
            std::thread::sleep(Duration::from_millis(14));
        }
        works.sort_by(f64::total_cmp);
        let last = state(&app, land);
        // Those that a view along +Z, 60 degrees high and 91 wide, has any of.
        let eye = app.world.get::<Transform>(camera).unwrap().translation;
        let (mut seen, mut triangles, mut casting) = (0, 0, 0);
        for (at, mesh) in drawn(&app) {
            let half = wide(mesh) * 0.5;
            let to = at + Vec3::new(half, 0.0, half) - eye;
            let within = [Vec2::new(0.0, 1.0), Vec2::from_angle(45.5f32.to_radians()), Vec2::from_angle(134.5f32.to_radians())].iter().all(|way| way.dot(Vec2::new(to.x, to.z)) > -half * 1.42);
            casting += usize::from(half <= 128.0);
            if within {
                (seen, triangles) = (seen + 1, triangles + mesh.indices.len() / 3);
            }
        }
        println!("  in sight of one who looks one way: {seen} pieces, {triangles} triangles; {casting} pieces cast shadows");
        println!(
            "{style}: whole after {whole:.0?}, {} pieces drawn of {} triangles; a piece {:.1} ms on its thread, {:.1} at most; at 35 m/s a frame's part {:.3} ms, {:.3} at most of {frames}, and {:.1} pieces made a second, {} kept",
            first.pieces, first.triangles, last.piece_millis, last.longest_millis, works[frames / 2], works[frames - 1], (last.made - first.made) as f32 / 20.0, last.kept
        );
    }
}
