//! Water that works as it comes: a pond, a lake or a sea.
//!
//! Put a [`Lake`] on an entity and there is water there: it fills what lies lower than its level
//! round its place, and on level ground there is a pond with a bank of earth round it ([`fill`]).
//! It is drawn by the engine's [`Water`], and by itself it does what water does: what is light
//! floats in it, what is heavy sinks slowly, people wade and are held up, and all of them stir it
//! ([`touch`]). A game that would rather do all of that itself has [`Water`] and
//! [`Ripples`](crate::render::Ripples) alone, and none of this.

mod fill;
pub(crate) mod flow;
mod stream;
#[cfg(test)]
mod tests;
mod touch;

use std::{sync::Arc, time::Instant};

use glam::{Vec2, Vec3};

pub use stream::Spring;
pub(crate) use touch::{bear, wades, FLOATS};
pub use touch::InWater;
use touch::pieces;

use self::fill::{Filled, Laid, Level, Made, Wanted};
use crate::{
    app::{App, Plugin, Stage},
    assets::{Assets, Handle},
    ecs::{Component, Entity, World},
    feature::Feature,
    ground::Grounds,
    physics::{things::{Thing, Things}, Collider, Field, Grown, RigidBody, Shape},
    reflect::{NotSaved, Reflect},
    render::{surfaces::MadeOf, Camera, Color, Material, Mesh, Mesh3d, NotShadowCaster, Sky, Water, Waves, ViewTarget},
    tasks::{Mailbox, TaskPool},
    transform::{place_of, GlobalTransform, Name, Placing, Transform},
};

/// Water, standing `deep` metres over the place of its entity and filling what lies lower round
/// it: a pond as it comes. How its entity is turned or scaled is not heeded.
#[derive(Clone, Debug, PartialEq, Reflect)]
#[reflect(name = "mira.Lake", default)]
pub struct Lake {
    /// `lake`, a little green; `clear`, as a spring or a tank is; or `sea`, which runs up its
    /// shores.
    pub kind: String,
    /// How far across it may go, in metres, up to 4000. At 0 it is everywhere, as a sea is.
    pub across: f32,
    /// How high it stands over the place of its entity, in metres. At 0 its entity is at its level.
    pub deep: f32,
    /// What the bank is made of that is put up where nothing else would hold it, by the names
    /// [`MadeOf`] has; empty for none.
    pub bank: String,
    /// Another number, a pond of another outline.
    pub seed: u32,
    /// How rough the wind makes it: 1 as it would be there, 0 for a mirror.
    pub rough: f32,
    /// How clear it is: 2 to see twice as far down as its kind lets one.
    pub clear: f32,
    /// The colour of a white bottom under a metre of it, and the colour where no bottom is seen. At
    /// an alpha of 0 they are its kind's own.
    pub shallow: Color,
    pub bottomless: Color,
    /// Whether it flows, as water does: it sloshes, runs out where its bank is broken, is fed by a
    /// [`Spring`] in it, and is heaped up and borne away by what goes through it.
    pub flows: bool,
}

impl Component for Lake {}

impl Default for Lake {
    fn default() -> Self {
        let own = Color { a: 0.0, ..Color::BLACK };
        Self { kind: "lake".into(), across: 26.0, deep: 0.6, bank: "soil".into(), seed: 0, rough: 1.0, clear: 1.0, shallow: own, bottomless: own, flows: false }
    }
}

impl Lake {
    /// Clear water in something that is there to hold it.
    pub fn pool() -> Self {
        Self { kind: "clear".into(), bank: String::new(), ..Self::default() }
    }

    /// The sea, at the height of its entity and as far as one can see.
    pub fn sea() -> Self {
        Self { kind: "sea".into(), across: 0.0, deep: 0.0, ..Self::default() }
    }

