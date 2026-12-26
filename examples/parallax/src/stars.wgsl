// The lens in the crown: stars that are not those of the sky outside, drifting.
fn star_layer(uv: vec2<f32>, size: f32, dense: f32) -> f32 {
    let q = uv * size;
    let cell = floor(q);
    let h = vec3<f32>(noise3d(vec3<f32>(cell * 7.31, 1.7)), noise3d(vec3<f32>(cell * 5.17, 9.2)), noise3d(vec3<f32>(cell * 3.77, 4.4)));
    let at = cell + 0.2 + 0.6 * h.xy;
    let d = distance(q, at);
    return select(0.0, pow(saturate(h.z * 1.4 - 0.2), 6.0) * 30.0, h.z > dense) * exp(-d * d * 160.0);
}

fn surface(s: Surface, in: VertexOutput) -> Surface {
    var out = s;
    let turn = time() * 0.004;
    let uv = mat2x2<f32>(cos(turn), sin(turn), -sin(turn), cos(turn)) * in.uv;
    let band = uv.x * 0.8 + uv.y * 0.45 + 0.25 * noise3d(vec3<f32>(uv * 2.2, 3.0)) - 0.1;
    let cloud = exp(-band * band * 9.0) * (0.35 + 0.9 * noise3d(vec3<f32>(uv * 5.0, 1.0))) * smoothstep(0.25, 0.6, noise3d(vec3<f32>(uv * 9.0, 7.0)) + 0.25);
    let warm = noise3d(vec3<f32>(uv * 3.0, 12.0));
    let stars = star_layer(uv, 22.0, 0.45) + star_layer(uv + 3.7, 47.0, 0.4) * 0.6 + star_layer(uv + 9.1, 90.0, 0.35) * 0.35;
    out.emissive = mix(vec3<f32>(0.10, 0.16, 0.34), vec3<f32>(0.42, 0.24, 0.2), warm) * cloud * 0.9 + mix(vec3<f32>(0.7, 0.85, 1.2), vec3<f32>(1.3, 0.95, 0.7), warm) * stars + vec3<f32>(0.004, 0.006, 0.014);
    out.albedo = vec3<f32>(0.004);
    return out;
}
