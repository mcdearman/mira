// How the county's ground looks: roads, verges, ploughed soil, stubble, crops, all worked
// out from where each pixel is on the land. What lies where is `land.wgsl`'s; this paints it.
//
// Two rules keep it cheap and still. Noise is read from pictures, which the card smooths by
// itself far off. And every line and furrow is drawn as wide as the pixel that sees it, and
// fades to its own average before it is too fine to draw.
#import field::land

// In base_color_texture: broad noise, more of it, fine noise, speckle.
// In metallic_roughness_texture: the slopes of clods and stones, their height, cracks.

struct Paint {
    albedo: vec3<f32>,
    roughness: f32,
    // How the surface tilts, as metres up for each metre along X and Z.
    slope: vec2<f32>,
    // How open to the sky: less at the bottom of a furrow.
    open: f32,
};

// The pixel: where it is, how far that moves to the next pixel across and down, and how far
// it is from the eye.
struct Seen {
    at: vec2<f32>,
    dx: vec2<f32>,
    dy: vec2<f32>,
    away: f32,
};

fn mottle(p: Seen, tile: f32) -> vec4<f32> {
    return textureSampleGrad(base_color_texture, material_sampler, p.at / tile, p.dx / tile, p.dy / tile);
}

fn clods(p: Seen, tile: f32) -> vec4<f32> {
    return textureSampleGrad(metallic_roughness_texture, material_sampler, p.at / tile, p.dx / tile, p.dy / tile);
}

// A stripe `half` either side of nought, as much of it as a pixel `wide` metres wide sees.
fn stripe(x: f32, half: f32, wide: f32) -> f32 {
    let w = max(wide, 0.015);
    return clamp((half + w * 0.5 - abs(x)) / w, 0.0, min(1.0, 2.0 * half / w));
}

fn blend(a: Paint, b: Paint, t: f32) -> Paint {
    return Paint(mix(a.albedo, b.albedo, t), mix(a.roughness, b.roughness, t), mix(a.slope, b.slope, t), mix(a.open, b.open, t));
}

// Which way the rows run here, and where among them the pixel is. Round the edge of a field
// the machine turned, and worked along its side.
struct Rows {
    across: f32,
    along: f32,
    // The way across them, on the ground.
    way: vec2<f32>,
    // How wide a pixel is across them, in metres.
    wide: f32,
    headland: bool,
};

const HEADLAND: f32 = 19.0;

fn rows_at(p: Seen, s: Spot) -> Rows {
    var r: Rows;
    let near = min(s.sides.x, s.sides.y);
    r.headland = near < HEADLAND;
    if r.headland {
        let by_x = s.sides.x < s.sides.y;
        r.way = select(vec2<f32>(0.0, 1.0), vec2<f32>(1.0, 0.0), by_x);
        r.across = near;
        r.along = select(p.at.x, p.at.y, by_x);
    } else {
        r.way = vec2<f32>(-sin(s.rows), cos(s.rows));
        r.across = dot(p.at, r.way);
        r.along = dot(p.at, vec2<f32>(r.way.y, -r.way.x));
    }
    r.wide = abs(dot(r.way, p.dx)) + abs(dot(r.way, p.dy));
    return r;
}

// Noise drawn out along the rows, as machines leave it.
fn streaks(p: Seen, r: Rows, long: f32, across: f32) -> vec4<f32> {
    let along = vec2<f32>(r.way.y, -r.way.x);
    let scale = vec2<f32>(1.0 / long, 1.0 / across);
    return textureSampleGrad(
        base_color_texture, material_sampler, vec2<f32>(r.along, r.across) * scale,
        vec2<f32>(dot(along, p.dx), dot(r.way, p.dx)) * scale, vec2<f32>(dot(along, p.dy), dot(r.way, p.dy)) * scale,
    );
}

