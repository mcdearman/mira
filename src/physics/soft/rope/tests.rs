use std::time::Duration;

use glam::{Quat, Vec3};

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

/// The physics and nothing else, with no window, and the ground at nought.
fn app() -> App {
    let mut app = App::new();
    app.add_plugins(TimePlugin).add_plugins(TransformPlugin).insert_resource(FixedTime::from_hz(60.0)).add_plugins(PhysicsPlugin);
    app.world.resource_mut::<Time>().set_fixed_step(Some(Duration::from_secs_f64(1.0 / 60.0)));
    app.world.spawn((Transform::IDENTITY, Collider::ground()));
    // Still air, unless a test says otherwise.
    app.world.spawn(Wind::still());
    app
}

fn run(app: &mut App, seconds: f32, mut each: impl FnMut(&mut World)) {
    for _ in 0..(seconds * 60.0).round() as usize {
        each(&mut app.world);
        app.update();
    }
}

fn points(app: &App, rope: Entity) -> Vec<Vec3> {
    app.world.get::<RopeState>(rope).unwrap().points.clone()
}

fn crate_of(app: &mut App, kilograms: f32, at: Vec3) -> Entity {
    let mut body = RigidBody::dynamic().with_mass(kilograms);
    body.linear_damping = 0.0;
    app.world.spawn((Transform::from_translation(at), body, Collider::cuboid(Vec3::splat(0.25))))
}

fn lowest(points: &[Vec3]) -> f32 {
    points.iter().map(|p| p.y).fold(f32::MAX, f32::min)
}

#[test]
fn a_rope_hangs_its_length_below_where_it_is_put() {
    let mut app = app();
    let rope = app.world.spawn((Transform::from_xyz(0.0, 5.0, 0.0), Rope::default()));
    run(&mut app, 4.0, |_| {});
    let state = app.world.get::<RopeState>(rope).unwrap();
    let end = *state.points.last().unwrap();
    assert!((end - Vec3::new(0.0, 2.0, 0.0)).length() < 0.03, "its end hangs three metres below: {end}");
    assert!((state.stretched - 3.0).abs() < 0.02, "and it is three metres long: {}", state.stretched);
    assert!(state.points[0].distance(Vec3::new(0.0, 5.0, 0.0)) < 1e-4, "its top stays where it is tied");
}

#[test]
fn its_weight_swings_when_bumped_and_comes_back_to_hang() {
    let mut app = app();
    let rope = app.world.spawn((Transform::from_xyz(0.0, 5.0, 0.0), Rope { weight: 1.0, ..Rope::default() }));
    run(&mut app, 1.0, |_| {});
    // Bumped sideways.
    let state = app.world.get_mut::<RopeState>(rope).unwrap();
    let n = state.soft.velocities.len();
    state.soft.velocities[n - 1] = Vec3::new(2.0, 0.0, 0.0);
    let swing = |app: &mut App| {
        let (mut furthest, mut back) = (0.0f32, 0.0f32);
        run(app, 3.5, |world| {
            let end = *world.get::<RopeState>(rope).unwrap().points.last().unwrap();
            furthest = furthest.max(end.x);
            back = back.min(end.x);
        });
        (furthest, back)
    };
    let (furthest, back) = swing(&mut app);
    assert!(furthest > 0.3, "it swings out: {furthest}");
    assert!(back < -0.1, "and back past where it hung: {back}");
    run(&mut app, 20.0, |_| {});
    let (later, _) = swing(&mut app);
    assert!(later < furthest * 0.5, "and swings less as time goes on: {later} from {furthest}");
}

