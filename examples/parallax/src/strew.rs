//! What lies loose on the land: stones, boulders under the walls they fell from, blades of ice,
//! and rings that someone set up. Where they lie goes by the land and by the number of the
//! square they are in, so they are there again when one comes back.

use mira::glam::{DMat3, DQuat, DVec2, DVec3, EulerRot, Quat, Vec2, Vec3};

use crate::{
    case,
    globe::{Frame, Globe, Spot},
    land::{Land, HOME, RING},
    noise::{lerp, mix, smoothstep, Dice},
    pieces::Key,
    shapes::TAU,
    worlds::Block,
};

/// Small stones in small squares, seen only from near by, and boulders in large ones.
const KINDS: [(f64, f64); 3] = [(19.0, 74.0), (76.0, 310.0), (305.0, 800.0)];

static REACHES: std::sync::OnceLock<(f64, f32)> = std::sync::OnceLock::new();

/// Settles what part of the way off they go on for, and of how near their finer shapes are taken up,
/// before the first is laid.
pub fn reach_so(parts: (f64, f32)) {
    let _ = REACHES.set(parts);
}

/// How far off one shape of a stone gives way to a coarser one that is said to at `far`.
pub fn gives_way(far: f32) -> f32 {
    far * REACHES.get_or_init(|| (1.0, 1.0)).1
}

/// How large the squares of each kind are, and how far off they are laid, in metres.
pub fn kinds() -> [(f64, f64); 3] {
    let (part, _) = *REACHES.get_or_init(|| (1.0, 1.0));
    KINDS.map(|(size, reach)| (size, reach * part))
}
/// How many shapes of stone there are, and of ice.
pub const STONES: usize = 6;
pub const SHARDS: usize = 5;
/// The stones of a ring: uprights, then lintels, then the two that lie.
pub const UPRIGHTS: usize = 20;

/// One thing that lies somewhere, in the planet's own axes.
#[derive(Clone, Copy, Debug)]
pub struct Lies {
    /// Which shape: of the stones, then the shards, then the ring's.
    pub shape: usize,
    pub at: DVec3,
    pub turn: Quat,
    pub scale: Vec3,
    /// How much room it takes from who walks there, if any.
    pub bulk: Option<Bulk>,
}

#[derive(Clone, Copy, Debug)]
pub struct Bulk {
    pub at: DVec3,
    pub wide: f32,
    /// From the place it is at, down and up.
    pub down: f32,
    pub up: f32,
    pub domed: bool,
}

impl Bulk {
    /// The same in a frame.
    pub fn block(&self, frame: &Frame) -> Block {
        let p = frame.to_scene(self.at).as_vec3();
        Block { at: Vec2::new(p.x, p.z), wide: self.wide, low: p.y - self.down, top: p.y + self.up, domed: self.domed }
    }
}

/// How things stand at a spot: upright, by the chart.
fn upright(globe: &Globe, spot: Spot) -> DMat3 {
    Frame::standing(globe, spot, 0.0, 0.0).turn
}

fn on_the_planet(up: &DMat3, turn: Quat) -> Quat {
    (DQuat::from_mat3(up) * turn.as_dquat()).as_quat()
}

