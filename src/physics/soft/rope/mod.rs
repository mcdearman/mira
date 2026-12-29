//! Ropes, chains and cables: a line of points held by links that only pull.
//!
//! Put a [`Rope`] on an entity and it is one: it hangs from where it is tied, lies on what is
//! under it, drapes over what it falls on and streams out in the wind. Either end may be tied to a
//! place in the world, to a spot on its own entity, or to a spot on another entity: a dynamic body
//! tied on is pulled by it, and pulls it, so a crate swings on the end of a rope and a rope between
//! two bodies holds them together.
//!
//! The points are a [`Soft`](super::Soft). What the core does not have is done here, in each of
//! its substeps: the ends held on to rigid bodies (which are moved and turned as the rope pulls
//! them, and given the velocity that comes of it), the rope held at its length between its two
//! ends as a whole, and every point kept no further from a fixed end than the rope between them
//! (Kim, Chentanez and Müller's long-range attachments, 2012), so a long rope with a heavy load
//! doesn't stretch.

pub(in crate::physics::soft) mod around;
mod look;
#[cfg(test)]
mod tests;

use std::collections::HashMap;

use glam::{Mat4, Quat, Vec3};

use self::around::{within, Drawn, Heft, Rest};
use super::{Distance, Pin, Anchor, Soft, SoftSettings, Surroundings, AIR_DENSITY};
use crate::{
    app::{App, Plugin, Stage},
    assets::{Assets, Handle},
    ecs::{Component, Entity, IntoSystems, World},
    feature::Feature,
    physics::{PhysicsWorld, RigidBody},
    reflect::{NotSaved, Reflect},
    render::{Color, Material, Mesh, Mesh3d},
    transform::{Name, Parent, Transform},
};

/// The most links a rope is made of.
pub const MOST_LINKS: u32 = 160;
/// The fastest any point of a rope goes, in metres a second.
const FASTEST: f32 = 150.0;

/// What one end of a rope is tied to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Reflect)]
#[reflect(name = "mira.RopeEnd")]
pub enum RopeEnd {
    /// Nothing: it goes where it is pulled.
    #[default]
    Free,
    /// A spot in the rope's own entity's space: where the rope is put, and it goes where its
    /// entity goes.
    Here(Vec3),
    /// A place in the world.
    World(Vec3),
    /// A spot on another entity, in its own space. A dynamic body is pulled by the rope, and
    /// pulls it.
    On { entity: Entity, local: Vec3 },
}

/// How a rope is drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Reflect)]
#[reflect(name = "mira.RopeLook")]
pub enum RopeLook {
    /// A rough round rope.
    #[default]
    Rope,
    /// Iron links, each through the next and turned across it.
    Chain,
    /// Smooth steel.
    Cable,
}

/// Makes its entity a rope, a chain or a cable. As it comes it is three metres of hemp rope as
/// thick as a thumb, hanging from where it is put.
#[derive(Clone, Debug, PartialEq, Reflect)]
#[reflect(name = "mira.Rope", default)]
pub struct Rope {
    /// How long it is, in metres.
    pub length: f32,
    /// How thick it is, in metres; for a chain, how wide each link is.
    pub thickness: f32,
    /// Kilograms a metre of it weighs: hemp rope as thick as a thumb about 0.1, a chain of 8 mm
    /// wire 1.4, a steel cable of 10 mm 0.4.
    pub mass: f32,
    /// How much it stretches: how far each metre of it gives under a newton's pull, in metres. 0
    /// for not at all; a hemp rope 2e-6, a climbing rope 3e-5.
    pub stretch: f32,
    /// How stiff it is to bend, 0 to 1: 0 bends freely, as rope and chain do; 1 keeps its line as
    /// a steel bar would. A steel cable is 0.9.
    pub bend: f32,
    /// How many links it is made of: 0 for as many as its length and thickness need. More bend
    /// more finely, and cost more.
    pub links: u32,
    /// What its start and its end are tied to.
    pub start: RopeEnd,
    pub end: RopeEnd,
    /// A weight on its end, in kilograms: 0 for none. It is drawn as an iron ball.
    pub weight: f32,
    /// How much it holds on to what it lies on, 0 to 1 or so.
    pub friction: f32,
    pub look: RopeLook,
    pub color: Color,
}

