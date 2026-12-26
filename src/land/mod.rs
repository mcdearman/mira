//! Land: ground without end, made as one goes.
//!
//! Put a [`Land`] on an entity and there is ground from there to the horizon whichever way one
//! goes: hills as it comes, or mountains, mesas, dunes, plains, islands, or a shape of the game's
//! own ([`App::add_land`]). It is solid everywhere at once, because what is stood on is the
//! function that says how high it is, cut into the very triangles that are drawn near by
//! ([`Field`]). What is drawn is made in pieces on background threads round every camera, fine
//! near and coarse far off ([`pieces`]), so a frame never waits for it.
//!
//! It answers what the ground is at a place, for grass, water and feet: see [`crate::ground`].

mod country;
mod crag;
mod look;
pub mod pieces;
mod shapes;
mod turf;
#[cfg(test)]
mod tests;

use std::{collections::HashSet, sync::Arc, time::Instant};

use glam::{Vec2, Vec3};

pub use shapes::{Cover, LandShape, LandShapes, Lie, Usual};

use self::{
    country::{Country, Stood},
    look::Look,
    pieces::{Cut, Eye, Piece, Pieces},
};
use crate::{
    app::{App, Plugin, Stage},
    assets::{Assets, Handle},
    ecs::{Component, Entity, World},
    feature::Feature,
    ground::Grounds,
    physics::{field::within_reach, Collider, Field, Grown, RigidBody, Shape},
    reflect::{NotSaved, Reflect},
    render::{Camera, Gpu, Material, Mesh, Mesh3d, NotShadowCaster, Surface, Vertex},
    tasks::{Mailbox, TaskPool},
    time::Time,
    transform::{GlobalTransform, Name, Parent, Placing, Transform},
};

/// Ground without end. The height of its entity is the land's level and its place is the land's
/// middle; how the entity is turned or scaled is not heeded.
///
/// Numbers left at nought, and names left empty, are the style's own, so that another style can
/// be tried by its name alone.
#[derive(Clone, Debug, PartialEq, Reflect)]
#[reflect(name = "mira.Land", default)]
pub struct Land {
    /// `hills`, `mountains`, `mesas`, `dunes`, `plains`, `islands`, or one of the game's own.
    pub style: String,
    /// Another number, other land of the same kind.
    pub seed: u32,
    /// How far it goes up and down, in metres; 0 for the style's own.
    pub high: f32,
    /// About how far it is from one hill to the next, in metres; 0 for the style's own.
    pub broad: f32,
    /// How rough it is up close: 1 as the style has it, 0 smooth.
    pub rough: f32,
    /// How far from its entity it is level, in metres, so that what stands there already goes on
    /// standing. Past that it rises to its own shape little by little.
    pub clearing: f32,
    /// How far off it is made, in metres.
    pub far: f32,
    /// How wide the squares are that it is made of near by, in metres. They are what is stood on.
    pub squares: f32,
    /// How fine it is further off: 1 as it comes, 2 for squares half as large in the eye and
    /// about four times as many.
    pub detail: f32,
    /// What level ground is made of, by the names [`MadeOf`](crate::render::surfaces::MadeOf)
    /// has, or `meadow`, `scree`, `red_scree`, `red_sand` or `dune_sand`; empty for the style's
    /// own.
    pub level_ground: String,
    /// What it is made of where it is steep.
    pub steep_ground: String,
    /// What the style puts a third surface to: worn ground, snow on the tops, beaches.
    pub other_ground: String,
}

impl Component for Land {}

impl Default for Land {
    fn default() -> Self {
        Self {
            style: "hills".into(),
            seed: 0,
            high: 0.0,
            broad: 0.0,
            rough: 1.0,
            clearing: 24.0,
            far: 6000.0,
            squares: 2.0,
            detail: 1.0,
            level_ground: String::new(),
            steep_ground: String::new(),
            other_ground: String::new(),
        }
    }
}

impl Land {
    pub fn new(style: impl Into<String>) -> Self {
        Self { style: style.into(), ..Default::default() }
    }

