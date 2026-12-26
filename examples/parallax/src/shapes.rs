//! Shapes, from few numbers: tubes along a line, profiles swept round, slabs, broken stones,
//! and skins drawn over a solid described by how far off its surface is.

use std::collections::HashMap;

use mira::{
    glam::{IVec3, Mat4, Quat, Vec2, Vec3},
    render::{Mesh, Vertex},
};

use crate::noise::{fractal3, on_every_core, Dice};

pub use std::f32::consts::{PI, TAU};

/// Adds a vertex and says which it is.
pub fn vertex(mesh: &mut Mesh, at: Vec3, normal: Vec3, uv: Vec2) -> u32 {
    mesh.vertices.push(Vertex::new(at, normal, uv));
    mesh.vertices.len() as u32 - 1
}

/// Works the normals out again from the triangles, smooth across every shared vertex.
pub fn smooth(mesh: &mut Mesh) {
    let mut sums = vec![Vec3::ZERO; mesh.vertices.len()];
    for t in mesh.indices.as_chunks::<3>().0 {
        let [a, b, c] = t.map(|i| Vec3::from(mesh.vertices[i as usize].position));
        let across = (b - a).cross(c - a);
        for i in t {
            sums[*i as usize] += across;
        }
    }
    for (v, sum) in mesh.vertices.iter_mut().zip(sums) {
        v.normal = sum.normalize_or(Vec3::Y).into();
    }
}

/// Turns every triangle over, and its normals: a room out of a ball.
pub fn inside_out(mesh: &mut Mesh) {
    for t in mesh.indices.chunks_mut(3) {
        t.swap(1, 2);
    }
    for v in &mut mesh.vertices {
        v.normal = (-Vec3::from(v.normal)).into();
    }
}

/// A sheet of `across` by `along` steps, each vertex placed by a rule from its two places
/// from 0 to 1. Its normals are worked out from it. `u` cross `v` points out of its front.
pub fn sheet(across: u32, along: u32, place: impl Fn(f32, f32) -> (Vec3, Vec2)) -> Mesh {
    let mut mesh = Mesh::default();
    for j in 0..=along {
        for i in 0..=across {
            let (at, uv) = place(i as f32 / across as f32, j as f32 / along as f32);
            vertex(&mut mesh, at, Vec3::Y, uv);
        }
    }
    let row = across + 1;
    for j in 0..along {
        for i in 0..across {
            let a = j * row + i;
            mesh.indices.extend([a, a + 1, a + row + 1, a, a + row + 1, a + row]);
        }
    }
    smooth(&mut mesh);
    mesh
}

/// A round tube along a line of points, its ends closed. The texture runs in metres.
pub fn tube(points: &[Vec3], radius: f32, sides: u32) -> Mesh {
    tapered(&points.iter().map(|p| (*p, radius)).collect::<Vec<_>>(), sides, false)
}

/// A tube whose radius is its own at each point; closed into a ring if `ring`.
pub fn tapered(points: &[(Vec3, f32)], sides: u32, ring: bool) -> Mesh {
    let mut mesh = Mesh::default();
    let n = points.len();
    if n < 2 {
        return mesh;
    }
    let at = |i: usize| points[i % n].0;
    let way = |i: usize| {
        let (before, after) = if ring { (at(i + n - 1), at(i + 1)) } else { (at(i.saturating_sub(1)), at((i + 1).min(n - 1))) };
        (after - before).normalize_or(Vec3::Y)
    };
    // The frame is carried along the line, turned no more than the line turns.
    let mut side = way(0).any_orthonormal_vector();
    let mut last = way(0);
    let mut gone = 0.0;
    let count = if ring { n + 1 } else { n };
    for i in 0..count {
        let along = way(i % n);
        side = (Quat::from_rotation_arc(last, along) * side).reject_from(along).normalize_or(along.any_orthonormal_vector());
        last = along;
        if i > 0 {
            gone += at(i).distance(at(i - 1));
        }
        let up = along.cross(side);
        for s in 0..=sides {
            let (sin, cos) = (TAU * s as f32 / sides as f32).sin_cos();
            let out = side * cos + up * sin;
            let r = points[i % n].1;
            vertex(&mut mesh, at(i) + out * r, out, Vec2::new(s as f32 / sides as f32 * TAU * r.max(0.004), gone));
        }
    }
    let row = sides + 1;
    for i in 0..count as u32 - 1 {
        for s in 0..sides {
            let a = i * row + s;
            mesh.indices.extend([a, a + 1, a + row + 1, a, a + row + 1, a + row]);
        }
    }
    if !ring {
        for (i, out) in [(0, -way(0)), (n - 1, way(n - 1))] {
            let middle = vertex(&mut mesh, at(i), out, Vec2::ZERO);
            let first = i as u32 * row;
            for s in 0..=sides {
                let v = mesh.vertices[(first + s) as usize];
                vertex(&mut mesh, v.position.into(), out, Vec2::from(v.uv));
            }
            for s in 0..sides {
                let (a, b) = (middle + 1 + s, middle + 2 + s);
                mesh.indices.extend(if i == 0 { [middle, b, a] } else { [middle, a, b] });
            }
        }
    }
    mesh
}

