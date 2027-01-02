// Shared by every pipeline that draws into the main pass: the view, the sky, the sun and its
// shadows, and physically based shading. A shader takes it in with `#import mira::pbr`,
// which makes everything below available to it at group 0.
#import mira::passage

const PI: f32 = 3.14159265;
const CASCADES: u32 = 4u;

// A sky that goes with the hour (`mira.Sky`, see `sky/mod.rs`), all noughts where there is none.
struct Heavens {
    // Which layers of the sky's texture its two pictures are on, z: how far it is from the one
    // to the other, and w: 1 where there is such a sky
    pictures: vec4<f32>,
    // xy: the finest mip each of them has, z: the layer a neighbour world is on, or less than
    // nought for none, w: how large the sun looks
    sizes: vec4<f32>,
    // How far the wind has carried the clouds since each was painted, in heights of theirs
    carried: vec4<f32>,
    // Toward the sun. w: how bright the stars are
    sun: vec4<f32>,
    // Its light at the ground. w: how large the moon looks
    sun_light: vec4<f32>,
    // Toward the moon. w: how bright its face is
    moon: vec4<f32>,
    // How much of a beam straight down the air stops, as optical depths. w: how bright the
    // neighbour is
    air: vec4<f32>,
    // What the sky turns about, and how the stars have turned about it
    pole: vec4<f32>,
    turned: vec4<f32>,
};

struct View {
    view_proj: mat4x4<f32>,
    inverse_view_proj: mat4x4<f32>,
    // w: seconds since startup
    camera_position: vec4<f32>,
    // w: exposure
    camera_forward: vec4<f32>,
    // Toward the sun. w: sky rotation in radians
    sun_direction: vec4<f32>,
    // Sun illuminance, linear RGB. w: sky intensity
    sun_color: vec4<f32>,
    // Flat extra ambient light, linear RGB. w: distance at which the haze begins
    ambient: vec4<f32>,
    // x: haze density at base height, y: height falloff, z: base height, w: sky mip count
    fog: vec4<f32>,
    // Sky irradiance / π as order-2 spherical harmonics.
    sh: array<vec4<f32>, 9>,
    cascades: array<mat4x4<f32>, 4>,
    // Far distance of each cascade along the view direction.
    cascade_splits: vec4<f32>,
    // World size of a shadow texel in each cascade.
    cascade_texels: vec4<f32>,
    // x: shadow map texel size in UV, y: 1 if the sun casts shadows, z: the view mode,
    // w: shadow fade start distance
    shadow_params: vec4<f32>,
    // xy: framebuffer size, zw: 1 / size
    viewport: vec4<f32>,
    // Light probes. xyz: the first probe, w: metres between probes
    probe_origin: vec4<f32>,
    // xyz: probe counts, w: 1 once they hold a finished bake
    probe_dims: vec4<f32>,
    // x: frame number (mod 1024), y: 1 when frames are blended over time (TAA), zw: jitter
    temporal: vec4<f32>,
    // x: 1 while anything is in the traced structure of the things that move, y: 1 where
    // the screen probes hold light this frame, z: the side of their tiles, in pixels
    traced: vec4<f32>,
    // What each shadow map of the lights with a place is drawn with.
    light_shadows: array<mat4x4<f32>, 16>,
    // The doorway into a room that is bigger than what it stands in, where there is one.
    passage: Passage,
    // Where the picture of the room was made from, and w: how many mips it has, or 0 for none
    room: vec4<f32>,
    // xy: how far the room's walls stand from there, level and up, for reflections
    room_size: vec4<f32>,
    // The last frame's camera, for finding a point in the last frame's picture.
    previous: mat4x4<f32>,
    // Tracing against the last frame's picture (see screen_trace.rs), each from 0 for none:
    // x: occlusion, y: contact shadows, z: reflections, w: light bounced
    screen: vec4<f32>,
    heavens: Heavens,
    // Numbers of the game's own (see shift.rs)
    game: array<vec4<f32>, 8>,
};

// A storage buffer rather than a uniform: the same group may hold a texture binding array.
@group(0) @binding(0) var<storage, read> view: View;
@group(0) @binding(1) var shadow_map: texture_depth_2d_array;
@group(0) @binding(2) var shadow_sampler: sampler_comparison;
@group(0) @binding(3) var sky_texture: texture_2d_array<f32>;
@group(0) @binding(4) var sky_sampler: sampler;

// Lights with a place (see `lights.rs`). The view is cut into cells, and a fragment goes
// through the lights of its own cell alone.
struct Light {
    // xyz: where it is, w: how far it reaches
    position: vec4<f32>,
    // rgb: colour times brightness, w: the cosine of the cone's outer angle
    light: vec4<f32>,
    // xyz: the way it faces, w: the cosine of the cone's inner angle
    direction: vec4<f32>,
    // x: which shadow map is its own, or the first of its six, or less than nought where it
    // casts no shadows; y: 1 for a point light, which has six; z: 1 in the room of a passage
    shadow: vec4<f32>,
};

@group(0) @binding(16) var<storage, read> lights: array<Light>;
// For each cell, where its lights begin in the list and how many there are; then the list.
@group(0) @binding(17) var<storage, read> light_grid: array<u32>;
// A shadow map for each of the lights that cast shadows.
@group(0) @binding(19) var light_shadow_maps: texture_depth_2d_array;

// What a card that traces no rays traces instead: how far off the last frame's surfaces were,
// and that frame's colours. And a picture of the room, all round.
@group(0) @binding(20) var last_depth: texture_2d<f32>;
@group(0) @binding(21) var last_color: texture_2d<f32>;
@group(0) @binding(22) var room_picture: texture_2d<f32>;

// Cells across, down and through the view's depth, and where the depth begins and ends.
const LIGHT_CELLS: vec3<u32> = vec3<u32>(16u, 9u, 24u);
const LIGHT_NEAR: f32 = 0.5;
const LIGHT_FAR: f32 = 250.0;

// Which space the surface being shaded is in: 0 the outside, 1 the room.
var<private> here: f32 = 0.0;
// Light the occlusion found coming off nearby surfaces, for the surface being shaded.
var<private> bounced: vec3<f32> = vec3<f32>(0.0);

fn saturate(x: f32) -> f32 {
    return clamp(x, 0.0, 1.0);
}

fn luminance3(c: vec3<f32>) -> f32 {
    return dot(c, vec3<f32>(0.2126, 0.7152, 0.0722));
}

fn time() -> f32 {
    return view.camera_position.w;
}

// ---- Sky ------------------------------------------------------------------------------------

fn sky_uv(direction: vec3<f32>) -> vec2<f32> {
    // Undo the sky's rotation about Y, then map to equirectangular coordinates.
    let a = -view.sun_direction.w;
    let d = vec3<f32>(
        cos(a) * direction.x + sin(a) * direction.z,
        direction.y,
        -sin(a) * direction.x + cos(a) * direction.z,
    );
    return vec2<f32>(0.5 + atan2(d.x, -d.z) / (2.0 * PI), acos(clamp(d.y, -1.0, 1.0)) / PI);
}