impl Component for Rope {}

impl Default for Rope {
    fn default() -> Self {
        Self {
            length: 3.0,
            thickness: 0.012,
            mass: 0.1,
            stretch: 2e-6,
            bend: 0.05,
            links: 0,
            start: RopeEnd::Here(Vec3::ZERO),
            end: RopeEnd::Free,
            weight: 0.0,
            friction: 0.6,
            look: RopeLook::Rope,
            color: Color::rgb(0.42, 0.33, 0.19),
        }
    }
}

impl Rope {
    /// Three metres of iron chain, its links three centimetres across.
    pub fn chain() -> Self {
        Self { thickness: 0.03, mass: 1.4, stretch: 0.0, bend: 0.0, friction: 0.45, look: RopeLook::Chain, color: Color::rgb(0.34, 0.33, 0.32), ..Self::default() }
    }

    /// Three metres of steel cable, a centimetre thick, that keeps its line.
    pub fn cable() -> Self {
        Self { thickness: 0.01, mass: 0.4, stretch: 1e-7, bend: 0.9, friction: 0.3, look: RopeLook::Cable, color: Color::rgb(0.55, 0.56, 0.57), ..Self::default() }
    }

    /// A rope tying two entities together by the middles of them: one between two dynamic bodies
    /// holds them no further apart than `length`.
    pub fn between(a: Entity, b: Entity, length: f32) -> Self {
        Self { length, start: RopeEnd::On { entity: a, local: Vec3::ZERO }, end: RopeEnd::On { entity: b, local: Vec3::ZERO }, ..Self::default() }
    }

    /// The same, tied at spots on each, in each one's own space.
    pub fn between_spots(a: Entity, at_a: Vec3, b: Entity, at_b: Vec3, length: f32) -> Self {
        Self { start: RopeEnd::On { entity: a, local: at_a }, end: RopeEnd::On { entity: b, local: at_b }, ..Self::between(a, b, length) }
    }
}

/// What a rope's points are made from: when it changes, they are made again.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Made {
    length: f32,
    thickness: f32,
    mass: f32,
    weight: f32,
    links: u32,
}

/// A rope's settings as a step takes them: numbers, all of them, and none past reason.
#[derive(Clone, Copy, Debug)]
struct Set {
    made: Made,
    /// How far apart its points are, in metres.
    each: f32,
    stretch: f32,
    /// How stiff it is to bend, in newton square metres (its EI, as an engineer has it), if it is
    /// at all.
    bend: Option<f32>,
    start: RopeEnd,
    end: RopeEnd,
    friction: f32,
    look: RopeLook,
    color: Color,
}

impl Set {
    fn of(rope: &Rope) -> Self {
        let usual = Rope::default();
        let length = within(rope.length, 0.05, 500.0, usual.length);
        let thickness = within(rope.thickness, 0.001, 0.5, usual.thickness);
        // Points as far apart as a few thicknesses: a chain closer, since it is all hinges.
        let pitch = (thickness * if rope.look == RopeLook::Chain { 4.0 } else { 8.0 }).clamp(0.03, 0.5);
        let links = match rope.links {
            0 => (length / pitch).ceil() as u32,
            n => n,
        }
        .clamp(2, MOST_LINKS);
        let made = Made { length, thickness, mass: within(rope.mass, 1e-3, 1e3, usual.mass), weight: within(rope.weight, 0.0, 1e5, 0.0), links };
        let bend = within(rope.bend, 0.0, 1.0, 0.0);
        let end = |end: RopeEnd| match end {
            RopeEnd::World(at) if !at.is_finite() => RopeEnd::Free,
            RopeEnd::Here(at) if !at.is_finite() => RopeEnd::Here(Vec3::ZERO),
            RopeEnd::On { entity, local } if !local.is_finite() => RopeEnd::On { entity, local: Vec3::ZERO },
            end => end,
        };
        Self {
            made,
            each: length / links as f32,
            stretch: within(rope.stretch, 0.0, 0.01, usual.stretch),
            bend: (bend > 0.0).then(|| 10f32.powf(-5.0 + 6.0 * bend)),
            start: end(rope.start),
            end: end(rope.end),
            friction: within(rope.friction, 0.0, 2.0, usual.friction),
            look: rope.look,
            color: around::colour(rope.color, usual.color),
        }
    }

