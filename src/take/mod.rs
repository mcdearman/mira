//! Takes: a run of the simulation baked to a file, to be played back, scrubbed and rendered from
//! as many cameras as you like with no solver running. See `docs/TAKES.md`.
//!
//! Two kinds of saved data, kept apart:
//!
//! | Data | Kept in | What it is for |
//! | --- | --- | --- |
//! | Playback cache ([`Take`]) | Time-indexed track ids, poses, velocities, in chunks of ticks | Seek, scrub, retime and render |
//! | Restart checkpoint ([`checkpoint::Checkpoint`]) | Whole solver state, clock, random numbers, queued inputs | Resume a run, or branch a new take |
//!
//! A take is made by a [`Baker`] (a resource: insert one, run ticks, call [`Baker::finish`]),
//! written with [`Take::write`] and read with [`Take::read`]. A [`Playback`] (a resource) shows
//! a take: each frame it puts every track's proxy entity where the take says at
//! [`Playback::at`], blending between the two samples either side.

mod bake;
pub mod checkpoint;
mod format;
mod inputs;
mod play;
#[cfg(test)]
mod tests;

use std::{path::Path, sync::Arc};

use glam::{Quat, Vec3};

use crate::{sim::Sample, transform::Transform};

pub use bake::{Baker, Teleported, TakePlugin, BAKE};
pub use format::TakeError;
pub use inputs::{Input, InputLog};
pub use play::{Playback, PlaybackStats, Proxy};

/// The version of the file layout [`Take::write`] writes. A reader refuses any other.
pub const FORMAT_VERSION: u32 = 1;

/// Which solver a take was baked with, so a take baked by another can be told apart. Raise it
/// when the physics step changes what it gives for the same inputs.
pub const SOLVER_VERSION: &str = "mira-physics/1";

/// Every take is in these units: metres, seconds, radians; Y up, right-handed; rotations as
/// unit quaternions (x, y, z, w). Kept in the file so a reader never has to guess.
pub const UNITS: &str = "m s rad y-up right-handed quat-xyzw";

/// What a take was baked from, and how it is laid out.
#[derive(Clone, Debug, PartialEq)]
pub struct TakeHeader {
    pub format_version: u32,
    pub units: String,
    pub solver_version: String,
    /// A hash of what the simulation was run from: the scene's simulated parts, its settings,
    /// the seed and the recorded inputs. Change any of those and the take no longer matches;
    /// cameras, lights and looks are not in it, so changing them keeps the take good.
    pub fingerprint: u64,
    /// Ticks a second of the run.
    pub hz: u32,
    /// A sample every this many ticks (1 keeps every tick).
    pub sample_every: u32,
    /// How many ticks each chunk covers.
    pub chunk_ticks: u32,
    /// The first tick with a sample.
    pub first_tick: u64,
    /// The last tick with a sample.
    pub last_tick: u64,
    /// False until the bake was finished: a take cut short (the app closed, a crash) says so.
    pub complete: bool,
}

/// One thing a take follows: a body, by a key that stays the same for the whole take.
#[derive(Clone, Debug, PartialEq)]
pub struct Track {
    /// Its place among the take's tracks; the same from bake to playback.
    pub key: u32,
    pub name: Option<String>,
    /// What it looks like, to draw it with no scene behind it.
    pub look: TrackLook,
    /// The first tick it has a sample for: before that it isn't there.
    pub born: u64,
    /// The first tick it is gone at, if it went: from then on it isn't there.
    pub gone: Option<u64>,
}

/// Enough of a track's shape and colour to draw a stand-in for it.
#[derive(Clone, Debug, PartialEq)]
pub struct TrackLook {
    pub shapes: Vec<(Vec3, Quat, TrackShape)>,
    /// Linear RGB of its outside, and of faces broken open.
    pub color: [f32; 3],
    pub inside: [f32; 3],
    /// What a breakable is made of (`Stone`, `Brick`, `Glass`...), to be dressed as the
    /// breakable was: a hint for the look, nothing the simulation reads.
    pub stuff: Option<String>,
}

