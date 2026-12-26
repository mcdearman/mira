//! Details that share the existing bark, foliage and galvanised roof materials.
use super::{chance, hex, Shape, Skin, Vec3};

/// Branches sweep out sideways before turning up. A thinner fork reaches under
/// the crown, where the leaves otherwise appear to hang unsupported.
pub(super) fn branch(s: &mut Shape, from: Vec3, tip: Vec3, i: usize, kind: u8) {
    let reach = tip - from;
    let lateral = reach.cross(Vec3::Y).normalize_or(Vec3::X);
    let turn = chance(i, kind as usize, 41) - 0.5;
    let elbow = from + reach * 0.46 - Vec3::Y * (0.14 * reach.y) + lateral * turn * 0.68;
    let bark = Skin(0, hex(0x514134) * (0.80 + 0.36 * chance(i, 1, 72)));
    s.tube(bark, &[from, elbow, tip], &[0.126, 0.073, 0.028], 4);
    let off = lateral * turn.signum() * reach.length().min(3.0) * 0.29;
    s.tube(bark, &[elbow, tip + off], &[0.051, 0.009], 3);
}

/// Ridge folded up from the two adjoining sheets, with a darker side and a lighter lip. Not far
/// from the sheets' own grey, and wide for a seam: from across a field it is thinner than a
/// pixel, and one that stood out would sparkle there.
pub(super) fn seam(s: &mut Shape, a: Vec3, b: Vec3, side: f32) {
    let normal = (b - a).cross(Vec3::Z).normalize() * side;
    let rise = normal * 0.05;
    for sign in [-1.0, 1.0] {
        let d = Vec3::Z * (sign * 0.042);
        let mut points = [a + d, b + d, b + rise, a + rise];
        if sign * side > 0.0 {
            points.reverse();
        }
        s.quad(Skin(2, hex(if sign > 0.0 { 0x7d8385 } else { 0x969c9e })), points);
    }
}
