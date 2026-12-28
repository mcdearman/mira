//! How people's legs go, joint by joint, through one stride: the curves a walk is made from. A
//! stride runs from one landing of a foot to its next, 0 to 1.
//!
//! Degrees; a hip or knee bent is more than nought, and so is a foot with its toes drawn up. The
//! shapes are those of the usual charts of adult gait, and the peaks those of the studies named
//! in `docs/superpowers/specs/2026-12-26-parallax-movement.md`, for which they were first drawn.
//! Speeds and lengths are those of a person whose thigh and shin are 0.85 metres together: who
//! uses them for another scales both.

use crate::noise::{lerp, smoothstep};

/// Twenty places round a stride, each a twentieth after the last.
type Round = [f32; 20];

/// The three joints of a leg.
struct Curves {
    hip: Round,
    knee: Round,
    ankle: Round,
}

/// At 1.35 metres a second.
const WALKING: Curves = Curves {
    hip: [30.0, 28.0, 25.0, 20.0, 15.0, 10.0, 4.0, -1.0, -6.0, -9.0, -11.0, -8.0, -2.0, 7.0, 16.0, 24.0, 30.0, 33.0, 33.0, 31.5],
    knee: [4.0, 11.0, 16.0, 18.0, 16.0, 13.0, 9.0, 6.0, 4.0, 5.0, 9.0, 19.0, 35.0, 51.0, 61.0, 62.0, 52.0, 36.0, 17.0, 5.0],
    ankle: [0.0, -5.0, -5.0, -1.0, 3.0, 5.0, 7.0, 8.5, 10.0, 10.0, 5.0, -7.0, -17.0, -14.0, -6.0, 0.0, 2.0, 3.0, 2.0, 1.0],
};

/// At 3.5 metres a second.
const RUNNING: Curves = Curves {
    hip: [36.0, 34.0, 30.0, 23.0, 15.0, 7.0, -1.0, -7.0, -8.0, -3.0, 7.0, 18.0, 30.0, 40.0, 48.0, 52.0, 53.0, 50.0, 45.0, 39.0],
    knee: [15.0, 28.0, 39.0, 42.0, 39.0, 32.0, 23.0, 17.0, 19.0, 31.0, 49.0, 70.0, 90.0, 104.0, 108.0, 101.0, 84.0, 59.0, 33.0, 16.0],
    ankle: [6.0, 9.0, 19.0, 26.0, 25.0, 17.0, 2.0, -14.0, -20.0, -17.0, -11.0, -5.0, 0.0, 4.0, 6.0, 6.0, 5.0, 5.0, 6.0, 6.0],
};

/// Up a stair, a tread at a step.
const CLIMBING: Curves = Curves {
    hip: [60.0, 56.0, 50.0, 43.0, 36.0, 29.0, 22.0, 16.0, 11.0, 8.0, 8.0, 12.0, 20.0, 33.0, 46.0, 57.0, 64.0, 67.0, 66.0, 63.0],
    knee: [72.0, 68.0, 60.0, 50.0, 41.0, 32.0, 24.0, 17.0, 12.0, 10.0, 13.0, 24.0, 42.0, 64.0, 84.0, 95.0, 98.0, 94.0, 86.0, 77.0],
    ankle: [10.0, 14.0, 17.0, 18.0, 17.0, 14.0, 11.0, 9.0, 8.0, 6.0, -2.0, -12.0, -15.0, -6.0, 6.0, 14.0, 17.0, 16.0, 13.0, 11.0],
};

/// Down one: the ball of the foot comes first, and the knee of the leg that stays bends.
const GOING_DOWN: Curves = Curves {
    hip: [19.0, 19.0, 18.0, 17.0, 16.0, 15.0, 15.0, 16.0, 18.0, 21.0, 25.0, 30.0, 35.0, 38.0, 38.0, 35.0, 31.0, 27.0, 23.0, 20.0],
    knee: [12.0, 20.0, 27.0, 29.0, 28.0, 28.0, 30.0, 35.0, 43.0, 55.0, 69.0, 82.0, 90.0, 88.0, 76.0, 58.0, 38.0, 22.0, 13.0, 10.0],
    ankle: [-18.0, -7.0, 5.0, 13.0, 17.0, 20.0, 23.0, 26.0, 29.0, 31.0, 30.0, 24.0, 10.0, -2.0, -9.0, -14.0, -17.0, -19.0, -20.0, -20.0],
};

