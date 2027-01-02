use std::{sync::Arc, time::Duration};

use glam::{Mat4, Quat, Vec2, Vec3};

use super::{
    body::{Body, Build, Ground, Moved, ARM, CHEST, HEAD, HIPS, LEG, TOES},
    *,
};
use crate::{
    actions::Actions,
    app::App,
    assets::Assets,
    input::{ButtonInput, KeyCode, MouseButton},
    nav::{NavGrid, Navigator},
    physics::{PhysicsPlugin, RigidBody},
    reflect::{json, Scene, TypeRegistry},
    render::{Animator, Camera, Gait, Material, Mesh, Mesh3d, Skeleton},
    time::{FixedTime, Time, TimePlugin},
    transform::{Children, GlobalTransform, Name, Parent, TransformPlugin},
};

const DT: f32 = 1.0 / 60.0;
const AHEAD: Vec3 = Vec3::NEG_Z;

/// The physics and nothing else, with no window, a frame as long as is asked.
fn app_at(hz: f64, frames: f64) -> App {
    let mut app = App::new();
    app.add_plugins(TimePlugin).add_plugins(TransformPlugin).insert_resource(FixedTime::from_hz(hz)).add_plugins(PhysicsPlugin);
    app.world.resource_mut::<Time>().set_fixed_step(Some(Duration::from_secs_f64(1.0 / frames)));
    app
}

fn app() -> App {
    let mut app = app_at(60.0, 60.0);
    app.world.spawn((Transform::IDENTITY, Collider::ground()));
    app
}

fn block(app: &mut App, low: Vec3, high: Vec3) -> Entity {
    app.world.spawn((Transform::from_translation((low + high) * 0.5), Collider::cuboid((high - low) * 0.5)))
}

fn put(app: &mut App, at: Vec3) -> Entity {
    app.world.spawn((Transform::from_translation(at + Vec3::Y * 0.89), Walker::default()))
}

fn ask(app: &mut App, person: Entity, direction: Vec3, speed: f32) {
    *app.world.get_mut::<WalkerControls>(person).unwrap() = WalkerControls { direction, speed, ..Default::default() };
}

fn leap(app: &mut App, person: Entity) {
    app.world.get_mut::<WalkerControls>(person).unwrap().jump = 1.0;
}

fn run(app: &mut App, seconds: f32, mut each: impl FnMut(&App)) {
    for _ in 0..(seconds * 60.0).round() as usize {
        app.update();
        each(app);
    }
}

fn of(app: &App, person: Entity) -> &Figure {
    figure(&app.world, person).unwrap()
}

fn state(app: &App, person: Entity) -> &WalkerState {
    app.world.get::<WalkerState>(person).unwrap()
}

fn feet(app: &App, person: Entity) -> Vec3 {
    of(app, person).now.feet
}

/// Where a point of a part is in the world after the last step: from the joint it begins at.
fn on(app: &App, person: Entity, bone: usize, p: Vec3) -> Vec3 {
    let figure = of(app, person);
    let pose = &figure.now.pose;
    figure.now.feet + Quat::from_rotation_y(figure.body.facing) * (pose.place[bone] + pose.turn[bone] * p) * figure.size
}

fn joint(app: &App, person: Entity, bone: usize) -> Vec3 {
    on(app, person, bone, Vec3::ZERO)
}

fn knee(app: &App, person: Entity, k: usize) -> f32 {
    let [h, n, a] = [0, 1, 2].map(|i| joint(app, person, LEG[k] + i));
    (n - h).angle_between(a - n).to_degrees()
}

/// The end of the toes, and the heel.
fn sole(app: &App, person: Entity, k: usize) -> [Vec3; 2] {
    let build = &of(app, person).body.build;
    let toes = build.joints[TOES[k]] - build.joints[LEG[k] + 2];
    [on(app, person, TOES[k], build.tip - toes), on(app, person, LEG[k] + 2, build.heel)]
}

// ---- One component is enough.

#[test]
fn one_empty_component_set_by_name_is_a_whole_person() {
    let mut app = app();
    let person = app.world.spawn(Transform::from_xyz(2.0, 1.2, 0.0));
    let value = json::parse("{}").unwrap();
    app.world.resource_scope(|world, registry: &mut TypeRegistry| (registry.get("mira.Walker").unwrap().insert)(world, person, &value).unwrap());
    run(&mut app, 2.0, |_| {});
    assert!(app.world.has::<CharacterController>(person) && app.world.has::<Collider>(person) && app.world.has::<RigidBody>(person) && app.world.has::<WalkerControls>(person));
    let state = state(&app, person);
    assert!(state.afoot && state.left.down && state.right.down, "{state:?}");
    let at = app.world.get::<Transform>(person).unwrap().translation;
    assert!((at.y - 0.89).abs() < 0.01 && at.x == 2.0, "{at}");
    for k in 0..2 {
        for p in sole(&app, person, k) {
            assert!(p.y.abs() < 0.012, "a sole is at {p}");
        }
    }
}

/// One put down a little above the ground, where the ground is already known (in the middle
/// of a run, say), falls and stands on it, and doesn't stand on the air where they were put.
#[test]
fn one_put_down_above_the_ground_lands_on_it() {
    let mut app = app();
    app.update();
    let person = put(&mut app, Vec3::new(2.0, 0.31, 0.0));
    run(&mut app, 2.0, |_| {});
    let state = state(&app, person);
    assert!(state.afoot && state.left.down && state.right.down, "{state:?}");
    for k in 0..2 {
        for p in sole(&app, person, k) {
            assert!(p.y.abs() < 0.012, "a sole is at {p}");
        }
    }
}

#[test]
fn what_the_entity_has_already_is_left_alone() {
    let mut app = app();
    let own = Collider::capsule(1.5, 0.2).with_friction(0.77);
    let person = app.world.spawn((Transform::from_xyz(0.0, 1.0, 0.0), CharacterController { step_height: 0.1, ..CharacterController::new(1.5, 0.2) }, own, Walker::default()));
    run(&mut app, 1.0, |_| {});
    app.world.get_mut::<Walker>(person).unwrap().height = 1.9;
    run(&mut app, 0.2, |_| {});
    let controller = app.world.get::<CharacterController>(person).unwrap();
    assert_eq!((controller.height, controller.radius, controller.step_height), (1.5, 0.2, 0.1));
    assert_eq!(app.world.get::<Collider>(person).unwrap().friction, 0.77);
    // And its feet are at the foot of that.
    assert!(sole(&app, person, 0)[1].y.abs() < 0.02, "{}", sole(&app, person, 0)[1]);
}

// ---- The walk, as it was in the game it comes from.

/// The heel and then the end of the toes of a foot that is down stay where they are, at a walk
/// and at a run.
#[test]
fn feet_stay_put_while_they_bear() {
    for speed in [1.55f32, 4.4] {
        let mut app = app();
        let person = put(&mut app, Vec3::ZERO);
        app.update();
        ask(&mut app, person, AHEAD, speed);
        let mut was: [Option<Vec3>; 2] = [None; 2];
        let mut n = 0;
        run(&mut app, 7.0, |app| {
            n += 1;
            for k in 0..2 {
                let foot = of(app, person).body.feet[k];
                let [tip, heel] = sole(app, person, k);
                let bears = if foot.phase > 0.2 { tip } else { heel };
                let down = foot.swing.is_none();
                if let (Some(was), true, true) = (was[k], down && (foot.phase - 0.2).abs() > 0.05, n > 90) {
                    assert!(was.distance(bears) < 0.02, "at {speed}: a foot slid from {was} to {bears}");
                }
                was[k] = down.then_some(bears);
                assert!(tip.y.min(heel.y) > -0.03, "at {speed}: a foot is in the ground: {tip} {heel}");
            }
        });
        let state = state(&app, person);
        assert!((state.speed - speed).abs() < 0.1, "{}", state.speed);
        assert!((9..30).contains(&(state.left.falls + state.right.falls)), "{state:?} in seven seconds");
        assert!(state.left.falls.abs_diff(state.right.falls) <= 1);
    }
}

#[test]
fn a_foot_comes_down_heel_first_and_leaves_by_its_toes() {
    let mut app = app();
    let person = put(&mut app, Vec3::ZERO);
    app.update();
    ask(&mut app, person, AHEAD, 1.4);
    run(&mut app, 2.0, |_| {});
    let (mut landed, mut left) = (0, 0);
    let mut was = [true; 2];
    let mut before = [[Vec3::ZERO; 2]; 2];
    run(&mut app, 4.0, |app| {
        for k in 0..2 {
            let down = of(app, person).body.feet[k].swing.is_none();
            let [tip, heel] = sole(app, person, k);
            if down && !was[k] {
                assert!(tip.y > heel.y + 0.05, "it lands on its heel: {tip} {heel}");
                landed += 1;
            }
            if !down && was[k] {
                let [tip, heel] = before[k];
                assert!(heel.y > tip.y + 0.09, "it leaves by its toes: {tip} {heel}");
                left += 1;
            }
            (was[k], before[k]) = (down, [tip, heel]);
        }
    });
    assert!(landed >= 6 && left >= 6);
}

