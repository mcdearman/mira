// The planet as it is seen from high up: its air along any line of sight, its weather, and what
// kind of climate a place has. Put before the shaders of the ground and of the sky over it.
//
// view.game[4]: turns the scene's axes to the planet's own, as a quaternion
// view.game[5]: x: one when its waters are painted on the ground, and nought when they are there, y: how much cloud
//               it has, z: how dry it gets, w: how near to its middle the ice comes (a sine)
// view.game[6]: what of each colour the air overhead scatters from a beam; w: metres it thins in
// view.game[7]: the sun's light over the air; w: how much dust there is
const CLOUDS_AT: f32 = 4200.0;

fn round_by(q: vec4<f32>, v: vec3<f32>) -> vec3<f32> {
    let t = 2.0 * cross(q.xyz, v);
    return v + q.w * t + cross(q.xyz, t);
}

// How the scene is turned from the chart that a place is on, by its way from the middle: the first way
// along that chart, laid flat. The sides are as in `globe.rs`.
fn turned_there(way: vec3<f32>) -> vec2<f32> {
    let a = abs(way);
    var along = vec3<f32>(1.0, 0.0, 0.0);
    if a.x > a.y && a.x > a.z {
        along = vec3<f32>(0.0, 0.0, 1.0);
    } else if a.z > a.y {
        along = vec3<f32>(0.0, 1.0, 0.0);
    }
    let q = view.game[4];
    let here = round_by(vec4<f32>(-q.xyz, q.w), along - way * dot(along, way));
    return normalize(vec2<f32>(here.x, -here.z) + vec2<f32>(1e-6, 0.0));
}

// How high the eye is over the round of the planet.
fn eye_height() -> f32 {
    return distance(view.camera_position.xyz, view.game[0].xyz) - view.game[0].w;
}

// How much is worked out here, and how much is as it is on the ground: by how high the eye is over
// the ground there.
fn from_above() -> f32 {
    return smoothstep(1200.0, 5000.0, eye_height() - view.game[1].y);
}

fn cloudy(p: vec3<f32>) -> f32 {
    return noise3d(p) * 0.5 + noise3d(p * 2.03 + 7.1) * 0.25 + noise3d(p * 4.1 + 3.3) * 0.14 + noise3d(p * 8.3 + 1.7) * 0.08 + noise3d(p * 17.1 + 5.1) * 0.05;
}

// How thick the clouds are over a place on the planet, by its way from the middle.
fn weather(way: vec3<f32>) -> f32 {
    let much = view.game[5].y;
    if much <= 0.0 {
        return 0.0;
    }
    let p = way * 3.1;
    let curl = vec3<f32>(noise3d(p * 1.7 + 40.0), noise3d(p * 1.7 + 60.0), noise3d(p * 1.7 + 80.0)) - 0.5;
    let q = p * vec3<f32>(1.0, 1.9, 1.0) + curl * 2.3 + vec3<f32>(time() * 0.0006, 0.0, 0.0);
    let bank = cloudy(q);
    let fine = cloudy(q * 13.0 + 3.0);
    let thick = bank + (fine - 0.5) * 0.3;
    return smoothstep(0.62 - much * 0.22, 0.8 - much * 0.18, thick);
}

// How far a line from `o`, by the planet's middle, goes to a round of radius `r`: in and out.
fn through_round(o: vec3<f32>, d: vec3<f32>, r: f32) -> vec2<f32> {
    // The middle of the line first, so that nothing is lost between large numbers.
    let b = dot(o, d);
    let nearest = o - d * b;
    let left = r * r - dot(nearest, nearest);
    if left < 0.0 {
        return vec2<f32>(1.0, -1.0);
    }
    let half = sqrt(left);
    return vec2<f32>(-b - half, -b + half);
}

// The sun's light that comes through the air to a place `high` up, where the sun stands so.
fn sun_through(up: f32, high: f32) -> vec3<f32> {
    let thin = view.game[6].w;
    let mass = 1.0 / (max(up, 0.0) + 0.028 * exp(-11.0 * max(up, 0.0)) + 0.004);
    let lost = (view.game[6].rgb + view.game[7].w * vec3<f32>(0.5, 0.75, 1.0)) * mass * exp(-max(high, 0.0) / thin);
    // Past the edge of day it goes out, later the higher one is.
    let dips = sqrt(2.0 * max(high, 0.0) / view.game[0].w);
    return view.game[7].rgb * exp(-lost) * smoothstep(-0.07 - dips, 0.03 - dips, up);
}

struct Air {
    // What it adds to what is seen through it, and what it leaves of that.
    light: vec3<f32>,
    clear: vec3<f32>,
};

