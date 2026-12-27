//! The one surface that is the ship's alone. All others are the engine's (docs/SURFACES.md),
//! asked for by number and not by name, as they are wanted at once and not as they come.

use mira::{
    glam::{Vec2, Vec3},
    render::surfaces::{Maps, Texel},
};

use crate::noise::{cells2, fractal2, lerp, mix, smoothstep, unit};

fn rgb(r: f32, g: f32, b: f32) -> Vec3 {
    Vec3::new(r, g, b)
}

/// Ragged loss of the glaze round screw heads and along open lips.
fn chips(edge: f32, radius: f32, grain: f32, craze: f32) -> f32 {
    let lip = 1.0 - smoothstep(0.001, 0.007, (edge - 0.009).abs());
    let head = 1.0 - smoothstep(0.0, 0.006, (radius - 0.014).abs());
    lip.max(head) * smoothstep(0.06, 0.32, grain + 0.22 * craze)
}

/// The hull's plating: pale fired clay in panels, each a little its own shade, with a groove
/// between them, a bolt at each corner, and hairline crazing under the glaze.
pub fn plating(size: u32) -> Maps {
    Maps::make(size, 2.4, 0.012, |p| {
        // Three courses of panels, tall and short, with their joints in line as a ship's are.
        let y = p.y * 3.0;
        let q = Vec2::new(p.x * 2.0, y);
        let course = y.floor();
        let panel = Vec2::new(q.x.floor().rem_euclid(2.0), course);
        let own = unit(mix(panel.x as u32 * 31 + panel.y as u32 * 7 + 5));
        let f = q - q.floor();
        // Metres to the nearest edge of the panel.
        let edge = (f.x.min(1.0 - f.x) * 1.2).min(f.y.min(1.0 - f.y) * 0.8);
        let groove = 1.0 - smoothstep(0.003, 0.008, edge);
        let pillow = smoothstep(0.0, 0.05, edge);
        let corner = Vec2::new(f.x.min(1.0 - f.x) * 1.2, f.y.min(1.0 - f.y) * 0.8) - Vec2::splat(0.045);
        let bolt = 1.0 - smoothstep(0.010, 0.012, corner.length());
        let slot = if bolt > 0.5 && (corner.x * 0.8 + corner.y * 0.6).abs() < 0.0018 { 1.0 } else { 0.0 };
        let grain = fractal2(p * 24.0, 24, 4, 0.55, 11);
        let (near, next, _) = cells2(p * 22.0, 22, 12);
        let crazing = (1.0 - smoothstep(0.0, 0.035, next - near)) * smoothstep(0.0, 0.35, fractal2(p * 4.0, 4, 3, 0.5, 13));
        let grime = smoothstep(0.02, 0.0, edge - 0.012 * (fractal2(p * 12.0, 12, 3, 0.5, 14) + 0.6)) + smoothstep(0.15, 0.6, fractal2(p * Vec2::new(10.0, 2.0), 2, 4, 0.55, 15)) * 0.25;
        let chip = chips(edge, corner.length(), grain, crazing);
        let clay = rgb(0.6, 0.6, 0.585) * (0.93 + own * 0.1) * (1.0 + grain * 0.06);
        let mut color = clay.lerp(rgb(0.23, 0.19, 0.15), (grime * 0.55 + crazing * 0.4).clamp(0.0, 0.85));
        color = color.lerp(rgb(0.03, 0.028, 0.026), groove * 0.9);
        color = color.lerp(rgb(0.18, 0.121, 0.084), chip);
        color = color.lerp(rgb(0.72, 0.5, 0.26), bolt);
        Texel {
            color,
            height: (0.55 + pillow * 0.25 + grain * 0.02 - groove * 0.5 + bolt * 0.18 - slot * 0.2 - crazing * 0.03 - chip * 0.11).clamp(0.0, 1.0),
            rough: lerp(0.34 + grain * 0.08 + grime * 0.35 + chip * 0.36, 0.3, bolt).clamp(0.12, 0.95),
            metal: bolt,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Across the seam a picture changes no more than it does inside.
    #[test]
    fn the_plating_tiles_and_stays_in_range() {
        let maps = plating(128);
        for t in &maps.texels {
            assert!(t.color.is_finite() && t.color.min_element() >= 0.0 && t.color.max_element() <= 1.3, "{}", t.color);
            assert!((0.0..=1.0).contains(&t.height) && (0.0..=1.0).contains(&t.rough) && (0.0..=1.0).contains(&t.metal));
        }
        let n = maps.size as usize;
        let step = |x: usize| (0..n).map(|y| (maps.texels[y * n + x].height - maps.texels[y * n + (x + 1) % n].height).abs()).sum::<f32>() / n as f32;
        let inside = (0..n - 1).map(step).fold(0.0, f32::max);
        assert!(step(n - 1) <= inside * 1.5 + 0.01, "it has a seam: {} against {inside}", step(n - 1));
    }
}
