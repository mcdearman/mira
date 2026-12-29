//! The chase itself: how a run stands, how it goes from bad to worse, and how it ends.
//!
//! Nothing here draws or sounds. What happens is written into [`Happened`], which the rest of
//! the game reads, so that a whole chase can be run with no window and looked at by a test.

use std::collections::HashMap;

use mira::{
    glam::{Vec2, Vec3},
    physics::{PhysicsWorld, RigidBody},
    prelude::*,
};

use crate::{
    heave::{self, Heave},
    hud::Ending,
    land::{self, Kind},
    police::{self, Cop, Post, Strip},
    powers::{self, Power, Powers, Prize},
    specs::BUS,
    vehicle::{self, lean, Vehicle},
    world::props::{Props, Standing},
};

/// The player's bus.
#[derive(Component, Clone, Copy, Debug)]
pub struct Bus;

/// Something that happened in a step, for whoever shows it or sounds it.
#[derive(Clone, Copy, Debug)]
pub enum Event {
    /// Two things met: how fast the lighter was thrown by it, in metres a second, and which
    /// way `a` was pushed.
    Crash { a: Entity, b: Option<Entity>, at: Vec3, push: Vec3, hard: f32 },
    Burst { who: Entity, at: Vec3 },
    /// A round fired, and where it ended: in the bus, or in the ground beyond.
    Round { from: Vec3, to: Vec3, hit: bool },
    /// Something that stood by the road was driven through.
    Snap { kind: Kind, at: Vec3, turn: f32, scale: f32, with: Vec3 },
    Landed { at: Vec3, hard: f32 },
    /// A car is about to ram.
    Warned { at: Vec3 },
    Wrecked { at: Vec3 },
    Stage,
    /// Spikes, on a road ahead.
    Laid,
    Over,
    /// A prize stands somewhere ahead; the bus has one.
    Stood,
    Took { kind: Power, at: Vec3 },
    /// Banded tyres went over spikes.
    Held { at: Vec3 },
    /// The blade threw something of the police's aside.
    Thrown { at: Vec3, way: Vec3 },
    /// The bus heaved itself up, or out from among the police.
    Heaved { at: Vec3, up: bool },
}

/// What has happened and has not been shown yet. A resource.
#[derive(Default)]
pub struct Happened(pub Vec<Event>);

pub const STAGES: [(&str, &str); 4] = [
    ("PURSUIT", "KEEP IT ON ITS WHEELS."),
    ("CONTACT", "THEY ARE GOING TO RAM. WATCH THE ROADS FOR SPIKES."),
    ("ROADBLOCK", "SPIKE TEAMS ON EVERY ROAD."),
    ("SWAT", "ARMOURED TRUCKS. THE RED LINE COMES FIRST."),
];
/// When each stage begins, in seconds of chase.
const BEGINS: [f32; 5] = [0.0, 40.0, 110.0, 190.0, 420.0];

/// How a run stands. A resource.
#[derive(Clone, Debug)]
pub struct Chase {
    /// The run is on: the clock goes and the police come.
    pub on: bool,
    pub time: f32,
    pub distance: f32,
    pub score: f32,
    pub best: u32,
    pub wrecked: u32,
    /// 1 to 4.
    pub stage: u8,
    /// Seconds of trouble: the clock, hurried on by what the bus does to the police.
    pub trouble: f32,
    pub boxed: f32,
    pub rolled: f32,
    pub over: Option<Ending>,
    pub body: f32,
    /// This long on two wheels, now and at most.
    pub two_wheels: f32,
    pub longest: f32,
    /// How long the bus has kept to a road, or been off one.
    pub on_road: f32,
    pub messages: Vec<(String, f32)>,
    pub pops: Vec<(String, f32)>,
    pub banner: Option<(u8, f32)>,
    pub hurt: f32,
    pub ram_in: f32,
    pub strip_in: f32,
    pub car_in: f32,
    /// What it has from the prizes, how many it has had, the last to stand, and when there is another.
    pub powers: Powers,
    pub taken: u32,
    pub last: Option<Power>,
    pub prize_in: f32,
    /// The one thing to do when it is down or stopped.
    pub heave: Heave,
    /// Numbers given out to police cars.
    pub given: u32,
    seed: u32,
    was: Option<Vec3>,
}