impl Default for TrackLook {
    fn default() -> Self {
        Self { shapes: Vec::new(), color: [0.8; 3], inside: [0.9; 3], stuff: None }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum TrackShape {
    Sphere { radius: f32 },
    Cuboid { half: Vec3 },
    Capsule { half_height: f32, radius: f32 },
    /// Its faces, each a ring of points going round anticlockwise seen from outside, and
    /// whether each was broken open.
    Convex { faces: Vec<Vec<Vec3>>, cut: Vec<bool> },
}

/// Where a track is at one sampled tick.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    pub translation: Vec3,
    pub rotation: Quat,
    pub scale: Vec3,
    pub linear_velocity: Vec3,
    pub angular_velocity: Vec3,
    /// It got here by a jump (a teleport, a reset), not by moving: nothing is blended into it
    /// from the sample before.
    pub teleport: bool,
}

impl Pose {
    pub fn transform(&self) -> Transform {
        Transform { translation: self.translation, rotation: self.rotation, scale: self.scale }
    }
}

/// The samples of the ticks from `start` up to but not including `end`.
#[derive(Clone, Debug, PartialEq)]
pub struct Chunk {
    pub start: u64,
    pub end: u64,
    /// One for each sampled tick in the range, in order.
    pub frames: Vec<Frame>,
}

/// Every track there at one sampled tick, by key, in key order.
#[derive(Clone, Debug, PartialEq)]
pub struct Frame {
    pub tick: u64,
    pub poses: Vec<(u32, Pose)>,
}

impl Frame {
    fn pose(&self, key: u32) -> Option<&Pose> {
        self.poses.binary_search_by_key(&key, |(k, _)| *k).ok().map(|i| &self.poses[i].1)
    }
}

/// A baked take: the playback cache of one run.
#[derive(Clone, Debug, PartialEq)]
pub struct Take {
    pub header: TakeHeader,
    pub tracks: Vec<Track>,
    pub chunks: Vec<Chunk>,
}

impl Take {
    /// Writes the take to `path`, the whole of it.
    pub fn write(&self, path: impl AsRef<Path>) -> Result<(), TakeError> {
        let mut file = std::io::BufWriter::new(std::fs::File::create(path)?);
        format::write(self, &mut file)?;
        use std::io::Write;
        file.flush()?;
        Ok(())
    }

