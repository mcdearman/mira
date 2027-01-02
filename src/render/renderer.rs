use std::{
    collections::{HashMap, HashSet},
    ops::Range,
    sync::{
        atomic::{AtomicUsize, Ordering},
        Mutex,
    },
};

use glam::Vec3;
use mira_clusters::gpu::GpuDraw;

use super::{
    clusters::Dense,
    cull::{self, Culler},
    gpu::{main_depth_state, main_multisample, Gpu, HDR_FORMAT},
    image::Image,
    instances::{Instances, Viewpoint},
    mesh::{Mesh, Vertex},
    mesh_pool::{own_buffers, MeshPool, Place},
    shadow::{shadow_depth_state, ShadowMaps},
    view::ViewBinding,
    Material, RenderFrame,
};
use crate::assets::Assets;

/// What a batch of instances shares: the mesh, its textures and its pipeline variant.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
pub(crate) struct BatchKey {
    variant: u8,
    /// The surface shader, counted from one; nought is the standard surface.
    surface: u16,
    mesh: u32,
    textures: TextureSet,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
struct TextureSet {
    base_color: u32,
    normal: u32,
    metallic_roughness: u32,
    height: u32,
}

const NONE: u32 = u32::MAX;

impl BatchKey {
    pub(crate) fn new(mesh: u32, m: &Material, surface: u16) -> Self {
        let id = |h: Option<crate::assets::Handle<Image>>| h.map_or(NONE, |h| h.id());
        Self {
            // Decals sort after everything else, so they lie over what is already drawn.
            variant: m.alpha_cutoff.is_some() as u8 | (m.double_sided as u8) << 1 | (m.decal as u8) << 2,
            surface,
            mesh,
            textures: TextureSet {
                base_color: id(m.base_color_texture),
                normal: id(m.normal_texture),
                metallic_roughness: id(m.metallic_roughness_texture),
                height: id(m.height_texture),
            },
        }
    }

    pub(crate) fn mesh(&self) -> u32 {
        self.mesh
    }

    fn masked(&self) -> bool {
        self.variant & 1 != 0
    }
}

/// What [`MeshRenderer::clusters_drawn`] tells.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ClustersDrawn {
    pub instances: usize,
    pub meshes: usize,
    pub triangles: u64,
    /// Of the triangles, those drawn late: hidden by last frame's depth, not by this frame's.
    pub late: u64,
}

struct GpuMesh {
    /// Bounding sphere in mesh space, for culling.
    center: Vec3,
    radius: f32,
    on_card: OnCard,
}

/// Where a mesh's vertices and indices are on the card.
enum OnCard {
    /// In buffers of its own, for one written on the card each frame (posed by skinning).
    Own { vertices: wgpu::Buffer, indices: wgpu::Buffer, index_count: u32 },
    /// In one of the pool's pages, with others.
    Pooled(Place),
}

/// What drawing a mesh takes: the buffers to bind, and the run of indices with where its
/// vertices begin. Meshes in the same page share buffers, which need binding once.
pub(crate) struct MeshDraw<'a> {
    pub vertices: &'a wgpu::Buffer,
    pub indices: &'a wgpu::Buffer,
    pub base_vertex: i32,
    pub index_range: Range<u32>,
}

impl MeshDraw<'_> {
    /// Binds its buffers, unless `bound` says they are bound already; and says they are now.
    pub fn bind(&self, pass: &mut wgpu::RenderPass<'_>, bound: &mut Option<(*const wgpu::Buffer, *const wgpu::Buffer)>) {
        let these = (self.vertices as *const _, self.indices as *const _);
        if *bound != Some(these) {
            pass.set_vertex_buffer(0, self.vertices.slice(..));
            pass.set_index_buffer(self.indices.slice(..), wgpu::IndexFormat::Uint32);
            *bound = Some(these);
        }
    }

    pub fn draw(&self, pass: &mut wgpu::RenderPass<'_>, instances: Range<u32>) {
        pass.draw_indexed(self.index_range.clone(), self.base_vertex, instances);
    }

    pub fn draw_indirect(&self, pass: &mut wgpu::RenderPass<'_>, draws: &wgpu::Buffer, at: u64) {
        pass.draw_indexed_indirect(draws, at);
    }
}

struct Batch {
    key: BatchKey,
    instances: Range<u32>,
    /// Where its draw is among those written out for drawing many at once.
    arg: u32,
}

/// What a draw is drawn with: its pipeline, its material, and its vertex and index buffers.
type DrawState = (*const wgpu::RenderPipeline, *const wgpu::BindGroup, *const wgpu::Buffer, *const wgpu::Buffer);

/// The bytes of a draw written out for an indirect draw: how many indices, how many instances,
/// the first index, what is added to an index, the first instance.
const DRAW_ARGS: u64 = 20;

/// One of the main pass's pipelines for meshes, drawing with `shader`.
fn main_pipeline(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    shader: &wgpu::ShaderModule,
    masked: bool,
    double_sided: bool,
    decal: bool,
    lines: bool,
) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("mesh pipeline"),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some("vs_main"),
            buffers: &[Some(Vertex::layout())],
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some("fs_main"),
            targets: &[Some(wgpu::ColorTargetState {
                format: HDR_FORMAT,
                blend: decal.then_some(wgpu::BlendState::ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: Default::default(),
        }),
        primitive: wgpu::PrimitiveState {
            cull_mode: (!double_sided).then_some(wgpu::Face::Back),
            polygon_mode: if lines { wgpu::PolygonMode::Line } else { wgpu::PolygonMode::Fill },
            ..Default::default()
        },
        depth_stencil: Some(if decal {
            // Tested against the surface beneath but not written, and pulled a little
            // toward the eye (depth is reversed) so it never flickers through it.
            wgpu::DepthStencilState {
                bias: wgpu::DepthBiasState {
                    constant: 8,
                    slope_scale: 1.5,
                    clamp: 0.0,
                },
                ..main_depth_state(false)
            }
        } else {
            main_depth_state(true)
        }),
        multisample: main_multisample(masked && !decal),
        multiview_mask: None,
        cache: None,
    })
}

