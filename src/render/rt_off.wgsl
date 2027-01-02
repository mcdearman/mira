// Where the GPU can't trace rays, the shadow maps do most of the work, and what is near on
// the screen is traced against the last frame's picture instead, if a game asks for it
// (`ScreenTracing`, see screen_trace.rs): a point along a ray is looked up where the last
// frame's camera would have seen it, and a surface that stood just in front of it there is
// what the ray hits. What was off the screen or behind something is not found.

const RAY_TRACING: bool = false;

// Three numbers between 0 and 1 for the pixel being shaded, other ones each frame: the blend
// over time averages what is made of them.
var<private> screen_dice: vec3<f32> = vec3<f32>(0.5);

fn screen_roll(pixel: vec2<f32>) {
    let seed = pixel + view.temporal.x * vec2<f32>(5.588238, 3.3171);
    screen_dice = vec3<f32>(
        fract(52.9829189 * fract(dot(seed, vec2<f32>(0.06711056, 0.00583715)))),
        fract(52.9829189 * fract(dot(seed.yx + 17.3, vec2<f32>(0.06711056, 0.00583715)))),
        fract(52.9829189 * fract(dot(seed + 47.1, vec2<f32>(0.00583715, 0.06711056)))),
    );
}

// A point as the last frame's camera saw it: where in the picture (xy), how far off (z), and
// how far off the surface seen there was (w). Nought for w where it was not in the picture.
fn last_seen(p: vec3<f32>) -> vec4<f32> {
    let clip = view.previous * vec4<f32>(p, 1.0);
    if clip.w < 0.05 {
        return vec4<f32>(0.0);
    }
    let uv = vec2<f32>(clip.x / clip.w * 0.5 + 0.5, 0.5 - clip.y / clip.w * 0.5);
    if any(uv <= vec2<f32>(0.0)) || any(uv >= vec2<f32>(1.0)) {
        return vec4<f32>(0.0);
    }
    let at = vec2<i32>(uv * vec2<f32>(textureDimensions(last_depth)));
    return vec4<f32>(uv, clip.w, textureLoad(last_depth, at, 0).r);
}

fn screen_basis(n: vec3<f32>) -> mat3x3<f32> {
    let up = select(vec3<f32>(0.0, 1.0, 0.0), vec3<f32>(1.0, 0.0, 0.0), abs(n.y) > 0.99);
    let t = normalize(cross(up, n));
    return mat3x3<f32>(t, cross(n, t), n);
}

// Contact shadows: the last half metre of the sun's way to a surface, which is finer than a
// shadow map's texels.
fn traced_sun(p: vec3<f32>, n: vec3<f32>, cheap: bool) -> f32 {
    let away = length(p - view.camera_position.xyz);
    if view.screen.y <= 0.0 || cheap || away > 40.0 {
        return 1.0;
    }
    let reach = 0.12 + away * 0.03;
    let start = p + n * (0.004 + away * 0.0015);
    for (var i = 0; i < 6; i++) {
        let t = reach * (f32(i) + 0.3 + screen_dice.x * 0.7) / 6.0;
        let seen = last_seen(start + view.sun_direction.xyz * t);
        let behind = seen.z - seen.w;
        if seen.w > 0.0 && behind > 0.003 + away * 0.002 && behind < 0.06 + reach * 0.6 {
            return 1.0 - view.screen.y;
        }
    }
    return 1.0;
}

fn traced_irradiance(p: vec3<f32>, n: vec3<f32>, cheap: bool) -> vec3<f32> {
    if view.probe_dims.w > 0.5 && !passage_there() {
        return gathered_irradiance(p, n, cheap) + view.ambient.rgb;
    }
    return sky_irradiance(n);
}

