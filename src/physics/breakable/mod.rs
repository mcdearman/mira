//! What breaks: glass that shatters, crates that burst into planks, stone and brick that crack
//! into rubble.
//!
//! Put a [`Breakable`] on an entity with a box collider (or a convex one), or on nothing, and it is
//! given what it lacks: a box of its `size`, a body if it `moves`, and a plain look of what it is
//! made of. Hit hard enough, by something that runs into it or by a [blast](super::blast), it is
//! gone, and in its place are the pieces it broke into: each a body of its own with the weight of
//! its part, going as the whole was going and pushed away from where it was hit, its outside as
//! the thing was and its broken faces paler. Large pieces can break again; small ones go after a
//! while. What rested on it falls.
//!
//! The pieces are worked out only when it breaks (see `fracture`), so a breakable costs nothing
//! until then but a look at the step's contacts.

mod fracture;
pub(crate) mod look;
#[cfg(test)]
pub(crate) mod tests;
mod wall;

use glam::{Quat, Vec3};

use self::fracture::{shatter, solid_of, Cut, Pattern, Side, Solid};
use super::{
    convex::box_polygons,
    Aabb, Collider, Iso, PhysicsWorld, RigidBody, Shape,
};
use crate::{
    app::{App, Plugin, Stage},
    ecs::{Component, Entity, IntoSystems, World},
    feature::Feature,
    reflect::{NotSaved, Reflect},
    render::Color,
    time::FixedTime,
    transform::{despawn_recursive, place_of, Interpolate, Name, Placing, Transform},
};

pub use wall::{Laid, Wall};

/// What a breakable thing is made of: how heavy, how strong, how it breaks and how it looks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Reflect)]
#[reflect(name = "mira.Stuff")]
pub enum Stuff {
    /// Breaks at a tap, into shards that go right through it.
    Glass,
    /// Splits along its grain into planks and splinters.
    Wood,
    /// Cracks into heavy rubble, and takes a great deal to.
    Stone,
    /// Fired clay: breaks in a few lumps.
    Brick,
}

/// What a kind of stuff is like.
pub(crate) struct Kind {
    /// Kilograms a cubic metre.
    pub density: f32,
    /// The push it takes to break a thing of it, in newton-seconds in one step.
    pub strength: f32,
    pub pieces: u32,
    /// Distances along its grain count this much in working out its pieces.
    pub grain: f32,
    pub gather: f32,
    pub rings: bool,
    pub friction: f32,
    pub restitution: f32,
    /// Its surface (see `render::surfaces`), and that surface's tint; none for glass.
    pub surface: Option<&'static str>,
    pub tint: Color,
    /// What its broken faces are, against its outside.
    pub inside: Color,
}

impl Stuff {
    pub(crate) fn kind(self) -> Kind {
        match self {
            Stuff::Glass => Kind { density: 2500.0, strength: 1.0, pieces: 24, grain: 1.0, gather: 0.0, rings: true, friction: 0.4, restitution: 0.1, surface: None, tint: Color::WHITE, inside: Color::rgb(6.0, 9.0, 8.0) },
            Stuff::Wood => Kind { density: 550.0, strength: 300.0, pieces: 12, grain: 0.18, gather: 0.2, rings: false, friction: 0.5, restitution: 0.15, surface: Some("wood"), tint: Color::rgb(1.25, 1.1, 0.95), inside: Color::rgb(2.3, 1.8, 1.3) },
            Stuff::Stone => Kind { density: 2500.0, strength: 1500.0, pieces: 14, grain: 1.0, gather: 0.5, rings: false, friction: 0.7, restitution: 0.05, surface: Some("rock"), tint: Color::WHITE, inside: Color::rgb(1.45, 1.4, 1.35) },
            Stuff::Brick => Kind { density: 1900.0, strength: 700.0, pieces: 6, grain: 1.0, gather: 0.3, rings: false, friction: 0.7, restitution: 0.05, surface: Some("sandstone"), tint: Color::rgb(1.3, 0.62, 0.45), inside: Color::rgb(1.2, 1.1, 1.0) },
        }
    }
}