impl Chase {
    pub fn new(seed: u32, best: u32) -> Self {
        Self {
            on: true,
            time: 0.0,
            distance: 0.0,
            score: 0.0,
            best,
            wrecked: 0,
            stage: 1,
            trouble: 0.0,
            boxed: 0.0,
            rolled: 0.0,
            over: None,
            body: 1.0,
            two_wheels: 0.0,
            longest: 0.0,
            on_road: 0.0,
            messages: Vec::new(),
            pops: Vec::new(),
            banner: None,
            hurt: 0.0,
            ram_in: 24.0,
            strip_in: 8.0,
            car_in: 1.0,
            powers: Powers::default(),
            taken: 0,
            last: None,
            prize_in: 12.0,
            heave: Heave::default(),
            given: 0,
            seed: seed | 1,
            was: None,
        }
    }

    /// A number from nought up to one, different each time and the same for the same seed.
    pub fn random(&mut self) -> f32 {
        self.seed = self.seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (self.seed >> 8) as f32 / 16_777_216.0
    }

    pub fn pick<'a, T: ?Sized>(&mut self, from: &[&'a T]) -> &'a T {
        from[(self.random() * from.len() as f32) as usize % from.len()]
    }

    pub fn say(&mut self, words: impl Into<String>) {
        self.messages.push((words.into(), 0.0));
        if self.messages.len() > 4 {
            self.messages.remove(0);
        }
    }

    /// Points, and what they were for.
    pub fn reward(&mut self, what: impl Into<String>, points: f32) {
        self.score += points;
        self.pops.push((format!("{} +{points:.0}", what.into()), 0.0));
        if self.pops.len() > 4 {
            self.pops.remove(0);
        }
    }

    /// How far on to the next stage.
    pub fn heat(&self) -> f32 {
        let n = self.stage as usize;
        ((self.trouble - BEGINS[n - 1]) / (BEGINS[n] - BEGINS[n - 1])).clamp(0.0, 1.0)
    }
}

/// Adds the chase to the fixed steps, round the engine's physics. `PhysicsPlugin` goes between.
pub fn before(app: &mut App) {
    app.init_resource::<Happened>().init_resource::<Bumps>().init_resource::<police::Solids>();
    app.add_systems(Stage::FixedUpdate, (police::think, police::shoot, break_through, powers::spend, heave::steady, heave::heave, vehicle::drive, loose, police::leap));
}

pub fn after(app: &mut App) {
    app.add_systems(Stage::FixedUpdate, (bump, police::spikes, keep_score, police::dispatch, powers::stand));
}

/// Something thrown or knocked down, which lies on the ground as a rod: how long to either
/// side of its middle, which way in its own space, and how thick.
#[derive(Component, Clone, Copy, Debug)]
pub struct Loose {
    pub along: Vec3,
    pub radius: f32,
}

/// Holds up what is loose, since the engine knows nothing of the county's ground.
#[allow(clippy::type_complexity)]
fn loose(fixed: Res<FixedTime>, mut things: Query<(&Transform, &mut RigidBody, Option<&Loose>, Option<&Standing>), Without<Vehicle>>) {
    let dt = fixed.timestep_secs();
    for (transform, mut body, loose, standing) in &mut things {
        let loose = match (loose, standing) {
            (Some(loose), _) => *loose,
            (None, Some(standing)) if standing.prop.kind == Kind::Bale => Loose { along: Vec3::X * 0.55, radius: 0.75 },
            _ => continue,
        };
        if body.is_sleeping() {
            continue;
        }
        let mass = if body.mass > 0.0 { body.mass } else { 100.0 };
        let (v, w) = (body.linear_velocity, body.angular_velocity);
        let (mut force, mut torque) = (Vec3::ZERO, Vec3::ZERO);
        for end in [-1.0, 1.0] {
            let r = transform.rotation * (loose.along * end);
            let place = transform.translation + r;
            let (high, normal) = land::ground(place.x, place.z);
            let deep = (high + loose.radius - place.y) * normal.y;
            if deep <= 0.0 {
                continue;
            }
            let r = r - normal * loose.radius;
            let slip = v + w.cross(r);
            let press = (mass * (deep.min(0.4) * 700.0 - slip.dot(normal) * 14.0)).max(0.0);
            let along = slip - normal * slip.dot(normal);
            let rub = (press * 0.5).min(along.length() * mass * 0.12 / dt);
            let f = normal * press - along.normalize_or_zero() * rub;
            force += f;
            torque += r.cross(f);
        }
        if force != Vec3::ZERO {
            // It drags to a stop, as things do in earth.
            body.apply_force(force - v * mass * 0.35);
            body.apply_torque(torque - w * mass * 0.12 * loose.along.length_squared().max(0.1));
        }
    }
}

