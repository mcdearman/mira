use std::collections::HashMap;

use glam::{Quat, Vec3};

use crate::physics::{
    soft::{fit, BodyView, Push, Soft, Surroundings},
    wind::Air,
    ColliderRecord,
};

fn run(soft: &mut Soft, seconds: f32, colliders: &[ColliderRecord], bodies: &HashMap<crate::ecs::Entity, BodyView>) -> Vec<Push> {
    let dt = 1.0 / 60.0;
    let air = Air::still();
    let mut last = Vec::new();
    for step in 0..(seconds / dt).round() as usize {
        let around = Surroundings { gravity: Vec3::new(0.0, -9.81, 0.0), colliders, bodies, air: &air, time: step as f32 * dt };
        last = soft.step(dt, &around);
    }
    last
}

fn corners() -> Soft {
    let mut soft = Soft { radius: 0.01, ..Default::default() };
    for i in 0..8 {
        let corner = Vec3::new((i & 1) as f32, ((i >> 1) & 1) as f32, ((i >> 2) & 1) as f32) - Vec3::splat(0.5);
        soft.add_point(corner * Vec3::new(0.6, 0.4, 0.5) + Vec3::Y * 2.0, 0.1 + i as f32 * 0.05);
    }
    soft
}

#[test]
fn points_kept_in_shape_go_back_to_it_turned_as_they_are_now() {
    let mut soft = corners();
    soft.settings.gravity_scale = 0.0;
    soft.add_shape((0..8).collect(), 0.0);
    let middle = soft.centre();
    let rest: Vec<Vec3> = soft.positions.iter().map(|p| *p - middle).collect();
    // Turned a third of the way round, then squashed flat and pulled about.
    let turn = Quat::from_rotation_y(1.0) * Quat::from_rotation_x(0.4);
    for (i, p) in soft.positions.iter_mut().enumerate() {
        let turned = turn * (*p - middle);
        *p = middle + Vec3::new(turned.x * 1.3, turned.y * 0.2, turned.z) + Vec3::splat(i as f32 * 0.01);
    }
    let moved = soft.centre();
    run(&mut soft, 0.5, &[], &HashMap::new());
    let (now, turned) = fit(&soft.positions, &soft.inverse_masses, &(0..8).collect::<Vec<_>>(), &rest, Quat::IDENTITY);
    assert!(now.distance(moved) < 1e-3, "its middle stays where it was: {moved} then {now}");
    for (p, r) in soft.positions.iter().zip(&rest) {
        let goal = now + turned * *r;
        assert!(p.distance(goal) < 2e-3, "each point is back in its place: {p} against {goal}");
    }
    assert!(turned.angle_between(turn) < 0.1, "and it is turned as it was: {turned:?} against {turn:?}");
}

#[test]
fn a_shape_with_some_give_comes_back_slowly_and_a_stiff_one_at_once() {
    let squashed = |compliance: f32| {
        let mut soft = corners();
        soft.settings.gravity_scale = 0.0;
        soft.add_shape((0..8).collect(), compliance);
        let middle = soft.centre();
        for p in &mut soft.positions {
            p.y = middle.y + (p.y - middle.y) * 0.2;
        }
        run(&mut soft, 1.0 / 60.0, &[], &HashMap::new());
        let low = soft.positions.iter().map(|p| p.y).fold(f32::MAX, f32::min);
        let lowest = soft.shapes[0].rest.iter().map(|r| r.y).fold(f32::MAX, f32::min);
        (middle.y - low) / -lowest
    };
    let (stiff, soft) = (squashed(0.0), squashed(0.05));
    assert!((stiff - 1.0).abs() < 0.02, "a stiff one is all its height again in a step: {stiff}");
    assert!(soft < stiff * 0.8, "one with give takes longer: {soft}");
}

#[test]
fn a_shape_found_from_points_that_are_all_in_one_place_is_no_turn() {
    let rest = [Vec3::X, Vec3::Y, Vec3::Z];
    let (centre, turn) = fit(&[Vec3::ONE; 3], &[1.0; 3], &[0, 1, 2], &rest, Quat::IDENTITY);
    assert_eq!(centre, Vec3::ONE);
    assert!(turn.is_finite() && turn.angle_between(Quat::IDENTITY) < 1e-4);
}

// ---- Soft bodies as they step, without a world.

use super::{Built, Set, SoftBody, SoftShape};
use crate::{physics::shape::{Iso, Shape}, render::Mesh, transform::Transform};

