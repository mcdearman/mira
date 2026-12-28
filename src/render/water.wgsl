// Water: see water.rs. Drawn after the rest of the scene, over a copy of it and of its depth, so
// that the bottom is seen through it, bent, and it is known how much water there is between.
#import mira::pbr

struct Body {
    // The first three rows of its model matrix.
    rows: array<vec4<f32>, 3>,
    // rgb: what a metre of it takes from each colour, w: which space it is in (see passage.rs)
    absorbs: vec4<f32>,
    // rgb: what a metre of it gives back, w: how much of the waves there is on it
    scatters: vec4<f32>,
    // x: froth, y: how far it runs up a shore, in metres of height, z: caustics, w: 1 if it is as
    // deep as its mesh says, and 2 more if it flows
    more: vec4<f32>,
};

struct Sea {
    // xy: the cosine and sine of the turn from the scene's ways to the water's, z: how strong the
    // gusts are, w: the variance of the slope of waves too small for any tile
    lie: vec4<f32>,
    // Where the camera is in each tile, xy and zw, 0 to 1: the four tiles, and two of gusts
    at: array<vec4<f32>, 3>,
    // One over how wide each tile is
    often: vec4<f32>,
    // xy: one over how wide the gusts' tile is laid out, once and again
    gusts: vec4<f32>,
    // The ripples: xy: the camera on their grid, 0 to 1, z: one over its width, w: how many
    // squares it has, or nought when nothing stirs in it
    ripples: vec4<f32>,
    // x: one over the caustics' tile, y, z: the two depths they are drawn for, w: how high the
    // long waves go
    net: vec4<f32>,
    // xy: where froth is measured from
    froth: vec4<f32>,
};

@group(1) @binding(0) var behind: texture_2d<f32>;
@group(1) @binding(1) var behind_depth: texture_depth_2d;
@group(1) @binding(2) var<storage, read> bodies: array<Body>;
@group(1) @binding(3) var<uniform> sea: Sea;
@group(1) @binding(4) var waves: texture_2d_array<f32>;
@group(1) @binding(5) var ripples: texture_2d<f32>;
@group(1) @binding(6) var net: texture_2d_array<f32>;
@group(1) @binding(7) var tiled: sampler;
@group(1) @binding(8) var edged: sampler;

struct VertexInput {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(11) color: vec3<f32>,
};

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) world_position: vec3<f32>,
    @location(1) world_normal: vec3<f32>,
    // How far off, along the way the camera faces, and how deep the water is by its mesh.
    @location(2) far_deep: vec2<f32>,
    @location(3) @interpolate(flat) body: u32,
    // Where it flows: how fast over x and z, and how white it is.
    @location(4) flow: vec3<f32>,
};

fn flows(body: Body) -> bool {
    return (u32(body.more.w + 0.5) & 2u) != 0u;
}

@vertex
fn vs_main(vertex: VertexInput, @builtin(instance_index) which: u32) -> VertexOutput {
    let body = bodies[which];
    let model = transpose(mat4x4<f32>(body.rows[0], body.rows[1], body.rows[2], vec4<f32>(0.0, 0.0, 0.0, 1.0)));
    var world = (model * vec4<f32>(vertex.position, 1.0)).xyz;
    let up = normalize((model * vec4<f32>(vertex.normal, 0.0)).xyz);
    // By a shore that it runs up it is drawn that much higher, and what is not under it just now is
    // left out below.
    world += up * body.more.y * shore_there(vertex.color.r);
    var out: VertexOutput;
    out.clip_position = view.view_proj * vec4<f32>(world, 1.0);
    out.world_position = world;
    out.world_normal = up;
    out.far_deep = vec2<f32>(out.clip_position.w, vertex.color.r);
    out.body = which;
    out.flow = select(vec3<f32>(0.0), vec3<f32>(vertex.color.g, vertex.color.b, vertex.uv.x), flows(body));
    return out;
}

// How much of a shore there is where the water is so deep: 1 at its edge, and none out from it.
fn shore_there(deep: f32) -> f32 {
    return smoothstep(2.2, 0.4, deep);
}

// From the scene's level to the water's own ways, and back.
fn to_sea(d: vec2<f32>) -> vec2<f32> {
    return vec2<f32>(sea.lie.x * d.x - sea.lie.y * d.y, sea.lie.y * d.x + sea.lie.x * d.y);
}

