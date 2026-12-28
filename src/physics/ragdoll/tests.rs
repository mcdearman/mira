use std::time::Duration;

use glam::{Quat, Vec3};

use super::{body::*, *};
use crate::{
    app::App,
    physics::{
        vehicle::{Vehicle, VehicleControls},
        walker::{WalkerControls, WalkerPart, WalkerState},
        JointKind, PhysicsPlugin,
    },
    reflect::{Scene, TypeRegistry},
    time::{Time, TimePlugin},
    transform::TransformPlugin,
};

fn bare() -> App {
    let mut app = App::new();
    app.add_plugins(TimePlugin).add_plugins(TransformPlugin).insert_resource(FixedTime::from_hz(60.0)).add_plugins(PhysicsPlugin);
    app.world.resource_mut::<Time>().set_fixed_step(Some(Duration::from_secs_f64(1.0 / 60.0)));
    app
}

fn app() -> App {
    let mut app = bare();
    app.world.spawn((Transform::IDENTITY, Collider::ground()));
    app
}

fn run(app: &mut App, seconds: f32, mut each: impl FnMut(&App)) {
    for _ in 0..(seconds * 60.0).round() as usize {
        app.update();
        each(app);
    }
}

fn doll(app: &mut App, at: Vec3) -> Entity {
    crate::feature::place(&mut app.world, "Ragdoll", at).unwrap()
}

fn built(app: &App, entity: Entity) -> Built {
    app.world.get::<Built>(entity).or_else(|| app.world.get::<Down>(entity).map(|down| &down.built)).cloned().expect("a ragdoll")
}

fn at(app: &App, entity: Entity) -> Vec3 {
    app.world.get::<Transform>(entity).unwrap().translation
}

/// How far apart the two sides of the joint that is furthest apart are, in metres.
fn stretch(app: &App, built: &Built) -> f32 {
    built
        .joints
        .iter()
        .filter_map(|joint| app.world.get::<Joint>(*joint))
        .map(|joint| {
            let side = |entity: Entity, anchor: Vec3| app.world.get::<Transform>(entity).map_or(Vec3::ZERO, |t| t.translation + t.rotation * anchor);
            side(joint.a, joint.anchor_a).distance(side(joint.b.unwrap(), joint.anchor_b))
        })
        .fold(0.0, f32::max)
}

/// The fastest any part goes.
fn quickest(app: &App, built: &Built) -> f32 {
    built.parts.iter().map(|part| app.world.get::<RigidBody>(*part).unwrap().linear_velocity.length()).fold(0.0, f32::max)
}

fn lowest(app: &App, built: &Built) -> f32 {
    built.parts.iter().map(|part| at(app, *part).y).fold(f32::MAX, f32::min)
}

/// How a part is turned against the one it hangs from.
fn bent(app: &App, built: &Built, part: usize) -> Quat {
    let link = built.model.links.iter().find(|link| link.part == part).unwrap();
    let turn = |which: usize| app.world.get::<Transform>(built.parts[which]).unwrap().rotation;
    turn(link.from).inverse() * turn(part)
}

/// Watches a ragdoll for a while: the most it came apart at a joint and how fast it went.
fn watch(app: &mut App, entity: Entity, seconds: f32) -> (f32, f32) {
    let (mut apart, mut fastest) = (0.0f32, 0.0f32);
    run(app, seconds, |app| {
        let built = built(app, entity);
        apart = apart.max(stretch(app, &built));
        fastest = fastest.max(quickest(app, &built));
    });
    (apart, fastest)
}

/// How far the part that moved most went, over a second.
fn lies_still(app: &mut App, entity: Entity) -> f32 {
    let built = built(app, entity);
    let before: Vec<Vec3> = built.parts.iter().map(|part| at(app, *part)).collect();
    run(app, 1.0, |_| {});
    built.parts.iter().zip(before).map(|(part, was)| at(app, *part).distance(was)).fold(0.0, f32::max)
}

