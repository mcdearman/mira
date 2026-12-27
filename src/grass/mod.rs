//! Grass: blades grown on the graphics card about the eye, wherever the ground says grass grows.
//!
//! Put a [`Grass`] on an entity and land without end is a meadow, thinner toward rock and sand and
//! gone from them; or, on a plain level, there is a patch of it on what is solid there. No blade
//! is stored: each is worked out from its number ([`blade`]) and from a map of the ground round
//! whoever looks, which is made on background threads as they go ([`maps`]). It moves with the
//! wind, and lies down where people walk and wheels go ([`Trodden`]).
//!
//! What the ground is it asks of [`crate::ground`].

pub mod blade;
mod draw;
mod maps;
mod soil;
mod styles;
#[cfg(test)]
mod tests;
mod trodden;

use std::{collections::HashMap, sync::Arc, time::Instant};

use glam::{Mat4, Vec2, Vec3};

pub use self::{
    styles::{Growth, GrassStyle, GrassStyles},
    trodden::Trodden,
};
use self::{
    maps::Ring,
    soil::{Soil, Thing},
};
use crate::{
    app::{App, Plugin, Stage},
    ecs::{Component, Entity, World},
    feature::Feature,
    ground::Grounds,
    physics::{
        vehicle::{Vehicle, VehicleState},
        walker::WalkerState,
        CharacterController, Collider, Iso, RigidBody, Shape,
    },
    reflect::Reflect,
    render::{Camera, Color, Sky, ViewTarget},
    tasks::{Mailbox, TaskPool},
    time::Time,
    transform::{GlobalTransform, Parent, Placing, Transform},
};

/// Grass. Over land that is worked out ([`Land`](crate::land::Land), or a game's own
/// [`Ground`](crate::ground::Ground)) it grows wherever the ground says it does; on any other
/// level, on what is solid round its entity.
#[derive(Clone, Debug, PartialEq, Reflect)]
#[reflect(name = "mira.Grass", default)]
pub struct Grass {
    /// `meadow`, `lawn`, `tussocks`, or one of the game's own.
    pub style: String,
    /// How tall the tallest of it stands, in metres.
    pub tall: f32,
    /// How thick it grows: 1 as a meadow does, and twice that for twice the blades.
    pub thick: f32,
    /// Its colour where it is fresh, and where it is dry.
    pub green: Color,
    pub straw: Color,
    /// How dry it is: 0 all fresh, 1 all straw.
    pub dry: f32,
    /// How much of what it grows on is hidden near by under old grass and moss: 0 leaves it all
    /// to be seen between the blades.
    pub thatch: f32,
    /// The colour of the ground it grows from, which it goes into far off, as far as this is
    /// opaque: at an alpha of 0 it keeps its own.
    pub ground: Color,
    /// How far off it is seen, in metres.
    pub far: f32,
    /// How far across the patch is, in metres, round its entity. At 0 it is everywhere the ground
    /// says grass grows, or a patch 40 m across where the ground says nothing.
    pub across: f32,
    /// How much the wind moves it: 0 not at all.
    pub sway: f32,
    /// How fast the wind blows, in metres a second. At 0 it is the wind of the scene's
    /// [`Sky`], or a light one where there is none.
    pub wind: f32,
    /// Which way that wind blows, in degrees clockwise from -Z as seen from above. A sky has its
    /// own.
    pub wind_toward: f32,
    /// How long it takes to stand again where it has been walked or driven over, in seconds. At 0
    /// nothing presses it down.
    pub rises: f32,
    /// How many blades are drawn for how it looks: 0.5 is half as many, each wider, and 2 is
    /// twice as many.
    pub quality: f32,
    /// A shader of the game's own that has the last word on how a blade looks, by its name in the
    /// device's library; empty for none. See `docs/GRASS.md`.
    pub shader: String,
}

impl Component for Grass {}

impl Default for Grass {
    fn default() -> Self {
        Self {
            style: "meadow".into(),
            tall: 0.62,
            thick: 1.0,
            green: Color::rgb(0.118, 0.21, 0.047),
            straw: Color::rgb(0.42, 0.34, 0.165),
            dry: 0.2,
            thatch: 1.0,
            ground: Color::rgb(0.213, 0.219, 0.088),
            far: 90.0,
            across: 0.0,
            sway: 1.0,
            wind: 0.0,
            wind_toward: 70.0,
            rises: 25.0,
            quality: 1.0,
            shader: String::new(),
        }
    }
}