// Ridges and furrows `every` metres apart: how high (0 to 1), and how they tilt.
struct Ridge {
    high: f32,
    slope: vec2<f32>,
    // How plainly they are seen from here.
    plain: f32,
};

fn ridges(r: Rows, every: f32, tall: f32, wander: f32) -> Ridge {
    let plain = 1.0 - smoothstep(0.18, 0.55, r.wide / every);
    let turn = (r.across / every + wander) * TURN;
    return Ridge(0.5 + 0.5 * cos(turn) * plain, -sin(turn) * (TURN / every) * tall * 0.5 * plain * r.way, plain);
}

// The sprayer's wheel tracks: a pair to each pass, and which pass this is.
struct Trams {
    wheel: f32,
    // Just beside the wheel, where the soil was pushed up.
    beside: f32,
    pass_tone: f32,
};

fn tramlines(r: Rows, seed: u32, half: f32) -> Trams {
    let turned = f32(seed & 255u) / 255.0;
    let every = 18.0 + 6.0 * f32((seed >> 8u) & 255u) / 255.0;
    if r.headland {
        // One pass round the edge.
        let x = abs(r.across - 10.0) - 0.95;
        return Trams(stripe(x, half, r.wide), stripe(abs(x) - half - 0.09, 0.09, r.wide), 0.02);
    }
    let pass_at = r.across / every + turned;
    let n = floor(pass_at);
    let x = abs((pass_at - n - 0.5) * every) - 0.95;
    // Up one way and back the other, the soil lies differently.
    let tone = (chance(i32(n), i32(seed >> 16u), 951u) - 0.5) * 0.07 + select(-0.022, 0.022, (i32(n) & 1) == 0);
    return Trams(stripe(x, half, r.wide), stripe(abs(x) - half - 0.09, 0.09, r.wide), tone);
}

// ---- What the ground is made of ---------------------------------------------------------

fn soil(p: Seen, s: Spot, broad: vec4<f32>, mid: vec4<f32>) -> Paint {
    let r = rows_at(p, s);
    let t = tramlines(r, s.seed, 0.27);
    let streak = streaks(p, r, 170.0, 15.0);
    let drawn = streaks(p, r, 23.0, 2.6);

    // Drifts of lighter and darker soil, hundreds of metres long and tens, with the plough's
    // passes drawn through them.
    var tone = 1.0 + (broad.r - 0.5) * 0.56 + (broad.g - 0.5) * 0.3 + (mid.r - 0.5) * 0.18;
    tone += (streak.r - 0.5) * 0.2 + (drawn.g - 0.5) * 0.13 + t.pass_tone;
    var albedo = mix(vec3<f32>(0.335, 0.258, 0.186), vec3<f32>(0.585, 0.492, 0.385), saturate((tone - 0.62) * 1.35)) * (0.82 + 0.2 * tone);
    // A field has a colour of its own: greyer, or redder.
    let own = f32((s.seed >> 20u) & 255u) / 255.0 - 0.5;
    albedo *= vec3<f32>(1.0 + own * 0.09, 1.0, 1.0 - own * 0.12);

    // The ridges are broken: higher here and nearly gone there.
    let whole = saturate(0.25 + 1.3 * drawn.b);
    let big = ridges(r, 0.76, 0.062 * whole * (1.0 - t.wheel), (drawn.r - 0.5) * 0.36);
    let small = ridges(r, 0.19, 0.012 * (1.0 - t.wheel), (mid.g - 0.5) * 1.4);
    var slope = big.slope + small.slope;
    var open = mix(1.0, 0.72 + 0.28 * big.high, big.plain);
    albedo *= mix(1.0, 0.85 + 0.28 * big.high, big.plain * whole * (1.0 - t.wheel));
    if p.away < 110.0 {
        let near = 1.0 - smoothstep(60.0, 110.0, p.away);
        let lump = clods(p, 2.9);
        let crumb = clods(Seen(p.at.yx * vec2<f32>(1.0, -1.0) + 0.37, p.dx.yx * vec2<f32>(1.0, -1.0), p.dy.yx * vec2<f32>(1.0, -1.0), p.away), 1.07);
        let rough = near * (1.0 - 0.55 * t.wheel);
        slope += ((lump.xy - 0.5) * 1.3 + (crumb.yx - 0.5) * vec2<f32>(-0.8, 0.8)) * rough;
        let high = lump.z * 0.7 + crumb.z * 0.3;
        albedo *= mix(1.0, 0.6 + 0.86 * high, rough);
        open *= mix(1.0, 0.7 + 0.5 * high, rough);
    }
    // Pressed flat and pale by the wheels, with a darker lip of turned earth.
    // From far up they are what is seen of the rows, so they are let stand out there.
    let up = smoothstep(60.0, 220.0, p.away);
    albedo = mix(albedo, albedo * 0.35 + vec3<f32>(0.37, 0.305, 0.228) * (1.0 + 0.3 * up), t.wheel * mix(0.72, 1.0, up));
    albedo *= 1.0 - 0.16 * t.beside;
    // Damp in the hollows.
    albedo *= mix(vec3<f32>(1.0), vec3<f32>(0.6, 0.55, 0.5), smoothstep(0.55, 1.15, s.wet + (mid.r - 0.5) * 0.5) * 0.75);
    return Paint(albedo, 0.96, slope, min(open, 1.0));
}

