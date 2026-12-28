//! Cloth: flags, curtains, sheets and sails.
//!
//! Put a [`Cloth`] on an entity and it is a sheet of it: points a few centimetres apart in a grid,
//! held together by threads along each edge and across each fold ([`Soft::add_faces`]), pushed
//! by the air on each face as a flat plate is, and lying on, draping over and slid along whatever
//! is solid. Some of its points may be held: along its top, at its top corners, along a pole as a
//! flag's are, or wherever a game says. They are held in the space of its own entity, or of
//! another (`on`), and go wherever that goes, so a curtain on a rail that slides is drawn along,
//! and a cape follows whoever wears it.
//!
//! What falls on itself is kept off itself ([`Cloth::self_collide`]): each point is kept most of a
//! grid's width from every other point that is not next to it, so one layer can't slip between the
//! points of another.

mod draw;
#[cfg(test)]
mod tests;

use std::collections::HashMap;

use glam::{Mat4, Quat, Vec2, Vec3};

use super::{
    rope::around::{self, within, Drawn, Rest},
    Anchor, Pin, Soft, SoftSettings, Surroundings,
};
use crate::{
    app::{App, Plugin, Stage},
    assets::{Assets, Handle},
    ecs::{Component, Entity, IntoSystems, World},
    feature::Feature,
    physics::{Collider, ColliderRecord, Iso, PhysicsWorld, Shape},
    reflect::{NotSaved, Reflect},
    render::{Color, Material, Mesh, Mesh3d},
    transform::{Name, Parent, Transform},
};

/// The most points a cloth has across, and down.
pub const MOST_ACROSS: u32 = 64;
/// The fastest any point of it goes, in metres a second.
const FASTEST: f32 = 120.0;
/// How easily its threads give across their weave, against its stretch along them: woven cloth
/// is pulled out of square far more easily than it is stretched, which is how it drapes.
const SHEAR: f32 = 0.01;

/// Which of a cloth's points are held.
#[derive(Clone, Debug, Default, PartialEq, Reflect)]
#[reflect(name = "mira.ClothHeld")]
pub enum ClothHeld {
    /// None: it falls, and lies on what it falls on.
    Free,
    /// All along its top edge, as a curtain on a rail is.
    #[default]
    Top,
    /// Its top two corners, as washing on a line is.
    Corners,
    /// All along the edge nearest its entity's up axis, as a flag on its pole is.
    Pole,
    /// Those nearest these places on it, each as a fraction of the way across (x) and down (y).
    Points(Vec<Vec2>),
}

/// Makes its entity a cloth. As it comes it is a metre and a half of cotton across and a metre
/// down, hanging from its top edge, which is along its entity's X axis at its place; its front
/// faces +Z.
#[derive(Clone, Debug, PartialEq, Reflect)]
#[reflect(name = "mira.Cloth", default)]
pub struct Cloth {
    /// How wide and how tall it is, in metres.
    pub width: f32,
    pub height: f32,
    /// How far apart its points are, in metres: finer folds closer, and more to work out.
    pub spacing: f32,
    /// Kilograms a square metre: cotton about 0.15, canvas 0.4, velvet 0.3, silk 0.05.
    pub mass: f32,
    /// How easily its threads stretch, and it folds: compliances, metres a newton (0 for not at
    /// all). Silk folds as 0.2 does, cotton 0.05, canvas 0.005.
    pub stretch: f32,
    pub bend: f32,
    /// How much the air pushes on it, about 1 for cloth; 0 for not at all.
    pub lift: f32,
    /// How thick it is, in metres: how far it keeps off what it lies on.
    pub thickness: f32,
    /// How much it holds on to what it lies on, 0 to 1 or so.
    pub friction: f32,
    pub color: Color,
    /// Whether it is drawn on its back as well as its front.
    pub double_sided: bool,
    pub held: ClothHeld,
    /// What its held points are held to, which they go along with: none for its own entity.
    pub on: Option<Entity>,
    /// Whether it starts lying flat and level, its middle at its entity's place, and not hanging
    /// down from there.
    pub flat: bool,
    /// How tall a pole to bring with it for it to fly from, in metres, when it is held by its
    /// pole: 0 for none.
    pub pole: f32,
    /// Whether it is kept off itself where it folds or falls on itself. It costs a little.
    pub self_collide: bool,
}

impl Component for Cloth {}

