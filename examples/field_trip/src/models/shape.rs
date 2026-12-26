//! What the models are made with: loose triangles put down as sheets, boxes, tubes and turned
//! shapes, and then joined into meshes with their normals worked out.
//!
//! Normals are smoothed across everything meeting at a point that turns by less than a given
//! angle, larger faces counting for more: so a panel stays flat up to its rounded edge, and a
//! sharp edge stays sharp, without any shape having to say which it is.

use std::collections::HashMap;

use mira::{prelude::*, render::Vertex};

/// Which of a model's pieces a triangle goes in, and its colour (linear).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Skin(pub usize, pub Vec3);

/// A colour as a colour picker gives it, in linear light.
pub fn hex(rgb: u32) -> Vec3 {
    Color::hex(rgb).to_vec3()
}

#[derive(Clone, Copy)]
struct Tri {
    at: [Vec3; 3],
    skin: Skin,
}

/// Loose triangles, wound counter-clockwise from the front.
#[derive(Clone, Default)]
pub struct Shape {
    tris: Vec<Tri>,
}

/// Points a two-thousandth of a metre apart are the same point.
fn cell(p: Vec3) -> [i32; 3] {
    (p * 2000.0).round().as_ivec3().to_array()
}

/// What makes two corners the same: their piece, place, normal and colour.
type Corner = (usize, [i32; 3], [i32; 3], [u32; 3]);

impl Shape {
    pub fn tri(&mut self, skin: Skin, at: [Vec3; 3]) {
        // A sheet pinched to a point or an edge leaves triangles of no size, which have no
        // facing and nothing to show.
        if (at[1] - at[0]).cross(at[2] - at[0]).length() > 1e-6 {
            self.tris.push(Tri { at, skin });
        }
    }

    /// Four corners, counter-clockwise from the front, split across the shorter diagonal.
    pub fn quad(&mut self, skin: Skin, [a, b, c, d]: [Vec3; 4]) {
        if a.distance_squared(c) <= b.distance_squared(d) {
            self.tri(skin, [a, b, c]);
            self.tri(skin, [a, c, d]);
        } else {
            self.tri(skin, [a, b, d]);
            self.tri(skin, [b, c, d]);
        }
    }

    /// A sheet of `across` by `up` points. Its front is the side from which `up` is up and
    /// `across` goes to the LEFT: the right side of a vehicle, taken front to back.
    pub fn sheet(&mut self, across: usize, up: usize, at: impl Fn(usize, usize) -> Vec3, skin: impl Fn(usize, usize) -> Option<Skin>) {
        for u in 0..across - 1 {
            for v in 0..up - 1 {
                if let Some(skin) = skin(u, v) {
                    self.quad(skin, [at(u, v), at(u, v + 1), at(u + 1, v + 1), at(u + 1, v)]);
                }
            }
        }
    }

    /// The same sheet on the right and, turned about, on the left. `skin` is told which: 1 for
    /// the right, -1 for the left.
    pub fn sheets(&mut self, across: usize, up: usize, at: impl Fn(usize, usize) -> Vec3, skin: impl Fn(f32, usize, usize) -> Option<Skin>) {
        self.sheet(across, up, &at, |u, v| skin(1.0, u, v));
        let mut left = Shape::default();
        left.sheet(across, up, &at, |u, v| skin(-1.0, u, v));
        self.add(&left, MIRROR);
    }

    /// Everything in `other`, moved. A move that mirrors keeps the fronts at the front.
    pub fn add(&mut self, other: &Shape, by: Mat4) {
        let turned = by.determinant() < 0.0;
        self.tris.extend(other.tris.iter().map(|t| {
            let [a, b, c] = t.at.map(|p| by.transform_point3(p));
            Tri { at: if turned { [a, c, b] } else { [a, b, c] }, skin: t.skin }
        }));
    }

    pub fn add_both(&mut self, other: &Shape) {
        self.add(other, Mat4::IDENTITY);
        self.add(other, MIRROR);
    }

    /// Made by `make` and put down through `by`.
    pub fn with(&mut self, by: Mat4, make: impl FnOnce(&mut Shape)) {
        let mut part = Shape::default();
        make(&mut part);
        self.add(&part, by);
    }

    /// A sharp box, `half` its size each way from `mid`.
    pub fn block(&mut self, skin: Skin, mid: Vec3, half: Vec3) {
        for (n, u) in [(Vec3::X, Vec3::Y), (Vec3::NEG_X, Vec3::Z), (Vec3::Y, Vec3::Z), (Vec3::NEG_Y, Vec3::X), (Vec3::Z, Vec3::X), (Vec3::NEG_Z, Vec3::Y)] {
            let v = n.cross(u);
            let p = |a: f32, b: f32| mid + (n + u * a + v * b) * half;
            self.quad(skin, [p(-1.0, -1.0), p(1.0, -1.0), p(1.0, 1.0), p(-1.0, 1.0)]);
        }
    }

