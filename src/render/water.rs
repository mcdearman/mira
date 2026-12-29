//! Water: pools, lakes, rivers and seas, on level meshes.
//!
//! ```ignore
//! commands.spawn((Transform::IDENTITY, Water::lake(meshes.add(sheet))));
//! // Each frame, for whoever stands in it:
//! ripples.push(at, 0.2, 0.6, velocity);
//! ```
//!
//! An entity with a mesh in its [`Water`] is drawn by a pass of its own after the rest of the
//! scene, as [`Glass`](super::Glass) is, over a copy of the picture and of its depth. So where the
//! shore is, how far one sees down and what colour that makes it is decided at every pixel by the
//! ground that is there, and nothing is asked of the ground's own shader. The surface moves by the
//! wind ([`Waves`]) and by what touches it ([`Ripples`]).
//!
//! What is worked out before it is drawn, on the card, and only when some water is seen: the
//! tiles of waves (`waves.rs`), the ripples about the player (`ripples.rs`), and the net of light
//! that both throw on the bottom.

use glam::{DVec2, Mat4, Vec2, Vec3};

use super::{
    gpu::{Gpu, DEPTH_COMPARE, DEPTH_FORMAT, HDR_FORMAT},
    instances::unit_planes,
    mesh::{Mesh, Vertex},
    passage::Within,
    renderer::MeshRenderer,
    ripples::{Grid, Moves, Ripples, Simulation, BED},
    slots,
    view::ViewBinding,
    waves::{Choice, Lie, Waves, EACH, GUSTS, LAYERS, TILES},
    Color, PassContext, RenderFrame, TransparentDrawFunctions,
};
use crate::{
    assets::Handle,
    ecs::{Component, Query, Res, ResMut, World},
    reflect::Reflect,
    time::Time,
    transform::GlobalTransform,
};

/// A sheet of water, in place of a `Mesh3d` and `Material`: a level mesh whose normals point up,
/// that goes on a little under the ground at its shores.
///
/// The red of a vertex's colour says how deep the water is there, in metres, and nought or less
/// where there is none. A mesh that says nothing is a metre deep. Only the ripples go by it: what
/// one sees goes by the ground itself.
#[derive(Clone, Copy, Debug, PartialEq, Reflect)]
#[reflect(name = "mira.Water")]
pub struct Water {
    pub mesh: Handle<Mesh>,
    /// What a metre of it takes of each colour, and what it gives back of the light in it: see
    /// [`Water::colored`] for saying it by how it looks.
    pub absorbs: Color,
    pub scatters: Color,
    /// How much of the wind's waves there is on it: 1 for all, less for a sheltered pool.
    pub waves: f32,
    /// How much froth stays on it, from 0.
    pub froth: f32,
    /// How far it runs up a shore and back, in metres of height.
    pub laps: f32,
    /// How bright the net of light on its bottom is, from 0 for none to 1 as it would be.
    pub caustics: f32,
    /// Whether it is as deep as its mesh says, near enough, and what is seen bent through it is to
    /// be looked for by that. Without it, it is guessed at from what lies straight ahead, which is
    /// further off and may be over an edge.
    #[reflect(skip)]
    pub sounded: bool,
    /// Whether its mesh is that of water that flows, which says in the green and blue of its
    /// colour how fast it goes over `x` and `z`, in metres a second, and in the first of its
    /// texture places how white it is; and whose surface is not level.
    #[reflect(skip)]
    pub flowing: bool,
}

impl Component for Water {}

impl Water {
    /// Clear water: a brook, a spring, a tank.
    pub fn clear(mesh: Handle<Mesh>) -> Self {
        Self { mesh, absorbs: Color::rgb(0.38, 0.075, 0.045), scatters: Color::rgb(0.004, 0.012, 0.016), waves: 1.0, froth: 1.0, laps: 0.0, caustics: 1.0, sounded: false, flowing: false }
    }

    /// A lake: a little green, and one sees down some metres.
    pub fn lake(mesh: Handle<Mesh>) -> Self {
        Self { absorbs: Color::rgb(0.62, 0.23, 0.3), scatters: Color::rgb(0.012, 0.04, 0.035), ..Self::clear(mesh) }
    }

    /// The sea, running up its shores.
    pub fn sea(mesh: Handle<Mesh>) -> Self {
        Self { absorbs: Color::rgb(0.46, 0.105, 0.07), scatters: Color::rgb(0.007, 0.03, 0.04), laps: 0.12, ..Self::clear(mesh) }
    }

    /// Water by how it looks: `shallow` is the colour of a white bottom under `depth` metres of it,
    /// seen from above, and `deep` the colour it has where no bottom is seen.
    pub fn colored(self, shallow: Color, deep: Color, depth: f32) -> Self {
        let depth = depth.max(1e-3);
        // Down and back again it has gone twice as far.
        let takes = |c: f32| -c.clamp(1e-3, 0.999).ln() / (2.0 * depth);
        // Of light taken and given back at every depth, a quarter of what is given comes out.
        let gives = |c: f32, takes: f32| (4.0 * takes * c.clamp(0.0, 0.245)).min(takes * 0.98);
        let (r, g, b) = (takes(shallow.r), takes(shallow.g), takes(shallow.b));
        let scatters = Color::rgb(gives(deep.r, r), gives(deep.g, g), gives(deep.b, b));
        Self { absorbs: Color::rgb(r - scatters.r, g - scatters.g, b - scatters.b), scatters, ..self }
    }
}

