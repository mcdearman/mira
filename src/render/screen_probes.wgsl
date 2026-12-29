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
};

@group(1) @binding(0) var<uniform> gather: Gather;
// How far off each surface of the last frame was (see keep_depth.wgsl): 1e6 for the sky.
@group(1) @binding(1) var kept_depth: texture_2d<f32>;
// Layer 0 the probes' light, layer 1 their places: as `screen_probes` in pbr.wgsl.
@group(1) @binding(2) var gathered: texture_storage_2d_array<rgba32float, write>;

// The most frames a probe's light is the mean of: after that each frame's rays count for an
// eighth, so the light keeps up within a few frames when it changes.
const MOST_GATHERED: f32 = 8.0;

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

    // Rays over the hemisphere, as many toward each way as light from it counts for (cosine
    // weighted): the mean of what they bring back is then the irradiance over π.
    let frame = gather_basis(n);
    let origin = p + n * (0.02 + away * 0.002);
    let rays = max(gather.settings.y, 1u);
    let spin = f32(h & 0xffffu) / 65536.0;
    let turn = f32(gather_hash(h) & 0xffffu) / 65536.0;
    var sum = vec3<f32>(0.0);
    for (var i = 0u; i < rays; i++) {
        let u = fract((f32(i) + 0.5) / f32(rays) + spin);
        let phi = fract(f32(i) * 0.618034 + turn) * 6.2831853;
        let r = sqrt(u);
        let dir = frame * vec3<f32>(cos(phi) * r, sin(phi) * r, sqrt(1.0 - u));
        let hit = nearest(origin, dir, 0.0, 400.0, 0u);
        if trace_missed(hit) {
            sum += sample_sky(dir, view.fog.w - 3.0);
        } else {
            // Lit by the world probes as they stand, so light keeps bouncing.
            sum += shade_hit(hit, origin, dir, 6.0, true);
        }
    }
    var light = vec4<f32>(sum / f32(rays), 1.0);

    // The probe kept last frame for the same surface, where the camera then saw it: blended
    // with, so that the few rays a frame average out over frames.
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
            var found = vec4<f32>(0.0);
            for (var k = 0; k < 4; k++) {
                let tile = base + vec2<i32>(k & 1, k >> 1);
                if any(tile < vec2<i32>(0)) || any(tile >= kept) {
                    continue;
                }
                let before = screen_probe_light(tile);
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
            if found.w > 0.0 {
                let count = min(found.w + 1.0, MOST_GATHERED);
                light = vec4<f32>(mix(found.rgb, light.rgb, 1.0 / count), count);
            }
        }
    }
    textureStore(gathered, tile_id, 0, light);
    textureStore(gathered, tile_id, 1, vec4<f32>(p, pack_screen_normal(n)));
}
