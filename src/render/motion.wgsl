// How far each moving thing has come across the picture since the last frame, for temporal
// anti-aliasing to look for it where it was. Only what moved is drawn here, over the depth
// the main pass left.

#import mira::passage

struct Motion {
    // This frame's camera as the main pass used it, sub-pixel nudge and all, so depths agree.
    view_proj: mat4x4<f32>,
    // The camera now and a frame ago, without the nudge.
    now: mat4x4<f32>,
    before: mat4x4<f32>,
    // xyz: where the eye is
    eye: vec4<f32>,
    passage: Passage,
}

@group(0) @binding(0) var<uniform> motion: Motion;

struct Out {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) now: vec4<f32>,
    @location(1) before: vec4<f32>,
    @location(2) world_position: vec3<f32>,
    @location(3) @interpolate(flat) within: f32,
}

fn moved(position: vec3<f32>, previous: vec3<f32>, model: mat4x4<f32>, was: mat4x4<f32>, within: f32) -> Out {
    let world_position = model * vec4<f32>(position, 1.0);
    var out: Out;
    out.clip_position = motion.view_proj * world_position;
    out.now = motion.now * world_position;
    out.world_position = world_position.xyz;
    out.within = within;
    out.before = motion.before * (was * vec4<f32>(previous, 1.0));
    return out;
}

@vertex
fn vs_main(
    @location(0) position: vec3<f32>,
    @location(3) model_0: vec4<f32>,
    @location(4) model_1: vec4<f32>,
    @location(5) model_2: vec4<f32>,
    @location(6) model_3: vec4<f32>,
    @location(7) was_0: vec4<f32>,
    @location(8) was_1: vec4<f32>,
    @location(9) was_2: vec4<f32>,
    @location(10) was_3: vec4<f32>,
    @location(12) within: f32,
) -> Out {
    let model = mat4x4<f32>(model_0, model_1, model_2, model_3);
    let was = mat4x4<f32>(was_0, was_1, was_2, was_3);
    return moved(position, position, model, was, within);
}

// A mesh a skeleton bends: each vertex also says where the skinning had it a frame ago, so a
// waving arm moves across the picture though the figure stands still.
@vertex
fn vs_skinned(
    @location(0) position: vec3<f32>,
    @location(3) model_0: vec4<f32>,
    @location(4) model_1: vec4<f32>,
    @location(5) model_2: vec4<f32>,
    @location(6) model_3: vec4<f32>,
    @location(7) was_0: vec4<f32>,
    @location(8) was_1: vec4<f32>,
    @location(9) was_2: vec4<f32>,
    @location(10) was_3: vec4<f32>,
    @location(12) within: f32,
    @location(13) previous: vec3<f32>,
) -> Out {
    let model = mat4x4<f32>(model_0, model_1, model_2, model_3);
    let was = mat4x4<f32>(was_0, was_1, was_2, was_3);
    return moved(position, previous, model, was, within);
}

@fragment
fn fs_main(in: Out) -> @location(0) vec4<f32> {
    if motion.passage.sill.w > 0.5 && !passage_sees(motion.passage, motion.eye.xyz, in.world_position, passage_space(motion.passage, in.within, in.world_position)) {
        discard;
    }
    // In the units the picture is sampled in: across is 0 to 1, and down is positive.
    let moved = (in.now.xy / in.now.w - in.before.xy / in.before.w) * vec2<f32>(0.5, -0.5);
    return vec4<f32>(moved, 0.0, 1.0);
}