/// Makes its entity break when hit hard enough. See the module.
#[derive(Clone, Debug, PartialEq, Reflect)]
#[reflect(name = "mira.Breakable", default)]
pub struct Breakable {
    pub stuff: Stuff,
    /// How hard a push breaks it, in newton-seconds in one step: about how heavy what hits it is
    /// times how fast it comes (a 1400 kg car at 2 m/s is 2800). 0 for its stuff's own.
    pub strength: f32,
    /// About how many pieces it breaks into, 2 to 64; 0 for its stuff's own.
    pub pieces: u32,
    /// How many times its pieces break again, if they are big enough and hit hard enough.
    pub again: u32,
    /// Seconds its small pieces (under two litres) stay before they go; 0 keeps them.
    pub linger: f32,
    /// How wide, high and deep it is, in metres, where it has no collider of its own.
    pub size: Vec3,
    /// How thick its walls are, in metres, for one that is empty inside, as a crate is; 0 for
    /// one that is solid.
    pub hollow: f32,
    /// Whether it is given a body that falls and is knocked about; or stays where it is until it
    /// breaks, as glass in a window does.
    pub moves: bool,
    /// Whether it is drawn as a plain one of its stuff while it has no look of its own.
    pub plain: bool,
}

impl Component for Breakable {}

impl Default for Breakable {
    fn default() -> Self {
        Self { stuff: Stuff::Stone, strength: 0.0, pieces: 0, again: 1, linger: 30.0, size: Vec3::ONE, hollow: 0.0, moves: true, plain: true }
    }
}

impl Breakable {
    /// A pane of glass a metre wide and a metre and a half high, held where it is.
    pub fn pane() -> Self {
        Self { stuff: Stuff::Glass, size: Vec3::new(1.0, 1.5, 0.006), again: 0, linger: 20.0, moves: false, ..Self::default() }
    }

    /// A wooden crate of 80 centimetres, its boards two and a half thick.
    pub fn crate_box() -> Self {
        Self { stuff: Stuff::Wood, size: Vec3::splat(0.8), hollow: 0.025, ..Self::default() }
    }

    /// A brick, or a block of a wall.
    pub fn brick(size: Vec3) -> Self {
        Self { stuff: Stuff::Brick, size, again: 0, ..Self::default() }
    }
}

/// A breakable's settings as a step takes them: numbers, all of them, and none past reason.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Set {
    pub stuff: Stuff,
    pub strength: f32,
    pub pieces: usize,
    pub again: u32,
    pub linger: f32,
    pub size: Vec3,
    pub hollow: f32,
}

impl Set {
    pub fn of(b: &Breakable) -> Self {
        let kind = b.stuff.kind();
        let within = |n: f32, low: f32, high: f32, or: f32| if n.is_finite() { n.clamp(low, high) } else { or };
        let size = if b.size.is_finite() { b.size.clamp(Vec3::splat(0.002), Vec3::splat(100.0)) } else { Vec3::ONE };
        Self {
            stuff: b.stuff,
            strength: if b.strength > 0.0 { within(b.strength, 0.01, 1e9, kind.strength) } else { kind.strength },
            pieces: if b.pieces == 0 { kind.pieces as usize } else { b.pieces.clamp(2, 64) as usize },
            again: b.again.min(3),
            linger: within(b.linger, 0.0, 1e6, 0.0),
            size,
            hollow: within(b.hollow, 0.0, size.min_element() * 0.45, 0.0),
        }
    }
}

/// A hit, as it is worked out what a breakable is to do.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Hit {
    /// Newton-seconds.
    pub impulse: f32,
    pub at: Vec3,
    /// Which way it was pushed: into it from what hit it, or out from a blast.
    pub push: Vec3,
    /// What ran into it, to be let go on through it.
    pub by: Option<Entity>,
    pub blast: bool,
}

/// What a breakable is doing as the game runs. Not saved.
#[derive(Clone, Debug, Default, Reflect)]
#[reflect(name = "mira.Breaking", default)]
pub struct Breaking {
    /// Seconds since it came: new pieces cannot break at once.
    pub age: f32,
    #[reflect(skip)]
    pub(crate) hit: Option<Hit>,
    /// For a piece, which of its faces were cut.
    #[reflect(skip)]
    pub(crate) cut: Vec<bool>,
    #[reflect(skip)]
    pub(crate) look: look::Look,
}

impl Component for Breaking {}

impl Breaking {
    /// Takes in a hit, keeping the hardest.
    pub(crate) fn take(&mut self, hit: Hit) {
        if self.hit.is_none_or(|had| hit.impulse > had.impulse) {
            self.hit = Some(hit);
        }
    }
}

