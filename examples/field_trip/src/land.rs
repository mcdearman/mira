//! What the land is, anywhere: how high, and what lies on it.
//!
//! Harrow County has no edge. Roads run roughly north and south and roughly east and west,
//! about half a kilometre apart, and bend a little. Between them are fields, cut into four or
//! left whole, and here and there a farm. Nothing is stored: every question is answered by
//! working it out from the place asked about, and the same place always gives the same answer.
//! `ground.wgsl` works out the same things for how the ground looks, so what changes here
//! changes there; a test holds the two together.
//!
//! The ground is stood on as it is drawn: heights are taken every [`STEP`] metres and are flat
//! between, in the same triangles the nearest land is drawn with.

use std::f32::consts::TAU;

use mira::glam::{Vec2, Vec3};

/// About how far apart the roads are.
pub const SECTION: f32 = 480.0;
/// Between one height and the next, near the player.
pub const STEP: f32 = 2.0;
/// Half the width of a road's surface, and how far from its middle its ditches begin and end.
pub const TARMAC_HALF: f32 = 3.7;
pub const GRAVEL_HALF: f32 = 3.3;
pub const DITCH: (f32, f32) = (5.6, 10.4);
pub const DITCH_DEPTH: f32 = 0.62;
/// How far out a farm's yard goes.
pub const YARD: f32 = 27.0;
/// Half the width of the track from a farm to its road.
pub const TRACK_HALF: f32 = 2.6;

/// A number from what it is given, always the same and with no pattern to be seen in it.
pub fn hash(a: i32, b: i32, k: u32) -> u32 {
    let mut h = (a as u32).wrapping_mul(0x8da6_b343) ^ (b as u32).wrapping_mul(0xd816_3841) ^ k.wrapping_mul(0xcb1a_b31f);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2c1b_3c6d);
    h ^= h >> 12;
    h = h.wrapping_mul(0x297a_2d39);
    h ^ (h >> 15)
}

/// The same, from nought up to one.
pub fn chance(a: i32, b: i32, k: u32) -> f32 {
    (hash(a, b, k) >> 8) as f32 / 16_777_216.0
}

fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Ground {
    Tarmac,
    Gravel,
    /// Verges, ditches, the strips between fields, and pasture.
    Grass,
    /// Ploughed and dry: pale, soft and dusty.
    Soil,
    /// What is left after the harvest.
    Stubble,
    /// Ripe, to a man's waist.
    Wheat,
    /// Twice a man's height.
    Corn,
    Mud,
}

/// How a tyre and a wheel find a kind of ground.
#[derive(Clone, Copy, Debug)]
pub struct Feel {
    /// The most a tyre holds, as a part of its load, and what is left of that when it slides.
    pub grip: f32,
    pub sliding: f32,
    /// How far a tyre must slip before it holds its most, as the slope of its angle: small on
    /// a road, which bites at once, and large on what gives way.
    pub slip: f32,
    /// What holds a rolling wheel back, as a part of its load.
    pub drag: f32,
    /// How far bumps stand up, in metres.
    pub rough: f32,
    /// How much dust a wheel raises, 0 to 1.
    pub dust: f32,
}

impl Ground {
    pub fn feel(self) -> Feel {
        let feel = |grip, sliding, slip, drag, rough, dust| Feel { grip, sliding, slip, drag, rough, dust };
        match self {
            Ground::Tarmac => feel(0.94, 0.76, 0.11, 0.012, 0.004, 0.0),
            Ground::Gravel => feel(0.62, 0.55, 0.2, 0.025, 0.016, 0.7),
            Ground::Grass => feel(0.58, 0.46, 0.2, 0.05, 0.03, 0.12),
            Ground::Soil => feel(0.6, 0.54, 0.27, 0.075, 0.045, 1.0),
            Ground::Stubble => feel(0.64, 0.54, 0.22, 0.05, 0.032, 0.55),
            Ground::Wheat => feel(0.6, 0.5, 0.22, 0.085, 0.032, 0.3),
            Ground::Corn => feel(0.6, 0.5, 0.22, 0.11, 0.04, 0.25),
            Ground::Mud => feel(0.42, 0.34, 0.34, 0.16, 0.03, 0.0),
        }
    }
}

/// A road from one edge of the world to the other: the `index`th that runs north and south
/// (along Z), or east and west (along X).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Line {
    pub north: bool,
    pub index: i32,
}