/// A sheet as a frame gathers it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Sheet {
    model: Mat4,
    water: Water,
    within: Within,
}

/// Must match `Body` in `water.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct BodyRaw {
    rows: [[f32; 4]; 3],
    absorbs: [f32; 4],
    scatters: [f32; 4],
    more: [f32; 4],
}

fn rows(model: &Mat4) -> [[f32; 4]; 3] {
    let rows = model.transpose();
    [rows.x_axis.to_array(), rows.y_axis.to_array(), rows.z_axis.to_array()]
}

impl BodyRaw {
    fn of(sheet: &Sheet) -> Self {
        let w = &sheet.water;
        let sound = |v: f32, most: f32| if v.is_finite() { v.clamp(0.0, most) } else { 0.0 };
        let color = |c: Color, last: f32| [sound(c.r, 1e3), sound(c.g, 1e3), sound(c.b, 1e3), last];
        Self {
            rows: rows(&sheet.model),
            absorbs: color(w.absorbs, sheet.within.number()),
            scatters: color(w.scatters, sound(w.waves, 4.0)),
            more: [sound(w.froth, 4.0), sound(w.laps, 2.0), sound(w.caustics, 4.0), f32::from(u8::from(w.sounded) + 2 * u8::from(w.flowing))],
        }
    }
}

/// Must match `Sea` in `water.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, Default, bytemuck::Pod, bytemuck::Zeroable)]
struct SeaRaw {
    lie: [f32; 4],
    at: [[f32; 4]; 3],
    often: [f32; 4],
    gusts: [f32; 4],
    ripples: [f32; 4],
    net: [f32; 4],
    froth: [f32; 4],
}

/// Must match `Bed` in `water_bed.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct BedRaw {
    rows: [[f32; 4]; 3],
    across: [f32; 4],
    down: [f32; 4],
    level: [f32; 4],
}

/// Must match `Fall` in `water_caustics.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct FallRaw {
    sun: [f32; 4],
    tile: [f32; 4],
}

/// The most sheets drawn in a frame, and the most the ripples ask the depth of.
const MOST: usize = 1024;
const MOST_BEDS: usize = 64;
/// How many squares a tile of waves has to a side.
const TILE: u32 = 128;

/// How the waves are summed: by a compute shader, all layers of a size at once, or drawn, each layer
/// of each size by itself, with the number its shader knows it by. See [`Gpu::draws_pictures`].
enum Summing {
    Computed { pipeline: wgpu::ComputePipeline, groups: Vec<wgpu::BindGroup> },
    Drawn { pipeline: wgpu::RenderPipeline, waves: wgpu::BindGroup, onto: Vec<(wgpu::TextureView, u32)> },
}

/// A pipeline that works out every dot of a picture, from a vertex shader `whole` that covers it.
pub(super) fn whole_picture(device: &wgpu::Device, label: &str, layout: &wgpu::PipelineLayout, module: &wgpu::ShaderModule, entry: &str, format: wgpu::TextureFormat) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(label),
        layout: Some(layout),
        vertex: wgpu::VertexState { module, entry_point: Some("whole"), buffers: &[], compilation_options: Default::default() },
        fragment: Some(wgpu::FragmentState { module, entry_point: Some(entry), targets: &[Some(format.into())], compilation_options: Default::default() }),
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    })
}

/// A pass that writes over the whole of a picture.
pub(super) fn onto<'a>(encoder: &'a mut wgpu::CommandEncoder, label: &str, picture: &wgpu::TextureView) -> wgpu::RenderPass<'a> {
    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some(label),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: picture, resolve_target: None, depth_slice: None, ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store } })],
        depth_stencil_attachment: None,
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    })
}
/// The same of the net of light, which must match `SIZE` in `water_caustics.wgsl`; how many knots
/// it has to a side; and how deep the bottoms are that it is let down to.
const NET: u32 = 512;
const KNOTS: u32 = 128;
/// How near water must be for the net to be seen on its bottom, in metres.
const NET_REACH: f32 = 45.0;
const DEPTHS: [f32; 2] = [0.3, 1.1];
const NET_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::R16Float;

/// Takes in the water there is, and what has been done to it.
pub(crate) fn extract_water(mut frame: ResMut<RenderFrame>, time: Res<Time>, waves: Res<Waves>, mut ripples: ResMut<Ripples>, mut renderer: ResMut<WaterRenderer>, sheets: Query<(&Water, &GlobalTransform, Option<&Within>)>) {
    frame.waters.clear();
    frame.waters.extend(sheets.iter().map(|(water, at, within)| Sheet { model: at.0, water: *water, within: within.copied().unwrap_or_default() }));
    frame.waters_seen.clear();
    // A view beside the frame shows the water as the frame has it.
    if frame.through.is_some() {
        renderer.moves = Moves::default();
        return;
    }
    let camera = frame.camera_position;
    if let Some(by) = frame.shift.take() {
        // The camera is where it was over the ground, or near it.
        renderer.lie.shift(by, by.inverse().transform_point3(ripples.about.unwrap_or(camera)));
    }
    renderer.seconds += time.delta_secs() as f64;
    if renderer.waves.made_for != *waves {
        renderer.waves = Choice::new(*waves);
    }
    if frame.waters.is_empty() {
        renderer.moves = Moves::default();
        return;
    }
    let lie = renderer.lie;
    let WaterRenderer { grid, moves, .. } = &mut *renderer;
    *moves = grid.take(&mut ripples, &lie, camera, time.delta_secs());
}

