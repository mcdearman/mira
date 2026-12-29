//! The ground in pieces: squares of a planet's charts, each cut in four again and again, large
//! ones far from the eye and small ones near it, all of as many places. One is made by a thread
//! of its own from [`Land`] alone, with the light its hills and hollows shut out worked in.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex, OnceLock},
};

use mira::{
    glam::{DVec2, DVec3, Vec2, Vec3},
    render::{Mesh, Vertex},
};

use crate::{
    globe::{Frame, Spot},
    land::{Land, Stand},
    noise::{lerp, seen, smoothstep},
};

/// How finely the ground is cut: the same for every piece there is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fineness {
    /// Squares along a piece's side: some number of eights.
    pub across: usize,
    /// How near, in its own sizes, a piece may be before it is cut in four because its shape asks
    /// for it, and how much of that shape may be missed, as a part of the distance.
    pub near_rough: f64,
    pub missed: f64,
}

impl Fineness {
    /// About one point of a picture 1080 high is missed.
    pub const DESK: Self = Self { across: 64, near_rough: 2.0, missed: 0.002 };
    /// The same of one some 400 high, in a quarter of the triangles.
    pub const PHONE: Self = Self { across: 32, near_rough: 1.7, missed: 0.007 };
}

static FINENESS: OnceLock<Fineness> = OnceLock::new();

/// Settles it, before the first piece is made.
pub fn cut_so(fineness: Fineness) {
    let _ = FINENESS.set(fineness);
}

fn fineness() -> Fineness {
    *FINENESS.get_or_init(|| Fineness::DESK)
}

/// Places beyond its edge that it knows of, to know which way it faces there.
const B: usize = 3;
/// How many times a side may be cut for the smallest pieces: their squares are then some 13
/// to 15 centimetres on every planet.
pub const SMALLEST: f64 = 7.5;

/// Which piece: a side of the globe, how often that has been cut, and which of those it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Key {
    pub side: u8,
    pub level: u8,
    pub x: u32,
    pub y: u32,
}

impl Key {
    pub fn root(side: u8) -> Self {
        Self { side, level: 0, x: 0, y: 0 }
    }

    pub fn parts(self) -> [Self; 4] {
        [(0, 0), (1, 0), (0, 1), (1, 1)].map(|(x, y)| Self { side: self.side, level: self.level + 1, x: self.x * 2 + x, y: self.y * 2 + y })
    }

    /// Metres along a side, and its corner on the chart.
    pub fn size(self, land: &Land) -> f64 {
        land.globe.half() * 2.0 / (1u64 << self.level) as f64
    }

    pub fn corner(self, land: &Land) -> DVec2 {
        DVec2::new(self.x as f64, self.y as f64) * self.size(land) - land.globe.half()
    }

    pub fn middle(self, land: &Land) -> Spot {
        Spot::new(self.side, self.corner(land) + self.size(land) * 0.5)
    }

    /// The piece of a level that a spot is in.
    pub fn of(land: &Land, spot: Spot, level: u8) -> Self {
        let count = 1u64 << level;
        let size = land.globe.half() * 2.0 / count as f64;
        let c = |x: f64| (((x + land.globe.half()) / size).floor().max(0.0) as u64).min(count - 1) as u32;
        Self { side: spot.side, level, x: c(spot.at.x), y: c(spot.at.y) }
    }

    /// The level whose pieces are nearest to a size, and no larger than it by a half.
    pub fn level_of(land: &Land, size: f64) -> u8 {
        (land.globe.half() * 2.0 / size).log2().round().max(0.0) as u8
    }

    pub fn smallest(land: &Land) -> u8 {
        (land.globe.half() * 2.0 / SMALLEST).log2().floor() as u8
    }
}

/// After how many metres the textures of the ground begin again: a whole piece of some level,
/// so that no piece has the seam in it.
pub fn period(land: &Land) -> f64 {
    Key { level: Key::level_of(land, 4800.0), ..Key::root(0) }.size(land)
}

