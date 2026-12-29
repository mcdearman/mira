// One step of the ripples about the player: see ripples.rs.
//
// Water's waves go each at a speed of its own: the pull that levels a bump is `g k tanh(k d)`
// times its height, for a wave of `k` radians a metre on water `d` deep. Here that is made up
// of three rings of neighbours, 1, 4 and 8 squares away, each of which is told apart by its
// own lengths of waves. Together they come within a quarter of the right speeds from five squares
// to some hundred, and in shallow water the far rings, which only long waves feel, count less.

struct Step {
    // How far the grid has gone along since the last step, in squares
    scroll: vec2<i32>,
    cells: u32,
    count: u32,
    // x: seconds, y: metres to a square, zw: which part of the frame it is
    time: vec4<f32>,
};

struct Push {
    // xy: where, in squares, z: how wide, w: froth
    place: vec4<f32>,
    // xy: how far it has come in the frame, z: how deep it reaches, w: how hard it presses
    came: vec4<f32>,
    // x: the hollow it strikes, in metres, y: how far down it goes in the frame
    more: vec4<f32>,
};

@group(0) @binding(0) var<uniform> step_: Step;
@group(0) @binding(1) var<storage, read> pushes: array<Push>;
// x: height, y: speed upward, z: froth
@group(0) @binding(2) var before: texture_2d<f32>;
// x: how deep the water is (none, or less, where there is none), y: how high it stands
@group(0) @binding(3) var bed: texture_2d<f32>;
#ifdef DRAWN
#else
@group(0) @binding(4) var after: texture_storage_2d<rgba16float, write>;
#endif

const GRAVITY: f32 = 9.81;

fn held(c: vec2<i32>) -> vec4<f32> {
    let at = c + step_.scroll;
    if any(at < vec2<i32>(0)) || any(at >= vec2<i32>(i32(step_.cells))) {
        return vec4<f32>(0.0);
    }
    return textureLoad(before, at, 0);
}

struct Ring {
    height: f32,
    speed: f32,
};

// How much higher the four neighbours so far off stand, all together. Where there is no water, or
// it is another pool's at another level, the wave meets a wall.
fn ring(c: vec2<i32>, far: i32, own: vec4<f32>, here: vec2<f32>) -> Ring {
    var sum = Ring(0.0, 0.0);
    for (var k = 0; k < 4; k++) {
        let way = vec2<i32>(select(0, 1 - k, (k & 1) == 0), select(0, 2 - k, (k & 1) == 1));
        let at = c + way * far;
        // Beyond the grid the water is calm.
        if any(at < vec2<i32>(0)) || any(at >= vec2<i32>(i32(step_.cells))) {
            sum.height -= own.x;
            continue;
        }
        // Nor does a wave go through a wall to a place beyond it.
        if far > 1 && textureLoad(bed, c + way * (far / 2), 0).x <= 0.0 {
            continue;
        }
        let there = textureLoad(bed, at, 0).xy;
        if there.x <= 0.0 || abs(there.y - here.y) > 0.06 {
            continue;
        }
        let one = held(at);
        sum.height += one.x - own.x;
        sum.speed += one.y - own.y;
    }
    return sum;
}

fn swell_of(r: f32) -> f32 {
    let s = max(1.0 - r * r, 0.0);
    return s * s;
}

// What a square comes to.
fn moved(c: vec2<i32>) -> vec4<f32> {
    let here = textureLoad(bed, c, 0).xy;
    if here.x <= 0.0 {
        return vec4<f32>(0.0);
    }
    let own = held(c);
    let dt = step_.time.x;
    let cell = step_.time.y;
    let deep = here.x / cell;
    let near = ring(c, 1, own, here);
    var pull = 0.75 * (1.0 - exp(-2.3 * deep)) * near.height;
    if deep > 0.8 {
        pull += 0.03 * deep * deep / (deep * deep + 4.0) * ring(c, 4, own, here).height;
        pull += 0.075 * deep * deep / (deep * deep + 16.0) * ring(c, 8, own, here).height;
    }
    var speed = own.y + pull * GRAVITY / cell * dt;
    // The shortest die soonest. At the edge of the grid all do, so that none is thrown back.
    speed += near.speed * 0.004 * min(dt * 60.0, 1.0);
    let edge = min(min(f32(c.x), f32(c.y)), f32(i32(step_.cells) - 1 - max(c.x, c.y)));
    let rim = 1.0 - smoothstep(0.0, 28.0, edge);
    let shoal = smoothstep(1.2, 0.0, deep);
    speed *= exp(-dt * (0.3 + 9.0 * rim * rim + 5.0 * shoal));
    var height = (own.x + speed * dt) * exp(-dt * (0.12 + 6.0 * rim * rim));

    // How steep it is, by its neighbours: what is too steep breaks, and leaves froth.
    let steep = abs(near.height) / cell;
    var froth = own.z * exp(-dt * (0.42 + 0.5 * shoal));
    let breaks = smoothstep(0.34, 1.1, steep);
    froth = max(froth, breaks * 0.7);
    speed *= 1.0 - 0.12 * breaks;

    let at = vec2<f32>(c) + 0.5;
    for (var k = 0u; k < step_.count; k++) {
        let push = pushes[k];
        let wide = push.place.z;
        let now = at - (push.place.xy - push.came.xy * (1.0 - step_.time.w));
        if dot(now, now) > pow(wide * 2.6 + length(push.came.xy), 2.0) {
            continue;
        }
        let r = length(now) / wide;
        let body = swell_of(r);
        // It takes up room where it has come to, and leaves some where it has gone from. No
        // deeper than the water, and what is far down hardly lifts the top.
        let was = swell_of(length(now + push.came.xy * (step_.time.w - step_.time.z)) / wide);
        let reaches = min(push.came.z, here.x);
        let lifts = 0.1 * reaches / (reaches + 0.09);
        height += (body - was) * lifts;
        // Going down it pushes the water up about it, and coming out it draws it in.
        height += push.more.y * (step_.time.w - step_.time.z) * r * r * exp(-r * r) * 0.9;
        // The water does not swing freely where a body stands in it.
        speed *= 1.0 - 0.13 * body * smoothstep(0.0, 0.25, reaches);
        speed -= push.came.w * body * dt;
        if step_.time.z == 0.0 {
            height -= push.more.x * (1.0 - r * r) * exp(-r * r);
        }
        // Froth in patches, from the rim outward.
        froth = max(froth, push.place.w * smoothstep(1.5, 0.7, r));
    }
    // No hollow goes through the ground, and no wave stands like a wall.
    height = clamp(height, -min(here.x * 0.92, 0.6), min(0.6, 0.12 + here.x));
    speed = clamp(speed, -6.0, 6.0);
    return vec4<f32>(height, speed, froth, 1.0);
}

// The one or the other, as the card can: see `Gpu::draws_pictures`.
#ifdef DRAWN
@vertex
fn whole(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    return vec4<f32>(f32(i & 1u) * 4.0 - 1.0, f32(i >> 1u) * 4.0 - 1.0, 0.0, 1.0);
}

@fragment
fn move_on(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    return moved(vec2<i32>(at.xy));
}
#else
@compute @workgroup_size(8, 8)
fn move_on(@builtin(global_invocation_id) id: vec3<u32>) {
    if all(id.xy < vec2<u32>(step_.cells)) {
        textureStore(after, vec2<i32>(id.xy), moved(vec2<i32>(id.xy)));
    }
}
#endif
