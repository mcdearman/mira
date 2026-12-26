//! How the land lies, anywhere on a planet and at any scale.
//!
//! What a place is like is a function of where it is and nothing else, so whoever asks, for a
//! foot, a grain of sand or a view from space, is told of the same planet. The one thing more
//! that is asked is how far apart the places are that are being looked at: shapes finer than
//! that are left out, since a few places could not show them and would only be made ragged.
//!
//! A planet has regions, some hundreds of kilometres across and some a few, that say how much
//! there is of each kind of country. Round the middle of its first chart is the country the
//! ship first came down in, whose shape was set by hand; its regions pass into the rest of the
//! planet's between five and fourteen kilometres off.

use mira::glam::{DVec2, DVec3, Vec2, Vec3};

use crate::{
    crag,
    globe::{Globe, Spot},
    noise::{far3, fractal3, lerp, ridged2, rolling, seen, smoothstep, Dice},
    worlds::Choice,
};

/// Where the ship first comes down on every planet.
pub const HOME: Spot = Spot { side: 0, at: DVec2::ZERO };

/// The middle of the stone ring on the Downs.
pub const RING: Vec2 = Vec2::new(0.0, 25.0);

/// Terraces and pools, on Kharis: how high one is over the next.
const TERRACE: f32 = 0.52;

/// The levels of the seas, over the round of the planet.
const DOWNS_SEA: f32 = -90.0;
const KHARIS_SEA: f32 = -52.0;

/// Where the ship has pressed the ground level to stand on it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pad {
    pub spot: Spot,
    pub high: f32,
    /// How the ship is turned there: see [`Frame::standing`](crate::globe::Frame::standing).
    pub heading: f32,
}

/// How the land lies.
#[derive(Clone, Copy, Debug)]
pub struct Land {
    pub choice: Choice,
    pub globe: Globe,
    seed: u32,
    /// For uncharted ones: how it is mixed of the rest.
    lot: [f32; 6],
    pub pad: Option<Pad>,
}

/// What kind of country a place is in, each from 0 to 1 but the first.
#[derive(Clone, Copy, Debug, Default)]
struct Realm {
    /// How high the whole region lies, in metres over the round of the planet.
    base: f32,
    /// How near it is to the first landing place: 1 there.
    home: f32,
    /// On the Downs moor, mountains, how high those are, and sea; on Kharis how close the mesas
    /// stand, dunes, springs, and water; on Ansa mountains, how high, broken ice, and plain; on
    /// the uncharted hills, cliffs, mountains and wet.
    kinds: [f32; 4],
}

/// One place on the land.
#[derive(Clone, Copy, Debug, Default)]
pub struct Stand {
    /// Metres over the round of the planet.
    pub high: f32,
    /// The level of the water there, if any is about.
    pub water: Option<f32>,
    /// How much rock shows, how wet it is, and how much of it is rubble.
    pub rock: f32,
    pub wet: f32,
    pub rubble: f32,
}

impl Land {
    pub fn new(choice: Choice) -> Self {
        let seed = choice.ground();
        let mut dice = Dice::new(seed);
        let radius = match choice.world {
            0 => 6_371_000.0,
            1 => 5_340_000.0,
            2 => 1_670_000.0,
            _ => 2_000_000.0 + 6_000_000.0 * Dice::new(seed + 3).unit() as f64,
        };
        Self { choice, globe: Globe { radius }, seed, lot: std::array::from_fn(|_| dice.unit()), pad: None }
    }

    /// The same land with the ground pressed level where the ship stands.
    pub fn with_pad(self, pad: Option<Pad>) -> Self {
        Self { pad, ..self }
    }

    /// How far a spot is from where the ship first came down, in metres.
    fn off_home(&self, spot: Spot) -> f32 {
        if spot.side == HOME.side { spot.at.length() as f32 } else { 1e9 }
    }

    /// Noise round the globe, its longest wave `size` metres.
    fn round(&self, way: DVec3, size: f64, octaves: u32, gain: f32, cell: f32, k: u32) -> f32 {
        far3(way * self.globe.radius, size, octaves, gain, cell, self.seed + k)
    }