// The way in a picture where what is seen toward `d` was, before the clouds had gone this far:
// the same sum as `before` in `sky/canvas.rs`.
fn clouds_before(d: vec3<f32>, gone: vec2<f32>) -> vec3<f32> {
    if d.y <= 0.0 || (gone.x == 0.0 && gone.y == 0.0) {
        return d;
    }
    let q = d.xz / (d.y + 0.045) - gone;
    let far = dot(q, q);
    let up = (sqrt(max(1.0 + far - far * 0.002025, 0.0)) - far * 0.045) / (1.0 + far);
    return vec3<f32>(q.x * (up + 0.045), up, q.y * (up + 0.045));
}

// What the air leaves of a beam from beyond it, from this far up.
fn through_air(up: f32) -> vec3<f32> {
    let height = clamp(up, 0.0, 1.0);
    let mass = 1.0 / (height + 0.50572 * pow(96.07995 - degrees(acos(height)), -1.6364));
    return exp(-view.heavens.air.rgb * mass);
}

// A sky that goes with the hour, and in w how much of the sun or a star shows through it.
fn painted_sky(d: vec3<f32>, lod: f32) -> vec4<f32> {
    let p = view.heavens;
    var seen = textureSampleLevel(sky_texture, sky_sampler, sky_uv(clouds_before(d, p.carried.zw)), i32(p.pictures.y), max(lod, p.sizes.y));
    if p.pictures.z < 1.0 {
        let was = textureSampleLevel(sky_texture, sky_sampler, sky_uv(clouds_before(d, p.carried.xy)), i32(p.pictures.x), max(lod, p.sizes.x));
        // By so much of itself at a time, as light goes at dusk.
        let light = exp2(mix(log2(max(was.rgb, vec3<f32>(1e-7))), log2(max(seen.rgb, vec3<f32>(1e-7))), p.pictures.z));
        seen = vec4<f32>(light, mix(was.a, seen.a, p.pictures.z));
    }
    if p.sizes.z >= 0.0 && d.y > -0.02 {
        let world = textureSampleLevel(sky_texture, sky_sampler, sky_uv(d), i32(p.sizes.z), lod);
        seen = vec4<f32>(seen.rgb + world.rgb * p.air.w * through_air(d.y) * seen.a, seen.a * world.a);
    }
    return seen;
}

fn sample_sky(direction: vec3<f32>, lod: f32) -> vec3<f32> {
    if view.heavens.pictures.w > 0.0 {
        return painted_sky(direction, lod).rgb;
    }
    return textureSampleLevel(sky_texture, sky_sampler, sky_uv(direction), 0, lod).rgb * view.sun_color.w;
}

fn sky_irradiance(n: vec3<f32>) -> vec3<f32> {
    let s = view.sh;
    let r = s[0].rgb * 0.282095
        + s[1].rgb * 0.488603 * n.y
        + s[2].rgb * 0.488603 * n.z
        + s[3].rgb * 0.488603 * n.x
        + s[4].rgb * 1.092548 * n.x * n.y
        + s[5].rgb * 1.092548 * n.y * n.z
        + s[6].rgb * 0.315392 * (3.0 * n.z * n.z - 1.0)
        + s[7].rgb * 1.092548 * n.x * n.z
        + s[8].rgb * 0.546274 * (n.x * n.x - n.y * n.y);
    return max(r, vec3<f32>(0.0)) * view.sun_color.w + view.ambient.rgb;
}

// ---- Shadows --------------------------------------------------------------------------------

fn view_depth(world_position: vec3<f32>) -> f32 {
    return dot(world_position - view.camera_position.xyz, view.camera_forward.xyz);
}

fn sample_cascade(cascade: u32, world_position: vec3<f32>) -> f32 {
    let clip = view.cascades[cascade] * vec4<f32>(world_position, 1.0);
    let ndc = clip.xyz / clip.w;
    let uv = vec2<f32>(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5);
    if any(uv < vec2<f32>(0.0)) || any(uv > vec2<f32>(1.0)) || ndc.z > 1.0 {
        return 1.0;
    }
    // A 4x4 tent of hardware-filtered taps for soft, stable edges.
    let texel = view.shadow_params.x;
    var lit = 0.0;
    for (var y = -1.5; y <= 1.5; y += 1.0) {
        for (var x = -1.5; x <= 1.5; x += 1.0) {
            lit += textureSampleCompareLevel(
                shadow_map, shadow_sampler, uv + vec2<f32>(x, y) * texel, cascade, ndc.z,
            );
        }
    }
    return lit / 16.0;
}

// ---- Light probes (see probes.rs) ------------------------------------------------------------

// Per probe: the mean light arriving (w: 1 if the probe is in the open, 0 inside a wall), and
// how it leans along x, y and z (w: how far the probe has been moved from its place in the
// grid, in spacings, out of the way of walls). `probe_mean` keeps a tile of texels for each
// probe, `PROBE_TILE` of them: the first its mean light, the second the place in the world it
// was traced for (w: 1 if it was moved the last time it was traced), and the rest how far its
// rays went each way (see `probe_reach`).
@group(0) @binding(12) var probe_mean: texture_3d<f32>;
@group(0) @binding(13) var probe_x: texture_3d<f32>;
@group(0) @binding(14) var probe_y: texture_3d<f32>;
@group(0) @binding(15) var probe_z: texture_3d<f32>;

// Must match `TILE` and the rest in probes.rs.
const PROBE_TILE = vec2<i32>(5, 4);
// How far its rays went is kept for directions on an octahedral map this many a side, two to
// a texel, as the mean distance and the mean of its square, in spacings and no farther than
// `PROBE_REACH`.
const PROBE_REACH_SIDE = 6;
const PROBE_REACH = 3.0;

// The texel of a probe's tile in `probe_mean`, the probe kept at `texel` of the other three.
fn probe_tile(texel: vec3<i32>, k: i32) -> vec3<i32> {
    return vec3<i32>(texel.x * PROBE_TILE.x + k % PROBE_TILE.x, texel.y * PROBE_TILE.y + k / PROBE_TILE.x, texel.z);
}

// A direction as a point on the octahedral map, from -1 to 1 along each side, and back.
fn probe_octahedral(d: vec3<f32>) -> vec2<f32> {
    let a = d / max(abs(d.x) + abs(d.y) + abs(d.z), 1e-6);
    if a.z >= 0.0 {
        return a.xy;
    }
    return (1.0 - abs(a.yx)) * select(vec2<f32>(-1.0), vec2<f32>(1.0), a.xy >= vec2<f32>(0.0));
}

fn probe_octahedral_direction(uv: vec2<f32>) -> vec3<f32> {
    var d = vec3<f32>(uv, 1.0 - abs(uv.x) - abs(uv.y));
    let t = max(-d.z, 0.0);
    d.x += select(t, -t, d.x >= 0.0);
    d.y += select(t, -t, d.y >= 0.0);
    return normalize(d);
}

// The direction a texel of the reach map stands for.
fn probe_reach_direction(at: vec2<i32>) -> vec3<f32> {
    return probe_octahedral_direction((vec2<f32>(at) + 0.5) / f32(PROBE_REACH_SIDE) * 2.0 - 1.0);
}

// A texel of the map just past its edge is the one across the fold, as the map wraps round.
fn probe_reach_fold(at: vec2<i32>) -> vec2<i32> {
    let last = PROBE_REACH_SIDE - 1;
    var a = at;
    if a.x < 0 {
        a = vec2<i32>(0, last - a.y);
    } else if a.x > last {
        a = vec2<i32>(last, last - a.y);
    }
    if a.y < 0 {
        a = vec2<i32>(last - a.x, 0);
    } else if a.y > last {
        a = vec2<i32>(last - a.x, last);
    }
    return a;
}

