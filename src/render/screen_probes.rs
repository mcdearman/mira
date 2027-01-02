//! Screen probes: light gathered at what the last frame showed, a probe for each tile of the
//! picture, for detail the world's light probes are too far apart to see.
//!
//! The world probes (see `probes.rs`) stand a metre or so apart, so the light they hold is a
//! blur: a corner, the foot of a wall or the glow off a red sofa onto the floor beside it is
//! smeared over the metre around it. Tracing from every pixel would see all of that, but at a
//! few rays a pixel it is too noisy to show without a denoiser, and at many too slow. Screen
//! probes go between: one probe for each tile of the picture (16 pixels a side, say), standing
//! on the very surface seen there, traces a few rays over the hemisphere it faces. A ray that
//! hits something is lit by the world probes there, so the light keeps bouncing; one that
//! misses sees the sky. Each probe blends what it sees with what the probe on the same surface
//! saw the frame before, so a few rays a frame add up to many.
//!
//! The probes are placed from the last frame's depth (kept anyway for screen tracing, see
//! `screen_trace.rs`), so they are traced before this frame is drawn, and surfaces look them
//! up where the last frame's camera saw them. A tile's probe lights only surfaces on its own
//! plane facing its way, and the world probes light the rest: what has just come into view,
//! and edges where the tiles all stand on something else.
//!
//! A few rays a frame are noisy, and blending over frames leaves blotches about a tile wide
//! where the rays of neighbouring tiles happened to see different things. So each ray's light
//! is first kept to a few times what the probe has steadily seen (what the world probes and its
//! own history hold there), so that one ray that catches the sun-lit sky or a bright wall
//! cannot make a tile sparkle; and once gathered, each tile's light is smoothed with its
//! neighbours' that stand on the same surface facing the same way, before shading reads it.
//! The light blended over frames is kept as gathered, unsmoothed, so that smoothing doesn't
//! spread further every frame.
//!
//! Only where rays are traced, in hardware or software, and the world probes hold light.
//! Off unless a game sets [`ScreenProbeSettings`].

use glam::{Mat4, Vec3};

use super::{gpu::Gpu, screen_trace::ScreenTracer, view::ViewBinding, PassContext, RayTracing, RenderFrame};
use crate::ecs::World;

/// Whether to gather light at the screen as well as through the world's probes, and how
/// finely. A resource; needs ray tracing (in hardware or software) and light probes.
#[derive(Clone, Copy, Debug, PartialEq, crate::reflect::Reflect)]
#[reflect(name = "mira.ScreenProbeSettings", default)]
pub struct ScreenProbeSettings {
    pub enabled: bool,
    /// The side of the square of pixels each probe stands for. Smaller tiles see finer detail
    /// and cost more: the rays traced go with the number of tiles.
    pub tile: u32,
    /// Rays each probe traces a frame. Fewer are noisier, though blending over frames hides
    /// much of it while the camera holds still.
    pub rays: u32,
    /// How many tiles out each way a probe's light is smoothed with its neighbours' on the
    /// same surface, once gathered: 0 for not at all, up to 4.
    pub smooth: u32,
    /// How many times brighter than the light a probe steadily sees a single ray's may be
    /// before it is kept down, so that one bright ray cannot make a tile sparkle: 0 for no
    /// limit.
    pub firefly: f32,
}

impl Default for ScreenProbeSettings {
    fn default() -> Self {
        Self { enabled: false, tile: 16, rays: 16, smooth: 2, firefly: 8.0 }
    }
}

impl ScreenProbeSettings {
    /// Screen probes on, at the usual tile and rays.
    pub fn on() -> Self {
        Self { enabled: true, ..Self::default() }
    }

    /// As asked, kept to what makes sense: tiles from 4 to 64 pixels, rays from 1 to 256,
    /// smoothing up to 4 tiles out, and no limit on bright rays tighter than twice the
    /// light seen (or none, for 0 or what is not a number).
    pub(crate) fn sane(self) -> Self {
        let firefly = if self.firefly > 0.0 { self.firefly.max(2.0) } else { 0.0 };
        Self { enabled: self.enabled, tile: self.tile.clamp(4, 64), rays: self.rays.clamp(1, 256), smooth: self.smooth.min(4), firefly }
    }

