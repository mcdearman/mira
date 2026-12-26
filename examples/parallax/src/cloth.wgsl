// Cloth and leather on a body that moves: the pictures are laid on from three sides of the
// body as it was made, whose places come in as the vertex colour, so they go with it.
// `flow.x` is how often they repeat in a metre, and the emissive what the cloth is dyed.
fn lean(xy: vec2<f32>) -> vec2<f32> {
    return (xy * 2.0 - 1.0) * vec2<f32>(1.0, -1.0);
}

fn surface(s: Surface, in: VertexOutput) -> Surface {
    var out = s;
    let k = in.more.z;
    let rest = in.color.rgb * k;
    let dpx = dpdx(rest);
    let dpy = dpdy(rest);
    let p = in.world_position;
    let n = normalize(in.world_normal);
    // Which way the skin faced as it was made: from how its place changes across the picture.
    var flat_normal = normalize(cross(dpdy(in.color.rgb), dpdx(in.color.rgb)) + vec3<f32>(0.0, 1e-7, 0.0));
    var w = pow(abs(flat_normal), vec3<f32>(4.0));
    w /= w.x + w.y + w.z;
    let uvs = array<vec2<f32>, 3>(vec2<f32>(rest.z, -rest.y), rest.xz, vec2<f32>(rest.x, -rest.y));
    let dxs = array<vec2<f32>, 3>(vec2<f32>(dpx.z, -dpx.y), dpx.xz, vec2<f32>(dpx.x, -dpx.y));
    let dys = array<vec2<f32>, 3>(vec2<f32>(dpy.z, -dpy.y), dpy.xz, vec2<f32>(dpy.x, -dpy.y));
    var color = vec3<f32>(0.0);
    var finish = vec3<f32>(0.0);
    var bent = vec3<f32>(0.0);
    for (var i = 0; i < 3; i++) {
        let part = w[i];
        if part < 0.02 {
            continue;
        }
        color += part * textureSampleGrad(base_color_texture, material_sampler, uvs[i], dxs[i], dys[i]).rgb;
        finish += part * textureSampleGrad(metallic_roughness_texture, material_sampler, uvs[i], dxs[i], dys[i]).rgb;
        let l = lean(textureSampleGrad(normal_texture, material_sampler, uvs[i], dxs[i], dys[i]).xy);
        bent += part * perturb_normal(n, p, uvs[i], vec3<f32>(l, sqrt(saturate(1.0 - dot(l, l)))));
    }
    // Mud at the hems and boots, and wear where the cloth stands out.
    let low = smoothstep(0.55, 0.05, in.color.g) * (0.35 + 0.65 * noise3d(in.color.rgb * 14.0));
    color = mix(color, vec3<f32>(0.13, 0.1, 0.07), low * 0.55);
    out.albedo = color * in.emissive.rgb;
    out.normal = normalize(bent);
    out.geometric = n;
    out.roughness = clamp(finish.g + low * 0.2, 0.05, 1.0);
    out.metallic = 0.0;
    out.occlusion = min(s.occlusion, 1.0) * finish.r;
    out.emissive = vec3<f32>(0.0);
    return out;
}
