//! Recessed radiator fins. Reuse body materials and follow each nose's rake.
use super::{hex, Shape, Skin, Vec3, TRIM};

pub fn fins(s: &mut Shape, point: impl Fn(f32, f32, f32) -> Vec3, count: i32) {
    for i in -count..=count {
        let x = i as f32 / (count as f32 + 1.0);
        let foot = point(x, 0.0, 0.0);
        let top = point(x, 1.0, 0.0);
        let edge = point(x + 0.017, 0.0, 0.006);
        let end = point(x + 0.017, 1.0, 0.006);
        s.quad(Skin(TRIM, hex(0x42484c)), [edge, foot, top, end]);
        s.quad(
            Skin(TRIM, hex(0x24272a)),
            [point(x + 0.034, 0.0, 0.0), edge, end, point(x + 0.034, 1.0, 0.0)],
        );
    }
}
