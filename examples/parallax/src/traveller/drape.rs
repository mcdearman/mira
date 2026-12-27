//! Folds in the rest pose, carried by the coat's existing skin weights.
use super::Vec3;

/// A rolled ridge followed by a narrower valley. Width and distance are metres.
fn roll(d: f32, width: f32) -> f32 {
    let x = d / width;
    (1.0 - x * x).max(0.0).powi(2) - 0.55 * (1.0 - ((x - 0.93) * 1.4).powi(2)).max(0.0).powi(2)
}

pub(super) fn waist(p: Vec3) -> f32 {
    if !(1.04..1.32).contains(&p.y) {
        return 0.0;
    }
    // Fabric blouses above the belt. The button placket holds the centre flat, and the pack's
    // straps hold what is under them.
    let x = p.x.abs();
    let tension = ((x - 0.125) * 16.0).clamp(0.0, 1.0) * ((0.235 - x) * 22.0).clamp(0.0, 1.0);
    let y = p.y - 1.104 - 0.19 * x - 0.12 * p.z - 0.05 * p.x;
    tension * (0.011 * roll(y, 0.036) + 0.007 * roll(y - 0.047 - 0.17 * x, 0.028))
}

pub(super) fn sleeve(offset: Vec3, axis: Vec3) -> f32 {
    if offset.length_squared() > 0.027 {
        return 0.0;
    }
    let t = offset.dot(axis);
    let radial = offset - axis * t;
    let bend = t + 0.44 * radial.z;
    let fade = ((0.16 - offset.length()) * 25.0).clamp(0.0, 1.0);
    fade * (0.009 * roll(bend + 0.037, 0.029) + 0.007 * roll(t - 0.035 - 0.3 * radial.z, 0.025))
}

/// Long flutes diverge below the belt. Integer harmonics meet across the back seam.
pub(super) fn pleats(angle: f32, t: f32) -> f32 {
    let twist = angle + 0.09 * (2.0 * angle + 2.1 * t).sin() + 0.05 * t;
    let flute = 7.0 * twist + 0.6;
    1.0 + t * (0.068 * flute.sin() + 0.023 * (2.0 * flute + 0.8).sin() + 0.019 * (4.0 * angle - t).cos())
}
