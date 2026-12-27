// Grass (`mira.Grass`): see docs/GRASS.md. An instance is one blade, a strip of nine vertices or
// fewer; its number says which patch it is in and which of the patch's it is. Everything else
// about it is worked out from that, from the map of the ground, from the wind and from what has
// trodden on it. Where a blade stands is worked out the same way in `blade.rs`.

#import mira::pbr

// How wide a patch is, in metres.
const PATCH: f32 = 4.0;

struct Params {
    // The camera now and a frame ago, without the nudge.
    now: mat4x4<f32>,
    before: mat4x4<f32>,
    // Metres between samples of the map, samples along its side, blades to a patch, how much
    // drier it is than the map has it.
    map: vec4<f32>,
    // Where it begins to end, where it ends, the time now, and at the last frame.
    reach: vec4<f32>,
    // xy: the wind, z: how tall the tallest is, w: 1 if it is pressed down
    wind: vec4<f32>,
    green: vec4<f32>,
    straw: vec4<f32>,
    ground: vec4<f32>,
    // xy: the middle of the map of what is trodden, z: how far it goes from there, w: how wide
    // it is
    trodden: vec4<f32>,
    // x: how much thatch there is under it, y: how far off that is drawn
    thatch: vec4<f32>,
};

struct Patch {
    corner: vec2<f32>,
    // How many of its blades it draws, for how many corners each has, and how much wider they are.
    part: f32,
    wide: f32,
    seed: u32,
    // How far it has come up since it came into sight.
    risen: f32,
    // Blades from the first of these on are shorter, to nothing at the second.
    last: vec2<f32>,
};

@group(1) @binding(0) var heights: texture_2d<f32>;
@group(1) @binding(1) var cover: texture_2d<f32>;
@group(1) @binding(2) var map_sampler: sampler;
@group(1) @binding(3) var<storage, read> patches: array<Patch>;
@group(1) @binding(4) var<uniform> params: Params;
@group(1) @binding(5) var trodden: texture_2d<f32>;

// What a point of a blade is drawn with.
struct Blade {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) world_position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) color: vec3<f32>,
    // How far up the blade it is, how far across it from -1 to 1, whether it has dew, and how far
    // it has gone into the colour of the ground.
    @location(3) info: vec4<f32>,
    // How little shade there is at its foot, 0 to 1.
    @location(4) open: f32,
};

fn roll(n: u32) -> f32 {
    var h = n * 747796405u + 2891336453u;
    h = ((h >> ((h >> 28u) + 4u)) ^ h) * 277803737u;
    h = (h >> 22u) ^ h;
    return f32(h) / 4294967295.0;
}

// The map goes round on itself.
fn sample_height(at: vec2<i32>) -> f32 {
    let side = i32(params.map.y);
    return textureLoad(heights, ((at % side) + side) % side, 0).r;
}

fn ground_height(p: vec2<f32>) -> f32 {
    let g = p / params.map.x;
    let cell = vec2<i32>(floor(g));
    let f = g - floor(g);
    let a = sample_height(cell);
    let b = sample_height(cell + vec2<i32>(1, 0));
    let c = sample_height(cell + vec2<i32>(0, 1));
    let d = sample_height(cell + vec2<i32>(1, 1));
    return mix(mix(a, b, f.x), mix(c, d, f.x), f.y);
}

// A corner of a blade, and all that does not change as it moves.
struct Corner {
    there: bool,
    root: vec2<f32>,
    // How high the ground is there.
    high: f32,
    r1: f32,
    r2: f32,
    r3: f32,
    outward: vec2<f32>,
    facing: vec2<f32>,
    // How far up it is, and which side of the blade.
    t: f32,
    side: f32,
    tall: f32,
    wide: f32,
    droop: f32,
    spread: f32,
    // Which way it has been pressed down, and as long as that is far.
    pressed: vec2<f32>,
    // How thick it grows there, how dry, how tall, how lush.
    grows: vec4<f32>,
    away: f32,
    stalk: bool,
    flower: bool,
    dead: bool,
    dew: bool,
};

