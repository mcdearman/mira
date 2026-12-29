//! Smoke and fire that rise, curl and drift: the air in a box round its entity, stepped as a fluid
//! (see [`grid`]), with a source in it that lets out smoke and heat, and fuel that burns.
//!
//! Put a [`Smoke`] on an entity and the box of air goes where it goes, leaning downwind so that a
//! column bent by the wind stays in it. Hot air rises and cools; smoke thins; the wind blows
//! through the box and carries both off; what is solid in it (any collider) is gone round, and
//! what moves pushes the air. Where fuel burns the air glows by how hot it is, red to orange to
//! yellow-white, and lights what is round it; as it cools it is only smoke.
//!
//! A [`Campfire`] is logs in a ring of stones as a plain look, beside a `Smoke` that burns.
//! [`puff`] lets out a puff of smoke from code, as a blast does.
//!
//! The renderer draws each box by marching rays through it (see `render/smoke.rs`).

pub mod grid;
#[cfg(test)]
mod tests;

use std::collections::HashMap;

use glam::{UVec3, Vec3};

pub use grid::{blackbody, glow_of, Around, Behaviour, Glow, Obstacle, Source, Volume, AIR_KELVIN};

use super::{soft, Air, Collider, PhysicsWorld, RigidBody};
use crate::{
    app::{App, Plugin, Stage},
    assets::Assets,
    asset_server::Model,
    ecs::{Component, Entity, IntoSystems, World},
    feature::Feature,
    prefab::PrefabInstance,
    reflect::{NotSaved, Reflect},
    render::{Color, Material, Mesh, Mesh3d, PointLight},
    time::{FixedTime, Time},
    transform::{Children, Name, Parent, Placing, Transform},
};

/// Smoke and fire in a box of air round its entity. See the module. Every setting has a good
/// default; [`Smoke::campfire`], [`Smoke::chimney`] and [`Smoke::fire`] are the three features.
#[derive(Clone, Debug, PartialEq, Reflect)]
#[reflect(name = "mira.Smoke", default)]
pub struct Smoke {
    /// Whether its source is going: when not, what is in the air drifts off and is gone.
    pub on: bool,
    /// How many cells across (and as many deep) the box of air is, 8 to 96.
    pub across: u32,
    /// How many cells tall, 8 to 160.
    pub tall: u32,
    /// How big each cell is, in metres: the smallest curl it can have is a few of these.
    pub cell: f32,
    /// How high above its entity the middle of what smokes or burns is, in metres.
    pub above: f32,
    /// How wide what smokes or burns is, as a radius in metres.
    pub radius: f32,
    /// How tall, from its middle up, in metres.
    pub height: f32,
    /// How much smoke it lets out a second: 1 makes the air it is let into as thick as smoke is.
    pub smoke: f32,
    /// How hot it makes the air it lets out, in kelvin over the air: 100 smoulders, 600 is fire.
    pub heat: f32,
    /// How much fuel it lets out a second, which burns where it is hot enough: 0 for no fire.
    pub fuel: f32,
    /// How fast what it lets out comes out upward, in metres a second.
    pub jet: f32,
    /// How much heat lifts the air: 1 as hot air rises, by how much lighter it is.
    pub lift: f32,
    /// How much the swirls in it are kept from dying away, 0 to 2: more, and it curls more.
    pub curl: f32,
    /// How fast smoke thins, a part a second.
    pub fade: f32,
    /// How fast heat is lost, a part a second.
    pub cooling: f32,
    /// How fast the air coming into the box at its windward sides is made the wind's, a part a
    /// second at the side itself: through the rest of the box the air goes as it is carried and
    /// lifted, as it would.
    pub drag: f32,
    /// How fast fuel burns where it is hot enough, a part a second.
    pub burn: f32,
    /// How much smoke burning a unit of fuel makes.
    pub soot: f32,
    /// The smoke's colour in the light: grey wood smoke, nearly white steam, black oil smoke.
    pub colour: Color,
    /// How much of what is behind a metre of thick smoke it hides, a part a metre: 10 is thick.
    pub thickness: f32,
    /// How bright the fire is, and the light it gives: 1 as it is.
    pub glow: f32,
    /// How far the box leans downwind, 0 to 1, so that a column bent over stays in it.
    pub lean: f32,
    /// How many times a second its air is stepped, 10 to 60: fewer costs less, more is smoother.
    pub rate: f32,
}