impl Grass {
    /// Mown short, and green.
    pub fn lawn() -> Self {
        Self { style: "lawn".into(), tall: 0.6, dry: 0.12, thick: 1.6, far: 60.0, rises: 6.0, ..Self::default() }
    }

    /// Tall tussocks at the end of a dry summer.
    pub fn steppe() -> Self {
        Self { style: "tussocks".into(), tall: 0.95, dry: 0.75, ..Self::default() }
    }

    /// The same settings with nothing in them past reason.
    fn sound(&self) -> Self {
        let usual = Self::default();
        let within = |n: f32, low: f32, high: f32, or: f32| if n.is_finite() { n.clamp(low, high) } else { or };
        let color = |c: Color, or: Color| if c.to_vec3().is_finite() { Color { r: c.r.max(0.0), g: c.g.max(0.0), b: c.b.max(0.0), a: within(c.a, 0.0, 1.0, 1.0) } } else { or };
        Self {
            style: self.style.trim().to_owned(),
            tall: within(self.tall, 0.0, 5.0, usual.tall),
            thick: within(self.thick, 0.0, 4.0, usual.thick),
            green: color(self.green, usual.green),
            straw: color(self.straw, usual.straw),
            dry: within(self.dry, 0.0, 1.0, usual.dry),
            thatch: within(self.thatch, 0.0, 1.0, usual.thatch),
            ground: color(self.ground, usual.ground),
            far: within(self.far, 10.0, 250.0, usual.far),
            across: within(self.across, 0.0, 1e6, 0.0),
            sway: within(self.sway, 0.0, 4.0, usual.sway),
            wind: within(self.wind, 0.0, 60.0, 0.0),
            wind_toward: within(self.wind_toward, -1e4, 1e4, 0.0),
            rises: within(self.rises, 0.0, 3600.0, usual.rises),
            quality: within(self.quality, 0.05, 4.0, 1.0),
            shader: self.shader.trim().to_owned(),
        }
    }

    /// How far the wind bends it, along X and Z: a third of its height or so in a fresh one, and
    /// never so far that its tops would go into the ground.
    fn leans(&self, sky: Option<&Sky>) -> Vec2 {
        let (speed, toward) = match sky.filter(|_| self.wind <= 0.0) {
            Some(sky) => (sky.wind, sky.north + sky.wind_toward),
            None if self.wind > 0.0 => (self.wind, self.wind_toward),
            None => (BREEZE, self.wind_toward),
        };
        let speed = if speed.is_finite() { speed.clamp(0.0, 60.0) } else { 0.0 };
        let (sin, cos) = if toward.is_finite() { toward.to_radians().sin_cos() } else { (0.0, 1.0) };
        Vec2::new(sin, -cos) * (0.342 * (speed / 6.0).powf(0.8) * self.sway).min(0.95)
    }
}

/// How fast the wind blows with no sky and nothing set, in metres a second.
const BREEZE: f32 = 4.0;

/// How a [`Grass`] is getting on: worked out as it goes, to be read. Scenes don't keep it.
#[derive(Clone, Debug, Default, PartialEq, Reflect)]
#[reflect(name = "mira.GrassState", default)]
pub struct GrassState {
    /// Whether the map of the ground is there as far as grass is seen, for every camera there is.
    pub ready: bool,
    /// Pieces of that map there are, how many have been made, and how long one took on its
    /// thread, in milliseconds.
    pub tiles: u32,
    pub made: u32,
    pub tile_millis: f32,
    /// What the last picture drew of it: squares of 4 m, blades and triangles.
    pub patches: u32,
    pub blades: u32,
    pub triangles: u32,
}

impl Component for GrassState {}