fn corner_of(corner: u32, instance: u32) -> Corner {
    var out: Corner;
    out.there = false;
    let to_patch = u32(params.map.z);
    let place = patches[instance / to_patch];
    let blade = instance % to_patch;
    let seed = place.seed + blade * 131u;
    let r1 = roll(seed);
    let r2 = roll(seed + 1u);
    let r3 = roll(seed + 2u);
    let r4 = roll(seed + 3u);
    // In tufts, splayed out from their middles.
    let tuft = place.seed + (blade / 9u) * 97u + 50000u;
    let middle = place.corner + vec2<f32>(roll(tuft), roll(tuft + 1u)) * PATCH;
    let around = r1 * 2.0 * PI;
    let outward = vec2<f32>(cos(around), sin(around));
    let spread = sqrt(r2) * 0.11;
    let root = middle + outward * spread;

    // Samples lie at the corners of the map's texels, so half of one further on.
    let grows = textureSampleLevel(cover, map_sampler, (root / params.map.x + 0.5) / params.map.y, 0.0);
    let high = ground_height(root);
    let away = distance(vec3<f32>(root.x, high, root.y), view.camera_position.xyz);
    let left = 1.0 - smoothstep(params.reach.x, params.reach.y, away);
    if r3 >= grows.r || left <= 0.0 {
        return out;
    }
    let kind = roll(seed + 4u);
    // Seed heads on long stalks, dead blades, small flowers, where it is tall enough for them.
    let wild = grows.b > 0.12;
    out.stalk = kind < 0.05 && wild;
    out.flower = kind > 0.988 && wild;
    out.dead = kind > 0.9 && !out.flower && (wild || kind > 0.97);

    let coming = 1.0 - saturate((f32(blade) - place.last.x) / max(place.last.y - place.last.x, 1.0));
    out.tall = mix(0.3, 1.0, r4 * r4) * params.wind.z * mix(0.12, 1.0, grows.b) * left * place.risen * coming;
    var wide = mix(0.0035, 0.0085, roll(seed + 5u)) * place.wide;
    if out.stalk {
        out.tall *= 1.35;
        wide *= 0.55;
    }
    // How many corners a blade has goes by how many blades its patch draws: see blade.rs.
    let step = min(corner / 2u, 4u);
    let fine = array<f32, 5>(0.0, 0.3, 0.6, 0.84, 1.0);
    let plain = array<f32, 5>(0.0, 0.55, 1.0, 1.0, 1.0);
    let single = array<f32, 5>(0.0, 1.0, 1.0, 1.0, 1.0);
    // Heads are at the very end.
    let seeds = array<f32, 5>(0.0, 0.45, 0.8, 0.91, 1.0);
    let petals = array<f32, 5>(0.0, 0.5, 0.93, 0.965, 1.0);
    let last = select(select(2u, 4u, place.part > 0.14), 8u, place.part > 0.7);
    var t = select(select(single[step], plain[step], place.part > 0.14), fine[step], place.part > 0.7);
    var w = wide * (1.0 - pow(t, 1.8) * 0.9);
    if place.part > 0.7 && (out.stalk || out.flower) {
        t = select(seeds[step], petals[step], out.flower);
        w = wide * (1.0 - t * 0.55);
        if step == 3u {
            w = select(wide * 2.4, max(wide * 1.8, 0.014 * place.wide), out.flower);
        }
    }
    // One right before the eye would fill the picture.
    w *= mix(0.25, 1.0, smoothstep(0.2, 1.1, away));
    if corner == last {
        w = 0.0;
    }

    let turned = around + (roll(seed + 6u) - 0.5) * 2.4;
    out.facing = vec2<f32>(cos(turned), sin(turned));
    out.there = true;
    out.root = root;
    out.high = high;
    out.r1 = r1;
    out.r2 = r2;
    out.r3 = r3;
    out.outward = outward;
    out.t = t;
    out.side = select(-1.0, 1.0, corner % 2u == 1u);
    out.wide = w;
    out.droop = select(0.25 + r3 * 0.55, 1.5, out.dead) * select(1.0, 0.35, out.stalk);
    out.spread = spread;
    out.grows = grows;
    out.away = away;
    out.dew = roll(seed + 7u) > 0.35;
    // Not one blade as flat as the next.
    out.pressed = pressed_at(root) * (0.75 + 0.25 * r2);
    return out;
}