#[test]
fn a_crate_on_a_rope_swings_and_neither_drifts_down_nor_stretches_it() {
    let mut app = app();
    let anchor = Vec3::new(0.0, 6.0, 0.0);
    // Held out to one side, three metres from where the rope is tied, and let go.
    let at = anchor + Vec3::new(3.0f32.sqrt() * 1.5, -1.5, 0.0) - Vec3::Y * 0.25;
    let load = crate_of(&mut app, 20.0, at);
    let rope = app.world.spawn(Rope { start: RopeEnd::World(anchor), end: RopeEnd::On { entity: load, local: Vec3::Y * 0.25 }, ..Rope::default() });
    let top = |world: &World| {
        let place = world.get::<Transform>(load).unwrap();
        place.translation + place.rotation * Vec3::Y * 0.25
    };
    let (mut longest, mut shortest, mut left, mut highest_later) = (0.0f32, f32::MAX, 0.0f32, f32::MIN);
    let mut seconds = 0.0;
    run(&mut app, 12.0, |world| {
        let held = top(world).distance(anchor);
        seconds += 1.0 / 60.0;
        if seconds > 0.5 {
            longest = longest.max(held);
            shortest = shortest.min(held);
        }
        left = left.min(top(world).x);
        if seconds > 6.0 {
            highest_later = highest_later.max(top(world).y);
        }
    });
    assert!(left < -1.5, "it swings through to the other side: {left}");
    assert!(longest < 3.03 && shortest > 2.9, "the rope holds it at its length: {shortest} to {longest}");
    assert!(highest_later < at.y + 0.25 + 0.02, "it never swings higher than it was let go from: {highest_later}");
    assert!((points(&app, rope)[0] - anchor).length() < 1e-4);
}

#[test]
fn a_heavy_load_on_a_long_rope_hangs_still_at_its_length() {
    let mut app = app();
    let anchor = Vec3::new(0.0, 30.0, 0.0);
    let load = crate_of(&mut app, 200.0, anchor - Vec3::Y * 25.25);
    let rope = app.world.spawn(Rope { length: 25.0, start: RopeEnd::World(anchor), end: RopeEnd::On { entity: load, local: Vec3::Y * 0.25 }, ..Rope::default() });
    run(&mut app, 6.0, |_| {});
    let top = app.world.get::<Transform>(load).unwrap().translation + Vec3::Y * 0.25;
    let speed = app.world.get::<RigidBody>(load).unwrap().linear_velocity.length();
    assert!((top.distance(anchor) - 25.0).abs() < 0.1, "a fifth of a tonne on 25 m of rope: {}", top.distance(anchor));
    assert!(speed < 0.05, "and it hangs still: {speed}");
    let state = app.world.get::<RopeState>(rope).unwrap();
    assert!(state.stretched < 25.2, "the rope isn't drawn longer than it is: {}", state.stretched);
}

#[test]
fn the_rope_holds_up_what_hangs_from_it() {
    let mut app = app();
    let anchor = Vec3::new(0.0, 4.0, 0.0);
    let load = crate_of(&mut app, 10.0, anchor - Vec3::Y * 2.25);
    app.world.spawn(Rope { length: 2.0, start: RopeEnd::World(anchor), end: RopeEnd::On { entity: load, local: Vec3::Y * 0.25 }, ..Rope::default() });
    run(&mut app, 3.0, |_| {});
    let y = app.world.get::<Transform>(load).unwrap().translation.y;
    assert!((y - 1.75).abs() < 0.02, "held up off the ground: {y}");
}

#[test]
fn a_rope_between_two_bodies_holds_them_together() {
    let mut app = app();
    let a = crate_of(&mut app, 5.0, Vec3::new(0.0, 0.25, 0.0));
    let b = crate_of(&mut app, 5.0, Vec3::new(1.5, 0.25, 0.0));
    app.world.spawn(Rope::between(a, b, 2.0));
    run(&mut app, 0.5, |_| {});
    // One is thrown away from the other.
    app.world.get_mut::<RigidBody>(b).unwrap().linear_velocity = Vec3::new(6.0, 0.0, 0.0);
    let mut furthest = 0.0f32;
    run(&mut app, 2.0, |world| {
        let apart = world.get::<Transform>(a).unwrap().translation.distance(world.get::<Transform>(b).unwrap().translation);
        furthest = furthest.max(apart);
    });
    assert!(furthest < 2.06, "no further apart than the rope is long: {furthest}");
    let dragged = app.world.get::<Transform>(a).unwrap().translation.x;
    assert!(dragged > 0.3, "the other is dragged along: {dragged}");
}

