//! Where every blade is and how many of them are drawn: the same here as on the card, where
//! `grass.wgsl` works it out for each corner it draws. A blade is nothing but its number in its
//! patch, so none of them is stored, and one that is left behind is there again on the way back.

use glam::{Vec2, Vec3, Vec4};

use crate::noise::smoothstep;

/// How wide a patch is, in metres. Patches lie on the world's own squares of this size.
pub const PATCH: f32 = 4.0;
/// Blades to a patch where they are all drawn and [`thick`](super::Grass::thick) is 1.
pub const BLADES: u32 = 6000;
/// Patches nearer than this have every blade; beyond it there are fewer, and wider.
const FULL: f32 = 8.0;
/// Blades grow in tufts of this many, and stand this far from the middle of theirs.
const TUFT: u32 = 9;
const SPREAD: f32 = 0.11;

/// A number from 0 to 1 for a number: the card's own dice.
pub(super) fn roll(n: u32) -> f32 {
    let h = n.wrapping_mul(747_796_405).wrapping_add(2_891_336_453);
    let h = ((h >> ((h >> 28) + 4)) ^ h).wrapping_mul(277_803_737);
    ((h >> 22) ^ h) as f32 / 4_294_967_295.0
}

/// What the blades of a patch are counted from, given its lowest corner.
pub(super) fn seed(corner: Vec2) -> u32 {
    let side = |n: f32| ((f64::from(n) * 8.0) as i64 + 65_536) as u32;
    side(corner.x).wrapping_mul(104_729).wrapping_add(side(corner.y).wrapping_mul(7919))
}

/// One blade of a patch.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Blade {
    /// Where it comes out of the ground, X and Z.
    pub root: Vec2,
    /// It grows where grass is at least this thick, 0 to 1.
    pub needs: f32,
    /// How tall it is as a part of the tallest there.
    pub tall: f32,
}

/// The blade of a number in the patch whose lowest corner is at `corner`, which is a whole number
/// of [`PATCH`]es from the middle of the world. It may stand a little outside its patch.
pub fn blade(corner: Vec2, number: u32) -> Blade {
    let own = seed(corner);
    let seed = own.wrapping_add(number.wrapping_mul(131));
    let r = |k: u32| roll(seed.wrapping_add(k));
    let tuft = own.wrapping_add((number / TUFT).wrapping_mul(97)).wrapping_add(50_000);
    let middle = corner + Vec2::new(roll(tuft), roll(tuft.wrapping_add(1))) * PATCH;
    let around = Vec2::from_angle(r(0) * std::f32::consts::TAU);
    Blade { root: middle + around * r(1).sqrt() * SPREAD, needs: r(2), tall: 0.3 + 0.7 * r(3) * r(3) }
}

/// What part of its blades a patch draws, this far from the eye.
pub(super) fn part(away: f32, quality: f32) -> f32 {
    (FULL / away.max(FULL)).powf(1.6).max(0.045) * quality
}

/// How much wider they are drawn for being fewer.
pub(super) fn wider(part: f32) -> f32 {
    1.22 * (1.0 / part.powf(0.62)).min(5.0)
}

/// How many corners a blade is drawn with: fewer where fewer blades, and so farther ones,
/// are drawn. The shader works it out the same way.
pub(super) fn corners(part: f32) -> u32 {
    if part > 0.7 {
        9
    } else if part > 0.14 {
        5
    } else {
        3
    }
}

/// Of the blades a patch draws, the part at the end that is on its way in or out, and drawn
/// shorter: as one comes nearer they grow, and do not spring up.
pub(super) fn coming(away: f32) -> f32 {
    0.14 * smoothstep(FULL, FULL * 1.6, away)
}

/// Whether any of a box may be on the inner side of all of some planes.
pub(super) fn within(planes: &[Vec4], low: Vec3, high: Vec3) -> bool {
    planes.iter().all(|plane| {
        let way = plane.truncate();
        let furthest = Vec3::select(way.cmpge(Vec3::ZERO), high, low);
        way.dot(furthest) + plane.w >= 0.0
    })
}