fn stubble(p: Seen, s: Spot, broad: vec4<f32>, mid: vec4<f32>) -> Paint {
    let r = rows_at(p, s);
    let t = tramlines(r, s.seed, 0.26);
    let streak = streaks(p, r, 120.0, 11.0);
    // The combine's passes: a band of chaff down the middle of each.
    let every = 9.2;
    let pass_at = r.across / every;
    let n = floor(pass_at);
    let x = (pass_at - n - 0.5) * every + (streak.g - 0.5) * 0.8;
    let chaff = stripe(x, 1.25, max(r.wide, 0.7));
    let lay = select(-0.045, 0.045, (i32(n) & 1) == 0) * select(1.0, 0.0, r.headland);
    let tone = 0.96 + (broad.r - 0.5) * 0.3 + (mid.r - 0.5) * 0.2 + (streak.r - 0.5) * 0.22 + lay * (1.0 - smoothstep(2.0, 6.0, r.wide));
    var albedo = vec3<f32>(0.47, 0.345, 0.165) * tone;
    albedo = mix(albedo, vec3<f32>(0.6, 0.475, 0.27) * tone, chaff * 0.55 * (0.5 + streak.b));
    let row = ridges(r, 0.24, 0.022, (mid.g - 0.5) * 0.5 + (streak.b - 0.5) * 0.9);
    albedo *= mix(vec3<f32>(1.0), mix(vec3<f32>(0.62, 0.58, 0.6), vec3<f32>(1.25, 1.25, 1.18), row.high), row.plain * (1.0 - 0.6 * chaff));
    var slope = row.slope;
    var open = mix(1.0, 0.6 + 0.4 * row.high, row.plain);
    if p.away < 90.0 {
        let near = 1.0 - smoothstep(45.0, 90.0, p.away);
        // Straws lying about, most of them with the rows and some across.
        let litter = streaks(p, r, 2.6, 0.5);
        let crossed = mottle(p, 0.9);
        let high = litter.g * 0.6 + crossed.b * 0.4;
        albedo *= mix(1.0, 0.25 + 1.5 * high, near);
        slope += ((clods(p, 1.9).xy - 0.5) * 0.6 + (crossed.rg - 0.5) * 0.7) * near;
    }
    albedo = mix(albedo, vec3<f32>(0.43, 0.345, 0.235) * tone, t.wheel * 0.6);
    return Paint(albedo, 0.9, slope, open);
}