/// A place on a round of twenty, smoothly.
fn on(round: &Round, phase: f32) -> f32 {
    let x = phase.rem_euclid(1.0) * 20.0;
    let i = x as usize;
    let t = x - i as f32;
    let at = |k: usize| round[(i + k + 19) % 20];
    let (a, b, c, d) = (at(0), at(1), at(2), at(3));
    b + 0.5 * t * (c - a + t * (2.0 * a - 5.0 * b + 4.0 * c - d + t * (3.0 * (b - c) + d - a)))
}

/// How one goes, for a speed and a slope.
#[derive(Clone, Copy, Debug, Default)]
pub struct Going {
    pub speed: f32,
    /// How much of it is a run, 0 to 1.
    pub run: f32,
    /// How much of it is up a stair, and how much down one.
    pub up: f32,
    pub down: f32,
}

/// A leg at one moment, in radians: how far the thigh is forward of straight down, how far the
/// knee is bent, and how far the toes are up from level.
#[derive(Clone, Copy, Debug)]
pub struct Leg {
    pub thigh: f32,
    pub knee: f32,
    pub sole: f32,
}

impl Going {
    pub fn new(speed: f32, up: f32, down: f32) -> Self {
        Self { speed, run: smoothstep(1.95, 2.6, speed) * (1.0 - 0.8 * up.max(down)), up, down }
    }

    /// How far one stride (two steps) goes.
    pub fn stride(&self) -> f32 {
        lerp(1.21 * self.speed.clamp(0.16, 2.4).sqrt(), 0.55 + 0.54 * self.speed, self.run)
    }

    /// How much of a stride each foot is on the ground.
    pub fn bears(&self) -> f32 {
        lerp(lerp(0.66, 0.59, (self.speed / 1.6).min(1.0)), (0.5 - 0.043 * self.speed).clamp(0.28, 0.42), self.run)
    }

    /// The leg whose foot landed `phase` of a stride ago. `bears` of the stride is on the ground,
    /// whatever share it had when the curves were taken.
    pub fn leg(&self, phase: f32) -> Leg {
        let phase = phase.rem_euclid(1.0);
        let bears = self.bears();
        // Each curve has its own share on the ground: go by how far through that one is.
        let one = |c: &Curves, own: f32, bent: f32, tilt: f32, swings: f32, lifts: f32| {
            let p = if phase < bears { phase / bears * own } else { own + (phase - bears) / (1.0 - bears) * (1.0 - own) };
            let middle = 11.0;
            let thigh = middle + (on(&c.hip, p) - middle) * swings - tilt;
            let knee = bent + (on(&c.knee, p) - bent) * lerp(1.0, lifts, smoothstep(own - 0.05, own + 0.1, p) * smoothstep(1.0, 0.85, p));
            [thigh, knee, thigh - knee + on(&c.ankle, p) * lerp(0.75, 1.0, swings.min(1.0))]
        };
        // Slower, the legs swing less; faster, more: by how long the stride is.
        let easy = (self.stride() / 1.4).clamp(0.4, 1.2);
        let mut leg = one(&WALKING, 0.62, 4.0, 5.0, easy, lerp(0.85, 1.04, ((easy - 0.4) / 0.6).clamp(0.0, 1.0)));
        let mut mix = |other: [f32; 3], much: f32| (0..3).for_each(|k| leg[k] = lerp(leg[k], other[k], much));
        if self.run > 0.0 {
            let hard = (self.speed - 3.5).clamp(-1.4, 1.4);
            mix(one(&RUNNING, 0.37, 15.0, 13.0, 1.0 + 0.15 * hard, 1.0 + 0.12 * hard), self.run);
        }
        if self.up > 0.0 {
            mix(one(&CLIMBING, 0.63, 10.0, 6.0, 1.0, 1.0), self.up);
        }
        if self.down > 0.0 {
            mix(one(&GOING_DOWN, 0.6, 10.0, 4.0, 1.0, 1.0), self.down);
        }
        Leg { thigh: leg[0].to_radians(), knee: leg[1].to_radians(), sole: leg[2].to_radians() }
    }
}