/// What the bus and the armoured trucks go through rather than round: boards and fences
/// always, and poles and trees when they are quick enough.
fn break_through(mut props: Option<ResMut<Props>>, mut happened: ResMut<Happened>, standing: Query<(Entity, &Standing, &Transform), Without<Vehicle>>, mut vehicles: Query<(&Transform, &mut RigidBody, &mut Vehicle, Option<&Bus>)>, chase: Res<Chase>) {
    let Some(props) = &mut props else { return };
    for (entity, thing, at) in &standing {
        let prop = thing.prop;
        let (radius, needs, costs) = match prop.kind {
            Kind::Fence => (1.9, 0.8, 0.25),
            Kind::Sign => (0.25, 0.8, 0.05),
            Kind::Pole => (0.2, 6.5, 1.3),
            Kind::Tree(_) => (0.3 * prop.scale, 13.0, 5.5),
            _ => continue,
        };
        for (transform, mut body, mut vehicle, bus) in vehicles.iter_mut() {
            if transform.translation.distance_squared(at.translation) > 90.0 {
                continue;
            }
            let spec = vehicle.spec;
            let light = matches!(prop.kind, Kind::Fence | Kind::Sign);
            // A car goes through a fence; only something heavy fells a pole.
            if !light && spec.mass < 6000.0 {
                continue;
            }
            let v = body.linear_velocity;
            let place = transform.rotation.inverse() * (at.translation + v * -0.03 - transform.translation);
            if place.x.abs() > spec.width * 0.5 + radius || place.z < spec.front - radius - 0.2 || place.z > spec.back + radius || place.y > 2.0 {
                continue;
            }
            if v.length() < needs {
                continue;
            }
            // It falls once, however many steps there are before it is gone.
            if !props.knock_down(entity) {
                break;
            }
            // The blade takes most of it.
            let bladed = bus.is_some() && chase.powers.blade > 0.0;
            let slowed = v.normalize_or_zero() * costs * spec.mass * if bladed { 0.25 } else { 1.0 };
            body.apply_impulse(-slowed);
            if !bladed && matches!(prop.kind, Kind::Tree(_)) {
                vehicle.engine = (vehicle.engine - 0.07).max(0.0);
            }
            happened.0.push(Event::Snap { kind: prop.kind, at: at.translation, turn: prop.turn, scale: prop.scale, with: v });
            break;
        }
    }
}

/// Things touching each other: how hard so far, for how long, and where.
#[derive(Default)]
pub struct Bumps(HashMap<(Entity, Entity), Bump>);

struct Bump {
    sum: Vec3,
    age: f32,
    at: Vec3,
    told: bool,
    quiet: f32,
}

/// Over how long a blow is added up before it is told of, and how long until there may be
/// another between the same two.
const BLOW: f32 = 0.07;
const APART: f32 = 0.3;

/// How fast a ram that lands well throws the bus sideways, in metres a second, and round, in
/// radians a second.
const SHOVE: f32 = 1.7;
const SWING: f32 = 1.05;

