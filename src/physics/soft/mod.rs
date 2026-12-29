//! What bends, stretches and squashes: points held together by constraints, stepped by small-step
//! XPBD (Macklin, Storey, Lu, Terdiman, Chentanez and Müller, "Small Steps in Physics Simulation",
//! 2019). Ropes, cloth, soft bodies and hair are all made of it; each is a feature of its own that
//! builds a [`Soft`] and draws it.
//!
//! A [`Soft`] is points (where each is, how heavy) and what holds them:
//!
//! - [`Distance`]: two points kept a length apart, as stiff as its compliance says: the threads of
//!   cloth, the links of a rope.
//! - [`Bend`]: the two points either side of an edge kept as far apart as they were, so a sheet
//!   doesn't fold as easily as it stretches.
//! - [`Tet`]: four points keeping the volume between them, for what is solid all through.
//! - [`Pressure`]: a closed surface keeping what it holds, for balls and cushions.
//! - [`ShapeMatch`]: points kept in the shape they had, however they have turned as a whole
//!   (Müller, Heidelberger, Teschner and Gross, "Meshless Deformations Based on Shape Matching",
//!   2005): what springs back into shape.
//! - [`Pin`]: a point held to a place in the world, or to a spot on a rigid body that it pulls on
//!   in turn.
//!
//! Each step is cut into substeps; in each, every point is moved by gravity, the air and its
//! velocity, every constraint once, and then out of whatever it is in (every [`Collider`], with
//! friction). Velocities are what the positions did. A point pushed by or pulling on a dynamic
//! body pushes it back: [`Soft::step`] returns those pushes, and [`apply_pushes`] gives them to
//! the bodies.
//!
//! Compliance is the inverse of stiffness, in metres per newton: 0 is as stiff as can be, 1e-6
//! like leather, 1e-3 like a rubber band.

pub mod cloth;
pub mod jelly;
pub mod rope;
#[cfg(test)]
mod tests;

use std::collections::HashMap;

use glam::{Quat, Vec3};

use super::{
    collide::{self, Manifold},
    shape::{Aabb, Iso, Shape},
    wind::Air,
    Collider, ColliderRecord, RigidBody,
};
use crate::{
    ecs::{Entity, Query},
    render::{Mesh, Vertex},
    transform::Transform,
};

/// Air's density, kilograms a cubic metre.
pub const AIR_DENSITY: f32 = 1.225;
/// The most substeps a step is cut into.
pub const MOST_SUBSTEPS: u32 = 64;

/// Two points kept `rest` metres apart.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Distance {
    pub a: u32,
    pub b: u32,
    pub rest: f32,
    pub compliance: f32,
    /// Whether it only pulls, as a rope's link does, and lets them come together freely.
    pub slack: bool,
}

/// The wing points `a` and `b` of two triangles that share an edge, kept `rest` apart: a sheet's
/// resistance to folding.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bend {
    pub a: u32,
    pub b: u32,
    pub rest: f32,
    pub compliance: f32,
}

/// Four points keeping six times the volume between them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tet {
    pub points: [u32; 4],
    pub rest: f32,
    pub compliance: f32,
}

/// A closed surface (triangles wound outward) keeping `pressure` times the volume it began with.
#[derive(Clone, Debug, PartialEq)]
pub struct Pressure {
    pub triangles: Vec<[u32; 3]>,
    pub rest: f32,
    /// 1 keeps the volume it began with; more blows it up.
    pub pressure: f32,
    pub compliance: f32,
}

/// Points kept in the shape they had: each is drawn toward where it would be if all of them had
/// only moved and turned together since they were at `rest`, as stiff as its compliance says.
#[derive(Clone, Debug, PartialEq)]
pub struct ShapeMatch {
    pub points: Vec<u32>,
    /// Where each was from the middle of their mass, at rest.
    pub rest: Vec<Vec3>,
    pub compliance: f32,
    /// How they have turned since, as last found: where the next finding starts.
    pub turn: Quat,
}

/// What a pinned point is held to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Anchor {
    /// A place in the world.
    World(Vec3),
    /// A spot on an entity, in its own space. On a dynamic body, it pulls the body too.
    On { entity: Entity, local: Vec3 },
}

/// A point held to an anchor.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pin {
    pub point: u32,
    pub anchor: Anchor,
    pub compliance: f32,
}

/// How a soft thing steps, as a whole.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SoftSettings {
    /// Substeps a step is cut into, 1 to [`MOST_SUBSTEPS`]: more make it stiffer, and cost more.
    pub substeps: u32,
    /// Fraction of its velocity each point loses each second, besides what the air takes.
    pub damping: f32,
    /// How much it holds on to what it slides over, 0 to 1 or so.
    pub friction: f32,
    /// How much each point is carried by the air it moves through, in kilograms a second (a rope's
    /// or a strand's drag).
    pub drag: f32,
    /// How much the air pushes each face, as a flat plate's coefficient (about 1 for cloth; 0 for
    /// none).
    pub lift: f32,
    pub gravity_scale: f32,
    /// How much its links and tetrahedra hold against being stretched or squashed fast, besides
    /// how far, as foam and jelly do: seconds, the damping of Macklin, Müller and Chentanez's
    /// XPBD (2016) as a part of each one's stiffness. 0 for none; a hundredth is a lot.
    pub viscous: f32,
    /// Whether it collides with colliders.
    pub collides: bool,
    /// Which collision layers it is in and which it collides with, as a collider's.
    pub layers: u32,
    pub mask: u32,
}