/// A piece of something broken. Not saved.
#[derive(Clone, Debug, Default, Reflect)]
#[reflect(name = "mira.Piece", default)]
pub struct Piece {
    /// Seconds since it broke off.
    pub age: f32,
    /// Seconds it stays; 0 for ever.
    pub linger: f32,
    /// Litres.
    pub litres: f32,
    /// How far its furthest corner is from its middle, in metres.
    pub reach: f32,
    /// Where it was when it last moved, and how long it has been as good as there since.
    #[reflect(skip)]
    still: (Vec3, Quat, f32),
    #[reflect(skip)]
    mesh: Option<crate::assets::Handle<crate::render::Mesh>>,
}

impl Component for Piece {}

// For restart checkpoints (`take::checkpoint`): a piece's stillness, which its public fields
// don't show. Its mesh is how it looks, and not kept.
impl Piece {
    pub(crate) fn still(&self) -> (Vec3, Quat, f32) {
        self.still
    }

    pub(crate) fn with_still(age: f32, linger: f32, litres: f32, reach: f32, still: (Vec3, Quat, f32)) -> Self {
        Self { age, linger, litres, reach, still, mesh: None }
    }
}

/// New pieces cannot be broken for this long, in seconds, so that what broke apart is not
/// broken again by its own pieces knocking together.
const SETTLING: f32 = 0.15;
/// Pieces smaller than this, in cubic metres, go after a while.
const SMALL: f32 = 0.002;
/// The fastest the pieces of what was run into are sent off, and of what was blown up, in metres
/// a second.
const FASTEST_KNOCKED: f32 = 14.0;
const FASTEST_BLOWN: f32 = 20.0;
/// The fastest a piece's corners go round its middle, in metres a second. A solver that steps
/// sixty times a second can't hold a long splinter spun faster than this out of what it hits: it
/// swings into the ground within a step, is pushed out, and spins the faster for it.
const FASTEST_TURNING: f32 = 9.0;

/// Gives a new breakable what it lacks.
fn arrive(world: &mut World, entity: Entity) {
    let Some(breakable) = world.get::<Breakable>(entity).cloned() else { return };
    let set = Set::of(&breakable);
    let kind = set.stuff.kind();
    if !world.has::<Transform>(entity) {
        world.insert(entity, Transform::from_xyz(0.0, set.size.y * 0.5, 0.0));
    }
    if !world.has::<Collider>(entity) {
        world.insert(entity, made_collider(&set));
    }
    if breakable.moves && !world.has::<RigidBody>(entity) {
        let mut body = RigidBody::dynamic().with_density(kind.density);
        if set.hollow > 0.0 {
            body.mass = shell_volume(set.size * 0.5, set.hollow) * kind.density;
        }
        world.insert(entity, body);
    }
    if breakable.moves && !world.has::<Interpolate>(entity) {
        world.insert(entity, Interpolate::default());
    }
    if !world.has::<Breaking>(entity) {
        world.insert(entity, Breaking::default());
    }
}

fn made_collider(set: &Set) -> Collider {
    let kind = set.stuff.kind();
    Collider::cuboid(set.size * 0.5).with_friction(kind.friction).with_restitution(kind.restitution)
}

/// Before a breakable is no longer one, or is gone.
fn leave(world: &mut World, entity: Entity) {
    if let Some(breaking) = world.get_mut::<Breaking>(entity) {
        let had = std::mem::take(&mut breaking.look);
        look::undo(world, had);
    }
}

/// A piece's mesh goes with it.
fn piece_gone(world: &mut World, entity: Entity) {
    let Some(mesh) = world.get_mut::<Piece>(entity).and_then(|piece| piece.mesh.take()) else { return };
    if let Some(meshes) = world.get_resource_mut::<crate::assets::Assets<crate::render::Mesh>>() {
        meshes.remove(mesh);
    }
}

/// The volume of a box's walls, `thick` thick, with nothing inside them.
fn shell_volume(half: Vec3, thick: f32) -> f32 {
    let outside = half * 2.0;
    let inside = (outside - Vec3::splat(thick * 2.0)).max(Vec3::ZERO);
    outside.x * outside.y * outside.z - inside.x * inside.y * inside.z
}