fn wheat(p: Seen, s: Spot, broad: vec4<f32>, mid: vec4<f32>) -> Paint {
    let r = rows_at(p, s);
    let t = tramlines(r, s.seed, 0.3);
    let streak = streaks(p, r, 60.0, 9.0);
    let tone = 0.97 + (broad.r - 0.5) * 0.34 + (broad.g - 0.5) * 0.16 + (mid.r - 0.5) * 0.3 + (streak.g - 0.5) * 0.16;
    var albedo = vec3<f32>(0.47, 0.325, 0.135) * tone;
    var open = 1.0;
    var slope = vec2<f32>(0.0);
    if p.away < 160.0 {
        let near = 1.0 - smoothstep(80.0, 160.0, p.away);
        let ears = mottle(p, 3.1);
        albedo *= mix(1.0, 0.45 + 1.1 * ears.b, near);
        slope += (mottle(p, 4.7).rg - 0.5) * 0.5 * near;
    }
    // Where the plants themselves are drawn, this is only the straw and shade under them.
    let under = 1.0 - smoothstep(38.0, 68.0, p.away);
    albedo *= mix(vec3<f32>(1.0), vec3<f32>(0.42, 0.4, 0.42), under);
    albedo = mix(albedo, mix(vec3<f32>(0.2, 0.15, 0.09), vec3<f32>(0.33, 0.26, 0.17), under), t.wheel * 0.75);
    return Paint(albedo, 0.88, slope, open);
}

fn corn(p: Seen, s: Spot, broad: vec4<f32>, mid: vec4<f32>) -> Paint {
    let r = rows_at(p, s);
    let row = ridges(r, 0.8, 0.0, 0.0);
    let tone = 0.95 + (broad.r - 0.5) * 0.4 + (mid.r - 0.5) * 0.3;
    var top = mix(vec3<f32>(0.085, 0.115, 0.03), vec3<f32>(0.24, 0.225, 0.09), 0.3 + 0.4 * mid.b) * tone;
    top *= mix(1.0, 0.45 + 1.1 * row.high * row.high, row.plain);
    // Bare shaded soil between the plants that are drawn.
    let under = 1.0 - smoothstep(70.0, 108.0, p.away);
    let bare = mix(vec3<f32>(0.2, 0.15, 0.1), vec3<f32>(0.12, 0.1, 0.05), row.high * row.plain) * tone;
    return Paint(mix(top, bare, under), 0.9, vec2<f32>(0.0), mix(1.0, 0.65, under));
}

fn dry_grass(p: Seen, s: Spot, broad: vec4<f32>, mid: vec4<f32>) -> Paint {
    // Greener down in the ditch, where water stands.
    var green = 0.3 + (broad.g - 0.5) * 0.9 + (mid.r - 0.5) * 1.1;
    if s.road {
        green += 0.4 * (1.0 - smoothstep(0.4, 2.6, abs(abs(s.off) - 8.0)));
    }
    let straw = mix(vec3<f32>(0.405, 0.335, 0.205), vec3<f32>(0.32, 0.26, 0.145), mid.g);
    var albedo = mix(straw, vec3<f32>(0.165, 0.162, 0.08), saturate(green) * 0.7);
    var slope = vec2<f32>(0.0);
    var open = 1.0;
    if p.away < 130.0 {
        let near = 1.0 - smoothstep(60.0, 130.0, p.away);
        let clump = mottle(p, 1.7);
        let blade = mottle(p, 0.62);
        let high = clump.g * 0.4 + blade.b * 0.3 + mottle(p, 1.15).a * 0.3;
        albedo *= mix(1.0, 0.1 + 1.8 * high, near);
        slope += ((clump.rg - 0.5) * 0.3 + (clods(p, 0.9).xy - 0.5) * 0.8) * near;
        open = mix(1.0, 0.5 + 0.7 * high, near);
    } else {
        albedo *= 0.8 + 0.4 * mid.b;
    }
    return Paint(albedo, 0.92, slope, min(open, 1.0));
}