    /// What kind of country is about a spot.
    fn realm(&self, spot: Spot, cell: f32) -> Realm {
        let home = 1.0 - smoothstep(5000.0, 14000.0, self.off_home(spot));
        let sited = |site: [f32; 4]| Realm { base: 0.0, home: 1.0, kinds: site };
        let (worn, site) = (if self.choice.late { 0.72 } else { 1.0 }, match self.choice.world {
            0 => [0.0; 4],
            1 => [0.23, if self.choice.late { 1.0 } else { 0.0 }, 0.0, 1.0],
            2 => [1.0, 0.0, 1.0, 0.0],
            _ => [1.0; 4],
        });
        if home >= 1.0 {
            return sited(site);
        }
        let way = self.globe.way(spot);
        let n = |size: f64, octaves: u32, k: u32| self.round(way, size, octaves, 0.5, cell, k);
        // Whole lands and seas, with coasts as broken at any scale as at any other.
        let lands = self.round(way, self.globe.radius * 0.72, 13, 0.56, cell, 200);
        let far = match self.choice.world {
            0 => {
                let e = lands + 0.045;
                let up = if e > 0.0 {
                    2.0 + 60.0 * smoothstep(0.0, 0.014, e) + 900.0 * e * e + 260.0 * e
                } else {
                    -2.0 - 70.0 * smoothstep(0.0, -0.02, e) - 3600.0 * smoothstep(-0.02, -0.24, e)
                };
                let land = smoothstep(0.0, 0.03, e);
                let mountains = smoothstep(0.02, 0.2, n(1.1e6, 7, 210)) * land;
                let moor = smoothstep(-0.06, 0.12, n(2.4e5, 6, 220)) * land * (1.0 - mountains);
                Realm { base: DOWNS_SEA + up * if e > 0.0 { worn } else { 1.0 }, home, kinds: [moor, mountains, 0.35 + 0.9 * smoothstep(-0.25, 0.3, n(3.0e5, 4, 230)), smoothstep(0.012, 0.0, e)] }
            }
            1 => {
                let e = lands + 0.12;
                let mesas = lerp(-0.85, 0.42, smoothstep(-0.22, 0.24, n(6.0e4, 5, 210)));
                let dunes = smoothstep(0.0, 0.2, n(1.6e5, 5, 220)) * smoothstep(0.1, -0.35, mesas);
                let springs = smoothstep(0.04, 0.2, n(2.2e4, 4, 230));
                let water = smoothstep(0.07, -0.02, e) * 0.9;
                let base = if e > 0.0 { KHARIS_SEA + 3.0 + 52.0 * smoothstep(0.0, 0.02, e) + 1500.0 * e * e + 180.0 * e } else { KHARIS_SEA - 1.0 + 900.0 * e.max(-0.3) - 6.0 * smoothstep(0.0, -0.004, e) };
                Realm { base, home, kinds: [mesas, dunes, springs, water] }
            }
            2 => {
                let mountains = smoothstep(-0.02, 0.2, n(4.2e5, 7, 210));
                let high = 0.5 + 3.6 * smoothstep(-0.2, 0.35, n(2.0e5, 4, 220));
                let broken = smoothstep(-0.05, 0.15, n(3.6e4, 5, 230)) * (1.0 - mountains);
                let plain = smoothstep(0.05, 0.25, n(1.4e5, 5, 240)) * (1.0 - mountains);
                Realm { base: 1400.0 * lands, home, kinds: [mountains, high, broken * 1.6, plain] }
            }
            _ => Realm { base: 1600.0 * lands, home, kinds: [0.3 + 1.6 * smoothstep(-0.25, 0.3, n(1.6e5, 5, 210)), n(7.0e4, 5, 220) * 2.4, 0.2 + 2.6 * smoothstep(-0.1, 0.3, n(4.0e5, 6, 230)), smoothstep(-0.1, 0.1, n(9.0e4, 5, 240))] },
        };
        if home <= 0.0 {
            return far;
        }
        Realm { base: far.base * (1.0 - home), home, kinds: std::array::from_fn(|i| lerp(far.kinds[i], site[i], home)) }
    }