    fn points(&self) -> usize {
        self.made.links as usize + 1
    }
}

/// What a rope is doing: worked out each step, to be read. Scenes don't keep it.
#[derive(Clone, Debug, Default, Reflect)]
#[reflect(name = "mira.RopeState", default)]
pub struct RopeState {
    /// Where its points are in the world, from its start to its end, as of the last step.
    pub points: Vec<Vec3>,
    /// How long it is along its points, in metres: a little more than its length where it is
    /// pulled hard.
    pub stretched: f32,
    #[reflect(skip)]
    soft: Soft,
    #[reflect(skip)]
    made: Option<Made>,
    /// Where its fixed ends were at the last step, to tell one that was moved from one that jumped.
    #[reflect(skip)]
    anchors: [Option<Vec3>; 2],
    #[reflect(skip)]
    drawn: Drawn,
    /// Whether it has come to rest, and what it was last asked to be.
    #[reflect(skip)]
    rest: Rest,
    #[reflect(skip)]
    asked: Option<Rope>,
}

impl Component for RopeState {}

/// The plain look a rope was given.
struct RopeParts {
    part: Entity,
    mesh: Handle<Mesh>,
    look: RopeLook,
}

impl Component for RopeParts {}

fn arrive(world: &mut World, entity: Entity) {
    if !world.has::<Transform>(entity) {
        world.insert(entity, Transform::IDENTITY);
    }
    world.insert(entity, RopeState::default());
    let look = world.get::<Rope>(entity).map_or(RopeLook::Rope, |rope| rope.look);
    let Some(meshes) = world.get_resource_mut::<Assets<Mesh>>() else { return };
    let mesh = meshes.add(Mesh::default());
    let part = world.spawn((Transform::IDENTITY, Parent(entity), Name::new("Rope"), NotSaved, Mesh3d(mesh), material(look)));
    world.insert(entity, RopeParts { part, mesh, look });
}

fn leave(world: &mut World, entity: Entity) {
    world.remove::<RopeState>(entity);
    if let Some(parts) = world.remove::<RopeParts>(entity) {
        world.despawn(parts.part);
        if let Some(meshes) = world.get_resource_mut::<Assets<Mesh>>() {
            meshes.remove(parts.mesh);
        }
    }
}

/// Its colour is in its vertices, so a weight on it can be iron whatever the rope is.
fn material(look: RopeLook) -> Material {
    match look {
        RopeLook::Rope => Material { color: Color::WHITE, roughness: 0.92, ..Default::default() },
        RopeLook::Chain => Material { color: Color::WHITE, roughness: 0.42, metallic: 1.0, ..Default::default() },
        RopeLook::Cable => Material { color: Color::WHITE, roughness: 0.36, metallic: 0.9, ..Default::default() },
    }
}

/// What an end is tied to this step.
#[derive(Clone, Copy, Debug)]
enum Tie {
    Loose,
    /// A place that doesn't give: the world, or what isn't a dynamic body.
    Fixed(Vec3),
    /// A spot on a dynamic body.
    Body { entity: Entity, local: Vec3, heft: Heft, position: Vec3, rotation: Quat },
}

impl Tie {
    fn of(world: &World, place: Mat4, end: RopeEnd) -> Self {
        match end {
            RopeEnd::Free => Tie::Loose,
            RopeEnd::Here(local) => Tie::Fixed(place.transform_point3(local)),
            RopeEnd::World(at) => Tie::Fixed(at),
            RopeEnd::On { entity, local } => match (around::heft_of(world, entity), around::pose_now(world, entity)) {
                (Some(heft), Some((position, rotation))) => Tie::Body { entity, local, heft, position, rotation },
                _ => around::place_now(world, entity).map_or(Tie::Loose, |place| Tie::Fixed(place.transform_point3(local))),
            },
        }
    }

