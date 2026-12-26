// Light on the bottom: a net of sunlight is let down through the waves of the two smallest tiles,
// each knot of it bent by how the water leans there, and is brighter where it has drawn together
// (after Evan Wallace's). It is the light that lands at a depth, by where it would have landed
// through a flat surface; one is plain sunlight. See water.rs.

struct Fall {
    // xyz: toward the sun, by the water's own plane; w: how deep the bottom is, in metres
    sun: vec4<f32>,
    // x: how wide the tile is, y: how often the smaller one goes into it, z: how much of the
    // waves there is, w: how many knots there are to a side
    tile: vec4<f32>,
};

@group(0) @binding(0) var<uniform> fall: Fall;
@group(0) @binding(1) var waves: texture_2d_array<f32>;
@group(0) @binding(2) var wave_sampler: sampler;

struct Out {
    @builtin(position) clip: vec4<f32>,
    @location(0) from_: vec2<f32>,
};

const EDGE: f32 = 0.08;
// How many squares the picture has to a side: `NET` in water.rs.
const SIZE: u32 = 512u;

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> Out {
    let knots = u32(fall.tile.w);
    let square = i / 6u;
    let corner = array<vec2<u32>, 6>(vec2<u32>(0u, 0u), vec2<u32>(1u, 0u), vec2<u32>(0u, 1u), vec2<u32>(0u, 1u), vec2<u32>(1u, 0u), vec2<u32>(1u, 1u))[i % 6u];
    // A little beyond the tile, for what is bent in over its edges.
    let at = vec2<f32>(vec2<u32>(square % knots, square / knots) + corner) / f32(knots) * (1.0 + 2.0 * EDGE) - EDGE;
    let slope = (textureSampleLevel(waves, wave_sampler, at, 1, 0.0).xy + textureSampleLevel(waves, wave_sampler, at * fall.tile.y, 0, 1.0).xy) * fall.tile.z;
    let n = normalize(vec3<f32>(-slope.x, 1.0, -slope.y));
    let bent = refract(-fall.sun.xyz, n, 0.75);
    let plain = refract(-fall.sun.xyz, vec3<f32>(0.0, 1.0, 0.0), 0.75);
    let aside = (bent.xz / -bent.y - plain.xz / -plain.y) * fall.sun.w / fall.tile.x;
    let to = at + clamp(aside, vec2<f32>(-EDGE), vec2<f32>(EDGE));
    var out: Out;
    out.clip = vec4<f32>(to.x * 2.0 - 1.0, 1.0 - to.y * 2.0, 0.5, 1.0);
    out.from_ = at;
    return out;
}

@fragment
fn fs_main(in: Out) -> @location(0) vec4<f32> {
    let a = dpdx(in.from_);
    let b = dpdy(in.from_);
    // How much of the surface sent its light to this one square of the picture.
    let light = abs(a.x * b.y - a.y * b.x) * f32(SIZE) * f32(SIZE);
    return vec4<f32>(min(light, 24.0), 0.0, 0.0, 1.0);
}
