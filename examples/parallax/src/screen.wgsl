// The monitor's glass: the picture its camera draws, or, while that is off, a dim grid.
// The material's emissive.r says how much of the picture there is.
fn surface(s: Surface, in: VertexOutput) -> Surface {
    var out = s;
    let uv = in.uv;
    let seen = textureSampleLevel(base_color_texture, material_sampler, uv, 0.0).rgb;
    let edge = min(min(uv.x, 1.0 - uv.x), min(uv.y, 1.0 - uv.y));
    let lit = in.emissive.r;
    let grid = max(smoothstep(0.985, 1.0, cos(uv.x * 6.2832 * 12.0)), smoothstep(0.985, 1.0, cos(uv.y * 6.2832 * 7.0)));
    let idle = vec3<f32>(0.02, 0.05, 0.06) + vec3<f32>(0.1, 0.3, 0.34) * grid;
    // A ring in the middle, for where one is going.
    let q = (uv - 0.5) * vec2<f32>(1.6, 1.0);
    let ring = smoothstep(0.006, 0.002, abs(length(q) - 0.07)) + smoothstep(0.004, 0.001, abs(q.y)) * step(0.09, abs(q.x)) * step(abs(q.x), 0.16);
    out.emissive = (mix(idle, seen * 1.5, lit) + vec3<f32>(0.5, 0.36, 0.16) * ring * 0.5) * smoothstep(0.0, 0.035, edge);
    out.albedo = vec3<f32>(0.004);
    out.roughness = 0.08;
    out.metallic = 0.0;
    return out;
}