    /// Red mesas that close in the pools, lower in the way one looks out of the ship.
    fn cliffs(&self, spot: Spot, high: f32, close: f32, cell: f32) -> crag::Crag {
        let away = self.off_home(spot);
        if away < 40.0 || close < -0.8 {
            return crag::Crag::default();
        }
        let shape = |p: DVec2| {
            let much = rolling(p, 230.0, 3, 0.5, cell, self.seed + 40);
            if spot.side != HOME.side || away > 1200.0 {
                return much + close;
            }
            let r = p.length() as f32;
            let ahead = smoothstep(0.55, 0.95, p.y as f32 / r.max(1.0)) * smoothstep(20.0, 60.0, r) * smoothstep(900.0, 500.0, r);
            much + smoothstep(45.0, 300.0, r) * 0.55 - 0.55 + close - ahead * 0.45
        };
        if seen(230.0, cell) <= 0.0 {
            // From so far off a country of mesas is only a higher one.
            let much = smoothstep(-0.3, 0.45, close);
            return crag::Crag { high: high * 0.75 * much, rubble: 0.0, bare: much * 0.8 };
        }
        // None comes nearer the ship than this.
        let clear = if away > 1200.0 { 1e9 } else { away - 92.0 - 22.0 * rolling(spot.at, 70.0, 2, 0.5, cell, self.seed + 41) };
        crag::mesas(spot.at, high, shape, clear, cell, self.seed)
    }

    /// Which terrace a place is on and how far across it, from its outer lip.
    fn terrace(&self, spot: Spot, realm: &Realm, cell: f32) -> (f32, f32) {
        let (p, away) = (spot.at, self.off_home(spot));
        let bend = rolling(p, 24.0, 4, 0.5, cell, self.seed + 30) * 1.7 + rolling(p, 6.5, 3, 0.5, cell, self.seed + 31) * 0.32;
        // Elsewhere they go down the sides of mounds that springs have built.
        let mound = if realm.kinds[2] > 0.0 { smoothstep(0.02, 0.42, rolling(p, 420.0, 2, 0.4, cell, self.seed + 34)) * realm.kinds[2] * 24.0 } else { 0.0 };
        let mut s = -9.0 + mound + bend * smoothstep(0.0, 3.0, mound);
        if away < 700.0 {
            let r = (p - DVec2::new(0.0, -1.0)).length() as f32;
            let site = 0.42 - (p.y as f32 - 3.0) * 0.12 + bend;
            let site = lerp(0.42, site, smoothstep(5.0, 15.0, r));
            s = lerp(site, s, smoothstep(200.0, 700.0, away));
        }
        let s = s.max(-9.0);
        (s.floor(), s - s.floor())
    }

    /// How much the terraces are only a slope, where the land is known too coarsely for steps.
    fn sloped(k: f32, cell: f32) -> f32 {
        if k > -8.5 { smoothstep(0.9, 1.9, cell) } else { 0.0 }
    }

    /// How high a mountain stands at a place, and how much of a rib it is, not a gully.
    /// Mountains `wide` times as far from one to the next as those by the first landing place.
    fn mountains(&self, spot: Spot, from: f32, high: f32, wide: f32, cell: f32) -> f32 {
        let there = smoothstep(from, from * 4.4, self.off_home(spot));
        if there <= 0.0 || high <= 0.0 {
            return 0.0;
        }
        let (h, _, steep) = crag::alps(spot.at / wide as f64, cell / wide, wide <= 1.0, self.seed + 50);
        // Great ones have broad valleys and shoulders; slender ones are left as sharp as they are.
        let h = if wide > 1.0 { 1.1 * (1.0 - (-(h / 0.72).powi(2)).exp()) } else { h };
        let steep = smoothstep(0.5, 1.0, steep * high * there / wide);
        h * high * there + if steep > 0.0 { crag::blocky(spot.at, cell, self.seed + 80) * steep } else { 0.0 }
    }

