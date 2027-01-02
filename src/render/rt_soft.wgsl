// Rays traced without ray-tracing hardware, as the module `mira::pbr::soft`: for cards that
// have no ray queries (Metal, DirectX 12, most phones), the light probes trace their rays
// through the hierarchies `soft_bvh.rs` packs, in an ordinary compute shader. It answers the
// questions `probes.wgsl` asks of `rt_on.wgsl` (`nearest`, `trace_missed`, `hit_surface`,
// `shade_hit`) with what the software trace finds. Surfaces on the screen are still lit the
// way `rt_off.wgsl` lights them, and read the probes as it does; only the probes trace.
#import mira::soft_bvh

const RAY_FLAG_TERMINATE_ON_FIRST_HIT: u32 = 4u;

// What a ray met, as the hardware's ray query says it.
struct TraceHit {
    hit: bool,
    t: f32,
    barycentrics: vec2<f32>,
    primitive_index: u32,
    instance: u32,
    instance_custom_data: u32,
    // Where the triangle is in `soft_triangles`.
    triangle: u32,
};

// How a traced surface looks: as `HitInstance` in `rt_on.wgsl`. Without the array of every
// texture, a surface's colour is its material's times the mean of its texture.
struct HitInstance {
    color: vec4<f32>,
    emissive: vec4<f32>,
    geometry: u32,
    texture: u32,
    roughness: f32,
    metallic: f32,
};

@group(0) @binding(9) var<storage, read> hit_instances: array<HitInstance>;

fn trace_missed(hit: TraceHit) -> bool {
    return !hit.hit;
}

fn nearest(origin: vec3<f32>, dir: vec3<f32>, tmin: f32, tmax: f32, flags: u32) -> TraceHit {
    let found = soft_trace(origin, dir, tmin, tmax, (flags & RAY_FLAG_TERMINATE_ON_FIRST_HIT) != 0u);
    return TraceHit(found.hit, found.t, found.barycentrics, found.primitive_index, found.instance, found.custom, found.triangle);
}

fn occluded(origin: vec3<f32>, dir: vec3<f32>, tmax: f32) -> bool {
    return soft_trace(origin, dir, 0.0, tmax, true).hit;
}

struct HitSurface {
    // The triangle's own normal, in world space; it may face away from the ray.
    normal: vec3<f32>,
    material: HitInstance,
};

fn hit_surface(hit: TraceHit) -> HitSurface {
    let inst = soft_instances[hit.instance];
    // The triangle's own normal, from its edges: without the mesh's normals, flat shading.
    let base = hit.triangle;
    let e1 = soft_triangles[base + 1u].xyz;
    let e2 = soft_triangles[base + 2u].xyz;
    let n_object = cross(e1, e2);
    // Normals go by the inverse transpose: the rows of world to object, as columns.
    let w = inst.world_to_object;
    let n = vec3<f32>(w[0].x, w[1].x, w[2].x) * n_object.x + vec3<f32>(w[0].y, w[1].y, w[2].y) * n_object.y + vec3<f32>(w[0].z, w[1].z, w[2].z) * n_object.z;
    return HitSurface(normalize(n), hit_instances[hit.instance_custom_data]);
}

// The light leaving a surface a ray has hit: as `shade_hit` in `rt_on.wgsl`, with its
// material's flat colour.
fn shade_hit(hit: TraceHit, origin: vec3<f32>, dir: vec3<f32>, lod: f32, bounce: bool) -> vec3<f32> {
    let surface = hit_surface(hit);
    let inst = surface.material;
    var n = surface.normal;
    if dot(n, dir) > 0.0 {
        n = -n;
    }
    let albedo = inst.color.rgb * (1.0 - inst.metallic * 0.7);
    let at = origin + dir * hit.t;
    let l = view.sun_direction.xyz;
    let lit = select(0.0, 1.0, dot(n, l) > 0.0 && !occluded(at + n * 0.02, l, 600.0));
    let sun = view.sun_color.rgb * saturate(dot(n, l)) * lit / PI;
    var around = sky_irradiance(n) * 0.6;
    if bounce {
        around = probe_irradiance_from(at, n, true) + view.ambient.rgb;
    }
    return albedo * (sun + around) + inst.emissive.rgb;
}