fn from_sea(d: vec2<f32>) -> vec2<f32> {
    return vec2<f32>(sea.lie.x * d.x + sea.lie.y * d.y, sea.lie.x * d.y - sea.lie.y * d.x);
}

fn tile_place(q: vec2<f32>, tile: i32) -> vec2<f32> {
    let pair = sea.at[tile / 2];
    return q * sea.often[tile] + select(pair.zw, pair.xy, (tile & 1) == 0);
}

struct Lean {
    slope: vec2<f32>,
    // The variance of what is too small to be seen by itself.
    rough: f32,
    // How high the long waves stand.
    high: f32,
};

// How the wind's waves lean at a place on the water, `q` metres from the camera.
fn wind_waves(q: vec2<f32>, dx: vec2<f32>, dy: vec2<f32>, much: f32, shoal: f32) -> Lean {
    var lean = Lean(vec2<f32>(0.0), 0.0, 0.0);
    // Lanes and patches where the wind strikes the water, and others where it does not: they
    // show on the short waves, which it raises at once.
    let blows = textureSampleGrad(waves, tiled, q * sea.gusts.x + sea.at[2].xy, 4, dx * sea.gusts.x, dy * sea.gusts.x).w
        + textureSampleGrad(waves, tiled, q * sea.gusts.y + sea.at[2].zw, 4, dx * sea.gusts.y, dy * sea.gusts.y).w;
    let gust = max(1.0 + sea.lie.z * clamp(blows, -0.85, 1.0), 0.12);
    for (var tile = 0; tile < 4; tile++) {
        // Waves longer than the water is deep do not come into the shallows whole.
        let strong = much * select(1.0, gust, tile < 2) * mix(1.0, shoal, f32(tile) * 0.3 + 0.1);
        let often = sea.often[tile];
        let found = textureSampleGrad(waves, tiled, tile_place(q, tile), tile, dx * often, dy * often);
        lean.slope += found.xy * strong;
        lean.rough += max(found.z - dot(found.xy, found.xy), 0.0) * strong * strong;
        lean.high += select(0.0, found.w, tile > 1) * strong;
    }
    lean.rough += sea.lie.w * much * much * gust * gust;
    return lean;
}

fn ripple_place(q: vec2<f32>) -> vec2<f32> {
    return q * sea.ripples.z + sea.ripples.xy;
}

struct Stirred {
    slope: vec2<f32>,
    // How it curves, for the light it gathers; froth; and whether the place is on the grid.
    curve: f32,
    froth: f32,
};

// The ripples about the player.
fn stirred(q: vec2<f32>) -> Stirred {
    let at = ripple_place(q);
    let off = max(abs(at.x - 0.5), abs(at.y - 0.5));
    if sea.ripples.w < 1.0 || off > 0.5 {
        return Stirred(vec2<f32>(0.0), 0.0, 0.0);
    }
    let e = 1.0 / sea.ripples.w;
    let own = textureSampleLevel(ripples, edged, at, 0.0);
    let left = textureSampleLevel(ripples, edged, at - vec2<f32>(e, 0.0), 0.0);
    let right = textureSampleLevel(ripples, edged, at + vec2<f32>(e, 0.0), 0.0);
    let top = textureSampleLevel(ripples, edged, at - vec2<f32>(0.0, e), 0.0);
    let foot = textureSampleLevel(ripples, edged, at + vec2<f32>(0.0, e), 0.0);
    let every = e / sea.ripples.z;
    let there = smoothstep(0.5, 0.44, off);
    // Beside a wall there is water on one side only, and nothing to be said of how it curves.
    let whole = smoothstep(0.9, 1.0, min(min(left.w, right.w), min(top.w, foot.w)));
    let slope = vec2<f32>((right.x - left.x) * min(left.w, right.w), (foot.x - top.x) * min(top.w, foot.w)) / (2.0 * every);
    return Stirred(slope * there, (left.x + right.x + top.x + foot.x - 4.0 * own.x) / (every * every) * there * whole, own.z * there);
}

