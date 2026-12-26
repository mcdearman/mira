// The land: one material on the level and another where rock shows, in one set of textures.
// The first's colour is the base colour (its height in alpha), the second's the height map's;
// the normal picture has the first's in xy and the second's in zw, the finish picture shade
// and roughness the same way. `flow` is how often each repeats in a metre. The vertex colour
// says how much rock (r), how wet (g) and how open to the sky (b) each place is; the emissive
// is the colour of what lies on the rock's ledges, and `subsurface` how much of it. In place
// of a texture's place the mesh carries how much of the sun reaches it past the mountains (x)
// and how much of it is rubble (y). `weathering` is 1 for rock laid down in beds.
fn lean(xy: vec2<f32>) -> vec2<f32> {
    return (xy * 2.0 - 1.0) * vec2<f32>(1.0, -1.0);
}

struct Rock {
    color: vec3<f32>,
    height: f32,
    lean: vec3<f32>,
    shade: f32,
    rough: f32,
};

fn hash23(p: vec2<f32>) -> vec3<f32> {
    var q = fract(vec3<f32>(p.xyx) * vec3<f32>(0.1031, 0.1030, 0.0973));
    q += dot(q, q.yxz + 33.33);
    return fract((q.xxy + q.yzz) * q.zyx);
}

// One picture of the rock, laid on from one side. `wide` is a second reading of it at a longer
// repeat, that takes over with distance so that neither ever shows as a pattern.
fn rock_side(near: vec2<f32>, dx: vec2<f32>, dy: vec2<f32>, u: vec3<f32>, v: vec3<f32>, broad: f32, bow: vec2<f32>) -> Rock {
    var c = vec4<f32>(0.0);
    var l = vec2<f32>(0.0);
    var f = vec2<f32>(0.0);
    if broad < 0.99 {
        c += textureSampleGrad(height_texture, material_sampler, near, dx, dy) * (1.0 - broad);
        l += lean(textureSampleGrad(normal_texture, material_sampler, near, dx, dy).zw) * (1.0 - broad);
        f += textureSampleGrad(metallic_roughness_texture, material_sampler, near, dx, dy).ba * (1.0 - broad);
    }
    if broad > 0.01 {
        let k = 0.19;
        let wide = near * k + bow;
        c += textureSampleGrad(height_texture, material_sampler, wide, dx * k, dy * k) * broad;
        l += lean(textureSampleGrad(normal_texture, material_sampler, wide, dx * k, dy * k).zw) * 2.6 * broad;
        f += textureSampleGrad(metallic_roughness_texture, material_sampler, wide, dx * k, dy * k).ba * broad;
    }
    return Rock(c.rgb, c.a, u * l.x + v * l.y, f.x, f.y);
}

struct Stone {
    lean: vec2<f32>,
    // Above nought on a stone, up to 1 on top of it.
    there: f32,
    // Its own number.
    own: f32,
    // Less than 1 beside a stone, where it shuts out the light.
    open: f32,
};

// Broken stones lying about, one to a cell or none: `p` in cells. Each is a block with sides
// that were split, turned and tipped its own way.
fn stones(p: vec2<f32>, few: f32) -> Stone {
    let i = floor(p);
    var best = Stone(vec2<f32>(0.0), 0.0, 0.0, 1.0);
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let cell = i + vec2<f32>(f32(x), f32(y));
            let h = hash23(cell);
            let g = hash23(cell + 71.3);
            if g.x < few {
                continue;
            }
            let d = p - cell - h.xy;
            let turn = vec2<f32>(cos(h.z * 6.283), sin(h.z * 6.283));
            let q = vec2<f32>(dot(d, turn), turn.x * d.y - turn.y * d.x);
            let long = 0.62 + 0.38 * g.y;
            // Six sides, no two alike.
            let side = max(max(abs(q.x + 0.05) * long, abs(q.y)), max(abs(q.x * 0.6 + q.y * (0.55 + 0.3 * g.z)), abs(q.x * 0.5 - q.y * (0.9 - 0.3 * g.y))));
            let r = 0.2 + 0.36 * g.z * g.z;
            let within = (r - side) / 0.07;
            if within <= 0.0 {
                best.open = min(best.open, mix(0.45, 1.0, saturate(-within * 0.55)));
            } else if within * (0.4 + h.y) + r * 3.0 > best.there {
                let edge = saturate(within);
                best.there = within * (0.4 + h.y) + r * 3.0;
                best.lean = (h.xy - 0.5) * 1.5 + normalize(d + 0.0001) * (1.0 - edge) * 1.1;
                best.own = fract(h.z * 7.7 + g.y);
            }
        }
    }
    if best.there > 0.0 {
        best.open = 1.0;
        best.there = min(best.there, 1.0);
    }
    return best;
}