    /// The shape of the land by one chart, in the country it is in.
    fn shape(&self, spot: Spot, realm: &Realm, cell: f32) -> Stand {
        let p = spot.at;
        let near = spot.side == HOME.side && p.length_squared() < 4e6;
        let (r, ahead) = if near { ((p - DVec2::new(0.0, -1.2)).length() as f32, (p - DVec2::new(0.0, 14.0)).length() as f32) } else { (1e9, 1e9) };
        // Level where the ship first stands, and the great shapes keep off a way further.
        let clear = smoothstep(3.2, 12.0, r);
        let far = smoothstep(10.0, 90.0, ahead);
        let n = |size: f32, octaves: u32, k: u32| rolling(p, size, octaves, 0.5, cell, self.seed + k);
        let bumps = n(7.0, 4, 1) * 0.16 * clear;
        let late = self.choice.late;
        let base = realm.base;
        let mut out = Stand::default();
        let patchy = || rolling(p, 11.0, 4, 0.5, cell, self.seed + 60) * 0.5 + 0.5;
        match self.choice.world {
            0 => {
                let [moor, mountain, tall, sea] = realm.kinds;
                let gentle = 1.0 - 0.45 * moor - 0.75 * sea;
                let mut hills = (n(190.0, 5, 2) * 26.0 * far + n(1100.0, 4, 3) * 110.0 * smoothstep(150.0, 900.0, r)) * gentle;
                if moor > 0.0 {
                    // Broken ground, with tors where the rock comes through.
                    let tor = smoothstep(0.34, 0.5, n(160.0, 3, 21)) * moor;
                    hills += (n(520.0, 5, 20) * 90.0 + ridged2(p / 95.0, 0, 3, 0.5, self.seed + 22) * 7.0 * seen(40.0, cell)) * moor + tor * (9.0 + crag::blocky(p, cell, self.seed + 81) * 0.7);
                    out.rock = tor;
                }
                if mountain > 0.0 {
                    let up = self.mountains(spot, 150.0, 1700.0 * tall * mountain, 6.0, cell);
                    hills += up;
                    out.rock = f32::max(out.rock, smoothstep(180.0, 700.0, up) * 0.7);
                    out.rubble = smoothstep(120.0, 420.0, up) * 0.6;
                }
                let (ring, near) = if near { ((p - RING.as_dvec2()).length() as f32, 1.0) } else { (1e9, 0.0) };
                // The ring's bank and ditch, worn away by the second time.
                let bank = (0.5 * (-((ring - 26.0) / 2.0).powi(2)).exp() - 0.55 * (-((ring - 29.5) / 1.6).powi(2)).exp()) * near * seen(5.0, cell);
                if late {
                    out.high = base + hills * 0.72 + bumps * 0.5 + bank * 0.12 + n(30.0, 3, 6) * 0.35 * clear;
                    out.rock = f32::max(out.rock, smoothstep(0.55, 0.8, patchy()) * 0.35);
                } else {
                    // A gap in it toward the ship.
                    let (x, y) = (p.x as f32, p.y as f32);
                    let gap = smoothstep(3.0, 6.0, x.abs()).max(smoothstep(20.0, 24.0, y));
                    out.high = base + hills + bumps * 0.7 + bank * gap;
                    out.wet = 0.12;
                    if realm.home < 1.0 {
                        out.water = Some(DOWNS_SEA);
                    }
                }
            }
            1 => {
                let [close, dunes, springs, water] = realm.kinds;
                let (k, f) = self.terrace(spot, realm, cell);
                let sloped = Self::sloped(k, cell);
                // Dry country lies over the lakes that fill the rest of it.
                let dry = (1.0 - water) * (1.0 - springs) * 5.0;
                let tall = if realm.home >= 1.0 { 1.0 } else { lerp(1.0, 0.7 + 0.9 * smoothstep(-0.2, 0.25, self.round(self.globe.way(spot), 1.9e4, 3, 0.5, cell, 250)), 1.0 - realm.home) };
                let cliffs = self.cliffs(spot, if late { 74.0 } else { 88.0 } * tall, close, cell);
                if late {
                    let old = (k + lerp(smoothstep(0.55, 1.0, f), f, sloped)) * TERRACE * 0.9;
                    let dune = self.dune(p, cell) * (1.0 + 2.2 * (1.0 - realm.home) * dunes) * far * lerp(0.35, 1.0, dunes);
                    out.high = base + old.max(-1.5 + dune * 0.5) * 0.8 + dune * (1.0 - smoothstep(4.0, 25.0, cliffs.high)) + cliffs.high;
                } else {
                    let deep = smoothstep(7.0, 13.0, r);
                    let lip = 0.06 * smoothstep(0.0, 0.05, f) * smoothstep(0.2, 0.09, f);
                    let floor = k * TERRACE + deep * (lip - 0.24 * smoothstep(0.1, 0.3, f) * (0.7 + 0.5 * n(9.0, 2, 8)));
                    let stepped = lerp(floor, (k + 1.0) * TERRACE, smoothstep(0.9, 1.0, f));
                    let dune = if dunes > 0.0 { self.dune(p, cell) * 2.0 * dunes * (1.0 - smoothstep(4.0, 25.0, cliffs.high)) } else { 0.0 };
                    let plain = if dry > 0.0 { dry * (0.6 + 0.8 * n(170.0, 4, 26)) } else { 0.0 };
                    out.high = base + lerp(stepped, (k + f) * TERRACE, sloped) + cliffs.high + bumps * 0.3 * smoothstep(60.0, 90.0, r) + dune + plain;
                    let low = 0.035 + 0.12 * smoothstep(0.1, 0.5, rolling(p, 13.0, 2, 0.5, cell, self.seed + 33));
                    let pool = base + (k * TERRACE - low - sloped * 1.5).max(-9.0 * TERRACE + 0.6);
                    out.water = Some(pool.max(KHARIS_SEA));
                    // Where the springs never came, sand lies over the stone.
                }
                out.rock = cliffs.bare.max(cliffs.rubble);
                out.rubble = cliffs.rubble;
            }
            2 => {
                let [mountain, tall, broken, plain] = realm.kinds;
                let high = if late { 350.0 } else { 410.0 };
                // By the landing place they are close and slender, and elsewhere greater.
                let peaks = self.mountains(spot, 150.0, high * realm.home, 1.0, cell) + self.mountains(spot, 150.0, high * tall * mountain * (1.0 - realm.home), 5.0, cell);
                let ridges = (ridged2(p / 30.0, 0, 4, 0.5, self.seed + 12) - 0.55).max(0.0).powi(2) * 9.0 * seen(12.0, cell) * lerp(broken, 1.0, realm.home) * (1.0 + 2.0 * (1.0 - realm.home) * broken);
                // Out on the plains the ice is as level as the sea it was.
                let level = 1.0 - plain * 0.85;
                let long = if realm.home < 1.0 { n(900.0, 4, 25) * 46.0 * (1.0 - realm.home) * level } else { 0.0 };
                if late {
                    out.high = base + (n(30.0, 5, 13) * 2.3 * smoothstep(4.0, 22.0, r) + ridges * 0.5 * clear + bumps * 1.6) * level + peaks + 0.12 * clear + long * 0.4;
                    out.water = Some(base - 0.42);
                    let n = patchy();
                    out.wet = 0.2 + smoothstep(0.5, 0.8, 1.0 - n) * 0.35;
                    out.rock = n * 0.16 + smoothstep(20.0, 60.0, peaks) * 0.6;
                    out.rubble = smoothstep(12.0, 40.0, peaks) * 0.6;
                } else {
                    out.high = base + (n(60.0, 4, 14) * 1.6 * smoothstep(4.0, 30.0, r) + ridges * clear * 0.9 + bumps * 0.6) * level + peaks + long;
                    out.rock = smoothstep(0.72, 0.9, patchy()) * 0.3;
                }
            }
            _ => {
                let [hilly, cliffy, wet, ..] = self.lot;
                let [more, closer, taller, water] = realm.kinds;
                let away = 1.0 - realm.home;
                let worn = if late { 0.7 } else { 1.0 };
                let hills = n(150.0, 5, 15) * lerp(4.0, 34.0, hilly) * far * more + if away > 0.0 { n(1300.0, 4, 17) * 120.0 * hilly * more * away } else { 0.0 };
                let cliffs = if cliffy > 0.55 { self.cliffs(spot, 60.0 + 60.0 * hilly, lerp(closer - 0.1, 0.23, realm.home), cell) } else { crag::Crag::default() };
                let peaks = if cliffy < 0.45 { {
                    let high = 150.0 + 300.0 * hilly;
                    self.mountains(spot, 190.0, high * realm.home, 1.0, cell) + self.mountains(spot, 190.0, high * taller * away, 3.5, cell)
                } } else { 0.0 };
                out.high = base + (hills + cliffs.high + peaks) * worn + n(24.0, 4, 16) * (0.6 + wet) * smoothstep(4.0, 20.0, r) + bumps + (1.0 - water) * away * 2.5;
                out.water = match late {
                    false if wet > 0.35 => Some(base - 0.55),
                    true if wet > 0.75 => Some(base - 0.7),
                    _ => None,
                };
                if self.bedded() {
                    (out.rock, out.rubble) = (cliffs.bare.max(cliffs.rubble), cliffs.rubble);
                } else {
                    out.rock = smoothstep(0.5, 0.85, patchy()) * 0.5 + smoothstep(8.0, 30.0, out.high - base) * 0.3;
                }
            }
        }
        out
    }