    /// Tiles across and down a picture of this size.
    pub(crate) fn tiles(&self, (width, height): (u32, u32)) -> (u32, u32) {
        (width.max(1).div_ceil(self.tile), height.max(1).div_ceil(self.tile))
    }
}

/// Light and places both want full floats (a half float is a few centimetres off a few
/// hundred metres out), and one texture keeps them to one binding.
pub(crate) const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba32Float;

/// The layers of what shading reads: the light smoothed, the places, and the light as
/// gathered, which the next frame's pass blends with.
pub(crate) const LAYERS: u32 = 3;

/// The probes as shading reads them; as the pass gathers them (the light and the places);
/// and the light smoothed. The last two are copied over the first once written. Shading and
/// the next frame's pass then read the one, so the view's bind group is not made again every
/// frame.
struct Tiles {
    tiles: (u32, u32),
    tile: u32,
    read: wgpu::Texture,
    write: wgpu::Texture,
    smoothed: wgpu::Texture,
    read_view: wgpu::TextureView,
    write_view: wgpu::TextureView,
    smoothed_view: wgpu::TextureView,
}

impl Tiles {
    fn new(device: &wgpu::Device, tiles: (u32, u32), tile: u32) -> Self {
        let make = |layers, usage, label| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d { width: tiles.0, height: tiles.1, depth_or_array_layers: layers },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: FORMAT,
                usage,
                view_formats: &[],
            })
        };
        use wgpu::TextureUsages as U;
        let read = make(LAYERS, U::TEXTURE_BINDING | U::COPY_DST | U::COPY_SRC, "screen probes");
        let write = make(2, U::STORAGE_BINDING | U::TEXTURE_BINDING | U::COPY_SRC, "screen probes gathered");
        let smoothed = make(1, U::STORAGE_BINDING | U::COPY_SRC, "screen probes smoothed");
        let layers = wgpu::TextureViewDescriptor { dimension: Some(wgpu::TextureViewDimension::D2Array), ..Default::default() };
        let flat = wgpu::TextureViewDescriptor { dimension: Some(wgpu::TextureViewDimension::D2), ..Default::default() };
        Self {
            tiles,
            tile,
            read_view: read.create_view(&layers),
            write_view: write.create_view(&layers),
            smoothed_view: smoothed.create_view(&flat),
            read,
            write,
            smoothed,
        }
    }
}

/// What a frame's camera was, for finding where the surfaces it kept the depth of are.
#[derive(Clone, Copy)]
struct Seen {
    view_proj: Mat4,
    eye: Vec3,
    forward: Vec3,
}

/// Must match `Gather` in `screen_probes.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct GatherUniform {
    back: [[f32; 4]; 4],
    history_view_proj: [[f32; 4]; 4],
    eye: [f32; 4],
    forward: [f32; 4],
    settings: [u32; 4],
    tuning: [f32; 4],
}

/// The most frames a probe's light is the mean of while the camera moves, and while it holds
/// still. Moving, the light must keep up with what comes into view; still, only with the light
/// itself changing, which it does more slowly.
const MOST_GATHERED: f32 = 8.0;
const MOST_GATHERED_STILL: f32 = 16.0;

/// The pass that gathers light at the screen, the one that smooths it, and the probes they
/// keep.
pub(crate) struct ScreenProbes {
    pipeline: wgpu::ComputePipeline,
    layout: wgpu::BindGroupLayout,
    smoothing: wgpu::ComputePipeline,
    smoothing_layout: wgpu::BindGroupLayout,
    params: wgpu::Buffer,
    tiles: Option<Tiles>,
    /// The cameras of the last frame and of the one before it.
    last: Option<Seen>,
    before_last: Option<Seen>,
    /// Whether what shading reads was gathered by the last frame's pass, so this one may
    /// blend with it.
    holds: bool,
    frame: u32,
}