/// Makes blows of the engine's contacts, and has them do harm.
#[allow(clippy::type_complexity)]
fn bump(fixed: Res<FixedTime>, world: Res<PhysicsWorld>, mut bumps: ResMut<Bumps>, mut happened: ResMut<Happened>, mut chase: ResMut<Chase>, mut vehicles: Query<(&Transform, &mut Vehicle, Option<&mut Cop>, Option<&Bus>)>, mut bodies: Query<(&Transform, &mut RigidBody, Option<&Bus>), With<Vehicle>>) {
    let dt = fixed.timestep_secs();
    let chase = &mut *chase;
    for contact in &world.contacts {
        if contact.impulse <= 0.0 || (!vehicles.contains(contact.a) && !vehicles.contains(contact.b)) {
            continue;
        }
        let key = if contact.a < contact.b { (contact.a, contact.b) } else { (contact.b, contact.a) };
        // The engine's normal goes from a toward b: a is pushed back along it.
        let push = -contact.normal * contact.impulse * if key.0 == contact.a { 1.0 } else { -1.0 };
        let bump = bumps.0.entry(key).or_insert(Bump { sum: Vec3::ZERO, age: 0.0, at: contact.point, told: false, quiet: 0.0 });
        bump.quiet = 0.0;
        for who in [key.0, key.1] {
            let other = if who == key.0 { key.1 } else { key.0 };
            if let Some((_, _, Some(mut cop), _)) = vehicles.get_mut(who) {
                if cop.job == police::Job::Strike && !cop.struck && bodies.get_mut(other).is_some_and(|(.., bus)| bus.is_some()) {
                    cop.struck = true;
                    (bump.sum, bump.age, bump.told) = (Vec3::ZERO, 0.0, false);
                }
            }
        }
        // Whoever has just been thrown by the blade does the bus no harm on the way.
        let bladed = chase.on && chase.over.is_none() && chase.powers.blade > 0.0 && blade(key, contact.point, push, chase, &mut happened, &mut vehicles, &mut bodies);
        bump.told |= bladed;
        if !bump.told {
            bump.sum += push;
            bump.at = contact.point;
        }
    }
    let mut blows = Vec::new();
    bumps.0.retain(|key, bump| {
        bump.age += dt;
        bump.quiet += dt;
        if !bump.told && bump.age >= BLOW {
            bump.told = true;
            blows.push((*key, bump.sum, bump.at));
        }
        bump.age < APART || bump.quiet < 0.05 && bump.age < 1.2
    });
    for ((a, b), push, at) in blows {
        let mut mass = |e: Entity| vehicles.get_mut(e).map_or(f32::MAX, |(_, v, ..)| v.spec.mass);
        let hard = push.length() / mass(a).min(mass(b));
        if hard < 0.5 {
            continue;
        }
        let both = vehicles.contains(a) && vehicles.contains(b);
        let with_bus = [a, b].iter().any(|e| vehicles.get_mut(*e).is_some_and(|(.., bus)| bus.is_some()));
        let (first, second, push) = if vehicles.contains(a) { (a, b, push) } else { (b, a, -push) };
        happened.0.push(Event::Crash { a: first, b: both.then_some(second), at, push, hard });
        // A car that means it goes in on its springs and out from under, and shifts far more of
        // the bus than its weight and speed would on paper: enough that it has to be caught.
        let meant = [a, b].iter().any(|e| vehicles.get_mut(*e).is_some_and(|(_, _, cop, _)| cop.is_some_and(|cop| cop.job == police::Job::Strike)));
        if with_bus && meant {
            for (transform, mut body, _) in bodies.iter_mut().filter(|(.., bus)| bus.is_some()) {
                let from = [a, b].iter().filter_map(|e| vehicles.get_mut(*e).filter(|(.., bus)| bus.is_none()).map(|(at, ..)| at.translation)).next().unwrap_or(at);
                let right = transform.right();
                let side = if (transform.translation - from).dot(right) > 0.0 { 1.0 } else { -1.0 };
                // Fast on a hard road it takes little to put it over, so it is given less there; and
                // the first to try are not the best at it.
                let quick = (14.0 / body.linear_velocity.length().max(14.0)).powf(1.3);
                let much = (hard / 1.4).clamp(0.6, 1.4) * quick * [0.55, 0.8, 1.0, 1.0][chase.stage as usize - 1];
                body.linear_velocity += right * side * SHOVE * much;
                // The back goes away from the car, and the nose comes round toward it.
                let back = (at - transform.translation).dot(-transform.forward()).clamp(-1.0, 3.5) / 3.5;
                body.angular_velocity.y += side * back * SWING * much;
            }
        }
        for who in [a, b] {
            let Some((transform, mut vehicle, cop, bus)) = vehicles.get_mut(who) else { continue };
            // What it does to each is how fast that one is thrown.
            let thrown = push.length() / vehicle.spec.mass;
            if let Some(mut cop) = cop {
                // Trees and barns are harder than cars, and they are careful of one another.
                cop.health -= ((thrown - 1.5).max(0.0) / if with_bus { 12.0 } else if both { 34.0 } else { 9.0 }).powf(1.25);
                if thrown > 6.0 {
                    log::debug!("a {:?} was thrown {thrown:.1} m/s, by the bus: {with_bus}, by another: {both}", cop.kind);
                }
                if thrown > if with_bus { 2.2 } else { 4.0 } {
                    cop.dazed = cop.dazed.max(if with_bus { 1.1 } else { 0.4 });
                }
            }
            if bus.is_some() {
                let place = transform.rotation.inverse() * (at - transform.translation);
                let harm = (thrown - 0.6).max(0.0);
                chase.body = (chase.body - harm * 0.035).max(0.0);
                chase.hurt = chase.hurt.max((harm * 0.4).min(1.0));
                if place.z < vehicle.spec.front + 2.2 {
                    vehicle.engine = (vehicle.engine - harm * 0.03).max(0.0);
                }
            }
        }
    }
}