    /// The same settings with nothing in them past reason.
    fn sound(&self) -> Self {
        let usual = Self::default();
        let within = |n: f32, low: f32, high: f32, or: f32| if n.is_finite() { n.clamp(low, high) } else { or };
        let color = |c: Color| if c.to_vec3().is_finite() && c.a.is_finite() { Color { r: c.r.clamp(0.0, 1.0), g: c.g.clamp(0.0, 1.0), b: c.b.clamp(0.0, 1.0), a: c.a.clamp(0.0, 1.0) } } else { usual.shallow };
        Self {
            kind: self.kind.trim().to_ascii_lowercase(),
            across: if self.across <= 0.0 { 0.0 } else { within(self.across, 1.0, 4000.0, usual.across) },
            deep: within(self.deep, 0.0, 500.0, usual.deep),
            bank: self.bank.trim().to_owned(),
            seed: self.seed,
            rough: within(self.rough, 0.0, 4.0, 1.0),
            clear: within(self.clear, 0.02, 50.0, 1.0),
            shallow: color(self.shallow),
            bottomless: color(self.bottomless),
            flows: self.flows && self.across > 0.0,
        }
    }

    fn water(&self, mesh: Handle<Mesh>) -> Water {
        let own = match self.kind.as_str() {
            "clear" => Water::clear(mesh),
            "sea" => Water::sea(mesh),
            _ => Water::lake(mesh),
        };
        let part = |a: f32, b: Color, c: Color| Color::rgb(b.r + (c.r - b.r) * a, b.g + (c.g - b.g) * a, b.b + (c.b - b.b) * a);
        let mut water = own;
        if self.shallow.a > 0.0 || self.bottomless.a > 0.0 {
            // What its kind looks like, said as it is said here.
            let takes = |c: fn(&Color) -> f32| c(&own.absorbs) + c(&own.scatters);
            let all = [takes(|c| c.r), takes(|c| c.g), takes(|c| c.b)];
            let [r, g, b] = all.map(|takes| (-2.0 * takes).exp());
            let shallow = part(self.shallow.a, Color::rgb(r, g, b), self.shallow);
            let gives = |gives: f32, takes: f32| gives / (4.0 * takes);
            let deep = part(self.bottomless.a, Color::rgb(gives(own.scatters.r, all[0]), gives(own.scatters.g, all[1]), gives(own.scatters.b, all[2])), self.bottomless);
            water = own.colored(shallow, deep, 1.0);
        }
        let less = |c: Color| Color::rgb(c.r / self.clear, c.g / self.clear, c.b / self.clear);
        // On a pond the wind has no room to raise much.
        let room = if self.across > 0.0 { 0.3 + 0.7 * crate::noise::smoothstep(8.0, 400.0, self.across) } else { 1.0 };
        Water { absorbs: less(water.absorbs), scatters: less(water.scatters), waves: self.rough * room, sounded: true, flowing: self.flows, ..water }
    }
}

/// How a [`Lake`] is getting on: worked out as it goes, to be read. Scenes don't keep it.
#[derive(Clone, Debug, Default, PartialEq, Reflect)]
#[reflect(name = "mira.LakeState", default)]
pub struct LakeState {
    /// Whether it is there as its settings now have it.
    pub ready: bool,
    /// The height it stands at, in the world, and how deep it is where it is deepest.
    pub level: f32,
    pub deepest: f32,
    /// Whether a bank was put up for it.
    pub banked: bool,
    /// How long it last took to be worked out, in milliseconds, on a thread of its own.
    pub millis: f32,
}

impl Component for LakeState {}

/// The sea of a [`Land`](crate::land::Land), which itself says of every place how high that stands;
/// and how far off the land is made.
pub(crate) struct OfLand {
    pub far: f32,
}

impl Component for OfLand {}

/// Where there is water, for all that asks: see [`at`].
#[derive(Clone)]
enum There {
    Lake(Arc<Filled>),
    /// Everywhere, at a height, but where the ground is higher.
    Sea(f32, Grounds),
    /// Where it flows, as high as it now stands.
    Flow(Arc<flow::Flow>),
}

