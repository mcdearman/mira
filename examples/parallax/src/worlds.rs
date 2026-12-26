//! Where the ship goes: four worlds, each at two times. A world's hills come from its seed
//! and nothing else, so the same place stands there at both of them, older.

use mira::{
    glam::{Quat, Vec2, Vec3},
    prelude::*,
    render::{LodLevel, Lods, Mesh, Surface},
};

use crate::{
    case, crag,
    grass::{Meadow, MeadowSpec},
    lith,
    noise::{fractal2, lerp, on_every_core, ridged2, smoothstep, Dice},
    shapes::{stone, turned, vertex, PI, TAU},
    sky::{Clouds, Neighbour, SkySpec},
    textures::{self, Maps},
};

/// Which world, and when.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Choice {
    /// 0 the Downs, 1 Kharis, 2 Ansa, 3 one that is on no chart.
    pub world: usize,
    pub late: bool,
    /// For the uncharted ones.
    pub seed: u32,
}

pub const WORLDS: usize = 4;

impl Choice {
    /// Whether one would step out at the same place and time. A seed is only for the uncharted.
    pub fn same(&self, other: Self) -> bool {
        *self == Self { seed: if self.world == 3 { other.seed } else { self.seed }, ..other }
    }

    pub fn place(&self) -> String {
        match self.world {
            0 => "The Downs, Earth".into(),
            1 => "Kharis".into(),
            2 => "Ansa, moon of Orrin".into(),
            _ => format!("Uncharted {:04}", self.seed % 10_000),
        }
    }

    pub fn time(&self) -> &'static str {
        match (self.world, self.late) {
            (0, false) => "2400 BC, a morning in June",
            (0, true) => "Five billion years on",
            (1, false) => "The age of water",
            (1, true) => "The age of dust",
            (2, false) => "First winter",
            (2, true) => "The thaw",
            (_, false) => "Early",
            (_, true) => "Late",
        }
    }

    /// Which globe stands over the desk for it: see `globe.wgsl`.
    pub fn globe(&self) -> u32 {
        if self.world == 3 { 0 } else { self.world as u32 * 2 + 1 + self.late as u32 }
    }

    /// The seed of its land.
    fn ground(&self) -> u32 {
        [101, 211, 307, self.seed.wrapping_mul(7919).wrapping_add(13)][self.world]
    }
}

/// How the land lies.
#[derive(Clone, Copy, Debug)]
pub struct Land {
    pub choice: Choice,
    seed: u32,
    /// For uncharted ones: how it is mixed of the rest.
    lot: [f32; 6],
}

/// Terraces and pools, on Kharis: how high one is over the next.
const TERRACE: f32 = 0.52;

impl Land {
    pub fn new(choice: Choice) -> Self {
        let mut dice = Dice::new(choice.ground());
        Self { choice, seed: choice.ground(), lot: std::array::from_fn(|_| dice.unit()) }
    }

    /// Red mesas that close in the pools, lower in the way one looks out of the ship.
    fn cliffs(&self, p: Vec2, high: f32) -> crag::Crag {
        if p.length() < 40.0 {
            return crag::Crag::default();
        }
        let shape = |p: Vec2| {
            let r = p.length();
            let ahead = smoothstep(0.55, 0.95, p.y / r.max(1.0)) * smoothstep(20.0, 60.0, r) * smoothstep(900.0, 500.0, r);
            fractal2(p / 230.0, 0, 3, 0.5, self.seed + 40) + smoothstep(45.0, 300.0, r) * 0.55 - 0.32 - ahead * 0.45
        };
        // None comes nearer the ship than this.
        let clear = p.length() - 92.0 - 22.0 * fractal2(p / 70.0, 0, 2, 0.5, self.seed + 41);
        crag::mesas(p, high, shape, clear, self.seed)
    }

    /// Which terrace a place is on and how far across it, from its outer lip.
    fn terrace(&self, p: Vec2) -> (f32, f32) {
        let r = (p - Vec2::new(0.0, -1.0)).length();
        let bend = fractal2(p / 24.0, 0, 4, 0.5, self.seed + 30) * 1.7 + fractal2(p / 6.5, 0, 3, 0.5, self.seed + 31) * 0.32;
        let s = 0.42 - (p.y - 3.0) * 0.12 + bend;
        let s = lerp(0.42, s, smoothstep(5.0, 15.0, r));
        let s = s.max(-9.0);
        (s.floor(), s - s.floor())
    }

    /// Whether a place on Kharis is too far off for its terraces to be made one by one.
    fn far_steps(&self, p: Vec2) -> f32 {
        smoothstep(38.0, 62.0, p.length()) * if self.terrace(p).0 > -8.5 { 1.0 } else { 0.0 }
    }

    /// How high a mountain stands at a place, and how much of a rib it is, not a gully.
    fn mountains(&self, p: Vec2, from: f32, high: f32) -> (f32, f32) {
        let there = smoothstep(from, from * 4.4, p.length());
        if there <= 0.0 {
            return (0.0, 0.0);
        }
        let (h, rib, steep) = crag::alps(p, self.seed + 50);
        let steep = smoothstep(0.5, 1.0, steep * high * there);
        (h * high * there + if steep > 0.0 { crag::blocky(p, self.seed + 80) * steep } else { 0.0 }, rib)
    }

    /// The height of the ground, in metres over the foot of the ship.
    pub fn height(&self, p: Vec2) -> f32 {
        let r = (p - Vec2::new(0.0, -1.2)).length();
        // Level where the ship stands.
        let clear = smoothstep(3.2, 12.0, r);
        // And the great shapes keep off a way further.
        let far = smoothstep(10.0, 90.0, (p - Vec2::new(0.0, 14.0)).length());
        let n = |size: f32, octaves: u32, k: u32| fractal2(p / size, 0, octaves, 0.5, self.seed + k);
        let bumps = n(7.0, 4, 1) * 0.16 * clear;
        match (self.choice.world, self.choice.late) {
            (0, late) => {
                let hills = n(190.0, 5, 2) * 26.0 * far + n(1100.0, 4, 3) * 110.0 * smoothstep(150.0, 900.0, r);
                // The ring's bank and ditch, worn away by the second time.
                let ring = (p - RING).length();
                let bank = 0.5 * (-((ring - 26.0) / 2.0).powi(2)).exp() - 0.55 * (-((ring - 29.5) / 1.6).powi(2)).exp();
                if late {
                    hills * 0.72 + bumps * 0.5 + bank * 0.12 + n(30.0, 3, 6) * 0.35 * clear
                } else {
                    // A gap in it toward the ship.
                    let gap = smoothstep(3.0, 6.0, (p.x - 0.0).abs()).max(smoothstep(20.0, 24.0, p.y));
                    hills + bumps * 0.7 + bank * gap
                }
            }
            (1, false) => {
                let (k, f) = self.terrace(p);
                let deep = smoothstep(7.0, 13.0, r);
                let lip = 0.06 * smoothstep(0.0, 0.05, f) * smoothstep(0.2, 0.09, f);
                let floor = k * TERRACE + deep * (lip - 0.24 * smoothstep(0.1, 0.3, f) * (0.7 + 0.5 * n(9.0, 2, 8)));
                let wall = smoothstep(0.9, 1.0, f);
                // Far off the steps are finer than the land is made of: a slope stands for them.
                let stepped = lerp(floor, (k + 1.0) * TERRACE, wall);
                lerp(stepped, (k + f) * TERRACE, self.far_steps(p)) + self.cliffs(p, 88.0).high + bumps * 0.3 * smoothstep(60.0, 90.0, r)
            }
            (1, true) => {
                let (k, f) = self.terrace(p);
                let old = (k + lerp(smoothstep(0.55, 1.0, f), f, self.far_steps(p))) * TERRACE * 0.9;
                let wind = Vec2::new(0.86, 0.5);
                let along = p.dot(wind) / 42.0 + n(75.0, 3, 9) * 1.3 + n(20.0, 2, 10) * 0.12;
                let f = along - along.floor();
                let dune = if f < 0.74 { smoothstep(0.0, 1.0, f / 0.74) } else { 1.0 - smoothstep(0.0, 1.0, (f - 0.74) / 0.26) };
                let dunes = dune * 5.2 * (0.55 + 0.6 * n(130.0, 2, 11)).max(0.0) * far;
                let cliffs = self.cliffs(p, 74.0).high;
                old.max(-1.5 + dunes * 0.5) * 0.8 + dunes * (1.0 - smoothstep(4.0, 25.0, cliffs)) + cliffs
            }
            (2, late) => {
                let peaks = self.mountains(p, 150.0, if late { 350.0 } else { 410.0 }).0;
                let ridges = (ridged2(p / 30.0, 0, 4, 0.5, self.seed + 12) - 0.55).max(0.0).powi(2) * 9.0;
                if late {
                    n(30.0, 5, 13) * 2.3 * smoothstep(4.0, 22.0, r) + ridges * 0.5 * clear + bumps * 1.6 + peaks + 0.12 * clear
                } else {
                    n(60.0, 4, 14) * 1.6 * smoothstep(4.0, 30.0, r) + ridges * clear * 0.9 + bumps * 0.6 + peaks
                }
            }
            (_, late) => {
                let [hilly, cliffy, wet, ..] = self.lot;
                let worn = if late { 0.7 } else { 1.0 };
                let hills = n(150.0, 5, 15) * lerp(4.0, 34.0, hilly) * far;
                let cliffs = if cliffy > 0.55 { self.cliffs(p, 60.0 + 60.0 * hilly).high } else { 0.0 };
                let peaks = if cliffy < 0.45 { self.mountains(p, 190.0, 150.0 + 300.0 * hilly).0 } else { 0.0 };
                (hills + cliffs + peaks) * worn + n(24.0, 4, 16) * (0.6 + wet) * smoothstep(4.0, 20.0, r) + bumps
            }
        }
    }