    /// A box with its edges taken off by `edge`: 44 triangles.
    pub fn slab(&mut self, skin: Skin, mid: Vec3, half: Vec3, edge: f32) {
        let edge = edge.min(half.min_element() * 0.8);
        let inner = half - Vec3::splat(edge);
        // Of a corner, the three points where its faces begin.
        let p = |s: Vec3, face: usize| {
            let mut q = inner;
            q[face] = half[face];
            mid + q * s
        };
        for face in 0..3 {
            let (a, b) = ((face + 1) % 3, (face + 2) % 3);
            for side in [1.0, -1.0] {
                let corner = |sa: f32, sb: f32| {
                    let mut s = Vec3::ZERO;
                    (s[face], s[a], s[b]) = (side, sa, sb);
                    p(s, face)
                };
                self.facing(skin, &[corner(-1.0, -1.0), corner(1.0, -1.0), corner(1.0, 1.0), corner(-1.0, 1.0)], mid);
                // The edge between this face and the next, running along the third way.
                for next in [1.0, -1.0] {
                    let point = |which: usize, along: f32| {
                        let mut s = Vec3::ZERO;
                        (s[face], s[a], s[b]) = (side, next, along);
                        p(s, which)
                    };
                    self.facing(skin, &[point(face, -1.0), point(face, 1.0), point(a, 1.0), point(a, -1.0)], mid);
                }
            }
        }
        for i in 0..8 {
            let s = Vec3::new([1.0, -1.0][i & 1], [1.0, -1.0][i >> 1 & 1], [1.0, -1.0][i >> 2]);
            self.facing(skin, &[p(s, 0), p(s, 1), p(s, 2)], mid);
        }
    }

    /// A flat convex face with its front away from `inside`, whichever way round it is given.
    pub fn facing(&mut self, skin: Skin, points: &[Vec3], inside: Vec3) {
        let mid = points.iter().sum::<Vec3>() / points.len() as f32;
        let mut n = Vec3::ZERO;
        for i in 0..points.len() {
            n += (points[i] - mid).cross(points[(i + 1) % points.len()] - mid);
        }
        let mut points = points.to_vec();
        if n.dot(mid - inside) < 0.0 {
            points.reverse();
        }
        self.face(skin, &points);
    }

    /// A flat convex face, counter-clockwise from the front.
    pub fn face(&mut self, skin: Skin, points: &[Vec3]) {
        if let [a, b, c, d] = *points {
            return self.quad(skin, [a, b, c, d]);
        }
        for i in 1..points.len() - 1 {
            self.tri(skin, [points[0], points[i], points[i + 1]]);
        }
    }

    /// A round bar through `path`, as thick at each point as `radii` says, its ends closed.
    pub fn tube(&mut self, skin: Skin, path: &[Vec3], radii: &[f32], sides: usize) {
        let last = path.len() - 1;
        let way = |i: usize| (path[(i + 1).min(last)] - path[i.saturating_sub(1)]).normalize_or(Vec3::Y);
        // The first ring's sideways is carried along, so that the bar does not twist.
        let mut side = way(0).any_orthonormal_vector();
        let rings: Vec<Vec<Vec3>> = (0..=last)
            .map(|i| {
                let w = way(i);
                side = (side - w * side.dot(w)).normalize_or(w.any_orthonormal_vector());
                let other = w.cross(side);
                (0..sides)
                    .map(|k| {
                        let (s, c) = (std::f32::consts::TAU * k as f32 / sides as f32).sin_cos();
                        path[i] + (side * c + other * s) * radii[i.min(radii.len() - 1)]
                    })
                    .collect()
            })
            .collect();
        for i in 0..last {
            for k in 0..sides {
                let j = (k + 1) % sides;
                self.quad(skin, [rings[i][k], rings[i][j], rings[i + 1][j], rings[i + 1][k]]);
            }
        }
        self.face(skin, &rings[last]);
        let start: Vec<Vec3> = rings[0].iter().rev().copied().collect();
        self.face(skin, &start);
    }

    /// A shape turned about X: `rim` is how far along and how far out, and what covers the
    /// stretch to the next. Taken so that the outside is on the left going along: from +X out
    /// and round to -X for something solid.
    pub fn turned(&mut self, rim: &[(f32, f32, Skin)], sides: usize) {
        let at = |x: f32, r: f32, k: usize| {
            let (s, c) = (std::f32::consts::TAU * (k % sides) as f32 / sides as f32).sin_cos();
            Vec3::new(x, r * c, r * s)
        };
        for pair in rim.windows(2) {
            let ((x0, r0, skin), (x1, r1, _)) = (pair[0], pair[1]);
            for k in 0..sides {
                self.quad(skin, [at(x0, r0, k), at(x1, r1, k), at(x1, r1, k + 1), at(x0, r0, k + 1)]);
            }
        }
    }

