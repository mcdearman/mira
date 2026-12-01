//! More than one view of the world in a frame. A camera with a [`ViewTarget`] draws into a
//! picture of its own, beside the frame the window (or a host) shows: the game as its player
//! sees it next to the scene as an editor does, a mirror, a map in a corner.
//!
//! Each such view is the whole renderer run again: after the frame is drawn, everything that
//! belongs to one view (the targets, the history frames are blended over, the camera and
//! what it sees) is set aside, the view's own put in its place, and the drawing stages run
//! once more. So a second view costs what the first did, and everything that draws, a
//! plugin's pipelines too, is in it without knowing.

use std::collections::HashMap;

use super::{
    gpu::Gpu,
    post::PostRenderer,
    taa::Taa,
    Camera, Offscreen, RenderFrame,
};
use crate::{
    app::{App, Stage},
    ecs::{Component, Entity, World},
};

/// On a camera: it draws into a picture of its own, this many pixels, every frame, whether
/// or not it is `active`. The picture is [`view_texture`]. A camera with one is never the
/// one the window shows.
///
/// ```ignore
/// let mirror = commands.spawn((at, Camera::default(), ViewTarget::new(512, 512))).id();
/// // … later, with the world:
/// let picture = mira::render::view_texture(world, mirror);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ViewTarget {
    pub width: u32,
    pub height: u32,
}

impl Component for ViewTarget {}

impl ViewTarget {
    pub fn new(width: u32, height: u32) -> Self {
        Self { width, height }
    }
}

/// What one view keeps from frame to frame, set in the renderer's place while it draws.
struct ViewState {
    size: (u32, u32),
    surface: Option<wgpu::Surface<'static>>,
    taa: Taa,
    frame: RenderFrame,
    offscreen: Option<Offscreen>,
    bloom: Option<(u32, u32, Vec<wgpu::TextureView>)>,
}

impl ViewState {
    fn new(gpu: &Gpu, size: (u32, u32)) -> Self {
        Self {
            size,
            surface: None,
            taa: Taa::new(gpu),
            frame: RenderFrame::default(),
            offscreen: None,
            bloom: None,
        }
    }

    /// Changes places with the renderer's own state. Twice puts everything back.
    fn swap(&mut self, world: &mut World) {
        let gpu = world.resource_mut::<Gpu>();
        std::mem::swap(&mut gpu.config.width, &mut self.size.0);
        std::mem::swap(&mut gpu.config.height, &mut self.size.1);
        // With no window to draw to, a frame is drawn off screen: into the view's picture.
        std::mem::swap(&mut gpu.surface, &mut self.surface);
        std::mem::swap(world.resource_mut::<Taa>(), &mut self.taa);
        std::mem::swap(world.resource_mut::<RenderFrame>(), &mut self.frame);
        world.resource_mut::<PostRenderer>().swap_bloom(&mut self.bloom);
        let theirs = world.remove_resource::<Offscreen>();
        if let Some(mine) = self.offscreen.take() {
            world.insert_resource(mine);
        }
        self.offscreen = theirs;
    }
}

/// The views drawn beside the frame, by camera.
#[derive(Default)]
pub(crate) struct ExtraViews(HashMap<Entity, ViewState>);

/// The picture a camera with a [`ViewTarget`] last drew: tone-mapped and opaque, in the
/// frame's format, as [`frame_texture`](super::frame_texture) is. None until it has drawn
/// once. A new texture replaces it when the target's size changes, so ask each frame.
pub fn view_texture(world: &World, camera: Entity) -> Option<wgpu::Texture> {
    let view = world.get_resource::<ExtraViews>()?.0.get(&camera)?;
    view.offscreen.as_ref().map(|offscreen| offscreen.0.clone())
}

/// A picture to be taken from a viewpoint, on a camera made for it: drawn a few frames first,
/// for what is built up over frames (the blend over time, shadows) to settle; then saved to
/// `path`, and the camera let go. See [`App::shoot_from`].
pub(crate) struct ShotFrom {
    path: std::path::PathBuf,
    frames: u32,
}

impl Component for ShotFrom {}