impl Default for SoftSettings {
    fn default() -> Self {
        Self { substeps: 12, damping: 0.05, friction: 0.4, drag: 0.0, lift: 0.0, gravity_scale: 1.0, viscous: 0.0, collides: true, layers: 1, mask: u32::MAX }
    }
}

/// Points and what holds them.
#[derive(Clone, Debug, Default)]
pub struct Soft {
    pub positions: Vec<Vec3>,
    pub velocities: Vec<Vec3>,
    /// One over each point's mass, in kilograms: 0 for one that doesn't move.
    pub inverse_masses: Vec<f32>,
    /// How far from a point it is solid, in metres: half a rope's thickness.
    pub radius: f32,
    pub distances: Vec<Distance>,
    pub bends: Vec<Bend>,
    pub tets: Vec<Tet>,
    pub pressures: Vec<Pressure>,
    pub shapes: Vec<ShapeMatch>,
    pub pins: Vec<Pin>,
    /// Triangles, wound counter-clockwise from the front: what the air pushes on, and what is drawn.
    pub faces: Vec<[u32; 3]>,
    pub settings: SoftSettings,
    /// Entities it doesn't collide with: whatever it hangs from, say.
    pub ignores: Vec<Entity>,
    previous: Vec<Vec3>,
}

/// A rigid body as a soft thing sees it, to pull on it and be pushed by it.
#[derive(Clone, Copy, Debug)]
pub struct BodyView {
    pub position: Vec3,
    pub rotation: Quat,
    pub linear_velocity: Vec3,
    pub angular_velocity: Vec3,
    /// 0 for what doesn't move when pushed (static and kinematic bodies).
    pub inverse_mass: f32,
    /// How easily it is turned, in the world's axes: nothing for what doesn't turn when pushed.
    pub inverse_inertia: glam::Mat3,
}

impl BodyView {
    fn velocity_at(&self, at: Vec3) -> Vec3 {
        self.linear_velocity + self.angular_velocity.cross(at - self.position)
    }
}

/// A push on a rigid body: newton-seconds at a point in the world.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Push {
    pub entity: Entity,
    pub impulse: Vec3,
    pub point: Vec3,
    /// How far it went back within the step as it was pushed, in metres: where it was taken to
    /// be by the end of it. What can move the body there as well as push it keeps a heavy body
    /// on something springy from bouncing off higher than it came, as it would if it were
    /// pushed a step late.
    pub moved: Vec3,
    /// How far it turned the same way, about its middle, as an axis as long as the angle in
    /// radians.
    pub turned: Vec3,
    /// How much all of it turns the body about its middle, newton-metre-seconds: all that a
    /// push at `point` can't say, a turn about the way it pushes.
    pub turning: Vec3,
}

/// How a dynamic body has been moved by a soft thing so far in a step: the change in its speed
/// and its turning, and how far those have taken and turned it.
#[derive(Clone, Copy, Debug, Default)]
struct Held {
    sped: Vec3,
    gone: Vec3,
    spun: Vec3,
    turned: Vec3,
}

/// What is round a soft thing as it steps.
pub struct Surroundings<'a> {
    pub gravity: Vec3,
    pub colliders: &'a [ColliderRecord],
    pub bodies: &'a HashMap<Entity, BodyView>,
    pub air: &'a Air,
    /// Seconds, for the air's gusts.
    pub time: f32,
}

impl Soft {
    /// A point of this mass at this place; returns its number.
    pub fn add_point(&mut self, at: Vec3, mass: f32) -> u32 {
        self.positions.push(at);
        self.velocities.push(Vec3::ZERO);
        self.inverse_masses.push(if mass > 0.0 && mass.is_finite() { 1.0 / mass } else { 0.0 });
        self.previous.push(at);
        (self.positions.len() - 1) as u32
    }

    /// Two points held as far apart as they are now.
    pub fn link(&mut self, a: u32, b: u32, compliance: f32) {
        let rest = self.positions[a as usize].distance(self.positions[b as usize]);
        self.distances.push(Distance { a, b, rest, compliance, slack: false });
    }

    /// Faces and their threads: a link along each edge, and a bend across each edge two faces share.
    pub fn add_faces(&mut self, faces: &[[u32; 3]], stretch: f32, bend: f32) {
        let mut edges: HashMap<(u32, u32), u32> = HashMap::new();
        for face in faces {
            for k in 0..3 {
                let (i, j, wing) = (face[k], face[(k + 1) % 3], face[(k + 2) % 3]);
                let key = (i.min(j), i.max(j));
                match edges.get(&key) {
                    None => {
                        edges.insert(key, wing);
                        self.link(i, j, stretch);
                    }
                    Some(&other) if bend.is_finite() && other != wing => {
                        let rest = self.positions[other as usize].distance(self.positions[wing as usize]);
                        self.bends.push(Bend { a: other, b: wing, rest, compliance: bend });
                    }
                    Some(_) => {}
                }
            }
        }
        self.faces.extend_from_slice(faces);
    }