impl Line {
    /// How far across the line is, so far along it; and its slope there.
    pub fn across(self, along: f32) -> (f32, f32) {
        let k = if self.north { 1 } else { 2 };
        let (p, q) = (chance(self.index, k, 11) * TAU, chance(self.index, k, 12) * TAU);
        const A: f32 = TAU / 1300.0;
        const B: f32 = TAU / 410.0;
        let (a, b) = (along * A + p, along * B + q);
        (self.index as f32 * SECTION + 34.0 * a.sin() + 7.0 * b.sin(), 34.0 * A * a.cos() + 7.0 * B * b.cos())
    }

    /// The place so far along it.
    pub fn at(self, along: f32) -> Vec2 {
        let across = self.across(along).0;
        if self.north { Vec2::new(across, along) } else { Vec2::new(along, across) }
    }

    /// Which way it goes there, toward more of `along`.
    pub fn toward(self, along: f32) -> Vec2 {
        let slope = self.across(along).1;
        (if self.north { Vec2::new(slope, 1.0) } else { Vec2::new(1.0, slope) }).normalize()
    }

    pub fn along(self, at: Vec2) -> f32 {
        if self.north { at.y } else { at.x }
    }

    /// How far a place is to one side of it: more than nought for more X, or more Z.
    pub fn off(self, at: Vec2) -> f32 {
        let (along, side) = if self.north { (at.y, at.x) } else { (at.x, at.y) };
        let (across, slope) = self.across(along);
        (side - across) / (1.0 + slope * slope).sqrt()
    }

    pub fn paved(self) -> bool {
        self.index == 0 || chance(self.index, if self.north { 1 } else { 2 }, 13) < 0.62
    }

    /// Whether there is road on it between crossing `n` and the next.
    pub fn there(self, n: i32) -> bool {
        self.index == 0 || chance(self.index, n, if self.north { 14 } else { 15 }) > 0.13
    }

    pub fn half(self) -> f32 {
        if self.paved() { TARMAC_HALF } else { GRAVEL_HALF }
    }
}

pub fn north(index: i32) -> Line {
    Line { north: true, index }
}

pub fn east(index: i32) -> Line {
    Line { north: false, index }
}

/// Which section a place is in: between north road `x` and the next, east road `y` and the next.
pub fn section(at: Vec2) -> (i32, i32) {
    let find = |line: fn(i32) -> Line, near: f32| {
        let mut n = (near / SECTION).floor() as i32;
        if line(n).off(at) < 0.0 {
            n -= 1;
        } else if line(n + 1).off(at) >= 0.0 {
            n += 1;
        }
        n
    };
    (find(north, at.x), find(east, at.y))
}

/// A road near a place: which, and how far off its middle, to which side.
#[derive(Clone, Copy, Debug)]
pub struct Near {
    pub line: Line,
    pub off: f32,
}

/// The roads there are round a section, as seen from a place in it, nearest first.
fn roads_about(at: Vec2, (i, j): (i32, i32)) -> [Option<Near>; 4] {
    let near = |line: Line, n: i32| line.there(n).then(|| Near { line, off: line.off(at) });
    let mut all = [near(north(i), j), near(north(i + 1), j), near(east(j), i), near(east(j + 1), i)];
    all.sort_by(|a, b| a.map_or(f32::MAX, |a| a.off.abs()).total_cmp(&b.map_or(f32::MAX, |b| b.off.abs())));
    all
}

/// The nearest road, if there is one round this section.
pub fn nearest_road(at: Vec2) -> Option<Near> {
    roads_about(at, section(at))[0]
}

/// A farm: the middle of its yard, and which way it faces its road (a turn about the upright).
#[derive(Clone, Copy, Debug)]
pub struct Farm {
    pub at: Vec2,
    pub line: Line,
}

/// A section's farm, if it has one: off its west road, some way up it.
pub fn farm(i: i32, j: i32) -> Option<Farm> {
    let line = north(i);
    if chance(i, j, 21) > 0.42 || !line.there(j) {
        return None;
    }
    let along = (j as f32 + 0.3 + 0.4 * chance(i, j, 22)) * SECTION;
    let at = Vec2::new(line.across(along).0 + 46.0 + 14.0 * chance(i, j, 23), along);
    Some(Farm { at, line })
}

/// How a section is cut into fields: where, as parts of its width and depth, and whether.
#[derive(Clone, Copy, Debug)]
pub struct Cuts {
    pub u: Option<f32>,
    pub v: Option<f32>,
    /// Whether trees stand along each cut.
    pub trees: (bool, bool),
}

