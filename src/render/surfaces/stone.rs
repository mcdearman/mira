//! Stone, each kind by how it comes to look as it does and not by one noise for all: what was
//! laid down, where it broke, what flaked off, and what the weather did after. The sizes and
//! colours were read off photographs.

use glam::{Vec2, Vec3};

use super::maps::{bent, cracks, rgb, scratches, Maps, Texel};
use crate::noise::{cells2, fractal2, gradient2, lerp, mix, ridged2, smoothstep, unit};

/// Flakes that have come off a face, one over another: how deep each place is now, 0 to 1,
/// and how lately it was bared. A flake leaves a shallow dish with one sharp edge.
fn flakes(p: Vec2, many: i32, seed: u32) -> (f32, f32) {
    let q = p * many as f32;
    let i = q.floor();
    let (mut deep, mut fresh) = (0.0f32, 0.0f32);
    for y in -1..=1 {
        for x in -1..=1 {
            let cell = i + Vec2::new(x as f32, y as f32);
            let wrapped = Vec2::new(cell.x.rem_euclid(many as f32), cell.y.rem_euclid(many as f32));
            let h = mix((wrapped.x as u32).wrapping_mul(0x9e37_79b1) ^ mix((wrapped.y as u32).wrapping_mul(0x85eb_ca77) ^ seed));
            if unit(h) < 0.42 {
                continue;
            }
            let (a, b, c) = (unit(mix(h ^ 11)), unit(mix(h ^ 23)), unit(mix(h ^ 37)));
            let d = q - cell - Vec2::new(a, b);
            // An arch over a flat foot, as sheets part from a wall.
            let size = 0.3 + 0.5 * c;
            let r = Vec2::new(d.x * (1.0 + 0.6 * a), d.y * if d.y > 0.0 { 0.75 } else { 1.7 }).length() / size;
            let edge = smoothstep(1.0, 0.94, r);
            if edge > 0.0 {
                deep = deep.max(edge * (0.35 + 0.65 * b) * (1.0 - 0.45 * r * r));
                fresh = lerp(fresh, c, edge);
            }
        }
    }
    (deep, fresh)
}

/// Pale limestone, sawn square and weathered, with lichen on it.
pub fn limestone(size: u32, seed: u32) -> Maps {
    Maps::make(size, 2.4, 0.045, |p| {
        let broad = fractal2(p * 3.0, 3, 4, 0.5, seed + 70);
        let rough = fractal2(p * 10.0, 10, 6, 0.62, seed + 71);
        // Solution pits, in clusters, of every size; and flutes where the rain runs down.
        let there = smoothstep(0.0, 0.45, fractal2(p * 5.0, 5, 3, 0.5, seed + 73));
        let pit = |many: i32, seed: u32| {
            let c = cells2(p * many as f32 + Vec2::splat(rough * 0.5), many, seed);
            (1.0 - smoothstep(0.02, 0.1 + 0.3 * unit(mix(c.2)).powi(3), c.0)) * there
        };
        let pit = pit(23, seed + 72).max(pit(61, seed + 77) * 0.6);
        let flute = fractal2(Vec2::new(p.x * 13.0 + broad * 0.6, p.y * 1.0), 1, 3, 0.5, seed + 78);
        let crack = smoothstep(0.88, 0.99, ridged2(p * 2.0, 2, 5, 0.5, seed + 74));
        // Lichen: crusts that have grown into one another, grey, some few of them orange.
        let crust = |many: i32, seed: u32, least: f32| {
            let q = p * many as f32 + Vec2::new(rough, fractal2(p * 12.0, 12, 3, 0.5, seed + 4)) * 0.55;
            let (near, _, own) = cells2(q, many, seed);
            let wide = 0.08 + 0.34 * unit(own).powi(2);
            (1.0 - smoothstep(wide * 0.75, wide, near + rough * 0.06)) * if unit(mix(own)) > least { 1.0 } else { 0.0 }
        };
        let (grey, orange) = (crust(9, seed + 75, 0.35).max(crust(21, seed + 79, 0.5)), crust(13, seed + 80, 0.86));
        let stain = smoothstep(-0.1, 0.6, fractal2(p * Vec2::new(9.0, 2.0), 1, 4, 0.55, seed + 76));
        let mut color = rgb(0.4, 0.375, 0.325) * (1.0 + rough * 0.3 + broad * 0.35 + flute * 0.2);
        color = color.lerp(rgb(0.15, 0.145, 0.125), stain * 0.5 + pit * 0.45);
        color = color.lerp(rgb(0.47, 0.48, 0.41) * (0.9 + rough * 0.6), grey * 0.5);
        color = color.lerp(rgb(0.42, 0.27, 0.07) * (0.9 + rough * 0.6), orange * 0.55);
        color = color.lerp(rgb(0.05, 0.045, 0.04), crack * 0.75);
        let height = 0.55 + broad * 0.22 + rough * 0.24 + flute * 0.16 - pit * 0.3 - crack * 0.4 + grey * 0.03;
        Texel { color: color.max(Vec3::splat(0.01)), height: height.clamp(0.0, 1.0), rough: (0.88 + rough * 0.1).clamp(0.5, 1.0), metal: 0.0 }
    })
}