impl Component for Smoke {}

impl Default for Smoke {
    fn default() -> Self {
        Self::chimney()
    }
}

impl Smoke {
    /// Smoke going up from a chimney with a stove going well under it (some 250 kelvin over the
    /// air, out at 3.5 m/s): grey, rising straight up in still air and bending over with the wind,
    /// still climbing some metres downwind. Its box is 7 metres across and 8 tall.
    pub fn chimney() -> Self {
        Self {
            on: true,
            across: 28,
            tall: 32,
            cell: 0.25,
            above: 0.2,
            radius: 0.4,
            height: 0.3,
            smoke: 8.0,
            heat: 250.0,
            fuel: 0.0,
            jet: 3.5,
            lift: 1.0,
            curl: 0.5,
            fade: 0.05,
            cooling: 0.15,
            drag: 8.0,
            burn: 8.0,
            soot: 0.4,
            colour: Color::rgb(0.4, 0.4, 0.42),
            thickness: 8.0,
            glow: 1.0,
            lean: 1.0,
            rate: 30.0,
        }
    }

    /// A small fire, as a campfire's: flames half a metre tall over the logs and a column of
    /// smoke going up from it.
    pub fn campfire() -> Self {
        Self {
            across: 28,
            tall: 34,
            cell: 0.13,
            above: 0.12,
            radius: 0.25,
            height: 0.15,
            smoke: 3.0,
            heat: 700.0,
            fuel: 8.0,
            jet: 1.0,
            curl: 0.8,
            burn: 14.0,
            fade: 0.08,
            cooling: 0.8,
            soot: 0.5,
            thickness: 10.0,
            colour: Color::rgb(0.5, 0.5, 0.51),
            ..Self::chimney()
        }
    }

    /// A burning area, a couple of metres across: big flames, and thick smoke going up from them.
    pub fn fire() -> Self {
        Self {
            across: 28,
            tall: 32,
            cell: 0.16,
            above: 0.15,
            radius: 1.2,
            height: 0.2,
            smoke: 0.6,
            heat: 700.0,
            fuel: 2.5,
            jet: 1.2,
            curl: 1.0,
            fade: 0.1,
            cooling: 1.1,
            soot: 0.8,
            thickness: 7.0,
            colour: Color::rgb(0.2, 0.19, 0.19),
            ..Self::chimney()
        }
    }

    /// A puff with no source of its own, big enough for `amount` cubic metres of smoke: what
    /// [`puff`] lets out where no box is.
    pub fn puff_of(amount: f32) -> Self {
        let amount = if amount.is_finite() { amount.clamp(0.01, 1e4) } else { 1.0 };
        let radius = (amount * 3.0 / (4.0 * std::f32::consts::PI)).cbrt();
        Self { on: false, across: 20, tall: 28, cell: (radius * 2.6 / 20.0).clamp(0.05, 2.0), lean: 0.3, fade: 0.25, ..Self::chimney() }
    }

