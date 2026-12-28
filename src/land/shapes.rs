//! The shapes land comes in, and what a game writes to add its own.

use std::collections::BTreeMap;
use std::sync::Arc;

use glam::{Vec2, Vec3};

use super::crag::{self, Crag};
use crate::noise::{fractal2, gradient2, gullies, lerp, smoothstep};

/// What a shape is asked for: the settings of the [`Land`](super::Land), with the shape's own
/// numbers wherever they were left at nought.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lie {
    pub seed: u32,
    /// How far it goes up and down, in metres, about: from its valleys to its tops.
    pub high: f32,
    /// About how far it is from one hill to the next, in metres.
    pub broad: f32,
    /// How rough it is up close: 1 as the shape has it, 0 smooth.
    pub rough: f32,
}

/// What a place is covered with: how much of each of the land's surfaces, 0 to 1. The steep one
/// lies over the level one, and the third over both.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Cover {
    pub steep: f32,
    pub third: f32,
}

impl Cover {
    /// Rock where it is steep, bare from where the ground faces `from` upward and all of it at
    /// `all` (1 is level ground's, and 0 a wall's), and nothing else.
    pub fn where_steep(up: Vec3, from: f32, all: f32) -> Self {
        Self { steep: smoothstep(from, all, up.y), third: 0.0 }
    }
}

/// What a shape is like when nothing is said.
#[derive(Clone, Debug, PartialEq)]
pub struct Usual {
    pub high: f32,
    pub broad: f32,
    /// What it is made of ([`MadeOf`](crate::render::surfaces::MadeOf) by name): level ground,
    /// steep ground, and what the shape puts a third to.
    pub level: &'static str,
    pub steep: &'static str,
    pub third: &'static str,
    /// Whether its rock lies in beds, one over another, that show on a wall as bands.
    pub bedded: bool,
}

impl Default for Usual {
    fn default() -> Self {
        Self { high: 40.0, broad: 400.0, level: "meadow", steep: "rock", third: "soil", bedded: false }
    }
}

/// How land lies: a height for every place, and what the ground is there. A game's own is added
/// with [`App::add_land`](crate::app::App::add_land); a closure that gives a height for a place
/// and a seed is one, and leaves the rest as it comes.
///
/// It is asked from many threads at once, and must say the same of the same place every time.
/// Places are in metres from where the land was put down, X and Z.
pub trait LandShape: Send + Sync + 'static {
    /// How high it is, in metres over the land's own level.
    fn height(&self, place: Vec2, lie: &Lie) -> f32;

    /// What it is covered with at a place, given how high it is there and which way it faces.
    fn cover(&self, place: Vec3, up: Vec3, lie: &Lie) -> Cover {
        let _ = (place, lie);
        Cover::where_steep(up, 0.86, 0.7)
    }

    /// How high its water stands, over the land's own level, where it has any.
    fn water(&self, lie: &Lie) -> Option<f32> {
        let _ = lie;
        None
    }

    /// None of it is higher than this. Saying so makes rays that miss it quick.
    fn highest(&self, lie: &Lie) -> f32 {
        let _ = lie;
        f32::INFINITY
    }

    fn usual(&self) -> Usual {
        Usual::default()
    }
}

impl<F: Fn(Vec2, u32) -> f32 + Send + Sync + 'static> LandShape for F {
    fn height(&self, place: Vec2, lie: &Lie) -> f32 {
        self(place, lie.seed)
    }
}

/// Every shape there is, by name. A resource.
#[derive(Clone)]
pub struct LandShapes(pub(super) BTreeMap<String, Arc<dyn LandShape>>);

impl Default for LandShapes {
    fn default() -> Self {
        let all: [(&str, Arc<dyn LandShape>); 6] = [
            ("hills", Arc::new(Hills)),
            ("mountains", Arc::new(Mountains)),
            ("mesas", Arc::new(Mesas)),
            ("dunes", Arc::new(Dunes)),
            ("plains", Arc::new(Plains)),
            ("islands", Arc::new(Islands)),
        ];
        Self(all.into_iter().map(|(name, shape)| (name.to_owned(), shape)).collect())
    }
}

impl LandShapes {
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.0.keys().map(String::as_str)
    }

    pub(super) fn get(&self, name: &str) -> Option<Arc<dyn LandShape>> {
        self.0.iter().find(|(own, _)| own.eq_ignore_ascii_case(name.trim())).map(|(_, shape)| shape.clone())
    }
}

/// Octaves of noise, `size` metres from one swell to the next.
fn n(p: Vec2, size: f32, octaves: u32, lie: &Lie, k: u32) -> f32 {
    fractal2(p / size, 0, octaves, 0.5, lie.seed.wrapping_mul(7919).wrapping_add(k))
}