/// Works out which sheets are seen, the nearest first, so that what they hide of one another is
/// not worked out twice.
pub(crate) fn find_water(mut frame: ResMut<RenderFrame>, meshes: Res<MeshRenderer>) {
    if frame.waters.is_empty() {
        return;
    }
    let planes = unit_planes(frame.view_proj);
    let spaces = frame.passage.map_or(3, |passage| passage.seen(&planes));
    let eye = frame.camera_position;
    let mut seen: Vec<(f32, u32)> = frame
        .waters
        .iter()
        .enumerate()
        .filter_map(|(i, sheet)| {
            let (middle, radius) = around(sheet, &meshes)?;
            let shows = sheet.within.mask() & spaces != 0 && planes.iter().all(|(normal, d)| normal.dot(middle) + d >= -radius);
            shows.then(|| (middle.distance(eye) - radius, i as u32))
        })
        .collect();
    seen.sort_by(|a, b| a.0.total_cmp(&b.0));
    seen.truncate(MOST);
    frame.waters_seen = seen.into_iter().map(|(_, i)| i).collect();
}

/// A sheet's middle and how far it reaches from there, once its mesh is on the card.
fn around(sheet: &Sheet, meshes: &MeshRenderer) -> Option<(Vec3, f32)> {
    let (middle, radius) = meshes.bounds(sheet.water.mesh.id())?;
    let large = sheet.model.x_axis.length().max(sheet.model.y_axis.length()).max(sheet.model.z_axis.length());
    Some((sheet.model.transform_point3(middle), radius * large + sheet.water.laps))
}

pub(crate) struct WaterRenderer {
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    bodies: wgpu::Buffer,
    sea: wgpu::Buffer,
    tiled: wgpu::Sampler,
    edged: wgpu::Sampler,
    // The waves' tiles, and what sums them: one group for each size of the picture.
    sum: Summing,
    wave_list: wgpu::Buffer,
    tiles: wgpu::TextureView,
    // The net of light, one group for each depth.
    cast: wgpu::RenderPipeline,
    falls: [(wgpu::Buffer, wgpu::BindGroup, wgpu::TextureView); 2],
    net: wgpu::TextureView,
    // The ripples, and what draws where there is water for them.
    simulation: Simulation,
    bed: wgpu::RenderPipeline,
    beds: (wgpu::Buffer, wgpu::BindGroup),
    /// Stands for the ripples when there are none.
    calm: wgpu::TextureView,
    waves: Choice,
    grid: Grid,
    moves: Moves,
    lie: Lie,
    seconds: f64,
    /// How often the waves have been summed.
    rounds: u32,
    /// Whether the net has been let down to both depths.
    lit: bool,
    /// The picture and its depth beneath the water; each view has its own (see `ViewState::swap`).
    pub copies: Copies,
    /// Only where the scene has several samples a pixel.
    many: Option<Many>,
}

/// The scene without its water: how large, its colours and its depth; and, where the scene has
/// several samples a pixel, its depth with one, for the water to be drawn into.
pub(crate) type Copies = Option<((u32, u32), wgpu::Texture, wgpu::Texture, Option<wgpu::Texture>)>;

/// What it takes to have water in a scene with several samples a pixel, which it can neither be
/// drawn into nor copied from: the scene's depth is made into one sample a pixel, the water is
/// drawn over that and over the picture as it was resolved, and then all of it is laid back into
/// every sample, so that smoke and spray are drawn over it as they would be over anything.
struct Many {
    first: wgpu::RenderPipeline,
    lay: wgpu::RenderPipeline,
    level: wgpu::RenderPipeline,
}

impl Many {
    fn new(gpu: &Gpu) -> Self {
        let module = gpu.shader(crate::shader!("water_many.wgsl"));
        let make = |entry: &'static str, target: Option<wgpu::ColorTargetState>, write: bool, depth_compare, samples| {
            gpu.device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("water among many samples"),
                layout: None,
                vertex: wgpu::VertexState { module: &module, entry_point: Some("vs_main"), buffers: &[], compilation_options: Default::default() },
                fragment: Some(wgpu::FragmentState { module: &module, entry_point: Some(entry), targets: target.is_some().then_some(target).as_slice(), compilation_options: Default::default() }),
                primitive: Default::default(),
                depth_stencil: Some(wgpu::DepthStencilState { format: DEPTH_FORMAT, depth_write_enabled: Some(write), depth_compare: Some(depth_compare), stencil: Default::default(), bias: Default::default() }),
                multisample: wgpu::MultisampleState { count: samples, ..Default::default() },
                multiview_mask: None,
                cache: None,
            })
        };
        let colour = |write_mask| Some(wgpu::ColorTargetState { format: HDR_FORMAT, blend: None, write_mask });
        let (always, samples) = (wgpu::CompareFunction::Always, super::gpu::samples());
        Self {
            first: make("first", None, true, always, 1),
            lay: make("lay", colour(wgpu::ColorWrites::ALL), false, always, samples),
            level: make("level", colour(wgpu::ColorWrites::empty()), true, DEPTH_COMPARE, samples),
        }
    }

    /// The scene's depth with one sample a pixel.
    fn first(&self, gpu: &Gpu, encoder: &mut wgpu::CommandEncoder, depth: &wgpu::TextureView, into: &wgpu::TextureView) {
        let group = bound(gpu, &self.first, &[(0, depth)]);
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("depth for the water"),
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment { view: into, depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(0.0), store: wgpu::StoreOp::Store }), stencil_ops: None }),
            ..Default::default()
        });
        pass.set_pipeline(&self.first);
        pass.set_bind_group(0, &group, &[]);
        pass.draw(0..3, 0..1);
    }
}