fn record(entity: u64, shape: Shape, at: Vec3, turn: Quat, body: Option<usize>) -> ColliderRecord {
    let iso = Iso::new(at, turn);
    ColliderRecord { entity: crate::ecs::Entity::from_bits(entity), aabb: shape.aabb(&iso), shape, iso, body, friction: 0.6, restitution: 0.1, sensor: false, layers: 1, mask: u32::MAX, part: 0 }
}

fn ground() -> ColliderRecord {
    record(1, Shape::HalfSpace { normal: Vec3::Y }, Vec3::ZERO, Quat::IDENTITY, None)
}

fn made(body: &SoftBody, at: Vec3) -> (Built, Set) {
    let set = Set::of(body);
    (Built::new(&set, &Transform::from_translation(at), None).expect("it can be made"), set)
}

/// Steps it as the world would, calling `each` before every step with the seconds gone.
fn go(built: &mut Built, set: &Set, seconds: f32, colliders: &[ColliderRecord], air: &Air, mut each: impl FnMut(&mut Built, f32)) {
    let dt = 1.0 / 60.0;
    for step in 0..(seconds / dt).round() as usize {
        each(built, step as f32 * dt);
        let around = Surroundings { gravity: Vec3::new(0.0, -9.81, 0.0), colliders, bodies: &HashMap::new(), air, time: step as f32 * dt };
        built.step(set, dt, &around);
    }
}

fn lowest(built: &Built) -> f32 {
    built.soft.positions.iter().map(|p| p.y).fold(f32::MAX, f32::min) - built.soft.radius
}

fn highest(built: &Built) -> f32 {
    built.soft.positions.iter().map(|p| p.y).fold(f32::MIN, f32::max) + built.soft.radius
}

fn fastest(built: &Built) -> f32 {
    built.soft.velocities.iter().map(|v| v.length()).fold(0.0, f32::max)
}

#[test]
fn a_jelly_rests_on_the_ground_and_sags_only_a_little() {
    let (mut jelly, set) = made(&SoftBody::jelly(), Vec3::new(0.0, 0.25, 0.0));
    go(&mut jelly, &set, 4.0, &[ground()], &Air::still(), |_, _| {});
    assert!(jelly.soft.positions.iter().all(|p| p.is_finite()));
    let (low, high) = (lowest(&jelly), highest(&jelly));
    assert!(low > -0.005 && low < 0.01, "it stands on the ground: {low}");
    assert!(high - low > 0.36 && high - low < 0.41, "it sags a little under its weight, and no more: {}", high - low);
    assert!(fastest(&jelly) < 0.05, "and is still: {}", fastest(&jelly));
}

#[test]
fn a_knocked_jelly_wobbles_and_settles_back_into_shape() {
    let (mut jelly, set) = made(&SoftBody::jelly(), Vec3::new(0.0, 0.2, 0.0));
    let mut sway = Vec::new();
    go(&mut jelly, &set, 6.0, &[ground()], &Air::still(), |jelly, t| {
        let top = highest(jelly) - jelly.soft.radius - 0.01;
        if (t - 2.0).abs() < 1e-3 {
            // A slap along the top.
            for (p, v) in jelly.soft.positions.iter().zip(jelly.soft.velocities.iter_mut()) {
                if p.y > top {
                    *v += Vec3::X * 2.0;
                }
            }
        }
        if t > 2.0 {
            let (sum, count) = jelly.soft.positions.iter().filter(|p| p.y > top).fold((0.0, 0.0), |(s, n), p| (s + p.x, n + 1.0));
            let bottom: f32 = jelly.soft.positions.iter().filter(|p| p.y < 0.05).map(|p| p.x).sum::<f32>() / jelly.soft.positions.iter().filter(|p| p.y < 0.05).count().max(1) as f32;
            sway.push(sum / count - bottom);
        }
    });
    let turns = sway.windows(2).filter(|w| (w[0] > 0.0) != (w[1] > 0.0)).count();
    let most = sway.iter().fold(0.0f32, |m, s| m.max(s.abs()));
    assert!(most > 0.02, "its top sways over: {most}");
    assert!(turns >= 3, "and back and forth: {turns} times");
    assert!(fastest(&jelly) < 0.05 && jelly.squash < 0.03, "then it settles back into shape: {} {}", fastest(&jelly), jelly.squash);
}

