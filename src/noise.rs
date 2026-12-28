//! Noise: what made land, surfaces, skies and grass are made from, and a game's own things may
//! be. The same place and seed always give the same number, on every machine. The plane kinds
//! can repeat, so that what is made of them tiles.
//!
//! See `docs/NOISE.md`.

use std::sync::atomic::{AtomicUsize, Ordering};

use glam::{DVec2, DVec3, IVec2, IVec3, Vec2, Vec3};

/// Mixes the bits of a number until nothing of it can be told.
pub fn mix(mut h: u32) -> u32 {
    h ^= h >> 16;
    h = h.wrapping_mul(0x7feb_352d);
    h ^= h >> 15;
    h = h.wrapping_mul(0x846c_a68b);
    h ^ (h >> 16)
}

/// A number for each square of a plane, with nothing to tell of its neighbours'.
pub fn hash2(p: IVec2, seed: u32) -> u32 {
    mix((p.x as u32).wrapping_mul(0x9e37_79b1) ^ mix((p.y as u32).wrapping_mul(0x85eb_ca77) ^ seed))
}

/// The same, for each cube of space.
pub fn hash3(p: IVec3, seed: u32) -> u32 {
    mix((p.z as u32).wrapping_mul(0xc2b2_ae3d) ^ hash2(IVec2::new(p.x, p.y), seed))
}

/// A number from nought up to one, from a hash.
pub fn unit(h: u32) -> f32 {
    (h >> 8) as f32 / (1u32 << 24) as f32
}

/// Numbers one after another, the same ones for the same seed.
#[derive(Clone, Debug)]
pub struct Dice(u32);

impl Dice {
    pub fn new(seed: u32) -> Self {
        Self(mix(seed ^ 0x5bd1_e995))
    }

    /// The next whole number.
    pub fn roll(&mut self) -> u32 {
        self.0 = self.0.wrapping_add(0x9e37_79b9);
        mix(self.0)
    }

    /// The next, from nought up to one.
    pub fn unit(&mut self) -> f32 {
        unit(self.roll())
    }

    /// The next, between two numbers.
    pub fn between(&mut self, low: f32, high: f32) -> f32 {
        low + (high - low) * self.unit()
    }
}