/// Made again where it is, turned as its entity now is.
fn remade(app: &mut App, entity: Entity) {
    if let Some(built) = app.world.remove::<Built>(entity) {
        built.take_apart(&mut app.world);
    }
    let ragdoll = app.world.get::<Ragdoll>(entity).unwrap().clone();
    build_ragdoll(&mut app.world, entity, &ragdoll, Make::of(&ragdoll));
}

// ---- The body.

#[test]
fn its_parts_weigh_what_peoples_do_and_are_where_theirs_are() {
    let model = Model::new(&Build::default(), 1.0, 75.0);
    let total: f32 = model.parts.iter().map(|part| part.mass).sum();
    assert!((total - 75.0).abs() < 0.01, "{total}");
    assert!((model.parts[THIGH[0]].mass - 7.5).abs() < 0.01 && (model.parts[SKULL].mass - 6.075).abs() < 0.01);
    // Every part is by the joint it begins at.
    for (which, part) in model.parts.iter().enumerate() {
        let from = model.build.joints[BONE[which]];
        assert!(part.middle.distance(from) < 0.35, "part {which} is {} from its joint", part.middle.distance(from));
    }
    // From the soles to the top of the head is the height of a person.
    let soles = model.build.joints[walker::body::LEG[0] + 2].y + model.build.heel.y;
    let top = model.parts[SKULL].middle.y + 0.115;
    assert!((top - soles - 1.78).abs() < 0.06, "{}", top - soles);
}

#[test]
fn one_empty_component_set_by_name_is_a_whole_body_that_falls_down() {
    let mut app = app();
    let entity = app.world.spawn(Transform::from_xyz(0.0, lift(1.0), 0.0));
    app.world.resource_scope(|world, registry: &mut TypeRegistry| {
        let kind = registry.get("mira.Ragdoll").unwrap();
        (kind.insert)(world, entity, &crate::reflect::json::parse("{}").unwrap()).unwrap();
    });
    assert_eq!(built(&app, entity).parts.len(), PARTS);
    let (apart, _) = watch(&mut app, entity, 4.0);
    let hips = at(&app, entity);
    assert!(hips.y < 0.35, "it fell down, its hips at {hips}");
    assert!(apart < 0.04, "no joint came more than {apart} m apart");
}

#[test]
fn it_comes_to_rest_and_lies_still() {
    let mut app = app();
    let entity = doll(&mut app, Vec3::ZERO);
    run(&mut app, 8.0, |_| {});
    let moved = lies_still(&mut app, entity);
    assert!(moved < 0.004, "a part moved {moved} m as it lay");
    let built = built(&app, entity);
    let asleep = built.parts.iter().filter(|part| app.world.get::<RigidBody>(**part).unwrap().is_sleeping()).count();
    assert_eq!(asleep, PARTS, "it sleeps, all of it");
    // On the ground and not in it.
    assert!(lowest(&app, &built) > 0.02, "{}", lowest(&app, &built));
}

