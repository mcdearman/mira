//! A picture in a 2D game: put a [`Sprite`] on an entity and it is drawn as a picture of its
//! size, facing the 2D camera, in the plane of X across and Y up. See `docs/MODES.md`.
//!
//! ```ignore
//! let picture = images.add(Image::from_rgba(16, 16, pixels, true).pixelated());
//! commands.spawn((Transform::from_xyz(0.0, 1.0, 0.0), Sprite::new(picture, Vec2::new(1.0, 1.0))));
//! ```

use std::collections::HashMap;

use glam::{Vec2, Vec3, Vec4};

use crate::{
    app::{App, Plugin, Stage},
    assets::{Assets, Handle},
    ecs::{Component, Entity, World},
    feature::Feature,
    reflect::Reflect,
    render::{Color, Image, Material, Mesh, Mesh3d},
};

/// A picture drawn on its entity, facing +Z (the 2D camera's way), centred on the entity.
///
/// Its size is in the sprite and not in the entity's scale, so the scale and the turn are
/// the game's own. What is in front of what is z, as everything else is: nearer the camera,
/// in front. See-through pixels (alpha under a half) are cut away. Sprites of one picture and
/// one size are drawn together however many there are, and so are sprites of one sheet
/// whatever part of it each shows.
#[derive(Clone, Debug, PartialEq, Reflect)]
#[reflect(name = "mira.Sprite", default)]
pub struct Sprite {
    /// The picture, or none for a plain rectangle of `color`.
    pub image: Option<Handle<Image>>,
    /// How wide and tall it is, in metres.
    pub size: Vec2,
    /// Multiplies the picture: a tint, or the colour of a plain rectangle.
    pub color: Color,
    /// The part of the picture shown, for a sprite sheet: where it begins across and down from
    /// the top left, then how wide and tall, as fractions of the picture. None for all of it.
    pub region: Option<Vec4>,
    /// Mirrored left to right, and top to bottom.
    pub flip_x: bool,
    pub flip_y: bool,
}

impl Component for Sprite {}

impl Default for Sprite {
    fn default() -> Self {
        Self { image: None, size: Vec2::ONE, color: Color::WHITE, region: None, flip_x: false, flip_y: false }
    }
}

impl Sprite {
    pub fn new(image: Handle<Image>, size: Vec2) -> Self {
        Self { image: Some(image), size, ..Self::default() }
    }

    /// A plain rectangle of a colour.
    pub fn rectangle(color: Color, size: Vec2) -> Self {
        Self { color, size, ..Self::default() }
    }

    pub fn with_region(mut self, region: Vec4) -> Self {
        self.region = Some(region);
        self
    }

    /// The material it is drawn with.
    pub fn material(&self) -> Material {
        Material {
            color: self.color,
            base_color_texture: self.image,
            alpha_cutoff: Some(0.5),
            roughness: 1.0,
            double_sided: true,
            texture_region: self.region,
            ..Material::default()
        }
    }
}

/// The quad a sprite of a size and flip is drawn on, facing +Z.
pub fn quad(size: Vec2, flip_x: bool, flip_y: bool) -> Mesh {
    let mut mesh = Mesh::default();
    mesh.push_quad(Vec3::ZERO, Vec3::Z, Vec3::X * size.x * 0.5, Vec3::Y * size.y * 0.5);
    for vertex in &mut mesh.vertices {
        if flip_x {
            vertex.uv[0] = 1.0 - vertex.uv[0];
        }
        if flip_y {
            vertex.uv[1] = 1.0 - vertex.uv[1];
        }
    }
    mesh
}

/// What a sprite was last drawn as, so that it is drawn again only when it changes. Not saved.
#[derive(Clone, Debug, Default, PartialEq, Reflect)]
#[reflect(name = "mira.SpriteDrawn", default)]
pub struct SpriteDrawn {
    #[reflect(skip)]
    as_: Option<Sprite>,
}

impl Component for SpriteDrawn {}

/// The quads made so far, by size and flip, so that sprites of a size share one.
#[derive(Default)]
struct Quads(HashMap<(u32, u32, bool, bool), Handle<Mesh>>);

/// A white disc, for the Circle that the Place panel offers.
#[derive(Clone, Copy)]
pub struct DiscImage(pub Handle<Image>);

/// A white disc, its edge cut sharp at alpha a half.
pub fn disc(pixels: u32) -> Image {
    let mut data = Vec::with_capacity((pixels * pixels * 4) as usize);
    let half = pixels as f32 * 0.5;
    for y in 0..pixels {
        for x in 0..pixels {
            let at = Vec2::new(x as f32 + 0.5 - half, y as f32 + 0.5 - half);
            let inside = (half - at.length()).clamp(0.0, 1.0);
            data.extend([255, 255, 255, (inside * 255.0) as u8]);
        }
    }
    Image::from_rgba(pixels, pixels, data, true)
}