    fn at(&self) -> Option<Vec3> {
        match *self {
            Tie::Loose => None,
            Tie::Fixed(at) => Some(at),
            Tie::Body { local, position, rotation, .. } => Some(position + rotation * local),
        }
    }
}

/// Its points, laid from where its start is to where its end is: hanging down from one tied end,
/// or between two in a V that is as long as it is.
fn lay(set: &Set, ties: [Tie; 2], place: Mat4, down: Vec3) -> Soft {
    let made = set.made;
    let n = set.points();
    let each = set.each;
    let (start, end) = match (ties[0].at(), ties[1].at()) {
        (Some(start), Some(end)) => (start, end),
        (Some(start), None) => (start, start + down * made.length),
        (None, Some(end)) => (end + down * made.length, end),
        // Tied to nothing, it is laid out along its entity's own X, to fall as it will.
        (None, None) => (place.transform_point3(Vec3::ZERO), place.transform_point3(Vec3::ZERO) + place.transform_vector3(Vec3::X).normalize_or(Vec3::X) * made.length),
    };
    let span = start.distance(end);
    let mut soft = Soft { radius: made.thickness * 0.5, ..Default::default() };
    for i in 0..n {
        let along = i as f32 * each;
        let at = match span >= made.length - 1e-4 {
            // Tied further apart than it is long: laid straight, and stretched.
            true => start.lerp(end, i as f32 / (n - 1) as f32),
            false => {
                let half = made.length * 0.5;
                let bottom = (start + end) * 0.5 + down * ((made.length * made.length - span * span).max(0.0).sqrt() * 0.5);
                match along <= half {
                    true => start + (bottom - start).normalize_or(down) * along,
                    false => bottom + (end - bottom).normalize_or(-down) * (along - half),
                }
            }
        };
        let ends = if i == 0 || i == n - 1 { 0.5 } else { 1.0 };
        let weight = if i == n - 1 { made.weight } else { 0.0 };
        soft.add_point(at, made.mass * each * ends + weight);
    }
    for i in 0..n - 1 {
        soft.distances.push(Distance { a: i as u32, b: i as u32 + 1, rest: each, compliance: set.stretch * each, slack: true });
    }
    soft.settings = SoftSettings { substeps: (16 + made.links / 6).min(40), damping: 0.1, friction: set.friction, ..SoftSettings::default() };
    soft
}

/// A dynamic body as a rope moves and turns it within a step.
struct Moving {
    entity: Entity,
    position: Vec3,
    rotation: Quat,
    heft: Heft,
    began: (Vec3, Quat),
}

impl Moving {
    /// One over the mass it has against a pull along `along` at `arm` from its middle.
    fn give(&self, arm: Vec3, along: Vec3) -> f32 {
        let turn = arm.cross(along);
        self.heft.inverse_mass + turn.dot(self.turned_by(turn))
    }

    /// How it turns for a twist: its inverse inertia, in the world.
    fn turned_by(&self, twist: Vec3) -> Vec3 {
        self.rotation * (self.heft.inverse_inertia * (self.rotation.inverse() * twist))
    }

    /// Moved and turned by a push of `by` (kilogram metres) at `arm` from its middle.
    fn shove(&mut self, by: Vec3, arm: Vec3) {
        self.position += by * self.heft.inverse_mass;
        let spin = self.turned_by(arm.cross(by));
        self.rotation = (self.rotation + Quat::from_xyzw(spin.x, spin.y, spin.z, 0.0) * self.rotation * 0.5).normalize();
    }
}

/// One end of the rope as a whole is held at its length from the other.
#[derive(Clone, Copy)]
enum Holder {
    Fixed(Vec3),
    Body { body: usize, local: Vec3 },
}

/// Steps every rope, after the rigid bodies.
fn step_ropes(world: &mut World) {
    let ropes: Vec<Entity> = world.storage::<Rope>().map_or(Vec::new(), |all| all.entities().to_vec());
    if ropes.is_empty() {
        return;
    }
    let now = around::this_step(world);
    match world.contains_resource::<PhysicsWorld>() {
        true => world.resource_scope(|world, physics: &mut PhysicsWorld| {
            for entity in ropes {
                step_one(world, entity, &now, physics.colliders());
            }
        }),
        false => {
            for entity in ropes {
                step_one(world, entity, &now, &[]);
            }
        }
    }
}

