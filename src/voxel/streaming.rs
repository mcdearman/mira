use std::collections::HashSet;

use glam::{IVec3, Vec3, Vec3Swizzles};

use super::{
    block::{BlockId, BlockRegistry},
    chunk::{chunk_of, ChunkData, CHUNK_SIZE},
    generator::ChunkGenerator,
    mesher::{mesh_chunk, ChunkMesh, PaddedChunk},
    world::VoxelWorld,
};
use crate::{
    ecs::{Component, Query, Res, ResMut, With},
    tasks::{Mailbox, TaskPool},
    transform::GlobalTransform,
};

/// Chunks are kept loaded around entities with this component (usually the camera).
#[derive(Clone, Copy, Debug, Default, crate::reflect::Reflect)]
#[reflect(name = "mira.ChunkViewer")]
pub struct ChunkViewer;

impl Component for ChunkViewer {}

#[derive(Clone, Copy, Debug, crate::reflect::Reflect)]
#[reflect(name = "mira.VoxelSettings", default)]
pub struct VoxelSettings {
    /// How far, in chunks, terrain is visible horizontally.
    pub view_radius: i32,
    /// The inclusive vertical range of chunks that exist. Space outside it is never loaded.
    pub min_chunk_y: i32,
    pub max_chunk_y: i32,
}

impl Default for VoxelSettings {
    fn default() -> Self {
        Self {
            view_radius: 8,
            min_chunk_y: 0,
            max_chunk_y: 3,
        }
    }
}

impl VoxelSettings {
    pub(crate) fn in_vertical_range(&self, chunk: IVec3) -> bool {
        (self.min_chunk_y..=self.max_chunk_y).contains(&chunk.y)
    }

    /// Whether streaming around a viewer at `viewer` loads `chunk` (or keeps it loaded): the
    /// chunks it is bringing.
    pub(crate) fn brings(&self, viewer: Vec3, chunk: IVec3) -> bool {
        if !viewer.is_finite() || !self.in_vertical_range(chunk) {
            return false;
        }
        let center = chunk_of(viewer.floor().as_ivec3()).clamp(IVec3::splat(-FURTHEST), IVec3::splat(FURTHEST));
        horizontal_distance_squared(chunk, center) <= i64::from(self.view_radius.saturating_add(1)).pow(2)
    }
}

/// Bookkeeping for work in flight, and finished meshes waiting for the renderer.
#[derive(Default)]
pub struct ChunkStreaming {
    generating: HashSet<IVec3>,
    meshing: HashSet<IVec3>,
    /// What each job made, or nothing if it failed.
    generated: Mailbox<(IVec3, Option<ChunkData>)>,
    meshed: Mailbox<(IVec3, Option<ChunkMesh>)>,
    /// Drained by the renderer's prepare system.
    pub(crate) uploads: Vec<(IVec3, ChunkMesh)>,
    pub(crate) removals: Vec<IVec3>,
    /// Whether a renderer takes the meshes: with none, no chunk is meshed (nothing would
    /// take the meshes, and they would pile up).
    pub(crate) drawn: bool,
    /// Chunks whose generation failed, and when to try them again.
    failed: std::collections::HashMap<IVec3, std::time::Instant>,
}

/// How long a chunk whose generation failed waits before it is tried again.
const RETRY_AFTER: std::time::Duration = std::time::Duration::from_secs(2);

/// The furthest a viewer is taken to be from the origin, in chunks: blocks there still have
/// coordinates an `i32` holds.
const FURTHEST: i32 = i32::MAX / CHUNK_SIZE - 64;

/// Runs a job, catching a panic in it (a game's generator with a bug in it, say), so that the
/// chunk it was for is not left waiting for it for ever.
fn caught<T>(chunk: IVec3, what: &str, job: impl FnOnce() -> T) -> Option<T> {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(job)) {
        Ok(made) => Some(made),
        Err(_) => {
            log::error!("{what} chunk {chunk} failed; it will be tried again");
            None
        }
    }
}

impl ChunkStreaming {
    pub fn in_flight(&self) -> usize {
        self.generating.len() + self.meshing.len()
    }
}

/// In `i64`, which holds the square of any distance between two chunks.
fn horizontal_distance_squared(a: IVec3, b: IVec3) -> i64 {
    (a.xz().as_i64vec2() - b.xz().as_i64vec2()).length_squared()
}