#[test]
fn a_rope_that_falls_lies_on_the_ground() {
    let mut app = app();
    let rope = app.world.spawn((Transform::from_xyz(0.0, 1.0, 0.0), Rope { start: RopeEnd::Free, ..Rope::default() }));
    run(&mut app, 1.0 / 60.0, |_| {});
    let first = points(&app, rope);
    assert!(first.iter().all(|p| (p.y - 1.0).abs() < 0.01), "it is laid out level where it is put");
    run(&mut app, 4.0, |_| {});
    let points = points(&app, rope);
    let highest = points.iter().map(|p| p.y).fold(f32::MIN, f32::max);
    assert!(lowest(&points) > 0.0 && highest < 0.03, "it lies on the ground, not in it: {} to {highest}", lowest(&points));
    let length: f32 = points.windows(2).map(|p| p[0].distance(p[1])).sum();
    assert!(length < 3.02, "{length}");
}

/// A rope or a cable laid across a box with a metre of it over the edge, let fall: where its end
/// comes to.
fn over_the_edge(rope: Rope) -> Vec3 {
    let mut app = app();
    app.world.spawn((Transform::from_xyz(0.0, 0.5, 0.0), Collider::cuboid(Vec3::new(1.0, 0.5, 0.5))));
    let y = 1.0 + rope.thickness;
    let rope = app.world.spawn(Rope { start: RopeEnd::Free, ..rope });
    run(&mut app, 1.0 / 60.0, |_| {});
    // Laid straight across, two metres on it and one over its edge at x = 1.
    let state = app.world.get_mut::<RopeState>(rope).unwrap();
    let n = state.soft.positions.len();
    for (i, p) in state.soft.positions.iter_mut().enumerate() {
        *p = Vec3::new(-1.0 + 3.0 * i as f32 / (n - 1) as f32, y, 0.0);
    }
    state.soft.velocities.iter_mut().for_each(|v| *v = Vec3::ZERO);
    run(&mut app, 4.0, |_| {});
    *points(&app, rope).last().unwrap()
}

#[test]
fn a_rope_drapes_over_the_edge_of_a_box_and_a_cable_stands_out_from_it() {
    let rope = over_the_edge(Rope::default());
    assert!(rope.x < 1.1 && rope.y < 0.3, "a rope hangs straight down over the edge: {rope}");
    let cable = over_the_edge(Rope::cable());
    assert!(cable.x > rope.x + 0.2, "a cable keeps more of its line: {cable} against {rope}");
}

#[test]
fn a_rope_streams_out_in_the_wind() {
    let mut app = app();
    let still = app.world.storage::<Wind>().unwrap().entities()[0];
    *app.world.get_mut::<Wind>(still).unwrap() = Wind { speed: 12.0, toward: 90.0, gusts: 0.0, turbulence: 0.0, ..Wind::default() };
    let rope = app.world.spawn((Transform::from_xyz(0.0, 5.0, 0.0), Rope::default()));
    run(&mut app, 6.0, |_| {});
    let end = *points(&app, rope).last().unwrap();
    assert!(end.x > 0.4, "it is blown toward +X: {end}");
}

#[test]
fn a_rope_put_somewhere_else_goes_with_it_and_doesnt_fly_apart() {
    let mut app = app();
    let rope = app.world.spawn((Transform::from_xyz(0.0, 5.0, 0.0), Rope::default()));
    run(&mut app, 1.0, |_| {});
    app.world.get_mut::<Transform>(rope).unwrap().translation = Vec3::new(40.0, 5.0, 0.0);
    run(&mut app, 1.0, |_| {});
    let state = app.world.get::<RopeState>(rope).unwrap();
    assert!(state.soft.velocities.iter().all(|v| v.length() < 2.0), "nothing flies off");
    assert!((*state.points.last().unwrap() - Vec3::new(40.0, 2.0, 0.0)).length() < 0.1, "{}", state.points.last().unwrap());
}

