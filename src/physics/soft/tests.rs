use std::collections::HashMap;

use glam::{Quat, Vec3};

use super::*;
use crate::{
    ecs::Entity,
    physics::{
        shape::{Iso, Shape},
        wind::{Air, Wind, WindZone},
        ColliderRecord,
    },
};

fn record(entity: Entity, shape: Shape, at: Vec3, body: Option<usize>) -> ColliderRecord {
    let iso = Iso::new(at, Quat::IDENTITY);
    ColliderRecord { entity, aabb: shape.aabb(&iso), shape, iso, body, friction: 0.5, restitution: 0.0, sensor: false, layers: 1, mask: u32::MAX, part: 0 }
}

fn ground() -> ColliderRecord {
    record(Entity::from_bits(1), Shape::HalfSpace { normal: Vec3::Y }, Vec3::ZERO, None)
}

fn run(soft: &mut Soft, seconds: f32, colliders: &[ColliderRecord], bodies: &HashMap<Entity, BodyView>, air: &Air) -> Vec<Push> {
    let dt = 1.0 / 60.0;
    let mut last = Vec::new();
    for step in 0..(seconds / dt).round() as usize {
        let around = Surroundings { gravity: Vec3::new(0.0, -9.81, 0.0), colliders, bodies, air, time: step as f32 * dt };
        last = soft.step(dt, &around);
    }
    last
}

fn rope(links: u32, length: f32, mass: f32) -> Soft {
    let mut soft = Soft { radius: 0.02, ..Default::default() };
    let each = length / links as f32;
    for i in 0..=links {
        // Laid out sideways, to swing down.
        soft.add_point(Vec3::new(i as f32 * each, 5.0, 0.0), mass / (links + 1) as f32);
    }
    for i in 0..links {
        soft.link(i, i + 1, 0.0);
    }
    soft.pins.push(Pin { point: 0, anchor: Anchor::World(Vec3::new(0.0, 5.0, 0.0)), compliance: 0.0 });
    soft
}

#[test]
fn a_rope_swings_down_and_hangs_its_length() {
    let mut soft = rope(20, 2.0, 1.0);
    soft.settings.damping = 1.5;
    run(&mut soft, 12.0, &[], &HashMap::new(), &Air::still());
    let end = soft.positions[20];
    assert!((end - Vec3::new(0.0, 3.0, 0.0)).length() < 0.06, "its end hangs below where it is tied: {end}");
    let stretched: f32 = soft.positions.windows(2).map(|p| p[0].distance(p[1])).sum();
    assert!((stretched - 2.0).abs() < 0.03, "nor is it stretched: {stretched}");
    assert!(soft.positions[0].distance(Vec3::new(0.0, 5.0, 0.0)) < 1e-4, "its tied end stays tied");
}

#[test]
fn what_falls_comes_to_rest_on_the_ground_and_not_in_it() {
    let mut soft = Soft { radius: 0.05, ..Default::default() };
    soft.add_point(Vec3::new(0.0, 2.0, 0.0), 1.0);
    run(&mut soft, 3.0, &[ground()], &HashMap::new(), &Air::still());
    let y = soft.positions[0].y;
    assert!((y - 0.05).abs() < 0.01, "it rests a radius above the ground: {y}");
    assert!(soft.velocities[0].length() < 0.05);
}

#[test]
fn friction_stops_what_slides() {
    let mut soft = Soft { radius: 0.05, ..Default::default() };
    soft.add_point(Vec3::new(0.0, 0.05, 0.0), 1.0);
    soft.velocities[0] = Vec3::new(3.0, 0.0, 0.0);
    soft.settings.friction = 0.6;
    run(&mut soft, 2.0, &[ground()], &HashMap::new(), &Air::still());
    assert!(soft.velocities[0].length() < 0.01, "{}", soft.velocities[0]);
    assert!(soft.positions[0].x < 1.5, "it slid only so far: {}", soft.positions[0].x);
}

