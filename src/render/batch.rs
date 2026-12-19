//! Pictures of a model from fixed cameras, many times over, with no window and no game: for a
//! program that renders in a loop, such as a learner that scores edits to a model by how they
//! look.
//!
//! A [`BatchRenderer`] opens a graphics device of its own (any there is, a software one
//! included, so it runs on a machine with no screen and no graphics card), and keeps it, the
//! pipelines and the model for as long as it lives, so that only the first picture pays for
//! starting up. Each [`render`](BatchRenderer::render) draws one picture from every camera,
//! with the engine's own lighting and materials, and gives them back as pixels.
//!
//! ```ignore
//! let mut renderer = BatchRenderer::new(BatchSettings::default())?;
//! let (min, max) = renderer.load_gltf("chair.glb")?;
//! renderer.set_cameras(&orbit(min, max, 4, 25f32.to_radians()));
//! let pictures = renderer.render()?; // four of 256 by 256, RGBA, rows top to bottom
//! ```
//!
//! What is drawn is settled in one frame: nothing that builds up over frames (the blend over
//! time, the bloom, the darkened corners, grain) is used, so a picture depends only on the
//! model and the cameras.

use std::path::Path;

use anyhow::Context;
use glam::{Mat4, Vec3};

use super::{
    frame_texture, gltf_scene::GltfScene, view_texture, Camera, DirectionalLight, Image, Material, Mesh,
    Mesh3d, Multisampling, PostProcess, ShadowSettings, ViewTarget,
};
use crate::{
    app::App,
    assets::{Assets, Handle},
    ecs::Entity,
    transform::{Parent, Transform, TransformPlugin},
};

/// How a [`BatchRenderer`] draws.
#[derive(Clone, Copy, Debug)]
pub struct BatchSettings {
    /// The size of every picture, in pixels.
    pub width: u32,
    pub height: u32,
    /// Four samples a pixel at the edges of things. Smoother, and on a software device about
    /// half again the time.
    pub multisampling: bool,
    /// The sun's shadows, with maps this many pixels a side; none for no shadows.
    pub shadows: Option<u32>,
}

impl Default for BatchSettings {
    fn default() -> Self {
        Self {
            width: 256,
            height: 256,
            multisampling: false,
            shadows: Some(1024),
        }
    }
}

/// A camera placed for a batch: where it is, and the point it looks at.
pub type Viewpoint = (Vec3, Vec3);

/// Cameras around a box: `count` of them evenly round it, `elevation` radians above it, far
/// enough away that the whole box is in view of a camera of the default field of view.
pub fn orbit(min: Vec3, max: Vec3, count: usize, elevation: f32) -> Vec<Viewpoint> {
    let center = (min + max) * 0.5;
    let radius = ((max - min).length() * 0.5).max(1e-3);
    // The sphere round the box fills a little less than the height of the picture.
    let distance = radius / (Camera::default().fov_y * 0.5).sin() * 1.1;
    (0..count)
        .map(|n| {
            let around = n as f32 / count as f32 * std::f32::consts::TAU;
            let direction = Vec3::new(elevation.cos() * around.sin(), elevation.sin(), elevation.cos() * around.cos());
            (center + direction * distance, center)
        })
        .collect()
}

/// A glTF file's meshes as one, its parts placed as the file has them, with nothing drawn:
/// for a model to be checked or measured against the one drawn.
pub fn gltf_mesh(path: impl AsRef<Path>) -> anyhow::Result<Mesh> {
    let (mut meshes, mut images) = (Assets::default(), Assets::default());
    let scene = GltfScene::load(path.as_ref(), &mut meshes, &mut images).with_context(|| format!("can't read {}", path.as_ref().display()))?;
    let mut whole = Mesh::default();
    for part in &scene.parts {
        if let Some(mesh) = meshes.get(part.mesh) {
            whole.append(mesh, part.transform);
        }
    }
    Ok(whole)
}