    /// The same settings with nothing in them past reason.
    fn sound(&self) -> Self {
        let usual = Self::default();
        let within = |n: f32, low: f32, high: f32, or: f32| if n.is_finite() { n.clamp(low, high) } else { or };
        let or_own = |n: f32, low: f32, high: f32| if n > 0.0 { within(n, low, high, 0.0) } else { 0.0 };
        let name = |name: &String| name.trim().to_owned();
        let squares = within(self.squares, 0.25, 64.0, usual.squares);
        Self {
            style: name(&self.style),
            seed: self.seed,
            high: or_own(self.high, 0.001, 9000.0),
            broad: or_own(self.broad, 4.0, 100_000.0),
            rough: within(self.rough, 0.0, 10.0, 1.0),
            clearing: within(self.clearing, 0.0, 10_000.0, usual.clearing),
            far: within(self.far, squares * 64.0, 60_000.0, usual.far),
            squares,
            detail: within(self.detail, 0.5, 4.0, 1.0),
            level_ground: name(&self.level_ground),
            steep_ground: name(&self.steep_ground),
            other_ground: name(&self.other_ground),
        }
    }

    fn country(&self, shape: Arc<dyn LandShape>) -> Country {
        let usual = shape.usual();
        let or = |own: f32, usual: f32| if own > 0.0 { own } else { usual.max(0.001) };
        let named = |own: &String, usual: &str| if own.is_empty() { usual.to_owned() } else { own.clone() };
        let lie = Lie { seed: self.seed, high: or(self.high, usual.high), broad: or(self.broad, usual.broad), rough: self.rough };
        Country {
            lie,
            // The higher the land, the longer it takes to rise to it.
            clearing: if self.clearing > 0.0 { (self.clearing, self.clearing + 60.0 + lie.high * 1.6) } else { (0.0, 0.0) },
            made_of: [named(&self.level_ground, usual.level), named(&self.steep_ground, usual.steep), named(&self.other_ground, usual.third)],
            far: self.far,
            usual,
            shape,
        }
    }
}

/// Makes land be kept round its entity too, as it is round every camera: for something that is
/// about to be looked at, or a view drawn some other way. Being solid needs none of this.
#[derive(Clone, Copy, Debug, Default, PartialEq, Reflect)]
#[reflect(name = "mira.LandViewer", default)]
pub struct LandViewer;

impl Component for LandViewer {}

/// How far a [`Land`] has got: worked out each frame, to be read. Scenes don't keep it.
#[derive(Clone, Debug, Default, PartialEq, Reflect)]
#[reflect(name = "mira.LandState", default)]
pub struct LandState {
    /// Whether all that is wanted round whoever looks has been made, as its settings are now. It
    /// stays so as they go on, and when they are put somewhere else.
    pub ready: bool,
    /// Pieces drawn, and their triangles before any are left out for being out of sight.
    pub pieces: u32,
    pub triangles: u32,
    /// Pieces kept, drawn or not.
    pub kept: u32,
    /// How many pieces have been made, and how long one took on its thread: on the whole and at
    /// the most, in milliseconds.
    pub made: u32,
    pub piece_millis: f32,
    pub longest_millis: f32,
}

impl Component for LandState {}

/// What was made of a piece.
struct Shown {
    mesh: Handle<Mesh>,
    triangles: u32,
    entity: Option<Entity>,
    /// While one takes the place of another, since when, and whether this is the one that goes.
    fades: Option<(Instant, bool)>,
}

/// How long it takes for a piece to give way to a finer or a coarser one, in seconds.
const FADE: f32 = 0.35;

/// Land as some settings have it: what is solid, and the pieces it is drawn in.
struct Layer {
    from: Land,
    country: Arc<Country>,
    field: Arc<Field>,
    pieces: Pieces<Shown>,
    made: Mailbox<(Piece, Mesh, f32)>,
}