// How open a surface is within a metre and a half, and the light that what shuts it in gives
// off onto it (left in `bounced`): three rays a frame, scattered as light from all round is.
fn contact_occlusion(p: vec3<f32>, n: vec3<f32>, pixel: vec2<f32>) -> f32 {
    screen_roll(pixel);
    let away = length(p - view.camera_position.xyz);
    if view.screen.x <= 0.0 || away > 70.0 {
        return 1.0;
    }
    let frame = screen_basis(n);
    let start = p + n * (0.012 + away * 0.002);
    let reach = min(1.5, 0.35 + away * 0.35);
    var open = 0.0;
    var light = vec3<f32>(0.0);
    for (var ray = 0; ray < 3; ray++) {
        let u = fract(screen_dice.x + f32(ray) * 0.7548777);
        let turn = fract(screen_dice.y + f32(ray) * 0.5698403) * 6.2831853;
        let out = sqrt(u);
        let dir = frame * vec3<f32>(cos(turn) * out, sin(turn) * out, sqrt(1.0 - u));
        var clear = 1.0;
        for (var i = 0; i < 5; i++) {
            // Closer steps near the surface, where occlusion is finest.
            let along = (f32(i) + 0.2 + screen_dice.z * 0.8) / 5.0;
            let t = reach * along * along;
            let seen = last_seen(start + dir * t);
            let behind = seen.z - seen.w;
            if seen.w > 0.0 && behind > 0.004 + away * 0.003 && behind < 0.12 + t * 0.9 {
                clear = along * along;
                if view.screen.w > 0.0 {
                    light += min(textureSampleLevel(last_color, sky_sampler, seen.xy, 0.0).rgb, vec3<f32>(6.0)) * (1.0 - clear);
                }
                break;
            }
        }
        open += clear;
    }
    bounced = light / 3.0 * view.screen.w * 0.85;
    return mix(1.0, open / 3.0, view.screen.x * (1.0 - smoothstep(45.0, 70.0, away)));
}

// What a mirror ray meets of what the last frame showed: rgb, and in w how sure it is. Fewer
// steps, each longer than the last, do for a surface rough enough to blur what it shows.
fn traced_reflection(p: vec3<f32>, dir: vec3<f32>, roughness: f32) -> vec4<f32> {
    if view.screen.z <= 0.0 {
        return vec4<f32>(0.0);
    }
    // Along the ray, as the last frame's camera had it: both change evenly with `t`.
    let from_ = view.previous * vec4<f32>(p, 1.0);
    let each = view.previous * vec4<f32>(dir, 0.0);
    let size = vec2<f32>(textureDimensions(last_depth));
    let blurred = roughness > 0.28;
    let steps = select(15, 9, blurred);
    let longer = select(1.5, 1.95, blurred);
    let halvings = select(5, 3, blurred);
    var before = 0.0;
    var t = 0.05 + 0.16 * screen_dice.x;
    for (var i = 0; i < steps; i++) {
        let clip = from_ + each * t;
        if clip.w < 0.05 {
            return vec4<f32>(0.0);
        }
        let uv = vec2<f32>(clip.x / clip.w * 0.5 + 0.5, 0.5 - clip.y / clip.w * 0.5);
        if any(uv <= vec2<f32>(0.0)) || any(uv >= vec2<f32>(1.0)) {
            return vec4<f32>(0.0);
        }
        if clip.w > textureLoad(last_depth, vec2<i32>(uv * size), 0).r {
            // Between this step and the last: halve the way to where it was met.
            var low = before;
            var high = t;
            var met = vec4<f32>(uv, clip.w, 0.0);
            for (var j = 0; j < halvings; j++) {
                let middle = (low + high) * 0.5;
                let there = last_seen_at(from_ + each * middle, size);
                if there.z > there.w {
                    high = middle;
                    met = there;
                } else {
                    low = middle;
                }
            }
            if met.w == 0.0 {
                met = last_seen_at(from_ + each * high, size);
            }
            // Passing behind something is not meeting it.
            if met.w > 0.0 && met.z - met.w < 0.08 + (t - before) * 0.25 {
                let edge = min(met.xy, 1.0 - met.xy);
                let sure = smoothstep(0.0, 0.08, min(edge.x, edge.y)) * (1.0 - smoothstep(60.0, 120.0, high));
                return vec4<f32>(min(textureSampleLevel(last_color, sky_sampler, met.xy, 0.0).rgb, vec3<f32>(60.0)), sure);
            }
        }
        before = t;
        t = t * longer + 0.03;
    }
    return vec4<f32>(0.0);
}

fn last_seen_at(clip: vec4<f32>, size: vec2<f32>) -> vec4<f32> {
    let uv = clamp(vec2<f32>(clip.x / clip.w * 0.5 + 0.5, 0.5 - clip.y / clip.w * 0.5), vec2<f32>(0.0), vec2<f32>(0.9999));
    return vec4<f32>(uv, clip.w, textureLoad(last_depth, vec2<i32>(uv * size), 0).r);
}