    /// How high the sand is blown up at a place.
    fn dune(&self, p: DVec2, cell: f32) -> f32 {
        let much = seen(42.0, cell);
        let n = |size: f32, octaves: u32, k: u32| rolling(p, size, octaves, 0.5, cell, self.seed + k);
        let size = 5.2 * (0.55 + 0.6 * n(130.0, 2, 11)).max(0.0);
        if much <= 0.0 {
            return size * 0.5;
        }
        let along = p.dot(DVec2::new(0.86, 0.5)) / 42.0 + (n(75.0, 3, 9) * 1.3 + n(20.0, 2, 10) * 0.12) as f64;
        let f = (along - along.floor()) as f32;
        let dune = if f < 0.74 { smoothstep(0.0, 1.0, f / 0.74) } else { 1.0 - smoothstep(0.0, 1.0, (f - 0.74) / 0.26) };
        size * lerp(0.5, dune, much)
    }

    /// Everything about one place, for whoever looks at places `cell` metres apart.
    pub fn stand(&self, spot: Spot, cell: f32) -> Stand {
        let spot = self.globe.settled(spot);
        let realm = self.realm(spot, cell);
        let mut out = Stand::default();
        let (mut level, mut wetted) = (0.0, 0.0);
        self.globe.charts(spot, |spot, much| {
            let one = self.shape(spot, &realm, cell);
            out.high += one.high * much;
            out.rock += one.rock * much;
            out.wet += one.wet * much;
            out.rubble += one.rubble * much;
            if let Some(water) = one.water {
                level += water * much;
                wetted += much;
            }
        });
        out.water = (wetted > 0.0).then(|| level / wetted);
        if let Some(pad) = &self.pad {
            let away = self.globe.apart(pad.spot, spot) as f32;
            if away < 40.0 {
                let under = 1.0 - smoothstep(3.4, 9.0, away);
                out.high = lerp(out.high, pad.high, under);
            }
        }
        // By the water it is wet.
        let shore = out.water.map_or(0.0, |water| smoothstep(0.35, 0.0, out.high - water));
        out.wet = (out.wet + shore * 0.8).min(1.0);
        // The terraces are steep and yet not of the hills' rock: all else that is steep, is.
        let pools = (self.choice.world, self.choice.late) == (1, false) && (realm.home > 0.0 || realm.kinds[2] > 0.0) && out.rock <= 0.0;
        out.rock = out.rock.max(if pools { 0.0 } else { 0.1 });
        out
    }