// Which way grass has been pressed down at a place, and as long as that is far.
fn pressed_at(p: vec2<f32>) -> vec2<f32> {
    let aside = abs(p - params.trodden.xy);
    if params.wind.w == 0.0 || max(aside.x, aside.y) > params.trodden.z - 0.2 {
        return vec2<f32>(0.0);
    }
    return textureSampleLevel(trodden, map_sampler, p / params.trodden.w, 0.0).xy;
}

fn flatness(pressed: vec2<f32>) -> f32 {
    return smoothstep(0.08, 0.8, length(pressed));
}

struct Stands {
    at: vec3<f32>,
    // How it bends at its top, for which way it faces.
    bend: vec3<f32>,
};

// Where a corner is at a time.
fn stands(c: Corner, now: f32) -> Stands {
    let flat = flatness(c.pressed);
    let along = dot(c.root, normalize(params.wind.xy + 1e-5));
    let gust = 0.5 + 0.5 * sin(along * 0.33 - now * 1.5 + sin(c.root.x * 0.21 + now * 0.3) + 1.3 * sin(c.root.y * 0.13 - now * 0.17));
    let blows = saturate(length(params.wind.xy) * 4.0);
    let wind = vec3<f32>(params.wind.x, 0.0, params.wind.y) * (0.35 + 1.1 * gust);
    let shiver = vec3<f32>(c.facing.x, 0.0, c.facing.y) * sin(now * (3.0 + c.r2 * 4.0) + c.r1 * 40.0) * 0.05 * (0.3 + gust) * blows;
    let bend = vec3<f32>(c.outward.x, 0.0, c.outward.y) * c.droop * 0.7 + vec3<f32>(c.facing.x, 0.0, c.facing.y) * c.droop * 0.5 + wind + shiver;
    let across = vec3<f32>(c.facing.y, 0.0, -c.facing.x);
    let offset = bend * pow(c.t, 1.7) * c.tall;
    var up = vec3<f32>(0.0, c.t * c.tall - dot(offset, offset) / max(c.tall, 0.01) * 0.42, 0.0) + offset;
    var leans = bend;
    if flat > 0.0 {
        // Laid over the way it was pressed, from low down, and a little every other way.
        let way = c.pressed / max(length(c.pressed), 1e-4) + c.outward * 0.35;
        let lies = vec3<f32>(way.x * c.t, 0.09 + 0.16 * c.r1 * c.t, way.y * c.t) * c.tall * 0.95 * smoothstep(0.0, 0.25, c.t);
        up = mix(up, lies, flat);
        leans = mix(bend, vec3<f32>(way.x, 0.0, way.y) * 1.6, flat);
    }
    var out: Stands;
    out.at = vec3<f32>(c.root.x, c.high - 0.012, c.root.y) + up + across * c.side * c.wide * 0.5;
    out.bend = leans;
    return out;
}

// How deep the shade is among it, 0 to 1: more the taller it is.
fn deep_at(grows: vec4<f32>) -> f32 {
    return smoothstep(0.06, 0.4, params.wind.z * mix(0.12, 1.0, grows.b));
}

// How far what is at a place, so far off, has gone into the colour of the ground, 0 to 1. Sooner
// from high up, where one looks down on all of it at once and would see a round darker patch.
fn into_ground(away: f32, high: f32) -> f32 {
    let over = max(view.camera_position.y - high - 3.0, 0.0);
    let part = saturate((away + over * 1.6 - 5.0) / max(params.reach.y * 0.62 - 5.0, 1.0));
    return part * part * (3.0 - 2.0 * part) * 0.96 * params.ground.w;
}

