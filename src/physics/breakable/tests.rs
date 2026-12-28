use std::time::{Duration, Instant};

use glam::Vec3;

use super::*;
use crate::{
    app::App,
    assets::Assets,
    physics::{vehicle::Vehicle, PhysicsPlugin},
    render::{MadeOf, Mesh, Mesh3d},
    time::{Time, TimePlugin},
    transform::{Children, TransformPlugin},
};

/// The physics and nothing else, with no window, on the ground.
pub(crate) fn app() -> App {
    let mut app = App::new();
    app.add_plugins(TimePlugin).add_plugins(TransformPlugin).insert_resource(FixedTime::from_hz(60.0)).add_plugins(PhysicsPlugin);
    app.world.resource_mut::<Time>().set_fixed_step(Some(Duration::from_secs_f64(1.0 / 60.0)));
    app.world.spawn((Transform::IDENTITY, Collider::ground()));
    app
}

pub(crate) fn run(app: &mut App, seconds: f32) {
    for _ in 0..(seconds * 60.0).round() as usize {
        app.update();
    }
}

pub(crate) fn pieces(app: &App) -> Vec<Entity> {
    app.world.storage::<Piece>().map_or(Vec::new(), |all| all.entities().to_vec())
}

fn put(app: &mut App, breakable: Breakable, at: Vec3) -> Entity {
    app.world.spawn((Transform::from_translation(at), breakable))
}

fn ball(app: &mut App, at: Vec3, velocity: Vec3, mass: f32) -> Entity {
    app.world.spawn((Transform::from_translation(at), Collider::sphere(0.05), RigidBody::dynamic().with_mass(mass).with_velocity(velocity)))
}

pub(crate) fn mass_of(app: &App, entity: Entity) -> f32 {
    let (body, collider) = (app.world.get::<RigidBody>(entity).unwrap(), app.world.get::<Collider>(entity).unwrap());
    body.mass_with(collider)
}

/// The lowest any piece reaches, and the fastest any goes.
pub(crate) fn lowest_and_fastest(app: &App) -> (f32, f32) {
    let (mut low, mut fast) = (f32::MAX, 0.0f32);
    for piece in pieces(app) {
        let (t, c) = (app.world.get::<Transform>(piece).unwrap(), app.world.get::<Collider>(piece).unwrap());
        low = low.min(c.shapes[0].1.aabb(&Iso::new(t.translation, t.rotation)).min.y);
        fast = fast.max(app.world.get::<RigidBody>(piece).unwrap().linear_velocity.length());
    }
    (low, fast)
}

fn y(app: &App, entity: Entity) -> f32 {
    app.world.get::<Transform>(entity).unwrap().translation.y
}

#[test]
fn a_breakable_is_given_a_box_a_body_and_a_plain_look_of_its_stuff() {
    let mut app = app();
    app.world.insert_resource(Assets::<Mesh>::default());
    let crate_box = app.world.spawn(Breakable::crate_box());
    run(&mut app, 0.05);
    assert!(matches!(app.world.get::<Collider>(crate_box).unwrap().shapes[0].1, Shape::Cuboid { half } if half == Vec3::splat(0.4)));
    let mass = mass_of(&app, crate_box);
    assert!((40.0..60.0).contains(&mass), "a crate of boards, not of solid wood: {mass} kg");
    let look = app.world.get::<Children>(crate_box).and_then(|below| below.iter().find(|c| app.world.has::<Mesh3d>(*c))).expect("a look");
    assert_eq!(app.world.get::<MadeOf>(look).unwrap().what, "wood");
    // A pane stays where it is.
    let pane = put(&mut app, Breakable::pane(), Vec3::new(3.0, 1.0, 0.0));
    run(&mut app, 0.5);
    assert!(!app.world.has::<RigidBody>(pane) && y(&app, pane) == 1.0);
}