impl Leg {
    /// Where the ankle is from the hip, ahead and up.
    pub fn ankle(&self, thigh: f32, shin: f32) -> (f32, f32) {
        let (s, c) = self.thigh.sin_cos();
        let (u, v) = (self.thigh - self.knee).sin_cos();
        (thigh * s + shin * u, -thigh * c - shin * v)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn most(gait: Going, of: impl Fn(Leg) -> f32) -> (f32, f32) {
        (0..200).map(|i| of(gait.leg(i as f32 / 200.0)).to_degrees()).fold((f32::MAX, f32::MIN), |(a, b), x| (a.min(x), b.max(x)))
    }

    /// The knee bends as far in the air as people's do: 67 and 70 degrees at a walk, and 94,
    /// 109 and 119 running at 2.5, 3.5 and 4.5 metres a second.
    #[test]
    fn knees_bend_as_peoples_do() {
        for (speed, want, near) in [(1.35, 65.0, 6.0), (2.7, 95.0, 9.0), (3.5, 108.0, 5.0), (4.5, 119.0, 8.0)] {
            let (least, bent) = most(Going::new(speed, 0.0, 0.0), |l| l.knee);
            assert!((bent - want).abs() < near, "at {speed} the knee bends {bent}, not {want}");
            assert!(least > 0.0, "at {speed} the knee bends backward, {least}");
        }
    }

    #[test]
    fn strides_are_as_long_as_peoples() {
        for (speed, want) in [(1.35, 1.41), (2.7, 2.0), (3.5, 2.46), (4.5, 2.96)] {
            let stride = Going::new(speed, 0.0, 0.0).stride();
            assert!((stride - want).abs() < 0.12, "{stride} at {speed}");
        }
    }

    /// The heel comes down first at a walk, and the toes leave last.
    #[test]
    fn a_foot_rolls_from_heel_to_toe() {
        for speed in [1.0, 1.6, 4.0] {
            let gait = Going::new(speed, 0.0, 0.0);
            assert!(gait.leg(0.0).sole > 0.06, "at {speed} {}", gait.leg(0.0).sole);
            assert!(gait.leg(gait.bears()).sole < -0.5, "at {speed} {}", gait.leg(gait.bears()).sole);
        }
    }

    /// The very numbers of the game they come from, so that it can take these for its own.
    #[test]
    fn they_are_the_curves_of_the_game_they_come_from() {
        let near = |gait: Going, phase: f32, [thigh, knee, sole]: [f32; 3]| {
            let leg = gait.leg(phase);
            assert!((leg.thigh - thigh).abs() < 1e-5 && (leg.knee - knee).abs() < 1e-5 && (leg.sole - sole).abs() < 1e-5, "{gait:?} at {phase}: {leg:?}");
        };
        near(Going::new(1.35, 0.0, 0.0), 0.1, [0.34551, 0.2830557, -0.022325521]);
        near(Going::new(1.35, 0.0, 0.0), 0.75, [0.361251, 1.0954217, -0.7206245]);
        near(Going::new(3.5, 0.0, 0.0), 0.6, [0.3439989, 1.6439312, -1.2802712]);
        near(Going::new(4.4, 0.0, 0.0), 0.02, [0.44252324, 0.35595408, 0.2055459]);
        near(Going::new(0.7, 1.0, 0.0), 0.8, [1.0128781, 1.7103598, -0.4006604]);
        near(Going::new(0.7, 0.0, 1.0), 0.3, [0.19022676, 0.50903803, 0.06795172]);
    }

    #[test]
    fn a_stride_ends_where_it_begins() {
        for gait in [Going::new(1.4, 0.0, 0.0), Going::new(4.0, 0.0, 0.0), Going::new(0.7, 1.0, 0.0), Going::new(0.7, 0.0, 1.0)] {
            let (a, b) = (gait.leg(0.0), gait.leg(0.9999));
            assert!((a.thigh - b.thigh).abs() < 0.01 && (a.knee - b.knee).abs() < 0.01 && (a.sole - b.sole).abs() < 0.02, "{a:?} {b:?}");
            // And nowhere does a joint jump.
            for i in 0..500 {
                let (a, b) = (gait.leg(i as f32 / 500.0), gait.leg((i + 1) as f32 / 500.0));
                assert!((a.knee - b.knee).abs() < 0.12 && (a.thigh - b.thigh).abs() < 0.08, "{gait:?} at {i}: {a:?} {b:?}");
            }
        }
    }
}
