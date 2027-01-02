//! What the card's cluster pass (`clusters.wgsl`) reads, as the processor writes it.

/// The pass's source, for the engine to make its pipelines from: the occlusion test, then the
/// pass itself.
pub const SHADER: &str = concat!(
    include_str!("occlusion.wgsl"),
    include_str!("clusters.wgsl")
);

/// The depth pyramid's passes (see [`DepthPyramid`]).
pub const DEPTH_PYRAMID: &str = include_str!("depth_pyramid.wgsl");

/// `fn occluded(pyramid, occlusion, center, radius) -> bool` and its `Occlusion`, with no
/// bindings of their own: for any pass that tests spheres against a [`DepthPyramid`] to put
/// before its own source.
pub const OCCLUSION: &str = include_str!("occlusion.wgsl");

use bytemuck::{Pod, Zeroable};

use crate::{ClusterMesh, ORIGINAL};

/// Must match `Cluster` in `clusters.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct GpuCluster {
    pub center: [f32; 3],
    pub radius: f32,
    pub group: u32,
    pub refined: u32,
    pub first_index: u32,
    pub triangles: u32,
}

/// Must match `Group` in `clusters.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct GpuGroup {
    pub center: [f32; 3],
    pub radius: f32,
    /// The largest float for the last groups, which the card takes as never simple enough.
    pub error: f32,
    pub depth: u32,
    pub _pad: [u32; 2],
}

/// One instance of a cluster mesh to draw. Must match `Work` in `clusters.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct GpuWork {
    pub model: [[f32; 4]; 4],
    /// The largest of the model's scales.
    pub scale: f32,
    /// Where the instance's mesh begins in the clusters, groups and indices sent to the card,
    /// and how many clusters it has.
    pub first_cluster: u32,
    pub clusters: u32,
    pub first_group: u32,
    pub first_source: u32,
    /// The draw this instance's triangles go to.
    pub draw: u32,
    /// [`CASTS_SHADOW`] where the instance casts a shadow.
    pub flags: u32,
    pub _pad: u32,
}

/// In [`GpuWork::flags`]: the instance is drawn into shadows' views.
pub const CASTS_SHADOW: u32 = 1;

/// The view the pass picks for. Must match `View` in `clusters.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct GpuView {
    /// The frustum's planes, pointing inward: near, left, right, bottom, top.
    pub planes: [[f32; 4]; 5],
    pub eye: [f32; 3],
    /// 1 / tan(half the vertical field of view) × half the picture's height.
    pub pixels_per_unit: f32,
    pub near: f32,
    pub pixels: f32,
    pub works: u32,
    /// How many indices the packed buffer has room for.
    pub room: u32,
    /// The depth pyramid bound with [`ClusterPass::bind_with_pyramid`] and how it was drawn.
    pub occlusion: GpuOcclusion,
    /// 1 to leave out clusters the pyramid hides, 0 to keep them whatever it holds.
    pub occlude: u32,
    /// 1 for a shadow's view, which keeps only what casts a shadow.
    pub shadow: u32,
    /// [`ONCE`], [`EARLY`] or [`LATE`].
    pub phase: u32,
    pub _pad: u32,
}

/// In [`GpuView::phase`]: pick once, what is hidden left out for good.
pub const ONCE: u32 = 0;
/// The early phase of two: what last frame's pyramid hides is set aside, to be tested again
/// against this frame's with [`ClusterPass::record_late`].
pub const EARLY: u32 = 1;
/// The late phase: only what the early phase set aside.
pub const LATE: u32 = 2;

/// What `occluded` needs to know of a depth pyramid. Must match `Occlusion` in
/// `occlusion.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
pub struct GpuOcclusion {
    /// World space to clip space, columns first, as the pyramid's depth was drawn.
    pub view_proj: [[f32; 4]; 4],
    /// The size in pixels of the depth the pyramid was made from.
    pub screen: [f32; 2],
    /// 1 for reversed depth (1 near, 0 at infinity), 0 for ordinary (0 near, 1 far).
    pub reversed: u32,
    pub _pad: u32,
}

