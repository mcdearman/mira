//! What land is drawn with: three made surfaces in the four pictures a material has.
//!
//! The first is the level ground's colour and the second the steep ground's, each with its height
//! as alpha; the third has the normals of both, two numbers each; and the fourth is the third
//! ground's colour and height, whose bumps the shader finds from its heights. `land.wgsl` takes
//! them apart again.

use glam::{Vec2, Vec3};

use super::{country::Country, shapes::Usual, turf};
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
    /// What the game had by those names when it was asked.
    had: [Option<Recipe>; 3],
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
        let find = |name: &str, or: &str, last: &str| {
            // A game's own of the name comes before those that are only land's.
            let known = |name: &str| server.recipe(name).cloned().or_else(|| turf::recipe(name));
            known(name).or_else(|| {
                // A shape of the game's own may name one there is none of, too.
                let (or, found) = [or, last].into_iter().find_map(|name| Some((name, known(name)?)))?;
                log::warn!("land can't be made of `{name}`, so it is made of {or}; there are {}", server.surfaces().chain(turf::NAMES).collect::<Vec<_>>().join(", "));
                Some(found)
            })
        };
        let any = Usual::default();
        let recipes = [
            find(&country.made_of[0], country.usual.level, any.level)?,
            find(&country.made_of[1], country.usual.steep, any.steep)?,
            find(&country.made_of[2], country.usual.third, any.third)?,
        ];
        let had = Self::had(server, country);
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
        Some(Self { made_of: country.made_of.clone(), had, pictures, done, material: None, size: 0 })
    }

    fn had(server: &AssetServer, country: &Country) -> [Option<Recipe>; 3] {
        country.made_of.each_ref().map(|name| server.recipe(name).cloned())
    }

    /// Whether it is what a country is made of, by the recipes the game has now: it may add one,
    /// or put another in its place, after land was made of it.
    pub fn is_of(&self, world: &World, country: &Country) -> bool {
        let same = |now: [Option<Recipe>; 3]| now.iter().zip(&self.had).all(|two| match two {
            (Some(now), Some(had)) => now.is(had),
            (now, had) => now.is_none() && had.is_none(),
        });
        self.made_of == country.made_of && world.get_resource::<AssetServer>().is_none_or(|server| same(Self::had(server, country)))
    }

    /// Takes in pictures that are done. Says whether the material is another than it was.
    pub fn take_in(&mut self, world: &mut World) -> bool {
        let painted = match self.done.try_recv() {
            Ok(Ok(painted)) => painted,
            // It has been said in the log, and what is there already stays. Where nothing is, land
            // of one colour is better than none that can be seen.
            Ok(Err(_)) if self.material.is_none() => {
                self.material = Some(plain());
                return true;
            }
            _ => return false,
        };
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

/// Land that there are no pictures for.
pub(super) fn plain() -> Material {
    Material { color: Color::rgb(0.09, 0.12, 0.04), ..Default::default() }
}

/// The sea, where a shape has one: what it is drawn with.
pub(super) fn sea() -> Material {
    let deep = Vec3::new(0.008, 0.034, 0.042);
    Material { color: Color::rgb(deep.x, deep.y, deep.z), roughness: 0.05, waves: 0.22, flow: Vec2::new(0.06, 0.035), ..Default::default() }
}