/// The main pass's pipelines for one shader, by `BatchKey::variant`.
fn main_pipelines(device: &wgpu::Device, layout: &wgpu::PipelineLayout, shader: &wgpu::ShaderModule) -> [wgpu::RenderPipeline; 8] {
    std::array::from_fn(|variant| variant_pipeline(device, layout, shader, variant))
}

/// The one of them for `BatchKey::variant`.
fn variant_pipeline(device: &wgpu::Device, layout: &wgpu::PipelineLayout, shader: &wgpu::ShaderModule, variant: usize) -> wgpu::RenderPipeline {
    main_pipeline(device, layout, shader, variant & 1 != 0, variant & 2 != 0, variant & 4 != 0, false)
}

/// The numbers of the instances a view sees, as the card holds them.
struct SeenOnCard {
    numbers: wgpu::Buffer,
    /// How many numbers there is room for.
    room: usize,
    /// The instances and the numbers bound together for the mesh shaders, with the
    /// generation of the instance buffer it was made for.
    bound: Option<(u64, wgpu::BindGroup)>,
}

/// A surface shader an entity named, and the pipelines that draw with it.
#[derive(Default)]
struct SurfacePipelines {
    /// None until it is made, and where the shader could not be built: such a surface is
    /// drawn the standard way.
    module: Option<wgpu::ShaderModule>,
    /// By `BatchKey::variant`, made when something in the scene is first drawn so.
    pipelines: [Option<wgpu::RenderPipeline>; 8],
    tried: bool,
}

/// Works something out for each of these, as many at once as there are cores.
fn side_by_side<T: Sync, R: Send>(all: &[T], work: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get()).min(all.len());
    if cores < 2 {
        return all.iter().map(work).collect();
    }
    let next = AtomicUsize::new(0);
    let done = Mutex::new(Vec::with_capacity(all.len()));
    std::thread::scope(|scope| {
        for _ in 0..cores {
            scope.spawn(|| {
                while let Some((at, one)) = Some(next.fetch_add(1, Ordering::Relaxed)).and_then(|at| Some((at, all.get(at)?))) {
                    let made = work(one);
                    done.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).push((at, made));
                }
            });
        }
    });
    let mut done = done.into_inner().unwrap_or_else(|poisoned| poisoned.into_inner());
    done.sort_by_key(|(at, _)| *at);
    done.into_iter().map(|(_, made)| made).collect()
}

/// Makes something on the card, with its mistakes collected, where wgpu would otherwise stop
/// the program at the first. They are collected for the thread that makes it alone.
fn without_errors<T>(device: &wgpu::Device, make: impl FnOnce() -> T) -> Result<T, String> {
    let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let made = make();
    match pollster::block_on(scope.pop()) {
        Some(error) => Err(error.to_string()),
        None => Ok(made),
    }
}

/// Draws every `Mesh3d` with one instanced draw call per mesh and material.
pub struct MeshRenderer {
    /// Indexed by `BatchKey::variant`: bit 0 alpha-tested, bit 1 double-sided, bit 2 decal.
    pipelines: [wgpu::RenderPipeline; 8],
    /// What the main pass's pipelines are laid out as, kept for those made later.
    layout: wgpu::PipelineLayout,
    /// The surface shaders entities have named, in the order they were first met: a batch
    /// knows one by its place here, counted from one. Named while the frame is gathered,
    /// which only reads the renderer.
    surface_names: Mutex<Vec<String>>,
    /// The pipelines made for each of those, where its shader could be built.
    surfaces: Vec<SurfacePipelines>,
    /// Draws triangles as their edges, where the graphics card can.
    wire: Option<wgpu::RenderPipeline>,
    /// Whether to draw with `wire` this frame.
    pub(crate) wireframe: bool,
    shadow_opaque: wgpu::RenderPipeline,
    shadow_masked: wgpu::RenderPipeline,
    material_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    defaults: [wgpu::TextureView; 4],
    images: HashMap<u32, wgpu::TextureView>,
    /// The pictures that are drawn with their pixels sharp, and the sampler that does it.
    pixelated: std::collections::HashSet<u32>,
    sharp: wgpu::Sampler,
    materials: HashMap<TextureSet, wgpu::BindGroup>,
    /// Every instance there is, kept from frame to frame, and its copy on the card.
    pub(crate) scene: Instances,
    /// What the mesh shaders read instances through: the instances, and the numbers of those
    /// the view being drawn sees.
    scene_layout: wgpu::BindGroupLayout,
    /// Those numbers on the card.
    seen: Option<SeenOnCard>,
    meshes: HashMap<u32, GpuMesh>,
    /// Where meshes drawn as they are share buffers.
    pool: MeshPool,
    /// Where the processor decides what is seen and the card can begin an indirect draw's
    /// instances anywhere: every batch's draw written out for the frame, so that a run of
    /// batches drawn the same way is one command. `MIRA_MULTIDRAW=0` draws them one by one.
    many_at_once: bool,
    draw_args: Option<wgpu::Buffer>,
    /// Meshes that keep buffers of their own: those posed by skinning, which writes them.
    own: HashSet<u32>,
    batches: Vec<Batch>,
    /// For each shadow cascade, what casts into it.
    shadow_batches: Vec<Vec<Batch>>,
    /// The cascade being drawn, said by the shadow pass before each one's draws.
    cascade: AtomicUsize,
    /// Decides on the card what each view sees, where the card can: see `cull.rs`. Then
    /// the two lists above are empty, and every batch is drawn with a draw the card filled
    /// in: the batches in the order they are drawn, each with its number, and how many
    /// cascades there are draws for.
    culler: Option<Culler>,
    drawn: Vec<(BatchKey, u32)>,
    cascades: usize,
    light_maps: usize,
    /// Dense meshes, drawn as clusters the card picks for each view.
    pub(crate) dense: Dense,
}