/// Everything a [`Grass`] has worked out. Not saved: it is worked out again.
struct Works {
    /// Its settings, as they are now.
    set: Grass,
    /// What it grows on, and the number of that: every change to the ground has its own.
    soil: Option<Arc<Soil>>,
    number: u64,
    /// The next, while it is made, and which of the last one's places it changes.
    next: Mailbox<Option<(Arc<Soil>, Changed)>>,
    asked: Option<Asked>,
    /// The map round each camera.
    rings: HashMap<Entity, Ring>,
}

impl Component for Works {}

/// What soil was asked for.
struct Asked {
    style: Arc<dyn GrassStyle>,
    name: String,
    at: Vec3,
    across: f32,
    grounds: Grounds,
    things: u64,
    /// Whether it has come.
    made: bool,
}

/// Which places a new soil has made different.
enum Changed {
    All,
    Within(Vec<(Vec2, Vec2)>),
}

/// The solid things of the scene that stay where they are, looked over now and then for every
/// grass together.
#[derive(Default)]
struct Things {
    looked: Option<Instant>,
    /// Those that were in the same place twice running, and a number that goes up as they change.
    settled: Vec<Thing>,
    number: u64,
    /// Where they have changed, each with its number.
    changes: Vec<(u64, Vec2, Vec2)>,
    seen: Vec<Thing>,
    /// Whether all that were seen had settled.
    still: bool,
}

/// How often they are looked over, in seconds.
const LOOK: f32 = 0.4;

impl App {
    /// Adds a way for grass to grow, by a name for [`Grass::style`]: given a place in the world
    /// and what the ground is there, it says how thick, dry, tall and lush it grows. One of the
    /// same name as another takes its place.
    ///
    /// ```ignore
    /// app.add_grass("furrows", |place: Vec2, here: &Here| Growth {
    ///     thick: if (place.x / 3.0).fract().abs() < 0.5 { here.grass } else { 0.0 },
    ///     ..Default::default()
    /// });
    /// ```
    pub fn add_grass(&mut self, name: impl Into<String>, style: impl GrassStyle) -> &mut Self {
        self.init_resource::<GrassStyles>();
        self.world.resource_mut::<GrassStyles>().0.insert(name.into(), Arc::new(style));
        self
    }
}

/// The style some settings ask for, or a meadow, said once, where there is none of that name.
fn style_of(world: &mut World, name: &str) -> Arc<dyn GrassStyle> {
    world.init_resource::<GrassStyles>();
    let styles = world.resource::<GrassStyles>();
    styles.get(name).unwrap_or_else(|| {
        if !name.is_empty() {
            log::warn!("there is no grass called `{name}`, so it is a meadow; there are {}", styles.names().collect::<Vec<_>>().join(", "));
        }
        styles.get("meadow").expect("the engine has a meadow")
    })
}

/// Where an entity is in the world as of the last frame, or, if it has only just come, as it is
/// about to be worked out: to the last figure the same, or it would seem to move as it is.
fn place_of(world: &World, entity: Entity) -> Option<Mat4> {
    let (mut below, mut over) = (entity, Vec::new());
    // No deeper than any scene is: one that goes round in a ring must not hang here.
    let top = loop {
        if let Some(global) = world.get::<GlobalTransform>(below) {
            break global.0;
        }
        let Some(own) = world.get::<Transform>(below).filter(|_| over.len() < 64) else { break Mat4::IDENTITY };
        over.push(own.matrix());
        let Some(parent) = world.get::<Parent>(below) else { break Mat4::IDENTITY };
        below = parent.0;
    };
    (world.has::<GlobalTransform>(entity) || !over.is_empty()).then(|| over.iter().rev().fold(top, |top, own| top * *own))
}