    /// Where to stand to look at rock: `away` metres before the foot of the steepest face that
    /// the sun is on, not too far from the ship. From there, and toward what.
    pub fn before_a_face(&self, away: f32, sun: Vec3) -> (Vec3, Vec3) {
        let toward = Vec2::new(sun.x, sun.z).normalize_or(Vec2::Y);
        let mut best = (0.0, Vec2::Y, 100.0);
        for i in 0..96 {
            let way = Vec2::from_angle(i as f32 * TAU / 96.0);
            let lit = (0.25 - way.dot(toward)).max(0.02);
            for j in 0..72 {
                let r = 70.0 + j as f32 * 4.0;
                let h = |r: f32| self.height(way * r);
                let rise = h(r + 14.0) - h(r);
                let worth = rise.min(40.0) * lit / (1.0 + r / 260.0);
                // Not from within the ship.
                if h(r) > 8.0 && worth > best.0 && (r - away).abs() > 16.0 {
                    best = (worth, way, r);
                }
            }
        }
        let (_, way, r) = best;
        let (eye, face) = (way * (r - away), way * (r + 6.0));
        let from = Vec3::new(eye.x, self.height(eye) + 1.8, eye.y);
        (from, Vec3::new(face.x, lerp(from.y, self.height(face), 0.6), face.y))
    }

    /// The level of the water at a place, wherever there is ground enough under it.
    pub fn water(&self, p: Vec2) -> Option<f32> {
        match (self.choice.world, self.choice.late) {
            (1, false) => {
                let (k, _) = self.terrace(p);
                let low = 0.035 + 0.12 * smoothstep(0.1, 0.5, fractal2(p / 13.0, 0, 2, 0.5, self.seed + 33));
                Some((k * TERRACE - low - self.far_steps(p) * 1.5).max(-9.0 * TERRACE + 0.6))
            }
            (2, true) => Some(-0.42),
            (3, false) if self.lot[2] > 0.35 => Some(-0.55),
            (3, true) if self.lot[2] > 0.75 => Some(-0.7),
            _ => None,
        }
    }

    /// How much rock shows, how wet it is, and how much of it is rubble.
    fn cover(&self, p: Vec2, h: f32) -> Vec3 {
        let above = self.water(p).map_or(9.0, |w| h - w);
        let shore = smoothstep(0.35, 0.0, above);
        let n = fractal2(p / 11.0, 0, 4, 0.5, self.seed + 60) * 0.5 + 0.5;
        let mesa = |high: f32| {
            let c = self.cliffs(p, high);
            (c.bare.max(c.rubble), c.rubble)
        };
        let ((rock, rubble), wet) = match (self.choice.world, self.choice.late) {
            (0, false) => ((0.0, 0.0), 0.12),
            (0, true) => ((smoothstep(0.55, 0.8, n) * 0.35, 0.0), 0.0),
            (1, false) => (mesa(88.0), shore * 0.8),
            (1, true) => (mesa(74.0), 0.0),
            (2, false) => ((smoothstep(0.72, 0.9, n) * 0.3, 0.0), 0.0),
            (2, true) => ((n * 0.16 + smoothstep(20.0, 60.0, h) * 0.6, smoothstep(12.0, 40.0, h) * 0.6), (0.2 + shore * 0.8 + smoothstep(0.5, 0.8, 1.0 - n) * 0.35).min(1.0)),
            _ if self.lot[1] > 0.55 => (mesa(60.0 + 60.0 * self.lot[0]), shore * 0.8),
            _ => ((smoothstep(0.5, 0.85, n) * 0.5 + smoothstep(8.0, 30.0, h) * 0.3, 0.0), shore * 0.8),
        };
        // The terraces are steep and yet not of the hills' rock: all else that is steep, is.
        let least = if (self.choice.world, self.choice.late) == (1, false) { 0.0 } else { 0.1 };
        Vec3::new(f32::max(rock, least), wet, rubble)
    }

    /// Whether its rock was laid down in beds, and stands as mesas.
    fn bedded(&self) -> bool {
        match self.choice.world {
            2 => false,
            3 => self.lot[1] > 0.55,
            _ => true,
        }
    }

    /// How far a bed stands out of a steep face at a height, in metres.
    fn ledge(&self, at: Vec3) -> f32 {
        let bedded = if self.bedded() { 1.0 } else { 0.0 };
        let broken = crate::noise::fractal3(at / 7.0, 3, 0.55, self.seed + 70);
        // The beds dip a little, and are bent.
        let y = at.y + at.x * 0.03 - at.z * 0.021 + fractal2(Vec2::new(at.x, at.z) / 160.0, 0, 2, 0.5, self.seed + 71) * 5.0;
        (crag::bed(y, self.seed + 72) - 0.5) * 1.9 * bedded + broken * lerp(3.2, 1.7, bedded)
    }
}

/// The middle of the stone ring on the Downs.
pub const RING: Vec2 = Vec2::new(0.0, 25.0);

/// How the land is made up of a mesh: rings about the ship, each a little wider than the last.
/// The country beyond `OUT` is made finer, and its rings are drawn in to where it is steep, so
/// that a cliff far off has as many of them up its face as its height in the eye is worth.
const SPOKES: usize = 512;
const RINGS: usize = 380;
const NEAR: f32 = 0.6;
const FAR: f32 = 5200.0;
const OUT: f32 = 46.0;
const OUT_SPOKES: usize = SPOKES * 3;
const OUT_RINGS: usize = 500;
/// Pieces it is cut into, round and outward, so that what is behind the eye is not drawn, nor
/// what is far off into the shadow maps of what is near.
const PIECES: usize = 16;
const BAND: usize = 64;
const MIDDLE: Vec2 = Vec2::new(0.0, -1.2);

fn ring_radius(j: usize) -> f32 {
    let t = j as f32 / RINGS as f32;
    // Even steps at first, then each a part of the distance.
    let near = NEAR + t * 40.0;
    near + (FAR - NEAR - 40.0) * ((t * 8.2).exp() - 1.0 - 8.2 * t) / ((8.2f32).exp() - 9.2)
}

/// Places on the land in rows, ring by ring, each ring going once round.
struct Rows {
    spokes: usize,
    at: Vec<Vec<Vec3>>,
}

impl Rows {
    /// Rings that are true circles.
    fn circles(rings: usize, spokes: usize, place: impl Fn(Vec2) -> f32 + Sync) -> Self {
        let at = on_every_core(rings + 1, |j| {
            (0..spokes)
                .map(|i| {
                    let p = MIDDLE + Vec2::from_angle(TAU * i as f32 / spokes as f32) * ring_radius(j);
                    Vec3::new(p.x, place(p), p.y)
                })
                .collect()
        });
        Self { spokes, at }
    }

