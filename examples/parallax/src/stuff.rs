//! Every material in the demo, made once at the start on every core.

use mira::{
    glam::Vec3,
    prelude::*,
    render::{
        surfaces::{stone, stuff, Maps, Pictures},
        Mesh,
    },
};

use crate::textures;

/// A material and how many metres its pictures cover.
#[derive(Clone, Copy)]
pub struct Stuff {
    pub material: Material,
    pub across: f32,
    /// Its colour overall, for the light it gives back.
    pub color: Vec3,
}

impl Stuff {
    fn new(raw: Raw, images: &mut Assets<Image>) -> Self {
        let Raw { pictures, across, color } = raw;
        let material = Material {
            color: Color::WHITE,
            roughness: 1.0,
            metallic: 1.0,
            base_color_texture: Some(images.add(pictures.color)),
            normal_texture: Some(images.add(pictures.normal)),
            normal_strength: 1.0,
            metallic_roughness_texture: Some(images.add(pictures.finish)),
            ..Default::default()
        };
        Self { material, across, color }
    }

    /// One colour all over, with no pictures.
    pub fn plain(color: Vec3, roughness: f32, metallic: f32) -> Self {
        Self { material: Material { color: Color::rgb(color.x, color.y, color.z), roughness, metallic, ..Default::default() }, across: 1.0, color }
    }

    /// Something that shines of itself.
    pub fn glowing(color: Vec3, light: Vec3) -> Self {
        let mut stuff = Self::plain(color, 0.4, 0.0);
        stuff.material.emissive = Color::rgb(light.x, light.y, light.z);
        stuff
    }

    /// The same, tinted.
    pub fn tinted(mut self, tint: Vec3) -> Self {
        let c = self.material.color;
        self.material.color = Color::rgb(c.r * tint.x, c.g * tint.y, c.b * tint.z);
        self.color *= tint;
        self
    }

    /// The same, duller or shinier: multiplies the roughness.
    pub fn rougher(mut self, by: f32) -> Self {
        self.material.roughness *= by;
        self
    }

    /// A mesh whose texture places are in metres, made to wear it.
    pub fn on(&self, mesh: &Mesh) -> Mesh {
        let mut mesh = mesh.clone();
        for v in &mut mesh.vertices {
            v.uv = v.uv.map(|c| c / self.across);
        }
        mesh
    }
}

/// What the ship and the traveller are made of.
#[derive(Clone, Copy)]
pub struct Stuffs {
    pub plating: Stuff,
    pub bronze: Stuff,
    pub brass: Stuff,
    pub slate: Stuff,
    pub walnut: Stuff,
    pub limestone: Stuff,
    pub sawn: Stuff,
    pub canvas: Stuff,
    pub leather: Stuff,
    pub iron: Stuff,
}

/// A material's pictures, before they are the game's.
struct Raw {
    pictures: Pictures,
    across: f32,
    color: Vec3,
}

/// Every material made, on any thread.
pub struct RawStuffs(Vec<Raw>);

impl RawStuffs {
    pub fn make(size: u32) -> Self {
        let makers: [(fn(u32) -> Maps, u32); 8] = [
            (textures::plating, size * 2),
            (|size| stuff::bronze(size, 0), size),
            (|size| stone::slate(size, 0), size),
            (|size| stuff::walnut(size, 0), size),
            (|size| stone::limestone(size, 0), size),
            (|size| stone::sawn(size, 0), size),
            (|size| stuff::canvas(size, 0), size / 2),
            (|size| stuff::leather(size, 0), size / 2),
        ];
        Self(
            makers
                .iter()
                .map(|(maker, size)| {
                    let maps = maker(*size);
                    let seen: Vec<Vec3> = maps.texels.iter().step_by(97).map(|t| t.color).collect();
                    Raw { pictures: maps.pictures(), across: maps.across, color: seen.iter().sum::<Vec3>() / seen.len() as f32 }
                })
                .collect(),
        )
    }
}

impl Stuffs {
    /// With nothing drawn on them, for a test that wants only shapes.
    #[cfg(test)]
    pub fn plain() -> Self {
        Self::new(RawStuffs::make(8), &mut Assets::default())
    }

    pub fn new(raw: RawStuffs, images: &mut Assets<Image>) -> Self {
        let mut made = raw.0.into_iter().map(|raw| Stuff::new(raw, images));
        let mut next = || made.next().expect("a material for each maker");
        let (plating, bronze, slate, walnut, limestone, sawn, canvas, leather) = (next(), next(), next(), next(), next(), next(), next(), next());
        Self {
            plating,
            // The same metal, kept polished.
            brass: bronze.tinted(Vec3::new(1.5, 1.42, 1.15)).rougher(0.62),
            iron: bronze.tinted(Vec3::new(0.18, 0.22, 0.32)).rougher(1.2),
            bronze,
            slate,
            walnut,
            limestone,
            sawn,
            canvas,
            leather,
        }
    }
}
