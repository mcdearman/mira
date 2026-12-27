use std::time::{Duration, Instant};

use glam::{IVec2, Mat4, Quat, Vec4};

use super::{
    blade::{blade, part, wider, BLADES, PATCH},
    soil::STEP,
    *,
};
use crate::{
    ground::{Ground, GroundKind, Here},
    land::Land,
    noise::Dice,
    physics::{things::LOOK, Collider, PhysicsPlugin, RigidBody, TriMesh},
    reflect::{json, Scene, TypeRegistry},
    render::{Gpu, Material, Mesh},
    time::TimePlugin,
    transform::{Name, Parent, TransformPlugin},
};

/// The physics, with nothing to draw with.
fn app() -> App {
    let mut app = App::new();
    app.add_plugins(TimePlugin).add_plugins(TransformPlugin).add_plugins(PhysicsPlugin);
    app.world.resource_mut::<Time>().set_fixed_step(Some(Duration::from_secs_f64(1.0 / 60.0)));
    app
}

fn camera(app: &mut App, at: Vec3) -> Entity {
    app.world.spawn((Transform::from_translation(at), Camera::default()))
}

fn state(app: &App, grass: Entity) -> GrassState {
    app.world.get::<GrassState>(grass).expect("its state").clone()
}

/// Until what is wanted is so, for no longer than half a minute.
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

fn until_ready(app: &mut App, grass: Entity) {
    app.update();
    until(app, "ready", |app| state(app, grass).ready);
}

/// The grass there is at a place, by the map a camera's picture would be drawn from: how high the
/// ground is as the card finds it, and how thick it grows at the nearest sample.
fn on_card(app: &App, grass: Entity, place: Vec2) -> Option<(f32, f32)> {
    of_card(&app.world, grass, place)
}

fn of_card(world: &World, grass: Entity, place: Vec2) -> Option<(f32, f32)> {
    let works = world.get::<Works>(grass)?;
    let ring = works.rings.values().next()?;
    let cell = (place / STEP).floor();
    let sample = |x: i32, z: i32| {
        let at = cell.as_ivec2() + IVec2::new(x, z);
        let tile = ring.get(at.div_euclid(IVec2::splat(maps::SAMPLES)))?;
        let within = at.rem_euclid(IVec2::splat(maps::SAMPLES));
        let n = (within.y * maps::SAMPLES + within.x) as usize;
        Some((tile.heights[n], f32::from(tile.cover[n][0]) / 255.0))
    };
    let part = place / STEP - cell;
    let mix = |of: fn((f32, f32)) -> f32| {
        let along = |z: i32| Some(of(sample(0, z)?) * (1.0 - part.x) + of(sample(1, z)?) * part.x);
        Some(along(0)? * (1.0 - part.y) + along(1)? * part.y)
    };
    Some((mix(|sample| sample.0)?, mix(|sample| sample.1)?))
}

/// How thick it grows at a place, for the tests of what clears it.
pub(crate) fn thick_at(world: &World, grass: Entity, place: Vec2) -> f32 {
    of_card(world, grass, place).map_or(0.0, |(_, thick)| thick)
}

fn thick(app: &App, grass: Entity, x: f32, z: f32) -> f32 {
    on_card(app, grass, Vec2::new(x, z)).map_or(0.0, |(_, thick)| thick)
}

/// Every blade that stands in a square, as the card draws them near by: where each is rooted.
fn blades(app: &App, grass: Entity, low: Vec2, high: Vec2) -> Vec<Vec3> {
    let mut out = Vec::new();
    let (first, last) = ((low / PATCH).floor().as_ivec2(), (high / PATCH).ceil().as_ivec2());
    for z in first.y..last.y {
        for x in first.x..last.x {
            for n in 0..BLADES {
                let blade = blade(IVec2::new(x, z).as_vec2() * PATCH, n);
                if let Some((height, thick)) = on_card(app, grass, blade.root).filter(|(_, thick)| blade.needs < *thick) {
                    let _ = thick;
                    out.push(Vec3::new(blade.root.x, height, blade.root.y));
                }
            }
        }
    }
    out
}

fn level(app: &mut App) -> Entity {
    app.world.spawn((Transform::IDENTITY, Collider::ground()))
}

/// A plain level with grass and one who looks at it, ready.
fn lawn(app: &mut App, set: Grass) -> Entity {
    camera(app, Vec3::new(0.0, 1.7, 0.0));
    let grass = app.world.spawn((Transform::IDENTITY, set));
    until_ready(app, grass);
    grass
}

// ---- One component is enough.

#[test]
fn one_empty_component_set_by_name_grows_a_patch_on_a_plain_level() {
    let mut app = app();
    level(&mut app);
    camera(&mut app, Vec3::new(0.0, 1.7, 4.0));
    let grass = app.world.spawn(Transform::from_xyz(3.0, 0.0, -2.0));
    let value = json::parse("{}").unwrap();
    app.world.resource_scope(|world, registry: &mut TypeRegistry| (registry.get("mira.Grass").unwrap().insert)(world, grass, &value).unwrap());
    assert_eq!(*app.world.get::<Grass>(grass).unwrap(), Grass::default());
    until_ready(&mut app, grass);
    assert!(thick(&app, grass, 3.0, -2.0) > 0.9 && thick(&app, grass, 12.0, 4.0) > 0.9);
    // As far across as it says, and no further.
    let half = soil::BY_HAND * 0.5;
    assert_eq!(thick(&app, grass, 3.0 + half + 0.6, -2.0), 0.0);
    assert!(thick(&app, grass, 3.0 + half - 6.0, -2.0) > 0.8);
}

#[test]
fn it_is_among_what_can_be_put_down() {
    let mut app = app();
    level(&mut app);
    let grass = crate::feature::place(&mut app.world, "grass", Vec3::new(1.0, 0.0, 2.0)).unwrap();
    assert_eq!(app.world.get::<Name>(grass).unwrap().0.as_str(), "Grass");
    assert!(app.world.has::<Works>(grass) && app.world.get::<Transform>(grass).unwrap().translation == Vec3::new(1.0, 0.0, 2.0));
}

#[test]
fn a_scene_keeps_its_settings_and_nothing_it_has_worked_out() {
    let mut app = app();
    level(&mut app);
    let set = Grass { tall: 0.3, across: 14.0, style: "lawn".into(), ..Default::default() };
    let grass = lawn(&mut app, set.clone());
    let saved = app.world.resource_scope(|world, registry: &mut TypeRegistry| Scene::capture(world, registry).to_json());
    assert!(saved.contains("mira.Grass\"") && !saved.contains("GrassState"), "{saved}");
    // Loaded into another game, which has the same ground.
    let mut other = self::app();
    let spawned = other.world.resource_scope(|world, registry: &mut TypeRegistry| Scene::from_json(&saved).unwrap().spawn(world, registry));
    assert!(spawned.skipped.is_empty(), "{:?}", spawned.skipped);
    let again = other.world.storage::<Grass>().unwrap().entities()[0];
    assert_eq!(*other.world.get::<Grass>(again).unwrap(), set);
    camera(&mut other, Vec3::new(0.0, 1.7, 0.0));
    until_ready(&mut other, again);
    for x in [-9.0, -5.0, 0.0, 3.3, 6.5] {
        assert_eq!(thick(&app, grass, x, 1.0), thick(&other, again, x, 1.0), "at {x}");
    }
}

#[test]
fn taken_away_nothing_of_it_is_left() {
    let mut app = app();
    level(&mut app);
    let grass = lawn(&mut app, Grass::default());
    let other = app.world.spawn((Transform::from_xyz(4.0, 0.0, 0.0), Grass::lawn()));
    until_ready(&mut app, other);
    app.world.remove::<Grass>(grass);
    assert!(!app.world.has::<Works>(grass) && !app.world.has::<GrassState>(grass));
    app.world.despawn(other);
    (0..3).for_each(|_| app.update());
    assert!(!app.world.contains_resource::<Things>() && !app.world.contains_resource::<Trodden>(), "a game with none has nothing to do for it");
}