    /// How dry a place is and how cold, each 0 to 1. The same sums as `climate` in `air.wgsl`.
    pub fn climate(&self, spot: Spot) -> [f32; 2] {
        let way = self.globe.way(spot).as_vec3();
        let bend = Vec3::new((way.y * 5.1 + 1.3).sin() + (way.z * 9.7 + 0.4).sin() * 0.5, (way.z * 4.3 + 2.1).sin() + (way.x * 11.3 + 1.9).sin() * 0.5, (way.x * 5.9 + 0.7).sin() + (way.y * 8.9 + 2.6).sin() * 0.5);
        let q = way + bend * 0.16;
        let belts = (q.x * 6.3 + 0.9).sin() * (q.y * 7.1 + 2.2).sin() + (q.z * 5.2 + 1.1).sin() * (q.x * 3.9 + 0.3).sin() + (q.y * 19.0 + q.x * 13.0).sin() * 0.18 + (q.z * 31.0 + q.y * 23.0).sin() * 0.1;
        let lat = way.dot(Vec3::new(0.0, 0.777, 0.629)).abs();
        let away = smoothstep(0.03, 0.09, way.distance(Vec3::Y));
        let (dry, ice) = self.climates();
        [smoothstep(0.1, 0.62, belts - lat * 0.7) * dry * away, smoothstep(ice, ice + 0.07, lat + belts * 0.03) * away]
    }

    /// How dry it gets on this planet, and how near to its middle the ice comes, as a sine.
    pub fn climates(&self) -> (f32, f32) {
        match (self.choice.world, self.choice.late) {
            (0, false) => (1.0, 0.9),
            (0, true) => (0.0, 2.0),
            (1, false) => (0.0, 0.93),
            (1, true) => (0.0, 0.9),
            (2, false) => (0.0, 2.0),
            (2, true) => (0.0, 0.72),
            _ => (0.0, 0.86),
        }
    }

    /// The level of its seas over its round, if it has any that are seen from above.
    pub fn sea(&self) -> Option<f32> {
        match (self.choice.world, self.choice.late) {
            (0, false) => Some(DOWNS_SEA),
            (1, false) => Some(KHARIS_SEA),
            _ => None,
        }
    }