/// Knees bend about as people's do: nearly straight at a walk where the foot lands, and bent
/// through sixty degrees and more as it swings.
#[test]
fn knees_go_as_peoples_do() {
    for (speed, most, least) in [(1.55, 58.0..78.0, 0.0..14.0), (4.4, 95.0..130.0, 3.0..32.0)] {
        let mut app = app();
        let person = put(&mut app, Vec3::ZERO);
        app.update();
        ask(&mut app, person, AHEAD, speed);
        run(&mut app, 3.0, |_| {});
        let mut bends = vec![];
        run(&mut app, 3.0, |app| bends.push(knee(app, person, 0)));
        let (low, high) = (bends.iter().copied().fold(f32::MAX, f32::min), bends.iter().copied().fold(0.0, f32::max));
        assert!(most.contains(&high) && least.contains(&low), "at {speed}: from {low} to {high}");
    }
}

/// The chest turns against the hips, and each arm goes with the other side's leg.
#[test]
fn the_upper_half_goes_against_the_lower() {
    let mut app = app();
    let person = put(&mut app, Vec3::ZERO);
    app.update();
    ask(&mut app, person, AHEAD, 1.55);
    run(&mut app, 3.0, |_| {});
    let (mut turns, mut swings, mut most) = (0.0, 0.0, 0.0f32);
    run(&mut app, 4.0, |app| {
        let pose = &of(app, person).now.pose;
        let yaw = |bone: usize| (pose.turn[bone] * Vec3::Z).x;
        turns += yaw(HIPS) * yaw(CHEST);
        let ahead = |bone: usize, from: usize| (pose.place[bone] - pose.place[from]).z;
        swings += ahead(ARM[0] + 2, ARM[0]) * ahead(LEG[1] + 2, LEG[1]);
        most = most.max(ahead(ARM[0] + 2, ARM[0]).abs());
    });
    assert!(turns < -0.05, "the chest goes with the hips: {turns}");
    assert!(swings > 1.0 && most > 0.12, "the arms don't swing: {swings}, {most}");
}

/// No joint is thrown about, whatever is asked: starting, stopping, turning round, jumping and
/// coming down.
#[test]
fn nothing_jerks() {
    let parts: [(Vec3, f32, bool, f32); 9] = [
        (AHEAD, 1.55, false, 1.2),
        (Vec3::ZERO, 0.0, false, 1.0),
        (-AHEAD, 1.55, false, 1.0),
        (Vec3::X, 4.4, false, 1.2),
        (Vec3::NEG_X, 4.4, false, 1.2),
        (Vec3::ZERO, 0.0, true, 1.4),
        (AHEAD, 4.4, false, 1.0),
        (AHEAD, 4.4, true, 1.4),
        (Vec3::ZERO, 0.0, false, 1.0),
    ];
    let mut app = app();
    let person = put(&mut app, Vec3::ZERO);
    app.update();
    let mut last: Option<Vec<Vec3>> = None;
    let mut worst = (0.0f32, String::new());
    for (n, (way, speed, jumps, long)) in parts.into_iter().enumerate() {
        ask(&mut app, person, way, speed);
        if jumps {
            leap(&mut app, person);
        }
        let mut i = 0;
        run(&mut app, long, |app| {
            i += 1;
            // About their own place and way.
            let pose = &of(app, person).now.pose;
            let now = [HIPS, CHEST, HEAD, ARM[0] + 1, ARM[0] + 2, ARM[1] + 2, LEG[0] + 1, LEG[1] + 1, LEG[0] + 2, LEG[1] + 2].map(|b| pose.place[b]).to_vec();
            for (b, (a, c)) in last.iter().flatten().zip(&now).enumerate() {
                let quick = a.distance(*c) / DT;
                if quick > worst.0 {
                    worst = (quick, format!("joint {b} at {quick:.1} m/s, in part {n}, {i} steps in: {:?} {:?}", of(app, person).body.feet, of(app,person).mover));
                }
            }
            last = Some(now);
        });
    }
    assert!(state(&app, person).afoot);
    // A sprinter's foot goes back under the body at about nine.
    assert!(worst.0 < 12.0, "{}", worst.1);
}

#[test]
fn standing_still_is_still() {
    let mut app = app();
    let person = put(&mut app, Vec3::ZERO);
    run(&mut app, 2.0, |_| {});
    let a = of(&app, person).now.pose;
    app.update();
    let b = of(&app, person).now.pose;
    for bone in 0..body::BONES {
        assert!(a.place[bone].distance(b.place[bone]) < 0.004 && a.turn[bone].angle_between(b.turn[bone]) < 0.01);
    }
}

/// One stops within a step or two, with the feet side by side.
#[test]
fn stopping_takes_a_step_or_two() {
    for (speed, within) in [(1.55, 0.6), (4.4, 1.9)] {
        let mut app = app();
        let person = put(&mut app, Vec3::ZERO);
        app.update();
        ask(&mut app, person, AHEAD, speed);
        run(&mut app, 3.0, |_| {});
        let from = feet(&app, person).z;
        ask(&mut app, person, Vec3::ZERO, 0.0);
        run(&mut app, 2.5, |_| {});
        let far = from - feet(&app, person).z;
        assert!(state(&app, person).speed < 1e-3 && far < within, "at {speed}: {far} m");
        let stands = &of(&app, person).body.feet;
        assert!(stands.iter().all(|f| f.swing.is_none()) && (stands[0].at.z - stands[1].at.z).abs() < 0.25);
        let apart = (stands[0].at.x - stands[1].at.x).abs();
        assert!((0.12..0.36).contains(&apart), "{apart} apart");
    }
}

#[test]
fn one_slides_along_a_wall_and_not_through_it() {
    let mut app = app();
    block(&mut app, Vec3::new(-20.0, 0.0, -2.0), Vec3::new(20.0, 3.0, -1.0));
    let person = put(&mut app, Vec3::ZERO);
    app.update();
    ask(&mut app, person, Vec3::new(0.64, 0.0, -0.76), 1.55);
    run(&mut app, 4.0, |_| {});
    let at = feet(&app, person);
    assert!(at.z > -0.74 && at.x > 2.0, "{at}");
    // Straight at it, they stand before it and do not walk on the spot.
    ask(&mut app, person, AHEAD, 1.55);
    run(&mut app, 2.0, |_| {});
    let falls = state(&app, person).left.falls + state(&app, person).right.falls;
    run(&mut app, 2.0, |_| {});
    assert!(state(&app, person).left.falls + state(&app, person).right.falls <= falls + 1, "they walk on the spot");
}

/// A jump goes as high as it is said to, from standing, and comes down on both feet.
#[test]
fn a_jump_goes_up_and_comes_down() {
    for (speed, hz) in [(0.0, 60.0), (4.4, 60.0), (0.0, 30.0), (0.0, 120.0)] {
        let mut app = app_at(hz, 60.0);
        app.world.spawn((Transform::IDENTITY, Collider::ground()));
        let person = put(&mut app, Vec3::ZERO);
        app.update();
        ask(&mut app, person, AHEAD, speed);
        run(&mut app, 2.0, |_| {});
        let falls = state(&app, person).left.falls;
        leap(&mut app, person);
        let (mut top, mut aloft) = (0.0f32, 0);
        run(&mut app, 1.5, |app| {
            top = top.max(feet(app, person).y);
            aloft += !state(app, person).afoot as u32;
        });
        let want = if speed > 0.0 { 0.45..0.6 } else { 0.57..0.63 };
        assert!(want.contains(&top), "at {speed} and {hz} steps: {top}");
        let state = state(&app, person);
        assert!(state.afoot && feet(&app, person).y.abs() < 5e-3 && aloft > 20);
        // Held down, it is one jump and no more.
        assert!(speed > 0.0 || state.left.falls == falls + 1 && state.left.strength > 0.8, "{state:?}");
    }
}

/// As high as the settings say, under whatever gravity; and not at all for one who can't.
#[test]
fn a_jump_is_as_high_as_its_setting_on_any_world() {
    for (high, gravity) in [(1.2, 9.81), (0.6, 1.62), (0.0, 9.81)] {
        let mut app = app();
        app.world.resource_mut::<PhysicsSettings>().gravity = Vec3::NEG_Y * gravity;
        let person = put(&mut app, Vec3::ZERO);
        app.world.get_mut::<Walker>(person).unwrap().jump_height = high;
        run(&mut app, 0.5, |_| {});
        leap(&mut app, person);
        let mut top = 0.0f32;
        run(&mut app, 4.0, |app| top = top.max(feet(app, person).y));
        assert!((top - high).abs() < 0.03, "{high} under {gravity}: {top}");
        assert!(state(&app, person).afoot);
    }
}