    /// Rings from `OUT` on, drawn in to where the land is steep as seen from the ship.
    fn drawn_in(place: impl Fn(Vec2) -> f32 + Sync) -> Self {
        const LOOKS: usize = 860;
        let far = |k: f32| (OUT - 1.5) * (FAR / OUT).powf(k / LOOKS as f32);
        let way = |i: usize| Vec2::from_angle(TAU * i as f32 / OUT_SPOKES as f32);
        // How much each stretch of a spoke is worth: its length in the eye, along and up.
        let worth: Vec<Vec<f32>> = on_every_core(OUT_SPOKES, |i| {
            let highs: Vec<f32> = (0..=LOOKS).map(|k| place(MIDDLE + way(i) * far(k as f32))).collect();
            let rises: Vec<f32> = highs.windows(2).enumerate().map(|(k, h)| ((h[1] - h[0]).abs() / far(k as f32)).min(0.4)).collect();
            // The level parts keep a share of the rings, however many hills there are.
            let each = 1.3 / rises.iter().sum::<f32>().max(1.3);
            // And what one can walk up to has twice as many as what is far away.
            rises.iter().enumerate().map(|(k, r)| (1.0 / LOOKS as f32 + r * each) * lerp(1.0, 2.6, smoothstep(420.0, 130.0, far(k as f32)))).collect()
        });
        // Shared with the spokes on both sides, a long way round, or a ring that is drawn in on one
        // would be torn from where it lies on the next.
        const BESIDE: usize = 28;
        let spread = |from: &[Vec<f32>]| -> Vec<Vec<f32>> {
            on_every_core(OUT_SPOKES, |i| (0..LOOKS).map(|k| (0..=2 * BESIDE).map(|d| from[(i + OUT_SPOKES + d - BESIDE) % OUT_SPOKES][k]).sum::<f32>() / (2 * BESIDE + 1) as f32).collect())
        };
        let worth = spread(&spread(&worth));
        let at: Vec<Vec<Vec3>> = on_every_core(OUT_SPOKES, |i| {
            let shared = &worth[i];
            let all: f32 = shared.iter().sum();
            let (mut k, mut gone) = (0, 0.0);
            (0..=OUT_RINGS)
                .map(|j| {
                    let want = all * j as f32 / OUT_RINGS as f32;
                    while k + 1 < LOOKS && gone + shared[k] < want {
                        gone += shared[k];
                        k += 1;
                    }
                    let p = MIDDLE + way(i) * far(k as f32 + ((want - gone) / shared[k]).clamp(0.0, 1.0));
                    Vec3::new(p.x, place(p), p.y)
                })
                .collect()
        });
        Self { spokes: OUT_SPOKES, at: (0..=OUT_RINGS).map(|j| at.iter().map(|spoke| spoke[j]).collect()).collect() }
    }

    /// The way the surface faces at each place, from the places round it.
    fn normals(&self) -> Vec<Vec<Vec3>> {
        let last = self.at.len() - 1;
        on_every_core(self.at.len(), |j| {
            (0..self.spokes)
                .map(|i| {
                    let round = self.at[j][(i + 1) % self.spokes] - self.at[j][(i + self.spokes - 1) % self.spokes];
                    let out = self.at[(j + 1).min(last)][i] - self.at[j.saturating_sub(1)][i];
                    // Under an overhang it faces down.
                    round.cross(out).normalize_or(Vec3::Y)
                })
                .collect()
        })
    }

    /// Pushes steep faces out and in along the way they face, by `ledge` metres.
    fn weathered(mut self, ledge: impl Fn(Vec3) -> f32 + Sync) -> Self {
        let normals = self.normals();
        self.at = on_every_core(self.at.len(), |j| {
            (0..self.spokes)
                .map(|i| {
                    let (p, n) = (self.at[j][i], normals[j][i]);
                    let steep = smoothstep(0.78, 0.4, n.y);
                    if steep <= 0.0 || j == 0 {
                        return p;
                    }
                    // No further than the mesh is fine, or it would fold.
                    let beside = p.distance(self.at[j][(i + 1) % self.spokes]);
                    p + Vec3::new(n.x, 0.0, n.z).normalize_or_zero() * (ledge(p) * steep).clamp(-beside * 1.4, beside * 1.4)
                })
                .collect()
        });
        self
    }

    /// The mesh, cut into pieces. `look` gives a place's colour, and two numbers in place of
    /// where its texture is.
    fn cut(&self, look: impl Fn(Vec3, Vec3) -> (Vec3, Vec2) + Sync) -> Vec<Mesh> {
        let normals = self.normals();
        let looks: Vec<Vec<(Vec3, Vec2)>> = on_every_core(self.at.len(), |j| {
            (0..self.spokes)
                .map(|i| {
                    let (p, n) = (self.at[j][i], normals[j][i]);
                    let (mut color, more) = look(p, n);
                    // A cleft sees less of the sky than the face it is in.
                    let hollow = |by: usize| {
                        let (a, b) = (self.at[j][(i + by) % self.spokes], self.at[j][(i + self.spokes - by) % self.spokes]);
                        ((a + b) * 0.5 - p).dot(n) / a.distance(b).max(0.01)
                    };
                    color.z *= 1.0 - ((hollow(1) + hollow(3) + hollow(7)) * 0.75).clamp(0.0, 0.7);
                    (color, more)
                })
                .collect()
        });
        let wide = self.spokes / PIECES;
        let bands = (self.at.len() - 1).div_ceil(BAND);
        on_every_core(PIECES * bands, |k| {
            let (piece, first) = (k % PIECES, k / PIECES * BAND);
            let last = (first + BAND).min(self.at.len() - 1);
            let mut mesh = Mesh::default();
            for j in first..=last {
                for i in 0..=wide {
                    let i = (piece * wide + i) % self.spokes;
                    let (color, more) = looks[j][i];
                    vertex(&mut mesh, self.at[j][i], normals[j][i], more);
                    mesh.vertices.last_mut().unwrap().color = color.into();
                }
            }
            let across = wide as u32 + 1;
            for j in 0..(last - first) as u32 {
                for i in 0..wide as u32 {
                    let v = j * across + i;
                    // Cut the shorter way, so that no fold is bridged.
                    let at = |k: u32| mesh.vertices[k as usize].position[1];
                    let (a, b, c, d) = (v, v + 1, v + across, v + across + 1);
                    if (at(a) - at(d)).abs() < (at(b) - at(c)).abs() {
                        mesh.indices.extend([a, b, d, a, d, c]);
                    } else {
                        mesh.indices.extend([a, b, c, b, d, c]);
                    }
                }
            }
            mesh
        })
    }
}

/// The land seen from above, coarse: for what is worked out over long distances, which are how
/// much sky a place sees and whether a mountain stands between it and the sun.
struct Relief {
    high: Vec<f32>,
}

impl Relief {
    const SIDE: usize = 768;
    const REACH: f32 = 2600.0;

    /// Finer in the middle: a place is as the square of its distance in the picture.
    fn spot(c: f32) -> f32 {
        c * (0.12 + 0.88 * c.abs()) * Self::REACH
    }

    fn cell(x: f32) -> f32 {
        let far = (x.abs() / Self::REACH).min(1.0);
        ((0.0144 + 3.52 * far).sqrt() - 0.12) / 1.76 * x.signum()
    }

    fn new(place: impl Fn(Vec2) -> f32 + Sync) -> Self {
        let c = |i: usize| Self::spot(i as f32 / (Self::SIDE - 1) as f32 * 2.0 - 1.0);
        Self { high: on_every_core(Self::SIDE, |j| (0..Self::SIDE).map(|i| place(Vec2::new(c(i), c(j)))).collect::<Vec<_>>()).concat() }
    }

    fn at(&self, p: Vec2) -> f32 {
        let c = |x: f32| ((Self::cell(x) * 0.5 + 0.5) * (Self::SIDE - 1) as f32).clamp(0.0, Self::SIDE as f32 - 1.001);
        let (x, y) = (c(p.x), c(p.y));
        let (i, j) = (x as usize, y as usize);
        let h = |i: usize, j: usize| self.high[j * Self::SIDE + i];
        lerp(lerp(h(i, j), h(i + 1, j), x.fract()), lerp(h(i, j + 1), h(i + 1, j + 1), x.fract()), y.fract())
    }

