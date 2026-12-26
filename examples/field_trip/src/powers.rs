//! What there is to drive through: seized parts the police are keeping, each with a ring of
//! guards round it, and what the bus can do once it has them.

use mira::{
    glam::{Quat, Vec2, Vec3},
    physics::RigidBody,
    prelude::*,
    time::FixedTime,
    transform::despawn_recursive,
};

use crate::{
    chase::{Bus, Chase, Event, Happened},
    hud,
    land::{self, Ground},
    police::{self, Cop, Job, Post, Solids, Strip},
    specs::{ARMOUR, CRUISER},
    vehicle::{self, lean, Vehicle},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Power {
    /// A push from behind for as long as it is asked for and lasts.
    Nitro,
    /// Bands over the tyres, that a strip of spikes takes one set of.
    Tyres,
    /// A blade across the front, that throws aside what it meets.
    Blade,
}

impl Power {
    pub const ALL: [Self; 3] = [Self::Nitro, Self::Tyres, Self::Blade];

    pub fn name(self) -> &'static str {
        match self {
            Self::Nitro => "NITRO",
            Self::Tyres => "SPIKE-PROOF TYRES",
            Self::Blade => "RAM BLADE",
        }
    }

    /// Its colour, none of which the police, their spikes or the bus have.
    pub fn colour(self) -> [f32; 3] {
        match self {
            Self::Nitro => [0.05, 0.85, 1.0],
            Self::Tyres => [0.2, 1.0, 0.25],
            Self::Blade => [1.0, 0.12, 0.85],
        }
    }
}

/// What the bus has, and how much it had when it last got some.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Powers {
    /// Seconds of it left.
    pub nitro: f32,
    pub tank: f32,
    pub burning: bool,
    /// Strips they will still stand.
    pub tyres: u8,
    pub set: u8,
    /// Seconds of it left.
    pub blade: f32,
    pub edge: f32,
}

const MOST_NITRO: f32 = 9.0;
const MOST_TYRES: u8 = 5;
const MOST_BLADE: f32 = 20.0;

impl Powers {
    /// Gives it what a prize guarded so well is worth.
    pub fn give(&mut self, kind: Power, level: u8) {
        let more = level.clamp(1, 4) - 1;
        match kind {
            Power::Nitro => {
                self.nitro = (self.nitro + 4.5 + 0.75 * more as f32).min(MOST_NITRO);
                self.tank = self.nitro;
            }
            Power::Tyres => {
                self.tyres = (self.tyres + [2, 3, 3, 4][more as usize]).min(MOST_TYRES);
                self.set = self.tyres;
            }
            Power::Blade => {
                self.blade = (self.blade + 10.0 + 2.0 * more as f32).min(MOST_BLADE);
                self.edge = self.blade;
            }
        }
    }
}

/// Something to drive through. The entity's `Transform` is on the ground under it.
#[derive(Component, Clone, Copy, Debug)]
pub struct Prize {
    pub kind: Power,
    pub level: u8,
    /// Along the clear lane through its guards, either way.
    pub lane: Vec2,
    pub age: f32,
}

/// One of those that stand round a prize, from the middle of it: along the lane, and across.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Guard {
    /// Facing so many radians clockwise from along the lane.
    Car(Vec2, f32),
    Armour(Vec2, f32),
    /// A strip across the way in from this side.
    Strip(Vec2),
}

/// How far to either side of a lane there is nothing.
pub fn room(level: u8) -> f32 {
    [3.4, 3.4, 2.9, 2.6][level.clamp(1, 4) as usize - 1]
}