/// The stones of one square of the kind `kind` of [`kinds`].
pub fn strewn(land: &Land, kind: usize, key: Key) -> Vec<Lies> {
    let c = land.choice;
    let size = key.size(land);
    let corner = key.corner(land);
    let mut dice = Dice::new(mix(key.x ^ mix(key.y ^ mix(c.ground() + 90 + kind as u32 * 8 + key.side as u32))));
    let up = upright(&land.globe, key.middle(land));
    let mut out = Vec::new();
    let home = key.side == HOME.side && corner.length() < 900.0;

    // How thick they lie, out in the open.
    let often = match (c.world, c.late) {
        (0, false) => 0.1,
        (0, true) => 0.7,
        (1, false) => 0.45,
        (1, true) => 0.85,
        (2, false) => 0.45,
        (2, true) => 1.5,
        _ => 1.0,
    };
    // Tries, the sizes tried, and how many of the tries are only for where rock has fallen.
    let (tries, small, large, fallen) = match kind {
        0 => (8, 0.12, 0.6, 5),
        1 => (150, 0.6, 2.2, 146),
        _ => (460, 2.2, 5.4, 456),
    };
    let heaps = land.choice.world != 0 || kind > 0;
    for i in 0..tries {
        let q = DVec2::new(dice.unit() as f64, dice.unit() as f64);
        let (much, of, a, b, turn, sinks, flat) = (dice.unit(), dice.roll() as usize % STONES, dice.between(-0.4, 0.4), dice.between(-0.4, 0.4), dice.unit() * TAU, dice.between(-0.02, 0.24), dice.between(0.6, 1.0));
        let only_fallen = i < fallen;
        if (only_fallen && !heaps) || (!only_fallen && dice.unit() > often) {
            continue;
        }
        let spot = Spot::new(key.side, corner + q * size);
        let stand = land.stand(spot, 0.6);
        let long = if only_fallen {
            if stand.rubble < 0.25 && !(kind == 0 && stand.rock > 0.3) {
                continue;
            }
            // The largest roll furthest.
            lerp(small, large, much.powi(3)) * lerp(1.15, 0.75, stand.rubble)
        } else {
            lerp(small, large, much.powi(4))
        };
        if home {
            let p = spot.at.as_vec2();
            if (p.x.abs() < 3.0 + long && p.y > -4.0 && p.y < 26.0) || (p + Vec2::Y * case::DEPTH * 0.5).length() < 3.0 + long || (c.world == 0 && (p - RING).length() < 24.0 + long) {
                continue;
            }
        }
        if land.pad.is_some_and(|pad| land.globe.apart(pad.spot, spot) < 9.0 + long as f64) {
            continue;
        }
        // Nothing lies on a wall, nor far under water.
        let beside = |by: DVec2| land.height(Spot::new(spot.side, spot.at + by), 0.6) - stand.high;
        if Vec2::new(beside(DVec2::X * 1.5), beside(DVec2::Y * 1.5)).length() / 1.5 > 0.85 || stand.water.is_some_and(|w| stand.high < w - long * 0.35) {
            continue;
        }
        let deep = if only_fallen { 0.12 } else { 0.0 };
        let way = land.globe.way(spot);
        let ground = way * (land.globe.radius + stand.high as f64);
        out.push(Lies {
            shape: of,
            at: ground + way * (long * (sinks - deep)) as f64,
            turn: on_the_planet(&up, Quat::from_euler(EulerRot::YXZ, turn, a, b)),
            scale: Vec3::new(1.0, flat, 1.0) * long,
            bulk: (long > 0.5).then_some(Bulk { at: ground, wide: long * 0.5, down: long, up: long * (0.5 - deep), domed: true }),
        });
    }

    // Ice pushed up out of the plain in blades.
    if kind == 1 && (c.world, c.late) == (2, false) {
        for _ in 0..2 {
            let middle = corner + DVec2::new(dice.unit() as f64, dice.unit() as f64) * size;
            if dice.unit() > 0.42 || (home && middle.x.abs() < 6.0 && middle.y > -8.0 && middle.y < 60.0) {
                continue;
            }
            for k in 0..4 {
                let spot = Spot::new(key.side, middle + Vec2::from_angle(dice.unit() * TAU).as_dvec2() * (k as f64 * 0.8));
                let (tall, lean, turn, of) = (dice.between(1.2, 4.8) / (1.0 + k as f32 * 0.5), dice.between(0.05, 0.6), dice.unit() * TAU, dice.roll() as usize % SHARDS);
                let high = land.height(spot, 0.6);
                // The plain's ice, not the mountains'.
                let steep = |by: DVec2| (land.height(Spot::new(spot.side, spot.at + by), 0.6) - high).abs();
                if steep(DVec2::X * 7.0).max(steep(DVec2::Y * 7.0)) > 3.0 || land.pad.is_some_and(|pad| land.globe.apart(pad.spot, spot) < 9.0) {
                    continue;
                }
                let way = land.globe.way(spot);
                let ground = way * (land.globe.radius + high as f64);
                out.push(Lies {
                    shape: STONES + of,
                    at: ground - way * 0.3,
                    turn: on_the_planet(&up, Quat::from_euler(EulerRot::YXZ, turn, lean, 0.0)),
                    scale: Vec3::new(tall * 0.3, tall, tall * 0.24),
                    bulk: Some(Bulk { at: ground, wide: tall * 0.18, down: 1.0, up: tall * 0.8, domed: true }),
                });
            }
        }
    }

    // Where a ring of stones stands, all of it is in the square its middle is in.
    if kind == 2 && c.world == 0 {
        if let Some(middle) = ring_in(land, key) {
            out.extend(ring(land, middle));
        }
    }
    out
}