    /// Its settings within reason.
    pub fn sound(&self) -> Self {
        let within = |n: f32, low: f32, high: f32, or: f32| if n.is_finite() { n.clamp(low, high) } else { or };
        let usual = Self::chimney();
        let colour = |c: f32, or: f32| within(c, 0.0, 1.0, or);
        Self {
            on: self.on,
            across: self.across.clamp(8, 96),
            tall: self.tall.clamp(8, 160),
            cell: within(self.cell, 0.02, 2.0, usual.cell),
            above: within(self.above, -100.0, 100.0, usual.above),
            radius: within(self.radius, 0.0, 50.0, usual.radius),
            height: within(self.height, 0.0, 50.0, usual.height),
            smoke: within(self.smoke, 0.0, 100.0, usual.smoke),
            heat: within(self.heat, 0.0, grid::HOTTEST, usual.heat),
            fuel: within(self.fuel, 0.0, 100.0, 0.0),
            jet: within(self.jet, -20.0, 20.0, usual.jet),
            lift: within(self.lift, 0.0, 10.0, usual.lift),
            curl: within(self.curl, 0.0, 2.0, usual.curl),
            fade: within(self.fade, 0.0, 20.0, usual.fade),
            cooling: within(self.cooling, 0.0, 20.0, usual.cooling),
            drag: within(self.drag, 0.0, 50.0, usual.drag),
            burn: within(self.burn, 0.0, 100.0, usual.burn),
            soot: within(self.soot, 0.0, 10.0, usual.soot),
            colour: Color { r: colour(self.colour.r, usual.colour.r), g: colour(self.colour.g, usual.colour.g), b: colour(self.colour.b, usual.colour.b), a: 1.0 },
            thickness: within(self.thickness, 0.0, 200.0, usual.thickness),
            glow: within(self.glow, 0.0, 100.0, 1.0),
            lean: within(self.lean, 0.0, 1.0, usual.lean),
            rate: within(self.rate, 10.0, 60.0, usual.rate),
        }
    }

    /// How the air in its box behaves.
    pub fn behaviour(&self) -> Behaviour {
        let s = self.sound();
        Behaviour { lift: s.lift, curl: s.curl, fade: s.fade, cooling: s.cooling, drag: s.drag, burn: s.burn, soot: s.soot, ..Behaviour::default() }
    }

    /// How many cells its box has each way.
    pub fn cells(&self) -> UVec3 {
        let s = self.sound();
        UVec3::new(s.across, s.tall, s.across)
    }

    /// What its source lets out, from an entity at `at`.
    pub fn source(&self, at: Vec3) -> Source {
        let s = self.sound();
        let on = if s.on { 1.0 } else { 0.0 };
        Source {
            at: at + Vec3::Y * s.above,
            radius: Vec3::new(s.radius, s.height, s.radius),
            smoke: s.smoke * on,
            heat: s.heat * on,
            fuel: s.fuel * on,
            jet: Vec3::Y * s.jet * on,
        }
    }

    /// Where its box's lowest corner should be for a source at `at` in a wind: round it, leaning
    /// downwind, with a few cells of air below it.
    pub fn home(&self, at: Vec3, wind: Vec3) -> Vec3 {
        let s = self.sound();
        let extent = self.cells().as_vec3() * s.cell;
        let flat = Vec3::new(wind.x, 0.0, wind.z);
        let flat = if flat.is_finite() { flat } else { Vec3::ZERO };
        // A breeze of four metres a second leans it as far as it goes: with what smokes or burns
        // still some cells in from the side the wind comes in at, where the box lets the wind in.
        let most = (0.5 - (5.0 * s.cell + s.radius) / extent.x.max(1e-3)).clamp(0.0, 0.4);
        let lean = (flat / 4.0).clamp_length_max(1.0) * s.lean * most;
        let below = (s.height.max(s.cell) + 3.0 * s.cell - s.above).max(3.0 * s.cell);
        Vec3::new(at.x - extent.x * (0.5 - lean.x), at.y - below, at.z - extent.z * (0.5 - lean.z))
    }
}

/// A campfire's plain look: logs laid in a ring of stones. Beside a [`Smoke::campfire`], which is
/// its fire.
#[derive(Clone, Debug, PartialEq, Reflect)]
#[reflect(name = "mira.Campfire", default)]
pub struct Campfire {
    /// How many logs, 2 to 12.
    pub logs: u32,
    /// How far out the ring of stones is, in metres.
    pub radius: f32,
    pub wood: Color,
    pub stone: Color,
}

impl Component for Campfire {}