    /// How high the skyline stands from a place in one direction, as a slope.
    fn skyline(&self, from: Vec3, way: Vec2, first: f32, times: f32, steps: usize) -> f32 {
        let (mut away, mut most) = (first, 0.0f32);
        for _ in 0..steps {
            let p = Vec2::new(from.x, from.z) + way * away;
            most = most.max((self.at(p) - from.y) / away);
            away *= times;
        }
        most
    }

    /// How much of the sky is open over a place, 0 to 1.
    fn open(&self, from: Vec3) -> f32 {
        let shut: f32 = (0..8).map(|k| {
            let s = self.skyline(from, Vec2::from_angle(k as f32 * PI / 4.0 + 0.3), 7.0, 2.4, 5);
            s / (1.0 + s * s).sqrt()
        }).sum();
        1.0 - shut / 8.0
    }

    /// How much of the sun is seen from a place, 0 to 1.
    fn sunlit(&self, from: Vec3, sun: Vec3) -> f32 {
        let level = Vec2::new(sun.x, sun.z);
        let up = sun.y / level.length().max(1e-4);
        let s = self.skyline(from + Vec3::Y * 1.0, level.normalize_or(Vec2::X), 9.0, 1.23, 27);
        smoothstep(up + 0.035, up - 0.025, s)
    }
}

/// What is in the air.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Air {
    Clear,
    /// Pollen and gnats in the light.
    Motes,
    Snow,
    Dust,
    /// Steam from the ground.
    Steam,
}

/// How a place sounds: see `sound.rs`.
#[derive(Clone, Copy, Debug)]
pub struct Voice {
    pub wind: f32,
    pub howl: f32,
    pub water: f32,
    pub birds: f32,
}

/// What it is like underfoot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Underfoot {
    Grass,
    Stone,
    Sand,
    Snow,
    Deck,
}

/// Everything about how a place looks but its land.
pub struct Look {
    pub sky: SkySpec,
    pub fog: Fog,
    pub shafts: VolumetricLight,
    pub post: PostProcess,
    pub air: Air,
    pub voice: Voice,
    pub underfoot: Underfoot,
}

/// A world made and not yet stood in: it can be made on any thread.
pub struct Made {
    pub choice: Choice,
    pub land: Land,
    pub look: Look,
    pub environment: Environment,
    ground: Vec<Mesh>,
    ground_images: [Image; 4],
    ground_material: Material,
    water: Option<(Vec<Mesh>, Material)>,
    rock_images: Vec<[Image; 3]>,
    rocks: Vec<Rocks>,
    pub meadow: Option<Meadow>,
    /// What one walks round: places and how wide.
    pub blocks: Vec<Block>,
}

/// Stones of one kind: their shapes at each distance, and where they are.
struct Rocks {
    lods: Vec<(Mesh, f32)>,
    picture: usize,
    material: Material,
    at: Vec<Transform>,
}

/// Which entities belong to the world outside and go when it does.
pub struct Scenery;
impl Component for Scenery {}

/// The pictures of the world outside, to be let go with it.
#[derive(Default)]
pub struct Borrowed {
    images: Vec<Handle<Image>>,
    meshes: Vec<Handle<Mesh>>,
}

fn v(x: f32, y: f32, z: f32) -> Vec3 {
    Vec3::new(x, y, z)
}

impl Look {
    pub fn of(choice: Choice) -> Self {
        let sun = |level: f32, up: f32| v(level.to_radians().sin(), up.to_radians().tan(), level.to_radians().cos()).normalize();
        let blue = v(0.046, 0.108, 0.265);
        let post = |exposure: f32, contrast: f32, saturation: f32| PostProcess { exposure, contrast, saturation, bloom: 0.05, vignette: 0.32, grain: 0.1, sharpen: 0.3, taa: true, ..Default::default() };
        let shafts = |density: f32, falloff: f32| VolumetricLight { enabled: true, density, anisotropy: 0.72, height_falloff: falloff, base_height: 0.0, max_distance: 140.0 };
        match (choice.world, choice.late) {
            (0, false) => Self {
                sky: SkySpec { sun: sun(21.0, 11.0), sunlight: v(5.4, 5.3, 5.3), sun_radius: 0.0052, air: blue * 0.8, dust: 0.022, dust_color: v(1.0, 0.95, 0.9), clouds: Some(Clouds { cover: 0.36, size: 1900.0, depth: 0.55, drawn: 0.35, seed: 12 }), veil: 0.55, stars: 0.0, neighbour: None, land: v(0.09, 0.12, 0.05) },
                fog: Fog { density: 0.0016, height_falloff: 0.035, base_height: -4.0, start: 0.0 },
                shafts: shafts(0.006, 0.12),
                post: PostProcess { highlight_tint: Color::rgb(1.04, 1.0, 0.94), shadow_tint: Color::rgb(0.96, 0.99, 1.05), ..post(1.35, 1.28, 1.08) },
                air: Air::Motes,
                voice: Voice { wind: 0.35, howl: 0.0, water: 0.0, birds: 1.0 },
                underfoot: Underfoot::Grass,
            },
            (0, true) => Self {
                sky: SkySpec { sun: sun(12.0, 17.0), sunlight: v(5.0, 2.3, 0.95), sun_radius: 0.27, air: v(0.02, 0.03, 0.05), dust: 0.009, dust_color: v(1.0, 0.62, 0.42), clouds: None, veil: 0.0, stars: 0.2, neighbour: None, land: v(0.4, 0.3, 0.24) },
                fog: Fog { density: 0.0011, height_falloff: 0.01, base_height: 0.0, start: 0.0 },
                shafts: shafts(0.004, 0.03),
                post: PostProcess { highlight_tint: Color::rgb(1.03, 0.99, 0.95), ..post(1.15, 1.3, 1.0) },
                air: Air::Dust,
                voice: Voice { wind: 0.5, howl: 0.7, water: 0.0, birds: 0.0 },
                underfoot: Underfoot::Sand,
            },
            (1, false) => Self {
                sky: SkySpec { sun: sun(62.0, 34.0), sunlight: v(5.0, 4.9, 4.7), sun_radius: 0.0062, air: v(0.05, 0.1, 0.19), dust: 0.03, dust_color: v(1.0, 0.94, 0.85), clouds: Some(Clouds { cover: 0.42, size: 2300.0, depth: 0.7, drawn: 0.0, seed: 77 }), veil: 0.25, stars: 0.0, neighbour: Some(Neighbour { toward: v(-0.55, 0.42, 1.0), radius: 0.045, pale: v(0.8, 0.76, 0.7), dark: v(0.4, 0.37, 0.34), bands: 0.0, rings: None }), land: v(0.35, 0.18, 0.1) },
                fog: Fog { density: 0.0007, height_falloff: 0.006, base_height: 0.0, start: 0.0 },
                shafts: shafts(0.003, 0.05),
                post: post(0.92, 1.3, 1.08),
                air: Air::Steam,
                voice: Voice { wind: 0.2, howl: 0.0, water: 1.0, birds: 0.0 },
                underfoot: Underfoot::Stone,
            },
            (1, true) => Self {
                sky: SkySpec { sun: sun(-52.0, 11.0), sunlight: v(5.2, 4.8, 4.2), sun_radius: 0.0062, air: v(0.02, 0.034, 0.05), dust: 0.055, dust_color: v(1.0, 0.74, 0.5), clouds: None, veil: 0.2, stars: 0.0, neighbour: Some(Neighbour { toward: v(0.55, 0.62, 1.0), radius: 0.045, pale: v(0.8, 0.7, 0.6), dark: v(0.4, 0.34, 0.3), bands: 0.0, rings: None }), land: v(0.42, 0.23, 0.12) },
                fog: Fog { density: 0.0013, height_falloff: 0.012, base_height: 0.0, start: 0.0 },
                shafts: shafts(0.002, 0.05),
                post: PostProcess { highlight_tint: Color::rgb(1.04, 1.0, 0.94), shadow_tint: Color::rgb(0.97, 0.98, 1.04), ..post(1.2, 1.3, 1.02) },
                air: Air::Dust,
                voice: Voice { wind: 0.8, howl: 0.5, water: 0.0, birds: 0.0 },
                underfoot: Underfoot::Sand,
            },
            (2, late) => {
                let neighbour = Some(Neighbour { toward: v(-0.42, 0.50, 1.0), radius: 0.27, pale: v(0.78, 0.66, 0.5), dark: v(0.42, 0.27, 0.17), bands: 17.0, rings: Some((1.28, 2.35, v(0.42, 1.0, -0.22))) });
                if late {
                    Self {
                        sky: SkySpec { sun: sun(58.0, 22.0), sunlight: v(4.6, 4.6, 4.6), sun_radius: 0.004, air: v(0.04, 0.085, 0.17), dust: 0.03, dust_color: v(0.95, 0.95, 0.98), clouds: Some(Clouds { cover: 0.5, size: 2600.0, depth: 0.75, drawn: 0.15, seed: 31 }), veil: 0.35, stars: 0.0, neighbour, land: v(0.06, 0.06, 0.065) },
                        fog: Fog { density: 0.0012, height_falloff: 0.008, base_height: 0.0, start: 0.0 },
                        shafts: shafts(0.004, 0.06),
                        post: post(1.35, 1.25, 1.02),
                        air: Air::Steam,
                        voice: Voice { wind: 0.4, howl: 0.1, water: 0.8, birds: 0.0 },
                        underfoot: Underfoot::Stone,
                    }
                } else {
                    Self {
                        sky: SkySpec { sun: sun(-68.0, 13.0), sunlight: v(4.4, 4.5, 4.8), sun_radius: 0.004, air: v(0.012, 0.03, 0.075), dust: 0.007, dust_color: v(0.9, 0.95, 1.0), clouds: None, veil: 0.15, stars: 0.5, neighbour, land: v(0.55, 0.6, 0.66) },
                        fog: Fog { density: 0.0007, height_falloff: 0.006, base_height: 0.0, start: 0.0 },
                        shafts: shafts(0.0015, 0.05),
                        post: PostProcess { shadow_tint: Color::rgb(0.95, 0.99, 1.06), ..post(1.0, 1.28, 1.05) },
                        air: Air::Snow,
                        voice: Voice { wind: 0.7, howl: 0.6, water: 0.0, birds: 0.0 },
                        underfoot: Underfoot::Snow,
                    }
                }
            }
            (_, late) => {
                let mut dice = Dice::new(choice.ground() + 5);
                let hue = |d: &mut Dice| v(d.between(0.25, 1.0), d.between(0.25, 1.0), d.between(0.25, 1.0));
                let tint = hue(&mut dice);
                let air = v(0.045, 0.1, 0.2).lerp(tint * 0.14, 0.7) * if late { 0.55 } else { 1.0 };
                let star = v(5.0, dice.between(3.4, 4.9), dice.between(2.2, 5.0));
                let up = dice.between(9.0, 40.0);
                let clouds = Clouds { cover: dice.between(0.2, 0.55), size: dice.between(1300.0, 3000.0), depth: dice.between(0.4, 0.8), drawn: dice.unit() * 0.5, seed: dice.next() % 1000 };
                let clouds = (!late).then_some(clouds);
                let far = dice.between(-70.0, 70.0f32).to_radians();
                let ringed = dice.unit() > 0.45;
                let neighbour = Some(Neighbour { toward: v(far.sin(), dice.between(0.3, 0.9), far.cos()), radius: dice.between(0.05, 0.3), pale: hue(&mut dice) * 0.8, dark: hue(&mut dice) * 0.35, bands: if dice.unit() > 0.4 { dice.between(9.0, 24.0) } else { 0.0 }, rings: ringed.then(|| (1.3, dice.between(1.8, 2.5), v(dice.between(-0.6, 0.6), 1.0, dice.between(-0.4, 0.4)))) });
                let level = dice.between(-80.0, 80.0);
                Self {
                    sky: SkySpec { sun: sun(level, up), sunlight: star, sun_radius: dice.between(0.004, 0.02), air, dust: dice.between(0.02, 0.1), dust_color: Vec3::ONE.lerp(tint, 0.35), clouds, veil: dice.unit() * 0.5, stars: if late { 0.6 } else { 0.0 }, neighbour, land: v(0.25, 0.2, 0.17) },
                    fog: Fog { density: dice.between(0.0008, 0.002), height_falloff: 0.01, base_height: 0.0, start: 0.0 },
                    shafts: shafts(0.005, 0.05),
                    post: post(1.15, 1.28, 1.05),
                    air: if late { Air::Dust } else { Air::Motes },
                    voice: Voice { wind: 0.6, howl: 0.3, water: if late { 0.0 } else { 0.5 }, birds: 0.0 },
                    underfoot: if late { Underfoot::Sand } else { Underfoot::Stone },
                }
            }
        }
    }
}