impl There {
    /// How high it stands over or under a place that is no lower than its bed.
    fn at(&self, at: Vec3) -> Option<f32> {
        let place = Vec2::new(at.x, at.z);
        match self {
            Self::Lake(filled) => (filled.is_at(place) && filled.is_over_bed(place, at.y)).then_some(filled.level),
            Self::Sea(level, grounds) => grounds.height(place).is_none_or(|high| high < *level).then_some(*level),
            Self::Flow(flow) => flow.here(place).filter(|here| here.depth > flow::WET && at.y > here.level - here.depth - 0.4 - flow.cell).map(|here| here.level),
        }
    }

    /// How fast it goes at a place, over `x` and `z`.
    fn moving(&self, at: Vec3) -> Vec2 {
        match self {
            Self::Flow(flow) => flow.here(Vec2::new(at.x, at.z)).filter(|here| here.depth > flow::WET).map_or(Vec2::ZERO, |here| here.moving),
            _ => Vec2::ZERO,
        }
    }
}

/// All the water there is. A resource, only while there is some.
#[derive(Default)]
struct Waters(Vec<(Entity, There)>);

impl Waters {
    fn at(&self, at: Vec3) -> Option<f32> {
        if !at.is_finite() {
            return None;
        }
        self.0.iter().filter_map(|(_, there)| there.at(at)).max_by(f32::total_cmp)
    }

    /// Whether any of it flows.
    fn flows(&self) -> bool {
        self.0.iter().any(|(_, there)| matches!(there, There::Flow(_)))
    }

    /// How fast the water goes at a place, where it flows: of the highest, as for [`Waters::at`].
    fn moving(&self, at: Vec3) -> Vec2 {
        if !at.is_finite() {
            return Vec2::ZERO;
        }
        self.0.iter().filter_map(|(_, there)| Some((there.at(at)?, there.moving(at)))).max_by(|a, b| a.0.total_cmp(&b.0)).map_or(Vec2::ZERO, |(_, moving)| moving)
    }
}

/// How high the water of any [`Lake`] stands over or under a place, if there is any there: where
/// there is more than one, the highest. Something at the place is in it if this is higher than that.
/// What is beneath the bed of a lake, as a room under a pool on a roof is, has none of it.
pub fn at(world: &World, at: Vec3) -> Option<f32> {
    world.get_resource::<Waters>()?.at(at)
}

/// How fast the water goes at a place, over `x` and `z`, in metres a second: nought where it does
/// not flow, or there is none.
pub fn moving(world: &World, at: Vec3) -> Vec2 {
    world.get_resource::<Waters>().map_or(Vec2::ZERO, |waters| waters.moving(at))
}

/// The solid things of the scene, as this last looked them over.
#[derive(Default)]
struct Looked(Things);

/// What was last asked for.
struct Asked {
    wanted: Wanted,
    grounds: Grounds,
    things: u64,
    /// The middle of what there is of a sea.
    about: Option<Vec2>,
    made: bool,
}

/// What comes of it.
enum Done {
    Lake(Box<Filled>, Made, Option<Box<flow::Flow>>),
    Sea(Vec2, Mesh),
}

/// Everything a [`Lake`] has worked out. Not saved: it is worked out again.
struct Works {
    set: Lake,
    asked: Option<Asked>,
    next: Mailbox<(Option<Done>, f32)>,
    filled: Option<Arc<Filled>>,
    /// Where the sheet is, or the middle of what there is of a sea.
    at: Vec3,
    sheet: Option<(Entity, Handle<Mesh>)>,
    bank: Option<(Entity, Handle<Mesh>)>,
    /// What is solid of its bank and its bed. Not its own entity, which may be solid as something
    /// else is: as a land.
    solid: Option<Entity>,
    millis: f32,
}

impl Component for Works {}

/// The name its ground is asked by, among [`Grounds`].
fn called(entity: Entity) -> String {
    format!("mira.Lake {}", entity.to_bits())
}