fn probe_reach_at(texel: vec3<i32>, at: vec2<i32>) -> vec2<f32> {
    let index = at.y * PROBE_REACH_SIDE + at.x;
    let pair = textureLoad(probe_mean, probe_tile(texel, 2 + index / 2), 0);
    return select(pair.xy, pair.zw, (index & 1) == 1);
}

// How far a probe's rays went toward `dir`, on average, and the mean of the square of it, in
// spacings: between the four nearest directions kept.
fn probe_reach(texel: vec3<i32>, dir: vec3<f32>) -> vec2<f32> {
    let t = (probe_octahedral(dir) * 0.5 + 0.5) * f32(PROBE_REACH_SIDE) - 0.5;
    let base = vec2<i32>(floor(t));
    let f = t - floor(t);
    var sum = vec2<f32>(0.0);
    for (var i = 0; i < 4; i++) {
        let o = vec2<i32>(i & 1, i >> 1);
        let w = select(1.0 - f, f, o == vec2<i32>(1));
        sum += probe_reach_at(texel, probe_reach_fold(base + o)) * (w.x * w.y);
    }
    return sum;
}

// How well a probe sees a point `r` spacings away, toward which its rays went `reach` (the
// mean and the mean square): fully where they went as far on average, and past that no more
// than the share of them that could have, by Chebyshev's bound (as DDGI does), cubed and
// crushed when small so that a wall between shuts the probe out.
fn probe_sees(reach: vec2<f32>, r: f32) -> f32 {
    if r <= reach.x {
        return 1.0;
    }
    let variance = max(abs(reach.y - reach.x * reach.x), 1e-4);
    let past = r - reach.x;
    let bound = variance / (variance + past * past);
    let seen = max(bound * bound * bound, 0.05);
    return select(seen, seen * seen * seen / 0.04, seen < 0.2);
}

// Where a probe of the grid is kept in the textures. Probes that follow the camera (the
// view's flag is 2) are kept at their place in the world, wrapped round the textures, so that
// as the grid moves along with the camera the probes it still holds keep their light.
fn probe_texel(cell: vec3<i32>) -> vec3<i32> {
    if view.probe_dims.w < 1.5 {
        return cell;
    }
    let dims = vec3<i32>(view.probe_dims.xyz);
    let first = vec3<i32>(round(view.probe_origin.xyz / view.probe_origin.w));
    return ((first + cell) % dims + dims) % dims;
}

// The light arriving at a surface from everything around it, divided by π (so albedo times it
// is the light the surface gives back), blended from the eight probes around it.
fn probe_irradiance(p: vec3<f32>, n: vec3<f32>) -> vec3<f32> {
    return probe_irradiance_from(p, n, view.probe_dims.w > 0.5);
}

// As `probe_irradiance`, but told whether the probes hold light worth reading. The view's flag
// says only whether a bake is finished; a bake's second bounce reads its first, which is in the
// probes before the bake is done.
fn probe_irradiance_from(p: vec3<f32>, n: vec3<f32>, ready: bool) -> vec3<f32> {
    let spacing = view.probe_origin.w;
    let dims = vec3<i32>(view.probe_dims.xyz);
    // Nudged off the surface, toward the probes in front of it.
    let nudged = p + n * 0.3 * spacing;
    let g = (nudged - view.probe_origin.xyz) / spacing;
    if (!ready || any(g < vec3<f32>(-0.5)) || any(g > vec3<f32>(dims) - 0.5)) && here < 0.5 {
        return sky_irradiance(n) * select(0.6, 0.0, here > 0.5);
    }
    let base = vec3<i32>(floor(g));
    let f = g - floor(g);
    var sum = vec3<f32>(0.0);
    var weight = 0.0;
    // The weight the probes would have if each saw the surface: too little means none is in
    // the open near it.
    var open = 0.0;
    for (var i = 0; i < 8; i++) {
        let o = vec3<i32>(i & 1, (i >> 1) & 1, (i >> 2) & 1);
        let cell = clamp(base + o, vec3<i32>(0), dims - 1);
        let texel = probe_texel(cell);
        let t = select(1.0 - f, f, o == vec3<i32>(1));
        var w = max(t.x * t.y * t.z, 1e-4);
        let mean = textureLoad(probe_mean, probe_tile(texel, 0), 0);
        let lean_x = textureLoad(probe_x, texel, 0);
        let lean_y = textureLoad(probe_y, texel, 0);
        let lean_z = textureLoad(probe_z, texel, 0);
        // Where the probe stands, moved out of the way of walls.
        let probe = view.probe_origin.xyz + (vec3<f32>(cell) + vec3<f32>(lean_x.w, lean_y.w, lean_z.w)) * spacing;
        // Probes behind the surface see the wrong side of it.
        let to = probe - p;
        let facing = (dot(to / max(length(to), 1e-4), n) + 1.0) * 0.5;
        w *= facing * facing + 0.02;
        w *= mean.w;
        open += w;
#ifndef PHONE_LIGHTING
        // And probes whose rays toward it stopped short, at a wall between, don't see it. (Not
        // on a phone, where the four loads a probe this takes cost too much.)
        let away = nudged - probe;
        let r = length(away);
        w *= probe_sees(probe_reach(texel, away / max(r, 1e-6)), r / spacing);
#endif
        // Irradiance / π of radiance mean + lean·ω is mean + ⅔ lean·n.
        let lean = lean_x.rgb * n.x + lean_y.rgb * n.y + lean_z.rgb * n.z;
        sum += max(mean.rgb + lean * (2.0 / 3.0), vec3<f32>(0.0)) * w;
        weight += w;
    }
    if open < 1e-5 {
        return sky_irradiance(n) * select(0.4, 0.0, here > 0.5);
    }
    return sum / max(weight, 1e-20);
}

// ---- Screen probes (see screen_probes.rs) ----------------------------------------------------

// One probe for each tile of the last frame's picture. Layer 0: the light arriving at the
// surface seen there, divided by π, smoothed with the tiles beside it on the same surface (w:
// how many frames it has gathered); layer 1: where that surface is (xyz) and which way it faces
// (w: see `pack_screen_normal`); layer 2: the light as gathered, before smoothing, which the
// next frame's gathering blends with. One binding for all, as the passes that draw water
// already read nearly as many textures as a card must allow.
@group(0) @binding(24) var screen_probes: texture_2d_array<f32>;

fn screen_probe_light(tile: vec2<i32>) -> vec4<f32> {
    return textureLoad(screen_probes, tile, 0, 0);
}

fn screen_probe_place(tile: vec2<i32>) -> vec4<f32> {
    return textureLoad(screen_probes, tile, 1, 0);
}

// Octahedral normals: a unit vector folded onto a square, two numbers that pack small.
fn octahedron(n: vec3<f32>) -> vec2<f32> {
    let m = n / (abs(n.x) + abs(n.y) + abs(n.z));
    if m.z >= 0.0 {
        return m.xy;
    }
    return (1.0 - abs(m.yx)) * select(vec2<f32>(-1.0), vec2<f32>(1.0), m.xy >= vec2<f32>(0.0));
}

fn unfold_octahedron(e: vec2<f32>) -> vec3<f32> {
    var n = vec3<f32>(e, 1.0 - abs(e.x) - abs(e.y));
    let t = saturate(-n.z);
    n.x += select(t, -t, n.x >= 0.0);
    n.y += select(t, -t, n.y >= 0.0);
    return normalize(n);
}