impl Default for Cloth {
    fn default() -> Self {
        Self {
            width: 1.5,
            height: 1.0,
            spacing: 0.07,
            mass: 0.15,
            stretch: 1e-6,
            bend: 0.05,
            lift: 1.0,
            thickness: 0.004,
            friction: 0.5,
            color: Color::rgb(0.72, 0.7, 0.64),
            double_sided: true,
            held: ClothHeld::Top,
            on: None,
            flat: false,
            pole: 0.0,
            self_collide: false,
        }
    }
}

impl Cloth {
    /// A flag a metre and a half across and a metre down on a five-metre pole.
    pub fn flag() -> Self {
        Self { held: ClothHeld::Pole, pole: 5.0, spacing: 0.08, mass: 0.12, color: Color::rgb(0.55, 0.035, 0.03), ..Self::default() }
    }

    /// A heavy curtain, held along its top, that hangs to just above the floor.
    pub fn curtain() -> Self {
        Self { width: 1.4, height: 2.2, spacing: 0.07, mass: 0.3, bend: 0.02, lift: 0.7, friction: 0.6, color: Color::rgb(0.3, 0.06, 0.07), self_collide: true, ..Self::default() }
    }

    /// A bedsheet two metres square, lying flat, to fall and drape over what is under it.
    pub fn sheet() -> Self {
        Self { width: 2.0, height: 2.0, held: ClothHeld::Free, flat: true, color: Color::rgb(0.85, 0.85, 0.82), self_collide: true, ..Self::default() }
    }
}

/// What a cloth's points are made from: when it changes, they are made again.
#[derive(Clone, Debug, PartialEq)]
struct Made {
    across: u32,
    down: u32,
    size: Vec2,
    mass: f32,
    thickness: f32,
    held: Vec<u32>,
    flat: bool,
    pole: f32,
}

/// A cloth's settings as a step takes them: numbers, all of them, and none past reason.
#[derive(Clone, Debug)]
struct Set {
    made: Made,
    stretch: f32,
    bend: f32,
    lift: f32,
    friction: f32,
    color: Color,
    double_sided: bool,
    on: Option<Entity>,
    self_collide: bool,
}

impl Set {
    fn of(cloth: &Cloth) -> Self {
        let usual = Cloth::default();
        let size = Vec2::new(within(cloth.width, 0.05, 30.0, usual.width), within(cloth.height, 0.05, 30.0, usual.height));
        let spacing = within(cloth.spacing, 0.01, 2.0, usual.spacing);
        let count = |length: f32| ((length / spacing).round() as u32 + 1).clamp(2, MOST_ACROSS);
        let (across, down) = (count(size.x), count(size.y));
        let at = |i: u32, j: u32| j * across + i;
        let mut held: Vec<u32> = match &cloth.held {
            ClothHeld::Free => Vec::new(),
            ClothHeld::Top => (0..across).map(|i| at(i, 0)).collect(),
            ClothHeld::Corners => vec![at(0, 0), at(across - 1, 0)],
            ClothHeld::Pole => (0..down).map(|j| at(0, j)).collect(),
            ClothHeld::Points(places) => places
                .iter()
                .filter(|p| p.is_finite())
                .map(|p| {
                    let near = |f: f32, n: u32| (f.clamp(0.0, 1.0) * (n - 1) as f32).round() as u32;
                    at(near(p.x, across), near(p.y, down))
                })
                .collect(),
        };
        held.sort_unstable();
        held.dedup();
        let made = Made {
            across,
            down,
            size,
            mass: within(cloth.mass, 1e-3, 20.0, usual.mass),
            thickness: within(cloth.thickness, 1e-4, 0.2, usual.thickness),
            held,
            flat: cloth.flat,
            pole: if cloth.held == ClothHeld::Pole { within(cloth.pole, 0.0, 60.0, 0.0) } else { 0.0 },
        };
        Self {
            made,
            stretch: within(cloth.stretch, 0.0, 1.0, usual.stretch),
            bend: within(cloth.bend, 0.0, 100.0, usual.bend),
            lift: within(cloth.lift, 0.0, 5.0, usual.lift),
            friction: within(cloth.friction, 0.0, 2.0, usual.friction),
            color: around::colour(cloth.color, usual.color),
            double_sided: cloth.double_sided,
            on: cloth.on,
            self_collide: cloth.self_collide,
        }
    }
}