impl Default for Campfire {
    fn default() -> Self {
        Self { logs: 5, radius: 0.45, wood: Color::rgb(0.24, 0.15, 0.09), stone: Color::rgb(0.38, 0.37, 0.35) }
    }
}

impl Campfire {
    fn sound(&self) -> (u32, f32) {
        (self.logs.clamp(2, 12), if self.radius.is_finite() { self.radius.clamp(0.1, 5.0) } else { 0.45 })
    }
}

/// A box of air as it is now. Not saved: one loaded starts clean.
#[derive(Clone, Debug, Default, Reflect)]
#[reflect(name = "mira.Plume", default)]
pub struct Plume {
    /// All the smoke in it, in cubic metres of thick smoke.
    pub smoke: f32,
    /// How bright its fire is, in the sun's units a metre away: 0 for none.
    pub glowing: f32,
    #[reflect(skip)]
    pub volume: Volume,
    /// Puffs let into it that the next step puts in: where, how much and how hot.
    #[reflect(skip)]
    pub(crate) pending: Vec<(Vec3, f32, f32)>,
    /// The light its fire gives, while it has one.
    #[reflect(skip)]
    pub(crate) light: Option<Entity>,
    /// Seconds gone by since its air last stepped.
    #[reflect(skip)]
    pub(crate) owed: f32,
}

impl Component for Plume {}

/// A puff let out by [`puff`] where there was no box, which goes once it has thinned to nothing.
/// Not saved.
#[derive(Clone, Debug, Default, Reflect)]
#[reflect(name = "mira.SmokePuff", default)]
pub struct SmokePuff {
    /// Seconds since it was let out.
    pub age: f32,
}

impl Component for SmokePuff {}

/// The set smoke steps in, after the bodies have moved.
pub const SMOKE: &str = "mira.physics.smoke";

/// How bright a fire's light is for how much of it glows: a campfire's is some six lamps.
const LIGHT_PER_GLOW: f32 = 200.0;

/// Lets out a puff of smoke at a place: `amount` cubic metres of thick smoke, `heat` kelvin over
/// the air where it is thickest (some hundreds rise fast). Into the box of air that it is in, if
/// it is in one, or else in a box of its own, which goes once the smoke has thinned away.
pub fn puff(world: &mut World, at: Vec3, amount: f32, heat: f32) {
    if !at.is_finite() || amount.is_nan() || amount <= 0.0 {
        return;
    }
    let amount = amount.min(1e4);
    let into = world.storage::<Plume>().and_then(|all| all.entities().iter().copied().find(|e| all.get(*e).is_some_and(|plume| plume.volume.cell_at(at).is_some())));
    if let Some(plume) = into.and_then(|e| world.get_mut::<Plume>(e)) {
        plume.pending.push((at, amount, heat));
        return;
    }
    let smoke = Smoke::puff_of(amount);
    let extent = smoke.cells().as_vec3() * smoke.cell;
    let origin = at - Vec3::new(extent.x * 0.5, extent.y * 0.3, extent.z * 0.5);
    let mut volume = Volume::new(smoke.cells(), smoke.cell, origin);
    volume.puff(at, amount, heat);
    let entity = world.spawn((Transform::from_translation(at), smoke, SmokePuff::default(), NotSaved, Name::new("Smoke")));
    world.insert(entity, Plume { volume, ..Plume::default() });
}

/// Gives a new smoke its box of air.
fn arrive(world: &mut World, entity: Entity) {
    if !world.has::<Plume>(entity) {
        world.insert(entity, Plume::starting(entity));
    }
}

impl Plume {
    /// A new one: half of them step on the steps the other half don't, so that the work is shared
    /// out between them.
    fn starting(entity: Entity) -> Self {
        Self { owed: (entity.index() % 2) as f32 / 60.0, ..Self::default() }
    }
}

fn leave(world: &mut World, entity: Entity) {
    if let Some(light) = world.remove::<Plume>(entity).and_then(|plume| plume.light) {
        world.despawn(light);
    }
}

