// The water of a planet. The mesh's colour says how deep it is there; how shallow and deep
// water look is the game's to say: `view.game[2]`, with how deep that is, and `view.game[3]`.
fn surface(s: Surface, in: VertexOutput) -> Surface {
    var out = s;
    let away = distance(in.world_position, view.camera_position.xyz);
    let up = normalize(in.world_position - view.game[0].xyz);
    let deep = smoothstep(0.0, view.game[2].w, in.color.r);
    out.albedo = mix(view.game[2].rgb, view.game[3].rgb, deep);
    // Far off no ripple is seen by itself: all of them together make the mirror a rough one.
    let ripples = smoothstep(260.0, 25.0, away);
    out.normal = normalize(mix(up, s.normal, ripples));
    out.geometric = up;
    out.roughness = mix(0.035, 0.16, smoothstep(30.0, 900.0, away));
    out.metallic = 0.0;
    out.occlusion = 1.0;
    out.subsurface = 0.0;
    out.emissive = vec3<f32>(0.0);
    return out;
}