    /// The volume a closed surface holds now, as `faces` are wound.
    pub fn volume_of(&self, triangles: &[[u32; 3]]) -> f32 {
        triangles
            .iter()
            .map(|t| {
                let [a, b, c] = t.map(|i| self.positions[i as usize]);
                a.dot(b.cross(c)) / 6.0
            })
            .sum()
    }

    /// A closed surface (its faces, wound outward) kept full at `pressure` times its volume now.
    pub fn add_pressure(&mut self, triangles: Vec<[u32; 3]>, pressure: f32, compliance: f32) {
        let rest = self.volume_of(&triangles);
        self.pressures.push(Pressure { triangles, rest, pressure, compliance });
    }

    /// Points kept in the shape they are in now (see [`ShapeMatch`]).
    pub fn add_shape(&mut self, points: Vec<u32>, compliance: f32) {
        let (middle, _) = fit(&self.positions, &self.inverse_masses, &points, &[], Quat::IDENTITY);
        let rest = points.iter().map(|&i| self.positions[i as usize] - middle).collect();
        self.shapes.push(ShapeMatch { points, rest, compliance, turn: Quat::IDENTITY });
    }

    /// A tetrahedron keeping the volume it has now.
    pub fn add_tet(&mut self, points: [u32; 4], compliance: f32) {
        let rest = self.tet_volume(points);
        self.tets.push(Tet { points, rest, compliance });
    }

    fn tet_volume(&self, [a, b, c, d]: [u32; 4]) -> f32 {
        let p = |i: u32| self.positions[i as usize];
        (p(b) - p(a)).cross(p(c) - p(a)).dot(p(d) - p(a)) / 6.0
    }

    /// Where it is, all of it, with its thickness.
    pub fn bounds(&self) -> Aabb {
        match self.positions.is_empty() {
            true => Aabb { min: Vec3::ZERO, max: Vec3::ZERO },
            false => Aabb::from_points(self.positions.iter().copied()).expand(self.radius),
        }
    }

    /// The middle of its mass, of points that move.
    pub fn centre(&self) -> Vec3 {
        let (sum, weight) = self.positions.iter().zip(&self.inverse_masses).fold((Vec3::ZERO, 0.0), |(sum, weight), (p, w)| {
            let m = if *w > 0.0 { 1.0 / w } else { 0.0 };
            (sum + *p * m, weight + m)
        });
        if weight > 0.0 { sum / weight } else { self.positions.first().copied().unwrap_or(Vec3::ZERO) }
    }

    /// Moves every point by `by`, as when it is put somewhere new.
    pub fn translate(&mut self, by: Vec3) {
        for p in self.positions.iter_mut().chain(self.previous.iter_mut()) {
            *p += by;
        }
    }

    /// Steps it `dt` seconds on. Returns the pushes it gives dynamic bodies, for [`apply_pushes`].
    pub fn step(&mut self, dt: f32, around: &Surroundings) -> Vec<Push> {
        self.step_with(dt, around, |_, _, _| {})
    }