/// What a pipeline that has made its own layout is given.
fn bound(gpu: &Gpu, pipeline: &wgpu::RenderPipeline, views: &[(u32, &wgpu::TextureView)]) -> wgpu::BindGroup {
    let entries: Vec<_> = views.iter().map(|(binding, view)| wgpu::BindGroupEntry { binding: *binding, resource: wgpu::BindingResource::TextureView(view) }).collect();
    gpu.device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("water among many samples"), layout: &pipeline.get_bind_group_layout(0), entries: &entries })
}

fn texture(device: &wgpu::Device, label: &str, (width, height, layers): (u32, u32, u32), mips: u32, format: wgpu::TextureFormat, usage: wgpu::TextureUsages) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d { width, height, depth_or_array_layers: layers },
        mip_level_count: mips,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: usage | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    })
}

fn stack(texture: &wgpu::Texture) -> wgpu::TextureView {
    texture.create_view(&wgpu::TextureViewDescriptor { dimension: Some(wgpu::TextureViewDimension::D2Array), ..Default::default() })
}

impl WaterRenderer {
    pub fn new(gpu: &Gpu, view: &ViewBinding) -> Self {
        let device = &gpu.device;
        let entry = |binding, visibility, ty| wgpu::BindGroupLayoutEntry { binding, visibility, ty, count: None };
        let picture = |sample_type, view_dimension| wgpu::BindingType::Texture { sample_type, view_dimension, multisampled: false };
        let float = wgpu::TextureSampleType::Float { filterable: true };
        let list = wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Storage { read_only: true }, has_dynamic_offset: false, min_binding_size: None };
        let uniform = wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None };
        let sampler = wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering);
        let (flat, many) = (wgpu::TextureViewDimension::D2, wgpu::TextureViewDimension::D2Array);
        let both = wgpu::ShaderStages::VERTEX_FRAGMENT;
        let fragment = wgpu::ShaderStages::FRAGMENT;
        let group_layout = |label, entries: &[wgpu::BindGroupLayoutEntry]| device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some(label), entries });
        let pipeline_layout = |label, groups: &[Option<&wgpu::BindGroupLayout>]| device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some(label), bind_group_layouts: groups, immediate_size: 0 });
        let buffer = |label, size: usize, usage| device.create_buffer(&wgpu::BufferDescriptor { label: Some(label), size: size as u64, usage: usage | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let make = |label, module: &wgpu::ShaderModule, layout: &wgpu::PipelineLayout, buffers: &[Option<wgpu::VertexBufferLayout<'_>>], target: wgpu::ColorTargetState, depth: Option<wgpu::DepthStencilState>| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(layout),
                vertex: wgpu::VertexState { module, entry_point: Some("vs_main"), buffers, compilation_options: Default::default() },
                fragment: Some(wgpu::FragmentState { module, entry_point: Some("fs_main"), targets: &[Some(target)], compilation_options: Default::default() }),
                primitive: Default::default(),
                depth_stencil: depth,
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        };

        // The water itself. It is in the depth buffer, for the haze and the blend over time.
        let layout = group_layout(
            "water",
            &[
                entry(0, fragment, picture(float, flat)),
                entry(1, fragment, picture(wgpu::TextureSampleType::Depth, flat)),
                entry(2, both, list),
                entry(3, both, uniform),
                entry(4, fragment, picture(float, many)),
                entry(5, fragment, picture(float, flat)),
                entry(6, fragment, picture(float, many)),
                entry(7, fragment, sampler),
                entry(8, fragment, sampler),
            ],
        );
        let depth = wgpu::DepthStencilState { format: DEPTH_FORMAT, depth_write_enabled: Some(true), depth_compare: Some(DEPTH_COMPARE), stencil: Default::default(), bias: Default::default() };
        let pipeline = make("water", &gpu.shader(crate::shader!("water.wgsl")), &pipeline_layout("water", &[Some(&view.layout), Some(&layout)]), &[Some(Vertex::layout())], HDR_FORMAT.into(), Some(depth));

        let filter = |label, address: wgpu::AddressMode, clamp| {
            device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some(label),
                address_mode_u: address,
                address_mode_v: address,
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                mipmap_filter: wgpu::MipmapFilterMode::Linear,
                anisotropy_clamp: clamp,
                ..Default::default()
            })
        };
        let tiled = filter("tiles of water", wgpu::AddressMode::Repeat, 8);
        let edged = filter("ripples", wgpu::AddressMode::ClampToEdge, 1);

        // The waves.
        let sizes = TILE.ilog2() + 1;
        let drawn = gpu.draws_pictures();
        let tiles = texture(device, "waves", (TILE, TILE, LAYERS as u32), sizes, wgpu::TextureFormat::Rgba16Float, if drawn { wgpu::TextureUsages::RENDER_ATTACHMENT } else { wgpu::TextureUsages::STORAGE_BINDING });
        let wave_list = buffer("list of waves", LAYERS * EACH * std::mem::size_of::<super::waves::Wave>(), wgpu::BufferUsages::STORAGE);
        let stage = if drawn { fragment } else { wgpu::ShaderStages::COMPUTE };
        let sum_layout = group_layout(
            "sum of waves",
            &[entry(0, stage, list), entry(1, stage, wgpu::BindingType::StorageTexture { access: wgpu::StorageTextureAccess::WriteOnly, format: wgpu::TextureFormat::Rgba16Float, view_dimension: many })][..if drawn { 1 } else { 2 }],
        );
        let sum_module = gpu.picture_shader(crate::shader!("water_waves.wgsl"));
        let sum_pipeline = pipeline_layout("sum of waves", &[Some(&sum_layout)]);
        let sum_group = |entries: &[wgpu::BindGroupEntry]| device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("sum of waves"), layout: &sum_layout, entries });
        let sum = if drawn {
            Summing::Drawn {
                pipeline: whole_picture(device, "sum of waves", &sum_pipeline, &sum_module, "sum", wgpu::TextureFormat::Rgba16Float),
                waves: sum_group(&[wgpu::BindGroupEntry { binding: 0, resource: wave_list.as_entire_binding() }]),
                onto: (0..LAYERS as u32)
                    .flat_map(|layer| (0..sizes).map(move |size| (layer, size)))
                    .map(|(layer, size)| {
                        let one = tiles.create_view(&wgpu::TextureViewDescriptor { dimension: Some(flat), base_mip_level: size, mip_level_count: Some(1), base_array_layer: layer, array_layer_count: Some(1), ..Default::default() });
                        (one, (TILE >> size).ilog2() << 4 | layer)
                    })
                    .collect(),
            }
        } else {
            Summing::Computed {
                pipeline: device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                    label: Some("sum of waves"),
                    layout: Some(&sum_pipeline),
                    module: &sum_module,
                    entry_point: Some("sum"),
                    compilation_options: Default::default(),
                    cache: None,
                }),
                groups: (0..sizes)
                    .map(|size| {
                        let one = tiles.create_view(&wgpu::TextureViewDescriptor { dimension: Some(many), base_mip_level: size, mip_level_count: Some(1), ..Default::default() });
                        sum_group(&[wgpu::BindGroupEntry { binding: 0, resource: wave_list.as_entire_binding() }, wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&one) }])
                    })
                    .collect(),
            }
        };
        let tiles = stack(&tiles);

        // The net of light: where it falls together its light is added up.
        let net = texture(device, "net of light", (NET, NET, 2), 1, NET_FORMAT, wgpu::TextureUsages::RENDER_ATTACHMENT);
        let cast_layout = group_layout("net of light", &[entry(0, both, uniform), entry(1, wgpu::ShaderStages::VERTEX, picture(float, many)), entry(2, wgpu::ShaderStages::VERTEX, sampler)]);
        let add = wgpu::BlendComponent { src_factor: wgpu::BlendFactor::One, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Add };
        let cast = make(
            "net of light",
            &gpu.shader(crate::shader!("water_caustics.wgsl")),
            &pipeline_layout("net of light", &[Some(&cast_layout)]),
            &[],
            wgpu::ColorTargetState { format: NET_FORMAT, blend: Some(wgpu::BlendState { color: add, alpha: add }), write_mask: wgpu::ColorWrites::ALL },
            None,
        );
        let falls = [0, 1].map(|layer| {
            let fall = buffer("fall of light", std::mem::size_of::<FallRaw>(), wgpu::BufferUsages::UNIFORM);
            let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("net of light"),
                layout: &cast_layout,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: fall.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&tiles) },
                    wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&tiled) },
                ],
            });
            (fall, group, net.create_view(&wgpu::TextureViewDescriptor { dimension: Some(flat), base_array_layer: layer, array_layer_count: Some(1), ..Default::default() }))
        });
        let net = stack(&net);

        // Where there is water, seen from above.
        let bed_layout = group_layout("bed of the ripples", &[entry(0, wgpu::ShaderStages::VERTEX, list)]);
        let bed = make("bed of the ripples", &gpu.shader(crate::shader!("water_bed.wgsl")), &pipeline_layout("bed of the ripples", &[Some(&bed_layout)]), &[Some(Vertex::layout())], BED.into(), None);
        let bed_list = buffer("beds of the ripples", MOST_BEDS * std::mem::size_of::<BedRaw>(), wgpu::BufferUsages::STORAGE);
        let bed_group = device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("beds of the ripples"), layout: &bed_layout, entries: &[wgpu::BindGroupEntry { binding: 0, resource: bed_list.as_entire_binding() }] });

        Self {
            pipeline,
            layout,
            bodies: buffer("sheets of water", MOST * std::mem::size_of::<BodyRaw>(), wgpu::BufferUsages::STORAGE),
            sea: buffer("the sea", std::mem::size_of::<SeaRaw>(), wgpu::BufferUsages::UNIFORM),
            tiled,
            edged,
            sum,
            wave_list,
            tiles,
            cast,
            falls,
            net,
            simulation: Simulation::new(gpu),
            bed,
            beds: (bed_list, bed_group),
            calm: texture(device, "no ripples", (1, 1, 1), 1, wgpu::TextureFormat::Rgba16Float, wgpu::TextureUsages::empty()).create_view(&Default::default()),
            waves: Choice::new(Waves::default()),
            grid: Grid::default(),
            moves: Moves::default(),
            lie: Lie::default(),
            seconds: 0.0,
            rounds: 0,
            lit: false,
            copies: None,
            many: (super::gpu::samples() > 1).then(|| Many::new(gpu)),
        }
    }

    /// Takes over what another one knows of the water: for when the shaders have been changed.
    pub fn go_on_from(&mut self, last: Self) {
        (self.lie, self.seconds) = (last.lie, last.seconds);
    }

    /// Draws where there is water about the player, for the ripples, and moves them on.
    fn stir(&mut self, gpu: &Gpu, encoder: &mut wgpu::CommandEncoder, frame: &RenderFrame, meshes: &MeshRenderer) {
        if self.moves.steps.is_empty() || !self.grid.stirs() {
            return;
        }
        let bed = self.simulation.hold(&gpu.device, self.grid.cells).bed.clone();
        let (corner, wide) = (self.grid.corner(), self.grid.wide());
        // From the scene to the grid, whole numbers of its width.
        let origin = ((self.lie.place(Vec2::ZERO) - corner) / wide as f64).as_vec2();
        let (x, z) = (self.lie.way(Vec2::X) / wide, self.lie.way(Vec2::Y) / wide);
        let over = |sheet: &&Sheet| {
            around(sheet, meshes).is_some_and(|(middle, radius)| {
                let at = Vec2::new(x.x * middle.x + z.x * middle.z, x.y * middle.x + z.y * middle.z) + origin;
                (at - 0.5).abs().max_element() < 0.5 + radius / wide
            })
        };
        let near: Vec<&Sheet> = frame.waters.iter().filter(over).take(MOST_BEDS).collect();
        let raw: Vec<BedRaw> = near.iter().map(|sheet| BedRaw { rows: rows(&sheet.model), across: [x.x, z.x, origin.x, 0.0], down: [x.y, z.y, origin.y, 0.0], level: [self.grid.level, 0.0, 0.0, 0.0] }).collect();
        gpu.queue.write_buffer(&self.beds.0, 0, bytemuck::cast_slice(&raw));
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("bed of the ripples"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: &bed, resolve_target: None, depth_slice: None, ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color { r: -1.0, g: 0.0, b: 0.0, a: 0.0 }), store: wgpu::StoreOp::Store } })],
                ..Default::default()
            });
            pass.set_pipeline(&self.bed);
            pass.set_bind_group(0, &self.beds.1, &[]);
            for (i, sheet) in near.iter().enumerate() {
                draw_sheet(&mut pass, meshes, sheet, i as u32);
            }
        }
        self.simulation.go(&gpu.device, &gpu.queue, encoder, &self.moves);
        self.moves = Moves::default();
    }

    /// Sums the waves as they are now, and lets the light down through them.
    fn roll(&mut self, gpu: &Gpu, encoder: &mut wgpu::CommandEncoder, sun: Option<Vec3>) {
        gpu.queue.write_buffer(&self.wave_list, 0, bytemuck::cast_slice(self.waves.at(self.seconds)));
        {
            // The gusts hardly change: their tile, the last, is done again now and then.
            let layers = if self.rounds.is_multiple_of(16) { LAYERS } else { TILES.len() } as u32;
            match &self.sum {
                Summing::Computed { pipeline, groups } => {
                    let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor { label: Some("sum of waves"), timestamp_writes: None });
                    pass.set_pipeline(pipeline);
                    for (size, group) in groups.iter().enumerate() {
                        let across = (TILE >> size).max(1).div_ceil(8);
                        pass.set_bind_group(0, group, &[]);
                        pass.dispatch_workgroups(across, across, layers);
                    }
                }
                Summing::Drawn { pipeline, waves, onto: pictures } => {
                    for (picture, which) in pictures.iter().filter(|(_, which)| which & 15 < layers) {
                        let mut pass = onto(encoder, "sum of waves", picture);
                        pass.set_pipeline(pipeline);
                        pass.set_bind_group(0, waves, &[]);
                        pass.draw(0..3, *which..which + 1);
                    }
                }
            }
        }
        self.rounds = self.rounds.wrapping_add(1);
        let Some(sun) = sun else { return };
        let level = self.lie.way(Vec2::new(sun.x, sun.z));
        // One depth in one frame, and the other in the next.
        let turn = self.rounds as usize % 2;
        let first = !std::mem::replace(&mut self.lit, true);
        for ((fall, group, layer), depth) in self.falls.iter().zip(DEPTHS).skip(if first { 0 } else { turn }).step_by(if first { 1 } else { 2 }) {
            let raw = FallRaw { sun: [level.x, sun.y, level.y, depth], tile: [TILES[1], TILES[1] / TILES[0], 1.0, KNOTS as f32] };
            gpu.queue.write_buffer(fall, 0, bytemuck::bytes_of(&raw));
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("net of light"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: layer, resolve_target: None, depth_slice: None, ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store } })],
                ..Default::default()
            });
            pass.set_pipeline(&self.cast);
            pass.set_bind_group(0, group, &[]);
            pass.draw(0..KNOTS * KNOTS * 6, 0..1);
        }
    }

    /// What the shader is told of the whole of it.
    fn told(&self, camera: Vec3) -> SeaRaw {
        let eye = self.lie.place(Vec2::new(camera.x, camera.z));
        // Where the camera is in a tile that is so wide: what is left of it over whole ones.
        let within = |wide: f32, at: DVec2| {
            let wide = wide as f64;
            (at / wide - (at / wide).floor()).as_vec2()
        };
        let pair = |a: Vec2, b: Vec2| [a.x, a.y, b.x, b.y];
        let of = &self.waves.made_for;
        // Gusts go with the wind, hardly slower.
        let blown = of.toward.normalize_or(Vec2::X).as_dvec2() * (of.wind as f64 * 0.7 * self.seconds);
        let high: f32 = self.waves.long_waves();
        let grid = &self.grid;
        let ripples = if grid.stirs() && self.simulation.now().is_some() {
            let at = ((eye - grid.corner()) / grid.wide() as f64).as_vec2();
            [at.x, at.y, 1.0 / grid.wide(), grid.cells as f32]
        } else {
            [0.0; 4]
        };
        let froth = within(256.0, eye) * 256.0;
        SeaRaw {
            lie: [self.lie.turn.cos() as f32, self.lie.turn.sin() as f32, of.gusts.clamp(0.0, 1.0), self.waves.unseen],
            at: [pair(within(TILES[0], eye), within(TILES[1], eye)), pair(within(TILES[2], eye), within(TILES[3], eye)), pair(within(GUSTS[0], eye - blown), within(GUSTS[1], eye - blown))],
            often: TILES.map(f32::recip),
            gusts: [GUSTS[0].recip(), GUSTS[1].recip(), 0.0, 0.0],
            ripples,
            net: [TILES[1].recip(), DEPTHS[0], DEPTHS[1], high],
            froth: [froth.x, froth.y, 0.0, 0.0],
        }
    }

    fn copies(&mut self, gpu: &Gpu, size: (u32, u32)) -> (wgpu::Texture, wgpu::Texture, Option<wgpu::Texture>) {
        if self.copies.as_ref().is_none_or(|(made, ..)| *made != size) {
            let of = |label, format, usage| texture(&gpu.device, label, (size.0, size.1, 1), 1, format, usage);
            let own = self.many.is_some().then(|| of("depth with the water", DEPTH_FORMAT, wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC));
            self.copies = Some((size, of("beneath the water", HDR_FORMAT, wgpu::TextureUsages::COPY_DST), of("depth beneath the water", DEPTH_FORMAT, wgpu::TextureUsages::COPY_DST), own));
        }
        let (_, color, depth, own) = self.copies.as_ref().expect("made above");
        (color.clone(), depth.clone(), own.clone())
    }
}

