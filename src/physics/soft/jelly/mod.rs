//! Soft bodies: what squashes, wobbles and springs back. A jelly, a cushion, a ball.
//!
//! Put a [`SoftBody`] on an entity and it is one: a ball (a skin kept full by the air in it), a
//! block (a grid of tetrahedra, solid all through) or the entity's own mesh (its points kept in
//! shape as a whole). It falls, rolls and comes to rest on whatever is solid, squashes under
//! what is put on it and holds that up, and is drawn as it bends. Each is a [`Soft`] of the
//! physics' soft core, stepped after the rigid bodies.
//!
//! The entity's place follows the middle of its mass, and its turn the way it has turned as a
//! whole; moved by hand (in the editor, say), all of it goes there. It has no body or collider
//! of its own: the rigid bodies are pushed by its points, and it by them.

mod build;
mod look;
#[cfg(test)]
mod tests;

use std::collections::HashMap;

use glam::{Mat3, Quat, Vec3};

use super::{fit, BodyView, Push, Soft, Surroundings};
use crate::{
    app::{App, Plugin, Stage},
    ecs::{Component, Entity, IntoSystems, World},
    feature::Feature,
    physics::{Collider, PhysicsSettings, PhysicsWorld, RigidBody},
    reflect::Reflect,
    render::{Color, Mesh, Mesh3d},
    time::FixedTime,
    transform::Transform,
};

/// The most points a soft body is made of: what an entity's own mesh is brought down to.
pub const MOST_POINTS: usize = 400;

/// What a soft body is made as.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Reflect)]
#[reflect(name = "mira.SoftShape")]
pub enum SoftShape {
    /// A skin kept full by the air in it: a football, a beach ball, a balloon. Its size is how
    /// wide, high and deep it is, so it may be an egg.
    Ball,
    /// Solid all through: jelly, a cushion, a mattress, a block of foam.
    #[default]
    Block,
    /// The entity's own mesh, kept in its shape as a whole: a game's own model that squashes.
    /// With no mesh, it is a block of its size.
    Mesh,
}

/// Makes its entity a soft body: see the [module](self). As it comes it is a 40 cm cube of green
/// jelly; [`SoftBody::ball`], [`SoftBody::beach_ball`] and [`SoftBody::cushion`] are others to
/// start from.
#[derive(Clone, Debug, PartialEq, Reflect)]
#[reflect(name = "mira.SoftBody", default)]
pub struct SoftBody {
    pub shape: SoftShape,
    /// How wide, high and deep it is at rest, in metres. A mesh is as big as it is made.
    pub size: Vec3,
    /// Kilograms, all of it.
    pub mass: f32,
    /// How hard it is to squash, in pascals (its Young's modulus): jelly is about 10 000, soft
    /// foam 5 000, rubber a million. For a ball, it is its skin's (taken as 2 mm thick), which
    /// its air holds out: leather and a bladder about 500 million.
    pub stiffness: f32,
    /// How quickly a wobble dies away, a second: near 0 it wobbles on, 10 it hardly wobbles at
    /// all. It doesn't slow it falling or sliding, nor a ball rolling; a block turning over is
    /// slowed by it too.
    pub damping: f32,
    /// How much of a dent it keeps, 0 to 1: 0 springs all the way back, 1 stays as it was
    /// pressed, as clay does. A ball always springs back.
    pub plasticity: f32,
    /// How hard a ball is blown up, in kilopascals over the air's: a football about 70, a beach
    /// ball 2.
    pub pressure: f32,
    /// How much it holds on to what it slides over, 0 to 1 or so.
    pub friction: f32,
    /// How it looks, while it has no mesh of its own.
    pub color: Color,
    pub roughness: f32,
    /// How much light goes into it and through it, 0 to 1: jelly most of it.
    pub see_through: f32,
}

impl Component for SoftBody {}

impl Default for SoftBody {
    fn default() -> Self {
        Self::jelly()
    }
}

impl SoftBody {
    /// A 40 cm cube of green jelly, which wobbles when knocked. It weighs what that much jelly
    /// does.
    pub fn jelly() -> Self {
        Self {
            shape: SoftShape::Block,
            size: Vec3::splat(0.4),
            mass: 67.0,
            stiffness: 30_000.0,
            damping: 4.0,
            plasticity: 0.0,
            pressure: 0.0,
            friction: 0.7,
            color: Color::rgb(0.08, 0.55, 0.05),
            roughness: 0.12,
            see_through: 0.7,
        }
    }