/// The six walls of a box that is empty inside, each a solid whose broad faces are outside and
/// whose edges are cut.
fn walls(half: Vec3, thick: f32) -> Vec<Solid> {
    let (h, t) = (half, thick);
    let slab = |min: Vec3, max: Vec3, across: usize| -> Solid {
        box_polygons(Aabb { min, max }).into_iter().map(|polygon| Side { cut: polygon.normal[across].abs() < 0.5, polygon }).collect()
    };
    vec![
        slab(Vec3::new(-h.x, -h.y, -h.z), Vec3::new(h.x, -h.y + t, h.z), 1),
        slab(Vec3::new(-h.x, h.y - t, -h.z), Vec3::new(h.x, h.y, h.z), 1),
        slab(Vec3::new(-h.x, -h.y + t, -h.z), Vec3::new(h.x, h.y - t, -h.z + t), 2),
        slab(Vec3::new(-h.x, -h.y + t, h.z - t), Vec3::new(h.x, h.y - t, h.z), 2),
        slab(Vec3::new(-h.x, -h.y + t, -h.z + t), Vec3::new(-h.x + t, h.y - t, h.z - t), 0),
        slab(Vec3::new(h.x - t, -h.y + t, -h.z + t), Vec3::new(h.x, h.y - t, h.z - t), 0),
    ]
}

/// The pattern a solid of a stuff breaks in: wood along the longest way it goes.
fn pattern(set: &Set, solid: &Solid, pieces: usize, seed: u32) -> Pattern {
    let kind = set.stuff.kind();
    let bounds = solid.iter().flat_map(|s| s.polygon.points.iter().copied()).fold(Aabb::EMPTY, |b, p| Aabb { min: b.min.min(p), max: b.max.max(p) });
    let size = bounds.max - bounds.min;
    let long = if size.x >= size.y && size.x >= size.z { 0 } else if size.y >= size.z { 1 } else { 2 };
    let mut stretch = Vec3::ONE;
    stretch[long] = kind.grain;
    Pattern { pieces, stretch, gather: kind.gather, rings: kind.rings, seed }
}

/// Every step, after the bodies have moved and blasts have gone off: what was hit hard enough
/// breaks.
pub(crate) fn break_up(world: &mut World) {
    let Some(all) = world.storage::<Breakable>().map(|all| all.entities().to_vec()) else { return };
    let dt = world.get_resource::<FixedTime>().map_or(1.0 / 60.0, |fixed| fixed.timestep_secs());
    for &entity in &all {
        if let Some(breaking) = world.get_mut::<Breaking>(entity) {
            breaking.age += dt;
        }
    }
    // What ran into each, and how hard.
    let contacts = world.get_resource::<PhysicsWorld>().map_or(Vec::new(), |physics| physics.contacts.clone());
    for contact in contacts {
        for (me, other, out) in [(contact.a, contact.b, contact.normal), (contact.b, contact.a, -contact.normal)] {
            if let Some(breaking) = world.get_mut::<Breaking>(me) {
                breaking.take(Hit { impulse: contact.impulse, at: contact.point, push: -out, by: Some(other), blast: false });
            }
        }
    }
    let mut broken = Vec::new();
    for &entity in &all {
        let (Some(breakable), Some(breaking)) = (world.get::<Breakable>(entity), world.get::<Breaking>(entity)) else { continue };
        let set = Set::of(breakable);
        if let Some(hit) = breaking.hit.filter(|hit| hit.impulse > set.strength && breaking.age >= SETTLING) {
            broken.push((entity, hit));
        }
        if let Some(breaking) = world.get_mut::<Breaking>(entity) {
            breaking.hit = None;
        }
    }
    let gone: Vec<Entity> = broken.iter().map(|(entity, _)| *entity).collect();
    for (entity, hit) in broken {
        break_one(world, entity, hit, &gone);
    }
}

/// Whether a push this hard would break it, when breakables next break.
pub(crate) fn would_break(world: &World, entity: Entity, impulse: f32) -> bool {
    let (Some(breakable), Some(breaking)) = (world.get::<Breakable>(entity), world.get::<Breaking>(entity)) else { return false };
    impulse > Set::of(breakable).strength && breaking.age >= SETTLING
}