/// Each thing that is solid, has no body and is not someone walking about, and where it is.
fn solid<'a>(world: &'a World) -> impl Iterator<Item = (Entity, &'a Shape, Iso)> + 'a {
    let colliders = world.storage::<Collider>();
    let entities = colliders.map_or(&[][..], |all| all.entities()).iter().copied();
    let there = entities.filter(|entity| !world.has::<RigidBody>(*entity) && !world.has::<CharacterController>(*entity));
    there.flat_map(move |entity| {
        let collider = colliders.and_then(|all| all.get(entity)).filter(|collider| !collider.sensor);
        let base = place_of(world, entity).map(|place| {
            let (_, rotation, translation) = place.to_scale_rotation_translation();
            Iso::new(translation, rotation)
        });
        let base = base.filter(|base| base.position.is_finite() && base.rotation.is_finite());
        let shapes = collider.map_or(&[][..], |collider| &collider.shapes);
        base.into_iter().flat_map(move |base| shapes.iter().map(move |(offset, shape)| (entity, shape, base.mul(offset))))
    })
}

impl Things {
    /// Looks over the scene, if it is time to.
    fn look(&mut self, world: &World) {
        let first = self.looked.is_none();
        if self.looked.is_some_and(|at| at.elapsed().as_secs_f32() < LOOK) {
            return;
        }
        self.looked = Some(Instant::now());
        // Most times nothing has changed, and to see that is quick.
        let mut had = self.seen.iter();
        let same = solid(world).all(|(entity, shape, iso)| had.next().is_some_and(|had| had.is(entity, shape, &iso)));
        if !first && self.still && same && had.next().is_none() {
            return;
        }
        let now: Vec<Thing> = solid(world).map(|(entity, shape, iso)| Thing { entity, shape: shape.clone(), iso, bounds: shape.aabb(&iso) }).collect();
        // Only what has not moved since the last look counts, so that a door does not take the grass
        // with it as it swings. What is there at the first look is all counted.
        let mut had: HashMap<Entity, Vec<&Thing>> = HashMap::new();
        self.seen.iter().for_each(|thing| had.entry(thing.entity).or_default().push(thing));
        let still = |thing: &Thing| first || had.get(&thing.entity).is_some_and(|all| all.iter().any(|had| had.same(thing)));
        let settled: Vec<Thing> = now.iter().filter(|thing| still(thing)).cloned().collect();
        self.still = settled.len() == now.len();
        if settled.len() != self.settled.len() || !settled.iter().zip(&self.settled).all(|(a, b)| a.same(b)) {
            let mut before: HashMap<Entity, Vec<&Thing>> = HashMap::new();
            self.settled.iter().for_each(|thing| before.entry(thing.entity).or_default().push(thing));
            let mut after: HashMap<Entity, Vec<&Thing>> = HashMap::new();
            settled.iter().for_each(|thing| after.entry(thing.entity).or_default().push(thing));
            let missing = |things: &[Thing], among: &HashMap<Entity, Vec<&Thing>>| {
                things.iter().filter(|thing| !among.get(&thing.entity).is_some_and(|all| all.iter().any(|other| other.same(thing)))).map(|thing| thing.bounds).collect::<Vec<_>>()
            };
            let places: Vec<_> = missing(&settled, &before).into_iter().chain(missing(&self.settled, &after)).collect();
            if !places.is_empty() {
                self.number += 1;
                self.changes.extend(places.iter().map(|bounds| (self.number, Vec2::new(bounds.min.x, bounds.min.z), Vec2::new(bounds.max.x, bounds.max.z))));
                // One who last asked long ago has all of it made again. What changed together is
                // forgotten together, or it would seem to be known where all of it was.
                if let Some(last) = self.changes.len().checked_sub(4097) {
                    let last = self.changes[last].0;
                    self.changes.retain(|(when, ..)| *when > last);
                }
            }
            self.settled = settled;
        }
        self.seen = now;
    }

    /// Where they have changed since a number, if that is still known.
    fn since(&self, number: u64) -> Option<Vec<(Vec2, Vec2)>> {
        if number == self.number {
            return Some(Vec::new());
        }
        let known = self.changes.first().is_some_and(|(first, ..)| *first <= number + 1);
        known.then(|| self.changes.iter().filter(|(when, ..)| *when > number).map(|(_, low, high)| (*low, *high)).collect())
    }
}

fn arrive(world: &mut World, entity: Entity) {
    if !world.has::<Transform>(entity) {
        world.insert(entity, Transform::IDENTITY);
    }
    let Some(set) = world.get::<Grass>(entity).map(Grass::sound) else { return };
    // Whoever puts it down may press it in the same breath.
    if set.rises > 0.0 {
        world.init_resource::<Trodden>();
    }
    world.insert(entity, GrassState::default());
    world.insert(entity, Works { set, soil: None, number: 0, next: Mailbox::default(), asked: None, rings: HashMap::new() });
}

fn leave(world: &mut World, entity: Entity) {
    world.remove::<Works>(entity);
    world.remove::<GrassState>(entity);
    draw::let_go(world, entity);
}

/// The cameras grass is kept round: the one the window shows, and those with a picture of their
/// own.
fn eyes(world: &World) -> Vec<(Entity, Vec3)> {
    let Some(cameras) = world.storage::<Camera>() else { return Vec::new() };
    let looks = |entity: Entity| cameras.get(entity).is_some_and(|camera| camera.active) || world.has::<ViewTarget>(entity);
    cameras.entities().iter().copied().filter(|entity| looks(*entity)).filter_map(|entity| Some((entity, world.get::<GlobalTransform>(entity)?.translation()))).filter(|(_, at)| at.is_finite()).collect()
}

/// Every frame, just before it is worked out where everything is.
fn follow(world: &mut World) {
    let all: Vec<Entity> = world.storage::<Grass>().map_or(Vec::new(), |all| all.entities().to_vec());
    if all.is_empty() {
        if world.contains_resource::<Things>() {
            world.remove_resource::<Things>();
            world.remove_resource::<Trodden>();
        }
        return;
    }
    let eyes = eyes(world);
    let mut things = world.remove_resource::<Things>().unwrap_or_default();
    things.look(world);
    for &entity in &all {
        // Out of the world while it is worked on, so that both can be changed.
        let Some(mut works) = world.remove::<Works>(entity) else { continue };
        works.follow(world, entity, &eyes, &things);
        world.insert(entity, works);
    }
    world.insert_resource(things);
    tread(world, &all);
}

impl Works {
    fn follow(&mut self, world: &mut World, entity: Entity, eyes: &[(Entity, Vec3)], things: &Things) {
        let Some(set) = world.get::<Grass>(entity).map(Grass::sound) else { return };
        self.set = set;
        let at = place_of(world, entity).map(|place| place.w_axis.truncate());
        self.dig(world, at.filter(|at| at.is_finite()).unwrap_or(Vec3::ZERO), things);

        let far = self.set.far;
        // With nobody to look, as until a new camera has its place, what there is stays.
        let gone: Vec<Entity> = self.rings.keys().copied().filter(|camera| !eyes.is_empty() && !eyes.iter().any(|(eye, _)| eye == camera)).collect();
        // One who begins to look as another stops may well be near them, and begins with their map.
        let mut left: Vec<Ring> = gone.iter().filter_map(|camera| self.rings.remove(camera)).collect();
        if let Some(soil) = &self.soil {
            for (camera, at) in eyes {
                let ring = self.rings.entry(*camera).or_insert_with(|| left.pop().map_or_else(|| Ring::new(far), Ring::handed_on));
                ring.reach(far);
                ring.round(Vec2::new(at.x, at.z), soil, self.number);
            }
        }
        self.tell(world, entity);
    }

    /// Has the soil made again when anything it is made of has changed. What there is stays until
    /// the new is there.
    fn dig(&mut self, world: &mut World, at: Vec3, things: &Things) {
        while let Ok(made) = self.next.try_recv() {
            if let Some(asked) = &mut self.asked {
                asked.made = true;
            }
            let Some((soil, changed)) = made else { continue };
            self.soil = Some(soil);
            self.number += 1;
            for ring in self.rings.values_mut() {
                ring.renew(self.number, |low, high| match &changed {
                    Changed::All => true,
                    // A sample further, as blades stand between samples.
                    Changed::Within(places) => places.iter().any(|(from, to)| from.cmple(high + 1.0).all() && to.cmpge(low - 1.0).all()),
                });
            }
        }
        if self.asked.as_ref().is_some_and(|asked| !asked.made) {
            return;
        }
        let grounds = world.get_resource::<Grounds>().cloned().unwrap_or_default();
        let (name, across) = (self.set.style.clone(), self.set.across);
        // A game may add a style, or put another in its place, after there is grass that names it.
        let now = world.get_resource::<GrassStyles>().and_then(|styles| styles.get(&name));
        let styled = |asked: &Asked| asked.name == name && now.as_ref().is_none_or(|now| std::ptr::addr_eq(Arc::as_ptr(now), Arc::as_ptr(&asked.style)));
        let same = |asked: &Asked| styled(asked) && asked.at == at && asked.across == across && asked.grounds.same(&grounds);
        let as_it_was = self.asked.as_ref().is_some_and(same);
        if as_it_was && self.asked.as_ref().is_some_and(|asked| asked.things == things.number) {
            return;
        }
        let style = match &self.asked {
            Some(asked) if styled(asked) => asked.style.clone(),
            _ => style_of(world, &name),
        };
        let places = self.asked.as_ref().filter(|_| as_it_was).and_then(|asked| things.since(asked.things));
        // Only those that can be anywhere near it.
        let half = if across > 0.0 { across * 0.5 } else { f32::INFINITY };
        let near = |thing: &&Thing| !matches!(thing.shape, Shape::Field(_)) && thing.bounds.min.x < at.x + half && thing.bounds.max.x > at.x - half && thing.bounds.min.z < at.z + half && thing.bounds.max.z > at.z - half;
        let standing: Vec<Thing> = things.settled.iter().filter(near).cloned().collect();
        self.asked = Some(Asked { style: style.clone(), name, at, across, grounds: grounds.clone(), things: things.number, made: false });
        TaskPool.spawn(&self.next.sender, move || {
            let made = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| Soil::new(at, across, grounds, standing, style)));
            let soil = made.map_err(|_| log::error!("no grass grows at {at}: the ground failed there")).ok()?;
            // A floor is found from its middle outward, so one thing more may cut off all beyond.
            let changed = places.filter(|_| !soil.has_floor()).map_or(Changed::All, Changed::Within);
            Some((Arc::new(soil), changed))
        });
    }

    fn tell(&self, world: &mut World, entity: Entity) {
        let settled = self.asked.as_ref().is_some_and(|asked| asked.made);
        let (made, millis) = self.rings.values().fold((0, 0.0), |(made, millis), ring| (made + ring.took.0, millis + ring.took.1));
        let Some(state) = world.get_mut::<GrassState>(entity) else { return };
        let now = GrassState {
            ready: settled && self.soil.is_some() && !self.rings.is_empty() && self.rings.values().all(Ring::ready),
            tiles: self.rings.values().map(|ring| ring.len() as u32).sum(),
            made,
            tile_millis: millis / made.max(1) as f32,
            ..state.clone()
        };
        if *state != now {
            *state = now;
        }
    }

    /// The map to draw it from for a camera: its own once there is enough of it, or that of
    /// another who is near.
    fn ring(&self, camera: Entity, eye: Vec2) -> Option<(Entity, &Ring)> {
        let there = |ring: &Ring| ring.get((eye / maps::TILE).floor().as_ivec2()).is_some();
        let own = self.rings.get(&camera).filter(|ring| ring.ready() || there(ring)).map(|ring| (camera, ring));
        own.or_else(|| self.rings.iter().map(|(camera, ring)| (*camera, ring)).find(|(_, ring)| there(ring)))
    }
}