#[test]
fn a_head_turns_to_what_it_is_told_to_look_at() {
    let mut app = app();
    let person = put(&mut app, Vec3::ZERO);
    let looks = |app: &App| {
        let figure = of(app, person);
        Quat::from_rotation_y(figure.body.facing) * figure.now.pose.turn[HEAD] * Vec3::Z
    };
    app.update();
    // To its right, up, and behind it, which is as far as a neck goes.
    for (look, right, up) in [(Vec3::new(1.0, 0.0, -1.0), 0.4..0.9, -0.2..0.2), (Vec3::new(0.0, 0.5, -1.0), -0.2..0.2, 0.15..0.6), (Vec3::new(1.0, 0.0, 0.1), 0.5..0.95, -0.2..0.2)] {
        *app.world.get_mut::<WalkerControls>(person).unwrap() = WalkerControls { look, ..Default::default() };
        run(&mut app, 1.5, |_| {});
        let now = looks(&app);
        assert!(right.contains(&now.x) && up.contains(&now.y), "told {look}, it looks {now}");
    }
    assert!(state(&app, person).speed < 1e-3);
}

/// And as high where frames are few.
#[test]
fn a_jump_is_as_high_at_ten_frames_a_second() {
    let mut app = app_at(60.0, 10.0);
    app.world.spawn((Transform::IDENTITY, Collider::ground()));
    let person = put(&mut app, Vec3::ZERO);
    app.update();
    leap(&mut app, person);
    let mut top = 0.0f32;
    for _ in 0..15 {
        app.update();
        top = top.max(feet(&app, person).y);
    }
    assert!((0.5..0.63).contains(&top), "{top}");
    assert!(state(&app, person).afoot);
}

/// Walking off an edge one falls, and lands on what is below; and nobody stands on the air at
/// the edge with the round of their controller on it.
#[test]
fn off_an_edge_one_falls() {
    let mut app = app();
    block(&mut app, Vec3::new(-5.0, 0.0, -1.0), Vec3::new(5.0, 3.0, 5.0));
    let person = put(&mut app, Vec3::Y * 3.0);
    app.update();
    ask(&mut app, person, AHEAD, 1.55);
    let mut fell = false;
    run(&mut app, 3.0, |app| fell |= !state(app, person).afoot);
    let now = state(&app, person);
    assert!(fell && now.afoot && feet(&app, person).y.abs() < 0.01, "{}", feet(&app, person));
    assert!(now.left.strength < 1.0, "steps since: {now:?}");

    // Left with their middle just over it, they go down too.
    let other = put(&mut app, Vec3::new(2.0, 3.0, -1.05));
    let mut hardest = 0.0f32;
    run(&mut app, 2.5, |app| hardest = hardest.max(state(app, other).left.strength));
    assert!(feet(&app, other).y < 0.01, "they stand on the air at {}", feet(&app, other));
    assert!(hardest > 0.8, "{hardest}");
}

/// Up a stair each foot comes down on a tread, one after the other, and stays above it.
#[test]
fn feet_go_from_tread_to_tread() {
    const GOING: f32 = 0.295;
    const RISER: f32 = 0.19;
    const STEPS: i32 = 19;
    for down in [false, true] {
        let mut app = app();
        // It begins a metre away, and goes up or down.
        let height = |z: f32| {
            let n = (((-z - 1.0) / GOING).floor() as i32 + 1).clamp(0, STEPS);
            if down { (STEPS - n) as f32 * RISER } else { n as f32 * RISER }
        };
        for n in 0..=STEPS {
            let (near, far) = (if n == 0 { 4.0 } else { -1.0 - (n - 1) as f32 * GOING }, if n == STEPS { -40.0 } else { -1.0 - n as f32 * GOING });
            let high = height((near.min(0.0) + far) * 0.5);
            if high > 0.0 {
                block(&mut app, Vec3::new(-2.0, -1.0, far), Vec3::new(2.0, high, near));
            }
        }
        let person = put(&mut app, Vec3::Y * height(0.0));
        app.update();
        ask(&mut app, person, AHEAD, 1.55);
        let (mut steps, mut fallen) = (vec![], [0; 2]);
        run(&mut app, 12.0, |app| {
            let state = state(app, person);
            assert!(state.afoot, "down {down}: in the air at {}", feet(app, person));
            for (k, foot) in [state.left, state.right].into_iter().enumerate() {
                if foot.falls > fallen[k] {
                    fallen[k] = foot.falls;
                    steps.push(-foot.at.z);
                }
                for p in sole(app, person, k) {
                    // By less than three centimetres any way out of it: a heel may brush an edge.
                    let out = height(p.z).min(height(p.z - 0.03)).min(height(p.z + 0.03));
                    assert!(p.y > out - 0.03, "down {down}: a foot is {} into the stair at {p}: {:?}", height(p.z) - p.y, of(app, person).body.feet[k]);
                }
            }
        });
        let on: Vec<f32> = steps.iter().copied().filter(|z| (1.5..6.0).contains(z)).collect();
        assert!(on.len() >= 13, "down {down}: {on:?}");
        for pair in on.windows(2) {
            assert!((pair[1] - pair[0] - GOING).abs() < 0.12, "down {down}: a step of {}: {on:?}", pair[1] - pair[0]);
        }
    }
}

// ---- What it stands on.

#[test]
fn feet_lie_along_a_slope() {
    let mut app = app_at(60.0, 60.0);
    let tip = Quat::from_rotation_x(0.25);
    app.world.spawn((Transform::IDENTITY.with_rotation(tip), Collider::cuboid(Vec3::new(20.0, 0.5, 40.0)).at(Vec3::NEG_Y * 0.5)));
    let person = put(&mut app, Vec3::Y * 0.1);
    run(&mut app, 1.0, |_| {});
    let off = |p: Vec3| (tip.inverse() * p).y;
    for walks in [false, true] {
        if walks {
            ask(&mut app, person, AHEAD, 1.3);
            run(&mut app, 1.5, |_| {});
        }
        run(&mut app, 1.5, |app| {
            for k in 0..2 {
                let foot = of(app, person).body.feet[k];
                if foot.swing.is_none() && (0.2..0.32).contains(&foot.phase) {
                    for p in sole(app, person, k) {
                        assert!(off(p).abs() < 0.03, "walking {walks}, a sole is {} off the slope at {p}", off(p));
                    }
                }
            }
        });
    }
    assert!(feet(&app, person).y > 0.4, "up it: {}", feet(&app, person));
}

#[test]
fn what_moves_under_them_takes_them_along() {
    // A floor that goes sideways, one that turns, and one that goes up and down.
    for (name, slides, spins) in [("a cart", Vec3::X * 1.5, 0.0), ("a turntable", Vec3::ZERO, 0.6), ("a lift", Vec3::Y * 0.8, 0.0), ("a lift going down", Vec3::Y * -0.8, 0.0), ("a quick lift going down", Vec3::Y * -4.0, 0.0)] {
        let mut app = app_at(60.0, 60.0);
        let body = RigidBody { angular_velocity: Vec3::Y * spins, ..RigidBody::kinematic().with_velocity(slides) };
        let floor = app.world.spawn((Transform::from_xyz(0.0, 4.5, 0.0), Collider::cuboid(Vec3::new(5.0, 0.5, 5.0)), body));
        let person = put(&mut app, Vec3::new(1.0, 5.0, 0.0));
        run(&mut app, 0.5, |_| {});
        let own = |app: &App, p: Vec3| {
            let floor = app.world.get::<Transform>(floor).unwrap();
            floor.rotation.inverse() * (p - floor.translation)
        };
        let (was, foot) = (own(&app, feet(&app, person)), own(&app, sole(&app, person, 0)[1]));
        run(&mut app, 3.0, |app| assert!(state(app, person).afoot, "{name}: they left the floor"));
        let (now, foot_now) = (own(&app, feet(&app, person)), own(&app, sole(&app, person, 0)[1]));
        assert!(now.distance(was) < 0.03, "{name}: they were at {was} of it and are at {now}");
        assert!(foot_now.distance(foot) < 0.03, "{name}: a foot went from {foot} to {foot_now}");
        assert_eq!(state(&app, person).left.falls + state(&app, person).right.falls, 0, "{name}: they step where they need not");
    }
}

#[test]
fn a_world_of_blocks_is_ground_too() {
    let mut app = app_at(60.0, 60.0);
    let mut registry = BlockRegistry::default();
    let stone = registry.register(crate::voxel::Block::uniform("stone", 0));
    let mut world = VoxelWorld::default();
    let mut chunk = crate::voxel::ChunkData::default();
    for x in 0..16 {
        for z in 0..16 {
            chunk.set(glam::IVec3::new(x, 0, z), stone);
        }
    }
    world.insert_chunk(glam::IVec3::ZERO, chunk);
    app.insert_resource(world).insert_resource(registry);
    let person = put(&mut app, Vec3::new(8.0, 1.2, 12.0));
    run(&mut app, 0.6, |_| {});
    ask(&mut app, person, AHEAD, 1.55);
    run(&mut app, 3.0, |app| assert!(state(app, person).afoot));
    assert!(state(&app, person).left.falls > 1 && (state(&app, person).left.at.y - 1.0).abs() < 0.01, "{:?}", state(&app, person));
}

