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
// xy: slope, z: mean of its square, w: height
@group(0) @binding(1) var out: texture_storage_2d_array<rgba16float, write>;

@compute @workgroup_size(8, 8)
fn sum(@builtin(global_invocation_id) id: vec3<u32>) {
    let size = textureDimensions(out);
    if any(id.xy >= size) {
        return;
    }
    let at = (vec2<f32>(id.xy) + 0.5) / vec2<f32>(size);
    var slope = vec2<f32>(0.0);
    var high = 0.0;
    var lost = 0.0;
    for (var i = id.z * EACH; i < (id.z + 1u) * EACH; i++) {
        let wave = waves[i];
        let often = length(wave.times);
        let fine = often / f32(size.x);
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
    textureStore(out, id.xy, id.z, vec4<f32>(slope, dot(slope, slope) + lost, high));
}
