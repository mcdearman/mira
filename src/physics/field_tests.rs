//! Ground worked out from a function: what is asked of it is asked of its triangles as well,
//! one by one, and the two must agree.

use std::sync::Arc;

use glam::{IVec2, Quat, Vec2, Vec3};

use super::{collide, field::Field, shape::{ray_triangle, Iso, Shape}, *};
use crate::{
    ecs::World,
    noise::{fractal2, Dice},
    time::{Time, TimePlugin},
    transform::TransformPlugin,
};

fn high(p: Vec2) -> f32 {
    fractal2(p / 60.0, 0, 4, 0.5, 7) * 22.0
}

fn hills() -> Field {
    Field::new(2.0, high).no_higher_than(40.0)
}

/// Its two triangles over a square, from the function and nothing else.
fn triangles(at: IVec2) -> [[Vec3; 3]; 2] {
    let corner = |x: i32, z: i32| {
        let p = (at + IVec2::new(x, z)).as_vec2() * 2.0;
        Vec3::new(p.x, high(p), p.y)
    };
    [[corner(0, 0), corner(0, 1), corner(1, 0)], [corner(1, 0), corner(0, 1), corner(1, 1)]]
}

fn near(p: Vec3, squares: i32) -> impl Iterator<Item = [Vec3; 3]> {
    let middle = (Vec2::new(p.x, p.z) / 2.0).floor().as_ivec2();
    (-squares..=squares).flat_map(move |z| (-squares..=squares).flat_map(move |x| triangles(middle + IVec2::new(x, z))))
}

#[test]
fn a_ray_meets_the_ground_where_its_triangles_are() {
    let field = Shape::Field(Arc::new(hills()));
    let mut dice = Dice::new(3);
    let (mut met, mut missed) = (0, 0);
    for _ in 0..1500 {
        let place = Vec2::new(dice.between(-900.0, 900.0), dice.between(-900.0, 900.0));
        let from = Vec3::new(place.x, high(place) + dice.between(1.0, 12.0), place.y);
        let dir = Vec3::new(dice.between(-1.0, 1.0), dice.between(-1.0, 0.25), dice.between(-1.0, 1.0)).normalize();
        let hit = field.ray(&Iso::IDENTITY, from, dir, 40.0);
        let want = near(from, 21).filter_map(|[a, b, c]| ray_triangle(from, dir, a, b, c)).filter(|hit| hit.0 <= 40.0).min_by(|a, b| a.0.total_cmp(&b.0));
        match (hit, want) {
            (Some((t, up)), Some((want, normal))) => {
                assert!((t - want).abs() < 0.02 && up.dot(normal) > 0.999, "{t} {want} {up} {normal}");
                met += 1;
            }
            (None, None) => missed += 1,
            // By a hair at the end of it.
            (one, other) => assert!((one.or(other).unwrap().0 - 40.0).abs() < 0.05, "{one:?} {other:?}"),
        }
    }
    assert!(met > 500 && missed > 100, "{met} {missed}");
}

#[test]
fn no_ray_straight_down_goes_between_two_triangles() {
    let field = Shape::Field(Arc::new(hills()));
    let iso = Iso::new(Vec3::new(5.0, -3.0, 11.0), Quat::IDENTITY);
    for n in 0..4000 {
        // On corners, along edges, on the cut and anywhere.
        let place = match n % 4 {
            0 => Vec2::new((n / 4) as f32 * 2.0, 40.0),
            1 => Vec2::new(n as f32 * 0.37, 40.0),
            2 => Vec2::new(n as f32 * 0.011, 2.0 - n as f32 * 0.011),
            _ => Vec2::new(n as f32 * 0.731, n as f32 * 0.317 - 300.0),
        };
        let from = Vec3::new(place.x + 5.0, 100.0, place.y + 11.0);
        let (t, up) = field.ray(&iso, from, Vec3::NEG_Y, 1e4).expect("the ground is under everything");
        assert!(up.y > 0.1);
        let Shape::Field(own) = &field else { unreachable!() };
        assert!((100.0 - t + 3.0 - own.at(place).0).abs() < 0.01);
    }
}

#[test]
fn a_ray_leaves_the_ground_it_starts_on_and_is_stopped_by_that_it_starts_in() {
    let field = Shape::Field(Arc::new(Field::new(2.0, |_| 1.0).no_higher_than(1.0)));
    assert!(field.ray(&Iso::IDENTITY, Vec3::new(3.0, 0.99999, 3.0), Vec3::Y, 1e6).is_none());
    assert_eq!(field.ray(&Iso::IDENTITY, Vec3::new(3.0, -4.0, 3.0), Vec3::NEG_Y, 10.0), Some((0.0, Vec3::Y)));
    // A thousand kilometres up is past the top at once, and not walked square by square.
    assert!(field.ray(&Iso::IDENTITY, Vec3::new(3.0, 2.0, 3.0), Vec3::new(0.8, 0.6, 0.0), 1e9).is_none());
}