// ---- Asked by others.

#[test]
fn whatever_steers_a_character_steers_a_walker() {
    let mut app = app();
    app.add_plugins(crate::nav::NavPlugin);
    let mut grid = NavGrid::new(Vec2::splat(-10.0), 0.5, 40, 40);
    for x in 0..40 {
        for z in 0..40 {
            grid.set((x, z), Some(0.0));
        }
    }
    app.insert_resource(grid);
    let person = put(&mut app, Vec3::ZERO);
    let mut navigator = Navigator::new(1.4);
    navigator.go_to(Vec3::new(4.0, 0.0, 3.0));
    app.world.insert(person, navigator);
    let mut most = 0.0f32;
    run(&mut app, 6.0, |app| most = most.max(state(app, person).speed));
    assert!(app.world.get::<Navigator>(person).unwrap().arrived);
    let at = feet(&app, person);
    assert!(at.distance(Vec3::new(4.0, 0.0, 3.0)) < 0.6 && state(&app, person).speed < 0.01, "{at}");
    assert!((1.3..1.5).contains(&most), "{most}");
    assert!(state(&app, person).left.falls > 3);
}

#[test]
fn taking_it_away_leaves_a_character_that_stands() {
    let mut app = app();
    app.init_resource::<Assets<Mesh>>();
    let person = put(&mut app, Vec3::ZERO);
    run(&mut app, 0.2, |_| {});
    ask(&mut app, person, AHEAD, 1.5);
    run(&mut app, 0.5, |_| {});
    assert!(app.world.storage::<WalkerPart>().unwrap().entities().len() == body::BONES);
    app.world.remove::<Walker>(person);
    let at = app.world.get::<Transform>(person).unwrap().translation;
    run(&mut app, 1.0, |_| {});
    assert!(app.world.get::<Transform>(person).unwrap().translation.distance(at) < 0.1);
    assert!(app.world.storage::<WalkerPart>().unwrap().entities().is_empty() && !app.world.has::<WalkerState>(person) && !app.world.has::<WalkerControls>(person));
    assert!(app.world.storage::<Kept>().unwrap().entities().is_empty());

    // And the whole entity, as well.
    let person = put(&mut app, Vec3::X);
    run(&mut app, 0.2, |_| {});
    app.world.despawn(person);
    run(&mut app, 0.2, |_| {});
    assert!(app.world.storage::<WalkerPart>().unwrap().entities().is_empty());
}

// ---- Settings.

#[test]
fn settings_changed_while_the_game_stands_still_are_seen_and_kept() {
    let mut app = app();
    app.init_resource::<Assets<Mesh>>();
    let person = put(&mut app, Vec3::new(3.0, 0.0, -2.0));
    ask(&mut app, person, AHEAD, 1.5);
    run(&mut app, 1.3, |_| {});
    app.world.resource_mut::<Time>().set_fixed_step(Some(Duration::ZERO));
    let z = app.world.get::<Transform>(person).unwrap().translation.z;
    app.world.get_mut::<Walker>(person).unwrap().height = 1.2;
    app.update();
    app.update();
    let at = app.world.get::<Transform>(person).unwrap().translation;
    assert!((at.y - 0.6).abs() < 0.02 && (at.z - z).abs() < 1e-3, "on the ground, and where they were: {at}");
    assert_eq!(app.world.get::<CharacterController>(person).unwrap().height, 1.2);
    let head = part(&app, person, BodyPart::Head);
    let high = app.world.get::<GlobalTransform>(head).unwrap().translation().y;
    assert!((0.95..1.05).contains(&high), "the head is at {high}");
    // And they walk on, small.
    app.world.resource_mut::<Time>().set_fixed_step(Some(Duration::from_secs_f32(DT)));
    run(&mut app, 2.0, |app| {
        for (k, thigh) in LEG.into_iter().enumerate() {
            let [tip, heel] = sole(app, person, k);
            assert!(tip.y.min(heel.y) > -0.02 && joint(app, person, thigh).distance(joint(app, person, thigh + 2)) < 0.6);
        }
    });
    assert!((state(&app, person).speed - 1.5).abs() < 0.05);
}

#[test]
fn a_scene_brings_back_one_of_each_and_they_walk() {
    let mut app = app();
    app.init_resource::<Assets<Mesh>>();
    let person = put(&mut app, Vec3::ZERO);
    app.world.get_mut::<Walker>(person).unwrap().height = 1.6;
    ask(&mut app, person, AHEAD, 1.5);
    run(&mut app, 1.0, |_| {});
    let scene = app.world.resource_scope(|world, registry: &mut TypeRegistry| Scene::capture(world, registry));
    let text = scene.to_json();
    assert!(text.contains("mira.Walker") && !text.contains("WalkerControls") && !text.contains("WalkerState") && !text.contains("Left thigh"), "{text}");
    let read = Scene::from_json(&text).unwrap();

    let mut other = self::app();
    other.init_resource::<Assets<Mesh>>();
    other.world.resource_scope(|world, registry: &mut TypeRegistry| read.spawn(world, registry));
    run(&mut other, 1.0, |_| {});
    let all = all(&other.world);
    assert_eq!(all.len(), 1);
    let person = all[0];
    assert_eq!(other.world.get::<CharacterController>(person).unwrap().height, 1.6);
    assert_eq!(other.world.storage::<WalkerPart>().unwrap().entities().len(), body::BONES);
    // Loaded in the middle of a step, they stand until someone asks.
    assert!(state(&other, person).afoot && state(&other, person).speed < 1e-3, "{:?}", state(&other, person));
    let from = feet(&other, person);
    ask(&mut other, person, Vec3::X, 1.5);
    run(&mut other, 2.0, |_| {});
    assert!(feet(&other, person).x > from.x + 1.5);
    // Settings are still followed after that.
    other.world.get_mut::<Walker>(person).unwrap().height = 1.9;
    run(&mut other, 0.1, |_| {});
    assert_eq!(other.world.get::<CharacterController>(person).unwrap().height, 1.9);
}

#[test]
fn settings_past_reason_are_survived() {
    let nan = f32::NAN;
    let wild = [
        Walker { height: nan, radius: nan, walk_speed: nan, run_speed: nan, starting: nan, stopping: nan, turning: nan, jump_height: nan, step_height: nan, landing: nan, arm_swing: nan, lean: nan, ..Default::default() },
        Walker { height: 0.0, radius: -3.0, starting: 0.0, stopping: 0.0, turning: 0.0, step_height: -1.0, ..Default::default() },
        Walker { height: 1e9, radius: 1e9, run_speed: f32::INFINITY, starting: f32::INFINITY, stopping: f32::INFINITY, turning: f32::INFINITY, jump_height: 1e9, step_height: 1e9, landing: 1e9, arm_swing: 1e9, lean: 1e9, ..Default::default() },
    ];
    for walker in wild {
        let mut app = app();
        let person = app.world.spawn((Transform::from_xyz(0.0, 2.0, 0.0), walker.clone()));
        app.update();
        *app.world.get_mut::<WalkerControls>(person).unwrap() = WalkerControls { direction: Vec3::splat(nan), speed: f32::INFINITY, look: Vec3::splat(f32::INFINITY), jump: nan };
        run(&mut app, 0.5, |_| {});
        *app.world.get_mut::<WalkerControls>(person).unwrap() = WalkerControls { direction: Vec3::new(1.0, 5.0, 1.0), speed: f32::INFINITY, look: Vec3::Y, jump: 9.0 };
        run(&mut app, 1.5, |app| {
            let pose = &of(app, person).now.pose;
            assert!(pose.place.iter().all(|p| p.is_finite()) && pose.turn.iter().all(|q| q.is_finite()), "{walker:?}");
            assert!(app.world.get::<Transform>(person).unwrap().translation.is_finite());
        });
    }
}

// ---- Looks.

fn part(app: &App, person: Entity, which: BodyPart) -> Entity {
    let below = app.world.get::<Children>(person).unwrap();
    below.iter().find(|entity| app.world.get::<WalkerPart>(*entity).is_some_and(|own| own.part == which)).unwrap()
}

