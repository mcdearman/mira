//! How far water goes where it is put: it fills what lies lower than its level round its place,
//! as far as ground or a wall holds it, and where nothing does a bank is put up for it. Worked out
//! away from the game's own thread.

use std::{collections::VecDeque, sync::Arc};

use glam::{IVec2, Vec2, Vec3};

use crate::{
    ground::{Ground, GroundKind, Grounds},
    noise::{fractal2, smoothstep},
    physics::{field::BLOCK, things::Thing, Field, Shape},
    render::{Mesh, Vertex},
};

/// The most places along a side that are asked how deep it is, and how far apart they are where
/// there is no need of so many.
const MOST: f32 = 112.0;
const APART: f32 = 0.3;
/// How far down a bottom is looked for, in metres.
const DEEPEST: f32 = 60.0;
/// Water no deeper than this is none.
const THIN: f32 = 0.02;
/// How high the crest of a bank is over the water, and how steep it is within and without: there
/// the more once it has gone some way, so that on a hillside it comes to an end.
const FREE: f32 = 0.15;
const WITHIN: f32 = 0.3;
const WITHOUT: f32 = 0.26;
const STEEPENS: f32 = 0.03;
const STEEPENS_FROM: f32 = 6.0;
/// How much higher than either it is where bank and ground meet, or the nose of a car would dig
/// into its foot.
const EASES: f32 = 0.4;
/// The bed of what has a bank is lined with earth so thick.
const LINED: f32 = 0.02;
/// How wide the squares are that a bank is solid in.
const SQUARES: f32 = 0.5;
/// A bank goes no further out than this, and where there is no ground under it at all it goes down
/// so far.
const WIDEST: f32 = 26.0;
const TALLEST: f32 = 6.0;

/// What a level is made of as far as water goes: ground that can be asked, and what is solid.
pub(super) struct Level {
    pub grounds: Grounds,
    pub things: Vec<Thing>,
}

/// Whether a place is within something solid. A mesh has no inside to speak of: it is come to
/// through its sides.
fn holds(thing: &Thing, at: Vec3) -> bool {
    let own = thing.iso.inverse_transform_point(at);
    match &thing.shape {
        Shape::Sphere { radius } => own.length() < *radius,
        Shape::Cuboid { half } => own.abs().cmplt(*half).all(),
        Shape::Capsule { half_height, radius } => (own - Vec3::Y * own.y.clamp(-*half_height, *half_height)).length() < *radius,
        Shape::HalfSpace { normal } => own.dot(*normal) < 0.0,
        Shape::Convex(hull) => hull.contains(own),
        Shape::TriMesh(_) | Shape::Field(_) => false,
    }
}

impl Level {
    fn over(&self, place: Vec2) -> impl Iterator<Item = &Thing> {
        self.things.iter().filter(move |thing| {
            let (low, high) = (thing.bounds.min, thing.bounds.max);
            place.x >= low.x && place.x <= high.x && place.y >= low.z && place.y <= high.z
        })
    }

    /// How high the highest of it is that is no higher than `from`, or over that if `from` is within
    /// it; and none where there is nothing for a long way down.
    pub fn under(&self, place: Vec2, from: f32) -> Option<f32> {
        let mut best = self.grounds.height(place).filter(|high| high.is_finite());
        if best.is_some_and(|high| high >= from) {
            return best;
        }
        let at = Vec3::new(place.x, from, place.y);
        for thing in self.over(place).filter(|thing| thing.bounds.min.y < from) {
            if holds(thing, at) {
                return Some(from + 0.1);
            }
            if let Some((down, _)) = thing.shape.ray(&thing.iso, at, Vec3::NEG_Y, DEEPEST) {
                best = Some(best.map_or(from - down, |had| had.max(from - down)));
            }
        }
        best
    }

