//! What things are made of, worked out from noise and not read from files: rock, wood, cloth,
//! bronze, earth. Put [`MadeOf`] on anything with a mesh and it is made of that, whatever its
//! shape and size, with no texture coordinates to lay out:
//!
//! ```ignore
//! commands.spawn((at, Mesh3d(mesh), MadeOf::new("limestone")));
//! ```
//!
//! Each kind is a recipe: a function that says what one texel is (its colour, how high it stands,
//! how rough and how metal), from which come the three pictures a card draws with. They are
//! made on a background thread the first time something needs them, and are assets like any
//! others, by names such as `made:limestone:0:1024:color`. A game adds its own recipes with
//! [`App::add_surface`]. See `docs/SURFACES.md`.

use std::{
    collections::BTreeMap,
    panic::{catch_unwind, AssertUnwindSafe},
    sync::{Arc, OnceLock},
};

use glam::{Vec2, Vec3};

use crate::{
    app::{App, Plugin, Stage},
    asset_server::{AssetServer, Model},
    assets::{Assets, Handle},
    ecs::{Component, Entity, World},
    feature::Feature,
    physics::Collider,
    prefab::PrefabInstance,
    reflect::Reflect,
    render::{Color, Gpu, Image, Material, Mesh, Mesh3d, Surface},
    transform::{Children, Transform},
};

pub mod graph;
#[cfg(test)]
mod graph_tests;
pub mod maps;
pub mod stone;
pub mod stuff;
#[cfg(test)]
mod tests;

pub use maps::{Maps, Pictures, Texel};

/// The shader that lays the pictures on.
const SHADER: &str = "mira::made";

/// What the names of pictures made from code begin with.
pub(crate) const MADE: &str = "made:";
/// A surface's three pictures, by the last part of their names.
pub(crate) const WHICH: [&str; 3] = ["color", "normal", "finish"];

/// What a thing is made of. The pictures are laid on in metres and from three sides, so any
/// mesh will do, and the thing's [`Material`] is given over to them.
#[derive(Clone, Debug, PartialEq, Reflect)]
#[reflect(name = "mira.MadeOf", default)]
pub struct MadeOf {
    /// Which recipe: `limestone`, `sandstone`, `rock`, `basalt`, `travertine`, `slate`,
    /// `cut_stone`, `soil`, `grass`, `sand`, `salt`, `snow`, `ice`, `wood`, `bronze`, `canvas`,
    /// `leather`, `panels`, or one of the game's own.
    pub what: String,
    /// Another number, another piece of the same.
    pub seed: u32,
    /// Multiplies its colour.
    pub tint: Color,
    /// How many metres the pictures cover before they repeat; 0 for the size it is in life.
    pub across: f32,
    /// How deep its bumps look: 1 as made, 0 flat.
    pub relief: f32,
    /// Multiplies how rough it is: less for polished, more for worn.
    pub roughness: f32,
    /// Texels along each side of its pictures: 512 for what is small or far off, 2048 for what
    /// is seen from very near. A power of two.
    pub detail: u32,
}

impl Component for MadeOf {}

impl Default for MadeOf {
    fn default() -> Self {
        Self { what: "limestone".into(), seed: 0, tint: Color::WHITE, across: 0.0, relief: 1.0, roughness: 1.0, detail: 1024 }
    }
}

impl MadeOf {
    pub fn new(what: impl Into<String>) -> Self {
        Self { what: what.into(), ..Default::default() }
    }

    pub fn tinted(mut self, tint: Color) -> Self {
        self.tint = tint;
        self
    }

    /// The same settings with nothing in them past reason.
    fn sound(&self) -> Self {
        let within = |n: f32, low: f32, high: f32, or: f32| if n.is_finite() { n.clamp(low, high) } else { or };
        let light = |n: f32| within(n, 0.0, 100.0, 1.0);
        let t = self.tint;
        Self {
            what: self.what.trim().to_owned(),
            seed: self.seed,
            tint: Color { r: light(t.r), g: light(t.g), b: light(t.b), a: light(t.a) },
            across: if self.across > 0.0 { within(self.across, 0.001, 1e5, 0.0) } else { 0.0 },
            relief: within(self.relief, 0.0, 8.0, 1.0),
            roughness: within(self.roughness, 0.0, 8.0, 1.0),
            detail: self.detail.clamp(16, 4096).next_power_of_two(),
        }
    }
}