/// Draws a model from a few fixed cameras, again and again. See the module's documentation.
pub struct BatchRenderer {
    app: App,
    settings: BatchSettings,
    adapter: wgpu::AdapterInfo,
    /// The first draws to the frame; the rest each to a picture of its own.
    cameras: Vec<Entity>,
    /// What the model put into the world, to be taken out when another replaces it.
    model: Vec<Entity>,
    /// The model's meshes, and where each sits in it.
    meshes: Vec<(Handle<Mesh>, Mat4)>,
    images: Vec<Handle<Image>>,
}

impl BatchRenderer {
    /// Opens a graphics device and readies the renderer on it, with one camera and no model.
    pub fn new(settings: BatchSettings) -> anyhow::Result<Self> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            ..Default::default()
        }))
        .context("no graphics device, not even a software one (on Linux, Mesa's lavapipe is one)")?;
        let info = adapter.get_info();
        log::info!("batch rendering on {:?} ({:?}, {:?})", info.name, info.backend, info.device_type);
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("batch device"),
            // The card's clock, where it has one, for the engine to say what each pass took.
            required_features: adapter.features()
                & (wgpu::Features::INDIRECT_FIRST_INSTANCE
                    | wgpu::Features::TIMESTAMP_QUERY
                    | wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS),
            required_limits: wgpu::Limits::default().or_worse_values_from(&adapter.limits()),
            ..Default::default()
        }))?;

        let mut app = App::new();
        app.add_plugins(crate::time::TimePlugin)
            .add_plugins(TransformPlugin)
            .add_plugins(super::RenderPlugin)
            // A host's size is told as a window's is; this one's never changes.
            .add_event::<crate::window::WindowResized>();
        app.world.insert_resource(Multisampling(settings.multisampling));
        app.world.insert_resource(ShadowSettings {
            enabled: settings.shadows.is_some(),
            resolution: settings.shadows.unwrap_or(256),
            ..Default::default()
        });
        app.world.insert_resource(PostProcess {
            bloom: 0.0,
            vignette: 0.0,
            taa: false,
            sharpen: 0.0,
            grain: 0.0,
            ..Default::default()
        });
        app.world.spawn((
            Transform::IDENTITY.looking_at(Vec3::new(-0.5, -1.0, -0.35), Vec3::Y),
            DirectionalLight { shadows: settings.shadows.is_some(), ..Default::default() },
        ));
        let format = wgpu::TextureFormat::Rgba8UnormSrgb;
        app.host(device, queue, format, settings.width, settings.height);
        let mut renderer = Self { app, settings, adapter: info, cameras: Vec::new(), model: Vec::new(), meshes: Vec::new(), images: Vec::new() };
        renderer.set_cameras(&[(Vec3::new(0.0, 1.0, 3.0), Vec3::ZERO)]);
        Ok(renderer)
    }

    /// The graphics device drawing: its name, its kind (a software one is `Cpu`) and how it
    /// is reached (Vulkan, Metal, …).
    pub fn adapter(&self) -> &wgpu::AdapterInfo {
        &self.adapter
    }

    pub fn settings(&self) -> BatchSettings {
        self.settings
    }

    /// The engine itself, for anything more than a model to be put into the world: lights,
    /// a sky (`Environment`), more entities.
    pub fn app(&mut self) -> &mut App {
        &mut self.app
    }

    /// How many cameras there are, and so pictures a render.
    pub fn cameras(&self) -> usize {
        self.cameras.len()
    }

    /// Places the cameras, as many as given: each picture of [`render`](Self::render) is from
    /// one of them, in this order.
    pub fn set_cameras(&mut self, viewpoints: &[Viewpoint]) {
        let world = &mut self.app.world;
        for camera in self.cameras.drain(..) {
            world.despawn(camera);
        }
        let (width, height) = (self.settings.width, self.settings.height);
        for (n, &(from, at)) in viewpoints.iter().enumerate() {
            let placed = Transform::from_translation(from).looking_at(at, Vec3::Y);
            let camera = if n == 0 {
                world.spawn((placed, Camera::default()))
            } else {
                world.spawn((placed, Camera { active: false, ..Camera::default() }, ViewTarget::new(width, height)))
            };
            self.cameras.push(camera);
        }
    }

    /// Puts a glTF file (`.gltf` or `.glb`) in place of the model there was, at the origin as
    /// the file has it, and says the box it fills.
    pub fn load_gltf(&mut self, path: impl AsRef<Path>) -> anyhow::Result<(Vec3, Vec3)> {
        let path = path.as_ref();
        let world = &mut self.app.world;
        let (mut meshes, mut images) = (std::mem::take(world.resource_mut::<Assets<Mesh>>()), std::mem::take(world.resource_mut::<Assets<Image>>()));
        let scene = GltfScene::load(path, &mut meshes, &mut images);
        *world.resource_mut::<Assets<Mesh>>() = meshes;
        *world.resource_mut::<Assets<Image>>() = images;
        let scene = scene.with_context(|| format!("can't read {}", path.display()))?;
        self.clear();
        let world = &mut self.app.world;
        let root = world.spawn(Transform::IDENTITY);
        self.model.push(root);
        for part in &scene.parts {
            let (scale, rotation, translation) = part.transform.to_scale_rotation_translation();
            self.model.push(world.spawn((Transform { translation, rotation, scale }, Mesh3d(part.mesh), part.material, Parent(root))));
            self.meshes.push((part.mesh, part.transform));
        }
        self.images.extend(scene.images.iter().map(|(_, _, image)| *image));
        Ok((scene.min, scene.max))
    }

    /// Puts a mesh in place of the model there was, as it is (in world space), with one
    /// material: for a model made or changed in memory, with no file between.
    pub fn set_mesh(&mut self, mesh: Mesh, material: Material) -> (Vec3, Vec3) {
        self.clear();
        let (min, max) = mesh.vertices.iter().fold((Vec3::INFINITY, Vec3::NEG_INFINITY), |(min, max), v| {
            let p = Vec3::from(v.position);
            (min.min(p), max.max(p))
        });
        let world = &mut self.app.world;
        let handle = world.resource_mut::<Assets<Mesh>>().add(mesh);
        self.meshes.push((handle, Mat4::IDENTITY));
        self.model.push(world.spawn((Transform::IDENTITY, Mesh3d(handle), material)));
        (min, max)
    }

    /// The model as one mesh, its parts placed as they are drawn: for checking it
    /// ([`mesh_check`](super::mesh_check)) or measuring it against another.
    pub fn model_mesh(&self) -> Mesh {
        let meshes = self.app.world.resource::<Assets<Mesh>>();
        let mut whole = Mesh::default();
        for (mesh, transform) in &self.meshes {
            if let Some(mesh) = meshes.get(*mesh) {
                whole.append(mesh, *transform);
            }
        }
        whole
    }

    /// Takes the model out, and lets go of its meshes and pictures on the card too.
    pub fn clear(&mut self) {
        let world = &mut self.app.world;
        for entity in self.model.drain(..) {
            world.despawn(entity);
        }
        for (mesh, _) in self.meshes.drain(..) {
            world.resource_mut::<Assets<Mesh>>().remove(mesh);
        }
        for image in self.images.drain(..) {
            world.resource_mut::<Assets<Image>>().remove(image);
        }
    }

    /// Draws the model from every camera and reads the pictures back: one for each camera, in
    /// their order, each `width * height * 4` bytes of sRGB-encoded RGBA, rows from the top.
    pub fn render(&mut self) -> anyhow::Result<Vec<Vec<u8>>> {
        self.app.update();
        let world = &self.app.world;
        let gpu = world.get_resource::<super::Gpu>().context("the renderer did not start")?;
        let (width, height) = (self.settings.width, self.settings.height);
        let padded_row = (width * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let one = u64::from(padded_row) * u64::from(height);
        let textures = self
            .cameras
            .iter()
            .enumerate()
            .map(|(n, &camera)| if n == 0 { frame_texture(world) } else { view_texture(world, camera) })
            .collect::<Option<Vec<_>>>()
            .context("a camera has not drawn yet")?;
        // Every picture into one buffer, read back at once.
        let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("batch pictures"),
            size: one * textures.len() as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = gpu.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("batch pictures") });
        for (n, texture) in textures.iter().enumerate() {
            encoder.copy_texture_to_buffer(
                texture.as_image_copy(),
                wgpu::TexelCopyBufferInfo {
                    buffer: &buffer,
                    layout: wgpu::TexelCopyBufferLayout { offset: one * n as u64, bytes_per_row: Some(padded_row), rows_per_image: Some(height) },
                },
                wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
            );
        }
        gpu.queue.submit([encoder.finish()]);
        let slice = buffer.slice(..);
        let (sender, receiver) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |result| {
            let _ = sender.send(result);
        });
        gpu.device.poll(wgpu::PollType::wait_indefinitely())?;
        receiver.recv()?.context("the pictures could not be read back")?;
        let data = slice.get_mapped_range()?;
        let row = (width * 4) as usize;
        let pictures = data
            .chunks_exact(one as usize)
            .map(|picture| picture.chunks_exact(padded_row as usize).flat_map(|line| &line[..row]).copied().collect())
            .collect();
        Ok(pictures)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Cameras round a box all look at its middle, from the same distance, and see all of it.
    #[test]
    fn an_orbit_sees_the_whole_box() {
        let (min, max) = (Vec3::new(-1.0, 0.0, -2.0), Vec3::new(1.0, 2.0, 2.0));
        let views = orbit(min, max, 4, 0.4);
        assert_eq!(views.len(), 4);
        let radius = (max - min).length() * 0.5;
        let half_fov = Camera::default().fov_y * 0.5;
        for (from, at) in views {
            assert!(at.distance(Vec3::new(0.0, 1.0, 0.0)) < 1e-5);
            assert!(radius / from.distance(at) < half_fov.sin(), "the box's sphere is out of view from {from}");
        }
    }

    /// A cube drawn from two sides: each picture shows it in the middle, on the sky, and the
    /// same cameras draw the same pictures again. This needs a graphics device (a software
    /// one will do), so it only runs when asked, as the stored frames' tests do:
    /// `MIRA_FRAME_TESTS=1 cargo test --lib batch`.
    #[test]
    fn draws_a_model_from_each_camera() {
        if std::env::var("MIRA_FRAME_TESTS").is_err() {
            return;
        }
        let settings = BatchSettings { width: 64, height: 64, ..Default::default() };
        let mut renderer = BatchRenderer::new(settings).expect("a graphics device");
        let (min, max) = renderer.set_mesh(Mesh::cube(1.0), Material { color: super::super::Color::rgb(0.8, 0.1, 0.1), ..Default::default() });
        renderer.set_cameras(&orbit(min, max, 2, 0.4));
        let pictures = renderer.render().expect("pictures");
        assert_eq!(pictures.len(), 2);
        for picture in &pictures {
            assert_eq!(picture.len(), 64 * 64 * 4);
            let pixel = |x: usize, y: usize| &picture[(y * 64 + x) * 4..][..3];
            let (middle, corner) = (pixel(32, 32), pixel(1, 1));
            assert!(middle[0] > middle[2] + 20, "the red cube is in the middle: {middle:?}");
            assert!(corner[2] >= corner[0], "the sky is round it: {corner:?}");
        }
        assert_eq!(renderer.render().expect("pictures"), pictures, "the same cameras, the same pictures");
    }
}