#[test]
fn a_dropped_ball_bounces() {
    let (mut ball, set) = made(&SoftBody::ball(), Vec3::new(0.0, 1.5, 0.0));
    let mut landed = false;
    let mut after = 0.0f32;
    go(&mut ball, &set, 3.0, &[ground()], &Air::still(), |ball, _| {
        let low = lowest(ball);
        landed |= low < 0.01;
        if landed {
            after = after.max(low);
        }
    });
    assert!(landed, "it comes down");
    assert!(after > 0.3, "and bounces back up: {after}");
    assert!(ball.soft.positions.iter().all(|p| p.is_finite()));
}

#[test]
fn a_ball_rolls_down_a_slope_turning_as_it_goes() {
    let tilt = Quat::from_rotation_z(0.2);
    let slope = record(1, Shape::HalfSpace { normal: Vec3::Y }, Vec3::ZERO, tilt, None);
    let (mut ball, set) = made(&SoftBody::ball(), Vec3::new(0.0, 0.13, 0.0));
    let (mut turned, mut was) = (0.0, Quat::IDENTITY);
    go(&mut ball, &set, 2.0, &[slope], &Air::still(), |ball, _| {
        turned += ball.turn.angle_between(was);
        was = ball.turn;
    });
    // Tipped toward -X, it rolls that way: as far round as it goes along, near enough.
    let along = -ball.centre.x;
    assert!(along > 1.0, "it rolls downhill: {}", ball.centre);
    assert!(turned > along / 0.11 * 0.8 && turned < along / 0.11 * 1.1, "turning over as it goes, not sliding: {turned} radians in {along} m");
    assert!(ball.squash < 0.05, "and keeps its shape: {}", ball.squash);
}

#[test]
fn the_wind_blows_a_beach_ball_away_and_not_a_football() {
    let wind = Air::from_wind(&crate::physics::Wind { speed: 8.0, toward: 90.0, gusts: 0.0, turbulence: 0.0, ..Default::default() }, 0.0);
    let (mut beach, set) = made(&SoftBody::beach_ball(), Vec3::new(0.0, 0.26, 0.0));
    go(&mut beach, &set, 3.0, &[ground()], &wind, |_, _| {});
    let (mut football, set) = made(&SoftBody::ball(), Vec3::new(0.0, 0.12, 0.0));
    go(&mut football, &set, 3.0, &[ground()], &wind, |_, _| {});
    assert!(beach.centre.x > 1.0, "a beach ball goes with the wind: {}", beach.centre);
    assert!(football.centre.x < beach.centre.x * 0.3, "a football much less: {}", football.centre);
}

#[test]
fn a_ball_blown_up_harder_pushes_back_harder_on_what_squashes_it_and_bounces_higher() {
    let pushed = |pressure: f32| {
        let (mut ball, set) = made(&SoftBody { pressure, ..SoftBody::ball() }, Vec3::new(0.0, 0.11, 0.0));
        // A slab held still, two centimetres down into its top.
        let slab = crate::ecs::Entity::from_bits(8);
        let at = Vec3::new(0.0, 0.2 + 0.1, 0.0);
        let mut bodies = HashMap::new();
        bodies.insert(slab, BodyView { position: at, rotation: Quat::IDENTITY, linear_velocity: Vec3::ZERO, angular_velocity: Vec3::ZERO, inverse_mass: 1e-3, inverse_inertia: glam::Mat3::ZERO });
        let colliders = [ground(), record(8, Shape::Cuboid { half: Vec3::new(0.3, 0.1, 0.3) }, at, Quat::IDENTITY, Some(0))];
        let dt = 1.0 / 60.0;
        let mut push = 0.0;
        for step in 0..120 {
            let around = Surroundings { gravity: Vec3::new(0.0, -9.81, 0.0), colliders: &colliders, bodies: &bodies, air: &Air::still(), time: step as f32 * dt };
            push = ball.step(&set, dt, &around).iter().map(|p| p.impulse.y).sum::<f32>() / dt;
        }
        assert!(ball.soft.positions.iter().all(|p| p.y < 0.2 + 0.001), "it is held down: {}", highest(&ball));
        push
    };
    let bounced = |pressure: f32| {
        let (mut ball, set) = made(&SoftBody { pressure, ..SoftBody::ball() }, Vec3::new(0.0, 1.5, 0.0));
        let (mut landed, mut bounce) = (false, 0.0f32);
        go(&mut ball, &set, 2.0, &[ground()], &Air::still(), |ball, _| {
            landed |= lowest(ball) < 0.01;
            if landed {
                bounce = bounce.max(lowest(ball));
            }
        });
        if pressure > 10.0 {
            assert!(ball.squash < 0.02, "a ball at {pressure} kPa is round again at rest: {}", ball.squash);
        }
        bounce
    };
    let (high, low) = (bounced(70.0), bounced(0.0));
    assert!(low < high * 0.75, "a flat ball bounces lower: {low} against {high}");
    let (hard, soft) = (pushed(70.0), pushed(0.0));
    assert!(soft > 1.0, "even a flat one pushes back: {soft} N");
    assert!(hard > soft * 1.6, "a hard one much more: {hard} N against {soft} N");
}