/// Which way a depth runs, and so which of two depths is the farther.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Depth {
    /// 1 at the near plane, 0 at infinity: the main camera's. The farther is the smaller.
    Reversed,
    /// 0 at the near plane, 1 at the far one: the shadows'. The farther is the larger.
    Ordinary,
}

/// The size of level 0 of the pyramid of a depth `screen` pixels in size.
pub fn pyramid_size(screen: [u32; 2]) -> [u32; 2] {
    [(screen[0] >> 1).max(1), (screen[1] >> 1).max(1)]
}

/// How many levels the pyramid of a depth `screen` pixels in size has: down to one texel.
pub fn pyramid_levels(screen: [u32; 2]) -> u32 {
    let [w, h] = pyramid_size(screen);
    32 - w.max(h).leading_zeros()
}

/// An indexed indirect draw. Must match `Draw` in `clusters.wgsl`; the processor fills in
/// `base_vertex` and `first_instance`, the card the rest.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct GpuDraw {
    pub index_count: u32,
    pub instance_count: u32,
    pub first_index: u32,
    pub base_vertex: i32,
    pub first_instance: u32,
}

impl ClusterMesh {
    /// The mesh's clusters as the card reads them.
    pub fn gpu_clusters(&self) -> Vec<GpuCluster> {
        self.clusters
            .iter()
            .map(|c| GpuCluster {
                center: c.center,
                radius: c.radius,
                group: c.group,
                refined: c.refined,
                first_index: c.first_index,
                triangles: c.triangles,
            })
            .collect()
    }

    /// The mesh's groups as the card reads them.
    pub fn gpu_groups(&self) -> Vec<GpuGroup> {
        self.groups
            .iter()
            .map(|g| GpuGroup {
                center: g.center,
                radius: g.radius,
                error: if g.error.is_finite() {
                    g.error
                } else {
                    f32::MAX
                },
                depth: g.depth,
                _pad: [0; 2],
            })
            .collect()
    }
}

const _: () = assert!(ORIGINAL == u32::MAX);

#[cfg(feature = "wgpu")]
pub use depth_pyramid::DepthPyramid;
#[cfg(feature = "wgpu")]
pub use pass::{Buffers, ClusterPass, KEPT_HEADER};

#[cfg(feature = "wgpu")]
#[path = "depth_pyramid.rs"]
mod depth_pyramid;

#[cfg(feature = "wgpu")]
mod pass {
    use wgpu::util::DeviceExt;

    use super::*;

    /// The buffers the pass reads and writes, made together so that they fit one another.
    #[derive(Clone)]
    pub struct Buffers {
        pub view: wgpu::Buffer,
        pub clusters: wgpu::Buffer,
        pub groups: wgpu::Buffer,
        pub source: wgpu::Buffer,
        pub work: wgpu::Buffer,
        /// How many clusters were kept, the size `pack` is dispatched with, how many were set
        /// aside to test again, and which (instance, cluster) they were: 32 bytes, then 8 for
        /// each, the kept in the first half and those set aside in the second.
        pub kept: wgpu::Buffer,
        pub counts: wgpu::Buffer,
        /// The size `pack` is dispatched with, copied out of `kept`: a buffer the card reads a
        /// dispatch from may not be bound for writing in the same pass.
        pub pack_size: wgpu::Buffer,
        /// One indexed indirect draw per instance, for `multi_draw_indexed_indirect`.
        pub draws: wgpu::Buffer,
        /// The kept triangles, indices counted from each draw's base vertex.
        pub packed: wgpu::Buffer,
    }