/// What choosing the pieces to draw needs to know of one that is made.
#[derive(Clone, Copy, Debug)]
pub struct Shape {
    /// Its middle, from the planet's, and how far it reaches from there.
    pub middle: DVec3,
    pub reach: f64,
    /// How far it is from what it would be if it were finer, in metres: all but a tenth of it
    /// is nearer than that.
    pub rough: f32,
}

/// A piece, made and not yet drawn.
pub struct Piece {
    pub key: Key,
    pub shape: Shape,
    /// Both in the planet's own axes, about the piece's middle.
    pub ground: Mesh,
    pub water: Option<Mesh>,
}

/// The land seen from above, coarse, for what is worked out over long distances: how much sky a
/// place sees, and whether a mountain stands between it and the sun. Made as it is asked for.
pub struct Relief {
    land: Land,
    squares: [Mutex<HashMap<(i8, u8, i32, i32), Arc<Vec<f32>>>>; 16],
}

const SQUARE: i32 = 32;

impl Relief {
    pub fn new(land: Land) -> Self {
        Self { land, squares: std::array::from_fn(|_| Mutex::default()) }
    }

    fn square(&self, level: i8, side: u8, x: i32, y: i32) -> Arc<Vec<f32>> {
        let shelf = &self.squares[(x.wrapping_mul(7) ^ y.wrapping_mul(13) ^ level as i32) as usize % 16];
        if let Some(square) = shelf.lock().unwrap().get(&(level, side, x, y)) {
            return square.clone();
        }
        let every = 2f64.powi(level as i32);
        let first = DVec2::new(x as f64, y as f64) * SQUARE as f64 * every;
        let square: Vec<f32> = (0..(SQUARE + 1) * (SQUARE + 1)).map(|i| self.land.height(Spot::new(side, first + DVec2::new((i % (SQUARE + 1)) as f64, (i / (SQUARE + 1)) as f64) * every), every as f32)).collect();
        let square = Arc::new(square);
        let mut shelf = shelf.lock().unwrap();
        // It is only a help: what is no longer near is forgotten with the rest.
        if shelf.len() > 1500 {
            shelf.clear();
        }
        shelf.insert((level, side, x, y), square.clone());
        square
    }
}

/// Looks things up in a relief, one after another near to each other.
struct Looker<'a> {
    relief: &'a Relief,
    side: u8,
    held: HashMap<(i8, i32, i32), Arc<Vec<f32>>>,
    /// How far apart the places are that ask: nothing much nearer than that is looked at.
    cell: f32,
}

impl Looker<'_> {
    fn high(&mut self, level: i8, at: DVec2) -> f32 {
        let q = at / 2f64.powi(level as i32);
        let base = q.floor();
        let f = (q - base).as_vec2();
        let (x, y) = (base.x as i32, base.y as i32);
        let (sx, sy) = (x.div_euclid(SQUARE), y.div_euclid(SQUARE));
        let square = self.held.entry((level, sx, sy)).or_insert_with(|| self.relief.square(level, self.side, sx, sy));
        let i = (y.rem_euclid(SQUARE) * (SQUARE + 1) + x.rem_euclid(SQUARE)) as usize;
        let row = SQUARE as usize + 1;
        lerp(lerp(square[i], square[i + 1], f.x), lerp(square[i + row], square[i + row + 1], f.x), f.y)
    }

    /// How high the skyline stands from a place in one direction, as a slope.
    fn skyline(&mut self, from: DVec2, high: f32, way: Vec2, (first, last): (f32, f32), times: f32) -> f32 {
        let (mut away, mut most) = (first, 0.0f32);
        while away < last {
            if away < self.cell * 4.0 {
                away *= times;
                continue;
            }
            let level = (away / 5.0).log2().round().max(0.0) as i8;
            most = most.max((self.high(level, from + (way * away).as_dvec2()) - high) / away);
            away *= times;
        }
        most
    }

    /// How much of the sky is open over a place, 0 to 1.
    fn open(&mut self, from: DVec2, high: f32) -> f32 {
        let shut: f32 = (0..8)
            .map(|k| {
                let s = self.skyline(from, high, Vec2::from_angle(k as f32 * std::f32::consts::FRAC_PI_4 + 0.3), (7.0, 250.0), 2.4);
                s / (1.0 + s * s).sqrt()
            })
            .sum();
        1.0 - shut / 8.0
    }

    /// How much of the sun is seen from a place, 0 to 1: `sun` is toward it, by the chart.
    fn sunlit(&mut self, from: DVec2, high: f32, sun: Vec3) -> f32 {
        let level = Vec2::new(sun.x, sun.z);
        let up = sun.y / level.length().max(1e-4);
        if up > 3.0 {
            return 1.0;
        }
        let s = self.skyline(from, high + 1.0, level.normalize_or(Vec2::X), (9.0, 2500.0), 1.23);
        smoothstep(up + 0.035, up - 0.025, s)
    }
}

