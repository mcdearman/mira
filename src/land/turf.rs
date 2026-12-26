//! Surfaces the styles are made of that the engine had no recipe for: a meadow as it is seen by
//! who walks over it, broken stone, and the sands of deserts.

use glam::{Vec2, Vec3};

use crate::{
    noise::{cells2, fractal2, gradient2, lerp, mix, smoothstep, unit},
    render::surfaces::{stuff, Maps, Recipe, Texel},
};

/// Grass from above: blades lying every way over one another, clover in patches, old straw, and
/// a little earth between.
pub(super) fn meadow(size: u32, seed: u32) -> Maps {
    Maps::make(size, 2.4, 0.07, |p| {
        let clump = fractal2(p * 7.0, 7, 4, 0.6, seed + 11);
        let fine = fractal2(p * 40.0, 40, 3, 0.6, seed + 12);
        // Blades in layers, each layer its own way; the highest at a place is what is seen.
        let mut top = (0.0f32, 0.0f32, 0.5f32);
        for (n, way) in [(3.0, 1.0), (1.0, 2.0), (-2.0, 3.0), (4.0, -1.0), (1.0, -3.0), (2.0, 1.0), (-1.0, 4.0)].into_iter().enumerate() {
            let k = seed + 20 + n as u32 * 3;
            // Both ways are whole numbers of the picture, so that it goes on from its edges.
            let (along, across) = (Vec2::from(way), Vec2::new(-way.1, way.0));
            let q = Vec2::new(p.dot(along) * 8.0, p.dot(across) * 40.0) + Vec2::new(fine * 0.2, clump * 1.4);
            let blade = gradient2(q, 8, k);
            let edge = blade.abs();
            let there = smoothstep(0.06, 0.3, edge);
            let high = 0.3 + 0.5 * there * (0.6 + 0.4 * gradient2(q * 0.5, 4, k + 1)) + clump * 0.18 + n as f32 * 0.012;
            if high > top.0 {
                top = (high, there, unit(mix((q.y.floor() as i32 as u32) ^ k)));
            }
        }
        let (high, there, own) = top;
        let clover = smoothstep(0.2, 0.42, fractal2(p * 5.0, 5, 3, 0.5, seed + 13));
        let (near, _, leaf) = cells2(p * 58.0, 58, seed + 14);
        let leafy = clover * (1.0 - smoothstep(0.3, 0.55, near));
        let mut color = Vec3::new(0.09, 0.122, 0.034).lerp(Vec3::new(0.205, 0.225, 0.085), own * 0.55 + there * 0.35);
        // One blade in six is last year's.
        color = color.lerp(Vec3::new(0.36, 0.3, 0.15), if own > 0.84 { 0.65 } else { 0.0 });
        color = color.lerp(Vec3::new(0.06, 0.112, 0.034) * (0.8 + 0.5 * unit(mix(leaf))), leafy * 0.8);
        let earth = smoothstep(-0.12, -0.42, clump + fine * 0.35) * (1.0 - there * 0.5);
        color = color.lerp(Vec3::new(0.075, 0.055, 0.032), earth * 0.75);
        color *= 0.55 + 0.6 * smoothstep(0.2, 0.75, high) + fine * 0.12;
        let height = (high + leafy * 0.08 - earth * 0.16).clamp(0.0, 1.0);
        Texel { color: color.max(Vec3::splat(0.004)), height, rough: lerp(0.94, 0.78, there * (1.0 - earth)), metal: 0.0 }
    })
}

/// Broken stone lying where it fell, of one colour and its shadows: great pieces over small, and
/// grit where there are none.
pub(super) fn scree(size: u32, pale: Vec3, seed: u32) -> Maps {
    Maps::make(size, 3.6, 0.22, |p| {
        let grit = fractal2(p * 64.0, 64, 3, 0.65, seed + 31);
        let bend = Vec2::new(fractal2(p * 12.0, 12, 2, 0.5, seed + 32), fractal2(p * 12.0, 12, 2, 0.5, seed + 33)) * 0.3;
        let (mut high, mut own, mut edge) = (0.12 + grit * 0.05, 0.5, 0.0);
        for (many, thick, k) in [(9, 0.62, 0), (19, 0.4, 40), (41, 0.22, 80), (83, 0.12, 120)] {
            let (near, next, whose) = cells2(p * many as f32 + bend, many, seed + 34 + k);
            // One place in three is empty, and shows what is under it.
            if unit(whose) < 0.34 {
                continue;
            }
            // A stone is flat on top, tipped its own way, and falls off sharply at its sides.
            let side = smoothstep(0.02, 0.16, next - near);
            let tip = unit(mix(whose)) * 0.5 + 0.5;
            let top = 0.1 + thick * tip * (0.72 + 0.28 * (1.0 - near)) + grit * 0.02;
            if side > 0.0 && top * side > high {
                (high, own, edge) = (top * side, unit(mix(whose ^ 0x77)), side);
            }
        }
        let grain = fractal2(p * 30.0, 30, 5, 0.6, seed + 170);
        let color = pale * (0.55 + 0.55 * own) * (0.9 + grain * 0.35) * lerp(0.6, 1.0, edge) * (0.75 + 0.35 * high);
        Texel { color: color.max(Vec3::splat(0.004)), height: high.clamp(0.0, 1.0), rough: (0.9 + grain * 0.08).clamp(0.6, 1.0), metal: 0.0 }
    })
}

/// The names of these.
pub(super) const NAMES: [&str; 5] = ["meadow", "scree", "red_scree", "red_sand", "dune_sand"];

/// One of these by its name. They are made for land, which is seen from further off than most
/// things, and are not among what [`MadeOf`](crate::render::surfaces::MadeOf) has.
pub(super) fn recipe(name: &str) -> Option<Recipe> {
    let sand = |color: Vec3| Recipe::new(move |size, seed| stuff::sand(size, color, 204 + seed));
    let broken = |pale: Vec3| Recipe::new(move |size, seed| scree(size, pale, seed));
    Some(match name {
        "meadow" => Recipe::new(meadow),
        "scree" => broken(Vec3::new(0.3, 0.29, 0.275)),
        "red_scree" => broken(Vec3::new(0.5, 0.25, 0.14)),
        "red_sand" => sand(Vec3::new(0.46, 0.235, 0.115)),
        "dune_sand" => sand(Vec3::new(0.58, 0.41, 0.235)),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_goes_on_from_its_edges_and_is_neither_black_nor_white() {
        for name in NAMES {
            let maps = recipe(name).expect(name).make(128, 3);
            let at = |x: u32, y: u32| maps.texels[(y * 128 + x) as usize];
            // Across the join it changes no more than it does from line to line within.
            let step = |line: u32| (0..128).map(|n| (at(line, n).height - at((line + 1) % 128, n).height).abs() + (at(n, line).height - at(n, (line + 1) % 128).height).abs()).sum::<f32>();
            let most = (0..127).map(step).fold(0.0, f32::max);
            assert!(step(127) <= most * 1.1, "{name}: {} at the join and {most} within", step(127));
            let mean = maps.texels.iter().map(|texel| texel.color).sum::<Vec3>() / maps.texels.len() as f32;
            assert!(mean.min_element() > 0.02 && mean.max_element() < 0.7, "{name}: {mean}");
            assert!(maps.texels.iter().all(|texel| (0.0..=1.0).contains(&texel.height)));
        }
        assert!(recipe("limestone").is_none());
    }
}
