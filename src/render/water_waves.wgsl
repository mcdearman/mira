// Sums the waves of each tile, for one of its sizes: see waves.rs.
//
// Each size of the picture holds only the waves it can show. What it leaves out is not lost: the
// third number is the mean of the square of the slope, with that of the waves left out added. Less
// the square of the mean slope, however the two are blended, it is how rough the water looks.

struct Wave {
    times: vec2<f32>,
    phase: f32,
    lean: f32,
    high: f32,
    pad_a: f32,
    pad_b: vec2<f32>,
};

const EACH: u32 = 44u;

@group(0) @binding(0) var<storage, read> waves: array<Wave>;

// xy: slope, z: mean of its square, w: height, at a dot of a picture so many dots across
fn summed(dot_: vec2<u32>, across: u32, layer: u32) -> vec4<f32> {
    let at = (vec2<f32>(dot_) + 0.5) / f32(across);
    var slope = vec2<f32>(0.0);
    var high = 0.0;
    var lost = 0.0;
    for (var i = layer * EACH; i < (layer + 1u) * EACH; i++) {
        let wave = waves[i];
        let often = length(wave.times);
        let fine = often / f32(across);
        // All of those with ten squares to a wave, and none with less than two.
        let shown = exp(-60.0 * fine * fine * fine * fine) * step(fine, 0.5);
        lost += 0.5 * wave.lean * wave.lean * (1.0 - shown * shown);
        if shown < 0.003 {
            continue;
        }
        let turn = 6.2831853 * fract(dot(wave.times, at)) + wave.phase;
        slope += wave.times / often * (wave.lean * shown * cos(turn));
        high += wave.high * shown * sin(turn);
    }
    return vec4<f32>(slope, dot(slope, slope) + lost, high);
}

// The one or the other, as the card can: see `Gpu::draws_pictures`.
#ifdef DRAWN
struct Drawn {
    @builtin(position) at: vec4<f32>,
    // x: how many dots across, y: which layer
    @location(0) @interpolate(flat) which: vec2<u32>,
};

// Which size and which layer are told by the number of the instance: sixteen times the size's
// power of two, and the layer.
@vertex
fn whole(@builtin(vertex_index) i: u32, @builtin(instance_index) which: u32) -> Drawn {
    let at = vec4<f32>(f32(i & 1u) * 4.0 - 1.0, f32(i >> 1u) * 4.0 - 1.0, 0.0, 1.0);
    return Drawn(at, vec2<u32>(1u << (which >> 4u), which & 15u));
}

@fragment
fn sum(in: Drawn) -> @location(0) vec4<f32> {
    return summed(vec2<u32>(in.at.xy), in.which.x, in.which.y);
}
#else
@group(0) @binding(1) var out: texture_storage_2d_array<rgba16float, write>;

@compute @workgroup_size(8, 8)
fn sum(@builtin(global_invocation_id) id: vec3<u32>) {
    let size = textureDimensions(out);
    if all(id.xy < size) {
        textureStore(out, id.xy, id.z, summed(id.xy, size.x, id.z));
    }
}
#endif