// What a ray from the water meets of what this frame has drawn: rgb, and in w how sure it is.
fn mirrored_scene(p: vec3<f32>, dir: vec3<f32>, near: f32, far: f32, dice: f32) -> vec4<f32> {
    let from_ = view.view_proj * vec4<f32>(p, 1.0);
    let each = view.view_proj * vec4<f32>(dir, 0.0);
    let size = view.viewport.xy;
    var before = 0.0;
    // The first steps are as short as what one can see there.
    var t = (0.04 + far * 0.012) * (0.5 + dice);
    for (var i = 0; i < 18; i++) {
        let clip = from_ + each * t;
        if clip.w < 0.05 {
            return vec4<f32>(0.0);
        }
        let uv = vec2<f32>(clip.x / clip.w * 0.5 + 0.5, 0.5 - clip.y / clip.w * 0.5);
        if any(uv <= vec2<f32>(0.0)) || any(uv >= vec2<f32>(1.0)) {
            return vec4<f32>(0.0);
        }
        // Reversed depth: what is nearer is more.
        if textureLoad(behind_depth, vec2<i32>(uv * size), 0) > near / clip.w {
            var low = before;
            var high = t;
            for (var j = 0; j < 5; j++) {
                let middle = (low + high) * 0.5;
                let there = from_ + each * middle;
                let at = clamp(vec2<f32>(there.x / there.w * 0.5 + 0.5, 0.5 - there.y / there.w * 0.5), vec2<f32>(0.0), vec2<f32>(0.9999));
                if textureLoad(behind_depth, vec2<i32>(at * size), 0) > near / there.w {
                    high = middle;
                } else {
                    low = middle;
                }
            }
            let met = from_ + each * high;
            let at = clamp(vec2<f32>(met.x / met.w * 0.5 + 0.5, 0.5 - met.y / met.w * 0.5), vec2<f32>(0.0), vec2<f32>(0.9999));
            let there = near / max(textureLoad(behind_depth, vec2<i32>(at * size), 0), 1e-9);
            // Passing behind something is not meeting it.
            if met.w - there < 0.12 + (high - before) * 0.6 + far * 0.004 {
                let edge = min(at, 1.0 - at);
                return vec4<f32>(min(textureSampleLevel(behind, sky_sampler, at, 0.0).rgb, vec3<f32>(60.0)), smoothstep(0.0, 0.06, min(edge.x, edge.y)));
            }
        }
        before = t;
        t = t * 1.62 + 0.02;
    }
    return vec4<f32>(0.0);
}

// Froth: bubbles in rafts, with holes torn in them, that thin out to strings. `q` in metres.
fn froth_there(q: vec2<f32>, much: f32, wide: f32) -> f32 {
    if much <= 0.004 {
        return 0.0;
    }
    let t = time();
    let p = vec3<f32>(q.x, t * 0.13, q.y);
    let warp = vec3<f32>(noise3d(p * 2.3), 0.0, noise3d(p * 2.3 + 17.0)) * 0.5;
    let rafts = noise3d(p * 3.1 + warp);
    let holes = abs(noise3d(p * 8.0 + warp * 3.0) - 0.5) * 2.0;
    let fine = abs(noise3d(p * 23.0 + warp * 5.0) - 0.5) * 2.0;
    var there = rafts * 0.55 + (1.0 - holes) * 0.3 + (1.0 - fine) * 0.15;
    // Farther off than it can be made out, only how much of it there is.
    there = mix(there, 0.55, smoothstep(0.03, 0.3, wide));
    let edge = 1.05 - much * 0.95;
    return smoothstep(edge - 0.1, edge + 0.3, there) * mix(0.3, 0.9, much);
}

struct Seen {
    @location(0) color: vec4<f32>,
};