// An octahedral normal as one float: eleven bits for each half, as a whole number a float
// holds exactly. (Two halves' bits taken for a float's would sometimes read as not a number.)
fn pack_screen_normal(n: vec3<f32>) -> f32 {
    let q = vec2<u32>(round(clamp(octahedron(n) * 0.5 + 0.5, vec2<f32>(0.0), vec2<f32>(1.0)) * 2047.0));
    return f32(q.x * 2048u + q.y);
}

fn screen_probe_normal(packed: f32) -> vec3<f32> {
    let v = u32(max(packed, 0.0));
    return unfold_octahedron(vec2<f32>(f32(v / 2048u), f32(v % 2048u)) / 2047.0 * 2.0 - 1.0);
}

// The light the screen probes saw arriving at a surface, from the four tiles around where the
// last frame showed it: rgb as `probe_irradiance`, and w how far it can be trusted, from 0 for
// not at all (off the last picture, or no tile there saw this surface) to 1. A tile counts only
// where its probe stood on the surface's own plane and faced the same way, so the light of a
// wall doesn't bleed onto the floor before it.
fn screen_irradiance(p: vec3<f32>, n: vec3<f32>) -> vec4<f32> {
    if view.traced.y < 0.5 {
        return vec4<f32>(0.0);
    }
    let clip = view.previous * vec4<f32>(p, 1.0);
    if clip.w < 1e-3 {
        return vec4<f32>(0.0);
    }
    let uv = vec2<f32>(clip.x / clip.w * 0.5 + 0.5, 0.5 - clip.y / clip.w * 0.5);
    if any(uv < vec2<f32>(0.0)) || any(uv > vec2<f32>(1.0)) {
        return vec4<f32>(0.0);
    }
    let tiles = vec2<i32>(textureDimensions(screen_probes));
    // Tile centres stand half a tile in; between four of them, bilinear weights.
    let t = uv * view.viewport.xy / view.traced.z - 0.5;
    let base = vec2<i32>(floor(t));
    let f = t - floor(t);
    let away = length(p - view.camera_position.xyz);
    // How far off its plane a tile's probe may stand and still be on the same surface: more,
    // farther off, where the depth it was found from is coarser.
    let slack = 0.04 + away * 0.015;
    var sum = vec3<f32>(0.0);
    var weight = 0.0;
    for (var i = 0; i < 4; i++) {
        let o = vec2<i32>(i & 1, i >> 1);
        let tile = clamp(base + o, vec2<i32>(0), tiles - 1);
        let light = screen_probe_light(tile);
        if light.w <= 0.0 {
            continue;
        }
        let place = screen_probe_place(tile);
        let normal = screen_probe_normal(place.w);
        let off_plane = abs(dot(normal, p - place.xyz));
        let bilinear = select(1.0 - f, f, o == vec2<i32>(1));
        let same_plane = 1.0 - smoothstep(slack, slack * 3.0, off_plane);
        let facing = smoothstep(0.8, 0.95, dot(normal, n));
        // Few frames gathered make a noisy probe: trusted more as it fills in.
        let gathered = saturate(light.w / 4.0);
        let w = bilinear.x * bilinear.y * same_plane * facing * gathered;
        sum += light.rgb * w;
        weight += w;
    }
    if weight < 1e-4 {
        return vec4<f32>(0.0);
    }
    return vec4<f32>(sum / weight, saturate(weight));
}

// The world probes' light, with the screen probes' over it where they can be trusted. Not
// for what is drawn cheaply (grass, smoke): too many overlapping fragments, too thin to stand
// on a tile's plane.
fn gathered_irradiance(p: vec3<f32>, n: vec3<f32>, cheap: bool) -> vec3<f32> {
    let world = probe_irradiance(p, n);
    if cheap {
        return world;
    }
    let screen = screen_irradiance(p, n);
    if screen.w <= 0.0 {
        return world;
    }
    return mix(world, screen.rgb, screen.w);
}

// ---- The room and its doorway ----------------------------------------------------------------

fn passage_there() -> bool {
    return view.passage.sill.w > 0.5;
}

// Whether a surface is hidden from the eye by being in the other space; and says, for the
// lighting, which it is in. For shaders that draw into the main pass without `mesh.wgsl`.
fn passage_hides(within: f32, at: vec3<f32>) -> bool {
    if !passage_there() {
        return false;
    }
    here = passage_space(view.passage, within, at);
    return !passage_sees(view.passage, view.camera_position.xyz, at, here);
}

// The share of what a surface faces that the opening fills, seen from `p`, and the way to it.
fn opening_seen(p: vec3<f32>, n: vec3<f32>) -> vec4<f32> {
    let way = view.passage;
    let area = 2.0 * way.size.x * (way.size.y + way.size.z * 0.6);
    let to = way.sill.xyz + vec3<f32>(0.0, way.size.y * 0.55, 0.0) - p;
    let away = dot(to, to);
    let dir = to * inverseSqrt(max(away, 1e-4));
    let facing = saturate(dot(n, dir) * 0.85 + 0.15);
    let slant = abs(dot(way.outward.xyz, dir));
    return vec4<f32>(dir, area * facing * slant / (PI * away + area));
}

// The daylight that comes in by the window: standing in it half of all there is to see is sky,
// and from the room it is a bright round in the wall.
fn window_day(p: vec3<f32>, n: vec3<f32>) -> vec3<f32> {
    let way = view.passage.window_way.xyz;
    let round = view.passage.window_edge.x;
    let to = view.passage.window.xyz + way * view.passage.window_way.w - p;
    let away = dot(to, to);
    let dir = to * inverseSqrt(max(away, 1e-4));
    let area = PI * round * round;
    let far = area * saturate(dot(n, dir) * 0.85 + 0.15) * saturate(dot(way, dir)) / (PI * away + area);
    let open = normalize(way + vec3<f32>(0.0, 0.8, 0.0));
    let near = saturate(0.5 + 0.5 * dot(n, open)) * 0.6;
    let within = smoothstep(-1.2, 0.8, -dot(to, way)) * step(length(p - view.passage.window.xyz), view.passage.window.w + 0.3);
    return sky_irradiance(normalize(mix(dir, normalize(n + open), within) + vec3<f32>(0.0, 0.15, 0.0))) * mix(far, near, within);
}

// Light in the room that isn't a lamp's or the sun's: what its walls give back, and the
// daylight that comes in at the doorway.
fn room_irradiance(p: vec3<f32>, n: vec3<f32>) -> vec3<f32> {
    let opening = opening_seen(p, n);
    var day = sky_irradiance(normalize(opening.xyz + vec3<f32>(0.0, 0.15, 0.0))) * opening.w;
    if view.passage.window.w > 0.0 {
        day += window_day(p, n);
    }
    return probe_irradiance(p, n) * view.passage.size.w + day * view.passage.leaf.w;
}