impl Made {
    /// How far apart its points are across, and down.
    fn steps(&self) -> Vec2 {
        Vec2::new(self.size.x / (self.across - 1) as f32, self.size.y / (self.down - 1) as f32)
    }

    fn pole_radius(&self) -> f32 {
        0.025 + self.pole * 0.004
    }

    /// Where its first point is, and which ways across and down go, in its entity's space.
    fn layout(&self) -> (Vec3, Vec3, Vec3) {
        match (self.flat, self.pole > 0.0) {
            (true, _) => (Vec3::new(-self.size.x * 0.5, 0.0, -self.size.y * 0.5), Vec3::X, Vec3::Z),
            // Flown from its pole, it is beside the pole from its top down.
            (false, true) => (Vec3::new(self.pole_radius() + self.thickness + 0.01, self.pole, 0.0), Vec3::X, Vec3::NEG_Y),
            (false, false) => (Vec3::new(-self.size.x * 0.5, 0.0, 0.0), Vec3::X, Vec3::NEG_Y),
        }
    }
}

/// What a cloth is doing: worked out each step, to be read. Scenes don't keep it.
#[derive(Clone, Debug, Default, Reflect)]
#[reflect(name = "mira.ClothState", default)]
pub struct ClothState {
    /// Where its points are in the world, as of the last step: row by row from its top (from its
    /// back edge, if it was laid flat), each row from left to right.
    pub points: Vec<Vec3>,
    /// How many points it has across, and down.
    pub across: u32,
    pub down: u32,
    #[reflect(skip)]
    soft: Soft,
    #[reflect(skip)]
    made: Option<Made>,
    #[reflect(skip)]
    uvs: Vec<[f32; 2]>,
    /// What its held points were held to, and where that was at the last step.
    #[reflect(skip)]
    held_to: Option<(Entity, Vec3)>,
    #[reflect(skip)]
    drawn: Drawn,
    /// Pairs of points near each other this step, to be kept apart.
    #[reflect(skip)]
    near: Vec<(u32, u32)>,
    #[reflect(skip)]
    cells: Vec<(u64, u32)>,
    /// Whether it has come to rest, and what it was last asked to be.
    #[reflect(skip)]
    rest: Rest,
    #[reflect(skip)]
    asked: Option<Cloth>,
}

impl Component for ClothState {}

/// The plain look a cloth was given.
struct ClothParts {
    part: Entity,
    mesh: Handle<Mesh>,
    /// Its colour, as last given to its material.
    color: [u32; 4],
    /// A pole made for it, and how tall it was made.
    pole: Option<(Entity, Handle<Mesh>, f32)>,
}

impl Component for ClothParts {}

fn bits(color: Color) -> [u32; 4] {
    [color.r, color.g, color.b, color.a].map(f32::to_bits)
}

fn material(color: Color) -> Material {
    Material { color, roughness: 0.88, translucency: 0.25, ..Default::default() }
}

fn arrive(world: &mut World, entity: Entity) {
    if !world.has::<Transform>(entity) {
        world.insert(entity, Transform::IDENTITY);
    }
    world.insert(entity, ClothState::default());
    let Some(set) = world.get::<Cloth>(entity).map(Set::of) else { return };
    // A pole to fly from is solid.
    if set.made.pole > 0.0 && !world.has::<Collider>(entity) {
        world.insert(entity, pole_collider(&set.made));
    }
    let Some(meshes) = world.get_resource_mut::<Assets<Mesh>>() else { return };
    let mesh = meshes.add(Mesh::default());
    let part = world.spawn((Transform::IDENTITY, Parent(entity), Name::new("Cloth"), NotSaved, Mesh3d(mesh), material(set.color)));
    world.insert(entity, ClothParts { part, mesh, color: bits(set.color), pole: None });
}

fn pole_collider(made: &Made) -> Collider {
    Collider::compound(vec![(Iso::new(Vec3::Y * made.pole * 0.5, Quat::IDENTITY), Shape::capsule(made.pole, made.pole_radius()))])
}

fn leave(world: &mut World, entity: Entity) {
    world.remove::<ClothState>(entity);
    if let Some(parts) = world.remove::<ClothParts>(entity) {
        world.despawn(parts.part);
        let mut meshes = vec![parts.mesh];
        if let Some((pole, mesh, _)) = parts.pole {
            world.despawn(pole);
            meshes.push(mesh);
        }
        if let Some(assets) = world.get_resource_mut::<Assets<Mesh>>() {
            for mesh in meshes {
                assets.remove(mesh);
            }
        }
    }
}