    impl Buffers {
        /// `most_kept` clusters can be kept, and `room` indices packed, in a frame.
        #[allow(clippy::too_many_arguments)]
        pub fn new(
            device: &wgpu::Device,
            view: &GpuView,
            clusters: &[GpuCluster],
            groups: &[GpuGroup],
            source: &[u32],
            work: &[GpuWork],
            draws: &[GpuDraw],
            most_kept: u32,
            room: u32,
        ) -> Self {
            use wgpu::BufferUsages as U;
            let init = |label: &str, bytes: &[u8], usage: U| {
                // A storage binding may not be empty.
                let bytes = if bytes.is_empty() {
                    &[0u8; 16][..]
                } else {
                    bytes
                };
                device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some(label),
                    contents: bytes,
                    usage: usage | U::COPY_DST,
                })
            };
            let empty = |label: &str, size: u64, usage: U| {
                device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some(label),
                    size: size.max(16),
                    usage: usage | U::COPY_DST | U::COPY_SRC,
                    mapped_at_creation: false,
                })
            };
            Buffers {
                view: init("cluster view", bytemuck::bytes_of(view), U::UNIFORM),
                clusters: init("clusters", bytemuck::cast_slice(clusters), U::STORAGE),
                groups: init("cluster groups", bytemuck::cast_slice(groups), U::STORAGE),
                source: init("cluster indices", bytemuck::cast_slice(source), U::STORAGE),
                work: init("cluster work", bytemuck::cast_slice(work), U::STORAGE),
                kept: empty(
                    "clusters kept",
                    KEPT_HEADER + 2 * most_kept.max(1) as u64 * 8,
                    U::STORAGE,
                ),
                pack_size: empty("cluster pack size", 12, U::INDIRECT),
                counts: empty(
                    "cluster triangle counts",
                    draws.len() as u64 * 4,
                    U::STORAGE,
                ),
                draws: init(
                    "cluster draws",
                    bytemuck::cast_slice(draws),
                    U::STORAGE | U::INDIRECT | U::COPY_SRC,
                ),
                packed: empty("clusters packed", room as u64 * 4, U::STORAGE | U::INDEX),
            }
        }
    }

    impl Buffers {
        /// The same buffers with a view of their own: for the late phase, whose view is
        /// another, picking into the same lists and draws after the early phase's are drawn.
        pub fn with_view(&self, device: &wgpu::Device, view: &GpuView) -> Self {
            let view = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("cluster view"),
                contents: bytemuck::bytes_of(view),
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            });
            Buffers {
                view,
                ..self.clone()
            }
        }
    }

    /// The bytes before the list in [`Buffers::kept`].
    pub const KEPT_HEADER: u64 = 32;

    /// The three pipelines of `clusters.wgsl` and how they are bound.
    pub struct ClusterPass {
        pub layout: wgpu::BindGroupLayout,
        /// Bound in place of a depth pyramid when the view does not ask for occlusion.
        no_pyramid: wgpu::TextureView,
        pick: wgpu::ComputePipeline,
        pick_late: wgpu::ComputePipeline,
        lay_out: wgpu::ComputePipeline,
        pack: wgpu::ComputePipeline,
    }

    impl ClusterPass {
        pub fn new(device: &wgpu::Device) -> Self {
            let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("clusters"),
                source: wgpu::ShaderSource::Wgsl(SHADER.into()),
            });
            let entry = |binding: u32, ty: wgpu::BufferBindingType| wgpu::BindGroupLayoutEntry {
                binding,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Buffer {
                    ty,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            };
            let read = wgpu::BufferBindingType::Storage { read_only: true };
            let write = wgpu::BufferBindingType::Storage { read_only: false };
            let mut entries = vec![entry(0, wgpu::BufferBindingType::Uniform)];
            entries.extend((1..=4).map(|b| entry(b, read)));
            entries.extend((5..=8).map(|b| entry(b, write)));
            entries.push(wgpu::BindGroupLayoutEntry {
                binding: 9,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: false },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            });
            let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("clusters"),
                entries: &entries,
            });
            let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("clusters"),
                bind_group_layouts: &[Some(&layout)],
                immediate_size: 0,
            });
            let pipeline = |entry: &str| {
                device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                    label: Some(entry),
                    layout: Some(&pipeline_layout),
                    module: &shader,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    cache: None,
                })
            };
            let no_pyramid = device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some("no depth pyramid"),
                    size: wgpu::Extent3d {
                        width: 1,
                        height: 1,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: DepthPyramid::FORMAT,
                    usage: wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                })
                .create_view(&Default::default());
            ClusterPass {
                no_pyramid,
                pick: pipeline("pick"),
                pick_late: pipeline("pick_late"),
                lay_out: pipeline("lay_out"),
                pack: pipeline("pack"),
                layout,
            }
        }

        /// The pass's bindings with no depth pyramid: for a view whose `occlude` is 0.
        pub fn bind(&self, device: &wgpu::Device, b: &Buffers) -> wgpu::BindGroup {
            self.bind_with_pyramid(device, b, &self.no_pyramid)
        }

        /// The pass's bindings with `pyramid`, a view of every level of a [`DepthPyramid`]'s
        /// texture, which a view whose `occlude` is 1 tests its clusters against.
        pub fn bind_with_pyramid(
            &self,
            device: &wgpu::Device,
            b: &Buffers,
            pyramid: &wgpu::TextureView,
        ) -> wgpu::BindGroup {
            let all = [
                &b.view,
                &b.clusters,
                &b.groups,
                &b.source,
                &b.work,
                &b.kept,
                &b.counts,
                &b.draws,
                &b.packed,
            ];
            let mut entries: Vec<_> = all
                .iter()
                .enumerate()
                .map(|(i, buffer)| wgpu::BindGroupEntry {
                    binding: i as u32,
                    resource: buffer.as_entire_binding(),
                })
                .collect();
            entries.push(wgpu::BindGroupEntry {
                binding: 9,
                resource: wgpu::BindingResource::TextureView(pyramid),
            });
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("clusters"),
                layout: &self.layout,
                entries: &entries,
            })
        }

        /// Clears the counters and picks, lays out and packs, for `works` instances whose
        /// meshes have at most `most_clusters` clusters each.
        pub fn record(
            &self,
            encoder: &mut wgpu::CommandEncoder,
            bind: &wgpu::BindGroup,
            b: &Buffers,
            works: u32,
            most_clusters: u32,
        ) {
            encoder.clear_buffer(&b.kept, 0, Some(4));
            encoder.clear_buffer(&b.kept, 16, Some(4));
            encoder.clear_buffer(&b.counts, 0, None);
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("clusters"),
                timestamp_writes: None,
            });
            pass.set_bind_group(0, bind, &[]);
            if works > 0 && most_clusters > 0 {
                pass.set_pipeline(&self.pick);
                pass.dispatch_workgroups(
                    most_clusters.div_ceil(64),
                    works.min(65535),
                    works.div_ceil(65535),
                );
            }
            pass.set_pipeline(&self.lay_out);
            pass.dispatch_workgroups(1, 1, 1);
            drop(pass);
            encoder.copy_buffer_to_buffer(&b.kept, 4, &b.pack_size, 0, 12);
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("clusters packed"),
                timestamp_writes: None,
            });
            pass.set_bind_group(0, bind, &[]);
            pass.set_pipeline(&self.pack);
            pass.dispatch_workgroups_indirect(&b.pack_size, 0);
        }

        /// The late phase of two: what the early phase set aside (at most `most_retested`) is
        /// tested against this frame's pyramid, and what it shows is laid out and packed into
        /// the same draws, which the early phase's drawing has used already.
        pub fn record_late(
            &self,
            encoder: &mut wgpu::CommandEncoder,
            bind: &wgpu::BindGroup,
            b: &Buffers,
            most_retested: u32,
        ) {
            encoder.clear_buffer(&b.kept, 0, Some(4));
            encoder.clear_buffer(&b.counts, 0, None);
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("clusters late"),
                timestamp_writes: None,
            });
            pass.set_bind_group(0, bind, &[]);
            let groups = most_retested.div_ceil(64).max(1);
            pass.set_pipeline(&self.pick_late);
            pass.dispatch_workgroups(groups.min(65535), groups.div_ceil(65535), 1);
            pass.set_pipeline(&self.lay_out);
            pass.dispatch_workgroups(1, 1, 1);
            drop(pass);
            encoder.copy_buffer_to_buffer(&b.kept, 4, &b.pack_size, 0, 12);
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("clusters late packed"),
                timestamp_writes: None,
            });
            pass.set_bind_group(0, bind, &[]);
            pass.set_pipeline(&self.pack);
            pass.dispatch_workgroups_indirect(&b.pack_size, 0);
        }
    }
}
