//! A wall laid block on block: each block a breakable body of its own, laid half a block over from
//! those below, so that what runs into it knocks blocks out and the rest fall as they would.

use glam::{Quat, Vec3};

use super::{Breakable, Stuff};
use crate::{
    ecs::{Component, Entity, World},
    physics::RigidBody,
    reflect::{NotSaved, Reflect},
    transform::{Name, Transform},
};

/// Lays a wall at its entity, the middle of its foot there, running along its X. Its blocks are
/// bodies of their own, laid anew when the scene is loaded; while none has moved they follow the
/// wall where it is put and as its settings say.
#[derive(Clone, Debug, PartialEq, Reflect)]
#[reflect(name = "mira.Wall", default)]
pub struct Wall {
    /// How long, high and thick it is, in metres.
    pub size: Vec3,
    pub stuff: Stuff,
    /// How long and high each block is, about: they are made to fit. Bigger than a real brick, so
    /// that a wall is tens of bodies and not a thousand; and the fewer rows, the steadier it
    /// stands (five or fewer settle at once).
    pub block: Vec3,
    /// How hard a push breaks a block, in newton-seconds; 0 for its stuff's own.
    pub strength: f32,
}

impl Component for Wall {}

impl Default for Wall {
    fn default() -> Self {
        Self { size: Vec3::new(3.0, 2.0, 0.25), stuff: Stuff::Brick, block: Vec3::new(0.5, 0.4, 0.25), strength: 0.0 }
    }
}

impl Wall {
    /// A dry stone wall of big blocks.
    pub fn stone() -> Self {
        Self { stuff: Stuff::Stone, block: Vec3::new(0.6, 0.5, 0.3), size: Vec3::new(3.0, 2.0, 0.3), ..Self::default() }
    }

    /// Its settings within reason.
    fn sound(&self) -> Self {
        let size = if self.size.is_finite() { self.size.clamp(Vec3::splat(0.05), Vec3::new(40.0, 12.0, 4.0)) } else { Self::default().size };
        // No block smaller than a twentieth of its length or height, nor than four centimetres.
        let least = (size / 20.0).max(Vec3::splat(0.04));
        let block = if self.block.is_finite() { self.block.clamp(least, size) } else { Self::default().block.clamp(least, size) };
        Self { size, block, stuff: self.stuff, strength: if self.strength.is_finite() { self.strength.max(0.0) } else { 0.0 } }
    }

    /// Each block's middle and size, from the middle of its foot.
    pub fn blocks(&self) -> Vec<(Vec3, Vec3)> {
        let set = self.sound();
        let rows = (set.size.y / set.block.y).round().max(1.0) as usize;
        let across = (set.size.x / set.block.x).round().max(1.0) as usize;
        let (long, high) = (set.size.x / across as f32, set.size.y / rows as f32);
        // A few millimetres between blocks side by side, so that they don't hold each other up.
        let gap = (long * 0.01).min(0.003);
        let mut out = Vec::new();
        for row in 0..rows {
            let y = (row as f32 + 0.5) * high;
            let start = -set.size.x * 0.5;
            let mut put = |from: f32, length: f32| out.push((Vec3::new(from + length * 0.5, y, 0.0), Vec3::new(length - gap, high, set.size.z)));
            if row % 2 == 0 || across == 1 {
                for i in 0..across {
                    put(start + long * i as f32, long);
                }
            } else {
                put(start, long * 0.5);
                for i in 0..across - 1 {
                    put(start + long * (i as f32 + 0.5), long);
                }
                put(start + long * (across as f32 - 0.5), long * 0.5);
            }
        }
        out
    }
}

/// The blocks a wall laid, and where. Not saved.
#[derive(Clone, Debug, Default, Reflect)]
#[reflect(name = "mira.Laid", default)]
pub struct Laid {
    #[reflect(skip)]
    blocks: Vec<(Entity, Vec3, Quat)>,
    #[reflect(skip)]
    from: Option<(Wall, Vec3, Quat)>,
}

impl Component for Laid {}

impl Laid {
    /// Each block it laid, and where it laid it.
    pub fn blocks(&self) -> &[(Entity, Vec3, Quat)] {
        &self.blocks
    }
}

pub(super) fn arrive(world: &mut World, entity: Entity) {
    if !world.has::<Transform>(entity) {
        world.insert(entity, Transform::IDENTITY);
    }
    if !world.has::<Laid>(entity) {
        world.insert(entity, Laid::default());
    }
    lay(world, entity);
}

pub(super) fn leave(world: &mut World, entity: Entity) {
    if let Some(laid) = world.get_mut::<Laid>(entity) {
        let blocks = std::mem::take(&mut laid.blocks);
        for (block, ..) in blocks {
            world.despawn(block);
        }
    }
    world.remove::<Laid>(entity);
}

/// Lays it, or lays it again where none of its blocks has moved and it has moved or changed.
fn lay(world: &mut World, entity: Entity) {
    let (Some(wall), Some(at)) = (world.get::<Wall>(entity).cloned(), super::where_is(world, entity)) else { return };
    let Some(laid) = world.get::<Laid>(entity) else { return };
    if laid.from.as_ref().is_some_and(|(had, p, q)| *had == wall && *p == at.0 && *q == at.1) {
        return;
    }
    let untouched = laid.blocks.iter().all(|(block, p, q)| world.get::<Transform>(*block).is_some_and(|t| t.translation == *p && t.rotation == *q));
    if !untouched {
        return;
    }
    let old = world.get_mut::<Laid>(entity).map(|laid| std::mem::take(&mut laid.blocks)).unwrap_or_default();
    for (block, ..) in old {
        world.despawn(block);
    }
    let set = wall.sound();
    let mut blocks = Vec::new();
    for (middle, size) in set.blocks() {
        let p = at.0 + at.1 * middle;
        let breakable = Breakable { strength: set.strength, ..Breakable { stuff: set.stuff, ..Breakable::brick(size) } };
        let block = world.spawn((Transform { translation: p, rotation: at.1, ..Transform::IDENTITY }, NotSaved, Name::new("Wall block"), breakable));
        // Laid still, it sleeps until something comes.
        if let Some(body) = world.get_mut::<RigidBody>(block) {
            body.sleeping = true;
            body.slept_at = Some((p, at.1));
        }
        blocks.push((block, p, at.1));
    }
    if let Some(laid) = world.get_mut::<Laid>(entity) {
        laid.blocks = blocks;
        laid.from = Some((wall, at.0, at.1));
    }
}

/// Every frame: each wall laid again where it has moved or changed, while none of its blocks has.
pub(super) fn follow(world: &mut World) {
    let Some(all) = world.storage::<Wall>().map(|all| all.entities().to_vec()) else { return };
    for entity in all {
        lay(world, entity);
    }
}
