//! Virtual geometry, built ahead of drawing.
//!
//! A mesh with millions of triangles is cut into clusters of at most 128. Neighbouring
//! clusters are taken in groups, simplified to about half their triangles together, and cut
//! again, level after level, until a few clusters cover the whole mesh. What each step lost is
//! kept as an error in the mesh's own units, with a sphere it applies within.
//!
//! A view then needs, from the whole tree, the clusters fine enough for it and no finer: those
//! whose own error looks smaller than a pixel from where the view is, while the simpler
//! version made from them would not. Because a group's clusters were simplified together with
//! their borders to their neighbours left as they were, any set chosen this way joins up with
//! no cracks, however near or far each part of the mesh is.
//!
//! [`ClusterMesh::select`] makes that choice on the processor. The card makes the same one
//! each frame for every instance (in the engine's cluster pass); this one is what it is checked
//! against, and what a test or a tool can use.

mod cache;
pub mod gpu;

pub use cache::{cache_key, BUILDER, CLUSTER_FORMAT};

#[cfg(test)]
mod cache_tests;
#[cfg(test)]
mod gpu_tests;
#[cfg(test)]
mod tests;

/// Marks a cluster that is part of the mesh as it was given, not made by simplifying.
pub const ORIGINAL: u32 = u32::MAX;

/// At most this many triangles in a cluster.
pub const MAX_TRIANGLES: usize = 128;

/// One cluster: a run of triangles in [`ClusterMesh::indices`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cluster {
    /// A sphere around its triangles, in the mesh's own space: for deciding whether a view
    /// sees it.
    pub center: [f32; 3],
    pub radius: f32,
    /// The group it belongs to: when that group's simplified version is good enough, this
    /// cluster is not needed.
    pub group: u32,
    /// The group whose simplifying made it, or [`ORIGINAL`]: when that group's own error is
    /// still too large to see, this cluster is not fine enough and its finer ones are drawn.
    pub refined: u32,
    /// Where its indices begin in [`ClusterMesh::indices`], and how many triangles it has.
    pub first_index: u32,
    pub triangles: u32,
}

/// One group of clusters that were simplified together.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Group {
    /// The sphere the simplified version's error applies within, and that error, in the
    /// mesh's own units. Infinite for the last groups, which were not simplified further.
    pub center: [f32; 3],
    pub radius: f32,
    pub error: f32,
    /// How many simplifications away from the mesh as it was given: 0 for the first groups.
    pub depth: u32,
}

/// Where a view is and how fine it wants things, in the mesh's own space.
#[derive(Clone, Copy, Debug)]
pub struct View {
    pub eye: [f32; 3],
    /// The projection's vertical scale: 1 / tan(half the vertical field of view).
    pub projection: f32,
    /// The picture's height in pixels.
    pub height: f32,
    /// The nearest distance drawn.
    pub near: f32,
    /// The largest error, in pixels, that may be shown.
    pub pixels: f32,
}

impl View {
    /// How many pixels high `group`'s error looks from here: its error over its distance
    /// (from the nearest point of its sphere, and no nearer than the near plane), scaled to
    /// the picture. Measured the same way for every group, so that a coarser group, whose
    /// error is no smaller and whose sphere holds its finer ones', never looks finer.
    pub fn pixels_of(&self, group: &Group) -> f32 {
        let d = [
            group.center[0] - self.eye[0],
            group.center[1] - self.eye[1],
            group.center[2] - self.eye[2],
        ];
        let distance = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt() - group.radius;
        group.error / distance.max(self.near) * self.projection * 0.5 * self.height
    }
}

/// A mesh cut into clusters with the tree of their simpler versions.
#[derive(Clone, Debug, Default)]
pub struct ClusterMesh {
    pub clusters: Vec<Cluster>,
    pub groups: Vec<Group>,
    /// Every cluster's triangles, three indices each, counted in the vertices the mesh was
    /// built from: simplifying keeps some of the mesh's vertices and makes no new ones.
    pub indices: Vec<u32>,
}

