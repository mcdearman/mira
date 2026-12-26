//! Radiator fins behind a grille's bars, of the body's own materials.
use super::{hex, Shape, Skin, Vec3, TRIM};

/// `count` fins to each side of the middle one. `point` is the place a way across, from -1 to 1,
/// a way up, from 0 to 1, and so far out. A nose that curves needs them in as many `steps` as
/// the panel they stand on, or they sink into it between their ends.
pub fn fins(s: &mut Shape, point: impl Fn(f32, f32, f32) -> Vec3, count: i32, steps: usize) {
    for i in -count..=count {
        let x = i as f32 / (count as f32 + 1.0);
        for k in 0..steps {
            let (low, high) = (k as f32 / steps as f32, (k + 1) as f32 / steps as f32);
            let (edge, end) = (point(x + 0.017, low, 0.006), point(x + 0.017, high, 0.006));
            s.quad(Skin(TRIM, hex(0x42484c)), [edge, point(x, low, 0.0), point(x, high, 0.0), end]);
            s.quad(Skin(TRIM, hex(0x24272a)), [point(x + 0.034, low, 0.0), edge, end, point(x + 0.034, high, 0.0)]);
        }
    }
}