// What the room looks like from `p` along `r`: the picture of it, looked up where the ray
// meets its walls, taken for a round vault about the place the picture was made from.
fn room_mirrored(p: vec3<f32>, r: vec3<f32>, roughness: f32) -> vec3<f32> {
    if view.room.w < 0.5 {
        return probe_irradiance(p, r) * view.passage.size.w;
    }
    let squash = vec3<f32>(1.0 / view.room_size.x, 1.0 / view.room_size.y, 1.0 / view.room_size.x);
    let o = (p - view.room.xyz) * squash;
    let d = r * squash;
    let a = dot(d, d);
    let b = dot(o, d);
    let c = min(dot(o, o) - 1.0, -0.02);
    let t = (-b + sqrt(max(b * b - a * c, 0.0))) / a;
    let dir = normalize(p + r * t - view.room.xyz);
    let uv = vec2<f32>(0.5 + atan2(dir.x, -dir.z) / (2.0 * PI), acos(clamp(dir.y, -1.0, 1.0)) / PI);
    return textureSampleLevel(room_picture, sky_sampler, uv, sqrt(roughness) * (view.room.w - 2.0)).rgb * view.passage.size.w;
}

// Whether a lamp in one space shines on the surface being shaded, by whether it takes the
// doorway to get there.
fn lamp_reaches(p: vec3<f32>, lamp: vec3<f32>, space: f32) -> bool {
    if space == here {
        return true;
    }
    if !passage_crosses(view.passage, p, lamp) {
        return false;
    }
    return here > 0.5 || !passage_behind_leaf(view.passage, p, lamp);
}

// How much sunlight reaches this point, 0 to 1.
fn sun_visibility(world_position: vec3<f32>, normal: vec3<f32>) -> f32 {
    // Into the room the sun shines only by the doorway, and the window.
    var let_in = 1.0;
    if here > 0.5 && !passage_crosses(view.passage, world_position, world_position + view.sun_direction.xyz * 200.0) {
        let_in = window_sun(world_position);
        if let_in <= 0.0 {
            return 0.0;
        }
    }
    if view.shadow_params.y < 0.5 {
        return let_in;
    }
    return let_in * sun_shadow(world_position, normal);
}

// How much of the sun gets to a point in the room by the window.
fn window_sun(p: vec3<f32>) -> f32 {
    let way = view.passage;
    let sun = view.sun_direction.xyz;
    let leaves = window_exit(way, p, p + sun * 200.0);
    if leaves.x < 0.0 {
        return 0.0;
    }
    // From beneath the floor before it, not up through that.
    let up = way.window_edge.y - p.y;
    if up > 0.02 && sun.y > 1e-3 {
        let at = p + sun * (up / sun.y) - way.window.xyz;
        if dot(at, way.window_way.xyz) > way.window_way.w - way.window_edge.z {
            return 0.0;
        }
    }
    return smoothstep(0.0, 0.05, leaves.y);
}

// How much of the sun what stands in its way lets by, by its shadow maps.
fn sun_shadow(world_position: vec3<f32>, normal: vec3<f32>) -> f32 {
    let depth = view_depth(world_position);
    var cascade = CASCADES;
    for (var i = 0u; i < CASCADES; i++) {
        if depth < view.cascade_splits[i] {
            cascade = i;
            break;
        }
    }
    if cascade == CASCADES {
        return 1.0;
    }
    // Push the lookup off the surface in proportion to the cascade's texel size, so surfaces
    // don't shadow themselves.
    let n_dot_l = dot(normal, view.sun_direction.xyz);
    let texel_world = view.cascade_texels[cascade];
    let offset_dir = normal * (1.5 - saturate(n_dot_l) * 0.75);
    var lit = sample_cascade(cascade, world_position + offset_dir * texel_world);
    // Blend into the next cascade near the boundary to hide the seam.
    let split = view.cascade_splits[cascade];
    let blend = saturate((depth - split * 0.9) / (split * 0.1));
    if blend > 0.0 && cascade + 1u < CASCADES {
        let next = sample_cascade(cascade + 1u, world_position + offset_dir * view.cascade_texels[cascade + 1u]);
        lit = mix(lit, next, blend);
    }
    let fade = saturate((depth - view.shadow_params.w) / (view.cascade_splits[CASCADES - 1u] - view.shadow_params.w));
    return mix(lit, 1.0, fade);
}

// ---- Surfaces -------------------------------------------------------------------------------

struct Surface {
    albedo: vec3<f32>,
    // World space, unit length, facing the viewer.
    normal: vec3<f32>,
    roughness: f32,
    metallic: f32,
    // Ambient occlusion from maps or geometry, 0 to 1.
    occlusion: f32,
    // Light passing through thin things like leaves and grass, 0 to 1.
    translucency: f32,
    emissive: vec3<f32>,
    // Trace fewer rays: for masses of small things like grass blades.
    cheap: bool,
    // Light scattering beneath the surface, 0 to 1, as in skin.
    subsurface: f32,
    // The surface's own smooth normal, before any normal map: rays for the light from all
    // around leave along it, so the result doesn't flicker with every bump in the texture.
    geometric: vec3<f32>,
    // How much of the sun reaches past the surface's own relief (parallax shadows).
    sun_occlusion: f32,
    // How much of the way from the eye to it is hazed: less where the ground a shader is given
    // lies deeper than what it shows, such as a sea.
    hazed: f32,
};

fn default_surface(albedo: vec3<f32>, normal: vec3<f32>) -> Surface {
    return Surface(albedo, normal, 0.8, 0.0, 1.0, 0.0, vec3<f32>(0.0), false, 0.0, normal, 1.0, 1.0);
}

fn d_ggx(n_dot_h: f32, a: f32) -> f32 {
    let a2 = a * a;
    let d = n_dot_h * n_dot_h * (a2 - 1.0) + 1.0;
    return a2 / (PI * d * d);
}

fn v_smith(n_dot_v: f32, n_dot_l: f32, a: f32) -> f32 {
    let a2 = a * a;
    let gv = n_dot_l * sqrt(n_dot_v * n_dot_v * (1.0 - a2) + a2);
    let gl = n_dot_v * sqrt(n_dot_l * n_dot_l * (1.0 - a2) + a2);
    return 0.5 / max(gv + gl, 1e-5);
}

fn fresnel(f0: vec3<f32>, cos_theta: f32) -> vec3<f32> {
    return f0 + (1.0 - f0) * pow(1.0 - cos_theta, 5.0);
}

// Karis' analytic fit of the split-sum environment BRDF.
fn env_brdf(f0: vec3<f32>, roughness: f32, n_dot_v: f32) -> vec3<f32> {
    let c0 = vec4<f32>(-1.0, -0.0275, -0.572, 0.022);
    let c1 = vec4<f32>(1.0, 0.0425, 1.04, -0.04);
    let r = roughness * c0 + c1;
    let a004 = min(r.x * r.x, exp2(-9.28 * n_dot_v)) * r.x + r.y;
    let ab = vec2<f32>(-1.04, 1.04) * a004 + r.zw;
    return f0 * ab.x + ab.y;
}

// ---- Lights with a place --------------------------------------------------------------------

// The lights of the cell a point falls in: where they begin in the list, and how many.
fn light_cell(world_position: vec3<f32>) -> vec2<u32> {
    let clip = view.view_proj * vec4<f32>(world_position, 1.0);
    let place = clamp(clip.xy / max(clip.w, 1e-6) * 0.5 + 0.5, vec2<f32>(0.0), vec2<f32>(0.999999));
    let through = log(max(view_depth(world_position), LIGHT_NEAR) / LIGHT_NEAR) / log(LIGHT_FAR / LIGHT_NEAR);
    let x = u32(place.x * f32(LIGHT_CELLS.x));
    let y = u32(place.y * f32(LIGHT_CELLS.y));
    let z = min(u32(through * f32(LIGHT_CELLS.z)), LIGHT_CELLS.z - 1u);
    let cell = ((z * LIGHT_CELLS.y + y) * LIGHT_CELLS.x + x) * 2u;
    let list = LIGHT_CELLS.x * LIGHT_CELLS.y * LIGHT_CELLS.z * 2u;
    return vec2<u32>(list + light_grid[cell], light_grid[cell + 1u]);
}