fn none() -> Blade {
    var out: Blade;
    out.clip_position = vec4<f32>(0.0, 0.0, -1.0, 1.0);
    return out;
}

@vertex
fn vs_main(@builtin(vertex_index) corner: u32, @builtin(instance_index) instance: u32) -> Blade {
    let c = corner_of(corner, instance);
    if !c.there {
        return none();
    }
    let stands = stands(c, params.reach.z);

    // Blades are folded along the middle, and shade together with their tuft.
    let across = vec3<f32>(c.facing.y, 0.0, -c.facing.x);
    let up = normalize(vec3<f32>(0.0, 1.0, 0.0) + stands.bend * 1.7 * pow(max(c.t, 0.02), 0.7));
    let flat_normal = normalize(cross(across, up));
    let mass = normalize(vec3<f32>(c.outward.x * c.spread * 6.0, 1.0, c.outward.y * c.spread * 6.0));
    var n = normalize(mix(normalize(flat_normal + across * c.side * 0.45), mass, 0.45));

    let dry = saturate(c.grows.g + params.map.w + (c.r2 - 0.5) * 0.45);
    let green = params.green.rgb * mix(vec3<f32>(0.75, 0.85, 0.7), vec3<f32>(1.35, 1.12, 1.1), c.r1);
    let straw = params.straw.rgb * mix(0.75, 1.15, c.r2);
    var color = mix(mix(green * 0.55, straw * 0.5, dry), mix(green * 1.45, straw * 1.1, dry), c.t);
    color *= 0.65 + 0.7 * c.grows.a;
    if c.dead || c.stalk {
        color = straw * (0.5 + 0.55 * c.t);
    }
    if c.flower && c.t > 0.94 {
        color = select(vec3<f32>(0.62, 0.6, 0.55), select(vec3<f32>(0.6, 0.42, 0.02), vec3<f32>(0.24, 0.12, 0.45), c.r2 > 0.8), c.r1 > 0.5);
    }
    // Far off there is no telling blades from the ground they grow from.
    let far = into_ground(c.away, c.high);
    color = mix(color, params.ground.rgb * (0.85 + 0.3 * c.t), far);
    n = normalize(mix(n, vec3<f32>(0.0, 1.0, 0.0), far * 0.9));

    var out: Blade;
    out.clip_position = view.view_proj * vec4<f32>(stands.at, 1.0);
    out.world_position = stands.at;
    out.normal = n;
    out.color = color;
    // What lies flat has the sky all over it, and its paler backs up; and there is little shade in
    // short grass.
    let flat = flatness(c.pressed);
    out.color *= 1.0 + 0.2 * flat;
    out.open = max(flat * 0.6, 0.75 * (1.0 - deep_at(c.grows)));
    out.info = vec4<f32>(c.t, c.side, select(0.0, 1.0, c.dew), far);
    return out;
}

@fragment
fn fs_main(in: Blade, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    if passage_hides(0.0, in.world_position) {
        discard;
    }
    var n = normalize(in.normal);
    if !front {
        n = normalize(vec3<f32>(-n.x, n.y, -n.z));
    }
    let far = in.info.w;
    // How far out of the shade it is: all of it is where there is little.
    let lit = mix(in.info.x, 1.0, in.open);
    let shut = mix(mix(0.28, 1.0, smoothstep(0.0, 0.85, lit)), 1.0, far);
    var s = default_surface(in.color, n);
    s.roughness = 0.58;
    s.occlusion = shut;
    s.translucency = 0.75 * (1.0 - far);
    s.cheap = true;
#ifdef OWN_LOOK
    s = grass(s, in);
#endif
    var color = shade(s, in.world_position) * mix(0.55, 1.0, shut);
    // Dew: beads that catch the low sun as one looks toward it.
    let near = 1.0 - smoothstep(3.0, 14.0, distance(view.camera_position.xyz, in.world_position));
    if near > 0.0 {
        let v = normalize(view.camera_position.xyz - in.world_position);
        let bead = hash31(floor(in.world_position * 220.0));
        let into = pow(saturate(dot(-v, view.sun_direction.xyz)), 3.0);
        color += view.sun_color.rgb * step(0.985, bead) * in.info.z * into * 1.6 * smoothstep(0.3, 0.9, lit) * near;
    }
    return vec4<f32>(apply_haze(color, in.world_position), 1.0);
}