impl Piece {
    /// Makes one. `sun` is toward the sun, in the planet's own axes.
    pub fn make(land: &Land, relief: &Relief, sun: DVec3, key: Key) -> Self {
        let across = fineness().across;
        let line = across + 1 + 2 * B;
        let size = key.size(land);
        let corner = key.corner(land);
        let every = size / across as f64;
        let cell = every as f32;
        let at = |i: usize, j: usize| corner + DVec2::new(i as f64 - B as f64, j as f64 - B as f64) * every;
        let middle_spot = key.middle(land);
        let middle = land.globe.way(middle_spot) * (land.globe.radius + land.height(middle_spot, cell) as f64);

        let stands: Vec<Stand> = (0..line * line).map(|i| land.stand(Spot::new(key.side, at(i % line, i / line)), cell)).collect();
        let ways: Vec<DVec3> = (0..line * line).map(|i| land.globe.way(Spot::new(key.side, at(i % line, i / line)))).collect();
        let place = |way: DVec3, high: f32| (way * (land.globe.radius + high as f64) - middle).as_vec3();
        let mut places: Vec<Vec3> = stands.iter().zip(&ways).map(|(stand, way)| place(*way, stand.high)).collect();

        // The way the ground faces, from the places round each.
        let facing = |places: &[Vec3]| -> Vec<Vec3> {
            (0..line * line)
                .map(|k| {
                    let (i, j) = (k % line, k / line);
                    let of = |i: usize, j: usize| places[j * line + i];
                    let x = of((i + 1).min(line - 1), j) - of(i.saturating_sub(1), j);
                    let y = of(i, (j + 1).min(line - 1)) - of(i, j.saturating_sub(1));
                    y.cross(x).normalize_or(ways[k].as_vec3())
                })
                .collect()
        };
        let mut normals = facing(&places);

        // Steep faces are pushed out and in along the way they face, by the beds in them.
        let worn = seen(6.0, cell);
        if worn > 0.0 {
            let mut any = false;
            for k in 0..line * line {
                let (up, n) = (ways[k].as_vec3(), normals[k]);
                let steep = smoothstep(0.78, 0.4, n.dot(up));
                if steep > 0.0 && stands[k].rock > 0.0 {
                    let spot = Spot::new(key.side, at(k % line, k / line));
                    let out = (n - up * n.dot(up)).normalize_or_zero();
                    places[k] += out * (land.ledge(spot, stands[k].high) * steep * worn).clamp(-cell * 1.4, cell * 1.4);
                    any = true;
                }
            }
            if any {
                normals = facing(&places);
            }
        }

        // The sky and the sun that hills shut out, at fewer places than the ground has.
        const LOOKS: usize = 8;
        let upright = Frame::standing(&land.globe, middle_spot, 0.0, 0.0);
        let sun = (upright.turn.transpose() * sun).as_vec3();
        let looked: Vec<(f32, f32)> = if cell < 260.0 && sun.y > -0.2 {
            let mut looker = Looker { relief, side: key.side, held: HashMap::new(), cell };
            (0..(LOOKS + 1) * (LOOKS + 1))
                .map(|k| {
                    let (i, j) = (k % (LOOKS + 1) * (across / LOOKS) + B, k / (LOOKS + 1) * (across / LOOKS) + B);
                    let high = stands[j * line + i].high;
                    (looker.open(at(i, j), high), looker.sunlit(at(i, j), high, sun))
                })
                .collect()
        } else {
            vec![(1.0, 1.0); (LOOKS + 1) * (LOOKS + 1)]
        };
        let looked = |i: usize, j: usize| {
            let (x, y) = (i as f32 * LOOKS as f32 / across as f32, j as f32 * LOOKS as f32 / across as f32);
            let (a, b) = ((x as usize).min(LOOKS - 1), (y as usize).min(LOOKS - 1));
            let (f, g) = (x - a as f32, y - b as f32);
            let of = |a: usize, b: usize| looked[b * (LOOKS + 1) + a];
            let mix = |of: &dyn Fn(usize, usize) -> f32| lerp(lerp(of(a, b), of(a + 1, b), f), lerp(of(a, b + 1), of(a + 1, b + 1), f), g);
            (mix(&|a, b| of(a, b).0), mix(&|a, b| of(a, b).1))
        };

        // Where its textures begin, counted from the seam before it.
        let every_metres = period(land);
        let first = if size <= every_metres * 1.5 { corner - (corner / every_metres).floor() * every_metres } else { DVec2::ZERO };
        let mut ground = Mesh::default();
        let mut rough = Vec::with_capacity((across + 1) * (across + 1));
        for j in 0..=across {
            for i in 0..=across {
                let k = (j + B) * line + i + B;
                let (p, n) = (places[k], normals[k]);
                // A cleft sees less of the sky than the face it is in.
                let hollow = |by: usize| {
                    let row = by * line;
                    ((places[k - by] + places[k + by] + places[k - row] + places[k + row]) * 0.25 - p).dot(n) / (by as f32 * cell)
                };
                let shut = (hollow(1) + hollow(3)) * smoothstep(0.05, 0.4, cell) * smoothstep(200.0, 20.0, cell);
                let (open, sunlit) = looked(i, j);
                let stand = &stands[k];
                rough.push(((places[k - 1] + places[k + 1]) * 0.5 - p).length().max(((places[k - line] + places[k + line]) * 0.5 - p).length()));
                let uv = first + DVec2::new(i as f64, j as f64) * every;
                ground.vertices.push(Vertex {
                    position: p.into(),
                    normal: (n * (1.0 + sunlit)).into(),
                    uv: uv.as_vec2().into(),
                    // Under water, how deep it is goes on from how wet it is at the shore.
                    color: [stand.rock, stand.water.filter(|water| *water > stand.high).map_or(stand.wet - stand.rubble, |water| 1.0 + water - stand.high), open * (1.0 - (shut * 1.1).clamp(0.0, 0.62))],
                });
            }
        }
        let row = across as u32 + 1;
        for j in 0..across as u32 {
            for i in 0..across as u32 {
                let v = j * row + i;
                let (a, b, c, d) = (v, v + 1, v + row, v + row + 1);
                // Cut the shorter way, so that no fold is bridged.
                let of = |k: u32| Vec3::from(ground.vertices[k as usize].position);
                if of(a).distance_squared(of(d)) < of(b).distance_squared(of(c)) {
                    ground.indices.extend([a, d, b, a, c, d]);
                } else {
                    ground.indices.extend([a, c, b, b, c, d]);
                }
            }
        }
        // A skirt hangs from its edges, which hides what shows between it and a coarser one.
        rough.sort_unstable_by(f32::total_cmp);
        let (most, rough) = (rough[rough.len() - 1], rough[rough.len() * 9 / 10]);
        let deep = (size / 40.0).max(most as f64 * 2.0) as f32;
        let edges: [Vec<u32>; 4] = [
            (0..=across as u32).collect(),
            (0..=across as u32).map(|i| across as u32 * row + across as u32 - i).collect(),
            (0..=across as u32).map(|j| (across as u32 - j) * row).collect(),
            (0..=across as u32).map(|j| j * row + across as u32).collect(),
        ];
        for edge in edges {
            let hem = ground.vertices.len() as u32;
            for k in &edge {
                let mut vertex = ground.vertices[*k as usize];
                let (i, j) = ((k % row) as usize, (k / row) as usize);
                let down = ways[(j + B) * line + i + B].as_vec3() * deep;
                vertex.position = (Vec3::from(vertex.position) - down).into();
                ground.vertices.push(vertex);
            }
            for w in 0..across as u32 {
                let (a, b) = (edge[w as usize], edge[w as usize + 1]);
                ground.indices.extend([a, b, hem + w, b, hem + w + 1, hem + w]);
            }
        }

        let water = Self::water(land, key, &stands, &ways, middle, first);
        let reach = ground.vertices.iter().map(|v| Vec3::from(v.position).length_squared()).fold(0.0, f32::max).sqrt() as f64;
        Self { key, shape: Shape { middle, reach, rough }, ground, water }
    }

