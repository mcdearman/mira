//! How rock stands: mesas of bedded stone, and mountains that ice and water have cut.
//!
//! Both follow what photographs of the real things show. A mesa is a wall broken into blocks
//! along upright joints, under a flat cap and over an apron of its own rubble at the angle
//! rubble lies at. A mountain is ribs and gullies that run the way the ground falls, meeting
//! in a ridge that is sharp because it is cut from both sides.

use mira::glam::{DVec2, Vec2};

use crate::noise::{gradient2, gullies, lerp, nearest2, rolling, seen, smoothstep, unit};

/// What a place on a mesa's flank is.
#[derive(Clone, Copy, Debug, Default)]
pub struct Crag {
    /// Metres over the country round it.
    pub high: f32,
    /// How much of the ground is rubble fallen from above, 0 to 1.
    pub rubble: f32,
    /// How much of it is bare rock, 0 to 1.
    pub bare: f32,
}

/// The part of a mesa's height that its apron of rubble takes up.
const APRON: f32 = 0.4;

/// A wall of blocks, as fine as the land is known every `cell` metres. `inside` is how many metres in from the foot of the wall a place is,
/// `into` the way that grows, and `high` how high the top stands.
fn wall(p: DVec2, inside: f32, into: Vec2, high: f32, cell: f32, seed: u32) -> Crag {
    let foot = high * APRON;
    // Rubble lies at about 34 degrees at the top of the apron, and shallower lower down.
    let long = foot / 0.52;
    if inside < -long * 1.25 {
        return Crag::default();
    }
    // Two sets of joints, nearly square to one another: great buttresses, and the blocks they
    // are made of. A block is in or out as a whole, so the wall's plan is broken straight.
    let turn = Vec2::from_angle(0.5 + unit(seed.wrapping_mul(977)) * 0.8);
    let block = |size: Vec2, spread: f32, k: u32| {
        let much = seen(size.y, cell);
        if much <= 0.0 {
            return (0.0, 99.0);
        }
        let q = turn.as_dvec2().rotate(p) / size.as_dvec2();
        let (to, gap, own) = nearest2(q, seed + k);
        let to = Vec2::new(turn.x, -turn.y).rotate(to * size);
        ((into.dot(to) + (unit(own) - 0.5) * spread) * much, gap * size.min_element())
    };
    let (great, _) = block(Vec2::new(58.0, 41.0), 14.0, 61);
    let (small, gap) = block(Vec2::new(17.0, 12.0), 5.0, 62);
    let (chip, crack) = block(Vec2::new(4.6, 3.7), 1.7, 63);
    let slot = 1.0 - smoothstep(0.0, 1.6, gap);
    let wall = inside + great.clamp(-26.0, 26.0) * 0.55 + small.clamp(-9.0, 9.0) * 0.8 + chip.clamp(-3.0, 3.0) * 0.55 - slot * 2.0 - (1.0 - smoothstep(0.0, 0.5, crack)) * 0.7;
    // The apron follows the wall only roughly: it is made of what fell from all of it.
    let slope = inside + 7.0 * rolling(p, 41.0, 3, 0.5, cell, seed + 66);
    let apron = ((slope + long) / long).clamp(0.0, 1.12);
    let chute = if seen(34.0, cell) > 0.0 { gullies(p / 34.0, Vec2::new(-into.y, into.x) * 0.9, seed + 64).0 } else { 0.0 };
    let heap = foot * apron.powf(1.32) * (1.0 + 0.09 * chute * apron * (1.3 - apron));
    // Thin beds, ledge over ledge, then the thick one that makes the wall, then the cap.
    let ledges = {
        let t = (wall / 5.5).clamp(0.0, 1.0) * 4.0;
        (t.floor() + smoothstep(0.55, 1.0, t.fract())).min(4.0) / 4.0
    };
    let sheer = smoothstep(5.0, 8.2, wall);
    let cap = {
        let t = ((wall - 8.0) / 9.0).clamp(0.0, 1.0) * 3.0;
        (t.floor() + smoothstep(0.7, 1.0, t.fract())).min(3.0) / 3.0
    };
    let top = rolling(p, 26.0, 3, 0.5, cell, seed + 65) * 1.6 * smoothstep(14.0, 40.0, wall) - (1.0 - smoothstep(0.0, 0.9, crack)) * 0.35 * sheer;
    let stone = if wall > 0.0 { foot * 0.94 + high * (0.09 * ledges + 0.44 * sheer + 0.095 * cap) + top } else { -9.0 };
    let bare = smoothstep(-1.0, 1.0, stone - heap);
    Crag { high: stone.max(heap), rubble: (1.0 - bare) * smoothstep(0.12, 0.5, apron), bare }
}

