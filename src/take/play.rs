//! Playing a take back: each frame, every track's stand-in put where the take says, with no
//! solver running.

use std::collections::HashMap;

use glam::Vec3;

use super::{SharedTake, TrackLook, TrackShape};
use crate::{
    assets::Assets,
    ecs::{Component, Entity, World},
    physics::{
        breakable::{look, Stuff},
        ConvexHull,
    },
    reflect::NotSaved,
    render::{Color, Material, Mesh},
    sim::{FrameRate, Sample, SimClock},
    transform::{Name, Parent, Transform},
};

/// The stand-in of a take's track while it plays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Proxy {
    pub key: u32,
}

impl Component for Proxy {}

/// Shows a take: insert it as a resource, set [`Playback::at`] (or [`Playback::seek`]) each
/// frame, and the entities standing in for its tracks are put there before transforms are
/// propagated. It steps no tick and runs no solver.
pub struct Playback {
    take: SharedTake,
    /// The moment shown.
    pub at: Sample,
    /// How far forward the moment may move from one frame to the next and still be the same
    /// shot going on, in ticks: further, or any way back, is a jump, and the renderer forgets
    /// what it blended over time. One frame at 24 fps by default.
    pub continuous_ticks: f64,
    /// Whether the stand-ins are given meshes (off for a headless check).
    pub dress: bool,
    proxies: HashMap<u32, Entity>,
    shown: Option<Sample>,
    cut: bool,
}

/// What playback has done, for checks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PlaybackStats {
    /// Frames shown.
    pub frames: u64,
    /// Times what the renderer blended over time was forgotten: jumps and cuts.
    pub history_resets: u64,
}

impl Playback {
    pub fn new(take: SharedTake) -> Self {
        let first = take.header.first_tick;
        let hz = f64::from(take.header.hz.max(1));
        Self { take, at: Sample { tick: first, fraction: 0.0 }, continuous_ticks: hz / 24.0 + 1e-6, dress: true, proxies: HashMap::new(), shown: None, cut: false }
    }

    pub fn take(&self) -> &SharedTake {
        &self.take
    }

    /// Shows the moment `sample` from the next frame.
    pub fn seek(&mut self, sample: Sample) {
        self.at = sample;
    }

    /// Shows frame `frame` of a shot at `rate` starting at the take's tick 0.
    pub fn seek_frame(&mut self, frame: u64, rate: FrameRate) {
        self.at = SimClock::new(self.take.header.hz).sample_frame(frame, rate);
    }

    /// Marks a camera cut: the next frame starts afresh, with nothing blended from before it.
    pub fn cut(&mut self) {
        self.cut = true;
    }

    /// The stand-in of track `key`, while it is shown.
    pub fn proxy(&self, key: u32) -> Option<Entity> {
        self.proxies.get(&key).copied()
    }
}

/// Puts each track's stand-in where the take has it now. Runs in `PostUpdate`.
pub(crate) fn show(world: &mut World) {
    let Some(mut playback) = world.remove_resource::<Playback>() else {
        return;
    };
    let at = playback.at;
    let take = playback.take.clone();
    let jumped = playback.shown.is_some_and(|was| {
        let (was, now) = (was.tick as f64 + was.fraction, at.tick as f64 + at.fraction);
        now < was || now - was > playback.continuous_ticks
    });
    if jumped || playback.cut {
        if let Some(reset) = world.get_resource_mut::<crate::render::ResetHistory>() {
            reset.0 = true;
        } else {
            world.insert_resource(crate::render::ResetHistory(true));
        }
        world.resource_mut::<super::PlaybackStats>().history_resets += 1;
        playback.cut = false;
    }
    for track in &take.tracks {
        match take.sample(track.key, at) {
            Some(transform) => match playback.proxies.get(&track.key) {
                Some(&entity) if world.contains_entity(entity) => {
                    world.insert(entity, transform);
                }
                _ => {
                    let entity = world.spawn((transform, Proxy { key: track.key }, NotSaved));
                    if let Some(name) = &track.name {
                        world.insert(entity, Name::new(name.clone()));
                    }
                    if playback.dress {
                        dress(world, entity, &track.look);
                    }
                    playback.proxies.insert(track.key, entity);
                }
            },
            None => {
                if let Some(entity) = playback.proxies.remove(&track.key) {
                    world.despawn(entity);
                }
            }
        }
    }
    playback.shown = Some(at);
    if let Some(stats) = world.get_resource_mut::<super::PlaybackStats>() {
        stats.frames += 1;
    }
    world.insert_resource(playback);
}

fn stuff_named(name: &str) -> Option<Stuff> {
    Some(match name {
        "Glass" => Stuff::Glass,
        "Wood" => Stuff::Wood,
        "Stone" => Stuff::Stone,
        "Brick" => Stuff::Brick,
        _ => return None,
    })
}

fn rgb(c: [f32; 3]) -> Color {
    Color::rgb(c[0], c[1], c[2])
}

/// Gives a stand-in its look: a part for each of its shapes, dressed as a breakable of its stuff
/// is, or plainly in its colour.
fn dress(world: &mut World, entity: Entity, look: &TrackLook) {
    if !world.contains_resource::<Assets<Mesh>>() {
        return;
    }
    let stuff = look.stuff.as_deref().and_then(stuff_named);
    for (offset, turn, shape) in &look.shapes {
        let mesh = match shape {
            TrackShape::Cuboid { half } => look::mesh_of(&ConvexHull::cuboid(*half), &[], rgb(look.inside)),
            TrackShape::Convex { faces, cut } => {
                let mut points = Vec::new();
                let mut rings = Vec::new();
                for face in faces {
                    let base = points.len() as u32;
                    points.extend(face.iter().copied());
                    rings.push((base..base + face.len() as u32).collect::<Vec<_>>());
                }
                let Some(hull) = ConvexHull::from_rings(points, &rings) else {
                    continue;
                };
                look::mesh_of(&hull, cut, rgb(look.inside))
            }
            TrackShape::Sphere { radius } => Mesh::uv_sphere(*radius, 24, 12),
            TrackShape::Capsule { half_height, radius } => {
                let hull = ConvexHull::prism(*radius, *half_height + *radius, 16);
                look::mesh_of(&hull, &[], rgb(look.inside))
            }
        };
        let handle = world.resource_mut::<Assets<Mesh>>().add(mesh);
        let part = world.spawn((Transform { translation: *offset, rotation: *turn, scale: Vec3::ONE }, Parent(entity), Name::new("Look"), NotSaved));
        match stuff {
            Some(stuff) => look::dress_piece(world, part, handle, &stuff.kind()),
            None => {
                world.insert(part, (crate::render::Mesh3d(handle), Material { color: rgb(look.color), roughness: 0.8, ..Default::default() }));
            }
        }
    }
}