    /// The same, with `also` done in each substep after the pins and before what it is in is
    /// pushed out: for what holds it that is none of the constraints here (a rope's ends on rigid
    /// bodies, cloth kept off itself). It is given the points, one over each one's mass, and how
    /// long the substep is, in seconds.
    pub fn step_with(&mut self, dt: f32, around: &Surroundings, mut also: impl FnMut(&mut [Vec3], &[f32], f32)) -> Vec<Push> {
        let mut pushes = Vec::new();
        let n = self.positions.len();
        if n == 0 || dt.is_nan() || dt <= 0.0 {
            return pushes;
        }
        self.previous.resize(n, Vec3::ZERO);
        self.velocities.resize(n, Vec3::ZERO);
        self.inverse_masses.resize(n, 0.0);
        let s = &self.settings;
        let substeps = s.substeps.clamp(1, MOST_SUBSTEPS);
        let h = dt / substeps as f32;
        let gravity = around.gravity * if s.gravity_scale.is_finite() { s.gravity_scale } else { 1.0 };
        let keep = (1.0 - s.damping.max(0.0) * h).clamp(0.0, 1.0);
        let radius = self.radius.max(1e-3);

        // What it may touch this step: the colliders near where it is, and where it may get to.
        let reach = self.velocities.iter().map(|v| v.length()).fold(0.0f32, f32::max) * dt + radius + collide::MARGIN + 0.1;
        let near: Vec<&ColliderRecord> = match s.collides {
            true => {
                let bounds = self.bounds().expand(reach);
                around
                    .colliders
                    .iter()
                    .filter(|c| !c.sensor && c.layers & s.mask != 0 && s.layers & c.mask != 0 && c.aabb.overlaps(&bounds) && !self.ignores.contains(&c.entity))
                    .collect()
            }
            false => Vec::new(),
        };
        let air_at: Vec<Vec3> = match s.drag > 0.0 || s.lift > 0.0 {
            true => air_near(&self.positions, around.air, around.time),
            false => Vec::new(),
        };
        let began = self.positions.clone();
        let mut manifolds: Vec<Manifold> = Vec::new();
        // Each body's pushes: the impulse, and how much it turns the body about its middle.
        let mut pushed: HashMap<Entity, (Vec3, Vec3)> = HashMap::new();
        // How each dynamic body pushed has been moved by it so far in this step.
        let mut moving: HashMap<Entity, Held> = HashMap::new();

        for substep in 0..substeps {
            for held in moving.values_mut() {
                held.gone += held.sped * h;
                held.turned += held.spun * h;
            }
            // ---- What moves it: gravity, the air, its own velocity.
            let mut push = vec![Vec3::ZERO; n];
            if s.lift > 0.0 {
                for face in &self.faces {
                    let [a, b, c] = face.map(|i| i as usize);
                    let normal = (self.positions[b] - self.positions[a]).cross(self.positions[c] - self.positions[a]);
                    let double_area = normal.length();
                    if double_area < 1e-9 {
                        continue;
                    }
                    let unit = normal / double_area;
                    let moving = (self.velocities[a] + self.velocities[b] + self.velocities[c]) / 3.0;
                    let air = (air_at[a] + air_at[b] + air_at[c]) / 3.0;
                    let past = air - moving;
                    let across = past.dot(unit);
                    // A flat plate: pushed along its normal as the square of the air across it,
                    // with a little drag along it.
                    let force = (unit * across * across.abs() * s.lift + past * past.length() * 0.02) * 0.5 * AIR_DENSITY * double_area * 0.5;
                    for i in [a, b, c] {
                        push[i] += force / 3.0;
                    }
                }
            }
            for i in 0..n {
                let w = self.inverse_masses[i];
                self.previous[i] = self.positions[i];
                if w == 0.0 {
                    continue;
                }
                let mut v = self.velocities[i] + gravity * h + push[i] * w * h;
                if s.drag > 0.0 {
                    // Carried toward the air's speed, never past it.
                    let toward = (s.drag * w * h).min(1.0);
                    v += (air_at[i] - v) * toward;
                }
                self.velocities[i] = v * keep;
                self.positions[i] += self.velocities[i] * h;
            }

            // ---- What holds it.
            let alpha = |compliance: f32| compliance.max(0.0) / (h * h);
            // How much a constraint holds against moving fast, as XPBD's damping has it, as a part
            // of how stiff it is (so the same for every kind of constraint).
            let viscous = if s.viscous.is_finite() { s.viscous.clamp(0.0, 1.0) } else { 0.0 };
            let slowed = viscous / h;
            for d in &self.distances {
                let (a, b) = (d.a as usize, d.b as usize);
                let (wa, wb) = (self.inverse_masses[a], self.inverse_masses[b]);
                if wa + wb == 0.0 {
                    continue;
                }
                let between = self.positions[b] - self.positions[a];
                let length = between.length();
                if length < 1e-9 || (d.slack && length <= d.rest) {
                    continue;
                }
                let c = length - d.rest;
                let grad = between / length;
                let give = alpha(d.compliance);
                let moved = grad.dot((self.positions[b] - self.previous[b]) - (self.positions[a] - self.previous[a]));
                let lambda = -(c + slowed * moved) / ((1.0 + slowed) * (wa + wb) + give);
                self.positions[a] -= grad * lambda * wa;
                self.positions[b] += grad * lambda * wb;
            }
            for bend in &self.bends {
                let (a, b) = (bend.a as usize, bend.b as usize);
                let (wa, wb) = (self.inverse_masses[a], self.inverse_masses[b]);
                if wa + wb == 0.0 {
                    continue;
                }
                let between = self.positions[b] - self.positions[a];
                let length = between.length();
                if length < 1e-9 {
                    continue;
                }
                let lambda = -(length - bend.rest) / (wa + wb + alpha(bend.compliance));
                let grad = between / length;
                self.positions[a] -= grad * lambda * wa;
                self.positions[b] += grad * lambda * wb;
            }
            for tet in &self.tets {
                let [i0, i1, i2, i3] = tet.points.map(|i| i as usize);
                let p = [self.positions[i0], self.positions[i1], self.positions[i2], self.positions[i3]];
                let grads = [
                    (p[3] - p[1]).cross(p[2] - p[1]),
                    (p[2] - p[0]).cross(p[3] - p[0]),
                    (p[3] - p[0]).cross(p[1] - p[0]),
                    (p[1] - p[0]).cross(p[2] - p[0]),
                ];
                let ids = [i0, i1, i2, i3];
                let weight: f32 = ids.iter().zip(&grads).map(|(&i, g)| self.inverse_masses[i] * g.length_squared()).sum();
                if weight < 1e-12 {
                    continue;
                }
                let volume = (p[1] - p[0]).cross(p[2] - p[0]).dot(p[3] - p[0]) / 6.0;
                let moved: f32 = ids.iter().zip(&grads).map(|(&i, g)| g.dot(self.positions[i] - self.previous[i])).sum();
                let lambda = -(6.0 * (volume - tet.rest) + slowed * moved) / ((1.0 + slowed) * weight + alpha(tet.compliance));
                for (&i, g) in ids.iter().zip(&grads) {
                    self.positions[i] += *g * lambda * self.inverse_masses[i];
                }
            }
            let mut grads = vec![Vec3::ZERO; if self.pressures.is_empty() { 0 } else { n }];
            for pressure in &self.pressures {
                grads.fill(Vec3::ZERO);
                let mut volume = 0.0;
                for t in &pressure.triangles {
                    let [a, b, c] = t.map(|i| self.positions[i as usize]);
                    grads[t[0] as usize] += b.cross(c) / 6.0;
                    grads[t[1] as usize] += c.cross(a) / 6.0;
                    grads[t[2] as usize] += a.cross(b) / 6.0;
                    volume += a.dot(b.cross(c)) / 6.0;
                }
                let weight: f32 = grads.iter().zip(&self.inverse_masses).map(|(g, w)| w * g.length_squared()).sum();
                if weight < 1e-12 {
                    continue;
                }
                let lambda = -(volume - pressure.rest * pressure.pressure.max(0.0)) / (weight + alpha(pressure.compliance));
                for ((p, g), w) in self.positions.iter_mut().zip(&grads).zip(&self.inverse_masses) {
                    *p += *g * lambda * *w;
                }
            }

            for shape in &mut self.shapes {
                let (middle, turn) = fit(&self.positions, &self.inverse_masses, &shape.points, &shape.rest, shape.turn);
                shape.turn = turn;
                let give = alpha(shape.compliance);
                // Each point's way toward its place; what of that would move the whole is taken
                // out of it, so that rounding moves nothing as a whole.
                let (mut moves, mut sum, mut weight) = (Vec::with_capacity(shape.points.len()), Vec3::ZERO, 0.0);
                for (&i, rest) in shape.points.iter().zip(&shape.rest) {
                    let w = self.inverse_masses[i as usize];
                    let toward = if w > 0.0 { (middle + turn * *rest - self.positions[i as usize]) * (w / (w + give)) } else { Vec3::ZERO };
                    if w > 0.0 {
                        sum += toward / w;
                        weight += 1.0 / w;
                    }
                    moves.push(toward);
                }
                let whole = if weight > 0.0 { sum / weight } else { Vec3::ZERO };
                for (&i, toward) in shape.points.iter().zip(moves) {
                    if self.inverse_masses[i as usize] > 0.0 {
                        self.positions[i as usize] += toward - whole;
                    }
                }
            }

            // Pins last, so what is tied stays where it is tied.
            for pin in &self.pins {
                let i = pin.point as usize;
                let w = self.inverse_masses.get(i).copied().unwrap_or(0.0);
                let (target, body) = match pin.anchor {
                    Anchor::World(at) => (at, None),
                    Anchor::On { entity, local } => match around.bodies.get(&entity) {
                        Some(body) => (body.position + body.rotation * local, Some((entity, body))),
                        None => continue,
                    },
                };
                // A body is taken as still while the soft thing steps, and is given what it was
                // pulled by afterwards.
                if w == 0.0 {
                    continue;
                }
                let error = target - self.positions[i];
                let length = error.length();
                if length < 1e-7 {
                    continue;
                }
                let lambda = length / (w + alpha(pin.compliance));
                let along = error / length;
                self.positions[i] += along * lambda * w;
                if let Some((entity, b)) = body.filter(|(_, b)| b.inverse_mass > 0.0) {
                    let impulse = -along * lambda / h;
                    let e = pushed.entry(entity).or_default();
                    e.0 += impulse;
                    e.1 += (target - b.position).cross(impulse);
                }
            }
            also(&mut self.positions, &self.inverse_masses, h);
            // ---- What it is in: pushed out, and held by friction.
            // A moving body is where it was this far into the step, not yet where the step left
            // it, so that what it runs into is pushed as fast as it goes; and as far again as it
            // has been pushed back and turned so far.
            let late = (substep + 1) as f32 * h - dt;
            let posed: Vec<(Iso, Aabb, Option<&BodyView>)> = near
                .iter()
                .map(|c| {
                    let body = c.body.and_then(|_| around.bodies.get(&c.entity));
                    let iso = match body {
                        Some(b) => {
                            let held = moving.get(&c.entity).copied().unwrap_or_default();
                            let turn = Quat::from_scaled_axis(b.angular_velocity * late + held.turned);
                            let shift = b.linear_velocity * late + held.gone;
                            let iso = Iso { position: b.position + shift + turn * (c.iso.position - b.position), rotation: (turn * c.iso.rotation).normalize() };
                            if iso.position.is_finite() && iso.rotation.is_finite() { iso } else { c.iso }
                        }
                        None => c.iso,
                    };
                    let aabb = if body.is_some() { c.shape.aabb(&iso) } else { c.aabb };
                    (iso, aabb, body)
                })
                .collect();
            for (i, p) in self.positions.iter_mut().enumerate() {
                let w = self.inverse_masses[i];
                if w == 0.0 {
                    continue;
                }
                let ball = Shape::Sphere { radius };
                let here = Aabb { min: *p - Vec3::splat(radius + collide::MARGIN), max: *p + Vec3::splat(radius + collide::MARGIN) };
                for (c, (iso, aabb, body)) in near.iter().zip(&posed) {
                    if !aabb.overlaps(&here) {
                        continue;
                    }
                    // The ground is the most touched and the plainest: it is worked out here, and
                    // whatever else by the collision code.
                    manifolds.clear();
                    let plane = match &c.shape {
                        Shape::HalfSpace { normal } => {
                            let up = iso.rotation * *normal;
                            let depth = radius - (*p - iso.position).dot(up);
                            (depth > 0.0).then_some((-up, depth))
                        }
                        shape => {
                            collide::contact(&ball, &Iso::new(*p, Quat::IDENTITY), shape, iso, &mut manifolds);
                            None
                        }
                    };
                    let found = plane.into_iter().chain(manifolds.iter().filter_map(|m| m.points.iter().map(|point| point.1).max_by(f32::total_cmp).filter(|depth| *depth > 0.0).map(|depth| (m.normal, depth))));
                    for (normal, depth) in found {
                        // The normal points from the ball into what it touches: out is the other way.
                        // Against a dynamic body, the two of them share the way out as their masses
                        // say (and how easily the body turns about where it is pushed), so that a
                        // light box is pushed away and a heavy one pushes.
                        let out = -normal;
                        let held = moving.get(&c.entity).copied().unwrap_or_default();
                        let middle = body.map_or(Vec3::ZERO, |b| b.position + b.linear_velocity * late + held.gone);
                        let arm = *p - middle;
                        let other = body.map_or(0.0, |b| {
                            let lever = arm.cross(out);
                            b.inverse_mass + lever.dot(b.inverse_inertia * lever)
                        });
                        let share = if other > 0.0 && other.is_finite() { w / (w + other) } else { 1.0 };
                        *p += out * depth * share;
                        // Friction: what it moved along the surface this substep, against how the
                        // surface moved, is taken back as far as friction allows.
                        let surface = body.map(|b| (b.velocity_at(*p) + held.sped + held.spun.cross(arm)) * h).unwrap_or(Vec3::ZERO);
                        let slid = (*p - self.previous[i]) - surface;
                        let along = slid - out * slid.dot(out);
                        let slip = along.length();
                        let mut held_back = Vec3::ZERO;
                        if slip > 1e-9 {
                            let most = s.friction.max(0.0) * depth;
                            held_back = along * ((most / slip).min(1.0) * share);
                            *p -= held_back;
                        }
                        // What it pushed against is pushed back by as much as stopped it, and
                        // dragged by as much as held it.
                        if let Some(b) = body.filter(|_| share < 1.0) {
                            let impulse = (out * depth * share - held_back) / (w * h);
                            let e = pushed.entry(c.entity).or_default();
                            e.0 -= impulse;
                            e.1 -= arm.cross(impulse);
                            let held = moving.entry(c.entity).or_default();
                            held.sped -= impulse * b.inverse_mass;
                            held.spun -= b.inverse_inertia * arm.cross(impulse);
                        }
                    }
                }
            }

            // ---- What it did is how it moves.
            for i in 0..n {
                if self.inverse_masses[i] > 0.0 {
                    self.velocities[i] = (self.positions[i] - self.previous[i]) / h;
                }
            }
        }

        // A point that came to no number is put back where it began the step, at rest.
        for i in 0..n {
            if !self.positions[i].is_finite() || !self.velocities[i].is_finite() {
                self.positions[i] = if began[i].is_finite() { began[i] } else { Vec3::ZERO };
                self.previous[i] = self.positions[i];
                self.velocities[i] = Vec3::ZERO;
            }
        }
        for (entity, (impulse, turning)) in pushed {
            if impulse.is_finite() && impulse.length_squared() > 0.0 {
                // The one place a push of all of it would turn the body as all of them did, as
                // near as one can: none along the push itself.
                let middle = around.bodies.get(&entity).map_or(Vec3::ZERO, |b| b.position);
                let off = impulse.cross(turning) / impulse.length_squared();
                let point = middle + if off.is_finite() { off } else { Vec3::ZERO };
                let held = moving.get(&entity).copied().unwrap_or_default();
                let finite = |v: Vec3| if v.is_finite() { v } else { Vec3::ZERO };
                let (moved, turned) = (finite(held.gone + held.sped * h), finite(held.turned + held.spun * h));
                // The pushes of every substep, given as one.
                pushes.push(Push { entity, impulse, point, moved, turned, turning: if turning.is_finite() { turning } else { Vec3::ZERO } });
            }
        }
        pushes
    }

