use std::time::Duration;

use glam::{Quat, Vec3};

use super::*;
use crate::{
    actions::Actions,
    app::App,
    assets::Assets,
    ecs::{Entity, World},
    input::{ButtonInput, KeyCode, MouseButton},
    physics::{Collider, PhysicsPlugin, PhysicsWorld, RigidBody},
    reflect::{json, Scene, TypeRegistry},
    render::{Color, Material, Mesh, Mesh3d},
    time::{FixedTime, Time, TimePlugin},
    transform::{Children, GlobalTransform, Name, Parent, Transform, TransformPlugin},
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
    assert_eq!(velocity(&app, car), Vec3::X * 2.0);
    run(&mut app, 3.0, |_, _| {});
    assert_eq!(app.world.get::<Collider>(car).unwrap().friction, 0.77);
    // Its body said nothing of its mass: that is the vehicle's, and it stands as any car does.
    assert_eq!(app.world.get::<RigidBody>(car).unwrap().mass, Vehicle::car().mass);
    assert!((at(&app, car).y - Vehicle::car().weight_height).abs() < 0.04, "{}", at(&app, car).y);
}

#[test]
fn it_rides_as_high_whatever_its_own_body_weighs() {
    let mut app = app();
    let car = app.world.spawn((Transform::from_xyz(0.0, 0.8, 0.0), RigidBody::dynamic().with_mass(5000.0), Vehicle::car()));
    run(&mut app, 3.0, |_, _| {});
    assert_eq!(app.world.get::<RigidBody>(car).unwrap().mass, 5000.0);
    assert!((at(&app, car).y - Vehicle::car().weight_height).abs() < 0.04, "{}", at(&app, car).y);
}