fn mud(p: Seen, mid: vec4<f32>) -> Paint {
    let lump = clods(p, 3.7);
    let pool = smoothstep(0.52, 0.66, mid.r + (0.5 - lump.z) * 0.25);
    let albedo = mix(vec3<f32>(0.115, 0.08, 0.052) * (0.7 + 0.6 * lump.z), vec3<f32>(0.045, 0.034, 0.025), pool);
    return Paint(albedo, mix(0.6, 0.2, pool), (lump.xy - 0.5) * 1.1 * (1.0 - pool) * (1.0 - smoothstep(30.0, 90.0, p.away)), 1.0);
}

// Loose stone, with paths worn through it where wheels go: `worn`.
fn gravel(p: Seen, mid: vec4<f32>, worn: f32) -> Paint {
    var albedo = mix(vec3<f32>(0.33, 0.29, 0.235), vec3<f32>(0.44, 0.39, 0.315), worn) * (0.86 + 0.28 * mid.r);
    var slope = vec2<f32>(0.0);
    var open = 1.0;
    if p.away < 80.0 {
        let near = (1.0 - smoothstep(35.0, 80.0, p.away)) * (1.0 - 0.72 * worn);
        let stones = clods(p, 0.83);
        let speckle = mottle(p, 1.3).a;
        albedo *= mix(1.0, (0.4 + 1.0 * stones.z) * (0.6 + 0.8 * speckle), near);
        slope = (stones.xy - 0.5) * 1.1 * near;
        open = mix(1.0, 0.65 + 0.5 * stones.z, near);
    }
    return Paint(albedo, 0.93, slope, min(open, 1.0));
}

fn gravel_road(p: Seen, s: Spot, mid: vec4<f32>) -> Paint {
    let off = s.off + (mid.g - 0.5) * 0.5;
    // Two paths, worn by everyone keeping to the middle, and the stone thrown out of them.
    let path = abs(abs(off) - 0.88);
    let worn = 1.0 - smoothstep(0.16, 0.5, path);
    var paint = gravel(p, mid, worn);
    paint.albedo *= 1.0 - 0.12 * (1.0 - smoothstep(0.0, 0.35, abs(path - 0.62)));
    return paint;
}