    /// An egg: a ball stretched to `half`.
    pub fn egg(&mut self, skin: Skin, mid: Vec3, half: Vec3, sides: usize, rows: usize) {
        let at = |k: usize, r: usize| {
            let (s, c) = (std::f32::consts::TAU * (k % sides) as f32 / sides as f32).sin_cos();
            let (out, up) = (std::f32::consts::PI * r as f32 / rows as f32).sin_cos();
            mid + Vec3::new(out * c, -up, out * s) * half
        };
        self.sheet(sides + 1, rows + 1, at, |_, _| Some(skin));
    }

    /// How many triangles go in a piece.
    pub fn count(&self, piece: usize) -> usize {
        self.tris.iter().filter(|t| t.skin.0 == piece).count()
    }

    pub fn recolour(&mut self, by: impl Fn(Vec3, Skin) -> Skin) {
        for t in &mut self.tris {
            t.skin = by((t.at[0] + t.at[1] + t.at[2]) / 3.0, t.skin);
        }
    }

    /// Joins the triangles into `pieces` meshes. What meets at less than `crease` degrees is
    /// smoothed together, even across pieces. `tint` has the last word on each corner's colour,
    /// given where it is, its normal, and the triangle's own.
    pub fn meshes(&self, pieces: usize, crease: f32, tint: impl Fn(Vec3, Vec3, Skin) -> Vec3) -> Vec<Mesh> {
        let faces: Vec<Vec3> = self.tris.iter().map(|t| (t.at[1] - t.at[0]).cross(t.at[2] - t.at[0])).collect();
        let mut meeting: HashMap<[i32; 3], Vec<usize>> = HashMap::new();
        for (i, t) in self.tris.iter().enumerate() {
            for p in t.at {
                meeting.entry(cell(p)).or_default().push(i);
            }
        }
        let least = crease.to_radians().cos();
        let mut out = vec![Mesh::default(); pieces];
        let mut known: HashMap<Corner, u32> = HashMap::new();
        for (i, t) in self.tris.iter().enumerate() {
            let own = faces[i].normalize();
            for p in t.at {
                let normal = meeting[&cell(p)].iter().filter(|&&j| faces[j].normalize().dot(own) > least).map(|&j| faces[j]).sum::<Vec3>().normalize_or(own);
                let colour = tint(p, normal, t.skin);
                let mesh = &mut out[t.skin.0];
                let key = (t.skin.0, cell(p), (normal * 200.0).round().as_ivec3().to_array(), colour.to_array().map(f32::to_bits));
                let index = *known.entry(key).or_insert_with(|| {
                    mesh.vertices.push(Vertex { position: p.into(), normal: normal.into(), uv: [p.x + p.z, p.y], color: colour.into() });
                    mesh.vertices.len() as u32 - 1
                });
                mesh.indices.push(index);
            }
        }
        out
    }
}

/// Right to left.
pub const MIRROR: Mat4 = Mat4::from_diagonal(Vec4::new(-1.0, 1.0, 1.0, 1.0));

