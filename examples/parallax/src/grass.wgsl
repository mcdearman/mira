// Grass: see grass.rs. Put after the engine's lighting. An instance is one blade, a strip of
// nine vertices; its number says which patch it is in and which of the patch's it is.

struct Params {
    grid: vec4<f32>,
    extent: vec4<f32>,
    // xy: the wind, z: how tall the tallest is
    wind: vec4<f32>,
    green: vec4<f32>,
    dry: vec4<f32>,
};

@group(1) @binding(0) var heights: texture_2d<f32>;
@group(1) @binding(1) var cover: texture_2d<f32>;
@group(1) @binding(2) var cover_sampler: sampler;
@group(1) @binding(3) var<storage, read> patches: array<vec4<f32>>;
@group(1) @binding(4) var<uniform> params: Params;

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) world_position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) color: vec3<f32>,
    // x: how far up the blade, y: how far across it, z: dew
    @location(3) info: vec3<f32>,
};

fn roll(n: u32) -> f32 {
    var h = n * 747796405u + 2891336453u;
    h = ((h >> ((h >> 28u) + 4u)) ^ h) * 277803737u;
    h = (h >> 22u) ^ h;
    return f32(h) / 4294967295.0;
}

fn ground_height(p: vec2<f32>) -> f32 {
    let g = (p - params.extent.xy) / params.grid.z;
    let cell = clamp(vec2<i32>(floor(g)), vec2<i32>(0), vec2<i32>(i32(params.grid.w) - 2));
    let f = clamp(g - vec2<f32>(cell), vec2<f32>(0.0), vec2<f32>(1.0));
    let a = textureLoad(heights, cell, 0).r;
    let b = textureLoad(heights, cell + vec2<i32>(1, 0), 0).r;
    let c = textureLoad(heights, cell + vec2<i32>(0, 1), 0).r;
    let d = textureLoad(heights, cell + vec2<i32>(1, 1), 0).r;
    return mix(mix(a, b, f.x), mix(c, d, f.x), f.y);
}

fn none() -> VertexOutput {
    var out: VertexOutput;
    out.clip_position = vec4<f32>(0.0, 0.0, -1.0, 1.0);
    return out;
}