fn tarmac(p: Seen, s: Spot, mid: vec4<f32>) -> Paint {
    let a = abs(s.off);
    let road = s.line.x * 2 + s.line.y;
    // The road's own frame, near enough: across it, and along.
    let across = select(vec2<f32>(0.0, 1.0), vec2<f32>(1.0, 0.0), s.line.y == 1);
    let along_way = across.yx;
    let wide = abs(dot(across, p.dx)) + abs(dot(across, p.dy));
    let long = abs(dot(along_way, p.dx)) + abs(dot(along_way, p.dy));

    // Old, sun-bleached, and laid at different times: each length a little different.
    let laid = chance(i32(floor(s.along / 137.0)), road, 961u);
    var albedo = mix(vec3<f32>(0.128, 0.124, 0.12), vec3<f32>(0.178, 0.17, 0.157), laid) * (0.87 + 0.26 * mid.r);
    var roughness = 0.86;
    var slope = vec2<f32>(0.0);

    // Wheels polish and darken four paths; oil drips between them.
    let path = min(abs(a - 1.02), abs(a - 2.62));
    albedo *= 1.0 - 0.13 * (1.0 - smoothstep(0.12, 0.5, path));
    albedo *= 1.0 - 0.12 * (1.0 - smoothstep(0.05, 0.38, abs(a - 1.82))) * mid.g * 1.6;

    // Mended places: squares of newer, darker tarmac, sealed round with tar.
    let length = 17.0;
    let n = i32(floor(s.along / length));
    var tar = 0.0;
    if chance(n, road, 962u) < 0.27 {
        let middle = vec2<f32>((chance(n, road, 963u) - 0.5) * 4.6, (f32(n) + 0.35 + 0.3 * chance(n, road, 964u)) * length);
        let size = vec2<f32>(0.55 + 1.3 * chance(n, road, 965u), 0.7 + 3.8 * chance(n, road, 966u));
        let d = abs(vec2<f32>(s.off, s.along) - middle) - size;
        let out = max(d.x, d.y);
        let mended = clamp(0.5 - out / max(max(wide, long), 0.02), 0.0, 1.0);
        albedo = mix(albedo, albedo * vec3<f32>(0.6, 0.61, 0.63), mended);
        tar = stripe(out, 0.035, max(wide, long)) * 0.8;
    }
    if p.away < 170.0 {
        let near = 1.0 - smoothstep(90.0, 170.0, p.away);
        // Tar run into the cracks: across the road, every so often, and wandering down it.
        let every = 6.3;
        let m = i32(floor(s.along / every));
        if chance(m, road, 967u) < 0.62 {
            let bent = (f32(m) + 0.2 + 0.6 * chance(m, road, 968u)) * every + (mottle(Seen(p.at, p.dx, p.dy, p.away), 7.0).r - 0.5) * 1.5;
            let reach = select(1.0, smoothstep(-0.2, 0.2, s.off * select(-1.0, 1.0, chance(m, road, 969u) < 0.5)), chance(m, road, 970u) < 0.4);
            tar = max(tar, stripe(s.along - bent, 0.03, long) * reach);
        }
        let wander = (mottle(Seen(p.at * 0.5, p.dx * 0.5, p.dy * 0.5, p.away), 9.0).g - 0.5) * 1.6;
        let split = smoothstep(0.42, 0.5, mottle(p, 61.0).g);
        tar = max(tar, stripe(s.off - 1.75 - wander, 0.028, wide) * split);
        tar = max(tar, stripe(s.off + 2.35 + wander * 0.7, 0.026, wide) * (1.0 - split));
        tar *= near;
        // Cracks nobody has filled.
        let crack = clods(p, 5.3).a * near;
        albedo *= 1.0 - 0.6 * saturate(crack * 1.4);
    }
    if p.away < 60.0 {
        let near = 1.0 - smoothstep(22.0, 60.0, p.away);
        let stones = mottle(p, 0.9);
        albedo *= mix(1.0, 0.6 + 0.8 * stones.a, near);
        slope += (clods(p, 0.37).xy - 0.5) * 0.12 * near;
    }

    // Paint, worn through by tyres and weather. None where another road crosses.
    let clear = smoothstep(4.6, 5.4, s.next_off);
    let wear = smoothstep(0.24, 0.5, mid.b * 0.6 + mid.g * 0.55);
    let dash = clamp((1.5 - abs(fract(s.along / 12.0) * 12.0 - 6.0)) / max(long, 0.03) + 0.5, 0.0, 1.0);
    let yellow = stripe(s.off, 0.065, wide) * dash * clear * (0.45 + 0.45 * wear);
    let white = stripe(a - 3.33, 0.055, wide) * clear * (0.3 + 0.55 * wear);
    albedo = mix(albedo, vec3<f32>(0.56, 0.36, 0.055), yellow);
    albedo = mix(albedo, vec3<f32>(0.55, 0.54, 0.5), white);
    albedo = mix(albedo, vec3<f32>(0.026, 0.026, 0.028), tar);
    roughness = mix(roughness, 0.8, tar);
    // Dust and grit blown in from the shoulder.
    let grit = smoothstep(TARMAC_HALF - 0.75, TARMAC_HALF + 0.05, a + (mid.g - 0.5) * 0.9) * 0.6;
    albedo = mix(albedo, vec3<f32>(0.36, 0.31, 0.24), grit);
    return Paint(albedo, roughness, slope, 1.0);
}

// ---- All of it together ------------------------------------------------------------------

