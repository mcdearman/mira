//! The Harrow County police: how they follow, ram, box in, lay spikes, and at last shoot.
//!
//! Each car drives by the same rules the bus does, with a pedal and a wheel and nothing more.
//! What a car is about is its [`Job`]; who does what next is settled for all of them together,
//! by [`dispatch`], so that they come one or two at a time and each is seen coming.

use std::collections::HashMap;

use mira::{
    glam::{Quat, Vec2, Vec3},
    physics::RigidBody,
    prelude::*,
};

use crate::{
    chase::{Bus, Chase, Event, Happened},
    hud,
    land::{self, Kind, Line},
    models,
    specs::{ARMOUR, CRUISER, PICKUP},
    vehicle::{self, lean, Input, Vehicle},
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Job {
    /// Keeps a place in the pack behind the bus, or round it when it is slow.
    Follow,
    /// Comes up to one back corner of the bus.
    LineUp,
    /// There: horn and high beams, and then it comes.
    Warn,
    Strike,
    BackOff,
    /// Stands beside a spike strip.
    Park,
}

/// A police car.
#[derive(Component, Clone, Debug)]
pub struct Cop {
    pub id: u32,
    pub kind: hud::Kind,
    pub job: Job,
    /// Seconds at the job.
    pub clock: f32,
    /// Which side of the bus it works: -1 left, 1 right.
    pub side: f32,
    /// Its place in the pack.
    pub place: usize,
    pub health: f32,
    /// Seconds since it was put out of the chase.
    pub wrecked: Option<f32>,
    /// Seconds until whoever is in it has their wits back.
    pub dazed: f32,
    /// Whether its ram has landed yet: the first touch of one is a blow, even leaning on the bus already.
    pub struck: bool,
    pub age: f32,
    stuck: f32,
    backing: f32,
    tipped: f32,
    pub gun: Option<Gun>,
    /// It keeps a prize, and stays by it until that is gone.
    pub guard: bool,
}

/// Whoever stands in an armoured truck's roof.
#[derive(Clone, Copy, Debug)]
pub struct Gun {
    /// Which way it points, in the world.
    pub way: Vec3,
    pub does: Aim,
    pub clock: f32,
    /// The wheel it is after, or the engine.
    pub after: Option<usize>,
    pub rounds: u32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Aim {
    Rest,
    /// The red line is on the bus.
    Line,
    Fire,
}

/// A strip of spikes across a road.
#[derive(Component, Clone, Debug)]
pub struct Strip {
    pub at: Vec3,
    /// Along the strip, and along the road the way the bus was coming.
    pub across: Vec3,
    pub ahead: Vec3,
    pub half: f32,
    pub age: f32,
    /// Seconds since the bus went by: then it is pulled in.
    pub passed: Option<f32>,
    pub hits: u32,
    /// It is round a prize, and stays until that is gone.
    pub guard: bool,
}

/// In a strip's hits: the bus went over it on banded tyres.
const HELD: u32 = 1 << 8;
/// And one that was round a prize, which nobody is paid for missing.
pub const KEPT: u32 = 1 << 9;

impl Strip {
    /// One across a road or anything else, for whoever comes along `ahead`.
    pub fn new(at: Vec3, across: Vec3, ahead: Vec3) -> Self {
        Self { at, across, ahead, half: 3.7, age: 0.0, passed: None, hits: 0, guard: false }
    }
}

/// What else a spike team puts out: whoever pulls the strip, and flares.
#[derive(Component, Clone, Copy, Debug)]
pub enum Post {
    Officer,
    Flare,
}

/// What stands on the land and would stop a car, a section at a time. A resource.
#[derive(Default)]
pub struct Solids(HashMap<(i32, i32), Vec<(Vec2, f32)>>);

impl Solids {
    pub fn about(&mut self, at: Vec2) -> impl Iterator<Item = (Vec2, f32)> + '_ {
        let (i, j) = land::section(at);
        if self.0.len() > 60 {
            self.0.clear();
        }
        // The section and its nearer neighbours.
        let part = land::within(at, (i, j));
        let (di, dj) = (if part.x > 0.5 { 1 } else { -1 }, if part.y > 0.5 { 1 } else { -1 });
        let cells = [(i, j), (i + di, j), (i, j + dj), (i + di, j + dj)];
        for (i, j) in cells {
            self.0.entry((i, j)).or_insert_with(|| {
                land::props(i, j)
                    .iter()
                    .filter_map(|prop| {
                        let radius = match prop.kind {
                            Kind::Tree(_) => 0.5,
                            Kind::Pole => 0.4,
                            Kind::Bale => 1.0,
                            Kind::Barn => 9.0,
                            Kind::Silo => 3.3,
                            Kind::House => 7.0,
                            Kind::Fence | Kind::Sign => return None,
                        };
                        Some((prop.at, radius))
                    })
                    .collect()
            });
        }
        let all = &self.0;
        cells.into_iter().flat_map(|cell| all[&cell].iter().copied())
    }
}

/// Places in the pack, from the middle of the bus: to its right, and back.
const PACK: [(f32, f32); 8] = [(-3.6, 15.0), (3.8, 18.0), (-8.5, 21.0), (9.0, 24.0), (0.5, 29.0), (-14.0, 27.0), (14.5, 31.0), (-5.0, 38.0)];
/// And round a bus that has slowed: ahead of it first.
const ROUND: [(f32, f32); 8] = [(-1.2, -9.6), (4.4, -4.6), (-4.4, -3.4), (1.0, 10.4), (4.6, 4.8), (-4.6, 5.4), (6.5, -11.0), (-6.0, 12.0)];

fn flat(v: Vec3) -> Vec2 {
    Vec2::new(v.x, v.z)
}

/// What every car knows of the bus.
#[derive(Clone, Copy)]
struct Quarry {
    at: Vec2,
    v: Vec2,
    ahead: Vec2,
    right: Vec2,
    speed: f32,
}

/// How fast a car comes across at the bus when it rams, in metres a second.
const SWERVE: f32 = 3.6;

/// Works out what each car's driver does with the pedals and the wheel.
#[allow(clippy::type_complexity)]
pub fn think(
    fixed: Res<FixedTime>,
    mut chase: ResMut<Chase>,
    mut solids: ResMut<Solids>,
    mut happened: ResMut<Happened>,
    bus: Query<(&Transform, &RigidBody, &Vehicle), (With<Bus>, Without<Cop>)>,
    strips: Query<&Strip>,
    mut cops: Query<(&Transform, &mut RigidBody, &mut Vehicle, &mut Cop)>,
) {
    let dt = fixed.timestep_secs();
    let Some((transform, body, driven)) = bus.iter().next() else { return };
    // Ten tonnes that mean to go: whoever is in the way is pushed, and does not dig in.
    let pushing = driven.input.throttle.abs() > 0.3 && driven.engine > 0.0;
    let ahead = flat(transform.forward()).normalize_or(Vec2::NEG_Y);
    let quarry = Quarry { at: flat(transform.translation), v: flat(body.linear_velocity), ahead, right: Vec2::new(-ahead.y, ahead.x), speed: flat(body.linear_velocity).dot(ahead) };
    let ended = chase.over.is_some();
    let others: Vec<(u32, Vec2)> = cops.iter_mut().map(|(t, _, _, cop)| (cop.id, flat(t.translation))).collect();

    for (transform, mut body, mut vehicle, mut cop) in &mut cops {
        cop.age += dt;
        cop.clock += dt;
        cop.dazed = (cop.dazed - dt).max(0.0);
        let leaning = lean(transform.rotation).abs();
        cop.tipped = if leaning > 1.0 { cop.tipped + dt } else { 0.0 };
        if let Some(since) = &mut cop.wrecked {
            *since += dt;
            vehicle.input = Input { throttle: 0.0, steer: vehicle.input.steer, handbrake: true, boost: false };
            continue;
        }
        let flats = vehicle.flats();
        if cop.health <= 0.0 || cop.tipped > 1.6 || flats >= 3 {
            cop.wrecked = Some(0.0);
            log::debug!("a {:?} is out: health {:.2}, on its side {:.1} s, {flats} flats, while it was to {:?}", cop.kind, cop.health, cop.tipped, cop.job);
            vehicle.engine = 0.0;
            happened.0.push(Event::Wrecked { at: transform.translation });
            if chase.on && !ended && cop.job != Job::Park {
                chase.wrecked += 1;
                chase.trouble += 5.0;
                chase.reward(if cop.kind == hud::Kind::Armour { "ARMOUR WRECKED" } else { "WRECKED" }, if cop.kind == hud::Kind::Armour { 1000.0 } else { 400.0 });
                let id = 10 + cop.id % 80;
                let line = chase.pick(&["IS OUT OF IT.", "IS DOWN. DRIVER'S FINE. DRIVER IS FURIOUS.", "NEEDS A TOW.", "HAS LOST A WHEEL. AND A DOOR."]);
                chase.say(format!("UNIT {id} {line}"));
            }
            continue;
        }
        if cop.job == Job::Park {
            vehicle.input = Input { handbrake: true, ..Default::default() };
            continue;
        }

        // A hand on the roof: left to themselves they keep their wheels down, and only a good shove
        // from the bus takes it away. A chase where the police fall over by themselves is no chase.
        if cop.dazed <= 0.0 && leaning < 1.2 {
            let along = transform.forward();
            let rolling = body.angular_velocity.dot(along);
            let hold = vehicle.spec.mass * vehicle.spec.width.powi(2);
            body.apply_torque(along * (-lean(transform.rotation) * 9.0 - rolling * 2.2) * hold);
        }

        let at = flat(transform.translation);
        let v = flat(body.linear_velocity);
        let nose = flat(transform.forward()).normalize_or(Vec2::NEG_Y);
        let side = Vec2::new(-nose.y, nose.x);
        let speed = v.dot(nose);
        let off = at - quarry.at;
        let (beside, behind) = (off.dot(quarry.right), -off.dot(quarry.ahead));
        let place = |right: f32, back: f32| quarry.at + quarry.right * right - quarry.ahead * back;

        // ---- What it is after, and how fast to be going when it gets there.
        let slow = quarry.speed < 6.5;
        let mut goal;
        let mut wants;
        match cop.job {
            Job::Follow | Job::BackOff | Job::Park => {
                let spots = if slow && cop.job == Job::Follow { &ROUND } else { &PACK };
                // The first few leave the way ahead of it open.
                let place_of = if chase.stage == 1 && slow { [3, 4, 5, 7][cop.place % 4] } else { cop.place % spots.len() };
                let (right, back) = spots[place_of];
                let back = back + if cop.job == Job::BackOff { 10.0 } else { 0.0 };
                goal = place(right, back) + quarry.v * 0.45;
                let short = (goal - at).dot(quarry.ahead);
                wants = quarry.speed.max(0.0) + (short * 0.42).clamp(-9.0, 15.0);
                if slow && cop.job == Job::Follow {
                    // Round the outside of the bus to get ahead of it, not through it.
                    let away = goal.distance(at);
                    if behind > -6.0 && back < 0.0 && beside.abs() < 5.5 {
                        goal = place(if beside >= 0.0 { 6.5 } else { -6.5 }, back - 3.0);
                    }
                    wants = (away * 0.75).min(17.0);
                    if away < 2.2 {
                        wants = 0.0;
                    }
                }
                if cop.job == Job::BackOff && cop.clock > 2.4 {
                    (cop.job, cop.clock) = (Job::Follow, 0.0);
                }
            }
            Job::LineUp | Job::Warn => {
                let wide = 2.3 + vehicle.spec.width * 0.5;
                goal = place(cop.side * wide, 5.6) + quarry.v * 0.35;
                let short = (goal - at).dot(quarry.ahead);
                wants = quarry.speed.max(0.0) + (short * 0.8).clamp(-9.0, 14.0);
                if cop.job == Job::Warn {
                    if cop.clock > 0.85 {
                        (cop.job, cop.clock, cop.struck) = (Job::Strike, 0.0, false);
                    }
                } else if (beside * cop.side - wide).abs() < 2.4 && (behind - 6.0).abs() < 2.6 && (v - quarry.v).length() < 4.5 {
                    (cop.job, cop.clock) = (Job::Warn, 0.0);
                    happened.0.push(Event::Warned { at: transform.translation });
                } else if cop.clock > 9.0 || slow {
                    (cop.job, cop.clock) = (Job::Follow, 0.0);
                }
            }
            Job::Strike => {
                // Into the back wheel, to swing the back round. The tyres alone would be too slow
                // about it for a driver who has said it is coming.
                if !cop.struck && cop.clock < 1.2 && vehicle.wheels.iter().any(|wheel| wheel.touching) {
                    let across = -quarry.right * cop.side;
                    let short = (SWERVE - (v - quarry.v).dot(across)).max(0.0);
                    let across = across * short * (dt * 7.0).min(1.0);
                    body.linear_velocity += Vec3::new(across.x, 0.0, across.y);
                }
                goal = place(-cop.side * 3.6, 2.5) + quarry.v * 0.45;
                wants = quarry.speed + ((behind - 4.8) * 1.6).clamp(-5.0, 5.0);
                if cop.clock > 2.4 || beside * cop.side < 0.6 {
                    (cop.job, cop.clock) = (Job::BackOff, 0.0);
                }
            }
        }
        if ended {
            // It is over: they pull up round it.
            let (right, back) = ROUND[cop.place % ROUND.len()];
            goal = place(right * 1.5, back * 1.2);
            wants = if goal.distance(at) < 6.0 { 0.0 } else { (goal.distance(at) * 0.5).min(12.0) };
        }

        // ---- Round whatever is in the way.
        let striking = cop.job == Job::Strike;
        let reach = (speed.max(0.0) * 1.5).clamp(9.0, 42.0);
        let mut shy = 0.0f32;
        let mut hurry = 1.0f32;
        let mut dodge = |place: Vec2, room: f32, weight: f32| {
            let to = place - at;
            let (on, aside) = (to.dot(nose), to.dot(side));
            if on < -1.0 || on > reach || aside.abs() > room {
                return;
            }
            let near = 1.0 - (on.max(0.0) / reach);
            shy -= if aside >= 0.0 { 1.0 } else { -1.0 } * (1.0 - aside.abs() / room) * near * weight;
        };
        let half = vehicle.spec.width * 0.5;
        for (place, radius) in solids.about(at) {
            if place.distance_squared(at) < 2400.0 {
                dodge(place, radius + half + 1.3, 2.6);
            }
        }
        for (id, place) in &others {
            if *id != cop.id {
                dodge(*place, half + 2.4, 0.9);
                let to = *place - at;
                // Nose to tail: ease off.
                if to.dot(nose) > 0.0 && to.dot(nose) < 7.5 && to.dot(side).abs() < 1.9 && !striking {
                    hurry = 0.75;
                }
            }
        }
        for strip in &strips {
            if strip.age > 0.0 && at.distance(flat(strip.at)) < 60.0 {
                let to = flat(strip.at) - at;
                if to.dot(nose) > 0.0 {
                    let clear = if to.dot(side) > 0.0 { -1.0 } else { 1.0 };
                    goal += side * clear * 7.0;
                }
            }
        }
        if matches!(cop.job, Job::LineUp | Job::Warn) {
            // Out from behind it, to the side it has picked.
            if behind > 0.0 && beside * cop.side < half + 1.6 {
                shy += cop.side * nose.dot(quarry.ahead).signum() * 0.22;
            }
        } else if !striking {
            // The bus itself, by its length.
            for back in [-3.5, 0.0, 3.5] {
                dodge(place(0.0, back), half + 2.0, 0.8);
            }
        }
        if !slow && !ended && !striking && nose.dot(quarry.ahead) > 0.3 {
            // In its place already, or near: look up the road, not at the place itself, and mind
            // how fast it is closing sideways, or it weaves from one side to the other.
            goal += quarry.ahead * (speed * 0.8).max(6.0) - quarry.right * (v - quarry.v).dot(quarry.right) * 0.9;
        }

        // ---- The wheel and the pedal.
        let to = goal - at;
        let angle = to.dot(side).atan2(to.dot(nose));
        let mut steer = (angle * 2.6 + shy * 1.6).clamp(-1.0, 1.0);
        // No further round than the tyres will take: these are trained drivers.
        let spec = vehicle.spec;
        let quick = speed.abs().max(4.0);
        let full = spec.lock / (1.0 + (quick / 14.0).powi(2));
        let takes = (spec.axles[1].z - spec.axles[0].z) * 6.2 / (quick * quick) * if spec.mass > 6000.0 { 1.0 } else { 1.7 } * if cop.job == Job::Strike { 1.35 } else { 1.0 };
        let most = (takes / full).min(1.0);
        steer = steer.clamp(-most, most);
        let turning = angle.abs().min(1.5);
        wants *= hurry * (1.0 - 0.5 * turning);
        wants = wants.max(if to.length() > 25.0 { 7.0 } else { 0.0 });
        let far = off.length();
        vehicle.might = 1.0 + ((far - 55.0) / 90.0).clamp(0.0, 0.9);
        vehicle.most = if vehicle.spec.mass > 6000.0 { 37.0 } else { 47.0 };
        let mut throttle = ((wants - speed) * 0.45).clamp(-1.0, 1.0);
        if wants < 0.5 && speed.abs() < 0.8 {
            throttle = 0.0;
        }
        // Against something, or in a ditch: back out, the wheel the other way.
        cop.stuck = if speed.abs() < 0.9 && throttle > 0.4 { cop.stuck + dt } else { 0.0 };
        if cop.stuck > 1.3 {
            (cop.stuck, cop.backing) = (0.0, 1.4);
        }
        if cop.backing > 0.0 {
            cop.backing -= dt;
            throttle = -0.9;
            steer = -steer;
        }
        if cop.dazed > 0.0 {
            throttle = throttle.min(0.2);
            steer *= 0.4;
        }
        vehicle.input = Input { throttle, steer, handbrake: wants < 0.5 && speed.abs() < 0.8 && !(pushing && off.length() < 11.0), boost: false };
    }
}

/// How many cars are wanted, of which kind, by how bad it has got.
fn wanted(chase: &Chase) -> (usize, usize) {
    let late = (chase.trouble - 190.0).max(0.0);
    match chase.stage {
        1 => (if chase.time < 16.0 { 2 } else { 3 }, 0),
        2 => (5, 0),
        3 => (6, 0),
        _ => (6, (1 + (late / 55.0) as usize).min(3)),
    }
}

/// Sends cars, gives out the ramming, has spikes laid, and lets go of what is left behind.
#[allow(clippy::type_complexity, clippy::too_many_arguments)]
pub fn dispatch(
    fixed: Res<FixedTime>,
    mut commands: Commands,
    mut chase: ResMut<Chase>,
    mut solids: ResMut<Solids>,
    mut happened: ResMut<Happened>,
    bus: Query<(&Transform, &RigidBody), With<Bus>>,
    mut cops: Query<(Entity, &Transform, &mut Cop)>,
    strips: Query<(Entity, &Strip)>,
    posts: Query<(Entity, &Transform), With<Post>>,
) {
    let dt = fixed.timestep_secs();
    let Some((transform, body)) = bus.iter().next() else { return };
    let at = transform.translation;
    let v = flat(body.linear_velocity);
    let (ahead, right) = (flat(transform.forward()).normalize_or(Vec2::NEG_Y), flat(transform.right()).normalize_or(Vec2::X));

    // ---- Those left behind.
    let mut counted = (0, 0);
    let mut held = [false; 8];
    let mut ramming = 0;
    for (entity, place, cop) in &mut cops {
        let far = place.translation.distance(at);
        let gone = match (cop.wrecked, cop.job) {
            (Some(since), _) => far > if cop.guard { 440.0 } else { 230.0 } || since > 45.0 && far > 90.0,
            _ if cop.guard => far > 440.0,
            (None, Job::Park) => far > 170.0 && cop.age > 14.0,
            _ => far > 420.0 && cop.age > 6.0,
        };
        if gone {
            commands.add(move |world: &mut World| {
                mira::transform::despawn_recursive(world, entity);
            });
            continue;
        }
        if cop.wrecked.is_none() && cop.job != Job::Park {
            if cop.kind == hud::Kind::Armour { counted.1 += 1 } else { counted.0 += 1 }
            held[cop.place % 8] = true;
            ramming += matches!(cop.job, Job::LineUp | Job::Warn | Job::Strike) as i32;
        }
    }
    for (entity, place) in &posts {
        if place.translation.distance(at) > 450.0 {
            commands.add(move |world: &mut World| {
                mira::transform::despawn_recursive(world, entity);
            });
        }
    }
    for (entity, strip) in &strips {
        if strip.passed.is_some_and(|since| since > 1.1) || !strip.guard && strip.age > 40.0 || strip.at.distance(at) > 450.0 {
            commands.add(move |world: &mut World| {
                mira::transform::despawn_recursive(world, entity);
            });
        }
    }
    if !chase.on || chase.over.is_some() {
        return;
    }
    let chase = &mut *chase;

    // Places nearer the bus are taken up by whoever is further back.
    if let Some(free) = held.iter().position(|taken| !taken) {
        let last = cops.iter_mut().filter(|(_, _, cop)| cop.wrecked.is_none() && cop.job == Job::Follow && cop.place > free).max_by_key(|(_, _, cop)| cop.place);
        if let Some((_, _, mut cop)) = last {
            cop.place = free;
        }
    }

    // ---- More cars.
    chase.car_in -= dt;
    let want = wanted(chase);
    let armoured = counted.1 < want.1;
    if chase.car_in <= 0.0 && (counted.0 < want.0 || armoured) {
        chase.car_in = 0.4;
        // From behind and to one side, far enough off to be only dust; the first are closer.
        let first = chase.given < 2;
        let turn = (chase.random() - 0.5) * 1.7;
        let away = if first { 60.0 } else { 190.0 + 40.0 * chase.random() };
        let out = -ahead * turn.cos() + right * turn.sin();
        let place = flat(at) + out * away;
        let clear = solids.about(place).all(|(p, r)| p.distance(place) > r + 5.0);
        let crowd = cops.iter_mut().any(|(_, t, _)| flat(t.translation).distance(place) < 9.0);
        if clear && !crowd {
            chase.car_in = if first { 1.2 } else { 2.6 };
            chase.given += 1;
            let kind = if armoured { hud::Kind::Armour } else if chase.stage >= 2 && chase.random() < 0.3 { hud::Kind::Truck } else { hud::Kind::Car };
            let spec = match kind {
                hud::Kind::Armour => &ARMOUR,
                hud::Kind::Truck => &PICKUP,
                hud::Kind::Car => &CRUISER,
            };
            let to = flat(at) + v * 2.0 - place;
            let cop = cop(chase.given, kind, Job::Follow, held.iter().position(|taken| !taken).unwrap_or(7));
            commands.spawn((vehicle::bundle(spec, place, to.x.atan2(-to.y), v.length() + 7.0), cop));
            match kind {
                hud::Kind::Armour => chase.say("SWAT IS ROLLING. EVERYONE ELSE, GIVE THEM ROOM."),
                _ if chase.given == 1 => chase.say("ALL UNITS: STOLEN SCHOOL BUS. YES. A SCHOOL BUS."),
                _ if chase.given == 3 => chase.say("IT HAS A FLAG ON IT. A BIG ONE."),
                _ => {}
            }
        }
    }

    // ---- Ramming.
    chase.ram_in -= dt;
    let most = if chase.stage >= 3 { 2 } else { 1 };
    if chase.ram_in <= 0.0 && ramming < most && v.length() > 7.5 {
        let next = cops
            .iter_mut()
            .filter(|(_, place, cop)| cop.wrecked.is_none() && cop.job == Job::Follow && cop.dazed <= 0.0 && place.translation.distance(at) < 48.0)
            .min_by(|a, b| a.1.translation.distance(at).total_cmp(&b.1.translation.distance(at)));
        if let Some((_, place, mut cop)) = next {
            let off = flat(place.translation - at).dot(right);
            cop.side = if off.abs() < 1.5 { if chase.random() < 0.5 { -1.0 } else { 1.0 } } else { off.signum() };
            (cop.job, cop.clock) = (Job::LineUp, 0.0);
            chase.ram_in = [12.0, 7.5, 6.0, 5.0][chase.stage as usize - 1] * (0.8 + 0.4 * chase.random());
            if chase.random() < 0.4 {
                let id = 10 + cop.id % 80;
                let line = chase.pick(&["GOING IN.", "HAS THE BACK CORNER.", "MOVING UP. HOLD ON.", "PUTTING IT ROUND."]);
                chase.say(format!("UNIT {id} {line}"));
            }
        }
    }

    // ---- Spikes: only on a road, and only one that is being driven along.
    chase.strip_in -= dt;
    if chase.stage >= 2 && chase.strip_in <= 0.0 && chase.on_road > 3.0 && strips.iter().all(|(_, strip)| strip.hits & KEPT != 0) && v.length() > 9.0 {
        chase.strip_in = 1.0;
        if let Some(line) = land::nearest_road(flat(at)).map(|near| near.line) {
            let way = if line.toward(line.along(flat(at))).dot(v) > 0.0 { 1.0 } else { -1.0 };
            let along = line.along(flat(at)) + way * (v.length() * 6.0 + 55.0).clamp(120.0, 250.0);
            let place = line.at(along);
            // Not on top of what is kept there already.
            let room = strips.iter().all(|(_, strip)| flat(strip.at).distance(place) > 70.0);
            if room && lay(&mut commands, chase, line, along, way) {
                chase.strip_in = if chase.stage >= 3 { 9.0 } else { 17.0 };
                happened.0.push(Event::Laid);
                let line = chase.pick(&["SPIKES ARE DOWN AHEAD OF IT.", "STRIP'S OUT. STAND CLEAR.", "WE'RE SET UP ON THE ROAD."]);
                chase.say(line);
            }
        }
    }
}

pub fn cop(id: u32, kind: hud::Kind, job: Job, place: usize) -> Cop {
    let gun = (kind == hud::Kind::Armour).then_some(Gun { way: Vec3::NEG_Z, does: Aim::Rest, clock: 0.0, after: None, rounds: 0 });
    Cop { id, kind, job, clock: 0.0, side: 1.0, place, health: if kind == hud::Kind::Armour { 2.2 } else { 1.0 }, wrecked: None, dazed: 0.0, struck: false, age: 0.0, stuck: 0.0, backing: 0.0, tipped: 0.0, gun, guard: false }
}

/// Whether another road comes within `near` of a place on this one.
pub fn crossing(place: Vec2, line: Line, near: f32) -> bool {
    let (i, j) = land::section(place);
    [land::north(i), land::north(i + 1), land::east(j), land::east(j + 1)].iter().any(|other| *other != line && other.off(place).abs() < near)
}

/// Lays a strip across a road, with a car, someone to pull it and flares to say so. There is
/// always a way past on one side for whoever is quick, or slow, enough.
fn lay(commands: &mut Commands, chase: &mut Chase, line: Line, along: f32, way: f32) -> bool {
    let place = line.at(along);
    let spot = land::spot(place.x, place.y);
    // On road, and not in a crossing.
    if !spot.road.is_some_and(|near| near.line == line && near.off.abs() < 1.0) {
        return false;
    }
    if crossing(place, line, 22.0) {
        return false;
    }
    let ahead = line.toward(along) * way;
    let across = Vec2::new(-ahead.y, ahead.x);
    let covered = if chase.random() < 0.5 { -1.0 } else { 1.0 };
    let on = |p: Vec2| Vec3::new(p.x, land::height(p.x, p.y), p.y);
    let turn = Quat::from_rotation_y(-(ahead.x.atan2(-ahead.y)));
    let middle = place + across * covered * 2.1;
    let deep = |v: Vec2| Vec3::new(v.x, 0.0, v.y);
    commands.spawn((Transform::from_translation(on(middle) + Vec3::Y * 0.02).with_rotation(turn), Strip::new(on(middle), deep(across), deep(ahead))));
    let officer = place + across * covered * 7.2 - ahead * 0.5;
    commands.spawn((Transform::from_translation(on(officer)).with_rotation(turn * Quat::from_rotation_y(std::f32::consts::PI)), Post::Officer));
    for n in 0..4 {
        let at = place + across * covered * (4.6 - n as f32 * 0.9) - ahead * (14.0 + n as f32 * 9.0);
        commands.spawn((Transform::from_translation(on(at)).with_rotation(turn * Quat::from_rotation_y(n as f32)), Post::Flare));
    }
    chase.given += 1;
    let car = place + across * covered * 5.4 + ahead * 7.0;
    let heading = ahead.x.atan2(-ahead.y) + covered * 0.7;
    commands.spawn((vehicle::bundle(&CRUISER, car, heading, 0.0), cop(chase.given, hud::Kind::Car, Job::Park, 0)));
    true
}

/// Tyres and strips.
pub fn spikes(fixed: Res<FixedTime>, mut chase: ResMut<Chase>, mut happened: ResMut<Happened>, mut strips: Query<&mut Strip>, mut vehicles: Query<(Entity, &RigidBody, &mut Vehicle, Option<&Bus>)>) {
    let dt = fixed.timestep_secs();
    for mut strip in &mut strips {
        strip.age += dt;
        if let Some(since) = &mut strip.passed {
            *since += dt;
            if *since > 0.7 {
                continue;
            }
        }
        for (entity, body, mut vehicle, bus) in &mut vehicles {
            let mut clear = bus.is_some();
            for n in 0..4 {
                let twin = vehicle.spec.axles[n / 2].twin;
                let wheel = &mut vehicle.wheels[n];
                let off = wheel.at - strip.at;
                let (on, aside) = (off.dot(strip.ahead), off.dot(strip.across));
                clear &= on > 0.5;
                // Between this step and the last it went over.
                let step = body.linear_velocity.dot(strip.ahead) * dt;
                if !wheel.touching || aside.abs() > strip.half + 0.1 || on.abs() > 0.18 + step.abs() {
                    continue;
                }
                if bus.is_some() && (strip.hits & HELD != 0 || chase.powers.tyres > 0 && chase.on && chase.over.is_none()) {
                    // One set of bands for the whole strip, and not a tyre.
                    if strip.hits & HELD == 0 {
                        strip.hits |= HELD;
                        chase.powers.tyres -= 1;
                        chase.reward("TYRES HELD", 150.0);
                        happened.0.push(Event::Held { at: wheel.at });
                    }
                    continue;
                }
                // The bus's own are told from everyone else's.
                let hit = 1 << (n + if bus.is_some() { 0 } else { 4 });
                let tyre = if twin && wheel.tyres[0] <= 0.0 { 1 } else { 0 };
                // The second of a pair goes with the next strip, not the same one.
                if wheel.tyres[tyre] > 0.0 && (tyre == 0 || strip.hits & hit == 0) {
                    wheel.tyres[tyre] = 0.0;
                    strip.hits |= hit;
                    happened.0.push(Event::Burst { who: entity, at: wheel.at });
                    if bus.is_some() {
                        chase.hurt = 0.7;
                    }
                }
            }
            if bus.is_some() && strip.hits & KEPT != 0 {
                // It lies there for as long as it may be come back to, and is as sharp each time.
                let past = vehicle.wheels.map(|wheel| (wheel.at - strip.at).dot(strip.ahead));
                if past.iter().all(|on| *on > 2.0) || past.iter().all(|on| *on < -2.0) {
                    strip.hits &= !(15 | HELD);
                }
                continue;
            }
            if clear && strip.passed.is_none() && (vehicle.wheels[0].at - strip.at).length() < 40.0 {
                strip.passed = Some(0.0);
                if strip.hits & (15 | HELD) == 0 && chase.on && chase.over.is_none() {
                    chase.reward("MISSED THE SPIKES", 250.0);
                }
            }
        }
    }
}

/// Whoever stands on the ground gets out of the way in good time.
#[allow(clippy::type_complexity)]
pub fn leap(fixed: Res<FixedTime>, vehicles: Query<(&Transform, &RigidBody), (With<Vehicle>, Without<Post>)>, mut posts: Query<(&mut Transform, &Post), Without<Vehicle>>) {
    let dt = fixed.timestep_secs();
    for (mut at, post) in &mut posts {
        if !matches!(post, Post::Officer) {
            continue;
        }
        let here = flat(at.translation);
        for (from, body) in &vehicles {
            let v = flat(body.linear_velocity);
            let to = here - flat(from.translation);
            let soon = to.dot(v) / v.length_squared().max(1.0);
            if v.length() < 3.0 || to.length() > 45.0 || !(-0.4..1.5).contains(&soon) {
                continue;
            }
            // How far to the side of where it is going: out to where even a long bus has room.
            let side = Vec2::new(-v.y, v.x).normalize_or(Vec2::X);
            let off = to.dot(side);
            if off.abs() < 5.0 {
                let to = here + side * if off < 0.0 { -1.0 } else { 1.0 } * 7.5 * dt;
                at.translation = Vec3::new(to.x, land::height(to.x, to.y), to.y);
            }
        }
    }
}

/// How far a gun carries, and how long its line is on the bus before it fires.
pub const RANGE: f32 = 85.0;
pub const LINE: f32 = 1.15;
const ROUNDS: u32 = 7;

/// The guns: they rest, put a red line on the bus, and fire a burst where the line was.
#[allow(clippy::type_complexity)]
pub fn shoot(fixed: Res<FixedTime>, mut chase: ResMut<Chase>, mut happened: ResMut<Happened>, mut bus: Query<(Entity, &Transform, &RigidBody, &mut Vehicle), (With<Bus>, Without<Cop>)>, mut cops: Query<(&Transform, &mut Cop)>) {
    let dt = fixed.timestep_secs();
    let Some((who, at, body, mut bus)) = bus.iter_mut().next() else { return };
    let ended = chase.over.is_some() || !chase.on;
    for (transform, mut cop) in &mut cops {
        let out = cop.wrecked.is_some();
        let Some(mut gun) = cop.gun else { continue };
        let from = transform.translation + transform.rotation * (models::TURRET_AT - Vec3::Y * ARMOUR.weight_at);
        let away = from.distance(at.translation);
        gun.clock += dt;
        // Where it aims: a wheel on the near side, or the engine.
        let point = match gun.after {
            Some(n) => at.translation + at.rotation * bus.hub(n).1,
            None => at.translation + at.rotation * Vec3::new(0.0, 0.1, bus.spec.front + 1.1),
        };
        let to = (point - from).normalize_or(Vec3::NEG_Z);
        // It is swung round no faster than someone can.
        let quick = if gun.does == Aim::Rest { 1.6 } else { 5.0 };
        gun.way = (gun.way + (to - gun.way) * (dt * quick).min(1.0)).normalize_or(to);
        let on = gun.way.dot(to) > 0.996;
        if out || ended || away > RANGE * 1.2 {
            (gun.does, gun.clock) = (Aim::Rest, 0.0);
            cop.gun = Some(gun);
            continue;
        }
        match gun.does {
            Aim::Rest => {
                if gun.clock > 2.6 && away < RANGE && transform.rotation.mul_vec3(Vec3::Y).y > 0.8 {
                    let side = (at.rotation.inverse() * (from - at.translation)).x;
                    let near = if side < 0.0 { 0 } else { 1 };
                    let pick = chase.random();
                    gun.after = if pick < 0.42 { Some(2 + near) } else if pick < 0.75 { Some(near) } else { None };
                    (gun.does, gun.clock) = (Aim::Line, 0.0);
                }
            }
            Aim::Line => {
                if gun.clock > LINE && on {
                    (gun.does, gun.clock, gun.rounds) = (Aim::Fire, 0.0, 0);
                }
            }
            Aim::Fire => {
                if gun.clock > 0.105 {
                    gun.clock = 0.0;
                    gun.rounds += 1;
                    // Dust behind the bus, and its own jolting, throw the aim off.
                    let dusty = bus.wheels[2].ground.feel().dust * (body.linear_velocity.length() / 16.0).min(1.0);
                    let spread = 0.006 + 0.011 * dusty + away * 0.00006;
                    let mut aside = || (chase.random() - 0.5) * 2.0 * spread;
                    let way = (gun.way + Vec3::new(aside(), aside(), aside())).normalize();
                    let muzzle = from + Quat::from_rotation_arc(Vec3::NEG_Z, gun.way) * (models::MUZZLE - Vec3::Y * 0.0);
                    let hit = strike(at, bus.spec, muzzle, way);
                    let far = hit.unwrap_or_else(|| ((muzzle.y - land::height(muzzle.x, muzzle.z)) / (-way.y).max(0.012)).min(170.0));
                    let end = muzzle + way * far;
                    happened.0.push(Event::Round { from: muzzle, to: end, hit: hit.is_some() });
                    if hit.is_some() {
                        wound((who, &mut bus), &mut chase, &mut happened, at, end, gun.after);
                    }
                    if gun.rounds >= ROUNDS {
                        (gun.does, gun.clock) = (Aim::Rest, 0.0);
                    }
                }
            }
        }
        cop.gun = Some(gun);
    }
}

/// How far along a shot meets the bus, if it does. Wheels stand out below the body, so the box
/// goes down to the ground.
fn strike(at: &Transform, spec: &crate::specs::Spec, from: Vec3, way: Vec3) -> Option<f32> {
    let turn = at.rotation.inverse();
    let (o, d) = (turn * (from - at.translation), turn * way);
    let low = Vec3::new(-spec.width * 0.5, 0.08 - spec.weight_at, spec.front);
    let high = Vec3::new(spec.width * 0.5, spec.height - spec.weight_at, spec.back);
    let (a, b) = ((low - o) / d, (high - o) / d);
    let (enter, leave) = (a.min(b).max_element(), a.max(b).min_element());
    (enter > 0.0 && enter < leave).then_some(enter)
}

/// What one round does: to a tyre, if that was aimed at and it came near; else to the engine
/// or to the bodywork.
fn wound((who, bus): (Entity, &mut Vehicle), chase: &mut Chase, happened: &mut Happened, at: &Transform, end: Vec3, after: Option<usize>) {
    chase.hurt = chase.hurt.max(0.35);
    chase.body = (chase.body - 0.006).max(0.0);
    let place = at.rotation.inverse() * (end - at.translation);
    for n in 0..4 {
        let (axle, hub) = bus.hub(n);
        let twin = bus.spec.axles[axle].twin;
        let off = place - hub;
        if after == Some(n) && Vec2::new(off.y, off.z).length() < bus.spec.wheel_radius + 0.18 {
            let wheel = &mut bus.wheels[n];
            let tyre = if twin && wheel.tyres[0] <= 0.0 { 1 } else { 0 };
            if wheel.tyres[tyre] > 0.0 {
                wheel.tyres[tyre] -= if chase.powers.tyres > 0 { 0.1 } else { 0.3 };
                if wheel.tyres[tyre] <= 0.0 {
                    wheel.tyres[tyre] = 0.0;
                    happened.0.push(Event::Burst { who, at: end });
                }
            }
            return;
        }
    }
    if place.z < bus.spec.front + 2.3 {
        bus.engine = (bus.engine - 0.035).max(0.0);
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::{
        chase::{self, Event},
        pilot::{Pilot, Way},
        specs::BUS,
        vehicle::tests::{road, run, soil},
    };
    use mira::{physics::PhysicsPlugin, time::TimePlugin, transform::TransformPlugin};

    /// A whole chase with no window, all that happens in it kept.
    pub struct Sim {
        pub app: App,
        pub told: Vec<(f32, Event)>,
    }

    impl Sim {
        pub fn new(seed: u32) -> Self {
            let mut app = App::new();
            app.add_plugins(TimePlugin).add_plugins(TransformPlugin).insert_resource(FixedTime::from_hz(vehicle::STEPS));
            app.add_plugins(chase::before).add_plugins(PhysicsPlugin).add_plugins(chase::after);
            app.add_systems(Stage::PreUpdate, crate::pilot::drive);
            app.world.resource_mut::<Time>().set_fixed_step(Some(std::time::Duration::from_secs_f64(1.0 / 60.0)));
            chase::begin(&mut app.world, seed, 0, true);
            Self { app, told: Vec::new() }
        }

        pub fn pilot(mut self, way: Way, pace: f32) -> Self {
            self.app.insert_resource(Pilot { way, pace });
            self
        }

        pub fn place(&mut self, at: Vec2, heading: f32, speed: f32) {
            let bus = self.bus();
            let whole = vehicle::bundle(&BUS, at, heading, speed);
            self.app.world.insert(bus, whole);
        }

        pub fn chase(&mut self) -> &mut Chase {
            self.app.world.resource_mut::<Chase>()
        }

        pub fn bus(&mut self) -> Entity {
            self.app.world.query_filtered::<Entity, With<Bus>>().iter().next().unwrap()
        }

        pub fn run(&mut self, seconds: f32, mut each: impl FnMut(&mut World)) {
            let told = &mut self.told;
            run(&mut self.app, seconds, |world, _| {
                each(world);
                let now = world.resource::<Chase>().time;
                told.extend(world.resource_mut::<Happened>().0.drain(..).map(|event| (now, event)));
            });
        }

        pub fn count(&self, which: impl Fn(&Event) -> bool) -> usize {
            self.told.iter().filter(|(_, event)| which(event)).count()
        }
    }

    /// Someone at the keys, not a pilot who feels the bus go: W is held, the wheel is hard over
    /// or straight, what they see is a fifth of a second old, and a blow is met with a swerve.
    #[derive(Default)]
    pub struct Hands {
        next: f32,
        keys: Input,
        swerve: f32,
        away: f32,
        still: f32,
        back: f32,
    }

    impl Hands {
        /// What is pressed now. `way` is where they mean to go.
        pub fn press(&mut self, world: &mut World, way: Way) {
            let dt = 1.0 / 60.0;
            let time = world.resource::<Chase>().time;
            let hurt = world.resource::<Chase>().hurt;
            let bus = world.query_filtered::<Entity, With<Bus>>().iter().next().unwrap();
            let (at, body) = (*world.get::<Transform>(bus).unwrap(), world.get::<RigidBody>(bus).unwrap().clone());
            let speed = body.linear_velocity.length();
            self.next -= dt;
            self.swerve -= dt;
            self.still = if speed < 1.5 { self.still + dt } else { 0.0 };
            self.back -= dt;
            if self.still > 1.6 {
                (self.still, self.back) = (0.0, 1.8);
            }
            if hurt > 0.35 && self.swerve <= -1.5 {
                // Away from whoever is nearest.
                let near = world.query::<(&Transform, &Cop)>().iter().map(|(t, _)| t.translation - at.translation).min_by(|a, b| a.length().total_cmp(&b.length()));
                self.away = near.map_or(1.0, |to| -to.dot(at.right()).signum());
                self.swerve = 0.7;
            }
            if self.next <= 0.0 {
                self.next = 0.2;
                let flat = at.with_rotation(Quat::from_rotation_y(-vehicle::heading(at.rotation)));
                let mut calm = body.clone();
                calm.angular_velocity = Vec3::ZERO;
                let means = crate::pilot::decide(Pilot { way, pace: 60.0 }, time, &flat, &calm, None, 0.0).steer;
                self.keys = Input { throttle: 1.0, steer: if means.abs() > 0.3 { means.signum() } else { 0.0 }, ..Default::default() };
            }
            let mut keys = self.keys;
            if self.swerve > 0.0 {
                keys.steer = self.away;
            }
            if self.back > 0.0 {
                (keys.throttle, keys.steer) = (-1.0, -keys.steer);
            }
            world.get_mut::<Vehicle>(bus).unwrap().input = keys;
            // It takes them a moment to see that it is down, or that it is not going anywhere.
            let chase = world.resource_mut::<Chase>();
            chase.heave.asked = std::env::var("NOHEAVE").is_err() && (chase.rolled > 0.15 || chase.boxed > 0.2);
        }
    }

    /// Not a test: how runs end for someone at the keys, over many chases.
    /// `cargo test --release -p field_trip -- --ignored --nocapture how_people_fare`
    #[test]
    #[ignore]
    fn how_people_fare() {
        let seeds: u32 = std::env::var("SEEDS").ok().and_then(|n| n.parse().ok()).unwrap_or(24);
        for (name, way) in [("fields", Way::Fields), ("roads", Way::Road)] {
            let all: Vec<(Chase, usize, usize)> = std::thread::scope(|scope| {
                let some: Vec<_> = (0..4).map(|part| scope.spawn(move || (0..seeds).filter(|n| n % 4 == part).map(|n| {
                    let mut sim = Sim::new(n * 2 + 1);
                    let mut hands = Hands::default();
                    sim.run(300.0, |world| if world.resource::<Chase>().over.is_none() { hands.press(world, way) });
                    let (up, out) = (sim.count(|e| matches!(e, Event::Heaved { up: true, .. })), sim.count(|e| matches!(e, Event::Heaved { up: false, .. })));
                    (sim.chase().clone(), up, out)
                }).collect::<Vec<_>>())).collect();
                some.into_iter().flat_map(|part| part.join().unwrap()).collect()
            });
            let mut times: Vec<f32> = all.iter().map(|run| run.0.time).collect();
            times.sort_by(f32::total_cmp);
            let ended = |which: Option<hud::Ending>| all.iter().filter(|run| run.0.over == which).count();
            let mean = |of: fn(&(Chase, usize, usize)) -> f32| all.iter().map(of).sum::<f32>() / all.len() as f32;
            println!("{name}: rolled back up {:.1} times and out {:.1} times a run, {:.0} points, {:.0} m", mean(|r| r.1 as f32), mean(|r| r.2 as f32), mean(|r| r.0.score), mean(|r| r.0.distance));
            println!("{name}: mean {:.0} s, middle {:.0} s, from {:.0} to {:.0}; rolled {}, boxed in {}, engine out {}, still going {}", times.iter().sum::<f32>() / times.len() as f32, times[times.len() / 2], times[0], times[times.len() - 1], ended(Some(hud::Ending::Rolled)), ended(Some(hud::Ending::BoxedIn)), ended(Some(hud::Ending::EngineOut)), ended(None));
            println!("  {}", all.iter().map(|(chase, ..)| format!("{:.0}{}", chase.time, match chase.over { Some(hud::Ending::Rolled) => "R", Some(hud::Ending::BoxedIn) => "B", Some(_) => "E", None => "-" })).collect::<Vec<_>>().join(" "));
        }
    }

    #[test]
    fn a_bus_that_stops_is_boxed_in() {
        let mut sim = Sim::new(3);
        let at = soil();
        sim.place(at, 0.0, 0.0);
        sim.run(45.0, |_| {});
        let chase = sim.chase();
        assert_eq!(chase.over, Some(hud::Ending::BoxedIn), "{chase:?}");
        assert!((8.0..40.0).contains(&chase.time), "{}", chase.time);
    }

    #[test]
    fn the_police_keep_up_and_ram_and_say_so_first() {
        let mut sim = Sim::new(5).pilot(Way::Fields, 17.0);
        let at = soil();
        sim.place(at, 0.5, 10.0);
        let mut near = 0;
        let mut frames = 0;
        sim.run(75.0, |world| {
            let bus = world.query_filtered::<&Transform, With<Bus>>().iter().next().unwrap().translation;
            let close = world.query::<(&Transform, &Cop)>().iter().filter(|(t, cop)| cop.wrecked.is_none() && t.translation.distance(bus) < 60.0).count();
            near += (close >= 2) as i32;
            frames += 1;
        });
        let warned: Vec<f32> = sim.told.iter().filter(|(_, e)| matches!(e, Event::Warned { .. })).map(|(t, _)| *t).collect();
        assert!(near as f32 > frames as f32 * 0.6, "close for {near} of {frames}");
        assert!(warned.len() >= 3, "{warned:?}");
        let bus = sim.bus();
        let rammed = warned.iter().filter(|t| sim.told.iter().any(|(at, e)| (0.5..4.2).contains(&(at - **t)) && matches!(e, Event::Crash { a, b, .. } if *a == bus || *b == Some(bus)))).count();
        assert!(rammed * 2 >= warned.len(), "{rammed} of {} came to anything", warned.len());
    }

    #[test]
    fn spikes_are_laid_on_a_road_that_is_used_and_never_for_a_bus_in_a_field() {
        let mut sim = Sim::new(9).pilot(Way::Road, 20.0);
        let (at, heading) = road();
        sim.place(at, heading, 15.0);
        sim.chase().trouble = 45.0;
        sim.run(40.0, |world| world.resource_mut::<Chase>().ram_in = 9.0);
        assert!(sim.count(|e| matches!(e, Event::Laid)) >= 1);
        let bus = sim.bus();
        let burst = sim.count(|e| matches!(e, Event::Burst { who, .. } if *who == bus));
        let missed = sim.chase().pops.len();
        assert!(burst > 0 || missed > 0, "nothing came of it");

        let mut sim = Sim::new(9).pilot(Way::Fields, 17.0);
        sim.place(soil(), 0.5, 10.0);
        sim.chase().trouble = 45.0;
        sim.run(12.0, |world| {
            let chase = world.resource_mut::<Chase>();
            chase.on_road = chase.on_road.min(2.0);
        });
        assert_eq!(sim.count(|e| matches!(e, Event::Laid)), 0);
    }

    #[test]
    fn a_strip_takes_the_tyres_that_cross_it_and_no_others() {
        let mut sim = Sim::new(1).pilot(Way::Straight, 12.0);
        let at = soil();
        sim.place(at, 0.0, 12.0);
        let ahead = Vec3::new(at.x - 2.4, land::height(at.x, at.y - 25.0), at.y - 25.0);
        // Only as far as the bus's middle.
        sim.app.world.spawn((Transform::from_translation(ahead), Strip { half: 2.2, ..Strip::new(ahead, Vec3::X, Vec3::NEG_Z) }));
        sim.run(4.0, |world| world.resource_mut::<Chase>().car_in = 9.0);
        let bus = sim.bus();
        let wheels = sim.app.world.get::<Vehicle>(bus).unwrap().wheels;
        assert_eq!([wheels[0].tyres[0], wheels[1].tyres[0], wheels[3].tyres[0]], [0.0, 1.0, 1.0]);
        assert_eq!(wheels[2].tyres, [0.0, 1.0], "one of the pair");
    }

    #[test]
    fn swat_shows_its_line_before_it_fires_and_hits_a_tyre_sooner_or_later() {
        // A chase goes its own way on each kind of machine, and a bus that is stopped is hit
        // every time, so there are several.
        let (mut fired, mut hit, mut hurt) = (0, 0, 0);
        for seed in [4, 7, 11] {
            let (f, h, any) = shot_at(seed);
            (fired, hit, hurt) = (fired + f, hit + h, hurt + any as i32);
        }
        assert!(fired >= 28, "{fired}");
        assert!(hit * 4 > fired && hit < fired, "{hit} of {fired}");
        assert!(hurt >= 2, "{hurt}");
    }

    /// Rounds fired at a slow bus in a minute, how many hit, and whether they did it any harm.
    fn shot_at(seed: u32) -> (usize, usize, bool) {
        let mut sim = Sim::new(seed).pilot(Way::Fields, 9.0);
        sim.place(soil(), 0.5, 8.0);
        sim.chase().trouble = 195.0;
        let mut line = 0.0f32;
        let mut shortest = 9.0f32;
        sim.run(60.0, |world| {
            let chase = world.resource_mut::<Chase>();
            (chase.boxed, chase.rolled, chase.prize_in) = (0.0, 0.0, 9.0);
            let guns: Vec<Gun> = world.query::<&Cop>().iter().filter_map(|cop| cop.gun).collect();
            if let Some(gun) = guns.first() {
                match gun.does {
                    Aim::Line => line = gun.clock,
                    Aim::Fire if gun.rounds == 0 => shortest = shortest.min(line),
                    _ => {}
                }
            }
        });
        let fired = sim.count(|e| matches!(e, Event::Round { .. }));
        let hit = sim.count(|e| matches!(e, Event::Round { hit: true, .. }));
        assert!(shortest > 0.9, "{shortest}");
        let bus = sim.bus();
        let vehicle = sim.app.world.get::<Vehicle>(bus).unwrap();
        (fired, hit, vehicle.wheels.iter().any(|w| w.tyres[0] < 1.0) || vehicle.engine < 1.0)
    }

    #[test]
    fn a_run_begun_again_has_nothing_left_of_the_last() {
        let mut sim = Sim::new(4).pilot(Way::Road, 20.0);
        sim.chase().trouble = 200.0;
        sim.run(25.0, |_| {});
        chase::begin(&mut sim.app.world, 8, 77, true);
        let world = &mut sim.app.world;
        assert_eq!(world.query::<&Vehicle>().iter().count(), 1);
        assert_eq!(world.query::<&Strip>().iter().count() + world.query::<&Post>().iter().count(), 0);
        assert_eq!((world.resource::<Chase>().stage, world.resource::<Chase>().best), (1, 77));
        sim.run(5.0, |_| {});
        assert!(sim.chase().time > 4.0 && sim.chase().over.is_none());
    }

    /// Played by itself for a good while: it goes on, or it ends, and nothing piles up.
    #[test]
    fn long_chases_hold_together() {
        std::thread::scope(|scope| {
            for seed in 1..=4 {
                scope.spawn(move || {
                    let mut sim = Sim::new(seed).pilot(if seed % 2 == 0 { Way::Fields } else { Way::Road }, 24.0);
                    let mut most = 0;
                    sim.run(300.0, |world| {
                        most = most.max(world.query::<&Vehicle>().iter().count());
                        for (t, body) in world.query::<(&Transform, &RigidBody)>().iter() {
                            assert!(t.translation.is_finite() && body.linear_velocity.length() < 90.0);
                            assert!((t.translation.y - land::height(t.translation.x, t.translation.z)).abs() < 25.0);
                        }
                    });
                    let bursts = sim.count(|e| matches!(e, Event::Burst { .. }));
                    let chase = sim.chase().clone();
                    println!("seed {seed}: {:.0} s, {:.0} m, stage {}, wrecked {}, bursts {bursts}, score {:.0}, {:?}, most vehicles {most}, longest lean {:.1}", chase.time, chase.distance, chase.stage, chase.wrecked, chase.score, chase.over, chase.longest);
                    assert!(most < 26, "{most} vehicles");
                });
            }
        });
    }

    /// A ram that lands has to be caught: it is no scratch.
    #[test]
    fn a_ram_brings_the_bus_round() {
        // A chase goes its own way on each kind of machine, so there are several.
        let round = [1, 2, 9].map(how_far_round);
        // Twice as quick as it turns by itself on soil at this pace.
        assert!(round.iter().any(|round| *round > 0.45), "{round:?}");
    }

    /// How quickly the bus is turned within a second or so of being hit, at most, in a minute.
    fn how_far_round(seed: u32) -> f32 {
        let mut sim = Sim::new(seed).pilot(Way::Fields, 17.0);
        sim.chase().trouble = 45.0;
        sim.chase().ram_in = 9.0;
        let mut round = 0.0f32;
        let mut since = 9.0f32;
        sim.run(60.0, |world| {
            let bus = world.query_filtered::<Entity, With<Bus>>().iter().next().unwrap();
            let hit = world.resource::<Happened>().0.iter().any(|e| matches!(e, Event::Crash { a, b, .. } if *a == bus || *b == Some(bus)));
            since = if hit { 0.0 } else { since + 1.0 / 60.0 };
            if since < 1.2 {
                round = round.max(world.get::<RigidBody>(bus).unwrap().angular_velocity.y.abs());
            }
        });
        round
    }

    /// Not a test: how chases go over many seeds, to hold beside how they went before something
    /// was changed. `cargo test --release -p field_trip -- --ignored --nocapture how_chases_go`
    #[test]
    #[ignore]
    fn how_chases_go() {
        let seeds: u32 = std::env::var("SEEDS").ok().and_then(|n| n.parse().ok()).unwrap_or(32);
        for (name, way, pace, trouble) in [("fields", Way::Fields, 20.0, 0.0), ("roads", Way::Road, 24.0, 0.0), ("late", Way::Fields, 20.0, 190.0), ("prizes", Way::Prizes, 20.0, 60.0)] {
            let next = std::sync::atomic::AtomicU32::new(1);
            let all = std::sync::Mutex::new(Vec::new());
            std::thread::scope(|scope| {
                for _ in 0..3 {
                    scope.spawn(|| loop {
                        // An even seed and the one after it are the same chase.
                        let seed = next.fetch_add(2, std::sync::atomic::Ordering::Relaxed);
                        if seed > seeds * 2 {
                            break;
                        }
                        let mut sim = Sim::new(seed).pilot(way, pace);
                        sim.chase().trouble = trouble;
                        let (mut fast, mut frames, mut leant) = (0.0f32, 0u32, 0.0f32);
                        sim.run(240.0, |world| {
                            if world.resource::<Chase>().over.is_none() {
                                let (t, body) = world.query_filtered::<(&Transform, &RigidBody), With<Bus>>().iter().next().map(|(t, b)| (*t, b.linear_velocity)).unwrap();
                                (fast, frames, leant) = (fast + body.length(), frames + 1, leant.max(lean(t.rotation).abs()));
                            }
                        });
                        // While it goes on; and once it has ended, while they pull up round it.
                        let crashes = sim.told.iter().position(|(_, e)| matches!(e, Event::Over)).unwrap_or(sim.told.len());
                        let crashes = [&sim.told[..crashes], &sim.told[crashes..]].map(|told| told.iter().filter(|(_, e)| matches!(e, Event::Crash { b: Some(_), .. })).count());
                        let landed = sim.count(|e| matches!(e, Event::Landed { .. }));
                        let chase = sim.chase().clone();
                        all.lock().unwrap().push((seed, chase.time, chase.over, fast / frames as f32, chase.wrecked, crashes, landed, leant, chase.body));
                    });
                }
            });
            let mut all = all.into_inner().unwrap();
            all.sort_by_key(|run| run.0);
            for run in &all {
                println!("  {name} {:2}: {:5.1} s {:?}, {:.1} m/s, wrecked {}, crashes {} and {} after, landed {}, leant {:.2}, body {:.2}", run.0, run.1, run.2, run.3, run.4, run.5[0], run.5[1], run.6, run.7, run.8);
            }
            let n = all.len() as f32;
            let ended = |which: Option<hud::Ending>| all.iter().filter(|run| run.2 == which).count();
            let mean = |of: &dyn Fn(usize) -> f32| (0..all.len()).map(of).sum::<f32>() / n;
            println!(
                "{name}: {:.0} s, {:.1} m/s, wrecked {:.1}, crashes {:.1}, landed {:.1}; rolled {}, boxed in {}, engine out {}, still going {}",
                mean(&|k| all[k].1), mean(&|k| all[k].3), mean(&|k| all[k].4 as f32), mean(&|k| all[k].5[0] as f32), mean(&|k| all[k].6 as f32),
                ended(Some(hud::Ending::Rolled)), ended(Some(hud::Ending::BoxedIn)), ended(Some(hud::Ending::EngineOut)), ended(None)
            );
        }
    }
}