impl Layer {
    fn new(from: Land, shape: Arc<dyn LandShape>) -> Self {
        let country = Arc::new(from.country(shape));
        let (own, highest) = (country.clone(), country.shape.highest(&country.lie).max(0.0));
        let field = Arc::new(Field::new(from.squares, move |place| own.height(place)).no_higher_than(highest));
        let pieces = Pieces::new(Cut::out_to(from.far, from.squares, from.detail));
        Self { from, country, field, pieces, made: Mailbox::default() }
    }

    /// Whether it is what these settings come to, with that shape by their style's name.
    fn is_of(&self, land: &Land, shape: &Arc<dyn LandShape>) -> bool {
        self.from == *land && Arc::ptr_eq(&self.country.shape, shape)
    }
}

/// Everything a [`Land`] has worked out. Not saved: it is worked out again.
struct Works {
    /// What is stood on and drawn.
    layer: Layer,
    /// What will take its place once all of it is made.
    next: Option<Layer>,
    look: Option<Look>,
    /// The look of the next, while it is made.
    next_look: Option<Look>,
    /// Where it is.
    at: Vec3,
    /// Under this are its pieces.
    holder: Option<Entity>,
    sea: Option<(Entity, Handle<Mesh>)>,
    /// Meshes nothing is drawn with any more, let go of a few at a time.
    gone: Vec<Handle<Mesh>>,
    /// Where each of those who look was last, and how fast it goes.
    eyes: Vec<(Entity, Vec3, Vec3)>,
    /// The pieces to be drawn, and those of the next once it is what there is: cut to another size
    /// they are not the same.
    draw: Vec<Piece>,
    next_draw: Vec<Piece>,
    /// How many pieces were made, and how long they took: together, and the longest.
    took: (u32, f32, f32),
}

impl Component for Works {}

/// The meadow the styles have where it is level, for what grows on it to be of its colour.
#[cfg(test)]
pub(crate) fn meadow(size: u32) -> crate::render::surfaces::Maps {
    turf::meadow(size, 0)
}

impl App {
    /// Adds a shape for land to be made in, by a name for [`Land::style`]. It is given a place in
    /// metres, X and Z from where the land is put down, and a seed, and says how high it is
    /// there; or it is a [`LandShape`], which may say what the ground is too. One of the same
    /// name as another takes its place.
    ///
    /// ```ignore
    /// app.add_land("furrows", |place: Vec2, _seed: u32| (place.x * 0.8).sin() * 0.15);
    /// commands.spawn((Transform::IDENTITY, Land::new("furrows")));
    /// ```
    pub fn add_land(&mut self, name: impl Into<String>, shape: impl LandShape) -> &mut Self {
        self.init_resource::<LandShapes>();
        self.world.resource_mut::<LandShapes>().0.insert(name.into(), Arc::new(shape));
        self
    }
}

/// The name its ground is asked by, among [`Grounds`].
fn called(entity: Entity) -> String {
    format!("mira.Land {}", entity.to_bits())
}

/// Where an entity is in the world, as things stand now and not as of the last frame.
fn place_of(world: &World, entity: Entity) -> Vec3 {
    let mut at = world.get::<Transform>(entity).map_or(Vec3::ZERO, |own| own.translation);
    let mut below = entity;
    // No deeper than any scene is: one that goes round in a ring must not hang here.
    for _ in 0..64 {
        let Some(parent) = world.get::<Parent>(below).map(|parent| parent.0) else { break };
        at = world.get::<Transform>(parent).map_or(at, |over| over.matrix().transform_point3(at));
        below = parent;
    }
    if at.is_finite() { at } else { Vec3::ZERO }
}

/// The shape some settings ask for as things stand now, or hills where there is none of that name.
fn shape_of(world: &mut World, land: &Land) -> Arc<dyn LandShape> {
    world.init_resource::<LandShapes>();
    let shapes = world.resource::<LandShapes>();
    shapes.get(&land.style).unwrap_or_else(|| shapes.get("hills").expect("the engine has hills"))
}