fn arrive(world: &mut World, entity: Entity) {
    if !world.has::<Transform>(entity) {
        world.insert(entity, Transform::IDENTITY);
    }
    let Some(set) = world.get::<Lake>(entity).map(Lake::sound) else { return };
    told(&set);
    world.insert(entity, LakeState::default());
    world.insert(entity, Works { set, asked: None, next: Mailbox::default(), filled: None, at: Vec3::ZERO, sheet: None, bank: None, solid: None, millis: 0.0 });
}

/// Says so where there is no water of the kind that is asked for.
fn told(set: &Lake) {
    if !["lake", "clear", "sea", ""].contains(&set.kind.as_str()) {
        log::warn!("there is no water called `{}`, so it is a lake; there are lake, clear and sea", set.kind);
    }
}

fn leave(world: &mut World, entity: Entity) {
    if let Some(stream) = world.remove::<stream::Stream>(entity) {
        stream::let_go(world, entity, stream);
    }
    let Some(mut works) = world.remove::<Works>(entity) else { return };
    world.remove::<LakeState>(entity);
    works.dry(world, entity);
    works.let_go(world);
    touch::forget(world);
}

/// The one the window shows, or else one that has a picture of its own.
fn eye(world: &World) -> Option<Vec3> {
    let cameras = world.storage::<Camera>()?;
    let of = |entity: &Entity| world.get::<GlobalTransform>(*entity).map(GlobalTransform::translation).filter(|at| at.is_finite());
    let active = cameras.entities().iter().filter(|entity| cameras.get(**entity).is_some_and(|camera| camera.active)).find_map(of);
    active.or_else(|| cameras.entities().iter().filter(|entity| world.has::<ViewTarget>(**entity)).find_map(of))
}

/// Every frame, just before it is worked out where everything is.
fn follow(world: &mut World) {
    let all: Vec<Entity> = world.storage::<Lake>().map_or(Vec::new(), |all| all.entities().to_vec());
    let springs = world.storage::<Spring>().is_some_and(|all| !all.entities().is_empty());
    if all.is_empty() && !springs {
        // This is there as soon as there is a lake, and may be when no water is yet.
        if world.contains_resource::<Looked>() {
            world.remove_resource::<Waters>();
            world.remove_resource::<Looked>();
        }
        return;
    }
    blow(world);
    let mut looked = world.remove_resource::<Looked>().unwrap_or_default();
    looked.0.look(world);
    let eye = eye(world);
    for &entity in &all {
        // Out of the world while it is worked on, so that both can be changed.
        let Some(mut works) = world.remove::<Works>(entity) else { continue };
        works.follow(world, entity, eye, &looked.0);
        world.insert(entity, works);
    }
    stream::follow_springs(world, &looked.0);
    stream::draw(world);
    world.insert_resource(looked);
}

/// The wind of a sky is the wind on the water, unless the game has said what that is.
#[derive(Clone, Copy, PartialEq)]
struct Blown(Waves);

fn blow(world: &mut World) {
    let sky = world.storage::<Sky>().and_then(|skies| skies.entities().first().and_then(|sky| skies.get(*sky)));
    let Some(sky) = sky.map(|sky| (sky.wind, sky.north + sky.wind_toward)).filter(|(wind, toward)| wind.is_finite() && toward.is_finite()) else { return };
    let own = world.get_resource::<Blown>().map_or(Waves::default(), |blown| blown.0);
    let Some(waves) = world.get_resource::<Waves>().copied().filter(|waves| *waves == own) else { return };
    let (sin, cos) = sky.1.to_radians().sin_cos();
    let now = Waves { wind: sky.0.clamp(0.0, 40.0), toward: Vec2::new(sin, -cos), ..waves };
    if now != waves {
        world.insert_resource(now);
        world.insert_resource(Blown(now));
    }
}