#[test]
fn a_fast_body_pushes_what_it_runs_into_as_fast_as_it_goes() {
    let mut soft = Soft { radius: 0.01, ..Default::default() };
    soft.add_point(Vec3::new(0.0, 1.0, 0.0), 0.1);
    soft.settings.gravity_scale = 0.0;
    // A wall coming on at 6 m/s that has, by the step's end, gone past the point by most of a step.
    let wall = crate::ecs::Entity::from_bits(5);
    let at = Vec3::new(0.08 - 0.25, 1.0, 0.0);
    let mut bodies = HashMap::new();
    bodies.insert(wall, BodyView { position: at, rotation: Quat::IDENTITY, linear_velocity: Vec3::X * 6.0, angular_velocity: Vec3::ZERO, inverse_mass: 0.0, inverse_inertia: glam::Mat3::ZERO });
    let block = record(5, Shape::Cuboid { half: Vec3::splat(0.25) }, at, Quat::IDENTITY, Some(0));
    let around = Surroundings { gravity: Vec3::ZERO, colliders: &[block], bodies: &bodies, air: &Air::still(), time: 0.0 };
    soft.step(1.0 / 60.0, &around);
    let speed = soft.velocities[0].x;
    assert!(speed > 5.0 && speed < 7.5, "it goes on at the wall's speed: {speed}");
}

#[test]
fn a_dent_stays_in_what_is_plastic_and_not_in_what_is_not() {
    let dented = |plasticity: f32| {
        let body = SoftBody { plasticity, ..SoftBody::cushion() };
        let (mut cushion, set) = made(&body, Vec3::new(0.0, 0.1, 0.0));
        let top: Vec<u32> = (0..cushion.soft.positions.len() as u32).filter(|&i| cushion.soft.positions[i as usize].y > 0.15).collect();
        go(&mut cushion, &set, 4.0, &[ground()], &Air::still(), |cushion, t| {
            // Pressed down by half for a second, then let go.
            if t < 1.0 {
                cushion.soft.pins = top.iter().map(|&i| crate::physics::soft::Pin { point: i, anchor: crate::physics::soft::Anchor::World(cushion.soft.positions[i as usize].with_y(0.1)), compliance: 0.0 }).collect();
            } else {
                cushion.soft.pins.clear();
            }
        });
        highest(&cushion)
    };
    let (springy, plastic) = (dented(0.0), dented(1.0));
    assert!(springy > 0.19, "a springy cushion comes back: {springy}");
    assert!(plastic < 0.17, "a plastic one keeps some of the dent: {plastic}");
}

fn inverted(built: &Built) -> usize {
    let soft = &built.soft;
    soft.tets.iter().filter(|tet| {
        let p = tet.points.map(|i| soft.positions[i as usize]);
        (p[1] - p[0]).cross(p[2] - p[0]).dot(p[3] - p[0]) * tet.rest < 0.0
    }).count()
}

#[test]
fn what_is_put_down_half_in_the_ground_comes_up_out_of_it_whole() {
    for body in [SoftBody::jelly(), SoftBody::ball(), SoftBody::cushion()] {
        let (mut soft, set) = made(&body, Vec3::new(0.0, 0.0, 0.0));
        go(&mut soft, &set, 3.0, &[ground()], &Air::still(), |_, _| {});
        let low = lowest(&soft);
        assert!(low > -0.005 && low < 0.01, "{:?} stands on the ground: {low}", body.shape);
        assert!(inverted(&soft) == 0 && soft.squash < 0.06, "{:?} in its own shape: {} {}", body.shape, inverted(&soft), soft.squash);
        assert!(fastest(&soft) < 0.1, "{:?} at rest: {}", body.shape, fastest(&soft));
    }
}