/// The middle of the ring in a square, if there is one: by the first landing place always, and
/// here and there elsewhere on level dry ground.
pub fn ring_in(land: &Land, key: Key) -> Option<Spot> {
    let ring = Spot::new(HOME.side, RING.as_dvec2());
    if Key::of(land, ring, key.level) == key {
        return Some(ring);
    }
    let mut dice = Dice::new(mix(key.x.wrapping_mul(31) ^ mix(key.y ^ 0x71c3)));
    if dice.unit() > 0.012 {
        return None;
    }
    let spot = Spot::new(key.side, key.corner(land) + DVec2::new(dice.between(0.25, 0.75) as f64, dice.between(0.25, 0.75) as f64) * key.size(land));
    let stand = land.stand(spot, 2.0);
    let level = (0..8).all(|k| (land.height(Spot::new(spot.side, spot.at + Vec2::from_angle(k as f32 * TAU / 8.0).as_dvec2() * 14.0), 2.0) - stand.high).abs() < 1.6);
    (level && stand.water.is_none_or(|water| water < stand.high - 2.0) && stand.rock < 0.2).then_some(spot)
}

/// How one upright of the ring is: tall, wide and thick, leaning and turned, whether something
/// lies on it, and how much of it a long time leaves.
#[derive(Clone, Copy, Debug)]
pub struct Upright {
    pub size: Vec3,
    lean: f32,
    turn: f32,
    pub seed: u32,
    pub capped: bool,
    pub gone: f32,
}

pub fn uprights(ground: u32) -> [Upright; UPRIGHTS] {
    let mut dice = Dice::new(ground + 95);
    std::array::from_fn(|i| {
        let size = Vec3::new(dice.between(1.5, 1.95), dice.between(3.3, 4.1), dice.between(0.85, 1.1));
        let (lean, turn, seed) = (dice.between(-0.045, 0.045), dice.between(-0.07, 0.07), dice.roll());
        Upright { size, lean, turn, seed, gone: dice.unit(), capped: !matches!(i, 3 | 4 | 9 | 10 | 14 | 17) && dice.unit() > 0.12 }
    })
}

/// How wide the ring is, from its middle, and how long a lintel.
const WIDE: f32 = 12.5;
pub fn span() -> f32 {
    2.0 * WIDE * (std::f32::consts::PI / UPRIGHTS as f32).sin()
}