    /// What earth is heaped on round water that stands so high: what there is under the crest of its
    /// bank. What goes up through that, as a pillar does, and what is wholly over the water, as a
    /// landing stage is, is solid by itself, and there is only what lies beneath it.
    fn beneath(&self, place: Vec2, high: f32) -> Option<f32> {
        let from = high + FREE;
        let mut best = self.grounds.height(place).filter(|high| high.is_finite());
        if best.is_some_and(|high| high >= from) {
            return best;
        }
        let at = Vec3::new(place.x, from, place.y);
        for thing in self.over(place).filter(|thing| thing.bounds.min.y < high && !holds(thing, at)) {
            if let Some((down, _)) = thing.shape.ray(&thing.iso, at, Vec3::NEG_Y, DEEPEST) {
                best = Some(best.map_or(from - down, |had| had.max(from - down)));
            }
        }
        best
    }

    /// Where something solid stands between two places on a level, if anything does.
    fn between(&self, from: Vec2, to: Vec2, high: f32) -> Option<Vec2> {
        let way = to - from;
        let far = way.length();
        let (at, along) = (Vec3::new(from.x, high, from.y), Vec3::new(way.x, 0.0, way.y) / far);
        let (low, top) = (from.min(to), from.max(to));
        let near = |thing: &&Thing| {
            let (least, most) = (thing.bounds.min, thing.bounds.max);
            least.y <= high && most.y >= high && least.x <= top.x && most.x >= low.x && least.z <= top.y && most.z >= low.y
        };
        let first = self.things.iter().filter(near).filter_map(|thing| thing.shape.ray(&thing.iso, at, along, far)).map(|(t, _)| t).min_by(f32::total_cmp);
        first.map(|t| from + way * (t / far))
    }
}

/// How far out water may go: a round that is a little uneven, as ponds are.
#[derive(Clone, Copy, Debug)]
struct Rim {
    half: f32,
    seed: u32,
}

impl Rim {
    fn at(&self, way: Vec2) -> f32 {
        // Small ones are rounder, as a dug hole is.
        let much = 0.2 * smoothstep(4.0, 24.0, self.half * 2.0);
        self.half * (1.0 - much * (0.5 + 0.5 * (fractal2(way * 0.9 + 7.3, 0, 2, 0.5, self.seed.wrapping_add(311)) * 2.2).clamp(-1.0, 1.0)))
    }

    /// How far beyond it a place is, counted from the middle: less than nought within.
    fn beyond(&self, from_middle: Vec2) -> f32 {
        from_middle.length() - self.at(from_middle.normalize_or(Vec2::X))
    }
}

/// The edge of water, and the bank that is put up there if nothing else holds it.
#[derive(Clone, Copy, Debug)]
struct Edge {
    level: f32,
    middle: Vec2,
    rim: Rim,
    /// How steep the bank is within, and how round its crest.
    slope: f32,
    round: f32,
}

impl Edge {
    /// How high the bank is so far beyond the edge of the round, whatever the ground is.
    fn profile(&self, beyond: f32) -> f32 {
        let slope = if beyond < 0.0 { self.slope } else { WITHOUT };
        let steeper = (beyond - STEEPENS_FROM).max(0.0);
        self.level + FREE - slope * ((beyond * beyond + self.round * self.round).sqrt() - self.round) - STEEPENS * steeper * steeper
    }

    /// The bank and the ground it stands on as one, the one going over into the other.
    fn over(&self, beyond: f32, floor: f32) -> f32 {
        let (bank, eases) = (self.profile(beyond), EASES * (self.round / 1.6));
        let meets = (eases - (bank - floor).abs()).max(0.0);
        bank.max(floor) + meets * meets / (4.0 * eases.max(1e-3))
    }

    /// Whether the bank is any higher than its ground there.
    fn stands_over(&self, beyond: f32, floor: f32) -> bool {
        self.over(beyond, floor) > floor
    }

    /// How high it all is at a place, its bed and its bank, on ground that is so high there; and none
    /// where it leaves that as it is.
    fn bed(&self, place: Vec2, floor: impl FnOnce() -> Option<f32>) -> Option<f32> {
        let beyond = self.rim.beyond(place - self.middle);
        if beyond >= WIDEST {
            return None;
        }
        let floor = floor().unwrap_or(self.level - TALLEST);
        (beyond < 0.0 || self.stands_over(beyond, floor)).then(|| self.over(beyond, floor) + LINED)
    }
}