    /// A football: 22 cm, 430 g, blown hard, and it bounces and rolls.
    pub fn ball() -> Self {
        Self {
            shape: SoftShape::Ball,
            size: Vec3::splat(0.22),
            mass: 0.43,
            stiffness: 500_000_000.0,
            damping: 0.6,
            plasticity: 0.0,
            pressure: 70.0,
            friction: 0.6,
            color: Color::rgb(0.8, 0.8, 0.78),
            roughness: 0.45,
            see_through: 0.0,
        }
    }

    /// A big beach ball, light and soft, that the wind takes away.
    pub fn beach_ball() -> Self {
        Self { size: Vec3::splat(0.5), mass: 0.15, stiffness: 100_000_000.0, damping: 0.8, pressure: 2.0, friction: 0.5, color: Color::rgb(0.85, 0.15, 0.1), roughness: 0.25, ..Self::ball() }
    }

    /// A soft square cushion, a metre across and 20 cm deep, that what is put on sinks into.
    pub fn cushion() -> Self {
        Self {
            shape: SoftShape::Block,
            size: Vec3::new(1.0, 0.2, 1.0),
            mass: 4.0,
            stiffness: 15_000.0,
            damping: 30.0,
            plasticity: 0.0,
            pressure: 0.0,
            friction: 0.8,
            color: Color::rgb(0.25, 0.3, 0.5),
            roughness: 0.9,
            see_through: 0.0,
        }
    }
}

/// What a soft body is doing: worked out each step, to be read. Scenes don't keep it.
#[derive(Clone, Debug, Default, Reflect)]
#[reflect(name = "mira.SoftBodyState", default)]
pub struct SoftBodyState {
    /// How far the point furthest from its place in its shape is from it, as a part of its
    /// size: 0 at rest, 0.2 squashed by a fifth.
    pub squash: f32,
    /// Metres a second, the middle of its mass.
    pub speed: f32,
    /// It has been still a while, touching nothing that moves, and is left alone until something
    /// that moves comes near: it costs next to nothing then.
    pub asleep: bool,
    #[reflect(skip)]
    built: Option<Built>,
}

impl Component for SoftBodyState {}

/// A soft body's settings as it is made and stepped: numbers, all of them, none past reason.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Set {
    pub shape: SoftShape,
    pub size: Vec3,
    pub mass: f32,
    pub stiffness: f32,
    pub damping: f32,
    pub plasticity: f32,
    /// Pascals.
    pub pressure: f32,
    pub friction: f32,
}

/// What a soft body is made from: when one of these changes, it is made again.
type Form = (SoftShape, Vec3, f32, f32, f32);

impl Set {
    pub fn of(body: &SoftBody) -> Self {
        let like = match body.shape {
            SoftShape::Ball => SoftBody::ball(),
            _ => SoftBody::jelly(),
        };
        let within = |value: f32, least: f32, most: f32, otherwise: f32| if value.is_nan() { otherwise } else { value.clamp(least, most) };
        Self {
            shape: body.shape,
            size: Vec3::from_array(std::array::from_fn(|n| within(body.size[n], 0.02, 20.0, like.size[n]))),
            mass: within(body.mass, 0.001, 100_000.0, like.mass),
            stiffness: within(body.stiffness, 10.0, 1e10, like.stiffness),
            damping: within(body.damping, 0.0, 100.0, like.damping),
            plasticity: within(body.plasticity, 0.0, 1.0, like.plasticity),
            pressure: within(body.pressure, 0.0, 10_000.0, like.pressure) * 1000.0,
            friction: within(body.friction, 0.0, 2.0, like.friction),
        }
    }

    fn form(&self) -> Form {
        (self.shape, self.size, self.mass, self.stiffness, self.pressure)
    }
}

/// An entity's own mesh, bent to follow the points: each vertex goes with one point, turned as
/// the whole is.
#[derive(Clone, Debug)]
struct Skin {
    /// The mesh as it was made, in its own space.
    mesh: Mesh,
    points: Vec<u32>,
    /// Where each vertex is from its point, as they were made, in the world.
    offsets: Vec<Vec3>,
}

