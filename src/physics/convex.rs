//! Convex shapes made of flat faces: the pieces a breakable thing breaks into, a barrel, a rock.
//!
//! A [`ConvexHull`] is points, the faces between them (each a ring of points going round
//! anticlockwise as seen from outside, and the plane it lies in) and the edges where two faces
//! meet. It is best made about its own centre of mass, as a body turns about its entity's origin:
//! [`ConvexHull::centred`] moves one there.
//!
//! Two hulls are met by separating axes (Gregorius, "The Separating Axis Test between Convex
//! Polyhedra", GDC 2013): the faces of each, and the pairs of edges whose faces' normals cross on
//! the sphere of directions, which are few. Where a face is nearest, the other's face that most
//! faces it is clipped against it, so that pieces lying on each other touch over the whole of
//! where they meet and rest flat and still.

use std::sync::Arc;

use glam::{Mat3, Quat, Vec3};

use super::{
    collide::{closest_on_triangle, closest_segments, reduce, Manifold, MARGIN},
    shape::{Aabb, Iso},
};
use crate::reflect::{Reflect, ReflectError, Schema, Value};

/// The most points a hull is made around by [`ConvexHull::around`].
pub const MOST_POINTS: usize = 64;

/// A face: the plane it lies in (`normal · p = offset`, the normal out) and its ring of points.
#[derive(Clone, Copy, Debug)]
pub struct Face {
    pub normal: Vec3,
    pub offset: f32,
    start: u32,
    count: u32,
}

/// Where two faces meet: from point `a` to point `b`, which goes anticlockwise round `faces[0]`.
#[derive(Clone, Copy, Debug)]
struct Edge {
    a: u32,
    b: u32,
    faces: [u32; 2],
    /// The normal of the face on its other side crossed with that of `faces[0]`'s: which way the
    /// arc between them goes on the sphere of directions.
    turn: Vec3,
}

/// A convex solid with flat faces. See the module.
#[derive(Clone, Debug)]
pub struct ConvexHull {
    pub points: Vec<Vec3>,
    faces: Vec<Face>,
    rings: Vec<u32>,
    edges: Vec<Edge>,
    /// The middle of its points, for which way is out.
    middle: Vec3,
    /// How far its furthest point is from its origin.
    radius: f32,
}

/// A flat polygon, its points going round anticlockwise seen from the way `normal` faces.
#[derive(Clone, Debug)]
pub struct Polygon {
    pub normal: Vec3,
    pub offset: f32,
    pub points: Vec<Vec3>,
}

impl ConvexHull {
    /// From rings of points: each a face, going round anticlockwise as seen from outside. Faces of
    /// fewer than three points, or of no size, are left out. None if what is left encloses nothing.
    pub fn from_rings(points: Vec<Vec3>, rings: &[Vec<u32>]) -> Option<Self> {
        let mut faces = Vec::with_capacity(rings.len());
        let mut flat = Vec::new();
        for ring in rings {
            let ring: Vec<u32> = ring.iter().copied().filter(|&i| (i as usize) < points.len()).collect();
            if ring.len() < 3 {
                continue;
            }
            // Newell's normal: right for any flat polygon, whichever three points are close.
            let mut n = Vec3::ZERO;
            for k in 0..ring.len() {
                let (p, q) = (points[ring[k] as usize], points[ring[(k + 1) % ring.len()] as usize]);
                n += Vec3::new((p.y - q.y) * (p.z + q.z), (p.z - q.z) * (p.x + q.x), (p.x - q.x) * (p.y + q.y));
            }
            let Some(normal) = n.try_normalize().filter(|_| n.length() > 1e-10) else { continue };
            let centre = ring.iter().map(|&i| points[i as usize]).sum::<Vec3>() / ring.len() as f32;
            faces.push(Face { normal, offset: normal.dot(centre), start: flat.len() as u32, count: ring.len() as u32 });
            flat.extend_from_slice(&ring);
        }
        if faces.len() < 4 || points.len() < 4 || !points.iter().all(|p| p.is_finite()) {
            return None;
        }
        // Each edge, with the face it goes anticlockwise round and the one on its other side.
        let mut edges: Vec<Edge> = Vec::new();
        for (f, face) in faces.iter().enumerate() {
            let ring = &flat[face.start as usize..(face.start + face.count) as usize];
            for k in 0..ring.len() {
                let (a, b) = (ring[k], ring[(k + 1) % ring.len()]);
                match edges.iter_mut().find(|e| e.a == b && e.b == a) {
                    Some(e) => e.faces[1] = f as u32,
                    None => edges.push(Edge { a, b, faces: [f as u32, f as u32], turn: Vec3::ZERO }),
                }
            }
        }
        for e in &mut edges {
            e.turn = faces[e.faces[1] as usize].normal.cross(faces[e.faces[0] as usize].normal);
        }
        let middle = points.iter().sum::<Vec3>() / points.len() as f32;
        let radius = points.iter().map(|p| p.length()).fold(0.0, f32::max);
        Some(Self { points, faces, rings: flat, edges, middle, radius })
    }

    /// From polygons that close round a solid, points that are the same in two of them made one.
    pub fn from_polygons(polygons: &[Polygon]) -> Option<Self> {
        let size = polygons.iter().flat_map(|p| p.points.iter()).fold(Aabb::EMPTY, |b, p| Aabb { min: b.min.min(*p), max: b.max.max(*p) });
        let same = ((size.max - size.min).max_element() * 1e-5).max(1e-7);
        let mut points: Vec<Vec3> = Vec::new();
        let mut rings = Vec::with_capacity(polygons.len());
        for polygon in polygons {
            let mut ring: Vec<u32> = Vec::with_capacity(polygon.points.len());
            for p in &polygon.points {
                let i = match points.iter().position(|q| q.distance_squared(*p) <= same * same) {
                    Some(i) => i as u32,
                    None => {
                        points.push(*p);
                        (points.len() - 1) as u32
                    }
                };
                if ring.last() != Some(&i) && ring.first() != Some(&i) {
                    ring.push(i);
                }
            }
            rings.push(ring);
        }
        Self::from_rings(points, &rings)
    }

    /// A box of these half sizes.
    pub fn cuboid(half: Vec3) -> Self {
        let p = |x: f32, y: f32, z: f32| Vec3::new(x * half.x, y * half.y, z * half.z);
        let points = vec![p(-1., -1., -1.), p(1., -1., -1.), p(1., 1., -1.), p(-1., 1., -1.), p(-1., -1., 1.), p(1., -1., 1.), p(1., 1., 1.), p(-1., 1., 1.)];
        let rings = [vec![0, 3, 2, 1], vec![4, 5, 6, 7], vec![0, 1, 5, 4], vec![3, 7, 6, 2], vec![0, 4, 7, 3], vec![1, 2, 6, 5]];
        Self::from_rings(points, &rings).unwrap_or_else(Self::tiny)
    }