/// Sandstone in a thick bed, from the side: old dunes, so its layers sweep at a slant within
/// each set; parted at the sets; split upright; flaked in shells; pitted in rows.
pub fn sandstone(size: u32, pale: Vec3, dark: Vec3, seed: u32) -> Maps {
    Maps::make(size, 7.0, 0.42, |p| {
        let q = bent(p, 3, 0.03, seed);
        // Which set of layers: their partings are uneven, and fade in and out along the wall.
        let set = |y: f32| gradient2(Vec2::new(0.4, y * 7.0), 7, seed + 2) + gradient2(Vec2::new(0.8, y * 17.0), 17, seed + 3) * 0.5;
        let here = set(q.y);
        let holds = smoothstep(-0.25, 0.25, fractal2(p * Vec2::new(4.0, 7.0), 0, 1, 0.5, seed + 4).max(gradient2(p * 4.0, 4, seed + 4)));
        let parting = (1.0 - smoothstep(0.0, 0.055, here.abs())) * holds;
        let which = if here > 0.0 { 1.0 } else { -1.0 };
        // Fine layers, slanting one way in one set and the other in the next.
        let slant = q.y * 96.0 + which * q.x * 16.0 + fractal2(p * 5.0, 5, 3, 0.5, seed + 5) * 2.4;
        let layer = gradient2(Vec2::new(0.3, slant), 16, seed + 6) * 0.65 + gradient2(Vec2::new(0.7, slant * 3.0), 48, seed + 7) * 0.35;
        // Upright cracks: a few long ones, and short ones between.
        let long = ridged2(Vec2::new(q.x * 5.0 + q.y * 0.0, q.y) + Vec2::splat(fractal2(p * 6.0, 6, 3, 0.55, seed + 8) * 0.18), 1, 2, 0.5, seed + 9);
        let long = smoothstep(0.955, 0.992, long);
        let (net, block) = cracks(bent(p, 6, 0.02, seed + 10), Vec2::splat(7.0), 0.035, seed + 11);
        let net = net * smoothstep(0.1, 0.45, fractal2(p * 6.0, 6, 3, 0.5, seed + 12));
        let crack = (long * 0.7).max(net * 0.3);
        let (deep, fresh) = flakes(bent(p, 7, 0.02, seed + 13), 5, seed + 14);
        let (chip, _) = flakes(bent(p, 12, 0.012, seed + 15), 17, seed + 16);
        // Pits, where salt has worked at the softer layers.
        let where_ = smoothstep(0.25, 0.6, gradient2(p * Vec2::splat(4.0), 4, seed + 17) + layer * 0.3) * 0.7;
        let pit = cells2(bent(p, 9, 0.01, seed + 18) * 46.0, 46, seed + 19);
        let pit = (1.0 - smoothstep(0.1, 0.42, pit.0)) * where_;
        let grit = fractal2(p * 64.0, 64, 4, 0.7, seed + 20);
        let rough = fractal2(p * 9.0, 9, 6, 0.6, seed + 21);

        let tone = 0.55 + layer * 0.42 + rough * 0.3 + (block - 0.5) * 0.14 + which * 0.05;
        let mut color = dark.lerp(pale, tone.clamp(0.0, 1.15));
        // Newly bared stone is paler and warmer than what has stood in the weather.
        color = color.lerp(pale * rgb(1.12, 1.02, 0.95), fresh * deep.min(0.6) * 0.8);
        color *= 1.0 + grit * 0.16;
        color *= (1.0 - crack * 0.62) * (1.0 - parting * 0.42) * (1.0 - pit * 0.3);
        let height = 0.66 + layer * 0.045 + rough * 0.14 + grit * 0.018 + (block - 0.5) * 0.06 - deep * 0.2 - chip * 0.05 - crack * 0.42 - parting * 0.22 - pit * 0.13;
        Texel { color: color.max(Vec3::splat(0.004)), height: height.clamp(0.0, 1.0), rough: (0.86 + grit * 0.06 + pit * 0.08 - fresh * deep * 0.06).clamp(0.5, 1.0), metal: 0.0 }
    })
}

