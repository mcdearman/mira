//! The plain figure: a jointed one of turned wood, as stands about in a studio. Smooth parts with
//! a darker ball at each joint, so that one sees what bends, and a band round the head, so that
//! one sees which way it looks.

use glam::{Mat4, Quat, Vec2, Vec3};

use super::body::{Build, ARM, BONES, CHEST, HEAD, HIPS, LEG, TOES, WAIST};
use crate::render::{Color, Mesh, Vertex};

/// How dark the joints are beside the wood.
const JOINT: Color = Color::rgb(0.26, 0.2, 0.17);
const WOOD: Color = Color::WHITE;
/// Points round a part.
const ROUND: usize = 28;

/// A slice through a part: how far along it is, where its middle is across, and how far it
/// reaches from there.
type Ring = (f32, Vec2, Vec2);

/// A smooth skin over slices along a line, closed at its ends. `stand` puts what is across and
/// along where it belongs; `floor` is what it never goes below, for a sole.
fn skin(rings: &[Ring], fine: usize, stand: impl Fn(Vec2, f32) -> Vec3, floor: f32, colour: impl Fn(f32) -> Color) -> Mesh {
    // More slices between those given, on a smooth line through them.
    let at = |n: isize| rings[n.clamp(0, rings.len() as isize - 1) as usize];
    let mut slices: Vec<Ring> = Vec::new();
    for n in 0..rings.len() as isize - 1 {
        for part in 0..fine {
            let t = part as f32 / fine as f32;
            let (a, b, c, d) = (at(n - 1), at(n), at(n + 1), at(n + 2));
            let one = |a: f32, b: f32, c: f32, d: f32| b + 0.5 * t * (c - a + t * (2.0 * a - 5.0 * b + 4.0 * c - d + t * (3.0 * (b - c) + d - a)));
            let two = |a: Vec2, b: Vec2, c: Vec2, d: Vec2| Vec2::new(one(a.x, b.x, c.x, d.x), one(a.y, b.y, c.y, d.y));
            slices.push((b.0 + (c.0 - b.0) * t, two(a.1, b.1, c.1, d.1), two(a.2, b.2, c.2, d.2).max(Vec2::ZERO)));
        }
    }
    slices.push(at(rings.len() as isize - 1));
    let mut mesh = Mesh::default();
    for (along, middle, reach) in &slices {
        for n in 0..ROUND {
            let (sin, cos) = (std::f32::consts::TAU * n as f32 / ROUND as f32).sin_cos();
            let mut p = stand(*middle + Vec2::new(cos, sin) * *reach, *along);
            p.y = p.y.max(floor);
            mesh.vertices.push(Vertex::new(p, Vec3::ZERO, Vec2::new(n as f32 / ROUND as f32, *along)).with_color(colour(*along)));
        }
    }
    let ends = [(0, slices[0]), (slices.len() - 1, slices[slices.len() - 1])];
    for (row, (along, ..)) in ends {
        let middle = mesh.vertices.len() as u32;
        let (first, sum) = ((row * ROUND) as u32, mesh.vertices[row * ROUND..(row + 1) * ROUND].iter().map(|v| Vec3::from(v.position)).sum::<Vec3>());
        mesh.vertices.push(Vertex::new(sum / ROUND as f32, Vec3::ZERO, Vec2::new(0.5, along)).with_color(colour(along)));
        for n in 0..ROUND as u32 {
            let (a, b) = (first + n, first + (n + 1) % ROUND as u32);
            mesh.indices.extend(if row == 0 { [middle, a, b] } else { [middle, b, a] });
        }
    }
    for row in 0..slices.len() - 1 {
        for n in 0..ROUND {
            let (a, b) = ((row * ROUND + n) as u32, (row * ROUND + (n + 1) % ROUND) as u32);
            let (c, d) = (a + ROUND as u32, b + ROUND as u32);
            mesh.indices.extend([a, c, b, b, c, d]);
        }
    }
    smooth(&mut mesh);
    mesh
}