#[test]
fn knees_and_elbows_bend_only_one_way_and_hips_and_shoulders_only_so_far() {
    let mut app = app();
    let entity = doll(&mut app, Vec3::ZERO);
    // Flung about: thrown up and spun.
    run(&mut app, 0.05, |_| {});
    for part in built(&app, entity).parts {
        app.world.get_mut::<RigidBody>(part).unwrap().linear_velocity += Vec3::new(1.0, 5.0, 2.0);
    }
    let arm = built(&app, entity).parts[FOREARM[0]];
    app.world.get_mut::<RigidBody>(arm).unwrap().angular_velocity = Vec3::new(20.0, -10.0, 15.0);
    let shin = built(&app, entity).parts[SHIN[1]];
    app.world.get_mut::<RigidBody>(shin).unwrap().angular_velocity = Vec3::new(-25.0, 5.0, 0.0);
    let (mut knee, mut elbow, mut hip, mut shoulder) = ([f32::MAX, f32::MIN], [f32::MAX, f32::MIN], 0.0f32, 0.0f32);
    run(&mut app, 3.0, |app| {
        let built = built(app, entity);
        let about = |turn: Quat| {
            let (axis, angle) = turn.to_axis_angle();
            axis.dot(Vec3::X) * if angle > std::f32::consts::PI { angle - std::f32::consts::TAU } else { angle }
        };
        let swung = |part: usize| {
            let link = built.model.links.iter().find(|link| link.part == part).unwrap();
            let JointKind::Socket { axis_a, axis_b, .. } = link.kind else { panic!("not a socket") };
            (bent(app, &built, part) * axis_b).angle_between(axis_a)
        };
        for k in 0..2 {
            let (bent_knee, bent_elbow) = (about(bent(app, &built, SHIN[k])), about(bent(app, &built, FOREARM[k])));
            (knee[0], knee[1]) = (knee[0].min(bent_knee), knee[1].max(bent_knee));
            (elbow[0], elbow[1]) = (elbow[0].min(bent_elbow), elbow[1].max(bent_elbow));
            hip = hip.max(swung(THIGH[k]));
            shoulder = shoulder.max(swung(UPPER_ARM[k]));
        }
    });
    assert!(knee[0] > -0.2 && knee[1] < 2.55, "a knee went from {} to {}", knee[0], knee[1]);
    assert!(elbow[0] > -2.65 && elbow[1] < 0.2, "an elbow went from {} to {}", elbow[0], elbow[1]);
    assert!(hip < 1.25 && shoulder < 1.55, "a hip swung {hip} out of 1.1, a shoulder {shoulder} out of 1.4");
}

#[test]
fn put_down_inside_the_ground_it_comes_out_and_is_not_thrown() {
    let mut app = app();
    // Its hips in the ground, its head where its knees should be.
    let entity = doll(&mut app, Vec3::ZERO);
    app.world.get_mut::<Transform>(entity).unwrap().translation.y = 0.1;
    remade(&mut app, entity);
    let (apart, fastest) = watch(&mut app, entity, 3.0);
    assert!(fastest < 9.0, "it was thrown at {fastest} m/s");
    assert!(apart < 0.08, "a joint came {apart} m apart");
    assert!(lowest(&app, &built(&app, entity)) > 0.0, "it came out of the ground");
    let hips = at(&app, entity);
    assert!(hips.y < 0.6, "and lies on it, its hips at {hips}");
}

#[test]
fn put_down_inside_a_box_it_comes_out_and_is_not_thrown() {
    let mut app = app();
    let crate_ = app.world.spawn((Transform::from_xyz(0.3, 0.5, 0.0), Collider::cuboid(Vec3::splat(0.5)), RigidBody::dynamic().with_mass(40.0)));
    let entity = doll(&mut app, Vec3::ZERO);
    let (apart, fastest) = watch(&mut app, entity, 4.0);
    assert!(fastest < 9.0 && apart < 0.08, "thrown at {fastest} m/s, {apart} m apart at a joint");
    let pushed = app.world.get::<RigidBody>(crate_).unwrap().linear_velocity.length();
    assert!(pushed < 0.5, "the box was left going at {pushed} m/s");
}

#[test]
fn it_lies_still_on_stairs() {
    let mut app = app();
    for n in 0..8 {
        let (high, out) = (0.18 * (n + 1) as f32, 0.28 * n as f32);
        app.world.spawn((Transform::from_xyz(0.0, high * 0.5, -out - 0.14), Collider::cuboid(Vec3::new(1.0, high * 0.5, 0.14))));
    }
    // Pushed down them from the top.
    let entity = doll(&mut app, Vec3::new(0.0, 1.44, -2.1));
    app.world.get_mut::<Transform>(entity).unwrap().rotation = Quat::from_rotation_y(std::f32::consts::PI);
    remade(&mut app, entity);
    knock_down(&mut app.world, entity, Vec3::new(0.0, 0.0, 2.5), 0.8);
    let (apart, _) = watch(&mut app, entity, 8.0);
    assert!(apart < 0.06, "a joint came {apart} m apart");
    let moved = lies_still(&mut app, entity);
    assert!(moved < 0.005, "a part moved {moved} m as it lay on the stairs");
}

