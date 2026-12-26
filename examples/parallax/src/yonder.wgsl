// What is beyond the lookout's glass on a voyage. The mesh lies close round the glass: what is
// seen is found along the line from the eye through it, so that it is far away however one
// moves. The material's emissive is the way the window faces, and its green how much there is of
// this: it comes and goes as the mist at the door does, and where there is none of it the
// outside is seen. `flow.x` says which world is below, as in `globe.wgsl`, and `flow.y` how fully
// the ship is under way.
fn rough(p: vec3<f32>) -> f32 {
    return noise3d(p) * 0.5 + noise3d(p * 2.03 + 7.1) * 0.25 + noise3d(p * 4.1 + 3.3) * 0.13 + noise3d(p * 8.3 + 1.7) * 0.07 + noise3d(p * 16.9 + 5.7) * 0.05;
}

fn specks(d: vec3<f32>, size: f32, few: f32) -> f32 {
    let q = d * size;
    let cell = floor(q);
    let h = hash31(cell + 3.7);
    if h < few {
        return 0.0;
    }
    let at = cell + 0.25 + 0.5 * vec3<f32>(hash31(cell + 11.0), hash31(cell + 23.0), hash31(cell + 31.0));
    let off = q - at;
    // As wide as a point of the picture at least, and dimmer for it.
    let wide = max(0.028, length(fwidth(q)) * 0.6);
    return exp(-dot(off, off) / (wide * wide)) * pow((h - few) / (1.0 - few), 3.0) * (0.035 / wide);
}

struct Land {
    color: vec3<f32>,
    shine: f32,
    cloud: f32,
};

fn land_of(kind: i32, p: vec3<f32>, tint: vec3<f32>) -> Land {
    let big = rough(p * 2.6 + f32(kind) * 11.0);
    let fine = rough(p * 9.0 + f32(kind) * 5.0);
    let finest = rough(p * 34.0 + 2.0);
    var low = vec3<f32>(0.2, 0.17, 0.2);
    var high = vec3<f32>(0.4, 0.33, 0.28);
    var seas = 0.0;
    var clouds = 0.4;
    var caps = 2.0;
    switch kind {
        case 1: { low = vec3<f32>(0.008, 0.03, 0.075); high = vec3<f32>(0.075, 0.11, 0.035); seas = 1.0; clouds = 0.9; caps = 0.9; }
        case 2: { low = vec3<f32>(0.55, 0.45, 0.38); high = vec3<f32>(0.3, 0.17, 0.12); clouds = 0.0; }
        case 3: { low = vec3<f32>(0.012, 0.065, 0.08); high = vec3<f32>(0.18, 0.1, 0.06); seas = 1.0; clouds = 0.6; }
        case 4: { low = vec3<f32>(0.46, 0.22, 0.1); high = vec3<f32>(0.26, 0.09, 0.045); clouds = 0.15; }
        case 5: { low = vec3<f32>(0.26, 0.45, 0.56); high = vec3<f32>(0.72, 0.79, 0.83); clouds = 0.3; }
        case 6: { low = vec3<f32>(0.014, 0.05, 0.068); high = vec3<f32>(0.045, 0.042, 0.043); seas = 1.0; clouds = 0.75; caps = 0.82; }
        default: {}
    }
    var made: Land;
    let shore = smoothstep(0.5, 0.507, big + (fine - 0.5) * 0.24 + (finest - 0.5) * 0.05);
    let relief = smoothstep(0.38, 0.66, big + (fine - 0.5) * 0.4);
    let dry = mix(high, high * vec3<f32>(1.9, 1.6, 1.35), smoothstep(0.5, 0.7, fine)) * (0.55 + 0.9 * finest);
    let shallow = mix(low, low * vec3<f32>(1.5, 3.2, 2.6), smoothstep(0.44, 0.5, big + (fine - 0.5) * 0.24));
    let bare = mix(low, high, relief) * (0.6 + 0.8 * finest);
    let ice = smoothstep(caps, caps + 0.03, abs(p.y) + (fine - 0.5) * 0.14);
    made.color = mix(mix(bare, mix(shallow, dry, shore), seas), vec3<f32>(0.8, 0.84, 0.88), ice);
    made.shine = seas * (1.0 - shore) * (1.0 - ice);
    // Weather, drawn out along the turning and curled where fronts meet.
    let curl = vec3<f32>(rough(p * 3.0 + 40.0), rough(p * 3.0 + 60.0), rough(p * 3.0 + 80.0)) - 0.5;
    let q = p * vec3<f32>(3.2, 6.4, 3.2) + curl * 2.6 + vec3<f32>(time() * 0.006, 0.0, 0.0);
    let bank = rough(q) + (rough(q * 4.7) - 0.5) * 0.34;
    made.cloud = smoothstep(0.66 - clouds * 0.18, 0.84 - clouds * 0.12, bank) * step(0.01, clouds);
    return made;
}

