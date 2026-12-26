// What the land is, anywhere: `land.rs` said again for the card. What changes there changes
// here; a test in `mod.rs` runs both over a few thousand places and holds them together.

const SECTION: f32 = 480.0;
const TARMAC_HALF: f32 = 3.7;
const GRAVEL_HALF: f32 = 3.3;
const DITCH: vec2<f32> = vec2<f32>(5.6, 10.4);
const YARD: f32 = 27.0;
const TRACK_HALF: f32 = 2.6;
const TURN: f32 = 6.28318530718;

// The kinds of ground, in the order `land::Ground` has them.
const TARMAC: u32 = 0u;
const GRAVEL: u32 = 1u;
const GRASS: u32 = 2u;
const SOIL: u32 = 3u;
const STUBBLE: u32 = 4u;
const WHEAT: u32 = 5u;
const CORN: u32 = 6u;
const MUD: u32 = 7u;

fn land_hash(a: i32, b: i32, k: u32) -> u32 {
    var h = (bitcast<u32>(a) * 0x8da6b343u) ^ (bitcast<u32>(b) * 0xd8163841u) ^ (k * 0xcb1ab31fu);
    h ^= h >> 15u;
    h *= 0x2c1b3c6du;
    h ^= h >> 12u;
    h *= 0x297a2d39u;
    return h ^ (h >> 15u);
}

fn chance(a: i32, b: i32, k: u32) -> f32 {
    return f32(land_hash(a, b, k) >> 8u) / 16777216.0;
}

// A road as it is seen from one place: `axis` is 1 for one that runs north, 2 for east.
struct Line {
    index: i32,
    axis: i32,
    // How far across it is level with the place, and how far along the place is.
    across: f32,
    along: f32,
    // How far the place is to one side.
    off: f32,
};

fn line_across(axis: i32, index: i32, along: f32) -> vec2<f32> {
    let p = chance(index, axis, 11u) * TURN;
    let q = chance(index, axis, 12u) * TURN;
    let a = along * (TURN / 1300.0) + p;
    let b = along * (TURN / 410.0) + q;
    return vec2<f32>(
        f32(index) * SECTION + 34.0 * sin(a) + 7.0 * sin(b),
        34.0 * (TURN / 1300.0) * cos(a) + 7.0 * (TURN / 410.0) * cos(b),
    );
}

fn line_near(axis: i32, index: i32, at: vec2<f32>) -> Line {
    let along = select(at.x, at.y, axis == 1);
    let side = select(at.y, at.x, axis == 1);
    let across = line_across(axis, index, along);
    return Line(index, axis, across.x, along, (side - across.x) / sqrt(1.0 + across.y * across.y));
}

fn line_paved(axis: i32, index: i32) -> bool {
    return index == 0 || chance(index, axis, 13u) < 0.62;
}

fn line_there(axis: i32, index: i32, n: i32) -> bool {
    return index == 0 || chance(index, n, select(15u, 14u, axis == 1)) > 0.13;
}

struct Pair {
    near: Line,
    far: Line,
};

// The roads either side of a place, one way or the other.
fn lines_beside(axis: i32, at: vec2<f32>) -> Pair {
    let n = i32(floor(select(at.y, at.x, axis == 1) / SECTION));
    let a = line_near(axis, n, at);
    if a.off < 0.0 {
        return Pair(line_near(axis, n - 1, at), a);
    }
    let b = line_near(axis, n + 1, at);
    if b.off >= 0.0 {
        return Pair(b, line_near(axis, n + 2, at));
    }
    return Pair(a, b);
}

fn soft(a: f32, b: f32, x: f32) -> f32 {
    let t = clamp((x - a) / (b - a), 0.0, 1.0);
    return t * t * (3.0 - 2.0 * t);
}

struct Spot {
    ground: u32,
    cell: vec2<i32>,
    // Where in the section, 0 to 1 each way.
    part: vec2<f32>,
    // The nearest road, if `road`: how far off its middle, half its width, how far along it,
    // and how far off the next nearest is.
    road: bool,
    paved: bool,
    off: f32,
    half: f32,
    along: f32,
    next_off: f32,
    // Which road, for telling one from another.
    line: vec2<i32>,
    // The field: what grows, which way its rows run, and its own number.
    crop: u32,
    rows: f32,
    seed: u32,
    // How far inside the field: to the verge, the strip between fields, or the farmyard.
    inside: f32,
    // How far to each of the field's sides that are strips or verges, X and Z apart.
    sides: vec2<f32>,
    // Metres outside the farm's yard and its track; far off where there is no farm.
    yard: f32,
    // How wet, 1.12 and more being mud.
    wet: f32,
};

