//! The plain vehicle: a body with a bonnet and a cabin, or a tall one with windows down its
//! side, of whatever size the settings say, with arches over its wheels.

use std::collections::HashMap;

use glam::{Mat4, Quat, Vec2, Vec3};

use super::Set;
use crate::render::{Color, Mesh, Vertex};

mod coachwork;

/// The meshes of a plain body, about the middle of the weight.
pub(super) struct Body {
    pub paint: Mesh,
    pub glass: Mesh,
    /// The sills, the underside and the lamps, each its own colour.
    pub trim: Mesh,
}

const DARK: Color = Color::rgb(0.018, 0.018, 0.02);

/// Triangles waiting to be made a mesh: each with its colour.
#[derive(Default)]
struct Faces(Vec<([Vec3; 3], Color)>);

impl Faces {
    /// Four corners, counter-clockwise from the front.
    fn quad(&mut self, [a, b, c, d]: [Vec3; 4], color: Color) {
        for t in [[a, b, c], [a, c, d]] {
            if (t[1] - t[0]).cross(t[2] - t[0]).length() > 1e-6 {
                self.0.push((t, color));
            }
        }
    }

    /// One mesh of them, smooth where they meet at less than some forty degrees.
    fn mesh(self) -> Mesh {
        let cell = |p: Vec3| (p * 2000.0).round().as_ivec3();
        let normals: Vec<Vec3> = self.0.iter().map(|([a, b, c], _)| (*b - *a).cross(*c - *a)).collect();
        let mut meeting: HashMap<_, Vec<usize>> = HashMap::new();
        for (n, (corners, _)) in self.0.iter().enumerate() {
            for p in corners {
                meeting.entry(cell(*p)).or_default().push(n);
            }
        }
        let mut mesh = Mesh::default();
        for (n, (corners, color)) in self.0.iter().enumerate() {
            let own = normals[n].normalize();
            for p in corners {
                let normal: Vec3 = meeting[&cell(*p)].iter().filter(|m| normals[**m].normalize().dot(own) > 0.76).map(|m| normals[*m]).sum();
                mesh.indices.push(mesh.vertices.len() as u32);
                mesh.vertices.push(Vertex::new(*p, normal.normalize_or(own), Vec2::new(p.x + p.z, p.y)).with_color(*color));
            }
        }
        mesh
    }
}

/// Between the points of a line, each a place along it and a height.
fn along(line: &[(f32, f32)], at: f32) -> f32 {
    let next = line.iter().position(|(x, _)| *x >= at).unwrap_or(line.len() - 1).max(1);
    let ((x0, y0), (x1, y1)) = (line[next - 1], line[next]);
    y0 + (y1 - y0) * ((at - x0) / (x1 - x0).max(1e-4)).clamp(0.0, 1.0)
}

/// Points round one side of the body at one place along it, from under its middle, out, up and
/// over to the middle of its roof.
const ROUND: usize = 8;

/// The body's outline: where its surface is at each place along it.
struct Shell<'a> {
    set: &'a Set,
    tall: bool,
    /// The line of its top, from the front: metres back, and a part of its height.
    line: Vec<(f32, f32)>,
    /// How high the bottom of its windows is, and how far its sides lean in over that.
    belt: f32,
    lean: f32,
    arch: f32,
    /// Where its front is, from the middle of the weight.
    front: f32,
    /// How far back each hub is.
    hubs: Vec<f32>,
    /// The places along it that it is made at: evenly, and wherever its line bends.
    places: Vec<f32>,
}

impl<'a> Shell<'a> {
    fn of(set: &'a Set) -> Self {
        let (wide, high, long) = (set.size.x, set.size.y, set.size.z);
        let tall = high > wide * 1.05;
        let line: Vec<(f32, f32)> = if tall {
            let nose = (long * 0.16).min(0.95);
            vec![(0.0, 0.3), (0.05, 0.44), (nose * 0.35, 0.53), (nose, 0.93), (nose + 0.25, 0.99), (long * 0.5, 1.0), (long - 0.12, 0.99), (long, 0.95)]
        } else {
            [(0.0, 0.36), (0.025, 0.47), (0.12, 0.57), (0.28, 0.65), (0.44, 0.96), (0.54, 1.0), (0.68, 0.97), (0.87, 0.69), (0.975, 0.66), (1.0, 0.5)].map(|(at, up)| (at * long, up)).to_vec()
        };
        let arch = set.radius * 1.2;
        let front = set.weight_forward - long * 0.5;
        let hubs: Vec<f32> = set.axles[..set.count].iter().map(|(axle, _)| axle.z - front).collect();
        let even = (long / 0.12).ceil().clamp(8.0, 400.0) as usize;
        let mut places: Vec<f32> = (0..=even).map(|n| long * n as f32 / even as f32).chain(line.iter().map(|(at, _)| *at)).collect();
        for hub in &hubs {
            places.extend((0..=12).map(|n| hub - arch * (std::f32::consts::PI * n as f32 / 12.0).cos()));
        }
        places.retain(|at| (0.0..=long).contains(at));
        places.sort_by(f32::total_cmp);
        places.dedup_by(|b, a| *b - *a < 2e-3);
        Self { set, tall, line, belt: high * if tall { 0.46 } else { 0.63 }, lean: wide * if tall { 0.03 } else { 0.13 }, arch, front, hubs, places }
    }

