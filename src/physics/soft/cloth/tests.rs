use std::time::Duration;

use glam::{Vec2, Vec3};

use super::*;
use crate::{
    app::App,
    assets::Assets,
    ecs::{Entity, World},
    physics::{wind::Wind, Collider, PhysicsPlugin, RigidBody},
    render::Mesh,
    time::{FixedTime, Time, TimePlugin},
    transform::{Transform, TransformPlugin},
};

/// The physics and nothing else, with no window, the ground at nought and still air.
fn app() -> App {
    let mut app = App::new();
    app.add_plugins(TimePlugin).add_plugins(TransformPlugin).insert_resource(FixedTime::from_hz(60.0)).add_plugins(PhysicsPlugin);
    app.world.resource_mut::<Time>().set_fixed_step(Some(Duration::from_secs_f64(1.0 / 60.0)));
    app.world.spawn((Transform::IDENTITY, Collider::ground()));
    app.world.spawn(Wind::still());
    app
}

fn blowing(app: &mut App, wind: Wind) {
    let still = app.world.storage::<Wind>().unwrap().entities()[0];
    *app.world.get_mut::<Wind>(still).unwrap() = wind;
}

fn run(app: &mut App, seconds: f32, mut each: impl FnMut(&mut World)) {
    for _ in 0..(seconds * 60.0).round() as usize {
        each(&mut app.world);
        app.update();
    }
}

fn state_of(app: &App, cloth: Entity) -> &ClothState {
    state(app, cloth)
}

fn state(app: &App, cloth: Entity) -> &ClothState {
    app.world.get::<ClothState>(cloth).unwrap()
}

fn fastest(state: &ClothState) -> f32 {
    state.soft.velocities.iter().map(|v| v.length()).fold(0.0, f32::max)
}

/// The points of its edge furthest from its pole, on average.
fn free_edge(state: &ClothState) -> Vec3 {
    let column: Vec<Vec3> = (0..state.down).map(|j| state.points[(j * state.across + state.across - 1) as usize]).collect();
    column.iter().sum::<Vec3>() / column.len() as f32
}

#[test]
fn with_no_wind_a_flag_hangs_still_down_its_pole() {
    let mut app = app();
    let flag = app.world.spawn((Transform::IDENTITY, Cloth::flag()));
    run(&mut app, 14.0, |_| {});
    let state = state(&app, flag);
    let edge = free_edge(state);
    assert!(edge.x < 0.35, "it hangs beside its pole: {edge}");
    assert!(fastest(state) < 0.08, "and still: {}", fastest(state));
    let lowest = state.points.iter().map(|p| p.y).fold(f32::MAX, f32::min);
    assert!(lowest > 5.0 - 1.85 && lowest < 5.0, "no lower than it is long: {lowest}");
}

#[test]
fn in_a_wind_a_flag_flies_out_from_its_pole_and_ripples() {
    let mut app = app();
    // Six metres a second toward +X, the way the flag is laid out.
    blowing(&mut app, Wind { speed: 6.0, toward: 90.0, ..Wind::default() });
    let flag = app.world.spawn((Transform::IDENTITY, Cloth::flag()));
    run(&mut app, 6.0, |_| {});
    let mut moving = 0.0;
    let mut frames = 0.0;
    run(&mut app, 3.0, |world| {
        let state = world.get::<ClothState>(flag).unwrap();
        moving += state.soft.velocities.iter().map(|v| v.length()).sum::<f32>() / state.soft.velocities.len() as f32;
        frames += 1.0;
    });
    let state = state(&app, flag);
    let edge = free_edge(state);
    assert!(edge.x > 1.0, "it flies out downwind: {edge}");
    assert!(edge.y > 5.0 - 1.0, "and not hanging: {edge}");
    assert!(moving / frames > 0.1, "it ripples: {}", moving / frames);
    assert!(state.points.iter().all(|p| p.is_finite() && p.length() < 10.0));
}

#[test]
fn a_flag_is_flown_from_a_solid_pole() {
    let mut app = app();
    app.init_resource::<Assets<Mesh>>();
    let flag = app.world.spawn((Transform::IDENTITY, Cloth::flag()));
    run(&mut app, 0.2, |_| {});
    let collider = app.world.get::<Collider>(flag).unwrap();
    assert!(matches!(collider.shapes[0].1, Shape::Capsule { .. }));
    let parts = app.world.get::<ClothParts>(flag).unwrap();
    let (_, pole, tall) = parts.pole.unwrap();
    assert_eq!(tall, 5.0);
    let highest = app.world.resource::<Assets<Mesh>>().get(pole).unwrap().vertices.iter().map(|v| v.position[1]).fold(f32::MIN, f32::max);
    assert!(highest > 5.0 && highest < 5.3, "{highest}");
}