    /// A prism of `sides` sides round its Y axis, `half_height` either side of its middle: a
    /// barrel, a log, a post.
    pub fn prism(radius: f32, half_height: f32, sides: u32) -> Self {
        let sides = sides.clamp(3, 32);
        let mut points = Vec::with_capacity(sides as usize * 2);
        for y in [-half_height, half_height] {
            for k in 0..sides {
                let a = k as f32 / sides as f32 * std::f32::consts::TAU;
                points.push(Vec3::new(a.cos() * radius, y, -a.sin() * radius));
            }
        }
        let mut rings: Vec<Vec<u32>> = vec![(0..sides).rev().collect(), (sides..sides * 2).collect()];
        for k in 0..sides {
            let next = (k + 1) % sides;
            rings.push(vec![k, next, next + sides, k + sides]);
        }
        Self::from_rings(points, &rings).unwrap_or_else(Self::tiny)
    }

    /// The smallest hull round some points (at most [`MOST_POINTS`]; those after are left out).
    /// None if they are fewer than four, are no numbers or lie in a plane.
    pub fn around(points: &[Vec3]) -> Option<Self> {
        let points: Vec<Vec3> = points.iter().copied().filter(|p| p.is_finite()).take(MOST_POINTS).collect();
        if points.len() < 4 {
            return None;
        }
        let bounds = Aabb::from_points(points.iter().copied());
        let size = (bounds.max - bounds.min).max_element();
        if size < 1e-6 {
            return None;
        }
        let near = size * 1e-5;
        // Every plane through three of them that has them all on one side.
        let mut planes: Vec<(Vec3, f32)> = Vec::new();
        for i in 0..points.len() {
            for j in i + 1..points.len() {
                for k in j + 1..points.len() {
                    let Some(n) = (points[j] - points[i]).cross(points[k] - points[i]).try_normalize() else { continue };
                    let d = n.dot(points[i]);
                    let (mut over, mut under) = (false, false);
                    for p in &points {
                        let s = n.dot(*p) - d;
                        over |= s > near;
                        under |= s < -near;
                    }
                    let plane = match (over, under) {
                        (false, true) => (n, d),
                        (true, false) => (-n, -d),
                        _ => continue,
                    };
                    if !planes.iter().any(|(m, e)| m.dot(plane.0) > 1.0 - 1e-6 && (e - plane.1).abs() < near) {
                        planes.push(plane);
                    }
                }
            }
        }
        let mut solid = box_polygons(bounds.expand(size * 0.01 + 1e-4));
        for (n, d) in planes {
            solid = clip_solid(&solid, n, d)?.0;
        }
        Self::from_polygons(&solid)
    }

    /// A box a millimetre across, for when nothing better can be made.
    fn tiny() -> Self {
        let h = 5e-4;
        let p = |x: f32, y: f32, z: f32| Vec3::new(x * h, y * h, z * h);
        let points = vec![p(-1., -1., -1.), p(1., -1., -1.), p(1., 1., -1.), p(-1., 1., -1.), p(-1., -1., 1.), p(1., -1., 1.), p(1., 1., 1.), p(-1., 1., 1.)];
        let rings = [vec![0, 3, 2, 1], vec![4, 5, 6, 7], vec![0, 1, 5, 4], vec![3, 7, 6, 2], vec![0, 4, 7, 3], vec![1, 2, 6, 5]];
        let faces = rings
            .iter()
            .enumerate()
            .map(|(f, ring)| {
                let n = (points[ring[1] as usize] - points[ring[0] as usize]).cross(points[ring[2] as usize] - points[ring[0] as usize]).normalize();
                Face { normal: n, offset: n.dot(points[ring[0] as usize]), start: f as u32 * 4, count: 4 }
            })
            .collect();
        let rings: Vec<u32> = rings.concat();
        let mut hull = Self { points, faces, rings, edges: Vec::new(), middle: Vec3::ZERO, radius: h * 3f32.sqrt() };
        for (f, face) in hull.faces.iter().enumerate() {
            let ring = &hull.rings[face.start as usize..(face.start + face.count) as usize];
            for k in 0..4 {
                let (a, b) = (ring[k], ring[(k + 1) % 4]);
                match hull.edges.iter_mut().find(|e| e.a == b && e.b == a) {
                    Some(e) => e.faces[1] = f as u32,
                    None => hull.edges.push(Edge { a, b, faces: [f as u32; 2], turn: Vec3::ZERO }),
                }
            }
        }
        for e in &mut hull.edges {
            e.turn = hull.faces[e.faces[1] as usize].normal.cross(hull.faces[e.faces[0] as usize].normal);
        }
        hull
    }

    /// How far its furthest point is from its origin.
    pub fn radius(&self) -> f32 {
        self.radius
    }

    pub fn faces(&self) -> &[Face] {
        &self.faces
    }

