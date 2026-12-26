use std::time::Duration;

use glam::{Quat, Vec3};

use super::*;
use crate::{
    app::App,
    ecs::{Entity, World},
    physics::{Collider, PhysicsPlugin, PhysicsWorld, RigidBody},
    reflect::{json, Scene, TypeRegistry},
    time::{FixedTime, Time, TimePlugin},
    transform::{Children, Name, Transform, TransformPlugin},
};

/// The physics and nothing else, with no window.
fn app_at(hz: f64) -> App {
    let mut app = App::new();
    app.add_plugins(TimePlugin).add_plugins(TransformPlugin).insert_resource(FixedTime::from_hz(hz)).add_plugins(PhysicsPlugin);
    app.world.resource_mut::<Time>().set_fixed_step(Some(Duration::from_secs_f64(1.0 / 60.0)));
    app
}

fn app() -> App {
    let mut app = app_at(60.0);
    ground(&mut app, None);
    app
}

fn ground(app: &mut App, footing: Option<Footing>) -> Entity {
    let ground = app.world.spawn((Transform::IDENTITY, Collider::ground()));
    if let Some(footing) = footing {
        app.world.insert(ground, footing);
    }
    ground
}

fn put(app: &mut App, vehicle: Vehicle, at: Vec3) -> Entity {
    app.world.spawn((Transform::from_translation(at), vehicle))
}

fn run(app: &mut App, seconds: f32, mut each: impl FnMut(&mut World, f32)) {
    for n in 0..(seconds * 60.0) as usize {
        each(&mut app.world, n as f32 / 60.0);
        app.update();
    }
}

fn ask(world: &mut World, car: Entity, throttle: f32, steer: f32) {
    *world.get_mut::<VehicleControls>(car).unwrap() = VehicleControls { throttle, steer, ..Default::default() };
}


fn at(app: &App, car: Entity) -> Vec3 {
    app.world.get::<Transform>(car).unwrap().translation
}

fn velocity(app: &App, car: Entity) -> Vec3 {
    app.world.get::<RigidBody>(car).unwrap().linear_velocity
}

/// How upright it is: 1 on its wheels, 0 on its side, -1 on its roof.
fn upright(app: &App, car: Entity) -> f32 {
    app.world.get::<Transform>(car).unwrap().up().y
}

fn push_to(app: &mut App, car: Entity, speed: f32) {
    let ahead = app.world.get::<Transform>(car).unwrap().forward();
    app.world.get_mut::<RigidBody>(car).unwrap().linear_velocity = ahead * speed;
}

// ---- One component is enough.

#[test]
fn one_empty_component_set_by_name_is_a_whole_car() {
    let mut app = app();
    let car = app.world.spawn(Transform::from_xyz(0.0, 1.0, 0.0));
    let value = json::parse("{}").unwrap();
    app.world.resource_scope(|world, registry: &mut TypeRegistry| (registry.get("mira.Vehicle").unwrap().insert)(world, car, &value).unwrap());
    run(&mut app, 2.0, |_, _| {});
    let state = app.world.get::<VehicleState>(car).expect("its state");
    assert_eq!(state.wheels.len(), 4);
    assert!(state.wheels.iter().all(|wheel| wheel.touching), "{:?}", state.wheels);
    assert!(app.world.has::<RigidBody>(car) && app.world.has::<Collider>(car) && app.world.has::<VehicleControls>(car));
}

#[test]
fn what_the_entity_has_already_is_left_alone() {
    let mut app = app();
    let own = Collider::cuboid(Vec3::new(1.0, 0.5, 3.0)).with_friction(0.77);
    let body = RigidBody::dynamic().with_velocity(Vec3::X * 2.0);
    let car = app.world.spawn((Transform::from_xyz(0.0, 1.0, 0.0), body, own, Vehicle::car()));
    assert_eq!(app.world.get::<Collider>(car).unwrap().friction, 0.77);
    assert_eq!(velocity(&app, car), Vec3::X * 2.0);
}

// ---- Standing.

#[test]
fn each_of_them_stands_still_on_its_wheels_however_often_the_physics_steps() {
    for hz in [30.0, 60.0, 120.0] {
        for (name, vehicle) in [("car", Vehicle::car()), ("van", Vehicle::van()), ("bus", Vehicle::bus())] {
            let mut app = app_at(hz);
            ground(&mut app, None);
            let high = vehicle.weight_height;
            let car = put(&mut app, vehicle, Vec3::Y * (high + 0.3));
            run(&mut app, 4.0, |_, _| {});
            assert!((at(&app, car).y - high).abs() < 0.04, "the {name} at {hz} steps stands at {}, not {high}", at(&app, car).y);
            assert!(velocity(&app, car).length() < 0.05, "the {name} at {hz} steps creeps at {}", velocity(&app, car));
            assert!(upright(&app, car) > 0.999, "the {name} at {hz} steps leans");
        }
    }
}