// How much of a light that casts shadows reaches a point: its own map is looked up a little
// off the surface, the further off the further the light is, so that a surface does not
// shadow itself.
fn light_visibility(map: u32, world_position: vec3<f32>, n: vec3<f32>, away: f32) -> f32 {
    let clip = view.light_shadows[map] * vec4<f32>(world_position + n * (0.02 + 0.004 * away), 1.0);
    if clip.w <= 0.0 {
        return 1.0;
    }
    let ndc = clip.xyz / clip.w;
    let uv = vec2<f32>(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5);
    if any(uv < vec2<f32>(0.0)) || any(uv > vec2<f32>(1.0)) || ndc.z > 1.0 {
        return 1.0;
    }
    let texel = 1.0 / f32(textureDimensions(light_shadow_maps).x);
    var lit = 0.0;
    for (var y = -0.5; y <= 0.5; y += 1.0) {
        for (var x = -0.5; x <= 0.5; x += 1.0) {
            lit += textureSampleCompareLevel(light_shadow_maps, shadow_sampler, uv + vec2<f32>(x, y) * texel, map, ndc.z);
        }
    }
    return lit * 0.25;
}

// What the lamps, fires and torches near a surface add to it. Those that cast shadows are
// hidden by what stands in their light.
fn local_lights(world_position: vec3<f32>, n: vec3<f32>, v: vec3<f32>, diffuse_color: vec3<f32>, f0: vec3<f32>, a: f32, n_dot_v: f32) -> vec3<f32> {
    let cell = light_cell(world_position);
    var sum = vec3<f32>(0.0);
    for (var i = cell.x; i < cell.x + cell.y; i++) {
        let light = lights[light_grid[i]];
        let to_light = light.position.xyz - world_position;
        let distance_squared = dot(to_light, to_light);
        let reach = light.position.w;
        if distance_squared >= reach * reach {
            continue;
        }
        let l = to_light * inverseSqrt(max(distance_squared, 1e-8));
        let n_dot_l = saturate(dot(n, l));
        // The cone of a spot light; every direction is inside a point light's.
        let cone = smoothstep(light.light.w, light.direction.w, dot(-l, light.direction.xyz));
        if n_dot_l <= 0.0 || cone <= 0.0 {
            continue;
        }
        // Weaker with the square of the distance, and brought to nothing at its reach.
        let edge = saturate(1.0 - distance_squared * distance_squared / (reach * reach * reach * reach));
        let falloff = edge * edge / max(distance_squared, 0.01);
        let h = normalize(l + v);
        let f = fresnel(f0, saturate(dot(h, v)));
        let specular = d_ggx(saturate(dot(n, h)), a) * v_smith(n_dot_v, n_dot_l, a) * f;
        let given = (diffuse_color / PI * (1.0 - f) + specular) * n_dot_l * light.light.rgb * falloff * cone;
        // Whether it is shut out takes longest to find, and is worth it only for what shows.
        if max(given.x, max(given.y, given.z)) * view.camera_forward.w < 0.0006 {
            continue;
        }
        if passage_there() && !lamp_reaches(world_position, light.position.xyz, light.shadow.z) {
            continue;
        }
        var reaching = 1.0;
        if light.shadow.x >= 0.0 {
            var map = u32(light.shadow.x);
            if light.shadow.y > 0.5 {
                // A point light has a map for each of six ways: the one that looks along the
                // axis the way from the light to here is longest on.
                let away = -to_light;
                let size = abs(away);
                if size.x >= size.y && size.x >= size.z {
                    map += select(1u, 0u, away.x >= 0.0);
                } else if size.y >= size.z {
                    map += select(3u, 2u, away.y >= 0.0);
                } else {
                    map += select(5u, 4u, away.z >= 0.0);
                }
            }
            reaching = light_visibility(map, world_position, n, sqrt(distance_squared));
            if reaching <= 0.0 {
                continue;
            }
        }
        sum += given * reaching;
    }
    return sum;
}