#[test]
fn it_lies_still_on_land() {
    let mut app = bare();
    app.world.spawn(crate::land::Land::default());
    let entity = doll(&mut app, Vec3::new(12.0, -100.0, 40.0));
    let (apart, _) = watch(&mut app, entity, 8.0);
    assert!(apart < 0.06, "a joint came {apart} m apart");
    // On a hillside it may slide a little further before it comes to rest: up to twelve seconds
    // more, by the game's clock, until all of it sleeps.
    let asleep = |app: &App| built(app, entity).parts.iter().all(|part| app.world.get::<RigidBody>(*part).unwrap().is_sleeping());
    for _ in 0..12 * 60 {
        if asleep(&app) {
            break;
        }
        app.update();
    }
    assert!(asleep(&app), "it comes to rest on the land");
    let moved = lies_still(&mut app, entity);
    assert!(moved < 0.005, "a part moved {moved} m as it lay on the land");
    let hips = at(&app, entity);
    let land = app.world.resource::<crate::ground::Grounds>().at(glam::Vec2::new(hips.x, hips.z)).unwrap().height;
    assert!(hips.y > land && hips.y < land + 0.5, "it lies on the land at {land}, its hips at {hips}");
}

#[test]
fn muscle_holds_it_up_longer_than_none() {
    let height = |muscle: f32| {
        let mut app = app();
        let entity = app.world.spawn((Transform::from_xyz(0.0, lift(1.0), 0.0), Ragdoll { muscle, ..Default::default() }));
        run(&mut app, 0.8, |_| {});
        at(&app, entity).y
    };
    let (limp, held) = (height(0.0), height(1.0));
    assert!(held > limp + 0.15, "with muscle its hips were at {held}, without at {limp}");
}

#[test]
fn a_push_from_a_knock_sends_it_the_way_it_is_pushed() {
    let mut app = app();
    let entity = doll(&mut app, Vec3::ZERO);
    run(&mut app, 0.1, |_| {});
    app.world.insert(entity, KnockedDown { push: Vec3::new(4.0, 0.0, 0.0), at: 0.7 });
    run(&mut app, 0.1, |_| {});
    assert!(!app.world.has::<KnockedDown>(entity), "a push is given once");
    run(&mut app, 2.0, |_| {});
    assert!(at(&app, entity).x > 0.5, "it went the way it was pushed: {}", at(&app, entity));
}

#[test]
fn settings_past_reason_are_survived() {
    let mut app = app();
    let wild = Ragdoll { height: f32::NAN, mass: f32::INFINITY, stiffness: -4.0, muscle: 1e30, ..Default::default() };
    let entity = app.world.spawn((Transform::from_xyz(0.0, 1.0, 0.0), wild));
    app.world.insert(entity, KnockedDown { push: Vec3::new(f32::NAN, 1e30, 0.0), at: f32::INFINITY });
    run(&mut app, 2.0, |_| {});
    let made = built(&app, entity);
    for part in made.parts {
        assert!(at(&app, part).is_finite());
    }
    assert!((made.model.size - 1.0).abs() < 1e-3, "a height that is no number is the usual one");
    // A tiny one and a huge one stand and fall as well.
    for height in [0.25, 12.0] {
        app.world.get_mut::<Ragdoll>(entity).unwrap().height = height;
        let (apart, _) = watch(&mut app, entity, 3.0);
        assert!(apart < 0.04 * height, "{height} m tall, a joint came {apart} m apart");
    }
}