#[test]
fn a_crate_dropped_low_holds_and_one_dropped_from_high_bursts_into_boards_of_its_weight() {
    let mut app = app();
    let low = put(&mut app, Breakable::crate_box(), Vec3::new(-3.0, 0.7, 0.0));
    let high = put(&mut app, Breakable::crate_box(), Vec3::new(3.0, 8.0, 0.0));
    run(&mut app, 0.1);
    let weight = mass_of(&app, high);
    run(&mut app, 2.0);
    assert!(app.world.contains_entity(low), "dropped thirty centimetres, it holds");
    assert!(!app.world.contains_entity(high), "dropped eight metres, it breaks");
    let all = pieces(&app);
    assert!(all.len() >= 10, "into boards: {}", all.len());
    let total: f32 = all.iter().map(|p| mass_of(&app, *p)).sum();
    assert!((total - weight).abs() < weight * 0.03, "they weigh what it did: {total} of {weight}");
    // Boards: long and thin.
    let thin = all.iter().filter(|p| {
        let Shape::Convex(hull) = &app.world.get::<Collider>(**p).unwrap().shapes[0].1 else { return false };
        let b = Aabb::from_points(hull.points.iter().copied());
        let size = b.max - b.min;
        size.min_element() < 0.03 && size.max_element() > 0.15
    });
    assert!(thin.count() * 2 > all.len(), "most are boards and splinters");
}

#[test]
fn a_pane_shatters_at_a_thrown_stone_and_its_shards_fall_and_go() {
    let mut app = app();
    let pane = put(&mut app, Breakable { linger: 2.0, ..Breakable::pane() }, Vec3::new(0.0, 1.25, 0.0));
    run(&mut app, 0.1);
    // A stone of 200 grams at 12 metres a second.
    let stone = ball(&mut app, Vec3::new(0.2, 1.4, 1.0), Vec3::new(0.0, 0.0, -12.0), 0.2);
    run(&mut app, 0.3);
    assert!(!app.world.contains_entity(pane), "it shatters");
    let shards = pieces(&app);
    assert!(shards.len() >= 15, "into shards: {}", shards.len());
    assert!(app.world.get::<Transform>(stone).unwrap().translation.z < -0.2, "the stone goes on through");
    run(&mut app, 1.5);
    let (low, _) = lowest_and_fastest(&app);
    assert!(low > -0.02 && low < 0.05, "they fall to the ground, and not into it further than contacts are kept: {low}");
    run(&mut app, 1.5);
    assert!(pieces(&app).is_empty(), "shards that small go when their time is up");
}

#[test]
fn a_gentle_touch_does_not_break_a_pane() {
    let mut app = app();
    let pane = put(&mut app, Breakable::pane(), Vec3::new(0.0, 1.25, 0.0));
    run(&mut app, 0.1);
    ball(&mut app, Vec3::new(0.0, 1.25, 0.3), Vec3::new(0.0, 0.0, -1.0), 0.2);
    run(&mut app, 1.0);
    assert!(app.world.contains_entity(pane));
}