#[test]
fn a_collider_given_to_it_later_is_its_own_too() {
    let mut app = app();
    let car = put(&mut app, Vehicle::car(), Vec3::Y * 0.6);
    app.world.insert(car, Collider::cuboid(Vec3::new(0.5, 0.3, 0.7)));
    run(&mut app, 0.1, |_, _| {});
    app.world.get_mut::<Vehicle>(car).unwrap().size.z = 6.0;
    run(&mut app, 0.1, |_, _| {});
    assert!((reach(&app, car) - 0.7).abs() < 1e-3, "{}", reach(&app, car));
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

/// Asleep, and what kept it there is let go, or goes.
#[test]
fn asleep_on_a_slope_it_rolls_when_the_handbrake_is_let_off() {
    let mut app = app_at(60.0);
    let slope = Quat::from_rotation_x(0.15);
    app.world.spawn((Transform::from_xyz(0.0, 0.0, 0.0).with_rotation(slope), Collider::cuboid(Vec3::new(20.0, 0.5, 80.0))));
    let car = app.world.spawn((Transform::from_translation(slope * (Vec3::Y * 1.1)).with_rotation(slope), Vehicle::car()));
    app.world.get_mut::<VehicleControls>(car).unwrap().handbrake = 1.0;
    run(&mut app, 8.0, |_, _| {});
    assert!(app.world.get::<RigidBody>(car).unwrap().is_sleeping(), "it moves at {}", velocity(&app, car));
    let parked = at(&app, car);
    app.world.get_mut::<VehicleControls>(car).unwrap().handbrake = 0.0;
    run(&mut app, 4.0, |_, _| {});
    assert!(at(&app, car).distance(parked) > 3.0, "it has rolled {}", at(&app, car).distance(parked));
}

#[test]
fn asleep_on_a_lift_it_goes_where_the_lift_does() {
    for way in [-1.0, 1.0] {
        let mut app = app_at(60.0);
        let lift = app.world.spawn((Transform::from_xyz(0.0, 5.0, 0.0), Collider::cuboid(Vec3::new(5.0, 0.25, 5.0)), RigidBody::kinematic()));
        let car = put(&mut app, Vehicle::car(), Vec3::Y * 5.85);
        run(&mut app, 5.0, |_, _| {});
        assert!(app.world.get::<RigidBody>(car).unwrap().is_sleeping());
        let over = at(&app, car).y - at(&app, lift).y;
        app.world.get_mut::<RigidBody>(lift).unwrap().linear_velocity = Vec3::Y * way;
        run(&mut app, 3.0, |_, _| {});
        let now = at(&app, car).y - at(&app, lift).y;
        assert!((now - over).abs() < 0.08, "going {way} it is {now} over the lift, and was {over}");
    }
}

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

/// What the wheels of a vehicle stand on where the ground is the plane at nought.
fn on_the_plane(vehicle: &Vehicle, place: &Transform) -> Vec<Option<Stand>> {
    let up = place.up();
    let below = Vec3::Y * (vehicle.wheel_radius + vehicle.hang());
    let wheel = |n: usize| {
        let foot = place.rotation * (vehicle.hub(n) - below);
        let pressed = -(place.translation + foot).y / up.y;
        (pressed > 0.0).then(|| Stand { pressed, normal: Vec3::Y, foot: foot + up * pressed, footing: Footing::road(), moving: Vec3::ZERO })
    };
    (0..vehicle.axles.len() * 2).map(wheel).collect()
}

/// A body that a game drives by itself, with the engine's reckoning.
struct Own(Vehicle, VehicleState, VehicleControls);

impl Component for Own {}

fn drive_its_own(fixed: Res<FixedTime>, mut all: Query<(&Transform, &mut RigidBody, &mut Own)>) {
    for (place, mut body, mut own) in &mut all {
        let Own(vehicle, state, controls) = &mut *own;
        let (force, torque) = vehicle.forces(place, &body, &on_the_plane(vehicle, place), controls, state, fixed.timestep_secs());
        body.apply_force(force);
        body.apply_torque(torque);
    }
}

#[test]
fn a_game_that_finds_its_own_ground_drives_it_as_well() {
    for vehicle in [Vehicle::car(), Vehicle::bus()] {
        let mut app = App::new();
        app.add_plugins(TimePlugin).add_plugins(TransformPlugin).insert_resource(FixedTime::from_hz(60.0));
        app.add_systems(Stage::FixedUpdate, drive_its_own).add_plugins(PhysicsPlugin);
        app.world.resource_mut::<Time>().set_fixed_step(Some(Duration::from_secs_f64(1.0 / 60.0)));
        ground(&mut app, None);
        // The physics finds the ground at its first step, where the game has it at once.
        run(&mut app, 0.1, |_, _| {});
        let from = Transform::from_xyz(0.0, vehicle.weight_height + 0.02, 0.0);
        let engines = app.world.spawn((from, vehicle.clone()));
        let body = app.world.get::<RigidBody>(engines).unwrap().clone();
        // Neither touches the other.
        let collider = app.world.get::<Collider>(engines).unwrap().clone().with_layers(2, 0);
        app.world.get_mut::<Collider>(engines).unwrap().mask = 1;
        let games = app.world.spawn((from, body, collider, Interpolate::default(), Own(vehicle, VehicleState::default(), VehicleControls::default())));
        run(&mut app, 5.0, |world, time| {
            let controls = VehicleControls { throttle: if time < 3.0 { 1.0 } else { -0.5 }, steer: (time * 1.3).sin(), ..Default::default() };
            *world.get_mut::<VehicleControls>(engines).unwrap() = controls;
            world.get_mut::<Own>(games).unwrap().2 = controls;
        });
        assert!(at(&app, engines).length() > 20.0, "{}", at(&app, engines));
        assert!(at(&app, engines).distance(at(&app, games)) < 1e-3, "{} {}", at(&app, engines), at(&app, games));
        let state = &app.world.get::<Own>(games).unwrap().1;
        assert!(state.speed > 1.0 && state.wheels.len() == 4 && state.wheels.iter().all(|wheel| wheel.touching && wheel.spin != 0.0), "{state:?}");
    }
}

#[test]
fn with_no_brake_in_its_engine_it_rolls_on_further() {
    let rolled = |engine_brake: f32| {
        let mut app = app();
        let car = put(&mut app, Vehicle { engine_brake, ..Vehicle::car() }, Vec3::Y * 0.55);
        push_to(&mut app, car, 15.0);
        run(&mut app, 3.0, |_, _| {});
        -at(&app, car).z
    };
    let (common, none) = (rolled(Vehicle::car().engine_brake), rolled(0.0));
    assert!(none > common + 0.4, "{common} {none}");
}

#[test]
fn with_its_wheels_locked_it_slides_on_the_way_it_was_going() {
    let mut app = app();
    let mut car = Vehicle::car();
    car.axles.iter_mut().for_each(|axle| axle.handbrake = true);
    let car = put(&mut app, car, Vec3::Y * 0.55);
    run(&mut app, 1.0, |_, _| {});
    let going = Vec3::new(4.0, 0.0, -12.0);
    app.world.get_mut::<RigidBody>(car).unwrap().linear_velocity = going;
    run(&mut app, 0.8, |world, _| *world.get_mut::<VehicleControls>(car).unwrap() = VehicleControls { handbrake: 1.0, ..Default::default() });
    let v = velocity(&app, car);
    assert!((2.0..11.0).contains(&v.length()), "{v}");
    assert!((v.x / -v.z - 4.0 / 12.0).abs() < 0.03, "it was going {going} and slides {v}");
}

#[test]
fn soft_ground_holds_back_a_locked_wheel_too() {
    let slid = |drag: f32| {
        let mut app = app_at(60.0);
        ground(&mut app, Some(Footing { drag, ..Footing::sand() }));
        let mut car = Vehicle::car();
        car.axles.iter_mut().for_each(|axle| axle.handbrake = true);
        let car = put(&mut app, car, Vec3::Y * 0.55);
        run(&mut app, 1.0, |_, _| {});
        push_to(&mut app, car, 12.0);
        run(&mut app, 4.0, |world, _| *world.get_mut::<VehicleControls>(car).unwrap() = VehicleControls { handbrake: 1.0, ..Default::default() });
        -at(&app, car).z
    };
    let (hard, soft) = (slid(0.0), slid(0.16));
    assert!(soft < hard * 0.85, "{hard} {soft}");
}

#[test]
fn a_touch_of_the_brake_never_has_it_roll_further() {
    let rolled = |brake: f32| {
        let mut app = app_at(60.0);
        ground(&mut app, Some(Footing::sand()));
        let car = put(&mut app, Vehicle::car(), Vec3::Y * 0.55);
        run(&mut app, 1.0, |_, _| {});
        push_to(&mut app, car, 12.0);
        run(&mut app, 2.0, |world, _| *world.get_mut::<VehicleControls>(car).unwrap() = VehicleControls { brake, ..Default::default() });
        -at(&app, car).z
    };
    let (let_go, touched, pressed) = (rolled(0.0), rolled(0.1), rolled(0.4));
    assert!(pressed < touched - 0.5 && touched < let_go - 0.5, "{let_go} {touched} {pressed}");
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
fn what_is_no_number_never_comes_out_as_a_force() {
    let car = Vehicle::car();
    let good = Transform::from_xyz(0.0, car.weight_height, 0.0);
    let body = RigidBody::dynamic().with_mass(car.mass).with_velocity(Vec3::new(1.0, 0.0, -8.0));
    let still = RigidBody::dynamic().with_mass(car.mass);
    let controls = VehicleControls { throttle: 1.0, steer: 0.5, ..Default::default() };
    let odd = |change: &dyn Fn(&mut Stand)| {
        let mut stands = on_the_plane(&car, &good);
        change(stands[1].as_mut().unwrap());
        stands
    };
    let nan = f32::NAN;
    let common = on_the_plane(&car, &good);
    let turned = Transform { rotation: Quat::from_xyzw(nan, 0.0, 0.0, 1.0), ..good };
    let steps = [
        (good, &still, common.clone(), 0.0),
        (good, &body, common.clone(), nan),
        (good, &body, common.clone(), -0.01),
        (turned, &body, common.clone(), 0.01),
        (good, &body, odd(&|stand| stand.pressed = nan), 0.01),
        (good, &body, odd(&|stand| stand.pressed = f32::INFINITY), 0.01),
        (good, &body, odd(&|stand| stand.normal.x = nan), 0.01),
        (good, &body, odd(&|stand| stand.foot.z = nan), 0.01),
        (good, &body, odd(&|stand| stand.moving.y = nan), 0.01),
        (good, &body, odd(&|stand| stand.footing = Footing { grip: nan, sliding: nan, slip: nan, drag: nan }), 0.01),
    ];
    for (n, (place, body, stands, dt)) in steps.into_iter().enumerate() {
        let mut state = VehicleState::default();
        let (force, torque) = car.forces(&place, body, &stands, &controls, &mut state, dt);
        assert!(force.is_finite() && torque.is_finite(), "number {n}: {force} {torque}");
        assert!(state.wheels.len() == 4 && state.steer.is_finite() && state.wheels.iter().all(|wheel| wheel.load.is_finite() && wheel.spin.is_finite()), "number {n} leaves {state:?}");
        // And the step after it is as any other.
        let (force, _) = car.forces(&good, &still, &common, &controls, &mut state, 0.01);
        assert!((force.y / (car.mass * 9.81) - 1.0).abs() < 0.1, "number {n}: held up by {force} afterwards");
    }
}

#[test]
fn a_vehicle_with_more_axles_than_it_may_have_can_be_asked_for_every_wheel() {
    let axles: Vec<Axle> = (0..12).map(|n| Axle { z: n as f32 - 5.5, ..Axle::default() }).collect();
    let vehicle = Vehicle { axles, ..Vehicle::bus() };
    let place = Transform::from_xyz(0.0, vehicle.weight_height, 0.0);
    let stands = on_the_plane(&vehicle, &place);
    let mut state = VehicleState::default();
    let body = RigidBody::dynamic().with_mass(vehicle.mass);
    let (force, _) = vehicle.forces(&place, &body, &stands, &VehicleControls::default(), &mut state, 0.01);
    assert!(force.is_finite() && state.wheels.len() == MOST_AXLES * 2);
    assert_eq!(vehicle.hub(3).z, -4.5);
}

#[test]
fn an_engine_that_gives_nothing_turns_no_wheel_in_the_air() {
    let spin = |power: f32, pull: f32| {
        let mut app = app_at(60.0);
        let car = put(&mut app, Vehicle { power, pull, ..Vehicle::car() }, Vec3::Y * 500.0);
        run(&mut app, 2.0, |world, _| ask(world, car, 1.0, 0.0));
        app.world.get::<VehicleState>(car).unwrap().wheels[2].spin
    };
    let car = Vehicle::car();
    assert!(spin(car.power, car.pull) > 30.0);
    assert_eq!((spin(0.0, car.pull), spin(car.power, 0.0)), (0.0, 0.0));
}

#[test]
fn wheels_that_spin_under_one_standing_still_slide_less_than_on_the_move() {
    let car = Vehicle::car();
    // Two fifths more than its tyres hold.
    let car = Vehicle { power: 1e9, pull: 1.4 * car.mass * 9.81 * car.grip * Footing::road().grip, ..car };
    let place = Transform::from_xyz(0.0, car.weight_height, 0.0);
    let slide = |speed: f32| {
        let body = RigidBody::dynamic().with_mass(car.mass).with_velocity(Vec3::NEG_Z * speed);
        let mut state = VehicleState::default();
        for _ in 0..200 {
            car.forces(&place, &body, &on_the_plane(&car, &place), &VehicleControls { throttle: 1.0, ..Default::default() }, &mut state, 0.01);
        }
        state.wheels.iter().map(|wheel| wheel.slide).sum::<f32>() * 0.25
    };
    let (standing, moving) = (slide(0.0), slide(8.0));
    assert!((moving - 0.6).abs() < 0.05 && (standing - 0.36).abs() < 0.05, "{standing} {moving}");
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
    let mut app = loaded(&scene);
    let car = only(&mut app);
    let from = at(&app, car);
    run(&mut app, 1.0, |world, _| ask(world, car, 1.0, 0.0));
    assert!(at(&app, car).distance(from) > 2.0, "it drives on in the scene it was saved to");
}

fn loaded(scene: &str) -> App {
    let mut app = app_at(60.0);
    let scene = Scene::from_json(scene).unwrap();
    app.world.resource_scope(|world, registry: &mut TypeRegistry| scene.spawn(world, registry));
    app
}

fn only(app: &mut App) -> Entity {
    let all: Vec<Entity> = app.world.query::<(Entity, &Vehicle)>().iter().map(|(entity, _)| entity).collect();
    assert_eq!(all.len(), 1);
    all[0]
}

/// Changed while the game stands still, as in the editor, or in the scene's file by hand.
#[test]
fn made_a_bus_with_no_step_taken_it_is_a_bus_when_the_scene_is_loaded() {
    let mut app = app();
    let car = put(&mut app, Vehicle::car(), Vec3::Y * 1.4);
    *app.world.get_mut::<Vehicle>(car).unwrap() = Vehicle::bus();
    let scene = Scene::capture(&app.world, app.world.resource::<TypeRegistry>()).to_json();
    let mut app = loaded(&scene);
    run(&mut app, 4.0, |_, _| {});
    let bus = only(&mut app);
    assert_eq!(app.world.get::<RigidBody>(bus).unwrap().mass, Vehicle::bus().mass);
    assert!(reach(&app, bus) > 4.0, "a bus's body: {}", reach(&app, bus));
    assert!((at(&app, bus).y - Vehicle::bus().weight_height).abs() < 0.04, "{}", at(&app, bus).y);
}

#[test]
fn one_vehicle_put_in_place_of_another_is_all_of_the_new_one() {
    let mut app = app();
    let car = put(&mut app, Vehicle::car(), Vec3::Y * 1.4);
    run(&mut app, 0.1, |_, _| {});
    app.world.remove::<Vehicle>(car);
    app.world.insert(car, Vehicle::bus());
    run(&mut app, 4.0, |_, _| {});
    assert_eq!(app.world.get::<RigidBody>(car).unwrap().mass, Vehicle::bus().mass);
    assert!((at(&app, car).y - Vehicle::bus().weight_height).abs() < 0.04, "{}", at(&app, car).y);
}

/// Wheels go through what the body goes through.
#[test]
fn it_does_not_stand_on_what_it_does_not_touch() {
    let mut app = app();
    app.world.spawn((Transform::from_xyz(0.0, 1.0, 0.0), Collider::cuboid(Vec3::new(5.0, 0.2, 5.0)).with_layers(4, 4)));
    let car = put(&mut app, Vehicle::car(), Vec3::Y * 2.0);
    run(&mut app, 3.0, |_, _| {});
    assert!(at(&app, car).y < 0.7, "{}", at(&app, car).y);
}

#[test]
fn a_ray_sees_the_vehicle_and_its_own_wheels_do_not() {
    let mut app = app();
    let car = put(&mut app, Vehicle::car(), Vec3::Y * 0.6);
    run(&mut app, 1.0, |_, _| {});
    let hit = app.world.resource::<PhysicsWorld>().raycast(Vec3::Y * 5.0, Vec3::NEG_Y, 10.0, None).unwrap();
    assert_eq!(hit.entity, car);
}

// ---- How it looks.

/// An app that has somewhere to keep meshes, as one that draws has.
fn drawn() -> App {
    let mut app = app();
    app.init_resource::<Assets<Mesh>>();
    app
}

fn parts(app: &App, car: Entity) -> Vec<Entity> {
    app.world.get::<Children>(car).map_or(Vec::new(), |children| children.iter().collect())
}

#[test]
fn with_no_model_of_its_own_it_is_given_a_plain_one_that_goes_with_it() {
    let mut app = drawn();
    let car = put(&mut app, Vehicle::car(), Vec3::Y * 0.6);
    run(&mut app, 0.5, |_, _| {});
    let made = parts(&app, car);
    assert_eq!(made.iter().filter(|e| app.world.has::<VehicleWheel>(**e)).count(), 4);
    assert!(made.len() > 4 && made.iter().all(|e| app.world.has::<Mesh3d>(*e)));
    let scene = Scene::capture(&app.world, app.world.resource::<TypeRegistry>()).to_json();
    assert!(!scene.contains("mira.VehicleWheel"), "its parts are saved: {scene}");
    // Another size: made again, and nothing left of the first.
    app.world.get_mut::<Vehicle>(car).unwrap().size.z = 5.5;
    run(&mut app, 0.2, |_, _| {});
    assert_eq!(parts(&app, car).len(), made.len());
    assert!(made.iter().all(|e| !app.world.contains_entity(*e)));
    app.world.despawn(car);
    run(&mut app, 0.2, |_, _| {});
    assert_eq!(app.world.entity_count(), 1, "only the ground is left");
    assert!(app.world.resource::<Assets<Mesh>>().is_empty());
}

#[test]
fn a_new_paint_is_put_on_without_making_it_again() {
    let mut app = drawn();
    let car = put(&mut app, Vehicle::car(), Vec3::Y * 0.6);
    run(&mut app, 0.2, |_, _| {});
    let made = parts(&app, car);
    app.world.get_mut::<Vehicle>(car).unwrap().paint = Color::rgb(0.0, 1.0, 0.0);
    run(&mut app, 0.1, |_, _| {});
    assert_eq!(parts(&app, car), made);
    assert!(made.iter().any(|e| app.world.get::<Material>(*e).unwrap().color.g == 1.0));
}

/// A setting that is no number is never equal to itself.
#[test]
fn with_a_setting_that_is_no_number_it_is_not_made_again_every_frame() {
    let mut app = drawn();
    let car = put(&mut app, Vehicle { size: Vec3::new(f32::NAN, 1.4, 4.0), wheel_width: f32::NAN, paint: Color::rgb(f32::NAN, 0.0, 0.0), ..Vehicle::car() }, Vec3::Y * 0.6);
    run(&mut app, 0.1, |_, _| {});
    let made = parts(&app, car);
    run(&mut app, 0.1, |_, _| {});
    assert!(!made.is_empty() && parts(&app, car) == made);
}

#[test]
fn a_model_of_the_games_own_takes_the_plain_ones_place() {
    let mut app = drawn();
    let mesh = app.world.resource_mut::<Assets<Mesh>>().add(Mesh::cube(1.0));
    let car = put(&mut app, Vehicle::car(), Vec3::Y * 0.6);
    let own = app.world.spawn((Transform::IDENTITY, Mesh3d(mesh), Parent(car)));
    run(&mut app, 0.5, |_, _| {});
    assert_eq!(parts(&app, car), [own]);
    // And one that is to be seen as nothing at all.
    let ghost = put(&mut app, Vehicle { plain: false, ..Vehicle::car() }, Vec3::new(9.0, 0.6, 0.0));
    run(&mut app, 0.5, |_, _| {});
    assert!(parts(&app, ghost).is_empty());
}

#[test]
fn a_wheel_of_the_games_own_steers_rolls_and_follows_its_spring() {
    let mut app = drawn();
    let car = put(&mut app, Vehicle::car(), Vec3::Y * 0.6);
    let wheel = app.world.spawn((Transform { scale: Vec3::splat(2.0), ..Transform::IDENTITY }, Parent(car), VehicleWheel { wheel: 1 }));
    run(&mut app, 1.0, |world, _| ask(world, car, 0.3, 1.0));
    let (place, state) = (*app.world.get::<Transform>(wheel).unwrap(), app.world.get::<VehicleState>(car).unwrap());
    let hub = Vec3::new(0.79, 0.33 - 0.54, -1.28);
    assert!(place.translation.distance(hub) < 0.1, "{}", place.translation);
    assert!((place.translation.y - hub.y - state.wheels[1].up).abs() < 1e-3);
    assert_eq!(place.scale, Vec3::splat(2.0));
    // Turned right, its axle, which pointed right, points back as well.
    let axle = place.rotation * Vec3::X;
    assert!((axle.z.atan2(axle.x) - state.steer).abs() < 1e-3 && state.steer > 0.2, "{axle} at {}", state.steer);
    // It is where the car is in the same frame, and not where that was.
    let (seen, root) = (app.world.get::<GlobalTransform>(wheel).unwrap().translation(), app.world.get::<GlobalTransform>(car).unwrap().0);
    assert!(seen.distance(root.transform_point3(place.translation)) < 1e-4);
}

#[test]
fn a_wheel_rolling_forward_turns_its_top_forward() {
    let mut app = drawn();
    let car = put(&mut app, Vehicle::car(), Vec3::Y * 0.6);
    let wheel = app.world.spawn((Transform::IDENTITY, Parent(car), VehicleWheel { wheel: 2 }));
    run(&mut app, 1.0, |_, _| {});
    let mut last = app.world.get::<Transform>(wheel).unwrap().rotation;
    let mut turned = 0.0;
    run(&mut app, 0.5, |world, _| {
        ask(world, car, 0.2, 0.0);
        let now = world.get::<Transform>(wheel).unwrap().rotation;
        // What was the top went toward -Z.
        turned -= (now * last.inverse() * Vec3::Y).z;
        last = now;
    });
    assert!(turned > 0.2, "{turned}");
}

// ---- The player at the wheel.

fn hold_keys(world: &mut World, keys: &[KeyCode]) {
    let mut held = ButtonInput::<KeyCode>::default();
    for key in keys {
        held.press(*key);
    }
    let actions = world.resource_mut::<Actions>();
    actions.update(&held, &ButtonInput::<MouseButton>::default());
}

#[test]
fn the_player_drives_it_with_the_usual_keys() {
    let mut app = app();
    app.init_resource::<Actions>();
    let car = app.world.spawn((Transform::from_xyz(0.0, 0.6, 0.0), Vehicle::car(), PlayerDriver::default()));
    run(&mut app, 3.0, |world, _| hold_keys(world, &[KeyCode::KeyW, KeyCode::KeyD]));
    assert!(velocity(&app, car).length() > 5.0 && at(&app, car).x > 0.5, "{} at {}", velocity(&app, car), at(&app, car));
    run(&mut app, 7.0, |world, _| hold_keys(world, &[KeyCode::Space]));
    assert!(velocity(&app, car).length() < 0.2, "with the handbrake on it goes {}", velocity(&app, car));
}

#[test]
fn with_its_driver_gone_it_is_not_driven_on() {
    let mut app = app();
    app.init_resource::<ButtonInput<KeyCode>>();
    let car = app.world.spawn((Transform::from_xyz(0.0, 0.6, 0.0), Vehicle::car()));
    *app.world.get_mut::<VehicleControls>(car).unwrap() = VehicleControls { throttle: 1.0, ..Default::default() };
    app.world.insert(car, PlayerDriver::default());
    app.world.get_mut::<VehicleControls>(car).unwrap().throttle = 1.0;
    app.world.remove::<PlayerDriver>(car);
    assert_eq!(*app.world.get::<VehicleControls>(car).unwrap(), VehicleControls::default());
}

#[test]
fn keys_a_game_gave_the_same_actions_are_left_as_they_are() {
    let mut app = app();
    app.init_resource::<Actions>();
    app.world.resource_mut::<Actions>().bind_axis("drive", KeyCode::KeyK, KeyCode::KeyI);
    let car = app.world.spawn((Transform::from_xyz(0.0, 0.6, 0.0), Vehicle::car(), PlayerDriver::default()));
    run(&mut app, 1.0, |world, _| hold_keys(world, &[KeyCode::KeyW]));
    assert!(velocity(&app, car).length() < 0.1);
    run(&mut app, 1.0, |world, _| hold_keys(world, &[KeyCode::KeyI]));
    assert!(velocity(&app, car).length() > 1.0);
}

// ---- Settings changed by whoever is trying it.

fn reach(app: &App, car: Entity) -> f32 {
    let collider = app.world.get::<Collider>(car).unwrap();
    collider.shapes.iter().map(|(iso, shape)| if let crate::physics::Shape::Cuboid { half } = shape { iso.position.z + half.z } else { 0.0 }).fold(0.0, f32::max)
}

#[test]
fn made_longer_and_heavier_it_is_bumped_into_and_weighs_as_it_looks() {
    let mut app = app();
    let car = put(&mut app, Vehicle::car(), Vec3::Y * 0.6);
    let own = app.world.spawn((Transform::from_xyz(9.0, 0.6, 0.0), Vehicle::car(), Collider::cuboid(Vec3::new(0.5, 0.3, 0.7))));
    run(&mut app, 0.5, |_, _| {});
    let was = reach(&app, car);
    for entity in [car, own] {
        let vehicle = app.world.get_mut::<Vehicle>(entity).unwrap();
        (vehicle.size.z, vehicle.mass) = (6.4, 3000.0);
    }
    run(&mut app, 0.1, |_, _| {});
    assert!((reach(&app, car) - was - 1.0).abs() < 1e-3, "{was} and then {}", reach(&app, car));
    assert_eq!([car, own].map(|entity| app.world.get::<RigidBody>(entity).unwrap().mass), [3000.0; 2]);
    assert!((reach(&app, own) - 0.7).abs() < 1e-3, "the game's own collider was changed");
}
