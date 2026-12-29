//! What water does to what is in it, and what that does to the water.
//!
//! Each step what is in water is found ([`bear`]): bodies are borne up by as much water as they
//! are under, and held back by it; who walks is told how deep they are in, and goes slower and is
//! held up by that (in `physics/query.rs`, where characters are moved). Each frame all of them are
//! told to the ripples ([`stir`]).

use std::collections::HashMap;

use glam::{Mat3, Vec2, Vec3};

use super::Waters;
use crate::{
    ecs::{Component, Entity, World},
    noise::smoothstep,
    physics::{
        vehicle::{Vehicle, VehicleState},
        walker::{self, WalkerState},
        BodyKind, CharacterController, Collider, Iso, PhysicsSettings, RigidBody,
    },
    reflect::Reflect,
    render::Ripples,
    time::{FixedTime, Time},
    transform::{GlobalTransform, Transform},
};

/// Kilograms in a cubic metre of water.
const DENSITY: f32 = 1000.0;
/// How far under the water a person is who floats, as a part of their height.
pub(crate) const FLOATS: f32 = 0.86;
/// A vehicle is no boat: the water comes in, and it bears no more of its weight than this.
const LEAKS: f32 = 0.4;

/// Something that is in water: put on whatever a [`Lake`](super::Lake) has in it, a body or
/// someone on foot, for as long as it is, to be read. Scenes don't keep it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Reflect)]
#[reflect(name = "mira.InWater", default)]
pub struct InWater {
    /// How high the water stands, in the world.
    pub level: f32,
    /// How far under that the lowest of it is, in metres.
    pub deep: f32,
    /// How fast the water goes there, over `x` and `z`, where it flows.
    pub moving: Vec2,
}

impl Component for InWater {}

/// The fastest one goes on foot in water, by how far one is in it, as a part of one's height.
pub(crate) fn wades(part: f32, height: f32) -> f32 {
    (0.8 + 4.6 * (-5.0 * part.max(0.0)).exp()) * (height / 1.78).max(0.01).sqrt()
}

/// No water is left: nothing is in any.
pub(super) fn forget(world: &mut World) {
    if world.get_resource::<Waters>().is_some_and(|waters| !waters.0.is_empty()) {
        return;
    }
    let all: Vec<Entity> = world.storage::<InWater>().map_or(Vec::new(), |all| all.entities().to_vec());
    for entity in all {
        world.remove::<InWater>(entity);
    }
    if let Some(stirred) = world.remove_resource::<Stirred>() {
        stirred.give_back(world);
    }
}

fn note(world: &mut World, entity: Entity, now: Option<InWater>) {
    match (world.get_mut::<InWater>(entity), now) {
        (Some(had), Some(now)) => *had = now,
        (None, Some(now)) => {
            world.insert(entity, now);
        }
        (Some(_), None) => {
            world.remove::<InWater>(entity);
        }
        (None, None) => {}
    }
}

/// Every step, before the bodies are moved.
pub(crate) fn bear(world: &mut World) {
    super::stream::flow(world);
    if !world.contains_resource::<Waters>() {
        return;
    }
    let Some(dt) = world.get_resource::<FixedTime>().map(FixedTime::timestep_secs).filter(|dt| *dt > 0.0) else { return };
    let down = PhysicsSettings::of(world.get_resource::<PhysicsSettings>()).gravity;
    let waters = world.remove_resource::<Waters>().expect("there is some");
    let bodies: Vec<Entity> = world.storage::<RigidBody>().map_or(Vec::new(), |all| all.entities().to_vec());
    for entity in bodies {
        bear_one(world, &waters, entity, down, dt);
    }
    let walkers: Vec<Entity> = world.storage::<CharacterController>().map_or(Vec::new(), |all| all.entities().to_vec());
    for entity in walkers {
        let place = || {
            let within = crate::transform::Within::at(world, entity)?;
            Some((within.out(world.get::<Transform>(entity)?.translation), world.get::<CharacterController>(entity)?.height))
        };
        let in_it = place().filter(|(at, _)| at.is_finite()).and_then(|(at, height)| {
            let feet = at - Vec3::Y * height * 0.5;
            waters.at(feet).filter(|level| *level > feet.y).map(|level| InWater { level, deep: level - feet.y, moving: waters.moving(feet) })
        });
        note(world, entity, in_it);
    }
    // And what was in it, and is now neither a body nor anyone.
    let left: Vec<Entity> = world.storage::<InWater>().map_or(Vec::new(), |all| all.entities().to_vec());
    for entity in left {
        if !world.has::<RigidBody>(entity) && !world.has::<CharacterController>(entity) {
            note(world, entity, None);
        }
    }
    world.insert_resource(waters);
}