#[test]
fn settings_past_reason_are_brought_within_it() {
    let mut app = app();
    level(&mut app);
    let nan = f32::NAN;
    let set = Grass { tall: nan, thick: -3.0, dry: 9.0, far: 1e9, across: nan, sway: nan, wind: f32::INFINITY, wind_toward: nan, rises: nan, quality: 0.0, green: Color::rgb(nan, 0.0, 0.0), ..Default::default() };
    let sound = set.sound();
    assert!(sound.leans(None).is_finite() && sound.far <= 250.0 && sound.quality > 0.0);
    assert_eq!((sound.tall, sound.thick, sound.dry, sound.green), (0.62, 0.0, 1.0, Grass::default().green));
    lawn(&mut app, Grass { far: 10.0, ..set });
}

// ---- What it takes of the world.

/// The numbers Parallax grows its meadow by, which must be there to be set.
#[test]
fn the_meadow_of_parallax_can_be_had_by_its_settings() {
    let downs = Grass { tall: 0.62, green: Color::rgb(0.085, 0.135, 0.028), straw: Color::rgb(0.36, 0.29, 0.14), ground: Color { a: 0.0, ..Color::BLACK }, thatch: 0.0, wind: 5.99, wind_toward: 110.556, far: 72.0, ..Default::default() };
    let wind = downs.leans(None);
    assert!((wind - Vec2::new(0.32, 0.12)).length() < 0.002, "{wind}");
    assert_eq!(downs.sound(), downs, "all of it within reason");
    assert_eq!((downs.dry, downs.thick, downs.quality), (0.2, 1.0, 1.0), "as it comes");
    // Every blade where it is there: its dice, its patch's number, its tuft.
    let theirs = |x: f32, z: f32, n: u32| {
        let own = ((x * 8.0 + 65536.0) as u32).wrapping_mul(104_729).wrapping_add(((z * 8.0 + 65536.0) as u32).wrapping_mul(7919));
        let roll = |n: u32| {
            let mut h = n.wrapping_mul(747_796_405).wrapping_add(2_891_336_453);
            h = ((h >> ((h >> 28) + 4)) ^ h).wrapping_mul(277_803_737);
            h = (h >> 22) ^ h;
            h as f32 / 4_294_967_295.0
        };
        let (seed, tuft) = (own.wrapping_add(n * 131), own.wrapping_add(n / 9 * 97 + 50_000));
        let around = roll(seed) * std::f32::consts::TAU;
        Vec2::new(x + roll(tuft) * 4.0, z + roll(tuft + 1) * 4.0) + Vec2::new(around.cos(), around.sin()) * roll(seed + 1).sqrt() * 0.11
    };
    for (x, z) in [(0.0, 0.0), (-72.0, 40.0), (100.0, -4.0)] {
        for n in [0, 1, 8, 9, 500, 5999] {
            assert!(blade(Vec2::new(x, z), n).root.distance(theirs(x, z, n)) < 1e-4);
        }
    }
    // As many, as wide and as far off as there.
    let away = 30.0f32;
    let had = (8.0 / away).powf(1.6).max(0.045);
    assert!((part(away, 1.0) - had).abs() < 1e-6 && (wider(had) - 1.22 * (1.0 / had.powf(0.62)).min(5.0)).abs() < 1e-6);
}

#[test]
fn the_wind_is_the_skys_unless_it_is_set() {
    let sky = Sky { wind: 6.0, wind_toward: 90.0, north: 0.0, ..Sky::default() };
    let own = Grass { wind: 3.0, wind_toward: 180.0, ..Default::default() };
    let of_sky = Grass::default().leans(Some(&sky));
    assert!(of_sky.x > 0.3 && of_sky.y.abs() < 1e-4, "toward the east, which is +X: {of_sky}");
    assert!(own.leans(Some(&sky)).y > 0.1 && own.leans(Some(&sky)).x.abs() < 1e-4, "toward the south, which is +Z");
    let turned = Grass::default().leans(Some(&Sky { north: 90.0, ..sky.clone() }));
    assert!(turned.y > 0.3, "{turned}");
    assert!(Grass::default().leans(None).length() > 0.1, "a light wind with no sky");
    assert_eq!(Grass { sway: 0.0, ..own.clone() }.leans(Some(&sky)), Vec2::ZERO);
    assert_eq!(Grass::default().leans(Some(&Sky { wind: 0.0, ..sky })), Vec2::ZERO, "a still day");
    assert!(Grass { wind: 60.0, ..own.clone() }.leans(None).length() < 1.0);
    assert!(Grass { wind: 60.0, sway: 4.0, ..own }.leans(None).length() < 1.0, "past that its tops would go into the ground");
}

// ---- What it stands on.

#[test]
fn blades_stand_on_the_land_and_not_on_its_rock() {
    let mut app = app();
    app.world.spawn((Transform::from_xyz(0.0, 3.0, 0.0), Land { seed: 3, ..Default::default() }));
    // Where hills are steep enough for both.
    let grounds = app.world.resource::<Grounds>().clone();
    let mixed = (0..40).flat_map(|z| (0..40).map(move |x| Vec2::new(x as f32, z as f32) * 40.0 + 200.0)).find(|place| {
        let near = |away: f32| (0..16).map(|n| grounds.at(*place + Vec2::from_angle(n as f32) * away).unwrap().grass).collect::<Vec<_>>();
        let all = near(8.0);
        all.iter().any(|grass| *grass < 0.02) && all.iter().filter(|grass| **grass > 0.8).count() > 4
    });
    let place = mixed.expect("rock beside grass somewhere in the hills");
    camera(&mut app, Vec3::new(place.x, 80.0, place.y));
    let grass = app.world.spawn(Grass { far: 30.0, ..Default::default() });
    until_ready(&mut app, grass);
    let blades = blades(&app, grass, place - 12.0, place + 12.0);
    assert!(blades.len() > 20_000, "{}", blades.len());
    let (mut furthest, mut off) = (0.0f32, 0.0f32);
    for (n, root) in blades.iter().enumerate() {
        let here = grounds.at(Vec2::new(root.x, root.z)).unwrap();
        off += (root.y - here.height).abs();
        furthest = furthest.max((root.y - here.height).abs());
        // A sample is half a metre from the next, and what lies between is between them.
        let first = (Vec2::new(root.x, root.z) / STEP).floor();
        let near = [Vec2::ZERO, Vec2::X, Vec2::Y, Vec2::ONE].iter().map(|beside| grounds.at((first + beside) * STEP).unwrap().grass).fold(0.0, f32::max);
        assert!(near > 0.0, "blade {n} grows on rock at {root}");
    }
    let mean = off / blades.len() as f32;
    println!("{} blades, {mean} m off the ground on the whole and {furthest} at the most", blades.len());
    assert!(mean < 0.012 && furthest < 0.2, "{mean} on the whole, {furthest} at the most");
}

#[test]
fn it_grows_round_what_stands_on_a_plain_level_and_not_in_it_or_on_it() {
    let mut app = app();
    level(&mut app);
    let boxed = |half: Vec3| Collider::cuboid(half);
    app.world.spawn((Transform::from_xyz(5.0, 0.5, 0.0), boxed(Vec3::new(1.0, 0.5, 1.0))));
    // A slab one could trip on, a ball sunk halfway, a pillar, a roof on nothing, and a crate that
    // can be pushed.
    app.world.spawn((Transform::from_xyz(-5.0, 0.0, 0.0), boxed(Vec3::new(1.5, 0.08, 1.5))));
    app.world.spawn((Transform::from_xyz(0.0, 0.0, 6.0), Collider::sphere(1.5)));
    app.world.spawn((Transform::from_xyz(0.0, 1.0, -6.0), Collider::capsule(3.0, 0.8)));
    app.world.spawn((Transform::from_xyz(8.0, 3.0, 8.0), boxed(Vec3::new(2.0, 0.1, 2.0))));
    app.world.spawn((Transform::from_xyz(-8.0, 0.5, -8.0), boxed(Vec3::splat(0.5)), RigidBody::dynamic()));
    let grass = lawn(&mut app, Grass::default());
    for (x, z, what) in [(5.0, 0.0, "the box"), (-5.0, 0.0, "the slab"), (0.0, 6.0, "the ball"), (0.0, -6.0, "the pillar")] {
        assert_eq!(thick(&app, grass, x, z), 0.0, "in {what}");
        assert!(on_card(&app, grass, Vec2::new(x, z)).unwrap().0.abs() < 1e-3, "the ground goes on under {what}");
    }
    for (x, z, what) in [(8.0, 8.0, "under the roof"), (-8.0, -8.0, "where the crate is, for now"), (7.0, 0.0, "beside the box"), (3.0, 3.0, "in the open")] {
        assert!(thick(&app, grass, x, z) > 0.8, "{what}: {}", thick(&app, grass, x, z));
    }
}

