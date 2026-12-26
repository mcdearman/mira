//! What more than one vehicle has: colours, windows, wheel arches, lamps, cabs and wheels.

use std::f32::consts::{PI, TAU};

use mira::prelude::*;

use super::shape::{hex, Shape, Skin};
use super::Pieces;
pub(super) mod grille;

/// The order of a vehicle's pieces: see [`super::Car::body`].
pub const PAINT: usize = 0;
pub const TRIM: usize = 1;
pub const GLASS: usize = 2;
pub const BRIGHT: usize = 3;

pub fn black() -> Skin {
    Skin(TRIM, hex(0x1b1c1e))
}
pub fn rubber() -> Skin {
    Skin(TRIM, hex(0x232322))
}
/// The insides of arches and grilles, where little light gets.
pub fn shadow() -> Skin {
    Skin(TRIM, hex(0x0c0c0d))
}
/// What is under a vehicle: old paint, oil and road dirt.
pub fn under() -> Skin {
    Skin(TRIM, hex(0x2f2b27))
}
pub fn glass() -> Skin {
    Skin(GLASS, hex(0x161d21))
}
pub fn steel() -> Skin {
    Skin(BRIGHT, hex(0xa9adb0))
}
pub fn lamp_white() -> Skin {
    Skin(BRIGHT, hex(0xf1f3ee))
}
pub fn lamp_red() -> Skin {
    Skin(BRIGHT, hex(0xa80f10))
}
pub fn lamp_amber() -> Skin {
    Skin(BRIGHT, hex(0xe08a16))
}

/// Dust, as it lies on the lower parts of what is driven through fields.
const DUST: u32 = 0xa08a66;

/// How the dust lies: thick at the sills, thinning to nothing at `top`, in uneven drifts.
fn dusty(p: Vec3, normal: Vec3, colour: Vec3, top: f32, most: f32) -> Vec3 {
    let drift = 0.75 + 0.25 * ((p.z * 2.3).sin() * (p.z * 0.9 + p.y * 3.0 + p.x).cos());
    let low = ((top - p.y) / top).clamp(0.0, 1.0) * drift;
    // A little settles on what faces up.
    let settled = normal.y.max(0.0) * 0.05;
    colour.lerp(hex(DUST), (low * most + settled).min(0.75))
}

/// The pieces of a vehicle, in their order, dusted up to `dust` metres. `gloss` is the paint's
/// roughness.
pub fn assemble(shape: &Shape, gloss: f32, dust: f32) -> Pieces {
    let meshes = shape.meshes(4, 38.0, |p, n, Skin(piece, colour)| match piece {
        PAINT => dusty(p, n, colour, dust, 0.4),
        TRIM => dusty(p, n, colour, dust, 0.1),
        _ => colour,
    });
    let looks = [
        Material { roughness: gloss, ..Default::default() },
        Material { roughness: 0.72, ..Default::default() },
        Material { roughness: 0.06, ..Default::default() },
        Material { roughness: 0.22, ..Default::default() },
    ];
    meshes.into_iter().zip(looks).collect()
}

/// Between two corners, and on.
fn normal_of([a, b, _, d]: [Vec3; 4]) -> Vec3 {
    (b - a).cross(d - a).normalize_or(Vec3::Y)
}

/// Moves each corner of a four-sided face in towards its middle by `by` along its edges.
pub fn inset(c: [Vec3; 4], by: f32) -> [Vec3; 4] {
    [0, 1, 2, 3].map(|i| {
        let (next, before) = (c[(i + 1) % 4] - c[i], c[(i + 3) % 4] - c[i]);
        c[i] + next.normalize_or_zero() * by + before.normalize_or_zero() * by
    })
}

/// A window in an opening whose corners are given counter-clockwise from the front, bottom
/// first: a rubber edge `rim` wide standing a little proud, and the glass `depth` behind it.
pub fn window(s: &mut Shape, corners: [Vec3; 4], rim: f32, depth: f32, frame: Skin) {
    let n = normal_of(corners);
    let proud = corners.map(|p| p + n * 0.006);
    let inner = inset(proud, rim);
    let back = inner.map(|p| p - n * depth);
    for i in 0..4 {
        let j = (i + 1) % 4;
        s.quad(frame, [corners[i] - n * depth, corners[j] - n * depth, proud[j], proud[i]]);
        s.quad(frame, [proud[i], proud[j], inner[j], inner[i]]);
        s.quad(frame, [inner[i], inner[j], back[j], back[i]]);
    }
    s.quad(glass(), back);
}

