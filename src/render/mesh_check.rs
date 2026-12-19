//! Whether a mesh is sound, and how far apart two meshes are: for checking models that a
//! program made or changed, such as a learner editing them, before they are drawn or scored.
//!
//! [`check`] counts what is wrong with a mesh: triangles with no area, points that are not
//! numbers, indices past the end, edges open to the outside or shared by more than two
//! triangles, neighbours wound against each other, and normals pointing away from their
//! triangles. Vertices at the same place are taken as one, so a mesh split at its seams (as
//! glTF files are, for their normals and texture coordinates) is still closed.
//!
//! [`chamfer`] is the mean distance from each point of one set to the nearest of the other,
//! both ways and averaged: with points spread over each mesh's surface by
//! [`surface_points`], how far one shape is from the other, in the meshes' own units.
//!
//! ```ignore
//! let report = mesh_check::check(&mesh);
//! assert!(report.sound() && report.closed());
//! let distance = mesh_check::chamfer(&surface_points(&made, 4096, 1), &surface_points(&wanted, 4096, 1));
//! ```

use std::collections::HashMap;

use glam::Vec3;

use super::Mesh;

/// What [`check`] found wrong with a mesh, by how many of each.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MeshReport {
    pub triangles: usize,
    /// Indices that name no vertex, and index lists not a whole number of triangles.
    pub bad_indices: usize,
    /// Vertices with a position or normal that is not a finite number.
    pub not_finite: usize,
    /// Triangles with no area to speak of, or two corners the same.
    pub degenerate: usize,
    /// Edges with a triangle on one side only: holes, or the edge of an open surface.
    pub open_edges: usize,
    /// Edges shared by more than two triangles.
    pub non_manifold_edges: usize,
    /// Edges whose two triangles run along them the same way, so one of the two faces the
    /// wrong way.
    pub flipped_edges: usize,
    /// Vertices whose normal points away from (more than a right angle off) the triangles
    /// that use it.
    pub bad_normals: usize,
}

impl MeshReport {
    /// Nothing that would draw wrongly or fail: every index good, every number finite, no
    /// triangle without area, every pair of neighbours wound alike, normals facing out.
    pub fn sound(&self) -> bool {
        self.bad_indices == 0 && self.not_finite == 0 && self.degenerate == 0 && self.flipped_edges == 0 && self.bad_normals == 0
    }

    /// A closed surface: every edge between exactly two triangles. A solid needs this; a
    /// sheet, a leaf or a flag does not have it.
    pub fn closed(&self) -> bool {
        self.triangles > 0 && self.open_edges == 0 && self.non_manifold_edges == 0
    }
}