fn spot(at: vec2<f32>) -> Spot {
    var s: Spot;
    let north = lines_beside(1, at);
    let east = lines_beside(2, at);
    let i = north.near.index;
    let j = east.near.index;
    s.cell = vec2<i32>(i, j);

    // The nearest road and the next: the four round the section, those that are there.
    var lines = array<Line, 4>(north.near, north.far, east.near, east.far);
    var best = 1e9;
    var next = 1e9;
    var which = -1;
    for (var n = 0; n < 4; n++) {
        let off = abs(lines[n].off);
        if off < next && line_there(lines[n].axis, lines[n].index, select(i, j, n < 2)) {
            if off < best {
                next = best;
                best = off;
                which = n;
            } else {
                next = off;
            }
        }
    }
    s.next_off = next;
    s.off = 1e9;
    s.half = GRAVEL_HALF;
    if which >= 0 {
        let line = lines[which];
        s.road = true;
        s.paved = line_paved(line.axis, line.index);
        s.off = line.off;
        s.along = line.along;
        s.half = select(GRAVEL_HALF, TARMAC_HALF, s.paved);
        s.line = vec2<i32>(line.index, line.axis);
    }

    // The farm, off the section's west road.
    s.yard = 1e9;
    if chance(i, j, 21u) <= 0.42 && line_there(1, i, j) {
        let along = (f32(j) + 0.3 + 0.4 * chance(i, j, 22u)) * SECTION;
        let farm = vec2<f32>(line_across(1, i, along).x + 46.0 + 14.0 * chance(i, j, 23u), along);
        s.yard = distance(farm, at) - YARD;
        if north.near.off > 0.0 && at.x < farm.x {
            s.yard = min(s.yard, abs(at.y - farm.y) - TRACK_HALF);
        }
    }

    s.part = vec2<f32>(
        (at.x - north.near.across) / (north.far.across - north.near.across),
        (at.y - east.near.across) / (east.far.across - east.near.across),
    );

    // The strips between fields, and which field it is.
    let to_verge = best - (DITCH.y + 1.0);
    s.inside = min(to_verge, s.yard);
    s.sides = vec2<f32>(min(abs(north.near.off), abs(north.far.off)), min(abs(east.near.off), abs(east.far.off))) - (DITCH.y + 1.0);
    var quarter = 0u;
    if chance(i, j, 31u) < 0.7 {
        let cut = 0.38 + 0.24 * chance(i, j, 32u);
        quarter += select(0u, 1u, s.part.x > cut);
        let away = abs((s.part.x - cut) * SECTION) - 2.2;
        s.inside = min(s.inside, away);
        s.sides.x = min(s.sides.x, away);
    }
    if chance(i, j, 33u) < 0.75 {
        let cut = 0.38 + 0.24 * chance(i, j, 34u);
        quarter += select(0u, 2u, s.part.y > cut);
        let away = abs((s.part.y - cut) * SECTION) - 2.2;
        s.inside = min(s.inside, away);
        s.sides.y = min(s.sides.y, away);
    }

    let k = 40u + quarter * 4u;
    var c = chance(i, j, k);
    if abs(i) <= 1 && abs(j) <= 1 {
        c *= 0.62;
    }
    s.crop = CORN;
    if c < 0.46 {
        s.crop = SOIL;
    } else if c < 0.64 {
        s.crop = STUBBLE;
    } else if c < 0.76 {
        s.crop = GRASS;
    } else if c < 0.89 {
        s.crop = WHEAT;
    }
    s.rows = select(TURN / 4.0, 0.0, chance(i, j, k + 1u) < 0.5) + (chance(i, j, k + 2u) - 0.5) * 0.24;
    s.seed = land_hash(i, j, k + 3u);
    let w = at + 9.0 * vec2<f32>(sin(at.y * 0.083), sin(at.x * 0.067 + 0.8));
    s.wet = sin(w.x * 0.031 + 1.0) * sin(w.y * 0.027 + 2.0) + 0.4 * sin(w.x * 0.0171 + w.y * 0.0123) - 0.12 + 0.13 * sin(w.x * 0.21 + 1.7 * sin(w.y * 0.13));

    // Which of all these it is, in the order `land::spot` asks.
    if s.road && best < s.half {
        s.ground = select(GRAVEL, TARMAC, s.paved);
    } else if s.yard < 0.0 {
        s.ground = GRAVEL;
    } else if s.inside < 0.0 {
        s.ground = GRASS;
    } else if (s.crop == SOIL || s.crop == GRASS) && s.wet > 1.12 {
        s.ground = MUD;
    } else {
        s.ground = s.crop;
    }
    return s;
}