pub fn cuts(i: i32, j: i32) -> Cuts {
    let cut = |k: u32, often: f32| (chance(i, j, k) < often).then(|| 0.38 + 0.24 * chance(i, j, k + 1));
    Cuts { u: cut(31, 0.7), v: cut(33, 0.75), trees: (chance(i, j, 35) < 0.4, chance(i, j, 36) < 0.4) }
}

/// Where a place is in its section, 0 to 1 each way.
pub fn within(at: Vec2, (i, j): (i32, i32)) -> Vec2 {
    let part = |a: Line, b: Line, along: f32, side: f32| {
        let (from, to) = (a.across(along).0, b.across(along).0);
        (side - from) / (to - from)
    };
    Vec2::new(part(north(i), north(i + 1), at.y, at.x), part(east(j), east(j + 1), at.x, at.y))
}

/// A field: what grows in it, and which way its rows run (radians from +X toward +Z).
#[derive(Clone, Copy, Debug)]
pub struct Field {
    pub crop: Ground,
    pub rows: f32,
}

pub fn field(i: i32, j: i32, quarter: i32) -> Field {
    let k = 40 + quarter as u32 * 4;
    // The section the game begins in is all open ground.
    let crop = match if i.abs() <= 1 && j.abs() <= 1 { chance(i, j, k) * 0.62 } else { chance(i, j, k) } {
        c if c < 0.46 => Ground::Soil,
        c if c < 0.64 => Ground::Stubble,
        c if c < 0.76 => Ground::Grass,
        c if c < 0.89 => Ground::Wheat,
        _ => Ground::Corn,
    };
    let rows = if chance(i, j, k + 1) < 0.5 { 0.0 } else { TAU / 4.0 } + (chance(i, j, k + 2) - 0.5) * 0.24;
    Field { crop, rows }
}

/// How wet it lies: low places, with an edge that wanders.
fn wet(x: f32, z: f32) -> f32 {
    let (u, v) = (x + 9.0 * (z * 0.083).sin(), z + 9.0 * (x * 0.067 + 0.8).sin());
    (u * 0.031 + 1.0).sin() * (v * 0.027 + 2.0).sin() + 0.4 * (u * 0.0171 + v * 0.0123).sin() - 0.12 + 0.13 * (u * 0.21 + 1.7 * (v * 0.13).sin()).sin()
}

/// Wet places, in the soil and the pasture.
fn muddy(x: f32, z: f32) -> bool {
    wet(x, z) > 1.12
}

/// What is at a place.
#[derive(Clone, Copy, Debug)]
pub struct Spot {
    pub ground: Ground,
    /// The nearest road.
    pub road: Option<Near>,
    pub rows: f32,
}

pub fn spot(x: f32, z: f32) -> Spot {
    let at = Vec2::new(x, z);
    let cell = section(at);
    let road = roads_about(at, cell)[0];
    let made = |ground| Spot { ground, road, rows: 0.0 };
    if let Some(near) = road {
        if near.off.abs() < near.line.half() {
            return made(if near.line.paved() { Ground::Tarmac } else { Ground::Gravel });
        }
    }
    if let Some(farm) = farm(cell.0, cell.1) {
        let from_road = farm.line.off(at);
        if farm.at.distance(at) < YARD || ((z - farm.at.y).abs() < TRACK_HALF && from_road > 0.0 && x < farm.at.x) {
            return made(Ground::Gravel);
        }
    }
    if road.is_some_and(|near| near.off.abs() < DITCH.1 + 1.0) {
        return made(Ground::Grass);
    }
    let cuts = cuts(cell.0, cell.1);
    let part = within(at, cell);
    let strip = |cut: Option<f32>, part: f32| cut.is_some_and(|cut| ((part - cut) * SECTION).abs() < 2.2);
    if strip(cuts.u, part.x) || strip(cuts.v, part.y) {
        return made(Ground::Grass);
    }
    let field = field(cell.0, cell.1, quarter(&cuts, part));
    let ground = if matches!(field.crop, Ground::Soil | Ground::Grass) && muddy(x, z) { Ground::Mud } else { field.crop };
    Spot { ground, road, rows: field.rows }
}

pub fn quarter(cuts: &Cuts, part: Vec2) -> i32 {
    cuts.u.is_some_and(|cut| part.x > cut) as i32 + 2 * cuts.v.is_some_and(|cut| part.y > cut) as i32
}