@fragment
fn fs_main(in: VertexOutput) -> Seen {
    let p = in.world_position;
    let to_p = p - view.camera_position.xyz;
    let far = in.far_deep.x;
    let q = to_sea(to_p.xz);
    // While every pixel still goes the same way: how these change from one to the next.
    let dqx = dpdx(q);
    let dqy = dpdy(q);
    let level_x = dpdx(p);
    let level_y = dpdy(p);
    // The line of sight, and how it changes across the picture: that is even.
    let sight = to_p / far;
    let sight_x = dpdx(sight);
    let sight_y = dpdy(sight);
    let body = bodies[in.body];
    if passage_hides(body.absorbs.w, p) {
        discard;
    }
    let up = normalize(in.world_normal);
    let flowing = flows(body);
    // Where the sheet goes down from one pool to the next there is a wall, and no water; but water
    // that flows goes down slopes of its own.
    if !flowing && far < 90.0 && abs(dot(normalize(cross(level_x, level_y)), up)) < 0.97 {
        discard;
    }
    let away = length(to_p);
    let v = -to_p / away;
    let own = in.clip_position.xy;
    let size = view.viewport.xy;
    // Reversed depth without an end: how far off a thing is, is this over its depth.
    let near = in.clip_position.z * far;
    let wide = max(length(dqx), length(dqy));

    // The bottom straight through.
    let through_own = min(near / max(textureLoad(behind_depth, vec2<i32>(own), 0), 1e-7), 1e6);
    let under_own = dot(p - (view.camera_position.xyz + sight * through_own), up);

    // How it leans, seen where the long waves' height puts it.
    let calm = body.scatters.w;
    let shoal = smoothstep(0.0, 1.2, max(under_own, in.far_deep.y * 0.5));
    var here_q = q;
    if sea.net.w > 0.02 && away < 160.0 {
        let often = sea.often;
        let high = textureSampleGrad(waves, tiled, tile_place(q, 2), 2, dqx * often.z, dqy * often.z).w + textureSampleGrad(waves, tiled, tile_place(q, 3), 3, dqx * often.w, dqy * often.w).w;
        here_q += to_sea(v.xz) / max(dot(v, up), 0.22) * high * calm * shoal * smoothstep(160.0, 60.0, away);
    }
    var lean = wind_waves(here_q, dqx, dqy, calm, shoal);
    // Where it flows, what is on it goes along with it: the waves are read where they were, in two
    // rounds that each begin again when the other is at its strongest (a flow map, as Vlachos
    // has it), and the faster the rougher.
    let moving = to_sea(in.flow.xy);
    let speed = length(in.flow.xy);
    var carried = vec2<f32>(0.0);
    if flowing && speed > 0.01 {
        let round = 1.6;
        let t = time() / round;
        let a = fract(t);
        let b = fract(t + 0.5);
        let first = wind_waves(here_q - moving * a * round, dqx, dqy, calm, shoal);
        let second = wind_waves(here_q - moving * b * round, dqx, dqy, calm, shoal);
        let w = abs(1.0 - 2.0 * a);
        let much = smoothstep(0.01, 0.15, speed);
        lean.slope = mix(lean.slope, mix(first.slope, second.slope, w), much);
        lean.rough = mix(lean.rough, mix(first.rough, second.rough, w), much);
        carried = moving * mix(a, b, w) * round * much;
        // Water that runs is broken by its bed: boils and swirls the bigger the faster.
        let churn = clamp(speed * 0.06, 0.0, 0.35) * smoothstep(0.3, 0.02, wide);
        let p1 = vec3<f32>((here_q - moving * a * round) * 1.7, time() * 0.6);
        let p2 = vec3<f32>((here_q - moving * b * round) * 1.7 + 11.0, time() * 0.6);
        let e = 0.08;
        let g1 = vec2<f32>(noise3d(p1 + vec3<f32>(e, 0.0, 0.0)) - noise3d(p1 - vec3<f32>(e, 0.0, 0.0)), noise3d(p1 + vec3<f32>(0.0, e, 0.0)) - noise3d(p1 - vec3<f32>(0.0, e, 0.0)));
        let g2 = vec2<f32>(noise3d(p2 + vec3<f32>(e, 0.0, 0.0)) - noise3d(p2 - vec3<f32>(e, 0.0, 0.0)), noise3d(p2 + vec3<f32>(0.0, e, 0.0)) - noise3d(p2 - vec3<f32>(0.0, e, 0.0)));
        lean.slope += mix(g1, g2, w) / (2.0 * e) * churn * 0.25;
        lean.rough += churn * churn * 0.05;
    }
    let stir = stirred(q);
    let slope = from_sea(lean.slope + stir.slope * smoothstep(0.25, 0.05, wide));
    var n = normalize(up - vec3<f32>(slope.x, 0.0, slope.y));

    // The shore: where the water is too thin to be any. It runs up and back a little, and the
    // edge is not a line but goes round every small unevenness of the ground.
    var film_from = 0.0;
    let shore = shore_there(in.far_deep.y);
    if body.more.y > 0.0 && shore > 0.0 {
        let laps = textureSampleLevel(waves, tiled, tile_place(q, 3) * 0.8, 3, 2.0).w * 0.8 + sin(time() * 0.9 + (q.x + q.y) * 0.21) * 0.25 * body.more.y;
        film_from = clamp(body.more.y - laps, 0.0, body.more.y * 2.0) * shore;
    }
    let uneven = (noise3d(vec3<f32>(here_q * 7.0, 1.0)) + 0.5 * noise3d(vec3<f32>(here_q * 19.0, 4.0)) - 0.75) * 0.014 + (noise3d(vec3<f32>(here_q * 1.3, 9.0)) - 0.5) * 0.02;
    let thin = under_own - film_from + uneven * smoothstep(0.1, 0.02, under_own - film_from) - lean.high * 0.2;
    let soft = clamp(min(length(dqx), length(dqy)) * 0.5, 0.003, 0.05);
    let film = smoothstep(0.0, 0.012 + soft, thin);
    if film <= 0.0 {
        discard;
    }

    // Through the surface the line of sight is bent, and goes on to the bottom.
    let turned = refract(-v, n, 0.75);
    let steep = max(-dot(turned, up), 0.3);
    let sounded = (u32(body.more.w + 0.5) & 1u) != 0u;
    let own_deep = max(in.far_deep.y, 0.02);
    let aim = p + turned * (min(select(under_own, min(under_own, own_deep), sounded), 5.0) / steep);
    let aim_clip = view.view_proj * vec4<f32>(aim, 1.0);
    var taken = vec2<f32>(aim_clip.x / aim_clip.w * 0.5 + 0.5, 0.5 - aim_clip.y / aim_clip.w * 0.5) * size;
    // Less far aside toward the picture's edges: it never asks for what is beyond them.
    var shift = taken - own;
    let room = max(select(own, size - own, shift > vec2<f32>(0.0)) - 1.0, vec2<f32>(0.5));
    shift = sign(shift) * room * (1.0 - exp(-abs(shift) / room)) / (1.0 + 1.5 * length(shift) / size.y);
    var bottom = view.camera_position.xyz + sight * through_own;
    var under = under_own;
    taken = own;
    // Not what stands before the water, or out of it, or is nearer than where the light came in:
    // then from less far aside, or straight.
    let enters = far * 0.998;
    for (var k = 0; k < 3; k++) {
        let at = clamp(own + shift, vec2<f32>(0.5), size - 0.5);
        let through = min(near / max(textureLoad(behind_depth, vec2<i32>(at), 0), 1e-7), 1e6);
        let there = view.camera_position.xyz + (sight + sight_x * (at.x - own.x) + sight_y * (at.y - own.y)) * through;
        let deep = dot(p - there, up);
        if deep > 0.004 && through > enters {
            taken = at;
            bottom = there;
            under = deep;
            break;
        }
        shift *= 0.4;
    }
    let raw = textureSampleLevel(behind, sky_sampler, own * view.viewport.zw, 0.0).rgb;
    var seen = textureSampleLevel(behind, sky_sampler, taken * view.viewport.zw, 0.0).rgb;
    under = max(under, 0.0);
    var path = clamp(distance(bottom, p), under, 400.0);
    if sounded {
        // Where only what lies straight ahead was found, the light has still come no further than
        // it would from the bottom that is here.
        under = min(under, own_deep * 1.3 + 0.25);
        path = min(path, (own_deep * 1.3 + 0.25) / steep);
    }

    let l = view.sun_direction.xyz;
    let sunlit = sun_visibility(p, up);
    // Light on level ground here, as a white thing would give it back: of the sun, of the sky.
    let sun = view.sun_color.rgb * saturate(dot(l, up)) * sunlit / PI;
    let sky = sky_irradiance(up);

    // Wet stone that shone in the air is dull with water on it: its sheen came of a surface that is
    // not there. So what is brighter beneath than a white thing would be, and of the sun's own
    // colour, is taken for sheen, and plain stone put in its place. The rest glows by itself.
    let white = (view.sun_color.rgb * saturate(dot(l, up)) / PI + sky) * 0.85;
    let more = max(seen - white, vec3<f32>(0.0));
    let each = more / max(view.sun_color.rgb, vec3<f32>(1e-4));
    let sheen = min(min(each.r, min(each.g, each.b)), 2000.0 * saturate(max(view.sun_color.r, view.sun_color.g)));
    seen = min(seen, white) * (1.0 - 0.5 * smoothstep(0.0, 0.03, sheen)) + max(more - sheen * view.sun_color.rgb, vec3<f32>(0.0)) * 0.3;

    // The net of light on the bottom, by where the sun's ray to it came in.
    let down = refract(-l, up, 0.75);
    if body.more.z > 0.0 && sunlit > 0.0 && under < 6.0 && wide < 0.12 {
        let entry = bottom - down * (under / max(-dot(down, up), 0.2));
        let entry_q = to_sea((entry - view.camera_position.xyz).xz);
        let at = entry_q * sea.net.x + sea.at[0].zw;
        let first = textureSampleLevel(net, tiled, at, 0, 0.0).r;
        let second = textureSampleLevel(net, tiled, at, 1, 0.0).r;
        var light = mix(mix(1.0, first, saturate(under / sea.net.y)), second, saturate((under - sea.net.y) / (sea.net.z - sea.net.y)));
        // What the ripples of whoever is in it gather.
        let focus = 1.0 + 0.25 * under * stirred(entry_q).curve;
        light *= clamp(1.0 / max(focus, 0.28), 0.35, 3.2);
        let shows = body.more.z * smoothstep(0.12, 0.03, wide) * exp(-under * 0.35);
        let part = sun / max(sun + sky, vec3<f32>(1e-5));
        seen *= max(1.0 + (light - 1.0) * shows * part, vec3<f32>(0.0));
    }

    // What the water takes on the way down and the way back, and what it gives instead.
    let takes = body.absorbs.rgb + body.scatters.rgb;
    let clear = exp(-takes * (path + under * 0.9));
    let both = takes * (1.0 + under / max(path, 1e-4));
    let glow = pow(saturate(dot(v, down)), 3.0);
    let given = body.scatters.rgb * 0.5 * (sun * (0.8 + 0.9 * glow) + sky) * (1.0 - exp(-both * path)) / max(both, vec3<f32>(1e-5));
    var body_color = seen * clear + given;

    // Froth, lit as snow is: what has been stirred up, crests, and the line along the shore.
    var much = stir.froth;
    let crests = lean.high / max(sea.net.w, 0.02);
    much = max(much, smoothstep(1.5, 2.6, crests) * smoothstep(0.12, 0.4, sea.net.w) * 0.55);
    if body.more.y > 0.0 {
        much = max(much, smoothstep(0.16, 0.0, thin) * 0.55 * smoothstep(0.0, 0.02, thin) * shore);
    }
    // White water where it runs fast or falls, carried along with it.
    if flowing {
        much = max(much, clamp(in.flow.z, 0.0, 1.0) * 0.75);
    }
    let froth = froth_there(here_q - carried + sea.froth.xy, much * body.more.x, wide) * film;

    // What it mirrors. The rougher, the more of what one sees leans toward one: near the horizon
    // the sky is mirrored from higher up than a flat sheet would have it.
    let rough = max(lean.rough, 0.0);
    let lean_rms = sqrt(rough);
    let facing = max(dot(v, n), 0.0);
    n = normalize(n + (v - up * dot(v, up)) * lean_rms * 0.9 * saturate(1.0 - facing / max(3.0 * lean_rms, 0.02)));
    // Never over one: a power of less than nought is not a number.
    let n_dot_v = clamp(dot(n, v), 1e-3, 1.0);
    let mirror = 0.02 + 0.98 * pow(1.0 - n_dot_v, 5.0 * exp(-2.69 * lean_rms)) / (1.0 + 22.7 * pow(lean_rms, 1.5));
    var r = reflect(-v, n);
    r = normalize(r + up * max(0.015 - dot(r, up), 0.0) * 1.2);
    let alpha = clamp(sqrt(2.0 * rough + 0.0003), 0.018, 0.6);
    let lod = sqrt(alpha) * 0.72 * (view.fog.w - 3.0);
    var mirrored = sample_sky(r, max(lod - 1.0, 0.0));
    let dice = fract(interleaved_gradient_noise(own) + view.temporal.x * 0.61803399);
    if mirror > 0.025 {
        let found = mirrored_scene(p + up * 0.01, r, near, far, dice);
        mirrored = mix(mirrored, found.rgb, found.w);
    }
    // The sun itself, in all the small faces that send it here.
    let h = normalize(l + v);
    let n_dot_l = saturate(dot(n, l));
    let glint = view.sun_color.rgb * sunlit * min(d_ggx(saturate(dot(n, h)), alpha) * v_smith(n_dot_v, n_dot_l, alpha) * n_dot_l * (0.02 + 0.98 * pow(1.0 - saturate(dot(h, v)), 5.0)), 120.0);

    let foam_color = (sun * 1.0 + sky) * 0.78;
    body_color = mix(body_color, foam_color, froth);
    var color = body_color * (1.0 - mirror) + (mirrored * mirror + glint) * (1.0 - froth * 0.85);
    color = apply_haze(color, p);
    var out: Seen;
    // The more than 1 tells the blend over time not to keep what was here for long: taa.wgsl.
    out.color = vec4<f32>(mix(raw, color, film), 1.0 + film * smoothstep(34.0, 6.0, away));
    return out;
}
