//! Broken beds and joint faces. Sample a single radial field at every detail level.
use super::{ball, smooth, Mesh, Vec3};
use crate::noise::{fractal3, gradient3, Dice};

/// A stone roughly a metre across. The world supplies tilt, scale and triplanar mapping.
pub fn stone(splits: u32, blocky: f32, seed: u32) -> Mesh {
    let mut dice = Dice::new(seed);
    let b = blocky.clamp(0.0, 1.0);
    let bed = Vec3::new(dice.between(-0.26, 0.26), 1.0, dice.between(-0.22, 0.22)).normalize();
    let strike = bed.cross(Vec3::Z).normalize();
    let cross = bed.cross(strike);
    // Paired planes create a slab. Oblique secondary fractures knock corners off it.
    let mut planes = Vec::with_capacity(13);
    for axis in [bed, strike, cross] {
        for sign in [-1.0, 1.0] {
            let tip = Vec3::new(dice.unit(), dice.unit(), dice.unit()) - 0.5;
            let depth = if axis == bed {
                dice.between(0.195, 0.335)
            } else {
                dice.between(0.295, 0.43)
            };
            planes.push(((axis * sign + tip * 0.33).normalize(), depth));
        }
    }
    for _ in 0..7 {
        let n = Vec3::new(dice.unit(), dice.unit(), dice.unit()) - 0.5;
        planes.push((n.normalize_or(bed), dice.between(0.28, 0.46)));
    }
    let stretch = Vec3::new(dice.between(0.91, 1.16), dice.between(0.8, 1.08), dice.between(0.84, 1.09));
    let phase = dice.unit() * 6.0;
    let mut mesh = ball(splits);
    for v in &mut mesh.vertices {
        let ray = Vec3::from(v.position);
        let mut r = 0.5;
        let bevel = 0.055 - 0.052 * b;
        for &(n, d) in &planes {
            let cut = (d + (1.0 - b) * 0.13) / ray.dot(n).max(0.1);
            let overlap = (bevel - (cut - r).abs()).max(0.0);
            r = r.min(cut) - overlap * overlap / (4.0 * bevel);
        }
        let p = ray * r;
        let warp = gradient3(p * 4.0, seed);
        let layer = (p.dot(bed) * 37.0 + phase + warp * 0.85).sin();
        let chip = (0.24 - layer.abs()).max(0.0) * (0.36 + warp).clamp(0.0, 1.0);
        let side = 1.0 - ray.dot(bed).abs();
        let grit = fractal3(p * 15.0, 3, 0.52, seed.wrapping_add(1));
        r += 0.020 * warp + 0.012 * grit - b * side * chip * 0.105;
        v.position = (ray * r * stretch).into();
    }
    smooth(&mut mesh);
    mesh
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shared_vertices_stay_put_when_detail_changes() {
        for seed in [0, 17, u32::MAX] {
            let coarse = stone(2, 0.85, seed);
            let fine = stone(4, 0.85, seed);
            assert_eq!(coarse.indices.len(), 320 * 3);
            for (a, b) in coarse.vertices.iter().zip(&fine.vertices) {
                assert_eq!(a.position, b.position);
                assert!(Vec3::from(a.normal).is_normalized());
                assert!((0.12..0.65).contains(&Vec3::from(a.position).length()));
            }
        }
    }
}
