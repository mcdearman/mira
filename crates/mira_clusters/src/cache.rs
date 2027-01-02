//! Built clusters kept on disk, so a mesh is cut up and simplified once, not on every launch.
//!
//! Building the clusters of a mesh of five million triangles takes about eleven seconds;
//! reading them back takes a small part of that. So what [`ClusterMesh::build_cached`] builds
//! is written to a folder under a name that is the hash of the mesh's positions and indices
//! and of how the clusters were built. A mesh that changes, or a builder that does, has
//! another name and is built again; one that hasn't is read straight from the file.

use std::{
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

use crate::{Cluster, ClusterMesh, Group, MAX_TRIANGLES, ORIGINAL};

/// Changes whenever the file's layout or the way clusters are built does, so that what an
/// older build wrote is neither misread nor mistaken for what this one would build.
pub const CLUSTER_FORMAT: u32 = 1;

/// What builds the clusters. It is part of every key, because another meshoptimizer may cut
/// and simplify the same mesh differently. A test holds it to the version in the lock file.
pub const BUILDER: &str = "meshopt 0.7.0, clod_default_config";

const MAGIC: &[u8; 8] = b"MIRACLUS";

/// The header: the magic, the format, then how many clusters, groups and indices there are
/// and how many vertices the indices reach into.
const HEADER: usize = MAGIC.len() + 4 + 4 * 4;
/// A cluster is eight numbers of four bytes, a group six.
const CLUSTER_BYTES: usize = 8 * 4;
const GROUP_BYTES: usize = 6 * 4;

/// A name for the clusters of this mesh as this crate builds them: 128 bits of a hash of the
/// positions, the indices and the builder's settings, as hex.
///
/// It is FNV-1a taken over eight bytes at a time, with a turn of the bits after each step so
/// that a change anywhere in a word reaches every bit of the result. Over single bytes it
/// would take longer than reading the clusters of a large mesh does, and the key is made
/// every time the file is looked for.
pub fn cache_key(positions: &[[f32; 3]], indices: &[u32]) -> String {
    let mut lanes = [0xcbf2_9ce4_8422_2325u64, 0x8422_2325_cbf2_9ce4];
    let mut take = |word: u64| {
        for (lane, turn) in lanes.iter_mut().zip([29, 37]) {
            *lane = (*lane ^ word)
                .wrapping_mul(0x0000_0100_0000_01b3)
                .rotate_left(turn);
        }
    };
    for byte in BUILDER.bytes() {
        take(byte as u64);
    }
    // The lengths come first, so that where the positions end and the indices begin is part
    // of what is hashed, not only the bytes of both.
    for number in [
        CLUSTER_FORMAT as u64,
        MAX_TRIANGLES as u64,
        positions.len() as u64,
        indices.len() as u64,
    ] {
        take(number);
    }
    let mut pairs = positions.iter().flatten().map(|f| f.to_bits());
    while let Some(low) = pairs.next() {
        take(low as u64 | (pairs.next().unwrap_or(0) as u64) << 32);
    }
    for pair in indices.chunks(2) {
        take(pair[0] as u64 | (*pair.get(1).unwrap_or(&0) as u64) << 32);
    }
    format!("{:016x}{:016x}", lanes[0], lanes[1])
}

fn file(dir: &Path, key: &str) -> PathBuf {
    dir.join(format!("{key}.clusters"))
}

/// How many vertices the indices reach into: one more than the largest.
fn vertices(indices: &[u32]) -> u32 {
    indices.iter().max().map_or(0, |&i| i.saturating_add(1))
}

/// The `at`th number of four bytes in `bytes`, which is known to hold it.
fn word(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(bytes[at * 4..at * 4 + 4].try_into().unwrap())
}

impl ClusterMesh {
    /// The mesh as bytes, little-endian: a header, then every cluster, every group and the
    /// indices.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(
            HEADER
                + self.clusters.len() * CLUSTER_BYTES
                + self.groups.len() * GROUP_BYTES
                + self.indices.len() * 4,
        );
        out.extend_from_slice(MAGIC);
        let header = [
            CLUSTER_FORMAT,
            self.clusters.len() as u32,
            self.groups.len() as u32,
            self.indices.len() as u32,
            vertices(&self.indices),
        ];
        for number in header {
            out.extend(number.to_le_bytes());
        }
        for c in &self.clusters {
            for float in [c.center[0], c.center[1], c.center[2], c.radius] {
                out.extend(float.to_le_bytes());
            }
            for number in [c.group, c.refined, c.first_index, c.triangles] {
                out.extend(number.to_le_bytes());
            }
        }
        for g in &self.groups {
            for float in [g.center[0], g.center[1], g.center[2], g.radius, g.error] {
                out.extend(float.to_le_bytes());
            }
            out.extend(g.depth.to_le_bytes());
        }
        for index in &self.indices {
            out.extend(index.to_le_bytes());
        }
        out
    }

    /// The other way; none for bytes that are not a whole mesh of this format whose parts
    /// agree with each other. A cache file is read on every launch and handed to the card, so
    /// one that is cut short, or whose clusters point outside it, is refused here rather than
    /// failing later in a way that is harder to see.
    pub fn from_bytes(bytes: &[u8]) -> Option<ClusterMesh> {
        if bytes.len() < HEADER || !bytes.starts_with(MAGIC) {
            return None;
        }
        let header = &bytes[MAGIC.len()..HEADER];
        if word(header, 0) != CLUSTER_FORMAT {
            return None;
        }
        let count = |at: usize| word(header, at) as usize;
        let (clusters, groups, indices, vertices) = (count(1), count(2), count(3), count(4));
        // The counts are checked against the bytes before anything is made room for, so a
        // count that is wrong asks for no more memory than the file holds.
        let length = clusters
            .checked_mul(CLUSTER_BYTES)?
            .checked_add(groups.checked_mul(GROUP_BYTES)?)?
            .checked_add(indices.checked_mul(4)?)?
            .checked_add(HEADER)?;
        if length != bytes.len() || indices % 3 != 0 {
            return None;
        }
        let (cluster_bytes, rest) = bytes[HEADER..].split_at(clusters * CLUSTER_BYTES);
        let (group_bytes, index_bytes) = rest.split_at(groups * GROUP_BYTES);
        let float = |b: &[u8], at: usize| f32::from_bits(word(b, at));
        let mesh = ClusterMesh {
            clusters: cluster_bytes
                .as_chunks::<CLUSTER_BYTES>()
                .0
                .iter()
                .map(|b| Cluster {
                    center: [float(b, 0), float(b, 1), float(b, 2)],
                    radius: float(b, 3),
                    group: word(b, 4),
                    refined: word(b, 5),
                    first_index: word(b, 6),
                    triangles: word(b, 7),
                })
                .collect(),
            groups: group_bytes
                .as_chunks::<GROUP_BYTES>()
                .0
                .iter()
                .map(|b| Group {
                    center: [float(b, 0), float(b, 1), float(b, 2)],
                    radius: float(b, 3),
                    error: float(b, 4),
                    depth: word(b, 5),
                })
                .collect(),
            indices: index_bytes
                .as_chunks::<4>()
                .0
                .iter()
                .map(|&b| u32::from_le_bytes(b))
                .collect(),
        };
        let clusters_fit = mesh.clusters.iter().all(|c| {
            let end = (c.triangles as usize)
                .checked_mul(3)
                .and_then(|n| n.checked_add(c.first_index as usize));
            (c.group as usize) < groups
                && (c.refined == ORIGINAL || (c.refined as usize) < groups)
                && end.is_some_and(|end| end <= indices)
        });
        let indices_fit = mesh.indices.iter().all(|&i| (i as usize) < vertices);
        (clusters_fit && indices_fit).then_some(mesh)
    }

    /// [`build`](ClusterMesh::build), kept in `dir` under the mesh's [`cache_key`]: read from
    /// there when a whole file for this mesh is there, else built and written there for next
    /// time. With no folder it only builds.
    pub fn build_cached(positions: &[[f32; 3]], indices: &[u32], dir: Option<&Path>) -> Self {
        let Some(dir) = dir else {
            return ClusterMesh::build(positions, indices);
        };
        let path = file(dir, &cache_key(positions, indices));
        let kept = std::fs::read(&path)
            .ok()
            .and_then(|bytes| ClusterMesh::from_bytes(&bytes))
            // Two meshes don't share a key by chance, but a file can be copied or edited by
            // hand, and clusters that reach past the vertices would be read off the end of
            // the card's vertex buffer, so those are built again.
            .filter(|mesh| vertices(&mesh.indices) as usize <= positions.len());
        if let Some(mesh) = kept {
            return mesh;
        }
        let mesh = ClusterMesh::build(positions, indices);
        write(&path, &mesh.to_bytes());
        mesh
    }
}

/// Keeps `bytes` at `path`. Written beside it and renamed into place, so a reader, or a
/// launch after a crash, never finds half a file. Failing to write is no harm: the clusters
/// are built again next time.
fn write(path: &Path, bytes: &[u8]) {
    // A name of its own for each write, so two threads keeping the same mesh at once don't
    // write into one partial file.
    static WRITES: AtomicU64 = AtomicU64::new(0);
    let partial = path.with_extension(format!(
        "clusters.{}-{}.part",
        std::process::id(),
        WRITES.fetch_add(1, Ordering::Relaxed)
    ));
    let written = path
        .parent()
        .map_or(Ok(()), std::fs::create_dir_all)
        .and_then(|()| std::fs::write(&partial, bytes))
        .and_then(|()| std::fs::rename(&partial, path));
    if written.is_err() {
        let _ = std::fs::remove_file(partial);
    }
}