/// Says so where there is no land of the name that is asked for.
fn told(world: &World, land: &Land) {
    if let Some(shapes) = world.get_resource::<LandShapes>().filter(|shapes| !land.style.is_empty() && shapes.get(&land.style).is_none()) {
        log::warn!("there is no land called `{}`, so it is hills; there are {}", land.style, shapes.names().collect::<Vec<_>>().join(", "));
    }
}

/// Makes what is stood on what a layer says, from this moment.
fn stand(world: &mut World, entity: Entity, layer: &Layer, at: Vec3) {
    world.insert(entity, Grown { collider: Collider::new(Shape::Field(layer.field.clone())).with_friction(0.8).with_restitution(0.0), at });
    world.init_resource::<Grounds>();
    let ground = Stood { country: layer.country.clone(), field: layer.field.clone(), at };
    world.resource_mut::<Grounds>().put(called(entity), Arc::new(ground));
    // What lay still on the ground there was looks where it lies now.
    let bodies: Vec<Entity> = world.storage::<RigidBody>().map_or(Vec::new(), |all| all.entities().to_vec());
    for body in bodies {
        if let Some(body) = world.get_mut::<RigidBody>(body).filter(|body| body.is_sleeping()) {
            body.wake();
        }
    }
}

/// Land put down is solid from there on, though nothing is drawn yet.
fn arrive(world: &mut World, entity: Entity) {
    if !world.has::<Transform>(entity) {
        world.insert(entity, Transform::IDENTITY);
    }
    let Some(land) = world.get::<Land>(entity).map(Land::sound) else { return };
    told(world, &land);
    let shape = shape_of(world, &land);
    let (layer, at) = (Layer::new(land, shape), place_of(world, entity));
    stand(world, entity, &layer, at);
    world.insert(entity, LandState::default());
    world.insert(entity, Works { layer, next: None, look: None, next_look: None, at, holder: None, sea: None, gone: Vec::new(), eyes: Vec::new(), draw: Vec::new(), next_draw: Vec::new(), took: (0, 0.0, 0.0) });
}

/// Before land is land no longer.
fn leave(world: &mut World, entity: Entity) {
    let Some(works) = world.remove::<Works>(entity) else { return };
    world.remove::<LandState>(entity);
    world.remove::<Grown>(entity);
    if let Some(grounds) = world.get_resource_mut::<Grounds>() {
        grounds.take(&called(entity));
    }
    let Works { layer, next, look, next_look, holder, sea, mut gone, .. } = works;
    for layer in std::iter::once(layer).chain(next) {
        for (_, shown) in layer.pieces.into_all() {
            shown.entity.map(|entity| world.despawn(entity));
            gone.push(shown.mesh);
        }
    }
    if let Some((entity, mesh)) = sea {
        world.despawn(entity);
        gone.push(mesh);
    }
    holder.map(|holder| world.despawn(holder));
    for look in look.into_iter().chain(next_look) {
        look.let_go(world);
    }
    if let Some(meshes) = world.get_resource_mut::<Assets<Mesh>>() {
        for mesh in gone {
            meshes.remove(mesh);
        }
    }
}

/// Everyone the land is kept round, and where they are.
fn lookers(world: &World) -> Vec<(Entity, Vec3)> {
    let cameras = world.storage::<Camera>().into_iter().flat_map(|all| all.entities().iter().copied().filter(|entity| all.get(*entity).is_some_and(|camera| camera.active)));
    let others = world.storage::<LandViewer>().into_iter().flat_map(|all| all.entities().iter().copied());
    cameras.chain(others).filter_map(|entity| Some((entity, world.get::<GlobalTransform>(entity)?.translation()))).filter(|(_, at)| at.is_finite()).collect()
}

/// Every frame, just before it is worked out where everything is.
fn follow(world: &mut World) {
    let lands: Vec<Entity> = world.storage::<Land>().map_or(Vec::new(), |all| all.entities().to_vec());
    if lands.is_empty() {
        return;
    }
    let lookers = lookers(world);
    let since = world.get_resource::<Time>().map_or(0.0, Time::delta_secs);
    for entity in lands {
        // Out of the world while it is worked on, so that both can be changed.
        let Some(mut works) = world.remove::<Works>(entity) else { continue };
        works.follow(world, entity, &lookers, since);
        world.insert(entity, works);
    }
}

