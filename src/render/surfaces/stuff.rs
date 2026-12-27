//! What is not stone: the ground, and what people make things of.

use glam::{Vec2, Vec3};

use super::maps::{bent, cracks, rgb, scratches, Maps, Texel};
use crate::noise::{cells2, fractal2, gradient2, lerp, mix, ridged2, smoothstep, unit};

/// Turf seen from above between the blades: roots, dead stalks, dark soil, worm casts.
pub fn turf(size: u32, seed: u32) -> Maps {
    Maps::make(size, 1.5, 0.05, |p| {
        let clump = fractal2(p * 9.0, 9, 5, 0.6, seed + 81);
        let straw = (0..3)
            .map(|i| {
                let way = [Vec2::new(1.0, 0.0), Vec2::new(0.0, 1.0), Vec2::new(0.707, 0.707)][i];
                let across = Vec2::new(-way.y, way.x);
                let q = Vec2::new(p.dot(way) * 12.0, p.dot(across) * 110.0) + Vec2::splat(clump * 1.5);
                smoothstep(0.35, 0.6, gradient2(q, 0, 82 + i as u32))
            })
            .fold(0.0, f32::max);
        let soil = smoothstep(0.1, -0.35, clump + fractal2(p * 30.0, 30, 3, 0.5, seed + 86) * 0.3);
        let green = rgb(0.055, 0.085, 0.02).lerp(rgb(0.1, 0.12, 0.035), clump * 0.5 + 0.5);
        let color = green.lerp(rgb(0.27, 0.215, 0.11), straw * 0.55).lerp(rgb(0.055, 0.038, 0.024), soil * 0.85);
        Texel { color, height: (0.45 + clump * 0.35 + straw * 0.12 - soil * 0.2).clamp(0.0, 1.0), rough: (0.92 - soil * 0.08).clamp(0.6, 1.0), metal: 0.0 }
    })
}

/// Blown sand: ripples that fork and join, steeper to leeward.
pub fn sand(size: u32, color: Vec3, seed: u32) -> Maps {
    Maps::make(size, 2.2, 0.03, |p| {
        let wander = fractal2(p * 3.0, 3, 4, 0.5, seed) * 0.12 + fractal2(p * 9.0, 9, 2, 0.5, seed + 1) * 0.02;
        let phase = ((p.y + wander) * 14.0).rem_euclid(1.0);
        let ripple = if phase < 0.7 { phase / 0.7 } else { (1.0 - phase) / 0.3 };
        let ripple = smoothstep(0.0, 1.0, ripple) * smoothstep(-0.6, 0.1, fractal2(p * 2.0, 2, 3, 0.5, seed + 2));
        let grain = unit(mix((p.x * 4096.0) as u32 ^ mix((p.y * 4096.0) as u32)));
        let pebble = cells2(p * 40.0, 40, seed + 3);
        let stone = if unit(pebble.2) > 0.93 { 1.0 - smoothstep(0.12, 0.3, pebble.0) } else { 0.0 };
        let mut c = color * (0.82 + ripple * 0.2 + (grain - 0.5) * 0.22);
        c = c.lerp(color * 0.4, stone * 0.8);
        Texel { color: c, height: (0.2 + ripple * 0.55 + (grain - 0.5) * 0.03 + stone * 0.3).clamp(0.0, 1.0), rough: (0.93 - stone * 0.2 + (grain - 0.5) * 0.1).clamp(0.5, 1.0), metal: 0.0 }
    })
}

