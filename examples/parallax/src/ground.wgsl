// The land: one material on the level and another where rock shows, in one set of textures.
// The first's colour is the base colour (its height in alpha), the second's the height map's;
// the normal picture has the first's in xy and the second's in zw, the finish picture shade
// and roughness the same way. `flow` is how often each repeats in a metre. The vertex colour
// says how much rock (r), how wet (g) and how open to the sky (b) each place is; the emissive
// is the colour of what lies on the rock's ledges, and `subsurface` how much of it.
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

// How far off the rock is, for its finer and its broader pictures: near, the one; far off,
// one five times as large, whose beds bend with the country.
var<private> broad: f32 = 0.0;
var<private> bow: vec2<f32> = vec2<f32>(0.0);

fn rock_side(near: vec2<f32>, dx: vec2<f32>, dy: vec2<f32>, u: vec3<f32>, v: vec3<f32>) -> Rock {
    let wide = (near + bow) * 0.17 + vec2<f32>(0.37, 0.11);
    let c = mix(textureSampleGrad(height_texture, material_sampler, near, dx, dy), textureSampleGrad(height_texture, material_sampler, wide, dx * 0.17, dy * 0.17), broad);
    let l = mix(lean(textureSampleGrad(normal_texture, material_sampler, near, dx, dy).zw), lean(textureSampleGrad(normal_texture, material_sampler, wide, dx * 0.17, dy * 0.17).zw) * 1.3, broad);
    let f = textureSampleGrad(metallic_roughness_texture, material_sampler, near, dx, dy).ba;
    return Rock(c.rgb, c.a, u * l.x + v * l.y, mix(f.x, 1.0, broad * 0.5), f.y);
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

    // Rock, from the three sides.
    let steep = smoothstep(0.86, 0.68, n.y);
    let showing = saturate(in.color.r + steep * 0.9 + (noise3d(p * 0.35) - 0.5) * 0.5 * in.color.r);
    if showing > 0.01 {
        broad = smoothstep(18.0, 110.0, away) * 0.85 + 0.12;
        bow = vec2<f32>(noise3d(p * 0.013) * 3.0, (noise3d(p * 0.017 + 5.0) + 0.35 * noise3d(p * 0.06)) * 4.0);
        var w = pow(abs(n), vec3<f32>(5.0));
        w /= w.x + w.y + w.z;
        let k = often.y;
        let x = rock_side(vec2<f32>(p.z, -p.y) * k, vec2<f32>(dpx.z, -dpx.y) * k, vec2<f32>(dpy.z, -dpy.y) * k, vec3<f32>(0.0, 0.0, 1.0), vec3<f32>(0.0, -1.0, 0.0));
        let y = rock_side(p.xz * k, dpx.xz * k, dpy.xz * k, vec3<f32>(1.0, 0.0, 0.0), vec3<f32>(0.0, 0.0, 1.0));
        let z = rock_side(vec2<f32>(p.x, -p.y) * k, vec2<f32>(dpx.x, -dpx.y) * k, vec2<f32>(dpy.x, -dpy.y) * k, vec3<f32>(1.0, 0.0, 0.0), vec3<f32>(0.0, -1.0, 0.0));
        let rock = x.color * w.x + y.color * w.y + z.color * w.z;
        let rock_height = x.height * w.x + y.height * w.y + z.height * w.z;
        // Whichever stands higher shows, near where they meet.
        let mixed = smoothstep(-0.12, 0.12, (showing - 0.5) * 1.6 + rock_height - height);
        // Sand, snow or moss on its ledges.
        let ledge = smoothstep(0.62, 0.9, n.y + (rock_height - 0.5) * 0.35) * in.extra.y;
        color = mix(color, mix(rock, in.emissive.rgb, ledge), mixed);
        bend = mix(bend, (x.lean * w.x + y.lean * w.y + z.lean * w.z) * (1.0 - ledge * 0.6), mixed);
        rough = mix(rough, mix(x.rough * w.x + y.rough * w.y + z.rough * w.z, 0.85, ledge), mixed);
        shade = mix(shade, x.shade * w.x + y.shade * w.y + z.shade * w.z, mixed);
    }
    // Broad stains down the faces and hollows of cliffs far off, finer than the land is made.
    let crag = noise3d(vec3<f32>(p.x * 0.09, p.y * 0.035, p.z * 0.09)) * 0.6 + noise3d(vec3<f32>(p.x * 0.31, p.y * 0.12, p.z * 0.31)) * 0.4;
    let craggy = steep * smoothstep(25.0, 120.0, away);
    color *= mix(1.0, 0.55 + 0.9 * crag, craggy);
    bend += (vec3<f32>(noise3d(p * 0.23 + 3.0), noise3d(p * 0.21 + 11.0), noise3d(p * 0.25 + 17.0)) - 0.5) * 1.1 * craggy;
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

    out.albedo = color;
    out.normal = normalize(n + bend * mix(1.0, 0.6, smoothstep(20.0, 200.0, away)));
    out.geometric = n;
    out.roughness = clamp(rough, 0.03, 1.0);
    out.metallic = 0.0;
    out.occlusion = s.occlusion / max(finish.r, 0.05) * shade * in.color.b;
    out.occlusion = min(out.occlusion, 1.0);
    out.subsurface = 0.0;
    out.emissive = vec3<f32>(0.0);
    return out;
}