impl Works {
    fn follow(&mut self, world: &mut World, entity: Entity, eye: Option<Vec3>, things: &Things) {
        let Some(set) = world.get::<Lake>(entity).map(Lake::sound) else { return };
        if set.kind != self.set.kind {
            told(&set);
        }
        self.set = set;
        let at = place_of(world, entity).map(|place| place.w_axis.truncate()).filter(|at| at.is_finite()).unwrap_or(Vec3::ZERO);
        self.take_in(world, entity);
        // Something of it was taken away by itself, as in the editor it may be: all of it is made again.
        let parts = self.sheet.iter().chain(&self.bank).map(|(part, _)| part).chain(&self.solid);
        if parts.copied().any(|part| !world.contains_entity(part)) {
            self.let_go(world);
            // What is on its way is all of it, too.
            self.asked.take_if(|asked| asked.made);
        }
        self.ask(world, entity, at, eye, things);
        // Told to flow, or no longer, it is made again.
        if self.set.flows != world.has::<stream::Stream>(entity) && self.asked.as_ref().is_some_and(|asked| asked.made) && self.filled.is_some() {
            if self.set.flows {
                self.asked = None;
            } else {
                self.flow(world, entity, None);
            }
        }
        self.show(world, entity);
        self.tell(world, entity, at);
    }

