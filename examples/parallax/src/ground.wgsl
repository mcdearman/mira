// The land: one material on the level and another where rock shows, in one set of textures.
// The first's colour is the base colour (its height in alpha), the second's the height map's;
// the normal picture has the first's in xy and the second's in zw, the finish picture shade
// and roughness the same way. `flow` is how often each repeats in a metre.
//
// Everything is laid on by the planet's own charts and not by the scene, which goes along with
// the traveller. `in.uv` is where a place is on its chart, in metres from the last seam: all
// that is laid on here begins again after `view.game[1].x` metres, so that the seams cannot be
// seen. The vertex colour says how much rock (r), how wet and, below nought, how much of it is
// rubble (g), and how open to the sky (b) each place is; the normal is as much longer than 1 as
// the sun reaches it past the mountains. The emissive is the colour of what lies on the rock's
// ledges, and `subsurface` how much of it. `weathering` is 1 for rock laid down in beds, and
// `translucency` says how far the piece has come in, or below nought gone out.
//
// view.game[0]: the middle of the planet, and its radius
// view.game[1]: x: metres from seam to seam, y: how high the ground under the eye is over
//               the round of the planet, w: how high the scene's level is over the round of the planet
const TURN: f32 = 6.2831853;

// Noise that begins again at the seams: `often` is how many cells there are in a metre.
fn grain(p: vec3<f32>, often: vec3<f32>) -> f32 {
    let every = view.game[1].x;
    let cells = max(round(often.xz * every), vec2<f32>(1.0));
#ifdef SPARE
    // Flat, and slid along with height: half the cost, and on a wall it is the same to the eye.
    let q = p.xz / every * cells + p.y * often.y * vec2<f32>(0.71, 0.43);
    let i = floor(q);
    let f = q - i;
    let u = f * f * (3.0 - 2.0 * f);
    let a = i - cells * floor(i / cells);
    let b = select(a + 1.0, vec2<f32>(0.0), a + 1.5 > cells);
    return mix(mix(hash21(a), hash21(vec2<f32>(b.x, a.y)), u.x), mix(hash21(vec2<f32>(a.x, b.y)), hash21(b), u.x), u.y);
#else
    let q = vec3<f32>(p.x / every * cells.x, p.y * often.y, p.z / every * cells.y);
    let i = floor(q);
    let f = q - i;
    let u = f * f * (3.0 - 2.0 * f);
    let a = vec3<f32>(i.x - cells.x * floor(i.x / cells.x), i.y, i.z - cells.y * floor(i.z / cells.y));
    let b = vec3<f32>(select(a.x + 1.0, 0.0, a.x + 1.5 > cells.x), a.y + 1.0, select(a.z + 1.0, 0.0, a.z + 1.5 > cells.y));
    return mix(
        mix(mix(hash31(a), hash31(vec3<f32>(b.x, a.y, a.z)), u.x), mix(hash31(vec3<f32>(a.x, b.y, a.z)), hash31(vec3<f32>(b.x, b.y, a.z)), u.x), u.y),
        mix(mix(hash31(vec3<f32>(a.x, a.y, b.z)), hash31(vec3<f32>(b.x, a.y, b.z)), u.x), mix(hash31(vec3<f32>(a.x, b.y, b.z)), hash31(b), u.x), u.y),
        u.z,
    );
#endif
}

#ifdef SPARE
fn hash21(p: vec2<f32>) -> f32 {
    var q = fract(p.xyx * 0.1031);
    q += dot(q, q.yzx + 33.33);
    return fract((q.x + q.y) * q.z);
}
#endif