// ---- What lies between the blades: last year's, moss, and shade. It hides whatever grass grows
// on near by, where one looks down into it.

struct Thatch {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) world_position: vec3<f32>,
    @location(1) normal: vec3<f32>,
};

@vertex
fn vs_thatch(@builtin(vertex_index) index: u32, @builtin(instance_index) instance: u32) -> Thatch {
    // Eight squares by eight to a patch, their corners where the map has its samples.
    let square = index / 6u;
    let k = index % 6u;
    let corner = vec2<i32>(vec2<u32>(square % 8u + select(0u, 1u, k == 1u || k == 4u || k == 5u), square / 8u + select(0u, 1u, k == 2u || k == 3u || k == 5u)));
    let place = patches[instance];
    let at = vec2<i32>(round(place.corner / params.map.x)) + corner;
    let high = sample_height(at);
    // Never so high that it hides short grass.
    let grows = textureSampleLevel(cover, map_sampler, (vec2<f32>(at) + 0.5) / params.map.y, 0.0);
    let deep = min(params.wind.z * mix(0.12, 1.0, grows.b) * 0.06, 0.02) * place.risen;
    var out: Thatch;
    out.world_position = vec3<f32>(f32(at.x) * params.map.x, high + deep, f32(at.y) * params.map.x);
    out.normal = normalize(vec3<f32>(sample_height(at - vec2<i32>(1, 0)) - sample_height(at + vec2<i32>(1, 0)), 2.0 * params.map.x, sample_height(at - vec2<i32>(0, 1)) - sample_height(at + vec2<i32>(0, 1))));
    // Toward the eye by as much as the ground may bulge between samples.
    let toward = view.camera_position.xyz - out.world_position;
    out.clip_position = view.view_proj * vec4<f32>(out.world_position + toward * min((0.006 + deep) / max(length(toward), 0.1), 0.2), 1.0);
    if place.risen < 0.5 {
        out.clip_position = vec4<f32>(0.0, 0.0, -1.0, 1.0);
    }
    return out;
}