    /// Has it worked out again when anything it goes by has changed. What there is stays until the
    /// new is there.
    fn ask(&mut self, world: &mut World, entity: Entity, at: Vec3, eye: Option<Vec3>, things: &Things) {
        if self.asked.as_ref().is_some_and(|asked| !asked.made) {
            return;
        }
        let set = &self.set;
        let wanted = Wanted { at, across: set.across, deep: set.deep, seed: set.seed, banks: !set.bank.is_empty() };
        let grounds = world.get_resource::<Grounds>().map(Grounds::bare).unwrap_or_default();
        let same = |asked: &Asked| asked.wanted == wanted && asked.grounds.same(&grounds);
        let as_it_was = self.asked.as_ref().filter(|asked| same(asked));
        let sea = set.across <= 0.0;
        if sea {
            let stands = There::Sea(at.y + set.deep, grounds.clone());
            if as_it_was.is_none() {
                self.fill(world, entity, stands);
                if !world.has::<OfLand>(entity) {
                    let ground = Arc::new(Under { level: at.y + set.deep, grounds: grounds.clone() });
                    world.init_resource::<Grounds>();
                    world.resource_mut::<Grounds>().put(called(entity), ground);
                }
            }
        }
        // It goes along with whoever looks, in strides, so that it is not made anew each frame.
        const STRIDE: f32 = 16.0;
        let eye = eye.map_or(Vec2::new(at.x, at.z), |eye| Vec2::new(eye.x, eye.z));
        let about = sea.then(|| {
            let near = |about: &Vec2| (*about - eye).abs().max_element() < STRIDE;
            as_it_was.and_then(|asked| asked.about).filter(near).unwrap_or_else(|| (eye / STRIDE).round() * STRIDE)
        });
        if let Some(asked) = as_it_was.filter(|asked| asked.about == about) {
            if asked.things == things.number {
                return;
            }
            // Something is built or gone, but nowhere near.
            let half = Vec2::splat(if sea { 64.0 } else { set.across * 0.5 + 1.0 });
            let middle = about.unwrap_or(Vec2::new(at.x, at.z));
            let near = things.since(asked.things).is_none_or(|places| places.iter().any(|(low, high)| low.cmple(middle + half).all() && high.cmpge(middle - half).all()));
            if !near {
                self.asked.as_mut().expect("it is as it was").things = things.number;
                return;
            }
        }
        let half = if sea { f32::INFINITY } else { set.across * 0.5 + 30.0 };
        let near = |thing: &&Thing| !matches!(thing.shape, Shape::Field(_)) && thing.bounds.min.x < at.x + half && thing.bounds.max.x > at.x - half && thing.bounds.min.z < at.z + half && thing.bounds.max.z > at.z - half;
        let level = Level { grounds: grounds.clone(), things: things.settled.iter().filter(near).cloned().collect() };
        let far = world.get::<OfLand>(entity).map_or(6000.0, |land| land.far);
        let flows = set.flows;
        self.asked = Some(Asked { wanted, grounds, things: things.number, about, made: false });
        TaskPool.spawn(&self.next.sender, move || {
            let since = Instant::now();
            let made = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| match about {
                Some(about) => Done::Sea(about, fill::sea(about, wanted.at.y + wanted.deep, far, &level)),
                None => {
                    let again = flows.then(|| Level { grounds: level.grounds.clone(), things: level.things.clone() });
                    let (filled, made) = Filled::new(&wanted, level);
                    let flow = again.map(|level| Box::new(flowing(&wanted, &filled, level)));
                    Done::Lake(Box::new(filled), made, flow)
                }
            }));
            let made = made.map_err(|_| log::error!("there is no water at {at}: the ground failed there")).ok();
            (made, since.elapsed().as_secs_f32() * 1000.0)
        });
    }

    /// Where there is water from now on.
    fn fill(&self, world: &mut World, entity: Entity, there: There) {
        world.init_resource::<Waters>();
        let waters = world.resource_mut::<Waters>();
        match waters.0.iter_mut().find(|(had, _)| *had == entity) {
            Some((_, had)) => *had = there,
            None => waters.0.push((entity, there)),
        }
        wake(world);
    }

    /// And where there is none any more.
    fn dry(&self, world: &mut World, entity: Entity) {
        if let Some(waters) = world.get_resource_mut::<Waters>() {
            waters.0.retain(|(had, _)| *had != entity);
        }
        if let Some(grounds) = world.get_resource_mut::<Grounds>().filter(|grounds| grounds.get(&called(entity)).is_some()) {
            grounds.take(&called(entity));
        }
        wake(world);
    }

    /// Takes in what is done.
    fn take_in(&mut self, world: &mut World, entity: Entity) {
        while let Ok((done, millis)) = self.next.try_recv() {
            self.millis = millis;
            let Some(asked) = &mut self.asked else { continue };
            asked.made = true;
            let Some(done) = done else { continue };
            let (wanted, grounds) = (asked.wanted, asked.grounds.clone());
            match done {
                Done::Lake(filled, made, flow) => {
                    let filled: Arc<Filled> = Arc::from(filled);
                    self.at = wanted.at.with_y(filled.level);
                    self.filled = Some(filled.clone());
                    self.fill(world, entity, There::Lake(filled.clone()));
                    world.init_resource::<Grounds>();
                    self.stand(world, filled.solid.as_ref());
                    world.resource_mut::<Grounds>().put(called(entity), Arc::new(Laid { grounds, filled }));
                    // Water that flows is drawn as it stands, by itself.
                    let sheet = if flow.is_some() { Mesh::default() } else { made.sheet };
                    self.draw(world, Some(sheet), made.bank);
                    self.flow(world, entity, flow);
                }
                Done::Sea(about, mesh) => {
                    self.filled = None;
                    self.stand(world, None);
                    self.at = Vec3::new(about.x, wanted.at.y + wanted.deep, about.y);
                    self.draw(world, Some(mesh), None);
                }
            }
        }
    }

    /// Has its water flow, from as it stands, or not.
    fn flow(&mut self, world: &mut World, entity: Entity, made: Option<Box<flow::Flow>>) {
        let Some(mut made) = made else {
            if let Some(stream) = world.remove::<stream::Stream>(entity) {
                stream::let_go(world, entity, stream);
                self.fill_again(world, entity);
            }
            return;
        };
        // What has been flowing goes on as it was, over the bed as it now is, where it is the same
        // stretch: a bank that is broken lets it out.
        if let Some(had) = world.get::<stream::Stream>(entity).map(|stream| stream.flow.clone()) {
            if had.origin == made.origin && had.nx == made.nx && had.nz == made.nz {
                let bed = std::mem::take(&mut made.bed);
                *made = (*had).clone();
                made.bed = bed;
            }
        }
        let flow = Arc::new(*made);
        world.init_resource::<Waters>();
        let waters = world.resource_mut::<Waters>();
        waters.0.retain(|(had, _)| *had != entity);
        waters.0.push((entity, There::Flow(flow.clone())));
        let look = self.set.water(Handle::from_id(u32::MAX));
        match world.get_mut::<stream::Stream>(entity) {
            Some(stream) => {
                stream.flow = flow;
                stream.look = Some(look);
            }
            None => {
                world.insert(entity, stream::Stream { flow, sheet: None, look: Some(look), own: false });
            }
        }
    }

    /// Where it no longer flows, it stands again where it was filled to.
    fn fill_again(&mut self, world: &mut World, entity: Entity) {
        if let Some(filled) = self.filled.clone() {
            self.fill(world, entity, There::Lake(filled));
        }
        self.asked.take_if(|asked| asked.made);
    }

    /// Has its bank be solid as this is, or not at all.
    fn stand(&mut self, world: &mut World, solid: Option<&Arc<Field>>) {
        let Some(solid) = solid else {
            self.solid.take().map(|solid| world.despawn(solid));
            return;
        };
        let at = Transform::from_translation(self.at);
        let entity = *self.solid.get_or_insert_with(|| world.spawn((Name::new("Water's bed"), NotSaved)));
        let collider = Collider::new(Shape::Field(solid.clone())).with_friction(0.8).with_restitution(0.0);
        world.insert(entity, (at, GlobalTransform(at.matrix()), Grown { collider, at: self.at }));
    }

    /// Has the sheet and the bank be of these meshes, where there is anything to draw with.
    fn draw(&mut self, world: &mut World, sheet: Option<Mesh>, bank: Option<Mesh>) {
        if !world.contains_resource::<Assets<Mesh>>() {
            return;
        }
        let at = Transform::from_translation(self.at);
        for (had, mesh, name) in [(&mut self.sheet, sheet, "Water's sheet"), (&mut self.bank, bank, "Water's bank")] {
            let Some(mesh) = mesh.filter(|mesh| !mesh.indices.is_empty()) else {
                if let Some((entity, mesh)) = had.take() {
                    world.despawn(entity);
                    world.resource_mut::<Assets<Mesh>>().remove(mesh);
                }
                continue;
            };
            let there = GlobalTransform(at.matrix());
            match had {
                Some((entity, handle)) => {
                    world.resource_mut::<Assets<Mesh>>().set(*handle, mesh);
                    world.insert(*entity, (at, there));
                }
                None => {
                    let handle = world.resource_mut::<Assets<Mesh>>().add(mesh);
                    let entity = world.spawn((at, there, Name::new(name), NotSaved));
                    *had = Some((entity, handle));
                }
            }
        }
    }

    /// Has them look as the settings say.
    fn show(&mut self, world: &mut World, own: Entity) {
        if let Some(stream) = world.get_mut::<stream::Stream>(own) {
            let look = self.set.water(Handle::from_id(u32::MAX));
            if stream.look != Some(look) {
                stream.look = Some(look);
            }
        }
        if let Some((entity, mesh)) = self.sheet {
            let water = self.set.water(mesh);
            if world.get::<Water>(entity) != Some(&water) {
                world.insert(entity, water);
            }
        }
        if let Some((entity, mesh)) = self.bank {
            if !world.has::<Mesh3d>(entity) {
                world.insert(entity, (Mesh3d(mesh), Material { color: Color::rgb(0.13, 0.1, 0.065), roughness: 0.95, ..Default::default() }, NotShadowCaster));
            }
            if world.get::<MadeOf>(entity).is_none_or(|made| made.what != self.set.bank) && !self.set.bank.is_empty() {
                world.insert(entity, MadeOf::new(self.set.bank.clone()));
            }
        }
    }

    fn tell(&self, world: &mut World, entity: Entity, at: Vec3) {
        let now = LakeState {
            ready: self.asked.as_ref().is_some_and(|asked| asked.made && asked.wanted.at == at),
            level: self.at.y,
            deepest: self.filled.as_ref().map_or(0.0, |filled| filled.deepest),
            banked: self.filled.as_ref().is_some_and(|filled| filled.solid.is_some()),
            millis: self.millis,
        };
        if let Some(state) = world.get_mut::<LakeState>(entity).filter(|state| **state != now) {
            *state = now;
        }
    }

    fn let_go(&mut self, world: &mut World) {
        self.solid.take().map(|solid| world.despawn(solid));
        for (entity, mesh) in self.sheet.take().into_iter().chain(self.bank.take()) {
            world.despawn(entity);
            if let Some(meshes) = world.get_resource_mut::<Assets<Mesh>>() {
                meshes.remove(mesh);
            }
        }
    }
}