#[test]
fn parked_on_a_slope_it_stays_where_it_is() {
    let mut app = app_at(60.0);
    let slope = Quat::from_rotation_x(0.2);
    app.world.spawn((Transform::IDENTITY.with_rotation(slope), Collider::ground()));
    let car = app.world.spawn((Transform::from_translation(slope * Vec3::Y * 0.6).with_rotation(slope), Vehicle::car()));
    run(&mut app, 1.0, |_, _| {});
    app.world.get_mut::<VehicleControls>(car).unwrap().handbrake = 1.0;
    run(&mut app, 2.0, |_, _| {});
    let was = at(&app, car);
    run(&mut app, 10.0, |_, _| {});
    assert!(at(&app, car).distance(was) < 0.05, "it slid {} in ten seconds", at(&app, car).distance(was));
}

#[test]
fn left_alone_it_goes_to_sleep_and_driven_it_wakes() {
    let mut app = app();
    let car = put(&mut app, Vehicle::car(), Vec3::Y * 0.6);
    run(&mut app, 5.0, |_, _| {});
    assert!(app.world.get::<RigidBody>(car).unwrap().is_sleeping());
    run(&mut app, 1.0, |world, _| ask(world, car, 1.0, 0.0));
    assert!(velocity(&app, car).length() > 1.0);
}

// ---- Driving.

#[test]
fn it_pulls_away_forward_and_brakes_to_a_stop() {
    let mut app = app();
    let car = put(&mut app, Vehicle::car(), Vec3::Y * 0.6);
    run(&mut app, 10.0, |world, _| ask(world, car, 1.0, 0.0));
    let v = velocity(&app, car);
    assert!(v.z < -25.0, "after ten seconds it goes {v}");
    assert!(v.x.abs() < 0.5, "it does not run straight: {v}");
    assert!((app.world.get::<VehicleState>(car).unwrap().speed + v.z).abs() < 0.5);
    push_to(&mut app, car, 25.0);
    let from = at(&app, car);
    let mut stopped = None;
    run(&mut app, 6.0, |world, t| {
        *world.get_mut::<VehicleControls>(car).unwrap() = VehicleControls { brake: 1.0, ..Default::default() };
        if stopped.is_none() && world.get::<RigidBody>(car).unwrap().linear_velocity.length() < 0.2 {
            stopped = Some((t, world.get::<Transform>(car).unwrap().translation.distance(from)));
        }
    });
    let (_, far) = stopped.expect("it never stopped");
    assert!((25.0..60.0).contains(&far), "from 25 m/s it took {far} m");
}

#[test]
fn throttle_the_other_way_brakes_first_and_then_backs_up() {
    let mut app = app();
    let car = put(&mut app, Vehicle::car(), Vec3::Y * 0.6);
    run(&mut app, 1.0, |_, _| {});
    push_to(&mut app, car, 8.0);
    run(&mut app, 6.0, |world, _| ask(world, car, -1.0, 0.0));
    let v = velocity(&app, car);
    assert!((2.0..9.0).contains(&v.z), "it backs up at {v}");
}

#[test]
fn it_goes_no_faster_than_its_top_speed() {
    let mut app = app();
    let car = put(&mut app, Vehicle { top_speed: 12.0, ..Vehicle::car() }, Vec3::Y * 0.6);
    run(&mut app, 12.0, |world, _| ask(world, car, 1.0, 0.0));
    let speed = velocity(&app, car).length();
    assert!((10.0..12.5).contains(&speed), "{speed}");
}

#[test]
fn steering_right_turns_it_right() {
    let mut app = app();
    let car = put(&mut app, Vehicle::car(), Vec3::Y * 0.6);
    run(&mut app, 3.0, |world, _| ask(world, car, 0.4, 1.0));
    let ahead = app.world.get::<Transform>(car).unwrap().forward();
    // It faced -Z, so its right was +X.
    assert!(at(&app, car).x > 1.0, "it is at {}", at(&app, car));
    assert!(ahead.x > 0.2 || ahead.z > 0.0, "it faces {ahead}");
}