#[test]
fn what_is_put_down_inside_a_box_comes_to_no_harm() {
    let block = record(2, Shape::Cuboid { half: Vec3::splat(0.3) }, Vec3::new(0.2, 0.3, 0.0), Quat::IDENTITY, None);
    for body in [SoftBody::jelly(), SoftBody::ball(), SoftBody::cushion()] {
        let (mut soft, set) = made(&body, Vec3::new(0.0, 0.3, 0.0));
        let mut fastest_seen = 0.0f32;
        go(&mut soft, &set, 3.0, &[ground(), block.clone()], &Air::still(), |soft, t| {
            if t > 2.0 {
                fastest_seen = fastest_seen.max(fastest(soft));
            }
        });
        assert!(soft.soft.positions.iter().all(|p| p.is_finite() && p.length() < 2.0), "{:?} stays near", body.shape);
        assert!(fastest_seen <= super::APART + 0.5, "{:?} is not flung about: {}", body.shape, fastest_seen);
        assert!(soft.centre.y < 1.0 && soft.centre.y > -0.1, "{:?} where it was put: {}", body.shape, soft.centre);
    }
}

#[test]
fn settings_past_reason_are_taken_within_it() {
    let nothing = SoftBody { size: Vec3::NAN, mass: f32::NAN, stiffness: f32::INFINITY, damping: -4.0, plasticity: f32::NAN, pressure: f32::NEG_INFINITY, friction: f32::NAN, ..SoftBody::jelly() };
    let set = Set::of(&nothing);
    let jelly = Set::of(&SoftBody::jelly());
    assert_eq!((set.size, set.mass, set.plasticity, set.friction), (jelly.size, jelly.mass, jelly.plasticity, jelly.friction));
    assert!(set.stiffness.is_finite() && set.damping == 0.0 && set.pressure == 0.0);
    let (mut soft, set) = made(&nothing, Vec3::new(0.0, 1.0, 0.0));
    go(&mut soft, &set, 1.0, &[ground()], &Air::still(), |_, _| {});
    assert!(soft.soft.positions.iter().all(|p| p.is_finite()));
    let at = Transform::from_translation(Vec3::NAN);
    assert!(Built::new(&set, &at, None).is_none(), "it isn't made nowhere");
}

#[test]
fn a_mesh_of_its_own_squashes_and_springs_back() {
    let cube = Mesh::cube(0.5);
    let body = SoftBody { shape: SoftShape::Mesh, ..SoftBody::jelly() };
    let set = Set::of(&body);
    let mut soft = Built::new(&set, &Transform::from_xyz(0.0, 0.6, 0.0), Some(&cube)).expect("made from the mesh");
    assert!(soft.soft.positions.len() > 8, "a cube's big faces are given points between its corners: {}", soft.soft.positions.len());
    assert!(soft.soft.positions.len() <= super::MOST_POINTS);
    go(&mut soft, &set, 4.0, &[ground()], &Air::still(), |_, _| {});
    let low = lowest(&soft);
    assert!(low > -0.005 && low < 0.01, "it comes to rest on the ground: {low}");
    assert!(fastest(&soft) < 0.05, "{}", fastest(&soft));
    let mut drawn = Mesh::default();
    soft.draw(&Transform::from_translation(soft.centre), &mut drawn);
    assert_eq!(drawn.vertices.len(), cube.vertices.len(), "the mesh is drawn as it was made, bent");
    assert_eq!(drawn.indices, cube.indices);
    let bottom = drawn.vertices.iter().map(|v| v.position[1]).fold(f32::MAX, f32::min) + soft.centre.y;
    assert!(bottom.abs() < 0.03, "its bottom on the ground: {bottom}");
}

// ---- Soft bodies in a world, with rigid bodies, land and looks.

mod world {
    use std::{sync::Arc, time::Duration};

    use glam::{Quat, Vec2, Vec3};

    use super::super::{SoftBody, SoftBodyState, SoftShape};
    use crate::{
        app::App,
        assets::Assets,
        ecs::{Entity, World},
        physics::{Collider, Field, PhysicsPlugin, RigidBody, Shape, Wind},
        reflect::{Scene, TypeRegistry},
        render::{Mesh, Mesh3d},
        time::{FixedTime, Time, TimePlugin},
        transform::{Parent, Transform, TransformPlugin},
    };

    /// The physics and nothing else, with no window and no wind, on level ground.
    fn app() -> App {
        let mut app = App::new();
        app.add_plugins(TimePlugin).add_plugins(TransformPlugin).insert_resource(FixedTime::from_hz(60.0)).add_plugins(PhysicsPlugin);
        app.init_resource::<Assets<Mesh>>();
        app.world.resource_mut::<Time>().set_fixed_step(Some(Duration::from_secs_f64(1.0 / 60.0)));
        app.world.spawn(Wind { speed: 0.0, ..Wind::default() });
        app
    }

