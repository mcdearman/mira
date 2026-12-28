// ---- Smoke and fire: each box of air marched through along the view's rays. See smoke.rs. ----
//
// Two passes for each box. `light_cells` works out, for every cell, how much of the sun gets to
// it through the smoke between it and the sun (and through whatever shades it in the shadow
// maps), and how much of the sky gets to it from above. `fs_box` then marches each pixel's ray
// through the box, from where it goes in to where it comes out or meets the scene, taking the
// smoke's colour in the light it is given, the fire's own light, and how much of what is behind
// it is left (Beer and Lambert; the sun's light scattered forward as Henyey and Greenstein have
// it, with a lobe back as well). What is drawn is put over the picture before the tonemap, its
// light added and what it hides taken away.
#import mira::pbr

struct Plume {
    // xyz: the box's lowest corner, in the world. w: how big a cell is, in metres
    origin: vec4<f32>,
    // xyz: how many cells it has each way. w: the most steps a ray takes through it
    size: vec4<f32>,
    // rgb: the smoke's colour in the light. w: how much a metre of smoke at 1 hides
    smoke: vec4<f32>,
    // x: how bright its fire is, y: how much the sun's light scatters forward (-1 to 1),
    // z: the air's own temperature in kelvin
    more: vec4<f32>,
};

@group(1) @binding(0) var<uniform> plume: Plume;
// r: smoke, g: kelvin over the air.
@group(1) @binding(1) var field: texture_3d<f32>;
@group(1) @binding(2) var field_sampler: sampler;
// r: the sun's light that gets to each cell, g: the sky's.
@group(1) @binding(3) var lit: texture_3d<f32>;
#ifdef MSAA
@group(1) @binding(4) var scene_depth: texture_depth_multisampled_2d;
#else
@group(1) @binding(4) var scene_depth: texture_depth_2d;
#endif
@group(1) @binding(5) var lit_out: texture_storage_3d<rgba16float, write>;

// How bright the light of a metre of flame is, at 1500 kelvin, in the sun's units.
const FLAME = 14.0;

fn extent() -> vec3<f32> {
    return plume.size.xyz * plume.origin.w;
}

// The smoke and heat at a place in the world, fading out over the last cells to the box's sides
// and top so that its edges never show.
fn smoke_at(p: vec3<f32>) -> vec2<f32> {
    let uvw = (p - plume.origin.xyz) / extent();
    let s = textureSampleLevel(field, field_sampler, uvw, 0.0).rg;
    let cells = uvw * plume.size.xyz;
    let edge = min(min(cells.x, plume.size.x - cells.x), min(cells.z, plume.size.z - cells.z));
    let top = plume.size.y - cells.y;
    let fade = saturate(min(edge, top) / 2.0);
    return vec2<f32>(s.r * fade, s.g);
}

// How brightly gas this hot glows: as `glow_of` in smoke/grid.rs.
fn glow_of(kelvin: f32) -> f32 {
    let start = smoothstep(750.0, 1100.0, kelvin);
    let k = kelvin / 1500.0;
    return start * k * k * k * k;
}

// The colour of something this hot, brightest at 1: as `blackbody` in smoke/grid.rs.
fn blackbody(kelvin: f32) -> vec3<f32> {
    let t = clamp(kelvin, 800.0, 12000.0);
    let u = (0.860117757 + 1.54118254e-4 * t + 1.28641212e-7 * t * t) / (1.0 + 8.42420235e-4 * t + 7.08145163e-7 * t * t);
    let v = (0.317398726 + 4.22806245e-5 * t + 4.20481691e-8 * t * t) / (1.0 - 2.89741816e-5 * t + 1.61456053e-7 * t * t);
    let d = 2.0 * u - 8.0 * v + 4.0;
    let x = 3.0 * u / d;
    let y = 2.0 * v / d;
    let big_x = x / y;
    let big_z = (1.0 - x - y) / y;
    let rgb = max(vec3<f32>(
        3.2404542 * big_x - 1.5371385 - 0.4985314 * big_z,
        -0.9692660 * big_x + 1.8760108 + 0.0415560 * big_z,
        0.0556434 * big_x - 0.2040259 + 1.0572252 * big_z,
    ), vec3<f32>(0.0));
    return rgb / max(max(rgb.r, max(rgb.g, rgb.b)), 1e-6);
}