/// A dried sea's bed: salt grows along the edges of its plates and heaves up there in broken
/// crusts, and within them the plates are finely cracked, dusty and level.
pub fn salt(size: u32, seed: u32) -> Maps {
    Maps::make(size, 6.0, 0.13, |p| {
        let q = bent(p, 5, 0.055, seed + 91);
        let (near, next, own) = cells2(q * 4.0, 4, seed + 93);
        let own = unit(mix(own));
        let edge = next - near;
        let grit = fractal2(p * 60.0, 60, 4, 0.7, seed + 94);
        let lump = fractal2(p * 22.0, 22, 4, 0.6, seed + 96);
        // The crust is not everywhere: here heaped, there only a line.
        let grown = smoothstep(-0.35, 0.3, fractal2(p * 5.0, 5, 3, 0.55, seed + 97));
        let wide = 0.05 + 0.13 * grown;
        let crust = smoothstep(wide, wide * 0.3, edge + lump * 0.06);
        let heave = crust * (0.45 + 0.55 * grown) * (0.75 + lump * 0.7);
        let split = 1.0 - smoothstep(0.0, 0.012, edge);
        // Mud cracks within.
        let (small, tile) = cracks(bent(p, 9, 0.012, seed + 98), Vec2::splat(31.0), 0.07, seed + 99);
        let small = small * (1.0 - crust) * smoothstep(-0.2, 0.25, fractal2(p * 4.0, 4, 3, 0.5, seed + 100));
        let dusty = smoothstep(-0.25, 0.45, fractal2(p * 3.0, 3, 5, 0.55, seed + 95) + (own - 0.5) * 0.6);
        let mut color = rgb(0.55, 0.49, 0.43).lerp(rgb(0.34, 0.235, 0.17), dusty * 0.8) * (0.94 + tile * 0.1);
        color = color.lerp(rgb(0.76, 0.73, 0.69), crust * 0.85);
        color *= 1.0 + grit * 0.18 + lump * crust * 0.25;
        color *= (1.0 - split * 0.55) * (1.0 - small * 0.45);
        let height = 0.2 + heave * 0.62 + grit * 0.02 + (tile - 0.5) * 0.02 + lump * 0.03 - split * 0.18 - small * 0.09;
        Texel { color: color.max(Vec3::splat(0.01)), height: height.clamp(0.0, 1.0), rough: (0.8 + grit * 0.1 - crust * 0.22).clamp(0.3, 1.0), metal: 0.0 }
    })
}

/// Old ice, or wind-packed snow: `snow` from 0 to 1.
pub fn ice(size: u32, snow: f32, seed: u32) -> Maps {
    Maps::make(size, 4.0, 0.06, |p| {
        let drift = fractal2(Vec2::new(p.x * 3.0, p.y * 8.0), 1, 5, 0.55, seed + 101);
        let crack = smoothstep(0.88, 0.99, ridged2(p * 3.0, 3, 5, 0.55, seed + 102));
        let deep = smoothstep(-0.4, 0.4, fractal2(p * 4.0, 4, 4, 0.5, seed + 103));
        let sparkle = unit(mix((p.x * 2048.0) as u32 ^ mix((p.y * 2048.0) as u32 + 7)));
        let bare = rgb(0.22, 0.42, 0.52).lerp(rgb(0.07, 0.2, 0.3), deep).lerp(rgb(0.75, 0.86, 0.9), crack * 0.8);
        let covered = rgb(0.78, 0.83, 0.88) * (0.94 + drift * 0.1 + (sparkle - 0.5) * 0.05);
        let cover = smoothstep(0.55, 0.35, 1.0 - snow + drift * 0.35 * (1.0 - snow));
        let color = bare.lerp(covered, cover);
        Texel { color, height: (0.5 + drift * 0.35 * cover - crack * 0.12 * (1.0 - cover)).clamp(0.0, 1.0), rough: lerp(0.12 + crack * 0.4, 0.72, cover), metal: 0.0 }
    })
}

/// Where a place is across a plank, and how dark the growth ring there is: a saw cuts the rings
/// one after another, and each narrows to a line at its edge.
fn figure(p: Vec2, seed: u32) -> (f32, f32) {
    let q = p.y + 0.072 * fractal2(p * 2.0, 2, 3, 0.5, seed + 41);
    let phase = q * 17.0 + 0.62 * gradient2(Vec2::new(p.x * 3.0, q * 6.0), 3, seed + 44);
    let band = (phase * std::f32::consts::TAU).cos() * 0.5 + 0.5;
    (q, 0.38 * band + 0.62 * band.powi(5))
}

/// Oiled dark wood.
pub fn walnut(size: u32, seed: u32) -> Maps {
    Maps::make(size, 1.0, 0.0008, |p| {
        let (q, ring) = figure(p, seed);
        let grain = fractal2(Vec2::new(p.x * 6.0, q * 156.0), 6, 3, 0.6, seed + 42);
        let pore = smoothstep(0.21, 0.51, fractal2(Vec2::new(p.x * 14.0, q * 224.0), 14, 2, 0.5, seed + 43));
        let color = rgb(0.155, 0.084, 0.046).lerp(rgb(0.066, 0.035, 0.021), ring * 0.54 + grain * 0.4 + 0.1).lerp(rgb(0.02, 0.01, 0.006), pore * 0.7);
        Texel { color: color.max(Vec3::splat(0.004)), height: (0.7 + grain * 0.12 - ring * 0.064 - pore * 0.5).clamp(0.0, 1.0), rough: (0.3 + grain * 0.08 + pore * 0.3).clamp(0.15, 0.9), metal: 0.0 }
    })
}