/// A soft body as it is made: its points, and what is known of how it lay.
#[derive(Clone, Debug)]
pub(crate) struct Built {
    pub soft: Soft,
    /// Where each point was from the middle, as it was made, for a ball, which keeps its shape by
    /// its air alone. What else is kept in shape keeps this in its shape match.
    rest: Vec<Vec3>,
    /// Each link's length and each tetrahedron's volume as it was made, so that what a dent
    /// changes doesn't go past reason.
    lengths: Vec<f32>,
    volumes: Vec<f32>,
    /// The middle of its mass, how it has turned as a whole since it was made, and how much it
    /// is squashed: see [`SoftBodyState::squash`].
    pub centre: Vec3,
    pub turn: Quat,
    pub squash: f32,
    /// Its entity's place from the middle of its mass, as it was made, and the entity's turn
    /// then.
    offset: Vec3,
    first_turn: Quat,
    /// Where it last put its entity, to tell when someone else has moved it.
    placed: (Vec3, Quat),
    form: Form,
    skin: Option<Skin>,
    /// How far out from the points its surface is.
    skin_depth: f32,
    /// How big it is across, its longest way.
    across: f32,
    /// It has just been made or put somewhere, and may be in something, for this many steps
    /// more: a few, since what it is in may only be found a step or two after it is put down.
    fresh: u32,
    /// How long it has been still, touching nothing that moves, in seconds; and whether it has
    /// been still long enough to be left alone until something comes near.
    still: f32,
    pub asleep: bool,
}

/// How far what is plastic may be pressed in, and drawn out, for good, as a part of what it
/// was: a dent may be deep, but what is only shaken doesn't grow.
const PRESSED: f32 = 0.4;
const DRAWN: f32 = 1.05;
/// A soft body is still when no point goes faster than this, in metres a second, and sleeps once
/// it has been still this many seconds, until something that moves comes near, or air faster than
/// this (metres a second) blows on what the air pushes.
const STILL: f32 = 0.08;
const SLEEPS: f32 = 1.0;
const STILL_AIR: f32 = 0.5;
/// How many steps a soft body is eased out of what it is in, once it is made or moved.
const FRESH: u32 = 3;
/// How much of what a soft body pushes back with, as it springs back, is lost for each of its
/// `damping`, seconds: a cushion gives back little of a crate's fall, a ball most of its own.
const GIVES_BACK: f32 = 0.05;
/// The most a point is let go, in metres a second.
const FASTEST: f32 = 80.0;
/// The fastest a point is let go from where the whole would take it, in metres a second: past
/// any wobble, and short of a point that is caught between two things flying off.
const APART: f32 = 12.0;
/// How far a link or a point may be pushed out of its place before a plastic one keeps some of
/// it, as a part of its length.
const GIVES: f32 = 0.03;

impl Built {
    /// One of these settings where `place` is, `own` its own mesh, if it has one. Not in a place
    /// that is no number.
    pub fn new(set: &Set, place: &Transform, own: Option<&Mesh>) -> Option<Self> {
        if !place.translation.is_finite() || !place.rotation.is_finite() || !place.scale.is_finite() {
            return None;
        }
        let place = Transform { rotation: place.rotation.normalize(), scale: place.scale.abs().max(Vec3::splat(1e-3)), ..*place };
        let own = own.filter(|mesh| !mesh.vertices.is_empty() && mesh.vertices.iter().all(|v| v.position.iter().all(|x| x.is_finite())));
        let (soft, skin_depth) = match (set.shape, own) {
            (SoftShape::Ball, _) => build::ball(set, &place),
            (SoftShape::Mesh, Some(mesh)) => build::mesh(set, &place, mesh),
            _ => build::block(set, &place),
        };
        let all: Vec<u32> = (0..soft.positions.len() as u32).collect();
        let (centre, _) = fit(&soft.positions, &soft.inverse_masses, &all, &[], Quat::IDENTITY);
        let rest = soft.positions.iter().map(|p| *p - centre).collect();
        let lengths = soft.distances.iter().map(|d| d.rest).collect();
        let volumes = soft.tets.iter().map(|t| t.rest).collect();
        let bounds = soft.bounds();
        let mut built = Self {
            soft,
            rest,
            lengths,
            volumes,
            centre,
            turn: Quat::IDENTITY,
            squash: 0.0,
            offset: place.translation - centre,
            first_turn: place.rotation,
            placed: (place.translation, place.rotation),
            form: set.form(),
            skin: None,
            skin_depth,
            across: (bounds.max - bounds.min).max_element().max(1e-3),
            fresh: FRESH,
            still: 0.0,
            asleep: false,
        };
        built.skin = own.map(|mesh| built.skin_of(mesh, &place));
        Some(built)
    }