/// How many frames a camera made for a picture is drawn before the picture is taken.
const SETTLING_FRAMES: u32 = 8;

impl App {
    /// Takes a picture of the scene from `from`, looking at `at`, `width` by `height` pixels,
    /// and saves it to `path` as a PNG a few frames later: with a camera of its own, so the
    /// view the window shows is left as it is. Fails in a game that draws nothing.
    pub fn shoot_from(&mut self, path: impl Into<std::path::PathBuf>, from: glam::Vec3, at: glam::Vec3, (width, height): (u32, u32)) -> Result<Entity, String> {
        if !self.world.contains_resource::<Gpu>() || !self.world.contains_resource::<ExtraViews>() {
            return Err("this game draws nothing (it has no renderer), so there is nothing to see".to_owned());
        }
        if !(from.is_finite() && at.is_finite()) || from.distance(at) < 1e-4 {
            return Err("a picture is taken from one place looking at another".to_owned());
        }
        let largest = super::graph::LARGEST_TARGET;
        let size = (width.clamp(16, largest), height.clamp(16, largest));
        let camera = Camera { active: false, ..Camera::default() };
        let placed = crate::transform::Transform::from_translation(from).looking_at(at, glam::Vec3::Y);
        Ok(self.world.spawn((
            placed,
            crate::transform::GlobalTransform(placed.matrix()),
            camera,
            ViewTarget::new(size.0, size.1),
            ShotFrom { path: path.into(), frames: SETTLING_FRAMES },
        )))
    }
}

/// Saves the pictures whose cameras have settled, and lets those cameras go. Called once the
/// extra views are drawn.
pub(crate) fn take_shots(app: &mut App) {
    let world = &mut app.world;
    let waiting: Vec<Entity> = world.query::<(Entity, &ShotFrom)>().iter().map(|(entity, _)| entity).collect();
    for camera in waiting {
        let Some(shot) = world.get_mut::<ShotFrom>(camera) else { continue };
        shot.frames = shot.frames.saturating_sub(1);
        if shot.frames > 0 {
            continue;
        }
        let path = shot.path.clone();
        if let (Some(texture), Some(gpu)) = (view_texture(world, camera), world.get_resource::<Gpu>()) {
            let mut encoder = gpu.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("picture from a viewpoint") });
            if let Some(readback) = super::screenshot::copy_to_buffer(gpu, &mut encoder, &texture) {
                gpu.queue.submit([encoder.finish()]);
                match super::screenshot::save(gpu, readback, &path) {
                    Ok(()) => log::info!("saved a picture from a viewpoint to {}", path.display()),
                    Err(err) => log::error!("failed to save a picture from a viewpoint: {err:#}"),
                }
            }
        }
        world.despawn(camera);
    }
}

/// Draws every camera that has a target of its own. Called once the frame is drawn.
pub(crate) fn draw(app: &mut App) {
    let world = &mut app.world;
    if !world.contains_resource::<Gpu>() || !world.contains_resource::<ExtraViews>() {
        return;
    }
    let wanted: Vec<(Entity, (u32, u32))> = world
        .query::<(Entity, &Camera, &ViewTarget)>()
        .iter()
        .map(|(entity, _, target)| {
            // No larger than a graphics card takes.
            let side = |length: u32| length.clamp(1, super::graph::LARGEST_TARGET);
            (entity, (side(target.width), side(target.height)))
        })
        .collect();
    let mut views = std::mem::take(&mut world.resource_mut::<ExtraViews>().0);
    views.retain(|camera, _| wanted.iter().any(|(entity, _)| entity == camera));
    for (camera, size) in wanted {
        let world = &mut app.world;
        let mut view = match views.remove(&camera) {
            Some(view) if view.size == size => view,
            _ => ViewState::new(world.resource::<Gpu>(), size),
        };
        view.frame.through = Some(camera);
        view.swap(world);
        for stage in [Stage::Extract, Stage::Prepare, Stage::Render] {
            app.run_stage(stage);
        }
        view.swap(&mut app.world);
        views.insert(camera, view);
    }
    app.world.resource_mut::<ExtraViews>().0 = views;
}