fn bear_one(world: &mut World, waters: &Waters, entity: Entity, down: Vec3, dt: f32) {
    let Some(body) = world.get::<RigidBody>(entity).filter(|body| body.kind == BodyKind::Dynamic) else {
        // Held in someone's hand, say. Someone on foot who has a body too is looked after below.
        if !world.has::<CharacterController>(entity) {
            note(world, entity, None);
        }
        return;
    };
    // Asleep it lies as the water had it, and wakes when that changes.
    if body.is_sleeping() {
        return;
    }
    let (Some(at), Some(collider)) = (world.get::<Transform>(entity), world.get::<Collider>(entity)) else { return note(world, entity, None) };
    let base = Iso::new(at.translation, at.rotation);
    if !base.position.is_finite() || !base.rotation.is_normalized() || collider.sensor {
        return note(world, entity, None);
    }
    let level = waters.at(base.position);
    let bounds = level.map(|_| collider.shapes.iter().fold(crate::physics::Aabb::EMPTY, |all, (offset, shape)| all.union(&shape.aabb(&base.mul(offset)))));
    let (Some(level), Some(bounds)) = (level, bounds.filter(|bounds| bounds.min.is_finite() && bounds.min.y < level.unwrap_or(f32::MIN))) else { return note(world, entity, None) };

    // Each shape as a box, and that in eight, so that what is deeper at one end is lifted there;
    // and where the water flows, each as high as it stands there.
    let pieces = pieces(collider, &base);
    let whole: f32 = pieces.iter().map(|piece| piece.volume).sum();
    let own = collider.shapes.iter().fold(crate::physics::Aabb::EMPTY, |all, (offset, shape)| all.union(&shape.aabb(offset)));
    let flows = waters.flows();
    let parts: Vec<(Vec3, f32)> = pieces
        .iter()
        .map(|piece| {
            let level = if flows { waters.at(piece.at).unwrap_or(f32::MIN) } else { level };
            let under = ((level - piece.at.y + piece.high) / (2.0 * piece.high).max(1e-4)).clamp(0.0, 1.0);
            (piece.at, piece.volume * under)
        })
        .collect();
    let under: f32 = parts.iter().map(|part| part.1).sum();
    let mass = if body.mass > 0.0 { body.mass } else { whole * body.density };
    let moving = waters.moving(base.position);
    let deep = InWater { level, deep: level - bounds.min.y, moving };
    if !(under > 0.0 && mass > 0.0 && mass.is_finite()) {
        return note(world, entity, Some(deep));
    }
    // It moves some of the water along with it, or what is light would be flung out.
    let along = DENSITY * under * 0.5;
    let part = mass / (mass + along);
    let bears = if world.has::<Vehicle>(entity) { (LEAKS * mass / (DENSITY * whole)).min(1.0) } else { 1.0 };
    let weight = down * body.gravity_scale;
    let each = -down * DENSITY * bears * part - weight * (1.0 - part) * mass / under;
    let (force, torque) = parts.iter().fold((Vec3::ZERO, Vec3::ZERO), |(force, torque), (at, volume)| (force + each * *volume, torque + (*at - base.position).cross(each * *volume)));

    // It holds back what is broad the way it goes more than what is narrow.
    let share = under / whole;
    let size = own.max - own.min;
    let broad = Vec3::new(size.y * size.z, size.x * size.z, size.x * size.y);
    // It is held back as it goes through the water, which is as it is borne along where that flows.
    let stream = Vec3::new(moving.x, 0.0, moving.y);
    let v = base.rotation.inverse() * (body.linear_velocity - stream);
    let takes = v.abs() * broad * (0.5 * DENSITY * 0.8 * share) + Vec3::splat(DENSITY * under * 0.35);
    let slows = (takes / (mass + along) * dt).min(Vec3::splat(0.6));
    let mut linear = base.rotation * (v * (Vec3::ONE - slows)) + stream;
    // What bobs on the surface or rocks there makes waves, and they take it away with them.
    let bobs = smoothstep(1.0, 0.8, share) * DENSITY * under / (mass + along) * dt;
    linear.y *= (1.0 - 7.0 * bobs).max(0.4);
    let turns = (1.0 - (DENSITY * under / (mass + along)) * (1.2 + body.angular_velocity.length()) * dt - 4.0 * bobs).max(0.4);

    let body = world.get_mut::<RigidBody>(entity).expect("found above");
    body.bear(force, torque);
    body.linear_velocity = linear;
    body.angular_velocity *= turns;
    note(world, entity, Some(deep));
}