    /// Its water, where there is any over the ground or near it.
    fn water(land: &Land, key: Key, stands: &[Stand], ways: &[DVec3], middle: DVec3, first: DVec2) -> Option<Mesh> {
        let across = fineness().across;
        let line = across + 1 + 2 * B;
        let of = |i: usize, j: usize| &stands[(j + B) * line + i + B];
        let over = |i: usize, j: usize| of(i, j).water.map_or(-9.0, |water| water - of(i, j).high);
        let shows = |i: usize, j: usize| over(i, j) > -0.02;
        // Out at sea a few squares are enough.
        let open = (0..=across).step_by(4).all(|j| (0..=across).step_by(4).all(|i| over(i, j) > 4.0));
        let step = if open { 8 } else { 1 };
        let mut numbers = vec![u32::MAX; (across + 1) * (across + 1)];
        let mut mesh = Mesh::default();
        let every = key.size(land) / across as f64;
        for j in (0..across).step_by(step) {
            for i in (0..across).step_by(step) {
                let corners = [(i, j), (i + step, j), (i, j + step), (i + step, j + step)];
                if !corners.iter().any(|(i, j)| shows(*i, *j)) || corners.iter().any(|(i, j)| of(*i, *j).water.is_none()) {
                    continue;
                }
                let [a, b, c, d] = corners.map(|(i, j)| {
                    let number = &mut numbers[j * (across + 1) + i];
                    if *number == u32::MAX {
                        let way = ways[(j + B) * line + i + B];
                        let level = of(i, j).water.unwrap();
                        let deep = over(i, j);
                        *number = mesh.vertices.len() as u32;
                        mesh.vertices.push(Vertex {
                            position: (way * (land.globe.radius + level as f64) - middle).as_vec3().into(),
                            normal: way.as_vec3().into(),
                            uv: (first + DVec2::new(i as f64, j as f64) * every).as_vec2().into(),
                            // How deep it is, for whoever says what colour that makes it.
                            color: [deep, 0.0, 0.0],
                        });
                    }
                    *number
                });
                mesh.indices.extend([a, c, b, b, c, d]);
            }
        }
        (!mesh.indices.is_empty()).then_some(mesh)
    }
}

