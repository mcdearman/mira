//! Baking: each tick's settled poses written into a [`Take`] as the run goes.

use std::{collections::HashMap, path::PathBuf};

use glam::Vec3;

use super::{Chunk, Fingerprint, Frame, Pose, Take, TakeHeader, Track, TrackLook, TrackShape, FORMAT_VERSION, SOLVER_VERSION, UNITS};
use crate::{
    app::{App, Plugin, Stage},
    ecs::{Component, Entity, IntoSystems, World},
    physics::{breakable::Breakable, Collider, Grown, Joint, JointMotor, RigidBody, Shape},
    sim::SimClock,
    transform::{Name, Parent, Transform},
};

/// The set the baker runs in: in `FixedLast`, after each tick's pose has been recorded.
pub const BAKE: &str = "mira.take.bake";

/// Put on an entity that was moved by a jump this tick (a teleport, a respawn), so the take
/// does not blend across it. The baker takes it off once it has seen it.
#[derive(Clone, Copy, Debug, Default)]
pub struct Teleported;

impl Component for Teleported {}

/// Baking, and playing back: add it to an app to be able to do either.
pub struct TakePlugin;

impl Plugin for TakePlugin {
    fn build(&self, app: &mut App) {
        // Playback puts the stand-ins before any transform system of the frame runs: the
        // transform plugin's systems run in the order they were added only while nothing else
        // is ordered against them, so each is named here, or the world matrices (what is drawn)
        // are worked out before the poses are set, and show the frame before.
        use crate::transform::{add_global_transforms, interpolate_transforms, place_children, propagate_transforms, Parent};
        let show = super::play::show
            .before(place_children)
            .before(interpolate_transforms)
            .before(add_global_transforms)
            .before(crate::relation::sync::<Parent>)
            .before(propagate_transforms);
        app.add_systems(Stage::FixedLast, bake_tick.after(crate::transform::record_simulated_transforms).in_set(BAKE))
            .add_systems(Stage::PostUpdate, show)
            .init_resource::<super::PlaybackStats>();
    }
}

/// Makes a take as the simulation runs: insert it as a resource, and every tick after that
/// each rigid body's settled pose is kept. [`Baker::finish`] ends it.
///
/// Each body gets a track the first time the baker sees it, in the order of the entities then:
/// the same run gives the same keys. One that goes (despawned, or no longer a body) is marked
/// gone from the tick it went.
pub struct Baker {
    take: Take,
    keys: HashMap<Entity, u32>,
    /// Bodies that jumped (`Interpolate::reset`) since the last sample.
    jumped: std::collections::HashSet<Entity>,
    open: Option<Chunk>,
    /// Where to write the take each time a chunk fills, marked incomplete, so a bake cut short
    /// keeps what it had.
    path: Option<PathBuf>,
    /// Filled chunks not yet on disk.
    dirty: bool,
    /// The last tick kept or looked at.
    seen: Option<u64>,
}

impl Baker {
    /// A baker of a run at `hz` ticks a second, sampling every `sample_every` ticks, in chunks
    /// of `chunk_ticks` ticks. `fingerprint` is what the run was made from: see
    /// [`Baker::fingerprint_of`].
    pub fn new(hz: u32, sample_every: u32, chunk_ticks: u32, fingerprint: u64) -> Self {
        let sample_every = sample_every.max(1);
        // A chunk holds whole samples.
        let chunk_ticks = chunk_ticks.max(sample_every).div_ceil(sample_every) * sample_every;
        Self {
            take: Take {
                header: TakeHeader {
                    format_version: FORMAT_VERSION,
                    units: UNITS.into(),
                    solver_version: SOLVER_VERSION.into(),
                    fingerprint,
                    hz,
                    sample_every,
                    chunk_ticks,
                    first_tick: 0,
                    last_tick: 0,
                    complete: false,
                },
                tracks: Vec::new(),
                chunks: Vec::new(),
            },
            keys: HashMap::new(),
            jumped: std::collections::HashSet::new(),
            open: None,
            path: None,
            dirty: false,
            seen: None,
        }
    }

    /// Writes the take to `path` as each chunk fills, so what was baked is there if the app
    /// closes before [`Baker::finish`].
    pub fn writing_to(mut self, path: impl Into<PathBuf>) -> Self {
        self.path = Some(path.into());
        self
    }