/// Has every land heed what was written to it since the last frame, for whoever is about to ask
/// where the ground is: a script puts land down, sets it and puts a car on it, all in one go.
pub(crate) fn catch_up(world: &mut World) {
    let lands: Vec<Entity> = world.storage::<Land>().map_or(Vec::new(), |all| all.entities().to_vec());
    for entity in lands {
        let Some(mut works) = world.remove::<Works>(entity) else { continue };
        works.catch_up(world, entity);
        world.insert(entity, works);
    }
}

impl Works {
    fn catch_up(&mut self, world: &mut World, entity: Entity) {
        let Some(land) = world.get::<Land>(entity).map(Land::sound) else { return };
        let at = place_of(world, entity);
        if at != self.at {
            self.at = at;
            stand(world, entity, &self.layer, at);
        }
        self.heed(world, entity, land);
    }

    fn follow(&mut self, world: &mut World, entity: Entity, lookers: &[(Entity, Vec3)], since: f32) {
        self.catch_up(world, entity);
        let eyes = self.eyes(lookers, since);
        let draws = world.contains_resource::<Assets<Mesh>>();
        if draws {
            self.dress(world);
            if self.layer.country.shape.water(&self.layer.country.lie).is_some() != self.sea.is_some() && self.look.as_ref().is_none_or(|look| look.material.is_some()) {
                self.fill(world);
            }
            self.make(world, &eyes);
            self.change_over(world, entity);
            // A few at a time, so that no frame has them all to let go of.
            let few = self.gone.len().saturating_sub(6);
            let meshes = world.resource_mut::<Assets<Mesh>>();
            for mesh in self.gone.drain(few..) {
                meshes.remove(mesh);
            }
        }
        self.place(world, &eyes);
        self.tell(world, entity);
    }

    /// Begins again with new settings, beside what is there. While they go on changing, as a
    /// slider is pulled, each set is finished before the next is begun, so that something is seen.
    fn heed(&mut self, world: &mut World, entity: Entity, land: Land) {
        // A game may add a shape, or put another in its place, after land was made of it.
        let shape = shape_of(world, &land);
        let latest = self.next.as_ref().unwrap_or(&self.layer);
        let back = self.layer.is_of(&land, &shape);
        if latest.is_of(&land, &shape) || self.next.is_some() && !back && self.showing() {
            return;
        }
        if self.next.is_some() && back {
            // Put back as it was.
            self.drop_next(world);
            return;
        }
        told(world, &land);
        let next = Layer::new(land, shape);
        if self.showing() {
            self.next = Some(next);
            return;
        }
        // Nothing of it has been seen, so nothing would be missed.
        self.drop_next(world);
        stand(world, entity, &next, self.at);
        self.let_go(world, next);
    }

    /// Whether any of it is drawn.
    fn showing(&self) -> bool {
        self.layer.pieces.iter().any(|(_, shown)| shown.entity.is_some())
    }

    fn drop_next(&mut self, world: &mut World) {
        if let Some(next) = self.next.take() {
            self.gone.extend(next.pieces.into_all().map(|(_, shown)| shown.mesh));
        }
        if let Some(look) = self.next_look.take() {
            look.let_go(world);
        }
    }

    /// Puts a layer in place of the one there is.
    fn let_go(&mut self, world: &mut World, layer: Layer) {
        let old = std::mem::replace(&mut self.layer, layer);
        for (_, shown) in old.pieces.into_all() {
            shown.entity.map(|entity| world.despawn(entity));
            self.gone.push(shown.mesh);
        }
    }

