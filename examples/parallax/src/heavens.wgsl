// The sky from high up: the stars, the sun, and the planet's air edge on. The mesh is a great ball
// round everything; what is seen is found along the line of sight. Near the ground the painted
// sky shows instead, and in between a part of each. What the world has beside it in its sky, a
// moon or the like, is in the painted one only.
//
// The material's emissive is how bright the stars are.
fn specks(d: vec3<f32>, size: f32, few: f32, point: f32) -> vec3<f32> {
    let q = d * size;
    let cell = floor(q);
    let h = hash31(cell + 3.7);
    if h < few {
        return vec3<f32>(0.0);
    }
    let at = cell + 0.25 + 0.5 * vec3<f32>(hash31(cell + 11.0), hash31(cell + 23.0), hash31(cell + 31.0));
    let off = q - at;
    // As wide as a point of the picture at least, and dimmer for it.
    let wide = max(0.028, point * size * 0.6);
    let warm = mix(vec3<f32>(0.75, 0.88, 1.25), vec3<f32>(1.3, 0.95, 0.68), hash31(cell + 5.0));
    return warm * exp(-dot(off, off) / (wide * wide)) * pow((h - few) / (1.0 - few), 3.0) * (0.035 / wide);
}

fn surface(s: Surface, in: VertexOutput) -> Surface {
    var out = s;
    let eye = view.camera_position.xyz;
    let d = normalize(in.world_position - eye);
    let above = from_above();
    // How wide a point of the picture is, found before anything is left out for some of them.
    let point = length(fwidth(d));
    var light = vec3<f32>(0.0);
    if above > 0.0 {
        let q = round_by(view.game[4], d);
        let across = dot(q, normalize(vec3<f32>(0.45, 0.78, -0.3))) * 3.2;
        let river = exp(-across * across);
        let dust = cloudy(q * 5.0 + 9.0);
        var far = river * (0.4 + dust) * smoothstep(0.32, 0.62, dust) * vec3<f32>(0.012, 0.0125, 0.017);
        far += (specks(q, 34.0, 0.84, point) * 5.0 + specks(q, 71.0, 0.72, point) * 2.0 * (0.5 + river));
        far *= in.emissive.rgb;
        let sun = view.sun_direction.xyz;
        let size = view.sh[0].w;
        let off = length(d - sun);
        far += view.game[7].rgb * (smoothstep(size * 1.1, size * 0.9, off) * min(0.32 / (size * size * 400.0), 60.0) + exp(-off / (size + 0.02) * 3.0) * 0.12 + exp(-off * 9.0) * 0.012);
        let air = air_along(eye, d, 1.0e9);
        light = far * air.clear + air.light;
        light = weather_before(light, eye, d, 1.0e9);
    }
    if above < 1.0 {
        light = mix(sample_sky(d, 0.0), light, above);
    }
    out.albedo = vec3<f32>(0.0);
    out.occlusion = 0.0;
    out.roughness = 1.0;
    out.metallic = 0.0;
    out.emissive = light;
    return out;
}