#[test]
fn a_sheet_dropped_on_a_box_drapes_over_it_and_comes_to_rest() {
    let mut app = app();
    app.world.spawn((Transform::from_xyz(0.0, 0.4, 0.0), Collider::cuboid(Vec3::splat(0.4))));
    let sheet = app.world.spawn((Transform::from_xyz(0.0, 1.2, 0.0), Cloth { width: 1.6, height: 1.6, ..Cloth::sheet() }));
    run(&mut app, 8.0, |_| {});
    let state = state(&app, sheet);
    assert!(fastest(state) < 0.08, "it comes to rest: {}", fastest(state));
    for p in &state.points {
        let inside = p.x.abs() < 0.39 && p.z.abs() < 0.39 && p.y < 0.79 && p.y > 0.0;
        assert!(!inside, "nothing of it is in the box: {p}");
    }
    // On top it lies flat, but for a wrinkle or two where the sides pulled it in.
    let mut top: Vec<f32> = state.points.iter().filter(|p| p.x.abs() < 0.3 && p.z.abs() < 0.3).map(|p| p.y).collect();
    top.sort_by(f32::total_cmp);
    let (middle, highest) = (top[top.len() / 2], top[top.len() - 1]);
    assert!((middle - 0.8).abs() < 0.015 && highest < 0.86, "it lies on top of the box: {middle}, at most {highest}");
    let corner = state.points[0];
    assert!(corner.y < 0.5, "its corners hang down the sides: {corner}");
    // And still at rest a while on: it doesn't creep or jitter.
    let before = state.points.clone();
    run(&mut app, 2.0, |_| {});
    let moved = state_moved(&before, &app.world.get::<ClothState>(sheet).unwrap().points);
    assert!(moved < 0.02, "{moved}");
}

fn state_moved(before: &[Vec3], after: &[Vec3]) -> f32 {
    before.iter().zip(after).map(|(a, b)| a.distance(*b)).fold(0.0, f32::max)
}

/// The closest any two of its points that are not next to each other come.
fn closest_apart(state: &ClothState) -> f32 {
    let mut closest = f32::MAX;
    for (i, a) in state.points.iter().enumerate() {
        for (j, b) in state.points.iter().enumerate().skip(i + 1) {
            let (ai, aj, bi, bj) = (i as u32 % state.across, i as u32 / state.across, j as u32 % state.across, j as u32 / state.across);
            if ai.abs_diff(bi) <= 1 && aj.abs_diff(bj) <= 1 {
                continue;
            }
            closest = closest.min(a.distance(*b));
        }
    }
    closest
}

#[test]
fn a_sheet_folded_in_two_that_falls_keeps_off_itself() {
    let fold = |self_collide: bool| {
        let mut app = app();
        let sheet = app.world.spawn((Transform::from_xyz(0.0, 0.5, 0.0), Cloth { width: 1.2, height: 1.2, bend: 1.0, self_collide, ..Cloth::sheet() }));
        run(&mut app, 1.0 / 60.0, |_| {});
        // Folded over on itself, its far half a grid above its near half, and dropped.
        let state = app.world.get_mut::<ClothState>(sheet).unwrap();
        let (across, down) = (state.across as usize, state.down as usize);
        let half = down.div_ceil(2);
        let rows: Vec<Vec3> = state.soft.positions.clone();
        for j in half..down {
            for i in 0..across {
                let under = rows[(2 * half - 1 - j) * across + i];
                state.soft.positions[j * across + i] = under + Vec3::Y * 0.06;
            }
        }
        state.soft.velocities.iter_mut().for_each(|v| *v = Vec3::ZERO);
        run(&mut app, 3.0, |_| {});
        // How high its far half lies, away from the fold.
        let state = state_of(&app, sheet);
        let over: Vec<f32> = (half + 3..down).flat_map(|j| (2..across - 2).map(move |i| j * across + i)).map(|k| state.points[k].y).collect();
        (over.iter().sum::<f32>() / over.len() as f32, closest_apart(state))
    };
    let (high, apart) = fold(true);
    assert!(high > 0.02 && apart > 0.02, "it lies on itself, a little apart: {high} high, {apart} apart");
    let (low, _) = fold(false);
    assert!(low < 0.01, "where it would go through itself to the ground if it didn't keep off itself: {low}");
}

