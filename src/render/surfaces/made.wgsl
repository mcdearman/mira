// What a thing is made of (`mira.MadeOf`): its pictures laid on from three sides, in metres and
// in the thing's own frame, so that any mesh will do, nothing is stretched, and the grain goes
// with it as it moves. `flow.x` is how often the pictures repeat in a metre.

struct Laid {
    color: vec4<f32>,
    lean: vec3<f32>,
    finish: vec3<f32>,
};

// The pictures seen along one axis: `across` and `down` are the ways of the picture's own sides.
fn laid(uv: vec2<f32>, dx: vec2<f32>, dy: vec2<f32>, across: vec3<f32>, down: vec3<f32>, relief: f32) -> Laid {
    let lean = (textureSampleGrad(normal_texture, material_sampler, uv, dx, dy).xy * 2.0 - 1.0) * vec2<f32>(1.0, -1.0) * relief;
    return Laid(
        textureSampleGrad(base_color_texture, material_sampler, uv, dx, dy),
        across * lean.x + down * lean.y,
        textureSampleGrad(metallic_roughness_texture, material_sampler, uv, dx, dy).rgb,
    );
}

fn surface(s: Surface, in: VertexOutput) -> Surface {
    var out = s;
    let often = in.more.z;
    let q = in.own_position * often;
    let dx = dpdx(q);
    let dy = dpdy(q);
    // Its own axes, as they lie in the world.
    let own = mat3x3<f32>(in.own_x, in.own_y, cross(in.own_x, in.own_y));
    let n = s.geometric;
    let facing = n * own;
    var w = pow(abs(facing), vec3<f32>(5.0));
    w /= w.x + w.y + w.z;
    let relief = in.params.z;
    let x = laid(vec2<f32>(q.z, -q.y), vec2<f32>(dx.z, -dx.y), vec2<f32>(dy.z, -dy.y), vec3<f32>(0.0, 0.0, 1.0), vec3<f32>(0.0, -1.0, 0.0), relief);
    let y = laid(q.xz, dx.xz, dy.xz, vec3<f32>(1.0, 0.0, 0.0), vec3<f32>(0.0, 0.0, 1.0), relief);
    let z = laid(vec2<f32>(q.x, -q.y), vec2<f32>(dx.x, -dx.y), vec2<f32>(dy.x, -dy.y), vec3<f32>(1.0, 0.0, 0.0), vec3<f32>(0.0, -1.0, 0.0), relief);
    // Where two sides meet the higher of the two shows, as one stone stands before another.
    w *= 0.15 + vec3<f32>(x.color.a, y.color.a, z.color.a);
    w /= w.x + w.y + w.z;
    let color = x.color.rgb * w.x + y.color.rgb * w.y + z.color.rgb * w.z;
    let finish = x.finish * w.x + y.finish * w.y + z.finish * w.z;
    let lean = x.lean * w.x + y.lean * w.y + z.lean * w.z;
    out.albedo = color * in.color.rgb * weathering(in.world_position, n, in.extra.z);
    out.normal = normalize(n + own * lean);
    out.roughness = clamp(in.params.x * finish.g, 0.03, 1.0);
    out.metallic = saturate(finish.b);
    // The engine has read the shade by the mesh's texture coordinates, which mean nothing here:
    // that is taken out again, and what else hems the place in is kept.
    let read = textureSampleGrad(metallic_roughness_texture, material_sampler, in.uv, dpdx(in.uv), dpdy(in.uv)).r;
    out.occlusion = min(s.occlusion / max(read, 0.05), 1.0) * finish.r;
    return out;
}