/// The stones on the Downs: a ring of uprights, with lintels on some; or, a long time after,
/// what the wind has left of the same ones.
fn ring(land: &Land, middle: Spot) -> Vec<Lies> {
    let first = STONES + SHARDS;
    let old = land.choice.late;
    let globe = &land.globe;
    let up = upright(globe, middle);
    let mut out = Vec::new();
    let quarter = std::f32::consts::FRAC_PI_2;
    let mut lay = |shape: usize, p: Vec2, high: f32, turn: Quat, scale: Vec3, bulks: &[(Vec2, f32, f32, f32, bool)]| {
        let spot = Spot::new(middle.side, middle.at + p.as_dvec2());
        let way = globe.way(spot);
        let ground = land.height(spot, 0.0);
        let at = |spot: Spot, high: f32| globe.way(spot) * (globe.radius + (ground + high) as f64);
        for (k, (by, wide, down, up_, domed)) in bulks.iter().copied().enumerate() {
            let own = Spot::new(middle.side, spot.at + by.as_dvec2());
            let bulk = Some(Bulk { at: at(own, high), wide, down, up: up_, domed });
            // The first of them is the stone's, and the rest are only in the way.
            out.push(if k == 0 { Lies { shape: first + shape, at: way * (globe.radius + (ground + high) as f64), turn: on_the_planet(&up, turn), scale, bulk } } else { Lies { shape: usize::MAX, at: DVec3::ZERO, turn: Quat::IDENTITY, scale: Vec3::ONE, bulk } });
        }
    };
    let stones = uprights(land.choice.ground());
    for (i, stone) in stones.iter().enumerate() {
        // They stand clear of the way in, which comes from -y.
        let a = -quarter + TAU * (i as f32 + 0.5) / UPRIGHTS as f32;
        let tall = stone.size.y;
        let left = tall * lerp(0.28, 0.6, stone.gone);
        let high = if old { left * 0.2 } else { tall * 0.5 - 0.35 };
        let turn = Quat::from_rotation_y(quarter - a + stone.turn) * Quat::from_rotation_z(stone.lean);
        let (wide, top) = if old { (stone.size.x * 0.42, left * 0.5) } else { (stone.size.x * 0.5, tall - 0.02 - high) };
        lay(i, Vec2::from_angle(a) * WIDE, high, turn, Vec3::ONE, &[(Vec2::ZERO, wide, high + 1.0, top, old)]);
        if stone.capped && !old {
            let b = a + std::f32::consts::PI / UPRIGHTS as f32;
            let p = Vec2::from_angle(b) * WIDE * (std::f32::consts::PI / UPRIGHTS as f32).cos();
            // It is long: as many rounds of it side by side.
            let along = Vec2::from_angle(b + quarter) * span() * 0.14;
            let rounds: [(Vec2, f32, f32, f32, bool); 7] = [0, -3, -2, -1, 1, 2, 3].map(|k| (along * k as f32, 0.5, 0.4, 0.4, false));
            lay(UPRIGHTS + i, p, 3.98, Quat::from_rotation_y(quarter - b), Vec3::ONE, &rounds);
        }
    }
    // One that fell, and the flat one in the middle.
    for (k, (p, size, tilt)) in [(Vec2::new(5.4, 3.0), Vec3::new(3.7, 0.95, 1.5), 0.07), (Vec2::ZERO, Vec3::new(2.6, 0.7, 1.3), 0.0)].into_iter().enumerate() {
        let size = if old { size * Vec3::new(0.8, 0.6, 0.8) } else { size };
        let turn = Quat::from_rotation_y(0.7 + 1.9 * k as f32) * Quat::from_rotation_z(tilt);
        lay(2 * UPRIGHTS + k, p, size.y * 0.28, turn, size, &[(Vec2::ZERO, size.x * 0.45, 1.0 + size.y * 0.28, size.y * 0.46, false)]);
    }
    out
}