fn grain1(p: vec3<f32>, often: f32) -> f32 {
    return grain(p, vec3<f32>(often));
}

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
fn rock_side(near: vec2<f32>, dx: vec2<f32>, dy: vec2<f32>, u: vec3<f32>, v: vec3<f32>, broad: f32, bow: vec2<f32>, k: f32) -> Rock {
    var c = vec4<f32>(0.0);
    var l = vec2<f32>(0.0);
    var f = vec2<f32>(0.0);
    if broad < 0.99 {
        c += textureSampleGrad(height_texture, material_sampler, near, dx, dy) * (1.0 - broad);
        l += lean(textureSampleGrad(normal_texture, material_sampler, near, dx, dy).zw) * (1.0 - broad);
#ifndef SPARE
        f += textureSampleGrad(metallic_roughness_texture, material_sampler, near, dx, dy).ba * (1.0 - broad);
#endif
    }
    if broad > 0.01 {
        let wide = near * k + bow;
        c += textureSampleGrad(height_texture, material_sampler, wide, dx * k, dy * k) * broad;
        l += lean(textureSampleGrad(normal_texture, material_sampler, wide, dx * k, dy * k).zw) * 2.6 * broad;
#ifndef SPARE
        f += textureSampleGrad(metallic_roughness_texture, material_sampler, wide, dx * k, dy * k).ba * broad;
#endif
    }
#ifdef SPARE
    // Shade and roughness by how high it stands.
    f = vec2<f32>(0.62 + 0.38 * c.a, 0.86);
#endif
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
fn stones(p: vec2<f32>, few: f32, cells: f32) -> Stone {
    let i = floor(p);
    var best = Stone(vec2<f32>(0.0), 0.0, 0.0, 1.0);
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let cell = i + vec2<f32>(f32(x), f32(y));
            let own = cell - cells * floor(cell / cells);
            let h = hash23(own);
            let g = hash23(own + 71.3);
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
    // Which way each comes in is by a dot of its own, and by another every frame: the frames
    // are blended, and it is seen to pass smoothly from the one to the other.
    let comes = in.emissive.w;
    if comes != 0.0 {
        let own = fract(interleaved_gradient_noise(in.clip_position.xy) + view.temporal.x * 0.61803399);
        if (comes > 0.0 && own >= comes) || (comes < 0.0 && own < -comes) {
            discard;
        }
    }
    let at = in.world_position;
    let away = distance(at, view.camera_position.xyz);
    let every = view.game[1].x;
    let out_of = at - view.game[0].xyz;
    let up = normalize(out_of);
    // How high it is over the round of the planet: by the numbers that keep their last
    // centimetre, near by, and further off by those that keep the round.
    let level = dot(at.xz, at.xz);
    let high = select(length(out_of) - view.game[0].w, view.game[1].w + at.y + level / (2.0 * view.game[0].w), level < 4.0e8);
    // The place, and the way the ground faces, by the chart.
    let p = vec3<f32>(in.uv.x, high, in.uv.y);
    let dpx = dpdx(p);
    let dpy = dpdy(p);
    let way = round_by(view.game[4], up);
    let turned = turned_there(way);
    let faces = normalize(in.world_normal);
    let n = normalize(vec3<f32>(dot(faces.xz, vec2<f32>(turned.x, -turned.y)), dot(faces, up), dot(faces.xz, turned.yx)));
    let often = in.more.zw;
    let sunlit = saturate(length(in.world_normal) - 1.0);
    let wet = saturate(in.color.g);
    // How deep it is under water, where its waters are painted on it: see `air.wgsl`.
    let sea = max(in.color.g - 1.0, 0.0) * view.game[5].x;
    let rubble = max(-in.color.g, 0.0);

    // The level ground, near and then far off at a longer repeat turned aside, so that no
    // pattern shows.
    let turn = mat2x2<f32>(round(vec2<f32>(0.8, 0.6) * often.x * 0.31 * every) / every, round(vec2<f32>(-0.6, 0.8) * often.x * 0.31 * every) / every);
    let uv = p.xz * often.x;
    let wide = turn * p.xz;
#ifdef SPARE
    let far = smoothstep(9.0, 32.0, away);
#else
    let far = smoothstep(6.0, 45.0, away) * 0.75 + 0.12;
#endif
#ifdef SPARE
    // Where one of the two is all but the whole of it, only that one is looked at.
    var near_color = vec4<f32>(0.0);
    var wide_color = vec4<f32>(0.0);
    var near_lean = vec2<f32>(0.0);
    var wide_lean = vec2<f32>(0.0);
    if away < 32.0 {
        near_color = textureSampleGrad(base_color_texture, material_sampler, uv, dpx.xz * often.x, dpy.xz * often.x);
        near_lean = lean(textureSampleGrad(normal_texture, material_sampler, uv, dpx.xz * often.x, dpy.xz * often.x).xy);
    }
    if away > 9.0 {
        wide_color = textureSampleGrad(base_color_texture, material_sampler, wide, turn * dpx.xz, turn * dpy.xz);
        wide_lean = lean(textureSampleGrad(normal_texture, material_sampler, wide, turn * dpx.xz, turn * dpy.xz).xy) * mat2x2<f32>(0.8, 0.6, -0.6, 0.8);
    }
#else
    let near_color = textureSampleGrad(base_color_texture, material_sampler, uv, dpx.xz * often.x, dpy.xz * often.x);
    let wide_color = textureSampleGrad(base_color_texture, material_sampler, wide, turn * dpx.xz, turn * dpy.xz);
    let near_lean = lean(textureSampleGrad(normal_texture, material_sampler, uv, dpx.xz * often.x, dpy.xz * often.x).xy);
    let wide_lean = lean(textureSampleGrad(normal_texture, material_sampler, wide, turn * dpx.xz, turn * dpy.xz).xy) * mat2x2<f32>(0.8, 0.6, -0.6, 0.8);
#endif
    let finish = textureSampleGrad(metallic_roughness_texture, material_sampler, uv, dpx.xz * often.x, dpy.xz * often.x);
    var color = mix(near_color.rgb, wide_color.rgb, far);
    let l = mix(near_lean, wide_lean, far);
    var bend = vec3<f32>(l.x, 0.0, l.y);
    var rough = finish.g;
    var shade = mix(finish.r, 1.0, far * 0.5);
    let height = mix(near_color.a, wide_color.a, far);

    // Rock, from the sides it can be seen from.
    let steep = smoothstep(0.86, 0.66, n.y) * smoothstep(0.02, 0.09, in.color.r);
    let bedded = in.extra.z;
    let ground = saturate(in.color.r + steep * 0.95 + (grain1(p, 0.35) - 0.5) * 0.5 * in.color.r);
    if ground > 0.01 {
#ifdef SPARE
        let broad = smoothstep(45.0, 90.0, away);
        let bow = vec2<f32>(0.0);
#else
        let broad = smoothstep(22.0, 150.0, away) * 0.92;
        let bow = vec2<f32>(grain1(p, 0.011) * 0.9, grain1(p, 0.015) * 0.7);
#endif
        var w = pow(abs(n), vec3<f32>(6.0));
        w /= w.x + w.y + w.z;
#ifdef SPARE
        // Mostly from one side only.
        w = max(w - 0.24, vec3<f32>(0.0));
#else
        w = max(w - 0.03, vec3<f32>(0.0));
#endif
        w /= w.x + w.y + w.z;
        let k = often.y;
        let k_wide = round(0.19 * k * every) / (k * every);
        var rock = Rock(vec3<f32>(0.0), 0.0, vec3<f32>(0.0), 0.0, 0.0);
        if w.x > 0.0 {
            let r = rock_side(vec2<f32>(p.z, -p.y) * k, vec2<f32>(dpx.z, -dpx.y) * k, vec2<f32>(dpy.z, -dpy.y) * k, vec3<f32>(0.0, 0.0, 1.0), vec3<f32>(0.0, -1.0, 0.0), broad, bow, k_wide);
            rock = Rock(rock.color + r.color * w.x, rock.height + r.height * w.x, rock.lean + r.lean * w.x, rock.shade + r.shade * w.x, rock.rough + r.rough * w.x);
        }
        if w.y > 0.0 {
            let r = rock_side(p.xz * k, dpx.xz * k, dpy.xz * k, vec3<f32>(1.0, 0.0, 0.0), vec3<f32>(0.0, 0.0, 1.0), broad, bow, k_wide);
            rock = Rock(rock.color + r.color * w.y, rock.height + r.height * w.y, rock.lean + r.lean * w.y, rock.shade + r.shade * w.y, rock.rough + r.rough * w.y);
        }
        if w.z > 0.0 {
            let r = rock_side(vec2<f32>(p.x, -p.y) * k + 0.37, vec2<f32>(dpx.x, -dpx.y) * k, vec2<f32>(dpy.x, -dpy.y) * k, vec3<f32>(1.0, 0.0, 0.0), vec3<f32>(0.0, -1.0, 0.0), broad, bow, k_wide);
            rock = Rock(rock.color + r.color * w.z, rock.height + r.height * w.z, rock.lean + r.lean * w.z, rock.shade + r.shade * w.z, rock.rough + r.rough * w.z);
        }
        rock.color *= mix(1.0, 0.45 + 1.0 * rock.height, broad);
        let sheer = smoothstep(0.62, 0.3, n.y);
#ifdef SPARE
        if bedded > 0.5 {
            // The beds, and the black that runs down them, by two readings and not a dozen.
            let y = p.y + (grain(p, vec3<f32>(0.011, 0.0, 0.011)) - 0.5) * 8.0;
            let bed = noise3d(vec3<f32>(0.3, y * 0.13, 0.7));
            let thin_bed = noise3d(vec3<f32>(0.6, y * 0.62, 0.2));
            var tint = mix(vec3<f32>(0.7, 0.6, 0.6), vec3<f32>(1.18, 1.1, 1.02), smoothstep(0.25, 0.7, bed));
            tint = mix(tint, vec3<f32>(1.35, 1.5, 1.6), smoothstep(0.68, 0.78, thin_bed) * 0.6);
            rock.color *= mix(vec3<f32>(0.92, 0.88, 0.86), tint, sheer * 0.9 + 0.1);
            let run = grain(p, vec3<f32>(0.42, 0.016, 0.42)) * 0.6 + grain(p, vec3<f32>(1.7, 0.05, 1.7)) * 0.4;
            let varnish = smoothstep(0.55, 0.72, run) * sheer * 0.8;
            rock.color = mix(rock.color, vec3<f32>(0.052, 0.04, 0.038) + rock.color * 0.14, varnish * 0.68);
        } else {
            let run = grain(p, vec3<f32>(0.12, 0.018, 0.12)) * 0.6 + grain(p, vec3<f32>(0.6, 0.06, 0.6)) * 0.4;
            rock.color *= 0.3 + 1.45 * run;
        }
#else
        if bedded > 0.5 {
            // Each bed its own shade, wherever it comes out: the beds dip, and are bent.
            let y = p.y + (grain(p, vec3<f32>(0.011, 0.0, 0.011)) - 0.5) * 8.0 + (grain(p, vec3<f32>(0.0025, 0.0, 0.0025)) - 0.5) * 30.0;
            let bend = (grain1(p, 0.4) - 0.5) * 0.5;
            let broad_bed = noise3d(vec3<f32>(0.3, y * 0.13, 0.7));
            let thin_bed = noise3d(vec3<f32>(0.6, (y + bend) * 0.62, 0.2));
            let line = noise3d(vec3<f32>(0.9, (y + bend * 0.5) * 2.3, 0.4));
            var tint = mix(vec3<f32>(0.7, 0.6, 0.6), vec3<f32>(1.18, 1.1, 1.02), smoothstep(0.25, 0.7, broad_bed));
            tint = mix(tint, vec3<f32>(1.35, 1.5, 1.6), smoothstep(0.68, 0.78, thin_bed) * 0.6);
            tint *= mix(1.0, 0.62, smoothstep(0.72, 0.8, line) * smoothstep(0.45, 0.65, broad_bed + 0.1));
            rock.color *= mix(vec3<f32>(0.92, 0.88, 0.86), tint, sheer * 0.9 + 0.1);
            // What runs down a wall after rain leaves it black, in streaks from every ledge,
            // more on some stretches than others; and here and there white.
            let stretch = smoothstep(0.38, 0.68, grain(p, vec3<f32>(0.022, 0.03, 0.022)));
            let run = grain(p, vec3<f32>(0.42, 0.016, 0.42)) * 0.55 + grain(p, vec3<f32>(1.7, 0.05, 1.7)) * 0.3 + grain(p, vec3<f32>(5.5, 0.16, 5.5)) * 0.15;
            let varnish = smoothstep(0.5, 0.68, run + (stretch - 0.6) * 0.22) * sheer * (0.35 + 0.65 * stretch);
            rock.color = mix(rock.color, vec3<f32>(0.052, 0.04, 0.038) + rock.color * 0.14, varnish * 0.68);
            rock.rough = mix(rock.rough, 0.55, varnish * 0.7);
            let white = smoothstep(0.66, 0.78, grain(p, vec3<f32>(0.9, 0.03, 0.9))) * sheer * (1.0 - varnish);
            rock.color = mix(rock.color, rock.color * 1.5 + 0.09, white * 0.45);
        } else {
            // Wet and shaded gullies are darker, and ribs paler, down the way the rock falls.
            let run = grain(p, vec3<f32>(0.12, 0.018, 0.12)) * 0.6 + grain(p, vec3<f32>(0.6, 0.06, 0.6)) * 0.4;
            rock.color *= 0.3 + 1.45 * run;
            // Whole buttresses are of another stone: a browner, a greyer, a rusted one.
            let kind = grain1(p, 0.021);
            rock.color *= mix(vec3<f32>(1.06, 0.97, 0.88), vec3<f32>(0.78, 0.84, 0.92), smoothstep(0.35, 0.65, kind));
        }
#endif
        // Rubble at the foot: boulders among blocks among grit, all of the wall's own stone.
        let heaped = rubble * smoothstep(0.7, 0.82, n.y);
        if heaped > 0.01 {
            let lies_at = p.xz + vec2<f32>(grain1(p, 0.9), grain1(p + 31.0, 0.9)) * 0.35;
            var often_ = 0.85;
            var l = vec2<f32>(0.0);
            var own = grain1(p, 0.8) * 0.5 + 0.1;
            var open = 1.0;
            var top = 0.0;
            // From the largest down: what is not under a stone shows the next size.
#ifdef SPARE
            const SIZES: i32 = 2;
#else
            const SIZES: i32 = 4;
#endif
            for (var size = 0; size < SIZES; size++) {
                // Too small to be seen from here.
                let seen = smoothstep(0.55, 0.2, away * often_ * 0.0022);
                if seen <= 0.0 {
                    break;
                }
                let cells = round(often_ * every);
                let lying = stones(lies_at * cells / every + f32(size) * 5.3, 0.34 - 0.08 * f32(size), cells);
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
            let earth = plain * vec3<f32>(0.92, 0.86, 0.8) * (0.72 + 0.5 * grain1(p, 5.0));
            let stone = mix(plain, fine.rgb, 0.75) * (0.62 + 0.7 * own);
            rock.color = mix(rock.color, select(earth, stone, top > 0.0) * mix(0.55, 1.0, open), heaped);
            let rough_lean = lean(textureSampleGrad(normal_texture, material_sampler, q, qx, qy).zw);
            let tip = l + rough_lean * 0.6;
            rock.lean = mix(rock.lean, vec3<f32>(tip.x, 0.0, tip.y), heaped);
            rock.shade = mix(rock.shade, open, heaped * 0.9);
            rock.height = mix(rock.height, 0.3 + 0.5 * top, heaped * 0.8);
        }
#ifndef SPARE
        // Right up close, the grain of it.
        if away < 14.0 {
            let k = often.y * 5.7;
            let q = select(select(p.xz, vec2<f32>(p.x, -p.y), abs(n.z) > n.y), vec2<f32>(p.z, -p.y), abs(n.x) > max(abs(n.z), n.y));
            let qx = select(select(dpx.xz, vec2<f32>(dpx.x, -dpx.y), abs(n.z) > n.y), vec2<f32>(dpx.z, -dpx.y), abs(n.x) > max(abs(n.z), n.y));
            let qy = select(select(dpy.xz, vec2<f32>(dpy.x, -dpy.y), abs(n.z) > n.y), vec2<f32>(dpy.z, -dpy.y), abs(n.x) > max(abs(n.z), n.y));
            let grain = textureSampleGrad(height_texture, material_sampler, q * k, qx * k, qy * k).a - 0.62;
            rock.color *= 1.0 + grain * 1.6 * smoothstep(14.0, 5.0, away) * (1.0 - heaped);
        }
#endif
        // And dust and damp keep to its clefts.
        rock.color *= mix(1.0, mix(0.5, 1.0, smoothstep(0.1, 0.6, in.color.b)), sheer);
        // Whichever stands higher shows, near where they meet.
        let mixed = smoothstep(-0.2, 0.2, (ground - 0.5) * 2.7 + rock.height - height);
        // Sand, snow or moss on its ledges, and in its gullies when they are not too steep.
#ifdef SPARE
        let lies = n.y + (rock.height - 0.5) * 0.3 + (grain1(p, 0.055) - 0.5) * 0.3;
#else
        let lies = n.y + (rock.height - 0.5) * 0.3 + (grain1(p, 0.055) - 0.5) * 0.24 + (grain1(p, 0.31) - 0.5) * 0.12;
#endif
        let ledge = smoothstep(mix(0.7, 0.66, bedded), mix(0.78, 0.92, bedded), lies) * in.extra.y;
        color = mix(color, mix(rock.color, in.emissive.rgb, ledge), mixed);
        bend = mix(bend, rock.lean * (1.0 - ledge * 0.75), mixed);
        rough = mix(rough, mix(rock.rough, 0.85, ledge), mixed);
        shade = mix(shade, mix(rock.shade, 1.0, ledge * 0.6), mixed);
    }
    // The land is not of one colour: over tens and hundreds of metres it is paler and darker.
#ifdef SPARE
    let patches = grain(p, vec3<f32>(0.03, 0.0, 0.03));
#else
    let patches = grain(p, vec3<f32>(0.021, 0.0, 0.021)) * 0.6 + grain(p + vec3<f32>(0.0, 9.0, 0.0), vec3<f32>(0.11, 1.0e-6, 0.11)) * 0.4;
#endif
    color *= 0.72 + 0.56 * patches;

    // Far round the planet it is drier or colder than where the ship first came down.
    let kind = climate(way);
    let above = from_above();
    if kind.x > 0.003 {
        let shift = saturate(kind.x * 1.5 + (patches - 0.5) * 1.2);
        let pale = dot(color, vec3<f32>(0.4, 0.5, 0.1));
        color = mix(color, vec3<f32>(0.62, 0.4, 0.2) * (0.35 + pale * 2.6), shift * (1.0 - in.color.r * 0.6) * kind.x);
    }
    if kind.y > 0.003 {
        // Snow, off whatever is too steep for it.
        let lies = saturate(kind.y * 1.6 + (patches - 0.5) * 1.4) * smoothstep(0.55, 0.78, n.y + (height - 0.5) * 0.12);
        color = mix(color, vec3<f32>(0.8, 0.84, 0.88), lies);
        rough = mix(rough, 0.8, lies);
        bend *= 1.0 - lies * 0.6;
    }

    // Wet ground is darker and shines; in its hollows water stands.
    let damp = saturate(wet * 1.3 - height * 0.35);
    color *= mix(1.0, 0.45, damp);
    rough = mix(rough, 0.28, damp);
    let pooled = smoothstep(0.55, 0.75, wet * 1.25 - height * 0.5);
    rough = mix(rough, 0.03, pooled);
    bend *= 1.0 - pooled;

    // Beyond the shadow maps, what stands between here and the sun was worked out beforehand.
    out.sun_occlusion = s.sun_occlusion * mix(1.0, sunlit, smoothstep(140.0, 210.0, away));
    out.albedo = color;
    // Bent by the chart, and turned back to the scene's own ways.
    bend *= mix(1.0, 0.75, smoothstep(40.0, 400.0, away)) * smoothstep(9000.0, 1500.0, away);
    out.normal = normalize(faces + vec3<f32>(bend.x * turned.x + bend.z * turned.y, bend.y, bend.z * turned.x - bend.x * turned.y));
    out.geometric = faces;
    out.roughness = clamp(rough, 0.03, 1.0);
    out.metallic = 0.0;
    out.occlusion = s.occlusion / max(finish.r, 0.05) * shade * in.color.b;
    out.occlusion = min(out.occlusion, 1.0);
    out.subsurface = 0.0;
    out.emissive = vec3<f32>(0.0);
    if above > 0.0 || sea > 0.0 {
        // From high up all of it is worked out here: the light, the seas, the weather, the air.
        let sun = view.sun_direction.xyz;
        let toward = (at - view.camera_position.xyz) / max(away, 1.0);
        var ground_color = color;
        var shines = 0.0;
        var faced = mix(faces, up, smoothstep(2.0e5, 1.5e6, away) * 0.5);
        if sea > 0.0 {
            let shallow = exp(-sea * 0.035);
            ground_color = mix(vec3<f32>(0.006, 0.022, 0.05), vec3<f32>(0.03, 0.12, 0.13), shallow);
            let frozen = kind.y * smoothstep(0.25, 0.6, kind.y + patches * 0.4);
            ground_color = mix(ground_color, vec3<f32>(0.7, 0.76, 0.8), frozen);
            shines = 1.0 - frozen;
            faced = up;
            // The haze is over the sea, and not over its bed.
            let eye = eye_height() - high - sea;
            out.hazed = clamp(eye / max(eye + sea, 1.0), 0.0, 1.0);
        }
        let day = dot(up, sun);
        let beam = sun_through(day, high);
        let shadowed = mix(1.0, sunlit, smoothstep(0.02, 0.1, day));
        let bright = max(dot(faced, sun), 0.0) * shadowed;
        let skylight = view.game[6].rgb * view.game[7].rgb * 0.55 * smoothstep(-0.12, 0.25, day);
        var light = ground_color * (beam * bright + skylight) / PI;
        // The sun on the sea.
        let mirrored = reflect(toward, up);
        let glint = saturate(dot(mirrored, sun));
        let fresnel = 0.02 + 0.98 * pow(1.0 - saturate(dot(up, -toward)), 5.0);
        light += beam * shines * (pow(glint, 160.0) * 1.6 + pow(glint, 18.0) * 0.05) * (0.1 + fresnel);
        light *= 1.0 - 0.55 * weather(normalize(way + round_by(view.game[4], sun) * 0.0008)) * smoothstep(9000.0, 45000.0, eye_height());
        if above > 0.0 {
            let air = air_along(view.camera_position.xyz, toward, away);
            // Lower down the haze is before it instead.
            light = light * mix(vec3<f32>(1.0), air.clear, above) + air.light * above;
            light = weather_before(light, view.camera_position.xyz, toward, away);
        }
        // The seas are all worked out here, and the land by how high one is.
        let much = select(above, 1.0, sea > 0.0);
        out.albedo *= 1.0 - much;
        out.occlusion *= 1.0 - much;
        out.roughness = mix(out.roughness, 1.0, much);
        out.emissive = light * much;
    }
    return out;
}