/// Every normal from the faces that meet there, all of them facing out.
fn smooth(mesh: &mut Mesh) {
    let mut normals = vec![Vec3::ZERO; mesh.vertices.len()];
    let place = |i: u32| Vec3::from(mesh.vertices[i as usize].position);
    let middle = mesh.vertices.iter().map(|v| Vec3::from(v.position)).sum::<Vec3>() / mesh.vertices.len() as f32;
    // By the volume they close: turned the other way if it is less than nought.
    let volume: f32 = mesh.indices.chunks(3).map(|t| (place(t[0]) - middle).dot((place(t[1]) - middle).cross(place(t[2]) - middle))).sum();
    if volume < 0.0 {
        for t in mesh.indices.chunks_mut(3) {
            t.swap(1, 2);
        }
    }
    let place = |i: u32| Vec3::from(mesh.vertices[i as usize].position);
    for t in mesh.indices.chunks(3) {
        let normal = (place(t[1]) - place(t[0])).cross(place(t[2]) - place(t[0]));
        for i in t {
            normals[*i as usize] += normal;
        }
    }
    for (v, normal) in mesh.vertices.iter_mut().zip(normals) {
        v.normal = normal.normalize_or(Vec3::Y).into();
    }
}

/// Along the height, sliced level: a limb, a trunk, a head.
fn upright(rings: &[(f32, f32, f32, f32)], colour: impl Fn(f32) -> Color) -> Mesh {
    let rings: Vec<Ring> = rings.iter().map(|&(y, z, wide, deep)| (y, Vec2::new(0.0, z), Vec2::new(wide, deep))).collect();
    skin(&rings, 5, |across, along| Vec3::new(across.x, along, across.y), f32::MIN, colour)
}

/// Along the ground, from the back: a foot, flat beneath. Each slice is how far on it is, how wide
/// to either side, and how high its top.
fn along(rings: &[(f32, f32, f32)], sole: f32) -> Mesh {
    let rings: Vec<Ring> = rings.iter().map(|&(z, wide, top)| (z, Vec2::new(0.0, sole), Vec2::new(wide, (top - sole).max(0.0)))).collect();
    skin(&rings, 4, |across, along| Vec3::new(across.x, across.y, along), sole, |_| WOOD)
}

fn ball(at: Vec3, radius: Vec3) -> (Mesh, Mat4) {
    let mut mesh = Mesh::uv_sphere(1.0, 24, 16);
    for v in &mut mesh.vertices {
        v.color = [JOINT.r, JOINT.g, JOINT.b];
    }
    (mesh, Mat4::from_scale_rotation_translation(radius, Quat::IDENTITY, at))
}