/// Where an arch leaves the floor: its corner angle.
fn arch_foot(hub: f32, r: f32, floor: f32) -> f32 {
    ((floor - hub) / r).clamp(-1.0, 1.0).asin()
}

pub const ARCH_PARTS: usize = 12;

/// A wheel's opening in the side of a body whose sills are at `floor`.
#[derive(Clone, Copy)]
pub struct Arch {
    pub z: f32,
    pub hub: f32,
    pub r: f32,
    pub floor: f32,
}

impl Arch {
    /// Round the arch from its front foot over to its back one: how far along, and how high.
    fn point(&self, i: usize) -> (f32, f32) {
        let foot = arch_foot(self.hub, self.r, self.floor);
        let a = PI - foot - (PI - 2.0 * foot) * i as f32 / ARCH_PARTS as f32;
        (self.z + self.r * a.cos(), self.hub + self.r * a.sin())
    }

    fn ends(&self) -> (f32, f32) {
        (self.point(0).0, self.point(ARCH_PARTS).0)
    }

    /// The dark hollow behind the opening on the right side, from `out` in to `inner`, and
    /// round the opening a lip `lip` wide standing `proud` of the side.
    pub fn well(&self, s: &mut Shape, out: f32, inner: f32, lip: f32, proud: f32, skin: Skin) {
        let ring = |x: f32, grow: f32, i: usize| {
            let (z, y) = self.point(i);
            let from = Vec2::new(z - self.z, y - self.hub).normalize();
            Vec3::new(x, y + from.y * grow, z + from.x * grow)
        };
        for i in 0..ARCH_PARTS {
            let j = i + 1;
            s.quad(shadow(), [ring(out, 0.0, i), ring(out, 0.0, j), ring(inner, 0.0, j), ring(inner, 0.0, i)]);
            let hub = Vec3::new(inner, self.floor, self.z);
            s.tri(shadow(), [hub, ring(inner, 0.0, i), ring(inner, 0.0, j)]);
            if lip > 0.0 {
                let x = out + proud;
                s.quad(skin, [ring(x, 0.0, i), ring(x, lip, i), ring(x, lip, j), ring(x, 0.0, j)]);
                s.quad(skin, [ring(x, lip, i), ring(out - 0.05, lip, i), ring(out - 0.05, lip, j), ring(x, lip, j)]);
                s.quad(skin, [ring(out - 0.02, 0.0, i), ring(x, 0.0, i), ring(x, 0.0, j), ring(out - 0.02, 0.0, j)]);
            }
        }
    }
}

/// How low the side of a body comes at `z`: its sill, or the arch over a wheel.
pub fn sill(arches: &[Arch], floor: f32, z: f32) -> f32 {
    for a in arches {
        let (z0, z1) = a.ends();
        if z > z0 && z < z1 {
            return (a.hub + (a.r * a.r - (z - a.z).powi(2)).max(0.0).sqrt()).max(floor);
        }
    }
    floor
}

/// Places along a body to put its sections: every one of `fixed`, the points round each arch,
/// and enough between that none is more than `most` from the next.
pub fn stations(fixed: &[f32], arches: &[Arch], most: f32) -> Vec<f32> {
    let mut at: Vec<f32> = fixed.iter().copied().filter(|&z| !arches.iter().any(|a| z > a.ends().0 - 0.03 && z < a.ends().1 + 0.03)).collect();
    for a in arches {
        at.extend((0..=ARCH_PARTS).map(|i| a.point(i).0));
    }
    at.sort_by(f32::total_cmp);
    let mut out = vec![at[0]];
    for pair in at.windows(2) {
        let n = ((pair[1] - pair[0]) / most).ceil().max(1.0) as usize;
        out.extend((1..=n).map(|i| pair[0] + (pair[1] - pair[0]) * i as f32 / n as f32));
    }
    out
}

/// A round lamp facing `way`: a ring and a lens standing a little out of it.
pub fn lamp(s: &mut Shape, at: Vec3, way: Vec3, r: f32, ring: Skin, lens: Skin) {
    let turn = Mat4::from_rotation_translation(Quat::from_rotation_arc(Vec3::X, way.normalize()), at);
    s.with(turn, |s| {
        s.turned(&[(0.035, 0.0, lens), (0.028, r * 0.6, lens), (0.012, r * 0.84, ring), (0.025, r * 0.9, ring), (0.02, r, ring), (-0.03, r, ring)], 14);
    });
}