/// The two materials the ground is made of, what lies on the rock, and how much.
fn ground_maps(choice: Choice, size: u32) -> (Maps, Maps, Vec3, f32) {
    let red = |size| lith::sandstone(size, v(0.52, 0.255, 0.14), v(0.27, 0.105, 0.055), 203);
    let grey = |size, pale: f32| lith::gneiss(size, v(0.165, 0.16, 0.156) * pale, v(0.05, 0.049, 0.053) * pale, 205);
    match (choice.world, choice.late) {
        (0, false) => (textures::turf(size), lith::sandstone(size, v(0.55, 0.53, 0.47), v(0.3, 0.29, 0.25), 201), v(0.05, 0.07, 0.02), 0.8),
        (0, true) => (lith::salt(size), lith::sandstone(size, v(0.5, 0.4, 0.32), v(0.24, 0.17, 0.13), 202), v(0.55, 0.47, 0.4), 0.7),
        (1, false) => (lith::travertine(size), red(size), v(0.36, 0.185, 0.1), 0.35),
        (1, true) => (textures::sand(size, v(0.5, 0.265, 0.12), 204), red(size), v(0.48, 0.26, 0.12), 0.75),
        (2, false) => (textures::ice(size, 0.72), grey(size, 1.0), v(0.8, 0.85, 0.9), 1.0),
        (2, true) => (lith::basalt(size), grey(size, 0.8), v(0.7, 0.74, 0.78), 0.12),
        (_, late) => {
            let mut dice = Dice::new(choice.ground() + 9);
            let mut hue = |low: f32, high: f32| v(dice.between(low, high), dice.between(low, high), dice.between(low, high));
            let (a, b) = (hue(0.12, 0.6), hue(0.12, 0.5));
            let first = if late { lith::salt(size) } else { textures::sand(size, a, choice.ground()) };
            let seed = choice.ground() + 1;
            (first, if Land::new(choice).bedded() { lith::sandstone(size, b, b * 0.42, seed) } else { lith::gneiss(size, b * 0.8, b * 0.32, seed) }, a, 0.6)
        }
    }
}

