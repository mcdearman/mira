// A world small enough to stand on a desk. The mesh's own places come in as its colour, and
// `flow.x` says which world it is; see `worlds.rs`. One that is on no chart (0) is coloured by
// the material's emissive.
fn turbulence(p: vec3<f32>) -> f32 {
    return noise3d(p) * 0.5 + noise3d(p * 2.03 + 7.1) * 0.27 + noise3d(p * 4.1 + 3.3) * 0.14 + noise3d(p * 8.3 + 1.7) * 0.09;
}

fn surface(s: Surface, in: VertexOutput) -> Surface {
    var out = s;
    let kind = i32(in.more.z + 0.5);
    let p = normalize(in.color.rgb * 2.0 - 1.0);
    let land = turbulence(p * 3.2 + f32(kind) * 11.0);
    let fine = turbulence(p * 13.0 + f32(kind) * 5.0);
    let finer = turbulence(p * 41.0);
    var low = in.emissive.rgb;
    var high = in.emissive.gbr * 0.8 + 0.1;
    var air = in.emissive.rgb;
    var seas = 0.0;
    var clouds = 0.35;
    var caps = 2.0;
    switch kind {
        case 1: { low = vec3<f32>(0.012, 0.045, 0.1); high = vec3<f32>(0.1, 0.16, 0.045); air = vec3<f32>(0.2, 0.45, 1.0); seas = 1.0; clouds = 0.85; caps = 0.88; }
        case 2: { low = vec3<f32>(0.62, 0.52, 0.44); high = vec3<f32>(0.34, 0.2, 0.14); air = vec3<f32>(0.8, 0.25, 0.1); clouds = 0.0; }
        case 3: { low = vec3<f32>(0.015, 0.085, 0.1); high = vec3<f32>(0.2, 0.115, 0.07); air = vec3<f32>(0.5, 0.6, 0.7); seas = 1.0; clouds = 0.55; }
        case 4: { low = vec3<f32>(0.5, 0.24, 0.1); high = vec3<f32>(0.3, 0.1, 0.05); air = vec3<f32>(0.9, 0.5, 0.25); clouds = 0.12; }
        case 5: { low = vec3<f32>(0.3, 0.5, 0.62); high = vec3<f32>(0.78, 0.84, 0.88); air = vec3<f32>(0.5, 0.75, 1.0); clouds = 0.25; }
        case 6: { low = vec3<f32>(0.02, 0.07, 0.09); high = vec3<f32>(0.05, 0.048, 0.05); air = vec3<f32>(0.4, 0.6, 0.8); seas = 1.0; clouds = 0.7; caps = 0.8; }
        case 7: { low = vec3<f32>(0.62, 0.5, 0.36); high = vec3<f32>(0.3, 0.17, 0.1); air = vec3<f32>(0.8, 0.6, 0.4); clouds = 0.0; }
        case 8: { low = vec3<f32>(0.17, 0.16, 0.15); high = vec3<f32>(0.08, 0.075, 0.07); air = vec3<f32>(0.0); clouds = 0.0; }
        default: {}
    }
    var color: vec3<f32>;
    var rough = 0.8;
    if kind == 7 {
        let warp = turbulence(p * vec3<f32>(3.0, 9.0, 3.0)) - 0.5;
        let band = sin((p.y + warp * 0.11) * 19.0) * 0.5 + 0.5;
        color = mix(low, high, band * 0.75 + (fine - 0.4) * 0.35);
    } else {
        let shore = smoothstep(0.5, 0.515, land + (fine - 0.5) * 0.22);
        let blend = smoothstep(0.4, 0.62, land + (fine - 0.5) * 0.35);
        let dry = mix(high, high * vec3<f32>(1.7, 1.45, 1.3), smoothstep(0.52, 0.68, land)) * (0.7 + finer * 0.6);
        color = mix(mix(low, high, blend) * (0.65 + 0.7 * finer), mix(low, dry, shore), seas);
        rough = mix(0.8, mix(0.12, 0.85, shore), seas);
    }
    let ice = smoothstep(caps, caps + 0.04, abs(p.y) + (fine - 0.5) * 0.12);
    color = mix(color, vec3<f32>(0.82, 0.86, 0.9), ice);
    let sky = turbulence(p * vec3<f32>(3.4, 6.5, 3.4) + vec3<f32>(time() * 0.012, 3.0, 0.0)) + (finer - 0.5) * 0.15;
    let cloud = smoothstep(0.62 - clouds * 0.16, 0.78 - clouds * 0.1, sky) * step(0.01, clouds);
    color = mix(color, vec3<f32>(0.85), cloud);
    rough = mix(rough, 0.95, max(cloud, ice));
    out.albedo = color;
    out.roughness = rough;
    out.metallic = 0.0;
    // A thin air about its edge.
    let rim = pow(1.0 - saturate(dot(out.normal, normalize(view.camera_position.xyz - in.world_position))), 3.0);
    out.emissive = air * rim * 0.4;
    return out;
}