// Henyey-Greenstein: how much light scatters through the angle whose cosine is `c`.
fn scatter_phase(c: f32, g: f32) -> f32 {
    let d = 1.0 + g * g - 2.0 * g * c;
    return (1.0 - g * g) / (4.0 * PI * d * sqrt(d));
}

// Where a ray goes into and comes out of the box, as distances along it.
fn through_box(origin: vec3<f32>, dir: vec3<f32>) -> vec2<f32> {
    let inv = 1.0 / select(dir, vec3<f32>(1e-6), abs(dir) < vec3<f32>(1e-6));
    let a = (plume.origin.xyz - origin) * inv;
    let b = (plume.origin.xyz + extent() - origin) * inv;
    let near = min(a, b);
    let far = max(a, b);
    return vec2<f32>(max(max(near.x, near.y), near.z), min(min(far.x, far.y), far.z));
}

// The sun's shadow from the scene at a place: one tap of the cascade that covers it.
fn shaded(p: vec3<f32>) -> f32 {
    if view.shadow_params.y < 0.5 {
        return 1.0;
    }
    let depth = view_depth(p);
    for (var i = 0u; i < CASCADES; i++) {
        if depth < view.cascade_splits[i] {
            let clip = view.cascades[i] * vec4<f32>(p, 1.0);
            let ndc = clip.xyz / clip.w;
            let uv = vec2<f32>(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5);
            if any(uv < vec2<f32>(0.0)) || any(uv > vec2<f32>(1.0)) || ndc.z > 1.0 {
                return 1.0;
            }
            return textureSampleCompareLevel(shadow_map, shadow_sampler, uv, i, ndc.z);
        }
    }
    return 1.0;
}

// ---- How much light gets to each cell.

@compute @workgroup_size(4, 4, 4)
fn light_cells(@builtin(global_invocation_id) id: vec3<u32>) {
    let size = vec3<u32>(plume.size.xyz);
    if any(id >= size) {
        return;
    }
    let cell = plume.origin.w;
    let p = plume.origin.xyz + (vec3<f32>(id) + 0.5) * cell;
    let sigma = plume.smoke.w;
    // Toward the sun until out of the box: a step and a half of a cell at a time, at most 32.
    let sun = normalize(view.sun_direction.xyz);
    let span = through_box(p, sun).y;
    let steps = clamp(u32(span / (cell * 1.5)) + 1u, 1u, 32u);
    let step = span / f32(steps);
    var depth = 0.0;
    for (var i = 0u; i < steps; i++) {
        depth += smoke_at(p + sun * (f32(i) + 0.5) * step).r * sigma * step;
    }
    // And up, for the sky: fewer, longer steps.
    let up_span = through_box(p, vec3<f32>(0.0, 1.0, 0.0)).y;
    let up_step = up_span / 8.0;
    var up_depth = 0.0;
    for (var i = 0u; i < 8u; i++) {
        up_depth += smoke_at(p + vec3<f32>(0.0, (f32(i) + 0.5) * up_step, 0.0)).r * sigma * up_step;
    }
    let sunlit = exp(-depth) * shaded(p);
    textureStore(lit_out, id, vec4<f32>(sunlit, exp(-up_depth), 0.0, 1.0));
}

// ---- Drawing.

struct BoxOut {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) world_position: vec3<f32>,
};

// The box, as twelve triangles, from the eight corners; both its near and far sides are drawn,
// and the near ones give way to the far, so a ray is marched once whether or not the eye is in
// the box.
@vertex
fn vs_box(@builtin(vertex_index) i: u32) -> BoxOut {
    var corners = array<u32, 36>(
        0u, 2u, 1u, 1u, 2u, 3u,  4u, 5u, 6u, 5u, 7u, 6u,
        0u, 1u, 4u, 1u, 5u, 4u,  2u, 6u, 3u, 3u, 6u, 7u,
        0u, 4u, 2u, 2u, 4u, 6u,  1u, 3u, 5u, 3u, 7u, 5u,
    );
    let c = corners[i];
    let corner = vec3<f32>(f32(c & 1u), f32((c >> 1u) & 1u), f32((c >> 2u) & 1u));
    let p = plume.origin.xyz + corner * extent();
    var out: BoxOut;
    out.clip_position = view.view_proj * vec4<f32>(p, 1.0);
    out.world_position = p;
    return out;
}

