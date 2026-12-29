//! The yard with no window: it is built, it steps, nothing in it goes wrong, and the tour does
//! what it says it does.

use std::time::{Duration, Instant};

use mira::{
    physics::{
        blast::Blast,
        breakable::{Breakable, Laid, Wall},
        ragdoll::Ragdoll,
        smoke::{Campfire, Smoke},
        soft::{
            cloth::{Cloth, ClothState},
            jelly::{SoftBody, SoftBodyState},
            rope::{Rope, RopeState},
        },
        walker::Walker,
        RigidBody, Wind,
    },
    prelude::*,
    time::TimePlugin,
    transform::TransformPlugin,
};

use crate::{
    tour::{self, Act, Out, Tour, ACTS},
    yard::{self, Yard},
    Toured,
};

fn app(toured: bool) -> App {
    let mut app = App::new();
    app.add_plugins(TimePlugin).add_plugins(TransformPlugin);
    crate::yard_plugins(&mut app);
    app.world.resource_mut::<Time>().set_fixed_step(Some(Duration::from_secs_f64(1.0 / 60.0)));
    app.insert_resource(Toured(toured));
    crate::set_up(&mut app.world);
    app
}

fn yard(app: &App) -> Yard {
    app.world.resource::<Yard>().clone()
}

fn count<C: Component>(app: &App) -> usize {
    app.world.storage::<C>().map_or(0, |all| all.entities().len())
}

fn all<C: Component>(app: &App) -> Vec<Entity> {
    app.world.storage::<C>().map_or(Vec::new(), |all| all.entities().to_vec())
}

/// How fast the car goes, in metres a second.
fn car_speed(app: &App, yard: &Yard) -> f32 {
    app.world.get::<RigidBody>(yard.car).map_or(0.0, |body| body.linear_velocity.length())
}

fn at(app: &App, entity: Entity) -> Option<Vec3> {
    app.world.get::<Transform>(entity).map(|t| t.translation)
}

/// Steps the yard for a while, a frame at a time, the tour acting as it goes where there is one.
fn run(app: &mut App, tour: Option<&mut Tour>, seconds: f32) {
    let mut tour = tour;
    for _ in 0..(seconds * 60.0).round() as usize {
        if let Some(tour) = tour.as_deref_mut() {
            tour.clock += 1.0 / 60.0;
            let now = tour.clock;
            tour::act(&mut app.world, tour, now);
        }
        app.update();
    }
}

/// What has gone wrong with what is in the yard, if anything: a place that is no number, or
/// something under the ground.
fn wrongs(app: &App) -> Vec<String> {
    let mut wrong = Vec::new();
    for entity in all::<Transform>(app) {
        let Some(t) = app.world.get::<Transform>(entity) else { continue };
        let name = app.world.get::<Name>(entity).map_or(String::from("?"), |n| n.0.clone());
        if !(t.translation.is_finite() && t.rotation.is_finite()) {
            wrong.push(format!("{name} is at {} turned {}", t.translation, t.rotation));
        }
    }
    for body in all::<RigidBody>(app) {
        let (Some(t), Some(b)) = (app.world.get::<Transform>(body), app.world.get::<RigidBody>(body)) else { continue };
        let name = app.world.get::<Name>(body).map_or(String::from("?"), |n| n.0.clone());
        if !(b.linear_velocity.is_finite() && b.angular_velocity.is_finite()) {
            wrong.push(format!("{name} goes {}", b.linear_velocity));
        }
        if t.translation.y < -0.25 {
            wrong.push(format!("{name} is under the ground, at {}", t.translation));
        }
    }
    for cloth in all::<ClothState>(app) {
        let points = &app.world.get::<ClothState>(cloth).unwrap().points;
        if let Some(p) = points.iter().find(|p| !p.is_finite() || p.y < -0.1) {
            wrong.push(format!("cloth has a point at {p}"));
        }
    }
    for rope in all::<RopeState>(app) {
        let points = &app.world.get::<RopeState>(rope).unwrap().points;
        if let Some(p) = points.iter().find(|p| !p.is_finite() || p.y < -0.1) {
            wrong.push(format!("a rope has a point at {p}"));
        }
    }
    wrong
}