/// How a cab is at one height: where its front and back are and how wide it is.
#[derive(Clone, Copy)]
pub struct Level {
    pub y: f32,
    pub front: f32,
    pub back: f32,
    pub half: f32,
}

/// A place round a cab, from the middle of the windscreen round the right to the middle of
/// the back window.
#[derive(Clone, Copy)]
pub enum Stop {
    /// Across the front, as a part of the half width.
    Front(f32),
    /// Along the side, metres behind the front corner.
    After(f32),
    /// Along the side at a place that does not move as the screen leans.
    At(f32),
    /// Along the side, metres ahead of the back corner.
    Before(f32),
    Back(f32),
}

/// A cab: levels from its waist to the edge of its roof, and a roof crowned by `crown`.
pub fn cab(s: &mut Shape, levels: &[Level], stops: &[Stop], crown: f32, roof: Skin, skin: impl Fn(f32, usize, usize) -> Option<Skin>) {
    let at = |u: usize, v: usize| {
        let l = levels[v];
        // The screens are bowed in plan, and the sides drawn in a little fore and aft.
        let bow = |x: f32| 0.07 * x * x;
        let corner = (l.front + bow(0.94), l.back - bow(0.94));
        let (x, z) = match stops[u] {
            Stop::Front(x) => (x * l.half, l.front + bow(x)),
            Stop::Back(x) => (x * l.half, l.back - bow(x)),
            Stop::After(d) => (l.half, corner.0 + d),
            Stop::At(z) => (l.half, z.clamp(corner.0 + 0.16, corner.1 - 0.12)),
            Stop::Before(d) => (l.half, corner.1 - d),
        };
        let along = ((z - corner.0) / (corner.1 - corner.0)).clamp(0.0, 1.0);
        let side = 1.0 - 0.035 * (2.0 * along - 1.0).powi(2);
        Vec3::new(x * side, l.y, z)
    };
    s.sheets(stops.len(), levels.len(), at, skin);
    let top = levels.len() - 1;
    lid(s, stops.len(), roof, crown, |u| at(u, top));
}

/// Closes the top between a right-hand edge, taken front to back, and its reflection.
pub fn lid(s: &mut Shape, along: usize, skin: Skin, crown: f32, edge: impl Fn(usize) -> Vec3) {
    const ACROSS: usize = 7;
    s.sheet(along, ACROSS, |u, v| {
        let e = edge(u);
        let t = 1.0 - 2.0 * v as f32 / (ACROSS - 1) as f32;
        // Flat at the very front and back, where every point is on the edge.
        let depth = (e.z - edge(0).z).min(edge(along - 1).z - e.z).clamp(0.0, 0.4) / 0.4;
        Vec3::new(e.x * t, e.y + crown * (1.0 - t * t) * depth, e.z)
    }, |_, _| Some(skin));
}

/// How a wheel's middle looks.
#[derive(Clone, Copy, PartialEq)]
pub enum Hub {
    /// A painted steel wheel, deeply dished, its nuts round a domed middle.
    Lorry,
    /// Black steel with a bright cap.
    Patrol,
    /// Drab, heavy, with a ring of bolts.
    Armour,
}