#[test]
fn a_ball_touches_what_its_triangles_would_have_it_touch() {
    let field = Shape::Field(Arc::new(hills()));
    let mut dice = Dice::new(9);
    let mut touched = 0;
    for _ in 0..1500 {
        let place = Vec2::new(dice.between(-500.0, 500.0), dice.between(-500.0, 500.0));
        let radius = dice.between(0.2, 3.0);
        let middle = Vec3::new(place.x, high(place) + radius * dice.between(0.6, 1.3) + 0.1, place.y);
        let depth = near(middle, 4).map(|[a, b, c]| radius - middle.distance(closest_on_triangle(middle, a, b, c))).fold(f32::MIN, f32::max);
        let mut met = Vec::new();
        collide::contact(&Shape::sphere(radius), &Iso::new(middle, Quat::IDENTITY), &field, &Iso::IDENTITY, &mut met);
        let deepest = met.iter().flat_map(|m| &m.points).map(|p| p.1).fold(f32::MIN, f32::max);
        if depth > -MARGIN + 1e-3 {
            assert!((deepest - depth).abs() < 2e-3, "{deepest} {depth}");
            assert!(met.iter().all(|m| m.normal.y < 0.0), "the ground is below: {met:?}");
            touched += 1;
        } else if depth < -MARGIN - 1e-3 {
            assert!(met.is_empty());
        }
    }
    assert!(touched > 300, "{touched}");
}

/// A game with one piece of worked-out ground and something falling on it.
fn falls(field: Field, body: Collider, at: Vec3, speed: Vec3, steps: usize, mut see: impl FnMut(&World, Entity, usize)) -> (Transform, RigidBody) {
    let mut app = App::new();
    app.add_plugins(TimePlugin).add_plugins(TransformPlugin).add_plugins(PhysicsPlugin);
    app.world.spawn((Transform::IDENTITY, Grown { collider: Collider::new(Shape::Field(Arc::new(field))), at: Vec3::ZERO }));
    app.world.resource_mut::<Time>().set_fixed_step(Some(std::time::Duration::from_secs_f64(1.0 / 60.0)));
    let thing = app.world.spawn((Transform::from_translation(at), RigidBody::dynamic().with_velocity(speed), body));
    for step in 0..steps {
        app.update();
        see(&app.world, thing, step);
    }
    (*app.world.get::<Transform>(thing).unwrap(), app.world.get::<RigidBody>(thing).unwrap().clone())
}

#[test]
fn a_box_put_down_kilometres_away_lies_there_at_once() {
    // At a hundred kilometres a number is good to a centimetre and no better: it lies there, and
    // not quite still.
    for (at, still) in [(Vec2::new(8_000.0, -6_400.0), true), (Vec2::new(100_000.0, -64_000.0), false)] {
        put_down(at, still);
    }
}

fn put_down(at: Vec2, still: bool) {
    let flat = |p: Vec2| high(p) * 0.15;
    let (rests, body) = falls(Field::new(2.0, flat), Collider::cuboid(Vec3::new(0.6, 0.4, 0.5)), Vec3::new(at.x, flat(at) + 2.0, at.y), Vec3::ZERO, 60 * 8, |_, _, _| {});
    let (high, up) = Field::new(2.0, flat).at(Vec2::new(rests.translation.x, rests.translation.z));
    let over = (rests.translation.y - high) * up.y;
    assert!((0.34..0.46).contains(&over), "{over} over the ground");
    assert!(body.is_sleeping() || !still, "it lies still: {} {}", body.linear_velocity, body.angular_velocity);
}

#[test]
fn nothing_falls_through_however_fast_it_comes() {
    for speed in [60.0, 400.0] {
        let (rests, _) = falls(hills(), Collider::sphere(0.3), Vec3::new(3.0, 60.0, -8.0), Vec3::new(20.0, -speed, 5.0), 60 * 5, |world, thing, _| {
            let at = world.get::<Transform>(thing).unwrap().translation;
            assert!(at.y > high(Vec2::new(at.x, at.z)) - speed / 60.0 - 0.5, "{at}");
        });
        assert!(rests.translation.y > high(Vec2::new(rests.translation.x, rests.translation.z)) + 0.1);
    }
}