/// How fast the blade throws a car aside at least, and up, in metres a second.
const THROW: f32 = 8.0;
const LIFT: f32 = 3.4;

/// Has the blade deal with what the bus touches: whatever of the police's its front half meets
/// is thrown out of the way, and the bus goes on as it was. Says whether it was the blade's.
#[allow(clippy::type_complexity)]
fn blade(key: (Entity, Entity), point: Vec3, push: Vec3, chase: &mut Chase, happened: &mut Happened, vehicles: &mut Query<(&Transform, &mut Vehicle, Option<&mut Cop>, Option<&Bus>)>, bodies: &mut Query<(&Transform, &mut RigidBody, Option<&Bus>), With<Vehicle>>) -> bool {
    let mut is_bus = |e: Entity| bodies.get_mut(e).is_some_and(|(.., bus)| bus.is_some());
    let (bus, other, on_bus) = if is_bus(key.0) { (key.0, key.1, push) } else if is_bus(key.1) { (key.1, key.0, -push) } else { return false };
    let Some((transform, mut body, _)) = bodies.get_mut(bus) else { return false };
    let Some((at, vehicle, Some(mut cop), _)) = vehicles.get_mut(other) else { return false };
    let transform = *transform;
    let place = transform.rotation.inverse() * (point - transform.translation);
    let fresh = cop.dazed < 1.2;
    if fresh && place.z > 0.4 {
        return false;
    }
    let given_back = on_bus / body.mass * 0.85;
    body.linear_velocity -= given_back;
    let v = body.linear_velocity;
    if !fresh {
        return true;
    }
    let (ahead, right) = (transform.forward(), transform.right());
    let side = if (at.translation - transform.translation).dot(right) < 0.0 { -1.0 } else { 1.0 };
    let light = if vehicle.spec.mass > 6000.0 { 0.62 } else { 1.0 };
    let way = (right * side + ahead * 0.35).normalize();
    if let Some((_, mut thrown, _)) = bodies.get_mut(other) {
        let quick = THROW + v.length() * 0.25;
        thrown.linear_velocity = v * 0.8 + (way * quick + Vec3::Y * LIFT) * light;
        // Over sideways, away from the bus, and round.
        thrown.angular_velocity = (ahead * side * 3.1 + Vec3::Y * side * 1.6) * light;
    }
    cop.dazed = 2.2;
    cop.health -= 0.7;
    if cop.wrecked.is_none() {
        chase.reward("RAMMED", 200.0);
    }
    happened.0.push(Event::Thrown { at: point, way });
    true
}

