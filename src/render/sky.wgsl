// The sky behind everything.
#import mira::pbr

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) ndc: vec2<f32>,
};

// One triangle covering the screen, on the far plane (depth 0 with reversed Z), so anything
// drawn hides it.
@vertex
fn vs_main(@builtin(vertex_index) index: u32) -> VertexOutput {
    let uv = vec2<f32>(f32((index << 1u) & 2u), f32(index & 2u));
    let ndc = uv * 2.0 - 1.0;
    var out: VertexOutput;
    out.clip_position = vec4<f32>(ndc, 0.0, 1.0);
    out.ndc = ndc;
    return out;
}

// A direction turned as the stars are.
fn among_stars(d: vec3<f32>) -> vec3<f32> {
    let q = view.heavens.turned;
    return d + 2.0 * cross(q.xyz, cross(q.xyz, d) + q.w * d);
}

// The stars toward a direction among them, a pixel being this wide.
fn stars(d: vec3<f32>, texel: f32) -> vec3<f32> {
    var light = vec3<f32>(0.0);
    for (var layer = 0u; layer < 2u; layer++) {
        let scale = select(170.0, 70.0, layer == 0u);
        let q = d * scale;
        let cell = floor(q);
        let h = hash31(cell);
        if h > 0.955 {
            let at = cell + 0.2 + 0.6 * vec3<f32>(hash31(cell + 17.3), hash31(cell + 41.7), hash31(cell + 73.1));
            // As small as a pixel shows, and no brighter for being drawn larger.
            let size = max(texel * 0.62, 0.0005) * scale;
            let away = distance(normalize(at) * scale, q) / size;
            // Few are bright, and most only just seen.
            let bright = pow(hash31(cell + 5.9), 16.0) * 3.0 + 0.045;
            let tint = mix(vec3<f32>(1.08, 0.95, 0.84), vec3<f32>(0.84, 0.93, 1.12), hash31(cell + 97.9));
            light += tint * bright * select(0.35, 1.0, layer == 0u) * exp(-away * away) * min(1.0, 0.0011 / max(texel, 0.0005));
        }
    }
    // The band of the ones too faint to tell apart, with the dark dust along its middle.
    let across = dot(d, vec3<f32>(0.45, 0.62, 0.64));
    let band = exp(-across * across * 14.0);
    if band > 0.02 {
        let cloud = noise3d(d * 5.0) * 0.5 + noise3d(d * 11.0) * 0.3 + noise3d(d * 27.0) * 0.2;
        let dust = noise3d(d * 7.0 + 3.0) * 0.6 + noise3d(d * 19.0) * 0.4;
        light += vec3<f32>(0.0052, 0.0054, 0.0062) * band * cloud * cloud * 2.0 * (1.0 - 0.85 * smoothstep(0.42, 0.7, dust) * exp(-across * across * 90.0));
    }
    return light;
}

