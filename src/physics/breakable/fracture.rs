//! Working out the pieces a thing breaks into: Voronoi cells of its shape.
//!
//! Points are scattered through it, more of them near where it was hit; each piece is the part of
//! it nearer one point than any other, which is the shape cut by the plane halfway between that
//! point and each of the others. Distances can be measured as if the thing were squashed along one
//! way, which makes the pieces long that way: wood splits along its grain. A thin thing (a pane,
//! a plank) has its points scattered over its middle, so that every piece goes right through it.

use glam::{Quat, Vec3};

use crate::{
    noise::Dice,
    physics::convex::{clip_solid, ConvexHull, Polygon},
};

/// A piece before it is a body: where it is in the shape's space, and which of its faces were cut.
pub(crate) struct Cut {
    /// About its own centre of mass and turned to its axes.
    pub hull: ConvexHull,
    /// Where its centre of mass is, and how it is turned, in the space of what it broke from.
    pub centre: Vec3,
    pub turn: Quat,
    /// For each of its hull's faces, whether it is new (inside what it broke from).
    pub cut: Vec<bool>,
    pub volume: f32,
}

/// A face that may be one that was cut.
#[derive(Clone)]
pub(crate) struct Side {
    pub polygon: Polygon,
    pub cut: bool,
}

/// A solid's faces, with which were cut.
pub(crate) type Solid = Vec<Side>;

/// A hull's faces as a solid, those that `cut` names marked as cut.
pub(crate) fn solid_of(hull: &ConvexHull, cut: &[bool]) -> Solid {
    hull.polygons().into_iter().enumerate().map(|(i, polygon)| Side { polygon, cut: cut.get(i).copied().unwrap_or(false) }).collect()
}

/// A solid cut by a plane, keeping what is under it; the new face is a cut one.
fn clip(solid: &Solid, n: Vec3, d: f32) -> Option<Solid> {
    let polygons: Vec<Polygon> = solid.iter().map(|s| s.polygon.clone()).collect();
    let (out, changed) = clip_solid(&polygons, n, d)?;
    if !changed {
        return Some(solid.clone());
    }
    // The faces that were there keep their marks, in order; a face in no plane that was there
    // is the cut.
    let mut had = solid.iter();
    let sides = out
        .into_iter()
        .map(|polygon| {
            let cut = had.by_ref().find(|s| s.polygon.normal == polygon.normal && s.polygon.offset == polygon.offset).is_none_or(|s| s.cut);
            Side { polygon, cut }
        })
        .collect();
    Some(sides)
}

/// How a thing breaks.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Pattern {
    /// About how many pieces.
    pub pieces: usize,
    /// Distances along each of the shape's axes count this much: less than one along a grain.
    pub stretch: Vec3,
    /// How much of the points gather round where it was hit, 0 to 1.
    pub gather: f32,
    /// Points go round where it was hit in rings, as glass cracks.
    pub rings: bool,
    pub seed: u32,
}