fn field(p: Seen, s: Spot, broad: vec4<f32>, mid: vec4<f32>) -> Paint {
    var paint: Paint;
    switch s.crop {
        case SOIL: { paint = soil(p, s, broad, mid); }
        case STUBBLE: { paint = stubble(p, s, broad, mid); }
        case WHEAT: { paint = wheat(p, s, broad, mid); }
        case CORN: { paint = corn(p, s, broad, mid); }
        default: { paint = dry_grass(p, s, broad, mid); }
    }
    if s.crop == SOIL || s.crop == GRASS {
        let wet = smoothstep(1.07, 1.17, s.wet + (mid.g - 0.5) * 0.22 + (broad.g - 0.5) * 0.12);
        if wet > 0.0 {
            paint = blend(paint, mud(p, mid), wet);
        }
    }
    return paint;
}

fn paint_ground(p: Seen) -> Paint {
    let s = spot(p.at);
    let mid = mottle(p, 27.0);
    let ragged = (mid.g - 0.5) * 1.6;

    // The road first: on it, nothing beneath need be worked out.
    let a = abs(s.off);
    var road: Paint;
    var on = 0.0;
    if s.road && a < s.half + 1.0 {
        // A tarmac edge is broken; a gravel one was never there.
        let wide = max(length(p.dx), length(p.dy));
        let edge = s.half + (mid.b - 0.5) * 0.3;
        on = clamp((edge - a) / max(select(0.7, 0.05, s.paved), min(wide, 1.5)) + 0.5, 0.0, 1.0);
        if on > 0.0 {
            if s.paved {
                road = tarmac(p, s, mid);
            } else {
                road = gravel_road(p, s, mid);
            }
        }
        if on >= 1.0 {
            return road;
        }
    }

    let turned = vec2<f32>(p.at.x * 0.8 + p.at.y * 0.6, p.at.y * 0.8 - p.at.x * 0.6);
    let turned_dx = vec2<f32>(p.dx.x * 0.8 + p.dx.y * 0.6, p.dx.y * 0.8 - p.dx.x * 0.6);
    let turned_dy = vec2<f32>(p.dy.x * 0.8 + p.dy.y * 0.6, p.dy.y * 0.8 - p.dy.x * 0.6);
    let broad = mottle(Seen(turned, turned_dx, turned_dy, p.away), 521.0);

    // The field, going over to grass at its edge.
    let within = smoothstep(-0.1, 0.8, s.inside + ragged);
    var paint: Paint;
    if within >= 1.0 {
        paint = field(p, s, broad, mid);
    } else {
        paint = dry_grass(p, s, broad, mid);
        if within > 0.0 {
            paint = blend(paint, field(p, s, broad, mid), within);
        }
    }
    // The farmyard and its track, and the loose stone along a road's edge.
    var stony = 1.0 - smoothstep(-0.5, 0.7, s.yard + ragged * 0.6);
    var worn = smoothstep(0.35, 0.65, broad.g * 0.4 + mid.r * 0.6);
    let shoulder = 1.0 - smoothstep(s.half + 0.35, s.half + 1.5, a + ragged * 0.6);
    if s.road && shoulder > stony {
        stony = shoulder;
        worn = 0.25;
    }
    if stony > 0.0 {
        paint = blend(paint, gravel(p, mid, worn), stony);
    }
    if on > 0.0 {
        paint = blend(paint, road, on);
    }
    return paint;
}

fn surface(s: Surface, in: VertexOutput) -> Surface {
    var out = s;
    let at = in.world_position.xz;
    let paint = paint_ground(Seen(at, dpdx(at), dpdy(at), distance(view.camera_position.xyz, in.world_position)));
    out.albedo = paint.albedo;
    out.roughness = paint.roughness;
    out.metallic = 0.0;
    out.occlusion = paint.open;
    out.normal = normalize(s.normal - vec3<f32>(paint.slope.x, 0.0, paint.slope.y));
    out.geometric = s.normal;
    return out;
}
