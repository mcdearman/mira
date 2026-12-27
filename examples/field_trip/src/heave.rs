//! What whoever drives the bus can do about it: a steady hand that catches some of its leaning,
//! and one heave, asked for with a key, that gets it back on its wheels when it is down and out
//! from among the police when they have it stopped.
//!
//! All of it goes through the bus's body, as a blow would. Its springs and tyres are left be.

use mira::{
    glam::{Quat, Vec3},
    physics::{PhysicsWorld, RigidBody},
    prelude::*,
    time::FixedTime,
};

use crate::{
    chase::{Bus, Chase, Event, Happened},
    land::{self, Kind},
    police::{Cop, Job},
    vehicle::{lean, Vehicle},
    world::props::Standing,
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
    /// What it would do now, if anything.
    pub of: Option<Use>,
    /// For how long the bus has stood against something that will not move.
    pub stuck: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Doing {
    /// Rolling it back up, off its roof this way: 1 to the right of where it points, -1 left.
    Up(f32),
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

    /// Seconds until it can be used so. A bus that is down never waits longer than it has.
    pub fn left(&self, of: Use) -> f32 {
        match of {
            Use::Up => (AGAIN - (self.whole - self.rest)).min(self.rest).max(0.0),
            Use::Out => self.rest,
        }
    }

    /// What to tell whoever drives: what it would do, and how many seconds until it can. Among
    /// police or against a wall, only once it is clear that the bus is going nowhere.
    pub fn told(&self, boxed: f32) -> Option<(Use, f32)> {
        self.of.filter(|of| self.doing.is_none() && (*of == Use::Up || boxed > 0.05 || self.stuck > 0.8)).map(|of| (of, self.left(of)))
    }
}

/// Seconds after any use until it can roll the bus up. Less than it takes to be over.
const AGAIN: f32 = 5.0;

/// How far off the first thing is that would stop the bus going `way` from one of `from`,
/// within `far`: a barn, or a tree. Bales roll, fences break, and a pole has to be right there
/// to stop it.
fn stands(world: &PhysicsWorld, standing: &Query<&Standing>, from: [Vec3; 3], way: Vec3, reach: f32, far: f32) -> bool {
    let hard = |entity| match standing.get(entity).map(|thing| thing.prop.kind) {
        Some(Kind::Bale | Kind::Fence | Kind::Sign) | None => 0.0,
        Some(Kind::Pole) => 0.7,
        Some(_) => far,
    };
    from.into_iter().any(|from| world.raycast_where(from, way, reach + far, |entity, moves| !moves && hard(entity) > 0.0).is_some_and(|hit| hit.distance < reach + hard(hit.entity)))
}

/// A hand on the roof: takes out part of a lean while there are wheels on the ground to lean
/// on, but only so much. A good ram, a bank or a flick of the handbrake is more than it has.
pub fn steady(mut bus: Query<(&Transform, &mut RigidBody, &Vehicle), With<Bus>>) {
    for (transform, mut body, vehicle) in &mut bus {
        let leaning = lean(transform.rotation);
        if leaning.abs() > 0.75 || !vehicle.wheels.iter().any(|wheel| wheel.touching) {
            continue;
        }
        let along = transform.forward();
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
    world: Res<PhysicsWorld>,
    mut chase: ResMut<Chase>,
    mut happened: ResMut<Happened>,
    standing: Query<&Standing>,
    mut bus: Query<(&Transform, &mut RigidBody, &Vehicle), (With<Bus>, Without<Cop>)>,
    mut cops: Query<(&Transform, &mut RigidBody, &Vehicle, &mut Cop)>,
) {
    let dt = fixed.timestep_secs();
    let asked = std::mem::take(&mut chase.heave.asked);
    chase.heave.of = None;
    if !chase.on || chase.over.is_some() {
        chase.heave.doing = None;
        return;
    }
    let Some((transform, mut body, vehicle)) = bus.iter_mut().next() else { return };
    let (at, turn) = (transform.translation, transform.rotation);
    let (ahead, right) = (transform.forward(), transform.right());
    let leaning = lean(turn);
    let spec = vehicle.spec;
    chase.heave.rest = (chase.heave.rest - dt).max(0.0);

    // What use there is for one. None without an engine: that is over.
    let mut walls = [false; 2];
    if vehicle.engine > 0.0 && chase.heave.doing.is_none() {
        if leaning.abs() > DOWN {
            chase.heave.of = Some(Use::Up);
        } else if body.linear_velocity.length() < STOPPED {
            let nose = Vec3::new(ahead.x, 0.0, ahead.z).normalize_or(Vec3::NEG_Z);
            let from = [-0.45, 0.0, 0.45].map(|part| at + right * part * spec.width);
            walls = [(nose, -spec.front), (-nose, spec.back)].map(|(way, reach)| stands(&world, &standing, from, way, reach, 2.5));
            let about = cops.iter_mut().any(|(t, .., cop)| cop.wrecked.is_none() && t.translation.distance(at) < NEAR + 2.0);
            // Against a barn it is as stuck as among police.
            if about || walls[0] || walls[1] {
                chase.heave.of = Some(Use::Out);
            }
        }
    }
    chase.heave.stuck = if walls[0] || walls[1] { chase.heave.stuck + dt } else { 0.0 };

    if let Some(of) = chase.heave.of.filter(|of| asked && chase.heave.left(*of) <= 0.0) {
        let does = match of {
            Use::Up => {
                // Off its roof it can go either way, so not where something stands.
                let aside = ahead.cross(Vec3::Y).normalize_or(right);
                let from = [spec.front * 0.7, 0.0, spec.back * 0.7].map(|along| at - ahead * along);
                let room = |way: f32| !stands(&world, &standing, from, aside * way, spec.width * 0.5, 3.2);
                let near = -leaning.signum();
                (Doing::Up(if !room(near) && room(-near) { -near } else { near }), 1.9)
            }
            Use::Out => {
                // The way that is being driven, or the other if something stands there that will not move.
                let way = if vehicle.input.throttle < -0.1 { -1.0 } else { 1.0 };
                let shut = |way: f32| walls[if way > 0.0 { 0 } else { 1 }];
                (Doing::Out(if shut(way) && !shut(-way) { -way } else { way }), 0.55)
            }
        };
        {
            let whole = Heave::wait(chase.heave.used);
            chase.heave = Heave { rest: whole, whole, used: chase.heave.used + 1, doing: Some(does), ..Heave::default() };
            (chase.boxed, chase.rolled) = (0.0, 0.0);
            // They stand off a little before the next of them tries.
            chase.ram_in = chase.ram_in.max(5.0);
            happened.0.push(Event::Heaved { at, up: of == Use::Up });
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
    match doing {
        Doing::Up(over) => {
            // Rolled up about its own length, and lifted as much as its edge needs to pass under it.
            let rolling = body.angular_velocity.dot(ahead);
            let wants = if leaning.abs() > 2.3 { 2.6 * over } else { (-leaning * 3.4).clamp(-2.6, 2.6) };
            let nose_up = body.angular_velocity.dot(right);
            let level = -ahead.y.asin() * 2.0;
            body.angular_velocity += ahead * (wants - rolling) * (dt * 14.0).min(1.0) + right * (level - nose_up) * (dt * 6.0).min(1.0);
            let high = at.y - land::height(at.x, at.z);
            let clear = spec.weight_at + 0.12 + 0.75 * leaning.sin().abs() + if leaning.abs() > 1.6 { 0.5 } else { 0.0 };
            let climb = ((clear - high) * 7.0).clamp(-2.0, 4.0);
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
    use mira::glam::Vec2;
    use crate::{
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
            sim.app.world.spawn((vehicle::bundle(spec, place, round, 0.0), cop(n as u32 + 1, crate::hud::Kind::Car, Job::Follow, n)));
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
        assert!(first.used == 1 && first.left(Use::Out) > 3.0 && first.left(Use::Up) < 5.0);
        // Asked for again too soon, or with nothing the matter, it does nothing and costs nothing.
        sim.chase().heave.asked = true;
        sim.run(0.1, |_| {});
        assert_eq!(sim.chase().heave.used, 1);
        sim.run(first.whole, |world| world.resource_mut::<crate::pilot::Pilot>().pace = 12.0);
        assert_eq!(sim.chase().heave.left(Use::Out), 0.0);
        sim.chase().heave.asked = true;
        sim.run(0.1, |_| {});
        assert_eq!(sim.chase().heave.used, 1, "it was going along well enough");
        assert!(Heave::wait(1) > Heave::wait(0) && Heave::wait(50) < 20.0);
    }

    /// Something to run into, so far ahead of the bus and to its right.
    fn put(sim: &mut Sim, kind: Kind, ahead: f32, right: f32) {
        let bus = sim.bus();
        let t = *sim.app.world.get::<Transform>(bus).unwrap();
        let level = Quat::from_rotation_y(-vehicle::heading(t.rotation));
        let at = t.translation + level * Vec3::new(right, 0.0, -ahead);
        let half = match kind {
            Kind::Barn => Vec3::new(4.5, 3.5, 7.5),
            _ => Vec3::new(0.2, 4.0, 0.2),
        };
        let prop = land::Prop { kind, at: Vec2::new(at.x, at.z), turn: 0.0, scale: 1.0 };
        sim.app.world.spawn((Transform { translation: at.with_y(land::height(at.x, at.z) + half.y - 0.2), rotation: level, ..Transform::IDENTITY }, Collider::cuboid(half), Standing { prop }));
        sim.run(0.05, |_| {});
    }

    /// How far ahead the bus has gone two seconds after a heave with W held.
    fn heaved_ahead(sim: &mut Sim) -> f32 {
        let bus = sim.bus();
        let from = *sim.app.world.get::<Transform>(bus).unwrap();
        sim.chase().heave.asked = true;
        sim.run(1.0, |world| world.resource_mut::<crate::pilot::Pilot>().pace = 14.0);
        (sim.app.world.get::<Transform>(bus).unwrap().translation - from.translation).dot(from.forward())
    }

    #[test]
    fn it_goes_the_way_it_is_driven_unless_that_way_is_shut() {
        for (kind, ahead, right, goes) in [(Kind::Barn, 0.0, 8.7, true), (Kind::Pole, 8.0, 0.0, true), (Kind::Barn, 13.4, 0.0, false), (Kind::Pole, 5.4, 0.0, false)] {
            let mut sim = sim(0.0, 1);
            put(&mut sim, kind, ahead, right);
            let went = heaved_ahead(&mut sim);
            assert!(if goes { went > 2.0 } else { went < -2.0 }, "{kind:?} {ahead} m ahead and {right} m to the right: went {went} m");
        }
    }

    #[test]
    fn it_is_told_of_a_wall_and_gets_away_from_it() {
        let mut sim = sim(0.0, 0);
        put(&mut sim, Kind::Barn, 13.0, 0.0);
        assert_eq!(sim.chase().heave.told(0.0), None, "it has only just stopped");
        sim.run(1.5, |_| {});
        assert_eq!(sim.chase().heave.told(0.0), Some((Use::Out, 0.0)));
        assert!(heaved_ahead(&mut sim) < -2.0);
        // Out in the open there is nothing to tell, and nothing is used up.
        let mut sim = self::sim(0.0, 0);
        sim.run(1.5, |_| {});
        sim.chase().heave.asked = true;
        sim.run(0.1, |_| {});
        assert_eq!((sim.chase().heave.told(0.0), sim.chase().heave.used), (None, 0));
    }

    #[test]
    fn off_its_roof_it_rolls_the_way_there_is_room() {
        for right in [6.3, -6.3] {
            let mut sim = sim(3.1, 0);
            sim.run(1.2, |_| {});
            put(&mut sim, Kind::Barn, 0.0, right);
            sim.chase().heave.asked = true;
            sim.run(3.0, |_| {});
            assert!(how(&mut sim).0.abs() < 0.3, "a barn {right} m to the right: leans {}", how(&mut sim).0);
        }
    }

    #[test]
    fn down_again_and_again_it_can_always_get_up() {
        let mut sim = sim(1.57, 0);
        for n in 0..7 {
            let bus = sim.bus();
            let t = sim.app.world.get_mut::<Transform>(bus).unwrap();
            let level = Quat::from_rotation_y(-vehicle::heading(t.rotation));
            (t.rotation, t.translation.y) = (level * Quat::from_rotation_z(-1.57), land::height(t.translation.x, t.translation.z) + 1.4);
            sim.run(7.5, |world| world.resource_mut::<Chase>().heave.asked = true);
            assert!(sim.chase().over.is_none() && how(&mut sim).0.abs() < 0.3, "time {n}: {:?}", how(&mut sim));
        }
    }

    #[test]
    fn it_does_nothing_for_a_bus_with_no_engine() {
        let mut sim = sim(0.0, 3);
        let bus = sim.bus();
        sim.app.world.get_mut::<Vehicle>(bus).unwrap().engine = 0.0;
        sim.run(0.1, |world| world.resource_mut::<Chase>().heave.asked = true);
        assert_eq!(sim.chase().heave.used, 0);
    }

    #[test]
    fn someone_at_the_keys_seldom_comes_to_an_end_on_a_road() {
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