#[test]
fn the_yard_has_every_kind_of_physics_in_it() {
    let app = app(false);
    let yard = yard(&app);
    assert_eq!(count::<Wind>(&app), 1);
    assert_eq!(count::<Sky>(&app), 1);
    assert_eq!(count::<Grass>(&app), 1);
    // Three flags, a curtain and a sheet; a swing, a chain and a rope between two crates.
    assert_eq!(count::<Cloth>(&app), 5);
    assert_eq!(count::<Rope>(&app), 3);
    // A jelly, two balls, a beach ball and a cushion.
    assert_eq!(count::<SoftBody>(&app), 5);
    // Four who walk about, and the player.
    assert_eq!(count::<Walker>(&app), 5);
    assert_eq!(count::<PlayerWalker>(&app), 1);
    assert_eq!(count::<Ragdoll>(&app), 1);
    // A pane and six crates, and a wall of blocks.
    assert!(count::<Breakable>(&app) > 7 + 20, "{}", count::<Breakable>(&app));
    assert_eq!(count::<Wall>(&app), 1);
    assert_eq!(count::<Blast>(&app), 4);
    assert_eq!(count::<Smoke>(&app), 2);
    assert_eq!(count::<Campfire>(&app), 1);
    assert_eq!(count::<Vehicle>(&app), 1);
    assert!(!app.world.has::<PlayerDriver>(yard.car), "the car waits for the player to get in");
    assert!(yard.sheet.is_some() && yard.dropped.is_some() && yard.ragdoll.is_some(), "what falls at the start falls");
}

#[test]
fn the_tour_drops_nothing_until_it_is_there_to_see() {
    let app = app(true);
    let yard = yard(&app);
    assert!(yard.sheet.is_none() && yard.dropped.is_none() && yard.ragdoll.is_none());
    assert_eq!(count::<Ragdoll>(&app), 0);
    assert_eq!(count::<PlayerWalker>(&app), 0);
}

#[test]
fn the_yard_steps_for_a_few_seconds_and_nothing_goes_wrong() {
    let mut app = app(false);
    let yard = yard(&app);
    let began = Instant::now();
    run(&mut app, None, 5.0);
    println!("five seconds of the yard took {:.1} s", began.elapsed().as_secs_f32());
    let wrong = wrongs(&app);
    assert!(wrong.is_empty(), "{wrong:#?}");
    // The flags fly out downwind of their poles.
    for flag in &yard.flags {
        let state = app.world.get::<ClothState>(*flag).expect("a flag");
        let pole = at(&app, *flag).unwrap();
        let out = state.points.iter().map(|p| p.x - pole.x).fold(f32::MIN, f32::max);
        assert!(out > 1.0, "a flag is out {out} m from its pole");
    }
    // The swing swings, the crate dropped on the cushion is held up by it, the ragdoll lies on
    // the crates, and the sheet on the table.
    let swing = app.world.get::<RigidBody>(yard.swing).unwrap().linear_velocity.length();
    assert!(swing > 0.3, "the swing goes {swing} m/s");
    let dropped = at(&app, yard.dropped.unwrap()).unwrap();
    assert!(dropped.y > 0.32 && dropped.y < 0.7, "the crate on the cushion is {} up", dropped.y);
    let ragdoll = at(&app, yard.ragdoll.unwrap()).unwrap();
    assert!(ragdoll.y > 0.75, "the ragdoll lies {} up", ragdoll.y);
    let sheet = app.world.get::<ClothState>(yard.sheet.unwrap()).unwrap();
    let on = sheet.points.iter().filter(|p| (p.x - yard::TABLE_AT.x).abs() < 0.85 && (p.z - yard::TABLE_AT.z).abs() < 0.45).map(|p| p.y).fold(0.0, f32::max);
    assert!(on > yard::TABLE_TOP && on < yard::TABLE_TOP + 0.1, "the sheet over the table is {on} up");
    // The chain hangs its length from the beam, the curtain bellies out in the wind, the jelly
    // stands on its plinth and the cushion is squashed by the crate on it.
    let chain = &app.world.get::<RopeState>(yard.chain).expect("a chain").points;
    let low = chain.iter().map(|p| p.y).fold(f32::MAX, f32::min);
    assert!((yard::BEAM_HIGH - low - 2.8).abs() < 0.4, "the chain hangs down to {low}");
    let curtain = &app.world.get::<ClothState>(yard.curtain).expect("a curtain").points;
    let belly = curtain.iter().map(|p| p.x - yard::DOOR_AT.x).fold(f32::MIN, f32::max);
    assert!(belly > 0.15, "the curtain bellies out {belly} m");
    let jelly = at(&app, yard.jelly).unwrap();
    assert!((jelly.y - yard::PLINTH_HIGH - 0.2).abs() < 0.08, "the jelly is {} up", jelly.y);
    let squash = app.world.get::<SoftBodyState>(yard.cushion).map_or(0.0, |state| state.squash);
    let sunk = 0.2 - (at(&app, yard.dropped.unwrap()).unwrap().y - 0.3);
    assert!(squash > 0.005 && sunk > 0.004, "the cushion is squashed {squash}, and the crate sunk {sunk} m into it");
    // Smoke rises from the fire and the chimney.
    for smoke in [yard.fire, yard.chimney] {
        assert!(app.world.get::<Smoke>(smoke).is_some());
    }
    // The people walk about.
    let walking = yard.people.iter().filter(|p| app.world.get::<WalkerState>(**p).is_some_and(|s| s.speed > 0.5)).count();
    assert!(walking >= 3, "{walking} walk");
}

