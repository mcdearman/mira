//! What cloth looks like: its faces, smoothly lit across the folds, on both its sides; and the pole
//! a flag flies from.

use glam::{Mat4, Vec3};

use crate::render::{Mesh, Vertex};

/// Writes a sheet's faces into a mesh: one vertex for each point, normals smoothed over the faces
/// round it, and, `both` sides, a second of each facing the other way for its back.
pub(super) fn sheet(mesh: &mut Mesh, points: &[Vec3], faces: &[[u32; 3]], uvs: &[[f32; 2]], both: bool) {
    let n = points.len();
    mesh.vertices.clear();
    mesh.indices.clear();
    if !points.iter().all(|p| p.is_finite()) {
        return;
    }
    let mut normals = vec![Vec3::ZERO; n];
    for face in faces {
        let [a, b, c] = face.map(|i| i as usize);
        // Weighted by the face's area: big faces count for more.
        let normal = (points[b] - points[a]).cross(points[c] - points[a]);
        for i in [a, b, c] {
            normals[i] += normal;
        }
    }
    for side in 0..if both { 2 } else { 1 } {
        let flip = if side == 0 { 1.0 } else { -1.0 };
        for i in 0..n {
            mesh.vertices.push(Vertex { position: points[i].into(), normal: (normals[i].normalize_or(Vec3::Y) * flip).into(), uv: uvs[i], color: [1.0; 3] });
        }
        let base = (side * n) as u32;
        for face in faces {
            match side {
                0 => mesh.indices.extend(face.iter().map(|i| i + base)),
                _ => mesh.indices.extend([face[0], face[2], face[1]].iter().map(|i| i + base)),
            }
        }
    }
}

/// A pole `tall` metres high from its entity's place up, with a ball on its top.
pub(super) fn pole(tall: f32, radius: f32) -> Mesh {
    let mut mesh = Mesh::default();
    mesh.append(&Mesh::cylinder(radius, tall, 14), Mat4::from_translation(Vec3::Y * tall * 0.5));
    mesh.append(&Mesh::uv_sphere(radius * 1.8, 12, 8), Mat4::from_translation(Vec3::Y * (tall + radius * 1.4)));
    mesh
}