/// A ring lying flat about the origin.
pub fn hoop(radius: f32, thick: f32, steps: u32, sides: u32) -> Mesh {
    let points: Vec<(Vec3, f32)> = (0..steps).map(|i| ((Vec2::from_angle(TAU * i as f32 / steps as f32) * radius).extend(0.0).xzy(), thick)).collect();
    tapered(&points, sides, true)
}

trait Swizzle {
    fn xzy(self) -> Vec3;
}
impl Swizzle for Vec3 {
    fn xzy(self) -> Vec3 {
        Vec3::new(self.x, self.z, self.y)
    }
}

/// A profile (outward, up) swept round the upright from one angle to another. Points go so
/// that the surface faces left of the way they run: up the outside of a pillar. Corners
/// sharper than about forty degrees stay sharp. The texture runs in metres.
pub fn turned(profile: &[Vec2], from: f32, to: f32, steps: u32) -> Mesh {
    let mut mesh = Mesh::default();
    let whole = ((to - from).abs() - TAU).abs() < 1e-4;
    let mut gone = 0.0;
    for (i, pair) in profile.windows(2).enumerate() {
        let (a, b) = (pair[0], pair[1]);
        let way = (b - a).normalize_or(Vec2::Y);
        let face = Vec2::new(way.y, -way.x);
        // Each end shares the lean of the piece it meets, if they nearly agree.
        let meet = |other: Option<Vec2>| other.map(|o| Vec2::new(o.y, -o.x)).filter(|o| o.dot(face) > 0.76).map_or(face, |o| (o + face).normalize());
        let before = i.checked_sub(1).map(|h| (profile[h + 1] - profile[h]).normalize_or(way));
        let after = profile.get(i + 2).map(|c| (*c - b).normalize_or(way));
        let first = mesh.vertices.len() as u32;
        let length = a.distance(b);
        for s in 0..=steps {
            let angle = from + (to - from) * s as f32 / steps as f32;
            let out = Vec3::new(angle.sin(), 0.0, angle.cos());
            for (p, n, along) in [(a, meet(before), gone), (b, meet(after), gone + length)] {
                let u = angle * (a.x + b.x) * 0.5;
                vertex(&mut mesh, out * p.x + Vec3::Y * p.y, (out * n.x + Vec3::Y * n.y).normalize(), Vec2::new(u, along));
            }
        }
        gone += length;
        for s in 0..steps {
            let v = first + s * 2;
            mesh.indices.extend([v, v + 2, v + 3, v, v + 3, v + 1]);
        }
    }
    let _ = whole;
    mesh
}

/// A closed outline carried along a line of frames. Each frame is a place and which way the
/// outline's x and y lie there; `outline` goes anticlockwise as seen looking back along the
/// line. Its corners stay sharp, and its ends are left open. The texture runs in metres.
pub fn swept(frames: &[(Vec3, Vec3, Vec3)], outline: &[Vec2]) -> Mesh {
    let mut mesh = Mesh::default();
    let n = outline.len();
    let mut around = 0.0;
    for i in 0..n {
        let (a, b) = (outline[i], outline[(i + 1) % n]);
        let first = mesh.vertices.len() as u32;
        let mut gone = 0.0;
        for (k, (at, x, y)) in frames.iter().enumerate() {
            if k > 0 {
                gone += at.distance(frames[k - 1].0);
            }
            for (p, u) in [(a, around), (b, around + a.distance(b))] {
                vertex(&mut mesh, *at + *x * p.x + *y * p.y, Vec3::Y, Vec2::new(u, gone));
            }
        }
        around += a.distance(b);
        for k in 0..frames.len() as u32 - 1 {
            let v = first + k * 2;
            mesh.indices.extend([v, v + 1, v + 3, v, v + 3, v + 2]);
        }
    }
    smooth(&mut mesh);
    mesh
}