    fn run(app: &mut App, seconds: f32) {
        for _ in 0..(seconds * 60.0) as usize {
            app.update();
        }
    }

    fn at(world: &World, entity: Entity) -> Vec3 {
        world.get::<Transform>(entity).expect("it is somewhere").translation
    }

    fn crate_of(world: &mut World, at: Vec3) -> Entity {
        world.spawn((Transform::from_translation(at), RigidBody::dynamic().with_mass(20.0), Collider::cuboid(Vec3::splat(0.2))))
    }

    #[test]
    fn a_crate_dropped_on_a_cushion_sinks_in_and_is_held_up() {
        let mut app = app();
        app.world.spawn((Transform::IDENTITY, Collider::ground()));
        let cushion = app.world.spawn((Transform::from_xyz(0.0, 0.1, 0.0), SoftBody::cushion()));
        let crate_ = crate_of(&mut app.world, Vec3::new(0.05, 0.8, 0.0));
        run(&mut app, 3.0);
        let was = at(&app.world, crate_);
        run(&mut app, 1.0);
        let bottom = at(&app.world, crate_).y - 0.2;
        assert!(bottom > 0.08, "the crate rests on the cushion, not through it: its bottom is {bottom} up");
        assert!(bottom < 0.19, "and sinks into it: {bottom}");
        let moved = at(&app.world, crate_).distance(was);
        let tilt = app.world.get::<Transform>(crate_).unwrap().rotation.angle_between(Quat::IDENTITY);
        assert!(moved < 0.03 && tilt < 0.15, "and stays there, level near enough: it went {moved} m in a second, tipped {tilt}");
        let state = app.world.get::<SoftBodyState>(cushion).unwrap();
        assert!(state.squash > 0.01 && state.speed < 0.05, "the cushion is pressed in, and still: {} {}", state.squash, state.speed);
    }

    #[test]
    fn left_alone_it_sleeps_and_what_comes_down_on_it_wakes_it() {
        let mut app = app();
        app.world.spawn((Transform::IDENTITY, Collider::ground()));
        let jelly = app.world.spawn((Transform::from_xyz(0.0, 0.21, 0.0), SoftBody::jelly()));
        run(&mut app, 3.0);
        assert!(app.world.get::<SoftBodyState>(jelly).unwrap().asleep, "still a while, it sleeps");
        let crate_ = crate_of(&mut app.world, Vec3::new(0.0, 1.2, 0.0));
        run(&mut app, 0.6);
        assert!(!app.world.get::<SoftBodyState>(jelly).unwrap().asleep, "a crate coming down on it wakes it");
        run(&mut app, 2.0);
        let bottom = at(&app.world, crate_).y - 0.2;
        assert!(bottom > 0.33 && bottom < 0.41, "and it holds the crate up: {bottom}");
    }

    #[test]
    fn a_ball_dropped_on_a_box_comes_to_rest_on_top_of_it() {
        let mut app = app();
        app.world.spawn((Transform::IDENTITY, Collider::ground()));
        app.world.spawn((Transform::from_xyz(0.0, 0.5, 0.0), Collider::cuboid(Vec3::new(0.6, 0.5, 0.6))));
        let ball = app.world.spawn((Transform::from_xyz(0.1, 2.0, -0.1), SoftBody::ball()));
        run(&mut app, 4.0);
        let y = at(&app.world, ball).y;
        let speed = app.world.get::<SoftBodyState>(ball).unwrap().speed;
        assert!(y > 1.08 && y < 1.13, "it rests on the box: {y}");
        assert!(speed < 0.3, "and has come to rest, near enough: {speed}");
    }

    #[test]
    fn a_jelly_put_down_on_land_rests_on_it() {
        let mut app = app();
        let height = |p: Vec2| (p.x * 0.3).sin() * 0.6 + p.y * 0.05;
        app.world.spawn((Transform::IDENTITY, Collider::new(Shape::Field(Arc::new(Field::new(0.5, height))))));
        // Put down under the land, as by one who doesn't know where it is: it comes up on to it.
        let jelly = crate::feature::place(&mut app.world, "Jelly", Vec3::new(3.0, -5.0, 2.0)).expect("put down");
        run(&mut app, 3.0);
        let place = at(&app.world, jelly);
        let ground = height(Vec2::new(place.x, place.z));
        assert!(place.is_finite() && place.y > ground + 0.12 && place.y < ground + 0.3, "it sits on the land: {place} over {ground}");
        assert!(app.world.get::<SoftBodyState>(jelly).unwrap().speed < 0.2);
    }