/// What is put down.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Wanted {
    /// Where its entity is.
    pub at: Vec3,
    pub across: f32,
    pub deep: f32,
    pub seed: u32,
    pub banks: bool,
}

/// Places in rows from a corner, and how high the ground is at each.
struct Rows {
    corner: Vec2,
    step: f32,
    side: usize,
    floor: Vec<f32>,
    /// The same where there is any ground, and no end to it where none was found.
    bottom: Vec<f32>,
    /// Whether there is water.
    wet: Vec<bool>,
}

impl Rows {
    fn place(&self, x: usize, z: usize) -> Vec2 {
        self.corner + Vec2::new(x as f32, z as f32) * self.step
    }

    fn nearest(&self, place: Vec2) -> Option<usize> {
        let at = ((place - self.corner) / self.step).round();
        let most = self.side as f32;
        (at.x >= 0.0 && at.y >= 0.0 && at.x < most && at.y < most).then(|| at.y as usize * self.side + at.x as usize)
    }

    /// Whether there would be room for water, and none has come there. Of a place where there is no
    /// room the ones round it tell.
    fn is_dry(&self, n: usize, edge: &Edge) -> bool {
        let open = |n: usize| self.floor[n] < edge.level - THIN;
        let within = |x: usize, z: usize| edge.rim.beyond(self.place(x, z) - edge.middle) < 0.0;
        if self.wet[n] || open(n) {
            return !self.wet[n];
        }
        let (x, z) = (n % self.side, n / self.side);
        let round = |at: usize| at.saturating_sub(1)..(at + 2).min(self.side);
        round(z).any(|z| round(x).any(|x| within(x, z) && open(z * self.side + x) && !self.wet[z * self.side + x]))
    }

    /// Those next to one that have water.
    fn beside(&self, n: usize) -> impl Iterator<Item = usize> + '_ {
        let (x, z, side) = ((n % self.side) as i32, (n / self.side) as i32, self.side as i32);
        let all = [(x + 1, z), (x - 1, z), (x, z + 1), (x, z - 1)];
        all.into_iter().filter(move |(x, z)| (0..side).contains(x) && (0..side).contains(z)).map(move |(x, z)| (z * side + x) as usize).filter(|n| self.wet[*n])
    }

    fn floor_at(&self, place: Vec2) -> f32 {
        let at = ((place - self.corner) / self.step).clamp(Vec2::ZERO, Vec2::splat(self.side as f32 - 1.001));
        let (low, part) = (at.floor(), at.fract());
        let of = |x: usize, z: usize| self.floor[(low.y as usize + z) * self.side + low.x as usize + x];
        let along = |z: usize| of(0, z) + (of(1, z) - of(0, z)) * part.x;
        along(0) + (along(1) - along(0)) * part.y
    }
}

/// The earth that is heaped up round water, on what there is.
struct Earth {
    edge: Edge,
    rows: Arc<Rows>,
    level: Level,
}

impl Earth {
    /// What it lies on.
    fn floor(&self, place: Vec2) -> Option<f32> {
        self.level.beneath(place, self.edge.level)
    }

    /// How high it is at a place, and none where there is none of it.
    fn bed(&self, place: Vec2) -> Option<f32> {
        self.edge.bed(place, || self.floor(place)).filter(|_| !self.is_shut_off(place))
    }

    /// Whether a wall is between a place and the water, as where a house stands in the round of a
    /// pond or at the foot of its bank.
    fn is_shut_off(&self, place: Vec2) -> bool {
        let (edge, rows) = (&self.edge, &self.rows);
        let away = place - edge.middle;
        let beyond = edge.rim.beyond(away);
        // The nearest there would be water, but for that.
        let inner = place - away.normalize_or_zero() * (beyond + rows.step * 1.5).max(0.0);
        if rows.nearest(inner).is_some_and(|n| rows.is_dry(n, edge)) {
            return true;
        }
        // From one side and from the other too, or in the thing itself: behind a tree and round it
        // there is no gap.
        let high = edge.level - 0.01;
        let aside = away.perp().normalize_or_zero() * 1.2;
        let hidden = |from: Vec2| self.level.between(from, place, high).is_some();
        beyond > 0.0 && [inner, inner + aside, inner - aside].into_iter().all(hidden) && !self.level.over(place).any(|thing| holds(thing, Vec3::new(place.x, high, place.y)))
    }
}