    /// Once all of the next is made it is what there is: to stand on, and to see. With nobody to
    /// see it there is nothing to wait for.
    fn change_over(&mut self, world: &mut World, entity: Entity) {
        let dressed = self.next_look.as_ref().is_none_or(|look| look.material.is_some());
        let unseen = !self.showing();
        let Some(next) = self.next.take_if(|next| next.pieces.ready() && dressed || unseen) else { return };
        stand(world, entity, &next, self.at);
        self.let_go(world, next);
        self.draw = std::mem::take(&mut self.next_draw);
        if let Some(look) = self.next_look.take() {
            if let Some(old) = self.look.replace(look) {
                old.let_go(world);
            }
        }
        if let Some((sea, mesh)) = self.sea.take() {
            world.despawn(sea);
            self.gone.push(mesh);
        }
        self.show(world);
    }

    /// Who looks, from the middle of the land, and where they will be in a moment: what is ahead
    /// of one who is fast is made before what is beside.
    fn eyes(&mut self, lookers: &[(Entity, Vec3)], since: f32) -> Vec<Eye> {
        let mut eyes = Vec::new();
        let mut now = Vec::new();
        for (who, at) in lookers {
            let from = *at - self.at;
            let went = self.eyes.iter().find(|(had, ..)| had == who).map(|(_, last, speed)| {
                let fast = (*at - *last) / since.max(1e-3);
                // Put somewhere else, it did not go there.
                if since <= 0.0 { *speed } else if fast.length() > 1500.0 { Vec3::ZERO } else { speed.lerp(fast, (since * 5.0).min(1.0)) }
            });
            let speed = went.unwrap_or(Vec3::ZERO);
            now.push((*who, *at, speed));
            let place = within_reach(Vec2::new(from.x, from.z));
            let up = from.y - self.layer.country.height(place);
            eyes.push(Eye { at: place, up });
            if speed.length() > 8.0 {
                let ahead = speed.clamp_length_max(300.0) * 1.2;
                eyes.push(Eye { at: place + Vec2::new(ahead.x, ahead.z), up });
            }
        }
        self.eyes = now;
        eyes
    }

    /// Keeps what it is made of as it should be.
    fn dress(&mut self, world: &mut World) {
        let country = self.next.as_ref().unwrap_or(&self.layer).country.clone();
        if self.look.as_ref().is_some_and(|look| look.is_of(world, &country)) {
            if let Some(look) = self.next_look.take() {
                look.let_go(world);
            }
        } else if !self.next_look.as_ref().is_some_and(|look| look.is_of(world, &country)) {
            let look = Look::new(world, &country);
            if let Some(old) = std::mem::replace(&mut self.next_look, look) {
                old.let_go(world);
            }
        }
        if let Some(look) = &mut self.next_look {
            look.take_in(world);
        }
        // Other land's is worn once that land is there; this land's own, once it can be seen.
        let worn = self.look.is_none() || self.next.is_none() && self.next_look.as_ref().is_some_and(|look| look.material.is_some());
        let changed = worn && self.next_look.is_some();
        if changed {
            if let Some(old) = std::mem::replace(&mut self.look, self.next_look.take()) {
                old.let_go(world);
            }
        }
        if self.look.as_mut().is_some_and(|look| look.take_in(world)) || changed {
            let material = self.material();
            for (_, shown) in self.layer.pieces.iter() {
                if let Some(entity) = shown.entity.filter(|_| shown.fades.is_none()) {
                    world.insert(entity, material);
                }
            }
        }
    }

    fn material(&self) -> Material {
        self.look.as_ref().and_then(|look| look.material).unwrap_or_else(look::plain)
    }