/// Breaks one now, as `hit` says, whoever hit it. `gone` are those breaking with it.
pub(crate) fn break_one(world: &mut World, entity: Entity, hit: Hit, gone: &[Entity]) {
    let (Some(breakable), Some(collider)) = (world.get::<Breakable>(entity).cloned(), world.get::<Collider>(entity).cloned()) else { return };
    let set = Set::of(&breakable);
    let kind = set.stuff.kind();
    let Some((translation, rotation)) = where_is(world, entity) else { return };
    let Some((offset, shape)) = collider.shapes.iter().find(|(_, shape)| matches!(shape, Shape::Cuboid { .. } | Shape::Convex(_))).cloned() else { return };
    let whole = Iso::new(translation, rotation);
    let base = whole.mul(&offset);
    let cut = world.get::<Breaking>(entity).map_or(Vec::new(), |breaking| breaking.cut.clone());
    let seed = (entity.to_bits() as u32).wrapping_mul(2_654_435_761) ^ (entity.to_bits() >> 32) as u32;
    let at = base.inverse_transform_point(hit.at);
    let cuts: Vec<Cut> = match &shape {
        Shape::Cuboid { half } if set.hollow > 0.0 => {
            let walls = walls(*half, set.hollow);
            let each = (set.pieces / walls.len()).max(2);
            walls.iter().enumerate().flat_map(|(k, wall)| shatter(wall, at, &pattern(&set, wall, each + k % 2, seed.wrapping_add(k as u32)))).collect()
        }
        Shape::Cuboid { half } => {
            let solid = box_polygons(Aabb { min: -*half, max: *half }).into_iter().map(|polygon| Side { polygon, cut: false }).collect();
            shatter(&solid, at, &pattern(&set, &solid, set.pieces, seed))
        }
        Shape::Convex(hull) => {
            let solid = solid_of(hull, &cut);
            shatter(&solid, at, &pattern(&set, &solid, set.pieces, seed))
        }
        _ => Vec::new(),
    };
    if cuts.is_empty() {
        return;
    }
    let body = world.get::<RigidBody>(entity).filter(|body| body.kind == super::BodyKind::Dynamic);
    let (v, w) = body.map_or((Vec3::ZERO, Vec3::ZERO), |body| (body.linear_velocity, body.angular_velocity));
    let moves = body.is_some();
    let volume: f32 = cuts.iter().map(|c| c.volume).sum();
    let mass = (volume * kind.density).max(1e-3);
    let push_dir = hit.push.normalize_or(Vec3::Y);
    // What ran into it goes on through, less what it took to break it (see below): the pieces keep
    // only that much of the push. A body has had the push already in this step; what stood still
    // has not, and its pieces are given it now. A blast's push has not been given yet, and all of
    // it goes to the pieces.
    let striker = (!hit.blast).then_some(hit.by).flatten().filter(|by| !gone.contains(by)).filter(|by| world.get::<RigidBody>(*by).is_some_and(|b| b.kind == super::BodyKind::Dynamic));
    let through = if striker.is_some() { (hit.impulse - set.strength).max(0.0) * 0.85 } else { 0.0 };
    let given = if hit.blast || !moves { hit.impulse - through } else { -through };
    let fastest = if hit.blast { FASTEST_BLOWN } else { FASTEST_KNOCKED };
    let along = (given / mass).clamp(-fastest, fastest);
    let v = v + push_dir * along;
    // And they burst apart a little, out from where it was hit.
    let burst = if hit.blast { (hit.impulse / mass * 0.15).min(4.0) } else { (0.4 + (hit.impulse - set.strength).max(0.0) / mass * 0.25).min(3.0) };
    let reach = set.size.max_element().max(0.05);
    let name = world.get::<Name>(entity).map_or("Breakable".to_owned(), |name| name.0.clone());
    let push_dir = hit.push.normalize_or(Vec3::Y);
    let mut dice = crate::noise::Dice::new(seed ^ 0x5bd1_e995);
    let whole_volume = match &shape {
        Shape::Cuboid { half } => half.x * half.y * half.z * 8.0,
        _ => volume,
    };
    for piece in cuts {
        let centre = base.transform_point(piece.centre);
        let turn = (base.rotation * piece.turn).normalize();
        let away = centre - hit.at;
        // Knocked, those nearest the hit go fastest; blown, all go alike.
        let near = if hit.blast { 1.0 } else { (1.0 - away.length() / reach).clamp(0.15, 1.0) * 1.6 };
        let velocity = v + w.cross(centre - translation) + away.normalize_or(push_dir) * burst * near * dice.between(0.7, 1.3);
        // Tumbling, but no faster than its ends go at a few metres a second: a long splinter
        // spun fast would swing through the ground within a step.
        let long = piece.hull.radius().max(0.02);
        let spin = w + Vec3::new(dice.between(-1.0, 1.0), dice.between(-1.0, 1.0), dice.between(-1.0, 1.0)) * (burst + along.abs() * 0.2).min(8.0);
        let spin = spin.clamp_length_max(FASTEST_TURNING * 0.5 / long);
        let small = piece.volume < SMALL;
        let mut body = RigidBody::dynamic().with_density(kind.density).with_velocity(velocity);
        // Rubble loses its tumbling to the air and the ground sooner than a ball does.
        (body.angular_velocity, body.angular_damping, body.linear_damping) = (spin, 0.4, 0.05);
        let mesh = look::piece_mesh(world, &piece.hull, &piece.cut, &kind);
        let collider = Collider::new(Shape::convex(piece.hull.clone())).with_friction(kind.friction).with_restitution(kind.restitution);
        let made = world.spawn((
            Transform { translation: centre, rotation: turn, ..Transform::IDENTITY },
            body,
            collider,
            Interpolate::default(),
            NotSaved,
            Name::new(format!("{name} piece")),
            Piece { age: 0.0, linger: if small { set.linger } else { 0.0 }, litres: piece.volume * 1000.0, reach: long, still: (centre, turn, 0.0), mesh },
        ));
        if let Some(mesh) = mesh {
            look::dress_piece(world, made, mesh, &kind);
        }
        // Big enough, it can break again: as strong as its section is to the whole's.
        if set.again > 0 && piece.volume > whole_volume / 12.0 && !small {
            let ratio = (piece.volume / whole_volume).powf(2.0 / 3.0);
            world.insert(made, Breaking { cut: piece.cut.clone(), ..Breaking::default() });
            let again = Breakable { strength: set.strength * ratio, pieces: (set.pieces as u32 / 3).max(3), again: set.again - 1, plain: false, hollow: 0.0, ..breakable.clone() };
            world.insert(made, again);
        }
    }
    // What ran into it goes on through, less what it took to break it.
    if let Some(body) = striker.and_then(|by| world.get_mut::<RigidBody>(by)) {
        body.apply_impulse(push_dir * through);
    }
    wake_round(world, Some(entity), collider_bounds(&collider, &whole).expand(0.3));
    look::dust(world, hit.at, set.stuff, reach);
    despawn_recursive(world, entity);
}

