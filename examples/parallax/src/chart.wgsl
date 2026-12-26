// The chart desk's glass: orbits, hour lines and soundings, drawn in light.
fn line(d: f32, wide: f32) -> f32 {
    let w = max(fwidth(d), 1e-5);
    return (1.0 - smoothstep(wide, wide + w * 1.5, abs(d))) * min(1.0, wide * 2.0 / w + 0.35);
}

fn surface(s: Surface, in: VertexOutput) -> Surface {
    var out = s;
    let p = (in.uv - 0.5) * vec2<f32>(1.04, 0.4);
    let grid = abs(fract(p * 25.0 + 0.5) - 0.5) / 25.0;
    var glow = 0.10 * (line(grid.x, 0.0004) + line(grid.y, 0.0004));
    let c = vec2<f32>(-0.16, 0.02);
    for (var i = 0; i < 5; i++) {
        let r = 0.05 + f32(i) * 0.045 + 0.006 * f32(i * i);
        let q = (p - c) * vec2<f32>(1.0, 1.35);
        glow += line(length(q) - r, 0.0007) * 0.6;
        let a = time() * (0.35 / (1.0 + f32(i))) + f32(i) * 2.1;
        let at = c + vec2<f32>(cos(a), sin(a) / 1.35) * r;
        glow += 2.4 * exp(-pow(distance(p, at) / 0.0045, 2.0));
    }
    glow += 3.0 * exp(-pow(distance(p, c) / 0.008, 2.0));
    // Soundings: the height of some land, in contours.
    if p.x > 0.17 {
        let h = noise3d(vec3<f32>(p * 14.0, 2.0)) + 0.4 * noise3d(vec3<f32>(p * 31.0, 5.0));
        glow += line(fract(h * 9.0) - 0.5, 0.035) * 0.5;
        glow += line(p.x - 0.175, 0.0008);
    }
    // A sweep that goes over it all.
    let sweep = fract(time() * 0.07) * 1.3 - 0.65;
    glow += 0.35 * smoothstep(0.12, 0.0, sweep - p.x) * step(p.x, sweep);
    let edge = smoothstep(0.0, 0.02, 0.52 - abs(p.x)) * smoothstep(0.0, 0.02, 0.2 - abs(p.y));
    out.emissive = in.emissive.rgb * glow * edge * 1.6 + vec3<f32>(0.002, 0.006, 0.008);
    return out;
}