    /// Hands out the making of pieces and takes in those that are done, for both layers.
    fn make(&mut self, world: &mut World, eyes: &[Eye]) {
        let dressed = self.look.as_ref().is_none_or(|look| look.material.is_some());
        for layer in std::iter::once(&mut self.layer).chain(self.next.as_mut()) {
            for _ in 0..layer.pieces.cut().taken_a_frame {
                let Ok(made) = layer.made.try_recv() else { break };
                let (piece, mesh, millis) = made;
                self.took = (self.took.0 + 1, self.took.1 + millis, self.took.2.max(millis));
                let triangles = (mesh.indices.len() / 3) as u32;
                let shown = Shown { mesh: world.resource_mut::<Assets<Mesh>>().add(mesh), triangles, entity: None, fades: None };
                if let Some(old) = layer.pieces.came(piece, shown) {
                    self.gone.push(old.mesh);
                }
            }
        }
        for (current, layer) in std::iter::once((true, &mut self.layer)).chain(self.next.as_mut().map(|next| (false, next))) {
            let round = layer.pieces.round(eyes);
            for (_, shown) in round.gone {
                shown.entity.map(|entity| world.despawn(entity));
                self.gone.push(shown.mesh);
            }
            for piece in round.make {
                let (country, field, cut) = (layer.country.clone(), layer.field.clone(), layer.pieces.cut().clone());
                TaskPool.spawn(&layer.made.sender, move || {
                    let since = Instant::now();
                    // A game's own shape may be wrong. It is said, and the piece is level.
                    let mesh = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| country.piece(piece, &cut, &field))).unwrap_or_else(|_| {
                        log::error!("land's shape failed at {}, so it is level there", piece.corner(&cut));
                        pieces::mesh(piece, &cut, &|_| 0.0, &|_, up| pieces::Paint { up, color: [0.0, 0.0, 1.0], uv: [country.far, 0.0] })
                    });
                    (piece, mesh, since.elapsed().as_secs_f32() * 1000.0)
                });
            }
            if !current {
                self.next_draw = round.draw;
            } else if dressed {
                self.draw = round.draw;
            }
        }
        if dressed {
            self.show(world);
        }
    }

    /// Draws the pieces chosen, and no others.
    fn show(&mut self, world: &mut World) {
        let holder = *self.holder.get_or_insert_with(|| world.spawn((Transform::from_translation(self.at), Name::new("Land's pieces"), NotSaved)));
        let material = self.material();
        let wanted: HashSet<Piece> = self.draw.iter().copied().collect();
        let cut = self.layer.pieces.cut().clone();
        // The first of it is there at once, as nothing else is; after that one piece fades into
        // the next, each drawing the points of the picture that the other leaves.
        let first = !self.showing();
        let now = Instant::now();
        for (piece, shown) in self.layer.pieces.iter_mut() {
            let wants = wanted.contains(&piece);
            if let (Some((since, goes)), Some(entity)) = (shown.fades, shown.entity) {
                let part = now.duration_since(since).as_secs_f32() / FADE;
                if part >= 1.0 || goes == wants {
                    shown.fades = None;
                    world.insert(entity, material);
                } else {
                    world.insert(entity, Material { translucency: if goes { 2.0 + part } else { part.max(0.001) }, ..material });
                }
                if part < 1.0 && goes != wants {
                    continue;
                }
                if goes && !wants {
                    shown.entity = None;
                    world.despawn(entity);
                }
            }
            if !wants {
                if let Some(entity) = shown.entity {
                    shown.fades = Some((now, true));
                    world.insert(entity, Material { translucency: 2.0, ..material });
                }
            } else if shown.entity.is_none() {
                let material = if first { material } else { Material { translucency: 0.001, ..material } };
                shown.fades = (!first).then_some((now, false));
                let corner = piece.corner(&cut);
                let own = Transform::from_xyz(corner.x, 0.0, corner.y);
                let there = GlobalTransform(Transform::from_translation(self.at + own.translation).matrix());
                let entity = world.spawn((own, there, Parent(holder), NotSaved, Mesh3d(shown.mesh), material, Surface::new(look::SHADER)));
                // Further off its shadows would be too fine to see, and it is most of what
                // there is to draw.
                if piece.level > SHADOWS {
                    world.insert(entity, NotShadowCaster);
                }
                shown.entity = Some(entity);
            }
        }
    }

    /// A sheet of water as wide as the land is made, or none.
    fn fill(&mut self, world: &mut World) {
        if let Some((sea, mesh)) = self.sea.take() {
            world.despawn(sea);
            self.gone.push(mesh);
            return;
        }
        let mesh = world.resource_mut::<Assets<Mesh>>().add(sheet(self.layer.country.far));
        let entity = world.spawn((Transform::from_translation(self.at), Name::new("Land's sea"), NotSaved, NotShadowCaster, Mesh3d(mesh), look::sea()));
        self.sea = Some((entity, mesh));
    }

    /// Puts all of it where the land is.
    fn place(&mut self, world: &mut World, eyes: &[Eye]) {
        let mut put = |entity: Option<Entity>, at: Vec3| {
            if let Some(own) = entity.and_then(|entity| world.get_mut::<Transform>(entity)).filter(|own| own.translation != at) {
                own.translation = at;
            }
        };
        put(self.holder, self.at);
        if let (Some((sea, _)), Some(level)) = (&self.sea, self.layer.country.shape.water(&self.layer.country.lie)) {
            // It goes along with the first who looks, in strides, so that its ripples hold still.
            let eye = eyes.first().map_or(Vec2::ZERO, |eye| (eye.at / 256.0).round() * 256.0);
            put(Some(*sea), self.at + Vec3::new(eye.x, level, eye.y));
        }
    }

    fn tell(&self, world: &mut World, entity: Entity) {
        let drawn = self.layer.pieces.iter().filter(|(_, shown)| shown.entity.is_some() && !shown.fades.is_some_and(|(_, goes)| goes));
        let (pieces, triangles) = drawn.fold((0, 0), |(count, all), (_, shown)| (count + 1, all + shown.triangles));
        let (made, all, longest) = self.took;
        let now = LandState {
            ready: self.next.is_none() && self.layer.pieces.ready() && self.look.as_ref().is_none_or(|look| look.material.is_some()),
            pieces,
            triangles,
            kept: self.layer.pieces.len() as u32,
            made,
            piece_millis: all / made.max(1) as f32,
            longest_millis: longest,
        };
        if let Some(state) = world.get_mut::<LandState>(entity).filter(|state| **state != now) {
            *state = now;
        }
    }
}