/// Whoever and whatever has gone over grass since the last frame, and what has risen since.
fn tread(world: &mut World, all: &[Entity]) {
    let pressed = || all.iter().filter_map(|entity| world.get::<Works>(*entity)).filter(|works| works.set.rises > 0.0);
    let soils: Vec<(Arc<Soil>, f32)> = pressed().filter_map(|works| Some((works.soil.clone()?, works.set.rises))).collect();
    let longest = pressed().map(|works| works.set.rises).fold(0.0, f32::max);
    if longest <= 0.0 {
        world.remove_resource::<Trodden>();
        return;
    }
    let seconds = world.get_resource::<Time>().map_or(0.0, Time::delta_secs);
    let mut trodden = world.remove_resource::<Trodden>().unwrap_or_default();
    // Each rises as the grass does that is there: where there are two, as the slower.
    trodden.rise(seconds, |low, high| soils.iter().filter(|(soil, _)| soil.may_grow(low, high)).map(|(_, rises)| *rises).reduce(f32::max).unwrap_or(longest));
    if seconds > 0.0 {
        let on_ground = |at: Vec3| soils.iter().any(|(soil, _)| soil.height(Vec2::new(at.x, at.z)).is_some_and(|high| (at.y - high).abs() < 0.3));
        trodden.follow(world, on_ground);
    }
    world.insert_resource(trodden);
}