#[test]
fn pieces_go_on_as_the_whole_was_going_and_burst_out_from_where_it_was_hit() {
    let mut app = app();
    let block = put(&mut app, Breakable { strength: 500.0, again: 0, ..Breakable::default() }, Vec3::new(0.0, 5.0, 0.0));
    run(&mut app, 0.05);
    app.world.get_mut::<RigidBody>(block).unwrap().linear_velocity = Vec3::new(3.0, 0.0, 0.0);
    let mass = mass_of(&app, block);
    let top = Vec3::new(0.0, 5.5, 0.0);
    let hit = Hit { impulse: 500.0 + mass * 4.0, at: top, push: Vec3::NEG_Y, by: None, blast: false };
    break_one(&mut app.world, block, hit, &[]);
    let all = pieces(&app);
    let velocity = |p: &Entity| app.world.get::<RigidBody>(*p).unwrap().linear_velocity;
    let momentum: Vec3 = all.iter().map(|p| velocity(p) * mass_of(&app, *p)).sum();
    let total: f32 = all.iter().map(|p| mass_of(&app, *p)).sum();
    let mean = momentum / total;
    assert!((total - mass).abs() < mass * 0.01, "{total} {mass}");
    assert!(mean.x > 2.7 && mean.x < 3.3, "going on its way: {mean}");
    let out = all.iter().filter(|p| (velocity(p) - Vec3::new(3.0, 0.0, 0.0)).dot(app.world.get::<Transform>(**p).unwrap().translation - top) > 0.0).count();
    assert!(out * 10 >= all.len() * 9, "bursting out from the hit: {out} of {}", all.len());
    // Those nearest the hit go fastest.
    let burst = |p: &Entity| (velocity(p) - Vec3::new(3.0, 0.0, 0.0)).length();
    let by_height = |a: &&Entity, b: &&Entity| y(&app, **a).total_cmp(&y(&app, **b));
    let (high, low) = (all.iter().max_by(by_height).unwrap(), all.iter().min_by(by_height).unwrap());
    assert!(burst(high) > burst(low), "{} {}", burst(high), burst(low));
}

#[test]
fn what_runs_into_it_goes_on_through_and_nothing_is_made_from_nothing() {
    let mut app = app();
    let block = put(&mut app, Breakable { strength: 300.0, again: 0, moves: true, ..Breakable::brick(Vec3::new(0.5, 0.4, 0.25)) }, Vec3::new(0.0, 0.2, 0.0));
    run(&mut app, 1.0);
    let ram = app.world.spawn((Transform::from_xyz(0.0, 0.2, 2.0), Collider::cuboid(Vec3::splat(0.15)), RigidBody::dynamic().with_mass(400.0).with_velocity(Vec3::new(0.0, 0.0, -10.0))));
    let before = 400.0 * 10.0;
    run(&mut app, 0.3);
    assert!(!app.world.contains_entity(block));
    let ram_v = app.world.get::<RigidBody>(ram).unwrap().linear_velocity;
    assert!(ram_v.z < -5.0, "it goes on through, slowed: {ram_v}");
    let after = -ram_v.z * 400.0 + pieces(&app).iter().map(|p| -app.world.get::<RigidBody>(*p).unwrap().linear_velocity.z * mass_of(&app, *p)).sum::<f32>();
    assert!(after < before * 1.05, "no more is going that way than came: {after} of {before}");
}

#[test]
fn what_rested_on_it_falls_when_it_breaks() {
    let mut app = app();
    // A shelf of thick glass held flat, with a crate asleep on it.
    let shelf = put(&mut app, Breakable { size: Vec3::new(1.2, 0.02, 0.8), strength: 60.0, ..Breakable::pane() }, Vec3::new(0.0, 1.0, 0.0));
    let on = put(&mut app, Breakable::crate_box(), Vec3::new(0.0, 1.415, 0.0));
    run(&mut app, 1.5);
    assert!(app.world.get::<RigidBody>(on).unwrap().is_sleeping(), "it sleeps there");
    assert!(y(&app, on) > 1.39, "{}", y(&app, on));
    // A hammer of ten kilograms from below.
    ball(&mut app, Vec3::new(0.5, 0.6, 0.0), Vec3::new(0.0, 12.0, 0.0), 10.0);
    run(&mut app, 1.0);
    assert!(!app.world.contains_entity(shelf));
    assert!(!app.world.contains_entity(on) || y(&app, on) < 0.6, "the crate falls");
}