fn surface(s: Surface, in: VertexOutput) -> Surface {
    var out = s;
    let p = in.world_position;
    let dpx = dpdx(p);
    let dpy = dpdy(p);
    let n = normalize(in.world_normal);
    let away = distance(p, view.camera_position.xyz);
    let often = in.more.zw;

    // The level ground, near and then far off at a longer repeat turned aside, so that no
    // pattern shows.
    let turn = mat2x2<f32>(0.8, 0.6, -0.6, 0.8);
    let uv = p.xz * often.x;
    let wide = turn * p.xz * often.x * 0.31;
    let far = smoothstep(6.0, 45.0, away) * 0.75 + 0.12;
    let near_color = textureSampleGrad(base_color_texture, material_sampler, uv, dpx.xz * often.x, dpy.xz * often.x);
    let wide_color = textureSampleGrad(base_color_texture, material_sampler, wide, turn * dpx.xz * often.x * 0.31, turn * dpy.xz * often.x * 0.31);
    let near_lean = lean(textureSampleGrad(normal_texture, material_sampler, uv, dpx.xz * often.x, dpy.xz * often.x).xy);
    let wide_lean = lean(textureSampleGrad(normal_texture, material_sampler, wide, turn * dpx.xz * often.x * 0.31, turn * dpy.xz * often.x * 0.31).xy) * turn;
    let finish = textureSampleGrad(metallic_roughness_texture, material_sampler, uv, dpx.xz * often.x, dpy.xz * often.x);
    var color = mix(near_color.rgb, wide_color.rgb, far);
    let l = mix(near_lean, wide_lean, far);
    var bend = vec3<f32>(l.x, 0.0, l.y);
    var rough = finish.g;
    var shade = mix(finish.r, 1.0, far * 0.5);
    let height = mix(near_color.a, wide_color.a, far);

    // Rock, from the sides it can be seen from.
    let steep = smoothstep(0.86, 0.66, n.y) * smoothstep(0.02, 0.09, in.color.r);
    let rubble = in.uv.y;
    let bedded = in.extra.z;
    let ground = saturate(in.color.r + steep * 0.95 + (noise3d(p * 0.35) - 0.5) * 0.5 * in.color.r);
    if ground > 0.01 {
        let broad = smoothstep(22.0, 150.0, away) * 0.92;
        let bow = vec2<f32>(noise3d(p * 0.011) * 0.9, noise3d(p * 0.015 + 5.0) * 0.7);
        var w = pow(abs(n), vec3<f32>(6.0));
        w /= w.x + w.y + w.z;
        w = max(w - 0.03, vec3<f32>(0.0));
        w /= w.x + w.y + w.z;
        let k = often.y;
        var rock = Rock(vec3<f32>(0.0), 0.0, vec3<f32>(0.0), 0.0, 0.0);
        if w.x > 0.0 {
            let r = rock_side(vec2<f32>(p.z, -p.y) * k, vec2<f32>(dpx.z, -dpx.y) * k, vec2<f32>(dpy.z, -dpy.y) * k, vec3<f32>(0.0, 0.0, 1.0), vec3<f32>(0.0, -1.0, 0.0), broad, bow);
            rock = Rock(rock.color + r.color * w.x, rock.height + r.height * w.x, rock.lean + r.lean * w.x, rock.shade + r.shade * w.x, rock.rough + r.rough * w.x);
        }
        if w.y > 0.0 {
            let r = rock_side(p.xz * k, dpx.xz * k, dpy.xz * k, vec3<f32>(1.0, 0.0, 0.0), vec3<f32>(0.0, 0.0, 1.0), broad, bow);
            rock = Rock(rock.color + r.color * w.y, rock.height + r.height * w.y, rock.lean + r.lean * w.y, rock.shade + r.shade * w.y, rock.rough + r.rough * w.y);
        }
        if w.z > 0.0 {
            let r = rock_side(vec2<f32>(p.x, -p.y) * k + 0.37, vec2<f32>(dpx.x, -dpx.y) * k, vec2<f32>(dpy.x, -dpy.y) * k, vec3<f32>(1.0, 0.0, 0.0), vec3<f32>(0.0, -1.0, 0.0), broad, bow);
            rock = Rock(rock.color + r.color * w.z, rock.height + r.height * w.z, rock.lean + r.lean * w.z, rock.shade + r.shade * w.z, rock.rough + r.rough * w.z);
        }
        rock.color *= mix(1.0, 0.45 + 1.0 * rock.height, broad);
        let sheer = smoothstep(0.62, 0.3, n.y);
        if bedded > 0.5 {
            // Each bed its own shade, wherever it comes out: the beds dip, and are bent.
            let y = p.y + p.x * 0.03 - p.z * 0.021 + (noise3d(vec3<f32>(p.x * 0.011, 1.0, p.z * 0.011)) - 0.5) * 8.0;
            let bend = (noise3d(p * 0.4) - 0.5) * 0.5;
            let broad_bed = noise3d(vec3<f32>(0.3, y * 0.13, 0.7));
            let thin_bed = noise3d(vec3<f32>(0.6, (y + bend) * 0.62, 0.2));
            let line = noise3d(vec3<f32>(0.9, (y + bend * 0.5) * 2.3, 0.4));
            var tint = mix(vec3<f32>(0.7, 0.6, 0.6), vec3<f32>(1.18, 1.1, 1.02), smoothstep(0.25, 0.7, broad_bed));
            tint = mix(tint, vec3<f32>(1.35, 1.5, 1.6), smoothstep(0.68, 0.78, thin_bed) * 0.6);
            tint *= mix(1.0, 0.62, smoothstep(0.72, 0.8, line) * smoothstep(0.45, 0.65, broad_bed + 0.1));
            rock.color *= mix(vec3<f32>(0.92, 0.88, 0.86), tint, sheer * 0.9 + 0.1);
            // What runs down a wall after rain leaves it black, in streaks from every ledge,
            // more on some stretches than others; and here and there white.
            let stretch = smoothstep(0.38, 0.68, noise3d(p * vec3<f32>(0.022, 0.03, 0.022) + 7.0));
            let run = noise3d(p * vec3<f32>(0.42, 0.016, 0.42)) * 0.55 + noise3d(p * vec3<f32>(1.7, 0.05, 1.7)) * 0.3 + noise3d(p * vec3<f32>(5.5, 0.16, 5.5)) * 0.15;
            let varnish = smoothstep(0.5, 0.68, run + (stretch - 0.6) * 0.22) * sheer * (0.35 + 0.65 * stretch);
            rock.color = mix(rock.color, vec3<f32>(0.052, 0.04, 0.038) + rock.color * 0.14, varnish * 0.68);
            rock.rough = mix(rock.rough, 0.55, varnish * 0.7);
            let white = smoothstep(0.66, 0.78, noise3d(p * vec3<f32>(0.9, 0.03, 0.9) + 31.0)) * sheer * (1.0 - varnish);
            rock.color = mix(rock.color, rock.color * 1.5 + 0.09, white * 0.45);
        } else {
            // Wet and shaded gullies are darker, and ribs paler, down the way the rock falls.
            let run = noise3d(p * vec3<f32>(0.12, 0.018, 0.12)) * 0.6 + noise3d(p * vec3<f32>(0.6, 0.06, 0.6)) * 0.4;
            rock.color *= 0.3 + 1.45 * run;
            // Whole buttresses are of another stone: a browner, a greyer, a rusted one.
            let kind = noise3d(p * 0.021 + 3.0);
            rock.color *= mix(vec3<f32>(1.06, 0.97, 0.88), vec3<f32>(0.78, 0.84, 0.92), smoothstep(0.35, 0.65, kind));
        }
        // Rubble at the foot: boulders among blocks among grit, all of the wall's own stone.
        let heaped = rubble * smoothstep(0.7, 0.82, n.y);
        if heaped > 0.01 {
            let turned = vec2<f32>(p.x * 0.8 + p.z * 0.6, -p.x * 0.6 + p.z * 0.8) + vec2<f32>(noise3d(p * 0.9), noise3d(p * 0.9 + 9.0)) * 0.35;
            var often_ = 0.85;
            var l = vec2<f32>(0.0);
            var own = noise3d(p * 0.8) * 0.5 + 0.1;
            var open = 1.0;
            var top = 0.0;
            // From the largest down: what is not under a stone shows the next size.
            for (var size = 0; size < 4; size++) {
                // Too small to be seen from here.
                let seen = smoothstep(0.55, 0.2, away * often_ * 0.0022);
                if seen <= 0.0 {
                    break;
                }
                let lying = stones(turned * often_ + f32(size) * 5.3, 0.34 - 0.08 * f32(size));
                if lying.there > 0.0 {
                    l = lying.lean * seen;
                    own = mix(own, lying.own, seen);
                    top = lying.there;
                    break;
                }
                open *= mix(1.0, lying.open, seen);
                often_ *= 2.55;
            }
            // Every stone is cut from another place in the wall, and lies any way up.
            let k2 = often.y * 1.6;
            let turn = vec2<f32>(cos(own * 40.0), sin(own * 40.0));
            let q = vec2<f32>(dot(p.xz, turn), turn.x * p.z - turn.y * p.x) * k2 + own * 17.0;
            let qx = vec2<f32>(dot(dpx.xz, turn), turn.x * dpx.z - turn.y * dpx.x) * k2;
            let qy = vec2<f32>(dot(dpy.xz, turn), turn.x * dpy.z - turn.y * dpy.x) * k2;
            let fine = textureSampleGrad(height_texture, material_sampler, q, qx, qy);
            let plain = textureSampleGrad(height_texture, material_sampler, q, qx * 60.0 + vec2<f32>(0.12, 0.0), qy * 60.0 + vec2<f32>(0.0, 0.12)).rgb;
            let earth = plain * vec3<f32>(0.92, 0.86, 0.8) * (0.72 + 0.5 * noise3d(p * 5.0));
            let stone = mix(plain, fine.rgb, 0.75) * (0.62 + 0.7 * own);
            rock.color = mix(rock.color, select(earth, stone, top > 0.0) * mix(0.55, 1.0, open), heaped);
            let rough_lean = lean(textureSampleGrad(normal_texture, material_sampler, q, qx, qy).zw);
            let tip = l + rough_lean * 0.6;
            rock.lean = mix(rock.lean, vec3<f32>(tip.x * 0.8 - tip.y * 0.6, 0.0, tip.x * 0.6 + tip.y * 0.8), heaped);
            rock.shade = mix(rock.shade, open, heaped * 0.9);
            rock.height = mix(rock.height, 0.3 + 0.5 * top, heaped * 0.8);
        }
        // Right up close, the grain of it.
        if away < 14.0 {
            let k = often.y * 5.7;
            let q = select(select(p.xz, vec2<f32>(p.x, -p.y), abs(n.z) > n.y), vec2<f32>(p.z, -p.y), abs(n.x) > max(abs(n.z), n.y));
            let qx = select(select(dpx.xz, vec2<f32>(dpx.x, -dpx.y), abs(n.z) > n.y), vec2<f32>(dpx.z, -dpx.y), abs(n.x) > max(abs(n.z), n.y));
            let qy = select(select(dpy.xz, vec2<f32>(dpy.x, -dpy.y), abs(n.z) > n.y), vec2<f32>(dpy.z, -dpy.y), abs(n.x) > max(abs(n.z), n.y));
            let grain = textureSampleGrad(height_texture, material_sampler, q * k, qx * k, qy * k).a - 0.62;
            rock.color *= 1.0 + grain * 1.6 * smoothstep(14.0, 5.0, away) * (1.0 - heaped);
        }
        // And dust and damp keep to its clefts.
        rock.color *= mix(1.0, mix(0.5, 1.0, smoothstep(0.1, 0.6, in.color.b)), sheer);
        // Whichever stands higher shows, near where they meet.
        let mixed = smoothstep(-0.2, 0.2, (ground - 0.5) * 2.7 + rock.height - height);
        // Sand, snow or moss on its ledges, and in its gullies when they are not too steep.
        let lies = n.y + (rock.height - 0.5) * 0.3 + (noise3d(p * 0.055) - 0.5) * 0.24 + (noise3d(p * 0.31) - 0.5) * 0.12;
        let ledge = smoothstep(mix(0.7, 0.66, bedded), mix(0.78, 0.92, bedded), lies) * in.extra.y;
        color = mix(color, mix(rock.color, in.emissive.rgb, ledge), mixed);
        bend = mix(bend, rock.lean * (1.0 - ledge * 0.75), mixed);
        rough = mix(rough, mix(rock.rough, 0.85, ledge), mixed);
        shade = mix(shade, mix(rock.shade, 1.0, ledge * 0.6), mixed);
    }
    // The land is not of one colour: over tens and hundreds of metres it is paler and darker.
    let patches = noise3d(vec3<f32>(p.x * 0.021, 3.0, p.z * 0.021)) * 0.6 + noise3d(vec3<f32>(p.x * 0.11, 9.0, p.z * 0.11)) * 0.4;
    color *= 0.72 + 0.56 * patches;

    // Wet ground is darker and shines; in its hollows water stands.
    let damp = saturate(in.color.g * 1.3 - height * 0.35);
    color *= mix(1.0, 0.45, damp);
    rough = mix(rough, 0.28, damp);
    let pooled = smoothstep(0.55, 0.75, in.color.g * 1.25 - height * 0.5);
    rough = mix(rough, 0.03, pooled);
    bend *= 1.0 - pooled;

    // Beyond the shadow maps, what stands between here and the sun was worked out beforehand.
    out.sun_occlusion = s.sun_occlusion * mix(1.0, in.uv.x, smoothstep(140.0, 210.0, away));
    out.albedo = color;
    out.normal = normalize(n + bend * mix(1.0, 0.75, smoothstep(40.0, 400.0, away)));
    out.geometric = n;
    out.roughness = clamp(rough, 0.03, 1.0);
    out.metallic = 0.0;
    out.occlusion = s.occlusion / max(finish.r, 0.05) * shade * in.color.b;
    out.occlusion = min(out.occlusion, 1.0);
    out.subsurface = 0.0;
    out.emissive = vec3<f32>(0.0);
    return out;
}