#[test]
fn what_the_ground_is_raised_over_climbs_out_and_is_not_thrown() {
    let mut fastest = 0.0f32;
    let (rests, _) = falls(Field::new(2.0, |_| 30.0), Collider::cuboid(Vec3::splat(0.5)), Vec3::ZERO, Vec3::ZERO, 60 * 12, |world, thing, _| fastest = fastest.max(world.get::<RigidBody>(thing).unwrap().linear_velocity.length()));
    assert!((rests.translation.y - 30.5).abs() < 0.05, "{}", rests.translation);
    assert!(fastest < 9.0, "{fastest} m/s");
}

#[test]
fn a_ball_rolls_over_level_ground_and_meets_no_seams() {
    let mut most = 0.0f32;
    falls(Field::new(2.0, |_| 0.0), Collider::sphere(0.4), Vec3::new(0.3, 0.4, 0.1), Vec3::new(31.0, 0.0, 17.0), 60 * 6, |world, thing, _| most = most.max((world.get::<Transform>(thing).unwrap().translation.y - 0.4).abs()));
    assert!(most < 0.004, "it hopped {most} m");
}

#[test]
fn a_ball_as_large_as_a_hill_does_not_hold_the_game_up() {
    let field = Shape::Field(Arc::new(hills()));
    for radius in [150.0, 4e4, 1e9] {
        let since = std::time::Instant::now();
        let mut met = Vec::new();
        collide::contact(&Shape::sphere(radius), &Iso::new(Vec3::Y * (radius + high(Vec2::ZERO) - 0.2), Quat::IDENTITY), &field, &Iso::IDENTITY, &mut met);
        assert!(!met.is_empty() && since.elapsed().as_secs_f32() < 2.0, "{radius}: {} met in {:?}", met.len(), since.elapsed());
    }
}

#[test]
fn a_scene_neither_keeps_it_nor_offers_it() {
    use crate::reflect::{Reflect, Schema, Value};
    let Schema::Enum { variants, .. } = Shape::schema() else { panic!("a shape is one of several") };
    assert!(variants.len() == 6 && variants.iter().all(|(name, _)| *name != "Field"));
    assert_eq!(Shape::Field(Arc::new(hills())).to_value(), Value::Null);
}

/// What it costs: `cargo test --release --lib field_costs -- --ignored --nocapture`.
#[test]
#[ignore = "a measurement"]
fn field_costs() {
    let field = Shape::Field(Arc::new(hills()));
    let each = |what: &str, count: u32, work: &mut dyn FnMut(f32)| {
        let since = std::time::Instant::now();
        (0..count).for_each(|n| work(n as f32));
        println!("{what}: {:.2} us", since.elapsed().as_secs_f64() * 1e6 / f64::from(count));
    };
    let Shape::Field(own) = &field else { unreachable!() };
    each("a block, new", 400, &mut |n| {
        own.block(IVec2::new(n as i32, 900));
    });
    let mut out = Vec::new();
    for warm in ["first", "again"] {
        each(&format!("a wheel's ray, {warm}"), 20_000, &mut |n| {
            let place = Vec2::new(n * 0.01, 3.0);
            field.ray(&Iso::IDENTITY, Vec3::new(place.x, high(place) + 0.7, place.y), Vec3::NEG_Y, 1.0).unwrap();
        });
        for (what, shape) in [("ball", Shape::sphere(0.5)), ("capsule", Shape::capsule(1.8, 0.35)), ("box", Shape::cuboid(Vec3::new(0.9, 0.4, 2.2)))] {
            each(&format!("a {what}, {warm}"), 20_000, &mut |n| {
                out.clear();
                let place = Vec2::new(n * 0.01, 40.0);
                collide::contact(&shape, &Iso::new(Vec3::new(place.x, high(place) + 0.45, place.y), Quat::IDENTITY), &field, &Iso::IDENTITY, &mut out);
            });
        }
        each(&format!("a ray of 200 m along the ground, {warm}"), 300, &mut |n| {
            field.ray(&Iso::IDENTITY, Vec3::new(n * 0.3, 14.0, n), Vec3::new(1.0, -0.02, 0.3).normalize(), 200.0);
        });
    }
    // The other way of doing it: a mesh collider for each of the finest pieces.
    let mesh = crate::land::pieces::mesh(crate::land::pieces::Piece { level: 0, at: IVec2::ZERO }, &crate::land::pieces::Cut::default(), &high, &|_, up| crate::land::pieces::Paint { up, color: [1.0; 3], uv: [0.0; 2] });
    each("a mesh collider of one piece, made", 5, &mut |_| {
        TriMesh::from_mesh(&mesh);
    });
}