    /// The points of a face, in order round it.
    pub fn ring(&self, face: usize) -> impl Iterator<Item = Vec3> + '_ {
        let f = self.faces[face];
        self.rings[f.start as usize..(f.start + f.count) as usize].iter().map(|&i| self.points[i as usize])
    }

    fn ring_indices(&self, face: usize) -> &[u32] {
        let f = self.faces[face];
        &self.rings[f.start as usize..(f.start + f.count) as usize]
    }

    /// Each edge's two ends.
    pub fn edge_lines(&self) -> impl Iterator<Item = (Vec3, Vec3)> + '_ {
        self.edges.iter().map(|e| (self.points[e.a as usize], self.points[e.b as usize]))
    }

    /// Its faces as polygons.
    pub fn polygons(&self) -> Vec<Polygon> {
        (0..self.faces.len()).map(|f| Polygon { normal: self.faces[f].normal, offset: self.faces[f].offset, points: self.ring(f).collect() }).collect()
    }

    /// Its volume, its centre of mass, and the covariance of its volume about its origin
    /// (`∫ x xᵀ dV`), from the tetrahedra between its origin and its faces.
    fn moments(&self) -> (f32, Vec3, Mat3) {
        let (mut volume, mut first, mut second) = (0.0, Vec3::ZERO, Mat3::ZERO);
        let outer = |v: Vec3| Mat3::from_cols(v * v.x, v * v.y, v * v.z);
        for f in 0..self.faces.len() {
            let ring = self.ring_indices(f);
            let a = self.points[ring[0] as usize];
            for k in 1..ring.len() - 1 {
                let (b, c) = (self.points[ring[k] as usize], self.points[ring[k + 1] as usize]);
                let det = a.dot(b.cross(c));
                volume += det / 6.0;
                first += (a + b + c) * (det / 24.0);
                let sum = a + b + c;
                second += (outer(sum) + outer(a) + outer(b) + outer(c)) * (det / 120.0);
            }
        }
        let centre = if volume.abs() > 1e-12 { first / volume } else { Vec3::ZERO };
        (volume, centre, second)
    }

    /// The inertia tensor for unit density about its origin.
    pub fn inertia(&self) -> Mat3 {
        let (_, _, c) = self.moments();
        Mat3::from_diagonal(Vec3::splat(c.x_axis.x + c.y_axis.y + c.z_axis.z)) - c
    }

    /// Volume, and the inertia tensor's diagonal for unit density about its origin.
    pub fn mass_properties(&self) -> (f32, Vec3) {
        let (volume, _, _) = self.moments();
        let i = self.inertia();
        (volume.max(0.0), Vec3::new(i.x_axis.x, i.y_axis.y, i.z_axis.z).max(Vec3::ZERO))
    }

    pub fn volume(&self) -> f32 {
        self.moments().0.max(0.0)
    }

    /// The same hull about its centre of mass and turned to its principal axes, so that a body of
    /// it turns as it should, and the place and turn that puts it back where it was.
    pub fn centred(&self) -> (Self, Vec3, Quat) {
        let (volume, centre, c) = self.moments();
        // About the centre of mass, by the parallel axis theorem.
        let shift = Mat3::from_cols(centre * centre.x, centre * centre.y, centre * centre.z) * volume;
        let c = c - shift;
        let i = Mat3::from_diagonal(Vec3::splat(c.x_axis.x + c.y_axis.y + c.z_axis.z)) - c;
        let turn = principal_axes(i);
        let back = turn.inverse();
        let points = self.points.iter().map(|p| back * (*p - centre)).collect();
        let mut hull = Self { points, ..self.clone() };
        for face in &mut hull.faces {
            face.normal = (back * face.normal).normalize();
        }
        for e in &mut hull.edges {
            e.turn = back * e.turn;
        }
        for f in 0..hull.faces.len() {
            let p = hull.points[hull.ring_indices(f)[0] as usize];
            hull.faces[f].offset = hull.faces[f].normal.dot(p);
        }
        hull.middle = hull.points.iter().sum::<Vec3>() / hull.points.len().max(1) as f32;
        hull.radius = hull.points.iter().map(|p| p.length()).fold(0.0, f32::max);
        (hull, centre, turn)
    }

    /// The furthest of its points along `dir`.
    pub fn support(&self, dir: Vec3) -> Vec3 {
        self.points.iter().copied().max_by(|a, b| a.dot(dir).total_cmp(&b.dot(dir))).unwrap_or(Vec3::ZERO)
    }

    /// Whether a point (in its own space) is inside it.
    pub fn contains(&self, p: Vec3) -> bool {
        self.faces.iter().all(|f| f.normal.dot(p) <= f.offset)
    }

    /// Bounds in world space at `iso`.
    pub fn aabb(&self, iso: &Iso) -> Aabb {
        Aabb::from_points(self.points.iter().map(|p| iso.transform_point(*p)))
    }

    /// Where a ray (in its own space) enters it, and the face's normal there.
    pub fn ray(&self, o: Vec3, d: Vec3, max_t: f32) -> Option<(f32, Vec3)> {
        let (mut enter, mut exit, mut normal) = (0.0f32, max_t, None);
        for f in &self.faces {
            let towards = f.normal.dot(d);
            let gap = f.offset - f.normal.dot(o);
            if towards.abs() < 1e-12 {
                if gap < 0.0 {
                    return None;
                }
                continue;
            }
            let t = gap / towards;
            if towards < 0.0 {
                if t > enter || normal.is_none() && t >= enter {
                    enter = t;
                    normal = Some(f.normal);
                }
            } else {
                exit = exit.min(t);
            }
            if enter > exit {
                return None;
            }
        }
        // From inside, it is met where it starts.
        Some((enter, normal.unwrap_or(-d.normalize_or(Vec3::Y))))
    }

    /// How far a point is outside it (less than nought: inside), and the nearest place on it.
    fn distance(&self, p: Vec3) -> (f32, Vec3) {
        let (deepest, face) = self.faces.iter().enumerate().map(|(i, f)| (f.normal.dot(p) - f.offset, i)).fold((f32::MIN, 0), |a, b| if b.0 > a.0 { b } else { a });
        if deepest <= 0.0 {
            return (deepest, p - self.faces[face].normal * deepest);
        }
        // Outside: the nearest place on a face it is in front of.
        let mut best = (f32::MAX, p);
        for (f, face) in self.faces.iter().enumerate() {
            if face.normal.dot(p) - face.offset <= 0.0 {
                continue;
            }
            let ring = self.ring_indices(f);
            let a = self.points[ring[0] as usize];
            for k in 1..ring.len() - 1 {
                let q = closest_on_triangle(p, a, self.points[ring[k] as usize], self.points[ring[k + 1] as usize]);
                let d = q.distance_squared(p);
                if d < best.0 {
                    best = (d, q);
                }
            }
        }
        (best.0.sqrt(), best.1)
    }
}

impl PartialEq for ConvexHull {
    fn eq(&self, other: &Self) -> bool {
        self.points == other.points
    }
}