/// Each part of the figure about the joint it begins at, by its bone, as it stands facing -Z.
pub(crate) fn figure() -> [Mesh; BONES] {
    let build = Build::default();
    let j = &build.joints;
    let mut parts: [Mesh; BONES] = Default::default();
    let mut put = |bone: usize, (mesh, place): (Mesh, Mat4)| parts[bone].append(&mesh, Mat4::from_rotation_y(std::f32::consts::PI) * place);
    let whole = |mesh: Mesh| (mesh, Mat4::IDENTITY);
    let wood = |_: f32| WOOD;

    put(HIPS, whole(upright(&[(-0.125, 0.0, 0.0, 0.0), (-0.115, 0.0, 0.05, 0.045), (-0.075, -0.004, 0.105, 0.085), (-0.02, -0.008, 0.142, 0.1), (0.035, -0.004, 0.138, 0.094), (0.075, 0.0, 0.112, 0.08), (0.092, 0.0, 0.07, 0.05), (0.095, 0.0, 0.0, 0.0)], wood)));
    // The belly: wood, with a dark seam where it meets what is over and under it.
    put(WAIST, ball(Vec3::new(0.0, 0.04, 0.002), Vec3::new(0.092, 0.112, 0.07)));
    put(WAIST, whole(upright(&[(-0.052, 0.002, 0.0, 0.0), (-0.05, 0.002, 0.08, 0.058), (-0.02, 0.004, 0.1095, 0.082), (0.03, 0.006, 0.1135, 0.086), (0.075, 0.006, 0.104, 0.08), (0.098, 0.006, 0.08, 0.06), (0.1, 0.006, 0.0, 0.0)], wood)));
    put(CHEST, whole(upright(&[(-0.085, 0.006, 0.0, 0.0), (-0.08, 0.006, 0.06, 0.045), (-0.05, 0.008, 0.104, 0.078), (0.01, 0.01, 0.132, 0.098), (0.075, 0.01, 0.153, 0.108), (0.13, 0.004, 0.156, 0.1), (0.172, 0.0, 0.128, 0.08), (0.196, 0.0, 0.075, 0.056), (0.203, 0.0, 0.0, 0.0)], wood)));
    put(CHEST, ball(Vec3::new(0.0, 0.222, 0.004), Vec3::new(0.041, 0.075, 0.044)));
    let band = |y: f32| if (0.142..0.157).contains(&y) { JOINT } else { WOOD };
    put(HEAD, whole(skin(
        &[(-0.012, 0.052, 0.0, 0.0), (-0.006, 0.05, 0.026, 0.024), (0.022, 0.036, 0.05, 0.053), (0.065, 0.022, 0.066, 0.078), (0.115, 0.01, 0.0745, 0.094), (0.142, 0.006, 0.0765, 0.0975), (0.157, 0.004, 0.0765, 0.0975), (0.2, -0.002, 0.069, 0.087), (0.235, -0.006, 0.048, 0.06), (0.253, -0.008, 0.024, 0.03), (0.258, -0.008, 0.0, 0.0)]
            .map(|(y, z, wide, deep)| (y, Vec2::new(0.0, z), Vec2::new(wide, deep))),
        5,
        |across, along| Vec3::new(across.x, along, across.y),
        f32::MIN,
        band,
    )));
    for (k, side) in [1.0f32, -1.0].into_iter().enumerate() {
        let (shoulder, hip) = (j[ARM[k]] - j[CHEST], j[LEG[k]] - j[HIPS]);
        put(CHEST, ball(shoulder - Vec3::X * side * 0.006, Vec3::splat(0.047)));
        put(HIPS, ball(hip + Vec3::X * side * 0.004, Vec3::new(0.062, 0.066, 0.07)));

        put(ARM[k], whole(upright(&[(0.02, 0.0, 0.0, 0.0), (0.014, 0.0, 0.026, 0.028), (-0.02, 0.0, 0.043, 0.047), (-0.08, 0.002, 0.045, 0.051), (-0.16, 0.003, 0.039, 0.044), (-0.23, 0.0, 0.031, 0.034), (-0.258, 0.0, 0.026, 0.028), (-0.266, 0.0, 0.0, 0.0)], wood)));
        put(ARM[k] + 1, ball(Vec3::ZERO, Vec3::splat(0.032)));
        put(ARM[k] + 1, whole(upright(&[(-0.018, 0.0, 0.0, 0.0), (-0.024, 0.0, 0.027, 0.029), (-0.065, 0.0, 0.036, 0.039), (-0.13, 0.0, 0.032, 0.034), (-0.2, 0.0, 0.0235, 0.026), (-0.238, 0.0, 0.021, 0.024), (-0.245, 0.0, 0.0, 0.0)], wood)));
        put(ARM[k] + 2, ball(Vec3::ZERO, Vec3::splat(0.021)));
        put(ARM[k] + 2, whole(upright(&[(-0.012, 0.0, 0.0, 0.0), (-0.018, 0.0, 0.013, 0.02), (-0.045, 0.002, 0.0165, 0.034), (-0.085, 0.004, 0.0165, 0.039), (-0.125, 0.01, 0.0135, 0.034), (-0.16, 0.017, 0.0105, 0.023), (-0.176, 0.02, 0.007, 0.012), (-0.18, 0.02, 0.0, 0.0)], wood)));
        let thumb = upright(&[(0.0, 0.0, 0.0, 0.0), (-0.004, 0.0, 0.009, 0.01), (-0.03, 0.0, 0.011, 0.012), (-0.055, 0.0, 0.009, 0.0095), (-0.066, 0.0, 0.0, 0.0)], wood);
        put(ARM[k] + 2, (thumb, Mat4::from_rotation_translation(Quat::from_rotation_x(-0.42) * Quat::from_rotation_z(side * -0.12), Vec3::new(side * -0.004, -0.032, 0.026))));

        put(LEG[k], whole(upright(&[(0.03, 0.0, 0.0, 0.0), (0.02, 0.0, 0.04, 0.045), (-0.025, 0.002, 0.067, 0.076), (-0.1, 0.005, 0.0705, 0.081), (-0.2, 0.006, 0.062, 0.072), (-0.31, 0.004, 0.049, 0.055), (-0.38, 0.002, 0.0425, 0.045), (-0.403, 0.0, 0.034, 0.036), (-0.41, 0.0, 0.0, 0.0)], wood)));
        put(LEG[k] + 1, ball(Vec3::Z * 0.003, Vec3::new(0.041, 0.043, 0.044)));
        put(LEG[k] + 1, whole(upright(&[(-0.022, 0.0, 0.0, 0.0), (-0.03, 0.0, 0.034, 0.036), (-0.08, -0.006, 0.044, 0.049), (-0.14, -0.012, 0.0455, 0.053), (-0.22, -0.009, 0.037, 0.042), (-0.31, -0.003, 0.0275, 0.031), (-0.37, 0.0, 0.025, 0.028), (-0.386, 0.0, 0.021, 0.024), (-0.392, 0.0, 0.0, 0.0)], wood)));
        put(LEG[k] + 2, ball(Vec3::ZERO, Vec3::splat(0.028)));
        put(LEG[k] + 2, whole(along(&[(-0.062, 0.0, -0.075), (-0.058, 0.018, -0.062), (-0.036, 0.031, -0.034), (-0.004, 0.034, -0.02), (0.035, 0.035, -0.028), (0.085, 0.041, -0.05), (0.122, 0.0445, -0.0635), (0.131, 0.041, -0.068), (0.133, 0.0, -0.08)], build.ball.y)));
        put(TOES[k], whole(along(&[(-0.002, 0.0, 0.0), (0.0, 0.04, 0.006), (0.012, 0.0445, 0.0105), (0.04, 0.043, 0.006), (0.064, 0.034, 0.0), (0.08, 0.02, -0.006), (0.085, 0.0, -0.012)], -0.02)));
    }
    parts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plain_figure_is_as_tall_as_it_is_said_to_be_stands_on_its_soles_and_faces_outward() {
        let build = Build::default();
        let parts = figure();
        let (mut low, mut high) = (f32::MAX, f32::MIN);
        for (bone, mesh) in parts.iter().enumerate() {
            assert!(!mesh.indices.is_empty(), "part {bone} is there");
            for v in &mesh.vertices {
                assert!(Vec3::from(v.position).is_finite() && (Vec3::from(v.normal).length() - 1.0).abs() < 1e-3);
            }
            let place = |i: u32| Vec3::from(mesh.vertices[i as usize].position);
            let volume: f32 = mesh.indices.chunks(3).map(|t| place(t[0]).dot(place(t[1]).cross(place(t[2])))).sum();
            assert!(volume > 0.0, "part {bone} is inside out");
            if bone == HEAD {
                high = mesh.vertices.iter().map(|v| v.position[1] + build.joints[HEAD].y).fold(high, f32::max);
            }
            if bone == LEG[0] + 2 {
                low = mesh.vertices.iter().map(|v| v.position[1]).fold(low, f32::min);
                // Its toes are before it, and before is -Z.
                assert!(mesh.vertices.iter().map(|v| v.position[2]).fold(0.0, f32::min) < -0.1);
            }
        }
        assert!((high - super::super::TALL).abs() < 0.01, "{high}");
        assert!((low - build.ball.y).abs() < 1e-3, "{low}");
    }
}