/// Its points, laid out in its entity's space as it is now, and its threads.
fn lay(set: &Set, place: Mat4) -> (Soft, Vec<[f32; 2]>) {
    let made = &set.made;
    let (corner, right, down) = made.layout();
    let steps = made.steps();
    let count = (made.across * made.down) as usize;
    let each = made.mass * made.size.x * made.size.y / count as f32;
    let mut soft = Soft { radius: made.thickness * 0.5, ..Default::default() };
    let mut uvs = Vec::with_capacity(count);
    // No cloth is quite flat: a few millimetres off it either way, so that it folds as it hangs
    // and falls, and doesn't stay in its own plane, as nothing but a sheet of steel would.
    let off = right.cross(down);
    let rumple = |i: u32, j: u32| {
        let h = (i.wrapping_mul(0x9e37_79b9) ^ j.wrapping_mul(0x85eb_ca6b)).wrapping_mul(0xc2b2_ae35);
        ((h >> 8) as f32 / (1u32 << 24) as f32 - 0.5) * 0.004
    };
    for j in 0..made.down {
        for i in 0..made.across {
            let local = corner + right * (i as f32 * steps.x) + down * (j as f32 * steps.y) + off * rumple(i, j);
            soft.add_point(place.transform_point3(local), each);
            uvs.push([i as f32 / (made.across - 1) as f32, j as f32 / (made.down - 1) as f32]);
        }
    }
    let at = |i: u32, j: u32| j * made.across + i;
    let mut faces = Vec::with_capacity(count * 2);
    for j in 0..made.down - 1 {
        for i in 0..made.across - 1 {
            // The diagonal turned each square, so it hangs and folds the same either way.
            if (i + j) % 2 == 0 {
                faces.push([at(i, j), at(i, j + 1), at(i + 1, j)]);
                faces.push([at(i + 1, j), at(i, j + 1), at(i + 1, j + 1)]);
            } else {
                faces.push([at(i, j), at(i, j + 1), at(i + 1, j + 1)]);
                faces.push([at(i, j), at(i + 1, j + 1), at(i + 1, j)]);
            }
        }
    }
    soft.add_faces(&faces, set.stretch, set.bend);
    // A fold across a square's diagonal is held by the threads either side of it as well: the
    // bends across the diagonals are left out, which costs a third less and lets it drape.
    let across_diagonal = steps.length() * 1.1;
    soft.bends.retain(|bend| bend.rest > across_diagonal);
    give(&mut soft, set, steps);
    soft.settings = SoftSettings { substeps: 12, damping: 0.6, friction: set.friction, lift: set.lift, ..SoftSettings::default() };
    (soft, uvs)
}

/// How easily each thread stretches: those across a square, against the weave, more easily.
fn give(soft: &mut Soft, set: &Set, steps: Vec2) {
    let along = steps.max_element() * 1.05;
    for d in &mut soft.distances {
        d.compliance = if d.rest > along { set.stretch + SHEAR } else { set.stretch };
    }
}

/// Steps every cloth, after the rigid bodies.
fn step_cloths(world: &mut World) {
    let cloths: Vec<Entity> = world.storage::<Cloth>().map_or(Vec::new(), |all| all.entities().to_vec());
    if cloths.is_empty() {
        return;
    }
    let now = around::this_step(world);
    match world.contains_resource::<PhysicsWorld>() {
        true => world.resource_scope(|world, physics: &mut PhysicsWorld| {
            for entity in cloths {
                step_one(world, entity, &now, physics.colliders());
            }
        }),
        false => {
            for entity in cloths {
                step_one(world, entity, &now, &[]);
            }
        }
    }
}