/// The turn whose axes are those of a symmetric matrix's eigenvectors (Jacobi's way), right
/// handed.
fn principal_axes(m: Mat3) -> Quat {
    let mut a = [[m.x_axis.x, m.y_axis.x, m.z_axis.x], [m.x_axis.y, m.y_axis.y, m.z_axis.y], [m.x_axis.z, m.y_axis.z, m.z_axis.z]];
    let mut v = [[1.0f32, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    for _ in 0..24 {
        let (mut p, mut q, mut largest) = (0, 1, 0.0f32);
        for (i, j) in [(0, 1), (0, 2), (1, 2)] {
            if a[i][j].abs() > largest {
                (p, q, largest) = (i, j, a[i][j].abs());
            }
        }
        let scale = a[0][0].abs() + a[1][1].abs() + a[2][2].abs();
        if largest <= 1e-9 * scale.max(1e-30) {
            break;
        }
        let theta = (a[q][q] - a[p][p]) / (2.0 * a[p][q]);
        let t = theta.signum() / (theta.abs() + (theta * theta + 1.0).sqrt());
        let t = if theta == 0.0 { 1.0 } else { t };
        let c = 1.0 / (t * t + 1.0).sqrt();
        let s = t * c;
        for row in &mut a {
            let (akp, akq) = (row[p], row[q]);
            row[p] = c * akp - s * akq;
            row[q] = s * akp + c * akq;
        }
        for k in 0..3 {
            let (apk, aqk) = (a[p][k], a[q][k]);
            a[p][k] = c * apk - s * aqk;
            a[q][k] = s * apk + c * aqk;
        }
        for row in &mut v {
            let (vp, vq) = (row[p], row[q]);
            row[p] = c * vp - s * vq;
            row[q] = s * vp + c * vq;
        }
    }
    let x = Vec3::new(v[0][0], v[1][0], v[2][0]).normalize_or(Vec3::X);
    let y = Vec3::new(v[0][1], v[1][1], v[2][1]);
    let y = (y - x * x.dot(y)).normalize_or(x.any_orthonormal_vector());
    let z = x.cross(y);
    let turn = Quat::from_mat3(&Mat3::from_cols(x, y, z)).normalize();
    if turn.is_finite() { turn } else { Quat::IDENTITY }
}

/// A box's six faces as polygons.
pub fn box_polygons(b: Aabb) -> Vec<Polygon> {
    let (l, h) = (b.min, b.max);
    let p = |x: bool, y: bool, z: bool| Vec3::new(if x { h.x } else { l.x }, if y { h.y } else { l.y }, if z { h.z } else { l.z });
    let face = |normal: Vec3, points: [Vec3; 4]| Polygon { normal, offset: normal.dot(points[0]), points: points.to_vec() };
    vec![
        face(Vec3::NEG_Z, [p(false, false, false), p(false, true, false), p(true, true, false), p(true, false, false)]),
        face(Vec3::Z, [p(false, false, true), p(true, false, true), p(true, true, true), p(false, true, true)]),
        face(Vec3::NEG_Y, [p(false, false, false), p(true, false, false), p(true, false, true), p(false, false, true)]),
        face(Vec3::Y, [p(false, true, false), p(false, true, true), p(true, true, true), p(true, true, false)]),
        face(Vec3::NEG_X, [p(false, false, false), p(false, false, true), p(false, true, true), p(false, true, false)]),
        face(Vec3::X, [p(true, false, false), p(true, true, false), p(true, true, true), p(true, false, true)]),
    ]
}

/// A solid made of polygons cut by a plane, keeping what is under it (`n · p <= d`), with the cut
/// closed by a new face. None if nothing is kept; the solid as it was, and false, if the plane
/// misses it. The second is whether it was cut.
pub fn clip_solid(solid: &[Polygon], n: Vec3, d: f32) -> Option<(Vec<Polygon>, bool)> {
    let size = solid.iter().flat_map(|p| p.points.iter()).fold(Aabb::EMPTY, |b, p| Aabb { min: b.min.min(*p), max: b.max.max(*p) });
    let near = ((size.max - size.min).max_element() * 1e-5).max(1e-7);
    let (mut over, mut under) = (false, false);
    for p in solid.iter().flat_map(|p| p.points.iter()) {
        let s = n.dot(*p) - d;
        over |= s > near;
        under |= s < -near;
    }
    if !under {
        return None;
    }
    // The plane is a face already, or misses.
    if !over || solid.iter().any(|p| p.normal.dot(n) > 1.0 - 1e-6 && (p.offset - d).abs() < near) {
        return Some((solid.to_vec(), false));
    }
    let mut out = Vec::with_capacity(solid.len() + 1);
    let mut on: Vec<Vec3> = Vec::new();
    for polygon in solid {
        let mut kept = Vec::with_capacity(polygon.points.len() + 1);
        for i in 0..polygon.points.len() {
            let (a, b) = (polygon.points[i], polygon.points[(i + 1) % polygon.points.len()]);
            let (da, db) = (n.dot(a) - d, n.dot(b) - d);
            if da <= near {
                kept.push(a);
                if da.abs() <= near {
                    on.push(a);
                }
            }
            if (da < -near && db > near) || (da > near && db < -near) {
                let x = a + (b - a) * (da / (da - db));
                kept.push(x);
                on.push(x);
            }
        }
        if kept.len() >= 3 {
            out.push(Polygon { points: kept, ..polygon.clone() });
        }
    }
    // The cut: the points on the plane, in order round it.
    let mut cap: Vec<Vec3> = Vec::with_capacity(on.len());
    for p in on {
        if cap.iter().all(|q| q.distance_squared(p) > near * near * 100.0) {
            cap.push(p);
        }
    }
    if cap.len() >= 3 {
        order_round(&mut cap, n);
        out.push(Polygon { normal: n, offset: d, points: cap });
    }
    Some((out, true))
}

/// Puts points of a convex polygon in order round its middle, anticlockwise seen from `n`.
pub fn order_round(points: &mut [Vec3], n: Vec3) {
    let middle = points.iter().sum::<Vec3>() / points.len().max(1) as f32;
    let u = n.any_orthonormal_vector();
    let v = n.cross(u);
    points.sort_by(|a, b| {
        let (pa, pb) = (*a - middle, *b - middle);
        pa.dot(v).atan2(pa.dot(u)).total_cmp(&pb.dot(v).atan2(pb.dot(u)))
    });
}

// ---- For restart checkpoints (`take::checkpoint`): a hull whole, every number as it is, since
// one made again from its points (as a scene does) may differ in the last bit.

/// A hull's every number: points; each face's normal, offset, first ring index and count; the
/// rings; each edge's ends, faces and turn; its middle and radius.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct HullParts {
    pub points: Vec<Vec3>,
    pub faces: Vec<(Vec3, f32, u32, u32)>,
    pub rings: Vec<u32>,
    pub edges: Vec<(u32, u32, [u32; 2], Vec3)>,
    pub middle: Vec3,
    pub radius: f32,
}

impl ConvexHull {
    pub(crate) fn parts(&self) -> HullParts {
        HullParts {
            points: self.points.clone(),
            faces: self.faces.iter().map(|f| (f.normal, f.offset, f.start, f.count)).collect(),
            rings: self.rings.clone(),
            edges: self.edges.iter().map(|e| (e.a, e.b, e.faces, e.turn)).collect(),
            middle: self.middle,
            radius: self.radius,
        }
    }

    /// The hull of `parts`, if every index in them is in range.
    pub(crate) fn from_parts(parts: HullParts) -> Option<Self> {
        let HullParts { points, faces, rings, edges, middle, radius } = parts;
        let (n, r, f) = (points.len() as u32, rings.len() as u64, faces.len() as u32);
        let faces_fit = faces.iter().all(|&(_, _, start, count)| u64::from(start) + u64::from(count) <= r);
        let edges_fit = edges.iter().all(|&(a, b, fs, _)| a < n && b < n && fs[0] < f && fs[1] < f);
        if !faces_fit || !edges_fit || rings.iter().any(|&i| i >= n) {
            return None;
        }
        let faces = faces.into_iter().map(|(normal, offset, start, count)| Face { normal, offset, start, count }).collect();
        let edges = edges.into_iter().map(|(a, b, faces, turn)| Edge { a, b, faces, turn }).collect();
        Some(Self { points, faces, rings, edges, middle, radius })
    }
}

// ---- End of restart checkpoint parts.

/// Saved as its points; the faces round them are worked out again on loading.
impl Reflect for Arc<ConvexHull> {
    fn type_name() -> &'static str {
        "mira.ConvexHull"
    }

    fn to_value(&self) -> Value {
        Value::Map(vec![("points".into(), self.points.to_value())])
    }

    fn from_value(value: &Value) -> Result<Self, ReflectError> {
        let points = value.field("points").ok_or_else(|| ReflectError::missing("mira.ConvexHull", "points"))?;
        let points = Vec::<Vec3>::from_value(points).map_err(|err| err.inside("points"))?;
        if points.len() > MOST_POINTS {
            return Err(ReflectError::new(format!("a convex hull is made round at most {MOST_POINTS} points, and this has {}", points.len())));
        }
        ConvexHull::around(&points).map(Arc::new).ok_or_else(|| ReflectError::new("a convex hull needs four points or more that are numbers and are not in one plane"))
    }

    fn schema() -> Schema {
        Schema::Struct { name: "mira.ConvexHull", fields: Box::new(Schema::Fields(vec![("points", Vec::<Vec3>::schema())])) }
    }
}