#[test]
fn it_goes_over_ground_made_of_triangles_but_not_up_a_wall_nor_into_a_house() {
    // Ground that rises gently, a step up of two metres, and a floor on that; a closed rock.
    let mut mesh = (Vec::new(), Vec::new());
    let mut quad = |a: Vec3, b: Vec3, c: Vec3, d: Vec3| {
        let n = mesh.0.len() as u32;
        mesh.0.extend([a, b, c, d]);
        mesh.1.extend([[n, n + 1, n + 2], [n, n + 2, n + 3]]);
    };
    let v = Vec3::new;
    quad(v(-20.0, -2.0, -20.0), v(-20.0, -2.0, 20.0), v(8.0, 0.8, 20.0), v(8.0, 0.8, -20.0));
    quad(v(8.0, 2.8, -20.0), v(8.0, 2.8, 20.0), v(20.0, 2.8, 20.0), v(20.0, 2.8, -20.0));
    let mut app = app();
    app.world.spawn((Transform::IDENTITY, Collider::trimesh(TriMesh::new(mesh.0, mesh.1))));
    let cube = Mesh::cube(1.0);
    app.world.spawn((Transform::from_xyz(-4.0, -0.4, 0.0), Collider::trimesh(TriMesh::new(cube.vertices.iter().map(|vertex| Vec3::from(vertex.position) * v(4.0, 6.0, 4.0)).collect(), cube.indices.as_chunks::<3>().0.to_vec()))));
    let grass = lawn(&mut app, Grass::default());
    let (height, there) = on_card(&app, grass, Vec2::new(-8.0, 5.0)).unwrap();
    assert!(there > 0.8 && (height + 0.8).abs() < 0.02, "on the slope: {height} {there}");
    assert_eq!(thick(&app, grass, 12.0, 0.0), 0.0, "not on what is up a step");
    assert_eq!(thick(&app, grass, -4.0, 0.0), 0.0, "not in the rock");
    assert!(thick(&app, grass, -4.0, 4.0) > 0.8);
    assert!(on_card(&app, grass, Vec2::new(7.9, 0.0)).unwrap().0 < 0.9, "no blade is drawn up toward what is over the step");
}

#[test]
fn what_is_built_on_the_land_later_clears_it_and_what_is_taken_away_lets_it_grow() {
    let mut app = app();
    app.world.spawn((Transform::IDENTITY, Land::default()));
    let grass = lawn(&mut app, Grass { far: 20.0, ..Default::default() });
    let made = state(&app, grass).made;
    assert!(thick(&app, grass, 6.0, 0.0) > 0.8);
    let house = app.world.spawn((Transform::from_xyz(6.0, 1.0, 0.0), Collider::cuboid(Vec3::new(2.0, 1.0, 2.0))));
    until(&mut app, "cleared", |app| thick(app, grass, 6.0, 0.0) == 0.0);
    assert!(thick(&app, grass, 0.0, 0.0) > 0.8);
    until_ready(&mut app, grass);
    let again = state(&app, grass).made - made;
    assert!((1..=9).contains(&again), "only what is near it is made again: {again}");
    app.world.despawn(house);
    until(&mut app, "grown again", |app| thick(app, grass, 6.0, 0.0) > 0.8);
}