/// Nought up to `low`, one from `high`, and a smooth way between.
pub fn smoothstep(low: f32, high: f32, x: f32) -> f32 {
    let t = ((x - low) / (high - low)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Part of the way from one number to another.
pub fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn fade(t: f32) -> f32 {
    t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
}

/// A place on the plane, in either size of number: `Vec2`, or `DVec2` where the plane is so large
/// that 32 bits would be too coarse, as a planet's is.
pub trait Place: Copy {
    /// The whole part, and what is left.
    fn parts(self) -> (IVec2, Vec2);
    /// Twice as far from nought, for the next finer octave.
    fn twice(self) -> Self;
    /// The same place where a unit is `by` as large.
    fn sized(self, by: f32) -> Self;
}

impl Place for Vec2 {
    fn parts(self) -> (IVec2, Vec2) {
        let base = self.floor();
        (base.as_ivec2(), self - base)
    }

    fn twice(self) -> Self {
        self * 2.0
    }

    fn sized(self, by: f32) -> Self {
        self / by
    }
}

impl Place for DVec2 {
    fn parts(self) -> (IVec2, Vec2) {
        let base = self.floor();
        (base.as_ivec2(), (self - base).as_vec2())
    }

    fn twice(self) -> Self {
        self * 2.0
    }

    fn sized(self, by: f32) -> Self {
        self / by as f64
    }
}

fn slope2(h: u32, d: Vec2) -> f32 {
    // Eight ways round.
    let (x, y) = (d.x, d.y);
    match h & 7 {
        0 => x + y,
        1 => x - y,
        2 => -x + y,
        3 => -x - y,
        4 => x * 1.414,
        5 => -x * 1.414,
        6 => y * 1.414,
        _ => -y * 1.414,
    }
}

/// Gradient noise on the plane, about -1 to 1. It repeats every `period` units (0 for never).
pub fn gradient2(p: impl Place, period: i32, seed: u32) -> f32 {
    let (i, f) = p.parts();
    let wrap = |c: IVec2| if period > 0 { IVec2::new(c.x.rem_euclid(period), c.y.rem_euclid(period)) } else { c };
    let at = |x: i32, y: i32| slope2(hash2(wrap(i + IVec2::new(x, y)), seed), f - Vec2::new(x as f32, y as f32));
    let (u, v) = (fade(f.x), fade(f.y));
    lerp(lerp(at(0, 0), at(1, 0), u), lerp(at(0, 1), at(1, 1), u), v)
}

/// Octaves of it, each twice as fine and `gain` as strong, about -1 to 1.
pub fn fractal2(p: impl Place, period: i32, octaves: u32, gain: f32, seed: u32) -> f32 {
    let (mut sum, mut strength, mut all, mut p, mut period) = (0.0, 1.0, 0.0, p, period);
    for octave in 0..octaves {
        sum += gradient2(p, period, seed.wrapping_add(octave * 101)) * strength;
        all += strength;
        strength *= gain;
        p = p.twice();
        period *= 2;
    }
    sum / all
}

/// Sharp ridges where the noise passes nought, 0 to 1.
pub fn ridged2(p: impl Place, period: i32, octaves: u32, gain: f32, seed: u32) -> f32 {
    let (mut sum, mut strength, mut all, mut p, mut period, mut above) = (0.0, 1.0, 0.0, p, period, 1.0);
    for octave in 0..octaves {
        let ridge = 1.0 - gradient2(p, period, seed.wrapping_add(octave * 173)).abs();
        let ridge = ridge * ridge * above;
        sum += ridge * strength;
        all += strength;
        // Finer ridges only on the higher parts of the wider ones, as weather leaves them.
        above = (ridge * 1.6).clamp(0.0, 1.0);
        strength *= gain;
        p = p.twice();
        period *= 2;
    }
    sum / all
}

/// Cells round scattered points: how far the nearest point is, how far the next, and a
/// number of the nearest's own.
pub fn cells2(p: Vec2, period: i32, seed: u32) -> (f32, f32, u32) {
    let i = p.floor().as_ivec2();
    let (mut first, mut second, mut whose) = (f32::MAX, f32::MAX, 0);
    for y in -1..=1 {
        for x in -1..=1 {
            let cell = i + IVec2::new(x, y);
            let wrapped = if period > 0 { IVec2::new(cell.x.rem_euclid(period), cell.y.rem_euclid(period)) } else { cell };
            let h = hash2(wrapped, seed);
            let point = cell.as_vec2() + Vec2::new(unit(h), unit(mix(h ^ 0x55aa)));
            let away = point.distance(p);
            if away < first {
                (second, first, whose) = (first, away, h);
            } else if away < second {
                second = away;
            }
        }
    }
    (first, second, whose)
}

/// The way from a place on the plane to the scattered point nearest it, how much further the next
/// one is, and a number of its own. Never repeats.
pub fn nearest2(p: impl Place, seed: u32) -> (Vec2, f32, u32) {
    let (i, p) = p.parts();
    let (mut first, mut second, mut site, mut whose) = (f32::MAX, f32::MAX, p, 0);
    for y in -1..=1 {
        for x in -1..=1 {
            let cell = i + IVec2::new(x, y);
            let h = hash2(cell, seed);
            let point = Vec2::new(x as f32, y as f32) + Vec2::new(0.1 + 0.8 * unit(h), 0.1 + 0.8 * unit(mix(h ^ 0x55aa)));
            let away = point.distance(p);
            if away < first {
                (second, first, site, whose) = (first, away, point, h);
            } else if away < second {
                second = away;
            }
        }
    }
    (site - p, second - first, whose)
}

/// Gullies cut down a slope: waves that run along `across`, which lies across the way the ground
/// falls and as long as it is steep, each cell of them with its own phase. How high, -1 to 1,
/// and how that changes over the plane. Where the ground is level there are none.
pub fn gullies(p: impl Place, across: Vec2, seed: u32) -> (f32, Vec2) {
    let (i, f) = p.parts();
    let (mut high, mut lean, mut all) = (0.0, Vec2::ZERO, 0.0);
    for y in -1..=2 {
        for x in -1..=2 {
            let o = IVec2::new(x, y);
            let h = hash2(i + o, seed);
            let to = f - o.as_vec2() + (Vec2::new(unit(h), unit(mix(h ^ 0x1357))) - 0.5) * 0.9;
            let weight = (-2.0 * to.length_squared()).exp();
            let (sin, cos) = (to.dot(across) * std::f32::consts::TAU).sin_cos();
            high += cos * weight;
            lean -= across * sin * weight;
            all += weight;
        }
    }
    (high / all, lean / all)
}

/// Gradient noise in space, about -1 to 1.
pub fn gradient3(p: Vec3, seed: u32) -> f32 {
    let base = p.floor();
    corner3(base.as_ivec3(), p - base, seed)
}

fn corner3(i: IVec3, f: Vec3, seed: u32) -> f32 {
    let at = |x: i32, y: i32, z: i32| {
        let h = hash3(i + IVec3::new(x, y, z), seed);
        let d = f - Vec3::new(x as f32, y as f32, z as f32);
        // Perlin's twelve, to the edges of a cube.
        let (u, v) = match h & 15 {
            0..=3 | 12 | 13 => (d.x, d.y),
            4..=7 => (d.x, d.z),
            _ => (d.y, d.z),
        };
        (if h & 1 == 0 { u } else { -u }) + if h & 2 == 0 { v } else { -v }
    };
    let (u, v, w) = (fade(f.x), fade(f.y), fade(f.z));
    let level = |z: i32| lerp(lerp(at(0, 0, z), at(1, 0, z), u), lerp(at(0, 1, z), at(1, 1, z), u), v);
    lerp(level(0), level(1), w)
}

/// Octaves of it, about -1 to 1.
pub fn fractal3(p: Vec3, octaves: u32, gain: f32, seed: u32) -> f32 {
    let (mut sum, mut strength, mut all, mut p) = (0.0, 1.0, 0.0, p);
    for octave in 0..octaves {
        sum += gradient3(p, seed.wrapping_add(octave * 101)) * strength;
        all += strength;
        strength *= gain;
        p *= 2.03;
    }
    sum / all
}

/// `fractal3` for places in metres, too far out for 32 bits: `size` is the longest wave, and
/// `cell` how far apart the places are that it is asked for. Octaves too fine to be seen at that
/// are left out, fading as they come near it, so that land far off can be made coarsely.
pub fn far3(p: DVec3, size: f64, octaves: u32, gain: f32, cell: f32, seed: u32) -> f32 {
    let (mut sum, mut strength, mut all, mut size) = (0.0, 1.0, 0.0, size);
    for octave in 0..octaves {
        let seen = seen(size as f32, cell);
        if seen > 0.0 {
            let q = p / size;
            let base = q.floor();
            sum += corner3(base.as_ivec3(), (q - base).as_vec3(), seed.wrapping_add(octave * 101)) * strength * seen;
        }
        all += strength;
        strength *= gain;
        size /= 2.03;
    }
    sum / all
}

/// How much of a wave `size` long is kept where a thing is only known every `cell`: from 1 for
/// all to 0 where it would only be a flicker.
pub fn seen(size: f32, cell: f32) -> f32 {
    smoothstep(1.6 * cell, 3.2 * cell, size)
}

/// The same on the plane: `fractal2` in metres, without what is finer than `cell` can show.
pub fn rolling(p: DVec2, size: f32, octaves: u32, gain: f32, cell: f32, seed: u32) -> f32 {
    let (mut sum, mut strength, mut all, mut size) = (0.0, 1.0, 0.0, size);
    for octave in 0..octaves {
        let seen = seen(size, cell);
        if seen > 0.0 {
            sum += gradient2(p.sized(size), 0, seed.wrapping_add(octave * 101)) * strength * seen;
        }
        all += strength;
        strength *= gain;
        size *= 0.5;
    }
    sum / all
}

/// How many cores [`on_every_core`] leaves alone.
static LEFT: AtomicUsize = AtomicUsize::new(1);

/// Says how many cores [`on_every_core`] leaves for the game's own frame, in the whole game and
/// from then on: one, until something else is said. A game that makes everything before it shows
/// anything has no frame to leave one for, and is ready sooner with 0.
pub fn leave_cores(count: usize) {
    LEFT.store(count, Ordering::Relaxed);
}

/// How many threads share out work on so many cores, of which some are left.
fn hands(cores: usize, left: usize) -> usize {
    cores.saturating_sub(left).max(1)
}

/// Works something out for each number up to `count`, on every core but one, which is left for
/// the game's own frame ([`leave_cores`] says otherwise), and gives the answers in order. Not for
/// the main thread of a game that is being played: it comes back when all of it is done.
pub fn on_every_core<T: Send>(count: usize, work: impl Fn(usize) -> T + Sync) -> Vec<T> {
    let threads = hands(std::thread::available_parallelism().map_or(4, |n| n.get()), LEFT.load(Ordering::Relaxed));
    let next = AtomicUsize::new(0);
    let piece = count.div_ceil(threads * 8).max(1);
    let mut done: Vec<(usize, Vec<T>)> = std::thread::scope(|scope| {
        let hands: Vec<_> = (0..threads)
            .map(|_| {
                scope.spawn(|| {
                    let mut mine = Vec::new();
                    loop {
                        let at = next.fetch_add(piece, Ordering::Relaxed);
                        if at >= count {
                            return mine;
                        }
                        mine.push((at, (at..(at + piece).min(count)).map(&work).collect()));
                    }
                })
            })
            .collect();
        hands.into_iter().flat_map(|hand| hand.join().expect("a worker thread stopped")).collect()
    });
    done.sort_by_key(|(at, _)| *at);
    done.into_iter().flat_map(|(_, part)| part).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plane_noise_repeats_and_keeps_within_bounds() {
        for i in 0..500 {
            let p = Vec2::new(i as f32 * 0.137, i as f32 * 0.311);
            let n = fractal2(p, 8, 5, 0.5, 7);
            assert!(n.abs() <= 1.5);
            assert!((n - fractal2(p + Vec2::new(8.0, -16.0), 8, 5, 0.5, 7)).abs() < 1e-3);
            let (a, b) = (cells2(p, 8, 3), cells2(p + Vec2::new(8.0, 8.0), 8, 3));
            assert!((a.0 - b.0).abs() < 1e-3 && a.0 <= a.1);
        }
    }

    #[test]
    fn the_same_seed_gives_the_same_numbers() {
        // Kept land and saved games lean on these: they may not change.
        assert_eq!([hash2(IVec2::new(3, -7), 11), hash3(IVec3::new(3, -7, 2), 11)], [0xe21c_2005, 0xd0fd_6bde]);
        let (mut a, mut b) = (Dice::new(5), Dice::new(5));
        for _ in 0..50 {
            let x = a.between(2.0, 3.0);
            assert!((2.0..3.0).contains(&x) && x == b.between(2.0, 3.0));
        }
        assert_ne!(Dice::new(5).roll(), Dice::new(6).roll());
    }

    #[test]
    fn a_place_far_out_is_as_fine_as_one_near() {
        // Three thousand kilometres out, 32 bits know a place only to a quarter of a metre.
        let far = DVec2::new(3.0e6, -2.0e6);
        for i in 0..200 {
            let p = DVec2::new(i as f64 * 0.137, i as f64 * 0.311);
            assert!((fractal2(p, 0, 5, 0.5, 7) - fractal2(p.as_vec2(), 0, 5, 0.5, 7)).abs() < 1e-3);
            let step = DVec2::new(0.004, 0.0);
            let (a, b) = (gradient2(far + p, 0, 7), gradient2(far + p + step, 0, 7));
            assert!((a - b).abs() < 0.02, "{a} {b}");
            let (to, _, whose) = nearest2(far + p, 3);
            let (again, _, same) = nearest2(far + p + to.as_dvec2(), 3);
            assert!(whose == same && again.length() < 1e-5, "{again}");
        }
        assert!((0..50).any(|i| gradient2(far + DVec2::new(0.3, i as f64 * 0.02), 0, 7) != gradient2(far + DVec2::new(0.3, 0.0), 0, 7)));
    }

    #[test]
    fn what_is_too_fine_to_be_seen_is_left_out() {
        assert_eq!((seen(100.0, 1.0), seen(1.0, 1.0)), (1.0, 0.0));
        let p = DVec2::new(1234.5, 77.0);
        // Only the longest wave is left.
        let coarse = rolling(p, 100.0, 6, 0.5, 40.0, 5);
        assert!(coarse != 0.0 && (coarse - gradient2(p / 100.0, 0, 5) * seen(100.0, 40.0) / 1.96875).abs() < 1e-6);
        assert!((rolling(p, 100.0, 4, 0.5, 0.0, 5) - fractal2(p / 100.0, 0, 4, 0.5, 5)).abs() < 1e-4);
        assert_eq!(far3(p.extend(5.0), 100.0, 5, 0.5, 200.0, 5), 0.0);
    }

    #[test]
    fn noise_in_space_is_smooth_and_goes_both_ways() {
        let all: Vec<f32> = (0..2000).map(|i| fractal3(Vec3::new(i as f32 * 0.031, i as f32 * 0.017, 0.4), 4, 0.5, 3)).collect();
        assert!(all.iter().any(|n| *n > 0.2) && all.iter().any(|n| *n < -0.2) && all.iter().all(|n| n.abs() <= 1.1));
        assert!(all.windows(2).all(|two| (two[0] - two[1]).abs() < 0.25));
    }

    #[test]
    fn some_cores_are_left_and_never_all() {
        assert_eq!([hands(8, 1), hands(8, 0), hands(1, 1), hands(2, 5)], [7, 8, 1, 1]);
    }

    #[test]
    fn work_shared_out_comes_back_in_order() {
        assert_eq!(on_every_core(1000, |i| i * 2), (0..1000).map(|i| i * 2).collect::<Vec<_>>());
    }
}