/// Where an entity is now: a body, or anything else that hangs from nothing, where its own
/// `Transform` says (the step has just moved it); what hangs from something, where it was last
/// frame.
pub(crate) fn where_is(world: &World, entity: Entity) -> Option<(Vec3, glam::Quat)> {
    let (translation, rotation) = match world.get::<Transform>(entity).filter(|_| !world.has::<crate::transform::Parent>(entity)) {
        Some(own) => (own.translation, own.rotation),
        None => {
            let (_, rotation, translation) = place_of(world, entity)?.to_scale_rotation_translation();
            (translation, rotation)
        }
    };
    (translation.is_finite() && rotation.is_finite()).then(|| (translation, rotation.normalize()))
}

fn collider_bounds(collider: &Collider, at: &Iso) -> Aabb {
    collider.shapes.iter().fold(Aabb::EMPTY, |b, (offset, shape)| b.union(&shape.aabb(&at.mul(offset))))
}

/// Wakes every body near a place, so that what rested on what was there falls.
pub(crate) fn wake_round(world: &mut World, not: Option<Entity>, bounds: Aabb) {
    let near: Vec<Entity> = world
        .get_resource::<PhysicsWorld>()
        .map_or(Vec::new(), |physics| physics.colliders().iter().filter(|c| c.body.is_some() && Some(c.entity) != not && c.aabb.overlaps(&bounds)).map(|c| c.entity).collect());
    for entity in near {
        if let Some(body) = world.get_mut::<RigidBody>(entity) {
            body.wake();
        }
    }
}