#[test]
fn rubble_settles_without_jitter_or_sinking_into_the_ground() {
    let mut app = app();
    // A block of stone broken where it lies, its big pieces breaking again as they land.
    let block = put(&mut app, Breakable { size: Vec3::new(1.0, 0.6, 0.6), ..Breakable::default() }, Vec3::new(0.0, 0.5, 0.0));
    run(&mut app, 0.05);
    let hit = Hit { impulse: 4000.0, at: Vec3::new(0.3, 0.8, 0.0), push: Vec3::NEG_Y, by: None, blast: false };
    break_one(&mut app.world, block, hit, &[]);
    run(&mut app, 6.0);
    let all = pieces(&app);
    assert!(all.len() >= 8);
    // How long the last piece takes to settle differs a little from machine to machine (a Mac's
    // last one was still going at 7 cm/s at six seconds): up to four seconds more, to be still.
    for _ in 0..4 * 60 {
        let asleep = all.iter().filter(|p| app.world.get::<RigidBody>(**p).is_some_and(|b| b.is_sleeping())).count();
        if lowest_and_fastest(&app).1 < 0.05 && asleep * 10 >= all.len() * 9 {
            break;
        }
        run(&mut app, 1.0 / 60.0);
    }
    let (low, fast) = lowest_and_fastest(&app);
    assert!(low > -0.02, "nothing sinks into the ground further than contacts are kept: {low}");
    assert!(fast < 0.05, "and nothing jitters: {fast}");
    let asleep = all.iter().filter(|p| app.world.get::<RigidBody>(**p).unwrap().is_sleeping()).count();
    assert!(asleep * 10 >= all.len() * 9, "it has all come to rest: {asleep} of {}", all.len());
    // And stays as it came to rest.
    let before: Vec<Vec3> = all.iter().map(|p| app.world.get::<Transform>(*p).unwrap().translation).collect();
    run(&mut app, 2.0);
    for (p, was) in all.iter().zip(before) {
        assert!(app.world.get::<Transform>(*p).unwrap().translation.distance(was) < 0.01);
    }
}

#[test]
fn big_pieces_can_break_again_and_small_ones_cannot() {
    let mut app = app();
    let block = put(&mut app, Breakable { again: 1, pieces: 6, ..Breakable::default() }, Vec3::new(0.0, 0.5, 0.0));
    run(&mut app, 0.05);
    break_one(&mut app.world, block, Hit { impulse: 3000.0, at: Vec3::new(0.0, 1.0, 0.0), push: Vec3::NEG_Y, by: None, blast: false }, &[]);
    let all = pieces(&app);
    let again: Vec<Entity> = all.iter().copied().filter(|p| app.world.has::<Breakable>(*p)).collect();
    assert!(!again.is_empty(), "some can break again");
    let b = app.world.get::<Breakable>(again[0]).unwrap();
    assert!(b.again == 0 && b.strength < 1500.0 && b.strength > 0.0, "{b:?}");
    assert!(all.iter().filter(|p| app.world.get::<Piece>(**p).unwrap().litres < 2.0).all(|p| !app.world.has::<Breakable>(*p)));
}

#[test]
fn a_wall_laid_stands_still_by_itself() {
    let mut app = app();
    let wall = app.world.spawn((Transform::IDENTITY, Wall::default()));
    run(&mut app, 0.05);
    let laid: Vec<(Entity, Vec3)> = app.world.get::<wall::Laid>(wall).unwrap().blocks().iter().map(|(e, p, _)| (*e, *p)).collect();
    assert!(laid.len() >= 25 && laid.len() <= 60, "{}", laid.len());
    run(&mut app, 1.0);
    for (block, at) in &laid {
        assert_eq!(app.world.get::<Transform>(*block).unwrap().translation, *at, "laid asleep, it does not stir");
    }
    // Woken all at once, as if something had come, it settles as it would and is still.
    for (block, _) in &laid {
        app.world.get_mut::<RigidBody>(*block).unwrap().wake();
    }
    run(&mut app, 3.0);
    for (block, at) in &laid {
        let now = app.world.get::<Transform>(*block).unwrap().translation;
        assert!(now.distance(*at) < 0.015, "{at} went to {now}");
        assert!(app.world.get::<RigidBody>(*block).unwrap().is_sleeping());
    }
}