/// Who stands round a prize so well guarded, and how far round from the straight way in the
/// lane is, in radians. The straight way in comes from `side` of the lane.
pub fn ring(level: u8, side: f32) -> (f32, Vec<Guard>) {
    let level = level.clamp(1, 4);
    let round = [0.0, 0.79, 1.25, 1.57][level as usize - 1];
    // So far out, so far round from the lane.
    let out = |far: f32, round: f32| Vec2::new(round.cos(), round.sin() * side) * far;
    // Beside the lane, a car's half width clear of it.
    let beside = room(level) + 1.1;
    let mut all = vec![Guard::Car(Vec2::new(-1.0, -side * beside), 0.12 * side)];
    match level {
        1 => {}
        2 => all.extend([Guard::Car(Vec2::new(-4.5, side * (beside + 0.6)), -0.3 * side), Guard::Strip(out(11.0, round))]),
        _ => {
            let across = out(1.0, round);
            let across = across.y.atan2(across.x) + std::f32::consts::FRAC_PI_2;
            all.push(if level == 3 { Guard::Car(out(7.0, round), across) } else { Guard::Armour(out(7.6, round), across) });
            all.push(Guard::Car(Vec2::new(-10.0, side * (beside + 0.8)), -0.4 * side));
            all.extend([Guard::Strip(out(15.0, round)), Guard::Strip(out(15.0, round + 0.62))]);
            if level == 4 {
                all.push(Guard::Strip(out(15.0, round - 0.62)));
            }
        }
    }
    (round, all)
}

/// How well the next one is guarded: as the chase has gone, and one better for every two had.
pub fn level(chase: &Chase) -> u8 {
    (chase.stage as u32).max(1 + chase.taken / 2).min(4) as u8
}

/// How hard the nitro pushes, in metres a second a second, and how fast it will go at most.
pub const PUSH: f32 = 7.0;
const FASTEST: f32 = 42.0;

/// Spends what is being used. Before the wheels.
pub fn spend(fixed: Res<FixedTime>, mut chase: ResMut<Chase>, mut bus: Query<(&Transform, &RigidBody, &mut Vehicle), With<Bus>>) {
    let dt = fixed.timestep_secs();
    let on = chase.on && chase.over.is_none();
    let powers = &mut chase.powers;
    for (transform, body, mut vehicle) in &mut bus {
        // Not on its side, where it would slide for ever and never be done.
        powers.burning = on && lean(transform.rotation).abs() < 1.0 && vehicle.input.boost && powers.nitro > 0.0;
        vehicle.jet = 0.0;
        if powers.burning {
            powers.nitro = (powers.nitro - dt).max(0.0);
            vehicle.jet = PUSH * ((FASTEST - body.linear_velocity.length()) / 6.0).clamp(0.0, 1.0);
        }
    }
    if on {
        powers.blade = (powers.blade - dt).max(0.0);
    }
}

/// Whether a prize and its guards can stand at a place: level and open, off the road and its
/// ditches unless it is `on_road`, and not in corn, where nobody would see it.
fn open(solids: &mut Solids, at: Vec2, on_road: bool) -> bool {
    let middle = land::height(at.x, at.y);
    let clear = solids.about(at).all(|(place, radius)| place.distance(at) > radius + if on_road { 7.0 } else { 19.0 });
    clear
        && (0..12).all(|k| {
            let out = at + Vec2::from_angle(k as f32 * std::f32::consts::FRAC_PI_6) * if on_road { 5.0 } else { 15.0 };
            let spot = land::spot(out.x, out.y);
            (land::height(out.x, out.y) - middle).abs() < 2.4 && spot.ground != Ground::Corn && (on_road || spot.road.is_none_or(|near| near.off.abs() > near.line.half() + 7.0))
        })
}

fn flat(v: Vec3) -> Vec2 {
    Vec2::new(v.x, v.z)
}

fn on_land(p: Vec2) -> Vec3 {
    Vec3::new(p.x, land::height(p.x, p.y), p.y)
}

