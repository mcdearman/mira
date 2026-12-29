//! What the yard's own pieces look like: boxes of wood, stone, brick and earth, worked out by the
//! engine's surfaces. Nothing is drawn where there is no renderer, as in the tests.

use mira::{
    physics::{Collider, RigidBody},
    prelude::*,
    render::MadeOf,
};

/// What a piece is made of, and how it is tinted.
#[derive(Clone, Copy, Debug)]
pub struct Stuff {
    pub what: &'static str,
    pub tint: Color,
}

pub const WOOD: Stuff = Stuff { what: "wood", tint: Color::rgb(1.35, 1.15, 0.9) };
pub const OLD_WOOD: Stuff = Stuff { what: "wood", tint: Color::rgb(0.95, 0.85, 0.7) };
pub const STONE: Stuff = Stuff { what: "limestone", tint: Color::rgb(1.0, 1.0, 1.0) };
pub const BRICK: Stuff = Stuff { what: "sandstone", tint: Color::rgb(0.95, 0.62, 0.5) };
pub const EARTH: Stuff = Stuff { what: "soil", tint: Color::rgb(1.05, 0.98, 0.9) };

/// Gives an entity a mesh made of a stuff, where the game draws.
pub fn dress(world: &mut World, entity: Entity, mesh: Mesh, stuff: Stuff) {
    let Some(handle) = world.get_resource_mut::<Assets<Mesh>>().map(|meshes| meshes.add(mesh)) else { return };
    world.insert(entity, (Mesh3d(handle), Material { roughness: 0.85, ..Default::default() }, MadeOf { detail: 512, ..MadeOf::new(stuff.what).tinted(stuff.tint) }));
}

/// A box that stays where it is put: a post, a beam, a plinth. `half` is half its size each way.
pub fn solid(world: &mut World, name: &str, at: Transform, half: Vec3, stuff: Stuff) -> Entity {
    let entity = world.spawn((at, Collider::cuboid(half).with_friction(0.7), Name::new(name)));
    dress(world, entity, Mesh::rounded_box(half * 2.0, 0.015), stuff);
    entity
}

/// A wooden box that falls, slides and is thrown about, and does not break.
pub fn crate_box(world: &mut World, name: &str, at: Vec3, side: f32, mass: f32) -> Entity {
    let half = Vec3::splat(side * 0.5);
    let entity = world.spawn((Transform::from_translation(at), Collider::cuboid(half).with_friction(0.6), RigidBody::dynamic().with_mass(mass), Name::new(name)));
    dress(world, entity, Mesh::rounded_box(half * 2.0, 0.02), WOOD);
    entity
}
