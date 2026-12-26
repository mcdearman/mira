// Cloth and leather on a body that moves: the pictures are laid on from three sides of the
// body as it was made, whose places come in as the vertex colour, so they go with it.
// `flow.x` is how often they repeat in a metre, and the emissive what the cloth is dyed.
fn lean(xy: vec2<f32>) -> vec2<f32> {
    return (xy * 2.0 - 1.0) * vec2<f32>(1.0, -1.0);
}

// How far a place is from the nearest seam, and how far along it, by where on the coat as it was
// made it is.
fn seams(p: vec3<f32>, pattern: f32) -> vec2<f32> {
    var best = vec2<f32>(1.0, 0.0);
    let side = abs(p.x);
    if pattern < 1.5 {
        let shoulder = vec2<f32>(0.185, 1.425);
        let arm = normalize(vec2<f32>(0.644, -0.765));
        let along = dot(vec2<f32>(side, p.y) - shoulder, arm);
        let across = dot(vec2<f32>(side, p.y) - shoulder, vec2<f32>(0.765, 0.644));
        if along > 0.035 {
            // The sleeve: where it is set in, its under-seam, a patch at the elbow, the cuff.
            best = min_seam(best, vec2<f32>(abs(along - 0.05), atan2(p.z, across) * 0.06));
            if across < 0.0 {
                best = min_seam(best, vec2<f32>(abs(p.z + 0.012), along));
            }
            if p.z < 0.02 {
                let patch_at = vec2<f32>((along - 0.29) / 0.085, across / 0.042);
                best = min_seam(best, vec2<f32>(abs(length(patch_at) - 1.0) * 0.042, atan2(patch_at.y, patch_at.x) * 0.065));
            }
            best = min_seam(best, vec2<f32>(abs(along - 0.505), atan2(p.z, across) * 0.055));
        } else if p.y < 1.5 {
            // The yoke across the back, the side seams, the middle of the back, the waist, hems.
            if p.z < 0.02 {
                best = min_seam(best, vec2<f32>(abs(p.y - 1.365 - 0.05 * side), p.x));
                best = min_seam(best, vec2<f32>(side, p.y));
            }
            best = min_seam(best, vec2<f32>(abs(p.z + 0.02 + 0.03 * (p.y - 1.0)), p.y));
            best = min_seam(best, vec2<f32>(abs(p.y - 1.012), atan2(p.x, p.z) * 0.17));
            best = min_seam(best, vec2<f32>(abs(p.y - 0.605), atan2(p.x, p.z) * 0.24));
        } else {
            // The hood, from the brow back over the crown.
            best = min_seam(best, vec2<f32>(side, p.z + p.y));
            best = min_seam(best, vec2<f32>(abs(p.z - 0.085 - 0.02 * sin(p.y * 9.0)), p.y));
        }
    } else {
        best = min_seam(best, vec2<f32>(abs(side - 0.108), p.y + p.z));
        best = min_seam(best, vec2<f32>(abs(p.y - 1.398), p.x));
        best = min_seam(best, vec2<f32>(abs(p.y - 1.142), p.x + p.z));
        if p.z < -0.29 {
            best = min_seam(best, vec2<f32>(abs(max(side / 0.07, abs(p.y - 1.235) / 0.062) - 1.0) * 0.062, p.x + p.y));
        }
    }
    return best;
}

fn min_seam(a: vec2<f32>, b: vec2<f32>) -> vec2<f32> {
    return select(b, a, a.x < b.x);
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
    // Seams: the join itself in shade, the cloth drawn up beside it, and a row of stitches.
    var fold = 0.0;
    if in.more.w > 0.5 {
        let seam = seams(in.color.rgb, in.more.w);
        // As wide as a point of the picture at least, and as much fainter.
        let point = max(length(dpx), length(dpy)) / k;
        let fine = max(0.0013, point * 0.6);
        let join = exp(-seam.x * seam.x / (fine * fine)) * min(1.0, 0.0022 / fine);
        let drawn = smoothstep(0.03, 0.002, seam.x);
        let pucker = noise3d(vec3<f32>(seam.y * 95.0, seam.x * 30.0, 3.0)) - 0.5;
        let row = exp(-pow((seam.x - 0.0055) / max(0.0009, point * 0.6), 2.0)) * smoothstep(0.12, 0.3, abs(fract(seam.y * 210.0) - 0.5)) * saturate(0.0014 / max(point, 0.0005) - 0.2);
        fold = drawn;
        color *= 1.0 - 0.72 * join - drawn * (0.12 + 0.35 * pucker);
        color = mix(color, vec3<f32>(0.5, 0.42, 0.28), row * 0.6);
        finish.g = min(finish.g + 0.1 * drawn, 1.0);
    }
    // Rubbed pale where a coat is rubbed: shoulders, elbows, the edge of the hood.
    let rubs = smoothstep(0.45, 0.7, noise3d(in.color.rgb * 9.0) * 0.6 + noise3d(in.color.rgb * 31.0) * 0.4) * select(0.0, 1.0, in.more.w > 0.5);
    color *= 1.0 + 0.28 * rubs * (0.4 + 0.6 * smoothstep(1.1, 1.45, in.color.g));
    // Mud at the hems and boots, and wear where the cloth stands out.
    let low = smoothstep(0.55, 0.05, in.color.g) * (0.35 + 0.65 * noise3d(in.color.rgb * 14.0));
    color = mix(color, vec3<f32>(0.13, 0.1, 0.07), low * 0.55);
    // Wet up to where the water came (`view.game[2]` and `[3]`: at eight heights from the soles up,
    // see wading.rs): the cloth is darker, for light goes on into it from drop to drop, and shines.
    let height = in.color.g / 0.235 + (noise3d(in.color.rgb * 17.0) - 0.5) * 0.35;
    let below = clamp(i32(floor(height)), 0, 7);
    let above = min(below + 1, 7);
    let soaked = saturate(mix(view.game[2 + below / 4][below % 4], view.game[2 + above / 4][above % 4], saturate(height - f32(below))));
    color *= mix(vec3<f32>(1.0), vec3<f32>(0.42, 0.4, 0.38), soaked);
    out.albedo = color * in.emissive.rgb;
    out.normal = normalize(bent);
    out.geometric = n;
    out.roughness = clamp(mix(finish.g + low * 0.2, 0.24 + 0.25 * finish.g, soaked * 0.85), 0.05, 1.0);
    // Wet, it hangs in heavier folds, and the weave is filled.
    out.normal = normalize(mix(out.normal, n, soaked * 0.45));
    out.metallic = 0.0;
    out.occlusion = min(s.occlusion, 1.0) * finish.r * (1.0 - 0.25 * fold);
    out.emissive = vec3<f32>(0.0);
    return out;
}