/// An outline for [`swept`]: a rectangle about the origin with its corners cut off.
pub fn bar(width: f32, height: f32, cut: f32) -> Vec<Vec2> {
    let (x, y) = (width * 0.5, height * 0.5);
    [(x - cut, -y), (x, cut - y), (x, y - cut), (x - cut, y), (cut - x, y), (-x, y - cut), (-x, cut - y), (cut - x, -y)].map(Vec2::from).to_vec()
}

/// Turns a mesh's texture a quarter round: for wood, whose grain runs the long way of a rail.
pub fn grained(mut mesh: Mesh) -> Mesh {
    for v in &mut mesh.vertices {
        v.uv = [v.uv[1], v.uv[0]];
    }
    mesh
}

/// Floors take their texture from above, so that one goes on into the next, and what stands
/// upright keeps its own, which follows it round where one laid on from the side would jump.
pub fn floored(mesh: &Mesh) -> Mesh {
    let mut out = mesh.clone();
    let mut own: Vec<Option<u32>> = vec![None; mesh.vertices.len()];
    for t in out.indices.as_chunks_mut::<3>().0 {
        let [a, b, c] = t.map(|i| Vec3::from(mesh.vertices[i as usize].position));
        let n = (b - a).cross(c - a);
        if n.y.abs() < n.length() * 0.7 {
            continue;
        }
        for i in t {
            *i = *own[*i as usize].get_or_insert_with(|| {
                let mut v = mesh.vertices[*i as usize];
                v.uv = [v.position[0], v.position[2]];
                out.vertices.push(v);
                out.vertices.len() as u32 - 1
            });
        }
    }
    out
}

/// Lays the texture on in metres from whichever side each triangle faces most: for boxes and
/// broken things with no texture places of their own.
pub fn boxed(mesh: &Mesh) -> Mesh {
    let mut out = Mesh::default();
    let mut made: HashMap<(u32, u8), u32> = HashMap::new();
    for t in mesh.indices.as_chunks::<3>().0 {
        let [a, b, c] = t.map(|i| Vec3::from(mesh.vertices[i as usize].position));
        let n = (b - a).cross(c - a);
        let m = n.abs();
        let side = if m.y >= m.x && m.y >= m.z { 0 } else if m.x >= m.z { 1 } else { 2 };
        for i in t {
            let at = *made.entry((*i, side)).or_insert_with(|| {
                let mut v = mesh.vertices[*i as usize];
                let p = v.position;
                v.uv = match side {
                    0 => [p[0], p[2]],
                    1 => [p[2], -p[1]],
                    _ => [p[0], -p[1]],
                };
                out.vertices.push(v);
                out.vertices.len() as u32 - 1
            });
            out.indices.push(at);
        }
    }
    out
}

/// Everything about a mesh moved, in place.
pub fn moved(mesh: &Mesh, at: Mat4) -> Mesh {
    let mut out = Mesh::default();
    out.append(mesh, at);
    out
}

/// A box with its edges rounded, somewhere.
pub fn slab(mesh: &mut Mesh, size: Vec3, radius: f32, at: Mat4) {
    mesh.append(&Mesh::rounded_box(size, radius), at);
}

/// A ball of even triangles.
pub fn ball(splits: u32) -> Mesh {
    let t = (1.0 + 5f32.sqrt()) * 0.5;
    let corners = [(-1.0, t, 0.0), (1.0, t, 0.0), (-1.0, -t, 0.0), (1.0, -t, 0.0), (0.0, -1.0, t), (0.0, 1.0, t), (0.0, -1.0, -t), (0.0, 1.0, -t), (t, 0.0, -1.0), (t, 0.0, 1.0), (-t, 0.0, -1.0), (-t, 0.0, 1.0)];
    let mut points: Vec<Vec3> = corners.iter().map(|c| Vec3::from(*c).normalize()).collect();
    let mut faces: Vec<[u32; 3]> = vec![
        [0, 11, 5], [0, 5, 1], [0, 1, 7], [0, 7, 10], [0, 10, 11], [1, 5, 9], [5, 11, 4], [11, 10, 2], [10, 7, 6], [7, 1, 8],
        [3, 9, 4], [3, 4, 2], [3, 2, 6], [3, 6, 8], [3, 8, 9], [4, 9, 5], [2, 4, 11], [6, 2, 10], [8, 6, 7], [9, 8, 1],
    ];
    for _ in 0..splits {
        let mut halves: HashMap<(u32, u32), u32> = HashMap::new();
        let mut half = |a: u32, b: u32, points: &mut Vec<Vec3>| {
            *halves.entry((a.min(b), a.max(b))).or_insert_with(|| {
                points.push(((points[a as usize] + points[b as usize]) * 0.5).normalize());
                points.len() as u32 - 1
            })
        };
        faces = faces
            .iter()
            .flat_map(|[a, b, c]| {
                let (ab, bc, ca) = (half(*a, *b, &mut points), half(*b, *c, &mut points), half(*c, *a, &mut points));
                [[*a, ab, ca], [*b, bc, ab], [*c, ca, bc], [ab, bc, ca]]
            })
            .collect();
    }
    let mut mesh = Mesh::default();
    for p in points {
        vertex(&mut mesh, p, p, Vec2::new(p.x.atan2(p.z) / TAU + 0.5, p.y.acos_or() / PI));
    }
    mesh.indices = faces.concat();
    mesh
}