/// A part of what is in the water, as a box: its middle, its volume, and how far it goes up and
/// down from its middle.
pub(super) struct Piece {
    pub at: Vec3,
    pub volume: f32,
    pub high: f32,
}

/// What is in the water as boxes: each of its shapes as one, and that in eight.
pub(super) fn pieces(collider: &Collider, base: &Iso) -> Vec<Piece> {
    let mut all = Vec::with_capacity(collider.shapes.len() * 8);
    for (offset, shape) in &collider.shapes {
        let volume = shape.mass_properties().0;
        if !(volume.is_finite() && volume > 0.0) {
            continue;
        }
        let bounds = shape.aabb(&Iso::IDENTITY);
        let (middle, half) = (bounds.center(), (bounds.max - bounds.min) * 0.25);
        let iso = base.mul(offset);
        let high = (Mat3::from_quat(iso.rotation).transpose() * Vec3::Y).abs().dot(half);
        for n in 0..8 {
            let side = |bit: i32| if n & bit == 0 { -1.0 } else { 1.0 };
            all.push(Piece { at: iso.transform_point(middle + half * Vec3::new(side(1), side(2), side(4))), volume: volume * 0.125, high });
        }
    }
    all
}

/// Where everything that touched the water was a frame ago, for how fast it goes.
#[derive(Default)]
struct Stirred {
    last: HashMap<(Entity, u8), Vec3>,
    /// How often each foot had come down.
    falls: HashMap<Entity, u32>,
    /// Those that were in it.
    within: HashMap<Entity, f32>,
    /// When spray was last thrown up, by whom.
    spray: HashMap<Entity, f32>,
    /// Where the ripples were last put, for whoever else may want them somewhere.
    about: Option<Vec3>,
}

impl Stirred {
    fn give_back(&self, world: &mut World) {
        if let Some(ripples) = world.get_resource_mut::<Ripples>().filter(|ripples| self.about.is_some() && ripples.about == self.about) {
            ripples.about = None;
        }
    }
}

/// Something in the water: where, how wide, how far down, how it moves, and how much it froths.
struct Touch {
    at: Vec3,
    radius: f32,
    deep: f32,
    velocity: Vec3,
    froth: f32,
}

/// Further from the middle of the ripples than this there are none.
const RIPPLES: f32 = 12.0;

/// Where a line from one place to another goes through a level, if it does.
fn through(a: Vec3, b: Vec3, level: f32) -> Option<Vec3> {
    let (da, db) = (a.y - level, b.y - level);
    ((da > 0.0) != (db > 0.0)).then(|| a.lerp(b, da / (da - db)))
}