/// Each step: no piece turns faster than it can be held (see [`FASTEST_TURNING`]); heaps of
/// pieces that have lain still a while are put to sleep together (see [`STILL`]); and small
/// pieces go when their time is up, shrinking away over their last second.
pub(crate) fn fade(world: &mut World) {
    let Some(all) = world.storage::<Piece>().map(|all| all.entities().to_vec()) else { return };
    let dt = world.get_resource::<FixedTime>().map_or(1.0 / 60.0, |fixed| fixed.timestep_secs());
    let mut done = Vec::new();
    // Each piece that is awake, and whether it has been still a while.
    let mut awake: Vec<(Entity, bool)> = Vec::new();
    for entity in all {
        let Some(reach) = world.get::<Piece>(entity).map(|piece| piece.reach.max(0.02)) else { continue };
        let Some((at, turn)) = world.get::<Transform>(entity).map(|t| (t.translation, t.rotation)) else { continue };
        let (mut asleep, mut shaking) = (true, false);
        if let Some(body) = world.get_mut::<RigidBody>(entity) {
            if body.angular_velocity.length() > FASTEST_TURNING / reach {
                body.angular_velocity = body.angular_velocity.clamp_length_max(FASTEST_TURNING / reach);
            }
            asleep = body.is_sleeping();
            // Going nowhere, but to and fro where it is.
            shaking = body.linear_velocity.length() + body.angular_velocity.length() * reach > 0.3;
        }
        let Some(piece) = world.get_mut::<Piece>(entity) else { continue };
        piece.age += dt;
        if !asleep {
            let (was, facing, for_how_long) = &mut piece.still;
            if was.distance(at) < STILL.0 && facing.angle_between(turn) * reach < STILL.0 && !shaking {
                *for_how_long += dt;
            } else {
                (*was, *facing, *for_how_long) = (at, turn, 0.0);
            }
            awake.push((entity, *for_how_long >= STILL.1));
        }
        if piece.linger <= 0.0 {
            continue;
        }
        let left = piece.linger - piece.age;
        if left <= 0.0 {
            done.push(entity);
        } else if left < 1.0 {
            if let Some(transform) = world.get_mut::<Transform>(entity) {
                transform.scale = Vec3::splat(left.max(0.05));
            }
        }
    }
    // The physics puts a body to sleep when it has gone slowly a while, but a piece in a heap is
    // jolted each time one it touches goes to sleep, and so is never slow for long enough. So a
    // piece that has gone nowhere for a while, whatever jolts there were, is put to sleep.
    for (entity, still) in awake {
        if !still {
            continue;
        }
        let Some((at, turn)) = world.get::<Transform>(entity).map(|t| (t.translation, t.rotation)) else { continue };
        if let Some(body) = world.get_mut::<RigidBody>(entity) {
            (body.sleeping, body.idle, body.slept_at) = (true, 0.0, Some((at, turn)));
            (body.linear_velocity, body.angular_velocity) = (Vec3::ZERO, Vec3::ZERO);
        }
    }
    for entity in done {
        world.despawn(entity);
    }
}

/// Pieces that have gone no further than this (metres, at their furthest corner) for this long
/// (seconds) are still: slower than the physics puts a body to sleep at, on average, whatever
/// jolts there were.
const STILL: (f32, f32) = (0.02, 0.5);

/// The set breakables break in, after blasts have gone off.
pub const BREAKING: &str = "mira.physics.breaking";

pub struct BreakablePlugin;

impl Plugin for BreakablePlugin {
    fn build(&self, app: &mut App) {
        app.register_type::<Breakable>()
            .register_type::<Wall>()
            .register_unsaved_type::<Breaking>()
            .register_unsaved_type::<Piece>()
            .on_add::<Breakable>(arrive)
            .on_remove::<Breaking>(leave)
            .on_remove::<Piece>(piece_gone)
            .on_add::<Wall>(wall::arrive)
            .on_remove::<Wall>(wall::leave)
            .init_resource::<Placing>()
            .add_systems(Stage::FixedUpdate, (break_up, fade).chain().after(super::STEP).after(super::blast::BLASTS).in_set(BREAKING));
        app.world.resource_mut::<Placing>().0.push(look::follow);
        app.world.resource_mut::<Placing>().0.push(wall::follow);
        app.register_unsaved_type::<Laid>();
        app.add_feature(Feature::new("Glass pane", "A pane of glass a metre wide and a metre and a half high, held where it stands, that shatters at a knock into shards.").with(Breakable::pane()).lifted(0.75))
            .add_feature(Feature::new("Crate", "A wooden crate of 80 centimetres, about 50 kg, that bursts into boards and splinters when it is hit hard, dropped from high or blown up.").with(Breakable::crate_box()).lifted(0.4))
            .add_feature(Feature::new("Wall", "A brick wall three metres long and two high, laid brick on brick, that a car can knock through and a blast can bring down.").with(Wall::default()).standing());
    }
}
