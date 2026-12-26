//! People, seen from a way off: round-limbed, dressed, and nobody in particular.

use mira::prelude::*;

use super::common::TRIM;
use super::shape::{hex, Shape, Skin};

/// Where the parts of a person are.
pub struct Figure {
    /// The hips' height, or `None` if only the upper half is there.
    legs: Option<[[Vec3; 3]; 2]>,
    hips: Vec3,
    neck: Vec3,
    head: Vec3,
    /// Shoulder, elbow and hand, right then left.
    arms: [[Vec3; 3]; 2],
    helmet: bool,
}

impl Figure {
    /// Someone standing in a hatch with both hands to a gun at height `gun`.
    pub fn gunner(gun: f32) -> Self {
        Self {
            legs: None,
            hips: Vec3::new(0.0, -0.02, 0.2),
            neck: Vec3::new(0.0, 0.5, 0.12),
            head: Vec3::new(0.02, 0.66, 0.06),
            arms: [
                [Vec3::new(0.2, 0.44, 0.12), Vec3::new(0.27, gun - 0.16, -0.04), Vec3::new(0.03, gun - 0.05, -0.08)],
                [Vec3::new(-0.2, 0.44, 0.1), Vec3::new(-0.24, gun - 0.14, -0.14), Vec3::new(-0.04, gun - 0.05, -0.34)],
            ],
            helmet: true,
        }
    }

    /// Someone standing by a road, one arm out to the side and up: stop.
    pub fn standing() -> Self {
        Self {
            legs: Some([
                [Vec3::new(0.1, 0.92, 0.0), Vec3::new(0.13, 0.5, -0.03), Vec3::new(0.15, 0.09, 0.02)],
                [Vec3::new(-0.1, 0.92, 0.0), Vec3::new(-0.14, 0.5, -0.02), Vec3::new(-0.17, 0.09, 0.03)],
            ]),
            hips: Vec3::new(0.0, 0.92, 0.0),
            neck: Vec3::new(0.0, 1.47, 0.0),
            head: Vec3::new(0.0, 1.63, -0.02),
            arms: [
                [Vec3::new(0.2, 1.41, 0.0), Vec3::new(0.46, 1.44, -0.06), Vec3::new(0.7, 1.5, -0.12)],
                [Vec3::new(-0.2, 1.41, 0.0), Vec3::new(-0.27, 1.14, 0.03), Vec3::new(-0.25, 0.9, -0.08)],
            ],
            helmet: false,
        }
    }

    pub fn draw(&self, s: &mut Shape) {
        let cloth = Skin(TRIM, hex(0x222a38));
        let vest = Skin(TRIM, hex(0x15181d));
        let dark = Skin(TRIM, hex(0x101113));
        let skin = Skin(TRIM, hex(0x8d6a52));
        // The trunk: an oval, wider at the shoulders, with a vest over it.
        let up = self.neck - self.hips;
        let ring = |t: f32, wide: f32, deep: f32, k: usize| {
            let (sin, cos) = (std::f32::consts::TAU * (k % 10) as f32 / 10.0).sin_cos();
            self.hips + up * t + Vec3::new(cos * wide, 0.0, sin * deep)
        };
        let rows = [(-0.06, 0.145, 0.1), (0.1, 0.165, 0.115), (0.22, 0.155, 0.11), (0.25, 0.185, 0.135), (0.6, 0.2, 0.15), (0.82, 0.19, 0.135), (0.95, 0.12, 0.09), (1.06, 0.055, 0.06), (1.2, 0.05, 0.055)];
        s.sheet(11, rows.len(), |k, r| ring(rows[r].0, rows[r].1, rows[r].2, k), |_, r| Some(match r {
            0 | 1 => cloth,
            2..=5 => vest,
            6 => cloth,
            _ => skin,
        }));
        // A belt and what hangs on it.
        for (x, z) in [(0.17, 0.0), (-0.17, 0.02), (0.1, -0.12), (-0.1, -0.12)] {
            s.slab(dark, self.hips + up * 0.1 + Vec3::new(x, -0.02, z), Vec3::new(0.03, 0.06, 0.035), 0.01);
        }
        for arm in self.arms {
            let [a, b, c] = arm;
            s.tube(cloth, &[a, a.lerp(b, 0.5), b, b.lerp(c, 0.45), b.lerp(c, 0.9)], &[0.068, 0.06, 0.05, 0.048, 0.036], 7);
            s.egg(dark, c, Vec3::new(0.045, 0.045, 0.05), 6, 4);
            s.egg(cloth, a, Vec3::splat(0.075), 7, 4);
        }
        if let Some(legs) = self.legs {
            for [a, b, c] in legs {
                s.tube(cloth, &[a + Vec3::Y * 0.03, a.lerp(b, 0.5), b, b.lerp(c, 0.5), c], &[0.098, 0.085, 0.066, 0.064, 0.056], 8);
                s.slab(dark, Vec3::new(c.x, 0.05, c.z - 0.045), Vec3::new(0.048, 0.05, 0.135), 0.025);
            }
        }
        s.egg(skin, self.head, Vec3::new(0.077, 0.115, 0.092), 9, 7);
        if self.helmet {
            s.egg(Skin(TRIM, hex(0x2b3138)), self.head + Vec3::new(0.0, 0.045, 0.012), Vec3::new(0.112, 0.105, 0.13), 10, 6);
            s.slab(Skin(TRIM, hex(0x0b0c0e)), self.head + Vec3::new(0.0, 0.01, -0.085), Vec3::new(0.07, 0.032, 0.025), 0.015);
        } else {
            // A flat cap with a peak.
            let at = self.head + Vec3::Y * 0.075;
            s.with(Mat4::from_translation(at) * Mat4::from_rotation_z(std::f32::consts::FRAC_PI_2), |s| {
                s.turned(&[(0.065, 0.0, cloth), (0.06, 0.115, cloth), (0.03, 0.125, cloth), (0.0, 0.092, dark), (-0.02, 0.092, dark), (-0.02, 0.0, dark)], 12);
            });
            s.slab(dark, at + Vec3::new(0.0, -0.012, -0.1), Vec3::new(0.065, 0.008, 0.045), 0.006);
        }
    }
}
