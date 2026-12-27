//! What whoever drives the bus can do about it: a steady hand that catches some of its leaning,
//! and one heave, asked for with a key, that gets it back on its wheels when it is down and out
//! from among the police when they have it stopped.
//!
//! All of it goes through the bus's body, as a blow would. Its springs and tyres are left be.

use mira::{
    glam::{Quat, Vec2, Vec3},
    physics::RigidBody,
    prelude::*,
    time::FixedTime,
};

use crate::{
    chase::{Bus, Chase, Event, Happened},
    land,
    police::{Cop, Job, Solids},
    vehicle::{lean, Vehicle},
};

/// How the heave stands. In [`Chase`].
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Heave {
    /// The key went down, and nothing has come of it yet.
    pub asked: bool,
    /// Seconds until it may be asked for again, out of how many.
    pub rest: f32,
    pub whole: f32,
    /// How often it has been used: each time it takes longer to be ready.
    pub used: u32,
    /// What it is doing, and for how much longer.
    pub doing: Option<(Doing, f32)>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Doing {
    /// Rolling it back up.
    Up,
    /// Getting out, this way: 1 ahead, -1 back.
    Out(f32),
}

/// When it may be of use.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Use {
    Up,
    Out,
}

/// Leaning further than this it does not come back by itself.
const DOWN: f32 = 0.95;
/// Slower than this it is as good as stopped.
const STOPPED: f32 = 3.0;
/// How near the police have to be to have it boxed in, and to be thrown clear.
const NEAR: f32 = 10.0;

impl Heave {
    /// Seconds between two, which grows with each.
    fn wait(used: u32) -> f32 {
        (7.0 + 2.0 * used as f32).min(17.0)
    }

    pub fn ready(&self) -> bool {
        self.rest <= 0.0 && self.doing.is_none()
    }
}

/// What it would do for a bus that stands so, with so many police about it.
pub fn of_use(leaning: f32, speed: f32, about: usize) -> Option<Use> {
    if leaning.abs() > DOWN {
        Some(Use::Up)
    } else if speed < STOPPED && about > 0 {
        Some(Use::Out)
    } else {
        None
    }
}

/// A hand on the roof: takes out part of a lean while there are wheels on the ground to lean
/// on, but only so much. A good ram, a bank or a flick of the handbrake is more than it has.
pub fn steady(mut bus: Query<(&Transform, &mut RigidBody, &Vehicle), With<Bus>>) {
    for (transform, mut body, vehicle) in &mut bus {
        let leaning = lean(transform.rotation);
        if leaning.abs() > 0.75 || !vehicle.wheels.iter().any(|wheel| wheel.touching) {
            continue;
        }
        let along = Vec3::from(transform.forward());
        let rolling = body.angular_velocity.dot(along);
        let spec = vehicle.spec;
        // As a part of what it takes to stand it on two wheels.
        let tips = spec.mass * 9.81 * spec.axles[0].half_track;
        let hand = (-leaning * 1.6 - rolling * 0.75).clamp(-HAND, HAND);
        body.apply_torque(along * hand * tips);
    }
}

const HAND: f32 = 0.2;