impl ScreenProbes {
    pub(crate) fn new(gpu: &Gpu, view_layout: &wgpu::BindGroupLayout) -> Self {
        let device = &gpu.device;
        let module = gpu.shader(crate::shader!("screen_probes.wgsl"));
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("screen probes layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::StorageTexture {
                        access: wgpu::StorageTextureAccess::WriteOnly,
                        format: FORMAT,
                        view_dimension: wgpu::TextureViewDimension::D2Array,
                    },
                    count: None,
                },
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("screen probes"),
            bind_group_layouts: &[Some(view_layout), Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("screen probes"),
            layout: Some(&pipeline_layout),
            module: &module,
            entry_point: Some("gather_light"),
            compilation_options: Default::default(),
            cache: None,
        });
        let uniform = wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
            count: None,
        };
        let smoothing_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("screen probe smoothing layout"),
            entries: &[
                uniform,
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2Array,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::StorageTexture {
                        access: wgpu::StorageTextureAccess::WriteOnly,
                        format: FORMAT,
                        view_dimension: wgpu::TextureViewDimension::D2,
                    },
                    count: None,
                },
            ],
        });
        let smoothing = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("screen probe smoothing"),
            layout: Some(&device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("screen probe smoothing"),
                bind_group_layouts: &[Some(view_layout), Some(&smoothing_layout)],
                immediate_size: 0,
            })),
            module: &module,
            entry_point: Some("smooth_light"),
            compilation_options: Default::default(),
            cache: None,
        });
        let params = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("screen probe params"),
            size: std::mem::size_of::<GatherUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self { pipeline, layout, smoothing, smoothing_layout, params, tiles: None, last: None, before_last: None, holds: false, frame: 0 }
    }

    /// The textures shading reads, made to fit a picture of this size, or none when the
    /// probes are off. Probes made afresh hold nothing to blend with.
    fn fit(&mut self, device: &wgpu::Device, settings: Option<ScreenProbeSettings>, size: (u32, u32)) -> Option<wgpu::TextureView> {
        let Some(settings) = settings else {
            self.tiles = None;
            self.holds = false;
            return None;
        };
        let tiles = settings.tiles(size);
        if self.tiles.as_ref().is_none_or(|t| t.tiles != tiles || t.tile != settings.tile) {
            self.tiles = Some(Tiles::new(device, tiles, settings.tile));
            self.holds = false;
        }
        self.tiles.as_ref().map(|t| t.read_view.clone())
    }
}

/// Whether screen probes are asked for and can be had in this frame: rays are traced, and it
/// is the window's own view, the one whose depth is kept.
pub(crate) fn wanted(asked: Option<&ScreenProbeSettings>, traced: bool, frame: &RenderFrame) -> Option<ScreenProbeSettings> {
    asked.map(|s| s.sane()).filter(|s| s.enabled && traced && frame.through.is_none())
}

/// Before the view is written: the probes' textures where shading looks for them, and
/// whether they will hold light this frame. They do once the last frame's depth was kept at
/// this frame's size, the world probes hold light (rays that hit are lit by them), and the
/// scene was not all moved at once.
pub(crate) fn prepare(world: &mut World) {
    let Some(mut probes) = world.remove_resource::<ScreenProbes>() else {
        world.resource_mut::<RenderFrame>().screen_probes_now = false;
        return;
    };
    let frame = world.resource::<RenderFrame>();
    // A view drawn beside the window's own reads none of them, and leaves them be.
    if frame.through.is_some() {
        world.resource_mut::<RenderFrame>().screen_probes_now = false;
        world.insert_resource(probes);
        return;
    }
    let (settings, size) = (frame.screen_probes, frame.scene_size);
    let views = probes.fit(&world.resource::<Gpu>().device, settings, size);
    let tracer = world.resource::<ScreenTracer>();
    let kept = tracer.last().is_some() && tracer.kept_size() == Some(size);
    let lit = world.get_resource::<RayTracing>().is_some_and(|rt| rt.probes.uniform()[1][3] > 0.5);
    let now = views.is_some() && kept && lit && !frame.shifted && probes.last.is_some();
    world.resource_mut::<RenderFrame>().screen_probes_now = now;
    world.resource_mut::<ViewBinding>().gather_at(views);
    world.insert_resource(probes);
}