    /// Each vertex of `mesh`, placed as `place` is, given to the point nearest it.
    fn skin_of(&self, mesh: &Mesh, place: &Transform) -> Skin {
        let (points, offsets) = mesh
            .vertices
            .iter()
            .map(|v| {
                let at = build::world_of(place, Vec3::from(v.position));
                let nearest = (0..self.soft.positions.len()).min_by(|&a, &b| self.soft.positions[a].distance_squared(at).total_cmp(&self.soft.positions[b].distance_squared(at))).unwrap_or(0);
                (nearest as u32, at - self.soft.positions.get(nearest).copied().unwrap_or(at))
            })
            .unzip();
        Skin { mesh: mesh.clone(), points, offsets }
    }

    /// Where each point is from the middle in its shape, as it was made or pressed into.
    fn rest_places(&self) -> &[Vec3] {
        self.soft.shapes.first().map_or(&self.rest, |shape| &shape.rest)
    }

    /// Steps it `dt` seconds on, and finds where it is and how it has turned. Returns the pushes
    /// it gives the rigid bodies.
    pub fn step(&mut self, set: &Set, dt: f32, around: &Surroundings) -> Vec<Push> {
        self.soft.settings.friction = set.friction;
        if self.fresh > 0 {
            self.fresh -= 1;
            self.come_out(around);
        }
        let pushes = self.soft.step(dt, around);
        if dt.is_finite() && dt > 0.0 {
            self.settle(set, dt);
            self.give(set, dt);
        }
        self.find();
        pushes
    }

    /// Put down in something (the ground, a wall, another body), it is eased out of it before it
    /// moves at all: first moved out as a whole, as far as that goes, and then pushed out and
    /// pulled back into shape a few times over, with nothing carried from one time to the next,
    /// so that what is pushed out isn't flung.
    fn come_out(&mut self, around: &Surroundings) {
        for _ in 0..32 {
            let (push, count) = pushed_out(&self.soft, around.colliders);
            if count == 0 {
                return;
            }
            let by = push / count as f32;
            if !by.is_finite() || by.length() < 1e-5 {
                break;
            }
            self.soft.translate(by);
            self.centre += by;
        }
        let keep = self.soft.settings;
        self.soft.settings = super::SoftSettings { substeps: 1, gravity_scale: 0.0, lift: 0.0, drag: 0.0, ..keep };
        for _ in 0..60 {
            if pushed_out(&self.soft, around.colliders).1 == 0 {
                break;
            }
            self.soft.step(1.0 / 60.0, around);
            self.soft.velocities.fill(Vec3::ZERO);
        }
        self.soft.settings = keep;
    }

    /// Where it is, how it has turned and how squashed it is, from where its points are.
    fn find(&mut self) {
        let all: Vec<u32> = (0..self.soft.positions.len() as u32).collect();
        let (centre, turn) = fit(&self.soft.positions, &self.soft.inverse_masses, &all, self.rest_places(), self.turn);
        if centre.is_finite() && turn.is_finite() {
            (self.centre, self.turn) = (centre, turn);
        }
        let out = self.soft.positions.iter().zip(self.rest_places()).map(|(p, r)| p.distance(self.centre + self.turn * *r)).fold(0.0, f32::max);
        self.squash = out / self.across;
    }