#[test]
fn the_tour_drives_into_the_wall_knocks_someone_down_and_sets_off_the_barrels() {
    let mut app = app(true);
    let yard = yard(&app);
    let wall = |app: &App| app.world.get::<Laid>(yard.wall).map(|laid| laid.blocks().to_vec()).unwrap_or_default();
    let blocks = wall(&app);
    assert!(blocks.len() > 20);
    // From a little before the one in the lane goes to stand in the car's way.
    let mut tour = Tour::new(Out::Rates);
    let from = ACTS.iter().find(|(_, act)| *act == Act::Stand).unwrap().0 - 0.5;
    (tour.clock, tour.done) = (from, ACTS.iter().filter(|(t, _)| *t < from).count());
    let began = Instant::now();
    let drive = ACTS.iter().find(|(_, act)| *act == Act::Drive).unwrap().0;
    // Till they stand in the lane, and then on to when the car sets off: the ragdoll's drop
    // between is done on the way.
    let crosser = yard.people[0];
    for _ in 0..10 * 60 {
        run(&mut app, Some(&mut tour), 1.0 / 60.0);
        let stands = at(&app, crosser).unwrap();
        if Vec2::new(stands.x - yard::IN_LANE.x, stands.z - yard::IN_LANE.z).length() < 0.8 {
            break;
        }
    }
    let stands = at(&app, crosser).unwrap();
    assert!((stands.x - yard::IN_LANE.x).abs() < 1.0, "the one in the lane is at {stands}");
    tour.clock = drive - 1.0 / 60.0;
    let mut fastest = 0.0f32;
    let mut down = false;
    for _ in 0..(8.0 * 60.0) as usize {
        run(&mut app, Some(&mut tour), 1.0 / 60.0);
        fastest = fastest.max(car_speed(&app, &yard));
        down |= yard::is_down(&app.world, crosser);
    }
    println!("the car went {fastest:.1} m/s at the most; that took {:.1} s", began.elapsed().as_secs_f32());
    assert!(down, "the one in the lane is knocked down");
    assert!(!app.world.contains_entity(yard.pane), "the pane is broken");
    let moved = blocks.iter().filter(|(block, laid, _)| at(&app, *block).is_none_or(|now| now.distance(*laid) > 0.3)).count();
    assert!(moved >= 4, "{moved} blocks of the wall were knocked out");
    let car = at(&app, yard.car).unwrap();
    assert!(car.z < yard::WALL_AT.z + 1.0, "the car went through the wall, to {car}");
    // Then the barrels.
    let barrels = ACTS.iter().find(|(_, act)| *act == Act::Barrels).unwrap().0;
    tour.clock = barrels - 1.0 / 60.0;
    run(&mut app, Some(&mut tour), 3.0);
    assert!(yard.barrels.iter().all(|b| !app.world.contains_entity(*b)), "every barrel went off");
    assert!(yard.stack.iter().filter(|c| !app.world.contains_entity(**c)).count() >= 4, "the crates by them burst");
    let tied = yard.tied.map(|c| at(&app, c).unwrap());
    assert!(tied[0].distance(tied[1]) < 3.6, "the tied crates are still tied: {tied:?}");
    let wrong = wrongs(&app);
    assert!(wrong.is_empty(), "{wrong:#?}");
    println!("the whole of it took {:.1} s", began.elapsed().as_secs_f32());
}