fn step_one(world: &mut World, entity: Entity, now: &around::ThisStep, colliders: &[crate::physics::ColliderRecord]) {
    let Some(set) = world.get::<Rope>(entity).map(Set::of) else { return };
    let Some(mut state) = world.get_mut::<RopeState>(entity).map(std::mem::take) else { return };
    let place = around::place_now(world, entity).unwrap_or(Mat4::IDENTITY);
    let down = now.gravity.normalize_or(Vec3::NEG_Y);
    let ties = [Tie::of(world, place, set.start), Tie::of(world, place, set.end)];
    let n = set.points();
    if state.made != Some(set.made) || state.soft.positions.len() != n {
        state.soft = lay(&set, ties, place, down);
        state.made = Some(set.made);
        state.anchors = [None; 2];
        state.drawn = Drawn::default();
    }
    let soft = &mut state.soft;
    // What may be changed as it goes.
    soft.settings.friction = set.friction;
    for d in &mut soft.distances {
        d.compliance = set.stretch * set.each;
    }

    // A fixed end that jumped (put somewhere else, not moved) takes the rope with it.
    let ends = [0, n - 1];
    for (k, tie) in ties.iter().enumerate() {
        if let (Tie::Fixed(at), Some(was)) = (tie, state.anchors[k]) {
            if at.distance(was) > 1.0 {
                soft.translate(*at - was);
                break;
            }
        }
    }
    state.anchors = ties.map(|tie| match tie {
        Tie::Fixed(at) => Some(at),
        _ => None,
    });

    // What holds its ends: pins for what doesn't give, the bodies here.
    soft.pins.clear();
    soft.ignores.clear();
    soft.ignores.push(entity);
    let mut moving: Vec<Moving> = Vec::new();
    let mut held: Vec<(usize, usize, Vec3)> = Vec::new();
    let mut holders: Vec<Holder> = Vec::new();
    let mut reach_from: Vec<(Vec3, usize)> = Vec::new();
    for (tie, point) in ties.iter().zip(ends) {
        match *tie {
            Tie::Loose => {}
            Tie::Fixed(at) => {
                soft.pins.push(Pin { point: point as u32, anchor: Anchor::World(at), compliance: 0.0 });
                holders.push(Holder::Fixed(at));
                reach_from.push((at, point));
            }
            Tie::Body { entity: body, local, heft, position, rotation } => {
                soft.ignores.push(body);
                let index = match moving.iter().position(|m| m.entity == body) {
                    Some(index) => index,
                    None => {
                        moving.push(Moving { entity: body, position, rotation, heft, began: (position, rotation) });
                        moving.len() - 1
                    }
                };
                held.push((point, index, local));
                holders.push(Holder::Body { body: index, local });
            }
        }
    }
    // An end tied on a body is that body's to hold, and not the fixed end's.
    let on_body: Vec<usize> = held.iter().map(|(point, ..)| *point).collect();
    let tether = match holders[..] {
        [a, b] => Some((a, b)),
        _ => None,
    };

    // Left be while it is at rest and nothing about it changes.
    let middle = n / 2;
    let air = now.air.velocity(soft.positions[middle], now.time);
    let asked = world.get::<Rope>(entity).cloned();
    if state.asked != asked {
        state.rest.wake();
        state.asked = asked;
    }
    let tied: Vec3 = ties.iter().filter_map(Tie::at).sum();
    if state.rest.sleeps(world, colliders, soft.bounds().expand(0.05), tied, air) {
        if let Some(slot) = world.get_mut::<RopeState>(entity) {
            *slot = state;
        }
        return;
    }
    // Dragged by the air as a cylinder is: as the square of how fast the air goes past it.
    let past = (air - soft.velocities[middle]).length();
    soft.settings.drag = 0.5 * AIR_DENSITY * 1.2 * set.made.thickness * set.each * (past + 0.5);
    // As far as it is stretched now between its two ends, each point may be from either.
    let stretched = match (ties[0].at(), ties[1].at()) {
        (Some(a), Some(b)) => (a.distance(b) / set.made.length).clamp(1.0, 1.5),
        _ => 1.0,
    };

    let mut bodies = HashMap::new();
    around::bodies_near(world, colliders, soft.bounds().expand(0.5), &mut bodies);
    let surroundings = Surroundings { gravity: now.gravity, colliders, bodies: &bodies, air: &now.air, time: now.time };
    let (length, each, stretch, bend) = (set.made.length, set.each, set.stretch, set.bend);
    let dt = now.dt;
    let pushes = soft.step_with(dt, &surroundings, |points, weights, h| {
        let alpha = |compliance: f32| compliance / (h * h);
        // Each point kept in line with those either side of it, as stiffly as it bends: a hinge
        // between two links of length s that bends through an angle a puts the middle point s·a/2
        // off the line, and holds it there by EI·a²/(2s), so it is a spring of 4·EI/s³.
        if let Some(stiffness) = bend {
            let a = alpha(each * each * each / (4.0 * stiffness));
            for i in 0..points.len().saturating_sub(2) {
                let (w0, w1, w2) = (weights[i], weights[i + 1], weights[i + 2]);
                let weight = w1 + (w0 + w2) * 0.25;
                if weight == 0.0 {
                    continue;
                }
                let off = points[i + 1] - (points[i] + points[i + 2]) * 0.5;
                let distance = off.length();
                if distance < 1e-9 {
                    continue;
                }
                let lambda = distance / (weight + a);
                let along = off / distance;
                points[i + 1] -= along * lambda * w1;
                points[i] += along * lambda * w0 * 0.5;
                points[i + 2] += along * lambda * w2 * 0.5;
            }
        }
        // Its ends where they are tied on.
        for &(point, body, local) in &held {
            let m = &mut moving[body];
            let arm = m.rotation * local;
            let off = points[point] - (m.position + arm);
            let distance = off.length();
            if distance < 1e-7 {
                continue;
            }
            let along = off / distance;
            let lambda = distance / (weights[point] + m.give(arm, along) + alpha(stretch * each));
            points[point] -= along * lambda * weights[point];
            m.shove(along * lambda, arm);
        }
        // The rope as a whole no longer than it is, between its two ends.
        if let Some((a, b)) = tether {
            let end = |holder: Holder, moving: &[Moving]| match holder {
                Holder::Fixed(at) => (at, Vec3::ZERO, None),
                Holder::Body { body, local } => {
                    let arm = moving[body].rotation * local;
                    (moving[body].position + arm, arm, Some(body))
                }
            };
            let ((pa, arm_a, body_a), (pb, arm_b, body_b)) = (end(a, &moving), end(b, &moving));
            let apart = pb - pa;
            let distance = apart.length();
            if distance > length && body_a != body_b {
                let along = apart / distance;
                let give = |body: Option<usize>, arm: Vec3| body.map_or(0.0, |body| moving[body].give(arm, along));
                let weight = give(body_a, arm_a) + give(body_b, arm_b);
                if weight > 0.0 {
                    // The bodies were moved by what else pulls on them once this step, not in
                    // each substep as the points are: so is the rope's give taken, or it would
                    // give as many times more as there are substeps.
                    let lambda = (distance - length) / (weight + stretch * length / (h * dt));
                    if let Some(body) = body_a {
                        moving[body].shove(along * lambda, arm_a);
                    }
                    if let Some(body) = body_b {
                        moving[body].shove(-along * lambda, arm_b);
                    }
                }
            }
        }
        // No point further from a fixed end than the rope between them.
        for &(anchor, from) in &reach_from {
            for (i, point) in points.iter_mut().enumerate() {
                if weights[i] == 0.0 || on_body.contains(&i) {
                    continue;
                }
                let reach = (i as f32 - from as f32).abs() * each * stretched;
                let off = *point - anchor;
                let distance = off.length_squared();
                if distance > reach * reach && distance > 1e-12 {
                    *point = anchor + off * (reach / distance.sqrt());
                }
            }
        }
    });
    for v in &mut soft.velocities {
        *v = v.clamp_length_max(FASTEST);
    }
    state.rest.after(around::fastest(&soft.velocities), dt);

    // The bodies go where the rope took them, and as fast as that.
    for m in &moving {
        let moved = m.position - m.began.0;
        let turned = (m.rotation * m.began.1.inverse()).normalize();
        let (axis, angle) = turned.to_axis_angle();
        let angle = if angle > std::f32::consts::PI { angle - std::f32::consts::TAU } else { angle };
        if !moved.is_finite() || !angle.is_finite() {
            continue;
        }
        let asleep = world.get::<RigidBody>(m.entity).is_some_and(|body| body.is_sleeping());
        if asleep && moved.length() < 1e-4 && angle.abs() < 1e-4 {
            continue;
        }
        // In the space of what it is under, if anything.
        let over = world.get::<Parent>(m.entity).and_then(|parent| around::pose_now(world, parent.0));
        if let Some(transform) = world.get_mut::<Transform>(m.entity) {
            match over {
                Some((_, turn)) => {
                    transform.translation += turn.inverse() * moved;
                    transform.rotation = (turn.inverse() * turned * turn * transform.rotation).normalize();
                }
                None => {
                    transform.translation += moved;
                    transform.rotation = (turned * transform.rotation).normalize();
                }
            }
        }
        if let Some(body) = world.get_mut::<RigidBody>(m.entity) {
            body.linear_velocity += moved / dt;
            body.angular_velocity += axis * (angle / dt);
            body.wake();
        }
    }
    around::give_pushes(world, &pushes);

    state.points.clone_from(&state.soft.positions);
    state.stretched = state.points.windows(2).map(|p| p[0].distance(p[1])).sum();
    let points = std::mem::take(&mut state.points);
    state.drawn.keep(&points, place);
    state.points = points;
    if let Some(slot) = world.get_mut::<RopeState>(entity) {
        *slot = state;
    }
}