/// How near, in its own sizes, a piece may be before it is cut in four.
const NEAR: f64 = 0.9;

/// Which pieces to draw, seen from a place on or over the planet, given which are made; and
/// which to make next, each with how much it is wanted: the least number first. What is drawn
/// covers the whole planet with none on another, as long as the six largest are made.
pub fn choose(land: &Land, eye: DVec3, smallest: u8, made: &dyn Fn(Key) -> Option<Shape>) -> (Vec<Key>, Vec<(f32, Key)>) {
    let (mut draw, mut ask) = (Vec::new(), Vec::new());
    for side in 0..6 {
        let root = Key::root(side);
        if made(root).is_some() {
            cut(land, eye, smallest, made, root, &mut draw, &mut ask);
        } else {
            ask.push((-1.0, root));
        }
    }
    (draw, ask)
}

/// Whether all of a piece is beyond the planet's edge, seen from a place on or over it.
pub fn beyond(land: &Land, eye: DVec3, shape: &Shape) -> bool {
    // Nothing on any of the worlds stands higher, and little of them lies lower.
    const TALL: f64 = 9000.0;
    const LOW: f64 = 500.0;
    let level = land.globe.radius - LOW;
    let edge = |from: f64| (level / from.max(level)).acos();
    let far = eye.angle_between(shape.middle) - shape.reach / land.globe.radius * 1.1;
    far > edge(eye.length()) + edge(land.globe.radius + TALL)
}