/// Places prizes, gives them to a bus that drives through one, and lets go of those it misses.
#[allow(clippy::type_complexity, clippy::too_many_arguments)]
pub fn stand(
    fixed: Res<FixedTime>,
    mut commands: Commands,
    mut chase: ResMut<Chase>,
    mut solids: ResMut<Solids>,
    mut happened: ResMut<Happened>,
    mut bus: Query<(&Transform, &RigidBody, &mut Vehicle), With<Bus>>,
    mut prizes: Query<(Entity, &Transform, &mut Prize)>,
    mut cops: Query<&mut Cop>,
    mut strips: Query<&mut Strip>,
) {
    let dt = fixed.timestep_secs();
    let Some((transform, body, mut vehicle)) = bus.iter_mut().next() else { return };
    if !chase.on || chase.over.is_some() {
        return;
    }
    let chase = &mut *chase;
    let (at, v) = (transform.translation, flat(body.linear_velocity));

    let mut standing = false;
    for (entity, place, mut prize) in &mut prizes {
        standing = true;
        prize.age += dt;
        let to = place.translation - at;
        let inside = transform.rotation.inverse() * (to + Vec3::Y * 1.3);
        let spec = vehicle.spec;
        // Any part of it that touches will do, and a little over: a bus is no easy thing to aim.
        let through = inside.x.abs() < spec.width * 0.5 + 2.1 && inside.z > spec.front - 1.4 && inside.z < spec.back + 0.6 && inside.y.abs() < 4.0;
        // Nothing is had by lying on it.
        let taken = through && lean(transform.rotation).abs() < 1.0;
        let missed = to.length() > 430.0 || prize.age > 12.0 && to.length() > 150.0 && flat(to).dot(v) < 0.0 || prize.age > 75.0 && to.length() > 90.0;
        if !taken && !missed {
            continue;
        }
        if taken {
            chase.powers.give(prize.kind, prize.level);
            chase.taken += 1;
            if prize.kind == Power::Tyres {
                for wheel in &mut vehicle.wheels {
                    wheel.tyres = [1.0; 2];
                }
            }
            chase.reward(prize.kind.name(), 200.0 * prize.level as f32);
            happened.0.push(Event::Took { kind: prize.kind, at: place.translation });
            let line = match prize.kind {
                Power::Nitro => "IT HAS THE NITRO. OH, THAT IS NOT GOOD.",
                Power::Tyres => "IT HAS THE TYRES. SPIKES WON'T DO IT NOW.",
                Power::Blade => "IT HAS THE BLADE. KEEP OUT OF ITS WAY.",
            };
            chase.say(line);
        }
        chase.prize_in = if taken { [16.0, 18.0, 20.0, 24.0][chase.stage as usize - 1] } else { 7.0 };
        // Those who stood round it come after it, if there is room for them.
        let mut after = cops.iter_mut().filter(|cop| cop.wrecked.is_none() && cop.job != Job::Park).count();
        for mut cop in &mut cops {
            if std::mem::take(&mut cop.guard) && taken && prize.level > 1 && after < 7 && cop.wrecked.is_none() {
                (cop.job, cop.clock, cop.place) = (Job::Follow, 0.0, after);
                after += 1;
            }
        }
        for mut strip in &mut strips {
            if std::mem::take(&mut strip.guard) {
                strip.age = 0.0;
            }
        }
        commands.add(move |world: &mut World| {
            despawn_recursive(world, entity);
        });
    }
    if standing {
        return;
    }

    chase.prize_in -= dt;
    if chase.prize_in > 0.0 || v.length() < 6.0 {
        return;
    }
    chase.prize_in = 0.25;
    let ahead = v.normalize();
    let far = 230.0 + 40.0 * chase.random();
    // Up the road, if it keeps to one; else about ahead, in the open.
    let road = land::nearest_road(flat(at)).filter(|_| chase.on_road > 4.0).map(|near| near.line);
    let (place, toward) = if let Some(line) = road {
        let along = line.along(flat(at));
        let way = if line.toward(along).dot(v) > 0.0 { 1.0 } else { -1.0 };
        let along = along + way * far;
        let place = line.at(along);
        if !land::spot(place.x, place.y).road.is_some_and(|near| near.line == line && near.off.abs() < 1.0) || police::crossing(place, line, 30.0) {
            return;
        }
        (place, -line.toward(along) * way)
    } else {
        let turn = (chase.random() - 0.5) * 0.9;
        (flat(at) + Vec2::from_angle(turn).rotate(ahead) * far, -ahead)
    };
    if !open(&mut solids, place, road.is_some()) {
        return;
    }
    let kind = match chase.taken {
        0 => Power::Nitro,
        1 => Power::Tyres,
        2 => Power::Blade,
        _ => {
            let others: Vec<Power> = Power::ALL.into_iter().filter(|kind| Some(*kind) != chase.last).collect();
            others[(chase.random() * 2.0) as usize % 2]
        }
    };
    chase.last = Some(kind);
    let (level, side) = (level(chase), if chase.random() < 0.5 { 1.0 } else { -1.0 });
    commands.add(move |world: &mut World| put(world, kind, level, place, toward, side));
    happened.0.push(Event::Stood);
    chase.say(match kind {
        Power::Nitro => "ALL UNITS BY THE SEIZED NITRO: STAY ON IT. IT'S HEADED YOUR WAY.",
        Power::Tyres => "WHOEVER HAS THE SEIZED TYRES, DON'T LET THAT BUS NEAR THEM.",
        Power::Blade => "GUARD THAT SEIZED PLOUGH BLADE. LAST THING IT NEEDS.",
    });
}