#[test]
fn a_rope_of_settings_past_reason_is_one_of_reason() {
    let mut app = app();
    let nonsense = Rope { length: f32::NAN, thickness: -3.0, mass: f32::INFINITY, stretch: f32::NAN, bend: 40.0, links: 1_000_000, weight: f32::NAN, friction: f32::NEG_INFINITY, start: RopeEnd::World(Vec3::NAN), end: RopeEnd::Here(Vec3::INFINITY), ..Rope::default() };
    let rope = app.world.spawn((Transform::from_xyz(0.0, 3.0, 0.0), nonsense));
    run(&mut app, 2.0, |_| {});
    let points = points(&app, rope);
    assert!(points.len() as u32 <= MOST_LINKS + 1);
    assert!(points.iter().all(|p| p.is_finite()));
}

#[test]
fn its_settings_changed_make_it_again() {
    let mut app = app();
    let rope = app.world.spawn((Transform::from_xyz(0.0, 5.0, 0.0), Rope::default()));
    run(&mut app, 1.0, |_| {});
    app.world.get_mut::<Rope>(rope).unwrap().length = 1.0;
    run(&mut app, 2.0, |_| {});
    let end = *points(&app, rope).last().unwrap();
    assert!((end.y - 4.0).abs() < 0.03, "{end}");
}

#[test]
fn a_rope_is_drawn_as_a_tube_and_a_chain_as_links() {
    let mut app = app();
    app.init_resource::<Assets<Mesh>>();
    let rope = app.world.spawn((Transform::from_xyz(0.0, 5.0, 0.0), Rope { weight: 1.0, ..Rope::default() }));
    let chain = app.world.spawn((Transform::from_xyz(2.0, 5.0, 0.0), Rope::chain()));
    run(&mut app, 0.5, |_| {});
    let mesh = |entity: Entity| app.world.resource::<Assets<Mesh>>().get(app.world.get::<RopeParts>(entity).unwrap().mesh).unwrap().clone();
    let (tube, links) = (mesh(rope), mesh(chain));
    assert!(tube.vertices.len() > 300 && links.vertices.len() > 3_000, "{} and {}", tube.vertices.len(), links.vertices.len());
    // Drawn in the rope's own space: from its top, three metres down, and its weight below that.
    let low = tube.vertices.iter().map(|v| v.position[1]).fold(f32::MAX, f32::min);
    assert!(low < -3.0 && low > -3.2, "{low}");
    assert!(tube.indices.iter().all(|&i| (i as usize) < tube.vertices.len()));
    assert!(tube.vertices.iter().all(|v| Vec3::from(v.normal).is_normalized()));
    // Taken away with it.
    app.world.remove::<Rope>(rope);
    assert!(app.world.get::<RopeParts>(rope).is_none() && app.world.resource::<Assets<Mesh>>().len() == 1);
}

#[test]
fn rope_and_chain_are_features_to_put_down() {
    let mut app = app();
    for name in ["Rope", "Chain"] {
        let placed = crate::feature::place(&mut app.world, name, Vec3::new(1.0, 0.0, 2.0)).unwrap();
        assert!(app.world.has::<Rope>(placed));
        assert!((app.world.get::<Transform>(placed).unwrap().translation.y - 3.5).abs() < 1e-4);
    }
    run(&mut app, 2.0, |_| {});
    let all = app.world.storage::<RopeState>().unwrap();
    for state in all.entities().iter().filter_map(|e| all.get(*e)) {
        assert!(lowest(&state.points) > 0.3, "they hang clear of the ground: {}", lowest(&state.points));
    }
}