/// How to make a surface: its texels, for how many along each side and which piece of it.
#[derive(Clone)]
pub struct Recipe {
    make: Arc<dyn Fn(u32, u32) -> Maps + Send + Sync>,
    glance: Arc<OnceLock<Glance>>,
}

/// What a recipe comes to, taken overall, from a few of its texels.
#[derive(Clone, Copy)]
struct Glance {
    /// Metres across.
    across: f32,
    color: Vec3,
    metal: f32,
}

impl Recipe {
    pub fn new(make: impl Fn(u32, u32) -> Maps + Send + Sync + 'static) -> Self {
        Self { make: Arc::new(make), glance: Arc::default() }
    }

    /// Its texels. Not for the main thread of a game that is being played.
    pub fn make(&self, size: u32, seed: u32) -> Maps {
        (self.make)(size, seed)
    }

    fn glance(&self) -> Glance {
        *self.glance.get_or_init(|| {
            // A game's own may fail: that is said where its pictures are made.
            let Ok(maps) = catch_unwind(AssertUnwindSafe(|| self.make(16, 0))) else {
                return Glance { across: 1.0, color: Vec3::ONE, metal: 0.0 };
            };
            let many = maps.texels.len().max(1) as f32;
            Glance { across: maps.across, color: maps.texels.iter().map(|texel| texel.color).sum::<Vec3>() / many, metal: maps.texels.iter().map(|texel| texel.metal).sum::<f32>() / many }
        })
    }

    /// Whether it is that very one, and not another of its name.
    pub(crate) fn is(&self, other: &Recipe) -> bool {
        Arc::ptr_eq(&self.glance, &other.glance)
    }
}

/// What the engine has recipes for.
pub(crate) fn recipes() -> BTreeMap<String, Recipe> {
    use {stone::*, stuff::*};
    let v = Vec3::new;
    // Seeds far apart, so that one piece shares none of its noises with the next.
    fn of(make: impl Fn(u32, u32) -> Maps + Send + Sync + 'static) -> Recipe {
        Recipe::new(move |size, seed| make(size, (seed & 0xf_ffff) * 1009))
    }
    [
        ("limestone", of(limestone)),
        ("sandstone", of(move |size, seed| sandstone(size, v(0.52, 0.255, 0.14), v(0.27, 0.105, 0.055), 203 + seed))),
        ("rock", of(move |size, seed| gneiss(size, v(0.165, 0.16, 0.156), v(0.05, 0.049, 0.053), 205 + seed))),
        ("basalt", of(basalt)),
        ("travertine", of(travertine)),
        ("slate", of(slate)),
        ("cut_stone", of(sawn)),
        ("soil", of(soil)),
        ("grass", of(turf)),
        ("sand", of(move |size, seed| sand(size, v(0.5, 0.4, 0.27), 204 + seed))),
        ("salt", of(salt)),
        ("snow", of(|size, seed| ice(size, 1.0, seed))),
        ("ice", of(|size, seed| ice(size, 0.12, seed))),
        ("wood", of(walnut)),
        ("bronze", of(bronze)),
        ("canvas", of(canvas)),
        ("leather", of(leather)),
        ("panels", of(panels)),
    ]
    .into_iter()
    .map(|(name, recipe)| (name.to_owned(), recipe))
    .collect()
}

/// One surface's pictures as an asset's name gives them.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct MadeName {
    pub what: String,
    pub seed: u32,
    pub size: u32,
}

impl MadeName {
    pub fn read(name: &str) -> Option<Self> {
        let mut parts = name.strip_prefix(MADE)?.rsplitn(4, ':');
        let (which, size, seed, what) = (parts.next()?, parts.next()?, parts.next()?, parts.next()?);
        let size = size.parse().ok().filter(|size: &u32| size.is_power_of_two() && (16..=4096).contains(size))?;
        WHICH.contains(&which).then_some(Self { what: what.to_owned(), seed: seed.parse().ok()?, size })
    }