/// Every step after the bodies have moved: each box follows its entity, and the air in it steps.
pub(crate) fn rise(world: &mut World) {
    let Some(all) = world.storage::<Smoke>().map(|all| all.entities().to_vec()) else { return };
    if all.is_empty() {
        return;
    }
    let dt = world.get_resource::<FixedTime>().map_or(1.0 / 60.0, |fixed| fixed.timestep_secs());
    let time = world.get_resource::<Time>().map_or(0.0, |t| t.elapsed_secs());
    let air = world.get_resource::<Air>().cloned().unwrap_or_default();
    // Only what is solid and might be in a box: each box's bounds, together.
    let mut gone = Vec::new();
    for entity in all {
        let Some(smoke) = world.get::<Smoke>(entity).map(Smoke::sound) else { continue };
        let Some((at, _)) = super::breakable::where_is(world, entity) else { continue };
        let Some(mut plume) = world.remove::<Plume>(entity) else {
            world.insert(entity, Plume::starting(entity));
            continue;
        };
        // Its air steps as often as it says, but no more than a step at a time.
        plume.owed = (plume.owed + dt).min(0.1);
        if plume.owed + 1e-4 < 1.0 / smoke.rate && !plume.volume.is_empty() {
            world.insert(entity, plume);
            continue;
        }
        let dt = std::mem::take(&mut plume.owed);
        let source = smoke.source(at);
        let home = smoke.home(source.at, air.average);
        let volume = &mut plume.volume;
        // A box of another size, or one so far from where it should be that nothing in it would
        // stay, starts again there.
        let off = (home - volume.origin) / smoke.cell;
        if volume.is_empty() || volume.size != smoke.cells() || volume.cell != smoke.cell || !off.is_finite() || off.abs().cmpge(volume.size.as_vec3()).any() {
            *volume = Volume::new(smoke.cells(), smoke.cell, (home / smoke.cell).round() * smoke.cell);
        } else if off.abs().max_element() > 1.5 {
            volume.shift(off.round().as_ivec3(), air.average);
        }
        for (at, amount, heat) in plume.pending.drain(..) {
            plume.volume.puff(at, amount, heat);
        }
        let bounds = super::Aabb { min: plume.volume.origin, max: plume.volume.origin + plume.volume.extent() };
        let (obstacles, bodies) = solids_in(world, bounds, entity);
        let obstacles: Vec<Obstacle> = obstacles.iter().map(|(shape, iso, aabb, e)| Obstacle { shape, iso: *iso, aabb: *aabb, entity: *e }).collect();
        let around = Around { air: &air, time, obstacles: &obstacles, bodies: &bodies };
        plume.volume.step(dt, &smoke.behaviour(), &[source], &around);
        plume.smoke = plume.volume.total_smoke();
        plume.glowing = plume.volume.glow.power * LIGHT_PER_GLOW * smoke.glow;
        light_up(world, &mut plume);
        if let Some(passing) = world.get_mut::<SmokePuff>(entity) {
            passing.age += dt;
            // Warm air that holds no smoke is nothing to see.
            if passing.age > 1.0 && plume.smoke < 1e-4 {
                gone.push(entity);
            }
        }
        world.insert(entity, plume);
    }
    for entity in gone {
        world.despawn(entity);
    }
}

type Solids = (Vec<(super::Shape, super::Iso, super::Aabb, Entity)>, HashMap<Entity, soft::BodyView>);

/// What is solid in a box, but what is its own, and how each of those bodies moves.
fn solids_in(world: &World, bounds: super::Aabb, own: Entity) -> Solids {
    let mut shapes = Vec::new();
    let mut bodies = HashMap::new();
    let Some(physics) = world.get_resource::<PhysicsWorld>() else { return (shapes, bodies) };
    for c in physics.colliders() {
        if c.sensor || c.entity == own || !c.aabb.overlaps(&bounds) {
            continue;
        }
        shapes.push((c.shape.clone(), c.iso, c.aabb, c.entity));
        if let (Some(transform), Some(body)) = (world.get::<Transform>(c.entity), world.get::<RigidBody>(c.entity)) {
            bodies.entry(c.entity).or_insert_with(|| soft::view_of(transform, Some(body), world.get::<Collider>(c.entity)));
        }
    }
    (shapes, bodies)
}