// The air along a line of sight `far` long.
fn air_along(from_eye: vec3<f32>, d: vec3<f32>, far: f32) -> Air {
    let radius = view.game[0].w;
    let o = from_eye - view.game[0].xyz;
    let thin = view.game[6].w;
    let span = through_round(o, d, radius + thin * 7.0);
    var out = Air(vec3<f32>(0.0), vec3<f32>(1.0));
    let start = max(span.x, 0.0);
    let end = min(span.y, far);
    if end <= start {
        return out;
    }
    let sun = view.sun_direction.xyz;
    let toward = dot(d, sun);
    let by_air = 0.0597 * (1.0 + toward * toward);
    let g = 0.74;
    let by_dust = (1.0 - g * g) / (12.566 * pow(1.0 + g * g - 2.0 * g * toward, 1.5));
    let blue = view.game[6].rgb / thin;
    let dust = view.game[7].w / thin;
    // Closer steps where the air is thickest: about the lowest place of the line.
    const STEPS: i32 = 12;
    let low = clamp(-dot(o, d), start, end);
    var depth = vec3<f32>(0.0);
    for (var side = 0; side < 2; side++) {
        let a = select(low, start, side == 0);
        let b = select(end, low, side == 0);
        if b - a < 1.0 {
            continue;
        }
        for (var i = 0; i < STEPS / 2; i++) {
            let f0 = f32(i) / f32(STEPS / 2);
            let f1 = f32(i + 1) / f32(STEPS / 2);
            // Squared away from the low end.
            let t0 = select(mix(low, b, f0 * f0), mix(low, a, (1.0 - f0) * (1.0 - f0)), side == 0);
            let t1 = select(mix(low, b, f1 * f1), mix(low, a, (1.0 - f1) * (1.0 - f1)), side == 0);
            let t = (t0 + t1) * 0.5;
            let p = o + d * t;
            let high = length(p) - radius;
            let thick = exp(-max(high, 0.0) / thin) * (t1 - t0);
            let lit = sun_through(dot(p, sun) / length(p), high);
            let within = (blue * 1.0 + dust) * thick;
            let seen = exp(-(depth + within * 0.5));
            // Light that has been scattered more than once fills in what the first left.
            out.light += lit * seen * thick * (blue * (by_air + 0.035) + dust * (by_dust + 0.02) * vec3<f32>(1.0, 0.95, 0.88));
            depth += within;
        }
    }
    out.light *= 0.95;
    out.clear = exp(-depth);
    return out;
}

// Whitens what is seen past clouds: `ends` is how far off that is.
fn weather_before(seen: vec3<f32>, from_eye: vec3<f32>, d: vec3<f32>, ends: f32) -> vec3<f32> {
    let o = from_eye - view.game[0].xyz;
    let much = smoothstep(9000.0, 45000.0, length(o) - view.game[0].w);
    if much <= 0.0 || view.game[5].y <= 0.0 {
        return seen;
    }
    let span = through_round(o, d, view.game[0].w + CLOUDS_AT);
    if span.y < span.x || span.x < 0.0 || span.x > ends {
        return seen;
    }
    let p = o + d * span.x;
    let up = normalize(p);
    let thick = weather(round_by(view.game[4], up)) * much;
    let sun = view.sun_direction.xyz;
    let high = dot(up, sun);
    // Their own hills and hollows, by how thick they are a little nearer the sun.
    let side = normalize(sun - up * high + 1e-4);
    let next = weather(round_by(view.game[4], normalize(up + side * 0.0035)));
    let lit = sun_through(high, CLOUDS_AT) * (max(high, 0.0) * 0.8 + 0.06) * (1.0 - 0.45 * saturate(next - thick * 0.6)) / PI * 1.05;
    return mix(seen, lit, thick * 0.94);
}

// How dry a place is and how cold, each 0 to 1. The same sums as `Land::climate`.
fn climate(way: vec3<f32>) -> vec2<f32> {
    let bend = vec3<f32>(sin(way.y * 5.1 + 1.3) + sin(way.z * 9.7 + 0.4) * 0.5, sin(way.z * 4.3 + 2.1) + sin(way.x * 11.3 + 1.9) * 0.5, sin(way.x * 5.9 + 0.7) + sin(way.y * 8.9 + 2.6) * 0.5);
    let q = way + bend * 0.16;
    let belts = sin(q.x * 6.3 + 0.9) * sin(q.y * 7.1 + 2.2) + sin(q.z * 5.2 + 1.1) * sin(q.x * 3.9 + 0.3) + sin(q.y * 19.0 + q.x * 13.0) * 0.18 + sin(q.z * 31.0 + q.y * 23.0) * 0.1;
    let lat = abs(dot(way, vec3<f32>(0.0, 0.777, 0.629)));
    // None of it by the first landing place, which is the way of the planet's own y.
    let away = smoothstep(0.03, 0.09, distance(way, vec3<f32>(0.0, 1.0, 0.0)));
    return vec2<f32>(smoothstep(0.1, 0.62, belts - lat * 0.7) * view.game[5].z, smoothstep(view.game[5].w, view.game[5].w + 0.07, lat + belts * 0.03)) * away;
}