#[test]
fn a_rope_turned_with_its_entity_is_drawn_where_it_is() {
    let mut app = app();
    app.init_resource::<Assets<Mesh>>();
    let rope = app.world.spawn((Transform { rotation: Quat::from_rotation_z(1.0), ..Transform::from_xyz(0.0, 5.0, 0.0) }, Rope::default()));
    run(&mut app, 2.0, |_| {});
    let place = around::place_now(&app.world, rope).unwrap();
    let mesh = app.world.resource::<Assets<Mesh>>().get(app.world.get::<RopeParts>(rope).unwrap().mesh).unwrap().clone();
    let low = mesh.vertices.iter().map(|v| place.transform_point3(v.position.into()).y).fold(f32::MAX, f32::min);
    assert!((low - 2.0).abs() < 0.05, "it hangs straight down in the world, whichever way its entity turns: {low}");
}


#[test]
fn at_rest_it_is_let_be_until_something_bumps_it() {
    let mut app = app();
    let rope = app.world.spawn((Transform::from_xyz(0.0, 5.0, 0.0), Rope { weight: 1.0, ..Rope::default() }));
    run(&mut app, 8.0, |_| {});
    assert!(app.world.get::<RopeState>(rope).unwrap().rest.is_asleep(), "hanging still, it is let be");
    // A ball thrown at its weight.
    let mut body = RigidBody::dynamic().with_mass(2.0).with_velocity(Vec3::new(-6.0, 0.0, 0.0));
    body.gravity_scale = 0.0;
    app.world.spawn((Transform::from_xyz(1.5, 2.1, 0.0), body, Collider::sphere(0.15)));
    let mut furthest = 0.0f32;
    run(&mut app, 1.0, |world| furthest = furthest.min(world.get::<RopeState>(rope).unwrap().points.last().unwrap().x));
    assert!(furthest < -0.1, "it swings when it is hit: {furthest}");
}

/// What a rope costs a step, in release: `cargo test --release -p mira --lib -- --ignored
/// what_a_rope_costs`.
#[test]
#[ignore]
fn what_a_rope_costs() {
    for (name, rope, load) in [("3 m rope with a weight", Rope { weight: 1.0, ..Rope::default() }, false), ("3 m chain", Rope::chain(), false), ("25 m rope with a crate", Rope { length: 25.0, ..Rope::default() }, true)] {
        let mut app = app();
        let rope = match load {
            true => {
                let load = crate_of(&mut app, 50.0, Vec3::new(0.0, 4.75, 0.0));
                app.world.spawn((Transform::from_xyz(0.0, 30.0, 0.0), Rope { end: RopeEnd::On { entity: load, local: Vec3::Y * 0.25 }, ..rope }))
            }
            false => app.world.spawn((Transform::from_xyz(0.0, 5.0, 0.0), rope)),
        };
        run(&mut app, 1.0, |_| {});
        let colliders = app.world.resource::<PhysicsWorld>().colliders().to_vec();
        let now = around::this_step(&app.world);
        let steps = 600;
        let mut cost = |awake: bool| {
            // Left to come to rest, if it will, before it is measured at rest.
            for _ in 0..if awake { 0 } else { 600 } {
                step_one(&mut app.world, rope, &now, &colliders);
            }
            let began = std::time::Instant::now();
            for _ in 0..steps {
                if awake {
                    app.world.get_mut::<RopeState>(rope).unwrap().rest.wake();
                }
                step_one(&mut app.world, rope, &now, &colliders);
            }
            began.elapsed().as_secs_f64() * 1e6 / steps as f64
        };
        let (each, asleep) = (cost(true), cost(false));
        let state = app.world.get::<RopeState>(rope).unwrap();
        println!("{name}: {} points, {} substeps: {each:.1} µs a step, {asleep:.1} µs at rest", state.points.len(), state.soft.settings.substeps);
    }
}