/// Bronze that has been handled: warm where it is rubbed, brown in between, green in the
/// hollows.
pub fn bronze(size: u32, seed: u32) -> Maps {
    Maps::make(size, 0.6, 0.0012, |p| {
        let brushed = fractal2(Vec2::new(p.x * 4.0, p.y * 256.0), 4, 2, 0.5, seed + 21);
        let blot = fractal2(p * 5.0, 5, 5, 0.55, seed + 22);
        let pits = cells2(p * 60.0, 60, seed + 23);
        let pit = (1.0 - smoothstep(0.05, 0.22, pits.0)) * smoothstep(0.15, 0.5, fractal2(p * 7.0, 7, 3, 0.5, seed + 24));
        let green = smoothstep(0.27, 0.56, blot + pit * 0.43 + fractal2(p * 26.0, 26, 3, 0.5, seed + 25) * 0.38);
        let scratch = scratches(p * 6.0, Vec2::new(0.8, 0.6), 26.0, seed + 26).max(scratches(p * 6.0, Vec2::new(-0.28, 0.96), 30.0, seed + 27));
        let rubbed = rgb(0.8, 0.62, 0.4);
        let brown = rgb(0.36, 0.25, 0.155);
        let worn = smoothstep(-0.35, 0.3, blot + brushed * 0.25);
        let mut color = rubbed.lerp(brown, worn * 0.75).lerp(rubbed * 1.05, scratch * 0.7);
        color = color.lerp(rgb(0.054, 0.21, 0.165) * (1.0 + brushed * 0.5), green * 0.72);
        Texel {
            color,
            height: (0.6 + brushed * 0.018 - pit * 0.4 - scratch * 0.2 + green * 0.12).clamp(0.0, 1.0),
            rough: (0.24 + worn * 0.16 + green * 0.45 + brushed * 0.05 - scratch * 0.05).clamp(0.12, 0.95),
            metal: 1.0 - green * 0.85,
        }
    })
}

/// Waxed canvas: threads over and under, rubbed pale at the creases.
pub fn canvas(size: u32, seed: u32) -> Maps {
    Maps::make(size, 0.16, 0.0024, |p| {
        const THREADS: f32 = 64.0;
        let wander = Vec2::new(fractal2(p * 8.0, 8, 3, 0.5, seed + 51), fractal2(p * 8.0, 8, 3, 0.5, seed + 52)) * 0.35;
        let q = p * THREADS + wander;
        let over = (q.x.floor() as i32 + q.y.floor() as i32).rem_euclid(2) == 0;
        let f = (q - q.floor()) * 2.0 - 1.0;
        // A thread that is over arches along its own way and is round across.
        let arch = |along: f32, across: f32| (1.0 - across * across).max(0.0).sqrt() * (0.55 + 0.45 * (1.0 - along * along));
        let thread = if over { arch(f.x, f.y) } else { arch(f.y, f.x) };
        let own = unit(mix(if over { q.y.floor() as i32 as u32 } else { (q.x.floor() as i32 as u32).wrapping_add(900) }));
        let rubbed = smoothstep(0.05, 0.5, fractal2(p * 4.0, 4, 5, 0.6, seed + 53));
        let stain = smoothstep(0.1, 0.6, fractal2(p * 3.0, 3, 4, 0.5, seed + 54));
        let color = rgb(0.2, 0.165, 0.105) * (0.75 + 0.3 * own + 0.25 * thread);
        let color = color.lerp(rgb(0.4, 0.34, 0.24), rubbed * 0.4 * thread).lerp(rgb(0.07, 0.055, 0.035), stain * 0.45);
        Texel { color: color * 1.25, height: (0.62 + thread * 0.35).clamp(0.0, 1.0), rough: (0.76 - stain * 0.18 + rubbed * 0.12).clamp(0.3, 1.0), metal: 0.0 }
    })
}

/// Leather: pebbled, creased, darker in the creases, shiny where it is worn.
pub fn leather(size: u32, seed: u32) -> Maps {
    Maps::make(size, 0.2, 0.0012, |p| {
        let (near, next, own) = cells2(p * 48.0 + Vec2::splat(fractal2(p * 6.0, 6, 3, 0.5, seed + 61) * 0.5), 48, seed + 62);
        let pebble = smoothstep(0.0, 0.3, next - near);
        let crease = smoothstep(0.72, 0.98, ridged2(p * 4.0, 4, 4, 0.5, seed + 63));
        let worn = smoothstep(0.0, 0.5, fractal2(p * 5.0, 5, 4, 0.55, seed + 64));
        let color = rgb(0.13, 0.062, 0.03) * (0.75 + 0.3 * unit(own)) * (0.55 + 0.45 * pebble);
        let color = color.lerp(rgb(0.3, 0.165, 0.085), worn * 0.45 * pebble) * (1.0 - crease * 0.5);
        Texel { color, height: (0.25 + pebble * 0.6 - crease * 0.4).clamp(0.0, 1.0), rough: (0.5 - worn * 0.18 + (1.0 - pebble) * 0.25).clamp(0.2, 0.95), metal: 0.0 }
    })
}