// ---- Meeting other shapes. Each gives the normal from the first shape toward the second.

/// Two hulls.
pub(super) fn hull_hull(a: &ConvexHull, ia: &Iso, b: &ConvexHull, ib: &Iso) -> Option<Manifold> {
    // B in A's space.
    let back = ia.rotation.inverse();
    let q = (back * ib.rotation).normalize();
    let t = back * (ib.position - ia.position);
    if t.length() > a.radius + b.radius + MARGIN {
        return None;
    }
    let bv: Vec<Vec3> = b.points.iter().map(|p| q * *p + t).collect();
    let bn: Vec<(Vec3, f32)> = b.faces.iter().map(|f| {
        let n = q * f.normal;
        (n, f.offset + n.dot(t))
    }).collect();
    let lowest = |n: Vec3, points: &[Vec3]| points.iter().map(|p| n.dot(*p)).fold(f32::MAX, f32::min);
    // Faces of A.
    let mut face_a = (f32::MIN, 0usize);
    for (i, f) in a.faces.iter().enumerate() {
        let s = lowest(f.normal, &bv) - f.offset;
        if s > MARGIN {
            return None;
        }
        if s > face_a.0 {
            face_a = (s, i);
        }
    }
    // Faces of B.
    let mut face_b = (f32::MIN, 0usize);
    for (j, (n, d)) in bn.iter().enumerate() {
        let s = lowest(*n, &a.points) - d;
        if s > MARGIN {
            return None;
        }
        if s > face_b.0 {
            face_b = (s, j);
        }
    }
    // Pairs of edges whose faces' normals cross.
    let turns: Vec<Vec3> = b.edges.iter().map(|e| q * e.turn).collect();
    let mut edge = (f32::MIN, Vec3::ZERO, 0usize, 0usize);
    for (i, ea) in a.edges.iter().enumerate() {
        let (pa, qa) = (a.points[ea.a as usize], a.points[ea.b as usize]);
        let (n1, n2) = (a.faces[ea.faces[0] as usize].normal, a.faces[ea.faces[1] as usize].normal);
        let da = qa - pa;
        for (j, eb) in b.edges.iter().enumerate() {
            let (m1, m2) = (bn[eb.faces[0] as usize].0, bn[eb.faces[1] as usize].0);
            if !builds_face(n1, n2, -m1, -m2, ea.turn, turns[j]) {
                continue;
            }
            let (pb, qb) = (bv[eb.a as usize], bv[eb.b as usize]);
            let db = qb - pb;
            let axis = da.cross(db);
            let len = axis.length();
            if len < 1e-5 * da.length() * db.length() {
                continue;
            }
            let mut axis = axis / len;
            if axis.dot(pa - a.middle) < 0.0 {
                axis = -axis;
            }
            let s = axis.dot(pb - pa);
            if s > MARGIN {
                return None;
            }
            if s > edge.0 {
                edge = (s, axis, i, j);
            }
        }
    }
    let to_world = |m: Manifold| Manifold { normal: ia.rotation * m.normal, points: m.points.into_iter().map(|(p, d)| (ia.transform_point(p), d)).collect() };
    let face_best = face_a.0.max(face_b.0);
    if edge.0 > face_best + 0.004 {
        let (s, axis, i, j) = edge;
        let (ea, eb) = (a.edges[i], b.edges[j]);
        let (x, y) = closest_segments(a.points[ea.a as usize], a.points[ea.b as usize], bv[eb.a as usize], bv[eb.b as usize]);
        return Some(to_world(Manifold { normal: axis, points: vec![((x + y) * 0.5, -s)] }));
    }
    let manifold = if face_b.0 > face_a.0 + 1e-3 {
        // B's face, with A's that most faces it clipped against it.
        let (n, d) = bn[face_b.1];
        let reference: Vec<Vec3> = b.ring_indices(face_b.1).iter().map(|&k| bv[k as usize]).collect();
        let incident = (0..a.faces.len()).min_by(|&x, &y| a.faces[x].normal.dot(n).total_cmp(&a.faces[y].normal.dot(n))).unwrap_or(0);
        Manifold { normal: -n, points: clip_against(&reference, n, d, a.ring(incident).collect()) }
    } else {
        // A's face, with B's that most faces it clipped against it.
        let f = a.faces[face_a.1];
        let reference: Vec<Vec3> = a.ring(face_a.1).collect();
        let incident = (0..bn.len()).min_by(|&x, &y| bn[x].0.dot(f.normal).total_cmp(&bn[y].0.dot(f.normal))).unwrap_or(0);
        let poly: Vec<Vec3> = b.ring_indices(incident).iter().map(|&k| bv[k as usize]).collect();
        Manifold { normal: f.normal, points: clip_against(&reference, f.normal, f.offset, poly) }
    };
    Some(to_world(manifold)).filter(|m| !m.points.is_empty())
}

/// Whether two edges, each given by the normals of the faces either side of it (the second's
/// turned back, for the difference of the two solids), make a face of their difference: whether
/// the arcs between the normals cross on the sphere of directions. `bxa` is `b × a` and `dxc` is
/// `d × c`, worked out once for each edge.
fn builds_face(a: Vec3, b: Vec3, c: Vec3, d: Vec3, bxa: Vec3, dxc: Vec3) -> bool {
    let cba = c.dot(bxa);
    let dba = d.dot(bxa);
    let adc = a.dot(dxc);
    let bdc = b.dot(dxc);
    cba * dba < 0.0 && adc * bdc < 0.0 && cba * bdc > 0.0
}

/// A polygon clipped to the sides of a reference face (its points round it anticlockwise seen
/// from `n`), and each of its points below the face's plane with how far below.
fn clip_against(reference: &[Vec3], n: Vec3, d: f32, mut poly: Vec<Vec3>) -> Vec<(Vec3, f32)> {
    for k in 0..reference.len() {
        let (v0, v1) = (reference[k], reference[(k + 1) % reference.len()]);
        let Some(side) = (v1 - v0).cross(n).try_normalize() else { continue };
        poly = clip(&poly, side, side.dot(v0));
        if poly.is_empty() {
            break;
        }
    }
    let mut points: Vec<(Vec3, f32)> = poly
        .into_iter()
        .filter_map(|p| {
            let depth = d - n.dot(p);
            (depth >= -MARGIN).then_some((p + n * depth * 0.5, depth))
        })
        .collect();
    reduce(&mut points);
    points
}