// What is beyond the air: the stars, and the moon before them.
fn beyond_the_air(dir: vec3<f32>, texel: f32) -> vec3<f32> {
    let p = view.heavens;
    if dir.y < -0.02 {
        return vec3<f32>(0.0);
    }
    var light = vec3<f32>(0.0);
    var open = 1.0;
    let radius = p.sun_light.w;
    let to_moon = dot(dir, p.moon.xyz);
    let off = dir - p.moon.xyz * to_moon;
    let across = length(off) / max(radius, 1e-6);
    let soft = texel / max(radius, 1e-6);
    if radius > 0.0 && to_moon > 0.0 && across < 1.0 + soft {
        // The way its face is turned there, and what of it the sun is on.
        let round = min(across, 0.9999);
        let normal = off / max(length(off), 1e-6) * round - p.moon.xyz * sqrt(1.0 - round * round);
        let lit = dot(normal, p.sun.xyz);
        let faces = dot(normal, -dir);
        // Dust sends light back the way it came: a full moon is as bright at its edge.
        let bright = 2.0 * saturate(lit) / (saturate(lit) + max(faces, 0.05));
        let side = normalize(cross(p.pole.xyz, p.moon.xyz));
        let place = vec3<f32>(dot(normal, side), dot(normal, cross(p.moon.xyz, side)), faces);
        let seas = noise3d(place * 1.9 + 4.2) * 0.6 + noise3d(place * 4.7 + 1.3) * 0.28 + noise3d(place * 13.0) * 0.12;
        let face = mix(1.12, 0.5, smoothstep(0.46, 0.62, seas)) * (0.88 + 0.24 * noise3d(place * 24.0));
        let disk = 1.0 - smoothstep(1.0 - soft, 1.0 + soft, across);
        light = vec3<f32>(1.0, 0.97, 0.91) * (bright * face * p.moon.w + p.moon.w * 0.006) * disk;
        open = 1.0 - disk;
    }
    if p.sun.w > 0.0 {
        light += stars(among_stars(dir), texel) * p.sun.w * open;
    }
    return light * through_air(dir.y);
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    // Which way the pixel's ray goes, without two places on it to take one from the other: far
    // from the middle of the world those are told apart too coarsely, and the sky is in shreds.
    // Endlessly far off, at depth 0, is a direction where the rays spread from the eye; where they
    // run side by side all go the way that depth falls.
    let ahead = view.inverse_view_proj * vec4<f32>(in.ndc, 0.0, 1.0);
    let nearer = view.inverse_view_proj[2];
    let dir = normalize(select(-nearer.xyz * sign(ahead.w), ahead.xyz * sign(nearer.w), abs(nearer.w) > 1e-6));
    // How much of the sky a pixel takes in, across.
    let texel = max(length(dpdx(dir)), length(dpdy(dir)));
    var color: vec3<f32>;
    var clear: f32;
    var sun = view.sun_direction.xyz;
    var sun_light = view.sun_color.rgb;
    var radius = view.sh[0].w;
    if view.heavens.pictures.w > 0.0 {
        // The sun of a sky that goes with the hour is where it is whatever lights the scene.
        let seen = painted_sky(dir, 0.0);
        clear = seen.a;
        sun = view.heavens.sun.xyz;
        sun_light = view.heavens.sun_light.rgb;
        radius = view.heavens.sizes.w;
        color = seen.rgb + beyond_the_air(dir, texel) * clear;
    } else {
        color = sample_sky(dir, 0.0);
        clear = textureSampleLevel(sky_texture, sky_sampler, sky_uv(dir), 0, 0.0).a;
    }
    // The sun is not in the sky picture, which lights the scene; paint its disk here, its
    // light spread over the disk's solid angle.
    let away = length(dir - sun);
    if away < radius * 1.3 {
        let disk = 1.0 - smoothstep(0.85, 1.18, away / radius);
        // A sun large enough to look at is dimmer to the eye than its light on the ground would
        // have it, more so toward its edge, and its face boils.
        let large = smoothstep(0.01, 0.04, radius);
        let across = saturate(away / radius);
        let face = mix(1.0, mix(0.11, 0.02, pow(1.0 - sqrt(1.0 - across * across), 0.8)) * (0.6 + 0.5 * noise3d(dir * 42.0) + 0.3 * noise3d(dir * 130.0) + 0.16 * noise3d(dir * 380.0)), large);
        color += sun_light * disk * face * clear / (PI * radius * radius);
    }
    // The haze thickens toward the horizon, as it does over the land.
    let below = saturate(-dir.y * 8.0);
    color = mix(color, sample_sky(normalize(vec3<f32>(dir.x, 0.03, dir.z)), view.fog.w - 4.0), below);
    // The view modes that are readings of the scene want a plain ground to be read against.
    if view.shadow_params.z == 1.0 || view.shadow_params.z == 3.0 {
        color = vec3<f32>(0.03) / max(view.camera_forward.w, 1e-4);
    }
    return vec4<f32>(color, 1.0);
}