#[test]
fn a_plain_figure_is_there_until_there_is_a_look_of_the_games_own() {
    let mut app = app();
    app.init_resource::<Assets<Mesh>>();
    let person = put(&mut app, Vec3::ZERO);
    run(&mut app, 0.1, |_| {});
    let parts = |app: &App| app.world.storage::<WalkerPart>().map_or(0, |all| all.entities().len());
    assert_eq!(parts(&app), body::BONES);
    // Drawn where it was worked out to be: the head up, the feet on the ground, facing -Z.
    let at = |app: &App, which| app.world.get::<GlobalTransform>(part(app, person, which)).unwrap().0;
    assert!((at(&app, BodyPart::Head).w_axis.y - 1.52).abs() < 0.03 && at(&app, BodyPart::LeftFoot).w_axis.y < 0.11);
    assert!(at(&app, BodyPart::LeftThigh).w_axis.x < -0.05 && at(&app, BodyPart::LeftToes).w_axis.z < -0.05);
    assert!(at(&app, BodyPart::Chest).transform_vector3(Vec3::NEG_Z).z < -0.9);
    // Two share their meshes.
    let other = put(&mut app, Vec3::X * 3.0);
    run(&mut app, 0.1, |_| {});
    let mesh = |app: &App, person| app.world.get::<Mesh3d>(part(app, person, BodyPart::Chest)).unwrap().0;
    assert_eq!(mesh(&app, person), mesh(&app, other));
    app.world.despawn(other);
    // Painted anew, and told to be nothing, and to be something again.
    app.world.get_mut::<Walker>(person).unwrap().color = Color::rgb(0.0, 0.0, 1.0);
    run(&mut app, 0.1, |_| {});
    assert_eq!(app.world.get::<Material>(part(&app, person, BodyPart::Head)).unwrap().color.b, 1.0);
    app.world.get_mut::<Walker>(person).unwrap().plain = false;
    run(&mut app, 0.1, |_| {});
    assert_eq!(parts(&app), 0);
    app.world.get_mut::<Walker>(person).unwrap().plain = true;
    run(&mut app, 0.1, |_| {});
    assert_eq!(parts(&app), body::BONES);

    // A hand of the game's own takes the place of all of it, and goes where the hand does.
    let hand = app.world.spawn((Transform::from_scale(Vec3::splat(2.0)), Parent(person), WalkerPart { part: BodyPart::RightHand }));
    run(&mut app, 0.1, |_| {});
    assert_eq!(parts(&app), 1);
    let place = app.world.get::<GlobalTransform>(hand).unwrap().0;
    let want = of(&app, person).shown.place[ARM[1] + 2];
    assert!((place.w_axis.truncate() - Vec3::new(-want.x, want.y, -want.z)).length() < 0.01, "{place} {want}");
    assert_eq!(app.world.get::<Transform>(hand).unwrap().scale, Vec3::splat(2.0));
}

trait Scaled {
    fn from_scale(scale: Vec3) -> Transform;
}

impl Scaled for Transform {
    fn from_scale(scale: Vec3) -> Transform {
        Transform::IDENTITY.with_scale(scale)
    }
}

/// Someone with bones, standing in a T: `names` for hips, spine, chest, neck and head, and for the
/// left and right arm and leg. In centimetres, on a root that turns them so.
fn rig(names: [&str; 5], sided: impl Fn(&str, &str) -> String, turned: Quat, cm: f32) -> Arc<Skeleton> {
    let mut skeleton = Skeleton { names: vec!["Root".into()], parents: vec![None], rest: vec![(Vec3::ZERO, turned, Vec3::ONE)], ..Default::default() };
    // Each bone with a turn of its own, as rigs have.
    let own = Quat::from_rotation_z(0.7) * Quat::from_rotation_x(-0.4);
    let mut places = vec![(Vec3::ZERO, Quat::IDENTITY)];
    let mut add = |skeleton: &mut Skeleton, name: String, parent: usize, at: Vec3| {
        let (from, turn) = places[parent];
        skeleton.names.push(name);
        skeleton.parents.push(Some(parent));
        skeleton.rest.push((turn.inverse() * (at - from) * cm, turn.inverse() * own, Vec3::ONE));
        places.push((at, own));
        places.len() - 1
    };
    let mut below = 0;
    let mut trunk = vec![];
    for (name, y) in names.iter().zip([1.0, 1.1, 1.3, 1.48, 1.58]) {
        below = add(&mut skeleton, (*name).to_owned(), below, Vec3::Y * y);
        trunk.push(below);
    }
    for (side, x) in [("Left", 1.0), ("Right", -1.0)] {
        let shoulder = add(&mut skeleton, sided(side, "clavicle"), trunk[2], Vec3::new(0.05 * x, 1.42, 0.0));
        let upper = add(&mut skeleton, sided(side, "upper arm"), shoulder, Vec3::new(0.18 * x, 1.43, 0.0));
        let fore = add(&mut skeleton, sided(side, "forearm"), upper, Vec3::new(0.46 * x, 1.43, 0.0));
        add(&mut skeleton, sided(side, "hand"), fore, Vec3::new(0.72 * x, 1.43, 0.0));
        let thigh = add(&mut skeleton, sided(side, "thigh"), trunk[0], Vec3::new(0.1 * x, 0.94, 0.0));
        let shin = add(&mut skeleton, sided(side, "shin"), thigh, Vec3::new(0.1 * x, 0.52, 0.01));
        let foot = add(&mut skeleton, sided(side, "foot"), shin, Vec3::new(0.1 * x, 0.09, 0.0));
        add(&mut skeleton, sided(side, "toes"), foot, Vec3::new(0.1 * x, 0.02, 0.13));
    }
    let n = skeleton.names.len();
    (skeleton.order, skeleton.joints, skeleton.inverse_bind) = ((0..n).collect(), (0..n).collect(), vec![Mat4::IDENTITY; n]);
    Arc::new(skeleton)
}

fn mixamo(side: &str, part: &str) -> String {
    let part = match part { "clavicle" => "Shoulder", "upper arm" => "Arm", "forearm" => "ForeArm", "hand" => "Hand", "thigh" => "UpLeg", "shin" => "Leg", "foot" => "Foot", _ => "ToeBase" };
    format!("mixamorig:{side}{part}")
}

fn biped(side: &str, part: &str) -> String {
    let part = match part { "clavicle" => "Clavicle", "upper arm" => "UpperArm", "forearm" => "Forearm", "hand" => "Hand", "thigh" => "Thigh", "shin" => "Calf", "foot" => "Foot", _ => "Toe0" };
    format!("Bip01 {} {part}", &side[..1])
}

fn unreal(side: &str, part: &str) -> String {
    let part = match part { "clavicle" => "clavicle", "upper arm" => "upperarm", "forearm" => "lowerarm", "hand" => "hand", "thigh" => "thigh", "shin" => "calf", "foot" => "foot", _ => "ball" };
    format!("{part}_{}", side[..1].to_lowercase())
}

fn recorded(side: &str, part: &str) -> String {
    let part = match part { "clavicle" => "Collar", "upper arm" => "Shoulder", "forearm" => "Elbow", "hand" => "Wrist", "thigh" => "Hip", "shin" => "Knee", "foot" => "Ankle", _ => "Toe" };
    format!("{side}{part}")
}

fn strange(side: &str, part: &str) -> String {
    format!("{}{}", part.replace(' ', "?"), if side == "Left" { "+" } else { "-" })
}

/// A game with animation in it, as the renderer does it, and no card.
fn with_animation(app: &mut App) {
    app.add_systems(Stage::PostUpdate, (
        |mut animators: crate::ecs::Query<&mut Animator>| {
            for mut animator in &mut animators {
                animator.update(DT);
            }
        },
        pose_rigs,
        crate::render::gait::walk,
    ));
}

/// Where a bone of a model is in the world, as it was last posed.
fn bone_at(app: &App, model: Entity, name: &str) -> Vec3 {
    let animator = app.world.get::<Animator>(model).unwrap();
    let place = app.world.get::<GlobalTransform>(model).unwrap().0;
    place.transform_point3(animator.globals()[animator.skeleton.find(name).unwrap()].w_axis.truncate())
}