#[test]
fn a_curtain_is_pushed_aside_by_what_walks_through_it() {
    let mut app = app();
    let curtain = app.world.spawn((Transform::from_xyz(0.0, 2.3, 0.0), Cloth::curtain()));
    run(&mut app, 3.0, |_| {});
    // Someone a metre and three quarters tall walks through it at a walk, along +Z.
    let walker = app.world.spawn((Transform::from_xyz(0.0, 0.9, -1.0), RigidBody::animated(), Collider::capsule(1.75, 0.25)));
    let mut furthest = 0.0f32;
    let mut inside = 0usize;
    run(&mut app, 1.4, |world| {
        world.get_mut::<Transform>(walker).unwrap().translation.z += 1.4 / 60.0;
        let at = world.get::<Transform>(walker).unwrap().translation;
        let state = world.get::<ClothState>(curtain).unwrap();
        furthest = furthest.max(state.points.iter().map(|p| p.z).fold(f32::MIN, f32::max));
        inside += state.points.iter().filter(|p| Vec2::new(p.x - at.x, p.z - at.z).length() < 0.2 && p.y < 1.6 && p.y > 0.2).count();
    });
    assert!(furthest > 0.2, "pushed along as it goes: {furthest}");
    assert!(inside < 10, "and not gone through: {inside}");
    let top = state(&app, curtain).points[0];
    assert!((top.y - 2.3).abs() < 1e-3, "its top stays on its rail: {top}");
}

#[test]
fn a_curtain_sways_in_a_draught() {
    let mut app = app();
    blowing(&mut app, Wind { speed: 3.0, toward: 180.0, ..Wind::default() });
    let curtain = app.world.spawn((Transform::from_xyz(0.0, 2.3, 0.0), Cloth::curtain()));
    run(&mut app, 4.0, |_| {});
    let bottom = state(&app, curtain).points.last().copied().unwrap();
    assert!(bottom.z > 0.1, "blown along +Z: {bottom}");
}

#[test]
fn what_it_is_held_to_takes_it_along() {
    let mut app = app();
    let rail = app.world.spawn((Transform::from_xyz(0.0, 2.0, 0.0), RigidBody::kinematic().with_velocity(Vec3::X), Collider::sphere(0.01)));
    let cape = app.world.spawn((Transform::from_xyz(0.0, 2.0, 0.0), Cloth { width: 0.6, height: 0.9, on: Some(rail), ..Cloth::default() }));
    run(&mut app, 2.0, |_| {});
    let state = state(&app, cape);
    let rail_at = app.world.get::<Transform>(rail).unwrap().translation;
    assert!(rail_at.x > 1.9);
    let top = state.points[state.across as usize / 2];
    assert!((top - rail_at).length() < 0.02, "its top goes where what it is held to goes: {top} and {rail_at}");
    assert!(state.points.iter().all(|p| p.x > 0.5), "and the rest of it after");
}

#[test]
fn held_to_what_is_gone_it_falls() {
    let mut app = app();
    let rail = app.world.spawn((Transform::from_xyz(0.0, 2.0, 0.0), RigidBody::kinematic(), Collider::sphere(0.01)));
    let cloth = app.world.spawn((Transform::from_xyz(0.0, 2.0, 0.0), Cloth { width: 0.6, height: 0.6, on: Some(rail), ..Cloth::default() }));
    run(&mut app, 1.0, |_| {});
    app.world.despawn(rail);
    run(&mut app, 2.0, |_| {});
    let highest = state(&app, cloth).points.iter().map(|p| p.y).fold(f32::MIN, f32::max);
    assert!(highest < 0.3, "{highest}");
}

#[test]
fn hung_on_a_body_it_weighs_on_it() {
    let mut app = app();
    // A body that floats, with nothing but the cloth to pull it down.
    let mut body = RigidBody::dynamic().with_mass(0.5);
    (body.gravity_scale, body.linear_damping) = (0.0, 0.0);
    let hook = app.world.spawn((Transform::from_xyz(0.0, 3.0, 0.0), body, Collider::sphere(0.05)));
    app.world.spawn((Transform::from_xyz(0.0, 2.9, 0.0), Cloth { width: 0.6, height: 0.6, mass: 0.4, on: Some(hook), ..Cloth::default() }));
    run(&mut app, 1.0, |_| {});
    let fallen = 3.0 - app.world.get::<Transform>(hook).unwrap().translation.y;
    assert!(fallen > 0.5, "it is pulled down by the cloth's weight: {fallen}");
}

