// Corn too far off for its plants to be drawn one by one: the top of the crop as a surface of
// its own, and its side where the field ends or something has driven through. Nearer, it is
// not there, and the plants are (see `crops.rs`).
#import field::land

fn surface(s: Surface, in: VertexOutput) -> Surface {
    var out = s;
    let at = in.world_position.xz;
    let dx = dpdx(at);
    let dy = dpdy(at);
    let up = dpdx(in.world_position.y);
    let away = distance(view.camera_position.xyz, in.world_position);
    // Taking over from the plants a speck at a time.
    let here = smoothstep(72.0, 104.0, away);
    if here <= interleaved_gradient_noise(in.clip_position.xy + view.temporal.x * 5.588) {
        discard;
    }
    let place = spot(at);
    let way = vec2<f32>(-sin(place.rows), cos(place.rows));
    let every = 0.8;
    let wide = (abs(dot(way, dx)) + abs(dot(way, dy))) / every;
    let plain = 1.0 - smoothstep(0.18, 0.55, wide);
    let row = 0.5 + 0.5 * cos(dot(at, way) / every * TURN) * plain;
    let broad = textureSampleGrad(base_color_texture, material_sampler, at / 90.0, dx / 90.0, dy / 90.0);
    let mid = textureSampleGrad(base_color_texture, material_sampler, at / 7.0, dx / 7.0, dy / 7.0);
    let tone = 0.95 + (broad.r - 0.5) * 0.5 + (mid.r - 0.5) * 0.5;
    if s.normal.y > 0.5 {
        let tassels = mix(vec3<f32>(0.1, 0.13, 0.035), vec3<f32>(0.33, 0.28, 0.12), 0.25 + 0.5 * mid.b);
        out.albedo = tassels * tone * mix(1.0, 0.4 + 1.2 * row * row, plain);
    } else {
        // The side: upright stalks, dry at the foot.
        let side = vec2<f32>(at.x + at.y, in.world_position.y) / vec2<f32>(3.0, 14.0);
        let stalks = textureSampleGrad(base_color_texture, material_sampler, side, vec2<f32>((dx.x + dx.y) / 3.0, up / 14.0), vec2<f32>((dy.x + dy.y) / 3.0, dpdy(in.world_position.y) / 14.0));
        out.albedo = mix(vec3<f32>(0.075, 0.1, 0.028), vec3<f32>(0.26, 0.21, 0.09), saturate(stalks.b * 1.5 - 0.3)) * tone;
    }
    out.roughness = 0.9;
    out.occlusion = 1.0;
    out.translucency = 0.2;
    return out;
}
