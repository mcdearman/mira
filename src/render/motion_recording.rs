//! Recording a model's motion as the game plays it, to a BVH file: what its clips, its
//! animation graph, its gait and its reaching made of it, and how the entity itself moved
//! (root motion), so it can be played again, retargeted to another model, or kept.
//!
//! Put a [`MotionRecording`] on an entity with an animator (an agent does it with
//! `mira_record_animation`, a scene or a script as data): the game records its next `seconds`
//! of play, `fps` frames a second, writes the file into the asset folder, and marks the
//! recording `done`, with `frames` recorded, or with the `problem` that stopped it. Game time
//! is what is recorded: paused, nothing is; slowed, the recording is slowed with it.

use glam::Mat4;

use super::{animation::Animator, bvh};
use crate::{
    asset_server::AssetServer,
    ecs::{Component, Entity, World},
    time::Time,
    transform::{GlobalTransform, Transform},
};

/// The longest recording, in seconds.
pub const MOST_SECONDS: f32 = 600.0;
/// The most frames a second.
pub const MOST_FPS: f32 = 240.0;
/// The most frames a recording holds.
pub const MOST_FRAMES: usize = 36_000;

/// A recording of this entity's model moving, to be made, being made, or made.
#[derive(Clone, Debug, PartialEq, crate::reflect::Reflect)]
#[reflect(name = "mira.MotionRecording", default)]
pub struct MotionRecording {
    /// Where to write it, in the game's asset folder: a `.bvh` file.
    pub file: String,
    /// How long to record, in seconds of game time.
    pub seconds: f32,
    /// Frames a second.
    pub fps: f32,
    /// Write over a file of that name already there.
    pub replace: bool,
    /// The frames recorded so far.
    pub frames: u32,
    /// Whether it is over: written, or stopped by a problem.
    pub done: bool,
    /// Why it stopped without being written; empty if it wasn't.
    pub problem: String,
}

impl Component for MotionRecording {}

impl Default for MotionRecording {
    fn default() -> Self {
        Self { file: String::new(), seconds: 5.0, fps: 30.0, replace: false, frames: 0, done: false, problem: String::new() }
    }
}

impl MotionRecording {
    /// A recording of the next `seconds` to `file`, 30 frames a second.
    pub fn new(file: impl Into<String>, seconds: f32) -> Self {
        Self { file: file.into(), seconds, ..Default::default() }
    }

    /// Why this recording can't be made as it is asked for, if it can't.
    pub fn refused(&self) -> Option<String> {
        let path = std::path::Path::new(&self.file);
        if !path.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("bvh")) {
            return Some(format!("`{}` is no `.bvh` file", self.file));
        }
        if !crate::asset_server::within(path) || path.components().any(|part| !matches!(part, std::path::Component::Normal(_))) {
            return Some(format!("`{}` is not a file in the game's asset folder", self.file));
        }
        if !(self.seconds.is_finite() && self.seconds > 0.0 && self.seconds <= MOST_SECONDS) {
            return Some(format!("`seconds` is more than 0 and at most {MOST_SECONDS}"));
        }
        if !(self.fps.is_finite() && self.fps >= 1.0 && self.fps <= MOST_FPS) {
            return Some(format!("`fps` is from 1 to {MOST_FPS}"));
        }
        None
    }

    /// How many frames it holds when it is done.
    pub(crate) fn wanted(&self) -> usize {
        ((self.seconds * self.fps).round() as usize + 1).clamp(2, MOST_FRAMES)
    }
}

/// What a recording being made has so far: where the entity was when it began, the time
/// since, and each frame's bones in the model, moved as the entity has moved since.
struct Take {
    start: Mat4,
    clock: f32,
    frames: Vec<Vec<Mat4>>,
}

impl Component for Take {}

/// Records a frame of each model being recorded when one is due, after everything that poses
/// it has, and writes those that are done.
pub(crate) fn record_motion(world: &mut World) {
    let dt = world.get_resource::<Time>().map_or(0.0, |time| time.delta_secs());
    let recording: Vec<Entity> =
        world.query::<(Entity, &MotionRecording)>().iter().filter(|(_, recording)| !recording.done).map(|(entity, _)| entity).collect();
    for entity in recording {
        let Some(asked) = world.get::<MotionRecording>(entity).cloned() else { continue };
        let stop = |world: &mut World, problem: String| {
            log::warn!("recording the motion of entity {} stopped: {problem}", entity.to_bits());
            world.remove::<Take>(entity);
            if let Some(recording) = world.get_mut::<MotionRecording>(entity) {
                recording.done = true;
                recording.problem = problem;
            }
        };
        if let Some(problem) = asked.refused() {
            stop(world, problem);
            continue;
        }
        // Its model may not be read yet: it waits for its animator.
        let Some(animator) = world.get::<Animator>(entity) else { continue };
        // Before its first frame of animation its pose is still to be made: it rests.
        let pose = if animator.pose.len() >= animator.skeleton.rest.len() { &animator.pose } else { &animator.skeleton.rest };
        let bones = animator.skeleton.globals(pose);
        let skeleton = animator.skeleton.clone();
        let place = world
            .get::<GlobalTransform>(entity)
            .map(|global| global.0)
            .or_else(|| world.get::<Transform>(entity).map(Transform::matrix))
            .unwrap_or(Mat4::IDENTITY);
        if world.get::<Take>(entity).is_none() {
            world.insert(entity, Take { start: place.inverse(), clock: 0.0, frames: Vec::new() });
        }
        let wanted = asked.wanted();
        let frame_time = 1.0 / asked.fps;
        let Some(take) = world.get_mut::<Take>(entity) else { continue };
        if !take.frames.is_empty() {
            take.clock += dt;
        }
        // The frames due by now, each with the pose as it is: a game slower than the
        // recording repeats a pose.
        let moved = take.start * place;
        while take.frames.len() < wanted && take.clock + 1e-6 >= take.frames.len() as f32 * frame_time {
            take.frames.push(bones.iter().map(|bone| moved * *bone).collect());
        }
        let recorded = take.frames.len();
        let finished = recorded >= wanted;
        let frames = if finished { std::mem::take(&mut take.frames) } else { Vec::new() };
        if let Some(recording) = world.get_mut::<MotionRecording>(entity) {
            recording.frames = recorded as u32;
        }
        if !finished {
            continue;
        }
        world.remove::<Take>(entity);
        let Some(path) = world.get_resource::<AssetServer>().map(|server| server.path(&asked.file)) else {
            stop(world, "this game has no asset folder to write it to".to_owned());
            continue;
        };
        if path.exists() && !asked.replace {
            stop(world, format!("`{}` is there already (record with `replace` to write over it)", asked.file));
            continue;
        }
        let text = bvh::write(&skeleton, &frames, frame_time);
        let written = path.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|()| std::fs::write(&path, text));
        match written {
            Ok(()) => {
                log::info!("recorded {recorded} frames of entity {}'s motion to {}", entity.to_bits(), asked.file);
                if let Some(recording) = world.get_mut::<MotionRecording>(entity) {
                    recording.done = true;
                }
            }
            Err(err) => stop(world, format!("can't write {}: {err}", asked.file)),
        }
    }
}