impl Made {
    /// Makes a world. It takes every core for a few seconds.
    pub fn new(choice: Choice, detail: u32) -> Self {
        let land = Land::new(choice);
        let look = Look::of(choice);
        let environment = look.sky.paint(detail * 4);
        let relief = Relief::new(|p| land.height(p));
        let sun = look.sky.sun;
        let dress = |at: Vec3, n: Vec3| {
            let p = Vec2::new(at.x, at.z);
            let c = land.cover(p, at.y);
            // Close by, the hollows of the ground itself.
            let around = if p.length() < 60.0 { [Vec2::X, Vec2::NEG_X, Vec2::Y, Vec2::NEG_Y].iter().map(|d| land.height(p + *d * 1.6)).sum::<f32>() / 4.0 } else { at.y };
            let open = relief.open(at) * (1.0 - ((around - at.y) * 1.1).clamp(0.0, 0.55));
            // The next buttress is too near and too narrow for the relief to know of.
            let level = Vec2::new(sun.x, sun.z);
            let shut = n.y < 0.75 && [4.0, 9.0, 19.0, 37.0].iter().any(|d| land.height(p + level.normalize_or_zero() * *d) > at.y + sun.y / level.length().max(1e-3) * d + 0.8);
            (Vec3::new(c.x, c.y, open), Vec2::new(if shut { 0.0 } else { relief.sunlit(at, sun) }, c.z))
        };
        let inner = (0..RINGS).find(|j| ring_radius(*j) > OUT).unwrap_or(RINGS);
        let mut ground = Rows::circles(inner, SPOKES, |p| land.height(p)).cut(dress);
        ground.extend(Rows::drawn_in(|p| land.height(p)).weathered(|at| land.ledge(at)).cut(dress));

        let (level, rock, settled, much) = ground_maps(choice, detail);
        let (normal, finish) = level.together(&rock);
        let ground_material = Material {
            color: Color::WHITE,
            roughness: 1.0,
            metallic: 0.0,
            normal_strength: 0.0,
            height_scale: 0.0,
            subsurface: much,
            weathering: if land.bedded() { 1.0 } else { 0.0 },
            emissive: Color::rgb(settled.x, settled.y, settled.z),
            flow: Vec2::new(1.0 / level.across, 1.0 / rock.across),
            ..Default::default()
        };
        let ground_images = [level.color(), normal, finish, rock.color()];

        let water = land.water(Vec2::ZERO).map(|_| {
            let pools = choice.world == 1;
            let rings = (0..RINGS).find(|j| ring_radius(*j) > if pools { 420.0 } else { 1800.0 }).unwrap_or(RINGS);
            let deep = if pools { v(0.03, 0.235, 0.235) } else { v(0.008, 0.03, 0.034) };
            let shallow = if pools { v(0.2, 0.42, 0.36) } else { v(0.035, 0.05, 0.045) };
            let meshes = Rows::circles(rings, SPOKES, |p| land.water(p).unwrap()).cut(|at, _| {
                let p = Vec2::new(at.x, at.z);
                (shallow.lerp(deep, smoothstep(0.0, if pools { 0.24 } else { 0.8 }, at.y - land.height(p))), p)
            });
            (meshes, Material { roughness: 0.035, waves: if pools { 0.07 } else { 0.2 }, flow: Vec2::new(0.05, 0.03), ..Default::default() })
        });

        let mut made = Self { choice, land, look, environment, ground, ground_images, ground_material, water, rock_images: vec![], rocks: vec![], meadow: None, blocks: vec![] };
        made.strew(detail);
        if choice.world == 0 && !choice.late {
            made.meadow = Some(Meadow::new(MeadowSpec::downs(), |p| land.height(p), |p| {
                let ship = (p - Vec2::new(0.0, -case::DEPTH * 0.5)).abs() - Vec2::new(case::WIDTH, case::DEPTH) * 0.5 - Vec2::splat(0.25);
                let clear = smoothstep(0.0, 0.35, ship.x.max(ship.y));
                let r = (p - RING).length();
                // Trodden short between the ship and the stones, and round the ring.
                let path = smoothstep(2.6, 0.7, (p.x - (p.y * 0.21).sin() * 0.7).abs()) * smoothstep(24.0, 18.0, p.y) * smoothstep(-0.5, 1.0, p.y);
                let within = smoothstep(17.5, 14.5, r) * 0.6;
                let short = path.max(within);
                let drift = fractal2(p / 14.0, 0, 3, 0.5, 5) * 0.5 + 0.5;
                [clear * (0.97 - path * 0.25), 0.1 + drift * 0.25 + short * 0.25, lerp(0.35 + drift * 0.65, 0.1, short), 0.5 + 0.5 * (fractal2(p / 9.0, 0, 2, 0.5, 6) * 0.9 + fractal2(p / 2.0, 0, 2, 0.5, 8) * 0.5)]
            }));
        }
        made
    }

    fn rock(&mut self, picture: usize, lods: Vec<(Mesh, f32)>, often: f32, tint: Vec3, settled: (Vec3, f32), rough: f32, at: Vec<Transform>) {
        let material = Material { color: Color::rgb(tint.x, tint.y, tint.z), roughness: rough, metallic: 0.0, normal_strength: 0.0, subsurface: settled.1, emissive: Color::rgb(settled.0.x, settled.0.y, settled.0.z), flow: Vec2::new(often, 0.0), ..Default::default() };
        self.rocks.push(Rocks { lods, picture, material, at });
    }

    /// The loose things: stones, boulders, the ring on the Downs, shards of ice.
    fn strew(&mut self, detail: u32) {
        let c = self.choice;
        let mut dice = Dice::new(c.ground() + 90);
        let (_, _, settled, much) = ground_maps(c, 8);
        let pictures = |maps: Maps| {
            let p = maps.pictures();
            [p.color, p.normal, p.finish]
        };
        // The stuff of the stones that lie about.
        let maps = match (c.world, c.late) {
            (0, _) => textures::limestone(detail),
            _ => ground_maps(c, detail).1,
        };
        let often = 1.0 / maps.across * if c.world == 0 { 1.0 } else { 1.7 };
        self.rock_images.push(pictures(maps));

        let land = self.land;
        let count = match (c.world, c.late) {
            (0, false) => 40,
            (0, true) => 420,
            (1, false) => 260,
            (1, true) => 520,
            (2, false) => 260,
            (2, true) => 900,
            _ => 600,
        };
        let heaped = if land.bedded() && c.world != 0 { 15000 } else { 0 };
        let (old, blocky) = (c.late && c.world == 0, if c.world == 0 { 0.3 } else { 0.85 });
        for kind in 0..6u32 {
            let seed = c.ground() + kind * 17;
            let shape = |splits| stone(splits, blocky, seed);
            let mut at = vec![];
            let mut put = |dice: &mut Dice, blocks: &mut Vec<Block>, p: Vec2, size: f32, deep: f32| {
                if (p.x.abs() < 3.0 + size && p.y > -4.0 && p.y < 26.0) || (c.world == 0 && (p - RING).length() < 24.0 + size) {
                    return;
                }
                let h = land.height(p);
                // Nothing lies on a wall.
                let falls = Vec2::new(land.height(p + Vec2::X * 1.5) - h, land.height(p + Vec2::Y * 1.5) - h).length() / 1.5;
                if falls > 0.85 || land.water(p).is_some_and(|w| h < w - size * 0.35) {
                    return;
                }
                let turn = Quat::from_euler(EulerRot::YXZ, dice.unit() * TAU, dice.between(-0.4, 0.4), dice.between(-0.4, 0.4));
                at.push(Transform::from_translation(v(p.x, h + size * dice.between(-0.02, 0.24) - deep * size, p.y)).with_rotation(turn).with_scale(v(1.0, dice.between(0.6, 1.0), 1.0) * size));
                if size > 0.5 && p.length() < 110.0 {
                    blocks.push(Block { at: p, wide: size * 0.5, low: h - size, top: h + size * 0.5 - deep * size, domed: true });
                }
            };
            for _ in 0..count / 6 {
                let big = dice.unit().powi(5);
                let away = 5.0 + 330.0 * dice.unit().powf(1.7) * (0.5 + big);
                let p = Vec2::from_angle(dice.unit() * TAU) * away;
                let size = lerp(0.12, 0.8, dice.unit().powi(3)) + big * 5.5 * smoothstep(18.0, 60.0, away);
                put(&mut dice, &mut self.blocks, p, size, 0.0);
            }
            // What fell from the walls lies thickest under them, the largest furthest out.
            for _ in 0..heaped / 6 {
                let p = Vec2::from_angle(dice.unit() * TAU) * dice.between(55.0, 340.0);
                let cover = land.cover(p, land.height(p));
                if cover.z > 0.25 {
                    let size = lerp(0.7, 4.8, dice.unit().powi(3)) * lerp(1.15, 0.75, cover.z);
                    put(&mut dice, &mut self.blocks, p, size, 0.12);
                }
            }
            self.rock(0, vec![(shape(5), 9.0), (shape(4), 30.0), (shape(3), 110.0), (shape(2), 900.0)], often, Vec3::ONE, (settled, much), 1.0, at);
        }

        match c.world {
            0 => self.ring(&mut dice, often, old, settled),
            2 if !c.late => self.shards(&mut dice, detail),
            _ => {}
        }
    }

