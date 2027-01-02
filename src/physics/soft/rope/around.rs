//! What ropes and cloth read of the world each step: where things are now, how heavy the bodies
//! they are tied to are, and the air, gravity and time. Shared by both.

use std::collections::HashMap;

use glam::{Mat4, Quat, Vec3};

use super::super::{BodyView, Push};
use crate::{
    ecs::{Entity, World},
    physics::{shape::Aabb, wind::Air, BodyKind, Collider, ColliderRecord, PhysicsSettings, RigidBody},
    render::Color,
    sim::SimClock,
    time::FixedTime,
    transform::{Parent, Transform},
};

/// Where an entity is in the world now, from its own place and the places of what it is under:
/// not as of the last frame, as its `GlobalTransform` is, since the bodies have moved since.
pub(in crate::physics::soft) fn place_now(world: &World, entity: Entity) -> Option<Mat4> {
    let mut matrix = world.get::<Transform>(entity)?.matrix();
    let mut below = entity;
    // No deeper than any scene is: one that goes round in a ring must not hang here.
    for _ in 0..64 {
        let Some(parent) = world.get::<Parent>(below) else { break };
        below = parent.0;
        let Some(own) = world.get::<Transform>(below) else { break };
        matrix = own.matrix() * matrix;
    }
    matrix.is_finite().then_some(matrix)
}

/// Where an entity is and which way it is turned now, leaving out its size.
pub(in crate::physics::soft) fn pose_now(world: &World, entity: Entity) -> Option<(Vec3, Quat)> {
    let (_, rotation, position) = place_now(world, entity)?.to_scale_rotation_translation();
    let rotation = if rotation.is_finite() && rotation.length_squared() > 1e-6 { rotation.normalize() } else { Quat::IDENTITY };
    Some((position, rotation))
}

/// How heavy a dynamic body is, and how hard it is to turn: none for anything else.
#[derive(Clone, Copy, Debug)]
pub(in crate::physics::soft) struct Heft {
    pub inverse_mass: f32,
    /// One over its inertia about each of its own axes, as the rigid step works it out.
    pub inverse_inertia: Vec3,
}

pub(in crate::physics::soft) fn heft_of(world: &World, entity: Entity) -> Option<Heft> {
    let body = world.get::<RigidBody>(entity).filter(|body| body.kind == BodyKind::Dynamic)?;
    let collider = world.get::<Collider>(entity)?;
    let (mass, inertia) = if body.mass > 0.0 {
        let (m0, i0) = collider.mass_properties(1.0);
        (body.mass, i0 * if m0 > 0.0 { body.mass / m0 } else { 0.0 })
    } else {
        collider.mass_properties(body.density)
    };
    if !(mass > 0.0 && mass.is_finite()) {
        return None;
    }
    let inverse_inertia = if body.lock_rotation || !inertia.is_finite() { Vec3::ZERO } else { inertia.max(Vec3::splat(1e-6)).recip() };
    Some(Heft { inverse_mass: 1.0 / mass, inverse_inertia })
}

/// An entity as a soft thing sees it now: where it is, how it moves and how heavy it is (nothing,
/// for what is not a dynamic body).
pub(in crate::physics::soft) fn view_of(world: &World, entity: Entity) -> Option<BodyView> {
    let (position, rotation) = pose_now(world, entity)?;
    let body = world.get::<RigidBody>(entity);
    let (linear_velocity, angular_velocity) = body.map(|b| (b.linear_velocity, b.angular_velocity)).unwrap_or_default();
    let heft = heft_of(world, entity);
    let inverse_mass = heft.as_ref().map_or(0.0, |heft| heft.inverse_mass);
    let axes = glam::Mat3::from_quat(rotation.normalize());
    let inverse_inertia = heft.map_or(glam::Mat3::ZERO, |heft| axes * glam::Mat3::from_diagonal(heft.inverse_inertia) * axes.transpose());
    Some(BodyView { position, rotation, linear_velocity, angular_velocity, inverse_mass, inverse_inertia })
}

/// Puts in `into` every body with a collider near `bounds`: what a soft thing slides over moves
/// it along, and what it presses on is pushed.
pub(in crate::physics::soft) fn bodies_near(world: &World, colliders: &[ColliderRecord], bounds: Aabb, into: &mut HashMap<Entity, BodyView>) {
    for c in colliders.iter().filter(|c| c.body.is_some() && c.aabb.overlaps(&bounds)) {
        if let std::collections::hash_map::Entry::Vacant(slot) = into.entry(c.entity) {
            if let Some(view) = view_of(world, c.entity) {
                slot.insert(view);
            }
        }
    }
}

/// Gives each body the pushes a soft thing gave it, at the points they were given.
pub(in crate::physics::soft) fn give_pushes(world: &mut World, pushes: &[Push]) {
    for push in pushes {
        let Some(at) = world.get::<Transform>(push.entity).map(|t| t.translation) else { continue };
        if let Some(body) = world.get_mut::<RigidBody>(push.entity) {
            body.apply_impulse_at(push.impulse, push.point - at);
        }
    }
}

/// What is the same for every soft thing in a step.
pub(in crate::physics::soft) struct ThisStep {
    pub dt: f32,
    pub gravity: Vec3,
    pub air: Air,
    pub time: f32,
}