    /// Which of the three the picture of this name is, by its place in [`WHICH`].
    pub fn which(name: &str) -> usize {
        WHICH.iter().position(|which| name.ends_with(which)).unwrap_or(0)
    }

    pub fn of(&self, which: &str) -> String {
        format!("{MADE}{}:{}:{}:{which}", self.what, self.seed, self.size)
    }
}

/// The three pictures, in the order of [`WHICH`].
pub(crate) fn pictures(recipe: &Recipe, made: &MadeName) -> [Image; 3] {
    let Pictures { color, normal, finish } = recipe.make(made.size, made.seed).pictures();
    [color, normal, finish]
}

/// What a thing was last made of, and how far that has got. Not saved: it is found out again.
struct Dressed {
    from: MadeOf,
    /// The recipe as it was then: a game may put another in its place. None where there is none
    /// of that name.
    recipe: Option<Recipe>,
    /// `MadeOf` has been written since, if only with what it said before: the whole entity may
    /// have been put back as it was at some other moment, its material too.
    written: bool,
    /// Its pictures, while they are being made, and those it has on.
    waiting: Option<[Handle<Image>; 3]>,
    worn: Option<[Handle<Image>; 3]>,
    /// What to give back when it is no longer made of anything: the material it had, where that
    /// is known, and the block it was given for want of a mesh.
    before: Option<Material>,
    block: Option<Handle<Mesh>>,
}

impl Component for Dressed {}

/// The pictures things are waiting for, which nothing else refers to yet.
pub(crate) fn awaited(world: &mut World) -> Vec<Handle<Image>> {
    world.query::<&Dressed>().iter().filter_map(|dressed| dressed.waiting).flatten().collect()
}

/// Gives a new one what it lacks.
fn arrive(world: &mut World, entity: Entity) {
    if !world.has::<Transform>(entity) {
        world.insert(entity, Transform::IDENTITY);
    }
}

fn written(world: &mut World, entity: Entity) {
    if let Some(dressed) = world.get_mut::<Dressed>(entity) {
        dressed.written = true;
    }
}

/// Before a thing is no longer made of anything.
fn leave(world: &mut World, entity: Entity) {
    let Some(Dressed { before, block, .. }) = world.remove::<Dressed>(entity) else { return };
    if world.get::<Surface>(entity).is_some_and(|surface| surface.shader == SHADER) {
        world.remove::<Surface>(entity);
    }
    if let Some(material) = world.get_mut::<Material>(entity) {
        let had = before.unwrap_or(Material { color: material.color, ..Default::default() });
        *material = Material {
            color: had.color,
            roughness: had.roughness,
            metallic: had.metallic,
            base_color_texture: had.base_color_texture,
            normal_texture: had.normal_texture,
            normal_strength: had.normal_strength,
            metallic_roughness_texture: had.metallic_roughness_texture,
            height_texture: had.height_texture,
            alpha_cutoff: had.alpha_cutoff,
            flow: had.flow,
            ..*material
        };
    }
    if block.is_some() && world.get::<Mesh3d>(entity).map(|mesh| mesh.0) == block {
        world.remove::<Mesh3d>(entity);
    }
}

/// Whether it still has on what it was last given.
fn wears(world: &World, entity: Entity, pictures: [Handle<Image>; 3]) -> bool {
    let has = |m: &Material| [m.base_color_texture, m.normal_texture, m.metallic_roughness_texture] == pictures.map(Some);
    world.get::<Material>(entity).is_some_and(has) && world.has::<Surface>(entity)
}

