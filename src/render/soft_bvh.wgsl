// Ray tracing without ray-tracing hardware: traversing the hierarchies `soft_bvh.rs` packs,
// in an ordinary shader. What `rt_on.wgsl` asks of the hardware's ray queries, cards without
// them (Metal, DirectX 12, phones) can ask of `soft_trace`. It needs no extension.
//
// Three storage buffers, laid out as `soft_bvh.rs` says:
// - `soft_nodes`: node 0 is a header whose `a` is the TLAS's root; then every BLAS, then the
//   TLAS. A node with `b == 0` is interior, its children `a` and `a + 1`; a node with `b > 0`
//   is a leaf of `b` things from `a`: triangles (counted from the instance's
//   `first_triangle`) in a BLAS, or in the TLAS always one instance, numbered `a`.
// - `soft_triangles`: three vec4s a triangle: the first vertex (the triangle's index in its
//   mesh, as bits, in w) and the edges to the second and third.
// - `soft_instances`: world to object and object to world as rows of affine matrices, the
//   BLAS's root and first triangle, and the custom data the hardware's would carry.

struct SoftNode {
    min: vec3<f32>,
    a: u32,
    max: vec3<f32>,
    b: u32,
};

struct SoftInstance {
    world_to_object: array<vec4<f32>, 3>,
    object_to_world: array<vec4<f32>, 3>,
    root: u32,
    first_triangle: u32,
    custom: u32,
    blas: u32,
};

struct SoftHit {
    hit: bool,
    t: f32,
    // As the hardware's: x weighs the triangle's second vertex, y its third.
    barycentrics: vec2<f32>,
    // The triangle's index in its mesh as given, as the hardware's primitive_index.
    primitive_index: u32,
    // Which instance, to read its matrices with `soft_object_to_world`.
    instance: u32,
    // The instance's custom data, as the hardware's instance_custom_data.
    custom: u32,
    // Where the triangle's first vec4 is in `soft_triangles`, to read its edges.
    triangle: u32,
};

@group(0) @binding(5) var<storage, read> soft_nodes: array<SoftNode>;
@group(0) @binding(18) var<storage, read> soft_triangles: array<vec4<f32>>;
@group(0) @binding(23) var<storage, read> soft_instances: array<SoftInstance>;

// The traversal's stack, shared by both levels: a TLAS of 65536 instances is 16 deep and a
// BLAS is built no deeper than 40, and each level down pushes at most one node.
const SOFT_STACK: u32 = 64u;
// What the box test says for a miss.
const SOFT_NO_HIT: f32 = 3.0e38;
// A box's far distance is pushed out by this much, so a ray along a face, or a triangle
// lying flat in a box, isn't lost to rounding.
const SOFT_SLAB_SLACK: f32 = 1.0000005;

// One over a direction, with components too small to divide by taken as tiny ones of the
// same sign, so it stays finite.
fn soft_inverse(d: vec3<f32>) -> vec3<f32> {
    let tiny = select(vec3<f32>(1e-30), vec3<f32>(-1e-30), d < vec3<f32>(0.0));
    return 1.0 / select(d, tiny, abs(d) < vec3<f32>(1e-30));
}

// Where a ray enters a node's box within [tmin, tmax], or SOFT_NO_HIT.
fn soft_slab(n: SoftNode, o: vec3<f32>, inv: vec3<f32>, tmin: f32, tmax: f32) -> f32 {
    let t0 = (n.min - o) * inv;
    let t1 = (n.max - o) * inv;
    let lo = min(t0, t1);
    let hi = max(t0, t1);
    let near = max(max(lo.x, lo.y), max(lo.z, tmin));
    let far = min(min(hi.x, hi.y), hi.z) * SOFT_SLAB_SLACK;
    return select(SOFT_NO_HIT, near, near <= min(far, tmax));
}

fn soft_row(m: array<vec4<f32>, 3>, p: vec3<f32>, w: f32) -> vec3<f32> {
    let q = vec4<f32>(p, w);
    return vec3<f32>(dot(m[0], q), dot(m[1], q), dot(m[2], q));
}