    fn look_of(world: &World, entity: Entity) -> Option<Entity> {
        let below = world.storage::<Parent>()?;
        below.entities().iter().copied().find(|child| below.get(*child).is_some_and(|parent| parent.0 == entity) && world.has::<Mesh3d>(*child))
    }

    #[test]
    fn each_feature_is_put_down_and_drawn() {
        let mut app = app();
        app.world.spawn((Transform::IDENTITY, Collider::ground()));
        for (name, x) in [("Jelly", 0.0), ("Ball", 2.0), ("Beach ball", 4.0), ("Cushion", 6.0)] {
            let entity = crate::feature::place(&mut app.world, name, Vec3::new(x, 0.0, 0.0)).expect("put down");
            assert!(app.world.has::<SoftBody>(entity), "{name}");
            run(&mut app, 0.1);
            let look = look_of(&app.world, entity).expect("drawn");
            let mesh = app.world.get::<Mesh3d>(look).unwrap().0;
            let drawn = app.world.resource::<Assets<Mesh>>().get(mesh).unwrap();
            assert!(!drawn.indices.is_empty() && drawn.vertices.iter().all(|v| v.position.iter().all(|x| x.is_finite())), "{name} is drawn");
            let bottom = drawn.vertices.iter().map(|v| v.position[1]).fold(f32::MAX, f32::min) + at(&app.world, entity).y;
            assert!(bottom.abs() < 0.03, "{name} stands on the ground: {bottom}");
            assert!(!app.world.has::<RigidBody>(entity) && !app.world.has::<Collider>(entity), "it brings no rigid body");
        }
        // Taken away, its look goes with it.
        let jelly = crate::feature::place(&mut app.world, "Jelly", Vec3::new(9.0, 0.0, 0.0)).unwrap();
        run(&mut app, 0.1);
        let look = look_of(&app.world, jelly).unwrap();
        app.world.remove::<SoftBody>(jelly);
        assert!(!app.world.contains_entity(look) && !app.world.has::<SoftBodyState>(jelly));
    }

    #[test]
    fn its_own_mesh_is_bent_on_a_copy_and_given_back() {
        let mut app = app();
        app.world.spawn((Transform::IDENTITY, Collider::ground()));
        let original = app.world.resource_mut::<Assets<Mesh>>().add(Mesh::cube(0.4));
        let own = app.world.spawn((Transform::from_xyz(0.0, 0.5, 0.0), Mesh3d(original), SoftBody { shape: SoftShape::Mesh, ..SoftBody::jelly() }));
        run(&mut app, 1.5);
        let shown = app.world.get::<Mesh3d>(own).unwrap().0;
        assert!(shown != original, "a copy is shown");
        let meshes = app.world.resource::<Assets<Mesh>>();
        let positions = |mesh: &Mesh| mesh.vertices.iter().map(|v| v.position).collect::<Vec<_>>();
        assert_eq!(positions(meshes.get(original).unwrap()), positions(&Mesh::cube(0.4)), "the mesh it had is as it was");
        let bottom = meshes.get(shown).unwrap().vertices.iter().map(|v| v.position[1]).fold(f32::MAX, f32::min) + at(&app.world, own).y;
        assert!(bottom.abs() < 0.03, "the copy stands on the ground: {bottom}");
        assert!(look_of(&app.world, own).is_none(), "and is all that is drawn");
        app.world.remove::<SoftBody>(own);
        assert_eq!(app.world.get::<Mesh3d>(own).unwrap().0, original, "taken off, it has its own mesh back");
        assert!(app.world.resource::<Assets<Mesh>>().get(shown).is_none(), "and the copy is gone");
    }

    #[test]
    fn moved_by_hand_all_of_it_goes_there() {
        let mut app = app();
        app.world.spawn((Transform::IDENTITY, Collider::ground()));
        let jelly = app.world.spawn((Transform::from_xyz(0.0, 0.21, 0.0), SoftBody::jelly()));
        run(&mut app, 1.0);
        app.world.get_mut::<Transform>(jelly).unwrap().translation = Vec3::new(5.0, 1.0, -3.0);
        app.world.get_mut::<Transform>(jelly).unwrap().rotation = Quat::from_rotation_y(0.7);
        run(&mut app, 2.0);
        let place = at(&app.world, jelly);
        assert!((place.x - 5.0).abs() < 0.05 && (place.z + 3.0).abs() < 0.05 && place.y < 0.25 && place.y > 0.15, "it fell where it was put: {place}");
        let turned = app.world.get::<Transform>(jelly).unwrap().rotation;
        assert!(turned.angle_between(Quat::from_rotation_y(0.7)) < 0.05, "turned as it was put: {turned:?}");
    }