trait Acos {
    fn acos_or(self) -> f32;
}
impl Acos for f32 {
    fn acos_or(self) -> f32 {
        self.clamp(-1.0, 1.0).acos()
    }
}

/// A broken stone about a metre across: a ball cut flat by a few planes, then roughened.
/// `blocky` from 0, a cobble, to 1, all faces and edges.
pub fn stone(splits: u32, blocky: f32, seed: u32) -> Mesh {
    let mut dice = Dice::new(seed);
    let cuts: Vec<(Vec3, f32)> = (0..(6.0 + blocky * 9.0) as u32)
        .map(|_| {
            let n = Vec3::new(dice.between(-1.0, 1.0), dice.between(-1.0, 1.0), dice.between(-1.0, 1.0)).normalize_or(Vec3::Y);
            (n, dice.between(0.32 - blocky * 0.07, 0.5 - blocky * 0.07) + (1.0 - blocky) * 0.12)
        })
        .collect();
    let stretch = Vec3::new(dice.between(0.8, 1.25), dice.between(0.7, 1.1), dice.between(0.8, 1.2));
    let mut mesh = ball(splits);
    for v in &mut mesh.vertices {
        let out = Vec3::from(v.position);
        let mut r: f32 = 0.5;
        for (n, away) in &cuts {
            let along = out.dot(*n);
            if along > 1e-3 {
                // Softly, so a cut's edge is worn and not a knife's.
                let flat = away / along;
                let k = 0.034 - 0.022 * blocky;
                let h = (0.5 + 0.5 * (r - flat) / k).clamp(0.0, 1.0);
                r = r + (flat - r) * h - k * h * (1.0 - h);
            }
        }
        let rough = fractal3(out * 2.2, 5, 0.55, seed) * 0.05 + fractal3(out * 9.0, 3, 0.5, seed + 1) * 0.02;
        v.position = (out * (r + rough) * stretch).into();
    }
    smooth(&mut mesh);
    mesh
}