/// A fire's light, where its flames are and as bright as they are, while it has any.
fn light_up(world: &mut World, plume: &mut Plume) {
    let glow = plume.volume.glow;
    let bright = plume.glowing;
    if bright < 0.05 || !glow.centre.is_finite() {
        if let Some(light) = plume.light.take() {
            world.despawn(light);
        }
        return;
    }
    let intensity = bright.min(5000.0);
    // Firelight on what it lights is the colour of some 1900 kelvin, yellower than the flames'
    // average heat: the hottest of them give most of the light.
    let colour = blackbody(glow.kelvin * 1.35);
    let lamp = PointLight { color: Color::rgb(colour.x, colour.y, colour.z), intensity, range: (3.0 + intensity.sqrt() * 1.5).min(60.0), shadows: false };
    match plume.light.filter(|light| world.has::<PointLight>(*light)) {
        Some(light) => {
            if let Some(place) = world.get_mut::<Transform>(light) {
                place.translation = glow.centre;
            }
            if let Some(had) = world.get_mut::<PointLight>(light) {
                *had = lamp;
            }
        }
        None => plume.light = Some(world.spawn((Transform::from_translation(glow.centre), lamp, NotSaved, Name::new("Firelight")))),
    }
}

/// What a campfire was given to look like: its parts, and the settings they were made for.
#[derive(Default)]
struct Dressed {
    seen: bool,
    made: Option<(Vec<Entity>, Campfire)>,
}

impl Component for Dressed {}

fn campfire_arrives(world: &mut World, entity: Entity) {
    if !world.has::<Transform>(entity) {
        world.insert(entity, Transform::IDENTITY);
    }
    world.insert(entity, Dressed::default());
}

fn campfire_leaves(world: &mut World, entity: Entity) {
    if let Some((parts, _)) = world.remove::<Dressed>(entity).and_then(|dressed| dressed.made) {
        for part in parts {
            world.despawn(part);
        }
    }
}

/// Every frame: each campfire's logs and stones, while it has no look of its own.
fn dress(world: &mut World) {
    let Some(all) = world.storage::<Campfire>().map(|all| all.entities().to_vec()) else { return };
    for entity in all {
        let (Some(campfire), Some(dressed)) = (world.get::<Campfire>(entity).cloned(), world.get_mut::<Dressed>(entity)) else { continue };
        let mut dressed = std::mem::take(dressed);
        if std::mem::replace(&mut dressed.seen, true) {
            let made: Vec<Entity> = dressed.made.as_ref().map_or(Vec::new(), |(parts, _)| parts.clone());
            let shows = |e: Entity| world.has::<Mesh3d>(e) || world.has::<Model>(e) || world.has::<PrefabInstance>(e);
            let own = shows(entity) || world.get::<Children>(entity).is_some_and(|below| below.iter().any(|child| !made.contains(&child) && shows(child)));
            if let Some((parts, _)) = dressed.made.take_if(|(_, was)| own || *was != campfire) {
                for part in parts {
                    world.despawn(part);
                }
            }
            if !own && dressed.made.is_none() {
                dressed.made = look_of(world, entity, &campfire).map(|parts| (parts, campfire));
            }
        }
        if let Some(kept) = world.get_mut::<Dressed>(entity) {
            *kept = dressed;
        }
    }
}