/// Water that has found its level.
pub(super) struct Filled {
    pub level: f32,
    edge: Edge,
    rows: Arc<Rows>,
    /// Its bank and its bed, about its middle and its level, if it has a bank.
    pub solid: Option<Arc<Field>>,
    /// How deep it is where it is deepest.
    pub deepest: f32,
}

/// What of it is seen and stood on, about its middle at the height of its level.
pub(super) struct Made {
    pub sheet: Mesh,
    pub bank: Option<Mesh>,
}

impl Filled {
    pub fn new(wanted: &Wanted, level: Level) -> (Self, Made) {
        let (middle, stands) = (Vec2::new(wanted.at.x, wanted.at.z), wanted.at.y + wanted.deep);
        let rim = Rim { half: wanted.across * 0.5, seed: wanted.seed };
        let many = (wanted.across / APART).ceil().clamp(8.0, MOST);
        let (side, step) = (many as usize + 1, wanted.across / many);
        let mut rows = Rows { corner: middle - wanted.across * 0.5, step, side, floor: Vec::with_capacity(side * side), bottom: Vec::with_capacity(side * side), wet: vec![false; side * side] };
        // Where there is nothing at all it is as if there were a bottom not far down, over which it
        // stands only as far as a bank holds it.
        let none = wanted.at.y - 1.0;
        for z in 0..side {
            for x in 0..side {
                let floor = level.under(rows.place(x, z), stands);
                rows.floor.push(floor.unwrap_or(none).max(stands - DEEPEST));
                rows.bottom.push(floor.unwrap_or(f32::NEG_INFINITY));
            }
        }
        let open = |rows: &Rows, n: usize| rows.floor[n] < stands - THIN;
        let within = |rows: &Rows, x: usize, z: usize| rim.beyond(rows.place(x, z) - middle) < 0.0;

        // From its middle outward, or from the nearest place there is room for it.
        let from_middle = |n: usize| (Vec2::new((n % side) as f32, (n / side) as f32) - many * 0.5).length_squared();
        let first = (0..side * side).filter(|n| open(&rows, *n) && within(&rows, n % side, n / side)).min_by(|a, b| from_middle(*a).total_cmp(&from_middle(*b)));
        let mut reaches = false;
        // Where a wall stops it, its edge is drawn into the wall and not beyond it.
        let mut stopped: Vec<Option<Vec2>> = vec![None; side * side];
        let mut next = VecDeque::from_iter(first);
        first.iter().for_each(|n| rows.wet[*n] = true);
        while let Some(n) = next.pop_front() {
            let (x, z) = (n % side, n / side);
            for (dx, dz) in [(1i32, 0i32), (-1, 0), (0, 1), (0, -1), (1, 1), (1, -1), (-1, 1), (-1, -1)] {
                let (to_x, to_z) = (x as i32 + dx, z as i32 + dz);
                if to_x < 0 || to_z < 0 || to_x >= side as i32 || to_z >= side as i32 {
                    reaches = true;
                    continue;
                }
                let (to_x, to_z) = (to_x as usize, to_z as usize);
                let to = to_z * side + to_x;
                if rows.wet[to] {
                    continue;
                }
                let (here, there) = (rows.place(x, z), rows.place(to_x, to_z));
                if let Some(wall) = level.between(here, there, stands - 0.01) {
                    stopped[to].get_or_insert(wall + (there - here).normalize() * 0.04);
                    continue;
                }
                if !open(&rows, to) {
                    continue;
                }
                if !within(&rows, to_x, to_z) {
                    reaches = true;
                } else if dx == 0 || dz == 0 {
                    rows.wet[to] = true;
                    next.push_back(to);
                }
            }
        }
        let deepest = (0..side * side).filter(|n| rows.wet[*n]).map(|n| stands - rows.floor[n]).fold(0.0, f32::max);
        let slope = WITHIN.max((wanted.deep + FREE) / (rim.half * 0.55).max(0.05));
        let edge = Edge { level: stands, middle, rim, slope, round: (rim.half * 0.12).min(1.6) };
        let rows = Arc::new(rows);
        let earth = Arc::new(Earth { edge, rows: rows.clone(), level });
        let mut own = Self { level: stands, edge, rows, solid: None, deepest };
        let banked = reaches && wanted.banks;
        let made = Made { sheet: own.sheet(&stopped, banked), bank: banked.then(|| own.bank(&earth)) };
        own.solid = banked.then(|| {
            // Where it goes into the ground it is under that, and what is under the ground there, or
            // beside the bank, has nothing to do with it: the ground may be the roof of a house.
            let own = earth.clone();
            let field = Field::new(SQUARES.min(rim.half * 0.1), move |away: Vec2| {
                let place = middle + away;
                own.bed(place).or_else(|| Some(own.floor(place)? - 0.3)).unwrap_or(stands - 1000.0) - stands
            });
            let field = field.lying_on(move |away: Vec2| {
                let place = middle + away;
                earth.bed(place).map(|_| earth.floor(place).unwrap_or(stands - TALLEST) - stands)
            });
            // As much of it as is soon asked for is there before anyone does.
            let blocks = ((rim.half + 8.0) / (field.step() * BLOCK as f32)).ceil().min(8.0) as i32;
            for z in -blocks..blocks {
                for x in -blocks..blocks {
                    field.block(IVec2::new(x, z));
                }
            }
            Arc::new(field)
        });
        (own, made)
    }