// An instance's object to world, as the hardware's `object_to_world` (4 columns of 3).
fn soft_object_to_world(instance: u32) -> mat4x3<f32> {
    let r = soft_instances[instance].object_to_world;
    return mat4x3<f32>(
        vec3<f32>(r[0].x, r[1].x, r[2].x),
        vec3<f32>(r[0].y, r[1].y, r[2].y),
        vec3<f32>(r[0].z, r[1].z, r[2].z),
        vec3<f32>(r[0].w, r[1].w, r[2].w),
    );
}

// What a ray meets: the nearest triangle with tmin <= t < tmax, or with `any_hit` the first
// found (enough for a shadow). Triangles are hit from either side. The direction needn't be
// normalised; t is counted in it.
fn soft_trace(origin: vec3<f32>, dir: vec3<f32>, tmin: f32, tmax: f32, any_hit: bool) -> SoftHit {
    var result = SoftHit(false, tmax, vec2<f32>(0.0), 0u, 0u, 0u, 0u);
    var stack: array<u32, SOFT_STACK>;
    var sp = 0u;
    var node = soft_nodes[0].a;
    let world_inv = soft_inverse(dir);
    var o = origin;
    var d = dir;
    var inv = world_inv;
    var in_blas = false;
    // How deep the stack was when the ray went into the instance it's in.
    var blas_floor = 0u;
    var inst = 0u;
    var first_triangle = 0u;
    var best = tmax;
    loop {
        let n = soft_nodes[node];
        var descend = false;
        if n.b == 0u {
            let tl = soft_slab(soft_nodes[n.a], o, inv, tmin, best);
            let tr = soft_slab(soft_nodes[n.a + 1u], o, inv, tmin, best);
            if tl < SOFT_NO_HIT && tr < SOFT_NO_HIT {
                // Nearer first; the other waits.
                let left_first = tl <= tr;
                if sp < SOFT_STACK {
                    stack[sp] = select(n.a, n.a + 1u, left_first);
                    sp += 1u;
                }
                node = select(n.a + 1u, n.a, left_first);
                descend = true;
            } else if tl < SOFT_NO_HIT {
                node = n.a;
                descend = true;
            } else if tr < SOFT_NO_HIT {
                node = n.a + 1u;
                descend = true;
            }
        } else if in_blas {
            let first = first_triangle + n.a;
            for (var k = first; k < first + n.b; k++) {
                let v0 = soft_triangles[k * 3u];
                let e1 = soft_triangles[k * 3u + 1u].xyz;
                let e2 = soft_triangles[k * 3u + 2u].xyz;
                // Möller–Trumbore.
                let p = cross(d, e2);
                let det = dot(e1, p);
                if abs(det) < 1e-25 {
                    continue;
                }
                let inv_det = 1.0 / det;
                let s = o - v0.xyz;
                let u = dot(s, p) * inv_det;
                if u < 0.0 || u > 1.0 {
                    continue;
                }
                let q = cross(s, e1);
                let v = dot(d, q) * inv_det;
                if v < 0.0 || u + v > 1.0 {
                    continue;
                }
                let t = dot(e2, q) * inv_det;
                if t >= tmin && t < best {
                    best = t;
                    result = SoftHit(true, t, vec2<f32>(u, v), bitcast<u32>(v0.w), inst, soft_instances[inst].custom, k * 3u);
                    if any_hit {
                        return result;
                    }
                }
            }
        } else {
            // A leaf of the TLAS: one instance. Carry the ray into its space (t stays the
            // same there, the direction not being normalised) and go down its BLAS.
            inst = n.a;
            let instance = soft_instances[inst];
            o = soft_row(instance.world_to_object, origin, 1.0);
            d = soft_row(instance.world_to_object, dir, 0.0);
            inv = soft_inverse(d);
            first_triangle = instance.first_triangle;
            in_blas = true;
            blas_floor = sp;
            node = instance.root;
            descend = true;
        }
        if descend {
            continue;
        }
        // Done with this node: back out of the instance if its BLAS is done too, and take
        // the next node waiting.
        if in_blas && sp == blas_floor {
            in_blas = false;
            o = origin;
            d = dir;
            inv = world_inv;
        }
        if sp == 0u {
            break;
        }
        sp -= 1u;
        node = stack[sp];
    }
    return result;
}