/// Pushes the surface in by `push` at `at`, less and less out to `radius`, and turns the
/// normals with it. What is pushed goes by place alone, so pieces that meet still meet if each
/// is given the same dent. A push of more than half the radius would fold the panel through
/// itself, so that is the most it is given.
pub fn dent(mesh: &mut Mesh, at: Vec3, push: Vec3, radius: f32) {
    let push = push.clamp_length_max(radius * 0.5);
    for v in &mut mesh.vertices {
        let away = Vec3::from(v.position) - at;
        let t = 1.0 - away.length_squared() / (radius * radius);
        if t <= 0.0 {
            continue;
        }
        v.position = (Vec3::from(v.position) + push * (t * t)).into();
        // How the push changes from place to place shears the surface; a normal goes by the
        // inverse of that, turned over, which for one push is this.
        let slope = away * (-4.0 * t / (radius * radius));
        let n = Vec3::from(v.normal);
        let turned = n - slope * (push.dot(n) / (1.0 + push.dot(slope)).max(0.2));
        v.normal = turned.normalize_or(n).into();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLAIN: Skin = Skin(0, Vec3::ONE);

    fn made(s: &Shape, crease: f32) -> Mesh {
        s.meshes(1, crease, |_, _, skin| skin.1).remove(0)
    }

    /// Six times the volume enclosed: more than nought when the fronts are outside.
    fn volume(mesh: &Mesh) -> f32 {
        let p = |i: u32| Vec3::from(mesh.vertices[i as usize].position);
        mesh.indices.chunks(3).map(|t| p(t[0]).dot(p(t[1]).cross(p(t[2])))).sum::<f32>() / 6.0
    }

    #[test]
    fn solids_have_their_fronts_outside_and_the_right_volume() {
        let mut block = Shape::default();
        block.block(PLAIN, Vec3::ONE, Vec3::new(1.0, 0.5, 2.0));
        assert!((volume(&made(&block, 30.0)) - 8.0).abs() < 1e-3);
        let mut slab = Shape::default();
        slab.slab(PLAIN, Vec3::ONE, Vec3::new(1.0, 0.5, 2.0), 0.05);
        assert_eq!(slab.count(0), 44);
        let v = volume(&made(&slab, 30.0));
        assert!(v > 7.8 && v < 8.0, "{v}");
        let mut tube = Shape::default();
        tube.tube(PLAIN, &[Vec3::ZERO, Vec3::Y, Vec3::new(1.0, 2.0, 0.0)], &[0.2], 24);
        let v = volume(&made(&tube, 30.0));
        assert!(v > 0.25 && v < 0.32, "{v}");
        let mut disc = Shape::default();
        disc.turned(&[(0.5, 0.0, PLAIN), (0.5, 1.0, PLAIN), (-0.5, 1.0, PLAIN), (-0.5, 0.0, PLAIN)], 48);
        let v = volume(&made(&disc, 30.0));
        assert!((v - std::f32::consts::PI).abs() < 0.03, "{v}");
        let mut egg = Shape::default();
        egg.egg(PLAIN, Vec3::ZERO, Vec3::new(1.0, 2.0, 1.0), 32, 24);
        let v = volume(&made(&egg, 60.0));
        assert!((v - 8.37).abs() < 0.2, "{v}");
    }

    #[test]
    fn a_sheet_faces_right_and_its_twin_left() {
        let mut s = Shape::default();
        s.sheets(2, 2, |u, v| Vec3::new(1.0, v as f32, u as f32), |_, _, _| Some(PLAIN));
        let mesh = made(&s, 30.0);
        for v in &mesh.vertices {
            assert_eq!(v.normal[0], v.position[0]);
        }
    }

    #[test]
    fn gentle_turns_are_smoothed_and_sharp_ones_are_not() {
        let bend = |by: f32| {
            let mut s = Shape::default();
            let (y, z) = by.to_radians().sin_cos();
            let along = [Vec3::new(0.0, 0.0, -1.0), Vec3::ZERO, Vec3::new(0.0, y, z)];
            s.sheet(3, 2, |u, v| along[u] + Vec3::X * -(v as f32), |_, _| Some(PLAIN));
            made(&s, 40.0).vertices.iter().filter(|v| v.position == [0.0; 3]).count()
        };
        assert_eq!((bend(20.0), bend(60.0)), (1, 2));
    }

    fn panel() -> Mesh {
        let mut s = Shape::default();
        s.sheet(21, 21, |u, v| Vec3::new(1.0, v as f32 * 0.1 - 1.0, u as f32 * 0.1 - 1.0), |_, _| Some(PLAIN));
        made(&s, 40.0)
    }

    #[test]
    fn a_dent_goes_in_at_its_middle_and_not_beyond_its_edge() {
        let (before, mut mesh) = (panel(), panel());
        dent(&mut mesh, Vec3::X, Vec3::X * -0.2, 0.6);
        for (v, was) in mesh.vertices.iter().zip(&before.vertices) {
            let r = Vec3::new(0.0, v.position[1], v.position[2]).length();
            if r < 1e-4 {
                assert!((v.position[0] - 0.8).abs() < 1e-5);
            } else if r > 0.61 {
                assert_eq!((v.position, v.normal), (was.position, was.normal));
            }
        }
    }

    #[test]
    fn a_dents_normals_are_those_of_its_new_surface() {
        let mut mesh = panel();
        dent(&mut mesh, Vec3::new(1.0, 0.1, 0.05), Vec3::new(-0.2, 0.05, 0.03), 0.7);
        let mut worst = 1.0f32;
        for t in mesh.indices.chunks(3) {
            let [a, b, c] = [0, 1, 2].map(|i| mesh.vertices[t[i] as usize]);
            let [p, q, r] = [a, b, c].map(|v| Vec3::from(v.position));
            let face = (q - p).cross(r - p).normalize();
            let normal = (Vec3::from(a.normal) + Vec3::from(b.normal) + Vec3::from(c.normal)).normalize();
            worst = worst.min(face.dot(normal));
        }
        assert!(worst > 0.98, "{worst}");
    }

    #[test]
    fn a_dent_too_deep_does_not_fold_the_panel() {
        let mut mesh = panel();
        dent(&mut mesh, Vec3::X, Vec3::new(-3.0, 0.0, 2.0), 0.6);
        assert!(mesh.vertices.iter().all(|v| v.position[0] > 0.69 && v.normal.iter().all(|n| n.is_finite())));
    }
}