    /// Whether there is water over or under a place, which its ground or its bank may be higher than.
    pub fn is_at(&self, place: Vec2) -> bool {
        let Some(n) = self.rows.nearest(place) else { return false };
        let within = self.edge.rim.beyond(place - self.edge.middle) < 0.0;
        if self.rows.wet[n] {
            return within;
        }
        // Between a place that has some and one the ground is higher at, there is some still.
        self.rows.floor[n] >= self.level - THIN && self.rows.beside(n).next().is_some() && within
    }

    /// Whether a height is over its bed at a place that has water, or in that, and not beneath it.
    pub fn is_over_bed(&self, place: Vec2, high: f32) -> bool {
        let Some(n) = self.rows.nearest(place) else { return true };
        let lowest = self.rows.beside(n).chain([n]).map(|n| self.rows.bottom[n]).fold(f32::INFINITY, f32::min);
        // Between the places that were asked it may be lower than at any of them.
        high >= lowest - 0.2 - self.rows.step * 0.5
    }

    /// How high its bed is at a place, or its bank, as far as those go.
    pub(super) fn bed(&self, place: Vec2, base: Option<f32>) -> Option<f32> {
        if let Some(solid) = &self.solid {
            let beyond = self.edge.rim.beyond(place - self.edge.middle);
            let floor = base.unwrap_or_else(|| self.rows.floor_at(place));
            return (beyond < 0.0 || beyond < WIDEST && self.edge.stands_over(beyond, floor)).then(|| solid.there(place - self.edge.middle)).flatten().map(|high| high + self.level);
        }
        self.is_at(place).then(|| base.unwrap_or_else(|| self.rows.floor_at(place)))
    }