fn cut(land: &Land, eye: DVec3, smallest: u8, made: &dyn Fn(Key) -> Option<Shape>, key: Key, draw: &mut Vec<Key>, ask: &mut Vec<(f32, Key)>) {
    let shape = made(key).expect("only pieces that are made are looked at");
    let size = key.size(land);
    let away = (eye.distance(shape.middle) - shape.reach * 0.9).max(size * 0.02);
    let close = size / away;
    let fine = fineness();
    let finer = key.level < smallest && (close > 1.0 / NEAR || (close > 1.0 / fine.near_rough && shape.rough as f64 > fine.missed * away));
    if !finer {
        draw.push(key);
        return;
    }
    let parts = key.parts();
    if parts.iter().all(|part| made(*part).is_some()) {
        for part in parts {
            cut(land, eye, smallest, made, part, draw, ask);
        }
    } else {
        ask.extend(parts.into_iter().filter(|part| made(*part).is_none()).map(|part| ((away / size) as f32 - (shape.rough as f64 / away) as f32 * 40.0, part)));
        draw.push(key);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{land::HOME, worlds::Choice};

    fn land(world: usize) -> Land {
        Land::new(Choice { world, late: false, seed: 0 })
    }

    fn eye(land: &Land, spot: Spot, over: f64) -> DVec3 {
        land.globe.way(spot) * (land.globe.radius + land.height(spot, 0.0) as f64 + over)
    }

    /// Where a piece would be, without making it.
    fn guess(land: &Land, key: Key) -> Shape {
        let size = key.size(land);
        Shape { middle: land.globe.way(key.middle(land)) * land.globe.radius, reach: size * 0.71, rough: 0.0 }
    }

    #[test]
    fn what_is_drawn_covers_the_planet_once_whatever_is_made() {
        let land = land(0);
        let smallest = Key::smallest(&land);
        for over in [2.0, 900.0, 3.0e6] {
            let eye = eye(&land, Spot::new(1, DVec2::new(1234.0, -4.0e6)), over);
            let mut made: std::collections::HashSet<Key> = (0..6).map(Key::root).collect();
            let mut rounds = 0;
            loop {
                let (draw, ask) = choose(&land, eye, smallest, &|key| made.contains(&key).then(|| guess(&land, key)));
                let whole: f64 = draw.iter().map(|key| 0.25f64.powi(key.level as i32)).sum();
                assert!((whole - 6.0).abs() < 1e-9, "{whole} sides drawn of six");
                let set: std::collections::HashSet<Key> = draw.iter().copied().collect();
                for key in &draw {
                    let mut up = *key;
                    while up.level > 0 {
                        up = Key { level: up.level - 1, x: up.x / 2, y: up.y / 2, ..up };
                        assert!(!set.contains(&up), "one on another");
                    }
                }
                if ask.is_empty() {
                    println!("{over} m up: {} pieces", draw.len());
                    assert!(draw.len() < 700, "{}", draw.len());
                    break;
                }
                // Only a few at a time, as they come.
                made.extend(ask.iter().take(7).map(|(_, key)| *key));
                rounds += 1;
                assert!(rounds < 2000);
            }
        }
    }

    #[test]
    fn nothing_that_can_be_seen_is_beyond_the_edge() {
        let mut dice = crate::noise::Dice::new(8);
        for world in 0..4 {
            let land = land(world);
            let round = land.globe.radius;
            let mut left_out = 0;
            for _ in 0..4000 {
                let eye = eye(&land, Spot::new(0, DVec2::ZERO), [2.0, 3000.0, 2.0e5, 1.2e6][dice.roll() as usize % 4]);
                let way = DVec3::new(dice.between(-1.0, 1.0) as f64, dice.between(-1.0, 1.0) as f64, dice.between(-1.0, 1.0) as f64).normalize();
                let spot = land.globe.spot(way);
                let shape = guess(&land, Key::of(&land, spot, dice.roll() as u8 % 9));
                let top = way * (round + land.height(spot, 500.0) as f64);
                // Whether the line from the eye to the top there goes clear of the planet.
                let along = (top - eye).normalize();
                let nearest = (-eye.dot(along)).clamp(0.0, top.distance(eye));
                let seen = (eye + along * nearest).length() > round - 100.0;
                let hidden = beyond(&land, eye, &shape);
                assert!(!(seen && hidden), "world {world}: {spot:?}");
                left_out += hidden as u32;
            }
            assert!(left_out > 800, "world {world}: {left_out} of 4000 left out");
        }
    }

    #[test]
    fn pieces_beside_each_other_meet() {
        let across = fineness().across;
        for world in 0..4 {
            let land = land(world);
            let relief = Relief::new(land);
            let sun = DVec3::new(0.3, 0.5, 0.8).normalize();
            let level = Key::level_of(&land, 40.0);
            // In open country, and over the edge from one chart to the next.
            for spot in [Spot::new(0, DVec2::new(150.0, 90.0)), Spot::new(0, DVec2::new(land.globe.half() - 1.0, 777.0))] {
                let key = Key::of(&land, spot, level);
                let one = Piece::make(&land, &relief, sun, key);
                let beside = Key::of(&land, land.globe.beside(key.middle(&land), DVec2::X * key.size(&land)), level);
                assert_ne!(key, beside);
                let other = Piece::make(&land, &relief, sun, beside);
                let edge = |piece: &Piece| -> Vec<DVec3> { piece.ground.vertices[..(across + 1) * (across + 1)].iter().map(|v| piece.shape.middle + Vec3::from(v.position).as_dvec3()).collect() };
                let (one, other) = (edge(&one), edge(&other));
                for j in 0..=across {
                    let p = one[j * (across + 1) + across];
                    let near = other.iter().map(|q| q.distance(p)).fold(f64::MAX, f64::min);
                    // The charts' own squares do not meet corner to corner, but they are close.
                    let most = if key.side == beside.side { 0.002 } else { 2.0 };
                    assert!(near < most, "world {world}, from {key:?} to {beside:?}: {near} m apart at {j}");
                }
            }
        }
    }

    #[test]
    fn a_piece_faces_up_and_says_how_rough_it_is() {
        let across = fineness().across;
        for world in 0..4 {
            let land = land(world);
            let relief = Relief::new(land);
            for (size, spot) in [(9.0, HOME), (300.0, Spot::new(0, DVec2::new(400.0, 300.0))), (3.0e5, Spot::new(2, DVec2::new(1.0e6, 1.0e5)))] {
                let key = Key::of(&land, spot, Key::level_of(&land, size));
                let started = std::time::Instant::now();
                let piece = Piece::make(&land, &relief, DVec3::new(0.3, 0.5, 0.8).normalize(), key);
                let first = started.elapsed().as_secs_f64() * 1e3;
                let started = std::time::Instant::now();
                Piece::make(&land, &relief, DVec3::new(0.3, 0.5, 0.8).normalize(), key);
                println!("world {world}, {size} m: {first:.1} ms at first, then {:.1} ms, rough {:.2}, water {}", started.elapsed().as_secs_f64() * 1e3, piece.shape.rough, piece.water.is_some());
                let up = land.globe.way(key.middle(&land)).as_vec3();
                let verts = &piece.ground.vertices;
                assert!(verts.iter().all(|v| v.position.iter().chain(&v.normal).chain(&v.color).all(|x| x.is_finite())));
                for t in piece.ground.indices[..across * across * 6].as_chunks::<3>().0 {
                    let [a, b, c] = t.map(|i| Vec3::from(verts[i as usize].position));
                    let n = (b - a).cross(c - a);
                    let own = Vec3::from(verts[t[0] as usize].normal);
                    assert!(n.length() < 1e-9 || n.normalize().dot(up) > -0.95, "it faces {n}, not {own}");
                }
                assert!((0.999..=2.001).contains(&Vec3::from(verts[0].normal).length()));
            }
        }
    }
}
