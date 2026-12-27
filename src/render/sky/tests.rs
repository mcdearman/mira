use std::time::Duration;

use super::*;
use crate::{
    reflect::{json, Scene, TypeRegistry},
    remote::respond,
    time::TimePlugin,
    transform::TransformPlugin,
};

/// A game with skies in it, and no card to draw them: they are painted all the same.
pub(super) fn app() -> App {
    let mut app = App::new();
    app.add_plugins(TimePlugin).add_plugins(TransformPlugin).add_plugins(SkyPlugin);
    app.world.resource_mut::<SkyShow>().anyhow = true;
    app.world.resource_mut::<Time>().set_fixed_step(Some(Duration::from_millis(50)));
    app
}

/// Runs a game until its sky is seen, or for as long as anyone would wait.
pub(super) fn until(app: &mut App, seen: impl Fn(&show::Lighting) -> bool) -> show::Lighting {
    let since = std::time::Instant::now();
    while since.elapsed() < Duration::from_secs(180) {
        app.update();
        if let Some(now) = app.world.resource::<SkyShow>().now.filter(&seen) {
            return now;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("the sky never came to be so");
}

fn luminance(c: Vec3) -> f32 {
    c.dot(Vec3::new(0.2126, 0.7152, 0.0722))
}

#[test]
fn a_day_goes_by_and_the_hour_is_said_as_it_does() {
    let mut app = app();
    // A minute for a day: twenty frames of a twentieth of a second are 24 minutes of it.
    let sky = app.world.spawn(Sky { hour: 23.8, day_minutes: 1.0, ..Sky::default() });
    for _ in 0..20 {
        app.update();
    }
    let hour = app.world.get::<Sky>(sky).unwrap().hour;
    assert!((hour - 0.2).abs() < 1e-3, "over midnight, to {hour}");
    assert!(app.world.get::<SkyState>(sky).unwrap().sun_height < -30.0);
    // Set by hand, it goes on from there; and with the game stopped it stays.
    app.world.get_mut::<Sky>(sky).unwrap().hour = 12.0;
    app.update();
    let state = app.world.get::<SkyState>(sky).unwrap();
    assert!((state.sun_height - 58.0).abs() < 0.1 && state.daylight == 1.0, "{state:?}");
    app.world.resource_mut::<Time>().set_fixed_step(Some(Duration::ZERO));
    let before = app.world.get::<Sky>(sky).unwrap().hour;
    app.update();
    assert_eq!(app.world.get::<Sky>(sky).unwrap().hour, before);
}

#[test]
fn a_day_as_long_as_our_own_keeps_time() {
    let mut app = app();
    app.world.resource_mut::<Time>().set_fixed_step(Some(Duration::from_secs_f64(1.0 / 144.0)));
    let sky = app.world.spawn(Sky { hour: 22.0, day_minutes: 1_440.0, ..Sky::default() });
    for _ in 0..1_440 {
        app.update();
    }
    // Ten seconds, which a step at a time are lost in a number as coarse as the hour's.
    let clock = app.world.get::<SkyState>(sky).unwrap().clock;
    assert!((clock - (22.0 + 10.0 / 3_600.0)).abs() < 1e-6, "{clock}");
}

#[test]
fn it_lights_the_scene_by_day_and_less_by_night_and_the_eye_makes_up_for_some_of_it() {
    let mut app = app();
    let sky = app.world.spawn(Sky { clouds: 0.0, high_clouds: 0.0, hour: 9.0, ..Sky::default() });
    let day = until(&mut app, |_| true);
    assert!(luminance(day.light) > 2.0 && day.light.x > day.light.z && day.exposure < 1.1, "{day:?}");
    assert!(day.sh[0].z > day.sh[0].x, "a blue sky lights bluely");
    app.world.get_mut::<Sky>(sky).unwrap().hour = 0.0;
    let night = until(&mut app, |now| now.exposure > 3.0);
    assert!(luminance(night.light) > 0.01 && luminance(night.light) < 0.1 && night.toward.y > 0.5, "by the moon: {night:?}");
    app.world.get_mut::<Sky>(sky).unwrap().night_sight = 0.0;
    until(&mut app, |now| now.exposure == 1.0);
    // It goes, and nothing is left of it.
    app.world.despawn(sky);
    app.update();
    assert!(app.world.resource::<SkyShow>().now.is_none() && app.world.resource::<SkyShow>().is_empty());
}

#[test]
fn the_light_goes_smoothly_from_the_sun_to_the_moon() {
    let air = std::sync::Arc::new(air::Air::new(air::AirSpec::default()));
    let look = Look::of(&Sky { moon_phase: 0.5, ..Sky::default() });
    let left = |lamp: canvas::Lamp| luminance(lamp.light * air.through(0.0, lamp.toward.y));
    for hundredth in 1_700..2_000 {
        let [sun, moon] = look.lamps(f64::from(hundredth) / 100.0).map(left);
        // Whichever is the brighter lights the scene: the other is as good as nothing then, so
        // that the shadows don't leap from one side to the other.
        assert!(sun.min(moon) < 0.004, "at {hundredth}: {sun} {moon}");
    }
}

#[test]
fn the_first_sky_is_the_one_and_the_next_takes_its_place_when_it_goes() {
    let mut app = app();
    let first = app.world.spawn(Sky { hour: 12.0, ..Sky::default() });
    let second = app.world.spawn(Sky { hour: 0.0, ..Sky::default() });
    for _ in 0..3 {
        app.update();
    }
    assert_eq!(app.world.resource::<Waiting>().0, [second], "said once");
    let height = |app: &App, sky| app.world.get::<SkyState>(sky).unwrap().sun_height;
    assert!(height(&app, first) > 0.0 && height(&app, second) == 0.0);
    app.world.remove::<Sky>(first);
    assert!(!app.world.has::<SkyState>(first), "and takes what it was given with it");
    app.update();
    assert!(height(&app, second) < 0.0);
}

#[test]
fn it_is_saved_and_comes_back_as_it_was_set() {
    let mut app = app();
    app.world.spawn(Sky { hour: 17.5, clouds: 0.7, neighbour: SkyNeighbour { size: 40.0, ..SkyNeighbour::ringed() }, ..Sky::evening() });
    app.update();
    let saved = {
        let registry = app.world.resource::<TypeRegistry>();
        Scene::capture(&app.world, registry).to_json()
    };
    assert!(saved.contains("mira.Sky") && !saved.contains("mira.SkyState"), "{saved}");
    let mut other = self::app();
    let spawned = other.world.resource_scope(|world, registry: &mut TypeRegistry| Scene::from_json(&saved).unwrap().spawn(world, registry));
    assert!(spawned.skipped.is_empty(), "{:?}", spawned.skipped);
    other.update();
    let sky = other.world.query::<&Sky>().iter().next().cloned().unwrap();
    assert!(sky.clouds == 0.7 && sky.hour == 17.5 && sky.neighbour.size == 40.0);
    // And from no more than its name.
    let bare = Scene::from_json(r#"{"version": 1, "entities": [{"id": 1, "components": {"mira.Sky": {}}}]}"#).unwrap();
    let made = other.world.resource_scope(|world, registry: &mut TypeRegistry| bare.spawn(world, registry));
    assert!(made.skipped.is_empty(), "{:?}", made.skipped);
    assert!(other.world.query::<&Sky>().iter().any(|sky| *sky == Sky::default()));
}

#[test]
fn a_setting_changed_while_the_game_is_stopped_is_shown() {
    let mut app = app();
    app.world.resource_mut::<Time>().set_fixed_step(Some(Duration::ZERO));
    let sky = app.world.spawn(Sky::clear());
    let blue = until(&mut app, |_| true);
    app.world.get_mut::<Sky>(sky).unwrap().clouds = 1.0;
    let grey = until(&mut app, |now| luminance(now.light) < 0.3 * luminance(blue.light));
    assert!(grey.sh[0].z / grey.sh[0].x < blue.sh[0].z / blue.sh[0].x);
}

#[test]
fn a_sky_from_a_prefab_and_one_stepped_back_to_are_as_they_were() {
    use crate::{live::History, prefab::{PrefabInstance, PrefabPlugin, Prefabs}, transform::Transform};
    let mut app = app();
    app.add_plugins(PrefabPlugin);
    let evening = Scene::from_json(r#"{"version": 1, "entities": [{"id": 1, "components": {"mira.Transform": {}, "mira.Sky": {"hour": 17.0, "day_minutes": 1.0}}}]}"#).unwrap();
    app.world.resource_mut::<Prefabs>().insert("evening", evening);
    let placed = app.world.spawn((Transform::IDENTITY, PrefabInstance::new("evening")));
    let now = |app: &mut App| (app.world.query::<&Sky>().single().hour, app.world.query::<&SkyState>().single().sun_height);
    (0..3).for_each(|_| app.update());
    let then = now(&mut app);
    assert!(then.0 > 17.0 && then.0 < 17.1 && then.1 > 0.0, "{then:?}");
    crate::transform::despawn_recursive(&mut app.world, placed);
    assert_eq!(app.world.query::<&SkyState>().iter().count(), 0);

    app.world.init_resource::<History>();
    app.world.spawn(Sky { hour: 17.0, day_minutes: 1.0, ..Sky::default() });
    (0..3).for_each(|_| app.update());
    let then = now(&mut app);
    History::snapshot(&mut app.world);
    (0..100).for_each(|_| app.update());
    assert!(now(&mut app).1 < 0.0, "it has set");
    History::rewind_to(&mut app.world, u64::MAX).expect("a moment to go back to");
    app.world.resource_mut::<Time>().set_fixed_step(Some(Duration::ZERO));
    app.update();
    let back = now(&mut app);
    assert!((back.0 - then.0).abs() < 1e-5 && (back.1 - then.1).abs() < 1e-2, "{back:?} and not {then:?}");
}

#[test]
fn a_sky_that_stands_still_is_not_said_to_have_changed() {
    #[derive(Default)]
    struct Times(u32);
    let mut app = app();
    app.init_resource::<Times>();
    app.add_systems(Stage::Update, |changed: crate::ecs::Query<Entity, crate::ecs::Changed<Sky>>, mut times: crate::ecs::ResMut<Times>| times.0 += changed.iter().count() as u32);
    let sky = app.world.spawn(Sky::default());
    (0..10).for_each(|_| app.update());
    assert_eq!(app.world.resource::<Times>().0, 1, "once, as it came");
    app.world.get_mut::<Sky>(sky).unwrap().day_minutes = 5.0;
    (0..10).for_each(|_| app.update());
    assert_eq!(app.world.resource::<Times>().0, 11, "and as its hour goes on");
}

#[test]
fn an_agent_puts_one_down_by_its_name() {
    let mut app = app();
    let answer = json::parse(&respond(&mut app, r#"{"cmd": "place", "feature": "sky", "at": [1, 0, 2]}"#)).unwrap();
    assert!(answer.field("ok").is_some(), "{answer:?}");
    assert_eq!(app.world.query::<&Sky>().iter().count(), 1);
}

#[test]
fn a_neighbour_world_is_painted_where_it_stands_and_lit_by_the_sun() {
    let sky = Sky { hour: 9.0, neighbour: SkyNeighbour { height: 40.0, toward: 0.0, ..SkyNeighbour::ringed() }, ..Sky::default() };
    assert!(look::neighbour(&Sky::default()).is_none());
    let world = look::neighbour(&sky).unwrap();
    assert!(world.toward.distance(Vec3::new(0.0, 0.642_79, -0.766_04)) < 1e-4 && world.rings.is_some(), "{world:?}");
    let spec = SkySpec { sun: Look::of(&sky).sun(9.0), sunlight: Vec3::ONE, sun_radius: 0.0, air: Vec3::ZERO, dust: 0.0, dust_color: Vec3::ONE, clouds: None, veil: 0.0, stars: 0.0, neighbour: Some(world), land: Vec3::ZERO };
    // The sun is up in the south-east: the side toward it is lit, and the middle hides the stars.
    let (east, west) = (Vec3::new(0.12, 0.0, 0.0), Vec3::new(-0.2, 0.0, 0.0));
    let seen = |aside: Vec3| spec.neighbour((world.toward + aside).normalize(), 0.003);
    assert!(seen(Vec3::ZERO).1 > 0.99);
    assert!(luminance(seen(east).0) > 3.0 * luminance(seen(west).0).max(0.01), "{} {}", seen(east).0, seen(west).0);
}