/// Draws a skin over a solid: `away` says how far a point is outside it (inside, less than
/// nought). Looked at every `step` metres in the box; the surface comes out where it is, and
/// no finer than that. Vertices are shared and the normals come from the solid itself.
pub fn skin(low: Vec3, high: Vec3, step: f32, away: impl Fn(Vec3) -> f32 + Sync) -> Mesh {
    let size = ((high - low) / step).ceil().as_ivec3() + IVec3::ONE;
    let (nx, ny) = (size.x as usize, size.y as usize);
    let place = |i: IVec3| low + i.as_vec3() * step;
    let field: Vec<f32> = on_every_core(size.z as usize, |z| {
        let mut slice = Vec::with_capacity(nx * ny);
        for y in 0..size.y {
            for x in 0..size.x {
                slice.push(away(place(IVec3::new(x, y, z as i32))));
            }
        }
        slice
    })
    .concat();
    let at = |i: IVec3| field[(i.z as usize * ny + i.y as usize) * nx + i.x as usize];
    let mut mesh = Mesh::default();
    let mut made: HashMap<IVec3, u32> = HashMap::new();
    // A vertex in each cell the surface passes through, at the middle of where it crosses
    // the cell's edges.
    for z in 0..size.z - 1 {
        for y in 0..size.y - 1 {
            for x in 0..size.x - 1 {
                let cell = IVec3::new(x, y, z);
                let corner = |c: i32| cell + IVec3::new(c & 1, c >> 1 & 1, c >> 2 & 1);
                let values: [f32; 8] = std::array::from_fn(|c| at(corner(c as i32)));
                let inside = values.iter().filter(|v| **v < 0.0).count();
                if inside == 0 || inside == 8 {
                    continue;
                }
                let (mut sum, mut count) = (Vec3::ZERO, 0.0);
                for a in 0..8i32 {
                    for axis in 0..3 {
                        let b = a | 1 << axis;
                        if b == a {
                            continue;
                        }
                        let (va, vb) = (values[a as usize], values[b as usize]);
                        if (va < 0.0) != (vb < 0.0) {
                            sum += place(corner(a)).lerp(place(corner(b)), va / (va - vb));
                            count += 1.0;
                        }
                    }
                }
                let i = vertex(&mut mesh, sum / count, Vec3::Y, Vec2::ZERO);
                made.insert(cell, i);
            }
        }
    }
    // A quad for each edge of the grid that the surface crosses, between the four cells
    // about it.
    for z in 1..size.z - 1 {
        for y in 1..size.y - 1 {
            for x in 1..size.x - 1 {
                let here = IVec3::new(x, y, z);
                for (along, a, b) in [(IVec3::X, IVec3::Y, IVec3::Z), (IVec3::Y, IVec3::Z, IVec3::X), (IVec3::Z, IVec3::X, IVec3::Y)] {
                    let (from, to) = (at(here), at(here + along));
                    if (from < 0.0) == (to < 0.0) {
                        continue;
                    }
                    let four = [here - a - b, here - b, here, here - a].map(|c| made.get(&c).copied());
                    let [Some(p), Some(q), Some(r), Some(s)] = four else { continue };
                    mesh.indices.extend(if from < 0.0 { [p, q, r, p, r, s] } else { [p, r, q, p, s, r] });
                }
            }
        }
    }
    let e = step * 0.5;
    let normals = on_every_core(mesh.vertices.len(), |i| {
        let p = Vec3::from(mesh.vertices[i].position);
        Vec3::new(away(p + Vec3::X * e) - away(p - Vec3::X * e), away(p + Vec3::Y * e) - away(p - Vec3::Y * e), away(p + Vec3::Z * e) - away(p - Vec3::Z * e)).normalize_or(Vec3::Y)
    });
    for (v, n) in mesh.vertices.iter_mut().zip(normals) {
        v.normal = n.into();
    }
    mesh
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How many of a mesh's triangles face the way their vertices' normals do.
    fn facing(mesh: &Mesh) -> f32 {
        let triangles = mesh.indices.as_chunks::<3>().0;
        let (mut good, mut all) = (0, 0);
        for t in triangles {
            let [a, b, c] = t.map(|i| Vec3::from(mesh.vertices[i as usize].position));
            let n: Vec3 = t.iter().map(|i| Vec3::from(mesh.vertices[*i as usize].normal)).sum();
            let across = (b - a).cross(c - a);
            if across.length() > 1e-9 {
                all += 1;
                good += (across.dot(n) > 0.0) as u32;
            }
        }
        good as f32 / all as f32
    }

    #[test]
    fn shapes_face_outward() {
        let bend: Vec<Vec3> = (0..12).map(|i| Vec3::new((i as f32 * 0.4).sin(), i as f32 * 0.2, 0.0)).collect();
        assert!(facing(&tube(&bend, 0.05, 10)) > 0.99);
        assert!(facing(&hoop(2.0, 0.1, 48, 10)) > 0.99);
        let pillar = turned(&[Vec2::new(0.5, 0.0), Vec2::new(0.4, 1.0), Vec2::new(0.4, 2.0)], 0.0, TAU, 24);
        assert!(facing(&pillar) > 0.99);
        assert!(pillar.vertices.iter().all(|v| v.normal[0] * v.position[0] + v.normal[2] * v.position[2] > 0.0), "a pillar's side faces out");
        let beam = swept(&[(Vec3::ZERO, Vec3::X, Vec3::Y), (Vec3::Z * 2.0, Vec3::X, Vec3::Y)], &bar(0.4, 0.2, 0.02));
        assert!(beam.vertices.iter().all(|v| v.position[0] * v.normal[0] + v.position[1] * v.normal[1] > 0.0), "a beam's sides face out");
        assert!(facing(&ball(2)) > 0.99 && facing(&stone(3, 0.8, 4)) > 0.98);
    }

    #[test]
    fn a_skin_closes_round_what_it_is_drawn_over() {
        let mesh = skin(Vec3::splat(-1.5), Vec3::splat(1.5), 0.1, |p| p.length() - 1.0);
        assert!(mesh.vertices.iter().all(|v| (Vec3::from(v.position).length() - 1.0).abs() < 0.02));
        assert!(facing(&mesh) > 0.999);
        // Closed: every edge is shared by two triangles, once each way.
        let mut edges = std::collections::HashSet::new();
        for t in mesh.indices.as_chunks::<3>().0 {
            for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
                assert!(edges.insert((a, b)), "an edge used twice the same way");
            }
        }
        assert!(edges.iter().all(|(a, b)| edges.contains(&(*b, *a))));
    }
}
