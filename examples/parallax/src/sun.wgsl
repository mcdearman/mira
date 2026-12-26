// The orrery's lamp: white in the middle, boiling slowly.
fn surface(s: Surface, in: VertexOutput) -> Surface {
    var out = s;
    let v = normalize(view.camera_position.xyz - in.world_position);
    let out_way = normalize(in.world_normal);
    let facing = saturate(dot(out_way, v));
    let p = out_way * 5.0;
    let boil = noise3d(p + vec3<f32>(0.0, time() * 0.25, 0.0)) * 0.6 + noise3d(p * 2.7 - vec3<f32>(time() * 0.4, 0.0, 0.0)) * 0.4;
    out.emissive = in.emissive.rgb * (0.35 + 0.65 * facing) * (0.55 + 0.9 * boil);
    out.albedo = vec3<f32>(0.0);
    return out;
}
