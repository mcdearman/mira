// Water in a scene with several samples a pixel: see `Many` in water.rs. The water itself is drawn
// with one, so what is behind it is made into that, and what comes of it is laid back.

@group(0) @binding(0) var many: texture_depth_multisampled_2d;
@group(0) @binding(1) var picture: texture_2d<f32>;
@group(0) @binding(2) var under: texture_depth_2d;
@group(0) @binding(3) var over: texture_depth_2d;

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let uv = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4<f32>(uv * 2.0 - 1.0, 0.0, 1.0);
}

// How far off the scene is, one sample a pixel.
@fragment
fn first(@builtin(position) position: vec4<f32>) -> @builtin(frag_depth) f32 {
    return textureLoad(many, vec2<i32>(position.xy), 0);
}

// The picture with its water, into every sample.
@fragment
fn lay(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    return textureLoad(picture, vec2<i32>(position.xy), 0);
}

// And how far off the water is, where there is some.
@fragment
fn level(@builtin(position) position: vec4<f32>) -> @builtin(frag_depth) f32 {
    let at = vec2<i32>(position.xy);
    let water = textureLoad(over, at, 0);
    if water == textureLoad(under, at, 0) {
        discard;
    }
    return water;
}