/// Every frame: whatever is newly made of something, or of something else, is given its look.
fn dress(world: &mut World) {
    let all: Vec<Entity> = world.storage::<MadeOf>().map_or(Vec::new(), |all| all.entities().to_vec());
    for entity in all {
        if !world.contains_resource::<Assets<Image>>() {
            return;
        }
        let Some(server) = world.get_resource::<AssetServer>() else { return };
        let Some(made) = world.get::<MadeOf>(entity).map(MadeOf::sound) else { continue };
        let anew = world.get::<Dressed>(entity).is_none_or(|dressed| {
            // One at a time, or a number dragged about would have as many made as it passes.
            if dressed.waiting.is_some_and(|pictures| pictures.into_iter().any(|picture| server.is_loading(picture))) {
                return false;
            }
            let the_same = match (&dressed.recipe, server.recipe(&made.what)) {
                (Some(then), Some(now)) => then.is(now),
                (then, now) => then.is_none() && now.is_none(),
            };
            dressed.from != made || !the_same || dressed.written || dressed.worn.is_some_and(|pictures| !wears(world, entity, pictures))
        });
        if anew {
            begin(world, entity, made);
        }
        let images = world.resource::<Assets<Image>>();
        if let Some(pictures) = world.get::<Dressed>(entity).and_then(|dressed| dressed.waiting) {
            if pictures.into_iter().all(|picture| images.get(picture).is_some()) {
                finish(world, entity, pictures);
            }
        }
    }
}

/// Asks for the pictures; until they are made it is of one colour, their own overall.
fn begin(world: &mut World, entity: Entity, made: MadeOf) {
    let shows = world.has::<Mesh3d>(entity) || world.has::<Model>(entity) || world.has::<PrefabInstance>(entity) || world.get::<Children>(entity).is_some_and(|below| below.iter().next().is_some());
    let first = !world.has::<Dressed>(entity);
    let unsaid = world.get::<Dressed>(entity).is_none_or(|dressed| dressed.from != made);
    let (asked, block, recipe) = world.resource_scope(|world, server: &mut AssetServer| {
        let block = (!shows).then(|| server.shape(world.resource_mut::<Assets<Mesh>>(), "shape:block:1").expect("a block of a metre"));
        let recipe = server.recipe(&made.what).cloned();
        let name = MadeName { what: made.what.clone(), seed: made.seed, size: made.detail };
        let images = world.resource_mut::<Assets<Image>>();
        let mut pictures = [Handle::from_id(0); 3];
        for (picture, which) in pictures.iter_mut().zip(WHICH) {
            match server.made_image(images, &name.of(which)) {
                Ok(there) => *picture = there,
                Err(why) => {
                    if unsaid {
                        log::warn!("{why:#}");
                    }
                    return (None, block, recipe);
                }
            }
        }
        (Some(pictures), block, recipe)
    });
    if let Some(block) = block {
        world.insert(entity, Mesh3d(block));
    }
    if first {
        let there = world.get::<Material>(entity).copied();
        // One that comes from a scene saved with these pictures on it: what it had before them
        // is not known.
        let already = there.and_then(|material| material.base_color_texture).is_some_and(|picture| {
            world.resource::<AssetServer>().name_of(picture).is_some_and(|name| MadeName::read(name).is_some())
        });
        let before = (!already).then(|| there.unwrap_or_default());
        world.insert(entity, Dressed { from: made.clone(), recipe: None, written: false, waiting: None, worn: None, before, block });
        // Going from one surface to another it keeps the last one's look until the new one is
        // there.
        if let (Some(_), Some(recipe)) = (asked, &recipe) {
            let (t, Glance { color, .. }) = (made.tint, recipe.glance());
            let color = Color { r: t.r * color.x, g: t.g * color.y, b: t.b * color.z, a: t.a };
            let plain = Material { color, roughness: 0.8, metallic: 0.0, base_color_texture: None, normal_texture: None, metallic_roughness_texture: None, ..there.unwrap_or_default() };
            world.insert(entity, plain);
            if world.get::<Surface>(entity).is_some_and(|surface| surface.shader == SHADER) {
                world.remove::<Surface>(entity);
            }
        }
    }
    let dressed = world.get_mut::<Dressed>(entity).expect("it has been given one");
    *dressed = Dressed { from: made, recipe, written: false, waiting: asked, worn: None, before: dressed.before, block: dressed.block.or(block) };
}