@fragment
fn fs_thatch(in: Thatch) -> @location(0) vec4<f32> {
    if passage_hides(0.0, in.world_position) {
        discard;
    }
    let p = in.world_position;
    let grows = textureSampleLevel(cover, map_sampler, (p.xz / params.map.x + 0.5) / params.map.y, 0.0);
    let away = distance(p, view.camera_position.xyz);
    let clumps = noise3d(vec3<f32>(p.x * 4.5, 3.0, p.z * 4.5)) * 0.65 + noise3d(vec3<f32>(p.x * 17.0, 9.0, p.z * 17.0)) * 0.35;
    // It ends raggedly, where the grass thins out and with the distance.
    let there = saturate(grows.r * 2.0 - 0.1) * params.thatch.x * (1.0 - smoothstep(params.thatch.y * 0.55, params.thatch.y, away));
    let ragged = clumps * 0.62 + noise3d(vec3<f32>(p.x * 61.0, 5.0, p.z * 61.0)) * 0.3;
    if ragged + 0.05 > there {
        discard;
    }
    let dry = saturate(grows.g + params.map.w + (clumps - 0.5) * 0.5);
    // Blades lying every way: streaks of it, turned from clump to clump, and where it was trodden
    // the way that went. One clump has one turn, as one that changed from point to point would
    // bend the streaks into swirls.
    let pressed = pressed_at(p.xz);
    let flat = flatness(pressed);
    let clump = floor(p.xz * 6.0 + vec2<f32>(noise3d(vec3<f32>(p.x * 11.0, 0.0, p.z * 11.0)), noise3d(vec3<f32>(p.x * 11.0, 7.0, p.z * 11.0))) * 1.8);
    var turn = floor(hash31(vec3<f32>(clump.x, 3.0, clump.y)) * 16.0) / 16.0 * 2.0 * PI;
    if flat > 0.35 {
        turn = round(atan2(pressed.y, pressed.x) * 16.0 / (2.0 * PI)) / 16.0 * 2.0 * PI;
    }
    let own = p.xz - floor(p.xz / 8.0) * 8.0;
    let q = vec2<f32>(cos(turn) * own.x + sin(turn) * own.y, cos(turn) * own.y - sin(turn) * own.x);
    let near = 1.0 - smoothstep(1.5, 8.0, away);
    let streaks = mix(0.5, noise3d(vec3<f32>(q.x * mix(26.0, 11.0, deep_at(grows)), turn, q.y * mix(330.0, 150.0, deep_at(grows)))), near);
    let grain = mix(0.5, noise3d(vec3<f32>(p.x * 90.0, 2.0, p.z * 90.0)), 1.0 - smoothstep(3.0, 14.0, away));
    var color = mix(params.green.rgb * 0.62, params.straw.rgb * 0.5, saturate(dry + 0.08)) * (0.65 + 0.7 * grows.a);
    // Tall grass is deep, and so in its own shade; short grass is as light as what stands on it.
    let deep = deep_at(grows) * (1.0 - flat * 0.6);
    color *= mix(0.86 + 0.28 * clumps, 0.45 + 0.75 * clumps, deep) * (0.55 + 0.6 * streaks + 0.3 * grain) * mix(1.35, 1.0, deep);
    // Its edge goes into what lies beyond it.
    let far = max(into_ground(away, p.y), (1.0 - smoothstep(0.0, 0.3, there - ragged)) * 0.5 * params.ground.w);
    color = mix(color, params.ground.rgb * (0.78 + 0.44 * clumps), far);
    var s = default_surface(color, normalize(in.normal));
    s.roughness = 0.9;
    let open = max(far, 1.0 - deep);
    s.occlusion = mix(0.6, 1.0, open);
    s.cheap = true;
    // Much of the sun is stopped by what stands over it.
    return vec4<f32>(apply_haze(shade(s, p) * mix(0.75, 1.0, open), p), 1.0);
}

// ---- How far each blade has come since the last frame, for the blend over time.

struct Moves {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) now: vec4<f32>,
    @location(1) before: vec4<f32>,
    @location(2) world_position: vec3<f32>,
};

@vertex
fn vs_motion(@builtin(vertex_index) corner: u32, @builtin(instance_index) instance: u32) -> Moves {
    var out: Moves;
    let c = corner_of(corner, instance);
    if !c.there {
        out.clip_position = vec4<f32>(0.0, 0.0, -1.0, 1.0);
        return out;
    }
    let now = vec4<f32>(stands(c, params.reach.z).at, 1.0);
    out.clip_position = view.view_proj * now;
    out.now = params.now * now;
    out.before = params.before * vec4<f32>(stands(c, params.reach.w).at, 1.0);
    out.world_position = now.xyz;
    return out;
}

@fragment
fn fs_motion(in: Moves) -> @location(0) vec4<f32> {
    if passage_hides(0.0, in.world_position) {
        discard;
    }
    // In the units the picture is sampled in: across is 0 to 1, and down is positive.
    let moved = (in.now.xy / in.now.w - in.before.xy / in.before.w) * vec2<f32>(0.5, -0.5);
    return vec4<f32>(moved, 0.0, 1.0);
}