#[test]
fn a_sheet_hung_by_its_corners_drapes_without_tearing_or_blowing_up() {
    let mut soft = Soft { radius: 0.01, ..Default::default() };
    let (faces, _) = sheet(&mut soft, Vec3::new(0.0, 3.0, 0.0), Vec3::X, Vec3::NEG_Z, 11, 11, 0.1, 0.01);
    soft.add_faces(&faces, 0.0, 1e-4);
    soft.pins.push(Pin { point: 0, anchor: Anchor::World(soft.positions[0]), compliance: 0.0 });
    soft.pins.push(Pin { point: 10, anchor: Anchor::World(soft.positions[10]), compliance: 0.0 });
    soft.settings.lift = 1.0;
    run(&mut soft, 6.0, &[ground()], &HashMap::new(), &Air::still());
    assert!(soft.positions.iter().all(|p| p.is_finite()));
    let lowest = soft.positions.iter().map(|p| p.y).fold(f32::MAX, f32::min);
    assert!(lowest > 1.85 && lowest < 2.1, "it hangs down about its length: {lowest}");
    for d in &soft.distances {
        let length = soft.positions[d.a as usize].distance(soft.positions[d.b as usize]);
        assert!(length < d.rest * 1.08, "a thread stretched to {length} from {}", d.rest);
    }
}

#[test]
fn the_wind_blows_a_hanging_sheet_downwind() {
    let make = || {
        let mut soft = Soft { radius: 0.01, ..Default::default() };
        let (faces, _) = sheet(&mut soft, Vec3::new(0.0, 3.0, 0.0), Vec3::X, Vec3::NEG_Y, 6, 6, 0.2, 0.02);
        soft.add_faces(&faces, 0.0, 1e-3);
        for i in 0..6 {
            soft.pins.push(Pin { point: i, anchor: Anchor::World(soft.positions[i as usize]), compliance: 0.0 });
        }
        soft.settings.lift = 1.2;
        soft
    };
    let (mut calm, mut windy) = (make(), make());
    run(&mut calm, 4.0, &[], &HashMap::new(), &Air::still());
    // Blowing toward +Z (90 degrees from -Z is +X; 180 is +Z).
    let air = Air::from_wind(&Wind { speed: 10.0, toward: 180.0, gusts: 0.0, turbulence: 0.0, ..Wind::default() }, 0.0);
    run(&mut windy, 4.0, &[], &HashMap::new(), &air);
    let z = |s: &Soft| s.positions.iter().map(|p| p.z).sum::<f32>() / s.positions.len() as f32;
    assert!(z(&calm).abs() < 0.02, "with no wind it hangs straight: {}", z(&calm));
    assert!(z(&windy) > 0.2, "the wind blows it out: {}", z(&windy));
}

#[test]
fn a_rope_drags_in_the_wind() {
    let mut soft = rope(10, 1.0, 0.2);
    soft.settings.drag = 0.3;
    soft.settings.damping = 0.5;
    let air = Air::from_wind(&Wind { speed: 8.0, toward: 90.0, gusts: 0.0, turbulence: 0.0, ..Wind::default() }, 0.0);
    run(&mut soft, 6.0, &[], &HashMap::new(), &air);
    assert!(soft.positions[10].x > 0.3, "it streams out along the wind: {}", soft.positions[10]);
}

#[test]
fn a_ball_that_keeps_its_air_bounces_back_into_shape() {
    let mut soft = Soft { radius: 0.02, ..Default::default() };
    // An octahedron, made rounder by one subdivision.
    let mut points = vec![Vec3::X, Vec3::NEG_X, Vec3::Y, Vec3::NEG_Y, Vec3::Z, Vec3::NEG_Z];
    let mut faces: Vec<[u32; 3]> = vec![[0, 2, 4], [2, 1, 4], [1, 3, 4], [3, 0, 4], [2, 0, 5], [1, 2, 5], [3, 1, 5], [0, 3, 5]];
    let mut middles = HashMap::new();
    let mut finer = Vec::new();
    for f in &faces {
        let mut middle = |a: u32, b: u32| {
            *middles.entry((a.min(b), a.max(b))).or_insert_with(|| {
                points.push(((points[a as usize] + points[b as usize]) * 0.5).normalize());
                (points.len() - 1) as u32
            })
        };
        let (ab, bc, ca) = (middle(f[0], f[1]), middle(f[1], f[2]), middle(f[2], f[0]));
        finer.extend([[f[0], ab, ca], [ab, f[1], bc], [ca, bc, f[2]], [ab, bc, ca]]);
    }
    faces = finer;
    for p in &points {
        soft.add_point(*p * 0.3 + Vec3::Y * 1.0, 0.02);
    }
    let before = soft.volume_of(&faces);
    soft.add_faces(&faces, 1e-5, f32::NAN);
    soft.add_pressure(faces.clone(), 1.0, 0.0);
    run(&mut soft, 4.0, &[ground()], &HashMap::new(), &Air::still());
    let after = soft.volume_of(&faces);
    assert!((after / before - 1.0).abs() < 0.05, "it keeps its volume: {before} then {after}");
    let lowest = soft.positions.iter().map(|p| p.y).fold(f32::MAX, f32::min);
    assert!(lowest > 0.0 && lowest < 0.06, "it rests on the ground: {lowest}");
}