    /// Writes its faces into a mesh to be drawn: one vertex for each point, normals smoothed over
    /// the faces, and `uvs` if given. Positions are relative to `origin`, the entity's place.
    pub fn draw_into(&self, mesh: &mut Mesh, origin: Vec3, uvs: Option<&[[f32; 2]]>, both_sides: bool) {
        let n = self.positions.len();
        let mut normals = vec![Vec3::ZERO; n];
        for face in &self.faces {
            let [a, b, c] = face.map(|i| i as usize);
            let normal = (self.positions[b] - self.positions[a]).cross(self.positions[c] - self.positions[a]);
            for i in [a, b, c] {
                normals[i] += normal;
            }
        }
        let sides = if both_sides { 2 } else { 1 };
        mesh.vertices.clear();
        mesh.indices.clear();
        for side in 0..sides {
            let flip = if side == 0 { 1.0 } else { -1.0 };
            for i in 0..n {
                mesh.vertices.push(Vertex {
                    position: (self.positions[i] - origin).into(),
                    normal: (normals[i].normalize_or(Vec3::Y) * flip).into(),
                    uv: uvs.and_then(|u| u.get(i)).copied().unwrap_or([0.0, 0.0]),
                    color: [1.0; 3],
                });
            }
            let base = (side * n) as u32;
            for face in &self.faces {
                match side {
                    0 => mesh.indices.extend(face.iter().map(|i| i + base)),
                    _ => mesh.indices.extend([face[0], face[2], face[1]].iter().map(|i| i + base)),
                }
            }
        }
    }
}

