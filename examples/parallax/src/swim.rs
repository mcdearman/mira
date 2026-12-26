//! How one keeps up in water, and gets along in it: treading, with the legs going round one after
//! the other as an egg is beaten and the hands sculling, about once a second; and a breaststroke
//! with the head up, as one swims in boots: a pull, a kick, and a glide.
//!
//! All by the body's own ways: `y` from the hips toward the head, `z` out of the chest, and `x`
//! outward for either side.

use mira::glam::Vec3;

use crate::{noise::smoothstep, shapes::TAU};

/// Where the hands and feet are at one moment of a stroke, for one side of the body.
#[derive(Clone, Copy, Debug)]
pub struct Limbs {
    /// The wrist from the shoulder, and the ankle from the hip.
    pub wrist: Vec3,
    pub ankle: Vec3,
    /// How far the toes point, in radians, from square to the shin's own rest.
    pub points: f32,
}

/// Strokes a second at a pace, in metres a second.
pub fn often(speed: f32) -> f32 {
    0.55 + 0.33 * (speed - 0.7).clamp(-0.4, 0.8)
}

/// Treading water: `phase` counts rounds of the legs, and `side` is 0 for the left.
pub fn tread(phase: f32, side: usize) -> Limbs {
    // One foot is always on its way down while the other comes up.
    let leg = TAU * phase + side as f32 * TAU * 0.5;
    let arm = TAU * phase * 0.8;
    Limbs {
        wrist: Vec3::new(0.2 + 0.15 * arm.cos(), -0.2 + 0.025 * (2.0 * arm).sin(), 0.3 - 0.05 * arm.cos()),
        ankle: Vec3::new(0.16 + 0.13 * leg.cos(), -0.63 + 0.06 * (leg + 0.6).sin(), 0.02 + 0.15 * leg.sin()),
        points: 0.35 + 0.3 * leg.sin(),
    }
}

/// Where a point goes round and round through some places, each at its part of the round.
fn round(keys: &[(f32, Vec3)], t: f32) -> Vec3 {
    let n = keys.len();
    let t = t.rem_euclid(1.0);
    let i = keys.iter().rposition(|(at, _)| *at <= t).unwrap_or(n - 1);
    let key = |k: isize| {
        let k = i as isize + k;
        let (at, p) = keys[k.rem_euclid(n as isize) as usize];
        (at + k.div_euclid(n as isize) as f32, p)
    };
    let (before, a, b, after) = (key(-1), key(0), key(1), key(2));
    // A smooth line through all of them, whatever the time between.
    let slope = |p: (f32, Vec3), q: (f32, Vec3)| (q.1 - p.1) / (q.0 - p.0);
    let long = b.0 - a.0;
    let (from, to) = (slope(before, b) * long, slope(a, after) * long);
    let u = (t - a.0) / long;
    let (u2, u3) = (u * u, u * u * u);
    a.1 * (2.0 * u3 - 3.0 * u2 + 1.0) + from * (u3 - 2.0 * u2 + u) + b.1 * (3.0 * u2 - 2.0 * u3) + to * (u3 - u2)
}

/// The breaststroke. Both sides do the same.
pub fn breast(phase: f32) -> Limbs {
    let p = |x, y, z| Vec3::new(x, y, z);
    // Out to the sides, in under the chin, and forward again.
    let wrist = round(&[(0.0, p(-0.09, 0.5, 0.1)), (0.1, p(-0.03, 0.49, 0.12)), (0.24, p(0.32, 0.3, 0.14)), (0.35, p(0.17, 0.02, 0.33)), (0.45, p(-0.06, 0.02, 0.33)), (0.58, p(-0.1, 0.27, 0.26)), (0.74, p(-0.1, 0.49, 0.12)), (0.88, p(-0.1, 0.505, 0.09))], phase);
    // Drawn up to the seat, turned out, and round and back together.
    let ankle = round(&[(0.0, p(-0.01, -0.84, -0.02)), (0.2, p(0.0, -0.835, -0.03)), (0.36, p(0.05, -0.66, -0.13)), (0.5, p(0.1, -0.42, -0.2)), (0.59, p(0.32, -0.45, -0.1)), (0.69, p(0.27, -0.7, -0.02)), (0.8, p(0.02, -0.84, 0.0))], phase);
    // The feet are turned up only for the kick.
    let phase = phase.rem_euclid(1.0);
    let flat = smoothstep(0.4, 0.5, phase) * smoothstep(0.76, 0.66, phase);
    Limbs { wrist, ankle, points: 1.15 - 1.0 * flat }
}

/// How hard a stroke drives one on, about 1 in the mean: twice in each, by the arms and then by
/// the legs.
pub fn drives(phase: f32) -> f32 {
    let p = phase.rem_euclid(1.0);
    let bump = |at: f32, wide: f32| (-((p - at) / wide).powi(2)).exp();
    0.35 + 1.5 * bump(0.27, 0.09) + 2.2 * bump(0.67, 0.085)
}

/// How far the chest comes up out of the water in a stroke, 0 to 1: at the end of the pull, to
/// breathe.
pub fn rises(phase: f32) -> f32 {
    let p = phase.rem_euclid(1.0);
    smoothstep(0.18, 0.38, p) * smoothstep(0.62, 0.44, p)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::motion::{FORE, SHIN, THIGH, UPPER};

    #[test]
    fn no_limb_is_asked_to_reach_further_than_it_is_long() {
        for i in 0..400 {
            let phase = i as f32 / 100.0;
            for limbs in [breast(phase), tread(phase, 0), tread(phase, 1)] {
                assert!(limbs.wrist.length() < UPPER + FORE + 0.02, "{phase}: {limbs:?}");
                assert!(limbs.ankle.length() < THIGH + SHIN + 0.02 && limbs.ankle.length() > 0.38, "{phase}: {limbs:?}");
            }
        }
    }

    #[test]
    fn a_stroke_goes_round_without_a_jerk() {
        const STEPS: usize = 240;
        let at = |i: usize| breast(i as f32 / STEPS as f32);
        for i in 0..STEPS * 2 {
            let (a, b) = (at(i), at(i + 1));
            assert!(a.wrist.distance(b.wrist) < 0.028 && a.ankle.distance(b.ankle) < 0.03, "at {i}: {a:?} {b:?}");
        }
        assert!(breast(0.0).wrist.distance(breast(1.0).wrist) < 1e-4);
    }

    #[test]
    fn the_arms_pull_before_the_legs_kick() {
        let most = |from: f32, to: f32| (0..100).map(|i| from + (to - from) * i as f32 / 100.0).max_by(|a, b| drives(*a).total_cmp(&drives(*b))).unwrap();
        assert!((0.2..0.35).contains(&most(0.0, 0.5)) && (0.6..0.75).contains(&most(0.5, 1.0)));
        let mean = (0..1000).map(|i| drives(i as f32 / 1000.0)).sum::<f32>() / 1000.0;
        assert!((mean - 1.0).abs() < 0.12, "{mean}");
    }

    #[test]
    fn one_foot_goes_down_as_the_other_comes_up() {
        let (a, b): (Vec<f32>, Vec<f32>) = (0..100).map(|i| (tread(i as f32 / 100.0, 0).ankle.y, tread(i as f32 / 100.0, 1).ankle.y)).unzip();
        let mean = (a.iter().sum::<f32>() + b.iter().sum::<f32>()) / 200.0;
        let together: f32 = a.iter().zip(&b).map(|(a, b)| (a - mean) * (b - mean)).sum();
        assert!(together < 0.0);
    }
}