fn surface(s: Surface, in: VertexOutput) -> Surface {
    var out = s;
    let eye = view.camera_position.xyz;
    let d = normalize(in.world_position - eye);
    let way = normalize(vec3<f32>(in.emissive.r, 0.0, in.emissive.b));
    let much = in.emissive.g;
    let mist = noise3d(d * 2.6 + vec3<f32>(0.0, time() * 0.35, 0.0)) * 0.6 + noise3d(d * 8.3 + time() * 0.6) * 0.3 + hash31(floor(vec3<f32>(in.clip_position.xy, 1.0))) * 0.1;
    if mist > much * 1.15 {
        discard;
    }
    let side = cross(vec3<f32>(0.0, 1.0, 0.0), way);
    let under_way = in.more.w;
    let kind = i32(in.more.z + 0.5);
    let sun = normalize(way * 0.28 + side * 0.93 + vec3<f32>(0.0, 0.34, 0.0));

    // Stars, and the pale river of them.
    let river = exp(-pow(dot(d, normalize(vec3<f32>(0.45, 0.78, -0.3))) * 3.2, 2.0));
    let dust = rough(d * 5.0 + 9.0);
    var light = vec3<f32>(0.0012, 0.0016, 0.003) + river * (0.4 + dust) * smoothstep(0.32, 0.62, dust) * vec3<f32>(0.05, 0.052, 0.07);
    let warm = mix(vec3<f32>(0.75, 0.88, 1.25), vec3<f32>(1.3, 0.95, 0.68), hash31(floor(d * 60.0)));
    light += (specks(d, 34.0, 0.72) * 9.0 + specks(d, 71.0, 0.6) * 4.0 * (0.5 + river)) * warm;
    let glare = saturate(dot(d, sun));
    light += vec3<f32>(1.0, 0.93, 0.82) * (pow(glare, 700.0) * 60.0 + pow(glare, 24.0) * 0.12);

    // The world: far below, its edge across the window.
    let far = 60.0;
    let radius = 46.0;
    let middle = in.world_position * 0.0 + eye * 0.35 + way * far * 0.86 - vec3<f32>(0.0, 38.0, 0.0) - side * 12.0;
    let to = middle - eye;
    let along = dot(to, d);
    let miss = sqrt(max(dot(to, to) - along * along, 0.0));
    var air = vec3<f32>(0.32, 0.55, 1.0);
    switch kind {
        case 0: { air = vec3<f32>(0.6, 0.5, 0.8); }
        case 2: { air = vec3<f32>(0.9, 0.42, 0.22); }
        case 4: { air = vec3<f32>(0.95, 0.6, 0.36); }
        default: {}
    }
    if along > 0.0 && miss < radius {
        let near = along - sqrt(radius * radius - miss * miss);
        let n = normalize(d * near - to);
        // It turns under the window.
        let turn = time() * 0.0045 + f32(kind);
        let p = vec3<f32>(n.x * cos(turn) + n.z * sin(turn), n.y, n.z * cos(turn) - n.x * sin(turn));
        let land = land_of(kind, p, air);
        let day = dot(n, sun);
        let lit = smoothstep(-0.06, 0.22, day) * max(day, 0.0) + 0.03 * smoothstep(-0.2, 0.05, day);
        let edge = 1.0 - saturate(dot(n, -d));
        let red = mix(vec3<f32>(1.0, 0.45, 0.2), vec3<f32>(1.0), smoothstep(0.0, 0.32, day));
        var ground = land.color * (1.0 - land.cloud * 0.75);
        let glint = pow(saturate(dot(reflect(d, n), sun)), 90.0) * land.shine * (1.0 - land.cloud);
        ground = mix(ground, vec3<f32>(0.82), land.cloud);
        light = (ground * lit * 2.7 + glint * vec3<f32>(5.0, 4.4, 3.6)) * red;
        light = mix(light, air * lit * 1.9 * red, saturate(pow(edge, 2.6) * 0.9 + 0.06));
    } else if along > 0.0 {
        // Its air, seen edge on.
        let over = (miss - radius) / radius;
        let n = normalize(d * along - to);
        light += air * exp(-over * 95.0) * 1.7 * smoothstep(-0.25, 0.3, dot(n, sun)) + vec3<f32>(1.0, 0.5, 0.25) * exp(-over * 190.0) * 0.5 * smoothstep(-0.2, 0.0, dot(n, sun)) * smoothstep(0.3, 0.0, dot(n, sun));
    }

    // Under way all of it is drawn out into threads.
    if under_way > 0.002 {
        let flat = vec2<f32>(dot(d, side), d.y - 0.1);
        let a = atan2(flat.y, flat.x) / (2.0 * PI);
        let r = length(flat) + 0.03;
        var threads = vec3<f32>(0.0);
        for (var i = 0; i < 4; i++) {
            let k = f32(i);
            let lanes = 70.0 + 53.0 * k;
            let lane = floor(a * lanes);
            let own = hash31(vec3<f32>(lane, k * 9.0, 2.0));
            let across = abs(fract(a * lanes) - 0.5) * 2.0;
            let run = fract(0.06 / r + time() * (0.15 + 0.35 * own) + own * 7.0);
            threads += mix(vec3<f32>(0.3, 0.6, 1.2), vec3<f32>(1.3, 0.85, 0.5), own) * exp(-across * across * 7.0) * smoothstep(0.4, 1.0, run) * smoothstep(1.0, 0.96, run) * smoothstep(0.3, 1.0, own) * smoothstep(0.02, 0.35, r);
        }
        light = mix(light, threads * 3.0 + vec3<f32>(0.01, 0.016, 0.03), smoothstep(0.0, 0.5, under_way));
    }
    out.albedo = vec3<f32>(0.0);
    out.roughness = 1.0;
    out.metallic = 0.0;
    // The hall's eye is set for lamps.
    // Bright where it is only just there.
    out.emissive = light * 0.9 + vec3<f32>(0.5, 0.75, 1.1) * (1.0 - smoothstep(0.0, 0.12, much * 1.15 - mist)) * 0.5;
    return out;
}