#[test]
fn a_tet_keeps_its_volume() {
    let mut soft = Soft { radius: 0.02, ..Default::default() };
    for p in [Vec3::ZERO, Vec3::X, Vec3::Y, Vec3::Z] {
        soft.add_point(p * 0.5 + Vec3::Y * 2.0, 0.1);
    }
    soft.add_tet([0, 1, 2, 3], 0.0);
    // Squashed flat, it comes back.
    soft.positions[3].z = 0.01;
    soft.settings.gravity_scale = 0.0;
    run(&mut soft, 0.5, &[], &HashMap::new(), &Air::still());
    let volume = soft.tet_volume([0, 1, 2, 3]);
    assert!((volume - soft.tets[0].rest).abs() < 1e-3, "{volume} from {}", soft.tets[0].rest);
}

#[test]
fn what_hangs_from_a_body_pulls_it_down_by_its_weight() {
    let body = Entity::from_bits(7);
    let mut soft = rope(8, 1.0, 2.0);
    soft.pins[0].anchor = Anchor::On { entity: body, local: Vec3::ZERO };
    soft.settings.damping = 2.0;
    let mut bodies = HashMap::new();
    bodies.insert(body, BodyView { position: Vec3::new(0.0, 5.0, 0.0), rotation: Quat::IDENTITY, linear_velocity: Vec3::ZERO, angular_velocity: Vec3::ZERO, inverse_mass: 0.1, inverse_inertia: glam::Mat3::ZERO });
    let pushes = run(&mut soft, 8.0, &[], &bodies, &Air::still());
    let pull: Vec3 = pushes.iter().filter(|p| p.entity == body).map(|p| p.impulse).sum::<Vec3>() * 60.0;
    // Two kilograms, the tied point's too.
    let weight = 9.81 * 2.0;
    assert!((pull.y + weight).abs() < weight * 0.1, "it pulls down by its weight: {pull} against {weight}");
    assert!(pull.x.abs() < 0.5);
}

#[test]
fn what_rests_on_a_body_presses_on_it() {
    let body = Entity::from_bits(9);
    let mut soft = Soft { radius: 0.05, ..Default::default() };
    soft.add_point(Vec3::new(0.0, 1.06, 0.0), 3.0);
    let block = record(body, Shape::Cuboid { half: Vec3::splat(0.5) }, Vec3::new(0.0, 0.5, 0.0), Some(0));
    let mut bodies = HashMap::new();
    bodies.insert(body, BodyView { position: Vec3::new(0.0, 0.5, 0.0), rotation: Quat::IDENTITY, linear_velocity: Vec3::ZERO, angular_velocity: Vec3::ZERO, inverse_mass: 0.05, inverse_inertia: glam::Mat3::ZERO });
    let pushes = run(&mut soft, 2.0, &[block], &bodies, &Air::still());
    let press: f32 = pushes.iter().map(|p| p.impulse.y).sum::<f32>() * 60.0;
    assert!((press + 3.0 * 9.81).abs() < 3.0, "it presses down by its weight: {press}");
}