fn finish(world: &mut World, entity: Entity, pictures: [Handle<Image>; 3]) {
    let Some(Dressed { from: made, recipe: Some(recipe), .. }) = world.get::<Dressed>(entity) else { return };
    let (made, Glance { across: own, metal, .. }) = (made.clone(), recipe.glance());
    let across = if made.across > 0.0 { made.across } else { own.max(0.001) };
    let before = world.get::<Material>(entity).copied().unwrap_or_default();
    // A game's own shader is left: it has the pictures to draw with.
    let others = world.get::<Surface>(entity).is_some_and(|surface| surface.shader != SHADER);
    let [color, normal, finish] = pictures;
    let material = Material {
        color: made.tint,
        roughness: made.roughness,
        // Where it is metal is in its picture, and the engine's own shader for these goes by
        // that alone. What this says is what a traced ray that meets it is told.
        metallic: if others { 1.0 } else { metal },
        base_color_texture: Some(color),
        normal_texture: Some(normal),
        // The bumps are as steep as they are high for how wide they are laid.
        normal_strength: made.relief * (own / across).clamp(0.1, 10.0),
        metallic_roughness_texture: Some(finish),
        height_texture: None,
        // The colour picture's alpha is how high it stands, and cuts nothing out.
        alpha_cutoff: None,
        flow: Vec2::new(1.0 / across, 0.0),
        ..before
    };
    world.insert(entity, material);
    if !others {
        world.insert(entity, Surface::new(SHADER));
    }
    if let Some(dressed) = world.get_mut::<Dressed>(entity) {
        (dressed.waiting, dressed.worn) = (None, Some(pictures));
    }
}

impl App {
    /// Adds something for things to be [`MadeOf`]: a function that makes its texels, given how
    /// many there are along each side and a seed. One of the same name as another takes its
    /// place.
    ///
    /// ```ignore
    /// app.add_surface("rust", |size, seed| Maps::make(size, 1.0, 0.002, |p| {
    ///     let flakes = fractal2(p * 8.0, 8, 5, 0.6, seed);
    ///     Texel { color: Vec3::new(0.3, 0.12, 0.05) * (1.0 + flakes), height: 0.5 + flakes * 0.4, rough: 0.9, metal: 0.0 }
    /// }));
    /// ```
    pub fn add_surface(&mut self, name: impl Into<String>, make: impl Fn(u32, u32) -> Maps + Send + Sync + 'static) -> &mut Self {
        self.init_resource::<AssetServer>();
        self.world.resource_mut::<AssetServer>().add_surface(name, Recipe::new(make));
        self
    }
}

/// At startup: the project's texture graphs (`textures/*.texture.json`) are added as surfaces,
/// each by its file's name, in place of a surface of that name; one that does not read is said
/// in the log.
pub(crate) fn add_graphs_in_folder(world: &mut World) {
    let Some(server) = world.get_resource::<AssetServer>() else { return };
    for (name, graph) in graph::in_folder(server.root()) {
        match graph {
            Ok(graph) => world.resource_mut::<AssetServer>().add_surface(name, graph.recipe()),
            Err(why) => log::warn!("{}/{name}{}: {why}", graph::FOLDER, graph::ENDING),
        }
    }
}

fn load_shader(world: &mut World) {
    if let Some(gpu) = world.get_resource_mut::<Gpu>() {
        gpu.shaders.add(SHADER, crate::shader!("made.wgsl"));
    }
}

pub(crate) struct SurfacesPlugin;

impl Plugin for SurfacesPlugin {
    fn build(&self, app: &mut App) {
        app.register_type::<MadeOf>()
            .on_add::<MadeOf>(arrive)
            .on_remove::<MadeOf>(leave)
            .on_change::<MadeOf>(written)
            .add_systems(Stage::PreStartup, load_shader)
            .add_systems(Stage::PreStartup, add_graphs_in_folder)
            .add_systems(Stage::First, dress);
        app.add_feature(
            Feature::new("Block", "A metre of stone, wood, soil, bronze or whatever its mira.MadeOf says; scale it to any size and it is not stretched.")
                .with(MadeOf::default())
                .with(Collider::cuboid(Vec3::splat(0.5)))
                .lifted(0.5),
        );
    }
}