    /// Reads a take from `path`. Refuses another format version; reads an incomplete take
    /// (its header says so) as far as it got.
    pub fn read(path: impl AsRef<Path>) -> Result<Self, TakeError> {
        let mut file = std::io::BufReader::new(std::fs::File::open(path)?);
        format::read(&mut file)
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::new();
        format::write(self, &mut out).expect("writing to memory");
        out
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self, TakeError> {
        format::read(&mut std::io::Cursor::new(bytes))
    }

    /// The sampled frame at `tick`, if there is one.
    pub fn frame(&self, tick: u64) -> Option<&Frame> {
        let chunk = self.chunk_of(tick)?;
        chunk.frames.binary_search_by_key(&tick, |f| f.tick).ok().map(|i| &chunk.frames[i])
    }

    fn chunk_of(&self, tick: u64) -> Option<&Chunk> {
        let i = self.chunks.partition_point(|c| c.end <= tick);
        self.chunks.get(i).filter(|c| c.start <= tick)
    }

    /// The sampled frames either side of `tick`: the last at or before it and the first after it.
    fn around(&self, tick: u64) -> (Option<&Frame>, Option<&Frame>) {
        let every = u64::from(self.header.sample_every.max(1));
        let first = self.header.first_tick;
        if tick < first {
            return (None, self.frame(first));
        }
        let before = first + (tick - first) / every * every;
        let before_frame = self.frame(before);
        let after_frame = if before == tick { self.frame(tick) } else { self.frame(before + every) };
        (before_frame, after_frame)
    }

    /// Whether the take covers the moment `sample`: between its first and last samples.
    pub fn covers(&self, sample: Sample) -> bool {
        let t = sample.tick as f64 + sample.fraction;
        t >= self.header.first_tick as f64 && t <= self.header.last_tick as f64
    }

    /// Where track `key` is at the moment `sample`: blended between the samples either side,
    /// its turn by the shortest way. `None` before it was born, once it is gone, and outside
    /// the take. A sample marked a teleport is not blended into: the track stays at the one
    /// before until the moment of the jump.
    pub fn sample(&self, key: u32, sample: Sample) -> Option<Transform> {
        self.sample_pose(key, sample).map(|p| p.transform())
    }

    /// As [`Take::sample`], with velocities blended too.
    pub fn sample_pose(&self, key: u32, sample: Sample) -> Option<Pose> {
        if !self.covers(sample) {
            return None;
        }
        let track = self.tracks.get(key as usize)?;
        let at = sample.tick as f64 + sample.fraction;
        if at < track.born as f64 || track.gone.is_some_and(|g| at >= g as f64) {
            return None;
        }
        let every = u64::from(self.header.sample_every.max(1));
        let (before, after) = self.around(sample.tick);
        let a = before.and_then(|f| f.pose(key).map(|p| (f.tick, *p)));
        let b = after.and_then(|f| f.pose(key).map(|p| (f.tick, *p)));
        match (a, b) {
            (Some((ta, pa)), Some((tb, pb))) if tb > ta => {
                let t = ((at - ta as f64) / (tb - ta) as f64).clamp(0.0, 1.0) as f32;
                if pb.teleport {
                    return Some(if t >= 1.0 { pb } else { pa });
                }
                Some(blend(&pa, &pb, t))
            }
            (Some((_, pa)), _) => Some(pa),
            // Born between two samples: it shows from its first one.
            (None, Some((tb, pb))) if tb.saturating_sub(sample.tick) < every => Some(pb),
            _ => None,
        }
    }

    /// Every track there at the moment `sample`, by key.
    pub fn sample_all(&self, sample: Sample) -> Vec<(u32, Transform)> {
        (0..self.tracks.len() as u32).filter_map(|key| self.sample(key, sample).map(|t| (key, t))).collect()
    }
}

fn blend(a: &Pose, b: &Pose, t: f32) -> Pose {
    Pose {
        translation: a.translation.lerp(b.translation, t),
        rotation: a.rotation.slerp(b.rotation, t),
        scale: a.scale.lerp(b.scale, t),
        linear_velocity: a.linear_velocity.lerp(b.linear_velocity, t),
        angular_velocity: a.angular_velocity.lerp(b.angular_velocity, t),
        teleport: false,
    }
}

/// The moments a film frame's shutter is open for, for motion blur: `count` samples spread
/// evenly over the shutter, centred on the frame. `angle` is the shutter angle in degrees
/// (180 is open half the frame); the frame's moment is `frame` of a shot at `rate`.
pub fn shutter_samples(clock: &crate::sim::SimClock, frame: u64, rate: crate::sim::FrameRate, angle: f64, count: u32) -> Vec<Sample> {
    let centre = clock.sample_frame(frame, rate);
    let count = count.max(1);
    let hz = f64::from(clock.hz());
    // How many ticks the shutter stays open.
    let open = (angle.clamp(0.0, 360.0) / 360.0) * f64::from(rate.den) / f64::from(rate.num) * hz;
    let centre_ticks = centre.tick as f64 + centre.fraction;
    (0..count)
        .map(|i| {
            let offset = if count == 1 { 0.0 } else { (f64::from(i) / f64::from(count - 1) - 0.5) * open };
            let t = (centre_ticks + offset).max(0.0);
            Sample { tick: t.floor() as u64, fraction: t - t.floor() }
        })
        .collect()
}

/// A hash of bytes that is the same on every platform: FNV-1a, 64 bits.
#[derive(Clone, Copy, Debug)]
pub struct Fingerprint(u64);

impl Default for Fingerprint {
    fn default() -> Self {
        Self(0xcbf2_9ce4_8422_2325)
    }
}

impl Fingerprint {
    pub fn add(&mut self, bytes: &[u8]) -> &mut Self {
        for b in bytes {
            self.0 ^= u64::from(*b);
            self.0 = self.0.wrapping_mul(0x0000_0100_0000_01b3);
        }
        self
    }

    pub fn add_u64(&mut self, n: u64) -> &mut Self {
        self.add(&n.to_le_bytes())
    }

    pub fn add_f32s(&mut self, ns: &[f32]) -> &mut Self {
        for n in ns {
            self.add(&n.to_bits().to_le_bytes());
        }
        self
    }

    pub fn get(&self) -> u64 {
        self.0
    }
}

/// A shared take, for a [`Playback`].
pub type SharedTake = Arc<Take>;