/// Every frame, for the ripples.
pub(super) fn stir(world: &mut World) {
    if !world.contains_resource::<Waters>() || !world.contains_resource::<Ripples>() {
        return;
    }
    let dt = world.get_resource::<Time>().map_or(0.0, Time::delta_secs);
    if dt <= 0.0 {
        return;
    }
    let mut stirred = world.remove_resource::<Stirred>().unwrap_or_default();
    let wet: Vec<(Entity, InWater)> = world.storage::<InWater>().map_or(Vec::new(), |all| all.entities().iter().filter_map(|entity| Some((*entity, *all.get(*entity)?))).collect());
    // The ripples are about whatever is in the water and nearest to whoever looks, if that is not
    // far off: a car that is followed is further before the camera than they go.
    let eye = super::eye(world);
    let place = |entity: Entity| world.get::<GlobalTransform>(entity).map(GlobalTransform::translation).filter(|at| at.is_finite());
    let far = |at: Vec3| eye.map_or(0.0, |eye| eye.distance(at));
    let nearest = wet.iter().filter(|(entity, _)| moves(world, *entity)).filter_map(|(entity, water)| Some(place(*entity)?.with_y(water.level))).filter(|at| far(*at) < 40.0).min_by(|a, b| far(*a).total_cmp(&far(*b)));
    let ripples = world.resource::<Ripples>();
    let own = ripples.about.is_none() || ripples.about == stirred.about;
    // Where they are now is where they stay while it is still, or all of them would be lost at once.
    let still = stirred.about.filter(|about| eye.is_some_and(|eye| eye.distance(*about) < RIPPLES));
    let about = if own { nearest.or(still) } else { ripples.about };
    let middle = about.or(eye).unwrap_or(Vec3::ZERO);

    let mut touches: Vec<Touch> = Vec::new();
    let mut splashes: Vec<(Vec3, f32, f32)> = Vec::new();
    let mut now = Stirred { about: if own { about } else { stirred.about }, ..Default::default() };
    for (entity, water) in &wet {
        let Some(at) = place(*entity) else { continue };
        if Vec2::new(at.x - middle.x, at.z - middle.z).length() > RIPPLES + 6.0 {
            now.within.insert(*entity, water.deep);
            continue;
        }
        let struck = !stirred.within.contains_key(entity);
        let mut told = Told { stirred: &mut stirred, now: &mut now, touches: &mut touches, splashes: &mut splashes, entity: *entity, level: water.level, dt };
        if world.has::<WalkerState>(*entity) {
            told.walker(world, water, struck);
        } else if world.has::<VehicleState>(*entity) {
            told.vehicle(world, struck);
        } else {
            told.body(world, at, water, struck);
        }
        now.within.insert(*entity, water.deep);
    }
    // Those nearest first: there is not room for any number.
    let off = |at: Vec3| at.distance_squared(middle);
    touches.sort_by(|a, b| off(a.at).total_cmp(&off(b.at)));
    let ripples = world.resource_mut::<Ripples>();
    if own {
        ripples.about = about;
    }
    for (at, radius, strength) in splashes {
        ripples.splash(at, radius, strength);
    }
    for touch in touches {
        ripples.push(touch.at, touch.radius, touch.deep, touch.velocity);
        if touch.froth > 0.05 {
            ripples.froth(touch.at, touch.radius * 1.2, touch.froth.min(0.8));
        }
    }
    world.insert_resource(now);
}

/// Whether it stirs the water at all: what floats there still does not.
fn moves(world: &World, entity: Entity) -> bool {
    world.has::<CharacterController>(entity) || world.get::<RigidBody>(entity).is_some_and(|body| !body.is_sleeping() && body.linear_velocity.length() > 0.05)
}