    /// The water itself, as red deep as it is: what lies in it goes by that, see `Water`.
    fn sheet(&self, stopped: &[Option<Vec2>], banked: bool) -> Mesh {
        let edge = &self.edge;
        let rows = &self.rows;
        let mut mesh = Mesh::default();
        let mut own = vec![u32::MAX; rows.wet.len()];
        let mut corner = |mesh: &mut Mesh, n: usize| {
            if own[n] == u32::MAX {
                let mut at = rows.place(n % rows.side, n / rows.side) - edge.middle;
                // What lies in it is looked for no further down than this says: where nothing is
                // known of the bottom it is not to be taken for a shallow one.
                let mut deep = if rows.bottom[n].is_finite() { self.level - rows.floor[n] } else { DEEPEST };
                if !rows.wet[n] {
                    if let Some(wall) = stopped[n] {
                        at = wall - edge.middle;
                    }
                    deep = deep.min(-0.05);
                }
                // Out to the crest of a bank and no further.
                let beyond = edge.rim.beyond(at);
                if beyond > 0.0 {
                    at *= 1.0 - beyond / at.length();
                }
                if banked {
                    deep = self.level - edge.over(beyond.min(0.0), self.level - deep);
                }
                own[n] = mesh.vertices.len() as u32;
                mesh.vertices.push(Vertex { color: [deep, 0.0, 0.0], ..Vertex::new(Vec3::new(at.x, 0.0, at.y), Vec3::Y, at) });
            }
            own[n]
        };
        for z in 0..rows.side - 1 {
            for x in 0..rows.side - 1 {
                let n = z * rows.side + x;
                let square = [n, n + 1, n + rows.side, n + rows.side + 1];
                if square.iter().any(|n| rows.wet[*n]) {
                    let [a, b, c, d] = square.map(|n| corner(&mut mesh, n));
                    mesh.indices.extend([a, c, b, b, c, d]);
                }
            }
        }
        mesh
    }

    /// A ring of earth round it, and the bed it holds.
    fn bank(&self, earth: &Earth) -> Mesh {
        const INNER: usize = 12;
        const OUTER: usize = 12;
        const BED: usize = 6;
        let (edge, level) = (&self.edge, &earth.level);
        let round = (edge.rim.half * std::f32::consts::TAU / 0.7).ceil().clamp(40.0, 320.0) as usize;
        let floor = |away: Vec2| level.under(edge.middle + away, self.level + FREE).unwrap_or(self.level - TALLEST);
        let beneath = |away: Vec2| earth.floor(edge.middle + away).unwrap_or(self.level - TALLEST);
        let mut points: Vec<Vec3> = Vec::new();
        // Where there is none of it.
        let mut shut: Vec<bool> = Vec::new();
        let across = BED + INNER + OUTER;
        for n in 0..round {
            let way = Vec2::from_angle(std::f32::consts::TAU * n as f32 / round as f32);
            let crest = edge.rim.at(way);
            // How far the bank goes before it is in the ground.
            let foot = |outward: f32, most: f32| {
                let by = (edge.rim.half * 0.02).clamp(0.05, 0.3);
                let mut far = 0.0;
                while far < most && edge.stands_over(far * outward, floor(way * (crest + far * outward))) {
                    far += by;
                }
                far.min(most)
            };
            let (inner, outer) = (foot(-1.0, crest * 0.8), foot(1.0, WIDEST));
            for k in 0..=across {
                let (away, lies) = if k < BED {
                    (((crest - inner) * (k as f32 / BED as f32)).max(crest * 0.004), LINED)
                } else if k <= BED + INNER {
                    (crest - inner * (1.0 - (k - BED) as f32 / INNER as f32), LINED)
                } else {
                    let part = (k - BED - INNER) as f32 / OUTER as f32;
                    (crest + outer.max(0.05) * part, if k == across { -0.2 } else { LINED })
                };
                let at = way * away;
                let own = if k < BED { beneath(at) } else { edge.over(away - crest, beneath(at)) };
                points.push(Vec3::new(at.x, own + lies - self.level, at.y));
                shut.push(earth.is_shut_off(edge.middle + at));
            }
        }
        let mut mesh = Mesh::default();
        let wide = across + 1;
        for (n, at) in points.iter().enumerate() {
            let (turn, k) = (n / wide, n % wide);
            let of = |turn: usize, k: usize| points[(turn % round) * wide + k];
            let along = of(turn, (k + 1).min(across)) - of(turn, k.saturating_sub(1));
            let aside = of(turn + 1, k) - of(turn + round - 1, k);
            let up = aside.cross(along).normalize_or(Vec3::Y);
            let up = if up.y < 0.0 { -up } else { up };
            // Dark where it is wet: under water, and a hand over it.
            let damp = smoothstep(0.16, 0.02, at.y);
            let mut corner = Vertex::new(*at, up, Vec2::new(at.x, at.z));
            corner.color = [1.0 - 0.45 * damp, 1.0 - 0.42 * damp, 1.0 - 0.38 * damp];
            mesh.vertices.push(corner);
        }
        for turn in 0..round {
            let beside = (turn + 1) % round;
            for k in 0..across {
                let (a, b, c, d) = ((turn * wide + k) as u32, (turn * wide + k + 1) as u32, (beside * wide + k) as u32, (beside * wide + k + 1) as u32);
                if ![a, b, c, d].iter().any(|n| shut[*n as usize]) {
                    mesh.indices.extend([a, c, b, b, c, d]);
                }
            }
        }
        mesh
    }
}