    /// A wobble dies away as `damping` says, and nothing is let go faster than it should be.
    /// A ball is slowed in how its skin is being stretched, along each link, which leaves alone
    /// its rolling; what is solid, or kept in shape as a whole, in all each point does besides
    /// going along with the whole of it, which slows it turning over a little too, as a jelly is.
    fn settle(&mut self, set: &Set, dt: f32) {
        let soft = &mut self.soft;
        let slowed = 1.0 - (-set.damping * dt).exp();
        let whole = whole_motion(soft);
        if set.shape == SoftShape::Ball {
            for d in &soft.distances {
                let (a, b) = (d.a as usize, d.b as usize);
                let (wa, wb) = (soft.inverse_masses[a], soft.inverse_masses[b]);
                let between = soft.positions[b] - soft.positions[a];
                if wa + wb <= 0.0 || between.length_squared() < 1e-12 {
                    continue;
                }
                let n = between.normalize();
                let apart = (soft.velocities[b] - soft.velocities[a]).dot(n) * slowed;
                soft.velocities[a] += n * (apart * wa / (wa + wb));
                soft.velocities[b] -= n * (apart * wb / (wa + wb));
            }
        } else if let Some((_, moving, _)) = whole {
            for (v, w) in soft.velocities.iter_mut().zip(&soft.inverse_masses) {
                if *w > 0.0 {
                    *v -= (*v - moving) * slowed;
                }
            }
        }
        // A point caught between two things that are each pushing it out of the other is held to
        // the speed of the whole, near enough, and nothing goes past what anything should.
        let (middle, moving, turning) = whole.unwrap_or((Vec3::ZERO, Vec3::ZERO, Vec3::ZERO));
        for ((p, v), w) in soft.positions.iter().zip(soft.velocities.iter_mut()).zip(&soft.inverse_masses) {
            if *w > 0.0 {
                let along = moving + turning.cross(*p - middle);
                let next = along + (*v - along).clamp_length_max(APART);
                *v = if next.is_finite() { next.clamp_length_max(FASTEST) } else { Vec3::ZERO };
            }
        }
    }

    /// What is plastic keeps what it is pushed out of shape by, past a little.
    fn give(&mut self, set: &Set, dt: f32) {
        if set.plasticity <= 0.0 || set.shape == SoftShape::Ball {
            return;
        }
        let rate = (set.plasticity * dt * 6.0).min(1.0);
        let soft = &mut self.soft;
        for (d, &first) in soft.distances.iter_mut().zip(&self.lengths) {
            let length = soft.positions[d.a as usize].distance(soft.positions[d.b as usize]);
            let past = length - d.rest;
            let allowed = GIVES * first;
            if past.abs() > allowed {
                d.rest = (d.rest + (past - allowed * past.signum()) * rate).clamp(first * PRESSED, first * DRAWN);
            }
        }
        for (tet, &first) in soft.tets.iter_mut().zip(&self.volumes) {
            let p = tet.points.map(|i| soft.positions[i as usize]);
            let volume = (p[1] - p[0]).cross(p[2] - p[0]).dot(p[3] - p[0]) / 6.0;
            let past = volume - tet.rest;
            let allowed = 3.0 * GIVES * first.abs();
            if past.abs() > allowed && volume * first > 0.0 {
                let kept = tet.rest + (past - allowed * past.signum()) * rate;
                tet.rest = if first > 0.0 { kept.clamp(first * PRESSED, first * DRAWN) } else { kept.clamp(first * DRAWN, first * PRESSED) };
            }
        }
        // The shape it springs back to becomes the shape it has been pressed into, as far as
        // that goes past a little.
        let (centre, back) = (self.centre, self.turn.inverse());
        let allowed = GIVES * self.across;
        let Some(shape) = soft.shapes.first_mut() else { return };
        let (mut moved, mut weight) = (Vec3::ZERO, 0.0);
        for ((&i, rest), first) in shape.points.iter().zip(shape.rest.iter_mut()).zip(&self.rest) {
            let past = back * (soft.positions[i as usize] - centre) - *rest;
            let length = past.length();
            if length > allowed {
                *rest += past * ((1.0 - allowed / length) * rate);
                // No further out from the middle, any way, than it was made.
                let most = first.abs() * DRAWN + Vec3::splat(allowed);
                *rest = rest.clamp(-most, most);
            }
            if let Some(&w) = soft.inverse_masses.get(i as usize).filter(|w| **w > 0.0) {
                (moved, weight) = (moved + *rest / w, weight + 1.0 / w);
            }
        }
        // Kept about its middle.
        if weight > 0.0 {
            let off = moved / weight;
            for rest in &mut shape.rest {
                *rest -= off;
            }
        }
    }