#[test]
fn changed_settings_are_followed_and_taking_it_off_takes_its_parts_away() {
    let mut app = app();
    let entity = doll(&mut app, Vec3::ZERO);
    let before = app.world.entity_count();
    app.world.get_mut::<Ragdoll>(entity).unwrap().height = 1.2;
    run(&mut app, 0.1, |_| {});
    assert!((built(&app, entity).model.size - 1.2 / 1.78).abs() < 1e-4);
    assert_eq!(app.world.entity_count(), before, "made again, and not twice");
    app.world.remove::<Ragdoll>(entity);
    assert_eq!(app.world.entity_count(), before - PARTS - (PARTS - 1), "its parts and joints are gone");
    let other = doll(&mut app, Vec3::new(3.0, 0.0, 0.0));
    app.world.despawn(other);
    assert_eq!(app.world.entity_count(), before - PARTS - (PARTS - 1), "and with it");
}

#[test]
fn a_plain_figure_is_drawn_on_it_and_a_scene_brings_it_back() {
    let mut app = app();
    app.init_resource::<crate::assets::Assets<Mesh>>();
    let entity = doll(&mut app, Vec3::ZERO);
    run(&mut app, 2.0, |_| {});
    // Each of its parts is where the ragdoll has that bone.
    let made = built(&app, entity);
    assert_eq!(made.looks.len(), BONES);
    let bones = made.bones(&app.world).unwrap();
    for (bone, look) in made.looks.iter().enumerate() {
        let shown = app.world.get::<crate::transform::GlobalTransform>(*look).unwrap().translation();
        assert!(shown.distance(bones[bone].0) < 0.03, "bone {bone} is drawn {} from where it is", shown.distance(bones[bone].0));
    }
    let scene = app.world.resource_scope(|world, registry: &mut TypeRegistry| Scene::capture(world, registry));
    let text = scene.to_json();
    assert!(text.contains("mira.Ragdoll") && !text.contains("mira.Joint"), "only the ragdoll is kept, and not its parts");
    let mut other = self::app();
    other.init_resource::<crate::assets::Assets<Mesh>>();
    other.world.resource_scope(|world, registry: &mut TypeRegistry| Scene::from_json(&text).unwrap().spawn(world, registry));
    let entities = other.world.storage::<Ragdoll>().unwrap().entities().to_vec();
    assert_eq!(entities.len(), 1);
    run(&mut other, 2.0, |_| {});
    assert!(at(&other, entities[0]).y < 0.35, "and it lies down again");
}

// ---- A person who goes down.

fn person(app: &mut App, at: Vec3) -> Entity {
    app.world.spawn((Transform::from_translation(at + Vec3::Y * 0.89), Walker::default()))
}

fn go(app: &mut App, person: Entity, direction: Vec3, speed: f32) {
    *app.world.get_mut::<WalkerControls>(person).unwrap() = WalkerControls { direction, speed, ..Default::default() };
}

#[test]
fn a_person_knocked_down_falls_from_the_pose_they_were_in_moving_as_they_were() {
    let mut app = app();
    let who = person(&mut app, Vec3::ZERO);
    go(&mut app, who, Vec3::NEG_Z, 4.4);
    run(&mut app, 2.0, |_| {});
    let bones = walker::bones(&app.world, who).unwrap();
    assert!(knock_down(&mut app.world, who, Vec3::ZERO, 0.6));
    let down = built(&app, who);
    let now = down.bones(&app.world).unwrap();
    for bone in 0..BONES {
        assert!(now[bone].0.distance(bones.now[bone].0) < 1e-3 && now[bone].1.angle_between(bones.now[bone].1) < 1e-3, "bone {bone} is where it was");
    }
    let hips = app.world.get::<RigidBody>(down.parts[PELVIS]).unwrap().linear_velocity;
    assert!(hips.z < -3.0 && hips.z > -5.5, "they go on as they ran: {hips}");
    // And fall on the way they were going.
    let from = at(&app, down.parts[PELVIS]);
    let (apart, _) = watch(&mut app, who, 2.0);
    let fell = at(&app, down.parts[PELVIS]);
    assert!(fell.z < from.z - 0.6 && fell.y < 0.4, "from {from} to {fell}");
    assert!(apart < 0.06, "a joint came {apart} m apart");
    assert!(!app.world.has::<Collider>(who), "the parts are what is solid of them");
    // Their entity is where their hips are.
    let hips = built(&app, who).bones(&app.world).unwrap()[walker::body::HIPS].0;
    assert!(at(&app, who).distance(hips) < 1e-3, "{} and {hips}", at(&app, who));
}