/// Clips a polygon to the half space `n · p <= offset`.
fn clip(poly: &[Vec3], n: Vec3, offset: f32) -> Vec<Vec3> {
    let mut out = Vec::with_capacity(poly.len() + 2);
    for i in 0..poly.len() {
        let (a, b) = (poly[i], poly[(i + 1) % poly.len()]);
        let (da, db) = (n.dot(a) - offset, n.dot(b) - offset);
        if da <= 0.0 {
            out.push(a);
        }
        if (da <= 0.0) != (db <= 0.0) {
            out.push(a + (b - a) * (da / (da - db)));
        }
    }
    out
}

/// A ball and a hull: normal from the ball toward the hull.
pub(super) fn ball_hull(centre: Vec3, r: f32, hull: &ConvexHull, ih: &Iso) -> Option<Manifold> {
    let local = ih.inverse_transform_point(centre);
    let (dist, near) = hull.distance(local);
    if dist - r > MARGIN {
        return None;
    }
    if dist <= 1e-6 {
        // The middle is inside: out through the nearest face.
        let out = (local - near).normalize_or(Vec3::Y);
        let out = if dist < -1e-6 { (near - local).normalize_or(Vec3::Y) } else { out };
        return Some(Manifold { normal: -(ih.rotation * out), points: vec![(centre, r - dist)] });
    }
    let out = (local - near) / dist;
    Some(Manifold { normal: -(ih.rotation * out), points: vec![(ih.transform_point(near), r - dist)] })
}

/// A capsule (its segment's ends) and a hull: normal from the capsule toward the hull.
pub(super) fn capsule_hull((p, q): (Vec3, Vec3), r: f32, hull: &ConvexHull, ih: &Iso) -> Option<Manifold> {
    // How far from the hull is convex along the segment: find the nearest by golden section.
    let (lp, lq) = (ih.inverse_transform_point(p), ih.inverse_transform_point(q));
    let dist = |t: f32| hull.distance(lp.lerp(lq, t)).0;
    let (mut lo, mut hi) = (0.0f32, 1.0f32);
    let g = 0.618_034;
    for _ in 0..24 {
        let (m1, m2) = (hi - (hi - lo) * g, lo + (hi - lo) * g);
        if dist(m1) < dist(m2) {
            hi = m2;
        } else {
            lo = m1;
        }
    }
    let best = p.lerp(q, (lo + hi) * 0.5);
    let mut m = ball_hull(best, r, hull, ih)?;
    // Lying flat on a face: the two ends touch too.
    for end in [p, q] {
        if let Some(e) = ball_hull(end, r, hull, ih) {
            if e.normal.dot(m.normal) > 0.95 && end.distance(best) > 0.02 {
                m.points.push(e.points[0]);
            }
        }
    }
    Some(m)
}

/// A hull and a triangle (in the same space): normal from the hull toward the triangle. The
/// triangle is met as a thin slab under its face, so that what lies on it rests on its face.
pub(super) fn hull_triangle(hull: &ConvexHull, iso: &Iso, a: Vec3, b: Vec3, c: Vec3) -> Option<Manifold> {
    let n = (b - a).cross(c - a).try_normalize()?;
    // Which side of it the hull is on decides which way the slab goes.
    let n = if n.dot(iso.position - a) >= 0.0 { n } else { -n };
    let depth = 0.05;
    let under = [a - n * depth, b - n * depth, c - n * depth];
    let ring = |x: [u32; 3]| x.to_vec();
    let (top, bottom) = if (b - a).cross(c - a).dot(n) > 0.0 { (ring([0, 1, 2]), ring([3, 5, 4])) } else { (ring([0, 2, 1]), ring([3, 4, 5])) };
    let mut rings = vec![top.clone(), bottom];
    for k in 0..3u32 {
        let (i, j) = (top[k as usize], top[(k as usize + 1) % 3]);
        rings.push(vec![j, i, i + 3, j + 3]);
    }
    let slab = ConvexHull::from_rings(vec![a, b, c, under[0], under[1], under[2]], &rings)?;
    hull_hull(hull, iso, &slab, &Iso::IDENTITY)
}

/// Where a hull meets a plane (through `point`, facing `n`), and how deep: for `against_plane`.
/// Lying on a face, the corners of that face, all of them; otherwise its lowest corners. Its
/// other corners are left out even where they are near the plane, as a thin piece's top ones are
/// when it is pushed into the ground: pushed up on one side and not the other, it would turn to and
/// fro and not come out.
pub(super) fn hull_on_plane(hull: &ConvexHull, iso: &Iso, n: Vec3, point: Vec3) -> Vec<(Vec3, f32)> {
    let depth = |p: Vec3| (point - p).dot(n);
    let up = iso.rotation.inverse() * n;
    let below = (0..hull.faces.len()).min_by(|&a, &b| hull.faces[a].normal.dot(up).total_cmp(&hull.faces[b].normal.dot(up)));
    if let Some(face) = below.filter(|&f| hull.faces[f].normal.dot(up) < -0.9) {
        let mut on: Vec<(Vec3, f32)> = hull.ring(face).map(|p| iso.transform_point(p)).map(|p| (p, depth(p))).collect();
        let deepest = on.iter().map(|p| p.1).fold(f32::MIN, f32::max);
        on.extend(hull.points.iter().map(|p| iso.transform_point(*p)).map(|p| (p, depth(p))).filter(|p| p.1 > deepest + 1e-4));
        return on;
    }
    let all: Vec<(Vec3, f32)> = hull.points.iter().map(|p| iso.transform_point(*p)).map(|p| (p, depth(p))).collect();
    let deepest = all.iter().map(|p| p.1).fold(f32::MIN, f32::max);
    all.into_iter().filter(|p| p.1 >= deepest - 0.01).collect()
}

