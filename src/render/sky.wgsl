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

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    // Two points along the pixel's ray (reversed-Z puts depth 1 on the near plane) give its
    // direction whether the rays spread from the eye or run side by side.
    let near = view.inverse_view_proj * vec4<f32>(in.ndc, 1.0, 1.0);
    let beyond = view.inverse_view_proj * vec4<f32>(in.ndc, 0.5, 1.0);
    let dir = normalize(beyond.xyz / beyond.w - near.xyz / near.w);
    var color = sample_sky(dir, 0.0);
    // The sun is not in the sky picture, which lights the scene; paint its disk here, its
    // light spread over the disk's solid angle.
    let radius = view.sh[0].w;
    let away = length(dir - view.sun_direction.xyz);
    if away < radius * 1.3 {
        let disk = 1.0 - smoothstep(0.85, 1.18, away / radius);
        let clear = textureSampleLevel(sky_texture, sky_sampler, sky_uv(dir), 0.0).a;
        // A sun large enough to look at is dimmer to the eye than its light on the ground would
        // have it, more so toward its edge, and its face boils.
        let large = smoothstep(0.01, 0.04, radius);
        let across = saturate(away / radius);
        let face = mix(1.0, mix(0.11, 0.02, pow(1.0 - sqrt(1.0 - across * across), 0.8)) * (0.6 + 0.5 * noise3d(dir * 42.0) + 0.3 * noise3d(dir * 130.0) + 0.16 * noise3d(dir * 380.0)), large);
        color += view.sun_color.rgb * disk * face * clear / (PI * radius * radius);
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