/// Requests generation for missing chunks near the viewer and drops chunks far from it.
pub(crate) fn stream_chunks(
    settings: Res<VoxelSettings>,
    generator: Res<ChunkGenerator>,
    pool: Res<TaskPool>,
    mut world: ResMut<VoxelWorld>,
    mut streaming: ResMut<ChunkStreaming>,
    viewers: Query<&GlobalTransform, With<ChunkViewer>>,
) {
    let streaming = &mut *streaming;
    let Some(viewer) = viewers.iter().next() else {
        return;
    };
    // A viewer somewhere that is not a place (flung to infinity by an explosion, say) moves
    // nothing; one very far away is taken to be at the edge of what can be held.
    let at = viewer.translation();
    if !at.is_finite() {
        return;
    }
    let center = chunk_of(at.floor().as_ivec3()).clamp(IVec3::splat(-FURTHEST), IVec3::splat(FURTHEST));
    // Data extends one chunk past the visible radius, because a chunk can only be meshed
    // once all of its neighbours exist. Unloading waits a little further out so that
    // pacing back and forth across a chunk border doesn't thrash.
    let load_radius = settings.view_radius + 1;
    let unload_radius = load_radius + 2;

    let (load_reach, unload_reach) = (i64::from(load_radius).pow(2), i64::from(unload_radius).pow(2));
    while let Ok((chunk, data)) = streaming.generated.try_recv() {
        streaming.generating.remove(&chunk);
        let Some(data) = data else {
            streaming.failed.insert(chunk, std::time::Instant::now() + RETRY_AFTER);
            continue;
        };
        if horizontal_distance_squared(chunk, center) <= unload_reach {
            // Not `insert_chunk`: edits loaded from a file while this chunk was being
            // generated must win over what the generator made.
            world.insert_generated(chunk, data);
        }
    }

    let stale: Vec<IVec3> = world
        .chunk_positions()
        .filter(|c| horizontal_distance_squared(*c, center) > unload_reach)
        .collect();
    for chunk in stale {
        // Keeps the chunk's blocks if they were edited, since generating can't bring those back.
        world.unload_chunk(chunk);
    }

    // Keep the queue short so requests stay near the viewer as it moves.
    let budget = (pool.threads() * 2).saturating_sub(streaming.generating.len());
    if budget == 0 {
        return;
    }
    let now = std::time::Instant::now();
    streaming.failed.retain(|_, until| *until > now);
    let mut missing = Vec::new();
    for x in -load_radius..=load_radius {
        for z in -load_radius..=load_radius {
            if i64::from(x * x + z * z) > load_reach {
                continue;
            }
            for y in settings.min_chunk_y..=settings.max_chunk_y {
                let chunk = IVec3::new(center.x + x, y, center.z + z);
                if world.contains_chunk(chunk) || streaming.generating.contains(&chunk) || streaming.failed.contains_key(&chunk) {
                    continue;
                }
                // An edited chunk comes back as it was left, without a trip to the generator.
                if !world.restore_edited(chunk) {
                    missing.push(chunk);
                }
            }
        }
    }
    missing.sort_unstable_by_key(|c| horizontal_distance_squared(*c, center));
    for chunk in missing.into_iter().take(budget) {
        streaming.generating.insert(chunk);
        let generator = generator.clone();
        pool.spawn(&streaming.generated.sender, move || {
            (chunk, caught(chunk, "generating", || (generator.0)(chunk)))
        });
    }
}

/// Sends out-of-date chunks to be meshed, and collects the results.
pub(crate) fn remesh_chunks(
    settings: Res<VoxelSettings>,
    registry: Res<BlockRegistry>,
    pool: Res<TaskPool>,
    mut world: ResMut<VoxelWorld>,
    mut streaming: ResMut<ChunkStreaming>,
    viewers: Query<&GlobalTransform, With<ChunkViewer>>,
) {
    let streaming = &mut *streaming;
    // The meshes of chunks taken out (by streaming, or by the game itself) go, and any mesh
    // of theirs still waiting to be drawn with them.
    for chunk in std::mem::take(&mut world.gone) {
        streaming.uploads.retain(|(waiting, _)| *waiting != chunk);
        streaming.removals.push(chunk);
    }
    while let Ok((chunk, mesh)) = streaming.meshed.try_recv() {
        streaming.meshing.remove(&chunk);
        match mesh {
            Some(mesh) if world.contains_chunk(chunk) => streaming.uploads.push((chunk, mesh)),
            Some(_) => {}
            // Meshed again when next it can be.
            None => {
                world.dirty.insert(chunk);
            }
        }
    }
    // With nothing to draw them, chunks are not meshed, and what was let go of is told to no
    // one.
    if !streaming.drawn {
        streaming.removals.clear();
        return;
    }
    if world.dirty.is_empty() {
        return;
    }

    let center = viewers.iter().next().map_or(IVec3::ZERO, |v| {
        chunk_of(v.translation().floor().as_ivec3())
    });
    let mut ready: Vec<IVec3> = world
        .dirty
        .iter()
        .copied()
        .filter(|chunk| {
            // A chunk being meshed stays dirty and goes again afterwards, so an edit made
            // while its job was running isn't lost.
            !streaming.meshing.contains(chunk) && has_all_neighbours(&world, &settings, *chunk)
        })
        .collect();
    ready.sort_unstable_by_key(|c| (*c - center).length_squared());

    let budget = (pool.threads() * 2).saturating_sub(streaming.meshing.len());
    for chunk in ready.into_iter().take(budget) {
        world.dirty.remove(&chunk);
        if world
            .chunk(chunk)
            .is_some_and(|c| c.is_uniform(BlockId::AIR))
        {
            streaming.uploads.push((chunk, ChunkMesh::default()));
            continue;
        }
        streaming.meshing.insert(chunk);
        let padded = PaddedChunk::capture_under(&world, chunk, Some(settings.max_chunk_y));
        let registry = registry.clone();
        pool.spawn(&streaming.meshed.sender, move || {
            (chunk, caught(chunk, "meshing", || mesh_chunk(&padded, &registry, chunk)))
        });
    }
}

/// Meshing before the neighbours arrive would only produce a mesh that's redone moments later.
fn has_all_neighbours(world: &VoxelWorld, settings: &VoxelSettings, chunk: IVec3) -> bool {
    for dz in -1..=1 {
        for dy in -1..=1 {
            for dx in -1..=1 {
                let neighbour = chunk + IVec3::new(dx, dy, dz);
                if settings.in_vertical_range(neighbour) && !world.contains_chunk(neighbour) {
                    return false;
                }
            }
        }
    }
    true
}