/// The pass: gathers light at each tile from the last frame's depth, blended with what the
/// probes held, and puts it where shading reads it.
pub(crate) fn gather(world: &mut World, cx: &mut PassContext) {
    let frame = world.resource::<RenderFrame>();
    // The probes are of the window's own view; a view drawn beside it neither has nor
    // spoils them. Where no rays are traced there are none.
    if frame.through.is_some() || !world.contains_resource::<ScreenProbes>() {
        return;
    }
    let seen = Seen { view_proj: frame.view_proj, eye: frame.camera_position, forward: frame.camera_forward };
    let (now, settings) = (frame.screen_probes_now, frame.screen_probes);
    world.resource_scope(|world, probes: &mut ScreenProbes| {
        if let (true, Some(settings), Some(last)) = (now, settings, probes.last) {
            let depth = world.resource::<ScreenTracer>().last().expect("kept, or the probes were not asked for").clone();
            let view = &world.resource::<ViewBinding>().bind_group;
            probes.dispatch(world.resource::<Gpu>(), &mut cx.encoder, view, &depth, settings, last);
            probes.holds = true;
        } else {
            probes.holds = false;
        }
        probes.before_last = probes.last.replace(seen);
    });
}

impl ScreenProbes {
    fn dispatch(&mut self, gpu: &Gpu, encoder: &mut wgpu::CommandEncoder, view: &wgpu::BindGroup, depth: &wgpu::TextureView, settings: ScreenProbeSettings, last: Seen) {
        let Some(tiles) = &self.tiles else { return };
        // Blended with only where what shading reads was gathered last frame, and laid out
        // over the picture of the camera before that.
        let history = self.before_last.filter(|_| self.holds);
        // The camera held still from the frame the probes kept were laid out over to the last.
        let still = history.is_some_and(|seen| seen.view_proj.abs_diff_eq(last.view_proj, 1e-6) && seen.eye.abs_diff_eq(last.eye, 1e-6));
        let most = if still { MOST_GATHERED_STILL } else { MOST_GATHERED };
        let uniform = GatherUniform {
            back: (last.view_proj * Mat4::from_translation(last.eye)).inverse().to_cols_array_2d(),
            history_view_proj: history.map_or(Mat4::IDENTITY, |seen| seen.view_proj).to_cols_array_2d(),
            eye: [last.eye.x, last.eye.y, last.eye.z, 0.0],
            forward: [last.forward.x, last.forward.y, last.forward.z, 0.0],
            settings: [tiles.tile, settings.rays, self.frame, u32::from(history.is_some())],
            tuning: [settings.firefly, settings.smooth as f32, most, MOST_GATHERED],
        };
        self.frame = self.frame.wrapping_add(1);
        gpu.queue.write_buffer(&self.params, 0, bytemuck::bytes_of(&uniform));
        let group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("screen probes"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: self.params.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(depth) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&tiles.write_view) },
            ],
        });
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor { label: Some("screen probes"), timestamp_writes: None });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, view, &[]);
            pass.set_bind_group(1, &group, &[]);
            pass.dispatch_workgroups(tiles.tiles.0.div_ceil(8), tiles.tiles.1.div_ceil(8), 1);
            if settings.smooth > 0 {
                let group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("screen probe smoothing"),
                    layout: &self.smoothing_layout,
                    entries: &[
                        wgpu::BindGroupEntry { binding: 0, resource: self.params.as_entire_binding() },
                        wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(&tiles.write_view) },
                        wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::TextureView(&tiles.smoothed_view) },
                    ],
                });
                pass.set_pipeline(&self.smoothing);
                pass.set_bind_group(1, &group, &[]);
                pass.dispatch_workgroups(tiles.tiles.0.div_ceil(8), tiles.tiles.1.div_ceil(8), 1);
            }
        }
        // Shading reads the light smoothed (or as gathered, where it isn't smoothed) and the
        // places; the next frame's pass the light as gathered.
        fn layer(texture: &wgpu::Texture, z: u32) -> wgpu::TexelCopyTextureInfo<'_> {
            wgpu::TexelCopyTextureInfo { texture, mip_level: 0, origin: wgpu::Origin3d { x: 0, y: 0, z }, aspect: wgpu::TextureAspect::All }
        }
        let one = wgpu::Extent3d { width: tiles.tiles.0, height: tiles.tiles.1, depth_or_array_layers: 1 };
        let shown = if settings.smooth > 0 { &tiles.smoothed } else { &tiles.write };
        encoder.copy_texture_to_texture(layer(shown, 0), layer(&tiles.read, 0), one);
        encoder.copy_texture_to_texture(layer(&tiles.write, 1), layer(&tiles.read, 1), one);
        encoder.copy_texture_to_texture(layer(&tiles.write, 0), layer(&tiles.read, 2), one);
    }
}