    /// The height of the ground at a spot, in metres over the round of the planet.
    pub fn height(&self, spot: Spot, cell: f32) -> f32 {
        self.stand(spot, cell).high
    }

    /// Whether its rock was laid down in beds, and stands as mesas.
    pub fn bedded(&self) -> bool {
        match self.choice.world {
            2 => false,
            3 => self.lot[1] > 0.55,
            _ => true,
        }
    }

    /// How far a bed stands out of a steep face at a height, in metres.
    pub fn ledge(&self, spot: Spot, high: f32) -> f32 {
        let bedded = if self.bedded() { 1.0 } else { 0.0 };
        // The numbers of a chart are too long for this noise: what is left of them over some
        // kilometres will do, for the faces that this would tear are blended away.
        let near = (spot.at - (spot.at / 8192.0).round() * 8192.0).as_vec2();
        let broken = fractal3(Vec3::new(near.x, high, near.y) / 7.0, 3, 0.55, self.seed + 70);
        // The beds are bent.
        let y = high + rolling(spot.at, 160.0, 2, 0.5, 0.0, self.seed + 71) * 5.0;
        (crag::bed(y, self.seed + 72) - 0.5) * 1.9 * bedded + broken * lerp(3.2, 1.7, bedded)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lands() -> impl Iterator<Item = Land> {
        (0..8).map(|k| Land::new(Choice { world: k / 2, late: k % 2 == 1, seed: 7 }))
    }

    /// The country the ship first came down in is as it was set by hand, when the land was a
    /// plain one and not a planet's.
    #[test]
    fn the_first_landing_place_is_as_it_was() {
        #[rustfmt::skip]
        let was: [(usize, bool, [f32; 24]); 6] = [
            (0, false, [0.004, -0.002, -0.001, 0.033, -1.300, -0.898, -1.269, -4.451, -1.066, -0.126, 1.321, -1.133, -8.819, 3.292, -1.547, 4.085, -5.508, -9.323, -9.050, 12.183, -6.803, 0.818, -11.415, 1.514]),
            (0, true, [0.052, 0.002, -0.032, 0.178, -0.848, -0.591, -0.847, -3.247, -0.734, -0.203, 1.024, -0.792, -6.402, 2.253, -1.059, 2.793, -4.005, -6.638, -6.509, 8.887, -4.847, 0.403, -8.154, 0.927]),
            (1, false, [0.000, 0.000, -0.004, -1.205, 0.299, 1.472, -3.479, 8.783, 4.254, 18.618, 10.098, -4.663, 63.016, 18.692, 0.214, 56.623, 98.350, 53.188, 128.043, 20.890, 94.522, 59.116, 64.316, 106.284]),
            (1, true, [0.000, 0.000, 0.083, -0.421, 0.851, 2.358, -0.007, 7.931, 4.256, 17.912, 10.164, 1.979, 52.023, 14.183, 1.403, 44.661, 86.156, 44.712, 104.724, 21.564, 73.884, 51.506, 56.960, 82.711]),
            (2, false, [0.000, 0.029, 0.076, 0.590, 0.645, 0.475, 0.084, 0.004, 0.246, -0.012, 0.787, 4.706, 2.171, 49.939, 64.151, 29.112, 184.800, 42.549, 275.506, 125.621, 132.312, 133.705, 157.796, 145.795]),
            (2, true, [0.000, 0.023, 0.118, 0.822, 0.371, -0.299, -0.842, -0.488, -0.024, 0.938, 0.616, 4.512, 2.017, 42.834, 54.454, 25.130, 157.542, 35.975, 235.377, 107.496, 113.355, 114.874, 135.223, 123.910]),
        ];
        for (world, late, was) in was {
            let land = Land::new(Choice { world, late, seed: 0 });
            for (i, was) in was.into_iter().enumerate() {
                // All within a kilometre, but the terraces, which are now steps all the way.
                let away = 2.0 + (i * i) as f64 * 1.7;
                if world == 1 && away > 38.0 {
                    continue;
                }
                let p = Vec2::from_angle(i as f32 * 2.4).as_dvec2() * away;
                let is = land.height(Spot::new(0, p), 0.0);
                assert!((is - was).abs() < 0.03, "{world} {late} {away} m off: {is}, not {was}");
            }
        }
    }

    #[test]
    fn the_land_has_no_breaks_but_its_own_walls() {
        // Across the edges of the charts above all: nothing there is steeper than elsewhere.
        for land in lands() {
            let half = land.globe.half();
            let steepest = |side: u8, from: DVec2, by: DVec2| {
                let highs: Vec<f32> = (0..6400).map(|i| land.height(Spot::new(side, from + by * i as f64 * 0.5), 0.0)).collect();
                assert!(highs.iter().all(|h| h.is_finite()));
                highs.windows(2).map(|h| (h[1] - h[0]).abs()).fold(0.0, f32::max)
            };
            let elsewhere = [(0, DVec2::new(3.0e5, 100.0)), (2, DVec2::new(-9.0e5, 7.0e5)), (4, DVec2::new(3.0e4, -4.0e5)), (3, DVec2::new(2.0e5, 6.0e5))].map(|(side, at)| steepest(side, at, DVec2::X)).into_iter().fold(2.0, f32::max);
            for (side, at) in [(0, DVec2::new(half - 1600.0, 4321.0)), (3, DVec2::new(-half + 1600.0, -half + 1500.0)), (5, DVec2::new(700.0, half - 1600.0))] {
                let toward = at.signum() * if at.x.abs() > at.y.abs() { DVec2::X } else { DVec2::Y };
                let here = steepest(side, at, toward);
                assert!(here < elsewhere * 1.7 + 1.0, "{:?} at {side}: {here} m in half a metre, and {elsewhere} elsewhere", land.choice);
            }
        }
    }

    #[test]
    fn seen_from_afar_it_is_the_same_land() {
        // What is left out of a coarse look is no larger than what it cannot show.
        let mut dice = Dice::new(5);
        for land in lands() {
            let half = land.globe.half();
            for cell in [2.0f32, 16.0, 128.0, 1024.0] {
                let mut worst = 0.0f32;
                for _ in 0..200 {
                    let spot = Spot::new((dice.next() % 6) as u8, DVec2::new(dice.unit() as f64 - 0.5, dice.unit() as f64 - 0.5) * 2.0 * half);
                    worst = worst.max((land.height(spot, cell) - land.height(spot, 0.0)).abs());
                }
                assert!(worst < 6.0 + cell * 2.6, "{:?} {cell} m apart: {worst} m out", land.choice);
            }
        }
    }

    #[test]
    fn a_planet_has_more_than_one_kind_of_country() {
        for land in lands() {
            let (mut wet, mut high, mut low) = (0, f32::MIN, f32::MAX);
            let mut dice = Dice::new(9);
            for _ in 0..3000 {
                let half = land.globe.half();
                let spot = Spot::new((dice.next() % 6) as u8, DVec2::new(dice.unit() as f64 - 0.5, dice.unit() as f64 - 0.5) * 2.0 * half);
                let stand = land.stand(spot, 4.0);
                wet += stand.water.is_some_and(|water| water > stand.high) as u32;
                (high, low) = (high.max(stand.high), low.min(stand.high));
            }
            println!("{:?}: {} % under water, {low} to {high} m", land.choice, wet / 30);
            assert!(high - low > 250.0, "{:?} is flat: {low} to {high}", land.choice);
            assert!(wet < 2300, "{:?} is drowned: {wet} of 3000", land.choice);
        }
    }

    /// Far country is as steep as country is: here and there a wall, but mostly not.
    #[test]
    fn far_country_is_not_all_walls() {
        for land in lands() {
            let (mut steep, mut all) = (vec![], 0);
            for k in 0..1500u32 {
                let of = |i: u32| crate::noise::unit(crate::noise::mix(k * 7 + i)) as f64 * 2.0 - 1.0;
                let spot = Spot::new((k % 6) as u8, DVec2::new(of(0), of(1)) * land.globe.half() * 0.95);
                let near = land.height(spot, 4.0);
                let by = land.height(Spot::new(spot.side, spot.at + DVec2::X * 40.0), 4.0);
                steep.push((by - near).abs() / 40.0);
                all += 1;
            }
            steep.sort_unstable_by(f32::total_cmp);
            let of = |part: f32| steep[(all as f32 * part) as usize];
            println!("world {} late {}: half under {:.2}, nine tenths under {:.2}, 99 in 100 under {:.2}, all under {:.2}", land.choice.world, land.choice.late, of(0.5), of(0.9), of(0.99), of(0.9999));
            assert!(of(0.9) < 0.9 && of(0.99) < 2.2, "world {} late {}", land.choice.world, land.choice.late);
        }
    }
}