/// Hard rock that ice has quarried: it breaks along joints into slabs with flat faces and
/// sharp edges, blocks within blocks, seamed with quartz and stained with rust.
pub fn gneiss(size: u32, pale: Vec3, dark: Vec3, seed: u32) -> Maps {
    Maps::make(size, 8.0, 0.75, |p| {
        // Each block's face leans its own way: a plane, not a bump.
        let face = |many: i32, by: f32, k: u32| {
            let q = bent(p, many, by / many as f32, seed + k) * many as f32;
            let i = q.floor();
            let (mut first, mut second, mut lean, mut own) = (f32::MAX, f32::MAX, 0.0, 0.0);
            for y in -1..=1 {
                for x in -1..=1 {
                    let cell = i + Vec2::new(x as f32, y as f32);
                    let w = Vec2::new(cell.x.rem_euclid(many as f32), cell.y.rem_euclid(many as f32));
                    let h = mix((w.x as u32).wrapping_mul(0x9e37_79b1) ^ mix((w.y as u32).wrapping_mul(0x85eb_ca77) ^ (seed + k)));
                    let (a, b, c, d) = (unit(h), unit(mix(h ^ 5)), unit(mix(h ^ 9)), unit(mix(h ^ 17)));
                    let to = q - cell - Vec2::new(a, b);
                    // Blocks are longer one way than the other, along the grain.
                    let away = (to.x * 0.8 + to.y * 0.45).abs().max((to.y * 0.95 - to.x * 0.35).abs()) + to.length() * 0.25;
                    if away < first {
                        (second, first) = (first, away);
                        (lean, own) = (to.dot(Vec2::new(c - 0.5, d - 0.5)) * 1.7, c);
                    } else if away < second {
                        second = away;
                    }
                }
            }
            (lean * 1.9 + own * 0.6, second - first, own)
        };
        let (h1, g1, own1) = face(4, 0.14, 1);
        let (h2, g2, own2) = face(11, 0.12, 31);
        let (h3, g3, _) = face(29, 0.12, 61);
        // Joints open and close along their length: few run right round a block.
        let open = |many: i32, k: u32| smoothstep(-0.28, 0.42, fractal2(p * many as f32, many, 2, 0.5, seed + k));
        let split = ((1.0 - smoothstep(0.0, 0.05, g1)) * open(5, 91)).max((1.0 - smoothstep(0.0, 0.04, g2)) * 0.55 * open(9, 92)).max((1.0 - smoothstep(0.0, 0.05, g3)) * 0.2 * open(13, 93));
        let q = bent(p, 4, 0.06, seed + 2);
        // Bands in the rock itself, folded.
        let band = gradient2(Vec2::new(0.3, q.y * 26.0 + q.x * 13.0 + fractal2(p * 3.0, 3, 3, 0.5, seed + 3) * 5.0), 13, seed + 4);
        let seam = smoothstep(0.965, 0.995, ridged2(bent(p, 5, 0.05, seed + 5) * 3.0, 3, 2, 0.5, seed + 6));
        let grit = fractal2(p * 80.0, 80, 4, 0.7, seed + 7);
        let rough = fractal2(p * 14.0, 14, 5, 0.6, seed + 8);
        let rust = smoothstep(0.15, 0.6, fractal2(p * Vec2::splat(4.0), 4, 4, 0.55, seed + 9) + split * 0.25);
        let tone = 0.45 + band * 0.35 + (own1 - 0.5) * 0.22 + (own2 - 0.5) * 0.16 + rough * 0.3 + grit * 0.22;
        let mut color = dark.lerp(pale, tone.clamp(0.0, 1.2));
        color = color.lerp(rgb(0.24, 0.135, 0.07) * (0.7 + tone * 0.6), rust * 0.32);
        color = color.lerp(rgb(0.46, 0.45, 0.43), seam * 0.65);
        color *= 1.0 - split * 0.6;
        let height = 0.36 + h1 * 0.4 + h2 * 0.2 + h3 * 0.06 + rough * 0.05 + grit * 0.012 - split * 0.16;
        Texel { color: color.max(Vec3::splat(0.004)), height: height.clamp(0.0, 1.0), rough: (0.78 + grit * 0.1 + rust * 0.12 - seam * 0.25).clamp(0.3, 1.0), metal: 0.0 }
    })
}

