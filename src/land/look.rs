//! What land is drawn with: three made surfaces in the four pictures a material has.
//!
//! The first is the level ground's colour and the second the steep ground's, each with its height
//! as alpha; the third has the normals of both, two numbers each; and the fourth is the third
//! ground's colour and height, whose bumps the shader finds from its heights. `land.wgsl` takes
//! them apart again.

use std::sync::Arc;

use glam::{Vec2, Vec3};

use super::{country::Country, turf};
use crate::{
    asset_server::AssetServer,
    assets::{Assets, Handle},
    ecs::World,
    render::{
        surfaces::{Maps, Recipe},
        Color, Image, Material,
    },
    tasks::{Mailbox, TaskPool},
};

pub(super) const SHADER: &str = "mira::land";

/// How rough each ground is, and how often its pictures repeat in a metre.
#[derive(Clone, Copy, Debug, Default)]
struct Numbers {
    rough: [f32; 3],
    often: [f32; 3],
}

struct Painted {
    pictures: [Image; 4],
    numbers: Numbers,
    size: u32,
}

/// The pictures of one land, and how far they have got.
pub(super) struct Look {
    made_of: [String; 3],
    pictures: [Handle<Image>; 4],
    done: Mailbox<Result<Painted, String>>,
    /// What it is drawn with, once the first and smallest pictures are there.
    pub material: Option<Material>,
    /// Texels along each side of those that are there.
    pub size: u32,
}

/// Texels of the pictures that are made first, and of those that take their place.
const FIRST: u32 = 64;
const FULL: u32 = 1024;

fn paint(recipes: &[Recipe; 3], size: u32) -> Painted {
    let maps: Vec<Maps> = recipes.iter().map(|recipe| recipe.make(size, 0)).collect();
    // A recipe may give another size than it was asked for: those can't share a picture.
    let mut maps: [Maps; 3] = maps.try_into().unwrap_or_else(|_| unreachable!("three recipes make three"));
    let least = maps.iter().map(|maps| maps.size).min().unwrap_or(size).max(1);
    for map in &mut maps {
        if map.size != least {
            let from = map.size;
            map.texels = (0..least * least).map(|n| map.texels[((n / least * from / least) * from + n % least * from / least) as usize]).collect();
            map.size = least;
        }
    }
    let [level, steep, third] = &maps;
    let rough = |maps: &Maps| maps.texels.iter().map(|texel| texel.rough).sum::<f32>() / maps.texels.len().max(1) as f32;
    let often = |maps: &Maps| 1.0 / maps.across.max(0.01);
    Painted {
        pictures: [level.color(), steep.color(), level.together(steep).0, third.color()],
        numbers: Numbers { rough: [rough(level), rough(steep), rough(third)], often: [often(level), often(steep), often(third)] },
        size: least,
    }
}

impl Look {
    /// Asks for the pictures of a country, or says there is nothing to make them with.
    pub fn new(world: &mut World, country: &Country) -> Option<Self> {
        if !world.contains_resource::<Assets<Image>>() {
            return None;
        }
        let server = world.get_resource::<AssetServer>()?;
        let find = |name: &str, or: &str| {
            // A game's own of the name comes before those that are only land's.
            let known = |name: &str| server.recipe(name).cloned().or_else(|| turf::recipe(name));
            known(name).or_else(|| {
                log::warn!("land can't be made of `{name}`, so it is made of {or}; there are {}", server.surfaces().chain(turf::NAMES).collect::<Vec<_>>().join(", "));
                known(or)
            })
        };
        let recipes = [
            find(&country.made_of[0], country.usual.level)?,
            find(&country.made_of[1], country.usual.steep)?,
            find(&country.made_of[2], country.usual.third)?,
        ];
        let compress = server.compress;
        let images = world.resource_mut::<Assets<Image>>();
        let pictures = [(); 4].map(|()| images.reserve());
        let done = Mailbox::default();
        let again = recipes.clone();
        TaskPool.spawn_fallible(&done.sender, move || paint(&recipes, FIRST));
        TaskPool.spawn_fallible(&done.sender, move || {
            let mut painted = paint(&again, FULL);
            if compress {
                for picture in &mut painted.pictures {
                    if let Some(processed) = picture.process() {
                        *picture = Image::from_processed(processed);
                    }
                }
            }
            painted
        });
        Some(Self { made_of: country.made_of.clone(), pictures, done, material: None, size: 0 })
    }

    /// Whether it is what a country is made of.
    pub fn is_of(&self, country: &Arc<Country>) -> bool {
        self.made_of == country.made_of
    }

    /// Takes in pictures that are done. Says whether the material is another than it was.
    pub fn take_in(&mut self, world: &mut World) -> bool {
        // One that failed has been said in the log, and what is there already stays.
        let Ok(Ok(painted)) = self.done.try_recv() else { return false };
        if painted.size <= self.size {
            return false;
        }
        self.size = painted.size;
        let images = world.resource_mut::<Assets<Image>>();
        for (handle, picture) in self.pictures.iter().zip(painted.pictures) {
            images.set(*handle, picture);
        }
        let Numbers { rough, often } = painted.numbers;
        let [level, steep, normals, third] = self.pictures.map(Some);
        let material = Material {
            color: Color::WHITE,
            roughness: rough[0],
            subsurface: rough[1],
            metallic: 0.0,
            base_color_texture: level,
            height_texture: steep,
            normal_texture: normals,
            metallic_roughness_texture: third,
            normal_strength: often[2],
            flow: Vec2::new(often[0], often[1]),
            ..Default::default()
        };
        self.material = Some(material);
        true
    }

    pub fn let_go(self, world: &mut World) {
        if let Some(images) = world.get_resource_mut::<Assets<Image>>() {
            for picture in self.pictures {
                images.remove(picture);
            }
        }
    }
}

/// The sea, where a shape has one: what it is drawn with.
pub(super) fn sea() -> Material {
    let deep = Vec3::new(0.008, 0.034, 0.042);
    Material { color: Color::rgb(deep.x, deep.y, deep.z), roughness: 0.05, waves: 0.22, flow: Vec2::new(0.06, 0.035), ..Default::default() }
}
