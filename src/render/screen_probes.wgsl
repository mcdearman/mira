// ---- Screen probes: the light arriving at what the last frame showed, a probe a tile. ------
// See screen_probes.rs. Built where rays are traced, in hardware or in software.
#import mira::pbr

struct Gather {
    // From a place in the last frame's picture and a depth there (as the near plane is 1) to
    // where that is from the last frame's camera: the inverse of its view-projection times a
    // move to the camera, so that what is near is found without losing precision far out.
    back: mat4x4<f32>,
    // The camera of the frame before that, whose picture the probes kept last frame are laid
    // out over.
    history_view_proj: mat4x4<f32>,
    // Where the last frame's camera stood, and which way it looked: the depth kept is how far
    // along that way each surface was.
    eye: vec4<f32>,
    forward: vec4<f32>,
    // x: the side of a tile in pixels, y: rays a probe, z: a number for the frame, w: 1 where
    // the probes kept last frame may be blended with
    settings: vec4<u32>,
    // x: how many times brighter than the light a probe steadily sees one ray's may be (0 for
    // no limit), y: how many tiles out each way the light is smoothed, z: the most frames a
    // probe's light is the mean of this frame, w: the most while the camera moves
    tuning: vec4<f32>,
};

@group(1) @binding(0) var<uniform> gather: Gather;
// How far off each surface of the last frame was (see keep_depth.wgsl): 1e6 for the sky.
@group(1) @binding(1) var kept_depth: texture_2d<f32>;
// Layer 0 the probes' light as gathered, layer 1 their places: as `screen_probes` in pbr.wgsl.
@group(1) @binding(2) var gathered: texture_storage_2d_array<rgba32float, write>;
// For smoothing: what was just gathered, and the light smoothed.
@group(1) @binding(3) var just_gathered: texture_2d_array<f32>;
@group(1) @binding(4) var smoothed: texture_storage_2d<rgba32float, write>;

// How many times the rays a probe traces where it has nothing to blend with though the probes
// kept last frame were there to look in: what has just come into view, or a probe that has
// moved onto another surface of its tile. A few tiles a frame, so the cost is small, and they
// start out less noisy.
const FRESH_RAYS: u32 = 4u;

// The light a probe gathered, before smoothing: what the next frame blends with.
fn screen_probe_history(tile: vec2<i32>) -> vec4<f32> {
    return textureLoad(screen_probes, tile, 2, 0);
}

fn gather_hash(v: u32) -> u32 {
    let state = v * 747796405u + 2891336453u;
    let word = ((state >> ((state >> 28u) + 4u)) ^ state) * 277803737u;
    return (word >> 22u) ^ word;
}

fn gather_basis(n: vec3<f32>) -> mat3x3<f32> {
    let up = select(vec3<f32>(0.0, 1.0, 0.0), vec3<f32>(1.0, 0.0, 0.0), abs(n.y) > 0.99);
    let t = normalize(cross(up, n));
    return mat3x3<f32>(t, cross(n, t), n);
}

fn kept_at(pixel: vec2<i32>, size: vec2<i32>) -> f32 {
    return textureLoad(kept_depth, clamp(pixel, vec2<i32>(0), size - 1), 0).r;
}

// Where the surface at a pixel of the last frame was, from that frame's camera.
fn seen_from_eye(pixel: vec2<i32>, size: vec2<i32>, depth: f32) -> vec3<f32> {
    let uv = (vec2<f32>(pixel) + 0.5) / vec2<f32>(size);
    let ndc = vec2<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0);
    // Two points along the line of sight through it, and then as far along as the depth says:
    // how far along the camera's way a point is changes evenly along the line.
    let a4 = gather.back * vec4<f32>(ndc, 1.0, 1.0);
    let b4 = gather.back * vec4<f32>(ndc, 0.5, 1.0);
    let a = a4.xyz / a4.w;
    let b = b4.xyz / b4.w;
    let fa = dot(a, gather.forward.xyz);
    let fb = dot(b, gather.forward.xyz);
    return a + (b - a) * ((depth - fa) / (fb - fa));
}