#[test]
fn a_wall_moved_before_play_is_laid_again_where_it_is() {
    let mut app = app();
    let wall = app.world.spawn((Transform::IDENTITY, Wall::default()));
    app.update();
    let first = app.world.get::<wall::Laid>(wall).unwrap().blocks()[0].0;
    app.world.get_mut::<Transform>(wall).unwrap().translation = Vec3::new(5.0, 0.0, 0.0);
    app.world.get_mut::<Wall>(wall).unwrap().size.x = 4.0;
    app.update();
    let laid = app.world.get::<wall::Laid>(wall).unwrap().blocks();
    assert!(!app.world.contains_entity(first) && laid.iter().all(|(_, p, _)| p.x > 2.9 && p.x < 7.1));
    app.world.despawn(wall);
    assert!(app.world.storage::<Breakable>().is_none_or(|all| all.entities().is_empty()), "its blocks go with it");
}

#[test]
fn a_car_at_fifty_kilometres_an_hour_goes_through_a_brick_wall() {
    let mut app = app();
    let wall = app.world.spawn((Transform::IDENTITY, Wall::default()));
    let car = app.world.spawn((Transform::from_xyz(0.0, 0.6, 7.0), Vehicle::car()));
    run(&mut app, 0.05);
    let laid: Vec<(Entity, Vec3)> = app.world.get::<wall::Laid>(wall).unwrap().blocks().iter().map(|(e, p, _)| (*e, *p)).collect();
    app.world.get_mut::<RigidBody>(car).unwrap().linear_velocity = Vec3::new(0.0, 0.0, -50.0 / 3.6);
    run(&mut app, 2.5);
    let at = app.world.get::<Transform>(car).unwrap().translation;
    let knocked = laid.iter().filter(|(block, was)| app.world.get::<Transform>(*block).is_none_or(|t| t.translation.distance(*was) > 0.3)).count();
    assert!(at.z < -1.5, "the car is through: {at}");
    assert!(knocked >= 12, "and has knocked a hole: {knocked} of {}", laid.len());
    let speed = app.world.get::<RigidBody>(car).unwrap().linear_velocity.length();
    assert!(speed.is_finite() && speed < 14.0);
}

#[test]
fn settings_past_reason_are_taken_within_it() {
    let mut app = app();
    let odd = Breakable { size: Vec3::new(f32::NAN, 1e9, -3.0), strength: f32::INFINITY, pieces: 9999, linger: f32::NAN, hollow: 50.0, again: 40, ..Breakable::default() };
    let set = Set::of(&odd);
    assert!(set.size == Vec3::ONE && set.pieces == 64 && set.again <= 3 && set.linger == 0.0 && set.hollow <= 0.45, "{set:?}");
    let odd = put(&mut app, odd, Vec3::new(0.0, 2.0, 0.0));
    run(&mut app, 0.5);
    break_one(&mut app.world, odd, Hit { impulse: f32::MAX, at: Vec3::new(0.0, 2.0, 0.0), push: Vec3::NAN, by: None, blast: true }, &[]);
    run(&mut app, 1.0);
    for p in pieces(&app) {
        let t = app.world.get::<Transform>(p).unwrap();
        assert!(t.translation.is_finite() && t.rotation.is_finite());
    }
}

#[test]
fn the_features_are_there_to_put_down() {
    let mut app = app();
    for name in ["Glass pane", "Crate", "Wall"] {
        let made = crate::feature::place(&mut app.world, name, Vec3::new(0.0, 0.0, 4.0));
        assert!(made.is_ok(), "{name}: {made:?}");
    }
    run(&mut app, 0.5);
}