#[test]
fn held_by_its_corners_it_hangs_between_them() {
    let mut app = app();
    let cloth = app.world.spawn((Transform::from_xyz(0.0, 3.0, 0.0), Cloth { held: ClothHeld::Corners, ..Cloth::default() }));
    run(&mut app, 5.0, |_| {});
    let state = state(&app, cloth);
    let (left, right) = (state.points[0], state.points[state.across as usize - 1]);
    assert!((left - Vec3::new(-0.75, 3.0, 0.0)).length() < 3e-3 && (right - Vec3::new(0.75, 3.0, 0.0)).length() < 3e-3);
    let middle_of_top = state.points[state.across as usize / 2];
    assert!(middle_of_top.y < 2.97, "it sags between them: {middle_of_top}");
    for d in &state.soft.distances {
        let length = state.points[d.a as usize].distance(state.points[d.b as usize]);
        assert!(length < d.rest * 1.1, "a thread is stretched to {length} from {}", d.rest);
    }
}

#[test]
fn held_at_points_of_its_own_choosing() {
    let mut app = app();
    let cloth = app.world.spawn((Transform::from_xyz(0.0, 3.0, 0.0), Cloth { held: ClothHeld::Points(vec![Vec2::new(0.5, 0.0), Vec2::new(f32::NAN, 0.0), Vec2::new(9.0, 9.0)]), ..Cloth::default() }));
    run(&mut app, 1.0, |_| {});
    let state = state(&app, cloth);
    assert_eq!(state.soft.pins.len(), 2, "the middle of its top and, as near as there is, its far corner");
}

#[test]
fn a_cloth_of_settings_past_reason_is_one_of_reason() {
    let mut app = app();
    let nonsense = Cloth { width: f32::NAN, height: 1e9, spacing: 0.0, mass: -1.0, stretch: f32::INFINITY, bend: f32::NAN, lift: 1e6, thickness: f32::NAN, friction: f32::NAN, pole: f32::NAN, held: ClothHeld::Pole, ..Cloth::default() };
    let cloth = app.world.spawn((Transform::from_xyz(0.0, 3.0, 0.0), nonsense));
    run(&mut app, 2.0, |_| {});
    let state = state(&app, cloth);
    assert!(state.across <= MOST_ACROSS && state.down <= MOST_ACROSS);
    assert!(state.points.iter().all(|p| p.is_finite()));
}

#[test]
fn it_is_drawn_on_both_sides_where_it_is() {
    let mut app = app();
    app.init_resource::<Assets<Mesh>>();
    let cloth = app.world.spawn((Transform::from_xyz(0.0, 3.0, 0.0), Cloth::default()));
    run(&mut app, 0.5, |_| {});
    let parts = app.world.get::<ClothParts>(cloth).unwrap();
    let mesh = app.world.resource::<Assets<Mesh>>().get(parts.mesh).unwrap().clone();
    let n = state(&app, cloth).points.len();
    assert_eq!(mesh.vertices.len(), n * 2);
    let top = Vec3::from(mesh.vertices[0].position);
    assert!(top.y.abs() < 1e-3, "drawn in its own entity's space: {top}");
    assert!(mesh.vertices.iter().all(|v| Vec3::from(v.normal).is_normalized()));
    // A front that faces +Z, and a back -Z.
    assert!(mesh.vertices[n / 2].normal[2] > 0.5 && mesh.vertices[n + n / 2].normal[2] < -0.5);
    app.world.remove::<Cloth>(cloth);
    assert!(app.world.resource::<Assets<Mesh>>().is_empty());
}

#[test]
fn flag_curtain_and_sheet_are_features_to_put_down() {
    let mut app = app();
    for (name, height) in [("Flag", 0.0), ("Curtain", 2.3), ("Sheet", 1.6)] {
        let placed = crate::feature::place(&mut app.world, name, Vec3::new(3.0, 0.0, 0.0)).unwrap();
        assert!(app.world.has::<Cloth>(placed));
        assert!((app.world.get::<Transform>(placed).unwrap().translation.y - height).abs() < 1e-4, "{name}");
    }
    run(&mut app, 3.0, |_| {});
    let all = app.world.storage::<ClothState>().unwrap();
    for state in all.entities().iter().filter_map(|e| all.get(*e)) {
        assert!(state.points.iter().all(|p| p.is_finite() && p.y > 0.0));
    }
}