/// The clock, the score, the stages, and the three ways it ends.
fn keep_score(fixed: Res<FixedTime>, mut chase: ResMut<Chase>, mut happened: ResMut<Happened>, mut bus: Query<(&Transform, &RigidBody, &mut Vehicle), With<Bus>>, cops: Query<(&Transform, &Cop)>) {
    let dt = fixed.timestep_secs();
    let chase = &mut *chase;
    for message in chase.messages.iter_mut().chain(&mut chase.pops) {
        message.1 += dt;
    }
    chase.messages.retain(|m| m.1 < 9.0);
    chase.pops.retain(|m| m.1 < 2.4);
    chase.hurt = (chase.hurt - dt * 1.4).max(0.0);
    if let Some(banner) = &mut chase.banner {
        banner.1 += dt;
    }
    chase.banner = chase.banner.filter(|b| b.1 < 5.0);

    let Some((transform, body, mut vehicle)) = bus.iter_mut().next() else { return };
    let at = transform.translation;
    let speed = body.linear_velocity.length();
    if vehicle.landed > 1.6 {
        happened.0.push(Event::Landed { at, hard: vehicle.landed });
        if vehicle.landed > 5.0 {
            chase.body = (chase.body - 0.04).max(0.0);
        }
    }
    vehicle.landed = 0.0;
    if !chase.on || chase.over.is_some() {
        return;
    }
    chase.time += dt;
    chase.trouble += dt;
    let moved = chase.was.map_or(0.0, |was| Vec2::new(at.x - was.x, at.z - was.z).length());
    if moved < 2.0 {
        chase.distance += moved;
        chase.score += moved + dt * 5.0;
    }
    chase.was = Some(at);

    let near = land::nearest_road(Vec2::new(at.x, at.z)).is_some_and(|near| near.off.abs() < near.line.half() + 1.2);
    chase.on_road = if near { chase.on_road.max(0.0) + dt } else { chase.on_road.min(0.0) - dt };

    // Two wheels down, on one side, and the other two well up.
    let leaning = lean(transform.rotation);
    let down = |n: usize| vehicle.wheels[n].touching;
    let two = (down(0) || down(2)) != (down(1) || down(3)) && leaning.abs() > 0.13 && leaning.abs() < 1.1 && speed > 4.0;
    if two {
        chase.two_wheels += dt;
        chase.longest = chase.longest.max(chase.two_wheels);
    } else if vehicle.wheels.iter().all(|w| w.touching) || leaning.abs() > 1.2 {
        if chase.two_wheels > 0.7 && leaning.abs() < 0.5 {
            chase.reward(format!("TWO WHEELS {:.1} S", chase.two_wheels), (chase.two_wheels * 150.0).round());
        }
        chase.two_wheels = 0.0;
    }

    let next = BEGINS[1..4].iter().filter(|b| chase.trouble >= **b).count() as u8 + 1;
    if next != chase.stage || chase.banner.is_none() && chase.time < dt * 1.5 {
        chase.stage = next;
        chase.banner = Some((next, 0.0));
        happened.0.push(Event::Stage);
    }

    // ---- The end.
    let about = cops.iter().filter(|(t, cop)| cop.wrecked.is_none() && t.translation.distance(at) < 11.0).count();
    let busy = chase.heave.doing.is_some();
    let held = speed < 1.6 && about >= 1 && leaning.abs() < 1.0 && !busy;
    // One car is a nuisance; it takes a few to hold it.
    chase.boxed = (chase.boxed + if held { dt * [0.07, 0.11, 0.14][about.min(3) - 1] } else { -dt }).clamp(0.0, 1.0);
    let down = leaning.abs() > 1.1 && speed < 2.5 && !busy;
    chase.rolled = (chase.rolled + if down { dt * 0.17 } else { -dt }).clamp(0.0, 1.0);
    let ending = if chase.rolled >= 1.0 {
        Some(Ending::Rolled)
    } else if chase.boxed >= 1.0 {
        Some(Ending::BoxedIn)
    } else if vehicle.engine <= 0.0 && speed < 1.2 {
        Some(Ending::EngineOut)
    } else {
        None
    };
    if let Some(ending) = ending {
        chase.over = Some(ending);
        chase.best = chase.best.max(chase.score as u32);
        chase.say(match ending {
            Ending::Rolled => "ALL UNITS, IT'S OVER. IT IS ON ITS SIDE.",
            Ending::BoxedIn => "BUS IS STOPPED. WE HAVE IT.",
            Ending::EngineOut => "NO POWER. IT'S ROLLING TO A STOP.",
        });
        happened.0.push(Event::Over);
    }
}

/// Where a run begins: on north road 0, going north.
pub fn start() -> (Vec2, f32) {
    let line = land::north(0);
    let along = 0.62 * land::SECTION;
    let way = -line.toward(along);
    let side = Vec2::new(-way.y, way.x);
    (line.at(along) + side * 1.7, way.x.atan2(-way.y))
}

/// Clears the last run away and begins another.
pub fn begin(world: &mut World, seed: u32, best: u32, on: bool) {
    let old: Vec<Entity> = world.query_filtered::<Entity, With<Vehicle>>().iter().collect();
    let posts: Vec<Entity> = world.query_filtered::<Entity, With<Post>>().iter().collect();
    let strips: Vec<Entity> = world.query_filtered::<Entity, With<Strip>>().iter().collect();
    let things: Vec<Entity> = world.query_filtered::<Entity, With<Loose>>().iter().collect();
    let prizes: Vec<Entity> = world.query_filtered::<Entity, With<Prize>>().iter().collect();
    for entity in old.into_iter().chain(posts).chain(strips).chain(things).chain(prizes) {
        mira::transform::despawn_recursive(world, entity);
    }
    world.insert_resource(Chase { on, ..Chase::new(seed, best) });
    world.insert_resource(Happened::default());
    world.insert_resource(Bumps::default());
    let (at, heading) = start();
    world.spawn((vehicle::bundle(&BUS, at, heading, if on { 9.0 } else { 0.0 }), Bus));
}
