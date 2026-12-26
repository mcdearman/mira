// What the glass door shows while the ship is under way: long threads of light drawn past
// it, out of one far point. `flow.x` is how much of it there is, for it comes and goes as a
// mist does; the emissive is its colour.
fn threads(q: vec2<f32>, now: f32) -> vec2<f32> {
    let a = atan2(q.y, q.x) / (2.0 * PI);
    let r = length(q) + 0.02;
    let deep = 1.0 / r;
    // x: threads of the ship's colour, y: white ones, finer and quicker.
    var light = vec2<f32>(0.0);
    for (var i = 0; i < 5; i++) {
        let k = f32(i);
        let lanes = 60.0 + 47.0 * k;
        let lane = floor(a * lanes);
        let own = hash31(vec3<f32>(lane, k * 9.0, 1.0));
        let other = hash31(vec3<f32>(lane, k * 5.0, 4.0));
        let across = abs(fract(a * lanes) - 0.5) * 2.0;
        // Each comes out of the far point, brightens, and is gone past the edge.
        let along = fract(deep * (0.05 + 0.09 * own) + now * (0.12 + 0.35 * other) + own * 7.0);
        let thread = exp(-across * across * 9.0) * smoothstep(0.55, 1.0, along) * smoothstep(1.0, 0.97, along) * smoothstep(0.35, 1.0, own) * smoothstep(0.03, 0.4, r);
        light[i % 2] += thread * (0.5 + other);
    }
    return light;
}

fn surface(s: Surface, in: VertexOutput) -> Surface {
    var out = s;
    let p = in.world_position;
    let much = in.more.z;
    let mist = noise3d(vec3<f32>(p.xy * 1.6, time() * 0.35)) * 0.6 + noise3d(vec3<f32>(p.xy * 5.1, time() * 0.6 + 9.0)) * 0.3 + hash31(floor(vec3<f32>(in.clip_position.xy, 1.0))) * 0.1;
    if mist > much * 1.15 {
        discard;
    }
    // As if a long way beyond the glass.
    let way = normalize(p - view.camera_position.xyz);
    let q = vec2<f32>(way.x, way.y - 0.03) / max(abs(way.z), 0.05);
    let now = time();
    let core = exp(-dot(q, q) * 26.0) * 0.8 + exp(-length(q) * 5.0) * 0.2;
    let glow = noise3d(vec3<f32>(q * 2.4, now * 0.3)) * 0.5 + 0.5 * noise3d(vec3<f32>(q * 6.0, now * 0.5));
    let light = threads(q, now);
    let warm = vec3<f32>(1.0, 0.72, 0.45);
    // Veils of something thin, folded, that the threads go through.
    let veil = pow(glow, 3.0) * smoothstep(1.6, 0.1, length(q));
    out.albedo = vec3<f32>(0.0);
    out.emissive = in.emissive.rgb * (light.x * 1.0 + veil * 0.3 + 0.008) + vec3<f32>(0.85, 0.92, 1.0) * light.y * 1.0 + warm * core * 0.45;
    out.emissive *= smoothstep(0.0, 0.35, much * 1.15 - mist) * 0.75 + 0.25;
    return out;
}