/// What a foot feels: knolls, and the bumps on them.
fn bumps(p: Vec2, lie: &Lie) -> f32 {
    (n(p, 34.0, 3, lie, 1) * 1.7 + n(p, 7.0, 3, lie, 2) * 0.2) * lie.rough
}

/// Where turf is worn through: more on the backs of things.
fn worn(p: Vec2, lie: &Lie) -> f32 {
    smoothstep(0.2, 0.62, n(p, 46.0, 4, lie, 3) + n(p, 9.0, 3, lie, 4) * 0.4)
}

/// Downs: long round backs and valleys, and here and there a scar where the rock comes out.
struct Hills;

impl Hills {
    /// The line of a scar at a place, nought along it, and how sudden it is there, 0 to 1.
    fn scar(p: Vec2, lie: &Lie) -> (f32, f32) {
        (n(p, lie.broad * 0.62, 3, lie, 13), smoothstep(0.02, 0.34, n(p, lie.broad * 0.9, 2, lie, 14)))
    }
}

impl LandShape for Hills {
    fn height(&self, place: Vec2, lie: &Lie) -> f32 {
        let bend = Vec2::new(n(place, lie.broad * 1.3, 2, lie, 10), n(place, lie.broad * 1.3, 2, lie, 11)) * lie.broad * 0.32;
        let p = place + bend;
        let swell = |p: Vec2| n(p, lie.broad, 2, lie, 12) * 1.35;
        let great = swell(p);
        // The valleys are smooth, as what is washed into them makes them, and the sides are cut:
        // combes with spurs between, that run the way the ground falls, and lesser ones in those.
        let up = smoothstep(-0.55, 0.1, great);
        let beside = lie.broad * 0.03;
        let mut falls = Vec2::new(swell(p + Vec2::X * beside) - great, swell(p + Vec2::Y * beside) - great) / 0.03;
        let (mut less, mut strength, mut size) = (0.0, 0.085, lie.broad * 0.34);
        for k in 0..3 {
            let across = falls.perp();
            let (cut, lean) = gullies(p / size, across / (0.7 + across.length() * 0.7), lie.seed.wrapping_mul(7919).wrapping_add(15 + k));
            // Where it is level nothing runs, and no way of cutting it stands out: see `crag`.
            let runs = smoothstep(0.05, 0.8, falls.length());
            less += cut * strength * runs;
            falls += lean * strength * runs * (lie.broad / size) * 3.0;
            strength *= 0.46;
            size *= 0.47;
        }
        less = (less + n(p, lie.broad * 0.4, 2, lie, 18) * 0.16) * up;
        let (line, sudden) = Self::scar(p, lie);
        let wide = lerp(0.3, 0.018, sudden);
        let scar = (smoothstep(-wide, wide, line) - 0.5) * lie.high * 0.2;
        (great * 0.62 + less) * lie.high + scar + bumps(place, lie) * (0.4 + 0.6 * up)
    }

    fn cover(&self, place: Vec3, up: Vec3, lie: &Lie) -> Cover {
        let p = Vec2::new(place.x, place.z);
        let ragged = n(p, 13.0, 3, lie, 16) * 0.05;
        let slope = up.y + ragged;
        Cover { steep: smoothstep(0.85, 0.72, slope), third: smoothstep(0.93, 0.85, slope) * (0.4 + 0.6 * worn(p, lie)) }
    }

    fn highest(&self, lie: &Lie) -> f32 {
        lie.high * 1.6 + 4.0 * lie.rough
    }

    fn usual(&self) -> Usual {
        Usual { high: 84.0, broad: 520.0, ..Default::default() }
    }
}

/// Ranges cut by ice and water, with snow on the tops and grass in the valleys.
struct Mountains;

impl Mountains {
    fn alp(p: Vec2, lie: &Lie) -> (f32, f32, f32) {
        // As they were made they are this far from one range to the next.
        const MADE: f32 = 880.0;
        let (high, rib, steep) = crag::alps(p * (MADE / lie.broad), lie.seed.wrapping_mul(31).wrapping_add(50));
        (high, rib, steep * MADE / lie.broad)
    }
}

impl LandShape for Mountains {
    fn height(&self, p: Vec2, lie: &Lie) -> f32 {
        let (high, _, steep) = Self::alp(p, lie);
        let sheer = smoothstep(0.5, 1.0, steep * lie.high);
        let broken = if sheer > 0.0 && lie.rough > 0.0 { crag::blocky(p, lie.seed.wrapping_mul(31).wrapping_add(80)) * sheer * lie.rough } else { 0.0 };
        high * lie.high + broken + bumps(p, lie) * 0.8
    }