/// The ground that a sea is over, where the game has put one itself.
struct Under {
    level: f32,
    grounds: Grounds,
}

impl crate::ground::Ground for Under {
    fn height(&self, place: Vec2) -> Option<f32> {
        self.grounds.height(place)
    }

    fn normal(&self, place: Vec2) -> Vec3 {
        self.grounds.at(place).map_or(Vec3::Y, |own| own.normal)
    }

    fn water(&self, _: Vec2) -> Option<f32> {
        Some(self.level)
    }

    fn kind(&self, place: Vec2) -> (crate::ground::GroundKind, f32) {
        self.grounds.at(place).map_or_else(Default::default, |own| (own.kind, own.grass))
    }

    fn lies_on_others(&self) -> bool {
        true
    }
}

/// The stretch of ground a lake that flows is worked out over: itself and some way round it, for
/// what runs out of it; with the water in it as it was filled.
fn flowing(wanted: &fill::Wanted, filled: &Filled, level: Level) -> flow::Flow {
    let across = wanted.across + 2.0 * (12.0 + wanted.across * 0.25).min(40.0);
    let cell = stream::square_for(across);
    let n = (across / cell).ceil() as usize;
    let origin = ((Vec2::new(wanted.at.x, wanted.at.z) - across * 0.5) / cell).floor() * cell;
    let top = filled.level + 3.0;
    // Its bed and its bank, and what stands in it or about it.
    let bed = |p: Vec2| {
        let ground = level.grounds.height(p).filter(|high| high.is_finite());
        let own = filled.bed(p, ground).or(ground);
        let things = level.under(p, top);
        match (own, things) {
            (Some(a), Some(b)) => a.max(b),
            (a, b) => a.or(b).unwrap_or(-1e4),
        }
    };
    let mut flow = flow::Flow::new(origin, n, n, cell, bed);
    flow.fill_to(filled.level, |p| filled.is_at(p));
    flow
}