    /// A fingerprint of what a run is made from: the solver version, `inputs` (whatever else
    /// the run reads: a scripted release's tick, recorded input), the clock (its rate and
    /// tick), the seed, the physics settings, and every simulated entity in entity order (each
    /// rigid body, collider and joint: its transform and those of what it is under, its body,
    /// collider, breakable, motor and joint settings). Not cameras, lights, looks or names:
    /// changing those keeps a take good.
    ///
    /// Work it out once the scene is set up, before the first tick, as the bake starts: a body's
    /// pose and velocity are in it, so the same scene a few ticks on has another.
    pub fn fingerprint_of(world: &mut World, inputs: &[u8]) -> u64 {
        use std::fmt::Write;
        let mut hash = Fingerprint::default();
        hash.add(SOLVER_VERSION.as_bytes()).add_u64(inputs.len() as u64).add(inputs);
        if let Some(clock) = world.get_resource::<SimClock>() {
            hash.add_u64(u64::from(clock.hz())).add_u64(clock.tick());
        }
        if let Some(rng) = world.get_resource::<crate::sim::SimRng>() {
            hash.add_u64(rng.seed());
        }
        if let Some(settings) = world.get_resource::<crate::physics::PhysicsSettings>() {
            let _ = write!(hash, "{settings:?}");
        }
        let mut simulated: Vec<Entity> = world
            .query::<(Entity, Option<&RigidBody>, Option<&Collider>, Option<&Joint>, Option<&Grown>)>()
            .iter()
            .filter(|(_, body, collider, joint, grown)| body.is_some() || collider.is_some() || joint.is_some() || grown.is_some())
            .map(|(e, ..)| e)
            .collect();
        simulated.sort_by_key(|e| (e.index(), e.generation()));
        // Entities are named by their place in this list, so an entity added elsewhere (a
        // camera) changes nothing.
        let rank: HashMap<Entity, usize> = simulated.iter().enumerate().map(|(i, e)| (*e, i)).collect();
        for &entity in &simulated {
            let _ = write!(
                hash,
                "|{:?}{:?}{:?}{:?}{:?}{:?}",
                world.get::<Transform>(entity),
                world.get::<RigidBody>(entity),
                world.get::<Collider>(entity),
                world.get::<Breakable>(entity),
                world.get::<JointMotor>(entity),
                world.get::<Grown>(entity),
            );
            if let Some(joint) = world.get::<Joint>(entity) {
                let _ = write!(hash, "joint {:?} {:?} {:?} {:?} {:?}", rank.get(&joint.a), joint.b.map(|b| rank.get(&b)), joint.anchor_a, joint.anchor_b, joint.kind);
            }
            // What it is under moves it: a simulated parent by its place, any other by where it is.
            let mut under = world.get::<Parent>(entity).map(|p| p.0);
            for _ in 0..64 {
                let Some(parent) = under else { break };
                if let Some(place) = rank.get(&parent) {
                    let _ = write!(hash, "under {place}");
                    break;
                }
                let _ = write!(hash, "under {:?}", world.get::<Transform>(parent));
                under = world.get::<Parent>(parent).map(|p| p.0);
            }
        }
        hash.get()
    }

    /// The key of the track that follows `entity`, while the baker follows it.
    pub fn key(&self, entity: Entity) -> Option<u32> {
        self.keys.get(&entity).copied()
    }

    /// The take so far.
    pub fn take(&self) -> &Take {
        &self.take
    }

    /// Ends the bake: the last chunk closed, the take marked complete, and written if it was
    /// writing. Gives the take.
    pub fn finish(mut self) -> Result<Take, super::TakeError> {
        self.close_chunk();
        self.take.header.complete = true;
        if let Some(path) = &self.path {
            self.take.write(path)?;
        }
        Ok(self.take)
    }

    /// Keeps the world as it is now, at the clock's current tick, as the take's first sample.
    /// Call it once the scene is set up, before the first tick; if it isn't called, the take
    /// starts with the first tick's state.
    pub fn begin(world: &mut World) {
        let tick = world.get_resource::<SimClock>().map_or(0, SimClock::tick);
        capture(world, tick);
    }

    /// Marks gone from `tick` each track whose entity `here` no longer finds.
    fn mark_gone(&mut self, tick: u64, here: impl Fn(Entity) -> bool) {
        let mut went: Vec<(Entity, u32)> = self.keys.iter().filter(|(e, _)| !here(**e)).map(|(e, k)| (*e, *k)).collect();
        went.sort_by_key(|(_, k)| *k);
        for (entity, key) in went {
            self.take.tracks[key as usize].gone = Some(tick);
            self.keys.remove(&entity);
        }
    }

    fn close_chunk(&mut self) {
        if let Some(chunk) = self.open.take() {
            if !chunk.frames.is_empty() {
                self.take.chunks.push(chunk);
                self.dirty = true;
            }
        }
    }

    fn push(&mut self, frame: Frame) {
        let chunk_ticks = u64::from(self.take.header.chunk_ticks);
        let first = self.take.header.first_tick;
        let start = first + (frame.tick - first) / chunk_ticks * chunk_ticks;
        if self.open.as_ref().is_some_and(|c| c.start != start) {
            self.close_chunk();
            self.flush();
        }
        self.take.header.last_tick = frame.tick;
        self.open.get_or_insert_with(|| Chunk { start, end: start + chunk_ticks, frames: Vec::new() }).frames.push(frame);
    }

    /// Writes what is baked so far, marked incomplete.
    fn flush(&mut self) {
        if !self.dirty {
            return;
        }
        if let Some(path) = &self.path {
            if let Err(e) = self.take.write(path) {
                log::warn!("take: writing {}: {e}", path.display());
            }
        }
        self.dirty = false;
    }
}