#[test]
fn the_camera_goes_through_every_key_and_never_far_off() {
    let mut last = tour::camera_at(0.0).0;
    for n in 1..=(tour::LENGTH * 30.0) as usize {
        let (eye, look) = tour::camera_at(n as f32 / 30.0);
        assert!(eye.is_finite() && look.is_finite() && eye.y > 1.0 && eye.y < 6.0, "{eye}");
        assert!(eye.distance(last) < 0.5, "it jumps {} m at {}", eye.distance(last), n as f32 / 30.0);
        last = eye;
    }
}

#[test]
fn the_tour_drops_what_it_drops_when_it_gets_there() {
    let mut app = app(true);
    let mut tour = Tour::new(Out::Rates);
    let ragdoll = ACTS.iter().find(|(_, act)| *act == Act::Ragdoll).unwrap().0;
    tour.clock = ragdoll - 1.0 / 60.0;
    run(&mut app, Some(&mut tour), 2.0);
    let yard = yard(&app);
    let (sheet, dropped, body) = (yard.sheet.expect("a sheet"), yard.dropped.expect("a crate on the cushion"), yard.ragdoll.expect("a ragdoll"));
    assert!(app.world.has::<ClothState>(sheet) && app.world.has::<Ragdoll>(body));
    assert!(at(&app, dropped).unwrap().y > 0.3, "the crate is held up by the cushion");
    assert_eq!(yard.balls.len(), 4, "and a ball dropped on the jelly");
    let wrong = wrongs(&app);
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// What a frame of the yard costs with nothing drawn: run with
/// `cargo test --release -p physics_yard -- --ignored what_a_frame_of_the_yard_costs --nocapture`.
#[test]
#[ignore]
fn what_a_frame_of_the_yard_costs() {
    let mut app = app(true);
    let mut tour = Tour::new(Out::Rates);
    let mut parts: Vec<(f32, f32)> = Vec::new();
    while tour.clock < tour::LENGTH {
        let began = Instant::now();
        run(&mut app, Some(&mut tour), 1.0 / 60.0);
        parts.push((tour.clock, began.elapsed().as_secs_f32() * 1000.0));
    }
    for from in (0..tour::LENGTH as usize).step_by(6) {
        let some: Vec<f32> = parts.iter().filter(|(t, _)| *t >= from as f32 && *t < from as f32 + 6.0).map(|p| p.1).collect();
        let worst = some.iter().copied().fold(0.0, f32::max);
        println!("{from:2} to {:2} s: {:.2} ms a frame on average, {worst:.2} at the most", from + 6, some.iter().sum::<f32>() / some.len().max(1) as f32);
    }
    let all: f32 = parts.iter().map(|p| p.1).sum::<f32>() / parts.len() as f32;
    println!("the whole tour: {all:.2} ms a frame");
}