/// Stands a prize and its guards on the land, the bus coming from `toward` it.
pub fn put(world: &mut World, kind: Power, level: u8, place: Vec2, toward: Vec2, side: f32) {
    let (round, guards) = ring(level, side);
    // The lane is turned from the straight way in, so that way is on `side` of it.
    let lane = Vec2::from_angle(-round * side).rotate(toward);
    let across = Vec2::new(-lane.y, lane.x);
    let at = |p: Vec2| place + lane * p.x + across * p.y;
    let heading = |way: Vec2| way.x.atan2(-way.y);
    world.spawn((Transform::from_translation(on_land(place)), Prize { kind, level, lane, age: 0.0 }));
    for guard in guards {
        match guard {
            Guard::Car(p, turn) | Guard::Armour(p, turn) => {
                let armour = matches!(guard, Guard::Armour(..));
                let spec = if armour { &ARMOUR } else { &CRUISER };
                let kind = if armour { hud::Kind::Armour } else { hud::Kind::Car };
                let given = {
                    let chase = world.resource_mut::<Chase>();
                    chase.given += 1;
                    chase.given
                };
                let mut cop = police::cop(given, kind, Job::Park, 0);
                cop.guard = true;
                world.spawn((vehicle::bundle(spec, at(p), heading(lane) + turn, 0.0), cop));
            }
            Guard::Strip(p) => {
                let middle = at(p);
                let out = (middle - place).normalize_or(Vec2::X);
                let (inward, along) = (-out, Vec2::new(out.y, -out.x));
                let turn = Quat::from_rotation_y(-heading(inward));
                let deep = |v: Vec2| Vec3::new(v.x, 0.0, v.y);
                let strip = Strip { guard: true, hits: police::KEPT, ..Strip::new(on_land(middle), deep(along), deep(inward)) };
                world.spawn((Transform::from_translation(on_land(middle) + Vec3::Y * 0.02).with_rotation(turn), strip));
                let officer = middle - out * 2.5 + along * 2.2;
                world.spawn((Transform::from_translation(on_land(officer)).with_rotation(turn * Quat::from_rotation_y(std::f32::consts::PI)), Post::Officer));
                for n in -1..=1 {
                    let flare = middle + out * 7.0 + along * n as f32 * 3.0;
                    world.spawn((Transform::from_translation(on_land(flare)).with_rotation(Quat::from_rotation_y(n as f32)), Post::Flare));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        pilot::{Pilot, Way},
        police::tests::Sim,
        vehicle::tests::{road, soil},
    };

    /// Whether a guard comes within `clear` of the line along the lane.
    fn in_the_way(guard: Guard, clear: f32) -> bool {
        let (middle, along, half, wide) = match guard {
            Guard::Car(p, turn) => (p, turn, 2.55, 1.0),
            Guard::Armour(p, turn) => (p, turn, 3.4, 1.35),
            Guard::Strip(p) => (p, p.y.atan2(p.x) + std::f32::consts::FRAC_PI_2, 3.8, 0.2),
        };
        let way = Vec2::from_angle(along);
        let across = Vec2::new(-way.y, way.x);
        [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0), (0.0, 0.0)].iter().any(|(a, b)| (middle + way * half * *a + across * wide * *b).y.abs() < clear)
            || (middle + way * half).y.signum() != (middle - way * half).y.signum()
    }

    #[test]
    fn every_ring_has_a_clear_lane_and_the_better_the_guard_the_worse_it_is() {
        let mut was = (0.0, 9.0, 0);
        for level in 1..=4 {
            let (round, guards) = ring(level, 1.0);
            for side in [-1.0, 1.0] {
                for guard in ring(level, side).1 {
                    assert!(!in_the_way(guard, room(level) - 0.35), "level {level}, {side}: {guard:?}");
                }
            }
            assert!(room(level) > 1.22 + 1.0, "room for the bus");
            assert!(guards.len() > was.2 && round >= was.0 && room(level) <= was.1);
            was = (round, room(level), guards.len());
        }
        // From the second on, straight in goes over spikes.
        for level in 2..=4 {
            let (round, guards) = ring(level, 1.0);
            assert!(guards.iter().any(|g| matches!(g, Guard::Strip(p) if (p.y.atan2(p.x) - round).abs() < 0.01)));
        }
    }

    fn powers(sim: &mut Sim) -> &mut Powers {
        &mut sim.chase().powers
    }

    fn bus_at(sim: &mut Sim) -> (Vec3, Vec3, f32) {
        let bus = sim.bus();
        let (t, b) = (sim.app.world.get::<Transform>(bus).unwrap(), sim.app.world.get::<RigidBody>(bus).unwrap());
        (t.translation, b.linear_velocity, lean(t.rotation))
    }

    /// Keeps everyone else out of it.
    fn alone(world: &mut World) {
        let chase = world.resource_mut::<Chase>();
        (chase.car_in, chase.strip_in, chase.prize_in) = (9.0, 9.0, 9.0);
    }

    #[test]
    fn one_stands_ahead_in_the_open_with_its_guards_and_only_one() {
        for (seed, way, pace) in [(2, Way::Fields, 17.0), (5, Way::Road, 20.0), (8, Way::Fields, 17.0)] {
            let mut sim = Sim::new(seed).pilot(way, pace);
            let mut stood = Vec::new();
            let mut most = 0;
            sim.run(60.0, |world| {
                let bus = world.query_filtered::<&Transform, With<Bus>>().iter().next().unwrap().translation;
                let all: Vec<(Vec3, Prize)> = world.query::<(&Transform, &Prize)>().iter().map(|(t, p)| (t.translation, *p)).collect();
                most = most.max(all.len());
                for (at, prize) in all {
                    if prize.age < 0.02 {
                        let guards = world.query::<(&Transform, &Cop)>().iter().filter(|(t, cop)| cop.guard && t.translation.distance(at) < 20.0).count();
                        stood.push((at, at.distance(bus), guards));
                    }
                }
            });
            assert!(!stood.is_empty() && most == 1, "seed {seed}: {stood:?}, {most} at once");
            for (at, far, guards) in stood {
                assert!((200.0..300.0).contains(&far) && guards >= 1, "{far} off with {guards}");
                assert!(land::spot(at.x, at.z).ground != Ground::Corn);
            }
        }
    }

    #[test]
    fn driving_through_one_gives_it_and_its_guards_give_chase() {
        let mut sim = Sim::new(4).pilot(Way::Straight, 12.0);
        let at = soil();
        sim.place(at, 0.0, 12.0);
        let place = at + Vec2::new(0.0, -26.0);
        put(&mut sim.app.world, Power::Tyres, 2, place, Vec2::from_angle(0.79).rotate(Vec2::Y), 1.0);
        let bus = sim.bus();
        sim.app.world.get_mut::<Vehicle>(bus).unwrap().wheels[1].tyres = [0.0; 2];
        sim.run(4.0, alone);
        assert_eq!((powers(&mut sim).tyres, sim.chase().taken), (3, 1));
        assert_eq!(sim.count(|e| matches!(e, Event::Took { kind: Power::Tyres, .. })), 1);
        assert_eq!(sim.app.world.get::<Vehicle>(bus).unwrap().flats(), 0, "mended");
        assert_eq!(sim.app.world.query::<&Prize>().iter().count(), 0);
        assert!(sim.app.world.query::<&Cop>().iter().all(|cop| !cop.guard && cop.job != Job::Park));
    }

    #[test]
    fn nitro_pushes_hard_while_it_lasts_and_no_longer() {
        let run = |boost: bool| {
            let mut sim = Sim::new(1);
            let (at, heading) = road();
            sim.place(at, heading, 14.0);
            powers(&mut sim).give(Power::Nitro, 1);
            let mut at_4 = 0.0;
            for n in 0..8 {
                sim.run(1.0, |world| {
                    alone(world);
                    for (at, body, mut vehicle) in world.query_filtered::<(&Transform, &RigidBody, &mut Vehicle), With<Bus>>().iter_mut() {
                        vehicle.input = crate::pilot::decide(Pilot { way: Way::Road, pace: 60.0 }, 0.0, at, body, None, 0.0);
                        vehicle.input.boost = boost;
                    }
                });
                if n == 3 {
                    at_4 = bus_at(&mut sim).1.length();
                }
            }
            (at_4, powers(&mut sim).nitro, powers(&mut sim).burning)
        };
        let (plain, kept, _) = run(false);
        let (quick, left, burning) = run(true);
        assert_eq!(kept, 4.5);
        assert!(quick > plain + 8.0, "{plain} without and {quick} with");
        assert!(left == 0.0 && !burning, "{left} left");
    }

    #[test]
    fn banded_tyres_stand_so_many_strips() {
        let mut sim = Sim::new(1).pilot(Way::Straight, 12.0);
        let at = soil();
        sim.place(at, 0.0, 12.0);
        powers(&mut sim).give(Power::Tyres, 1);
        for n in 1..=3 {
            let z = at.y - 14.0 * n as f32;
            let place = Vec3::new(at.x, land::height(at.x, z), z);
            sim.app.world.spawn((Transform::from_translation(place), Strip { guard: true, hits: police::KEPT, ..Strip::new(place, Vec3::X, Vec3::NEG_Z) }));
        }
        let bus = sim.bus();
        sim.run(3.0, alone);
        assert_eq!((powers(&mut sim).tyres, sim.app.world.get::<Vehicle>(bus).unwrap().flats()), (0, 0));
        sim.run(2.0, alone);
        assert_eq!(sim.count(|e| matches!(e, Event::Held { .. })), 2);
        assert_eq!(sim.app.world.get::<Vehicle>(bus).unwrap().flats(), 4, "the third takes the front two and one of each pair");
    }

    /// How a car parked across the bus's way is left, and the bus: how far it was moved, its
    /// health, how fast the bus is after and how whole.
    fn into_a_car(blade: bool) -> (f32, f32, f32, f32) {
        let mut sim = Sim::new(1).pilot(Way::Straight, 15.0);
        let at = soil();
        sim.place(at, 0.0, 15.0);
        if blade {
            powers(&mut sim).give(Power::Blade, 1);
        }
        let place = at + Vec2::new(0.6, -20.0);
        let car = sim.app.world.spawn((vehicle::bundle(&CRUISER, place, 1.5, 0.0), police::cop(1, hud::Kind::Car, Job::Park, 0)));
        let mut slowest = 99.0f32;
        sim.run(2.5, |world| {
            alone(world);
            slowest = slowest.min(world.query_filtered::<&RigidBody, With<Bus>>().iter().next().unwrap().linear_velocity.length());
        });
        let moved = flat(sim.app.world.get::<Transform>(car).unwrap().translation).distance(place);
        (moved, sim.app.world.get::<Cop>(car).unwrap().health, slowest, sim.chase().body)
    }

    #[test]
    fn the_blade_throws_a_car_aside_and_costs_the_bus_nothing() {
        let (moved, health, speed, body) = into_a_car(true);
        assert!(moved > 9.0 && health < 0.5, "moved {moved}, health {health}");
        assert!(speed > 13.0 && body == 1.0, "bus at {speed}, {body} whole");
        let (_, _, plain, harmed) = into_a_car(false);
        assert!(plain < speed - 1.0 && harmed < 1.0, "without it: {plain}, {harmed}");
    }

    #[test]
    fn a_ring_pays_for_the_prize_and_not_for_its_spikes_and_they_stay_sharp() {
        let mut sim = Sim::new(4).pilot(Way::Straight, 12.0);
        let at = soil();
        sim.place(at, 0.0, 12.0);
        put(&mut sim.app.world, Power::Nitro, 4, at + Vec2::new(0.0, -26.0), Vec2::from_angle(1.57).rotate(Vec2::Y), 1.0);
        let strips = |sim: &mut Sim| sim.app.world.query::<&Strip>().iter().count();
        assert_eq!(strips(&mut sim), 3);
        let mut paid = Vec::new();
        sim.run(4.0, |world| {
            alone(world);
            paid.extend(world.resource::<Chase>().pops.iter().filter(|pop| pop.0.starts_with("MISSED")).cloned());
        });
        assert_eq!(sim.chase().taken, 1);
        assert!(paid.is_empty() && strips(&mut sim) == 3, "{paid:?}");
        // Over one of them, and over it again.
        let bus = sim.bus();
        let strip = sim.app.world.query::<&Strip>().iter().next().unwrap().clone();
        for flats in [4, 6] {
            let from = flat(strip.at - strip.ahead * 14.0);
            let whole = sim.app.world.get::<Vehicle>(bus).unwrap().wheels.map(|wheel| wheel.tyres);
            let way = flat(strip.ahead);
            sim.place(from, way.x.atan2(-way.y), 12.0);
            for (wheel, tyres) in sim.app.world.get_mut::<Vehicle>(bus).unwrap().wheels.iter_mut().zip(whole) {
                wheel.tyres = tyres;
            }
            sim.run(2.5, alone);
            assert_eq!(sim.app.world.get::<Vehicle>(bus).unwrap().flats(), flats);
        }
    }

    #[test]
    fn nothing_works_on_its_side_or_when_it_is_over() {
        let mut sim = Sim::new(1);
        sim.place(soil(), 0.0, 10.0);
        let bus = sim.bus();
        {
            let at = sim.app.world.get_mut::<Transform>(bus).unwrap();
            at.translation.y += 1.0;
            at.rotation *= Quat::from_rotation_z(1.55);
        }
        for kind in Power::ALL {
            powers(&mut sim).give(kind, 4);
        }
        sim.run(12.0, |world| {
            alone(world);
            for mut vehicle in world.query_filtered::<&mut Vehicle, With<Bus>>().iter_mut() {
                vehicle.input.boost = true;
            }
        });
        assert_eq!(sim.chase().over, Some(hud::Ending::Rolled));
        let (left, score) = (powers(&mut sim).nitro, sim.chase().score);
        assert!(left > 6.0, "{left}");
        sim.run(3.0, |_| {});
        assert_eq!(sim.chase().score, score);
    }

    #[test]
    fn a_run_begun_again_has_no_prize_and_no_powers() {
        let mut sim = Sim::new(2).pilot(Way::Fields, 17.0);
        sim.run(30.0, |_| {});
        for kind in Power::ALL {
            powers(&mut sim).give(kind, 4);
        }
        crate::chase::begin(&mut sim.app.world, 3, 0, true);
        let world = &mut sim.app.world;
        assert_eq!(world.query::<&Prize>().iter().count() + world.query::<&Cop>().iter().count(), 0);
        assert_eq!(world.resource::<Chase>().powers, Powers::default());
    }

    #[test]
    fn there_is_a_most_of_each() {
        let mut powers = Powers::default();
        for _ in 0..9 {
            for kind in Power::ALL {
                powers.give(kind, 4);
            }
        }
        assert_eq!((powers.nitro, powers.tyres, powers.blade), (MOST_NITRO, MOST_TYRES, MOST_BLADE));
    }

    /// Whole chases by a driver who goes for every one. Over sixteen of each, one who went for
    /// them lasted as long as one who went for none, and any who had two or more a good while
    /// longer: they are worth what they cost.
    #[test]
    fn prizes_are_to_be_had_and_do_not_save_everyone() {
        let long = if cfg!(debug_assertions) { 100.0 } else { 420.0 };
        let had: Vec<(bool, u32)> = std::thread::scope(|scope| {
            let all: Vec<_> = [1, 3, 7, 9, 19, 23]
                .into_iter()
                .map(|seed| {
                    scope.spawn(move || {
                        let mut sim = Sim::new(seed).pilot(Way::Prizes, 20.0);
                        sim.run(long, |_| {});
                        let (stood, chase) = (sim.count(|e| matches!(e, Event::Stood)), sim.chase().clone());
                        println!("{seed}: {:.0} s, stage {}, {} of {stood} had, wrecked {}, {:?}, {:?}", chase.time, chase.stage, chase.taken, chase.wrecked, chase.over, chase.powers);
                        (chase.over.is_some(), chase.taken)
                    })
                })
                .collect();
            all.into_iter().map(|run| run.join().unwrap()).collect()
        });
        assert!(had.iter().map(|run| run.1).sum::<u32>() >= 2, "{had:?}");
        assert!(cfg!(debug_assertions) || had.iter().filter(|run| run.0).count() * 2 > had.len(), "hardly anybody was caught: {had:?}");
    }
}