/// A model of the game's own walks by its own bones, whatever they are called, whichever way it
/// was made to face, in whatever units, and wherever it hangs below the walker.
#[test]
fn a_model_with_bones_walks_by_them() {
    type Sided = fn(&str, &str) -> String;
    let around = Quat::from_rotation_y(PI);
    let kinds: [(&str, [&str; 5], Sided, Quat, f32); 4] = [
        ("Mixamo's", ["mixamorig:Hips", "mixamorig:Spine", "mixamorig:Spine2", "mixamorig:Neck", "mixamorig:Head"], mixamo, Quat::IDENTITY, 100.0),
        ("a biped's", ["Bip01 Pelvis", "Bip01 Spine", "Bip01 Spine1", "Bip01 Neck", "Bip01 Head"], biped, around, 1.0),
        ("Unreal's", ["pelvis", "spine_01", "spine_03", "neck_01", "head"], unreal, Quat::IDENTITY, 100.0),
        ("a recording's", ["Hips", "Chest", "Chest2", "Neck", "Head"], recorded, Quat::IDENTITY, 1.0),
    ];
    for (whose, names, sided, turned, cm) in kinds {
        for own in [false, true] {
            let mut app = app();
            with_animation(&mut app);
            app.init_resource::<Assets<Mesh>>();
            let animator = Animator::new(rig(names, sided, turned, cm), vec![]);
            // On the walker itself, or below it, turned some way of its own.
            let person = app.world.spawn((Transform::from_xyz(0.0, 0.89, 0.0), Walker::default()));
            let model = if own && cm == 1.0 {
                app.world.insert(person, animator);
                person
            } else {
                let place = Transform { translation: Vec3::new(0.0, -0.89, 0.0), rotation: Quat::from_rotation_y(if own { 1.0 } else { 0.0 }), scale: Vec3::splat(1.0 / cm) };
                app.world.spawn((place, Parent(person), animator))
            };
            run(&mut app, 0.5, |_| {});
            assert_eq!(app.world.storage::<WalkerPart>().map_or(0, |all| all.entities().len()), 0, "{whose}: no plain figure over it");
            // It stands facing the way it goes, its arms down.
            let [left, right] = ["Left", "Right"].map(|side| bone_at(&app, model, &sided(side, "thigh")));
            assert!(left.x < right.x - 0.15 && (left.y - 0.92).abs() < 0.03, "{whose}: {left} {right}");
            let toes = bone_at(&app, model, &sided("Left", "toes")) - bone_at(&app, model, &sided("Left", "foot"));
            assert!(toes.z < -0.1, "{whose}: its toes point along {toes}");
            let arm = bone_at(&app, model, &sided("Left", "hand")) - bone_at(&app, model, &sided("Left", "upper arm"));
            assert!(arm.y < -0.45, "{whose}: its arm hangs along {arm}");
            assert!((bone_at(&app, model, names[4]).y - 1.56).abs() < 0.05, "{whose}: its head is at {}", bone_at(&app, model, names[4]));

            // And walks: the ball of a foot that bears stays where it is, and the knees bend.
            ask(&mut app, person, AHEAD, 1.5);
            run(&mut app, 2.0, |_| {});
            let (mut was, mut slid, mut bent, mut reached) = (None::<Vec3>, 0.0f32, 0.0f32, 0.0f32);
            run(&mut app, 3.0, |app| {
                let foot = of(app, person).body.feet[0];
                let at = bone_at(app, model, &sided("Left", "toes"));
                let bears = foot.swing.is_none() && (0.25..0.45).contains(&foot.phase);
                if let (Some(was), true) = (was, bears) {
                    slid = slid.max(at.distance(was));
                }
                was = bears.then_some(at);
                let [h, n, a] = ["thigh", "shin", "foot"].map(|part| bone_at(app, model, &sided("Left", part)));
                bent = bent.max((n - h).angle_between(a - n).to_degrees());
                reached = reached.max((h.distance(n) - 0.42).abs().max((n.distance(a) - 0.43).abs()));
            });
            assert!(slid < 0.012, "{whose}: a foot slid {slid}");
            assert!((55.0..80.0).contains(&bent), "{whose}: its knee bends {bent}");
            assert!(reached < 0.01, "{whose}: its bones are stretched by {reached}");
        }
    }
}

#[test]
fn bones_with_other_names_are_told_and_some_left_to_the_clips() {
    let mut app = app();
    with_animation(&mut app);
    let names = ["the?middle", "back", "top", "nape", "skull"];
    let person = app.world.spawn((Transform::from_xyz(0.0, 0.89, 0.0), Walker::default(), Animator::new(rig(names, strange, Quat::IDENTITY, 1.0), vec![])));
    run(&mut app, 0.3, |_| {});
    let rest = bone_at(&app, person, &strange("Left", "hand"));
    assert!(!app.world.has::<Led>(person), "it is not known for a person");
    let bone = |part, bone: &str| WalkerBone { part, bone: bone.to_owned() };
    let legs = [(BodyPart::LeftThigh, "thigh+"), (BodyPart::LeftShin, "shin+"), (BodyPart::LeftFoot, "foot+"), (BodyPart::RightThigh, "thigh-"), (BodyPart::RightShin, "shin-"), (BodyPart::RightFoot, "foot-")];
    let mut bones: Vec<WalkerBone> = legs.into_iter().map(|(part, name)| bone(part, name)).collect();
    bones.push(bone(BodyPart::Hips, "the?middle"));
    app.world.get_mut::<Walker>(person).unwrap().bones = bones;
    run(&mut app, 0.3, |_| {});
    assert!(app.world.has::<Led>(person));
    let toes = bone_at(&app, person, "toes+") - bone_at(&app, person, "foot+");
    assert!(toes.z < -0.1, "{toes}");
    // Its arms are nobody's, and hang where the clips have them: out to the side.
    let arm = bone_at(&app, person, "hand+") - bone_at(&app, person, "upper?arm+");
    assert!(arm.y.abs() < 0.1 && arm.length() > 0.5, "{arm}, and it was at {rest}");
}

/// A model with a gait of its own is known by the legs that says, and the walker takes them.
#[test]
fn a_gait_beside_it_says_which_legs_there_are_and_is_led() {
    let mut app = app();
    with_animation(&mut app);
    let skeleton = rig(["the?middle", "back", "top", "nape", "skull"], strange, Quat::IDENTITY, 1.0);
    let leg = |side: &str| crate::render::Leg::new(&skeleton, &strange(side, "thigh"), &strange(side, "shin"), &strange(side, "foot"), &strange(side, "toes"));
    let gait = Gait::new(Default::default()).with_leg(leg("Right")).with_leg(leg("Left")).with_body(&skeleton, "the?middle");
    let person = app.world.spawn((Transform::from_xyz(0.0, 0.89, 0.0), Walker::default(), gait, Animator::new(skeleton.clone(), vec![])));
    run(&mut app, 0.5, |_| {});
    assert!(app.world.has::<Led>(person));
    ask(&mut app, person, AHEAD, 1.5);
    run(&mut app, 2.0, |_| {});
    for (k, side) in ["Left", "Right"].into_iter().enumerate() {
        let at = bone_at(&app, person, &strange(side, "foot"));
        let own = of(&app, person);
        // Where the walker is drawn, between its ticks: its Transform is where the last one left it.
        let place = crate::transform::Interpolate::drawn(app.world.get::<Transform>(person).unwrap(), app.world.get::<crate::transform::Interpolate>(person));
        let drawn = place.matrix().transform_point3(own.local(own.shown.place[LEG[k] + 2], 1.78));
        assert!(at.distance(drawn) < 0.01, "{side}: {at} {drawn}");
    }
    app.world.remove::<Walker>(person);
    assert!(!app.world.has::<Led>(person), "left, the gait has its legs back");
}

// ---- The player's.

fn hold(app: &mut App, key: KeyCode, down: bool) {
    let keys = app.world.resource_mut::<ButtonInput<KeyCode>>();
    if down { keys.press(key) } else { keys.release(key) }
}

fn with_input(app: &mut App) {
    app.add_plugins(crate::input::InputPlugin);
}

fn camera(app: &mut App, at: Vec3, toward: Vec3) -> Entity {
    app.world.spawn((Transform::from_translation(at).looking_at(toward, Vec3::Y), Camera::default()))
}

#[test]
fn a_player_walks_runs_and_jumps_by_the_usual_keys() {
    let mut app = app();
    with_input(&mut app);
    app.world.resource_mut::<Actions>().bind("jump", KeyCode::KeyJ);
    let person = app.world.spawn((Transform::from_xyz(0.0, 0.89, 0.0), Walker::default(), PlayerWalker::default()));
    run(&mut app, 0.3, |_| {});
    hold(&mut app, KeyCode::KeyW, true);
    run(&mut app, 1.5, |_| {});
    assert!((state(&app, person).speed - 1.55).abs() < 0.05 && feet(&app, person).z < -1.0);
    hold(&mut app, KeyCode::ShiftLeft, true);
    run(&mut app, 1.5, |_| {});
    assert!(state(&app, person).speed > 4.2);
    hold(&mut app, KeyCode::Space, true);
    run(&mut app, 0.3, |app| assert!(state(app, person).afoot, "the game had its own key for that"));
    // Pressed and let go within a frame.
    hold(&mut app, KeyCode::KeyJ, true);
    app.update();
    hold(&mut app, KeyCode::KeyJ, false);
    let mut top = 0.0f32;
    run(&mut app, 1.0, |app| top = top.max(feet(app, person).y));
    assert!(top > 0.4, "{top}");
    app.world.remove::<PlayerWalker>(person);
    run(&mut app, 2.0, |_| {});
    assert!(state(&app, person).speed < 1e-3, "nobody has hold of them");
}