/// One of those in the water, as it is told to the ripples.
struct Told<'a> {
    stirred: &'a mut Stirred,
    now: &'a mut Stirred,
    touches: &'a mut Vec<Touch>,
    splashes: &'a mut Vec<(Vec3, f32, f32)>,
    entity: Entity,
    level: f32,
    dt: f32,
}

impl Told<'_> {
    /// How fast one of its parts goes, which was somewhere a frame ago.
    fn went(&mut self, part: u8, at: Vec3) -> Vec3 {
        let key = (self.entity, part);
        self.now.last.insert(key, at);
        // Put somewhere else, it has not gone through what is between.
        self.stirred.last.get(&key).map(|was| (at - *was) / self.dt).filter(|went| went.length() < 40.0).unwrap_or(Vec3::ZERO)
    }

    fn touch(&mut self, part: u8, at: Vec3, radius: f32, deep: f32, froth: f32) {
        let velocity = self.went(part, at);
        let velocity = Vec3::new(velocity.x, velocity.y.clamp(-3.0, 3.0), velocity.z);
        self.touches.push(Touch { at: at.with_y(self.level), radius, deep, velocity, froth });
    }

    fn walker(&mut self, world: &World, water: &InWater, struck: bool) {
        let Some(limbs) = walker::limbs(world, self.entity) else { return };
        let (level, size) = (self.level, limbs.size);
        let middle = limbs.hips.with_y(level);
        let went = self.went(20, limbs.hips);
        let speed = Vec2::new(went.x, went.z).length();
        if struck && went.y < -1.0 && water.deep > 0.08 {
            let much = (-went.y).min(9.0) * smoothstep(0.02, 0.5, water.deep).max(0.25);
            self.splashes.push((middle, 0.16 + 0.2 * smoothstep(0.2, 1.2, water.deep), much));
        }
        for (k, [hip, knee, sole]) in limbs.legs.into_iter().enumerate() {
            let shin = through(knee, sole, level).map(|at| (at, 0.085)).or(through(hip, knee, level).map(|at| (at, 0.11)));
            if let Some((at, radius)) = shin {
                let deep = level - sole.y;
                let quick = self.went(k as u8 + 10, at).length();
                self.touch(k as u8, at, radius * size * 1.5, deep * 0.8, 0.6 * smoothstep(0.9, 2.4, quick) * smoothstep(0.06, 0.3, deep));
            }
        }
        if limbs.hips.y < level + 0.05 * size {
            self.touch(4, middle, 0.24 * size * 1.5, (level - limbs.hips.y).clamp(0.12, 0.5), 0.0);
        }
        // Feet that come down in the shallows, harder as they run.
        let Some(state) = world.get::<WalkerState>(self.entity) else { return };
        let falls = state.left.falls.wrapping_add(state.right.falls);
        let had = self.stirred.falls.get(&self.entity).copied().unwrap_or(falls);
        self.now.falls.insert(self.entity, falls);
        if falls != had && water.deep < 0.6 * size {
            let last = if state.left.at.distance_squared(limbs.legs[0][2]) < state.right.at.distance_squared(limbs.legs[1][2]) { &state.left } else { &state.right };
            let deep = level - last.at.y;
            if deep > 0.015 {
                let shallow = smoothstep(0.5, 0.12, deep).max(0.2);
                self.splashes.push((last.at.with_y(level), 0.09 * size, (0.35 + 1.5 * last.strength.min(1.0) + 0.3 * (speed - 1.5).max(0.0)) * shallow));
            }
        }
    }

    fn vehicle(&mut self, world: &World, struck: bool) {
        let (Some(vehicle), Some(state), Some(at)) = (world.get::<Vehicle>(self.entity), world.get::<VehicleState>(self.entity), world.get::<GlobalTransform>(self.entity)) else { return };
        let at = at.0;
        let speed = state.speed.abs();
        let quick = smoothstep(1.0, 7.0, speed);
        let last = self.stirred.spray.get(&self.entity).copied().unwrap_or(1.0) + self.dt;
        // Spray comes in bursts, as often as the wheels throw it.
        let sprays = speed > 1.8 && last > 0.09;
        self.now.spray.insert(self.entity, if sprays { 0.0 } else { last });
        let radius = vehicle.wheel_radius.clamp(0.05, 3.0);
        for (n, wheel) in state.wheels.iter().enumerate().take(12) {
            let hub = at.transform_point3(vehicle.hub(n) + Vec3::Y * wheel.up);
            let bottom = hub.y - radius;
            if !(bottom < self.level && hub.is_finite()) {
                continue;
            }
            let deep = self.level - bottom;
            self.touch(n as u8, hub, vehicle.wheel_width.clamp(0.05, 2.0) * 0.5 + 0.12, deep.min(radius * 2.0), 0.7 * quick);
            if sprays && deep < radius * 2.4 {
                let ahead = at.transform_vector3(Vec3::NEG_Z) * state.speed.signum() * radius * 0.7;
                self.splashes.push(((hub + ahead).with_y(self.level), radius * 0.55, (0.6 + speed * 0.38).min(6.0)));
            }
        }
        // And its body, once the water is up to that: a bow and a stern.
        let floor = vehicle.clearance - vehicle.weight_height;
        for (n, part) in [-0.38f32, 0.0, 0.38].into_iter().enumerate() {
            let under = at.transform_point3(Vec3::new(0.0, floor, vehicle.weight_forward.clamp(-3.0, 3.0) + part * vehicle.size.z));
            let deep = self.level - under.y;
            if deep > 0.0 && under.is_finite() {
                self.touch(30 + n as u8, under, (vehicle.size.x * 0.46).clamp(0.1, 3.0), deep.min(1.0), 0.6 * quick);
            }
        }
        if struck && speed > 3.0 {
            let nose = at.transform_point3(Vec3::new(0.0, 0.0, -0.5 * vehicle.size.z * state.speed.signum()));
            self.splashes.push((nose.with_y(self.level), (vehicle.size.x * 0.4).clamp(0.1, 1.5), (speed * 0.5).min(7.0)));
        }
    }

    fn body(&mut self, world: &World, at: Vec3, water: &InWater, struck: bool) {
        let velocity = world.get::<RigidBody>(self.entity).filter(|body| body.kind == BodyKind::Dynamic).map(|body| body.linear_velocity);
        // Someone a game moves by its own controller, or a thing.
        let (half, high) = match (world.get::<CharacterController>(self.entity), world.get::<Collider>(self.entity)) {
            (Some(own), _) => (own.radius, own.height),
            (None, Some(collider)) => {
                let turn = world.get::<Transform>(self.entity).map_or(Iso::IDENTITY, |own| Iso::new(at, own.rotation));
                let bounds = collider.shapes.iter().fold(crate::physics::Aabb::EMPTY, |all, (offset, shape)| all.union(&shape.aabb(&turn.mul(offset))));
                let size = bounds.max - bounds.min;
                ((size.x * size.z).sqrt() * 0.5, size.y)
            }
            _ => return,
        };
        let went = self.went(0, at);
        let velocity = velocity.unwrap_or(went);
        // All of it under, it stirs the surface less the deeper it is.
        let over = water.deep - high;
        if half.is_finite() && over < 0.4 {
            let deep = water.deep.min(high) * smoothstep(0.4, 0.0, over);
            let velocity = Vec3::new(velocity.x, velocity.y.clamp(-3.0, 3.0), velocity.z);
            self.touches.push(Touch { at: at.with_y(self.level), radius: half.clamp(0.02, 3.0) * 0.9, deep, velocity, froth: 0.4 * smoothstep(1.5, 5.0, velocity.length()) });
        }
        if struck && velocity.y < -0.7 {
            self.splashes.push((at.with_y(self.level), half.clamp(0.03, 1.2), (-velocity.y).min(10.0)));
        }
    }
}
