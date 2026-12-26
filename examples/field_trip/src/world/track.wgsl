// The mark a tyre leaves. The ribbon's texture says how much of it shows; the vertex colour
// carries what it needs to know: how far along the track (red), what the ground is (green),
// and a number of its own (blue).

fn surface(s: Surface, in: VertexOutput) -> Surface {
    var out = s;
    let along = in.color.r;
    let kind = i32(in.color.g + 0.5);
    let x = in.uv.x * 2.0 - 1.0;
    let side = abs(x);
    let away = distance(view.camera_position.xyz, in.world_position);
    let pace = fwidth(along);
    // The tyre's lugs, pointing the way it rolled.
    let near = 1.0 - smoothstep(0.025, 0.07, pace);
    let lug = smoothstep(-0.25, 0.25, sin((along + side * 0.11) * 6.2831853 / 0.16)) * near;
    let rolled = 1.0 - smoothstep(0.62, 0.8, side);
    let n = s.normal;
    var albedo = vec3<f32>(0.5, 0.41, 0.3);
    var roughness = 0.95;
    switch kind {
        // Soft soil: pressed pale down the middle, dark where it was turned up at the sides.
        case 0: {
            albedo = mix(vec3<f32>(0.25, 0.185, 0.125), vec3<f32>(0.64, 0.535, 0.405), 1.0 - smoothstep(0.72, 0.9, side));
            albedo *= mix(1.0, 0.72 + 0.4 * lug, near * rolled);
        }
        // Rubber on the road.
        case 1: {
            albedo = vec3<f32>(0.022, 0.021, 0.021) * (1.0 + 0.6 * near * step(0.6, fract(side * 3.0)));
            roughness = 0.7;
        }
        // Stalks laid flat, and the shade they left between those still standing.
        case 2: {
            albedo = mix(vec3<f32>(0.17, 0.12, 0.055), vec3<f32>(0.33, 0.245, 0.125), rolled);
        }
        // Stubble, broken down into the soil.
        case 6: {
            albedo = mix(vec3<f32>(0.24, 0.175, 0.09), vec3<f32>(0.42, 0.33, 0.205), rolled) * mix(1.0, 0.8 + 0.3 * lug, near);
        }
        // Grass, bruised down to its roots.
        case 3: {
            albedo = mix(vec3<f32>(0.17, 0.145, 0.07), vec3<f32>(0.27, 0.215, 0.125), rolled) * mix(1.0, 0.8 + 0.3 * lug, near);
        }
        // Mud: a wet groove.
        case 4: {
            albedo = mix(vec3<f32>(0.1, 0.07, 0.045), vec3<f32>(0.035, 0.026, 0.02), rolled) * mix(1.0, 0.75 + 0.5 * lug, near);
            roughness = mix(0.5, 0.18, rolled);
        }
        // Gravel, thrown aside.
        default: {
            albedo = mix(vec3<f32>(0.25, 0.215, 0.17), vec3<f32>(0.42, 0.37, 0.3), rolled);
        }
    }
    out.albedo = albedo;
    out.roughness = roughness;
    out.metallic = 0.0;
    out.normal = n;
    return out;
}
