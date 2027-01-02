# Virtual geometry: where it stands (handoff, 29 Dec 2026)

Mira's answer to Nanite, phase 1 and the card's pass of phase 2. Plan:
https://claude.ai/artifact/3NPuXm2A5TgLd6SEsg8Nu2 ("Mira virtual geometry: the plan").

## Done (this crate, branch `claude/virtual-geometry`, no PR yet)

- `ClusterMesh::build`: clusters of at most 128 triangles and the simplification tree
  (meshoptimizer 1.3's cluster LOD builder via `meshopt` 0.7).
- `ClusterMesh::select(View)`: the processor's choice; `within(error)` and `coarse(max)` for a
  whole-mesh stand-in (asked for by the Lumen work for distance fields).
- `clusters.wgsl` + `gpu::{ClusterPass, Buffers}` (feature `wgpu`): pick, lay out, pack into one
  index buffer with one indexed indirect draw per instance. Eight storage buffers at most.
- Tests: crack-free choice at mixed levels, monotonic errors, naga validation and translation to
  SPIR-V, Metal and HLSL, layouts, and `tests/card.rs`, which runs the pass on a card (lavapipe)
  and checks it against `select()`.
- `examples/numbers` and `examples/dense` (131 M triangles: 5.7 s a frame drawn whole, 107 k
  triangles and 29 ms with clusters, on lavapipe at 1920x1080).

## Next

1. Hook into Mira's renderer: a new `src/render/clusters.rs`, a `Dense` marker on a mesh, cluster
   vertices in PR 223's `mesh_pool` pages (add STORAGE to page usage only if a pass must read
   vertices), the packed draws recorded with the PBR pipeline and the shadow cascades. Waits for
   PR 223 (data-oriented, renderer.rs draw recording); don't touch instances.rs, cull.rs or Vertex
   before it lands. Needs INDIRECT_FIRST_INSTANCE; phones without it need the processor's select().
2. Cache built clusters on disk: done in this crate (`ClusterMesh::build_cached(positions,
   indices, Some(dir))`, `to_bytes`/`from_bytes`, `cache_key`; branch `claude/vg-cluster-cache`).
   The 5.2 M-triangle ball builds in about 10.4 s and reads back in about 0.3 s (129 MB file).
   The engine side still has to pass a folder, such as `.mira/cache`, when it builds a mesh.
   Bump `CLUSTER_FORMAT` when the file layout or the build changes; a test holds `BUILDER` to
   the meshopt version in Cargo.lock.
3. Two-pass occlusion with a depth pyramid (share it with the Lumen work), then phases 4 to 7 in
   the plan.

Keep: Mesh's own vertex/index buffers unchanged (raytrace.rs builds BLASes from them).

## How to test

    cargo test -p mira_clusters --features wgpu
    cargo run --release -p mira_clusters --example numbers 9
    cargo run --release -p mira_clusters --example numbers 9 /tmp/clusters   # and the cache
    cargo run --release -p mira_clusters --features wgpu --example dense 10 8 /tmp/dense

On a Linux machine with no card: install mesa-vulkan-drivers for lavapipe. Without a card,
`tests/card.rs` skips itself.
