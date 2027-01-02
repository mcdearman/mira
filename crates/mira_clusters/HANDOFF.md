# Virtual geometry: where it stands (handoff, 2 Jan 2027)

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

## Depth pyramid and occlusion (branch `claude/vg-depth-pyramid`, 1 Jan 2027)

- `gpu::DepthPyramid` (`depth_pyramid.wgsl`): an R32Float mip chain made from a Depth32Float
  depth of one sample or several, one dispatch a level. Level 0 is half the depth's size; odd
  edges fold into the last texel, so the texel of level n over pixel p is
  `min(p >> (n + 1), size of level n - 1)`. Keeps the smallest depth for `Depth::Reversed`
  (the main camera) and the largest for `Depth::Ordinary` (shadow cascades). Meant to be
  shared with the Lumen work's screen tracing.
- `gpu::OCCLUSION` (`occlusion.wgsl`): `occluded(pyramid, occlusion, center, radius)`, a
  piece of WGSL with no bindings, put before `clusters.wgsl` in `SHADER` and usable by any pass.
- `GpuView` gained `occlusion: GpuOcclusion` (view_proj, screen size, reversed) and
  `occlude` (0 by default); `pick` skips hidden clusters only when `occlude` is 1. The cluster
  pass has binding 9, the pyramid (`ClusterPass::bind_with_pyramid`; `bind` puts a
  placeholder there).
- Tests: `tests/pyramid.rs` (each level against one worked out on the processor, at 37x23,
  64x32, 45x1, 1x1 and four samples; spheres behind, beside, across the edge of and in front of
  a near wall, across the near plane, around and behind the eye; the pass leaving out a ball
  behind a wall only when asked).
- Not yet: the two passes in the engine (draw last frame's clusters, build the pyramid, test
  the rest), and keeping last frame's list of visible clusters.

## In the engine (branch `claude/virtual-geometry-engine`, on PR 223, 2 Jan 2027)

`src/render/clusters.rs` (`Dense`): any mesh of 32,768 triangles or more is built into clusters
on a worker thread (cached under the asset folder's `.mira/cache`) and, once built, drawn as
clusters in the main view and all four sun cascades with the usual PBR and shadow pipelines.
Two-phase occlusion: the early phase tests against last frame's pyramid, the late phase
("clusters late" pass, before water and glass) retests what was set aside against this frame's
depth. Works with MSAA. `MIRA_CLUSTERS=0` and `MIRA_OCCLUSION=0` turn them off. Needs
INDIRECT_FIRST_INSTANCE; without it dense meshes are drawn whole.

`examples/dense_field side=10 level=8 size=1920x1080` (100 balls, 131 M triangles, lavapipe):
62.3 s a frame whole, 0.52 s as clusters (257,264 triangles drawn). `wall=on` shows occlusion.

## Next

1. Light (spot/point) shadow maps still draw dense meshes whole.
2. Orthographic cameras: the LOD scale assumes perspective.
3. Fine bumps that show only through shading smooth out at a distance at 1 pixel of error;
   lower `PIXELS` in clusters.rs if that matters more than triangles.
4. Nothing prunes old `.clusters` files in the cache.
5. Phones without INDIRECT_FIRST_INSTANCE: the processor's `select()` could feed them.
6. Phases 4 to 7 in the plan (streaming, material binning, software raster of tiny triangles).

Keep: Mesh's own vertex/index buffers unchanged (raytrace.rs builds BLASes from them).

## How to test

    cargo test -p mira_clusters --features wgpu
    cargo run --release -p mira_clusters --example numbers 9
    cargo run --release -p mira_clusters --example numbers 9 /tmp/clusters   # and the cache
    cargo run --release -p mira_clusters --features wgpu --example dense 10 8 /tmp/dense

On a Linux machine with no card: install mesa-vulkan-drivers for lavapipe. Without a card,
`tests/card.rs` skips itself.