#[test]
fn a_car_that_hits_a_person_knocks_them_down_and_goes_on() {
    let mut app = app();
    let who = person(&mut app, Vec3::ZERO);
    run(&mut app, 0.5, |_| {});
    let car = app.world.spawn((Transform::from_xyz(0.0, 0.7, 12.0), Vehicle::car()));
    let mut fastest = 0.0f32;
    let mut hit = None;
    for n in 0..240 {
        app.world.get_mut::<VehicleControls>(car).unwrap().throttle = 1.0;
        app.update();
        let speed = app.world.get::<RigidBody>(car).unwrap().linear_velocity.length();
        match hit {
            None if is_down(&app.world, who) => hit = Some((n, 0.0)),
            None => fastest = fastest.max(speed),
            // A few steps on, through them.
            Some((when, _)) if n == when + 3 => hit = Some((when, speed)),
            _ => {}
        }
    }
    let (_, after) = hit.expect("they went down");
    assert!(after > fastest * 0.6, "the car hardly felt it: from {fastest} m/s to {after}");
    let hips = at(&app, built(&app, who).parts[PELVIS]);
    assert!(hips.z < -0.5, "thrown the way the car went, to {hips}");
}

#[test]
fn one_who_runs_into_a_car_that_stands_still_is_not_knocked_down_by_it() {
    let mut app = app();
    let car = app.world.spawn((Transform::from_xyz(0.0, 0.7, -4.0).with_rotation(Quat::from_rotation_y(std::f32::consts::FRAC_PI_2)), Vehicle::car()));
    run(&mut app, 1.0, |_| {});
    let who = person(&mut app, Vec3::new(0.0, 0.0, 2.0));
    run(&mut app, 0.3, |_| {});
    go(&mut app, who, Vec3::NEG_Z, 4.4);
    run(&mut app, 3.0, |_| {});
    // However hard they push it: a person on foot is moved by their legs, and pushes what is in
    // the way as the walk has them.
    assert!(!is_down(&app.world, who), "they went no faster than they ran, into what did not move");
    assert!(app.world.has::<Vehicle>(car));
}

#[test]
fn a_ball_thrown_at_a_person_does_not_knock_them_down_and_a_heavy_crate_does() {
    let mut app = app();
    let who = person(&mut app, Vec3::ZERO);
    run(&mut app, 0.5, |_| {});
    let ball = app.world.spawn((Transform::from_xyz(0.0, 1.3, 2.0), Collider::sphere(0.11), RigidBody::dynamic().with_mass(0.45).with_velocity(Vec3::new(0.0, 0.0, -15.0))));
    run(&mut app, 1.0, |_| {});
    assert!(!is_down(&app.world, who), "a football at 15 m/s is not enough");
    // Taken away, for it lies at their feet and they would stand on it.
    app.world.despawn(ball);
    app.world.spawn((Transform::from_xyz(0.0, 1.0, 2.0), Collider::cuboid(Vec3::splat(0.3)), RigidBody::dynamic().with_mass(120.0).with_velocity(Vec3::new(0.0, 1.0, -6.0))));
    run(&mut app, 1.0, |_| {});
    assert!(is_down(&app.world, who), "a crate at a run is");
}