    /// Whether something has come near enough to wake it: a body that moves, or wind enough to
    /// move what the wind moves.
    fn disturbed(&self, around: &Surroundings) -> bool {
        let near = self.soft.bounds().expand(0.1);
        let moving = around.colliders.iter().filter(|c| c.body.is_some() && c.aabb.overlaps(&near)).any(|c| {
            around.bodies.get(&c.entity).is_none_or(|b| b.inverse_mass > 0.0 || b.linear_velocity.length_squared() > 1e-4 || b.angular_velocity.length_squared() > 1e-4)
        });
        let blown = (self.soft.settings.lift > 0.0 || self.soft.settings.drag > 0.0) && around.air.velocity(self.centre, around.time).length() > STILL_AIR;
        moving || blown
    }

    pub fn wake(&mut self) {
        (self.still, self.asleep) = (0.0, false);
    }


    /// After a step: still for long enough, touching nothing that moves, it sleeps.
    fn rest(&mut self, pushed: bool, dt: f32) {
        let fastest = self.soft.velocities.iter().map(|v| v.length_squared()).fold(0.0, f32::max).sqrt();
        self.still = if pushed || fastest > STILL { 0.0 } else { self.still + dt };
        if self.still > SLEEPS {
            self.asleep = true;
            self.soft.velocities.fill(Vec3::ZERO);
        }
    }

    /// Where its entity is, and how it is turned, as its points lie now.
    pub fn place(&self) -> (Vec3, Quat) {
        (self.centre + self.turn * self.offset, (self.turn * self.first_turn).normalize())
    }

    /// Moves and turns all of it to where its entity has been put by someone else, at rest.
    fn put(&mut self, at: Vec3, turned: Quat) {
        let (was, was_turned) = self.placed;
        let by = (turned * was_turned.inverse()).normalize();
        if by.angle_between(Quat::IDENTITY) > 1e-4 {
            for p in &mut self.soft.positions {
                *p = was + by * (*p - was);
            }
            self.turn = (by * self.turn).normalize();
            self.centre = was + by * (self.centre - was);
        }
        self.soft.translate(at - was);
        self.centre += at - was;
        self.soft.velocities.fill(Vec3::ZERO);
        self.placed = (at, turned);
        self.fresh = FRESH;
        self.wake();
    }

    /// Writes how it looks now into `mesh`, in the space of its entity's `place`.
    pub fn draw(&self, place: &Transform, mesh: &mut Mesh) {
        let back = place.rotation.inverse();
        let scale = place.scale.abs().max(Vec3::splat(1e-3));
        let local = |world: Vec3| back * (world - place.translation) / scale;
        match &self.skin {
            Some(skin) => {
                if mesh.vertices.len() != skin.mesh.vertices.len() || mesh.indices != skin.mesh.indices {
                    *mesh = skin.mesh.clone();
                }
                for ((vertex, &point), offset) in mesh.vertices.iter_mut().zip(&skin.points).zip(&skin.offsets) {
                    let at = self.soft.positions.get(point as usize).copied().unwrap_or(self.centre) + self.turn * *offset;
                    vertex.position = local(at).into();
                }
                look::smooth(mesh);
            }
            None => {
                self.soft.draw_into(mesh, Vec3::ZERO, None, false);
                for vertex in &mut mesh.vertices {
                    let normal = Vec3::from(vertex.normal);
                    vertex.position = local(Vec3::from(vertex.position) + normal * self.skin_depth).into();
                    vertex.normal = (back * normal).into();
                }
            }
        }
    }
}

/// How all of a soft thing moves together: the middle of its mass, how fast that goes, and how
/// fast it turns about it. Nothing for one with nothing that moves.
fn whole_motion(soft: &Soft) -> Option<(Vec3, Vec3, Vec3)> {
    let (mut mass, mut middle, mut moving) = (0.0, Vec3::ZERO, Vec3::ZERO);
    for ((p, v), w) in soft.positions.iter().zip(&soft.velocities).zip(&soft.inverse_masses) {
        if *w > 0.0 && p.is_finite() && v.is_finite() {
            (mass, middle, moving) = (mass + 1.0 / w, middle + *p / *w, moving + *v / *w);
        }
    }
    if mass <= 0.0 {
        return None;
    }
    let (middle, moving) = (middle / mass, moving / mass);
    let (mut spin, mut inertia) = (Vec3::ZERO, Mat3::ZERO);
    for ((p, v), w) in soft.positions.iter().zip(&soft.velocities).zip(&soft.inverse_masses) {
        if *w > 0.0 && p.is_finite() && v.is_finite() {
            let r = *p - middle;
            spin += r.cross(*v - moving) / *w;
            inertia += (Mat3::IDENTITY * r.length_squared() - Mat3::from_cols(r * r.x, r * r.y, r * r.z)) * (1.0 / *w);
        }
    }
    let turning = if inertia.determinant().abs() > 1e-12 { inertia.inverse() * spin } else { Vec3::ZERO };
    Some((middle, moving, if turning.is_finite() { turning } else { Vec3::ZERO }))
}