/// The nearest place to a spot, no nearer than `least` and no further than some tens of metres,
/// where the ground is level and dry enough for the ship to stand; and how high the ground is.
pub fn level_ground(land: &Land, by: Spot, least: f32, toward: Vec2) -> Option<(Spot, f32)> {
    let mut best: Option<(f32, Spot, f32)> = None;
    for ring in 0..9 {
        let away = least + ring as f32 * 4.0;
        let turns = 8 + ring * 4;
        for k in 0..turns {
            let way = toward.normalize_or(Vec2::Y).rotate(Vec2::from_angle(k as f32 * TAU / turns as f32));
            let spot = land.globe.beside(by, (way * away).as_dvec2());
            let (slope, high) = lie(land, spot);
            let Some(slope) = slope else { continue };
            // Level first, then near, then ahead.
            let worth = slope * 30.0 + ring as f32 * 0.5 + (1.0 - way.dot(toward.normalize_or(Vec2::Y))) * 0.8;
            if best.is_none_or(|(least, ..)| worth < least) {
                best = Some((worth, spot, high));
            }
        }
        if best.is_some_and(|(worth, ..)| worth < 3.0) {
            break;
        }
    }
    best.map(|(_, spot, high)| (spot, high))
}

/// How steep the ground is under the ship at a spot, unless it is too steep or wet to stand on,
/// and how high.
pub fn lie(land: &Land, spot: Spot) -> (Option<f32>, f32) {
    let middle = land.stand(spot, 0.3);
    let (mut low, mut high) = (middle.high, middle.high);
    for k in 0..12 {
        let away = if k % 2 == 0 { 1.9 } else { 4.2 };
        let h = land.height(land.globe.beside(spot, (Vec2::from_angle(k as f32 * TAU / 12.0) * away).as_dvec2()), 0.3);
        (low, high) = (low.min(h), high.max(h));
    }
    let slope = (high - low) / 8.4;
    let dry = middle.water.is_none_or(|water| water < low - 0.05);
    ((dry && slope < 0.2 + 0.12 * smoothstep(0.0, 1.0, middle.rock)).then_some(slope), (low + high) * 0.5)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::worlds::Choice;

    #[test]
    fn a_square_is_strewn_the_same_whoever_asks() {
        for world in 0..4 {
            let land = Land::new(Choice { world, late: false, seed: 0 });
            let mut all = 0;
            for (kind, (size, _)) in kinds().iter().enumerate() {
                let key = Key::of(&land, Spot::new(0, DVec2::new(140.0, 120.0)), Key::level_of(&land, *size));
                let started = std::time::Instant::now();
                let (a, b) = (strewn(&land, kind, key), strewn(&land, kind, key));
                println!("world {world}, kind {kind}: {} in {:.1} ms", a.len(), started.elapsed().as_secs_f64() * 500.0);
                assert!(a.len() == b.len() && a.iter().zip(&b).all(|(a, b)| a.at == b.at));
                all += a.len();
            }
            assert!(all > 0);
        }
    }

    #[test]
    fn the_ship_finds_level_ground_almost_anywhere() {
        let mut dice = Dice::new(4);
        for world in 0..4 {
            for late in [false, true] {
                let land = Land::new(Choice { world, late, seed: 3 });
                let (mut found, mut asked) = (0, 0);
                for _ in 0..60 {
                    let half = land.globe.half();
                    let spot = Spot::new((dice.roll() % 6) as u8, DVec2::new(dice.unit() as f64 - 0.5, dice.unit() as f64 - 0.5) * 2.0 * half);
                    // Not from the middle of a sea.
                    let stand = land.stand(spot, 1.0);
                    if stand.water.is_some_and(|water| water > stand.high - 0.3) {
                        continue;
                    }
                    asked += 1;
                    if let Some((there, _)) = level_ground(&land, spot, 7.0, Vec2::X) {
                        found += 1;
                        let away = land.globe.apart(there, spot);
                        assert!((4.0..60.0).contains(&away), "{away} m off");
                    }
                }
                println!("world {world} late {late}: {found} of {asked}");
                assert!(found * 10 >= asked * 7, "world {world} late {late}: only {found} of {asked}");
            }
        }
    }
}