pub(in crate::physics::soft) fn this_step(world: &World) -> ThisStep {
    let dt = world.get_resource::<FixedTime>().map_or(1.0 / 60.0, |fixed| fixed.timestep_secs());
    let gravity = PhysicsSettings::of(world.get_resource::<PhysicsSettings>()).gravity;
    let air = world.get_resource::<Air>().cloned().unwrap_or_default();
    // The simulation's seconds, as the wind's: the same tick is the same moment at any frame rate.
    let time = world.get_resource::<SimClock>().map_or(air.time, |clock| clock.seconds() as f32);
    ThisStep { dt, gravity, air, time }
}

/// How far between the last two steps the frame being drawn is, 0 to 1.
pub(in crate::physics::soft) fn between_steps(world: &World) -> f32 {
    world.get_resource::<FixedTime>().map_or(1.0, |fixed| fixed.overstep_fraction()).clamp(0.0, 1.0)
}

/// A number, or `or` where it is none; and never past `low` and `high`.
pub(in crate::physics::soft) fn within(n: f32, low: f32, high: f32, or: f32) -> f32 {
    if n.is_finite() { n.clamp(low, high) } else { or }
}

/// A colour with no channel below nought or past reason, or `or` where it is no colour.
pub(in crate::physics::soft) fn colour(c: Color, or: Color) -> Color {
    match c.to_vec3().is_finite() && c.a.is_finite() {
        true => Color { r: c.r.clamp(0.0, 100.0), g: c.g.clamp(0.0, 100.0), b: c.b.clamp(0.0, 100.0), a: c.a.clamp(0.0, 1.0) },
        false => or,
    }
}

/// Positions kept from one step to the next for drawing: the points as they were at the last
/// two steps, in their entity's own space, so a frame between them is drawn between them.
#[derive(Clone, Debug, Default)]
pub(in crate::physics::soft) struct Drawn {
    pub before: Vec<Vec3>,
    pub now: Vec<Vec3>,
}

impl Drawn {
    /// Takes in the points as they are after a step, in the world, seen from an entity placed at
    /// `place`.
    pub fn keep(&mut self, points: &[Vec3], place: Mat4) {
        let back = place.inverse();
        std::mem::swap(&mut self.before, &mut self.now);
        self.now.clear();
        self.now.extend(points.iter().map(|p| back.transform_point3(*p)));
        if self.before.len() != self.now.len() {
            self.before.clone_from(&self.now);
        }
    }

    /// The points at a fraction `t` of the way from the last step but one to the last.
    pub fn at(&self, t: f32, into: &mut Vec<Vec3>) {
        into.clear();
        into.extend(self.before.iter().zip(&self.now).map(|(a, b)| a.lerp(*b, t)));
    }
}

/// How long a soft thing is still before it is let be, in seconds.
const ASLEEP_AFTER: f32 = 2.0;

/// Whether a soft thing has come to rest and may be let be, as a rigid body is put to sleep: it
/// costs nothing then until something about it changes.
#[derive(Clone, Copy, Debug, Default)]
pub(in crate::physics::soft) struct Rest {
    /// How long it has been still, in seconds.
    still: f32,
    /// What was round it, as one number, and where what holds it was.
    near: u64,
    held: Vec3,
}

impl Rest {
    /// Whether it may be let be this step: it has been still a while, and nothing round it has
    /// come or gone or moves, what holds it is where it was, and the air is still.
    pub fn sleeps(&mut self, world: &World, colliders: &[ColliderRecord], bounds: Aabb, held: Vec3, air: Vec3) -> bool {
        let mut near = 0u64;
        let mut moving = false;
        for c in colliders.iter().filter(|c| c.aabb.overlaps(&bounds)) {
            // The same whatever order they come in.
            near = near.wrapping_add((c.entity.to_bits() ^ (c.part as u64) << 48).wrapping_mul(0x9e37_79b9_7f4a_7c15));
            if c.body.is_some() {
                moving |= world.get::<RigidBody>(c.entity).is_some_and(|b| b.linear_velocity.length_squared() > 1e-4 || b.angular_velocity.length_squared() > 1e-4);
            }
        }
        let same = near == self.near && held.distance_squared(self.held) < 1e-8 && air.length_squared() < 0.09 && !moving;
        (self.near, self.held) = (near, held);
        if !same {
            self.still = 0.0;
        }
        same && self.still >= ASLEEP_AFTER
    }

    /// After a step: how fast its fastest point went.
    pub fn after(&mut self, fastest: f32, dt: f32) {
        // Slower than this, what is left of its moving is a creep too small to see.
        self.still = if fastest < 0.02 { self.still + dt } else { 0.0 };
    }

    #[cfg(test)]
    pub fn is_asleep(&self) -> bool {
        self.still >= ASLEEP_AFTER
    }

    /// Woken: it is stepped again from now.
    pub fn wake(&mut self) {
        self.still = 0.0;
    }
}

/// The fastest any of these goes.
pub(in crate::physics::soft) fn fastest(velocities: &[Vec3]) -> f32 {
    velocities.iter().map(|v| v.length_squared()).fold(0.0f32, f32::max).sqrt()
}
