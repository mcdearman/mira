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
    glass::GlassRenderer,
    gpu::Gpu,
    graph::RenderGraph,
    post::PostRenderer,
    renderer::MeshRenderer,
    taa::Taa,
    Camera, Image, Offscreen, Passage, RenderFrame, Space,
};
use crate::{
    app::{App, Stage},
    assets::Handle,
    ecs::{Component, Entity, World},
    live::FrameStats,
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

/// On a camera with a [`ViewTarget`]: what it draws is what this image shows, wherever a material
/// has it: a screen in the scene, or a mirror. The image itself can be a single texel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShownOn(pub Handle<Image>);
impl Component for ShownOn {}

/// On a camera with a [`ViewTarget`], in a scene with a [`Passage`]: which of its two spaces the
/// camera is in, where that is not where the frame's own eye is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EyeIn(pub Space);
impl Component for EyeIn {}

/// On a camera with a [`ViewTarget`]: it draws one frame in this many, once it has drawn a few to
/// settle, and its picture stays as it was between. Each view costs about what the window's own
/// does, so what changes slowly, or is seen from afar, need not be drawn every time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OneFrameIn(pub u32);
impl Component for OneFrameIn {}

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
    behind_glass: Option<((u32, u32), wgpu::Texture)>,
    beneath_water: super::water::Copies,
    /// The image that shows it, and whether that is still to be told.
    shown_on: Option<Handle<Image>>,
    /// How many frames it has drawn, up to as many as it settles in, and how many it has left out since.
    drawn: u32,
    left_out: u32,
}

/// Whether a view that is drawn one frame in so many is drawn in this one.
fn is_due(every: u32, drawn: u32, left_out: u32) -> bool {
    drawn < SETTLING_FRAMES || left_out + 1 >= every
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
            behind_glass: None,
            beneath_water: None,
            shown_on: None,
            drawn: 0,
            left_out: 0,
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
        if let Some(glass) = world.get_resource_mut::<GlassRenderer>() {
            std::mem::swap(&mut glass.copy, &mut self.behind_glass);
        }
        if let Some(water) = world.get_resource_mut::<super::water::WaterRenderer>() {
            std::mem::swap(&mut water.copies, &mut self.beneath_water);
        }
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
        // Each is a whole view drawn every frame until it is taken: a few at a time.
        if self.world.query::<&ShotFrom>().iter().count() >= MOST_SHOTS_WAITING {
            return Err(format!("{MOST_SHOTS_WAITING} pictures are being taken already; ask again once they are"));
        }
        if !self.world.contains_resource::<Gpu>() || !self.world.contains_resource::<ExtraViews>() {
            return Err("this game draws nothing (it has no renderer), so there is nothing to see".to_owned());
        }
        if !(from.is_finite() && at.is_finite()) || from.distance(at) < 1e-4 {
            return Err("a picture is taken from one place looking at another".to_owned());
        }
        Ok(self.world.spawn(shot_camera(path.into(), from, at, shot_size(width, height))))
    }
}

/// How many pictures from a viewpoint may be waiting to be taken at once.
pub(crate) const MOST_SHOTS_WAITING: usize = 4;

/// The most pixels a picture from a viewpoint has: 4096 by 4096, which with what is drawn
/// alongside it (depth, the blend over time, bloom) is already some hundreds of megabytes
/// of the card's memory.
const MOST_SHOT_PIXELS: u64 = 4096 * 4096;

/// The size a picture asked to be `width` by `height` is taken at: each side at least 16
/// pixels and no more than a target may be, and the whole no more than
/// [`MOST_SHOT_PIXELS`], shrunk keeping its shape.
fn shot_size(width: u32, height: u32) -> (u32, u32) {
    let largest = super::graph::LARGEST_TARGET;
    let (width, height) = (width.clamp(16, largest), height.clamp(16, largest));
    let pixels = u64::from(width) * u64::from(height);
    if pixels <= MOST_SHOT_PIXELS {
        return (width, height);
    }
    let shrink = (MOST_SHOT_PIXELS as f64 / pixels as f64).sqrt();
    let side = |n: u32| ((f64::from(n) * shrink).floor() as u32).max(16);
    (side(width), side(height))
}