// Sun, sky and reflections on a surface, before haze.
fn shade(surface: Surface, world_position: vec3<f32>) -> vec3<f32> {
    var s = surface;
    // View modes, for looking into a scene: 1 the surface's own colour, 3 its normal, both
    // set against the exposure so they come out as they are; 2 the light on plain grey.
    let mode = view.shadow_params.z;
    if mode == 1.0 {
        return (s.albedo + s.emissive) / max(view.camera_forward.w, 1e-4);
    }
    if mode == 3.0 {
        return (s.normal * 0.5 + 0.5) / max(view.camera_forward.w, 1e-4);
    }
    if mode == 2.0 {
        s.albedo = vec3<f32>(0.5);
        s.metallic = 0.0;
        s.emissive = vec3<f32>(0.0);
    }
    let v = normalize(view.camera_position.xyz - world_position);
    let n = s.normal;
    let l = view.sun_direction.xyz;
    let h = normalize(l + v);
    let n_dot_v = max(dot(n, v), 1e-4);
    let n_dot_l = saturate(dot(n, l));
    let a = max(s.roughness * s.roughness, 0.002);
    let f0 = mix(vec3<f32>(0.04), s.albedo, s.metallic);
    let diffuse_color = s.albedo * (1.0 - s.metallic);

    // The shadow maps carry what ray queries can't (cut-out foliage); rays carry the rest.
    var shadow = 0.0;
    // Light through a leaf or under skin comes from behind, so those ask whichever way they face.
    if n_dot_l > 0.0 || s.translucency > 0.0 || s.subsurface > 0.0 {
        shadow = sun_visibility(world_position, n) * s.sun_occlusion;
        if shadow > 0.0 {
            shadow *= traced_sun(world_position, n, s.cheap);
        }
    }
    let f = fresnel(f0, saturate(dot(h, v)));
    var specular = d_ggx(saturate(dot(n, h)), a) * v_smith(n_dot_v, n_dot_l, a) * f;
    // Light entering skin travels a few millimetres before leaving: the shadow side of a face
    // glows warm where light wraps round, and the terminator is soft and reddish rather than
    // hard. Wrap lighting, with the extra light tinted by blood.
    let raw = dot(n, l);
    let wrap = s.subsurface * 0.5;
    let wrapped = saturate((raw + wrap) / (1.0 + wrap));
    let scatter = max(wrapped - n_dot_l, 0.0) * vec3<f32>(1.0, 0.32, 0.18) * s.subsurface;
    if s.subsurface > 0.0 {
        // Skin has two sheens: the oily surface layer, and a broader one beneath.
        let a2 = max(a * 0.45, 0.002);
        specular = specular * 0.6 + d_ggx(saturate(dot(n, h)), a2) * v_smith(n_dot_v, n_dot_l, a2) * f * 0.4;
    }
    let direct = (diffuse_color / PI * (1.0 - f) + specular) * n_dot_l + diffuse_color / PI * scatter * 1.6;
    // Sunlight scattering through leaves and blades from behind.
    let back = saturate(dot(-n, l)) * 0.6 + pow(saturate(dot(-v, l)), 4.0) * 0.4;
    let transmitted = diffuse_color / PI * back * s.translucency;
    var color = (direct + transmitted) * view.sun_color.rgb * shadow;
    color += local_lights(world_position, n, v, diffuse_color, f0, a, n_dot_v);

    // Skylight, and the sky mirrored in the surface, blurrier the rougher it is.
    let brdf = env_brdf(f0, s.roughness, n_dot_v);
    let r = reflect(-v, n);
    let lod = s.roughness * (view.fog.w - 3.0);
    // Reflections of the ground below the horizon are darker than the sky they'd sample.
    let in_room = here > 0.5;
    let horizon = select(saturate(1.0 + dot(r, vec3<f32>(0.0, 1.0, 0.0)) * 3.0), 1.0, in_room);
    // Light from all around: traced (sky and bounce off everything nearby) where the GPU can.
    // Traced about the smooth normal, then bent to the detailed one by how the sky lights each.
    let bend = sky_irradiance(n) / max(sky_irradiance(s.geometric), vec3<f32>(1e-4));
    var irradiance: vec3<f32>;
    if in_room {
        irradiance = room_irradiance(world_position, normalize(n + s.geometric));
    } else {
        irradiance = traced_irradiance(world_position, s.geometric, s.cheap) * clamp(bend, vec3<f32>(0.5), vec3<f32>(2.0));
        if passage_there() && passage_before(view.passage, world_position) > 0.0 {
            // The room's own light, out through the doorway onto what stands before it.
            irradiance += view.passage.glow.rgb * opening_seen(world_position, n).w;
        }
    }
    // A blurry reflection sees about as much open sky as the surface does; where walls close
    // in, it reflects them instead: darker, and tinted like the light they send.
    let open_sky = luminance3(irradiance) / max(luminance3(sky_irradiance(n)), 1e-4);
    var mirrored: vec3<f32>;
    if in_room {
        mirrored = room_mirrored(world_position, r, s.roughness);
    } else {
        mirrored = mix(irradiance, sample_sky(r, lod), saturate(open_sky)) * horizon;
    }
    if RAY_TRACING && s.roughness < 0.35 {
        let traced = traced_reflection(world_position + n * 0.03, r, s.roughness);
        mirrored = mix(mirrored, select(sample_sky(r, lod) * horizon, traced.rgb, traced.w > 0.5), 1.0 - s.roughness / 0.35);
    } else if !RAY_TRACING && view.screen.z > 0.0 && !s.cheap {
        // The last frame's picture, where the ray meets something that was in it: worth looking
        // for only where enough of what comes back would be seen.
        let worth = (1.0 - smoothstep(0.32, 0.55, s.roughness)) * smoothstep(0.012, 0.035, max(brdf.x, max(brdf.y, brdf.z)));
        if worth > 0.02 {
            let traced = traced_reflection(world_position + n * 0.02, r, s.roughness);
            mirrored = mix(mirrored, traced.rgb, traced.w * view.screen.z * worth);
        }
    }
    // Reflections off a bump that point back into the surface beneath it see only the stone
    // around, not the sky (horizon occlusion); and a crevice hides its reflections as it hides
    // its light (specular occlusion, Lagarde).
    let below = saturate(1.0 + 1.3 * dot(r, s.geometric));
    let specular_occlusion = saturate(pow(n_dot_v + s.occlusion, exp2(-16.0 * s.roughness - 1.0)) - 1.0 + s.occlusion);
    let reflected = mirrored * brdf * below * below * specular_occlusion;
    // Light in shade comes mostly from the open sky above: the tops of stones and mouldings
    // catch more of it than their undersides, relative to the surface they stand on.
    let skyward = clamp(1.0 + (n.y - s.geometric.y) * 0.7, 0.55, 1.35);
    let ambient = (irradiance * skyward * s.occlusion + bounced) * diffuse_color * (1.0 - brdf) + reflected;
    color += ambient;
    return color + s.emissive;
}

// ---- Haze -----------------------------------------------------------------------------------

// Aerial perspective: exponential height fog, lit by the sky and glowing toward the sun.
fn apply_haze(color: vec3<f32>, world_position: vec3<f32>) -> vec3<f32> {
    // The modes that show a surface as it is show it without the air in front of it.
    if view.shadow_params.z == 1.0 || view.shadow_params.z == 3.0 {
        return color;
    }
    let to = world_position - view.camera_position.xyz;
    var full_distance = length(to);
    let dir = to / max(full_distance, 1e-4);
    if passage_there() {
        // The room has no weather: only the part of the ray outside is hazed.
        let eye_in = view.passage.outward.w > 0.5;
        if eye_in && here > 0.5 {
            return color;
        }
        if eye_in != (here > 0.5) {
            let to_plane = saturate(passage_before(view.passage, view.camera_position.xyz) / (passage_before(view.passage, view.camera_position.xyz) - passage_before(view.passage, world_position))) * full_distance;
            full_distance = select(to_plane, full_distance - to_plane, eye_in);
            if eye_in {
                let glass = window_exit(view.passage, view.camera_position.xyz, world_position).x;
                full_distance = select(full_distance, length(to) * (1.0 - glass), glass >= 0.0);
            }
        }
    }
    // Only the part of the ray beyond the haze's start passes through any.
    let distance = max(full_distance - view.ambient.w, 0.0);
    let density = view.fog.x;
    if density <= 0.0 {
        return color;
    }
    let falloff = view.fog.y;
    let height = view.camera_position.y - view.fog.z;
    // How much higher over the ground the far end is: on a planet the ground falls away.
    let dy = (dir.y * distance + distance * distance * view.sh[1].w) * falloff;
    // Integral of density along the ray through an exponential atmosphere.
    // One exponential at each end of it: worked out apart, the first is nothing and the second without
    // end when one looks down from far above the haze, and the product is not a number.
    let at_eye = exp(min(-height * falloff, 60.0));
    var optical = density * at_eye * distance;
    if abs(dy) > 1e-4 {
        optical = density * distance * (at_eye - exp(min(-height * falloff - dy, 60.0))) / dy;
    }
    let extinction = 1.0 - exp(-optical);
    let horizon_dir = normalize(vec3<f32>(dir.x, max(dir.y, 0.03), dir.z));
    let sky = sample_sky(horizon_dir, view.fog.w - 4.0);
    let sun_glow = pow(saturate(dot(dir, view.sun_direction.xyz)), 8.0) * view.sun_color.rgb * 0.02;
    return mix(color, sky + sun_glow, extinction);
}

// ---- Normal maps ----------------------------------------------------------------------------

// Tangent-space normal mapping without stored tangents (Schüler, "Normal Mapping Without
// Precomputed Tangents"): the frame comes from screen-space derivatives of position and UV.
fn perturb_normal(n: vec3<f32>, world_position: vec3<f32>, uv: vec2<f32>, tangent_normal: vec3<f32>) -> vec3<f32> {
    let dp1 = dpdx(world_position);
    let dp2 = dpdy(world_position);
    let duv1 = dpdx(uv);
    let duv2 = dpdy(uv);
    let dp2perp = cross(dp2, n);
    let dp1perp = cross(n, dp1);
    // Schüler's solution leaves out a division by the frame's determinant, harmless in OpenGL
    // where screen y runs up. Here it runs down, which flips the determinant's sign and with it
    // both axes (normal maps lit from the wrong side, parallax marching backward), so the sign
    // is put back.
    let handed = select(-1.0, 1.0, dot(dp1, dp2perp) >= 0.0);
    let t = (dp2perp * duv1.x + dp1perp * duv2.x) * handed;
    let b = (dp2perp * duv1.y + dp1perp * duv2.y) * handed;
    let invmax = inverseSqrt(max(dot(t, t), dot(b, b)));
    if invmax > 1e20 {
        return n;
    }
    let tbn = mat3x3<f32>(t * invmax, b * invmax, n);
    return normalize(tbn * tangent_normal);
}