/// The hills, before anything was built on them.
fn hills(x: f32, z: f32) -> f32 {
    4.5 * (x * 0.0061 + 1.3).sin() * (z * 0.0053 + 0.4).sin() + 2.6 * (x * 0.013 + z * 0.009).sin() + 1.2 * (z * 0.024 - x * 0.011 + 2.0).sin()
}

/// How high the land is, worked out exactly.
pub fn shape(x: f32, z: f32) -> f32 {
    let at = Vec2::new(x, z);
    let cell = section(at);
    let mut high = hills(x, z);
    let mut dug = 1.0f32;
    if let Some(farm) = farm(cell.0, cell.1) {
        let away = farm.at.distance(at);
        let level = 1.0 - smooth(YARD + 3.0, YARD + 22.0, away);
        high += (hills(farm.at.x, farm.at.y) - high) * level;
        dug *= 1.0 - level;
        // The track crosses the ditch on a pipe.
        if farm.line.off(at) > 0.0 && x < farm.at.x {
            dug *= smooth(TRACK_HALF + 0.4, TRACK_HALF + 3.0, (z - farm.at.y).abs());
        }
    }
    // Each road's own ditches, which stop where another road crosses them.
    let roads = roads_about(at, cell);
    let mut ditch = 0.0f32;
    let mut raised = 0.0f32;
    for (n, near) in roads.iter().enumerate() {
        let Some(near) = near else { break };
        let off = near.off.abs();
        if off > DITCH.1 {
            break;
        }
        raised = raised.max(1.0 - smooth(near.line.half() + 0.6, DITCH.0, off));
        let middle = (DITCH.0 + DITCH.1) * 0.5;
        let half = (DITCH.1 - DITCH.0) * 0.5;
        let mut depth = 1.0 - smooth(0.0, half, (off - middle).abs());
        for (m, other) in roads.iter().enumerate() {
            if let Some(other) = other.filter(|_| m != n) {
                depth *= smooth(other.line.half() + 0.6, DITCH.0 + 0.6, other.off.abs());
            }
        }
        ditch = ditch.max(depth);
    }
    high + raised * 0.12 - ditch * dug * DITCH_DEPTH
}

/// The height of the ground as it is stood on and drawn, and the way it faces.
pub fn ground(x: f32, z: f32) -> (f32, Vec3) {
    let (cx, cz) = ((x / STEP).floor(), (z / STEP).floor());
    let (fx, fz) = (x / STEP - cx, z / STEP - cz);
    let corner = |i: f32, j: f32| shape((cx + i) * STEP, (cz + j) * STEP);
    let (b, c) = (corner(1.0, 0.0), corner(0.0, 1.0));
    // Each square is cut from its far X corner to its far Z corner.
    let (high, dx, dz) = if fx + fz <= 1.0 {
        let a = corner(0.0, 0.0);
        (a + (b - a) * fx + (c - a) * fz, b - a, c - a)
    } else {
        let d = corner(1.0, 1.0);
        (d + (c - d) * (1.0 - fx) + (b - d) * (1.0 - fz), d - c, d - b)
    };
    (high, Vec3::new(-dx, STEP, -dz).normalize())
}

pub fn height(x: f32, z: f32) -> f32 {
    ground(x, z).0
}

/// The bumps a wheel finds that are too small to draw: furrows across the rows, and stones.
pub fn bumps(x: f32, z: f32, spot: &Spot) -> f32 {
    let rough = spot.ground.feel().rough;
    let (s, c) = spot.rows.sin_cos();
    let across = z * c - x * s;
    let along = x * c + z * s;
    let furrow = (across * TAU / 2.4).sin() * 0.6;
    let stones = (along * 1.31 + across * 0.7).sin() * (across * 0.93 - along * 0.41).sin();
    (furrow + stones) * rough
}

/// Something that stands on the land.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Prop {
    pub kind: Kind,
    pub at: Vec2,
    /// Its turn about the upright: 0 faces -Z.
    pub turn: f32,
    pub scale: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    /// A telegraph pole; wires join each to the next.
    Pole,
    /// Trees of three shapes.
    Tree(u8),
    /// A round bale, on its side.
    Bale,
    Barn,
    Silo,
    House,
    /// Four metres of post and rail, along X.
    Fence,
    /// The board at a crossing.
    Sign,
}