@vertex
fn vs_main(@builtin(vertex_index) corner: u32, @builtin(instance_index) instance: u32) -> VertexOutput {
    let to_patch = u32(params.grid.y);
    let place = patches[instance / to_patch];
    let blade = instance % to_patch;
    let which = vec2<i32>(round((place.xy + vec2<f32>(params.green.w, params.dry.w)) / params.grid.x));
    let own = bitcast<u32>(which.x) * 104729u + bitcast<u32>(which.y) * 7919u;
    let seed = own + blade * 131u;
    let r1 = roll(seed);
    let r2 = roll(seed + 1u);
    let r3 = roll(seed + 2u);
    let r4 = roll(seed + 3u);
    // In tufts, splayed out from their middles.
    let tuft = own + (blade / 9u) * 97u + 50000u;
    let middle = place.xy + vec2<f32>(roll(tuft), roll(tuft + 1u)) * params.grid.x;
    let around = r1 * 2.0 * PI;
    let spread = sqrt(r2) * 0.11;
    let root = middle + vec2<f32>(cos(around), sin(around)) * spread;

    let uv = (root - params.extent.xy) / (params.grid.z * (params.grid.w - 1.0));
    let grows = textureSampleLevel(cover, cover_sampler, uv, 0.0);
    let away = distance(vec3<f32>(root.x, ground_height(root), root.y), view.camera_position.xyz);
    let there = 1.0 - smoothstep(params.extent.z, params.extent.w, away);
    if r3 > grows.r || there <= 0.0 {
        return none();
    }
    let kind = roll(seed + 4u);
    // Seed heads on long stalks, dead blades, small flowers.
    let stalk = kind < 0.05;
    let flower = kind > 0.988;
    let dead = kind > 0.9 && !flower;

    var tall = mix(0.3, 1.0, r4 * r4) * params.wind.z * mix(0.12, 1.0, grows.b) * there;
    var wide = mix(0.0035, 0.0085, roll(seed + 5u)) * place.w;
    if stalk {
        tall *= 1.35;
        wide *= 0.55;
    }
    // How many corners a blade has goes by how many blades its patch draws: see grass.rs.
    let step = min(corner / 2u, 4u);
    let fine = array<f32, 5>(0.0, 0.3, 0.6, 0.84, 1.0);
    let plain = array<f32, 5>(0.0, 0.55, 1.0, 1.0, 1.0);
    let single = array<f32, 5>(0.0, 1.0, 1.0, 1.0, 1.0);
    let last = select(select(2u, 4u, place.z > 0.14), 8u, place.z > 0.5);
    let t = select(select(single[step], plain[step], place.z > 0.14), fine[step], place.z > 0.5);
    let side = select(-1.0, 1.0, corner % 2u == 1u);
    var w = wide * (1.0 - pow(t, 1.8) * 0.9);
    if stalk && t > 0.7 {
        w = wide * 3.2 * (1.0 - abs(t - 0.88) * 5.0);
    }
    if flower && t > 0.8 {
        w = max(wide * 1.5, 0.009 * place.w);
    }
    if corner == last {
        w = 0.0;
    }

    let outward = vec2<f32>(cos(around), sin(around));
    let turned = around + (roll(seed + 6u) - 0.5) * 2.4;
    let facing = vec2<f32>(cos(turned), sin(turned));
    let across = vec3<f32>(facing.y, 0.0, -facing.x);
    let now = time();
    let along = dot(root, normalize(params.wind.xy + 1e-5));
    let gust = 0.5 + 0.5 * sin(along * 0.33 - now * 1.5 + sin(root.x * 0.21 + now * 0.3) + 1.3 * sin(root.y * 0.13 - now * 0.17));
    let wind = vec3<f32>(params.wind.x, 0.0, params.wind.y) * (0.35 + 1.1 * gust);
    let shiver = vec3<f32>(facing.x, 0.0, facing.y) * sin(now * (3.0 + r2 * 4.0) + r1 * 40.0) * 0.05 * (0.3 + gust);
    let droop = select(0.25 + r3 * 0.55, 1.5, dead) * select(1.0, 0.35, stalk);
    let bend = vec3<f32>(outward.x, 0.0, outward.y) * droop * 0.7 + vec3<f32>(facing.x, 0.0, facing.y) * droop * 0.5 + wind + shiver;
    let offset = bend * pow(t, 1.7) * tall;
    var p = vec3<f32>(root.x, ground_height(root) - 0.012, root.y) + vec3<f32>(0.0, t * tall, 0.0) + offset + across * side * w * 0.5;
    p.y -= dot(offset, offset) / max(tall, 0.01) * 0.42;

    // Blades are folded along the middle, and shade together with their tuft.
    let up = normalize(vec3<f32>(0.0, 1.0, 0.0) + bend * 1.7 * pow(max(t, 0.02), 0.7));
    let flat_normal = normalize(cross(across, up));
    let mass = normalize(vec3<f32>(outward.x * spread * 6.0, 1.0, outward.y * spread * 6.0));
    let n = normalize(mix(normalize(flat_normal + across * side * 0.45), mass, 0.45));

    let dry = saturate(grows.g + (r2 - 0.5) * 0.45);
    let green = params.green.rgb * mix(vec3<f32>(0.75, 0.85, 0.7), vec3<f32>(1.35, 1.12, 1.1), r1);
    let straw = params.dry.rgb * mix(0.75, 1.15, r2);
    var color = mix(mix(green * 0.55, straw * 0.5, dry), mix(green * 1.45, straw * 1.1, dry), t);
    let lush = grows.a;
    color *= 0.65 + 0.7 * lush;
    if dead || stalk {
        color = straw * (0.5 + 0.55 * t);
    }
    if flower && t > 0.8 {
        color = select(vec3<f32>(0.62, 0.6, 0.55), select(vec3<f32>(0.6, 0.42, 0.02), vec3<f32>(0.24, 0.12, 0.45), r2 > 0.8), r1 > 0.5);
    }
    var out: VertexOutput;
    out.clip_position = view.view_proj * vec4<f32>(p, 1.0);
    out.world_position = p;
    out.normal = n;
    out.color = color;
    out.info = vec3<f32>(t, side, select(0.0, 1.0, roll(seed + 7u) > 0.35));
    return out;
}

@fragment
fn fs_main(in: VertexOutput, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    if passage_hides(0.0, in.world_position) {
        discard;
    }
    var n = normalize(in.normal);
    if !front {
        n = normalize(vec3<f32>(-n.x, n.y, -n.z));
    }
    let shut = mix(0.28, 1.0, smoothstep(0.0, 0.85, in.info.x));
    var s = default_surface(in.color, n);
    s.roughness = 0.58;
    s.occlusion = shut;
    s.translucency = 0.75;
    s.cheap = true;
    var color = shade(s, in.world_position) * mix(0.55, 1.0, shut);
    // Dew: beads that catch the low sun as one looks toward it.
    let v = normalize(view.camera_position.xyz - in.world_position);
    let q = floor(in.world_position * 220.0);
    let bead = hash31(q);
    let into = pow(saturate(dot(-v, view.sun_direction.xyz)), 3.0);
    color += view.sun_color.rgb * step(0.985, bead) * in.info.z * into * 1.6 * smoothstep(0.3, 0.9, in.info.x) * (1.0 - smoothstep(3.0, 14.0, distance(view.camera_position.xyz, in.world_position)));
    return vec4<f32>(apply_haze(color, in.world_position), 1.0);
}
