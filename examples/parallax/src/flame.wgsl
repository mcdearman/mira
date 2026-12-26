// A jet's flame. `color.r` is how far down it a place is, 0 to 1, and `color.g` which jet it is.
// It is drawn as many points as it is thick, and the blend over time makes a veil of them.
fn surface(s: Surface, in: VertexOutput) -> Surface {
    var out = s;
    let down = in.color.r;
    let p = in.world_position;
    let facing = abs(dot(normalize(in.world_normal), normalize(view.camera_position.xyz - p)));
    let now = time();
    // Gas torn off its sides, running down.
    let torn = noise3d(vec3<f32>(p.x * 26.0, p.y * 9.0 + now * 21.0, p.z * 26.0 + in.color.g * 7.0)) * 0.6 + noise3d(vec3<f32>(p.x * 61.0, p.y * 24.0 + now * 38.0, p.z * 61.0)) * 0.4;
    // Bright knots where the waves in it cross.
    let knots = 0.5 + 0.5 * cos(down * 34.0 - 1.0);
    let thick = pow(facing, 1.35) * (1.0 - smoothstep(0.25, 1.0, down + (torn - 0.5) * 0.7)) * (0.72 + 0.5 * torn);
    let point = hash31(vec3<f32>(floor(in.clip_position.xy), floor(now * 60.0) % 64.0));
    if point > thick * 0.85 {
        discard;
    }
    let core = pow(facing, 3.6) * (1.0 - smoothstep(0.0, 0.5, down)) * (0.55 + 0.6 * knots);
    let blue = vec3<f32>(0.1, 0.34, 1.0) * 5.0;
    let hot = vec3<f32>(0.8, 0.88, 1.0) * 15.0;
    let amber = vec3<f32>(1.0, 0.36, 0.1) * 5.0;
    out.albedo = vec3<f32>(0.0);
    out.roughness = 1.0;
    out.metallic = 0.0;
    out.emissive = mix(mix(blue, amber, smoothstep(0.3, 0.8, down)), hot, saturate(core));
    return out;
}
