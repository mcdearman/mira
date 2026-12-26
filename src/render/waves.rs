//! The waves of a wind, as many plain ones laid over one another, in square tiles that fit
//! together without a seam. See `water.rs`, which draws with them, and `water_waves.wgsl`,
//! which sums them.
//!
//! What one sees of a wave is how it leans. So the waves are chosen by that: the slope a wind
//! gives the sea (Cox and Munk's measure of it) is shared out evenly over all lengths there are,
//! from the longest that the wind can raise down to those of two centimetres. Each goes at its
//! own pace, long ones faster, as water's own waves do.

use glam::{DVec2, Vec2};

use crate::reflect::Reflect;

/// The waves on all [`Water`](super::Water) there is. A resource.
#[derive(Clone, Copy, Debug, PartialEq, Reflect)]
#[reflect(name = "mira.Waves", default)]
pub struct Waves {
    /// The wind over the water, in metres a second: 1 hardly breaks a mirror, 4 is a breeze, and
    /// from 8 on there are white crests.
    pub wind: f32,
    /// Which way it blows, over `x` and `z`.
    pub toward: Vec2,
    /// How high a swell comes in from somewhere else, in metres from trough to crest, and how
    /// long its waves are.
    pub swell: f32,
    pub swell_length: f32,
    /// How uneven the wind is: 0 for the same everywhere, 1 for calm lanes between dark gusts.
    pub gusts: f32,
}

impl Default for Waves {
    fn default() -> Self {
        Self { wind: 3.0, toward: Vec2::new(0.8, 0.6), swell: 0.0, swell_length: 40.0, gusts: 0.6 }
    }
}

/// How large each tile is, in metres. The first goes a whole number of times into the second,
/// so that light can be followed through both.
pub(crate) const TILES: [f32; 4] = [2.4, 9.6, 43.0, 191.0];
/// How many waves are in each.
pub(crate) const EACH: usize = 44;
/// The shortest and longest waves in each tile, in metres.
const LENGTHS: [(f32, f32); 4] = [(0.1, 0.42), (0.42, 1.9), (1.9, 8.5), (8.5, 48.0)];
/// The shortest that ride on water at all, for a wind to share its slope among.
const SHORTEST: f32 = 0.02;
const GRAVITY: f32 = 9.81;
/// One tile more holds no waves but where the wind is stronger and weaker, about 1 either way of
/// its mean; and how wide it is laid out, twice over.
pub(crate) const LAYERS: usize = TILES.len() + 1;
pub(crate) const GUSTS: [f32; 2] = [83.0, 367.0];

/// One plain wave of a tile. Must match `Wave` in `water_waves.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct Wave {
    /// How many times it goes into the tile, along each side: whole numbers.
    pub times: [f32; 2],
    /// Where in its round it is now, in radians.
    pub phase: f32,
    /// How steep it is at its steepest, and how high.
    pub lean: f32,
    pub high: f32,
    pub pad: [f32; 3],
}

/// Waves as they were chosen, and how fast each goes round.
pub(crate) struct Choice {
    pub made_for: Waves,
    waves: Vec<Wave>,
    /// Radians a second, and where each began.
    pace: Vec<f64>,
    begun: Vec<f64>,
    /// The variance of the slope of all waves too short for any tile.
    pub unseen: f32,
}

/// How fast a wave of a length goes round, in radians a second, on deep water: gravity pulls long
/// ones level, and the skin of the water short ones.
pub(crate) fn pace(length: f32) -> f32 {
    let k = std::f32::consts::TAU / length;
    (GRAVITY * k * (1.0 + (k / 370.0).powi(2))).sqrt()
}

/// The variance of the slope that a wind gives open water (Cox and Munk).
pub(crate) fn slope_variance(wind: f32) -> f32 {
    // A breath of wind below a metre a second raises nothing.
    (0.003 + 0.00512 * wind) * ((wind - 0.4) / 1.6).clamp(0.0, 1.0)
}

/// The length of the longest waves a wind raises, in metres.
fn longest(wind: f32) -> f32 {
    (std::f32::consts::TAU * wind * wind / (0.88 * 0.88 * GRAVITY)).max(0.15)
}