    #[test]
    fn a_scene_keeps_its_settings_and_not_what_it_is_doing() {
        let mut app = app();
        let jelly = app.world.spawn((Transform::from_xyz(0.0, 0.21, 0.0), SoftBody { mass: 12.0, ..SoftBody::cushion() }));
        run(&mut app, 0.2);
        let scene = Scene::capture(&app.world, app.world.resource::<TypeRegistry>());
        let saved: Vec<&str> = scene.entities.iter().flat_map(|e| e.components.iter().map(|(name, _)| name.as_str())).collect();
        assert!(saved.contains(&"mira.SoftBody"), "{saved:?}");
        assert!(!saved.contains(&"mira.SoftBodyState") && !saved.contains(&"mira.Mesh3d"), "{saved:?}");
        assert_eq!(scene.entities.len(), 2, "the jelly and the wind, not its look");
        assert!(app.world.contains_entity(jelly));
    }

    /// The cost of one of each, a step: `cargo test --release -p mira --lib -- --ignored a_step_of_each_costs`.
    #[test]
    #[ignore]
    fn a_step_of_each_costs() {
        let mut app = app();
        app.world.spawn((Transform::IDENTITY, Collider::ground()));
        let crate_ = crate_of(&mut app.world, Vec3::new(9.0, 0.6, 0.0));
        let own = app.world.resource_mut::<Assets<Mesh>>().add(Mesh::uv_sphere(0.3, 32, 16));
        let bodies = [
            ("jelly", SoftBody::jelly(), None),
            ("ball", SoftBody::ball(), None),
            ("beach ball", SoftBody::beach_ball(), None),
            ("cushion", SoftBody::cushion(), None),
            ("a mesh of 32 by 16", SoftBody { shape: SoftShape::Mesh, ..SoftBody::jelly() }, Some(own)),
        ];
        let _ = crate_;
        for (n, (name, body, mesh)) in bodies.into_iter().enumerate() {
            let at = Transform::from_xyz(n as f32 * 2.0, body.size.y * 0.5 + 0.01, 0.0);
            let entity = match mesh {
                Some(mesh) => app.world.spawn((at, Mesh3d(mesh), body.clone())),
                None => app.world.spawn((at, body.clone())),
            };
            run(&mut app, 1.0);
            let set = super::super::Set::of(&body);
            let mut state = app.world.get_mut::<SoftBodyState>(entity).map(std::mem::take).unwrap();
            let built = state.built.as_mut().unwrap();
            let colliders = app.world.resource::<crate::physics::PhysicsWorld>().colliders().to_vec();
            let air = crate::physics::Air::still();
            let bodies = std::collections::HashMap::new();
            let around = crate::physics::soft::Surroundings { gravity: Vec3::new(0.0, -9.81, 0.0), colliders: &colliders, bodies: &bodies, air: &air, time: 0.0 };
            let steps = 300;
            let began = std::time::Instant::now();
            for _ in 0..steps {
                built.wake();
                built.step(&set, 1.0 / 60.0, &around);
            }
            let each = began.elapsed().as_secs_f64() * 1e6 / steps as f64;
            let mut drawn = Mesh::default();
            let began = std::time::Instant::now();
            for _ in 0..steps {
                built.draw(&at, &mut drawn);
            }
            let drawing = began.elapsed().as_secs_f64() * 1e6 / steps as f64;
            built.wake();
            println!("{name}: {} points, {} links, {} tets: {each:.0} µs a step, {drawing:.0} µs to draw", built.soft.positions.len(), built.soft.distances.len(), built.soft.tets.len());
            app.world.insert(entity, state);
        }
        // Asleep, all of them together: what a step costs then.
        run(&mut app, 3.0);
        let asleep = app.world.storage::<SoftBodyState>().map_or(0, |all| all.entities().iter().filter(|e| all.get(**e).is_some_and(|s| s.asleep)).count());
        let began = std::time::Instant::now();
        for _ in 0..300 {
            super::super::step(&mut app.world);
        }
        println!("{asleep} of 5 asleep: {:.1} µs a step for all of them", began.elapsed().as_secs_f64() * 1e6 / 300.0);
    }
}