#[test]
fn at_rest_it_is_let_be_until_the_wind_blows_or_what_it_lies_on_goes() {
    let mut app = app();
    let table = app.world.spawn((Transform::from_xyz(0.0, 0.4, 0.0), Collider::cuboid(Vec3::splat(0.4))));
    let sheet = app.world.spawn((Transform::from_xyz(0.0, 1.0, 0.0), Cloth { width: 1.0, height: 1.0, ..Cloth::sheet() }));
    run(&mut app, 10.0, |_| {});
    assert!(state(&app, sheet).rest.is_asleep(), "lying still, it is let be");
    // What it lay on taken away, it falls.
    app.world.despawn(table);
    run(&mut app, 2.0, |_| {});
    let highest = state(&app, sheet).points.iter().map(|p| p.y).fold(f32::MIN, f32::max);
    assert!(highest < 0.2, "it falls to the ground: {highest}");
    run(&mut app, 10.0, |_| {});
    assert!(state(&app, sheet).rest.is_asleep());
    // And a wind gets up.
    blowing(&mut app, Wind { speed: 12.0, toward: 90.0, ..Wind::default() });
    let before = state(&app, sheet).points.clone();
    run(&mut app, 2.0, |_| {});
    let moved = state_moved(&before, &state(&app, sheet).points);
    assert!(moved > 0.05, "it stirs: {moved}");
}

#[test]
fn the_air_asked_at_the_corners_of_cells_is_the_air_between_them() {
    let air = crate::physics::Air::from_wind(&Wind { speed: 8.0, gusts: 0.8, turbulence: 0.6, ..Wind::default() }, 0.0);
    let points: Vec<Vec3> = (0..400).map(|k| Vec3::new((k % 20) as f32 * 0.1, 3.0 + (k / 20) as f32 * 0.1, 0.3 * (k as f32 * 0.37).sin())).collect();
    let near = super::super::air_near(&points, &air, 4.0);
    for (p, v) in points.iter().zip(&near) {
        let asked = air.velocity(*p, 4.0);
        assert!((asked - *v).length() < 0.6, "at {p}: {asked} asked, {v} between");
    }
    // Spread far apart, or no number, each is asked.
    let far: Vec<Vec3> = (0..40).map(|k| Vec3::splat(k as f32 * 1e5)).collect();
    assert_eq!(super::super::air_near(&far, &air, 1.0)[7], air.velocity(far[7], 1.0));
    let mut broken = points.clone();
    broken[3] = Vec3::NAN;
    assert!(super::super::air_near(&broken, &air, 1.0)[5].is_finite());
}

/// What a cloth costs a step, in release: `cargo test --release -p mira --lib -- --ignored
/// what_a_cloth_costs`.
#[test]
#[ignore]
fn what_a_cloth_costs() {
    let flag = Cloth::flag();
    let cases = [
        ("1.5 m by 1 m flag in a 6 m/s wind", flag.clone(), true),
        ("the same at 7 cm", Cloth { spacing: 0.07, ..flag.clone() }, true),
        ("the same at 7 cm, kept off itself", Cloth { spacing: 0.07, self_collide: true, ..flag }, true),
        ("2 m sheet on the ground, kept off itself", Cloth::sheet(), false),
    ];
    for (name, cloth, windy) in cases {
        let mut app = app();
        if windy {
            blowing(&mut app, Wind { speed: 6.0, toward: 90.0, ..Wind::default() });
        }
        let entity = app.world.spawn((Transform::from_xyz(0.0, 0.3, 0.0), cloth));
        run(&mut app, 3.0, |_| {});
        let colliders = app.world.resource::<PhysicsWorld>().colliders().to_vec();
        let now = around::this_step(&app.world);
        let steps = std::env::var("STEPS").map_or(300, |s| s.parse().unwrap());
        let mut cost = |awake: bool| {
            // Left to come to rest, if it will, before it is measured at rest.
            for _ in 0..if awake { 0 } else { 600 } {
                step_one(&mut app.world, entity, &now, &colliders);
            }
            let began = std::time::Instant::now();
            for _ in 0..steps {
                if awake {
                    app.world.get_mut::<ClothState>(entity).unwrap().rest.wake();
                }
                step_one(&mut app.world, entity, &now, &colliders);
            }
            began.elapsed().as_secs_f64() * 1e6 / steps as f64
        };
        let (awake, asleep) = (cost(true), cost(false));
        let state = app.world.get::<ClothState>(entity).unwrap();
        println!("{name}: {} points, {} substeps: {awake:.0} µs a step, {asleep:.1} µs at rest", state.points.len(), state.soft.settings.substeps);
        if std::env::var("FIRSTONLY").is_ok() { break; }
    }
}