impl Trodden {
    /// Feet and wheels, on ground that has grass.
    fn follow(&mut self, world: &World, on_ground: impl Fn(Vec3) -> bool) {
        let flat = |at: Vec3| Vec2::new(at.x, at.z);
        let mut now = HashMap::new();
        // A long way in one frame is no way at all: it was put there.
        let from = |had: &HashMap<(Entity, u32), Vec3>, key: (Entity, u32), at: Vec3| had.get(&key).copied().filter(|from| from.distance(at) < 4.0).unwrap_or(at);
        if let Some(walkers) = world.storage::<WalkerState>() {
            for &entity in walkers.entities() {
                let (Some(state), Some(at)) = (walkers.get(entity), world.get::<Transform>(entity).map(|at| at.translation)) else { continue };
                let before = from(&self.last, (entity, 2), at);
                now.insert((entity, 2), at);
                let foot = |foot: &crate::physics::walker::FootState| foot.down.then_some(foot.at);
                let feet = [foot(&state.left), foot(&state.right)];
                let Some(level) = feet.iter().flatten().next().copied().filter(|_| state.afoot) else { continue };
                if !on_ground(level) {
                    continue;
                }
                for foot in feet.into_iter().flatten() {
                    self.press(flat(foot), 0.2, (flat(at) - flat(before)).normalize_or_zero(), 1.0);
                }
                // The legs go through what the feet step over.
                if at.distance(before) > 1e-4 {
                    self.press_along(flat(before), flat(at), 0.3, 0.8);
                }
            }
        }
        if let Some(vehicles) = world.storage::<VehicleState>() {
            for &entity in vehicles.entities() {
                let (Some(state), Some(vehicle)) = (vehicles.get(entity), world.get::<Vehicle>(entity)) else { continue };
                for (n, wheel) in state.wheels.iter().enumerate().filter(|(_, wheel)| wheel.touching) {
                    let key = (entity, 8 + n as u32);
                    let before = from(&self.last, key, wheel.at);
                    now.insert(key, wheel.at);
                    if on_ground(wheel.at) {
                        self.press_along(flat(before), flat(wheel.at), vehicle.wheel_width.clamp(0.02, 2.0) * 0.5 + 0.1, 1.0);
                    }
                }
            }
        }
        // Someone a game moves by its own controller has no feet to go by.
        if let Some(others) = world.storage::<CharacterController>() {
            for &entity in others.entities().iter().filter(|entity| !world.has::<WalkerState>(**entity)) {
                let (Some(controller), Some(at)) = (others.get(entity), world.get::<Transform>(entity).map(|at| at.translation)) else { continue };
                let before = from(&self.last, (entity, 2), at);
                now.insert((entity, 2), at);
                if controller.grounded && on_ground(at - Vec3::Y * controller.height * 0.5) {
                    self.press_along(flat(before), flat(at), controller.radius.clamp(0.05, 4.0) * 1.1, 0.9);
                }
            }
        }
        self.last = now;
    }
}

/// Grass, wherever there is physics.
pub(crate) struct GrassPlugin;

impl Plugin for GrassPlugin {
    fn build(&self, app: &mut App) {
        app.register_type::<Grass>()
            .register_unsaved_type::<GrassState>()
            .init_resource::<GrassStyles>()
            .init_resource::<Placing>()
            .on_add::<Grass>(arrive)
            .on_remove::<Grass>(leave)
            .add_systems(Stage::PreStartup, draw::begin)
            .add_systems(Stage::Prepare, draw::prepare);
        app.world.resource_mut::<Placing>().0.push(follow);
        app.add_feature(Feature::new("Grass", "A summer meadow that moves with the wind and lies down where it is walked on. Over land it grows wherever the ground would have grass, as far as one can go; on a plain level it is a patch 40 m across on what is solid where it is put. It can be a lawn or dry tussocks too.").with(Grass::default()));
    }
}