/// Counts what is wrong with `mesh`. See [`MeshReport`].
pub fn check(mesh: &Mesh) -> MeshReport {
    let mut report = MeshReport {
        triangles: mesh.indices.len() / 3,
        bad_indices: mesh.indices.len() % 3,
        ..Default::default()
    };
    let positions: Vec<Vec3> = mesh.vertices.iter().map(|v| Vec3::from(v.position)).collect();
    report.not_finite = mesh
        .vertices
        .iter()
        .filter(|v| !(Vec3::from(v.position).is_finite() && Vec3::from(v.normal).is_finite()))
        .count();
    // Vertices at one place are one corner, however many copies the mesh holds of it.
    let (min, max) = positions.iter().filter(|p| p.is_finite()).fold((Vec3::INFINITY, Vec3::NEG_INFINITY), |(min, max), &p| (min.min(p), max.max(p)));
    let size = if min.is_finite() { (max - min).max_element().max(f32::MIN_POSITIVE) } else { 1.0 };
    let step = size * 1e-5;
    let mut corners: HashMap<[i64; 3], u32> = HashMap::new();
    let corner: Vec<u32> = positions
        .iter()
        .map(|p| {
            let key = (*p / step).round().as_i64vec3().to_array();
            let next = corners.len() as u32;
            *corners.entry(key).or_insert(next)
        })
        .collect();

    // Each edge, from one corner to another, and which way each triangle runs along it.
    let mut edges: HashMap<(u32, u32), (u32, u32)> = HashMap::new();
    // The area-weighted normals of the triangles about each vertex.
    let mut around = vec![Vec3::ZERO; positions.len()];
    let smallest = size * size * 1e-12;
    for triangle in mesh.indices.chunks_exact(3) {
        if triangle.iter().any(|&i| i as usize >= positions.len()) {
            report.bad_indices += 1;
            continue;
        }
        let [a, b, c] = [0, 1, 2].map(|k| triangle[k] as usize);
        let [ca, cb, cc] = [a, b, c].map(|i| corner[i]);
        let normal = (positions[b] - positions[a]).cross(positions[c] - positions[a]);
        // An area that is not a number is no area either.
        let flat = normal.length_squared().partial_cmp(&smallest) != Some(std::cmp::Ordering::Greater);
        if ca == cb || cb == cc || cc == ca || flat {
            report.degenerate += 1;
            continue;
        }
        for i in [a, b, c] {
            around[i] += normal;
        }
        for (from, to) in [(ca, cb), (cb, cc), (cc, ca)] {
            let ways = edges.entry((from.min(to), from.max(to))).or_default();
            if from < to {
                ways.0 += 1;
            } else {
                ways.1 += 1;
            }
        }
    }
    for &(forward, back) in edges.values() {
        match forward + back {
            1 => report.open_edges += 1,
            2 if forward != 1 => report.flipped_edges += 1,
            2 => {}
            _ => report.non_manifold_edges += 1,
        }
    }
    report.bad_normals = mesh
        .vertices
        .iter()
        .zip(&around)
        .filter(|(vertex, faces)| **faces != Vec3::ZERO && Vec3::from(vertex.normal).dot(**faces) < 0.0)
        .count();
    report
}

/// `count` points spread evenly over the surface of `mesh`, by area, the same for the same
/// `seed`. Triangles that are not sound (bad indices, no area) are left out.
pub fn surface_points(mesh: &Mesh, count: usize, seed: u64) -> Vec<Vec3> {
    let position = |i: u32| mesh.vertices.get(i as usize).map(|v| Vec3::from(v.position));
    let triangles: Vec<[Vec3; 3]> = mesh
        .indices
        .chunks_exact(3)
        .filter_map(|t| Some([position(t[0])?, position(t[1])?, position(t[2])?]))
        .filter(|[a, b, c]| (*b - *a).cross(*c - *a).length().is_finite())
        .collect();
    // The running total of area, to pick a triangle in proportion to its own.
    let mut total = 0.0f64;
    let sums: Vec<f64> = triangles
        .iter()
        .map(|[a, b, c]| {
            total += f64::from((*b - *a).cross(*c - *a).length());
            total
        })
        .collect();
    if total <= 0.0 {
        return Vec::new();
    }
    // xorshift64*: small, quick and the same everywhere.
    let mut state = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    let mut random = move || {
        state ^= state >> 12;
        state ^= state << 25;
        state ^= state >> 27;
        (state.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 11) as f64 / (1u64 << 53) as f64
    };
    (0..count)
        .map(|_| {
            let at = random() * total;
            let [a, b, c] = triangles[sums.partition_point(|&sum| sum < at).min(triangles.len() - 1)];
            let (mut u, mut v) = (random() as f32, random() as f32);
            if u + v > 1.0 {
                (u, v) = (1.0 - u, 1.0 - v);
            }
            a + (b - a) * u + (c - a) * v
        })
        .collect()
}

/// The chamfer distance between two sets of points: the mean distance from each point of
/// `a` to the nearest of `b`, and from each of `b` to the nearest of `a`, averaged. Zero for
/// the same points; infinite when one set is empty and the other is not.
pub fn chamfer(a: &[Vec3], b: &[Vec3]) -> f32 {
    match (a.is_empty(), b.is_empty()) {
        (true, true) => 0.0,
        (true, false) | (false, true) => f32::INFINITY,
        _ => (mean_nearest(a, b) + mean_nearest(b, a)) * 0.5,
    }
}