/// The pieces a convex solid breaks into, hit at `hit` (in its own space).
pub(crate) fn shatter(solid: &Solid, hit: Vec3, pattern: &Pattern) -> Vec<Cut> {
    let points: Vec<Vec3> = solid.iter().flat_map(|s| s.polygon.points.iter().copied()).collect();
    if points.is_empty() {
        return Vec::new();
    }
    let low = points.iter().copied().fold(Vec3::MAX, Vec3::min);
    let high = points.iter().copied().fold(Vec3::MIN, Vec3::max);
    let size = high - low;
    let middle = (low + high) * 0.5;
    let inside = |p: Vec3| solid.iter().all(|s| s.polygon.normal.dot(p) <= s.polygon.offset - 1e-5);
    // A thin thing breaks right through: its points lie in its middle.
    let thin = (0..3).min_by(|&a, &b| size[a].total_cmp(&size[b])).unwrap_or(1);
    let flat = size[thin] * 6.0 < size[(thin + 1) % 3].min(size[(thin + 2) % 3]);
    let hit = hit.clamp(low, high);
    let mut dice = Dice::new(pattern.seed);
    let mut seeds: Vec<Vec3> = Vec::with_capacity(pattern.pieces);
    let reach = size.max_element();
    let wanted = pattern.pieces.clamp(2, 64);
    let mut tries = 0;
    while seeds.len() < wanted && tries < wanted * 40 {
        tries += 1;
        let ring = (tries as f32 / 5.0).floor();
        let radius = reach * 0.07 * (ring + dice.between(0.3, 1.0)).powf(1.3);
        let mut p = if pattern.rings && radius < reach {
            // Rings round the hit, closer together near it, a few spokes in each; past the
            // furthest ring, anywhere.
            let angle = (tries as f32 % 5.0 + dice.between(-0.35, 0.35)) / 5.0 * std::f32::consts::TAU + ring * 0.7;
            let (u, v) = ((thin + 1) % 3, (thin + 2) % 3);
            let mut p = hit;
            p[u] += angle.cos() * radius;
            p[v] += angle.sin() * radius;
            p
        } else if !pattern.rings && dice.unit() < pattern.gather {
            let dir = Vec3::new(dice.between(-1.0, 1.0), dice.between(-1.0, 1.0), dice.between(-1.0, 1.0));
            hit + dir * reach * 0.45 * dice.unit().powi(2)
        } else {
            low + Vec3::new(dice.unit(), dice.unit(), dice.unit()) * size
        };
        if flat {
            p[thin] = middle[thin];
        }
        if !inside(p) || seeds.iter().any(|s| ((*s - p) * pattern.stretch).length() < reach * 0.02) {
            continue;
        }
        seeds.push(p);
    }
    if seeds.len() < 2 {
        return Vec::new();
    }
    let s2 = pattern.stretch * pattern.stretch;
    let mut out = Vec::with_capacity(seeds.len());
    for (i, &si) in seeds.iter().enumerate() {
        // Nearest first: they cut most, and once the next is further than twice the piece's
        // furthest corner, none after it can cut.
        let mut others: Vec<(f32, Vec3)> = seeds.iter().enumerate().filter(|(j, _)| *j != i).map(|(_, &sj)| (((sj - si) * pattern.stretch).length_squared(), sj)).collect();
        others.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut cell = Some(solid.clone());
        for (dist2, sj) in others {
            let Some(now) = &cell else { break };
            let furthest = now.iter().flat_map(|s| s.polygon.points.iter()).map(|p| ((*p - si) * pattern.stretch).length_squared()).fold(0.0, f32::max);
            if dist2 > furthest * 4.0 {
                break;
            }
            // Halfway between the two, as distance is measured here.
            let n = (sj - si) * s2;
            let d = ((sj * pattern.stretch).length_squared() - (si * pattern.stretch).length_squared()) * 0.5;
            let len = n.length();
            if len < 1e-9 {
                continue;
            }
            cell = clip(now, n / len, d / len);
        }
        if let Some(cell) = cell.and_then(|cell| piece_of(&cell)) {
            out.push(cell);
        }
    }
    out
}

