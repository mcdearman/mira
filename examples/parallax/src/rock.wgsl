// Loose stones: their pictures laid on from the three sides in the world's own metres, so no
// stone is a stretched copy of another. The emissive is the colour of what has settled on
// top, `subsurface` how much; `flow.x` is how often the pictures repeat in a metre.
fn lean(xy: vec2<f32>) -> vec2<f32> {
    return (xy * 2.0 - 1.0) * vec2<f32>(1.0, -1.0);
}

struct Side {
    color: vec4<f32>,
    lean: vec3<f32>,
    finish: vec3<f32>,
};

fn side(uv: vec2<f32>, dx: vec2<f32>, dy: vec2<f32>, u: vec3<f32>, v: vec3<f32>) -> Side {
    let l = lean(textureSampleGrad(normal_texture, material_sampler, uv, dx, dy).xy);
    return Side(textureSampleGrad(base_color_texture, material_sampler, uv, dx, dy), u * l.x + v * l.y, textureSampleGrad(metallic_roughness_texture, material_sampler, uv, dx, dy).rgb);
}

fn surface(s: Surface, in: VertexOutput) -> Surface {
    var out = s;
    let p = in.world_position;
    let k = in.more.z;
    let dpx = dpdx(p) * k;
    let dpy = dpdy(p) * k;
    let q = p * k;
    let n = normalize(in.world_normal);
    var w = pow(abs(n), vec3<f32>(4.0));
    w /= w.x + w.y + w.z;
    let x = side(vec2<f32>(q.z, -q.y), vec2<f32>(dpx.z, -dpx.y), vec2<f32>(dpy.z, -dpy.y), vec3<f32>(0.0, 0.0, 1.0), vec3<f32>(0.0, -1.0, 0.0));
    let y = side(q.xz, dpx.xz, dpy.xz, vec3<f32>(1.0, 0.0, 0.0), vec3<f32>(0.0, 0.0, 1.0));
    let z = side(vec2<f32>(q.x, -q.y), vec2<f32>(dpx.x, -dpx.y), vec2<f32>(dpy.x, -dpy.y), vec3<f32>(1.0, 0.0, 0.0), vec3<f32>(0.0, -1.0, 0.0));
    let c = x.color * w.x + y.color * w.y + z.color * w.z;
    let f = x.finish * w.x + y.finish * w.y + z.finish * w.z;
    // The tint is worked from the colour's own shade of the instance.
    var color = c.rgb * in.color.rgb;
    let settled = smoothstep(0.35, 0.75, n.y + (c.a - 0.5) * 0.5 + (noise3d(p * 1.7) - 0.5) * 0.5) * in.extra.y;
    color = mix(color, in.emissive.rgb * (0.8 + 0.4 * c.a), settled);
    out.albedo = color;
    out.normal = normalize(n + (x.lean * w.x + y.lean * w.y + z.lean * w.z) * (1.0 - settled * 0.7));
    out.geometric = n;
    out.roughness = clamp(mix(f.y * in.params.x, 0.85, settled), 0.05, 1.0);
    out.metallic = 0.0;
    out.occlusion = min(s.occlusion, 1.0) * f.x;
    out.subsurface = 0.0;
    out.emissive = vec3<f32>(0.0);
    return out;
}
