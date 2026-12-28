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