/// How far the points that are in something must go to be out of it, all together, and how
/// many of them there are.
fn pushed_out(soft: &Soft, colliders: &[crate::physics::ColliderRecord]) -> (Vec3, usize) {
    let s = &soft.settings;
    let radius = soft.radius.max(1e-3);
    let ball = crate::physics::Shape::Sphere { radius };
    let bounds = soft.bounds();
    let near: Vec<_> = colliders.iter().filter(|c| s.collides && !c.sensor && c.layers & s.mask != 0 && s.layers & c.mask != 0 && c.aabb.overlaps(&bounds) && !soft.ignores.contains(&c.entity)).collect();
    let (mut push, mut count) = (Vec3::ZERO, 0);
    let mut manifolds = Vec::new();
    for (p, w) in soft.positions.iter().zip(&soft.inverse_masses) {
        if *w <= 0.0 {
            continue;
        }
        let mut deepest: Option<(f32, Vec3)> = None;
        for c in &near {
            manifolds.clear();
            crate::physics::collide::contact(&ball, &crate::physics::Iso::new(*p, Quat::IDENTITY), &c.shape, &c.iso, &mut manifolds);
            for m in &manifolds {
                let depth = m.points.iter().map(|point| point.1).fold(0.0, f32::max);
                if depth > 1e-4 && deepest.is_none_or(|(most, _)| depth > most) {
                    deepest = Some((depth, -m.normal));
                }
            }
        }
        if let Some((depth, out)) = deepest {
            (push, count) = (push + out * depth, count + 1);
        }
    }
    (push, count)
}

/// When a soft body arrives: somewhere to be, and a state to be stepped in.
fn arrive(world: &mut World, entity: Entity) {
    let Some(body) = world.get::<SoftBody>(entity) else { return };
    let set = Set::of(body);
    if !world.has::<Transform>(entity) {
        world.insert(entity, Transform::from_xyz(0.0, set.size.y * 0.5, 0.0));
    }
    world.insert(entity, (SoftBodyState::default(), look::Look::default()));
}

/// Before a soft body is no longer one: its look taken off, and its own mesh given back.
fn leave(world: &mut World, entity: Entity) {
    look::take_off(world, entity);
    world.remove::<SoftBodyState>(entity);
}

/// The rigid bodies, as soft things see them.
fn bodies(world: &World) -> HashMap<Entity, BodyView> {
    let Some(all) = world.storage::<RigidBody>() else { return HashMap::new() };
    all.entities()
        .iter()
        .filter_map(|&entity| Some((entity, super::view_of(world.get::<Transform>(entity)?, all.get(entity), world.get::<Collider>(entity)))))
        .collect()
}

/// Each fixed step, after the rigid bodies: every soft body made where it isn't yet, moved where
/// it has been moved, stepped, and its entity put where its middle is.
fn step(world: &mut World) {
    let soft_bodies: Vec<Entity> = world.storage::<SoftBody>().map_or(Vec::new(), |all| all.entities().to_vec());
    if soft_bodies.is_empty() || !world.contains_resource::<PhysicsWorld>() {
        return;
    }
    let Some(dt) = world.get_resource::<FixedTime>().map(FixedTime::timestep_secs) else { return };
    let gravity = PhysicsSettings::of(world.get_resource::<PhysicsSettings>()).gravity;
    let air = world.get_resource::<super::Air>().cloned().unwrap_or_else(super::Air::still);
    let views = bodies(world);
    world.resource_scope(|world, physics: &mut PhysicsWorld| {
        let around = Surroundings { gravity, colliders: physics.colliders(), bodies: &views, air: &air, time: air.time };
        for entity in soft_bodies {
            step_one(world, entity, dt, &around);
        }
    });
}