/// Panels of pale fired clay, each a little its own shade, with a groove between them, a bolt at
/// each corner, and hairline crazing under the glaze.
pub fn panels(size: u32, seed: u32) -> Maps {
    Maps::make(size, 2.4, 0.012, |p| {
        // Three courses of panels with their joints in line.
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
        let grain = fractal2(p * 24.0, 24, 4, 0.55, seed + 11);
        let (near, next, _) = cells2(p * 22.0, 22, seed + 12);
        let crazing = (1.0 - smoothstep(0.0, 0.035, next - near)) * smoothstep(0.0, 0.35, fractal2(p * 4.0, 4, 3, 0.5, seed + 13));
        let grime = smoothstep(0.02, 0.0, edge - 0.012 * (fractal2(p * 12.0, 12, 3, 0.5, seed + 14) + 0.6)) + smoothstep(0.15, 0.6, fractal2(p * Vec2::new(10.0, 2.0), 2, 4, 0.55, seed + 15)) * 0.25;
        let clay = rgb(0.6, 0.6, 0.585) * (0.93 + own * 0.1) * (1.0 + grain * 0.06);
        let mut color = clay.lerp(rgb(0.23, 0.19, 0.15), (grime * 0.55 + crazing * 0.4).clamp(0.0, 0.85));
        color = color.lerp(rgb(0.03, 0.028, 0.026), groove * 0.9);
        color = color.lerp(rgb(0.72, 0.5, 0.26), bolt);
        Texel {
            color,
            height: (0.55 + pillow * 0.25 + grain * 0.02 - groove * 0.5 + bolt * 0.18 - slot * 0.2 - crazing * 0.03).clamp(0.0, 1.0),
            rough: lerp(0.34 + grain * 0.08 + grime * 0.35, 0.3, bolt).clamp(0.12, 0.95),
            metal: bolt,
        }
    })
}

/// Turned earth: clods and crumbs, darker where it is damp, with small stones in it.
pub fn soil(size: u32, seed: u32) -> Maps {
    Maps::make(size, 1.6, 0.05, |p| {
        let wander = Vec2::new(fractal2(p * 8.0, 8, 3, 0.5, seed + 161), fractal2(p * 8.0, 8, 3, 0.5, seed + 162)) * 0.35;
        // Clods within crumbs: each is a round lump over whatever lies under it.
        let lump = |many: i32, share: f32, k: u32| {
            let (near, _, own) = cells2(p * many as f32 + wander, many, seed + k);
            let wide = 0.35 + 0.4 * unit(own);
            if unit(mix(own)) < share { (1.0 - (near / wide).powi(2)).max(0.0).sqrt() } else { 0.0 }
        };
        let (great, small, crumbs) = (lump(14, 0.55, 163), lump(37, 0.7, 164), lump(97, 0.85, 165));
        let broad = fractal2(p * 4.0, 4, 5, 0.55, seed + 166);
        let grit = fractal2(p * 60.0, 60, 3, 0.65, seed + 167);
        let pebble = cells2(p * 29.0, 29, seed + 168);
        let stone = if unit(pebble.2) > 0.94 { 1.0 - smoothstep(0.16, 0.28, pebble.0 + grit * 0.05) } else { 0.0 };
        let high = 0.24 + broad * 0.14 + great * 0.34 + small * 0.16 + crumbs * 0.07 + grit * 0.03;
        let damp = smoothstep(0.55, 0.2, high) * 0.6 + smoothstep(0.1, 0.5, broad) * 0.3;
        let mut color = rgb(0.135, 0.09, 0.056) * (0.85 + high * 0.5 + grit * 0.3);
        color = color.lerp(rgb(0.05, 0.032, 0.02), damp);
        color = color.lerp(rgb(0.25, 0.23, 0.2) * (0.7 + unit(mix(pebble.2)) * 0.5), stone * 0.85);
        Texel { color: color.max(Vec3::splat(0.004)), height: (high + stone * 0.12).clamp(0.0, 1.0), rough: (0.95 - damp * 0.2 - stone * 0.25).clamp(0.4, 1.0), metal: 0.0 }
    })
}
