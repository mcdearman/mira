// A depth pyramid: the picture's depth made smaller level by level, each texel keeping the
// farthest depth of the texels it covers, so that anything nearer than a texel's value might
// be seen there and anything farther is hidden everywhere it covers. See `gpu::DepthPyramid`.
//
// Level 0 is half the depth's size, and each level half the one before, rounded down as a
// texture's levels are. Where a level's width or height is odd, its last column or row is
// folded into the last texel of the next level, which then covers three columns or rows. So a
// texel of one level covers every texel of the level before that it overlaps, and the texel of
// level n covering the depth's pixel p is min(p >> (n + 1), size of level n - 1): nothing is
// ever left out at an odd edge.
//
// Which depth is the farthest depends on the depth: with the main camera's reversed depth (1
// at the near plane, 0 at infinity) it is the smallest, with the shadows' ordinary depth (0
// near, 1 far) the largest. Each pass has an entry point for each.
//
// One dispatch a level, a thread for each texel made:
// - `first_*` reads the depth itself (`first_*_samples` a depth of several samples, all of
//   which count) and writes level 0;
// - `down_*` reads one level and writes the next.

@group(0) @binding(0) var depth: texture_depth_2d;
@group(0) @binding(1) var depth_samples: texture_depth_multisampled_2d;
@group(0) @binding(2) var level: texture_2d<f32>;
@group(0) @binding(3) var next: texture_storage_2d<r32float, write>;

fn farther(a: f32, b: f32, reversed: bool) -> f32 {
    return select(max(a, b), min(a, b), reversed);
}

// The first and last texels (inclusive) of a level `src` wide that texel `x` of the next
// level, `dst` wide, covers: two, or three for the last one when `src` is odd, or the one
// there is when `src` is 1.
fn covered(x: u32, dst: u32, src: u32) -> vec2<u32> {
    let first = min(2u * x, src - 1u);
    let last = select(min(2u * x + 1u, src - 1u), src - 1u, x == dst - 1u);
    return vec2<u32>(first, last);
}

struct Span {
    x: vec2<u32>,
    y: vec2<u32>,
    inside: bool,
}

fn span(at: vec2<u32>, src: vec2<u32>) -> Span {
    let dst = textureDimensions(next);
    return Span(covered(at.x, dst.x, src.x), covered(at.y, dst.y, src.y), all(at < dst));
}

fn first(at: vec2<u32>, reversed: bool) {
    let s = span(at, textureDimensions(depth));
    if !s.inside {
        return;
    }
    var kept = textureLoad(depth, vec2<u32>(s.x.x, s.y.x), 0);
    for (var y = s.y.x; y <= s.y.y; y++) {
        for (var x = s.x.x; x <= s.x.y; x++) {
            kept = farther(kept, textureLoad(depth, vec2<u32>(x, y), 0), reversed);
        }
    }
    textureStore(next, at, vec4<f32>(kept, 0.0, 0.0, 0.0));
}

fn first_samples(at: vec2<u32>, reversed: bool) {
    let s = span(at, textureDimensions(depth_samples));
    if !s.inside {
        return;
    }
    let samples = textureNumSamples(depth_samples);
    var kept = textureLoad(depth_samples, vec2<u32>(s.x.x, s.y.x), 0);
    for (var y = s.y.x; y <= s.y.y; y++) {
        for (var x = s.x.x; x <= s.x.y; x++) {
            for (var i = 0u; i < samples; i++) {
                kept = farther(kept, textureLoad(depth_samples, vec2<u32>(x, y), i), reversed);
            }
        }
    }
    textureStore(next, at, vec4<f32>(kept, 0.0, 0.0, 0.0));
}

fn down(at: vec2<u32>, reversed: bool) {
    let s = span(at, textureDimensions(level));
    if !s.inside {
        return;
    }
    var kept = textureLoad(level, vec2<u32>(s.x.x, s.y.x), 0).r;
    for (var y = s.y.x; y <= s.y.y; y++) {
        for (var x = s.x.x; x <= s.x.y; x++) {
            kept = farther(kept, textureLoad(level, vec2<u32>(x, y), 0).r, reversed);
        }
    }
    textureStore(next, at, vec4<f32>(kept, 0.0, 0.0, 0.0));
}

@compute @workgroup_size(8, 8)
fn first_reversed(@builtin(global_invocation_id) id: vec3<u32>) {
    first(id.xy, true);
}

@compute @workgroup_size(8, 8)
fn first_ordinary(@builtin(global_invocation_id) id: vec3<u32>) {
    first(id.xy, false);
}

@compute @workgroup_size(8, 8)
fn first_reversed_samples(@builtin(global_invocation_id) id: vec3<u32>) {
    first_samples(id.xy, true);
}

@compute @workgroup_size(8, 8)
fn first_ordinary_samples(@builtin(global_invocation_id) id: vec3<u32>) {
    first_samples(id.xy, false);
}

@compute @workgroup_size(8, 8)
fn down_reversed(@builtin(global_invocation_id) id: vec3<u32>) {
    down(id.xy, true);
}

@compute @workgroup_size(8, 8)
fn down_ordinary(@builtin(global_invocation_id) id: vec3<u32>) {
    down(id.xy, false);
}