fn bake_tick(world: &mut World) {
    // Stepping from tick N has left the state of N + 1.
    let Some(tick) = world.get_resource::<SimClock>().map(|c| c.tick() + 1) else {
        return;
    };
    capture(world, tick);
}

/// Keeps the state of `tick` in the baker, if there is one and `tick` is a sampled tick.
fn capture(world: &mut World, tick: u64) {
    let Some(mut baker) = world.remove_resource::<Baker>() else {
        return;
    };
    if baker.seen.is_some_and(|seen| tick <= seen) {
        // Kept already (`Baker::begin`, then the first tick's own run).
        world.insert_resource(baker);
        return;
    }
    if baker.seen.is_none() {
        baker.take.header.first_tick = tick;
        baker.take.header.last_tick = tick;
    }
    baker.seen = Some(tick);
    let every = u64::from(baker.take.header.sample_every);
    if !(tick - baker.take.header.first_tick).is_multiple_of(every) {
        // No sample this tick; but what went is gone from the tick it went.
        baker.mark_gone(tick, |entity| world.get::<RigidBody>(entity).is_some());
        // A jump between samples is kept for the next one, so it isn't blended across.
        let jumped: Vec<Entity> = world.query::<(Entity, &crate::transform::Interpolate, &RigidBody)>().iter().filter(|(_, i, _)| i.jumped()).map(|(e, ..)| e).collect();
        baker.jumped.extend(jumped);
        world.insert_resource(baker);
        return;
    }
    let mut seen: Vec<(Entity, Transform, Vec3, Vec3, bool)> = world
        .query::<(Entity, &Transform, &RigidBody, Option<&Teleported>, Option<&crate::transform::Interpolate>)>()
        .iter()
        .map(|(e, t, b, marked, between)| (e, *t, b.linear_velocity, b.angular_velocity, marked.is_some() || between.is_some_and(|i| i.jumped())))
        .collect();
    seen.sort_by_key(|(e, ..)| (e.index(), e.generation()));
    let seen_now: std::collections::HashSet<Entity> = seen.iter().map(|(e, ..)| *e).collect();
    let mut poses = Vec::with_capacity(seen.len());
    for (entity, transform, linear, angular, jumped) in seen {
        let jumped = jumped || baker.jumped.remove(&entity);
        let key = match baker.keys.get(&entity) {
            Some(key) => *key,
            None => {
                let key = baker.take.tracks.len() as u32;
                let track = Track { key, name: world.get::<Name>(entity).map(|n| n.0.clone()), look: look_of(world, entity), born: tick, gone: None };
                baker.take.tracks.push(track);
                baker.keys.insert(entity, key);
                key
            }
        };
        poses.push((
            key,
            Pose {
                translation: transform.translation,
                rotation: transform.rotation,
                scale: transform.scale,
                linear_velocity: linear,
                angular_velocity: angular,
                teleport: jumped,
            },
        ));
        if jumped {
            world.remove::<Teleported>(entity);
        }
    }
    poses.sort_by_key(|(k, _)| *k);
    // What the baker knew that is there no more is gone from this tick.
    baker.mark_gone(tick, |entity| seen_now.contains(&entity));
    baker.push(Frame { tick, poses });
    world.insert_resource(baker);
}

/// What a body looks like, enough to draw a stand-in: its collider's shapes, and for a
/// breakable or a piece of one, its stuff's colours and which faces were broken.
fn look_of(world: &World, entity: Entity) -> TrackLook {
    let mut look = TrackLook::default();
    if let Some(breakable) = world.get::<Breakable>(entity) {
        let kind = breakable.stuff.kind();
        look.color = [kind.tint.r, kind.tint.g, kind.tint.b];
        look.inside = [kind.inside.r, kind.inside.g, kind.inside.b];
        look.stuff = Some(format!("{:?}", breakable.stuff));
    }
    let cut = world.get::<crate::physics::breakable::Breaking>(entity).map(|b| b.cut.clone()).unwrap_or_default();
    if let Some(collider) = world.get::<Collider>(entity) {
        for (iso, shape) in &collider.shapes {
            let shape = match shape {
                Shape::Sphere { radius } => TrackShape::Sphere { radius: *radius },
                Shape::Cuboid { half } => TrackShape::Cuboid { half: *half },
                Shape::Capsule { half_height, radius } => TrackShape::Capsule { half_height: *half_height, radius: *radius },
                Shape::Convex(hull) => {
                    let faces: Vec<Vec<Vec3>> = (0..hull.faces().len()).map(|f| hull.ring(f).collect()).collect();
                    let cut = (0..faces.len()).map(|i| cut.get(i).copied().unwrap_or(false)).collect();
                    TrackShape::Convex { faces, cut }
                }
                // Ground, triangles and fields don't move: they are the set, not the take.
                _ => continue,
            };
            look.shapes.push((iso.position, iso.rotation, shape));
        }
    }
    look
}
