// Land (`mira.Land`): three made surfaces laid on ground without end, in one set of pictures.
//
// The base colour is the level ground's, its height as alpha, and the height picture is the
// steep ground's the same way. The normal picture has the first's normal in xy and the second's
// in zw. The finish picture is the third ground's colour and height, for sand, snow and worn
// earth, whose bumps are found from its height. `flow` is how often the first two repeat in a
// metre and the normal's strength how often the third does; `roughness` is how rough the first
// is and `subsurface` the second.
//
// The vertex colour says how much of the steep ground (r) and of the third (g) shows at a place
// and how open it is to the sky (b). In place of a texture's place the mesh carries how far the
// land is made (x) and whether its rock lies in beds (y).

fn land_lean(xy: vec2<f32>) -> vec2<f32> {
    return (xy * 2.0 - 1.0) * vec2<f32>(1.0, -1.0);
}

fn land_noise(p: vec2<f32>) -> f32 {
    return noise3d(vec3<f32>(p.x, 7.3, p.y));
}

// A place in a picture that repeats `often` in a metre: from where the piece begins, and from where
// that is in the world without its whole turns, so that far from the middle of the world, where a
// number is good to a millimetre and no better, the grain is as fine as here.
fn land_place(own: vec2<f32>, begins: vec2<f32>, often: f32) -> vec2<f32> {
    return own * often + fract(begins * often);
}

struct LandGround {
    color: vec3<f32>,
    height: f32,
    // How it leans, along the world's X and Z.
    lean: vec3<f32>,
};

// How far a place in a picture of the third ground leans, from its heights beside it.
fn land_slope(uv: vec2<f32>, dx: vec2<f32>, dy: vec2<f32>, here: f32) -> vec2<f32> {
    // No nearer than a texel or a point of the screen, whichever is wider.
    let beside = max(1.0 / 1024.0, max(length(dx), length(dy)));
    let across = textureSampleGrad(metallic_roughness_texture, material_sampler, uv + vec2<f32>(beside, 0.0), dx, dy).a;
    let down = textureSampleGrad(metallic_roughness_texture, material_sampler, uv + vec2<f32>(0.0, beside), dx, dy).a;
    return vec2<f32>(here - across, here - down) / beside * 0.018;
}

// The steep ground, seen from one side: near by as it is, and further off at a longer repeat
// that is bent about, so that neither ever shows as a pattern.
fn land_side(own: vec2<f32>, begins: vec2<f32>, often: f32, dx: vec2<f32>, dy: vec2<f32>, u: vec3<f32>, v: vec3<f32>, broad: f32, bow: vec2<f32>) -> LandGround {
    var c = vec4<f32>(0.0);
    var l = vec2<f32>(0.0);
    if broad < 0.99 {
        let uv = land_place(own, begins, often);
        c += textureSampleGrad(height_texture, material_sampler, uv, dx * often, dy * often) * (1.0 - broad);
        l += land_lean(textureSampleGrad(normal_texture, material_sampler, uv, dx * often, dy * often).zw) * (1.0 - broad);
    }
    if broad > 0.01 {
        let k = often * 0.19;
        let uv = land_place(own, begins, k) + bow;
        c += textureSampleGrad(height_texture, material_sampler, uv, dx * k, dy * k) * broad;
        l += land_lean(textureSampleGrad(normal_texture, material_sampler, uv, dx * k, dy * k).zw) * 2.4 * broad;
    }
    return LandGround(c.rgb, c.a, u * l.x + v * l.y);
}

fn land_add(a: LandGround, b: LandGround, part: f32) -> LandGround {
    return LandGround(a.color + b.color * part, a.height + b.height * part, a.lean + b.lean * part);
}