/// The coarsest pieces that cast shadows.
const SHADOWS: u32 = 1;

/// A round sheet, finer in the middle.
fn sheet(wide: f32) -> Mesh {
    const ROUND: u32 = 64;
    const RINGS: u32 = 24;
    let mut mesh = Mesh::default();
    for ring in 0..=RINGS {
        let away = wide * (ring as f32 / RINGS as f32).powi(3);
        for n in 0..ROUND {
            let at = Vec2::from_angle(std::f32::consts::TAU * n as f32 / ROUND as f32) * away;
            mesh.vertices.push(Vertex::new(Vec3::new(at.x, 0.0, at.y), Vec3::Y, at));
        }
    }
    for ring in 0..RINGS {
        for n in 0..ROUND {
            let (a, b) = (ring * ROUND + n, ring * ROUND + (n + 1) % ROUND);
            mesh.indices.extend([a, b, a + ROUND, b, b + ROUND, a + ROUND]);
        }
    }
    mesh
}

fn load_shader(world: &mut World) {
    if let Some(gpu) = world.get_resource_mut::<Gpu>() {
        gpu.shaders.add(look::SHADER, crate::shader!("land.wgsl"));
    }
}

/// Land, wherever there is physics.
pub(crate) struct LandPlugin;

impl Plugin for LandPlugin {
    fn build(&self, app: &mut App) {
        app.register_type::<Land>()
            .register_type::<LandViewer>()
            .register_unsaved_type::<LandState>()
            .init_resource::<LandShapes>()
            .init_resource::<Grounds>()
            .init_resource::<Placing>()
            .on_add::<Land>(arrive)
            .on_remove::<Land>(leave)
            .add_systems(Stage::PreStartup, load_shader);
        app.world.resource_mut::<Placing>().0.push(follow);
        app.add_feature(Feature::new("Land", "Ground without end: green hills with rock showing through, solid as far as one can go and made as one goes. Its style can be mountains, mesas, dunes, plains or islands too. It is level round where it is put down, so that what stands there stays standing.").with(Land::default()));
    }
}
