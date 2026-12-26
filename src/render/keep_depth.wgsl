// Keeps how far off each surface was, for the next frame to trace against: see
// screen_trace.rs.
#import mira::pbr

#ifdef MSAA
@group(1) @binding(0) var scene_depth: texture_depth_multisampled_2d;
#else
@group(1) @binding(0) var scene_depth: texture_depth_2d;
#endif

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let uv = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4<f32>(uv * 2.0 - 1.0, 0.0, 1.0);
}

@fragment
fn fs_main(@builtin(position) position: vec4<f32>) -> @location(0) f32 {
    let depth = textureLoad(scene_depth, vec2<i32>(position.xy), 0);
    if depth <= 0.0 {
        return 1e6;
    }
    let uv = position.xy * view.viewport.zw;
    let world = view.inverse_view_proj * vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, depth, 1.0);
    return dot(world.xyz / world.w - view.camera_position.xyz, view.camera_forward.xyz);
}