/// Gives each sprite its quad and material, and again whenever the sprite has changed.
pub(crate) fn draw(world: &mut World) {
    if !world.contains_resource::<Assets<Mesh>>() {
        return;
    }
    let changed: Vec<(Entity, Sprite)> = world
        .query::<(Entity, &Sprite, Option<&SpriteDrawn>)>()
        .iter()
        .filter(|(_, sprite, drawn)| drawn.is_none_or(|drawn| drawn.as_.as_ref() != Some(*sprite)))
        .map(|(entity, sprite, _)| (entity, sprite.clone()))
        .collect();
    if changed.is_empty() {
        return;
    }
    world.init_resource::<Quads>();
    for (entity, sprite) in changed {
        let key = (sprite.size.x.to_bits(), sprite.size.y.to_bits(), sprite.flip_x, sprite.flip_y);
        let known = world.resource::<Quads>().0.get(&key).copied();
        let mesh = match known {
            Some(mesh) => mesh,
            None => {
                let mesh = world.resource_mut::<Assets<Mesh>>().add(quad(sprite.size, sprite.flip_x, sprite.flip_y));
                world.resource_mut::<Quads>().0.insert(key, mesh);
                mesh
            }
        };
        let material = sprite.material();
        world.insert(entity, (Mesh3d(mesh), material, SpriteDrawn { as_: Some(sprite) }));
    }
}

/// Sprites, and the 2D things the Place panel offers: a sprite and a circle.
pub struct SpritePlugin;

impl Plugin for SpritePlugin {
    fn build(&self, app: &mut App) {
        app.register_type::<Sprite>().register_unsaved_type::<SpriteDrawn>();
        app.add_systems(Stage::PostUpdate, draw);
        app.add_feature(
            Feature::new("Sprite", "A picture in a 2D game, a metre square: white until it is given a picture or a colour. Its size, tint, sheet region and flips are the sprite's own.")
                .with(Sprite::default())
                .flat(),
        );
        if app.world.contains_resource::<Assets<Image>>() {
            let image = app.world.resource_mut::<Assets<Image>>().add(disc(64));
            app.world.insert_resource(DiscImage(image));
            app.add_feature(
                Feature::new("Circle", "A white disc a metre across, for a 2D game: a ball, a coin, a wheel.")
                    .with(Sprite { image: Some(image), ..Sprite::default() })
                    .flat(),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transform::Transform;

    fn app() -> App {
        let mut app = App::new();
        app.init_resource::<Assets<Mesh>>().init_resource::<Assets<Image>>();
        app.add_plugins(SpritePlugin);
        app
    }

    #[test]
    fn a_sprite_is_given_its_quad_and_material() {
        let mut app = app();
        let picture = app.world.resource_mut::<Assets<Image>>().add(disc(8));
        let entity = app.world.spawn((Transform::default(), Sprite::new(picture, Vec2::new(2.0, 3.0))));
        app.update();
        let mesh = app.world.get::<Mesh3d>(entity).expect("a mesh").0;
        let quad = app.world.resource::<Assets<Mesh>>().get(mesh).unwrap().clone();
        let (least, most) = quad.vertices.iter().fold((Vec3::splat(9.0), Vec3::splat(-9.0)), |(l, m), v| (l.min(v.position.into()), m.max(v.position.into())));
        assert_eq!(least, Vec3::new(-1.0, -1.5, 0.0));
        assert_eq!(most, Vec3::new(1.0, 1.5, 0.0));
        assert!(quad.vertices.iter().all(|v| v.normal == [0.0, 0.0, 1.0]));
        let material = app.world.get::<Material>(entity).unwrap();
        assert_eq!(material.base_color_texture, Some(picture));
        assert_eq!(material.alpha_cutoff, Some(0.5));
    }

    #[test]
    fn sprites_of_one_size_share_a_quad_and_change_when_changed() {
        let mut app = app();
        let a = app.world.spawn((Transform::default(), Sprite::default()));
        let b = app.world.spawn((Transform::from_xyz(2.0, 0.0, 0.0), Sprite::rectangle(Color::rgb(1.0, 0.0, 0.0), Vec2::ONE)));
        app.update();
        assert_eq!(app.world.get::<Mesh3d>(a).unwrap().0, app.world.get::<Mesh3d>(b).unwrap().0);
        app.world.get_mut::<Sprite>(b).unwrap().flip_x = true;
        app.world.get_mut::<Sprite>(b).unwrap().color = Color::rgb(0.0, 1.0, 0.0);
        app.update();
        assert_ne!(app.world.get::<Mesh3d>(a).unwrap().0, app.world.get::<Mesh3d>(b).unwrap().0);
        assert_eq!(app.world.get::<Material>(b).unwrap().color, Color::rgb(0.0, 1.0, 0.0));
    }

    #[test]
    fn a_flipped_quad_reads_its_picture_backwards() {
        let plain = quad(Vec2::ONE, false, false);
        let flipped = quad(Vec2::ONE, true, true);
        for (a, b) in plain.vertices.iter().zip(&flipped.vertices) {
            assert_eq!(a.position, b.position);
            assert_eq!(a.uv[0], 1.0 - b.uv[0]);
            assert_eq!(a.uv[1], 1.0 - b.uv[1]);
        }
        // The top of the picture is up.
        let top = plain.vertices.iter().find(|v| v.position[1] > 0.0).unwrap();
        assert_eq!(top.uv[1], 0.0);
    }
}