    fn bottom(&self, at: f32) -> f32 {
        let (set, arch) = (self.set, self.arch);
        let over = self.hubs.iter().map(|hub| arch * arch - (at - hub).powi(2)).fold(0.0f32, f32::max);
        if over > 0.0 { (set.radius + over.sqrt()).max(set.clearance) } else { set.clearance }
    }

    fn round(&self, at: f32) -> [Vec3; ROUND] {
        let (set, belt, long) = (self.set, self.belt, self.set.size.z);
        let top = (along(&self.line, at) * set.size.y).max(set.clearance + 0.02);
        let low = self.bottom(at).min(top - 0.02);
        // Its corners are drawn in, seen from above.
        let end = (1.0 - at.min(long - at) / 0.5).clamp(0.0, 1.0);
        let half = set.size.x * 0.5 * (1.0 - 0.13 * end * end);
        let waist = belt.min(top - 0.01).max(low + 0.01);
        let sill = (low + 0.06).min(waist);
        let window = waist + (top - waist) * if self.tall { 0.78 } else { 0.84 };
        let brow = (top - 0.05).max(window);
        let inward = |y: f32| half - self.lean * ((y - waist) / (set.size.y - belt).max(0.05)).clamp(0.0, 1.0);
        let z = self.front + at;
        let point = |x: f32, y: f32| Vec3::new(x.max(0.0), y - set.weight_height, z);
        [point(0.0, low), point(half - 0.03, low), point(half, sill), point(half, waist), point(inward(window), window), point(inward(brow), brow), point(inward(top) - 0.09, top), point(0.0, top)]
    }
}

pub(super) fn body(set: &Set) -> Body {
    let shell = Shell::of(set);
    let Shell { tall, belt, front, places, .. } = &shell;
    let (tall, belt, front) = (*tall, *belt, *front);
    let (wide, high, long) = (set.size.x, set.size.y, set.size.z);
    let round = |at: f32| shell.round(at);

    let (mut paint, mut glass, mut trim) = (Faces::default(), Faces::default(), Faces::default());
    let left = |p: Vec3| Vec3::new(-p.x, p.y, p.z);
    let windows_to = if !tall || long > 8.0 { long } else { 2.3 };
    for pair in places.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        let (from, to) = (round(a), round(b));
        let middle = (a + b) * 0.5;
        let (rise, top) = ((from[7].y - to[7].y).abs() / (b - a), (from[7].y + to[7].y) * 0.5 + set.weight_height);
        let screen = rise > 0.33 && top > belt + high * 0.07;
        let cabin = from[7].y.min(to[7].y) + set.weight_height > belt + (high - belt) * 0.35;
        let pillar = if tall { ((middle - 0.45).rem_euclid(1.3)) < 0.12 || middle < 0.45 || middle > long - 0.2 } else { (middle / long - 0.56).abs() < 0.016 };
        for n in 0..ROUND - 1 {
            let into = match n {
                0 | 1 => &mut trim,
                3 if cabin && !pillar && middle < windows_to => &mut glass,
                5 | 6 if screen => &mut glass,
                _ => &mut paint,
            };
            let color = if n < 2 { DARK } else { Color::WHITE };
            into.quad([from[n], from[n + 1], to[n + 1], to[n]], color);
            into.quad([left(to[n]), left(to[n + 1]), left(from[n + 1]), left(from[n])], color);
        }
    }
    // Its two ends, closed.
    let (first, last) = (round(places[0]), round(places[places.len() - 1]));
    for n in 0..ROUND - 1 {
        paint.quad([left(first[n]), left(first[n + 1]), first[n + 1], first[n]], Color::WHITE);
        let into = if tall && n == 3 { &mut glass } else { &mut paint };
        into.quad([last[n], last[n + 1], left(last[n + 1]), left(last[n])], Color::WHITE);
    }

    if !tall {
        coachwork::fascia(&mut trim, &shell);
    }

    // Lamps, each in a dark surround so that a red one shows on a red car.
    let mut trim = trim.mesh();
    let (white, red) = (Color::rgb(0.95, 0.93, 0.85), Color::rgb(0.5, 0.008, 0.008));
    let (ahead, behind) = if tall { (0.35, 0.33) } else { (0.412, 0.452) };
    // A low nose slopes: its lamps lie in it at their own height.
    let sunk = if tall { 0.035 } else { coachwork::nose(&shell, ahead * high) + 0.005 };
    for side in [-1.0, 1.0] {
        for (z, up, out, color) in [(sunk, ahead, -1.0, white), (long - 0.025, behind, 1.0, red)] {
            let size = Vec3::new(wide * 0.17, high * 0.07, 0.07);
            for (size, out, color) in [(size + Vec3::new(0.03, 0.03, 0.0), 0.0, DARK), (size, out * 0.008, color)] {
                let mut lamp = Mesh::rounded_box(size, 0.02);
                for v in &mut lamp.vertices {
                    v.color = [color.r, color.g, color.b];
                }
                trim.append(&lamp, Mat4::from_translation(Vec3::new(side * wide * 0.32, up * high - set.weight_height, front + z + out)));
            }
        }
    }
    Body { paint: paint.mesh(), glass: glass.mesh(), trim }
}