fn unpack_normal(sample: vec3<f32>, strength: f32) -> vec3<f32> {
    // OpenGL-convention maps (glTF, Poly Haven) point green up the image; texture V runs down.
    let xy = (sample.xy * 2.0 - 1.0) * vec2<f32>(1.0, -1.0) * strength;
    return vec3<f32>(xy, sqrt(saturate(1.0 - dot(xy, xy))));
}

// Screen-space dither for alpha-to-coverage and to break up banding.
fn interleaved_gradient_noise(p: vec2<f32>) -> f32 {
    return fract(52.9829189 * fract(dot(p, vec2<f32>(0.06711056, 0.00583715))));
}

// ---- Weathering ------------------------------------------------------------------------------

fn hash31(p: vec3<f32>) -> f32 {
    let q = fract(p * vec3<f32>(0.1031, 0.1030, 0.0973));
    let r = q + dot(q, q.yzx + 33.33);
    return fract((r.x + r.y) * r.z);
}

fn noise3d(p: vec3<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let n000 = hash31(i);
    let n100 = hash31(i + vec3<f32>(1.0, 0.0, 0.0));
    let n010 = hash31(i + vec3<f32>(0.0, 1.0, 0.0));
    let n110 = hash31(i + vec3<f32>(1.0, 1.0, 0.0));
    let n001 = hash31(i + vec3<f32>(0.0, 0.0, 1.0));
    let n101 = hash31(i + vec3<f32>(1.0, 0.0, 1.0));
    let n011 = hash31(i + vec3<f32>(0.0, 1.0, 1.0));
    let n111 = hash31(i + vec3<f32>(1.0, 1.0, 1.0));
    return mix(
        mix(mix(n000, n100, u.x), mix(n010, n110, u.x), u.y),
        mix(mix(n001, n101, u.x), mix(n011, n111, u.x), u.y),
        u.z,
    );
}

// How years of weather have darkened a surface: soot and grime in blotches a metre or two
// across, rain streaks running down walls from every ledge, and mud splashed up from the
// street. Returns a colour multiplier; `amount` 0 leaves the surface as it is.
fn weathering(p: vec3<f32>, n: vec3<f32>, amount: f32) -> vec3<f32> {
    if amount <= 0.0 {
        return vec3<f32>(1.0);
    }
    let wall = 1.0 - abs(n.y);
    let blot = noise3d(p * 0.4) * 0.6 + noise3d(p * 1.7 + 11.0) * 0.4;
    let streak = noise3d(vec3<f32>(p.x * 5.0, p.y * 0.3, p.z * 5.0)) * 0.7 + noise3d(p * 3.1) * 0.3;
    let splash = 1.0 - smoothstep(0.0, 1.3, p.y);
    let soot = smoothstep(0.35, 0.8, blot) * 0.5;
    let rain = wall * smoothstep(0.45, 0.85, streak) * 0.45;
    let mud = wall * splash * (0.4 + 0.25 * noise3d(p * 6.0));
    let darkness = saturate((soot + rain + mud) * amount);
    // Soot is grey-black; mud a little warm.
    let tint = mix(vec3<f32>(0.62, 0.6, 0.58), vec3<f32>(0.55, 0.47, 0.38), splash);
    var color = mix(vec3<f32>(1.0), tint, darkness);
    // Rising damp: a dark, faintly green tide mark up the foot of walls, its top edge ragged.
    let tide = 0.55 + 0.35 * noise3d(vec3<f32>(p.x * 0.8, 0.0, p.z * 0.8));
    let damp = wall * (1.0 - smoothstep(tide - 0.15, tide, p.y)) * saturate(amount);
    color *= mix(vec3<f32>(1.0), vec3<f32>(0.62, 0.64, 0.55), damp * 0.8);
    // Variation over tens of metres, so no two stretches of the same stone or paving match
    // and the repeat of the texture disappears.
    let broad = noise3d(p * 0.045 + 3.0) * 0.6 + noise3d(p * 0.13 + 7.0) * 0.4;
    let hue = noise3d(p * 0.07 + 19.0) - 0.5;
    color *= (0.84 + 0.3 * broad) * vec3<f32>(1.0 + hue * 0.12, 1.0, 1.0 - hue * 0.14);
    return color;
}

// The moving surface of water: a normal wobbled by ripples that drift with the flow (`flow`,
// metres a second, across level water; falling water streams downward), with a few long swells
// under fine chop. `amount` 0 leaves the surface still.
fn water_normal(p: vec3<f32>, n: vec3<f32>, amount: f32, flow: vec2<f32>) -> vec3<f32> {
    if amount <= 0.0 {
        return n;
    }
    let t = view.camera_position.w;
    let level = n.y > 0.5;
    let drift = select(vec3<f32>(0.0, -2.2, 0.0), vec3<f32>(flow.x, 0.0, flow.y), level);
    // A height field of scrolling noise at two scales, differenced for its slope.
    let e = 0.02;
    let h = water_height(p, drift, t);
    let gx = water_height(p + vec3<f32>(e, 0.0, 0.0), drift, t) - h;
    let gy = water_height(p + vec3<f32>(0.0, e, 0.0), drift, t) - h;
    let gz = water_height(p + vec3<f32>(0.0, 0.0, e), drift, t) - h;
    var slope = vec3<f32>(gx, gy, gz) / e;
    // Only the slope along the surface tilts it.
    slope -= n * dot(slope, n);
    // Long swells rolling across level water.
    if level {
        let swell = cos(dot(p.xz, vec2<f32>(0.9, 0.4)) * 1.7 - t * 1.3) * vec2<f32>(0.9, 0.4) * 1.7
            + cos(dot(p.xz, vec2<f32>(-0.3, 0.95)) * 2.3 - t * 1.7) * vec2<f32>(-0.3, 0.95) * 2.3;
        slope += vec3<f32>(swell.x, 0.0, swell.y) * 0.004;
    }
    return normalize(n - slope * amount);
}

fn water_height(p: vec3<f32>, drift: vec3<f32>, t: f32) -> f32 {
    let q = p - drift * t;
    return noise3d(q * 3.1 + vec3<f32>(0.0, t * 0.6, 0.0)) * 0.012 + noise3d(q * 9.0 + vec3<f32>(t * 1.1, 0.0, -t * 0.7)) * 0.004;
}

// Dirt that gathers where a surface is hemmed in: in corners, under ledges and mouldings,
// between stones, where walls meet the ground. `open` is how much of the surroundings the
// surface sees (1 in the open).
fn crevice_grime(open: f32, amount: f32) -> vec3<f32> {
    let hemmed = saturate(1.0 - open) * saturate(amount);
    return mix(vec3<f32>(1.0), vec3<f32>(0.58, 0.54, 0.48), hemmed);
}