#[cfg(test)]
impl ScreenProbes {
    /// The light shading reads at each tile (layer 0, smoothed) and as gathered (layer 2), read
    /// back, row by row.
    pub(crate) fn read_light(&self, gpu: &Gpu, layer: u32) -> Vec<[f32; 4]> {
        let Some(tiles) = &self.tiles else { return Vec::new() };
        let (width, height) = tiles.tiles;
        let row = (width * 16).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("screen probes read back"),
            size: (row * height) as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo { texture: &tiles.read, mip_level: 0, origin: wgpu::Origin3d { x: 0, y: 0, z: layer }, aspect: wgpu::TextureAspect::All },
            wgpu::TexelCopyBufferInfo { buffer: &buffer, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: None } },
            wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
        );
        gpu.queue.submit([encoder.finish()]);
        buffer.slice(..).map_async(wgpu::MapMode::Read, |_| {});
        gpu.device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let data = buffer.slice(..).get_mapped_range().expect("the probes read back");
        (0..height)
            .flat_map(|y| (0..width).map(move |x| (y, x)))
            .map(|(y, x)| {
                let at = (y * row + x * 16) as usize;
                let texel: &[f32] = bytemuck::cast_slice(&data[at..at + 16]);
                [texel[0], texel[1], texel[2], texel[3]]
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_that_make_no_sense_are_kept_to_ones_that_do() {
        let wild = ScreenProbeSettings { enabled: true, tile: 0, rays: 100_000, smooth: 40, firefly: 0.5 }.sane();
        assert_eq!((wild.tile, wild.rays, wild.smooth, wild.firefly), (4, 256, 4, 2.0));
        let unlimited = ScreenProbeSettings { firefly: f32::NAN, ..ScreenProbeSettings::on() }.sane();
        assert_eq!(unlimited.firefly, 0.0);
        assert!(!ScreenProbeSettings::default().enabled);
        assert_eq!(ScreenProbeSettings::on().tiles((1920, 1080)), (120, 68));
        assert_eq!(ScreenProbeSettings::on().tiles((0, 0)), (1, 1));
    }

    #[test]
    fn screen_probes_are_only_for_the_windows_own_view_where_rays_are_traced() {
        let frame = RenderFrame::default();
        let on = ScreenProbeSettings::on();
        assert!(wanted(Some(&on), true, &frame).is_some());
        assert!(wanted(Some(&on), false, &frame).is_none(), "no rays");
        assert!(wanted(None, true, &frame).is_none(), "not asked for");
        assert!(wanted(Some(&ScreenProbeSettings::default()), true, &frame).is_none(), "off");
    }
}