#[test]
fn one_who_walks_about_is_no_wall_and_what_moves_takes_no_grass_with_it() {
    let mut app = app();
    level(&mut app);
    app.world.spawn((Transform::from_xyz(2.0, 0.9, 0.0), Collider::capsule(1.8, 0.3), CharacterController::new(1.8, 0.3)));
    let door = app.world.spawn((Transform::from_xyz(-3.0, 1.0, 0.0), Collider::cuboid(Vec3::splat(1.0))));
    let grass = lawn(&mut app, Grass::default());
    assert!(thick(&app, grass, 2.0, 0.0) > 0.8 && thick(&app, grass, -3.0, 0.0) == 0.0);
    // While it goes it is nowhere; where it stops it is.
    let since = Instant::now();
    let mut n = 0;
    while since.elapsed().as_secs_f32() < 1.2 {
        n += 1;
        app.world.get_mut::<Transform>(door).unwrap().translation.z = 4.0 + (n % 100) as f32 * 0.02;
        app.update();
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(thick(&app, grass, -3.0, 0.0) > 0.8 && thick(&app, grass, -3.0, 5.0) > 0.8);
    until(&mut app, "still again", |app| (0..12).any(|z| thick(app, grass, -3.0, 2.0 + z as f32 * 0.5) == 0.0));
}

/// A thing that has only just come is where it goes on being, to the last figure: one that only
/// seemed to move would take all the grass with it for a moment.
#[test]
fn what_is_there_from_the_first_does_not_seem_to_move() {
    let mut app = app();
    app.world.spawn((Transform::IDENTITY.with_rotation(Quat::from_rotation_z(0.2)), Collider::ground()));
    let house = app.world.spawn(Transform::from_xyz(5.0, 1.0, -3.0).with_rotation(Quat::from_rotation_y(0.7)));
    let room = app.world.spawn((Transform::from_xyz(1.0, 0.0, 2.0).with_rotation(Quat::from_rotation_x(0.3)), Parent(house)));
    app.world.spawn((Transform::from_xyz(0.0, 0.5, 0.3).with_rotation(Quat::from_rotation_y(0.4)), Parent(room), Collider::cuboid(Vec3::ONE)));
    app.world.spawn((Transform::IDENTITY, Grass::default()));
    app.update();
    for _ in 0..2 {
        std::thread::sleep(Duration::from_secs_f32(LOOK + 0.02));
        app.update();
        let things = app.world.resource::<Things>();
        assert_eq!((things.settled.len(), things.number), (2, 1));
    }
}

#[test]
fn it_grows_under_a_roof_with_no_thickness_and_not_in_a_pillar_sunk_in_the_ground() {
    let mut app = app();
    level(&mut app);
    let v = Vec3::new;
    let roof = TriMesh::new(vec![v(-3.0, 0.0, -3.0), v(-3.0, 0.0, 3.0), v(3.0, 0.0, 3.0), v(3.0, 0.0, -3.0)], vec![[0, 1, 2], [0, 2, 3]]);
    app.world.spawn((Transform::from_xyz(6.0, 3.0, 0.0), Collider::trimesh(roof)));
    // As much of it below the ground as above.
    app.world.spawn((Transform::from_xyz(-6.0, 0.0, 0.0), Collider::capsule(12.0, 1.0)));
    let grass = lawn(&mut app, Grass::default());
    assert!(thick(&app, grass, 6.0, 1.0) > 0.8, "under the roof");
    assert_eq!(thick(&app, grass, -6.0, 0.0), 0.0, "in the pillar");
}

/// Where the ground ends, blades stand on it to its edge and are not drawn down to nowhere.
#[test]
fn it_stands_on_the_ground_up_to_where_that_ends() {
    let mut app = app();
    app.world.resource_mut::<Grounds>().put("own", Arc::new(Own));
    camera(&mut app, Vec3::new(90.0, 12.0, 10.0));
    let grass = app.world.spawn((Transform::from_xyz(0.0, 0.0, 8.0), Grass { far: 30.0, ..Default::default() }));
    until_ready(&mut app, grass);
    let edges = (0..200).map(|n| Vec2::from_angle(n as f32 * 0.001 + 0.05) * 99.9);
    let off = edges.filter_map(|at| on_card(&app, grass, at).filter(|(_, thick)| *thick > 0.05).map(|(high, _)| (high - at.x * 0.1).abs())).fold(0.0, f32::max);
    assert!(off < 0.2, "{off} m off the ground at its edge");
}

#[test]
fn a_patch_wider_than_a_floor_is_looked_for_ends_as_any_other() {
    let mut app = app();
    // A long slope, so that whatever is not on it is seen to be off it.
    app.world.spawn((Transform::IDENTITY.with_rotation(Quat::from_rotation_z(0.2)), Collider::ground()));
    camera(&mut app, Vec3::new(120.0, 25.0, 0.0));
    let grass = app.world.spawn((Transform::IDENTITY, Grass { across: 1000.0, far: 40.0, ..Default::default() }));
    until_ready(&mut app, grass);
    let mut seen = 0;
    for n in 0..400 {
        let at = Vec2::new(100.0 + n as f32 * 0.1, 1.0);
        let Some((high, _)) = on_card(&app, grass, at).filter(|(_, thick)| *thick > 0.05) else { continue };
        seen += 1;
        assert!((high - at.x * 0.2f32.tan()).abs() < 0.3, "at {at} it stands at {high}");
    }
    assert!(seen > 200, "{seen}");
}

#[test]
fn much_that_is_built_at_once_clears_all_of_its_places() {
    let mut app = app();
    app.world.spawn((Transform::IDENTITY, Land { clearing: 200.0, ..Default::default() }));
    let grass = lawn(&mut app, Grass { far: 60.0, ..Default::default() });
    assert!(thick(&app, grass, 0.0, 0.0) > 0.8);
    // The first of them where one looks, and more than are remembered one by one far off.
    let first = app.world.spawn((Transform::IDENTITY, Collider::cuboid(Vec3::ONE)));
    for n in 0..5000 {
        app.world.spawn((Transform::from_xyz(1000.0 + n as f32 * 3.0, 0.0, 0.0), Collider::cuboid(Vec3::ONE)));
    }
    until(&mut app, "looked over", |app| app.world.resource::<Things>().settled.len() == 5001);
    until_ready(&mut app, grass);
    assert_eq!(thick(&app, grass, 0.0, 0.0), 0.0, "{first:?} stands there");
}

/// Ground of a game's own: a meadow as high as it is far east, with a road, a pond, and none at
/// all beyond a hundred metres.
struct Own;

impl Ground for Own {
    fn height(&self, place: Vec2) -> Option<f32> {
        (place.length() < 100.0).then_some(place.x * 0.1)
    }

    fn water(&self, place: Vec2) -> Option<f32> {
        (place.distance(Vec2::new(-20.0, 20.0)) < 6.0).then_some(5.0)
    }

    fn kind(&self, place: Vec2) -> (GroundKind, f32) {
        if place.y.abs() < 3.0 { (GroundKind::Floor, 0.0) } else { (GroundKind::Grass, 0.9) }
    }
}

#[test]
fn a_games_own_ground_says_where_it_grows() {
    let mut app = app();
    app.world.resource_mut::<Grounds>().put("own", Arc::new(Own));
    camera(&mut app, Vec3::new(0.0, 2.0, 0.0));
    let grass = app.world.spawn((Transform::from_xyz(0.0, 0.0, 8.0), Grass { far: 40.0, ..Default::default() }));
    until_ready(&mut app, grass);
    let (height, there) = on_card(&app, grass, Vec2::new(22.3, 11.0)).unwrap();
    assert!((height - 2.23).abs() < 1e-3 && there > 0.7);
    assert_eq!((thick(&app, grass, 10.0, 0.0), thick(&app, grass, -20.0, 20.0)), (0.0, 0.0), "not on the road nor in the pond");
    // A patch of it is on that ground all the same.
    app.world.get_mut::<Grass>(grass).unwrap().across = 10.0;
    until(&mut app, "a patch", |app| thick(app, grass, 22.3, 11.0) == 0.0 && thick(app, grass, 0.0, 8.0) > 0.7);
    // And ground put in place of it is asked from then on.
    app.world.resource_mut::<Grounds>().put("own", Arc::new(Flat));
    until(&mut app, "asked again", |app| on_card(app, grass, Vec2::new(0.0, 8.0)).is_some_and(|(height, _)| height == 7.0));
}

struct Flat;

impl Ground for Flat {
    fn height(&self, _: Vec2) -> Option<f32> {
        Some(7.0)
    }

    fn kind(&self, _: Vec2) -> (GroundKind, f32) {
        (GroundKind::Grass, 1.0)
    }
}

// ---- How it grows.

#[test]
fn a_way_of_growing_of_the_games_own_is_asked() {
    let mut app = app();
    level(&mut app);
    app.add_grass("rows", |place: Vec2, here: &Here| Growth { thick: if place.x.rem_euclid(4.0) < 2.0 { here.grass } else { 0.0 }, ..Default::default() });
    let grass = lawn(&mut app, Grass { style: " Rows ".into(), ..Default::default() });
    assert!(thick(&app, grass, 1.0, 1.0) > 0.9 && thick(&app, grass, 3.0, 1.0) == 0.0);
    // Another by its name alone; one there is none of is a meadow.
    app.world.get_mut::<Grass>(grass).unwrap().style = "nothing like it".into();
    until(&mut app, "a meadow", |app| thick(app, grass, 3.0, 1.0) > 0.8);
}

#[test]
fn a_way_of_growing_may_come_after_the_grass_and_be_put_in_place_of_another() {
    let mut app = app();
    level(&mut app);
    let grass = lawn(&mut app, Grass { style: "late".into(), ..Default::default() });
    assert!(thick(&app, grass, 1.0, 1.0) > 0.8, "a meadow until then");
    app.add_grass("late", |place: Vec2, _: &Here| Growth { thick: if place.x > 0.0 { 1.0 } else { 0.0 }, ..Default::default() });
    until(&mut app, "asked", |app| thick(app, grass, -3.0, 1.0) == 0.0 && thick(app, grass, 3.0, 1.0) > 0.8);
    app.add_grass("late", |place: Vec2, _: &Here| Growth { thick: if place.x < 0.0 { 1.0 } else { 0.0 }, ..Default::default() });
    until(&mut app, "asked again", |app| thick(app, grass, 3.0, 1.0) == 0.0 && thick(app, grass, -3.0, 1.0) > 0.8);
}

#[test]
fn a_way_of_growing_that_fails_leaves_the_ground_bare_and_the_game_going() {
    let mut app = app();
    level(&mut app);
    app.add_grass("broken", |place: Vec2, _: &Here| if place.x > 0.0 { panic!("no") } else { Growth::default() });
    let grass = lawn(&mut app, Grass { style: "broken".into(), far: 20.0, ..Default::default() });
    assert_eq!(thick(&app, grass, 3.0, 1.0), 0.0);
    assert!(thick(&app, grass, -3.0, 1.0) > 0.9);
}

#[test]
fn the_styles_are_unlike_each_other_and_thin_out_with_the_ground() {
    let styles = GrassStyles::default();
    assert_eq!(styles.names().collect::<Vec<_>>(), ["lawn", "meadow", "tussocks"]);
    let over = |name: &str, grass: f32| {
        let style = styles.get(name).unwrap();
        let mut dice = Dice::new(4);
        let all: Vec<Growth> = (0..4000).map(|_| style.growth(Vec2::new(dice.between(-300.0, 300.0), dice.between(-300.0, 300.0)), &Here { height: 0.0, normal: Vec3::Y, water: None, kind: GroundKind::Grass, grass }).sound()).collect();
        let mean = |of: fn(&Growth) -> f32| all.iter().map(of).sum::<f32>() / all.len() as f32;
        (mean(|g| g.thick), mean(|g| g.dry), mean(|g| g.tall), mean(|g| g.lush))
    };
    let (meadow, lawn, tussocks) = (over("meadow", 1.0), over("lawn", 1.0), over("tussocks", 1.0));
    assert!(meadow.0 > 0.9 && (0.15..0.3).contains(&meadow.1) && (0.55..0.8).contains(&meadow.2) && (0.4..0.6).contains(&meadow.3), "{meadow:?}");
    assert!(lawn.2 < 0.1 && lawn.1 < meadow.1 && lawn.0 > 0.85, "{lawn:?}");
    assert!(tussocks.0 < 0.8 && tussocks.1 > 0.45, "{tussocks:?}");
    for name in styles.names() {
        assert!(over(name, 0.3).0 < over(name, 1.0).0 * 0.4 && over(name, 0.3).2 < over(name, 1.0).2);
    }
}

/// Far off it goes into the ground, so as it comes it must be of the colour of the land's meadow,
/// which is only known once that is made.
#[test]
fn the_ground_it_goes_into_is_the_colour_of_the_lands_meadow() {
    let maps = crate::land::meadow(128);
    let mean = maps.texels.iter().map(|texel| texel.color).sum::<Vec3>() / maps.texels.len() as f32;
    // As the land's shader tints what is green, on the whole.
    let tinted = mean * Vec3::new(1.03, 1.03, 0.87);
    let own = Grass::default().ground.to_vec3();
    // The land has the sheen of the sky on it besides, which is blue: this was matched by eye, and
    // only has to be near.
    assert!((own / tinted - 1.0).abs().cmplt(Vec3::new(0.15, 0.1, 0.4)).all(), "{own} and the land's {tinted}");
}

// ---- As one goes.

#[test]
fn it_is_there_before_one_comes_to_it_and_let_go_of_behind() {
    let mut app = app();
    app.world.spawn((Transform::IDENTITY, Land::default()));
    let eye = camera(&mut app, Vec3::new(0.0, 2.0, 0.0));
    let grass = app.world.spawn(Grass { far: 40.0, ..Default::default() });
    until_ready(&mut app, grass);
    let most = state(&app, grass).tiles;
    let (mut missed, mut behind) = (0, 0);
    // As fast as a car, in what would be real time.
    for n in 0..600 {
        let since = Instant::now();
        let at = Vec2::new(-0.8, 0.6) * n as f32 * 0.5;
        app.world.get_mut::<Transform>(eye).unwrap().translation = Vec3::new(at.x, 30.0, at.y);
        app.update();
        let ring = app.world.get::<Works>(grass).unwrap().rings.get(&eye).unwrap();
        // With the rest of the suite beside it the threads may be long about something else. Then
        // it stands and waits: a patch is there within a few frames otherwise.
        behind = if ring.making() == 0 { 0 } else { behind + 1 };
        if behind > 8 {
            println!("waited");
            behind = 0;
            until(&mut app, "made", |app| app.world.get::<Works>(grass).unwrap().rings.get(&eye).unwrap().making() == 0);
        }
        let ring = app.world.get::<Works>(grass).unwrap().rings.get(&eye).unwrap();
        for k in 0..12 {
            missed += u32::from(!ring.holds(((at + Vec2::from_angle(k as f32 * 0.52) * 36.0) / PATCH).floor() * PATCH));
        }
        std::thread::sleep(Duration::from_millis(16).saturating_sub(since.elapsed()));
    }
    println!("{missed} late, {:?}", state(&app, grass));
    assert!(missed < 36, "one place in two hundred at the most was late: {missed}");
    until(&mut app, "ready there", |app| state(app, grass).ready);
    assert!(state(&app, grass).tiles <= most + 60, "{} and {most}", state(&app, grass).tiles);
    let at = Vec2::new(-240.0, 180.0);
    let high = crate::ground::at(&app.world, at).unwrap();
    assert!((on_card(&app, grass, at).unwrap().0 - high.height).abs() < 0.1);
    assert_eq!(on_card(&app, grass, Vec2::new(0.0, 0.0)), None);
}

#[test]
fn two_who_look_from_far_apart_both_see_it() {
    let mut app = app();
    app.world.spawn((Transform::IDENTITY, Land::default()));
    camera(&mut app, Vec3::ZERO);
    let other = app.world.spawn((Transform::from_xyz(3000.0, 0.0, 50.0), Camera { active: false, ..Default::default() }, ViewTarget::new(64, 64)));
    let grass = app.world.spawn(Grass { far: 20.0, ..Default::default() });
    until_ready(&mut app, grass);
    let works = app.world.get::<Works>(grass).unwrap();
    assert!(works.rings.len() == 2 && works.rings[&other].holds(Vec2::new(3000.0, 48.0)));
    app.world.despawn(other);
    app.update();
    assert_eq!(app.world.get::<Works>(grass).unwrap().rings.len(), 1);
}

#[test]
fn it_is_not_ready_where_one_is_put_until_it_is_there() {
    let mut app = app();
    app.world.spawn((Transform::IDENTITY, Land::default()));
    let eye = camera(&mut app, Vec3::ZERO);
    let grass = app.world.spawn(Grass { far: 40.0, ..Default::default() });
    until_ready(&mut app, grass);
    let far = Vec3::new(3000.0, 0.0, 0.0);
    app.world.get_mut::<Transform>(eye).unwrap().translation = far;
    // It is known where they are a frame after they are put there.
    (0..2).for_each(|_| app.update());
    let there = |app: &App| app.world.get::<Works>(grass).unwrap().rings[&eye].holds(Vec2::new(3000.0, 0.0));
    assert!(there(&app) || !state(&app, grass).ready, "it says it is there, and it is not");
    until(&mut app, "ready", |app| state(app, grass).ready);
    assert!(there(&app));
}

#[test]
fn what_is_there_stays_as_it_is_seen_further_off_or_through_another_camera() {
    let mut app = app();
    app.world.spawn((Transform::IDENTITY, Land::default()));
    let eye = camera(&mut app, Vec3::ZERO);
    let grass = app.world.spawn(Grass { far: 60.0, ..Default::default() });
    until_ready(&mut app, grass);
    let holds = |app: &App| app.world.get::<Works>(grass).unwrap().rings.values().next().is_some_and(|ring| [Vec2::ZERO, Vec2::splat(-24.0), Vec2::new(30.0, 8.0)].iter().all(|at| ring.holds(*at)));
    assert!(holds(&app));
    for far in [90.0, 50.0] {
        app.world.get_mut::<Grass>(grass).unwrap().far = far;
        app.update();
        assert!(holds(&app), "gone when it is seen {far} m off");
        until_ready(&mut app, grass);
    }
    app.world.get_mut::<Camera>(eye).unwrap().active = false;
    let other = camera(&mut app, Vec3::new(2.0, 0.0, 2.0));
    (0..2).for_each(|_| app.update());
    assert!(app.world.get::<Works>(grass).unwrap().rings.contains_key(&other) && holds(&app), "gone when another looks");
}

#[test]
fn it_may_be_changed_while_the_game_stands_still() {
    let mut app = app();
    level(&mut app);
    let grass = lawn(&mut app, Grass::default());
    app.world.resource_mut::<Time>().set_scale(0.0);
    let made = state(&app, grass).made;
    // What only the picture needs is there at once.
    app.world.get_mut::<Grass>(grass).unwrap().tall = 1.0;
    (0..5).for_each(|_| app.update());
    assert_eq!((state(&app, grass).made, app.world.get::<Works>(grass).unwrap().set.tall), (made, 1.0));
    app.world.get_mut::<Grass>(grass).unwrap().across = 8.0;
    until(&mut app, "smaller", |app| thick(app, grass, 6.0, 0.0) == 0.0 && thick(app, grass, 0.0, 0.0) > 0.8);
    app.world.get_mut::<Transform>(grass).unwrap().translation.x = 6.0;
    until(&mut app, "moved", |app| thick(app, grass, 6.0, 0.0) > 0.8 && thick(app, grass, 0.0, 0.0) == 0.0);
}

// ---- What is drawn.

#[test]
fn only_what_is_in_sight_is_drawn_and_less_of_it_further_off() {
    let mut app = app();
    app.world.spawn((Transform::IDENTITY, Land { clearing: 200.0, ..Default::default() }));
    let eye = Vec3::new(1.0, 1.7, 1.0);
    let grass = lawn(&mut app, Grass { far: 90.0, ..Default::default() });
    let works = app.world.get::<Works>(grass).unwrap();
    let ring = works.rings.values().next().unwrap();
    let all = draw::choose(ring, eye, &[], &works.set).0;
    let sees = Camera::default().projection(16.0 / 9.0) * Mat4::from_rotation_translation(Quat::IDENTITY, eye).inverse();
    let planes: Vec<Vec4> = [3, 3, 3, 3, 3].iter().zip([0, 0, 1, 1, 2]).zip([1.0, -1.0, 1.0, -1.0, -1.0]).map(|((w, other), way)| sees.row(*w) + sees.row(other) * way).collect();
    let seen = draw::choose(ring, eye, &planes, &works.set).0;
    let count = |patches: &[(draw::Patch, draw::Count)]| patches.iter().fold((0, 0), |(blades, triangles), (_, count)| (blades + count.blades, triangles + count.triangles()));
    println!("{} patches all round, {:?} blades and triangles; {} in sight, {:?}", all.len(), count(&all), seen.len(), count(&seen));
    let near = seen.iter().filter(|(patch, _)| (Vec2::from(patch.corner) + PATCH * 0.5).distance(Vec2::new(eye.x, eye.z)) < 14.0).fold(0, |all, (_, count)| all + count.triangles());
    let half = count(&draw::choose(ring, eye, &planes, &Grass { quality: 0.5, ..works.set.clone() }).0);
    println!("{near} of the triangles within 12 m; at half the quality {half:?}");
    assert!(near * 2 > count(&seen).1 && half.1 * 3 < count(&seen).1);
    assert!(seen.len() * 2 < all.len() && seen.len() * 8 > all.len());
    assert!(count(&seen).1 < 1_200_000, "{:?}", count(&seen));
    // None that is in sight is left out: each that is not drawn is behind or aside.
    for (patch, _) in &all {
        if seen.iter().any(|(other, _)| other.corner == patch.corner) {
            continue;
        }
        let middle = Vec2::from(patch.corner) + PATCH * 0.5;
        let clip = sees * Vec4::new(middle.x, 0.3, middle.y, 1.0);
        assert!(clip.w <= 0.0 || clip.x.abs() > clip.w || clip.y.abs() > clip.w, "{middle} is in sight");
    }
    // Half the quality is about half the blades, and none of it takes any.
    let half = Grass { quality: 0.5, ..works.set.clone() };
    assert!((count(&draw::choose(ring, eye, &[], &half).0).0 as f32 / count(&all).0 as f32 - 0.5).abs() < 0.02);
    // From high up there are few.
    assert!(count(&draw::choose(ring, Vec3::new(1.0, 60.0, 1.0), &[], &works.set).0).0 * 2 < count(&all).0);
}

/// No one machine builds them all: a device traces rays or does not, and a frame has several
/// samples to a pixel or one.
#[test]
fn its_shader_is_sound_in_every_variant() {
    use wgpu::naga::valid::{Capabilities, ValidationFlags, Validator};
    let mut library = crate::render::ShaderLibrary::engine();
    library.add_text("game::frost", "fn grass(s: Surface, in: Blade) -> Surface {\n    var out = s;\n    out.albedo = mix(s.albedo, vec3<f32>(0.8), in.info.x);\n    return out;\n}");
    for own in [false, true] {
        for defines in [&[][..], &["MSAA"], &["RAY_TRACING"], &["MSAA", "RAY_TRACING"]] {
            let mut defines = defines.to_vec();
            let mut source = crate::shader!("grass.wgsl").embedded.to_owned();
            if own {
                source.push_str("\n#import game::frost\n");
                defines.push("OWN_LOOK");
            }
            let whole = library.compose(&source, &defines).unwrap_or_else(|mistake| panic!("{defines:?}: {mistake}"));
            assert_eq!(whole.contains("s = grass(s, in);"), own);
            let module = wgpu::naga::front::wgsl::parse_str(&whole).unwrap_or_else(|wrong| panic!("{defines:?}:\n{}", wrong.emit_to_string(&whole)));
            if let Err(wrong) = Validator::new(ValidationFlags::all(), Capabilities::all()).validate(&module) {
                panic!("{defines:?}:\n{}", wrong.emit_to_string(&whole));
            }
        }
    }
}

// ---- What goes over it.

#[test]
fn trodden_grass_lies_the_way_one_went_and_rises_again() {
    let mut trodden = Trodden::default();
    trodden.press_along(Vec2::new(-1.0, 0.0), Vec2::new(3.0, 0.0), 0.3, 1.0);
    let lies = trodden.at(Vec2::new(1.0, 0.03));
    assert!(lies.length() > 0.95 && lies.x > 0.8, "{lies}");
    assert!(trodden.at(Vec2::new(1.0, 0.24)).y > 0.0, "and a little aside at its edge");
    assert_eq!(trodden.at(Vec2::new(1.0, 0.5)), Vec2::ZERO);
    trodden.press(Vec2::new(1.0, 0.0), 0.3, Vec2::ZERO, 0.4);
    assert_eq!(trodden.at(Vec2::new(1.0, 0.03)), lies, "a lighter step does not raise it");
    let mut had = lies.length();
    for n in 0..600 {
        trodden.rise(1.0 / 60.0, |_, _| 8.0);
        let now = trodden.at(Vec2::new(1.0, 0.03)).length();
        assert!(now <= had && had - now < 0.05, "little by little");
        had = now;
        assert!(n > 420 || now > 0.0);
    }
    assert!(had == 0.0 && trodden.is_empty(), "nothing is kept of it: {had}");
    // Nothing that is no number gets in.
    trodden.press(Vec2::splat(f32::NAN), 0.3, Vec2::X, 1.0);
    trodden.press(Vec2::ZERO, f32::INFINITY, Vec2::X, f32::NAN);
    assert!(trodden.is_empty());
}

#[test]
fn the_card_is_given_what_is_trodden_once_and_told_when_it_is_no_more() {
    let (mut trodden, mut card) = (Trodden::default(), trodden::Shown::default());
    let mut show = |trodden: &mut Trodden, round: Vec2| {
        let mut sent = Vec::new();
        trodden.show(round, &mut card, |at, cells| sent.push((at, cells.iter().filter(|cell| **cell != [0, 0]).count())));
        sent
    };
    trodden.press(Vec2::new(1.0, 1.0), 0.3, Vec2::X, 1.0);
    assert_eq!(show(&mut trodden, Vec2::ZERO).len(), 1);
    assert_eq!(show(&mut trodden, Vec2::new(5.0, 0.0)), [], "it is there");
    // Out of the map, and another in its place there.
    trodden.press(Vec2::new(65.0, 1.0), 0.3, Vec2::X, 1.0);
    let sent = show(&mut trodden, Vec2::new(64.0, 0.0));
    assert!(sent.len() == 1 && sent[0].0 == IVec2::ZERO && sent[0].1 > 5, "{sent:?}");
    let sent = show(&mut trodden, Vec2::ZERO);
    assert_eq!(sent.len(), 1, "back again: {sent:?}");
    for _ in 0..200 {
        trodden.rise(0.1, |_, _| 2.0);
    }
    let sent = show(&mut trodden, Vec2::ZERO);
    assert!(sent.len() == 1 && sent[0].1 == 0, "it has risen: {sent:?}");
    assert_eq!(show(&mut trodden, Vec2::ZERO), []);
    // The card goes on having what was trodden when all of that is let go of at once.
    trodden.press(Vec2::new(1.0, 1.0), 0.3, Vec2::X, 1.0);
    assert_eq!(show(&mut trodden, Vec2::ZERO).len(), 1);
    let sent = show(&mut Trodden::default(), Vec2::ZERO);
    assert!(sent.len() == 1 && sent[0].1 == 0, "{sent:?}");
}

#[test]
fn who_walks_through_it_and_what_drives_over_it_leave_a_track() {
    use crate::physics::{
        vehicle::VehicleControls,
        walker::{Walker, WalkerControls},
    };
    let mut app = app();
    app.init_resource::<crate::assets::Assets<Mesh>>().register_type::<Material>();
    level(&mut app);
    // Far beyond the patch there is no grass to press.
    let grass = lawn(&mut app, Grass { across: 60.0, rises: 30.0, ..Default::default() });
    let one = crate::feature::place(&mut app.world, "Person", Vec3::new(0.0, 0.0, 10.0)).unwrap();
    let car = crate::feature::place(&mut app.world, "Car", Vec3::new(10.0, 0.0, 10.0)).unwrap();
    for _ in 0..30 {
        app.update();
    }
    for _ in 0..240 {
        app.world.insert(one, WalkerControls { direction: Vec3::NEG_Z, speed: 1.5, ..Default::default() });
        app.world.insert(car, VehicleControls { throttle: 0.3, ..Default::default() });
        app.update();
    }
    assert!(app.world.has::<Walker>(one));
    let at = |entity| app.world.get::<Transform>(entity).unwrap().translation;
    assert!(at(one).z < 6.0 && at(car).z < 0.0, "{} {}", at(one), at(car));
    let trodden = app.world.resource::<Trodden>();
    let behind = |x: f32, z: f32| (-12..12).map(|n| trodden.at(Vec2::new(x + n as f32 * 0.05, z))).max_by(|a, b| a.length().total_cmp(&b.length())).unwrap();
    assert!(behind(0.0, 8.0).length() > 0.4 && behind(0.0, 8.0).y < -0.2, "the way they went: {}", behind(0.0, 8.0));
    assert_eq!(behind(4.0, 8.0).length(), 0.0);
    assert!(behind(9.2, 5.0).length() > 0.7 && behind(10.8, 5.0).length() > 0.7, "both its wheels");
    assert_eq!(trodden.at(Vec2::new(10.0, 5.0)).length(), 0.0, "and not between them");
    // It can be left out, and is then not kept.
    app.world.get_mut::<Grass>(grass).unwrap().rises = 0.0;
    (0..3).for_each(|_| app.update());
    assert!(!app.world.contains_resource::<Trodden>());
}

#[test]
fn a_long_way_pressed_at_once_is_pressed_all_the_way() {
    let mut trodden = Trodden::default();
    trodden.press_along(Vec2::ZERO, Vec2::new(300.0, 0.0), 0.2, 1.0);
    let bare = (0..3000).filter(|n| trodden.at(Vec2::new(*n as f32 * 0.1, 0.03)).length() < 0.9).count();
    assert_eq!(bare, 0, "places on the way where it still stands");
}

#[test]
fn it_can_be_pressed_as_soon_as_there_is_grass() {
    let mut app = app();
    app.world.spawn((Transform::IDENTITY, Grass::default()));
    app.world.get_resource_mut::<Trodden>().expect("there while there is grass").press(Vec2::ZERO, 0.8, Vec2::ZERO, 1.0);
    app.update();
    assert!(!app.world.resource::<Trodden>().is_empty());
}

#[test]
fn each_grass_rises_in_its_own_time() {
    let mut app = app();
    level(&mut app);
    camera(&mut app, Vec3::new(0.0, 1.7, 0.0));
    let quick = app.world.spawn((Transform::from_xyz(-30.0, 0.0, 0.0), Grass { across: 20.0, rises: 1.0, ..Default::default() }));
    let slow = app.world.spawn((Transform::from_xyz(30.0, 0.0, 0.0), Grass { across: 20.0, rises: 100.0, ..Default::default() }));
    until_ready(&mut app, quick);
    until_ready(&mut app, slow);
    for x in [-30.0, 30.0] {
        app.world.resource_mut::<Trodden>().press(Vec2::new(x, 0.0), 0.8, Vec2::X, 1.0);
    }
    (0..120).for_each(|_| app.update());
    let flat = |x: f32| app.world.resource::<Trodden>().at(Vec2::new(x, 0.0)).length();
    assert!(flat(-30.0) == 0.0 && flat(30.0) > 0.9, "{} and {}", flat(-30.0), flat(30.0));
}

#[test]
fn one_who_looks_from_past_all_reason_does_no_harm() {
    let mut trodden = Trodden::default();
    trodden.press(Vec2::ZERO, 0.3, Vec2::X, 1.0);
    for far in [1e10, -1e10, 1e30] {
        trodden.show(Vec2::splat(far), &mut Default::default(), |_, _| {});
    }
}

/// What the page in `docs/` says it costs: `cargo test --release --lib grass::tests::what_it_costs -- --ignored --nocapture`.
#[test]
#[ignore = "measures, and proves nothing"]
fn what_it_costs() {
    let mut app = app();
    app.world.spawn((Transform::IDENTITY, Land { seed: 3, ..Default::default() }));
    let eye = camera(&mut app, Vec3::new(0.0, 1.7, 0.0));
    // As much standing about as a small town has.
    for n in 0..2000 {
        let at = Vec2::new((n % 50) as f32, (n / 50) as f32) * 9.0 - 200.0;
        app.world.spawn((Transform::from_xyz(at.x, 0.0, at.y), Collider::cuboid(Vec3::ONE)));
    }
    let grass = app.world.spawn(Grass::default());
    let since = Instant::now();
    until_ready(&mut app, grass);
    println!("from nothing until all of it is there: {:?}, {:?}", since.elapsed(), state(&app, grass));
    for speed in [0.0, 1.5, 35.0] {
        let (mut all, mut most, mut chosen, mut late) = (0.0f32, 0.0f32, 0.0f32, 0);
        const FRAMES: u32 = 600;
        for n in 0..FRAMES {
            let began = Instant::now();
            app.world.get_mut::<Transform>(eye).unwrap().translation.x = speed * n as f32 / 60.0;
            app.world.get_mut::<GlobalTransform>(eye).unwrap().0.w_axis.x = speed * n as f32 / 60.0;
            let since = Instant::now();
            follow(&mut app.world);
            let took = since.elapsed().as_secs_f32() * 1000.0;
            (all, most) = (all + took, most.max(took));
            let works = app.world.get::<Works>(grass).unwrap();
            let ring = &works.rings[&eye];
            let at = Vec3::new(speed * n as f32 / 60.0, 1.7, 0.0);
            let sees = Camera::default().projection(16.0 / 9.0) * Mat4::from_translation(at).inverse();
            let since = Instant::now();
            let (patches, _) = draw::choose(ring, at, &draw::seen(sees), &works.set);
            chosen += since.elapsed().as_secs_f32() * 1000.0;
            assert!(!patches.is_empty());
            late += u32::from((0..12).any(|k| !ring.holds(((Vec2::new(at.x, at.z) + Vec2::from_angle(k as f32 * 0.52) * 88.0) / PATCH).floor() * PATCH)));
            std::thread::sleep(Duration::from_millis(16).saturating_sub(began.elapsed()));
        }
        println!("at {speed} m/s: {:.3} ms a frame to follow, {most:.3} at the most; {:.3} ms to choose what is drawn; {late} frames of {FRAMES} with a tile missing", all / FRAMES as f32, chosen / FRAMES as f32);
    }
    println!("{:?}", state(&app, grass));
    let mut trodden = Trodden::default();
    for n in 0..4 {
        trodden.press_along(Vec2::new(n as f32 * 2.0, 0.0), Vec2::new(n as f32 * 2.0, 250.0), 0.2, 1.0);
        trodden.press_along(Vec2::new(n as f32 * 2.0, 250.0), Vec2::new(n as f32 * 2.0, 500.0), 0.2, 1.0);
    }
    let since = Instant::now();
    (0..60).for_each(|_| trodden.rise(1.0 / 60.0, |_, _| 1000.0));
    println!("500 m of a car's four tracks: {:.3} ms a frame", since.elapsed().as_secs_f32() * 1000.0 / 60.0);
}

/// A frame of what the app shows, and how much of it is green and how much red, of 1.
fn picture(app: &mut App, called: &str) -> (f32, f32) {
    let path = std::env::temp_dir().join(format!("mira-grass-{}-{called}.png", std::process::id()));
    let _ = std::fs::remove_file(&path);
    (0..4).for_each(|_| app.update());
    app.world.resource_mut::<crate::render::Screenshot>().request(&path);
    for _ in 0..500 {
        app.update();
        if let Ok(picture) = image::open(&path) {
            let _ = std::fs::remove_file(&path);
            let picture = picture.to_rgba8();
            let part = |is: fn([i32; 3]) -> bool| picture.pixels().filter(|pixel| is([0, 1, 2].map(|n| i32::from(pixel.0[n])))).count() as f32 / picture.pixels().len() as f32;
            return (part(|[r, g, b]| g > b + 14 && g > r), part(|[r, g, _]| r > g + 40));
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("no picture was saved");
}

/// Something to draw with, if only a card of software; a machine without one has nothing to say.
fn drawing() -> Option<App> {
    let (device, queue) = crate::render::card()?;
    let mut app = App::new();
    app.add_plugins(crate::prelude::DefaultPlugins).add_plugins(PhysicsPlugin);
    app.host(device, queue, wgpu::TextureFormat::Rgba8UnormSrgb, 160, 120);
    // One picture has nothing in it of the one before.
    app.world.resource_mut::<crate::render::PostProcess>().taa = false;
    level(&mut app);
    app.world.spawn((Transform::IDENTITY.looking_at(Vec3::new(-0.4, -1.0, -0.5), Vec3::Y), crate::render::DirectionalLight::default()));
    Some(app)
}

/// Until what came where one already looked has come up.
fn grown_up(app: &mut App) {
    std::thread::sleep(Duration::from_millis(900));
    app.update();
}

/// What a game's shader is told of how far up a blade it is holds in short grass and flat too.
#[test]
fn a_games_look_knows_the_foot_of_a_blade_in_short_grass() {
    let Some(mut app) = drawing() else { return };
    app.world.resource_mut::<Gpu>().shaders.add_text("game::feet", "fn grass(s: Surface, in: Blade) -> Surface {\n    var out = s;\n    out.albedo = vec3<f32>(0.0);\n    out.emissive = vec3<f32>(3.0, 0.0, 0.0) * (1.0 - step(0.6, in.info.x));\n    return out;\n}");
    app.world.spawn((Transform::from_xyz(0.0, 0.5, 0.8).looking_at(Vec3::ZERO, Vec3::Y), Camera::default()));
    let grass = app.world.spawn((Transform::IDENTITY, Grass { tall: 0.1, thatch: 0.0, far: 10.0, sway: 0.0, shader: "game::feet".into(), ..Default::default() }));
    until_ready(&mut app, grass);
    grown_up(&mut app);
    let (_, red) = picture(&mut app, "feet");
    assert!(red > 0.08, "{red}");
}

/// What was trodden is let go of when nothing can be, and grass that can be again stands upright.
#[test]
fn old_tracks_do_not_come_back() {
    let Some(mut app) = drawing() else { return };
    // Level with it, so that what stands is seen against the sky.
    app.world.spawn((Transform::from_xyz(0.0, 0.5, 6.0).looking_at(Vec3::new(0.0, 0.5, 0.0), Vec3::Y), Camera::default()));
    let grass = app.world.spawn((Transform::IDENTITY, Grass { tall: 0.9, thatch: 0.0, far: 12.0, sway: 0.0, dry: 0.0, rises: 3000.0, green: Color::rgb(0.05, 0.4, 0.03), ground: Color::rgb(0.05, 0.4, 0.03), ..Default::default() }));
    until_ready(&mut app, grass);
    grown_up(&mut app);
    let upright = picture(&mut app, "upright").0;
    for x in -2..=2 {
        for z in -2..=2 {
            app.world.resource_mut::<Trodden>().press(Vec2::new(x as f32, z as f32) * 4.0, 8.0, Vec2::X, 1.0);
        }
    }
    let flat = picture(&mut app, "flat").0;
    assert!(flat < upright * 0.8, "{upright} upright and {flat} flat");
    app.world.get_mut::<Grass>(grass).unwrap().rises = 0.0;
    (0..2).for_each(|_| app.update());
    app.world.get_mut::<Grass>(grass).unwrap().rises = 3000.0;
    let again = picture(&mut app, "again").0;
    assert!((again - upright).abs() < upright * 0.05, "{upright} upright, {flat} flat and {again} when all of it has been let go of");
}

/// Needs a graphics card, if only one of software; a machine without one has nothing to say.
#[test]
fn it_is_drawn_in_its_own_look_or_the_games_and_gone_when_it_is_taken_away() {
    let Some((device, queue)) = crate::render::card() else { return };
    let mut app = App::new();
    app.add_plugins(crate::prelude::DefaultPlugins).add_plugins(PhysicsPlugin);
    app.host(device, queue, wgpu::TextureFormat::Rgba8UnormSrgb, 160, 120);
    app.world.resource_mut::<Gpu>().shaders.add_text("game::embers", "fn grass(s: Surface, in: Blade) -> Surface {\n    var out = s;\n    out.albedo = vec3<f32>(0.0);\n    out.emissive = vec3<f32>(2.0, 0.0, 0.0) * smoothstep(0.1, 0.4, in.info.x);\n    return out;\n}");
    app.world.resource_mut::<Gpu>().shaders.add_text("game::wrong", "fn grass(s: Surface, in: Blade) -> Surface { return nothing; }");
    level(&mut app);
    app.world.spawn((Transform::from_xyz(0.0, 1.2, 3.0).looking_at(Vec3::new(0.0, 0.0, 0.0), Vec3::Y), Camera::default()));
    app.world.spawn((Transform::IDENTITY.looking_at(Vec3::new(-0.4, -1.0, -0.5), Vec3::Y), crate::render::DirectionalLight::default()));
    // Few blades and no thatch, as a card of software takes its time.
    let set = Grass { thatch: 0.0, far: 12.0, quality: 1.0, tall: 0.8, wind: 3.0, dry: 0.0, green: Color::rgb(0.05, 0.4, 0.03), ground: Color::rgb(0.05, 0.4, 0.03), ..Default::default() };
    let grass = app.world.spawn((Transform::IDENTITY, set.clone()));
    until_ready(&mut app, grass);
    grown_up(&mut app);
    let (green, red) = picture(&mut app, "green");
    assert!(green > 0.05 && red < 0.02, "{green} green and {red} red");
    let state = self::state(&app, grass);
    assert!(state.blades > 5_000 && state.triangles > state.blades, "{state:?}");
    app.world.get_mut::<Grass>(grass).unwrap().shader = "game::embers".into();
    let (_, red) = picture(&mut app, "embers");
    assert!(red > 0.08, "{red}");
    // One that is wrong is said, and the grass is as it comes.
    for wrong in ["game::wrong", "game::nothing of the kind"] {
        app.world.get_mut::<Grass>(grass).unwrap().shader = wrong.into();
        let (green, red) = picture(&mut app, "wrong");
        assert!(green > 0.05 && red < 0.02, "{wrong}: {green} green and {red} red");
    }
    // Bare ground hidden under thatch alone.
    *app.world.get_mut::<Grass>(grass).unwrap() = Grass { tall: 0.02, ..set.clone() };
    let bare = picture(&mut app, "bare").0;
    app.world.get_mut::<Grass>(grass).unwrap().thatch = 1.0;
    let under = picture(&mut app, "thatch").0;
    assert!(under > bare + 0.2, "{bare} without it and {under} with it");
    // With nobody to look, the last picture has none of it.
    let looks = app.world.storage::<Camera>().unwrap().entities()[0];
    app.world.get_mut::<Camera>(looks).unwrap().active = false;
    (0..2).for_each(|_| app.update());
    let state = self::state(&app, grass);
    assert_eq!((state.patches, state.blades, state.triangles), (0, 0, 0));
    app.world.get_mut::<Camera>(looks).unwrap().active = true;
    app.world.despawn(grass);
    let gone = picture(&mut app, "gone").0;
    assert!(gone < 0.01, "{gone}");
}