fn draw_sheet(pass: &mut wgpu::RenderPass<'_>, meshes: &MeshRenderer, sheet: &Sheet, which: u32) {
    let Some((vertices, indices, count)) = meshes.buffers(sheet.water.mesh.id()) else { return };
    pass.set_vertex_buffer(0, vertices.slice(..));
    pass.set_index_buffer(indices.slice(..), wgpu::IndexFormat::Uint32);
    pass.draw_indexed(0..count, 0, which..which + 1);
}

/// The pass: the ripples and the waves are moved on, and the water drawn over a copy of the
/// scene; and then what is blended over the scene, smoke and spray and the like, which the main
/// pass leaves for here whenever there is water in view, so that it is before the water and not
/// under it.
pub(crate) fn draw_water(world: &mut World, cx: &mut PassContext) {
    let frame = world.resource::<RenderFrame>();
    let size = frame.scene_size;
    let seen = !frame.waters_seen.is_empty();
    if frame.waters.is_empty() {
        return;
    }
    let (hdr, depth) = (cx.view(slots::HDR).clone(), cx.view(slots::DEPTH).clone());
    world.resource_scope(|world, water: &mut WaterRenderer| {
        let gpu = world.resource::<Gpu>();
        let (frame, meshes) = (world.resource::<RenderFrame>(), world.resource::<MeshRenderer>());
        water.stir(gpu, &mut cx.encoder, frame, meshes);
        if !seen {
            return;
        }
        let near = around(&frame.waters[frame.waters_seen[0] as usize], meshes).is_some_and(|(middle, radius)| middle.distance(frame.camera_position) - radius < NET_REACH);
        // Until it has once been cast there is none to show.
        let bright = (near || !water.lit) && frame.sun_color.max_element() > 0.0 && frame.sun_direction.y > 0.02;
        water.roll(gpu, &mut cx.encoder, bright.then_some(frame.sun_direction));
        let raw: Vec<BodyRaw> = frame.waters_seen.iter().map(|i| BodyRaw::of(&frame.waters[*i as usize])).collect();
        gpu.queue.write_buffer(&water.bodies, 0, bytemuck::cast_slice(&raw));
        gpu.queue.write_buffer(&water.sea, 0, bytemuck::bytes_of(&water.told(frame.camera_position)));
        let (color, below, own) = water.copies(gpu, size);
        // With several samples a pixel, a depth of its own with one.
        let own = own.map(|own| own.create_view(&Default::default()));
        if let (Some(many), Some(own)) = (&water.many, &own) {
            many.first(gpu, &mut cx.encoder, &depth, own);
        }
        let single = own.as_ref().unwrap_or(&depth);
        cx.encoder.copy_texture_to_texture(hdr.texture().as_image_copy(), color.as_image_copy(), color.size());
        cx.encoder.copy_texture_to_texture(single.texture().as_image_copy(), below.as_image_copy(), below.size());
        let below = below.create_view(&Default::default());
        let color = color.create_view(&Default::default());
        let whole = |binding, resource| wgpu::BindGroupEntry { binding, resource };
        let picture = wgpu::BindingResource::TextureView;
        let group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("water"),
            layout: &water.layout,
            entries: &[
                whole(0, picture(&color)),
                whole(1, picture(&below)),
                whole(2, water.bodies.as_entire_binding()),
                whole(3, water.sea.as_entire_binding()),
                whole(4, picture(&water.tiles)),
                whole(5, picture(water.simulation.now().filter(|_| water.grid.stirs()).unwrap_or(&water.calm))),
                whole(6, picture(&water.net)),
                whole(7, wgpu::BindingResource::Sampler(&water.tiled)),
                whole(8, wgpu::BindingResource::Sampler(&water.edged)),
            ],
        });
        let mut pass = cx.encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("water"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: &hdr, resolve_target: None, depth_slice: None, ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store } })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment { view: single, depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store }), stencil_ops: None }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&water.pipeline);
        pass.set_bind_group(0, &world.resource::<ViewBinding>().bind_group, &[]);
        pass.set_bind_group(1, &group, &[]);
        for (at, i) in frame.waters_seen.iter().enumerate() {
            draw_sheet(&mut pass, meshes, &frame.waters[*i as usize], at as u32);
        }
        if let (Some(many), Some(own)) = (&water.many, &own) {
            drop(pass);
            cx.encoder.copy_texture_to_texture(hdr.texture().as_image_copy(), color.texture().as_image_copy(), color.texture().size());
            let (lay, level) = (bound(gpu, &many.lay, &[(1, &color)]), bound(gpu, &many.level, &[(2, &below), (3, own)]));
            let all = cx.view(slots::HDR_MSAA).clone();
            let mut pass = cx.encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("water among many samples"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: &all, resolve_target: Some(&hdr), depth_slice: None, ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Discard } })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment { view: &depth, depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store }), stencil_ops: None }),
                ..Default::default()
            });
            for (pipeline, group) in [(&many.lay, &lay), (&many.level, &level)] {
                pass.set_pipeline(pipeline);
                pass.set_bind_group(0, group, &[]);
                pass.draw(0..3, 0..1);
            }
            draw_after(world, &mut pass);
            return;
        }
        draw_after(world, &mut pass);
        drop(pass);
        // What is kept of this frame's distances for the next one's light is without the water:
        // the ground under it is not shut in by it.
        cx.set_view(slots::BENEATH, below);
    });
}