/// A country of mesas. `shape` is above nought where one stands: its line at nought is where
/// their walls are, however it was come by; `clear` is how far off, in metres, a place is from
/// where none may stand, about the chart's middle. The higher tier stands back from the lower.
/// `cell` is how many metres there are between the places the land is known at.
pub fn mesas(p: DVec2, high: f32, shape: impl Fn(DVec2) -> f32, clear: f32, cell: f32, seed: u32) -> Crag {
    let here = shape(p);
    // Nowhere near one.
    if here < -0.62 {
        return Crag::default();
    }
    const E: f64 = 9.0;
    let rise = Vec2::new(shape(p + DVec2::X * E) - shape(p - DVec2::X * E), shape(p + DVec2::Y * E) - shape(p - DVec2::Y * E)) / (2.0 * E as f32);
    let steep = rise.length().max(1.0 / 210.0);
    let (mut inside, mut into) = (here / steep, rise / steep);
    if clear < inside {
        (inside, into) = (clear, p.as_vec2().normalize_or(Vec2::X));
    }
    let mut crag = wall(p, inside, into, high * 0.62, cell, seed);
    let second = wall(p, inside - 74.0, into, high * 0.55, cell, seed + 7);
    if second.high > 0.0 {
        crag = Crag { high: crag.high + second.high, rubble: second.rubble.max(crag.rubble), bare: if second.high > 0.6 { second.bare } else { crag.bare } };
    }
    crag
}

/// What frost has made of a steep side: blocks parted at their joints, each standing or sunk by
/// itself and tipped its own way, so that the side goes up in steps. In metres.
pub fn blocky(p: DVec2, cell: f32, seed: u32) -> f32 {
    if seen(31.0, cell) <= 0.0 {
        return 0.0;
    }
    let bent = p + (Vec2::new(rolling(p, 23.0, 3, 0.5, cell, seed), rolling(p, 23.0, 3, 0.5, cell, seed + 1)) * 7.0).as_dvec2();
    [(31.0, 11.0), (12.0, 5.0), (4.7, 1.9)].iter().enumerate().map(|(k, &(size, high))| {
        let much = seen(size, cell);
        if much <= 0.0 {
            return 0.0;
        }
        let (to, gap, own) = nearest2(bent / size as f64, seed + 2 + k as u32);
        let tip = Vec2::new(unit(own.wrapping_mul(0x9e37_79b1)) - 0.5, unit(own.wrapping_mul(0x85eb_ca77)) - 0.5);
        ((unit(own) - 0.5) - to.dot(tip) * 1.2 - (1.0 - smoothstep(0.0, 0.12, gap)) * 0.3) * high * much
    }).sum()
}

