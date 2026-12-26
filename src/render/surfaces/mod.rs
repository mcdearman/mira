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
    /// How large it is and its colour overall, from a glance at it.
    glance: Arc<OnceLock<(f32, Vec3)>>,
}

impl Recipe {
    pub fn new(make: impl Fn(u32, u32) -> Maps + Send + Sync + 'static) -> Self {
        Self { make: Arc::new(make), glance: Arc::default() }
    }

    /// Its texels. Not for the main thread of a game that is being played.
    pub fn make(&self, size: u32, seed: u32) -> Maps {
        (self.make)(size, seed)
    }

    /// Metres across, and its colour overall.
    fn glance(&self) -> (f32, Vec3) {
        *self.glance.get_or_init(|| {
            let maps = self.make(16, 0);
            (maps.across, maps.texels.iter().map(|texel| texel.color).sum::<Vec3>() / maps.texels.len().max(1) as f32)
        })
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
#[derive(Clone, Debug, PartialEq, Eq)]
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
#[derive(Debug)]
struct Dressed {
    from: MadeOf,
    /// Its pictures, while they are being made.
    waiting: Option<[Handle<Image>; 3]>,
}

impl Component for Dressed {}

/// Gives a new one what it lacks.
fn arrive(world: &mut World, entity: Entity) {
    if !world.has::<Transform>(entity) {
        world.insert(entity, Transform::IDENTITY);
    }
}

/// Before a thing is no longer made of anything.
fn leave(world: &mut World, entity: Entity) {
    if world.remove::<Dressed>(entity).is_none() {
        return;
    }
    if world.get::<Surface>(entity).is_some_and(|surface| surface.shader == SHADER) {
        world.remove::<Surface>(entity);
    }
    if let Some(material) = world.get_mut::<Material>(entity) {
        *material = Material { roughness: 0.8, metallic: 0.0, base_color_texture: None, normal_texture: None, normal_strength: 1.0, metallic_roughness_texture: None, flow: Vec2::ZERO, ..*material };
    }
}

/// Every frame: whatever is newly made of something, or of something else, is given its look.
fn dress(world: &mut World) {
    let all: Vec<Entity> = world.storage::<MadeOf>().map_or(Vec::new(), |all| all.entities().to_vec());
    for entity in all {
        let Some(made) = world.get::<MadeOf>(entity) else { continue };
        let ready = match world.get::<Dressed>(entity) {
            Some(dressed) if dressed.from == made.sound() => match dressed.waiting {
                None => continue,
                Some(pictures) => {
                    let there = |picture| world.get_resource::<Assets<Image>>().is_some_and(|images| images.get(picture).is_some());
                    if !pictures.into_iter().all(there) {
                        continue;
                    }
                    Some(pictures)
                }
            },
            _ => None,
        };
        let made = made.sound();
        match ready {
            Some(pictures) => finish(world, entity, made, pictures),
            None => begin(world, entity, made),
        }
    }
}

/// Asks for the pictures; until they are made it is of one colour, their own overall.
fn begin(world: &mut World, entity: Entity, made: MadeOf) {
    if !world.contains_resource::<Assets<Image>>() || !world.contains_resource::<AssetServer>() {
        return;
    }
    let shows = world.has::<Mesh3d>(entity) || world.has::<Model>(entity) || world.has::<PrefabInstance>(entity) || world.get::<Children>(entity).is_some_and(|below| below.iter().next().is_some());
    let asked = world.resource_scope(|world, server: &mut AssetServer| {
        if !shows {
            let meshes = world.resource_mut::<Assets<Mesh>>();
            let block = server.shape(meshes, "shape:block:1").expect("a block of a metre");
            world.insert(entity, Mesh3d(block));
        }
        let glance = server.recipe(&made.what).map(Recipe::glance);
        let name = MadeName { what: made.what.clone(), seed: made.seed, size: made.detail };
        let images = world.resource_mut::<Assets<Image>>();
        let mut pictures = [Handle::from_id(0); 3];
        for (picture, which) in pictures.iter_mut().zip(WHICH) {
            *picture = server.made_image(images, &name.of(which)).map_err(|why| format!("{why:#}"))?;
        }
        Ok::<_, String>((glance.map_or(Vec3::ONE, |(_, color)| color), pictures))
    });
    match asked {
        Ok((color, pictures)) => {
            let before = world.get::<Material>(entity).copied().unwrap_or_default();
            // Going from one surface to another it keeps the last one's look until the new one is
            // there.
            if !world.has::<Dressed>(entity) {
                let t = made.tint;
                let plain = Material { color: Color { r: t.r * color.x, g: t.g * color.y, b: t.b * color.z, a: t.a }, roughness: 0.8, metallic: 0.0, base_color_texture: None, normal_texture: None, metallic_roughness_texture: None, ..before };
                world.insert(entity, plain);
                if world.get::<Surface>(entity).is_some_and(|surface| surface.shader == SHADER) {
                    world.remove::<Surface>(entity);
                }
            }
            world.insert(entity, Dressed { from: made, waiting: Some(pictures) });
        }
        Err(why) => {
            log::warn!("{why}");
            world.insert(entity, Dressed { from: made, waiting: None });
        }
    }
}

fn finish(world: &mut World, entity: Entity, made: MadeOf, [color, normal, finish]: [Handle<Image>; 3]) {
    let own = world.get_resource::<AssetServer>().and_then(|server| server.recipe(&made.what)).map_or(1.0, |recipe| recipe.glance().0);
    let across = if made.across > 0.0 { made.across } else { own.max(0.001) };
    let before = world.get::<Material>(entity).copied().unwrap_or_default();
    let material = Material {
        color: made.tint,
        roughness: made.roughness,
        metallic: 1.0,
        base_color_texture: Some(color),
        normal_texture: Some(normal),
        // The bumps are as steep as they are high for how wide they are laid.
        normal_strength: made.relief * (own / across).clamp(0.1, 10.0),
        metallic_roughness_texture: Some(finish),
        height_texture: None,
        flow: Vec2::new(1.0 / across, 0.0),
        ..before
    };
    world.insert(entity, material);
    // A game's own shader is left: it has the pictures to draw with.
    if !world.has::<Surface>(entity) {
        world.insert(entity, Surface::new(SHADER));
    }
    world.insert(entity, Dressed { from: made, waiting: None });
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

fn load_shader(world: &mut World) {
    if let Some(gpu) = world.get_resource_mut::<Gpu>() {
        gpu.shaders.add(SHADER, crate::shader!("made.wgsl"));
    }
}

pub(super) struct SurfacesPlugin;

impl Plugin for SurfacesPlugin {
    fn build(&self, app: &mut App) {
        app.register_type::<MadeOf>()
            .on_add::<MadeOf>(arrive)
            .on_remove::<MadeOf>(leave)
            .add_systems(Stage::PreStartup, load_shader)
            .add_systems(Stage::First, dress);
        app.add_feature(
            Feature::new("Block", "A metre of stone, wood, soil, bronze or whatever its mira.MadeOf says; scale it to any size and it is not stretched.")
                .with(MadeOf::default())
                .with(Collider::cuboid(Vec3::splat(0.5)))
                .lifted(0.5),
        );
    }
}
