// ---- Light probe bake, where rays are traced. ------------------------------------------------
#import mira::pbr

struct Bake {
    // xyz: the first probe, w: metres between probes
    origin: vec4<f32>,
    // xyz: probe counts, w: rays per probe
    dims: vec4<u32>,
    // x: 0 for the first bounce (hit surfaces lit by the sky), 1 to light them by the probes;
    // y: the first slice along z this dispatch bakes; z: counts passes, to turn the rays;
    // w: 1 where the probes follow the camera, kept wrapped round the textures (see
    // `probe_texel` in pbr.wgsl): the slices are of the textures, not of the grid
    bounce: vec4<u32>,
    // x: how much of what the probe sees now replaces what it saw before (1 for all of it)
    blend: vec4<f32>,
};

@group(1) @binding(0) var<uniform> bake: Bake;
@group(1) @binding(1) var out_mean: texture_storage_3d<rgba16float, write>;
@group(1) @binding(2) var out_x: texture_storage_3d<rgba16float, write>;
@group(1) @binding(3) var out_y: texture_storage_3d<rgba16float, write>;
@group(1) @binding(4) var out_z: texture_storage_3d<rgba16float, write>;

fn pcg(v: u32) -> u32 {
    let state = v * 747796405u + 2891336453u;
    let word = ((state >> ((state >> 28u) + 4u)) ^ state) * 277803737u;
    return (word >> 22u) ^ word;
}

@compute @workgroup_size(4, 4, 4)
fn bake_probes(@builtin(global_invocation_id) invocation: vec3<u32>) {
    let id = invocation + vec3<u32>(0u, 0u, bake.bounce.y);
    if any(id >= bake.dims.xyz) {
        return;
    }
    // Which probe of the grid this texel keeps, and where in the world, wrapped or not.
    let dims = vec3<i32>(bake.dims.xyz);
    let first = vec3<i32>(round(bake.origin.xyz / bake.origin.w));
    var cell = vec3<i32>(id);
    if bake.bounce.w == 1u {
        cell = ((vec3<i32>(id) - first) % dims + dims) % dims;
    }
    let p = bake.origin.xyz + vec3<f32>(cell) * bake.origin.w;
    // Each texel says which place in the world it was traced for (wrapped to 2048, which
    // half floats hold exactly): one now standing for another place starts afresh.
    let place = vec3<f32>(((first + cell) % 2048 + 2048) % 2048);
    let rays = bake.dims.w;
    // Each probe turns its ray pattern a different way, so neighbours' patterns don't line up
    // into streaks.
    // Live probes turn it again every pass, so that over a few passes their rays fill in
    // the gaps between one another.
    let h = pcg(id.x + pcg(id.y + pcg(id.z + pcg(bake.bounce.z))));
    let spin = f32(h & 0xffffu) / 65536.0 * 6.2831853;
    let lean = (f32(h >> 16u) / 65536.0 - 0.5) / f32(rays);

    var mean = vec3<f32>(0.0);
    var gx = vec3<f32>(0.0);
    var gy = vec3<f32>(0.0);
    var gz = vec3<f32>(0.0);
    var backfaces = 0.0;
    for (var i = 0u; i < rays; i++) {
        // Evenly over the sphere: a spherical Fibonacci spiral.
        let y = clamp(1.0 - (2.0 * f32(i) + 1.0) / f32(rays) + lean, -1.0, 1.0);
        let r = sqrt(1.0 - y * y);
        let a = f32(i) * 2.39996323 + spin;
        let dir = vec3<f32>(cos(a) * r, y, sin(a) * r);

        let hit = nearest(p, dir, 0.0, 400.0, 0u);
        var light: vec3<f32>;
        if trace_missed(hit) {
            light = sample_sky(dir, view.fog.w - 3.0);
        } else {
            // Seeing the back of a surface means being inside something.
            if dot(hit_surface(hit).normal, dir) > 0.0 {
                backfaces += 1.0;
            }
            light = shade_hit(hit, p, dir, 6.0, bake.bounce.x == 1u);
        }
        mean += light;
        gx += light * dir.x;
        gy += light * dir.y;
        gz += light * dir.z;
    }
    let n = f32(rays);
    // Radiance ≈ mean + lean · direction, the lean measured as 3/N Σ L·dir.
    let k = 3.0 / n;
    let validity = 1.0 - smoothstep(0.08, 0.2, backfaces / n);
    var now_mean = vec4<f32>(mean / n, validity);
    var now_x = vec4<f32>(gx * k, place.x);
    var now_y = vec4<f32>(gy * k, place.y);
    var now_z = vec4<f32>(gz * k, place.z);
    // Live probes keep most of what they saw before, which averages their rays over passes;
    // not what a texel kept for some other place.
    let texel = vec3<i32>(id);
    let was = vec3<f32>(textureLoad(probe_x, texel, 0).w, textureLoad(probe_y, texel, 0).w, textureLoad(probe_z, texel, 0).w);
    let blend = select(bake.blend.x, 1.0, any(was != place));
    if blend < 1.0 {
        now_mean = mix(textureLoad(probe_mean, texel, 0), now_mean, blend);
        now_x = vec4<f32>(mix(textureLoad(probe_x, texel, 0).rgb, now_x.rgb, blend), place.x);
        now_y = vec4<f32>(mix(textureLoad(probe_y, texel, 0).rgb, now_y.rgb, blend), place.y);
        now_z = vec4<f32>(mix(textureLoad(probe_z, texel, 0).rgb, now_z.rgb, blend), place.z);
    }
    textureStore(out_mean, id, now_mean);
    textureStore(out_x, id, now_x);
    textureStore(out_y, id, now_y);
    textureStore(out_z, id, now_z);
}