#[test]
fn ahead_is_away_from_the_camera_and_an_idle_one_follows() {
    let mut app = app();
    with_input(&mut app);
    let person = app.world.spawn((Transform::from_xyz(0.0, 0.89, 0.0), Walker::default(), PlayerWalker::default()));
    // It looks along +X, from where a scene was given it.
    let eye = camera(&mut app, Vec3::new(-8.0, 5.0, 0.0), Vec3::ZERO);
    app.update();
    hold(&mut app, KeyCode::KeyW, true);
    app.update();
    let way = app.world.get::<WalkerControls>(person).unwrap().direction;
    assert!(way.x > 0.9, "{way}");
    hold(&mut app, KeyCode::KeyW, false);
    run(&mut app, 1.0, |_| {});
    let place = |app: &App| *app.world.get::<Transform>(eye).unwrap();
    let behind = place(&app).translation - feet(&app, person);
    assert!((3.0..4.2).contains(&behind.with_y(0.0).length()) && behind.y > 1.0, "it has come behind them: {behind}");
    hold(&mut app, KeyCode::KeyW, true);
    let (mut last, mut worst) = (place(&app).translation, 0.0f32);
    run(&mut app, 3.0, |app| {
        worst = worst.max(place(app).translation.distance(last));
        last = place(app).translation;
    });
    assert!(worst < 0.05, "it jumps {worst} in a frame");
    let gone = feet(&app, person);
    assert!(place(&app).forward().with_y(0.0).normalize().dot((gone - place(&app).translation).with_y(0.0).normalize()) > 0.99);
    // A wall behind them brings it nearer.
    let back = (place(&app).translation - gone).with_y(0.0).normalize();
    let wall = gone + back * 2.0;
    block(&mut app, wall - Vec3::new(0.2, 1.0, 9.0), wall + Vec3::new(0.2, 9.0, 9.0));
    hold(&mut app, KeyCode::KeyW, false);
    app.world.spawn((Transform::from_translation(wall), Collider::cuboid(Vec3::new(0.2, 9.0, 0.2))));
    run(&mut app, 0.2, |_| {});
    assert!((place(&app).translation - feet(&app, person)).with_y(0.0).length() < 2.0);
}

#[test]
fn a_camera_that_is_somebody_elses_is_left_to_them() {
    // One the game moves, one that hangs from something, one a player says not to touch, and one
    // that is kept where it is by something: on a car that is parked, say.
    for case in 0..4 {
        let mut app = app();
        with_input(&mut app);
        let person = app.world.spawn((Transform::from_xyz(0.0, 0.89, 0.0), Walker::default(), PlayerWalker { camera: case != 2, ..Default::default() }));
        let eye = camera(&mut app, Vec3::new(0.0, 5.0, 9.0), Vec3::ZERO);
        if case == 0 {
            app.add_systems(Stage::Update, move |mut eyes: crate::ecs::Query<&mut Transform, crate::ecs::With<Camera>>| {
                for mut eye in &mut eyes {
                    eye.translation.x += 0.01;
                }
            });
        }
        if case == 3 {
            let there = *app.world.get::<Transform>(eye).unwrap();
            app.add_systems(Stage::Update, move |mut eyes: crate::ecs::Query<&mut Transform, crate::ecs::With<Camera>>| {
                for mut eye in &mut eyes {
                    *eye = there;
                }
            });
        }
        if case == 1 {
            let mast = app.world.spawn(Transform::from_xyz(1.0, 0.0, 0.0));
            app.world.insert(eye, Parent(mast));
        }
        hold(&mut app, KeyCode::KeyW, true);
        run(&mut app, 1.0, |app| {
            let at = app.world.get::<Transform>(eye).unwrap().translation;
            assert!(at.y == 5.0 && at.z == 9.0, "case {case}: {at}");
        });
        assert!(feet(&app, person).z < -0.5);
    }
}

#[test]
fn the_mouse_turns_the_camera_that_follows() {
    let mut app = app();
    with_input(&mut app);
    app.world.spawn((Transform::from_xyz(0.0, 0.89, 0.0), Walker::default(), PlayerWalker::default()));
    let eye = camera(&mut app, Vec3::new(0.0, 5.0, 9.0), Vec3::ZERO);
    run(&mut app, 0.5, |_| {});
    let before = app.world.get::<Transform>(eye).unwrap().forward();
    app.world.resource_mut::<ButtonInput<MouseButton>>().press(MouseButton::Right);
    app.world.resource_mut::<crate::input::InjectedInput>().play(crate::input::Played::Motion(Vec2::new(300.0, 0.0)));
    run(&mut app, 0.2, |_| {});
    let after = app.world.get::<Transform>(eye).unwrap().forward();
    assert!(after.x > before.x + 0.3, "to the right: {before} {after}");
}

#[test]
fn the_first_person_put_down_is_the_players() {
    let mut app = app();
    let first = crate::feature::place(&mut app.world, "Person", Vec3::new(2.0, 0.0, 1.0)).unwrap();
    let second = crate::feature::place(&mut app.world, "person", Vec3::ZERO).unwrap();
    assert!(app.world.has::<PlayerWalker>(first) && !app.world.has::<PlayerWalker>(second));
    run(&mut app, 0.5, |_| {});
    assert!(feet(&app, first).distance(Vec3::new(2.0, 0.0, 1.0)) < 0.01 && app.world.get::<Name>(first).unwrap().0 == "Person");
}

// ---- The body by itself, for the bounds a level can't be made to reach.

struct Flat;

impl Ground for Flat {
    fn there(&self, _: Vec2, _: f32) -> There {
        There::Floor(0.0)
    }
}

/// Taken along in steps as long as a tenth of a second, it still goes from foot to foot.
#[test]
fn long_steps_miss_no_footfall() {
    let count = |dt: f32| {
        let mut body = Body::new(Build::default(), Vec3::ZERO, 0.0, 0.0);
        let mut falls = 0;
        for n in 1..=(6.0 / dt) as usize {
            let velocity = Vec2::Y * 1.5;
            let moved = Moved { at: Vec3::Z * 1.5 * dt * n as f32, velocity, went: velocity, afoot: true, ..Default::default() };
            falls += body.step(dt, &moved, &Flat).len();
            body.pose(dt);
        }
        falls
    };
    let (often, seldom) = (count(1.0 / 60.0), count(0.1));
    assert!(often > 9 && often.abs_diff(seldom) <= 1, "{often} and {seldom}");
}

// ---- What a second pair of eyes found.

/// One who comes down on an edge that they are making for gets up onto it. They hung there in
/// the air: put off it, and coming back.
#[test]
fn one_who_lands_on_an_edge_goes_the_way_they_mean_to() {
    for (toward, speed) in [(true, 0.8), (true, 1.5), (true, 3.0), (false, 1.5), (false, 0.0)] {
        for out in [0.02f32, 0.1, 0.2] {
            let mut app = app();
            block(&mut app, Vec3::new(-3.0, 0.0, -20.0), Vec3::new(3.0, 3.0, 0.0));
            let person = put(&mut app, Vec3::new(0.0, 3.4, out));
            app.update();
            ask(&mut app, person, if toward { AHEAD } else { -AHEAD }, speed);
            run(&mut app, 3.0, |_| {});
            let at = feet(&app, person);
            assert!(state(&app, person).afoot, "toward it {toward} at {speed}, {out} off it: in the air still at {at}");
            assert!(if toward { at.y > 2.99 && at.z < -0.5 } else { at.y < 0.01 }, "toward it {toward} at {speed}, {out} off it: {at}");
        }
    }
}

/// A step of no time at all, which the clock may be set to, is no step.
#[test]
fn a_step_of_no_time_changes_nothing() {
    let mut app = app();
    let person = put(&mut app, Vec3::ZERO);
    run(&mut app, 0.5, |_| {});
    ask(&mut app, person, AHEAD, 1.5);
    let falls = state(&app, person).left.falls;
    app.world.resource_mut::<FixedTime>().timestep = Duration::ZERO;
    run(&mut app, 0.5, |_| {});
    let state = state(&app, person);
    assert!(state.speed == 0.0 && state.left.falls == falls && feet(&app, person).is_finite(), "{state:?}");
}

/// Whoever jumps on a cart that goes comes down on it where they were.
#[test]
fn a_jump_from_what_moves_goes_along_with_it() {
    let mut app = app_at(60.0, 60.0);
    let cart = app.world.spawn((Transform::from_xyz(0.0, 0.5, 0.0), Collider::cuboid(Vec3::new(2.0, 0.5, 2.0)), RigidBody::kinematic().with_velocity(Vec3::X * 3.0)));
    app.world.spawn((Transform::IDENTITY, Collider::ground()));
    let person = put(&mut app, Vec3::Y);
    run(&mut app, 0.5, |_| {});
    let own = |app: &App| feet(app, person) - app.world.get::<Transform>(cart).unwrap().translation;
    let was = own(&app);
    leap(&mut app, person);
    let (mut top, mut facing) = (0.0f32, 1.0f32);
    run(&mut app, 1.5, |app| {
        top = top.max(own(app).y - was.y);
        facing = facing.min(-(app.world.get::<Transform>(person).unwrap().rotation * AHEAD).z);
    });
    assert!(top > 0.5 && own(&app).distance(was) < 0.1, "{was} of it, up {top}, and then {}", own(&app));
    assert!(facing > 0.99, "and they did not turn to where the cart goes: {facing}");
    // And off it, onto what stands still, they stop.
    ask(&mut app, person, -AHEAD, 3.0);
    run(&mut app, 2.0, |_| {});
    ask(&mut app, person, Vec3::ZERO, 0.0);
    run(&mut app, 1.0, |_| {});
    assert!(state(&app, person).afoot && state(&app, person).speed < 1e-3 && feet(&app, person).y < 0.01, "{:?}", state(&app, person));
}

