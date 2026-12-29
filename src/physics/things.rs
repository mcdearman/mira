//! What is solid in a scene and stays where it is, for what is worked out from it away from the
//! game's own thread: where grass grows on a plain level, and how far a pond goes.

use std::{collections::HashMap, sync::Arc, time::Instant};

use glam::Vec2;

use super::{shape::Aabb, CharacterController, Collider, Iso, RigidBody, Shape};
use crate::{
    ecs::{Entity, World},
    transform::place_of,
};

/// Something solid that stays where it is.
#[derive(Clone, Debug)]
pub(crate) struct Thing {
    pub entity: Entity,
    pub shape: Shape,
    pub iso: Iso,
    pub bounds: Aabb,
}

impl Thing {
    /// Whether it is the same, where it was.
    pub fn same(&self, other: &Self) -> bool {
        self.is(other.entity, &other.shape, &other.iso)
    }

    /// Whether it is of an entity and a shape, where that is.
    pub fn is(&self, entity: Entity, shape: &Shape, iso: &Iso) -> bool {
        self.entity == entity && self.iso == *iso && match (&self.shape, shape) {
            (Shape::Sphere { radius: a }, Shape::Sphere { radius: b }) => a == b,
            (Shape::Cuboid { half: a }, Shape::Cuboid { half: b }) => a == b,
            (Shape::Capsule { half_height: a, radius: r }, Shape::Capsule { half_height: b, radius: s }) => (a, r) == (b, s),
            (Shape::HalfSpace { normal: a }, Shape::HalfSpace { normal: b }) => a == b,
            (Shape::TriMesh(a), Shape::TriMesh(b)) => Arc::ptr_eq(a, b),
            (Shape::Convex(a), Shape::Convex(b)) => Arc::ptr_eq(a, b),
            (Shape::Field(a), Shape::Field(b)) => Arc::ptr_eq(a, b),
            _ => false,
        }
    }
}

/// The solid things of the scene that stay where they are, looked over now and then for
/// everything of a kind together.
#[derive(Default)]
pub(crate) struct Things {
    looked: Option<Instant>,
    /// Those that were in the same place twice running, and a number that goes up as they change.
    pub settled: Vec<Thing>,
    pub number: u64,
    /// Where they have changed, each with its number.
    changes: Vec<(u64, Vec2, Vec2)>,
    seen: Vec<Thing>,
    /// Whether all that were seen had settled.
    still: bool,
}

/// How often they are looked over, in seconds.
pub(crate) const LOOK: f32 = 0.4;

/// Each thing that is solid, has no body and is not someone walking about, and where it is.
fn solid<'a>(world: &'a World) -> impl Iterator<Item = (Entity, &'a Shape, Iso)> + 'a {
    let colliders = world.storage::<Collider>();
    let entities = colliders.map_or(&[][..], |all| all.entities()).iter().copied();
    let there = entities.filter(|entity| !world.has::<RigidBody>(*entity) && !world.has::<CharacterController>(*entity));
    there.flat_map(move |entity| {
        let collider = colliders.and_then(|all| all.get(entity)).filter(|collider| !collider.sensor);
        let base = place_of(world, entity).map(|place| {
            let (_, rotation, translation) = place.to_scale_rotation_translation();
            Iso::new(translation, rotation)
        });
        let base = base.filter(|base| base.position.is_finite() && base.rotation.is_finite());
        let shapes = collider.map_or(&[][..], |collider| &collider.shapes);
        base.into_iter().flat_map(move |base| shapes.iter().map(move |(offset, shape)| (entity, shape, base.mul(offset))))
    })
}

impl Things {
    /// Looks over the scene, if it is time to.
    pub fn look(&mut self, world: &World) {
        let first = self.looked.is_none();
        if self.looked.is_some_and(|at| at.elapsed().as_secs_f32() < LOOK) {
            return;
        }
        self.looked = Some(Instant::now());
        // Most times nothing has changed, and to see that is quick.
        let mut had = self.seen.iter();
        let same = solid(world).all(|(entity, shape, iso)| had.next().is_some_and(|had| had.is(entity, shape, &iso)));
        if !first && self.still && same && had.next().is_none() {
            return;
        }
        let now: Vec<Thing> = solid(world).map(|(entity, shape, iso)| Thing { entity, shape: shape.clone(), iso, bounds: shape.aabb(&iso) }).collect();
        // Only what has not moved since the last look counts, so that a door does not take the grass
        // with it as it swings. What is there at the first look is all counted.
        let mut had: HashMap<Entity, Vec<&Thing>> = HashMap::new();
        self.seen.iter().for_each(|thing| had.entry(thing.entity).or_default().push(thing));
        let still = |thing: &Thing| first || had.get(&thing.entity).is_some_and(|all| all.iter().any(|had| had.same(thing)));
        let settled: Vec<Thing> = now.iter().filter(|thing| still(thing)).cloned().collect();
        self.still = settled.len() == now.len();
        if settled.len() != self.settled.len() || !settled.iter().zip(&self.settled).all(|(a, b)| a.same(b)) {
            let mut before: HashMap<Entity, Vec<&Thing>> = HashMap::new();
            self.settled.iter().for_each(|thing| before.entry(thing.entity).or_default().push(thing));
            let mut after: HashMap<Entity, Vec<&Thing>> = HashMap::new();
            settled.iter().for_each(|thing| after.entry(thing.entity).or_default().push(thing));
            let missing = |things: &[Thing], among: &HashMap<Entity, Vec<&Thing>>| {
                things.iter().filter(|thing| !among.get(&thing.entity).is_some_and(|all| all.iter().any(|other| other.same(thing)))).map(|thing| thing.bounds).collect::<Vec<_>>()
            };
            let places: Vec<_> = missing(&settled, &before).into_iter().chain(missing(&self.settled, &after)).collect();
            if !places.is_empty() {
                self.number += 1;
                self.changes.extend(places.iter().map(|bounds| (self.number, Vec2::new(bounds.min.x, bounds.min.z), Vec2::new(bounds.max.x, bounds.max.z))));
                // One who last asked long ago has all of it made again. What changed together is
                // forgotten together, or it would seem to be known where all of it was.
                if let Some(last) = self.changes.len().checked_sub(4097) {
                    let last = self.changes[last].0;
                    self.changes.retain(|(when, ..)| *when > last);
                }
            }
            self.settled = settled;
        }
        self.seen = now;
    }

    /// Where they have changed since a number, if that is still known.
    pub fn since(&self, number: u64) -> Option<Vec<(Vec2, Vec2)>> {
        if number == self.number {
            return Some(Vec::new());
        }
        let known = self.changes.first().is_some_and(|(first, ..)| *first <= number + 1);
        known.then(|| self.changes.iter().filter(|(when, ..)| *when > number).map(|(_, low, high)| (*low, *high)).collect())
    }
}
