// Clusters on the card: which of every instance's clusters this view needs, and their
// triangles packed into one index buffer that the ordinary pipeline draws.
//
// Three passes over the same bindings, each its own entry point:
//
// 1. `pick`, a thread for each cluster of each instance being drawn: the cluster is kept when
//    its own error looks smaller than a pixel from here and its group's simpler version does
//    not (the rule of `ClusterMesh::select`), and its sphere is in the view. Kept clusters go
//    on a list, and their triangles are counted toward their instance's draw.
// 2. `lay_out`, one workgroup: each draw is given its run of the packed buffer, in order, as
//    far as the buffer has room, and the third pass is told how many clusters to pack.
// 3. `pack`, a workgroup for each kept cluster and a thread for each of its triangles: the
//    triangle's indices are copied into its draw's run.
//
// The counters (`kept`, `counts`, `cursors`) are cleared before the first pass each frame.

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
    _pad: vec2<u32>,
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
// [0] how many clusters were kept; then the list of them.
@group(0) @binding(5) var<storage, read_write> kept_count: atomic<u32>;
@group(0) @binding(6) var<storage, read_write> kept: array<Keep>;
// Triangles counted toward each draw in `pick`; indices placed in each draw in `pack`.
@group(0) @binding(7) var<storage, read_write> counts: array<atomic<u32>>;
@group(0) @binding(8) var<storage, read_write> cursors: array<atomic<u32>>;
// Filled by `lay_out` with each draw's base vertex and instance as the processor wrote them.
@group(0) @binding(9) var<storage, read_write> draws: array<Draw>;
// The workgroups `pack` is dispatched with.
@group(0) @binding(10) var<storage, read_write> pack_size: array<u32, 3>;
@group(0) @binding(11) var<storage, read_write> packed: array<u32>;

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
    if local >= w.clusters {
        return;
    }
    let c = clusters[w.first_cluster + local];
    let wanted = too_coarse(w, c.group) && (c.refined == ORIGINAL || !too_coarse(w, c.refined));
    if !wanted || !in_view(world(w, c.center), c.radius * w.scale) {
        return;
    }
    let slot = atomicAdd(&kept_count, 1u);
    if slot >= arrayLength(&kept) {
        return;
    }
    kept[slot] = Keep(at, w.first_cluster + local);
    atomicAdd(&counts[w.draw], c.triangles);
}

@compute @workgroup_size(1)
fn lay_out() {
    var start = 0u;
    for (var d = 0u; d < arrayLength(&draws); d++) {
        let wanted = atomicLoad(&counts[d]) * 3u;
        let given = min(wanted, view.room - min(start, view.room));
        draws[d].index_count = given;
        draws[d].instance_count = select(0u, 1u, given > 0u);
        draws[d].first_index = start;
        start += given;
    }
    let n = min(atomicLoad(&kept_count), arrayLength(&kept));
    pack_size[0] = min(n, WIDE);
    pack_size[1] = (n + WIDE - 1u) / WIDE;
    pack_size[2] = 1u;
}

var<workgroup> base: u32;

@compute @workgroup_size(128)
fn pack(@builtin(workgroup_id) group_id: vec3<u32>, @builtin(local_invocation_index) lane: u32) {
    let at = group_id.x + group_id.y * WIDE;
    let n = min(atomicLoad(&kept_count), arrayLength(&kept));
    // Every lane reaches the barrier, so none leaves before it.
    let k = kept[min(at, n - 1u)];
    let c = clusters[k.cluster];
    let w = work[k.work];
    if lane == 0u {
        base = select(0u, atomicAdd(&cursors[w.draw], c.triangles * 3u), at < n);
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