/// The mean distance from each point of `from` to the nearest of `to`. The points of `to` are
/// sorted along x, so each search looks only as far along x as the nearest found so far.
fn mean_nearest(from: &[Vec3], to: &[Vec3]) -> f32 {
    let mut sorted = to.to_vec();
    sorted.sort_by(|p, q| p.x.total_cmp(&q.x));
    let sum: f64 = from
        .iter()
        .map(|p| {
            let start = sorted.partition_point(|q| q.x < p.x);
            let mut best = f32::INFINITY;
            for q in &sorted[start..] {
                if (q.x - p.x) * (q.x - p.x) >= best {
                    break;
                }
                best = best.min(p.distance_squared(*q));
            }
            for q in sorted[..start].iter().rev() {
                if (p.x - q.x) * (p.x - q.x) >= best {
                    break;
                }
                best = best.min(p.distance_squared(*q));
            }
            f64::from(best.sqrt())
        })
        .sum();
    (sum / from.len() as f64) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The engine's own shapes are sound and closed, seams and all.
    #[test]
    fn the_engines_solids_are_sound_and_closed() {
        for (name, mesh) in [("cube", Mesh::cube(1.0)), ("cylinder", Mesh::cylinder(0.5, 1.0, 16))] {
            let report = check(&mesh);
            assert!(report.sound(), "{name}: {report:?}");
            assert!(report.closed(), "{name}: {report:?}");
        }
        // A sphere of latitude and longitude is closed, but has a ring of triangles with no
        // area at each pole, where the corners of the top and bottom rows meet in one.
        let sphere = check(&Mesh::uv_sphere(0.5, 24, 12));
        assert!(sphere.closed(), "{sphere:?}");
        assert_eq!(sphere.degenerate, 2 * 24, "{sphere:?}");
        // A plane is sound, and open all round.
        let plane = check(&Mesh::plane(1.0));
        assert!(plane.sound() && !plane.closed(), "{plane:?}");
    }

    /// What is wrong with a broken mesh is found and counted.
    #[test]
    fn what_is_wrong_is_found() {
        let mut flipped = Mesh::cube(1.0);
        flipped.indices.swap(0, 1);
        let report = check(&flipped);
        assert!(report.flipped_edges > 0 && report.bad_normals > 0, "{report:?}");

        let mut holed = Mesh::cube(1.0);
        holed.indices.truncate(holed.indices.len() - 3);
        assert_eq!(check(&holed).open_edges, 3);

        let mut broken = Mesh::cube(1.0);
        broken.indices.push(10_000);
        broken.vertices[0].position[1] = f32::NAN;
        let report = check(&broken);
        assert!(report.bad_indices > 0 && report.not_finite == 1 && !report.sound(), "{report:?}");

        let mut flat = Mesh::cube(1.0);
        let first = flat.indices[0];
        flat.indices[1] = first;
        assert_eq!(check(&flat).degenerate, 1);
    }

    /// Points on a surface lie on it, and the distance between shapes is what it should be.
    #[test]
    fn chamfer_measures_how_far_apart_shapes_are() {
        let cube = Mesh::cube(1.0);
        let points = surface_points(&cube, 2000, 7);
        assert_eq!(points.len(), 2000);
        assert!(points.iter().all(|p| (p.abs().max_element() - 0.5).abs() < 1e-4), "every point is on a face");
        assert_eq!(points, surface_points(&cube, 2000, 7), "the same seed, the same points");

        // The same shape sampled twice is near; the same moved a metre is a metre off.
        let again = surface_points(&cube, 2000, 8);
        assert!(chamfer(&points, &again) < 0.03);
        let moved: Vec<Vec3> = again.iter().map(|p| *p + Vec3::new(0.0, 1.0, 0.0)).collect();
        // From the top face up a metre, from the others less than that; some way between.
        let apart = chamfer(&points, &moved);
        assert!(apart > 0.3 && apart < 1.0, "{apart}");
        assert_eq!(chamfer(&points, &points), 0.0);
        assert_eq!(chamfer(&[], &points), f32::INFINITY);
    }
}