#[test]
fn loose_ground_holds_it_back() {
    let speed = |footing: Option<Footing>| {
        let mut app = app_at(60.0);
        ground(&mut app, footing);
        let car = put(&mut app, Vehicle::car(), Vec3::Y * 0.6);
        run(&mut app, 6.0, |world, _| ask(world, car, 1.0, 0.0));
        velocity(&app, car).length()
    };
    let (road, sand, ice) = (speed(None), speed(Some(Footing::sand())), speed(Some(Footing::ice())));
    assert!(sand < road * 0.8, "road {road}, sand {sand}");
    assert!(ice < sand, "sand {sand}, ice {ice}");
}

/// Swerves one way and then the other at a speed, and says how upright it was at the worst.
fn swerve(vehicle: Vehicle, speed: f32) -> f32 {
    let mut app = app();
    let high = vehicle.weight_height;
    let car = put(&mut app, vehicle, Vec3::Y * high);
    run(&mut app, 0.5, |_, _| {});
    push_to(&mut app, car, speed);
    let mut worst = 1.0f32;
    run(&mut app, 6.0, |world, t| {
        ask(world, car, 0.3, if t < 1.3 { 1.0 } else { -1.0 });
        worst = worst.min(world.get::<Transform>(car).unwrap().up().y);
    });
    worst
}

#[test]
fn a_swerve_puts_a_bus_over_and_leaves_a_car_on_its_wheels() {
    assert!(swerve(Vehicle::bus(), 24.0) < 0.3, "the bus kept its feet");
    assert!(swerve(Vehicle::bus(), 8.0) > 0.9, "the bus fell at a crawl");
    assert!(swerve(Vehicle::car(), 28.0) > 0.9, "the car fell over");
}

#[test]
fn steadiness_keeps_even_a_bus_up() {
    assert!(swerve(Vehicle { steadiness: 1.0, ..Vehicle::bus() }, 24.0) > 0.8);
}

// ---- What it stands on.

#[test]
fn it_weighs_on_what_moves_under_it_and_is_carried_along() {
    let mut app = app_at(60.0);
    // A flat car on rails, near enough: a kinematic floor going sideways.
    app.world.spawn((Transform::from_xyz(0.0, -0.5, 0.0), Collider::cuboid(Vec3::new(20.0, 0.5, 20.0)), RigidBody::kinematic().with_velocity(Vec3::X * 2.0)));
    let car = put(&mut app, Vehicle::car(), Vec3::Y * 0.6);
    run(&mut app, 4.0, |_, _| {});
    assert!((velocity(&app, car).x - 2.0).abs() < 0.2, "it is left behind: {}", velocity(&app, car));

    // And a plank on a ball sinks at the end the car is on.
    let mut app = app_at(60.0);
    ground(&mut app, None);
    let raft = app.world.spawn((Transform::from_xyz(0.0, 0.5, 0.0), Collider::cuboid(Vec3::new(3.0, 0.2, 4.0)), RigidBody::dynamic().with_mass(300.0)));
    let car = put(&mut app, Vehicle::car(), Vec3::Y * 1.4);
    run(&mut app, 0.1, |_, _| {});
    // While they fall together nothing presses; once the raft is down, it bears the car.
    run(&mut app, 3.0, |_, _| {});
    assert!((at(&app, raft).y - 0.2).abs() < 0.03, "the raft is at {}", at(&app, raft).y);
    assert!((at(&app, car).y - 0.4 - Vehicle::car().weight_height).abs() < 0.05, "the car is at {}", at(&app, car).y);
}

#[test]
fn it_presses_down_the_end_of_a_plank_it_drives_onto() {
    let mut app = app_at(60.0);
    ground(&mut app, None);
    // A seesaw: a plank hung by its middle, level until something is on one end.
    let plank = app.world.spawn((Transform::from_xyz(0.0, 1.5, 0.0), Collider::cuboid(Vec3::new(2.0, 0.1, 6.0)), RigidBody::dynamic().with_mass(4000.0)));
    app.world.spawn(crate::physics::Joint { a: plank, b: None, anchor_a: Vec3::ZERO, anchor_b: Vec3::Y * 1.5, kind: crate::physics::JointKind::Hinge { axis_a: Vec3::X, axis_b: Vec3::X, limits: None } });
    let car = put(&mut app, Vehicle::car(), Vec3::new(0.0, 2.3, -3.0));
    run(&mut app, 1.0, |world, _| world.get_mut::<VehicleControls>(car).unwrap().handbrake = 1.0);
    let ahead = app.world.get::<Transform>(plank).unwrap().forward();
    assert!(ahead.y < -0.05, "the end it is on has not gone down: {ahead}");
}

