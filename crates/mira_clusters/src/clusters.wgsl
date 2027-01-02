// Clusters on the card: which of every instance's clusters this view needs, and their
// triangles packed into one index buffer that the ordinary pipeline draws.
//
// Three passes over the same bindings, each its own entry point:
//
// 1. `pick`, a thread for each cluster of each instance being drawn: the cluster is kept when
//    its own error looks smaller than a pixel from here and its group's simpler version does
//    not (the rule of `ClusterMesh::select`), and its sphere is in the view and, when the view
//    asks, not hidden behind the depth pyramid (occlusion.wgsl, put before this). Kept
//    clusters go on a list, and their triangles are counted toward their instance's draw.
// 2. `lay_out`, one workgroup: each draw is given its run of the packed buffer, in order, as
//    far as the buffer has room, and the third pass is told how many clusters to pack.
// 3. `pack`, a workgroup for each kept cluster and a thread for each of its triangles: the
//    triangle's indices are copied into its draw's run.
//
// The counters (`kept.count` and `counts`) are cleared before the first pass each frame. The
// pass uses eight storage buffers, the most a phone's card is sure to allow.

const ORIGINAL: u32 = 0xffffffffu;
const MOST_TRIANGLES: u32 = 128u;
// A dispatch may have at most this many workgroups along one side.
const WIDE: u32 = 65535u;

struct Cluster {
    center: vec3<f32>,
    radius: f32,
    group: u32,
    refined: u32,
    first_index: u32,
    triangles: u32,
}

struct Group {
    center: vec3<f32>,
    radius: f32,
    error: f32,
    depth: u32,
    _pad: vec2<u32>,
}

// One instance of a cluster mesh to be drawn: where it is, where its mesh's clusters, groups
// and indices begin, and which draw is its.
struct Work {
    model: mat4x4<f32>,
    // The largest of the model's scales, by which its spheres and errors grow.
    scale: f32,
    first_cluster: u32,
    clusters: u32,
    first_group: u32,
    first_source: u32,
    draw: u32,
    // Bit 0: it casts a shadow.
    flags: u32,
    _pad: u32,
}

struct View {
    // The frustum's planes, pointing inward: near, left, right, bottom, top.
    planes: array<vec4<f32>, 5>,
    eye: vec3<f32>,
    // 1 / tan(half the vertical field of view) * half the picture's height, in pixels.
    pixels_per_unit: f32,
    near: f32,
    // The largest error, in pixels, that may be shown.
    pixels: f32,
    // How many instances are in `work`, and how many indices `packed` has room for.
    works: u32,
    room: u32,
    // The depth pyramid bound at `pyramid` and how it was drawn.
    occlusion: Occlusion,
    // 1 to leave out clusters the pyramid hides, 0 (the default) to keep them.
    occlude: u32,
    // Not a vec3, which would be placed 16 bytes in.
    // 1 for a shadow's view, which keeps only what casts a shadow.
    shadow: u32,
    // 0 to pick once; 1 for the early phase of two, which sets aside what the pyramid hides
    // to be tested again; 2 for the late phase, which tests only those.
    phase: u32,
    _pad2: u32,
}

// An indexed indirect draw as the card reads one.
struct Draw {
    index_count: u32,
    instance_count: u32,
    first_index: u32,
    base_vertex: i32,
    first_instance: u32,
}

struct Keep {
    work: u32,
    cluster: u32,
}

@group(0) @binding(0) var<uniform> view: View;
@group(0) @binding(1) var<storage, read> clusters: array<Cluster>;
@group(0) @binding(2) var<storage, read> groups: array<Group>;
@group(0) @binding(3) var<storage, read> source: array<u32>;
@group(0) @binding(4) var<storage, read> work: array<Work>;
// How many clusters were kept, the workgroups `pack` is dispatched with (read by the card
// itself as an indirect dispatch, 4 bytes in), how many were left out in the early phase only
// because last frame's depth hid them, and the clusters: the kept in the first half of the
// list, those to test again in the second.
struct Kept {
    count: atomic<u32>,
    pack_size: array<u32, 3>,
    retest: atomic<u32>,
    _pad: array<u32, 3>,
    list: array<Keep>,
}

@group(0) @binding(5) var<storage, read_write> kept: Kept;
// Triangles counted toward each draw in `pick`; then, from `lay_out` on, how many of its
// indices have been placed, as `pack` places them.
@group(0) @binding(6) var<storage, read_write> counts: array<atomic<u32>>;
// Filled in by `lay_out` beside each draw's base vertex and instance, which the processor wrote.
@group(0) @binding(7) var<storage, read_write> draws: array<Draw>;
@group(0) @binding(8) var<storage, read_write> packed: array<u32>;
// All of the pyramid's levels; a placeholder when `view.occlude` is 0.
@group(0) @binding(9) var pyramid: texture_2d<f32>;