/// How far apart the air is asked how it moves, for what has many points, in metres.
const AIR_CELL: f32 = 1.0;

/// How the air moves at each point. Where there are many, it is asked only at the corners of
/// cells a metre across round them, and taken between those for each point: the air changes
/// over metres, not centimetres, and asking it costs.
fn air_near(points: &[Vec3], air: &Air, time: f32) -> Vec<Vec3> {
    let direct = || points.iter().map(|p| air.velocity(*p, time)).collect();
    if points.len() <= 16 || !points.iter().all(|p| p.is_finite()) {
        return direct();
    }
    let bounds = Aabb::from_points(points.iter().copied());
    let low = (bounds.min / AIR_CELL).floor();
    let span = (bounds.max / AIR_CELL).floor() - low + Vec3::splat(2.0);
    // Spread too far for cells to be worth it: each point is asked.
    if span.x * span.y * span.z > points.len() as f32 {
        return direct();
    }
    let size = span.as_uvec3();
    let index = |c: glam::UVec3| (c.x + size.x * (c.y + size.y * c.z)) as usize;
    let mut corners: Vec<Option<Vec3>> = vec![None; (size.x * size.y * size.z) as usize];
    points
        .iter()
        .map(|p| {
            let at = *p / AIR_CELL - low;
            let cell = at.floor().max(Vec3::ZERO);
            let f = (at - cell).clamp(Vec3::ZERO, Vec3::ONE);
            let cell = cell.as_uvec3().min(size - glam::UVec3::splat(2));
            let mut sum = Vec3::ZERO;
            for k in 0..8u32 {
                let step = glam::UVec3::new(k & 1, (k >> 1) & 1, (k >> 2) & 1);
                let corner = *corners[index(cell + step)].get_or_insert_with(|| air.velocity(((cell + step).as_vec3() + low) * AIR_CELL, time));
                let w = Vec3::select(step.cmpeq(glam::UVec3::ONE), f, Vec3::ONE - f);
                sum += corner * (w.x * w.y * w.z);
            }
            sum
        })
        .collect()
}