fn step_one(world: &mut World, entity: Entity, dt: f32, around: &Surroundings) {
    let Some(set) = world.get::<SoftBody>(entity).map(Set::of) else { return };
    let Some(place) = world.get::<Transform>(entity).copied() else { return };
    let Some(mut state) = world.get_mut::<SoftBodyState>(entity).map(std::mem::take) else { return };
    if state.built.as_ref().is_some_and(|built| built.form != set.form()) {
        state.built = None;
    }
    if state.built.is_none() {
        let own = look::own_mesh(world, entity);
        // A mesh that is still loading is waited for.
        let waiting = set.shape == SoftShape::Mesh && own.is_none() && world.has::<Mesh3d>(entity);
        if !waiting {
            state.built = Built::new(&set, &place, own.as_ref()).map(|mut built| {
                built.soft.ignores.push(entity);
                built
            });
        }
    }
    if let Some(built) = state.built.as_mut() {
        let (at, turned) = built.placed;
        let moved = place.translation.distance(at) > 1e-4 || place.rotation.angle_between(turned) > 1e-3;
        if moved && place.translation.is_finite() && place.rotation.is_finite() {
            built.put(place.translation, place.rotation.normalize());
        }
        if built.asleep && !built.disturbed(around) {
            state.asleep = true;
            world.insert(entity, state);
            return;
        }
        if built.asleep {
            built.wake();
        }
        let pushes = built.step(&set, dt, around);
        built.rest(!pushes.is_empty(), dt);
        // Each body it pushed is pushed, and put where it was pushed back to. What it pushes
        // away from it, as it springs back, it pushes less hard than what pushed into it, as foam
        // does: the more so the more its wobble is damped.
        let keeps = (-set.damping * GIVES_BACK).exp();
        for push in pushes {
            let Some(body) = world.get_mut::<RigidBody>(push.entity) else { continue };
            let away = body.linear_velocity.dot(push.impulse) > 0.0;
            let kept = if away { keeps } else { 1.0 };
            body.apply_impulse_at(push.impulse * kept, Vec3::ZERO);
            body.bear(Vec3::ZERO, push.turning * (kept / dt));
            if let Some(place) = world.get_mut::<Transform>(push.entity) {
                place.translation += push.moved;
                place.rotation = (Quat::from_scaled_axis(push.turned) * place.rotation).normalize();
            }
        }
        let (at, turned) = built.place();
        built.placed = (at, turned);
        let momentum: Vec3 = built.soft.velocities.iter().zip(&built.soft.inverse_masses).filter(|(_, w)| **w > 0.0).map(|(v, w)| *v / *w).sum();
        state.speed = momentum.length() / set.mass;
        state.squash = built.squash;
        state.asleep = built.asleep;
        if let Some(transform) = world.get_mut::<Transform>(entity) {
            transform.translation = at;
            transform.rotation = turned;
        }
    }
    world.insert(entity, state);
}

pub struct JellyPlugin;

impl Plugin for JellyPlugin {
    fn build(&self, app: &mut App) {
        app.register_type::<SoftBody>()
            .register_unsaved_type::<SoftBodyState>()
            .on_add::<SoftBody>(arrive)
            .on_remove::<SoftBody>(leave)
            .add_systems(Stage::FixedUpdate, step.after(crate::physics::STEP))
            .add_systems(Stage::PostUpdate, look::draw);
        let feature = |name: &str, about: &str, body: SoftBody| {
            let lift = body.size.y * 0.5 + 0.01;
            Feature::new(name, about).with(body).lifted(lift)
        };
        app.add_feature(feature("Jelly", "A 40 cm cube of green jelly that wobbles when it is knocked and squashes under what is put on it.", SoftBody::jelly()))
            .add_feature(feature("Ball", "A football that bounces, rolls and can be kicked about.", SoftBody::ball()))
            .add_feature(feature("Beach ball", "A big, light beach ball that bounces softly and goes with the wind.", SoftBody::beach_ball()))
            .add_feature(feature("Cushion", "A soft cushion a metre across that a crate or someone sinks into.", SoftBody::cushion()));
    }
}