/// Lava that has cooled and been frozen apart: rough blocks full of bubbles, grit in between.
pub fn basalt(size: u32, seed: u32) -> Maps {
    Maps::make(size, 3.6, 0.2, |p| {
        let (gap, own) = cracks(bent(p, 6, 0.035, seed + 111), Vec2::splat(5.0), 0.1, seed + 112);
        let (gap2, own2) = cracks(bent(p, 9, 0.02, seed + 113), Vec2::splat(17.0), 0.1, seed + 114);
        let grit = fractal2(p * 70.0, 70, 4, 0.72, seed + 115);
        let rough = fractal2(p * 12.0, 12, 6, 0.62, seed + 116);
        let hole = |many: i32, k: u32| {
            let c = cells2(bent(p, 8, 0.008, seed + 117 + k) * many as f32, many, seed + 119 + k);
            1.0 - smoothstep(0.08, 0.12 + 0.24 * unit(mix(c.2)), c.0)
        };
        let frothy = smoothstep(-0.1, 0.35, fractal2(p * 5.0, 5, 3, 0.5, seed + 123) + (own - 0.5) * 0.7);
        let hole = hole(74, 0).max(hole(31, 4) * 0.8) * frothy;
        let rust = smoothstep(0.1, 0.6, fractal2(p * 4.0, 4, 5, 0.6, seed + 124));
        // Gravel lies in the gaps, paler than the stone.
        let low = smoothstep(0.1, 0.8, gap + rough * 0.4);
        let pebble = cells2(bent(p, 11, 0.012, seed + 125) * 47.0, 47, seed + 126);
        let stone = smoothstep(0.0, 0.22, pebble.1 - pebble.0) * (0.4 + 0.6 * unit(mix(pebble.2)));
        let mut color = rgb(0.062, 0.06, 0.06) * (0.7 + 0.5 * own + 0.25 * own2 + rough * 0.7 + grit * 0.4);
        color = color.lerp(rgb(0.125, 0.082, 0.052) * (1.0 + grit * 0.4), rust * 0.4);
        color = color.lerp(rgb(0.075, 0.068, 0.062) * (0.6 + unit(pebble.2) * 0.7) * (0.45 + stone * 0.7), low * 0.85);
        color *= 1.0 - hole * 0.45 * (1.0 - low);
        let block = 0.5 + own * 0.24 + own2 * 0.08 + rough * 0.22 + grit * 0.03 - hole * 0.1 - gap2 * 0.1 * smoothstep(-0.2, 0.4, rough);
        let height = lerp(block, 0.16 + stone * 0.12, low);
        Texel { color: color.max(Vec3::splat(0.004)), height: height.clamp(0.0, 1.0), rough: (0.8 + grit * 0.14 - rough * 0.1).clamp(0.45, 1.0), metal: 0.0 }
    })
}