impl Choice {
    pub fn new(of: Waves) -> Self {
        let wind = if of.wind.is_finite() { of.wind.clamp(0.0, 30.0) } else { 0.0 };
        let toward = of.toward.normalize_or(Vec2::X);
        let longest = longest(wind);
        // The slope there is for each doubling and so on of the length, evenly.
        let share = slope_variance(wind) / (longest.max(0.3) / SHORTEST).ln();
        // Waves longer than the wind raises die away quickly, and are not cut off.
        let raised = |length: f32| (-1.25 * (length / longest).powi(2)).exp();
        let mut seed = 77u32;
        let mut dice = move || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 8) as f32 / (1u32 << 24) as f32
        };
        let (mut waves, mut round, mut begun) = (Vec::new(), Vec::new(), Vec::new());
        for (tile, (short, long)) in TILES.iter().zip(LENGTHS) {
            let doublings = (long / short).ln();
            for i in 0..EACH {
                // Spread over the lengths, each a little out of its place.
                let length = long * (-(i as f32 + dice()) / EACH as f32 * doublings).exp();
                // Most go with the wind, the longer the more, and the short ones every way.
                let spread = 0.55 + 0.75 / (1.0 + length / longest * 6.0);
                let aside = (dice() + dice() + dice() - 1.5) / 1.5 * std::f32::consts::PI * 0.72 * spread;
                let way = Vec2::from_angle(aside).rotate(toward);
                let times = (way * tile / length).round();
                let times = if times == Vec2::ZERO { Vec2::X } else { times };
                let length = tile / times.length();
                let lean = (2.0 * share * raised(length) * doublings / EACH as f32).sqrt();
                waves.push(Wave { times: times.into(), phase: 0.0, lean, high: lean * length / std::f32::consts::TAU, pad: [0.0; 3] });
                round.push(pace(length) as f64);
                begun.push(dice() as f64 * std::f64::consts::TAU);
            }
        }
        // The swell takes the place of the last of the long ones.
        let height = if of.swell.is_finite() { of.swell.clamp(0.0, 12.0) } else { 0.0 };
        if height > 0.0 {
            const SETS: usize = 5;
            let tile = TILES[3];
            let from = waves.len() - SETS;
            for i in 0..SETS {
                let length = of.swell_length.clamp(9.0, 95.0) * (0.86 + 0.07 * i as f32);
                let way = Vec2::from_angle(0.5 + (i as f32 - 2.0) * 0.13).rotate(toward);
                let times = (way * tile / length).round();
                let times = if times == Vec2::ZERO { Vec2::X } else { times };
                let length = tile / times.length();
                // Heights add as squares do, and the third part of the waves is as high as is said.
                let high = height / 4.0 * (2.0 / SETS as f32).sqrt();
                waves[from + i] = Wave { times: times.into(), phase: 0.0, lean: high * std::f32::consts::TAU / length, high, pad: [0.0; 3] };
                round[from + i] = pace(length) as f64;
            }
        }
        for i in 0..EACH {
            let times = (Vec2::from_angle(i as f32 * 2.4) * (2.0 + 9.0 * dice() * dice())).round();
            let times = if times == Vec2::ZERO { Vec2::Y } else { times };
            // The broad patches stronger than the small ones.
            let high = 1.0 / times.length();
            waves.push(Wave { times: times.into(), phase: 0.0, lean: 0.0, high, pad: [0.0; 3] });
            // They change as they go.
            round.push(0.02 + 0.03 * dice() as f64);
            begun.push(dice() as f64 * std::f64::consts::TAU);
        }
        let last = waves.len() - EACH;
        let rms = waves[last..].iter().map(|w| w.high * w.high * 0.5).sum::<f32>().sqrt();
        waves[last..].iter_mut().for_each(|w| w.high *= 0.6 / rms);
        // What there is between the shortest of the tiles and the shortest of all.
        let unseen = share * raised(LENGTHS[0].0) * (LENGTHS[0].0 / SHORTEST).ln();
        Self { made_for: of, waves, pace: round, begun, unseen }
    }

    /// How high the waves are that are long enough to be seen by how high they stand: the root of
    /// the mean of their squares.
    pub fn long_waves(&self) -> f32 {
        self.waves[2 * EACH..4 * EACH].iter().map(|w| w.high * w.high * 0.5).sum::<f32>().sqrt()
    }

    /// The waves as they are after so many seconds.
    pub fn at(&mut self, seconds: f64) -> &[Wave] {
        for ((wave, pace), begun) in self.waves.iter_mut().zip(&self.pace).zip(&self.begun) {
            wave.phase = ((begun - pace * seconds) % std::f64::consts::TAU) as f32;
        }
        &self.waves
    }
}

/// Where the water is measured from. A scene may be moved all at once (see
/// [`Shifted`](super::Shifted)), and the waves must not move over the ground: so they and the
/// ripples lie on a plane of their own, which this gives for a place in the scene.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Lie {
    /// How far the plane's ways are turned from the scene's, in radians from `x` toward `z`.
    pub turn: f64,
    pub at: DVec2,
}

impl Default for Lie {
    fn default() -> Self {
        Self { turn: 0.0, at: DVec2::ZERO }
    }
}

impl Lie {
    pub fn place(&self, p: Vec2) -> DVec2 {
        DVec2::from_angle(self.turn).rotate(p.as_dvec2()) + self.at
    }

