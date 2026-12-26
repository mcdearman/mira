// Burnished gold in a glass case. Gold shows nothing but what is round it, and the engine lets
// what lies below the horizon go dark: here that is the light off the pale stone the case
// stands on, and off the grass beyond, in whichever world it stands.
fn surface(s: Surface, in: VertexOutput) -> Surface {
    var out = s;
    let v = normalize(view.camera_position.xyz - in.world_position);
    let r = reflect(-v, s.normal);
    let sun = max(view.sun_direction.y, 0.0) * view.sun_color.rgb / PI;
    let lit = sky_irradiance(vec3<f32>(0.0, 1.0, 0.0)) + sun * 0.7;
    // The stone is right beneath; the nearer the horizon, the more it is grass.
    let ground = mix(vec3<f32>(0.08, 0.085, 0.045), vec3<f32>(0.32, 0.295, 0.255), smoothstep(-0.15, -0.55, r.y));
    let below = 1.0 - saturate(1.0 + r.y * 3.0);
    let brdf = env_brdf(s.albedo, s.roughness, saturate(dot(s.normal, v)));
    out.emissive = s.emissive + brdf * ground * lit * below * s.occlusion;
    return out;
}