/// Each frame: every rope's look made from its points, between where they were at the last two
/// steps as the frame is.
fn draw_ropes(world: &mut World) {
    let ropes: Vec<Entity> = world.storage::<RopeParts>().map_or(Vec::new(), |all| all.entities().to_vec());
    if ropes.is_empty() || !world.contains_resource::<Assets<Mesh>>() {
        return;
    }
    let t = around::between_steps(world);
    let mut points = Vec::new();
    for entity in ropes {
        let (Some(rope), Some(state), Some(parts)) = (world.get::<Rope>(entity), world.get::<RopeState>(entity), world.get::<RopeParts>(entity)) else { continue };
        let set = Set::of(rope);
        state.drawn.at(t, &mut points);
        let (mesh, part, had) = (parts.mesh, parts.part, parts.look);
        // Sized in its entity's own space, which may be scaled.
        let scale = around::place_now(world, entity).map_or(1.0, |place| place.to_scale_rotation_translation().0.max_element()).max(1e-3);
        if let Some(target) = world.resource_mut::<Assets<Mesh>>().get_mut(mesh) {
            look::draw(target, &points, &look::Drawing { look: set.look, radius: set.made.thickness * 0.5 / scale, weight: set.made.weight, color: set.color, scale });
        }
        if had != set.look {
            world.insert(part, material(set.look));
            if let Some(parts) = world.get_mut::<RopeParts>(entity) {
                parts.look = set.look;
            }
        }
    }
}

pub struct RopePlugin;

impl Plugin for RopePlugin {
    fn build(&self, app: &mut App) {
        app.register_type::<Rope>()
            .register_unsaved_type::<RopeState>()
            .on_add::<Rope>(arrive)
            .on_remove::<Rope>(leave)
            .add_systems(Stage::FixedUpdate, step_ropes.after(crate::physics::STEP))
            .add_systems(Stage::PostUpdate, draw_ropes);
        app.add_feature(
            Feature::new("Rope", "Three metres of rope hanging from where it is put, with a kilogram weight on its end, so it swings when it is bumped. Tie either end to the world or to anything (mira.RopeEnd); what is dynamic swings on it and pulls it.")
                .with(Rope { weight: 1.0, ..Rope::default() })
                .lifted(3.5),
        )
        .add_feature(Feature::new("Chain", "Three metres of heavy iron chain hanging from where it is put, its links each through the next.").with(Rope { weight: 2.0, ..Rope::chain() }).lifted(3.5));
    }
}