    pub fn way(&self, d: Vec2) -> Vec2 {
        Vec2::from_angle(self.turn as f32).rotate(d)
    }

    /// The scene has been moved by a matrix: what was at `about` is still where it was here.
    pub fn shift(&mut self, by: glam::Mat4, about: glam::Vec3) {
        let level = |p: glam::Vec3| Vec2::new(p.x, p.z);
        let was = self.place(level(about));
        let ahead = by.transform_vector3(glam::Vec3::X);
        self.turn = (self.turn - (ahead.z as f64).atan2(ahead.x as f64)).rem_euclid(std::f64::consts::TAU);
        self.at = was - DVec2::from_angle(self.turn).rotate(level(by.transform_point3(about)).as_dvec2());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::{Mat4, Vec3};

    /// How a tile leans at a place: what the card sums.
    fn slope(waves: &[Wave], tile: usize, p: Vec2) -> Vec2 {
        waves[tile * EACH..(tile + 1) * EACH]
            .iter()
            .map(|w| {
                let times = Vec2::from(w.times);
                times.normalize() * w.lean * (std::f32::consts::TAU * times.dot(p / TILES[tile]) + w.phase).cos()
            })
            .sum()
    }

    #[test]
    fn water_is_as_steep_as_the_wind_makes_it() {
        let mut last = 0.0;
        for wind in [0.0, 1.0, 3.0, 6.0, 12.0] {
            let mut choice = Choice::new(Waves { wind, ..Default::default() });
            let unseen = choice.unseen;
            let waves = choice.at(3.0).to_vec();
            let of_tiles: f32 = waves.iter().map(|w| w.lean * w.lean * 0.5).sum();
            let wants = slope_variance(wind);
            assert!((of_tiles + unseen - wants).abs() < wants * 0.35 + 1e-6, "{wind} m/s: {of_tiles} + {unseen}, not {wants}");
            assert!(of_tiles + unseen >= last, "steeper the more it blows");
            last = of_tiles + unseen;
        }
        assert!(last > 0.03);
    }

    #[test]
    fn a_tile_meets_itself_at_its_edges() {
        let mut choice = Choice::new(Waves { wind: 6.0, swell: 1.0, ..Default::default() });
        let waves = choice.at(12.34).to_vec();
        for (tile, size) in TILES.iter().enumerate() {
            for i in 0..20 {
                let p = Vec2::new(i as f32 * 0.37, i as f32 * 0.11) % size;
                for by in [Vec2::X, Vec2::Y] {
                    let apart = slope(&waves, tile, p).distance(slope(&waves, tile, p + by * size));
                    assert!(apart < 2e-3, "tile {tile} at {p}: {apart}");
                }
            }
        }
    }

    #[test]
    fn long_waves_outrun_short_ones_and_none_goes_slower_than_water_lets_it() {
        let speed = |length: f32| pace(length) * length / std::f32::consts::TAU;
        assert!((speed(1.0) - 1.25).abs() < 0.02 && (speed(100.0) - 12.5).abs() < 0.1);
        let slowest = (1..400).map(|i| speed(i as f32 * 0.001)).fold(f32::MAX, f32::min);
        assert!((slowest - 0.23).abs() < 0.01, "{slowest} m/s");
    }

    #[test]
    fn the_swell_is_as_high_as_asked() {
        let mut choice = Choice::new(Waves { wind: 0.0, swell: 1.2, swell_length: 45.0, ..Default::default() });
        let variance: f32 = choice.at(0.0)[..TILES.len() * EACH].iter().map(|w| w.high * w.high * 0.5).sum();
        assert!((4.0 * variance.sqrt() - 1.2).abs() < 0.02, "{}", 4.0 * variance.sqrt());
    }

    #[test]
    fn waves_stay_over_the_ground_when_the_scene_is_moved() {
        let mut lie = Lie { turn: 0.4, at: DVec2::new(7.0e5, -3.0e4) };
        let place = |p: Vec3| Vec2::new(p.x, p.z);
        let about = Vec3::new(3990.0, 12.0, -1500.0);
        for by in [Mat4::from_translation(Vec3::new(-3968.0, 0.0, 1504.0)), Mat4::from_rotation_y(2.1) * Mat4::from_translation(Vec3::new(50.0, -3.0, 9.0))] {
            let near = [Vec3::ZERO, Vec3::new(3.0, 0.0, 0.0), Vec3::new(-20.0, 0.0, 31.0)].map(|d| about + d);
            let was = near.map(|p| lie.place(place(p)));
            lie.shift(by, about);
            for (p, was) in near.into_iter().zip(was) {
                let now = lie.place(place(by.transform_point3(p)));
                assert!(now.distance(was) < 2e-3, "{p}: {now}, was {was}");
            }
        }
    }
}