/// Everything that stands in a section. The same each time.
pub fn props(i: i32, j: i32) -> Vec<Prop> {
    let mut all = Vec::new();
    let mut put = |kind, at, turn, scale| all.push(Prop { kind, at, turn, scale });
    let (x0, z0) = (i as f32 * SECTION, j as f32 * SECTION);
    let inside = |at: Vec2| section(at) == (i, j);
    let farm = farm(i, j);
    // On the way in to the farm, or too near a road to stand.
    let clear = |at: Vec2, room: f32| {
        roads_about(at, (i, j)).iter().flatten().all(|near| near.off.abs() > DITCH.0 + room) && farm.is_none_or(|farm| farm.at.distance(at) > YARD + room && !((at.y - farm.at.y).abs() < TRACK_HALF + 1.0 + room && at.x < farm.at.x))
    };
    // Poles along the west and north roads, on this section's side.
    for (line, n) in [(north(i), j), (east(j), i)] {
        if !line.there(n) || !line.paved() {
            continue;
        }
        let from = (n as f32 * SECTION / 48.0).ceil() as i32 - 1;
        for step in from..from + 12 {
            let along = step as f32 * 48.0;
            let way = line.toward(along);
            let at = line.at(along) + if line.north { Vec2::new(way.y, -way.x) } else { Vec2::new(-way.y, way.x) } * (DITCH.1 + 0.6);
            if inside(at) && clear(at, 1.0) {
                put(Kind::Pole, at, (-way.x).atan2(-way.y), 1.0);
            }
        }
        // A board on the right as you come to the crossing.
        let at = line.at(n as f32 * SECTION + 60.0);
        if chance(line.index, n, 61) < 0.8 && inside(at + Vec2::splat(9.0)) {
            let way = line.toward(n as f32 * SECTION + 60.0);
            let side = if line.north { Vec2::new(way.y, -way.x) } else { Vec2::new(-way.y, way.x) };
            put(Kind::Sign, at + side * 5.4, (-way.x).atan2(-way.y) + std::f32::consts::PI, 1.0);
        }
    }
    // Trees along the cuts between fields, with a gap here and there to drive through.
    let cuts = cuts(i, j);
    for (cut, planted, across) in [(cuts.u, cuts.trees.0, true), (cuts.v, cuts.trees.1, false)] {
        let Some(cut) = cut.filter(|_| planted) else { continue };
        for n in 0..46 {
            let t = (n as f32 + 0.5) / 46.0;
            let pick = |k| chance(i * 97 + n, j * 89 + across as i32, k);
            if pick(71) < 0.22 || (n % 15) < 3 {
                continue;
            }
            // Solved the simple way: a guess, put right once by where it falls.
            let mut at = if across { Vec2::new(x0 + cut * SECTION, z0 + t * SECTION) } else { Vec2::new(x0 + t * SECTION, z0 + cut * SECTION) };
            for _ in 0..3 {
                let part = within(at, (i, j));
                at += (if across { Vec2::new(cut - part.x, 0.0) } else { Vec2::new(0.0, cut - part.y) }) * SECTION;
            }
            at += Vec2::new(pick(72) - 0.5, pick(73) - 0.5) * 2.4;
            if inside(at) && clear(at, 5.0) {
                put(Kind::Tree((pick(74) * 3.0) as u8 % 3), at, pick(75) * TAU, 0.75 + 0.5 * pick(76));
            }
        }
    }
    // Bales in the stubble, in loose rows; a few trees left standing in the pasture.
    for n in 0..64 {
        let part = Vec2::new((n % 8) as f32 + 0.5, (n / 8) as f32 + 0.5) / 8.0;
        let pick = |k| chance(i * 61 + n, j * 67, k);
        let at = Vec2::new(x0, z0) + (part + Vec2::new(pick(81) - 0.5, pick(82) - 0.5) * 0.09) * SECTION;
        if !inside(at) || !clear(at, 9.0) {
            continue;
        }
        match field(i, j, quarter(&cuts, within(at, (i, j)))).crop {
            Ground::Stubble if pick(83) < 0.75 => put(Kind::Bale, at, pick(84) * TAU, 1.0),
            Ground::Grass if pick(83) < 0.1 => put(Kind::Tree((pick(85) * 3.0) as u8 % 3), at, pick(84) * TAU, 1.0 + 0.4 * pick(86)),
            _ => {}
        }
    }
    if let Some(farm) = farm {
        let quarter_turn = std::f32::consts::FRAC_PI_2;
        put(Kind::Barn, farm.at + Vec2::new(12.0, -7.0), quarter_turn, 1.0);
        put(Kind::Silo, farm.at + Vec2::new(16.0, 10.5), 0.0, 1.0);
        put(Kind::Silo, farm.at + Vec2::new(10.0, 13.0), 0.0, 0.85);
        put(Kind::House, farm.at + Vec2::new(-9.0, 15.0), quarter_turn, 1.0);
        put(Kind::Tree(1), farm.at + Vec2::new(-18.0, 13.0), 1.0, 1.25);
        put(Kind::Tree(0), farm.at + Vec2::new(-2.0, 24.0), 2.0, 1.1);
        for n in 0..9 {
            put(Kind::Fence, farm.at + Vec2::new(-16.0 + n as f32 * 4.0, -YARD + 2.0), 0.0, 1.0);
        }
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    fn places() -> impl Iterator<Item = (f32, f32)> {
        (0..4000).map(|n| ((chance(n, 1, 900) - 0.5) * 9000.0, (chance(n, 2, 900) - 0.5) * 9000.0))
    }

    #[test]
    fn the_middle_of_a_road_is_road_and_beside_it_is_a_ditch() {
        let mut ditches = 0;
        for index in -6..6 {
            for line in [north(index), east(index)] {
                for n in -6..6 {
                    let along = (n as f32 + 0.5) * SECTION;
                    if !line.there(n) {
                        continue;
                    }
                    let at = line.at(along);
                    let spot = spot(at.x, at.y);
                    let want = if line.paved() { Ground::Tarmac } else { Ground::Gravel };
                    assert_eq!(spot.ground, want, "{line:?} at {along}");
                    assert!(spot.road.is_some_and(|near| near.line == line && near.off.abs() < 0.05));
                    let way = line.toward(along);
                    let side = at + Vec2::new(way.y, -way.x) * (DITCH.0 + DITCH.1) * 0.5;
                    ditches += (shape(at.x, at.y) - shape(side.x, side.y) > 0.4) as i32;
                }
            }
        }
        // All but those by a farm's way in, or where the land falls across the road.
        assert!(ditches > 190, "{ditches}");
    }

    #[test]
    fn a_road_crosses_another_on_the_level() {
        for (i, j) in [(0, 0), (1, 0), (0, -2), (3, 1)] {
            let (n, e) = (north(i), east(j));
            // Along the north road, through the crossing.
            let mid = e.across(n.at(j as f32 * SECTION).x).0;
            let mut last = None;
            for step in -20..=20 {
                let at = n.at(mid + step as f32);
                let high = shape(at.x, at.y);
                if let Some(last) = last {
                    let rise: f32 = high - last;
                    assert!(rise.abs() < 0.16, "a step of {rise} at {i} {j}, {step}");
                }
                last = Some(high);
            }
        }
    }

    #[test]
    fn nowhere_is_too_steep_for_a_bus() {
        for (x, z) in places() {
            let up = ground(x, z).1.y;
            assert!(up > 0.88, "{up} at {x}, {z}");
        }
    }

    #[test]
    fn the_ground_is_one_surface() {
        for (x, z) in places() {
            let d = 0.01;
            let step = (height(x, z) - height(x + d, z)).abs().max((height(x, z) - height(x, z + d)).abs());
            assert!(step < 0.012, "a step of {step} at {x}, {z}");
        }
    }

    #[test]
    fn every_kind_of_ground_is_somewhere_and_fields_are_most_of_it() {
        let mut count = std::collections::HashMap::new();
        for (x, z) in places() {
            *count.entry(spot(x, z).ground).or_insert(0) += 1;
        }
        for ground in [Ground::Tarmac, Ground::Gravel, Ground::Grass, Ground::Soil, Ground::Stubble, Ground::Wheat, Ground::Corn, Ground::Mud] {
            assert!(count.get(&ground).copied().unwrap_or(0) > 8, "{ground:?}: {count:?}");
        }
        assert!(count[&Ground::Soil] > 1000, "{count:?}");
    }

    #[test]
    fn what_stands_on_the_land_stands_clear_of_the_roads_and_in_its_own_section() {
        let mut kinds = std::collections::HashSet::new();
        for i in -5..5 {
            for j in -5..5 {
                let all = props(i, j);
                assert_eq!(all, props(i, j));
                for prop in all {
                    kinds.insert(std::mem::discriminant(&prop.kind));
                    let near = nearest_road(prop.at).map_or(99.0, |near| near.off.abs());
                    assert!(near > 4.6, "{prop:?} is {near} from a road");
                    assert_eq!(section(prop.at), (i, j), "{prop:?}");
                }
            }
        }
        assert_eq!(kinds.len(), 8, "one kind is never put anywhere");
    }
}