/// A wheel about its hub, its axle along X: a tyre, and a bright rim with spokes on both sides,
/// so that one sees it turn.
pub(super) fn wheel(radius: f32, width: f32) -> Mesh {
    let mut mesh = Mesh::default();
    let mut put = |part: Mesh, place: Mat4, color: Color| {
        let from = mesh.vertices.len();
        mesh.append(&part, place);
        for v in &mut mesh.vertices[from..] {
            v.color = [color.r, color.g, color.b];
        }
    };
    let lying = Quat::from_rotation_z(-std::f32::consts::FRAC_PI_2);
    let width = width.max(0.02);
    let edge = (width * 0.18).min(radius * 0.15);
    put(Mesh::cylinder(radius, width - edge * 2.0, 40), Mat4::from_quat(lying), DARK);
    for side in [-1.0, 1.0] {
        let turn = if side > 0.0 { lying } else { Quat::from_rotation_z(std::f32::consts::FRAC_PI_2) };
        let at = |out: f32| Mat4::from_rotation_translation(turn, Vec3::X * side * out);
        put(Mesh::frustum(radius, radius * 0.9, edge, 40), at(width * 0.5 - edge * 0.5), DARK);
        put(Mesh::frustum(radius * 0.66, radius * 0.62, 0.012, 32), at(width * 0.5 + 0.002), Color::rgb(0.05, 0.05, 0.055));
        put(Mesh::frustum(radius * 0.16, radius * 0.13, 0.03, 20), at(width * 0.5 + 0.01), Color::rgb(0.6, 0.61, 0.63));
        for n in 0..5 {
            let spoke = Quat::from_rotation_x(std::f32::consts::TAU * n as f32 / 5.0);
            let place = Mat4::from_rotation_translation(spoke, Vec3::X * side * (width * 0.5 + 0.008)) * Mat4::from_translation(Vec3::Y * radius * 0.37);
            put(Mesh::rounded_box(Vec3::new(0.02, radius * 0.54, radius * 0.15), 0.006), place, Color::rgb(0.6, 0.61, 0.63));
        }
    }
    mesh
}

#[cfg(test)]
mod tests {
    use super::{
        super::{Axle, Vehicle},
        *,
    };