    /// The stones on the Downs: a ring of uprights, with lintels on some; or, a long time
    /// after, what the wind has left of the same ones.
    fn ring(&mut self, dice: &mut Dice, often: f32, old: bool, settled: Vec3) {
        const STONES: usize = 20;
        const WIDE: f32 = 12.5;
        let moss = if old { (settled, 0.7) } else { (v(0.06, 0.085, 0.02), 0.55) };
        for i in 0..STONES {
            // They stand clear of the way in from the ship, which comes from -y.
            let a = -PI * 0.5 + TAU * (i as f32 + 0.5) / STONES as f32;
            let p = RING + Vec2::from_angle(a) * WIDE;
            let (tall, wide, thick) = (dice.between(3.3, 4.1), dice.between(1.5, 1.95), dice.between(0.85, 1.1));
            let (lean, turn, seed) = (dice.between(-0.045, 0.045), dice.between(-0.07, 0.07), dice.next());
            let capped = !matches!(i, 3 | 4 | 9 | 10 | 14 | 17);
            let gone = dice.unit();
            // Dressed square, the edges worn; much later, stumps.
            let shape = |splits: u32| {
                let mut mesh = crate::shapes::ball(splits);
                for vtx in &mut mesh.vertices {
                    let d = Vec3::from(vtx.position);
                    let power = if old { 3.0f32 } else { 6.5 };
                    let r = (d.x.abs().powf(power) + d.y.abs().powf(power) + d.z.abs().powf(power)).powf(-1.0 / power);
                    let mut q = d * r * 0.5;
                    q *= if old { v(wide * 0.8, tall * lerp(0.28, 0.6, gone), thick * 0.8) } else { v(wide, tall + 0.8, thick) };
                    // Narrower toward the top, and hollowed by weather.
                    let up = (q.y / tall + 0.5).clamp(0.0, 1.0);
                    q.x *= lerp(1.06, 0.88, up);
                    q.z *= lerp(1.06, 0.9, up);
                    let k = crate::noise::fractal3(q * 0.85, 5, 0.55, seed);
                    let grooves = crate::noise::fractal3(v(q.x * 2.6, q.y * 0.5, q.z * 2.6), 4, 0.55, seed + 3);
                    q += d * (k * if old { 0.34 } else { 0.15 } + grooves * if old { 0.16 } else { 0.07 });
                    vtx.position = q.into();
                }
                crate::shapes::smooth(&mut mesh);
                mesh
            };
            let lods = vec![(shape(6), 7.0), (shape(5), 24.0), (shape(4), 2000.0)];
            let h = self.land.height(p);
            let up = if old { tall * lerp(0.28, 0.6, gone) * 0.2 } else { tall * 0.5 - 0.35 };
            let place = Transform::from_translation(v(p.x, h + up, p.y)).with_rotation(Quat::from_rotation_y(PI * 0.5 - a + turn) * Quat::from_rotation_z(lean));
            self.rock(0, lods, often, Vec3::ONE, moss, 1.0, vec![place]);
            self.blocks.push(Block { at: p, wide: if old { wide * 0.42 } else { wide * 0.5 }, low: h - 1.0, top: if old { h + up + tall * lerp(0.28, 0.6, gone) * 0.5 } else { h + tall - 0.02 }, domed: old });
            if capped && !old {
                let b = a + PI / STONES as f32;
                let q = RING + Vec2::from_angle(b) * WIDE * (PI / STONES as f32).cos();
                let span = 2.0 * WIDE * (PI / STONES as f32).sin();
                let seed = dice.next();
                let shape = |splits: u32| {
                    let mut mesh = crate::shapes::ball(splits);
                    for vtx in &mut mesh.vertices {
                        let d = Vec3::from(vtx.position);
                        let r = (d.x.abs().powf(7.0) + d.y.abs().powf(7.0) + d.z.abs().powf(7.0)).powf(-1.0 / 7.0);
                        let q = d * r * 0.5 * v(span * 0.985, 0.82, 1.05);
                        vtx.position = (q + d * crate::noise::fractal3(q * 1.1, 5, 0.55, seed) * 0.1).into();
                    }
                    crate::shapes::smooth(&mut mesh);
                    mesh
                };
                if capped && dice.unit() > 0.12 {
                    let top = self.land.height(q) + 3.62 + 0.36;
                    // It is long: as many rounds of it side by side.
                    for k in -3..=3i32 {
                        let at = q + Vec2::from_angle(b + PI * 0.5) * span * 0.14 * k as f32;
                        self.blocks.push(Block { at, wide: 0.5, low: top - 0.4, top: top + 0.4, domed: false });
                    }
                    self.rock(0, vec![(shape(5), 24.0), (shape(4), 2000.0)], often, Vec3::ONE, moss, 1.0, vec![Transform::from_translation(v(q.x, top, q.y)).with_rotation(Quat::from_rotation_y(PI * 0.5 - b))]);
                }
            }
        }
        // One that fell, and the flat one in the middle.
        for (p, size, tilt) in [(RING + Vec2::new(5.4, 3.0), v(3.7, 0.95, 1.5), 0.07), (RING, v(2.6, 0.7, 1.3), 0.0)] {
            let size = if old { size * v(0.8, 0.6, 0.8) } else { size };
            let shape = stone(5, 0.5, dice.next());
            let at = Transform::from_translation(v(p.x, self.land.height(p) + size.y * 0.28, p.y)).with_rotation(Quat::from_rotation_y(dice.between(0.0, 3.0)) * Quat::from_rotation_z(tilt)).with_scale(size);
            self.rock(0, vec![(shape, 2000.0)], often, Vec3::ONE, moss, 1.0, vec![at]);
            let h = self.land.height(p);
            self.blocks.push(Block { at: p, wide: size.x * 0.45, low: h - 1.0, top: h + size.y * 0.74, domed: false });
        }
    }

    /// Ice pushed up out of the plain in blades.
    fn shards(&mut self, dice: &mut Dice, detail: u32) {
        let p = textures::ice(detail, 0.12).pictures();
        self.rock_images.push([p.color, p.normal, p.finish]);
        for kind in 0..5 {
            let mut shape = turned(&[Vec2::new(0.52, 0.0), Vec2::new(0.5, 0.62 + kind as f32 * 0.05), Vec2::new(0.12, 0.98), Vec2::new(0.0, 1.0)], 0.0, TAU, 5 + kind % 3);
            // Hewn faces: no vertex shared from one to the next.
            let mut flat = Mesh::default();
            for t in shape.indices.as_chunks::<3>().0 {
                let lean = |q: Vec3| q + v((q.y * 1.9 + kind as f32).sin() * 0.16, 0.0, (q.y * 1.3).cos() * 0.12);
                let [a, b, c] = t.map(|i| lean(Vec3::from(shape.vertices[i as usize].position)));
                let n = (b - a).cross(c - a).normalize_or(Vec3::Y);
                let first = vertex(&mut flat, a, n, Vec2::ZERO);
                vertex(&mut flat, b, n, Vec2::ZERO);
                vertex(&mut flat, c, n, Vec2::ZERO);
                flat.indices.extend([first, first + 1, first + 2]);
            }
            shape = flat;
            let mut at = vec![];
            for _ in 0..13 {
                let (a, away) = (dice.unit() * TAU, 16.0 + 110.0 * dice.unit().powf(1.3));
                let middle = Vec2::from_angle(a) * away;
                if middle.x.abs() < 6.0 && middle.y > 0.0 && middle.y < 60.0 {
                    continue;
                }
                for k in 0..4 {
                    let p = middle + Vec2::from_angle(dice.unit() * TAU) * k as f32 * 0.8;
                    // The plain's ice, not the mountains'.
                    let h = self.land.height(p);
                    if (self.land.height(p * 1.06) - h).abs().max((self.land.height(p + p.perp() * 0.06) - h).abs()) > 0.03 * p.length() {
                        continue;
                    }
                    let tall = dice.between(1.2, 4.8) / (1.0 + k as f32 * 0.5);
                    let turn = Quat::from_euler(EulerRot::YXZ, dice.unit() * TAU, dice.between(0.05, 0.6), 0.0);
                    at.push(Transform::from_translation(v(p.x, self.land.height(p) - 0.3, p.y)).with_rotation(turn).with_scale(v(tall * 0.3, tall, tall * 0.24)));
                    self.blocks.push(Block { at: p, wide: tall * 0.18, low: h - 1.0, top: h + tall * 0.8, domed: true });
                }
            }
            self.rock(1, vec![(shape, 900.0)], 0.4, v(0.9, 1.05, 1.1), (v(0.8, 0.85, 0.9), 0.5), 0.8, at);
        }
    }