/// What a point that doesn't move weighs, to find a middle: much more than any that does.
const HELD_MASS: f32 = 1e4;

/// Where the middle of the mass of `points` is now, and how they have turned as a whole since
/// they were at `rest` about it (one place for each point; none to find the middle alone), found
/// from `guess` (Müller, Bender, Chentanez and Macklin, "A Robust Method to Extract the
/// Rotational Part of Deformations", 2016). Points that have come to one place are no turn.
pub fn fit(positions: &[Vec3], inverse_masses: &[f32], points: &[u32], rest: &[Vec3], guess: Quat) -> (Vec3, Quat) {
    let mass = |i: u32| match inverse_masses.get(i as usize).copied().unwrap_or(0.0) {
        w if w > 0.0 => 1.0 / w,
        _ => HELD_MASS,
    };
    let (sum, weight) = points.iter().fold((Vec3::ZERO, 0.0), |(sum, weight), &i| (sum + positions[i as usize] * mass(i), weight + mass(i)));
    let middle = if weight > 0.0 { sum / weight } else { Vec3::ZERO };
    if rest.len() != points.len() || !middle.is_finite() {
        return (middle, guess);
    }
    // How the points lie now against how they lay, and how they lay: the change that takes one
    // to the other most nearly is the first over the second, and its turn is what is wanted. A
    // squash alone is then no turn, however the mass lies.
    let (mut now, mut was) = (glam::Mat3::ZERO, glam::Mat3::ZERO);
    for (&i, r) in points.iter().zip(rest) {
        let (d, q) = ((positions[i as usize] - middle) * mass(i), *r * mass(i));
        now += glam::Mat3::from_cols(d * r.x, d * r.y, d * r.z);
        was += glam::Mat3::from_cols(q * r.x, q * r.y, q * r.z);
    }
    // Points that lay flat or in a line have no such change: their own lie alone is used.
    let spread = was.x_axis.length_squared() + was.y_axis.length_squared() + was.z_axis.length_squared();
    let a = match was.determinant().abs() > 1e-6 * spread.powf(1.5) {
        true => now * was.inverse(),
        false => now,
    };
    let mut turn = if guess.is_finite() && guess.length_squared() > 0.5 { guess.normalize() } else { Quat::IDENTITY };
    for _ in 0..24 {
        let r = glam::Mat3::from_quat(turn);
        let along = r.x_axis.dot(a.x_axis) + r.y_axis.dot(a.y_axis) + r.z_axis.dot(a.z_axis);
        let omega = (r.x_axis.cross(a.x_axis) + r.y_axis.cross(a.y_axis) + r.z_axis.cross(a.z_axis)) / (along.abs() + 1e-9);
        let angle = omega.length();
        if !angle.is_finite() || angle < 1e-7 {
            break;
        }
        turn = (Quat::from_axis_angle(omega / angle, angle.min(1.0)) * turn).normalize();
    }
    (middle, turn)
}