impl ClusterMesh {
    /// Builds the clusters and their tree for a mesh of `positions` and triangles `indices`.
    pub fn build(positions: &[[f32; 3]], indices: &[u32]) -> Self {
        let mut mesh = ClusterMesh::default();
        if indices.is_empty() {
            return mesh;
        }
        let bytes: &[u8] = unsafe {
            std::slice::from_raw_parts(positions.as_ptr().cast(), std::mem::size_of_val(positions))
        };
        let vertices =
            meshopt::VertexDataAdapter::new(bytes, 12, 0).expect("positions are three floats each");
        let config = meshopt::clod_default_config(MAX_TRIANGLES);
        meshopt::clod_build(
            config,
            &meshopt::ClodMesh::new(indices, &vertices),
            |group, clusters| {
                let number = mesh.groups.len() as u32;
                let simplified = group.simplified;
                mesh.groups.push(Group {
                    center: simplified.center,
                    radius: simplified.radius,
                    error: simplified.error,
                    depth: group.depth.max(0) as u32,
                });
                for cluster in clusters {
                    mesh.clusters.push(Cluster {
                        center: cluster.bounds.center,
                        radius: cluster.bounds.radius,
                        group: number,
                        refined: if cluster.refined < 0 {
                            ORIGINAL
                        } else {
                            cluster.refined as u32
                        },
                        first_index: mesh.indices.len() as u32,
                        triangles: (cluster.indices.len() / 3) as u32,
                    });
                    mesh.indices.extend_from_slice(cluster.indices);
                }
                number as i32
            },
        );
        mesh
    }

    /// The clusters `view` needs, by their numbers.
    pub fn select(&self, view: &View) -> Vec<u32> {
        let coarse = |group: u32| view.pixels_of(&self.groups[group as usize]) > view.pixels;
        (0..self.clusters.len() as u32)
            .filter(|&c| {
                let cluster = &self.clusters[c as usize];
                coarse(cluster.group) && (cluster.refined == ORIGINAL || !coarse(cluster.refined))
            })
            .collect()
    }

    /// The clusters whose error is at most `error`, in the mesh's own units, from anywhere:
    /// one level of detail for the whole mesh, joined up like any choice [`select`] makes.
    ///
    /// [`select`]: ClusterMesh::select
    pub fn within(&self, error: f32) -> Vec<u32> {
        let coarse = |group: u32| self.groups[group as usize].error > error;
        (0..self.clusters.len() as u32)
            .filter(|&c| {
                let cluster = &self.clusters[c as usize];
                coarse(cluster.group) && (cluster.refined == ORIGINAL || !coarse(cluster.refined))
            })
            .collect()
    }

    /// The finest version of the whole mesh with at most `most` triangles (or the coarsest
    /// there is, if none is that small), as triangles indexing the mesh's own vertices: for
    /// what wants a simple stand-in for a model, such as building lighting's distance fields.
    pub fn coarse(&self, most: usize) -> Vec<u32> {
        // Each cut is set by an error: the cut changes only where a group's error is passed,
        // so the cuts to try are those errors, from finest to coarsest.
        let mut errors: Vec<f32> = self
            .groups
            .iter()
            .map(|g| g.error)
            .filter(|e| e.is_finite())
            .collect();
        errors.push(0.0);
        errors.sort_by(f32::total_cmp);
        errors.dedup();
        let fits = |e: f32| self.triangles(&self.within(e)) <= most;
        let (mut lo, mut hi) = (0, errors.len() - 1);
        if !fits(errors[hi]) {
            lo = hi;
        } else {
            while lo < hi {
                let mid = (lo + hi) / 2;
                if fits(errors[mid]) {
                    hi = mid;
                } else {
                    lo = mid + 1;
                }
            }
        }
        let mut indices = Vec::new();
        for c in self.within(errors[lo]) {
            let cluster = self.clusters[c as usize];
            let start = cluster.first_index as usize;
            indices.extend_from_slice(&self.indices[start..start + cluster.triangles as usize * 3]);
        }
        indices
    }

    /// How many triangles the clusters `chosen` hold between them.
    pub fn triangles(&self, chosen: &[u32]) -> usize {
        chosen
            .iter()
            .map(|&c| self.clusters[c as usize].triangles as usize)
            .sum()
    }
}