fn step_one(world: &mut World, entity: Entity, now: &around::ThisStep, colliders: &[ColliderRecord]) {
    let Some(set) = world.get::<Cloth>(entity).map(Set::of) else { return };
    let Some(mut state) = world.get_mut::<ClothState>(entity).map(std::mem::take) else { return };
    let place = around::place_now(world, entity).unwrap_or(Mat4::IDENTITY);
    if state.made.as_ref() != Some(&set.made) {
        (state.soft, state.uvs) = lay(&set, place);
        (state.across, state.down) = (set.made.across, set.made.down);
        state.made = Some(set.made.clone());
        state.held_to = None;
        state.drawn = Drawn::default();
    }
    let soft = &mut state.soft;
    // What may be changed as it goes.
    soft.settings.friction = set.friction;
    soft.settings.lift = set.lift;
    give(soft, &set, set.made.steps());
    for b in &mut soft.bends {
        b.compliance = set.bend;
    }

    // What its held points are held to, and where that is now. What is gone holds nothing.
    let to = match set.on {
        Some(other) => world.contains_entity(other).then_some(other),
        None => Some(entity),
    };
    let target = to.and_then(|to| around::view_of(world, to).map(|view| (to, view)));

    // Left be while it is at rest and nothing about it changes.
    let asked = world.get::<Cloth>(entity).cloned();
    if state.asked != asked {
        state.rest.wake();
        state.asked = asked;
    }
    let held = target.map_or(Vec3::ZERO, |(_, view)| view.position + view.rotation * Vec3::ONE);
    let air = now.air.velocity(soft.centre(), now.time);
    if state.rest.sleeps(world, colliders, soft.bounds().expand(0.05), held, air) {
        if let Some(slot) = world.get_mut::<ClothState>(entity) {
            *slot = state;
        }
        return;
    }

    let mut bodies = HashMap::new();
    if target.is_none() {
        soft.pins.clear();
        state.held_to = None;
    }
    if let Some((to, view)) = target {
        bodies.insert(to, view);
        match state.held_to {
            // Held to something new: held where they are on it now.
            Some((was, _)) if was != to => soft.pins.clear(),
            // Put somewhere else, not moved: it goes too.
            Some((_, at)) if at.distance(view.position) > 1.0 => soft.translate(view.position - at),
            _ => {}
        }
        if soft.pins.is_empty() && !set.made.held.is_empty() {
            let back = view.rotation.inverse();
            for &point in &set.made.held {
                let local = back * (soft.positions[point as usize] - view.position);
                soft.pins.push(Pin { point, anchor: Anchor::On { entity: to, local }, compliance: 0.0 });
            }
        }
        state.held_to = Some((to, view.position));
    }
    around::bodies_near(world, colliders, soft.bounds().expand(0.5), &mut bodies);

    // Pairs of points near enough to touch by the end of the step, and not next to each other.
    state.near.clear();
    // Kept further apart than half a square's diagonal, or one layer would slip between the
    // points of another.
    let apart = (set.made.steps().max_element() * 0.8).max(set.made.thickness);
    if set.self_collide {
        let fastest = soft.velocities.iter().map(|v| v.length_squared()).fold(0.0f32, f32::max).sqrt();
        let reach = apart + (fastest * now.dt * 2.0).min(0.2);
        near_pairs(&soft.positions, set.made.across, reach, &mut state.cells, &mut state.near);
    }
    let near = &state.near;
    let surroundings = Surroundings { gravity: now.gravity, colliders, bodies: &bodies, air: &now.air, time: now.time };
    let pushes = soft.step_with(now.dt, &surroundings, |points, weights, _| {
        for &(a, b) in near {
            let (a, b) = (a as usize, b as usize);
            let (wa, wb) = (weights[a], weights[b]);
            let between = points[b] - points[a];
            let distance = between.length();
            if distance >= apart || distance < 1e-9 || wa + wb == 0.0 {
                continue;
            }
            let push = between / distance * ((apart - distance) / (wa + wb));
            points[a] -= push * wa;
            points[b] += push * wb;
        }
    });
    for v in &mut soft.velocities {
        *v = v.clamp_length_max(FASTEST);
    }
    state.rest.after(around::fastest(&soft.velocities), now.dt);
    around::give_pushes(world, &pushes);

    state.points.clone_from(&state.soft.positions);
    state.drawn.keep(&state.soft.positions, place);
    if let Some(slot) = world.get_mut::<ClothState>(entity) {
        *slot = state;
    }
}