#[test]
fn a_point_that_comes_to_no_number_is_put_back() {
    let mut soft = Soft { radius: 0.05, ..Default::default() };
    soft.add_point(Vec3::new(0.0, 2.0, 0.0), 1.0);
    soft.velocities[0] = Vec3::splat(f32::NAN);
    run(&mut soft, 0.1, &[], &HashMap::new(), &Air::still());
    assert!(soft.positions[0].is_finite());
}

#[test]
fn still_air_is_still_and_a_wind_blows_its_way_on_average() {
    assert_eq!(Air::still().velocity(Vec3::new(3.0, 1.0, 2.0), 10.0), Vec3::ZERO);
    let air = Air::from_wind(&Wind { speed: 6.0, toward: 90.0, gusts: 0.6, turbulence: 0.3, ..Wind::default() }, 0.0);
    let mut sum = Vec3::ZERO;
    let mut fastest = 0.0f32;
    let mut slowest = f32::MAX;
    for i in 0..2000 {
        let v = air.velocity(Vec3::new(1.0, 2.0, 3.0), i as f32 * 0.05);
        sum += v;
        fastest = fastest.max(v.length());
        slowest = slowest.min(v.length());
    }
    let average = sum / 2000.0;
    assert!(average.x > 4.5 && average.x < 7.5 && average.z.abs() < 1.5, "it blows toward +X: {average}");
    assert!(fastest > 8.0 && slowest < 4.5, "in gusts and lulls: {slowest} to {fastest}");
}

#[test]
fn a_gust_is_carried_along_by_the_wind() {
    let air = Air::from_wind(&Wind { speed: 5.0, toward: 90.0, gusts: 1.0, turbulence: 0.0, ..Wind::default() }, 0.0);
    // What blows here now blows ten metres downwind two seconds on.
    for t in [0.0, 3.0, 7.5] {
        let here = air.velocity(Vec3::new(0.0, 1.0, 0.0), t);
        let there = air.velocity(Vec3::new(10.0, 1.0, 0.0), t + 2.0);
        assert!((here - there).length() < 1e-3, "{here} then {there}");
    }
}

#[test]
fn a_fan_blows_inside_its_box_and_nowhere_else() {
    let air = Air::still().with_zone(&WindZone { falloff: 1.0, flutter: 0.0, ..WindZone::fan() }, Vec3::ZERO, Quat::IDENTITY);
    let inside = air.velocity(Vec3::new(0.0, 0.0, -2.0), 1.0);
    assert!((inside - Vec3::new(0.0, 0.0, -8.0)).length() < 1e-3, "{inside}");
    assert_eq!(air.velocity(Vec3::new(0.0, 0.0, -5.0), 1.0), Vec3::ZERO);
    // Turned to face +X, it blows that way.
    let turned = Air::still().with_zone(&WindZone { falloff: 1.0, flutter: 0.0, ..WindZone::fan() }, Vec3::ZERO, Quat::from_rotation_y(-std::f32::consts::FRAC_PI_2));
    assert!(turned.velocity(Vec3::new(2.0, 0.0, 0.0), 0.0).x > 7.9);
}

#[test]
fn a_shelter_keeps_the_wind_out() {
    let air = Air::from_wind(&Wind { speed: 6.0, gusts: 0.0, turbulence: 0.0, ..Wind::default() }, 0.0).with_zone(&WindZone::shelter(Vec3::splat(2.0)), Vec3::ZERO, Quat::IDENTITY);
    assert!(air.velocity(Vec3::ZERO, 0.0).length() < 1e-3);
    assert!(air.velocity(Vec3::new(5.0, 0.0, 0.0), 0.0).length() > 5.9);
}

#[test]
fn settings_past_reason_are_taken_within_it() {
    let air = Air::from_wind(&Wind { speed: f32::NAN, toward: f32::INFINITY, gusts: 9.0, turbulence: -1.0, gust_size: 0.0 }, 0.0);
    assert!(air.velocity(Vec3::ONE, 1.0).is_finite());
    let hurricane = Air::from_wind(&Wind { speed: 1e9, ..Wind::default() }, 0.0);
    assert!(hurricane.average.length() <= crate::physics::wind::MOST_WIND + 1e-3);
}
