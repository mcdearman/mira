//! Harrow County as it is seen: the land in pieces round the bus, what grows and stands on
//! it, the marks that wheels leave in it and the dust they raise.
//!
//! What the land *is* comes from `land.rs`, and nothing here decides that: this draws it. The
//! game says where the bus is, and where it is seen from, in [`Focus`]; the rest follows.

pub mod chunks;
pub mod crops;
pub mod dust;
mod light;
mod noise;
pub mod props;
pub mod tracks;
pub mod view;

use std::sync::Arc;

use mira::{
    glam::Vec2,
    ground::{GroundKind, Grounds},
    prelude::*,
    render::Gpu,
};

use crate::land::{self, Ground};

pub use light::light;
#[allow(unused_imports)]
pub use light::sky;

/// Where the world is made round, set by the game every frame.
#[derive(Clone, Copy, Debug, Default)]
pub struct Focus {
    /// The bus.
    pub at: Vec3,
    /// The camera.
    pub eye: Vec3,
}

/// The pictures and the material the ground is painted with.
pub(crate) struct Paints {
    pub ground: Material,
}

/// What the county is, for whatever of the engine's asks what is at a place.
struct County;

impl mira::ground::Ground for County {
    fn height(&self, at: Vec2) -> Option<f32> {
        Some(land::height(at.x, at.y))
    }

    fn normal(&self, at: Vec2) -> Vec3 {
        land::ground(at.x, at.y).1
    }

    fn kind(&self, at: Vec2) -> (GroundKind, f32) {
        match land::spot(at.x, at.y).ground {
            Ground::Tarmac => (GroundKind::Floor, 0.0),
            Ground::Grass => (GroundKind::Grass, 1.0),
            // Whatever is sown there has the soil to itself.
            Ground::Gravel | Ground::Soil | Ground::Stubble | Ground::Wheat | Ground::Corn | Ground::Mud => (GroundKind::Soil, 0.0),
        }
    }
}

fn county(app: &mut App) {
    app.init_resource::<Grounds>();
    app.world.resource_mut::<Grounds>().put("county", Arc::new(County));
}

pub fn plugin(app: &mut App) {
    county(app);
    app.init_resource::<Focus>()
        .init_resource::<chunks::Chunks>()
        .init_resource::<crops::Crops>()
        .init_resource::<props::Props>()
        .init_resource::<tracks::Tracks>()
        .init_resource::<dust::Dust>()
        .add_systems(Stage::Startup, setup)
        .add_systems(Stage::PreUpdate, dust::follow)
        // After the game has moved everything, and before it is drawn.
        .add_systems(Stage::PostUpdate, (chunks::follow, crops::follow, props::follow, tracks::draw));
}

/// Where a thing of the world's stands, known at once. The engine works out where things are
/// before these systems run, so what they put up would otherwise not be drawn until the next
/// frame: and land swapped for finer land would be a hole for one.
fn placed(at: Transform) -> (Transform, GlobalTransform) {
    (at, GlobalTransform(at.matrix()))
}

fn setup(world: &mut World) {
    let shaders = &mut world.resource_mut::<Gpu>().shaders;
    shaders.add("field::land", mira::shader!("land.wgsl"));
    shaders.add("field::ground", mira::shader!("ground.wgsl"));
    shaders.add("field::canopy", mira::shader!("canopy.wgsl"));
    shaders.add("field::track", mira::shader!("track.wgsl"));
    let (mottle, clods) = std::thread::scope(|scope| {
        let mottle = scope.spawn(noise::mottle);
        let clods = noise::clods();
        (mottle.join().expect("a picture of noise"), clods)
    });
    let images = world.resource_mut::<Assets<Image>>();
    let ground = Material {
        base_color_texture: Some(images.add(mottle)),
        metallic_roughness_texture: Some(images.add(clods)),
        roughness: 1.0,
        ..Default::default()
    };
    world.insert_resource(Paints { ground });
    // A light air from the west, for dust to drift on.
    world.resource_mut::<Particles>().wind = WIND;
    crops::setup(world);
    tracks::setup(world);
}

const WIND: Vec3 = Vec3::new(1.3, 0.0, 0.7);

/// Whether the land about the bus is made and can be driven on.
pub fn ready(world: &World) -> bool {
    let land = world.get_resource::<chunks::Chunks>().is_some_and(chunks::Chunks::ready);
    // What stands on it too, once there are models for it.
    let standing = !world.contains_resource::<props::PropModels>() || world.resource::<props::Props>().ready();
    land && standing
}

/// Puts the county back as it was: the air clear, no tracks, nothing trodden down or knocked
/// over. The bus may begin again far from where it ended, so wait for [`ready`] once more: a
/// frame or two where the land is still there, a few tenths of a second where it is not.
pub fn restart(world: &mut World) {
    chunks::restart(world);
    tracks::restart(world);
    crops::restart(world);
    props::restart(world);
    let particles = world.resource_mut::<Particles>();
    *particles = Particles::default();
    particles.wind = WIND;
}

#[cfg(test)]
mod tests;