/// The camera that takes a picture from a viewpoint: drawing nothing to the window, and
/// never saved with the scene, nor taken away when play in the editor stops.
fn shot_camera(path: std::path::PathBuf, from: glam::Vec3, at: glam::Vec3, size: (u32, u32)) -> impl crate::ecs::Bundle {
    let camera = Camera { active: false, ..Camera::default() };
    let placed = crate::transform::Transform::from_translation(from).looking_at(at, glam::Vec3::Y);
    (
        placed,
        crate::transform::GlobalTransform(placed.matrix()),
        camera,
        ViewTarget::new(size.0, size.1),
        ShotFrom { path, frames: SETTLING_FRAMES },
        crate::reflect::NotSaved,
    )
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
        let every = world.get::<OneFrameIn>(camera).map_or(1, |every| every.0);
        if !is_due(every, view.drawn, view.left_out) {
            view.left_out += 1;
            views.insert(camera, view);
            continue;
        }
        (view.drawn, view.left_out) = ((view.drawn + 1).min(SETTLING_FRAMES), 0);
        let began = std::time::Instant::now();
        let stages = world.get_resource::<FrameStats>().map(|stats| stats.stages().to_vec());
        let handing = world.resource::<RenderGraph>().handing();
        view.frame.through = Some(camera);
        // It may be in the other of two spaces.
        let eye = world.get::<EyeIn>(camera).map(|eye| eye.0);
        let was = world.get_resource_mut::<Passage>().zip(eye).map(|(passage, eye)| std::mem::replace(&mut passage.eye, eye));
        view.swap(world);
        for stage in [Stage::Extract, Stage::Prepare, Stage::Render] {
            app.run_stage(stage);
        }
        view.swap(&mut app.world);
        if let Some(was) = was {
            app.world.resource_mut::<Passage>().eye = was;
        }
        let image = app.world.get::<ShownOn>(camera).map(|on| on.0);
        if let (Some(image), Some(picture), true) = (image, &view.offscreen, view.shown_on != image) {
            let picture = picture.0.create_view(&wgpu::TextureViewDescriptor::default());
            app.world.resource_mut::<MeshRenderer>().show(image.id(), picture);
            view.shown_on = Some(image);
        }
        // The shadow maps are shared, and now hold what this view saw: the frame draws its own
        // afresh.
        app.world.resource_mut::<RenderFrame>().maps_hold = false;
        // What it took is told of apart from the window's frame.
        app.world.resource_mut::<RenderGraph>().handed(handing.0, handing.1);
        if let Some((stats, stages)) = app.world.get_resource_mut::<FrameStats>().zip(stages) {
            stats.beside(stages, began.elapsed());
        }
        views.insert(camera, view);
    }
    app.world.resource_mut::<ExtraViews>().0 = views;
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A picture is no bigger than the card can be asked to hold, and keeps its shape.
    #[test]
    fn a_picture_from_a_viewpoint_is_kept_to_a_size() {
        assert_eq!(shot_size(1280, 720), (1280, 720));
        assert_eq!(shot_size(0, 0), (16, 16));
        let (width, height) = shot_size(8192, 8192);
        assert!(u64::from(width) * u64::from(height) <= MOST_SHOT_PIXELS, "{width} by {height}");
        let (width, height) = shot_size(8192, 4608);
        assert!(u64::from(width) * u64::from(height) <= MOST_SHOT_PIXELS);
        assert!((width as f32 / height as f32 - 16.0 / 9.0).abs() < 0.01, "{width} by {height}");
    }

    #[test]
    fn a_view_drawn_now_and_then_settles_first() {
        let due = |every: u32| {
            let (mut drawn, mut left_out) = (0, 0);
            (0..40)
                .filter(|_| {
                    let due = is_due(every, drawn, left_out);
                    (drawn, left_out) = if due { (drawn + 1, 0) } else { (drawn, left_out + 1) };
                    due
                })
                .count() as u32
        };
        assert_eq!((due(0), due(1)), (40, 40));
        assert_eq!(due(4), SETTLING_FRAMES + (40 - SETTLING_FRAMES) / 4);
    }

    /// Only a few pictures wait to be taken at once; more are refused, not each drawn.
    #[test]
    fn only_a_few_pictures_wait_at_once() {
        let mut app = App::new();
        for n in 0..MOST_SHOTS_WAITING {
            app.world.spawn(ShotFrom { path: format!("{n}.png").into(), frames: SETTLING_FRAMES });
        }
        let refused = app.shoot_from("x.png", glam::Vec3::ONE, glam::Vec3::ZERO, (64, 64)).unwrap_err();
        assert!(refused.contains("already"), "{refused}");
    }

    /// The camera that takes a picture is never saved with the scene.
    #[test]
    fn the_camera_taking_a_picture_is_not_saved() {
        let mut world = crate::ecs::World::new();
        let mut registry = crate::reflect::TypeRegistry::default();
        registry.register::<crate::transform::Transform>();
        registry.register::<Camera>();
        world.spawn(shot_camera("x.png".into(), glam::Vec3::ONE, glam::Vec3::ZERO, (64, 64)));
        assert!(crate::reflect::Scene::capture(&world, &registry).entities.is_empty());
    }
}