/// Holds the clock still, as a paused game does, or lets it go on.
fn hold_still(app: &mut App, still: bool) {
    app.world.resource_mut::<Time>().set_fixed_step(Some(if still { Duration::ZERO } else { Duration::from_secs_f32(DT) }));
}

/// The editor's Stop puts the scene back while the game stands still, and so does stepping back
/// in time. The camera that followed has been moved by that, and follows when it goes on; and
/// the person stands where they are put, and not in the middle of a stride.
#[test]
fn played_again_from_where_it_began_the_camera_still_follows() {
    let mut app = app();
    app.init_resource::<Assets<Mesh>>();
    with_input(&mut app);
    let person = app.world.spawn((Transform::from_xyz(0.0, 0.89, 0.0), Walker::default(), PlayerWalker::default()));
    let eye = camera(&mut app, Vec3::new(0.0, 5.0, 9.0), Vec3::ZERO);
    hold_still(&mut app, true);
    run(&mut app, 0.1, |_| {});
    let scene = app.world.resource_scope(|world, registry: &mut TypeRegistry| Scene::capture(world, registry));
    for round in 0..3 {
        hold_still(&mut app, false);
        hold(&mut app, KeyCode::KeyW, true);
        run(&mut app, 2.1, |_| {});
        let far = app.world.get::<Transform>(eye).unwrap().translation.distance(feet(&app, person));
        assert!(far < 5.0, "the camera is {far} from them, played {round} times before");
        hold(&mut app, KeyCode::KeyW, false);
        hold_still(&mut app, true);
        app.world.resource_scope(|world, registry: &mut TypeRegistry| scene.restore(world, registry));
        run(&mut app, 0.1, |_| {});
        assert_eq!(app.world.get::<Transform>(eye).unwrap().translation, Vec3::new(0.0, 5.0, 9.0));
        for which in [BodyPart::LeftFoot, BodyPart::RightFoot] {
            let foot = app.world.get::<GlobalTransform>(part(&app, person, which)).unwrap().translation();
            assert!((foot.y - 0.095).abs() < 0.01 && foot.z.abs() < 0.06, "{which:?} is at {foot}");
        }
    }
}

const MIXAMO: [&str; 5] = ["mixamorig:Hips", "mixamorig:Spine", "mixamorig:Spine2", "mixamorig:Neck", "mixamorig:Head"];

/// Scaled to nothing, as an editor may on the way to another size, there is no number that is
/// none; and at a size again, all is as it was, a model's bones too.
#[test]
fn one_scaled_to_nothing_is_none_the_worse_for_it() {
    for scale in [Vec3::ZERO, Vec3::new(1.0, 0.0, 1.0), Vec3::splat(f32::NAN)] {
        for bones in [false, true] {
            let mut app = app();
            app.init_resource::<Assets<Mesh>>();
            with_animation(&mut app);
            let person = app.world.spawn((Transform::from_xyz(0.0, 0.89, 0.0).with_scale(scale), Walker::default()));
            if bones {
                app.world.insert(person, Animator::new(rig(MIXAMO, mixamo, Quat::IDENTITY, 1.0), vec![]));
            }
            run(&mut app, 0.3, |app| {
                for part in app.world.storage::<WalkerPart>().map_or(&[][..], |all| all.entities()) {
                    let at = app.world.get::<Transform>(*part).unwrap();
                    assert!(at.translation.is_finite() && at.scale.is_finite(), "at {scale}: {at:?}");
                }
            });
            app.world.get_mut::<Transform>(person).unwrap().scale = Vec3::ONE;
            app.world.get_mut::<Interpolate>(person).unwrap().reset();
            run(&mut app, 0.3, |_| {});
            let head = if bones { bone_at(&app, person, MIXAMO[4]) } else { app.world.get::<GlobalTransform>(part(&app, person, BodyPart::Head)).unwrap().translation() };
            assert!((1.45..1.65).contains(&head.y), "at {scale} with bones {bones}, and then its own size: a head at {head}");
        }
    }
}

/// A walker saved as a prefab walks where the prefab is placed, however that is turned and sized
/// and whatever it is in: on the ground that is there, stopped by the walls that are there, and
/// in the way of others there.
#[test]
fn one_in_a_prefab_walks_where_it_is_placed() {
    use crate::prefab::{PrefabInstance, PrefabPlugin, Prefabs};
    let person = {
        let mut app = app();
        let person = put(&mut app, Vec3::ZERO);
        app.world.resource_scope(|world, registry: &mut TypeRegistry| Scene::capture_tree(world, registry, person))
    };
    for (size, within) in [(1.0, false), (1.0, true), (2.0, false)] {
        let mut app = app();
        app.init_resource::<Assets<Mesh>>();
        app.add_plugins(PrefabPlugin).add_plugins(crate::nav::NavPlugin);
        app.world.resource_mut::<Prefabs>().insert("person", person.clone());
        block(&mut app, Vec3::new(10.0, 0.0, -10.0), Vec3::new(30.0, 2.0, 10.0));
        block(&mut app, Vec3::new(10.0, 2.0, -1.2), Vec3::new(30.0, 5.0, -1.0));
        let turned = Quat::from_rotation_y(0.7);
        let place = |at: Vec3| Transform { translation: at, rotation: turned, scale: Vec3::splat(size) };
        let instance = if within {
            let group = app.world.spawn(place(Vec3::new(20.0, 2.0, 0.0)));
            app.world.spawn((Transform::from_xyz(0.0, 0.0, 3.0), Parent(group), PrefabInstance::new("person")))
        } else {
            app.world.spawn((place(Vec3::new(20.0, 2.0 - 0.89 * (size - 1.0), 3.0)), PrefabInstance::new("person")))
        };
        app.update();
        let walker = app.world.get::<PrefabInstance>(instance).unwrap().entities()[0];
        let set_down = app.world.get::<GlobalTransform>(walker).unwrap().translation();
        run(&mut app, 0.5, |_| {});
        let at = |app: &App| app.world.get::<GlobalTransform>(walker).unwrap().translation();
        assert!(at(&app).distance(set_down) < 0.03 && state(&app, walker).afoot, "{size} {within}: put down at {set_down}, it stands at {}", at(&app));
        assert!((app.world.get::<GlobalTransform>(part(&app, walker, BodyPart::Head)).unwrap().translation().y - 3.52).abs() < 0.03);
        // Along x in the world, and turned to it.
        ask(&mut app, walker, Vec3::X, 1.5);
        run(&mut app, 2.0, |_| {});
        let gone = at(&app) - set_down;
        assert!(gone.x > 2.4 && gone.z.abs() < 0.05 && gone.y.abs() < 0.03, "{size} {within}: gone {gone}");
        assert!(app.world.get::<GlobalTransform>(walker).unwrap().forward().x > 0.99);
        // Into the wall, and no further.
        ask(&mut app, walker, AHEAD, 4.0);
        run(&mut app, 3.0, |_| {});
        let z = at(&app).z;
        assert!((z - -0.72).abs() < 0.02, "{size} {within}: by the wall at {z}");
        // It is where it is to the rest of the physics.
        let seen = app.world.resource::<PhysicsWorld>().colliders.iter().find(|other| other.entity == walker).unwrap().iso.position;
        assert!(seen.distance(at(&app)) < 0.05, "{size} {within}: others meet it at {seen}");
        // Made taller while the game stands still, its feet stay on the ground.
        hold_still(&mut app, true);
        app.world.get_mut::<Walker>(walker).unwrap().height = 1.9;
        run(&mut app, 0.1, |_| {});
        assert!((at(&app).y - 2.95).abs() < 0.01, "{size} {within}: taller, at {}", at(&app));
        // Sent by a navigator, it goes where that is in the world.
        hold_still(&mut app, false);
        app.insert_resource(NavGrid::flat(Vec2::new(10.0, -1.0), 0.5, 40, 18, 2.0));
        ask(&mut app, walker, Vec3::ZERO, 0.0);
        let mut navigator = Navigator::new(1.5);
        navigator.go_to(Vec3::new(18.0, 2.0, 5.0));
        app.world.insert(walker, navigator);
        run(&mut app, 6.0, |_| {});
        assert!(at(&app).with_y(2.0).distance(Vec3::new(18.0, 2.0, 5.0)) < 0.6, "{size} {within}: sent, it is at {}", at(&app));
        // And taken along when what it is under is moved.
        let before = at(&app);
        app.world.get_mut::<Transform>(instance).unwrap().translation.x -= 0.2;
        run(&mut app, 0.1, |_| {});
        assert!(at(&app).distance(before) > 0.1, "{size} {within}");
    }
}