/// Stone laid down by hot water: pools within pools, each behind its own thin rim, down to
/// ones as small as a fingernail; white where it is new, stained by what lives in it.
pub fn travertine(size: u32, seed: u32) -> Maps {
    Maps::make(size, 3.4, 0.075, |p| {
        // A gentle fall, bent about, that the pools step down.
        let rim = |many: i32, turns: i32, k: u32| {
            let q = bent(bent(p, many * turns * 2, 0.16 / (many * turns) as f32, seed + 125 + k), many, 0.35 / many as f32, seed + 121 + k);
            let (near, next, own) = cells2(q * (many * turns) as f32, many * turns, seed + 131 + k);
            let edge = next - near;
            // Up steeply to a thin round rim, then flat within.
            (smoothstep(0.16, 0.045, edge) * smoothstep(0.0, 0.03, edge + 0.012), unit(own))
        };
        let (great, pool) = rim(4, 1, 0);
        let (small, _) = rim(4, 5, 11);
        let (tiny, _) = rim(4, 17, 23);
        let there = smoothstep(-0.25, 0.3, fractal2(p * 4.0, 4, 3, 0.5, seed + 141));
        let bead = cells2(p * 92.0, 92, seed + 142);
        let grit = fractal2(p * 48.0, 48, 4, 0.65, seed + 143);
        let broad = fractal2(p * 3.0, 3, 4, 0.55, seed + 144);
        // Old crust: grey, cracked and flaking.
        let old = smoothstep(0.1, 0.45, fractal2(p * 3.0, 3, 5, 0.55, seed + 145));
        let crack = smoothstep(0.93, 0.99, ridged2(bent(p, 5, 0.03, seed + 146) * 5.0, 5, 3, 0.55, seed + 147)) * old;
        let stain = smoothstep(0.05, 0.6, fractal2(p * Vec2::splat(5.0), 5, 4, 0.55, seed + 148) + (pool - 0.5) * 0.7);
        let mut color = rgb(0.62, 0.57, 0.49).lerp(rgb(0.36, 0.33, 0.29), old * 0.65);
        color = color.lerp(rgb(0.43, 0.27, 0.13), stain * 0.55 * (1.0 - great * 0.5));
        color = color.lerp(rgb(0.72, 0.68, 0.6), (great * 0.35).max(small * there * 0.35));
        color *= 1.0 + grit * 0.2 + (0.4 - bead.0) * 0.12;
        color *= 1.0 - crack * 0.6;
        let height = 0.34 + broad * 0.16 + (great * 0.22 + pool * 0.13) + small * there * 0.1 + tiny * there * 0.045 + grit * 0.04 + (0.5 - bead.0) * 0.02 - crack * 0.2;
        Texel { color: color.max(Vec3::splat(0.01)), height: height.clamp(0.0, 1.0), rough: (0.66 + grit * 0.12 + old * 0.18 - stain * 0.1).clamp(0.25, 1.0), metal: 0.0 }
    })
}