/// Mountains, 0 to about 1.2, how far into a gully a place is (-1 the bottom, 1 a rib), and
/// how steep it is there, as if a mountain of 1 were 1 metre high. `needles` stand on their tops where
/// all the ribs come together, unless they are left out.
pub fn alps(p: DVec2, cell: f32, needles: bool, seed: u32) -> (f32, f32, f32) {
    const WIDE: f32 = 880.0;
    if cell > WIDE {
        // Too far off to tell one from the next: about as high as they are on the whole.
        return (0.55, 0.0, 0.0);
    }
    let bend = Vec2::new(gradient2(p / 700.0, 0, seed), gradient2(p / 700.0, 0, seed + 1)) * 0.28;
    // The mass, before anything has cut it: ranges, not cones.
    let mass = |p: DVec2| {
        let q = p / WIDE as f64 + bend.as_dvec2();
        let (a, b) = (gradient2(q, 0, seed + 2), gradient2(q * 2.1, 0, seed + 3));
        let ridge = 1.0 - ((a * 1.15).powi(2) + 0.0018).sqrt();
        (ridge * ridge * 0.86 + b * 0.2).max(0.0)
    };
    const E: f64 = 14.0;
    let high = mass(p);
    let lean = Vec2::new(mass(p + DVec2::X * E) - high, mass(p + DVec2::Y * E) - high) / E as f32 * WIDE;
    // Then gullies, each finer set running down the sides of the ones before.
    let (mut h, mut slope, mut strength, mut size, mut rib) = (high, lean, 0.13 * smoothstep(0.06, 0.4, high), WIDE / 2.6, 0.0);
    for octave in 0..7 {
        let much = seen(size, cell);
        if much <= 0.0 {
            break;
        }
        let across = Vec2::new(-slope.y, slope.x);
        let across = across / (0.55 + across.length() * 0.62);
        let (g, d) = gullies(p / size as f64, across * 0.95, seed + 10 + octave);
        // Ribs come to an edge; gullies are round at the bottom.
        let g = 1.0 - 2.0 * (0.5 - 0.5 * g).max(0.0).sqrt();
        // Water cuts where it runs, and on a top it does not run yet.
        let much = if needles { much } else { much * smoothstep(0.0, 1.1, slope.length()) };
        h += g * strength * much;
        slope += d * much * strength * std::f32::consts::TAU * (WIDE / size) * 0.55;
        rib = rib * 0.55 + g * 0.6;
        strength *= 0.54;
        size *= 0.52;
    }
    (h.max(0.0), rib.clamp(-1.0, 1.0), slope.length() / WIDE)
}

/// How hard the bed at a height is, 0 to 1: what stands out of a face and what is worn back.
pub fn bed(y: f32, seed: u32) -> f32 {
    let n = |every: f32, k: u32| gradient2(Vec2::new(0.37, y / every), 0, seed + k);
    let broad = smoothstep(-0.12, 0.12, n(7.5, 1));
    let thin = smoothstep(-0.1, 0.1, n(1.9, 2));
    lerp(thin, broad, 0.6)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn round(p: DVec2) -> f32 {
        1.0 - p.length() as f32 / 160.0
    }

    #[test]
    fn a_mesa_is_flat_over_a_wall_over_rubble_at_its_angle_of_rest() {
        let along = |a: f64| (0..400).map(move |i| DVec2::from_angle(a) * (380.0 - i as f64));
        for k in 0..12 {
            let line: Vec<Crag> = along(k as f64 * 0.52).map(|p| mesas(p, 90.0, round, 1e6, 0.0, 5)).collect();
            assert!(line[0].high < 0.5, "level far from it: {}", line[0].high);
            let steepest = line.windows(2).map(|w| w[1].high - w[0].high).fold(0.0, f32::max);
            assert!(steepest > 6.0, "it has a wall: {steepest}");
            for w in line.windows(2).filter(|w| w[0].rubble > 0.95 && w[1].rubble > 0.95 && w[0].high < 30.0) {
                assert!((w[1].high - w[0].high).abs() < 1.1, "rubble lies no steeper than it can");
            }
        }
    }

    #[test]
    fn mountains_are_cut_more_across_the_fall_than_along_it() {
        let (mut across, mut along) = (0.0, 0.0);
        for i in 0..600 {
            let p = DVec2::from_angle(i as f64 * 2.4) * (300.0 + i as f64 * 3.0);
            let h = |p: DVec2| alps(p, 0.0, true, 3).0;
            let wide = |d: DVec2| h(p + d * 60.0) - h(p - d * 60.0);
            let fall = Vec2::new(wide(DVec2::X), wide(DVec2::Y));
            if fall.length() < 0.05 {
                continue;
            }
            let fall = fall.normalize().as_dvec2();
            let rough = |d: DVec2| (h(p + d * 14.0) + h(p - d * 14.0) - 2.0 * h(p)).abs();
            across += rough(fall.perp());
            along += rough(fall);
        }
        assert!(across > along * 1.25, "{across} {along}");
    }
}
