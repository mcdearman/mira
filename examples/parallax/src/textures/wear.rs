//! Surface wear in tile space. The masks drive relief and finish as well as colour.
use super::{fractal2, gradient2, smoothstep, Vec2};

pub(super) fn scratches(p: Vec2, along: Vec2, fine: f32, seed: u32) -> f32 {
    // Integer lattice transforms keep the projected noise periodic in both axes.
    let across = Vec2::new(-along.y, along.x);
    let q = Vec2::new(p.dot((along * 2.0).round()), p.dot((across * fine).round()));
    let line = gradient2(q, 1, seed).abs();
    let there = smoothstep(0.08, 0.38, fractal2(p * 5.0, 5, 3, 0.5, seed + 9));
    (1.0 - smoothstep(0.01, 0.095, line)) * there
}

/// Ragged enamel loss around screw heads and exposed lips.
pub(super) fn chips(edge: f32, radius: f32, grain: f32, craze: f32) -> f32 {
    let lip = 1.0 - smoothstep(0.001, 0.007, (edge - 0.009).abs());
    let head = 1.0 - smoothstep(0.0, 0.006, (radius - 0.014).abs());
    lip.max(head) * smoothstep(0.06, 0.32, grain + 0.22 * craze)
}

/// The saw cuts successive growth rings, narrowing at the edge of each band.
pub(super) fn figure(p: Vec2) -> (f32, f32) {
    let q = p.y + 0.072 * fractal2(p * 2.0, 2, 3, 0.5, 41);
    let phase = q * 17.0 + 0.62 * gradient2(Vec2::new(p.x * 3.0, q * 6.0), 3, 44);
    let band = (phase * std::f32::consts::TAU).cos() * 0.5 + 0.5;
    (q, 0.38 * band + 0.62 * band.powi(5))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn diagonal_marks_repeat_across_both_edges() {
        let mark = |p| scratches(p * 6.0, Vec2::new(0.8, 0.6), 26.0, 26);
        for i in 0..64 {
            let p = Vec2::new(i as f32 / 64.0, 0.125);
            for shift in [Vec2::X, Vec2::Y] {
                assert!((mark(p) - mark(p + shift)).abs() < 1e-4);
            }
        }
    }
}