    fn cover(&self, place: Vec3, up: Vec3, lie: &Lie) -> Cover {
        let p = Vec2::new(place.x, place.z);
        let (_, rib, steep) = Self::alp(p, lie);
        let ragged = n(p, 60.0, 4, lie, 21);
        // Turf holds by how steep the whole side is, and not by each block of it.
        let side = smoothstep(0.42, 0.8, steep * lie.high + ragged * 0.35) * smoothstep(0.985, 0.9, up.y);
        // Turf goes no higher than this, and snow lies from here, lower in the gullies.
        let part = place.y / lie.high.max(1.0) + ragged * 0.09;
        let bare = smoothstep(0.3, 0.46, part);
        let snow = smoothstep(0.44, 0.56, part - rib * 0.06) * smoothstep(0.52, 0.72, up.y + ragged * 0.1);
        Cover { steep: smoothstep(0.8, 0.66, up.y + ragged * 0.06).max(bare).max(side), third: snow }
    }

    fn highest(&self, lie: &Lie) -> f32 {
        lie.high * 1.7 + 18.0 * lie.rough
    }

    fn usual(&self) -> Usual {
        Usual { high: 520.0, broad: 1150.0, third: "snow", ..Default::default() }
    }
}

/// Tables of bedded rock that stand on a plain in their own rubble.
struct Mesas;

impl Mesas {
    fn crag(p: Vec2, lie: &Lie) -> Crag {
        let seed = lie.seed.wrapping_mul(31).wrapping_add(40);
        // None right where one starts from, and then as many as there are anywhere.
        let shape = |p: Vec2| fractal2(p / (lie.broad * 0.5), 0, 3, 0.5, seed) + smoothstep(0.2, 1.0, p.length() / lie.broad) * 0.5 - 0.56;
        crag::mesas(p, lie.high, shape, 1e9, seed)
    }
}

impl LandShape for Mesas {
    fn height(&self, p: Vec2, lie: &Lie) -> f32 {
        Self::crag(p, lie).high + n(p, 260.0, 3, lie, 31) * lie.high * 0.07 + bumps(p, lie) * 0.7
    }

    fn cover(&self, place: Vec3, up: Vec3, lie: &Lie) -> Cover {
        let p = Vec2::new(place.x, place.z);
        let crag = Self::crag(p, lie);
        let top = crag.bare * smoothstep(0.9, 0.98, up.y);
        Cover { steep: (crag.bare - top * 0.55).max(smoothstep(0.86, 0.74, up.y)), third: (crag.rubble * 0.95).max(worn(p, lie) * 0.5) }
    }

    fn highest(&self, lie: &Lie) -> f32 {
        lie.high * 1.6 + 6.0 + 1.4 * lie.rough
    }

    fn usual(&self) -> Usual {
        Usual { high: 95.0, broad: 520.0, level: "red_sand", steep: "sandstone", third: "red_scree", bedded: true }
    }
}

/// A sea of sand: long dunes across the wind, gentle to windward and steep in their lee.
struct Dunes;

impl Dunes {
    const WIND: Vec2 = Vec2::new(0.86, 0.51);

    /// One set of dunes, 0 to 1, `size` from crest to crest.
    fn set(p: Vec2, size: f32, wind: Vec2, lie: &Lie, k: u32) -> f32 {
        // The crests wind about, and come to an end and begin again.
        let along = p.dot(wind) / size + n(p, size * 2.6, 3, lie, k) * 1.5 + n(p, size * 0.7, 2, lie, k + 1) * 0.16;
        let part = along - along.floor();
        const LEE: f32 = 0.72;
        let up = if part < LEE { part / LEE } else { 1.0 - (part - LEE) / (1.0 - LEE) };
        // Rounded at the foot, and sharp along the crest.
        let up = up * up * (1.6 - 0.6 * up);
        up * (0.62 + 0.75 * n(p, size * 3.1, 2, lie, k + 2)).clamp(0.12, 1.15)
    }
}

impl LandShape for Dunes {
    fn height(&self, p: Vec2, lie: &Lie) -> f32 {
        let great = Self::set(p, lie.broad, Self::WIND, lie, 41);
        let less = Self::set(p, lie.broad * 0.23, Vec2::from_angle(0.9), lie, 45) * 0.11 * lie.rough;
        (great + less * (0.35 + great)) * lie.high + n(p, lie.broad * 6.0, 2, lie, 49) * lie.high * 0.8 + n(p, 5.0, 2, lie, 50) * 0.05 * lie.rough
    }