fn world(w: Work, center: vec3<f32>) -> vec3<f32> {
    return (w.model * vec4<f32>(center, 1.0)).xyz;
}

// How many pixels high a group's error looks from the view.
fn pixels_of(w: Work, g: Group) -> f32 {
    let distance = length(world(w, g.center) - view.eye) - g.radius * w.scale;
    return g.error * w.scale / max(distance, view.near) * view.pixels_per_unit;
}

fn too_coarse(w: Work, group: u32) -> bool {
    let g = groups[w.first_group + group];
    // The last groups' error is the largest float: never simple enough.
    return g.error >= 3.0e38 || pixels_of(w, g) > view.pixels;
}

fn in_view(center: vec3<f32>, radius: f32) -> bool {
    for (var i = 0u; i < 5u; i++) {
        let p = view.planes[i];
        if dot(p.xyz, center) + p.w < -radius {
            return false;
        }
    }
    return true;
}

// x: the cluster within its mesh, 64 at a time; y and z: the instance.
@compute @workgroup_size(64)
fn pick(@builtin(workgroup_id) group_id: vec3<u32>, @builtin(local_invocation_index) lane: u32) {
    let at = group_id.y + group_id.z * WIDE;
    if at >= view.works {
        return;
    }
    let w = work[at];
    let local = group_id.x * 64u + lane;
    if local >= w.clusters || (view.shadow != 0u && (w.flags & 1u) == 0u) {
        return;
    }
    let c = clusters[w.first_cluster + local];
    let wanted = too_coarse(w, c.group) && (c.refined == ORIGINAL || !too_coarse(w, c.refined));
    let center = world(w, c.center);
    let radius = c.radius * w.scale;
    if !wanted || !in_view(center, radius) {
        return;
    }
    if view.occlude != 0u && occluded(pyramid, view.occlusion, center, radius) {
        if view.phase == EARLY {
            let again = atomicAdd(&kept.retest, 1u);
            if again < half() {
                kept.list[half() + again] = Keep(at, w.first_cluster + local);
            }
        }
        return;
    }
    keep(Keep(at, w.first_cluster + local), w.draw, c.triangles);
}

const EARLY: u32 = 1u;

// The kept and the set aside have half of the list each.
fn half() -> u32 {
    return arrayLength(&kept.list) / 2u;
}

fn keep(k: Keep, draw: u32, triangles: u32) {
    let slot = atomicAdd(&kept.count, 1u);
    if slot >= half() {
        return;
    }
    kept.list[slot] = k;
    atomicAdd(&counts[draw], triangles);
}

// The late phase: what the early phase set aside, tested against this frame's pyramid.
@compute @workgroup_size(64)
fn pick_late(@builtin(workgroup_id) group_id: vec3<u32>, @builtin(local_invocation_index) lane: u32) {
    let at = (group_id.x + group_id.y * WIDE) * 64u + lane;
    if at >= min(atomicLoad(&kept.retest), half()) {
        return;
    }
    let k = kept.list[half() + at];
    let w = work[k.work];
    let c = clusters[k.cluster];
    if occluded(pyramid, view.occlusion, world(w, c.center), c.radius * w.scale) {
        return;
    }
    keep(k, w.draw, c.triangles);
}

@compute @workgroup_size(1)
fn lay_out() {
    var start = 0u;
    for (var d = 0u; d < arrayLength(&draws); d++) {
        let wanted = atomicLoad(&counts[d]) * 3u;
        atomicStore(&counts[d], 0u);
        let given = min(wanted, view.room - min(start, view.room));
        draws[d].index_count = given;
        draws[d].instance_count = select(0u, 1u, given > 0u);
        draws[d].first_index = start;
        start += given;
    }
    let n = min(atomicLoad(&kept.count), half());
    kept.pack_size[0] = min(n, WIDE);
    kept.pack_size[1] = (n + WIDE - 1u) / WIDE;
    kept.pack_size[2] = 1u;
}

var<workgroup> base: u32;

@compute @workgroup_size(128)
fn pack(@builtin(workgroup_id) group_id: vec3<u32>, @builtin(local_invocation_index) lane: u32) {
    let at = group_id.x + group_id.y * WIDE;
    let n = min(atomicLoad(&kept.count), half());
    // Every lane reaches the barrier, so none leaves before it.
    let k = kept.list[min(at, n - 1u)];
    let c = clusters[k.cluster];
    let w = work[k.work];
    if lane == 0u {
        base = select(0u, atomicAdd(&counts[w.draw], c.triangles * 3u), at < n);
    }
    workgroupBarrier();
    let d = draws[w.draw];
    let first = workgroupUniformLoad(&base);
    if at >= n || lane >= c.triangles {
        return;
    }
    let to = first + lane * 3u;
    if to + 2u >= d.index_count {
        return;
    }
    let start = w.first_source + c.first_index + lane * 3u;
    for (var i = 0u; i < 3u; i++) {
        packed[d.first_index + to + i] = source[start + i];
    }
}
