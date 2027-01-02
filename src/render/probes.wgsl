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
    // x: the first row along y this dispatch bakes, y: the row past its last (a phone's
    // budget may trace part of a slice)
    rows: vec4<u32>,
};

@group(1) @binding(0) var<uniform> bake: Bake;
// The probes' tiles (see `probe_tile` in pbr.wgsl), and the lean along each axis.
@group(1) @binding(1) var out_mean: texture_storage_3d<rgba16float, write>;
@group(1) @binding(2) var out_x: texture_storage_3d<rgba16float, write>;
@group(1) @binding(3) var out_y: texture_storage_3d<rgba16float, write>;
@group(1) @binding(4) var out_z: texture_storage_3d<rgba16float, write>;

fn pcg(v: u32) -> u32 {
    let state = v * 747796405u + 2891336453u;
    let word = ((state >> ((state >> 28u) + 4u)) ^ state) * 277803737u;
    return (word >> 22u) ^ word;
}

// How far a probe may be moved from its place in the grid, in spacings along each axis; how
// far it keeps from the surfaces in front of it when it can; and how far it edges away from
// one it is too near, each pass (little enough that it keeps what it saw).
const MOVE_LIMIT = 0.45;
const CLEARANCE = 0.2;
const EDGE = 0.04;
// Directions on the reach map: `PROBE_REACH_SIDE` squared.
const REACH_TEXELS = 36;

