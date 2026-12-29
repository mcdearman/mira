//! What the card's cluster pass (`clusters.wgsl`) reads, as the processor writes it.

/// The pass's source, for the engine to make its pipelines from.
pub const SHADER: &str = include_str!("clusters.wgsl");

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
    pub _pad: [u32; 2],
}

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