/// Slabs of near-black slate, honed and then polished by feet, with a fleck in it.
pub fn slate(size: u32, seed: u32) -> Maps {
    Maps::make(size, 2.4, 0.004, |p| {
        let q = p * 2.0;
        let f = q - q.floor();
        let own = unit(mix((q.x.floor() as u32) * 13 + (q.y.floor() as u32) * 57 + 3));
        let edge = f.x.min(1.0 - f.x).min(f.y.min(1.0 - f.y)) * 1.2;
        let joint = 1.0 - smoothstep(0.002, 0.0045, edge);
        let vein = ridged2(p * 3.0 + own, 3, 5, 0.55, seed + 31);
        let cloud = fractal2(p * 6.0, 6, 5, 0.55, seed + 32);
        let fleck = cells2(p * 90.0, 90, seed + 33);
        let glint = if unit(fleck.2) > 0.86 { 1.0 - smoothstep(0.1, 0.25, fleck.0) } else { 0.0 };
        let scuff = scratches(p * 8.0, Vec2::new(0.96, 0.28), 30.0, seed + 34) * 0.6 + scratches(p * 8.0, Vec2::new(0.4, -0.92), 34.0, seed + 35) * 0.6;
        // Feet keep to the middle of a slab.
        let traffic = smoothstep(0.015, 0.17, edge);
        let scuff = scuff * traffic;
        let polish = smoothstep(-0.4, 0.4, fractal2(p * 2.0, 2, 4, 0.5, seed + 36));
        let mut color = rgb(0.05, 0.054, 0.06) * (0.8 + own * 0.35 + cloud * 0.3 + scuff * 0.45);
        color += rgb(0.16, 0.165, 0.17) * (smoothstep(0.62, 0.95, vein) * 0.35 + glint * 0.3);
        color = color.lerp(rgb(0.015, 0.014, 0.013), joint * 0.8);
        Texel {
            color,
            height: (0.8 + cloud * 0.03 - joint * 0.7 - scuff * 0.04).clamp(0.0, 1.0),
            rough: (0.11 + (1.0 - traffic) * 0.18 + polish * 0.15 + cloud.abs() * 0.05 + scuff * 0.18 + joint * 0.6).clamp(0.05, 0.95),
            metal: 0.0,
        }
    })
}

/// Fine grey-cream stone, sawn and honed, with the ghosts of shells in it.
pub fn sawn(size: u32, seed: u32) -> Maps {
    Maps::make(size, 1.2, 0.0012, |p| {
        let cloud = fractal2(p * 5.0, 5, 5, 0.55, seed + 131);
        let grain = fractal2(p * 90.0, 90, 3, 0.6, seed + 132);
        let (near, next, own) = cells2(p * 40.0, 40, seed + 133);
        let shell = (1.0 - smoothstep(0.0, 0.06, (near - 0.25).abs())) * if unit(own) > 0.82 { 1.0 } else { 0.0 };
        let pit = (1.0 - smoothstep(0.04, 0.13, near)) * if unit(own) < 0.12 { 1.0 } else { 0.0 };
        let vein = smoothstep(0.84, 0.99, ridged2(p * 2.0, 2, 4, 0.5, seed + 134)) * 0.5;
        let kerf = fractal2(Vec2::new(p.x * 2.0, p.y * 200.0), 2, 2, 0.5, seed + 135);
        let color = rgb(0.5, 0.475, 0.425) * (1.0 + cloud * 0.16 + grain * 0.1 + shell * 0.2);
        let color = color.lerp(rgb(0.22, 0.2, 0.17), pit * 0.7 + vein * 0.4 + (next - near).min(0.1) * 0.0);
        Texel { color, height: (0.7 + grain * 0.12 + kerf * 0.1 - pit * 0.6).clamp(0.0, 1.0), rough: (0.52 + grain * 0.1 - shell * 0.12 + pit * 0.3).clamp(0.2, 1.0), metal: 0.0 }
    })
}