/// Every pair of points less than `reach` apart that are not next to each other in the grid,
/// found by sorting them into cells `reach` wide.
fn near_pairs(points: &[Vec3], across: u32, reach: f32, cells: &mut Vec<(u64, u32)>, into: &mut Vec<(u32, u32)>) {
    let cell = |p: Vec3| (p / reach).floor().as_ivec3();
    let key = |c: glam::IVec3| ((c.x as u64 & 0x1f_ffff) << 42) | ((c.y as u64 & 0x1f_ffff) << 21) | (c.z as u64 & 0x1f_ffff);
    cells.clear();
    cells.extend(points.iter().enumerate().filter(|(_, p)| p.is_finite()).map(|(i, p)| (key(cell(*p)), i as u32)));
    cells.sort_unstable();
    let reach2 = reach * reach;
    for (i, p) in points.iter().enumerate() {
        if !p.is_finite() {
            continue;
        }
        let here = cell(*p);
        let (gi, gj) = (i as u32 % across, i as u32 / across);
        for dx in -1..=1 {
            for dy in -1..=1 {
                for dz in -1..=1 {
                    let k = key(here + glam::IVec3::new(dx, dy, dz));
                    let start = cells.partition_point(|(c, _)| *c < k);
                    for &(c, j) in &cells[start..] {
                        if c != k {
                            break;
                        }
                        if j as usize <= i {
                            continue;
                        }
                        let (oi, oj) = (j % across, j / across);
                        if oi.abs_diff(gi) <= 1 && oj.abs_diff(gj) <= 1 {
                            continue;
                        }
                        if points[j as usize].distance_squared(*p) < reach2 {
                            into.push((i as u32, j));
                        }
                    }
                }
            }
        }
    }
}

/// Each frame: every cloth's look made from its points, between where they were at the last two
/// steps as the frame is; and a pole for those that are flown from one.
fn draw_cloths(world: &mut World) {
    let cloths: Vec<Entity> = world.storage::<ClothParts>().map_or(Vec::new(), |all| all.entities().to_vec());
    if cloths.is_empty() || !world.contains_resource::<Assets<Mesh>>() {
        return;
    }
    let t = around::between_steps(world);
    let mut points = Vec::new();
    for entity in cloths {
        let (Some(cloth), Some(state), Some(parts)) = (world.get::<Cloth>(entity), world.get::<ClothState>(entity), world.get::<ClothParts>(entity)) else { continue };
        let set = Set::of(cloth);
        let (mesh, part, had, pole) = (parts.mesh, parts.part, parts.color, parts.pole);
        let faces = state.soft.faces.clone();
        let uvs = state.uvs.clone();
        state.drawn.at(t, &mut points);
        if points.len() == uvs.len() {
            if let Some(target) = world.resource_mut::<Assets<Mesh>>().get_mut(mesh) {
                draw::sheet(target, &points, &faces, &uvs, set.double_sided);
            }
        }
        if had != bits(set.color) {
            world.insert(part, material(set.color));
        }
        // Its pole, made again when it is made taller or shorter.
        let wanted = set.made.pole;
        let pole = match pole {
            Some((part, mesh, tall)) if tall == wanted => Some((part, mesh, tall)),
            had => {
                if let Some((part, mesh, _)) = had {
                    world.despawn(part);
                    world.resource_mut::<Assets<Mesh>>().remove(mesh);
                }
                (wanted > 0.0).then(|| {
                    let mesh = world.resource_mut::<Assets<Mesh>>().add(draw::pole(wanted, set.made.pole_radius()));
                    let look = Material { color: Color::rgb(0.8, 0.8, 0.78), roughness: 0.35, metallic: 0.6, ..Default::default() };
                    (world.spawn((Transform::IDENTITY, Parent(entity), Name::new("Pole"), NotSaved, Mesh3d(mesh), look)), mesh, wanted)
                })
            }
        };
        if let Some(parts) = world.get_mut::<ClothParts>(entity) {
            parts.color = bits(set.color);
            parts.pole = pole;
        }
    }
}

pub struct ClothPlugin;

impl Plugin for ClothPlugin {
    fn build(&self, app: &mut App) {
        app.register_type::<Cloth>()
            .register_unsaved_type::<ClothState>()
            .on_add::<Cloth>(arrive)
            .on_remove::<Cloth>(leave)
            .add_systems(Stage::FixedUpdate, step_cloths.after(crate::physics::STEP))
            .add_systems(Stage::PostUpdate, draw_cloths);
        app.add_feature(Feature::new("Flag", "A flag on a five-metre pole, flying in the day's wind and hanging still when there is none.").with(Cloth::flag()).standing())
            .add_feature(Feature::new("Curtain", "A heavy curtain held along its top, that sways in a draught and is pushed aside by whatever walks through it.").with(Cloth::curtain()).lifted(2.3))
            .add_feature(Feature::new("Sheet", "A bedsheet two metres square that falls and drapes over whatever is under it: a table, a box, a body.").with(Cloth::sheet()).lifted(1.6));
    }
}