impl MeshRenderer {
    pub fn new(gpu: &Gpu, view: &ViewBinding, shadows: &ShadowMaps) -> Self {
        let device = &gpu.device;
        let shader = gpu.shader(crate::shader!("mesh.wgsl"));
        let shadow_shader = crate::shader!("mesh_shadow.wgsl").module(device);

        let texture_entry = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                multisampled: false,
                view_dimension: wgpu::TextureViewDimension::D2,
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
            },
            count: None,
        };
        let material_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("material layout"),
            entries: &[
                texture_entry(0),
                texture_entry(1),
                texture_entry(2),
                texture_entry(4),
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });

        let storage = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::VERTEX,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Storage { read_only: true },
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let scene_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("instances layout"),
            entries: &[storage(0), storage(1), storage(2)],
        });

        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("mesh pipeline layout"),
            bind_group_layouts: &[Some(&view.layout), Some(&material_layout), Some(&scene_layout)],
            immediate_size: 0,
        });
        let pipelines = main_pipelines(device, &layout, &shader);
        let wire = device
            .features()
            .contains(wgpu::Features::POLYGON_MODE_LINE)
            .then(|| main_pipeline(device, &layout, &shader, false, true, false, true));

        let shadow_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("mesh shadow layout"),
            bind_group_layouts: &[Some(&shadows.layout), Some(&material_layout), Some(&scene_layout)],
            immediate_size: 0,
        });
        let shadow_pipeline = |masked: bool| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("mesh shadow pipeline"),
                layout: Some(&shadow_layout),
                vertex: wgpu::VertexState {
                    module: &shadow_shader,
                    entry_point: Some("vs_main"),
                    buffers: &[Some(Vertex::layout())],
                    compilation_options: Default::default(),
                },
                fragment: masked.then(|| wgpu::FragmentState {
                    module: &shadow_shader,
                    entry_point: Some("fs_mask"),
                    targets: &[],
                    compilation_options: Default::default(),
                }),
                // Both faces cast, so thin and open geometry still blocks the sun.
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: Some(shadow_depth_state()),
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("material sampler"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            anisotropy_clamp: 16,
            ..Default::default()
        });
        // For pixel art: the nearest pixel where a picture is shown larger than it is, and
        // smoothed as any other where it is shown smaller.
        let sharp = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("pixelated material sampler"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Nearest,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        let solid = |rgba, srgb| Image::solid(rgba, srgb).upload(device, &gpu.queue);
        let defaults = [
            solid([255, 255, 255, 255], true),
            solid([128, 128, 255, 255], false),
            solid([255, 255, 255, 255], false),
            solid([0, 0, 0, 255], false),
        ];

        Self {
            pipelines,
            layout,
            surface_names: Mutex::default(),
            surfaces: Vec::new(),
            wire,
            wireframe: false,
            shadow_opaque: shadow_pipeline(false),
            shadow_masked: shadow_pipeline(true),
            material_layout,
            sampler,
            defaults,
            images: HashMap::new(),
            pixelated: Default::default(),
            sharp,
            materials: HashMap::new(),
            scene: Instances::default(),
            scene_layout,
            seen: None,
            meshes: HashMap::new(),
            pool: MeshPool::new(gpu),
            many_at_once: gpu.device.features().contains(wgpu::Features::INDIRECT_FIRST_INSTANCE) && std::env::var("MIRA_MULTIDRAW").as_deref() != Ok("0"),
            draw_args: None,
            own: HashSet::new(),
            batches: Vec::new(),
            shadow_batches: Vec::new(),
            culler: cull::supported(gpu).then(|| Culler::new(gpu)),
            drawn: Vec::new(),
            cascades: 0,
            light_maps: 0,
            cascade: AtomicUsize::new(0),
            dense: Dense::new(gpu),
        }
    }

    /// Takes the pipelines of a renderer freshly built from the current shaders, keeping
    /// this one's meshes, textures and materials.
    pub(crate) fn adopt_pipelines(&mut self, fresh: Self) {
        self.pipelines = fresh.pipelines;
        self.layout = fresh.layout;
        // Its layout is the one the new pipelines were made with, so what is bound to it is
        // bound again.
        self.scene_layout = fresh.scene_layout;
        if let Some(seen) = &mut self.seen {
            seen.bound = None;
        }
        // The surface shaders are built again from what they now say, when next drawn.
        self.surfaces.clear();
        self.wire = fresh.wire;
        self.shadow_opaque = fresh.shadow_opaque;
        self.shadow_masked = fresh.shadow_masked;
    }

    /// Has these meshes, and only these, keep buffers of their own from now on: those that
    /// skinning writes into. One that was in the pool is moved out of it.
    pub(crate) fn keep_own(&mut self, gpu: &Gpu, meshes: &Assets<Mesh>, own: impl Iterator<Item = u32>) {
        self.own.clear();
        self.own.extend(own);
        for &id in &self.own {
            let (Some(on_card), Some(mesh)) = (self.meshes.get_mut(&id), meshes.get_by_id(id)) else { continue };
            self.dense.forget(id);
            if let OnCard::Pooled(place) = on_card.on_card {
                let (vertices, indices) = own_buffers(gpu, &mesh.vertices, &mesh.indices);
                on_card.on_card = OnCard::Own { vertices, indices, index_count: mesh.indices.len() as u32 };
                self.pool.give(place);
            }
        }
    }

    /// Uploads meshes that were added or modified, and frees removed ones.
    pub fn sync_meshes(&mut self, gpu: &Gpu, meshes: &mut Assets<Mesh>) {
        let (modified, removed) = meshes.take_changes();
        for id in removed {
            self.forget_mesh(id);
        }
        for id in modified {
            let Some(mesh) = meshes.get_by_id(id) else {
                continue;
            };
            // A mesh changed in place (water's, made anew each frame, say) may have grown: what
            // is drawn with it is sized again, or it would be culled by its old size.
            if self.meshes.contains_key(&id) {
                self.scene.remeshed(id);
            }
            if mesh.indices.is_empty() {
                self.forget_mesh(id);
                continue;
            }
            let on_card = match self.meshes.get(&id).map(|known| &known.on_card) {
                // Written again where it is, where it still fits there.
                Some(OnCard::Pooled(place)) if !self.own.contains(&id) => match self.pool.rewrite(gpu, *place, &mesh.vertices, &mesh.indices) {
                    Some(place) => OnCard::Pooled(place),
                    None => {
                        self.pool.give(*place);
                        self.pool.put(gpu, &mesh.vertices, &mesh.indices).map_or_else(|| own(gpu, mesh), OnCard::Pooled)
                    }
                },
                _ => {
                    self.forget_mesh(id);
                    if self.own.contains(&id) {
                        own(gpu, mesh)
                    } else {
                        self.pool.put(gpu, &mesh.vertices, &mesh.indices).map_or_else(|| own(gpu, mesh), OnCard::Pooled)
                    }
                }
            };
            let (mut lo, mut hi) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
            for v in &mesh.vertices {
                lo = lo.min(Vec3::from(v.position));
                hi = hi.max(Vec3::from(v.position));
            }
            let center = (lo + hi) * 0.5;
            let radius = mesh
                .vertices
                .iter()
                .map(|v| Vec3::from(v.position).distance(center))
                .fold(0.0, f32::max);
            self.meshes.insert(id, GpuMesh { center, radius, on_card });
            // After it is placed, which forgets what was known of it before.
            self.dense.changed(id, mesh, self.own.contains(&id));
        }

        fn own(gpu: &Gpu, mesh: &Mesh) -> OnCard {
            let (vertices, indices) = own_buffers(gpu, &mesh.vertices, &mesh.indices);
            OnCard::Own { vertices, indices, index_count: mesh.indices.len() as u32 }
        }
    }

    /// Lets go of a mesh on the card, giving back its room in the pool.
    fn forget_mesh(&mut self, id: u32) {
        self.dense.forget(id);
        if let Some(GpuMesh { on_card: OnCard::Pooled(place), .. }) = self.meshes.remove(&id) {
            self.pool.give(place);
        }
    }

    /// Uploads new images. Material bind groups that used a changed image are rebuilt.
    pub fn sync_images(&mut self, gpu: &Gpu, images: &mut Assets<Image>) {
        let (modified, removed) = images.take_changes();
        if modified.is_empty() && removed.is_empty() {
            return;
        }
        for id in &removed {
            self.images.remove(id);
            self.pixelated.remove(id);
        }
        // Mip chains take a while for big textures; make them on every core at once.
        let largest = gpu.device.limits().max_texture_dimension_2d;
        let arrived: Vec<(u32, &Image)> = modified
            .iter()
            .filter_map(|id| images.get_by_id(*id).map(|image| (*id, image)))
            .filter(|(id, image)| {
                // A picture larger than this card takes would stop the program at upload;
                // it is left out, and what uses it is drawn as if it had none.
                let fits = image.width <= largest && image.height <= largest;
                if !fits {
                    log::error!(
                        "picture {id} is {}x{}, larger than this graphics card takes ({largest}); it is left out",
                        image.width, image.height
                    );
                }
                fits
            })
            .collect();
        for (id, image) in &arrived {
            if image.pixelated {
                self.pixelated.insert(*id);
            } else {
                self.pixelated.remove(id);
            }
        }
        // What was processed ahead of time goes up as it is.
        for (id, image) in &arrived {
            if let Some(processed) = &image.processed {
                self.images.insert(*id, processed.upload(&gpu.device, &gpu.queue));
            }
        }
        let pending: Vec<(u32, &Image)> = arrived.into_iter().filter(|(_, image)| image.processed.is_none()).collect();
        let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
        let chains: Vec<Vec<(u32, u32, Vec<u8>)>> = std::thread::scope(|s| {
            let chunk = pending.len().div_ceil(threads).max(1);
            let jobs: Vec<_> = pending
                .chunks(chunk)
                .map(|part| s.spawn(move || part.iter().map(|(_, image)| image.mip_chain()).collect::<Vec<_>>()))
                .collect();
            jobs.into_iter().flat_map(|j| j.join().expect("mip generation panicked")).collect()
        });
        // Send the uploads in batches of their own, so no one submission keeps the GPU busy for
        // long (Windows resets a GPU that is unresponsive for two seconds).
        let mut batch = 0usize;
        for ((id, image), levels) in pending.iter().zip(&chains) {
            self.images.insert(*id, image.upload_levels(&gpu.device, &gpu.queue, levels));
            batch += levels.iter().map(|(_, _, data)| data.len()).sum::<usize>();
            if batch > 128 << 20 {
                gpu.queue.submit([]);
                batch = 0;
            }
        }
        gpu.queue.submit([]);
        let changed = |t: &TextureSet| {
            [t.base_color, t.normal, t.metallic_roughness, t.height]
                .iter()
                .any(|id| modified.contains(id) || removed.contains(id))
        };
        self.materials.retain(|set, _| !changed(set));
    }

    fn material(&mut self, gpu: &Gpu, set: TextureSet) {
        if self.materials.contains_key(&set) {
            return;
        }
        let pick = |id: u32, slot: usize| {
            self.images.get(&id).unwrap_or(&self.defaults[slot])
        };
        let bind_group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("material"),
            layout: &self.material_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(pick(set.base_color, 0)),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(pick(set.normal, 1)),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(pick(set.metallic_roughness, 2)),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(pick(set.height, 3)),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    // A material whose colour is pixel art is drawn sharp throughout.
                    resource: wgpu::BindingResource::Sampler(if self.pixelated.contains(&set.base_color) { &self.sharp } else { &self.sampler }),
                },
            ],
        });
        self.materials.insert(set, bind_group);
    }

    /// How a batch knows the surface shader of this name: its place among those named so
    /// far, counted from one. Its pipelines are made when it is first drawn.
    pub(crate) fn surface(&self, name: &str) -> u16 {
        let mut names = self.surface_names.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let at = names.iter().position(|known| known == name).unwrap_or_else(|| {
            names.push(name.to_owned());
            names.len() - 1
        });
        at as u16 + 1
    }

    /// Makes the pipelines that surface shaders are drawn with, as things that want them come
    /// into the scene. The mesh shader is put together with the surface's module taken in, and
    /// `SURFACE` defined so that it is asked. A shader that is not there, or will not compile,
    /// is said once and its surfaces are drawn the standard way.
    ///
    /// Each takes the card's own compiler a while, so only those wanted are made, and as many
    /// at once as there are cores.
    fn build_surfaces(&mut self, gpu: &Gpu) {
        let names = self.surface_names.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clone();
        self.surfaces.resize_with(names.len().max(self.surfaces.len()), Default::default);
        let new: Vec<usize> = (0..names.len()).filter(|&at| !self.surfaces[at].tried).collect();
        let modules = side_by_side(&new, |&at| {
            let name = &names[at];
            let source = format!("{}\n#import {name}\n", crate::shader!("mesh.wgsl").source());
            let whole = gpu.compose_with(&source, &["SURFACE"]).map_err(|mistake| mistake.to_string())?;
            without_errors(&gpu.device, || {
                gpu.device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some(name), source: wgpu::ShaderSource::Wgsl(whole.into()) })
            })
        });
        for (at, module) in new.into_iter().zip(modules) {
            self.surfaces[at].tried = true;
            match module {
                Ok(module) => self.surfaces[at].module = Some(module),
                Err(mistake) => log::error!("the surface shader `{}` is drawn the standard way: {mistake}", names[at]),
            }
        }
        // What is in the scene and has no pipeline yet.
        let mut wanted: Vec<(usize, usize)> = self
            .scene
            .batches()
            .filter_map(|(key, ..)| Some(((key.surface as usize).checked_sub(1)?, key.variant as usize)))
            .filter(|&(at, variant)| self.surfaces.get(at).is_some_and(|surface| surface.module.is_some() && surface.pipelines[variant].is_none()))
            .collect();
        wanted.sort_unstable();
        wanted.dedup();
        let (count, since) = (wanted.len(), std::time::Instant::now());
        let made = side_by_side(&wanted, |&(at, variant)| {
            let module = self.surfaces[at].module.as_ref().expect("asked for only where there is one");
            without_errors(&gpu.device, || variant_pipeline(&gpu.device, &self.layout, module, variant))
        });
        for ((at, variant), pipeline) in wanted.into_iter().zip(made) {
            match pipeline {
                Ok(pipeline) => self.surfaces[at].pipelines[variant] = Some(pipeline),
                Err(mistake) if self.surfaces[at].module.take().is_some() => log::error!("the surface shader `{}` is drawn the standard way:\n{mistake}", names[at]),
                Err(_) => {}
            }
        }
        if count > 0 {
            log::info!("{count} surface pipelines made in {:.1?}", since.elapsed());
        }
    }

    /// How many instances are kept on the card: one for each mesh an entity draws, and one
    /// for each of its levels of detail.
    pub fn instance_count(&self) -> usize {
        self.scene.len()
    }

    /// Makes a mesh's bounding sphere large enough to hold another, and a little more, so that
    /// one that grows a hair each frame is not measured again each time.
    pub(crate) fn hold(&mut self, mesh: u32, middle: Vec3, radius: f32) {
        let Some(on_card) = self.meshes.get_mut(&mesh) else { return };
        let away = middle.distance(on_card.center);
        if away + radius <= on_card.radius {
            return;
        }
        on_card.radius = (away + radius) * 1.15;
        self.scene.remeshed(mesh);
    }

    /// The bounding sphere of an uploaded mesh, in mesh space.
    pub fn bounds(&self, mesh: u32) -> Option<(Vec3, f32)> {
        self.meshes.get(&mesh).map(|m| (m.center, m.radius))
    }

    /// Decides what the view sees and readies its draws: the instances that changed are
    /// sent to the card, and then only the numbers of those in view, by batch, for the view
    /// and for the shadow cascades.
    pub(crate) fn prepare_draws(&mut self, gpu: &Gpu, frame: &mut RenderFrame, from: &Viewpoint) {
        self.build_surfaces(gpu);
        let meshes = &self.meshes;
        let on_card = self.culler.is_some();
        if on_card {
            self.scene.size(|mesh| meshes.get(&mesh).map(|m| (m.center, m.radius)));
        }
        self.scene.upload(gpu);
        // Where the card decides what is seen, it is given room to list it; otherwise it is
        // decided here and the list sent.
        let seen = if on_card {
            self.drawn = self.scene.batches().map(|(key, number, _)| (key, number)).collect();
            self.cascades = from.cascades.len();
            self.light_maps = from.lights.len();
            frame.moved = if from.blended { self.scene.moved_near(from.camera) } else { Vec::new() };
            None
        } else {
            let seen = self.scene.seen(from, |mesh| meshes.get(&mesh).map(|m| (m.center, m.radius)));
            let batch = |(key, instances): &(BatchKey, Range<u32>)| Batch { key: *key, instances: instances.clone(), arg: 0 };
            self.batches = seen.batches.iter().map(batch).collect();
            self.shadow_batches = seen.shadow_batches.iter().map(|cascade| cascade.iter().map(batch).collect()).collect();
            frame.moved = seen.moved;
            Some(seen.numbers)
        };
        // Drawn in an order that keeps a pipeline's draws together, and within them those of
        // one page of the pool and then of one material, so that each is set as seldom as it
        // can be. What is seen of each batch stays with it, so the order is free to change.
        let order = |key: &BatchKey| {
            let page = match meshes.get(&key.mesh).map(|m| &m.on_card) {
                Some(OnCard::Pooled(place)) => place.page,
                _ => u32::MAX,
            };
            (key.variant, key.surface, page, key.textures)
        };
        self.batches.sort_by_key(|batch| order(&batch.key));
        for cascade in &mut self.shadow_batches {
            cascade.sort_by_key(|batch| order(&batch.key));
        }
        self.drawn.sort_by_key(|(key, _)| order(key));
        let sets: Vec<_> = self.batches.iter().chain(self.shadow_batches.iter().flatten()).map(|b| b.key.textures).chain(self.drawn.iter().map(|(key, _)| key.textures)).collect();
        for set in sets {
            self.material(gpu, set);
        }
        if !on_card && self.many_at_once {
            self.write_draw_args(gpu);
        }
        // Cluster meshes' instances, for the card to pick from in each view.
        let (meshes, materials) = (&self.meshes, &self.materials);
        let base = |mesh: u32| match &meshes.get(&mesh)?.on_card {
            OnCard::Pooled(place) => Some(place.first_vertex as i32),
            OnCard::Own { .. } => None,
        };
        self.dense.prepare(gpu, &self.scene, from, frame.scene_size, base, |key| materials.contains_key(&key.textures));
        self.dense.bind_instances(gpu, &self.scene_layout, &self.scene);

        let listed = seen.as_ref().map_or_else(|| Culler::listed(&self.scene, from), Vec::len);
        if self.seen.as_ref().is_none_or(|on_card| listed > on_card.room) {
            let room = listed.next_power_of_two().max(256);
            let numbers = gpu.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("instances in view"),
                size: (room * std::mem::size_of::<u32>()) as u64,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            self.seen = Some(SeenOnCard { numbers, room, bound: None });
        }
        let SeenOnCard { numbers, bound, .. } = self.seen.as_mut().unwrap();
        match (&seen, &mut self.culler) {
            (Some(seen), _) => gpu.queue.write_buffer(numbers, 0, bytemuck::cast_slice(seen)),
            (None, Some(culler)) => {
                let meshes = &self.meshes;
                let runs = |mesh: u32| {
                    Some(match &meshes.get(&mesh)?.on_card {
                        OnCard::Own { index_count, .. } => (0..*index_count, 0),
                        OnCard::Pooled(place) => (place.first_index..place.first_index + place.index_count, place.first_vertex as i32),
                    })
                };
                culler.prepare(gpu, &self.scene, from, numbers, runs);
            }
            (None, None) => unreachable!("what is seen is decided here or on the card"),
        }
        // Bound again whenever either buffer is another one.
        if bound.as_ref().is_none_or(|(generation, _)| *generation != self.scene.generation) {
            let group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("instances"),
                layout: &self.scene_layout,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: self.scene.buffer().as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 1, resource: numbers.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 2, resource: self.scene.looks().as_entire_binding() },
                ],
            });
            *bound = Some((self.scene.generation, group));
        }
    }

    /// How many dense meshes have their clusters and are drawn as clusters.
    pub fn clusters_ready(&self) -> usize {
        self.dense.counts().1
    }

    /// What the picture's view drew of dense meshes in the frame just drawn, as the card
    /// wrote it. It waits for the card, so it is for a tool or a test, not every frame.
    pub fn clusters_drawn(&self, gpu: &Gpu) -> ClustersDrawn {
        let (instances, meshes) = self.dense.counts();
        let sum = |draws: Vec<GpuDraw>| draws.iter().map(|d| d.index_count as u64 / 3).sum::<u64>();
        let (early, late) = match self.dense.read_early_draws(gpu) {
            Some(early) => (sum(early), sum(self.dense.read_draws(gpu, 0))),
            None => (sum(self.dense.read_draws(gpu, 0)), 0),
        };
        ClustersDrawn { instances, meshes, triangles: early + late, late }
    }

    /// Whether the card decides what each view sees, which the shadows of lights with a
    /// place need.
    pub(crate) fn decides_on_card(&self) -> bool {
        self.culler.is_some()
    }

    /// Records the pass in which the card decides what each view sees, where it does.
    pub(crate) fn cull(&self, encoder: &mut wgpu::CommandEncoder) {
        if let Some(culler) = &self.culler {
            culler.run(encoder);
        }
        self.dense.record(encoder);
    }

    pub fn draw(&self, pass: &mut wgpu::RenderPass<'_>) {
        match (&self.wire, self.wireframe) {
            (Some(wire), true) => self.draw_with(pass, 0, &self.batches, |_| wire),
            _ => self.draw_with(pass, 0, &self.batches, |key| self.main_pipeline(key)),
        }
    }

    /// Draws, over the picture, the clusters of dense meshes that last frame's depth hid and
    /// this frame's does not: the late phase's, after the main pass.
    pub(crate) fn draw_late(&self, pass: &mut wgpu::RenderPass<'_>) {
        match (&self.wire, self.wireframe) {
            (Some(wire), true) => self.draw_dense(pass, 0, &|_| wire),
            _ => self.draw_dense(pass, 0, &|key| self.main_pipeline(key)),
        }
    }

    /// The main pass's pipeline for a batch: its surface shader's, where it has one that
    /// could be built, or the standard one of its variant.
    fn main_pipeline(&self, key: &BatchKey) -> &wgpu::RenderPipeline {
        let own = key.surface.checked_sub(1).and_then(|at| self.surfaces.get(at as usize));
        own.and_then(|surface| surface.pipelines[key.variant as usize].as_ref()).unwrap_or(&self.pipelines[key.variant as usize])
    }

    /// What drawing a mesh takes, once it is on the card.
    pub(crate) fn mesh_draw(&self, mesh: u32) -> Option<MeshDraw<'_>> {
        Some(match &self.meshes.get(&mesh)?.on_card {
            OnCard::Own { vertices, indices, index_count } => MeshDraw { vertices, indices, base_vertex: 0, index_range: 0..*index_count },
            OnCard::Pooled(place) => {
                let page = self.pool.page(place.page);
                MeshDraw { vertices: &page.vertices, indices: &page.indices, base_vertex: place.first_vertex as i32, index_range: place.first_index..place.first_index + place.index_count }
            }
        })
    }

    /// The vertex buffer of a mesh that has its own: one skinning writes into, which
    /// [`keep_own`](Self::keep_own) was told of.
    pub(crate) fn vertex_buffer(&self, mesh: u32) -> Option<&wgpu::Buffer> {
        match &self.meshes.get(&mesh)?.on_card {
            OnCard::Own { vertices, .. } => Some(vertices),
            OnCard::Pooled(_) => None,
        }
    }

    /// The index buffer of a mesh that has its own.
    pub(crate) fn index_buffer(&self, mesh: u32) -> Option<&wgpu::Buffer> {
        match &self.meshes.get(&mesh)?.on_card {
            OnCard::Own { indices, .. } => Some(indices),
            OnCard::Pooled(_) => None,
        }
    }

    /// Has an image show a picture that is on the card already, in place of its own.
    pub(crate) fn show(&mut self, image: u32, picture: wgpu::TextureView) {
        self.images.insert(image, picture);
        self.materials.retain(|set, _| ![set.base_color, set.normal, set.metallic_roughness, set.height].contains(&image));
    }

    /// The uploaded texture for an image.
    pub(crate) fn image_view(&self, image: u32) -> Option<&wgpu::TextureView> {
        self.images.get(&image)
    }

    /// Writes out every batch's draw, the view's and then each cascade's, each where its
    /// batch says. One whose mesh or material is not on the card yet draws nothing.
    fn write_draw_args(&mut self, gpu: &Gpu) {
        let mut args: Vec<[u32; 5]> = Vec::with_capacity(self.batches.len() + self.shadow_batches.iter().map(Vec::len).sum::<usize>());
        for batch in self.batches.iter_mut().chain(self.shadow_batches.iter_mut().flatten()) {
            batch.arg = args.len() as u32;
            let drawn = self.materials.contains_key(&batch.key.textures).then(|| self.meshes.get(&batch.key.mesh)).flatten();
            args.push(match drawn.map(|mesh| &mesh.on_card) {
                Some(OnCard::Pooled(place)) => [place.index_count, batch.instances.len() as u32, place.first_index, place.first_vertex, batch.instances.start],
                Some(OnCard::Own { index_count, .. }) => [*index_count, batch.instances.len() as u32, 0, 0, batch.instances.start],
                None => [0; 5],
            });
        }
        if args.is_empty() {
            return;
        }
        let bytes = args.len() as u64 * DRAW_ARGS;
        if self.draw_args.as_ref().is_none_or(|buffer| buffer.size() < bytes) {
            self.draw_args = Some(gpu.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("draws drawn many at once"),
                size: bytes.next_power_of_two(),
                usage: wgpu::BufferUsages::INDIRECT | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }));
        }
        gpu.queue.write_buffer(self.draw_args.as_ref().expect("made above"), 0, bytemuck::cast_slice(&args));
    }

    /// Says which shadow cascade the draws that follow are for.
    pub(crate) fn begin_cascade(&self, cascade: usize) {
        self.cascade.store(cascade, Ordering::Relaxed);
    }

    /// Draws what casts a shadow into the cascade being drawn.
    pub fn draw_shadows(&self, pass: &mut wgpu::RenderPass<'_>) {
        let cascade = self.cascade.load(Ordering::Relaxed);
        let batches = match self.shadow_batches.get(cascade) {
            Some(batches) => batches.as_slice(),
            // Where the card decided what is seen: a cascade there are draws for, or, after
            // the cascades, a light's shadow map.
            None if self.culler.is_some() && (cascade < self.cascades.min(cull::LIGHTS - 1) || (cull::LIGHTS - 1..cull::LIGHTS - 1 + self.light_maps).contains(&cascade)) => &[],
            None => return,
        };
        self.draw_with(pass, 1 + cascade, batches, |key| {
            if key.masked() {
                &self.shadow_masked
            } else {
                &self.shadow_opaque
            }
        });
    }

    fn draw_with<'a>(
        &'a self,
        pass: &mut wgpu::RenderPass<'_>,
        view: usize,
        batches: &[Batch],
        pipeline: impl Fn(&BatchKey) -> &'a wgpu::RenderPipeline,
    ) {
        self.draw_batches(pass, view, batches, &pipeline);
        self.draw_dense(pass, view, &pipeline);
    }

    /// Draws the cluster meshes the card picked clusters of for the view: each batch's
    /// instances with one command, their triangles from the packed indices.
    fn draw_dense<'a>(&'a self, pass: &mut wgpu::RenderPass<'_>, view: usize, pipeline: &impl Fn(&BatchKey) -> &'a wgpu::RenderPipeline) {
        let Some(drawn) = self.dense.drawn(view) else { return };
        pass.set_bind_group(2, drawn.instances, &[]);
        pass.set_index_buffer(drawn.packed.slice(..), wgpu::IndexFormat::Uint32);
        let mut vertices: Option<*const wgpu::Buffer> = None;
        for (key, run) in drawn.runs {
            let (Some(mesh), Some(material)) = (self.mesh_draw(key.mesh), self.materials.get(&key.textures)) else { continue };
            pass.set_pipeline(pipeline(key));
            pass.set_bind_group(1, material, &[]);
            if vertices != Some(mesh.vertices as *const _) {
                pass.set_vertex_buffer(0, mesh.vertices.slice(..));
                vertices = Some(mesh.vertices as *const _);
            }
            pass.multi_draw_indexed_indirect(drawn.draws, run.start as u64 * DRAW_ARGS, run.end - run.start);
        }
    }

    /// Draws the batches of meshes drawn whole: every mesh but those drawn as clusters here.
    fn draw_batches<'a>(
        &'a self,
        pass: &mut wgpu::RenderPass<'_>,
        view: usize,
        batches: &[Batch],
        pipeline: &impl Fn(&BatchKey) -> &'a wgpu::RenderPipeline,
    ) {
        if batches.is_empty() && self.drawn.is_empty() {
            return;
        }
        let whole = |key: &BatchKey| !self.dense.draws(key.mesh, view);
        let Some((_, instances)) = self.seen.as_ref().and_then(|seen| seen.bound.as_ref()) else {
            return;
        };
        pass.set_bind_group(2, instances, &[]);
        // Each command is set only when it differs from the last draw's: meshes in one page of
        // the pool share their buffers, and batches of one pipeline and one material follow
        // each other.
        let mut current: Option<*const wgpu::RenderPipeline> = None;
        let mut textures: Option<*const wgpu::BindGroup> = None;
        let mut buffers = None;
        let mut set = |pass: &mut wgpu::RenderPass<'_>, key: &BatchKey| -> Option<MeshDraw<'a>> {
            let (Some(mesh), Some(material)) = (self.mesh_draw(key.mesh), self.materials.get(&key.textures)) else { return None };
            let p = pipeline(key);
            if current != Some(p as *const _) {
                pass.set_pipeline(p);
                current = Some(p as *const _);
            }
            if textures != Some(material as *const _) {
                pass.set_bind_group(1, material, &[]);
                textures = Some(material as *const _);
            }
            mesh.bind(pass, &mut buffers);
            Some(mesh)
        };
        // Where the card decided what the view sees, every batch is drawn with the draw it
        // filled in, which is of no instances where it saw none. Its draw holds where the
        // mesh's indices and vertices begin.
        if let Some(culler) = &self.culler {
            for (key, number) in self.drawn.iter().filter(|(key, _)| whole(key)) {
                if let Some(mesh) = set(pass, key) {
                    mesh.draw_indirect(pass, &culler.draws, culler.draw(view, *number));
                }
            }
            return;
        }
        // A run of batches drawn the same way, whose draws were written out one after another,
        // is drawn with one command, before anything is set for the batch after it.
        if let Some(args) = self.draw_args.as_ref().filter(|_| self.many_at_once) {
            let mut run: Option<(Range<u32>, DrawState)> = None;
            for batch in batches.iter().filter(|batch| whole(&batch.key)) {
                let (Some(mesh), Some(material)) = (self.mesh_draw(batch.key.mesh), self.materials.get(&batch.key.textures)) else { continue };
                let p = pipeline(&batch.key);
                let state = (p as *const _, material as *const _, mesh.vertices as *const _, mesh.indices as *const _);
                if let Some((going, same)) = &mut run {
                    if *same == state && going.end == batch.arg {
                        going.end += 1;
                        continue;
                    }
                    pass.multi_draw_indexed_indirect(args, going.start as u64 * DRAW_ARGS, going.end - going.start);
                }
                set(pass, &batch.key);
                run = Some((batch.arg..batch.arg + 1, state));
            }
            if let Some((going, _)) = run {
                pass.multi_draw_indexed_indirect(args, going.start as u64 * DRAW_ARGS, going.end - going.start);
            }
            return;
        }
        for batch in batches.iter().filter(|batch| whole(&batch.key)) {
            if let Some(mesh) = set(pass, &batch.key) {
                mesh.draw(pass, batch.instances.clone());
            }
        }
    }
}