/// What lay still looks whether it still can.
fn wake(world: &mut World) {
    let bodies: Vec<Entity> = world.storage::<RigidBody>().map_or(Vec::new(), |all| all.entities().to_vec());
    for body in bodies {
        if let Some(body) = world.get_mut::<RigidBody>(body).filter(|body| body.is_sleeping()) {
            body.wake();
        }
    }
}

/// Water, wherever there is physics.
pub(crate) struct WaterPlugin;

impl Plugin for WaterPlugin {
    fn build(&self, app: &mut App) {
        app.register_type::<Lake>()
            .register_type::<Spring>()
            .register_unsaved_type::<LakeState>()
            .register_unsaved_type::<InWater>()
            .init_resource::<Grounds>()
            .init_resource::<Placing>()
            .on_add::<Lake>(arrive)
            .on_remove::<Lake>(leave)
            .on_add::<Spring>(stream::arrive)
            .on_remove::<Spring>(stream::leave)
            .add_systems(Stage::PostUpdate, touch::stir);
        app.world.resource_mut::<Placing>().0.push(follow);
        app.add_feature(
            Feature::new("Water", "Water to look into, wade in, drive through and float things on. Put down in a hollow it fills it to 0.6 m over where it was put, out to 26 m across; on level ground it is a pond with a bank of earth round it. It can be a clear pool in walls of the game's own, a lake, or a sea as far as one can see.")
                .with(Lake::default())
                .standing(),
        );
    }
}