#[test]
fn it_climbs_a_kerb() {
    let mut app = app();
    app.world.spawn((Transform::from_xyz(0.0, 0.0, -20.0), Collider::cuboid(Vec3::new(10.0, 0.12, 14.0))));
    let car = put(&mut app, Vehicle::car(), Vec3::Y * 0.6);
    run(&mut app, 0.5, |_, _| {});
    push_to(&mut app, car, 5.0);
    run(&mut app, 3.0, |world, _| ask(world, car, 0.3, 0.0));
    let place = at(&app, car);
    assert!(place.z < -12.0 && place.y > Vehicle::car().weight_height + 0.05, "it is at {place}");
    assert!(upright(&app, car) > 0.95);
}

// ---- What should never happen.

#[test]
fn settings_past_reason_harm_nothing() {
    let nan = f32::NAN;
    let odd = [
        Vehicle { axles: Vec::new(), ..Vehicle::car() },
        Vehicle { mass: 0.0, ..Vehicle::car() },
        Vehicle { mass: nan, size: Vec3::splat(nan), ..Vehicle::car() },
        Vehicle { wheel_radius: 0.0, wheel_width: -1.0, ..Vehicle::car() },
        Vehicle { bounce: 0.0, travel: -3.0, damping: 1e9, ..Vehicle::car() },
        Vehicle { bounce: 1e9, power: f32::INFINITY, pull: nan, grip: 1e12, top_speed: nan, ..Vehicle::car() },
        Vehicle { lock: 90.0, steering: nan, anti_roll: 1e9, steadiness: 1e9, ..Vehicle::car() },
        Vehicle { axles: vec![Axle { z: nan, track: nan, ..Axle::default() }; 40], ..Vehicle::car() },
        Vehicle { axles: vec![Axle { z: 0.0, ..Axle::default() }; 3], ..Vehicle::car() },
    ];
    for (n, vehicle) in odd.into_iter().enumerate() {
        let mut app = app();
        let car = put(&mut app, vehicle, Vec3::Y * 0.8);
        run(&mut app, 3.0, |world, _| {
            *world.get_mut::<VehicleControls>(car).unwrap() = VehicleControls { throttle: 1.0, steer: if n % 2 == 0 { 1.0 } else { f32::NAN }, brake: 0.0, handbrake: 0.0 };
        });
        let place = at(&app, car);
        assert!(place.is_finite() && place.length() < 500.0 && place.y > -2.0, "number {n} is at {place}");
    }
}

#[test]
fn settings_changed_while_it_drives_are_taken_up() {
    let mut app = app();
    let car = put(&mut app, Vehicle::car(), Vec3::Y * 0.6);
    run(&mut app, 1.0, |world, _| ask(world, car, 0.5, 0.0));
    app.world.get_mut::<Vehicle>(car).unwrap().axles.push(Axle { z: 2.2, ..Axle::default() });
    run(&mut app, 1.0, |world, _| ask(world, car, 0.5, 0.0));
    assert_eq!(app.world.get::<VehicleState>(car).unwrap().wheels.len(), 6);
}

#[test]
fn taken_away_it_leaves_nothing_of_itself() {
    let mut app = app();
    let car = put(&mut app, Vehicle::car(), Vec3::Y * 0.6);
    run(&mut app, 0.5, |_, _| {});
    app.world.remove::<Vehicle>(car);
    run(&mut app, 0.2, |_, _| {});
    assert!(!app.world.has::<VehicleState>(car) && !app.world.has::<VehicleControls>(car));
    assert!(app.world.get::<Children>(car).is_none_or(|children| children.is_empty()));
}

#[test]
fn a_scene_keeps_the_vehicle_and_none_of_its_workings() {
    let mut app = app();
    let car = put(&mut app, Vehicle::car(), Vec3::Y * 0.6);
    app.world.insert(car, Name::new("Car"));
    run(&mut app, 1.0, |world, _| ask(world, car, 1.0, 0.0));
    let scene = Scene::capture(&app.world, app.world.resource::<TypeRegistry>()).to_json();
    assert!(scene.contains("mira.Vehicle\""), "{scene}");
    assert!(!scene.contains("mira.VehicleState"));
    assert_eq!(scene.matches("\"mira.Transform\"").count(), 2, "the ground and the car, and none of its parts: {scene}");
}

#[test]
fn a_ray_sees_the_vehicle_and_its_own_wheels_do_not() {
    let mut app = app();
    let car = put(&mut app, Vehicle::car(), Vec3::Y * 0.6);
    run(&mut app, 1.0, |_, _| {});
    let hit = app.world.resource::<PhysicsWorld>().raycast(Vec3::Y * 5.0, Vec3::NEG_Y, 10.0, None).unwrap();
    assert_eq!(hit.entity, car);
}