/// A solid as a piece, or none if it is too small or comes to nothing.
pub(crate) fn piece_of(solid: &Solid) -> Option<Cut> {
    let polygons: Vec<Polygon> = solid.iter().map(|s| s.polygon.clone()).collect();
    let hull = ConvexHull::from_polygons(&polygons)?;
    let volume = hull.volume();
    if volume.is_nan() || volume <= 1e-8 {
        return None;
    }
    // Which of the hull's faces were cut: those in a plane that a cut one is in.
    let cut = hull
        .faces()
        .iter()
        .map(|f| solid.iter().any(|s| s.cut && s.polygon.normal.dot(f.normal) > 1.0 - 1e-5 && (s.polygon.offset - f.offset).abs() < 1e-4))
        .collect();
    let (hull, centre, turn) = hull.centred();
    Some(Cut { hull, centre, turn, cut, volume })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::physics::convex::box_polygons;
    use crate::physics::Aabb;

    fn block(half: Vec3) -> Solid {
        box_polygons(Aabb { min: -half, max: half }).into_iter().map(|polygon| Side { polygon, cut: false }).collect()
    }

    fn pattern(pieces: usize) -> Pattern {
        Pattern { pieces, stretch: Vec3::ONE, gather: 0.5, rings: false, seed: 7 }
    }

    #[test]
    fn the_pieces_fill_what_they_broke_from_and_no_more() {
        let half = Vec3::new(0.5, 0.3, 0.2);
        let pieces = shatter(&block(half), Vec3::new(0.4, 0.0, 0.2), &pattern(20));
        assert!(pieces.len() >= 15, "{}", pieces.len());
        let total: f32 = pieces.iter().map(|p| p.volume).sum();
        let whole = 8.0 * half.x * half.y * half.z;
        assert!((total - whole).abs() < whole * 1e-3, "{total} of {whole}");
        // Each piece's centre is inside the block, and each has outside faces and cut faces.
        for p in &pieces {
            assert!(p.centre.abs().cmple(half).all());
            assert!(p.cut.iter().any(|c| *c), "a piece has a face that was cut");
        }
        assert!(pieces.iter().any(|p| p.cut.iter().any(|c| !*c)), "and some have the outside");
    }

    #[test]
    fn they_are_smaller_where_it_was_hit() {
        let half = Vec3::splat(0.5);
        let hit = Vec3::new(0.5, 0.5, 0.5);
        let pieces = shatter(&block(half), hit, &Pattern { gather: 0.8, ..pattern(24) });
        let (near, far): (Vec<&Cut>, Vec<&Cut>) = pieces.iter().partition(|p| p.centre.distance(hit) < 0.6);
        let mean = |all: &[&Cut]| all.iter().map(|p| p.volume).sum::<f32>() / all.len().max(1) as f32;
        assert!(!near.is_empty() && !far.is_empty() && mean(&near) < mean(&far), "{} {}", mean(&near), mean(&far));
    }

    #[test]
    fn a_pane_breaks_into_shards_that_go_right_through_it() {
        let half = Vec3::new(0.5, 0.75, 0.003);
        let pieces = shatter(&block(half), Vec3::new(0.1, 0.2, 0.003), &Pattern { rings: true, ..pattern(24) });
        assert!(pieces.len() >= 18);
        for p in &pieces {
            // As thick as the pane.
            let deep = p.hull.points.iter().map(|q| (p.turn * *q).z).fold(f32::MIN, f32::max) - p.hull.points.iter().map(|q| (p.turn * *q).z).fold(f32::MAX, f32::min);
            assert!((deep - 0.006).abs() < 1e-4, "{deep}");
        }
    }

    #[test]
    fn wood_splits_along_its_grain() {
        // A board a metre long in X, cut with distances along X counting little.
        let half = Vec3::new(0.5, 0.08, 0.01);
        let pieces = shatter(&block(half), Vec3::ZERO, &Pattern { stretch: Vec3::new(0.15, 1.0, 1.0), gather: 0.0, ..pattern(5) });
        let long = pieces.iter().filter(|p| {
            let extent = |axis: Vec3| p.hull.points.iter().map(|q| (p.turn * *q).dot(axis)).fold(f32::MIN, f32::max) - p.hull.points.iter().map(|q| (p.turn * *q).dot(axis)).fold(f32::MAX, f32::min);
            extent(Vec3::X) > extent(Vec3::Y) * 2.0
        });
        assert!(long.count() * 2 >= pieces.len(), "most pieces are splinters along the board");
    }

    #[test]
    fn a_piece_breaks_again_and_keeps_its_cut_faces() {
        let pieces = shatter(&block(Vec3::splat(0.5)), Vec3::ZERO, &pattern(6));
        let big = pieces.iter().max_by(|a, b| a.volume.total_cmp(&b.volume)).unwrap();
        let again = shatter(&solid_of(&big.hull, &big.cut), Vec3::ZERO, &pattern(4));
        let total: f32 = again.iter().map(|p| p.volume).sum();
        assert!((total - big.volume).abs() < big.volume * 2e-3, "{total} {}", big.volume);
        assert!(again.iter().any(|p| p.cut.iter().filter(|c| **c).count() >= 2));
    }
}