@compute @workgroup_size(4, 4, 4)
fn bake_probes(@builtin(global_invocation_id) invocation: vec3<u32>) {
    let id = invocation + vec3<u32>(0u, bake.rows.x, bake.bounce.y);
    if any(id >= bake.dims.xyz) || id.y >= bake.rows.y {
        return;
    }
    // Which probe of the grid this texel keeps, and where in the world, wrapped or not.
    let dims = vec3<i32>(bake.dims.xyz);
    let first = vec3<i32>(round(bake.origin.xyz / bake.origin.w));
    var cell = vec3<i32>(id);
    if bake.bounce.w == 1u {
        cell = ((vec3<i32>(id) - first) % dims + dims) % dims;
    }
    let spacing = bake.origin.w;
    // Each texel says which place in the world it was traced for (wrapped to 2048, which
    // half floats hold exactly): one now standing for another place starts afresh.
    let place = vec3<f32>(((first + cell) % 2048 + 2048) % 2048);
    let texel = vec3<i32>(id);
    let was = textureLoad(probe_mean, probe_tile(texel, 1), 0);
    let same = all(was.xyz == place);
    // Where the probe was moved to, out of the way of walls, the last time it was traced.
    var offset = vec3<f32>(0.0);
    if same {
        offset = vec3<f32>(textureLoad(probe_x, texel, 0).w, textureLoad(probe_y, texel, 0).w, textureLoad(probe_z, texel, 0).w);
    }
    let p = bake.origin.xyz + (vec3<f32>(cell) + offset) * spacing;
    let rays = bake.dims.w;
    // Each probe turns its ray pattern a different way, so neighbours' patterns don't line up
    // into streaks.
    // Live probes turn it again every pass, so that over a few passes their rays fill in
    // the gaps between one another.
    let h = pcg(id.x + pcg(id.y + pcg(id.z + pcg(bake.bounce.z))));
    let spin = f32(h & 0xffffu) / 65536.0 * 6.2831853;
    let lean = (f32(h >> 16u) / 65536.0 - 0.5) / f32(rays);

#ifndef PHONE_LIGHTING
    // For each texel of the reach map: the weight of the rays it gathers, and their distance
    // and its square, weighted. (Not on a phone, whose fragments don't read it.)
    var toward: array<vec3<f32>, REACH_TEXELS>;
    var reach: array<vec3<f32>, REACH_TEXELS>;
    for (var k = 0; k < REACH_TEXELS; k++) {
        toward[k] = probe_reach_direction(vec2<i32>(k % PROBE_REACH_SIDE, k / PROBE_REACH_SIDE));
        reach[k] = vec3<f32>(0.0);
    }
#endif
    var mean = vec3<f32>(0.0);
    var gx = vec3<f32>(0.0);
    var gy = vec3<f32>(0.0);
    var gz = vec3<f32>(0.0);
    var backfaces = 0.0;
    // The nearest back of a surface seen, and the nearest and farthest fronts (the sky the
    // farthest of all), and which way each is.
    var nearest_back = vec4<f32>(0.0, 0.0, 0.0, 1e9);
    var nearest_front = vec4<f32>(0.0, 0.0, 0.0, 1e9);
    var farthest_front = vec4<f32>(0.0, 0.0, 0.0, -1.0);
    for (var i = 0u; i < rays; i++) {
        // Evenly over the sphere: a spherical Fibonacci spiral.
        let y = clamp(1.0 - (2.0 * f32(i) + 1.0) / f32(rays) + lean, -1.0, 1.0);
        let r = sqrt(1.0 - y * y);
        let a = f32(i) * 2.39996323 + spin;
        let dir = vec3<f32>(cos(a) * r, y, sin(a) * r);

        let hit = nearest(p, dir, 0.0, 400.0, 0u);
        var light: vec3<f32>;
        var far = 400.0;
        var back = false;
        if trace_missed(hit) {
            light = sample_sky(dir, view.fog.w - 3.0);
        } else {
            far = hit.t;
            // Seeing the back of a surface means being inside something.
            back = dot(hit_surface(hit).normal, dir) > 0.0;
            light = shade_hit(hit, p, dir, 6.0, bake.bounce.x == 1u);
        }
        if back {
            backfaces += 1.0;
            if far < nearest_back.w {
                nearest_back = vec4<f32>(dir, far);
            }
        } else {
            if far < nearest_front.w {
                nearest_front = vec4<f32>(dir, far);
            }
            if far > farthest_front.w {
                farthest_front = vec4<f32>(dir, far);
            }
        }
        mean += light;
        gx += light * dir.x;
        gy += light * dir.y;
        gz += light * dir.z;
#ifndef PHONE_LIGHTING
        // What lies past the back of a surface is hidden from the probe however far off the
        // surface is: counted as nearer. Each direction of the map gathers the rays within
        // about fifteen degrees of it (cosine to the 32nd).
        let d = min(far / spacing, PROBE_REACH) * select(1.0, 0.2, back);
        for (var k = 0; k < REACH_TEXELS; k++) {
            let c = max(dot(toward[k], dir), 0.0);
            let c2 = c * c;
            let c4 = c2 * c2;
            let c8 = c4 * c4;
            let c16 = c8 * c8;
            let w = c16 * c16;
            reach[k] += vec3<f32>(w, w * d, w * d * d);
        }
#endif
    }
    let n = f32(rays);

    // Moves the probe out of the way of walls, a little each pass and never out of its own
    // cell, as DDGI does. Inside something, it goes through the nearest back of a surface to
    // the open beyond; too near the front of one, toward where it sees farthest; well clear of
    // everything, back toward its place in the grid.
    var moved = offset;
    let clear = nearest_front.w / spacing;
    if backfaces / n > 0.25 {
        moved = offset + nearest_back.xyz * (nearest_back.w / spacing + CLEARANCE * 0.5);
    } else if clear < CLEARANCE {
        if farthest_front.w > 0.0 && dot(nearest_front.xyz, farthest_front.xyz) <= 0.0 {
            moved = offset + farthest_front.xyz * min(farthest_front.w / spacing, EDGE);
        }
    } else if clear > CLEARANCE + length(offset) && length(offset) > 0.0 {
        moved = offset - normalize(offset) * min(clear - CLEARANCE, length(offset));
    }
    if any(abs(moved) >= vec3<f32>(MOVE_LIMIT)) {
        moved = offset;
    }
    // A probe moved far enough that what it saw before was of another place starts afresh
    // next time.
    let jumped = length(moved - offset) > 0.05;

    // Radiance ≈ mean + lean · direction, the lean measured as 3/N Σ L·dir.
    let k = 3.0 / n;
    let validity = 1.0 - smoothstep(0.08, 0.2, backfaces / n);
    var now_mean = vec4<f32>(mean / n, validity);
    var now_x = gx * k;
    var now_y = gy * k;
    var now_z = gz * k;
    // Live probes keep most of what they saw before, which averages their rays over passes;
    // not what a texel kept for some other place, or for where the probe stood before it was
    // moved.
    let blend = select(bake.blend.x, 1.0, !same || was.w > 0.5);
    if blend < 1.0 {
        now_mean = mix(textureLoad(probe_mean, probe_tile(texel, 0), 0), now_mean, blend);
        now_x = mix(textureLoad(probe_x, texel, 0).rgb, now_x, blend);
        now_y = mix(textureLoad(probe_y, texel, 0).rgb, now_y, blend);
        now_z = mix(textureLoad(probe_z, texel, 0).rgb, now_z, blend);
    }
    textureStore(out_mean, probe_tile(texel, 0), now_mean);
    textureStore(out_mean, probe_tile(texel, 1), vec4<f32>(place, select(0.0, 1.0, jumped)));
    textureStore(out_x, id, vec4<f32>(now_x, moved.x));
    textureStore(out_y, id, vec4<f32>(now_y, moved.y));
    textureStore(out_z, id, vec4<f32>(now_z, moved.z));
#ifndef PHONE_LIGHTING
    // How far the rays went, two directions to a texel; a direction none of this pass's rays
    // came near keeps what it had.
    for (var pair = 0; pair < REACH_TEXELS / 2; pair++) {
        let at = probe_tile(texel, 2 + pair);
        let before = textureLoad(probe_mean, at, 0);
        var now = before;
        let a = reach[pair * 2];
        let b = reach[pair * 2 + 1];
        if a.x > 1e-4 {
            now = vec4<f32>(a.yz / a.x, now.zw);
        }
        if b.x > 1e-4 {
            now = vec4<f32>(now.xy, b.yz / b.x);
        }
        if blend < 1.0 {
            now = mix(before, now, blend);
        } else {
            // Nothing kept to fall back on: a direction no ray came near counts as open.
            if a.x <= 1e-4 {
                now = vec4<f32>(PROBE_REACH, PROBE_REACH * PROBE_REACH, now.zw);
            }
            if b.x <= 1e-4 {
                now = vec4<f32>(now.xy, PROBE_REACH, PROBE_REACH * PROBE_REACH);
            }
        }
        textureStore(out_mean, at, now);
    }
#endif
}