@compute @workgroup_size(8, 8)
fn gather_light(@builtin(global_invocation_id) id: vec3<u32>) {
    let tiles = textureDimensions(gathered);
    if any(id.xy >= tiles) {
        return;
    }
    let tile_id = vec2<i32>(id.xy);
    let side = i32(gather.settings.x);
    let size = vec2<i32>(textureDimensions(kept_depth));
    // A pixel of the tile, another each frame, so that over frames the probe stands on all
    // of what the tile shows.
    let h = gather_hash(id.x + gather_hash(id.y + gather_hash(gather.settings.z)));
    let within = vec2<i32>(i32(h % u32(side)), i32((h >> 8u) % u32(side)));
    let pixel = min(tile_id * side + within, size - 1);
    let depth = kept_at(pixel, size);
    if depth > 1e5 || depth <= 0.0 {
        // The sky: no surface to light.
        textureStore(gathered, tile_id, 0, vec4<f32>(0.0));
        textureStore(gathered, tile_id, 1, vec4<f32>(0.0));
        return;
    }
    let c = seen_from_eye(pixel, size, depth);
    // Which way it faces, from the neighbours on whichever side lies nearer in depth, so that
    // an edge doesn't bend it toward what is behind.
    let right = kept_at(pixel + vec2<i32>(1, 0), size);
    let left = kept_at(pixel - vec2<i32>(1, 0), size);
    let below = kept_at(pixel + vec2<i32>(0, 1), size);
    let above = kept_at(pixel - vec2<i32>(0, 1), size);
    var across: vec3<f32>;
    if abs(right - depth) < abs(left - depth) {
        across = seen_from_eye(pixel + vec2<i32>(1, 0), size, right) - c;
    } else {
        across = c - seen_from_eye(pixel - vec2<i32>(1, 0), size, left);
    }
    var down: vec3<f32>;
    if abs(below - depth) < abs(above - depth) {
        down = seen_from_eye(pixel + vec2<i32>(0, 1), size, below) - c;
    } else {
        down = c - seen_from_eye(pixel - vec2<i32>(0, 1), size, above);
    }
    var n = cross(across, down);
    let away = length(c);
    let lone = (abs(right - depth) > 1e4 && abs(left - depth) > 1e4) || (abs(below - depth) > 1e4 && abs(above - depth) > 1e4);
    if lone || dot(n, n) < 1e-20 {
        n = -c;
    }
    n = normalize(n);
    if dot(n, c) > 0.0 {
        n = -n;
    }
    let p = gather.eye.xyz + c;

    // The probe kept last frame for the same surface, where the camera then saw it: blended
    // with, so that the few rays a frame average out over frames.
    var found = vec4<f32>(0.0);
    if gather.settings.w == 1u {
        let was = gather.history_view_proj * vec4<f32>(p, 1.0);
        if was.w > 1e-3 {
            let uv = vec2<f32>(was.x / was.w * 0.5 + 0.5, 0.5 - was.y / was.w * 0.5);
            let at = uv * vec2<f32>(size) / f32(side) - 0.5;
            let base = vec2<i32>(floor(at));
            let kept = vec2<i32>(textureDimensions(screen_probes));
            // Across a tile, as far as the picture goes there.
            let reach = 0.25 + away * f32(side) * 2.0 / f32(size.y);
            var best = reach;
            for (var k = 0; k < 4; k++) {
                let tile = base + vec2<i32>(k & 1, k >> 1);
                if any(tile < vec2<i32>(0)) || any(tile >= kept) {
                    continue;
                }
                let before = screen_probe_history(tile);
                if before.w <= 0.0 {
                    continue;
                }
                let place = screen_probe_place(tile);
                let normal = screen_probe_normal(place.w);
                let off_plane = abs(dot(normal, p - place.xyz));
                let apart = length(p - place.xyz);
                if dot(normal, n) > 0.9 && off_plane < 0.05 + away * 0.02 && apart < best {
                    best = apart;
                    found = before;
                }
            }
        }
    }

    // The most light one ray may bring back: a few times what the probe steadily sees, the
    // world probes' light here or its own over the last frames, whichever is more. A bright
    // thing that fills much of what the probe faces raises both, so is hardly kept down; one
    // ray that happens on a small bright thing (the sun-lit sky between roofs, a sun-lit
    // wall far off) no longer makes the tile sparkle. Where the light has just grown, the
    // probe's own light catches up over a few frames.
    let steady = max(luminance3(probe_irradiance(p, n)), select(0.0, luminance3(found.rgb), found.w > 0.0));
    let most = select(1e30, max(steady, 1e-3) * gather.tuning.x, gather.tuning.x > 0.0);

    // Rays over the hemisphere, as many toward each way as light from it counts for (cosine
    // weighted): the mean of what they bring back is then the irradiance over π.
    let frame = gather_basis(n);
    let origin = p + n * (0.02 + away * 0.002);
    let fresh = gather.settings.w == 1u && found.w <= 0.0;
    let rays = select(max(gather.settings.y, 1u), min(max(gather.settings.y, 1u) * FRESH_RAYS, 256u), fresh);
    let spin = f32(h & 0xffffu) / 65536.0;
    let turn = f32(gather_hash(h) & 0xffffu) / 65536.0;
    var sum = vec3<f32>(0.0);
    for (var i = 0u; i < rays; i++) {
        let u = fract((f32(i) + 0.5) / f32(rays) + spin);
        let phi = fract(f32(i) * 0.618034 + turn) * 6.2831853;
        let r = sqrt(u);
        let dir = frame * vec3<f32>(cos(phi) * r, sin(phi) * r, sqrt(1.0 - u));
        let hit = nearest(origin, dir, 0.0, 400.0, 0u);
        var seen: vec3<f32>;
        if trace_missed(hit) {
            seen = sample_sky(dir, view.fog.w - 3.0);
        } else {
            // Lit by the world probes as they stand, so light keeps bouncing.
            seen = shade_hit(hit, origin, dir, 6.0, true);
        }
        // Kept down as a whole, so that its colour stays.
        let bright = luminance3(seen);
        sum += seen * min(1.0, most / max(bright, 1e-8));
    }
    var light = vec4<f32>(sum / f32(rays), 1.0);
    if found.w > 0.0 {
        let count = min(found.w + 1.0, gather.tuning.z);
        light = vec4<f32>(mix(found.rgb, light.rgb, 1.0 / count), count);
    }
    textureStore(gathered, tile_id, 0, light);
    textureStore(gathered, tile_id, 1, vec4<f32>(p, pack_screen_normal(n)));
}