    /// Puts it in the world. What was there before must have been cleared.
    pub fn stand(self, commands: &mut Commands, meshes: &mut Assets<Mesh>, images: &mut Assets<Image>) -> (Standing, Option<Meadow>) {
        let mut borrowed = Borrowed::default();
        let mut picture = |image: Image, borrowed: &mut Borrowed| {
            let handle = images.add(image);
            borrowed.images.push(handle);
            handle
        };
        let [color, normal, finish, other] = self.ground_images.map(|image| picture(image, &mut borrowed));
        let mut material = self.ground_material;
        (material.base_color_texture, material.normal_texture, material.metallic_roughness_texture, material.height_texture) = (Some(color), Some(normal), Some(finish), Some(other));
        for mesh in self.ground {
            let mesh = meshes.add(mesh);
            borrowed.meshes.push(mesh);
            commands.spawn((Transform::IDENTITY, Mesh3d(mesh), material, Surface::new("parallax::ground"), Scenery));
        }
        if let Some((pieces, material)) = self.water {
            for mesh in pieces {
                let mesh = meshes.add(mesh);
                borrowed.meshes.push(mesh);
                commands.spawn((Transform::IDENTITY, Mesh3d(mesh), material, Scenery, NotShadowCaster));
            }
        }
        let pictures: Vec<[Handle<Image>; 3]> = self.rock_images.into_iter().map(|three| three.map(|image| picture(image, &mut borrowed))).collect();
        for rocks in self.rocks {
            let [color, normal, finish] = pictures[rocks.picture];
            let material = Material { base_color_texture: Some(color), normal_texture: Some(normal), metallic_roughness_texture: Some(finish), ..rocks.material };
            let levels: Vec<LodLevel> = rocks
                .lods
                .into_iter()
                .map(|(mesh, max_distance)| {
                    let mesh = meshes.add(mesh);
                    borrowed.meshes.push(mesh);
                    LodLevel { mesh, material, max_distance }
                })
                .collect();
            for at in rocks.at {
                commands.spawn((at, Lods(levels.clone()), Surface::new("parallax::rock"), Scenery));
            }
        }
        let (at, light) = self.environment.sun_light();
        commands.spawn((at, light, Scenery));
        commands.insert_resource(self.environment);
        commands.insert_resource(self.look.fog);
        commands.insert_resource(self.look.shafts);
        (Standing { choice: self.choice, land: self.land, air: self.look.air, voice: self.look.voice, underfoot: self.look.underfoot, post: self.look.post, blocks: self.blocks, borrowed }, self.meadow)
    }
}

/// The world outside the door, as it stands: what the rest of the game asks about it.
pub struct Standing {
    pub choice: Choice,
    pub land: Land,
    pub air: Air,
    pub voice: Voice,
    pub underfoot: Underfoot,
    pub post: PostProcess,
    pub blocks: Vec<Block>,
    pub borrowed: Borrowed,
}

impl Borrowed {
    /// Lets the pictures and meshes go, once nothing is drawn with them.
    pub fn give_back(self, meshes: &mut Assets<Mesh>, images: &mut Assets<Image>) {
        for mesh in self.meshes {
            meshes.remove(mesh);
        }
        for image in self.images {
            images.remove(image);
        }
    }
}

/// The land's own shaders.
pub const SHADERS: [(&str, &str); 2] = [("parallax::ground", include_str!("ground.wgsl")), ("parallax::rock", include_str!("rock.wgsl"))];

/// Something that stands on the land and is in the way, as an upright round.
#[derive(Clone, Copy, Debug)]
pub struct Block {
    pub at: Vec2,
    pub wide: f32,
    /// How high its foot and its top are.
    pub low: f32,
    pub top: f32,
    /// Its top is a dome and not a flat.
    pub domed: bool,
}

impl Block {
    /// How high its top is over a place, if it is under it at all.
    pub fn over(&self, p: Vec2) -> Option<f32> {
        let r = p.distance(self.at) / self.wide;
        (r < 1.0).then(|| if self.domed { lerp(self.top - self.wide * 0.8, self.top, (1.0 - r * r).sqrt()) } else { self.top })
    }

    /// How far one is outside it: an upright of a girth and a height with its feet at `p`.
    pub fn free(&self, p: Vec3, girth: f32, tall: f32) -> f32 {
        let aside = Vec2::new(p.x, p.z).distance(self.at) - self.wide - girth;
        aside.max(p.y - self.top).max(self.low - p.y - tall)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all() -> impl Iterator<Item = Choice> {
        (0..WORLDS).flat_map(|world| [false, true].map(|late| Choice { world, late, seed: 4 }))
    }

    /// Whatever the seed, the ship stands on level dry ground, and one can walk out of it.
    #[test]
    fn a_charted_place_is_the_same_whatever_the_seed() {
        let here = Choice { world: 1, late: false, seed: 7 };
        assert!(here.same(Choice { seed: 8, ..here }) && !here.same(Choice { late: true, ..here }));
        let far = Choice { world: 3, ..here };
        assert!(far.same(far) && !far.same(Choice { seed: 8, ..far }));
    }

    #[test]
    fn the_ship_stands_level_and_dry() {
        let uncharted = (0..200).flat_map(|seed| [false, true].map(|late| Choice { world: 3, late, seed }));
        for choice in all().chain(uncharted) {
            let land = Land::new(choice);
            for i in 0..64 {
                let p = Vec2::new(0.0, -1.2) + Vec2::from_angle(i as f32 * TAU / 64.0) * 2.6;
                let h = land.height(p);
                assert!(h.abs() < 0.13, "{choice:?} at {p}: {h}");
                assert!(land.water(p).is_none_or(|w| w < h), "{choice:?} is under water at {p}");
            }
            for i in 0..40 {
                let (a, b) = (land.height(Vec2::new(0.0, i as f32 * 0.2)), land.height(Vec2::new(0.0, i as f32 * 0.2 + 0.2)));
                assert!((a - b).abs() < 0.16, "{choice:?}: a step of {} at {}", b - a, i as f32 * 0.2);
            }
        }
    }

    /// The same hills stand there at both times.
    #[test]
    fn a_place_is_the_same_place_later() {
        for world in 0..3 {
            let [early, late] = [false, true].map(|late| Land::new(Choice { world, late, seed: 0 }));
            let places: Vec<Vec2> = (0..400).map(|i| Vec2::from_angle(i as f32 * 2.4) * (150.0 + i as f32 * 4.0)).collect();
            let of = |land: &Land| places.iter().map(|p| land.height(*p)).collect::<Vec<_>>();
            let (a, b) = (of(&early), of(&late));
            let mean = |v: &[f32]| v.iter().sum::<f32>() / v.len() as f32;
            let (ma, mb) = (mean(&a), mean(&b));
            let (mut ab, mut aa, mut bb) = (0.0, 0.0, 0.0);
            for (x, y) in a.iter().zip(&b) {
                (ab, aa, bb) = (ab + (x - ma) * (y - mb), aa + (x - ma).powi(2), bb + (y - mb).powi(2));
            }
            assert!(ab / (aa * bb).sqrt() > 0.85, "world {world}: {}", ab / (aa * bb).sqrt());
        }
    }

    #[test]
    fn the_land_is_whole() {
        for choice in all() {
            let land = Land::new(choice);
            let relief = Relief::new(|p| land.height(p));
            assert!(relief.high.iter().all(|h| h.is_finite()), "{choice:?}");
            for (x, y) in [(3.0, -7.0), (180.0, 40.0), (-900.0, 1300.0)] {
                assert!((relief.at(Vec2::new(x, y)) - land.height(Vec2::new(x, y))).abs() < 25.0);
            }
            let rows = Rows::drawn_in(|p| land.height(p)).weathered(|at| land.ledge(at));
            let normals = rows.normals();
            for (at, n) in rows.at.iter().flatten().zip(normals.iter().flatten()) {
                assert!(at.is_finite() && n.is_finite(), "{choice:?}: {at} {n}");
            }
        }
    }

    #[test]
    fn the_land_reaches_far_in_growing_steps() {
        assert!((ring_radius(0) - NEAR).abs() < 1e-3 && (ring_radius(RINGS) - FAR).abs() < 1.0);
        let step = |j: usize| ring_radius(j + 1) - ring_radius(j);
        assert!(step(0) < 0.12 && (0..RINGS - 1).all(|j| step(j + 1) >= step(j) * 0.999));
    }
}