/// Smoke and spray and the like, which the main pass has left for after the water.
fn draw_after(world: &World, pass: &mut wgpu::RenderPass<'_>) {
    pass.set_bind_group(0, &world.resource::<ViewBinding>().bind_group, &[]);
    for draw in &world.resource::<TransparentDrawFunctions>().0 {
        draw(world, pass);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assets::Assets;

    #[test]
    fn water_has_the_colours_it_is_said_to_have() {
        let (shallow, deep) = (Color::rgb(0.3, 0.8, 0.75), Color::rgb(0.01, 0.12, 0.14));
        let water = Water::clear(Assets::default().add(Mesh::default())).colored(shallow, deep, 0.5);
        for (a, b, shallow, deep) in [(water.absorbs.r, water.scatters.r, shallow.r, deep.r), (water.absorbs.g, water.scatters.g, shallow.g, deep.g), (water.absorbs.b, water.scatters.b, shallow.b, deep.b)] {
            assert!(a > 0.0 && b >= 0.0);
            assert!(((-(a + b) * 2.0 * 0.5).exp() - shallow).abs() < 1e-3, "a white bottom half a metre down");
            assert!((b / (4.0 * (a + b)) - deep).abs() < 1e-3, "and no bottom at all");
        }
        // Whatever is asked for, it neither shines nor goes black at a stroke.
        let odd = water.colored(Color::rgb(0.0, 1.0, 2.0), Color::rgb(3.0, 0.0, -1.0), 0.0);
        for v in [odd.absorbs.r, odd.absorbs.g, odd.absorbs.b, odd.scatters.r, odd.scatters.g, odd.scatters.b] {
            assert!(v.is_finite() && v >= 0.0, "{odd:?}");
        }
    }

    #[test]
    fn what_the_shaders_are_told_fits_them() {
        assert_eq!(std::mem::size_of::<BodyRaw>(), 96);
        assert_eq!(std::mem::size_of::<SeaRaw>(), 16 * 9);
        assert_eq!(std::mem::size_of::<BedRaw>(), 96);
        assert!(include_str!("water_caustics.wgsl").contains(&format!("const SIZE: u32 = {NET}u;")));
        assert!(include_str!("water_waves.wgsl").contains(&format!("const EACH: u32 = {EACH}u;")));
        assert_eq!(TILES[1] % TILES[0], 0.0, "light goes through both of the smallest at once");
    }
}