/// Begins a heave when it is asked for and there is use for one, and sees it through.
#[allow(clippy::type_complexity)]
pub fn heave(
    fixed: Res<FixedTime>,
    mut chase: ResMut<Chase>,
    mut happened: ResMut<Happened>,
    mut solids: ResMut<Solids>,
    mut bus: Query<(&Transform, &mut RigidBody, &Vehicle), (With<Bus>, Without<Cop>)>,
    mut cops: Query<(&Transform, &mut RigidBody, &Vehicle, &mut Cop)>,
) {
    let dt = fixed.timestep_secs();
    let asked = std::mem::take(&mut chase.heave.asked);
    if !chase.on || chase.over.is_some() {
        chase.heave.doing = None;
        return;
    }
    let Some((transform, mut body, vehicle)) = bus.iter_mut().next() else { return };
    let (at, turn) = (transform.translation, transform.rotation);
    let (ahead, right) = (Vec3::from(transform.forward()), Vec3::from(transform.right()));
    let leaning = lean(turn);
    chase.heave.rest = (chase.heave.rest - dt).max(0.0);

    if asked && chase.heave.ready() {
        let about = cops.iter_mut().filter(|(t, .., cop)| cop.wrecked.is_none() && t.translation.distance(at) < NEAR + 2.0).count();
        // Against a barn it is as stuck as among police.
        let nose = Vec2::new(ahead.x, ahead.z).normalize_or(Vec2::NEG_Y);
        let here = Vec2::new(at.x, at.z);
        let mut blocked = |way: f32| solids.about(here).any(|(place, radius)| {
            let to = (place - here) * way;
            (0.0..11.0 + radius).contains(&to.dot(nose)) && to.perp_dot(nose).abs() < radius + 1.4
        });
        let walls = [blocked(1.0), blocked(-1.0)];
        let does = match of_use(leaning, body.linear_velocity.length(), about + walls.iter().filter(|wall| **wall).count()) {
            Some(Use::Up) => Some((Doing::Up, 1.7)),
            Some(Use::Out) => {
                // The way that is being driven, or the other if something stands there that will not move.
                let way = if vehicle.input.throttle < -0.1 { -1.0 } else { 1.0 };
                let shut = |way: f32| walls[if way > 0.0 { 0 } else { 1 }];
                Some((Doing::Out(if shut(way) && !shut(-way) { -way } else { way }), 0.55))
            }
            None => None,
        };
        if let Some(does) = does {
            let whole = Heave::wait(chase.heave.used);
            chase.heave = Heave { asked: false, rest: whole, whole, used: chase.heave.used + 1, doing: Some(does) };
            (chase.boxed, chase.rolled) = (0.0, 0.0);
            // They stand off a little before the next of them tries.
            chase.ram_in = chase.ram_in.max(5.0);
            happened.0.push(Event::Heaved { at, up: does.0 == Doing::Up });
            for (place, mut thrown, other, mut cop) in &mut cops {
                let off = place.translation - at;
                if cop.wrecked.is_some() || off.length() > NEAR + 2.0 {
                    continue;
                }
                // Off to whichever side of it they are, and those ahead or behind out of its way.
                let side = if off.dot(right) < 0.0 { -1.0 } else { 1.0 };
                let light = if other.spec.mass > 6000.0 { 0.55 } else { 1.0 };
                let near = 1.0 - 0.45 * (off.length() / (NEAR + 2.0));
                let way = (right * side + ahead * off.dot(ahead).signum() * 0.35).normalize();
                thrown.wake();
                thrown.linear_velocity = (way * 9.0 * near + Vec3::Y * 1.6) * light;
                thrown.angular_velocity = Vec3::Y * side * 0.9 * light;
                cop.dazed = cop.dazed.max(2.6);
                if !matches!(cop.job, Job::Park) {
                    (cop.job, cop.clock) = (Job::BackOff, 0.0);
                }
            }
        }
    }

    let Some((doing, left)) = chase.heave.doing else { return };
    body.wake();
    let spec = vehicle.spec;
    match doing {
        Doing::Up => {
            // Rolled up about its own length, and lifted as much as its edge needs to pass under it.
            let rolling = body.angular_velocity.dot(ahead);
            let wants = (-leaning * 3.4).clamp(-2.6, 2.6);
            let nose_up = body.angular_velocity.dot(right);
            let level = -ahead.y.asin() * 2.0;
            body.angular_velocity += ahead * (wants - rolling) * (dt * 14.0).min(1.0) + right * (level - nose_up) * (dt * 6.0).min(1.0);
            let high = at.y - land::height(at.x, at.z);
            let over = spec.weight_at + 0.12 + 0.75 * leaning.sin().abs() + if leaning.abs() > 1.6 { 0.5 } else { 0.0 };
            let climb = ((over - high) * 7.0).clamp(-2.0, 4.0);
            body.linear_velocity.y += (climb - body.linear_velocity.y) * (dt * 12.0).min(1.0);
            let slow = 1.0 - (dt * 0.8).min(1.0);
            (body.linear_velocity.x, body.linear_velocity.z) = (body.linear_velocity.x * slow, body.linear_velocity.z * slow);
            if leaning.abs() < 0.12 {
                // Set down, and away.
                let on = Quat::from_rotation_arc(ahead, Vec3::new(ahead.x, 0.0, ahead.z).normalize_or(ahead)) * ahead;
                let speed = body.linear_velocity.dot(on);
                body.linear_velocity += on * (5.0 - speed).max(0.0);
                body.angular_velocity *= 0.2;
                chase.heave.doing = None;
                return;
            }
        }
        Doing::Out(way) => {
            let on = Vec3::new(ahead.x, 0.0, ahead.z).normalize_or(Vec3::NEG_Z) * way;
            let short = (10.0 - body.linear_velocity.dot(on)).max(0.0);
            body.linear_velocity += on * short.min(26.0 * dt);
        }
    }
    chase.heave.doing = (left > dt).then_some((doing, left - dt));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        hud::Kind,
        pilot::Way,
        police::{cop, tests::Sim},
        specs::{CRUISER, PICKUP},
        vehicle::{self, tests::soil},
    };

    /// A bus alone in a field, or among so many cars, leaning so far.
    fn sim(leaning: f32, cars: usize) -> Sim {
        let mut sim = Sim::new(3).pilot(Way::Straight, 0.0);
        let at = soil();
        sim.place(at, 0.4, 0.0);
        let bus = sim.bus();
        let t = sim.app.world.get_mut::<Transform>(bus).unwrap();
        t.rotation *= Quat::from_rotation_z(-leaning);
        t.translation.y += leaning.sin().abs() * 0.6 + if leaning.abs() > 2.0 { 1.0 } else { 0.0 };
        sim.chase().car_in = 999.0;
        for n in 0..cars {
            let round = 0.4 + std::f32::consts::TAU * n as f32 / cars as f32;
            let spec = if n == 1 { &PICKUP } else { &CRUISER };
            let place = at + Vec2::from_angle(round) * 8.6;
            sim.app.world.spawn((vehicle::bundle(spec, place, round, 0.0), cop(n as u32 + 1, Kind::Car, Job::Follow, n)));
        }
        sim
    }

    fn how(sim: &mut Sim) -> (f32, f32) {
        let bus = sim.bus();
        let world = &sim.app.world;
        (lean(world.get::<Transform>(bus).unwrap().rotation), world.get::<RigidBody>(bus).unwrap().linear_velocity.length())
    }

    #[test]
    fn it_gets_up_from_its_side_and_its_roof_even_among_police() {
        for cars in [0, 5] {
            for leaning in [1.57, -1.57, 2.4, 3.1] {
                let mut sim = sim(leaning, cars);
                sim.run(1.2, |_| {});
                assert!(how(&mut sim).0.abs() > DOWN, "{leaning} was not down to begin with: {:?}", how(&mut sim));
                sim.chase().heave.asked = true;
                sim.run(3.2, |world| world.resource_mut::<crate::pilot::Pilot>().pace = 12.0);
                let (leans, speed) = how(&mut sim);
                assert!(leans.abs() < 0.3 && speed > 2.0, "from {leaning} with {cars} about: leans {leans}, going at {speed}");
                assert!(sim.chase().over.is_none() && sim.chase().rolled == 0.0);
                assert_eq!(sim.count(|e| matches!(e, Event::Heaved { up: true, .. })), 1);
            }
        }
    }

    #[test]
    fn left_on_its_side_it_is_over_but_not_at_once() {
        let mut sim = sim(1.57, 0);
        sim.run(4.0, |_| {});
        assert!(sim.chase().over.is_none(), "there was no time to press anything");
        sim.run(5.0, |_| {});
        assert_eq!(sim.chase().over, Some(crate::hud::Ending::Rolled));
    }

    #[test]
    fn it_breaks_out_from_among_them() {
        let went = |ask: bool| {
            let mut sim = sim(0.0, 7);
            sim.chase().trouble = 45.0;
            sim.run(1.0, |_| {});
            let bus = sim.bus();
            let from = sim.app.world.get::<Transform>(bus).unwrap().translation;
            sim.chase().heave.asked = ask;
            sim.run(2.0, |world| world.resource_mut::<crate::pilot::Pilot>().pace = 14.0);
            sim.app.world.get::<Transform>(bus).unwrap().translation.distance(from)
        };
        let (with, without) = (went(true), went(false));
        assert!(with > 11.0 && with > without + 4.0, "{with} m with a heave and {without} m without");
    }

    #[test]
    fn it_has_to_rest_and_longer_each_time() {
        let mut sim = sim(1.57, 0);
        sim.run(0.5, |_| {});
        sim.chase().heave.asked = true;
        sim.run(3.0, |_| {});
        let first = sim.chase().heave;
        assert!(first.used == 1 && first.rest > 3.0 && !first.ready());
        // Asked for again too soon, or with nothing the matter, it does nothing and costs nothing.
        sim.chase().heave.asked = true;
        sim.run(0.1, |_| {});
        assert_eq!(sim.chase().heave.used, 1);
        sim.run(first.whole, |world| world.resource_mut::<crate::pilot::Pilot>().pace = 12.0);
        assert!(sim.chase().heave.ready());
        sim.chase().heave.asked = true;
        sim.run(0.1, |_| {});
        assert_eq!(sim.chase().heave.used, 1, "it was going along well enough");
        assert!(Heave::wait(1) > Heave::wait(0) && Heave::wait(50) < 20.0);
    }

    #[test]
    fn someone_at_the_keys_seldom_rolls_and_gets_out_when_they_do() {
        // Runs with the wheel hard over or straight, on a road, where every one used to end on
        // its side within a minute or so.
        let ended: Vec<_> = std::thread::scope(|scope| {
            let runs: Vec<_> = (0..6).map(|n| scope.spawn(move || {
                let mut sim = Sim::new(n * 2 + 1);
                let mut hands = crate::police::tests::Hands::default();
                sim.run(100.0, |world| if world.resource::<Chase>().over.is_none() { hands.press(world, Way::Road) });
                (sim.chase().time, sim.chase().over)
            })).collect();
            runs.into_iter().map(|run| run.join().unwrap()).collect()
        });
        assert!(ended.iter().filter(|(_, over)| over.is_some()).count() <= 1, "{ended:?}");
    }
}