    #[test]
    fn a_plain_body_is_as_large_as_it_was_told_and_faces_outward() {
        for vehicle in [Vehicle::car(), Vehicle::van(), Vehicle::bus()] {
            let set = Set::of(&vehicle, 9.81);
            let made = body(&set);
            let all: Vec<Vec3> = [&made.paint, &made.glass, &made.trim].iter().flat_map(|mesh| mesh.vertices.iter().map(|v| Vec3::from(v.position))).collect();
            let (low, high) = all.iter().fold((Vec3::MAX, Vec3::MIN), |(low, high), p| (low.min(*p), high.max(*p)));
            assert!((high.x - low.x - vehicle.size.x).abs() < 0.02, "{} wide", high.x - low.x);
            assert!((high.z - low.z - vehicle.size.z).abs() < 0.12, "{} long", high.z - low.z);
            assert!((high.y + vehicle.weight_height - vehicle.size.y).abs() < 0.02 && (low.y + vehicle.weight_height - vehicle.clearance).abs() < 0.02);
            assert!(!made.glass.indices.is_empty());
            // Everything on its flanks faces away from its middle, and its roof up.
            for v in &made.paint.vertices {
                let (p, n) = (Vec3::from(v.position), Vec3::from(v.normal));
                assert!((n.length() - 1.0).abs() < 1e-3);
                if p.x.abs() > vehicle.size.x * 0.49 {
                    assert!(n.x * p.x > 0.0, "{n} at {p}");
                }
                if p.y + vehicle.weight_height > vehicle.size.y * 0.985 {
                    assert!(n.y > 0.0, "{n} at {p}");
                }
            }
        }
    }

    /// How far in front of the body a place is, going along Z; nothing where it has no body.
    fn off_the_body(body: &Body, p: Vec3, inward: f32) -> Option<f32> {
        let mut near: Option<f32> = None;
        for triangle in body.paint.indices.as_chunks::<3>().0 {
            let [a, b, c] = triangle.map(|n| Vec3::from(body.paint.vertices[n as usize].position));
            let normal = (b - a).cross(c - a);
            // Those that face whoever looks at that end.
            if normal.z * inward > -1e-7 {
                continue;
            }
            let side = |p: Vec3, q: Vec3, at: Vec3| (q.x - p.x) * (at.y - p.y) - (q.y - p.y) * (at.x - p.x);
            let (u, v, w) = (side(a, b, p), side(b, c, p), side(c, a, p));
            let e = 1e-5;
            if (u >= -e && v >= -e && w >= -e) || (u <= e && v <= e && w <= e) {
                let z = a.z - (normal.x * (p.x - a.x) + normal.y * (p.y - a.y)) / normal.z;
                let far = (z - p.z) * inward;
                if near.is_none_or(|had| far.abs() < had.abs()) {
                    near = Some(far);
                }
            }
        }
        near
    }

    #[test]
    fn grille_and_plate_lie_on_the_body_whatever_its_size() {
        let car = Vehicle::car();
        let sized = |x: f32, y: f32, z: f32, clearance: f32| {
            let k = z / car.size.z;
            let axles = car.axles.iter().map(|axle| Axle { z: axle.z * k, ..*axle }).collect();
            Vehicle { size: Vec3::new(x, y, z), clearance, axles, ..car.clone() }
        };
        let all = [
            car.clone(),
            sized(1.45, 1.4, 2.7, 0.14),
            sized(2.2, 1.25, 5.6, 0.1),
            sized(2.1, 1.9, 4.8, 0.45),
            sized(2.0, 2.0, 5.0, 0.68),
            sized(3.6, 3.2, 9.0, 0.5),
            sized(0.9, 0.7, 1.6, 0.06),
            // Its front wheels at its very nose, so that their arches cut into the front.
            Vehicle { axles: car.axles.iter().map(|axle| Axle { z: axle.z.signum() * car.size.z * 0.47, ..*axle }).collect(), ..car.clone() },
        ];
        for (which, vehicle) in all.iter().enumerate() {
            let set = Set::of(vehicle, 9.81);
            let made = body(&set);
            let mut faces = Faces::default();
            coachwork::fascia(&mut faces, &Shell::of(&set));
            for (corners, _) in &faces.0 {
                let faces_ahead = (corners[1] - corners[0]).cross(corners[2] - corners[0]).z < 0.0;
                let inward = if faces_ahead { 1.0 } else { -1.0 };
                let middle = (corners[0] + corners[1] + corners[2]) / 3.0;
                // A hair within each corner, so that rounding does not put it past an edge.
                for p in corners.map(|p| p.lerp(middle, 0.02)) {
                    let off = off_the_body(&made, p, inward);
                    assert!(off.is_some_and(|off| (0.001..0.03).contains(&off)), "vehicle {which}: trim at {p} is {off:?} off the body");
                }
            }
        }
    }

    #[test]
    fn a_wheel_is_round_about_its_axle() {
        let made = wheel(0.4, 0.25);
        let far = made.vertices.iter().map(|v| Vec2::new(v.position[1], v.position[2]).length()).fold(0.0f32, f32::max);
        assert!((far - 0.4).abs() < 1e-3);
        assert!(made.vertices.iter().all(|v| v.position[0].abs() < 0.16));
    }
}