/// A wheel about its middle, its axle along X and its outer face towards +X: the tyre, then
/// the rim.
pub fn wheel_shape(r: f32, width: f32, hub: Hub) -> Shape {
    let h = width * 0.5;
    let (face, nuts, bead) = match hub {
        Hub::Lorry => (hex(0xc9c6bb), hex(0x6b6a66), 0.60),
        Hub::Patrol => (hex(0x3a3c40), hex(0xb9bcbf), 0.63),
        Hub::Armour => (hex(0x4c5661), hex(0x2c3036), 0.56),
    };
    let (tyre, side, dark) = (Skin(0, hex(0x1f1f1f)), Skin(0, hex(0x2b2a28)), Skin(0, hex(0x0a0a0a)));
    let (face, nuts) = (Skin(1, face), Skin(1, nuts));
    let dish = if hub == Hub::Lorry { 0.05 } else { 0.3 };
    let sides = 22;
    let mut s = Shape::default();
    s.turned(&[
        (h * (dish + 0.45), 0.0, nuts), (h * (dish + 0.4), r * 0.13, nuts), (h * (dish + 0.1), r * 0.16, face), (h * dish, r * 0.3, face), (h * (dish + 0.2), r * 0.45, face), (h * 0.35, r * 0.52, face), (h * 0.8, r * (bead - 0.03), face), (h * 0.86, r * bead, side),
        (h, r * 0.8, side), (h * 0.93, r * 0.94, tyre), (h * 0.7, r, tyre), (-h * 0.7, r, tyre), (-h * 0.93, r * 0.94, side), (-h, r * 0.8, side), (-h * 0.8, r * bead, dark), (-h * 0.1, r * 0.45, dark), (-h * 0.1, 0.0, dark),
    ], sides);
    // Lugs: every other piece of the shoulder is cut back dark, which also shows it turning.
    s.recolour(|p, skin| {
        let out = p.y.hypot(p.z);
        if skin == tyre && out > r * 0.93 && p.x.abs() > h * 0.3 {
            let k = (p.y.atan2(p.z) / TAU * sides as f32).floor() as i32;
            return if k & 1 == 0 { tyre } else { Skin(0, hex(0x111111)) };
        }
        skin
    });
    let (count, ring, size) = match hub {
        Hub::Lorry => (6, 0.4, 0.055),
        Hub::Patrol => (6, 0.45, 0.06),
        Hub::Armour => (8, 0.36, 0.04),
    };
    for i in 0..count {
        let (sin, cos) = (TAU * i as f32 / count as f32).sin_cos();
        let at = |out: f32, along: f32| {
            // On the sloping face of the dish, a little out from it.
            let t = ((out - 0.3) / 0.15).clamp(0.0, 1.0);
            Vec3::new(h * (dish + 0.2 * t) + 0.004, (cos * out - sin * along) * r, (sin * out + cos * along) * r)
        };
        let hole = Skin(1, hex(0x090909));
        s.quad(hole, [at(ring - size, -size), at(ring - size * 0.4, -size * 1.4), at(ring - size * 0.4, size * 1.4), at(ring - size, size)]);
        s.quad(hole, [at(ring - size * 0.4, -size * 1.4), at(ring + size, -size * 1.4), at(ring + size, size * 1.4), at(ring - size * 0.4, size * 1.4)]);
    }
    s
}

pub fn wheel_pieces(shape: &Shape) -> Pieces {
    let meshes = shape.meshes(2, 50.0, |p, _, Skin(_, c)| {
        // Pale dust worked into the treads and thrown over the rims.
        c.lerp(hex(DUST), 0.08 + 0.06 * (p.y * 7.0 + p.z * 5.0).sin())
    });
    let looks = [Material { roughness: 0.9, ..Default::default() }, Material { roughness: 0.45, ..Default::default() }];
    meshes.into_iter().zip(looks).collect()
}

/// [`assemble`], with more of the same dust where each wheel throws it: up and back from the
/// tyre, on the paint and trim, and like the rest of it no higher than `dust`.
pub fn road_dust(shape: &Shape, gloss: f32, dust: f32, spec: &crate::specs::Spec) -> Pieces {
    let mut pieces = assemble(shape, gloss, dust);
    for (mesh, _) in &mut pieces[..2] {
        for v in &mut mesh.vertices {
            let p = Vec3::from(v.position);
            let side = (p.x.abs() / spec.width * 6.0 - 1.9).clamp(0.0, 1.0);
            let mut deposit = 0.0_f32;
            for axle in spec.axles {
                let behind = (p.z - axle.z) / spec.wheel_radius;
                let rise = p.y / spec.wheel_radius;
                let spray = ((behind - 0.5) * 1.6).clamp(0.0, 1.0) * (1.0 - behind / 5.5).max(0.0);
                let band = (1.0 - (rise - 0.72 - 0.46 * behind).abs() * 0.64).max(0.0);
                deposit = deposit.max(spray * band);
            }
            let flecks = 0.78 + 0.22 * (p.z * 17.0 - p.y * 11.0 + p.x).sin();
            let stain = side * deposit * flecks * 0.34 * ((dust - p.y) / dust * 2.5).clamp(0.0, 1.0);
            v.color = Vec3::from(v.color).lerp(hex(DUST), stain).into();
        }
    }
    pieces
}