@fragment
fn fs_box(in: BoxOut) -> @location(0) vec4<f32> {
    let pixel = in.clip_position.xy;
    let depth = textureLoad(scene_depth, vec2<i32>(pixel), 0);
    let uv = pixel * view.viewport.zw;
    let ndc = vec2<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0);
    // Where this pixel's ray starts: on the near plane, which for an orthographic camera is not
    // where the camera is.
    let start = view.inverse_view_proj * vec4<f32>(ndc, 1.0, 1.0);
    let eye = start.xyz / start.w;
    let far = view.inverse_view_proj * vec4<f32>(ndc, max(depth, 1e-7), 1.0);
    let end = far.xyz / far.w;
    let dir = normalize(end - eye);
    let scene = select(length(end - eye), 1e9, depth <= 0.0);
    let span = through_box(eye, dir);
    // Only the side the ray comes out of is marched from.
    let here = length(in.world_position - eye);
    if abs(here - span.x) < abs(here - span.y) && span.x > 0.0 {
        discard;
    }
    let begin = max(span.x, 0.0);
    let to = min(span.y, scene);
    if to <= begin {
        discard;
    }
    let cell = plume.origin.w;
    let most = max(plume.size.w, 1.0);
    let steps = clamp(ceil((to - begin) / (cell * 0.8)), 1.0, most);
    let step = (to - begin) / steps;
    // A different starting place for each pixel and frame: blended over time, they make it smooth.
    let offset = fract(interleaved_gradient_noise(pixel + view.temporal.x * 5.588238));
    let sigma = plume.smoke.w;
    let albedo = plume.smoke.rgb;
    // Light scattered once by smoke is mostly sent on forward (the bright edge of smoke against the
    // sun) and some back; what is scattered many times in thick smoke makes its sunlit side as
    // bright as a grey wall would be. Two lobes, scaled so that on average they are a wall's.
    let toward_sun = dot(dir, normalize(view.sun_direction.xyz));
    let lobes = mix(scatter_phase(toward_sun, -0.25), scatter_phase(toward_sun, plume.more.y), 0.65);
    let sun = view.sun_color.rgb * lobes * 4.0;
    let sky = sky_irradiance(vec3<f32>(0.0, 1.0, 0.0));
    var left = 1.0;
    var light = vec3<f32>(0.0);
    var first = to;
    for (var i = 0u; i < u32(steps); i++) {
        let t = begin + (f32(i) + offset) * step;
        let p = eye + dir * t;
        let s = smoke_at(p);
        let kelvin = plume.more.z + s.g;
        let thick = s.r * sigma;
        let shine = glow_of(kelvin) * plume.more.x;
        if thick <= 1e-4 && shine <= 1e-5 {
            continue;
        }
        first = min(first, t);
        let gets = textureSampleLevel(lit, field_sampler, (p - plume.origin.xyz) / extent(), 0.0).rg;
        let through = exp(-thick * step);
        // What a step of it scatters toward the eye, over all of the step (as Hillaire has it, so
        // that a long step is not brighter than short ones).
        let given = albedo * (sun * gets.r + sky * gets.g);
        light += left * given * (1.0 - through);
        // And the fire's own light.
        light += left * blackbody(kelvin) * shine * FLAME * step;
        left *= through;
        if left < 0.005 {
            break;
        }
    }
    let covered = 1.0 - left;
    // Haze in front of it, as over anything else that far off.
    let at = eye + dir * min(first, to);
    let none = apply_haze(vec3<f32>(0.0), at);
    let hazed = apply_haze(light, at) - none + none * covered;
    return vec4<f32>(max(hazed, vec3<f32>(0.0)), covered);
}