/// The rigid bodies, as soft things see them: where each is, how it moves, and how heavy it is.
pub fn gather_bodies(bodies: &Query<(Entity, &Transform, Option<&RigidBody>, Option<&Collider>)>) -> HashMap<Entity, BodyView> {
    bodies.iter().map(|(entity, transform, body, collider)| (entity, view_of(transform, body, collider))).collect()
}

/// One rigid body as soft things see it.
pub fn view_of(transform: &Transform, body: Option<&RigidBody>, collider: Option<&Collider>) -> BodyView {
    let (inverse_mass, inverse_inertia) = match (body, collider) {
        (Some(body), Some(collider)) if body.kind == super::BodyKind::Dynamic => {
            let mass = body.mass_with(collider);
            let (made, inertia) = collider.mass_properties(body.density);
            let inertia = if made > 0.0 { inertia * (mass / made) } else { Vec3::ZERO };
            let turns = Vec3::from_array(inertia.to_array().map(|i| if i > 1e-9 && i.is_finite() { 1.0 / i } else { 0.0 }));
            let axes = glam::Mat3::from_quat(transform.rotation.normalize());
            let inverse_inertia = if body.lock_rotation || !turns.is_finite() { glam::Mat3::ZERO } else { axes * glam::Mat3::from_diagonal(turns) * axes.transpose() };
            (if mass > 0.0 && mass.is_finite() { 1.0 / mass } else { 0.0 }, inverse_inertia)
        }
        _ => (0.0, glam::Mat3::ZERO),
    };
    let (linear_velocity, angular_velocity) = body.map(|b| (b.linear_velocity, b.angular_velocity)).unwrap_or_default();
    BodyView { position: transform.translation, rotation: transform.rotation, linear_velocity, angular_velocity, inverse_mass, inverse_inertia }
}

/// Gives each body the pushes soft things gave it, at the points they were given.
pub fn apply_pushes(pushes: &[Push], bodies: &mut Query<(&Transform, &mut RigidBody)>) {
    for push in pushes {
        if let Some((transform, mut body)) = bodies.get_mut(push.entity) {
            body.apply_impulse_at(push.impulse, push.point - transform.translation);
        }
    }
}

#[allow(clippy::too_many_arguments)]
/// A grid of points `across` by `down`, `spacing` apart, in the plane of `right` and `down_dir`
/// from `corner`, and its faces: what cloth starts as. Returns the faces and each point's uv.
pub fn sheet(soft: &mut Soft, corner: Vec3, right: Vec3, down_dir: Vec3, across: u32, down: u32, spacing: f32, mass_each: f32) -> (Vec<[u32; 3]>, Vec<[f32; 2]>) {
    let first = soft.positions.len() as u32;
    let mut uvs = Vec::new();
    for j in 0..down {
        for i in 0..across {
            soft.add_point(corner + right * (i as f32 * spacing) + down_dir * (j as f32 * spacing), mass_each);
            uvs.push([i as f32 / (across - 1).max(1) as f32, j as f32 / (down - 1).max(1) as f32]);
        }
    }
    let at = |i: u32, j: u32| first + j * across + i;
    let mut faces = Vec::new();
    for j in 0..down.saturating_sub(1) {
        for i in 0..across.saturating_sub(1) {
            // Alternate the diagonal so the sheet hangs evenly.
            if (i + j) % 2 == 0 {
                faces.push([at(i, j), at(i, j + 1), at(i + 1, j)]);
                faces.push([at(i + 1, j), at(i, j + 1), at(i + 1, j + 1)]);
            } else {
                faces.push([at(i, j), at(i, j + 1), at(i + 1, j + 1)]);
                faces.push([at(i, j), at(i + 1, j + 1), at(i + 1, j)]);
            }
        }
    }
    (faces, uvs)
}

/// The turn that takes +Y to `to`, for drawing a link along a rope.
pub fn turn_to(to: Vec3) -> Quat {
    Quat::from_rotation_arc(Vec3::Y, to.normalize_or(Vec3::Y))
}

/// Ropes, cloth and soft bodies: each brings its own systems.
pub struct SoftPlugin;

impl crate::app::Plugin for SoftPlugin {
    fn build(&self, app: &mut crate::app::App) {
        app.add_plugins(rope::RopePlugin).add_plugins(cloth::ClothPlugin).add_plugins(jelly::JellyPlugin);
        app.add_plugins(super::ragdoll::RagdollPlugin).add_plugins(super::breakable::BreakablePlugin).add_plugins(super::blast::BlastPlugin);
        app.add_plugins(super::smoke::SmokePlugin);
    }
}