fn surface(s: Surface, in: VertexOutput) -> Surface {
    var out = s;
    // One piece gives way to another point by point: `translucency` says how far that has got, and
    // from 2 on that this is the one that goes.
    let fades = in.emissive.w;
    if fades > 0.0 {
        let at = in.clip_position.xy + 5.588238 * view.temporal.x * view.temporal.y;
        let grain = fract(52.9829189 * fract(dot(at, vec2<f32>(0.06711056, 0.00583715))));
        if (fades >= 2.0) == (grain < fract(fades)) {
            discard;
        }
    }
    let p = in.world_position;
    let dpx = dpdx(p);
    let dpy = dpdy(p);
    let n = normalize(in.world_normal);
    let away = distance(p, view.camera_position.xyz);
    let often = vec3<f32>(in.more.zw, in.params.z);
    let turn = mat2x2<f32>(0.8, 0.6, -0.6, 0.8);
    let own = in.own_position;
    let begins = round((p - own) * 8.0) / 8.0;

    // What the land is like over tens and hundreds of metres: no slope of it is of one colour.
    let ragged = land_noise(p.xz * 0.9) * 0.5 + land_noise(p.xz * 3.1) * 0.3 + land_noise(p.xz * 0.23) * 0.2;
    let patches = land_noise(p.xz * 0.013) * 0.55 + land_noise(p.xz * 0.047 + 11.0) * 0.45;
    let drift = land_noise(p.xz * 0.0043 + 5.0) * 0.6 + land_noise(p.xz * 0.11) * 0.4;

    // Whether the third ground, which lies over the rest, hides all of it.
    let covered = in.color.g > 0.97;

    // ---- The level ground, and the same again at a longer repeat turned aside.
    let far = smoothstep(5.0, 60.0, away) * 0.7 + 0.15;
    var level = LandGround(vec3<f32>(0.0), 0.0, vec3<f32>(0.0));
    if in.color.r < 0.995 && !covered {
        let k = often.x * 0.27;
        let wide = land_place(turn * own.xz, turn * begins.xz, k);
        let wide_x = turn * dpx.xz * k;
        let wide_y = turn * dpy.xz * k;
        let c = textureSampleGrad(base_color_texture, material_sampler, wide, wide_x, wide_y);
        let l = land_lean(textureSampleGrad(normal_texture, material_sampler, wide, wide_x, wide_y).xy) * turn;
        level = LandGround(c.rgb * far, c.a * far, vec3<f32>(l.x, 0.0, l.y) * far);
        let uv = land_place(own.xz, begins.xz, often.x);
        let c1 = textureSampleGrad(base_color_texture, material_sampler, uv, dpx.xz * often.x, dpy.xz * often.x);
        let l1 = land_lean(textureSampleGrad(normal_texture, material_sampler, uv, dpx.xz * often.x, dpy.xz * often.x).xy);
        level = land_add(level, LandGround(c1.rgb, c1.a, vec3<f32>(l1.x, 0.0, l1.y)), 1.0 - far);
    }
    var ground = level;
    var rough = in.params.x;

    let bedded = in.uv.y;
    // Paler where it is dry and greener where it is not, more so on the level ground.
    ground.color *= 0.74 + 0.52 * patches;
    // What is green is.
    let grown = smoothstep(1.02, 1.25, level.color.g / max(level.color.r, 0.004));
    ground.color *= mix(vec3<f32>(1.0), mix(vec3<f32>(0.82, 1.0, 0.8), vec3<f32>(1.32, 1.08, 0.95), smoothstep(0.3, 0.7, drift)), grown);

    // Tussocks, and the little steps that a slope of turf creeps down in.
    let creeps = smoothstep(0.985, 0.9, n.y) * grown;
    let steps = land_noise(vec2<f32>(p.y * 1.3 + ragged * 1.6, patches * 9.0));
    ground.color *= (0.84 + 0.32 * ragged) * mix(1.0, 0.82 + 0.36 * steps, creeps);
    // What is washed down makes a hollow greener.
    ground.color *= mix(vec3<f32>(0.84, 1.0, 0.8), vec3<f32>(1.0), smoothstep(0.75, 1.0, in.color.b + 1.0 - grown));

    // ---- The steep ground, from the sides it can be seen from.
    let shows = in.color.r * 1.35 - 0.5 + (ragged - 0.5) * 0.6 * smoothstep(0.0, 0.25, in.color.r);
    if shows > -0.35 && !covered {
        let broad = smoothstep(18.0, 150.0, away) * 0.92;
        let bow = vec2<f32>(noise3d(p * 0.011) * 0.9, noise3d(p * 0.015 + 5.0) * 0.7);
        var w = pow(abs(n), vec3<f32>(6.0));
        w /= w.x + w.y + w.z;
        // The least of the three is left out, and far off all but the most.
        w = max(w - mix(0.04, 0.24, smoothstep(300.0, 700.0, away)), vec3<f32>(0.0));
        w /= w.x + w.y + w.z;
        let k = often.y;
        var rock = LandGround(vec3<f32>(0.0), 0.0, vec3<f32>(0.0));
        if w.x > 0.0 {
            rock = land_add(rock, land_side(vec2<f32>(own.z, -own.y), vec2<f32>(begins.z, -begins.y), k, vec2<f32>(dpx.z, -dpx.y), vec2<f32>(dpy.z, -dpy.y), vec3<f32>(0.0, 0.0, 1.0), vec3<f32>(0.0, -1.0, 0.0), broad, bow), w.x);
        }
        if w.y > 0.0 {
            rock = land_add(rock, land_side(own.xz, begins.xz, k, dpx.xz, dpy.xz, vec3<f32>(1.0, 0.0, 0.0), vec3<f32>(0.0, 0.0, 1.0), broad, bow), w.y);
        }
        if w.z > 0.0 {
            rock = land_add(rock, land_side(vec2<f32>(own.x, -own.y), vec2<f32>(begins.x + 1.7, -begins.y), k, vec2<f32>(dpx.x, -dpx.y), vec2<f32>(dpy.x, -dpy.y), vec3<f32>(1.0, 0.0, 0.0), vec3<f32>(0.0, -1.0, 0.0), broad, bow), w.z);
        }
        rock.color *= mix(1.0, 0.45 + 1.0 * rock.height, broad);
        let sheer = smoothstep(0.7, 0.35, n.y);
        if bedded > 0.5 {
            // Each bed its own shade, wherever it comes out: the beds dip, and are bent.
            let y = p.y + p.x * 0.03 - p.z * 0.021 + (noise3d(vec3<f32>(p.x * 0.011, 1.0, p.z * 0.011)) - 0.5) * 8.0;
            let bend = (noise3d(p * 0.4) - 0.5) * 0.5;
            let broad_bed = noise3d(vec3<f32>(0.3, y * 0.13, 0.7));
            let thin_bed = noise3d(vec3<f32>(0.6, (y + bend) * 0.62, 0.2));
            var tint = mix(vec3<f32>(0.7, 0.6, 0.6), vec3<f32>(1.18, 1.1, 1.02), smoothstep(0.25, 0.7, broad_bed));
            tint = mix(tint, vec3<f32>(1.35, 1.5, 1.6), smoothstep(0.68, 0.78, thin_bed) * 0.6);
            rock.color *= mix(vec3<f32>(0.95), tint, sheer * 0.85 + 0.15);
            // What runs down a wall after rain leaves it black, in streaks from every ledge.
            let stretch = smoothstep(0.38, 0.68, noise3d(p * vec3<f32>(0.022, 0.03, 0.022) + 7.0));
            let run = noise3d(p * vec3<f32>(0.42, 0.016, 0.42)) * 0.6 + noise3d(p * vec3<f32>(1.7, 0.05, 1.7)) * 0.4;
            rock.color = mix(rock.color, vec3<f32>(0.052, 0.04, 0.038) + rock.color * 0.14, smoothstep(0.5, 0.7, run + (stretch - 0.6) * 0.22) * sheer * (0.3 + 0.6 * stretch) * 0.65);
        } else {
            // Wet and shaded gullies are darker, and ribs paler, down the way the rock falls; and
            // whole buttresses are of another stone.
            let run = noise3d(p * vec3<f32>(0.12, 0.018, 0.12)) * 0.6 + noise3d(p * vec3<f32>(0.6, 0.06, 0.6)) * 0.4;
            rock.color *= 0.45 + 1.15 * run;
            rock.color *= mix(vec3<f32>(1.1, 0.99, 0.86), vec3<f32>(0.82, 0.87, 0.94), smoothstep(0.35, 0.65, noise3d(p * 0.021 + 3.0)));
        }
        // Whichever stands higher shows, near where they meet.
        let mixed = smoothstep(-0.13, 0.13, shows + (rock.height - ground.height) * 0.45);
        ground = LandGround(mix(ground.color, rock.color, mixed), mix(ground.height, rock.height, mixed), mix(ground.lean, rock.lean, mixed));
        rough = mix(rough, in.extra.y, mixed);
    }

    // ---- The third: worn earth, snow, a beach.
    let third = smoothstep(-0.16, 0.16, in.color.g * 1.3 - 0.62 + (ragged - 0.5) * 0.75 * smoothstep(0.0, 0.2, in.color.g) * smoothstep(1.0, 0.8, in.color.g) - (ground.height - 0.5) * 0.7);
    if third > 0.004 {
        let uv = land_place(turn * own.xz, turn * begins.xz, often.z);
        let dx = turn * dpx.xz * often.z;
        let dy = turn * dpy.xz * often.z;
        let c1 = textureSampleGrad(metallic_roughness_texture, material_sampler, uv, dx, dy);
        let c2 = textureSampleGrad(metallic_roughness_texture, material_sampler, land_place(own.xz, begins.xz, often.z * 0.23), dpx.xz * often.z * 0.23, dpy.xz * often.z * 0.23);
        var l = vec2<f32>(0.0);
        if away < 90.0 {
            l = (land_slope(uv, dx, dy, c1.a) * turn) * smoothstep(90.0, 40.0, away);
        }
        let c = mix(c1, c2, far * 0.8);
        let pale = c.rgb * (0.8 + 0.4 * patches);
        ground = LandGround(mix(ground.color, pale, third), mix(ground.height, c.a, third), mix(ground.lean, vec3<f32>(l.x, 0.0, l.y), third));
        rough = mix(rough, 0.86, third);
    }
    // Hollows see less of the sky, and are damper; and between the bumps it is darker.
    let open = in.color.b;
    ground.color *= mix(0.8, 1.0, open);
    let shade = mix(0.74, 1.0, smoothstep(0.1, 0.62, ground.height));

    out.albedo = ground.color;
    out.normal = normalize(n + ground.lean * mix(1.0, 0.7, smoothstep(40.0, 400.0, away)));
    out.geometric = n;
    out.roughness = clamp(rough, 0.05, 1.0);
    out.metallic = 0.0;
    // What stands close by, as the engine finds it, or what the land itself shuts out: whichever is
    // more, and not both. What it had from the finish picture is the third ground's red, and goes.
    let near_by = s.occlusion / max(textureSampleGrad(metallic_roughness_texture, material_sampler, in.uv, dpdx(in.uv), dpdy(in.uv)).r, 0.02);
    out.occlusion = saturate(min(near_by, open * mix(shade, 1.0, far * 0.6)));
    // Ground cut into flat triangles is in its own shadow in flecks where the sun only grazes it:
    // there the light goes from it little by little instead.
    out.sun_occlusion = s.sun_occlusion * smoothstep(0.02, 0.26, dot(n, view.sun_direction.xyz));
    out.translucency = 0.0;
    out.subsurface = 0.0;
    out.emissive = vec3<f32>(0.0);

    // ---- The air between. A game with haze of its own (`mira.Fog`) has it drawn over this, and
    // needs only the land's last edge to go into it.
    let made = max(in.uv.x, 1.0);
    let edge = smoothstep(0.72, 0.99, length(p.xz - view.camera_position.xz) / made);
    let thick = select(0.0, 1.0 - exp(-pow(away / made * 1.35, 1.6)), view.fog.x <= 0.0);
    let air = max(thick, edge);
    if air > 0.003 {
        let dir = (p - view.camera_position.xyz) / max(away, 1e-3);
        let sky = sample_sky(normalize(vec3<f32>(dir.x, max(dir.y, 0.03), dir.z)), view.fog.w - 4.0);
        out.albedo *= 1.0 - air;
        out.emissive = sky * air;
        out.roughness = mix(out.roughness, 1.0, air);
        out.occlusion *= 1.0 - air;
    }
    return out;
}