/// Places all over a hull, for ground that is worked out from a function: its corners, and the
/// middles of its edges and its faces.
pub(super) fn hull_places(hull: &ConvexHull, iso: &Iso) -> Vec<Vec3> {
    let mut places: Vec<Vec3> = hull.points.iter().map(|p| iso.transform_point(*p)).collect();
    places.extend(hull.edges.iter().map(|e| iso.transform_point((hull.points[e.a as usize] + hull.points[e.b as usize]) * 0.5)));
    places.extend((0..hull.faces.len()).map(|f| iso.transform_point(hull.ring(f).sum::<Vec3>() / hull.faces[f].count as f32)));
    places
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hull_round_a_cubes_corners_is_that_cube() {
        let corners: Vec<Vec3> = (0..8).map(|i| Vec3::new(if i & 1 == 0 { -0.5 } else { 0.5 }, if i & 2 == 0 { -0.5 } else { 0.5 }, if i & 4 == 0 { -0.5 } else { 0.5 })).collect();
        let mut points = corners.clone();
        points.push(Vec3::ZERO);
        points.push(Vec3::new(0.1, 0.2, 0.0));
        let hull = ConvexHull::around(&points).unwrap();
        assert_eq!(hull.faces().len(), 6);
        assert_eq!(hull.points.len(), 8);
        assert_eq!(hull.edges.len(), 12);
        assert!((hull.volume() - 1.0).abs() < 1e-4, "{}", hull.volume());
    }

    #[test]
    fn every_edge_has_a_face_either_side() {
        for hull in [ConvexHull::cuboid(Vec3::new(1.0, 2.0, 3.0)), ConvexHull::prism(0.3, 0.45, 12)] {
            assert!(hull.edges.iter().all(|e| e.faces[0] != e.faces[1]));
            // Euler: V - E + F = 2.
            assert_eq!(hull.points.len() as i32 - hull.edges.len() as i32 + hull.faces().len() as i32, 2);
        }
    }

    #[test]
    fn a_hull_turned_to_its_axes_keeps_its_volume_and_has_no_cross_inertia() {
        let rock = ConvexHull::around(&[Vec3::ZERO, Vec3::new(2.0, 0.1, 0.0), Vec3::new(0.3, 1.0, 0.2), Vec3::new(0.5, 0.2, 0.7), Vec3::new(1.4, 0.9, 0.4)]).unwrap();
        let (centred, centre, turn) = rock.centred();
        assert!((centred.volume() - rock.volume()).abs() < 1e-5);
        let i = centred.inertia();
        let off = i.x_axis.y.abs() + i.x_axis.z.abs() + i.y_axis.z.abs();
        assert!(off < 1e-5 * (i.x_axis.x + i.y_axis.y + i.z_axis.z), "{i}");
        // Put back where it was, its points are where they were.
        let back = rock.points[1];
        assert!(centred.points.iter().any(|p| (turn * *p + centre).distance(back) < 1e-4));
    }

    use crate::{
        ecs::{Entity, Schedule, World},
        physics::{step, Collider, PhysicsWorld, RigidBody, Shape},
        time::FixedTime,
        transform::{GlobalTransform, Transform},
    };

    struct Sim {
        world: World,
        schedule: Schedule,
    }

    impl Sim {
        fn new() -> Self {
            let mut world = World::new();
            world.insert_resource(FixedTime::default());
            world.insert_resource(PhysicsWorld::default());
            let mut schedule = Schedule::default();
            schedule.add_systems(step);
            schedule.initialize(&mut world);
            Self { world, schedule }
        }

        fn spawn(&mut self, at: Vec3, turn: Quat, collider: Collider, body: Option<RigidBody>) -> Entity {
            let e = self.world.spawn((Transform { translation: at, rotation: turn, ..Transform::IDENTITY }, GlobalTransform::default(), collider));
            if let Some(body) = body {
                self.world.insert(e, body);
            }
            e
        }

        fn run(&mut self, seconds: f32) {
            for _ in 0..(seconds * 60.0) as usize {
                self.schedule.run(&mut self.world);
            }
        }

        fn place(&self, e: Entity) -> (Vec3, Quat) {
            let t = self.world.get::<Transform>(e).unwrap();
            (t.translation, t.rotation)
        }
    }

    fn rock() -> ConvexHull {
        // A lumpy stone with a flat bottom.
        let points = [
            Vec3::new(-0.3, -0.15, -0.25), Vec3::new(0.32, -0.15, -0.2), Vec3::new(0.28, -0.15, 0.27), Vec3::new(-0.25, -0.15, 0.3),
            Vec3::new(-0.15, 0.12, -0.1), Vec3::new(0.2, 0.18, 0.0), Vec3::new(0.0, 0.15, 0.2), Vec3::new(0.05, 0.22, 0.02),
        ];
        ConvexHull::around(&points).unwrap().centred().0
    }

    #[test]
    fn a_convex_cube_weighs_and_turns_as_a_box_does() {
        let half = Vec3::new(0.3, 0.5, 0.8);
        let (v, i) = Shape::convex(ConvexHull::cuboid(half)).mass_properties();
        let (bv, bi) = Shape::cuboid(half).mass_properties();
        assert!((v - bv).abs() < 1e-5 * bv, "{v} {bv}");
        assert!((i - bi).abs().max_element() < 1e-4 * bi.max_element(), "{i} {bi}");
    }

    #[test]
    fn a_ray_meets_a_hull_on_the_face_it_comes_to() {
        let hull = Shape::convex(ConvexHull::cuboid(Vec3::splat(0.5)));
        let at = Iso::new(Vec3::new(0.0, 1.0, 0.0), Quat::from_rotation_y(0.4));
        let (t, n) = hull.ray(&at, Vec3::new(0.0, 5.0, 0.0), Vec3::NEG_Y, 10.0).unwrap();
        assert!((t - 3.5).abs() < 1e-4 && n.distance(Vec3::Y) < 1e-4, "{t} {n}");
        assert!(hull.ray(&at, Vec3::new(3.0, 5.0, 0.0), Vec3::NEG_Y, 10.0).is_none());
        assert!(hull.ray(&at, Vec3::new(0.0, 5.0, 0.0), Vec3::NEG_Y, 3.0).is_none(), "not as far as that");
    }

    #[test]
    fn a_convex_piece_dropped_on_the_ground_lies_flat_and_still() {
        let mut sim = Sim::new();
        sim.spawn(Vec3::ZERO, Quat::IDENTITY, Collider::ground(), None);
        let hull = ConvexHull::cuboid(Vec3::new(0.4, 0.1, 0.25));
        let piece = sim.spawn(Vec3::new(0.0, 0.8, 0.0), Quat::from_rotation_z(0.3) * Quat::from_rotation_x(0.2), Collider::new(Shape::convex(hull)), Some(RigidBody::dynamic().with_density(2400.0)));
        sim.run(3.0);
        let (at, turn) = sim.place(piece);
        assert!((at.y - 0.1).abs() < 0.01, "rests on its broad face, at {at}");
        assert!((turn * Vec3::Y).y.abs() > 0.999, "flat: {turn}");
        sim.run(1.0);
        assert!(sim.place(piece).0.distance(at) < 1e-3, "and stays put");
        assert!(sim.world.get::<RigidBody>(piece).unwrap().is_sleeping(), "asleep");
    }

    #[test]
    fn a_rock_rests_on_a_box_and_another_on_it() {
        let mut sim = Sim::new();
        sim.spawn(Vec3::ZERO, Quat::IDENTITY, Collider::ground(), None);
        let crate_ = sim.spawn(Vec3::new(0.0, 0.5, 0.0), Quat::IDENTITY, Collider::cuboid(Vec3::splat(0.5)), Some(RigidBody::dynamic().with_density(300.0)));
        let low = sim.spawn(Vec3::new(0.0, 1.4, 0.0), Quat::IDENTITY, Collider::new(Shape::convex(ConvexHull::cuboid(Vec3::new(0.35, 0.2, 0.3)))), Some(RigidBody::dynamic().with_density(2400.0)));
        let high = sim.spawn(Vec3::new(0.05, 2.0, 0.0), Quat::from_rotation_y(0.5), Collider::new(Shape::convex(rock())), Some(RigidBody::dynamic().with_density(2400.0)));
        sim.run(4.0);
        let (c, l, h) = (sim.place(crate_).0, sim.place(low).0, sim.place(high).0);
        assert!((c.y - 0.5).abs() < 0.02, "the box {c}");
        assert!((l.y - 1.2).abs() < 0.02 && l.x.abs() < 0.05, "the slab on the box, {l}");
        assert!(h.y > 1.4 && h.y < 1.6 && h.x.abs() < 0.2, "the rock on the slab, {h}");
        sim.run(1.0);
        assert!(sim.place(high).0.distance(h) < 2e-3 && sim.place(low).0.distance(l) < 2e-3, "and they stay");
    }

    #[test]
    fn two_convex_slabs_stack_square_on_each_other() {
        let mut sim = Sim::new();
        sim.spawn(Vec3::ZERO, Quat::IDENTITY, Collider::ground(), None);
        let slab = || Collider::new(Shape::convex(ConvexHull::cuboid(Vec3::new(0.3, 0.1, 0.3))));
        let low = sim.spawn(Vec3::new(0.0, 0.1, 0.0), Quat::IDENTITY, slab(), Some(RigidBody::dynamic()));
        let high = sim.spawn(Vec3::new(0.0, 0.35, 0.0), Quat::from_rotation_y(0.7), slab(), Some(RigidBody::dynamic()));
        sim.run(3.0);
        let (l, (h, turn)) = (sim.place(low).0, sim.place(high));
        assert!((l.y - 0.1).abs() < 0.01 && (h.y - 0.3).abs() < 0.01, "{l} {h}");
        assert!((turn * Vec3::Y).y > 0.999, "lying flat on the other");
        assert!(h.x.abs() < 0.01 && h.z.abs() < 0.01, "and not sliding off it: {h}");
    }

    #[test]
    fn a_ball_and_a_capsule_rest_on_a_hull() {
        let mut sim = Sim::new();
        sim.spawn(Vec3::ZERO, Quat::IDENTITY, Collider::new(Shape::convex(ConvexHull::cuboid(Vec3::new(2.0, 0.5, 2.0)))), None);
        let ball = sim.spawn(Vec3::new(0.0, 1.5, 0.0), Quat::IDENTITY, Collider::sphere(0.2), Some(RigidBody::dynamic()));
        let pill = sim.spawn(Vec3::new(1.0, 1.5, 0.0), Quat::from_rotation_z(1.57), Collider::capsule(0.8, 0.1), Some(RigidBody::dynamic()));
        sim.run(3.0);
        assert!((sim.place(ball).0.y - 0.7).abs() < 0.02, "{}", sim.place(ball).0);
        assert!((sim.place(pill).0.y - 0.6).abs() < 0.02, "{}", sim.place(pill).0);
    }

    #[test]
    fn a_hull_rests_on_a_triangle_mesh_floor() {
        let mut sim = Sim::new();
        let floor = crate::physics::TriMesh::new(vec![Vec3::new(-5.0, 0.0, -5.0), Vec3::new(5.0, 0.0, -5.0), Vec3::new(5.0, 0.0, 5.0), Vec3::new(-5.0, 0.0, 5.0)], vec![[0, 2, 1], [0, 3, 2]]);
        sim.spawn(Vec3::ZERO, Quat::IDENTITY, Collider::trimesh(floor), None);
        let piece = sim.spawn(Vec3::new(0.3, 0.6, 0.2), Quat::from_rotation_x(0.4), Collider::new(Shape::convex(ConvexHull::cuboid(Vec3::new(0.2, 0.1, 0.3)))), Some(RigidBody::dynamic()));
        sim.run(3.0);
        let (at, turn) = sim.place(piece);
        assert!((at.y - 0.1).abs() < 0.015 && (turn * Vec3::Y).y.abs() > 0.995, "{at} {turn}");
    }

    #[test]
    fn a_hull_is_saved_as_its_points_and_loaded_whole() {
        use crate::reflect::Reflect;
        let collider = Collider::new(Shape::convex(ConvexHull::prism(0.3, 0.4, 8)));
        let loaded = Collider::from_value(&collider.to_value()).unwrap();
        let (Shape::Convex(a), Shape::Convex(b)) = (&collider.shapes[0].1, &loaded.shapes[0].1) else { panic!("a hull") };
        assert_eq!(a.faces().len(), b.faces().len());
        assert!((a.volume() - b.volume()).abs() < 1e-6);
        assert!(Arc::<ConvexHull>::from_value(&crate::reflect::Value::Map(vec![("points".into(), vec![Vec3::ZERO; 3].to_value())])).is_err(), "three points enclose nothing");
    }

    #[test]
    fn a_hull_rests_on_ground_worked_out_from_a_function() {
        let mut sim = Sim::new();
        let slope = |p: glam::Vec2| p.x * 0.1;
        sim.spawn(Vec3::ZERO, Quat::IDENTITY, Collider::new(Shape::Field(Arc::new(crate::physics::Field::new(2.0, slope)))), None);
        let piece = sim.spawn(Vec3::new(0.5, 1.0, 0.3), Quat::from_rotation_y(0.3), Collider::new(Shape::convex(ConvexHull::cuboid(Vec3::new(0.3, 0.1, 0.2)))), Some(RigidBody::dynamic()));
        sim.run(3.0);
        let (at, turn) = sim.place(piece);
        let ground = slope(glam::Vec2::new(at.x, at.z));
        assert!(at.y - ground > 0.07 && at.y - ground < 0.13, "on the slope and not in it: {at}, the ground at {ground}");
        assert!((turn * Vec3::Y).dot(Vec3::new(-0.1, 1.0, 0.0).normalize()) > 0.99, "lying along it: {turn}");
    }

    #[test]
    fn hulls_put_inside_each_other_come_apart_gently() {
        let muddle = |shape: Shape| {
            let mut sim = Sim::new();
            sim.spawn(Vec3::ZERO, Quat::IDENTITY, Collider::ground(), None);
            let rocks: Vec<Entity> = (0..6)
                .map(|k| sim.spawn(Vec3::new(k as f32 * 0.05, 0.3 + k as f32 * 0.05, 0.0), Quat::from_rotation_y(k as f32), Collider::new(shape.clone()), Some(RigidBody::dynamic().with_density(2400.0))))
                .collect();
            let mut fastest = 0.0f32;
            for _ in 0..180 {
                sim.run(1.0 / 60.0);
                for r in &rocks {
                    fastest = fastest.max(sim.world.get::<RigidBody>(*r).unwrap().linear_velocity.length());
                }
            }
            for r in &rocks {
                let at = sim.place(*r).0;
                assert!(at.is_finite() && at.y > 0.0 && at.y < 3.0, "{at}");
            }
            fastest
        };
        let (rocks, boxes) = (muddle(Shape::convex(rock())), muddle(Shape::cuboid(Vec3::new(0.3, 0.15, 0.27))));
        assert!(rocks < 10.0 && rocks < boxes * 1.5 + 1.0, "no rock is thrown harder than boxes are: {rocks} m/s, and boxes {boxes}");
    }
}