#[test]
fn one_who_lies_still_gets_up_where_their_hips_are_and_walks_on() {
    let mut app = app();
    let who = person(&mut app, Vec3::ZERO);
    app.world.insert(who, Falls { gets_up: 1.0, ..Default::default() });
    run(&mut app, 0.5, |_| {});
    app.world.insert(who, KnockedDown { push: Vec3::new(3.0, 0.0, 0.0), at: 0.7 });
    run(&mut app, 0.1, |_| {});
    assert!(is_down(&app.world, who) && app.world.has::<KnockedDown>(who), "down, as they were asked to be");
    let mut lay = None;
    run(&mut app, 6.0, |app| {
        if lay.is_none() && !is_down(&app.world, who) {
            lay = Some(at(app, who));
        }
    });
    let stood = lay.expect("they got up");
    assert!(stood.x > 0.4, "where they fell, at {stood}");
    assert!(!app.world.has::<KnockedDown>(who) && app.world.has::<Collider>(who) && !app.world.has::<Rising>(who));
    assert!(app.world.get::<WalkerState>(who).unwrap().afoot, "on their feet");
    let feet = at(&app, who).y - 0.89;
    assert!(feet.abs() < 0.05, "standing on the ground: {feet}");
    let from = at(&app, who);
    go(&mut app, who, Vec3::X, 1.5);
    run(&mut app, 2.0, |_| {});
    assert!(at(&app, who).x > from.x + 1.5, "and walk on");
}

#[test]
fn taking_it_off_has_them_get_up_and_a_person_taken_away_takes_their_ragdoll() {
    let mut app = app();
    let who = person(&mut app, Vec3::ZERO);
    app.world.insert(who, Falls { gets_up: 0.0, ..Default::default() });
    run(&mut app, 0.5, |_| {});
    let before = app.world.entity_count();
    app.world.insert(who, KnockedDown::default());
    run(&mut app, 5.0, |_| {});
    assert!(is_down(&app.world, who), "with no getting up they stay down");
    app.world.remove::<KnockedDown>(who);
    assert!(!is_down(&app.world, who) && app.world.entity_count() == before, "up, and the ragdoll is gone");
    knock_down(&mut app.world, who, Vec3::ZERO, 0.5);
    app.world.remove::<Walker>(who);
    assert_eq!(app.world.entity_count(), before, "no one, and no ragdoll");
}

#[test]
fn whatever_a_person_looks_like_follows_them_down() {
    let mut app = app();
    app.init_resource::<crate::assets::Assets<Mesh>>();
    let who = person(&mut app, Vec3::ZERO);
    run(&mut app, 0.5, |_| {});
    knock_down(&mut app.world, who, Vec3::new(0.0, 0.0, -3.0), 0.8);
    run(&mut app, 2.0, |_| {});
    let bones = built(&app, who).bones(&app.world).unwrap();
    let parts: Vec<Entity> = app.world.storage::<WalkerPart>().unwrap().entities().to_vec();
    assert_eq!(parts.len(), BONES);
    for part in parts {
        let bone = app.world.get::<WalkerPart>(part).unwrap().part as usize;
        let shown = app.world.get::<crate::transform::GlobalTransform>(part).unwrap().translation();
        assert!(shown.distance(bones[bone].0) < 0.03, "bone {bone} is drawn {} from where it is", shown.distance(bones[bone].0));
    }
}

/// What a step of one ragdoll costs, and of twenty: in release,
/// `cargo test --release -p mira --lib -- --ignored a_step_of_ragdolls_costs --nocapture`.
#[test]
#[ignore]
fn a_step_of_ragdolls_costs() {
    let frame = |app: &mut App, seconds: f32| {
        let started = std::time::Instant::now();
        run(app, seconds, |_| {});
        started.elapsed().as_secs_f64() * 1e6 / (seconds as f64 * 60.0)
    };
    let mut empty = app();
    let none = frame(&mut empty, 2.0);
    println!("no ragdoll: {none:.1} µs a frame");
    for count in [1usize, 20] {
        let mut app = app();
        for n in 0..count {
            doll(&mut app, Vec3::new((n % 5) as f32 * 2.0, 0.0, (n / 5) as f32 * 2.0));
        }
        let falling = frame(&mut app, 1.5);
        run(&mut app, 4.0, |_| {});
        let lying = frame(&mut app, 1.5);
        println!("{count} ragdoll(s): {:.1} µs a step falling, {:.1} lying still (over the frame of none)", falling - none, lying - none);
    }
}