/// Logs leant together over embers, in a ring of stones.
fn look_of(world: &mut World, entity: Entity, campfire: &Campfire) -> Option<Vec<Entity>> {
    let (logs, radius) = campfire.sound();
    let meshes = world.get_resource_mut::<Assets<Mesh>>()?;
    let mut wood = Mesh::default();
    let log = Mesh::cylinder(0.045, 0.5, 9);
    for k in 0..logs {
        let around = k as f32 / logs as f32 * std::f32::consts::TAU + 0.4;
        // Each leans in toward the middle, its foot on the ground out at the embers' edge.
        let lean = glam::Quat::from_rotation_y(-around) * glam::Quat::from_rotation_z(0.95 + 0.08 * (k % 2) as f32);
        let foot = Vec3::new(around.cos(), 0.0, around.sin()) * radius * 0.45;
        let middle = foot + lean * Vec3::Y * 0.25;
        wood.append(&log, glam::Mat4::from_rotation_translation(lean, middle + Vec3::Y * 0.05));
    }
    let mut stones = Mesh::default();
    let stone = Mesh::uv_sphere(1.0, 10, 6);
    let count = ((radius * std::f32::consts::TAU / 0.16).round() as u32).clamp(6, 40);
    for k in 0..count {
        let around = k as f32 / count as f32 * std::f32::consts::TAU;
        let size = 0.07 + 0.025 * ((k * 7 % 5) as f32 / 4.0);
        let scale = Vec3::new(size * 1.2, size * 0.7, size);
        let at = Vec3::new(around.cos(), 0.0, around.sin()) * radius + Vec3::Y * size * 0.35;
        stones.append(&stone, glam::Mat4::from_scale_rotation_translation(scale, glam::Quat::from_rotation_y(around * 3.1), at));
    }
    let embers = Mesh::cylinder(radius * 0.55, 0.03, 16);
    let (wood, stones, embers) = (meshes.add(wood), meshes.add(stones), meshes.add(embers));
    let bark = Material { color: campfire.wood, roughness: 0.9, ..Default::default() };
    let rock = Material { color: campfire.stone, roughness: 0.85, ..Default::default() };
    let glowing = Material { color: Color::rgb(0.05, 0.03, 0.02), emissive: Color::rgb(2.4, 0.55, 0.12), roughness: 1.0, ..Default::default() };
    let part = |world: &mut World, mesh, look, name: &str| world.spawn((Transform::IDENTITY, Parent(entity), Name::new(name), NotSaved, Mesh3d(mesh), look));
    Some(vec![part(world, wood, bark, "Logs"), part(world, stones, rock, "Stones"), part(world, embers, glowing, "Embers")])
}

pub struct SmokePlugin;

impl Plugin for SmokePlugin {
    fn build(&self, app: &mut App) {
        app.register_type::<Smoke>()
            .register_type::<Campfire>()
            .register_unsaved_type::<Plume>()
            .register_unsaved_type::<SmokePuff>()
            .on_add::<Smoke>(arrive)
            .on_remove::<Smoke>(leave)
            .on_add::<Campfire>(campfire_arrives)
            .on_remove::<Campfire>(campfire_leaves)
            .init_resource::<Placing>()
            .add_systems(Stage::FixedUpdate, rise.after(super::STEP).in_set(SMOKE));
        app.world.resource_mut::<Placing>().0.push(dress);
        app.add_feature(Feature::new("Campfire", "A small fire of logs in a ring of stones: flames that flicker and light what is round them, and a column of smoke that rises, curls and bends with the wind.").with(Campfire::default()).with(Smoke::campfire()).standing())
            .add_feature(Feature::new("Smoke", "A column of grey smoke going up, as from a chimney or a smouldering heap: it rises, curls, drifts with the wind and goes round what is in its way.").with(Smoke::chimney()).standing())
            .add_feature(Feature::new("Fire", "An area two metres across on fire: big flames that light what is round them and thick dark smoke going up from them, blown by the wind.").with(Smoke::fire()).standing());
    }
}

/// How far a box is from where it should be, in whole cells, for tests.
#[cfg(test)]
pub(crate) fn off_home(volume: &Volume, smoke: &Smoke, at: Vec3, wind: Vec3) -> glam::IVec3 {
    ((smoke.home(smoke.source(at).at, wind) - volume.origin) / smoke.cell).round().as_ivec3()
}