// ---- Smoothing: each tile's light blended with its neighbours' on the same surface. -------

// The light of the tiles around each one, out to `tuning.y` tiles each way, blended with its
// own: nearer tiles count for more, as do ones that have gathered over more frames, and only
// tiles whose probes stand on the same plane facing the same way count at all (the test
// shading makes), so that the light of a wall doesn't spread onto the floor before it.
@compute @workgroup_size(8, 8)
fn smooth_light(@builtin(global_invocation_id) id: vec3<u32>) {
    let tiles = vec2<i32>(textureDimensions(smoothed));
    let tile = vec2<i32>(id.xy);
    if any(tile >= tiles) {
        return;
    }
    let own = textureLoad(just_gathered, tile, 0, 0);
    if own.w <= 0.0 {
        // The sky.
        textureStore(smoothed, tile, own);
        return;
    }
    let place = textureLoad(just_gathered, tile, 1, 0);
    let normal = screen_probe_normal(place.w);
    let away = length(place.xyz - gather.eye.xyz);
    let slack = 0.04 + away * 0.015;
    let out = i32(gather.tuning.y);
    // Falling to about a quarter at the edge of the reach.
    let spread = 2.0 * 0.36 * f32(out * out) + 1e-3;
    var sum = vec3<f32>(0.0);
    var weight = 0.0;
    var frames = 0.0;
    for (var dy = -out; dy <= out; dy++) {
        for (var dx = -out; dx <= out; dx++) {
            let at = tile + vec2<i32>(dx, dy);
            if any(at < vec2<i32>(0)) || any(at >= tiles) {
                continue;
            }
            let light = textureLoad(just_gathered, at, 0, 0);
            if light.w <= 0.0 {
                continue;
            }
            let there = textureLoad(just_gathered, at, 1, 0);
            let facing_there = screen_probe_normal(there.w);
            // Each on the other's plane, so that neither a step nor a fold is smoothed over.
            let off_plane = max(abs(dot(normal, there.xyz - place.xyz)), abs(dot(facing_there, place.xyz - there.xyz)));
            let same_plane = 1.0 - smoothstep(slack, slack * 3.0, off_plane);
            let facing = smoothstep(0.8, 0.95, dot(normal, facing_there));
            let near = exp(-f32(dx * dx + dy * dy) / spread);
            let gathered_over = saturate(light.w / gather.tuning.w);
            let w = near * same_plane * facing * gathered_over;
            sum += light.rgb * w;
            weight += w;
            frames += light.w * w;
        }
    }
    // The tile itself always counts, so the weight is never nothing. Its light is now the
    // blend of all these, so it can be trusted as far as they could: a probe that has just
    // come into view among ones that have gathered for a while no longer counts as new.
    let trusted = max(own.w, frames / max(weight, 1e-8));
    textureStore(smoothed, tile, vec4<f32>(sum / max(weight, 1e-8), trusted));
}