/// The ground as water has made it: its bed, its bank, and the water over it. It lies on the ground
/// that was there.
pub(super) struct Laid {
    pub grounds: Grounds,
    pub filled: Arc<Filled>,
}

impl Ground for Laid {
    fn height(&self, place: Vec2) -> Option<f32> {
        if !place.is_finite() || (place - self.filled.edge.middle).length() > self.filled.edge.rim.half + WIDEST {
            return None;
        }
        self.filled.bed(place, self.grounds.height(place))
    }

    fn water(&self, place: Vec2) -> Option<f32> {
        self.filled.is_at(place).then_some(self.filled.level)
    }

    fn kind(&self, place: Vec2) -> (GroundKind, f32) {
        let own = self.grounds.at(place);
        let beyond = self.filled.edge.rim.beyond(place - self.filled.edge.middle);
        if self.filled.solid.is_some() && own.is_none_or(|own| self.filled.edge.stands_over(beyond, own.height)) {
            // What grows on the land grows up the bank from without.
            return (GroundKind::Soil, own.map_or(0.0, |own| own.grass) * smoothstep(0.1, 1.6, beyond));
        }
        own.map_or((GroundKind::Floor, 0.0), |own| (own.kind, own.grass))
    }

    fn lies_on_others(&self) -> bool {
        true
    }
}

/// How far the sea is made fine about whoever looks, and how large its squares are there; and how
/// far off it is asked how deep it is. Beyond that nobody can tell.
const NEAR: f32 = 48.0;
const FINE: f32 = 2.0;
const ASKED: f32 = 160.0;

/// The sea about a place, out to `far`: fine near by, and coarser further off.
pub(super) fn sea(middle: Vec2, high: f32, far: f32, level: &Level) -> Mesh {
    let mut away = vec![0.0f32];
    let mut step = FINE;
    while let Some(last) = away.last().copied().filter(|last| *last < far) {
        if last >= NEAR {
            step *= 1.22;
        }
        away.push((last + step).min(far));
    }
    let line: Vec<f32> = away.iter().skip(1).rev().map(|away| -away).chain(away.iter().copied()).collect();
    let mut mesh = Mesh::default();
    for z in &line {
        for x in &line {
            let at = Vec2::new(*x, *z);
            let floor = (at.abs().max_element() < ASKED).then(|| level.under(middle + at, high)).flatten();
            let deep = floor.map_or(DEEPEST, |floor| high - floor).clamp(-DEEPEST, DEEPEST);
            mesh.vertices.push(Vertex { color: [deep, 0.0, 0.0], ..Vertex::new(Vec3::new(*x, 0.0, *z), Vec3::Y, at) });
        }
    }
    let side = line.len() as u32;
    for z in 0..side - 1 {
        for x in 0..side - 1 {
            let a = z * side + x;
            mesh.indices.extend([a, a + side, a + 1, a + 1, a + side, a + side + 1]);
        }
    }
    mesh
}