    fn cover(&self, place: Vec3, up: Vec3, lie: &Lie) -> Cover {
        let p = Vec2::new(place.x, place.z);
        // The floor between them, where the wind has left it bare.
        let floor = smoothstep(0.11, 0.03, Self::set(p, lie.broad, Self::WIND, lie, 41) + n(p, 24.0, 3, lie, 51) * 0.08);
        Cover { steep: 0.0, third: floor * smoothstep(0.96, 0.99, up.y) * 0.8 }
    }

    fn highest(&self, lie: &Lie) -> f32 {
        lie.high * (2.3 + 0.3 * lie.rough) + 1.0
    }

    fn usual(&self) -> Usual {
        Usual { high: 24.0, broad: 150.0, level: "dune_sand", steep: "sandstone", third: "salt", bedded: false }
    }
}

/// Grass as far as one can see, hardly up or down.
struct Plains;

impl LandShape for Plains {
    fn height(&self, p: Vec2, lie: &Lie) -> f32 {
        let swell = n(p, lie.broad, 3, lie, 61) * lie.high * 1.1;
        // Dry stream beds wind through it.
        let line = gradient2(p / (lie.broad * 0.8) + Vec2::splat(n(p, lie.broad * 0.4, 2, lie, 62) * 0.35), 0, lie.seed.wrapping_add(63)).abs();
        swell - smoothstep(0.045, 0.0, line) * lie.high * 0.22 + bumps(p, lie) * 0.45
    }

    fn cover(&self, place: Vec3, up: Vec3, lie: &Lie) -> Cover {
        let mut cover = Cover::where_steep(up, 0.86, 0.72);
        cover.third = worn(Vec2::new(place.x, place.z), lie) * 0.7;
        cover
    }

    fn highest(&self, lie: &Lie) -> f32 {
        lie.high * 1.6 + 2.0 * lie.rough
    }

    fn usual(&self) -> Usual {
        Usual { high: 9.0, broad: 620.0, ..Default::default() }
    }
}

/// Green islands with beaches in a sea.
struct Islands;

impl Islands {
    /// How far under the land's own level the sea stands.
    const SEA: f32 = -2.2;

    /// Above nought on an island.
    fn mass(p: Vec2, lie: &Lie) -> f32 {
        let bend = Vec2::new(n(p, lie.broad * 0.5, 3, lie, 71), n(p, lie.broad * 0.5, 3, lie, 72)) * lie.broad * 0.22;
        // One starts on an island, whatever the seed.
        let home = 0.42 * (1.0 - p.length() / (lie.broad * 0.75)).max(0.0);
        fractal2((p + bend) / (lie.broad * 0.8), 0, 4, 0.45, lie.seed.wrapping_mul(7919).wrapping_add(73)) * 1.3 + home - 0.05
    }
}

impl LandShape for Islands {
    fn height(&self, p: Vec2, lie: &Lie) -> f32 {
        let mass = Self::mass(p, lie);
        if mass <= 0.0 {
            // A shelf, and then deep.
            return Self::SEA + mass * 22.0 - smoothstep(-0.1, -0.5, mass) * 26.0 + bumps(p, lie) * 0.2;
        }
        let beach = smoothstep(0.0, 0.09, mass) * 2.6;
        let inland = (mass - 0.07).max(0.0);
        let rise = inland * inland * (3.0 - 2.0 * inland.min(1.0)) * 1.7 + inland * 0.22;
        let ridges = n(p, lie.broad * 0.2, 4, lie, 74) * smoothstep(0.0, 0.3, inland) * 0.24;
        Self::SEA + beach + (rise + ridges) * lie.high + bumps(p, lie) * smoothstep(0.0, 0.12, inland) * 0.8
    }

    fn cover(&self, place: Vec3, up: Vec3, lie: &Lie) -> Cover {
        let p = Vec2::new(place.x, place.z);
        let ragged = n(p, 17.0, 3, lie, 75);
        let shore = smoothstep(2.5, 1.3, place.y - Self::SEA + ragged * 1.1);
        let mut cover = Cover::where_steep(up + Vec3::Y * ragged * 0.05, 0.85, 0.72);
        cover.third = shore * (1.0 - cover.steep);
        cover
    }

    fn water(&self, _: &Lie) -> Option<f32> {
        Some(Self::SEA)
    }

    fn highest(&self, lie: &Lie) -> f32 {
        lie.high * 4.0 + 6.0 + 1.6 * lie.rough
    }

    fn usual(&self) -> Usual {
        Usual { high: 70.0, broad: 900.0, third: "dune_sand", ..Default::default() }
    }
}