/// Times a thing's breaking, and a frame with two hundred pieces resting. Run it in release:
/// `cargo test --release -p mira --lib -- --ignored what_breaking_costs --nocapture`.
#[test]
#[ignore]
fn what_breaking_costs() {
    let mut app = app();
    let time_one = |app: &mut App, breakable: Breakable| {
        let thing = put(app, breakable, Vec3::new(0.0, 3.0, 0.0));
        app.update();
        let top = Vec3::new(0.1, 3.5, 0.1);
        let started = Instant::now();
        break_one(&mut app.world, thing, Hit { impulse: 1e5, at: top, push: Vec3::NEG_Y, by: None, blast: false }, &[]);
        let took = started.elapsed();
        let made = pieces(app).len();
        for p in pieces(app) {
            app.world.despawn(p);
        }
        (took, made)
    };
    for _ in 0..3 {
        let (crate_took, crate_made) = time_one(&mut app, Breakable::crate_box());
        let (pane_took, pane_made) = time_one(&mut app, Breakable::pane());
        let (stone_took, stone_made) = time_one(&mut app, Breakable { pieces: 24, ..Breakable::default() });
        let (wall_took, wall_made) = time_one(&mut app, Breakable { size: Vec3::new(3.0, 2.0, 0.25), pieces: 40, ..Breakable::default() });
        let (brick_took, brick_made) = time_one(&mut app, Breakable::brick(Vec3::new(0.5, 0.25, 0.25)));
        eprintln!("crate {crate_took:?} ({crate_made}), pane {pane_took:?} ({pane_made}), stone block {stone_took:?} ({stone_made}), stone wall in one {wall_took:?} ({wall_made}), brick {brick_took:?} ({brick_made})");
    }
    // Two hundred pieces fallen in a heap, and the frames they take: settling, and once at rest.
    let started = Instant::now();
    for _ in 0..60 {
        app.update();
    }
    eprintln!("a frame with nothing but the ground {:?}", started.elapsed() / 60);
    let mut layer = 0;
    while pieces(&app).len() < 200 {
        for k in 0..4 {
            let x = k as f32 * 1.3 - 2.0;
            let height = 0.5 + layer as f32 * 1.1;
            let thing = put(&mut app, Breakable { pieces: 10, again: 0, linger: 0.0, ..Breakable::default() }, Vec3::new(x, height, 0.0));
            app.update();
            break_one(&mut app.world, thing, Hit { impulse: 3000.0, at: Vec3::new(x, height + 0.5, 0.0), push: Vec3::NEG_Y, by: None, blast: false }, &[]);
        }
        layer += 1;
    }
    let made = pieces(&app).len();
    let frame = |app: &mut App, frames: u32| {
        let started = Instant::now();
        for _ in 0..frames {
            app.update();
        }
        started.elapsed() / frames
    };
    let settling = frame(&mut app, 60);
    run(&mut app, 20.0);
    let resting = frame(&mut app, 60);
    let asleep = pieces(&app).iter().filter(|p| app.world.get::<RigidBody>(**p).unwrap().is_sleeping()).count();
    eprintln!("{made} pieces: a frame while they settle {settling:?}; 20 s on, with {asleep} asleep, {resting:?}");
    for p in pieces(&app) {
        // Where it is between steps is not where it is, while it is drawn smoothly.
        app.world.remove::<Interpolate>(p);
        let at = app.world.get::<Transform>(p).map(|t| (t.translation, t.rotation)).unwrap();
        let body = app.world.get_mut::<RigidBody>(p).unwrap();
        (body.sleeping, body.slept_at, body.linear_velocity, body.angular_velocity) = (true, Some(at), Vec3::ZERO, Vec3::ZERO);
    }
    let asleep = frame(&mut app, 60);
    let still_asleep = pieces(&app).iter().filter(|p| app.world.get::<RigidBody>(**p).unwrap().is_sleeping()).count();
    eprintln!("a frame with all {made} put to sleep where they lie {asleep:?} ({still_asleep} asleep after)");
    for p in pieces(&app) {
        app.world.get_mut::<RigidBody>(p).unwrap().wake();
    }
    let woken = frame(&mut app, 1);
    eprintln!("a frame with all of them woken where they rest on each other {woken:?}");
}
