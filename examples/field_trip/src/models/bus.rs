//! The school bus: a long yellow body on a lorry's frame, its engine out in front.

use std::f32::consts::TAU;

use mira::prelude::*;

use super::common::*;
use super::letters::paint;
use super::shape::{hex, Shape, Skin, MIRROR};
use super::Car;
use crate::specs::BUS;

fn yellow() -> Skin {
    Skin(PAINT, hex(0xf2a900))
}
fn black_paint() -> Skin {
    Skin(PAINT, hex(0x17171a))
}
fn white() -> Skin {
    Skin(PAINT, hex(0xe9e7de))
}

/// Half the body's section, from the bottom of the skirt to the middle of the roof.
const SECTION: [(f32, f32); 16] = [
    (1.18, 0.58), (1.20, 0.76), (1.20, 0.95), (1.20, 1.22), (1.20, 1.34), (1.20, 1.46), (1.20, 1.60), (1.20, 1.70), (1.185, 2.38), (1.175, 2.54),
    (1.135, 2.72), (1.03, 2.88), (0.84, 3.0), (0.57, 3.07), (0.28, 3.1), (0.0, 3.11),
];
/// Of those, the one the windows stand on, and the one their tops are at.
const SILL: usize = 7;
const HEAD: usize = 8;
/// Where the panels below the windows stop and the ones round them begin, behind a rail.
const SEAT: usize = 6;
const SKIRT: f32 = 0.58;
/// The body's straight part, and its flat back.
const FORE: f32 = -2.5;
const AFT: f32 = 5.44;
const BACK: f32 = 5.57;
/// The door on the right and the driver's window on the left are between these.
const DOOR: (f32, f32) = (-2.42, -1.8);
const DOOR_FOOT: usize = 1;
/// The first of the side windows, and from one to the next.
const WINDOWS: f32 = -1.72;
const PITCH: f32 = 0.64;
const COUNT: usize = 11;

/// The section drawn in all round by `by`, for the rounded ends.
fn drawn_in(row: usize, by: f32) -> Vec2 {
    let (x, y) = SECTION[row];
    Vec2::new(x * (1.0 - by / 1.2), y - by * ((y - 2.5) / 0.6).max(0.0))
}

/// How far forward the front wall stands of where the roof meets it: the screen leans back.
fn lean(y: f32) -> f32 {
    -0.17 * ((2.62 - y) / 0.92).clamp(0.0, 1.0)
}

/// How high the roof is, `x` metres from its middle: for what is painted on it.
fn roof(x: f32) -> f32 {
    let x = x.abs();
    for pair in SECTION.windows(2) {
        let ((x0, y0), (x1, y1)) = (pair[0], pair[1]);
        if y0 >= 2.54 && x <= x0 && x >= x1 {
            return y0 + (y1 - y0) * (x0 - x) / (x0 - x1);
        }
    }
    2.6
}

pub fn build() -> Car {
    let mut s = Shape::default();
    let hub = BUS.wheel_radius;
    let rear = Arch { z: BUS.axles[1].z, hub, r: 0.61, floor: SKIRT };
    let front = Arch { z: BUS.axles[0].z, hub, r: 0.62, floor: SKIRT + 0.04 };
    body(&mut s, rear);
    ends(&mut s);
    nose(&mut s, front);
    fittings(&mut s);
    chassis(&mut s);
    words(&mut s);
    let mut twin = wheel_shape(BUS.wheel_radius, 0.25, Hub::Lorry);
    let one = std::mem::take(&mut twin);
    // The outer of a pair shows the hollow of its rim, the inner sits behind it.
    twin.add(&one, Mat4::from_translation(Vec3::X * 0.14));
    twin.add(&one, Mat4::from_translation(Vec3::X * -0.14));
    Car {
        body: road_dust(&s, 0.36, 1.15, &BUS),
        wheel: wheel_pieces(&wheel_shape(BUS.wheel_radius, BUS.wheel_width, Hub::Lorry)),
        wheel_twin: Some(wheel_pieces(&twin)),
        beacons: Vec::new(),
        lamps_front: [Vec3::new(0.74, 1.02, -4.74), Vec3::new(-0.74, 1.02, -4.74)],
        #[cfg(test)]
        lamps_rear: [Vec3::new(0.93, 1.2, 5.6), Vec3::new(-0.93, 1.2, 5.6)],
    }
}

fn body(s: &mut Shape, arch: Arch) {
    // Below the windows. Cut finer than it need be to be flat, for when it no longer is.
    let along = stations(&[FORE, DOOR.0, DOOR.1, AFT], &[arch], 0.19);
    s.sheets(
        along.len(),
        SEAT + 1,
        |u, v| {
            let (x, y) = SECTION[v];
            Vec3::new(x, y.max(sill(&[arch], SKIRT, along[u])), along[u])
        },
        |side, u, v| {
            let door = side > 0.0 && along[u] > DOOR.0 - 0.01 && along[u] < DOOR.1 - 0.01 && v >= DOOR_FOOT;
            (!door).then(yellow)
        },
    );
    // From there up and over, with an opening for each window.
    let mut along = vec![FORE, DOOR.0, DOOR.1];
    for i in 0..COUNT {
        let z = WINDOWS + i as f32 * PITCH;
        along.extend([z + 0.03, z + PITCH * 0.5, z + PITCH - 0.03]);
    }
    along.push(AFT);
    let open = |u: usize| u == 1 || ((3..3 + 3 * COUNT).contains(&u) && u % 3 != 2);
    s.sheets(
        along.len(),
        SECTION.len() - SEAT,
        |u, v| Vec2::from(SECTION[v + SEAT]).extend(along[u]),
        |side, u, v| {
            let row = v + SEAT;
            if (row == SILL && open(u)) || (u == 1 && side > 0.0 && row < HEAD) {
                return None;
            }
            // The roof is white, which keeps the sun's heat out and shows from the air.
            Some(if row >= 11 { white() } else { yellow() })
        },
    );
    let mut glazing = Shape::default();
    let (bottom, top) = (Vec2::from(SECTION[SILL]), Vec2::from(SECTION[HEAD]));
    for i in 0..COUNT {
        let z = WINDOWS + i as f32 * PITCH;
        let (z0, z1) = (z + 0.03, z + PITCH - 0.03);
        let at = |t: f32, z: f32| bottom.lerp(top, t).extend(z);
        window(&mut glazing, [at(0.0, z1), at(0.0, z0), at(1.0, z0), at(1.0, z1)], 0.03, 0.035, black());
        // The bar where the upper sash slides down over the lower.
        let bar = at(0.52, (z0 + z1) * 0.5) - Vec3::X * 0.018;
        glazing.block(black(), bar, Vec3::new(0.012, 0.02, (z1 - z0) * 0.5 - 0.03));
    }
    s.add_both(&glazing);
    // The driver's window, on the left.
    let at = |t: f32, z: f32| bottom.lerp(top, t).extend(z);
    s.with(MIRROR, |s| window(s, [at(0.0, DOOR.1), at(0.0, DOOR.0), at(1.0, DOOR.0), at(1.0, DOOR.1)], 0.035, 0.035, black()));
    door(s);

    let mut sides = Shape::default();
    arch.well(&mut sides, 1.2, 0.6, 0.05, 0.03, rubber());
    // The black rails that take the knocks. The lowest stops either side of the wheels.
    let rail = |s: &mut Shape, y: f32, z0: f32, z1: f32| s.slab(black(), Vec3::new(1.2, y, (z0 + z1) * 0.5), Vec3::new(0.022, 0.034, (z1 - z0) * 0.5), 0.012);
    rail(&mut sides, 0.95, DOOR.1 + 0.02, 1.98);
    rail(&mut sides, 0.95, 3.02, AFT);
    for y in [1.23, 1.63] {
        rail(&mut sides, y, DOOR.1 + 0.02, AFT);
    }
    rail(&mut sides, 2.5, FORE, AFT);
    s.add_both(&sides);
    s.with(MIRROR, |s| {
        for y in [0.95, 1.23, 1.63] {
            rail(s, y, FORE, DOOR.1 + 0.02);
        }
    });
}

/// Two folding leaves, each with two tall panes, set back in the side.
fn door(s: &mut Shape) {
    let (foot, head) = (SECTION[DOOR_FOOT].1, SECTION[HEAD].1);
    let x = 1.2;
    let c = |y: f32, z: f32| Vec3::new(x, y, z);
    let hole = [c(foot, DOOR.1), c(foot, DOOR.0), c(head, DOOR.0), c(head, DOOR.1)];
    let back = hole.map(|p| p - Vec3::X * 0.05);
    for i in 0..4 {
        let j = (i + 1) % 4;
        s.quad(black(), [hole[i], hole[j], back[j], back[i]]);
    }
    let middle = (DOOR.0 + DOOR.1) * 0.5;
    for (z0, z1) in [(DOOR.0 + 0.02, middle - 0.012), (middle + 0.012, DOOR.1 - 0.02)] {
        let leaf = |y: f32, z: f32| Vec3::new(x - 0.05, y, z);
        s.quad(black(), [leaf(foot, z1), leaf(foot, z0), leaf(head, z0), leaf(head, z1)]);
        s.block(yellow(), leaf((foot + head) * 0.5, z0 + 0.02), Vec3::new(0.016, (head - foot) * 0.5, 0.02));
        s.block(yellow(), leaf((foot + head) * 0.5, z1 - 0.02), Vec3::new(0.016, (head - foot) * 0.5, 0.02));
        for y in [foot + 0.05, 1.5, head - 0.03] {
            s.block(yellow(), leaf(y, (z0 + z1) * 0.5), Vec3::new(0.016, 0.045, (z1 - z0) * 0.5 - 0.04));
        }
        for (y0, y1) in [(foot + 0.1, 1.45), (1.55, head - 0.08)] {
            let p = |y: f32, z: f32| Vec3::new(x - 0.045, y, z);
            s.quad(glass(), [p(y0, z1 - 0.04), p(y0, z0 + 0.04), p(y1, z0 + 0.04), p(y1, z1 - 0.04)]);
        }
    }
}

/// The rounded front of the body with its split screen, and the back with its door.
fn ends(s: &mut Shape) {
    let rows = SECTION.len();
    let colour = |row: usize| if row >= 11 { white() } else { yellow() };
    // Three sections round each end, then the flat wall.
    let round = [(0.0, 0.0), (0.07, 0.03), (0.115, 0.075), (0.13, 0.14)];
    s.sheets(4, rows, |u, v| drawn_in(v, round[u].1).extend(AFT + round[u].0), |_, _, v| Some(colour(v)));
    let front = |v: usize, step: usize| {
        let p = drawn_in(v, round[step].1);
        p.extend(FORE - round[step].0 * 1.3 + lean(SECTION[v].1) * step as f32 / 3.0)
    };
    s.sheets(4, rows, |u, v| front(v, 3 - u), |_, _, v| Some(colour(v)));
    const ACROSS: usize = 9;
    let t = |u: usize| 1.0 - 2.0 * u as f32 / (ACROSS - 1) as f32;
    s.sheet(ACROSS, rows, |u, v| (drawn_in(v, 0.14) * Vec2::new(t(u), 1.0)).extend(BACK), |_, v| Some(colour(v)));
    s.sheet(ACROSS, rows, |u, v| front(v, 3) * Vec3::new(-t(u), 1.0, 1.0), |_, v| Some(colour(v)));

    // The screen: two panes with a post between, and a small one round each corner.
    let wall = |x: f32, y: f32| Vec3::new(x, y, FORE - 0.169 + lean(y) - 0.024);
    let mut half = Shape::default();
    window(&mut half, [wall(1.01, 1.76), wall(0.015, 1.76), wall(0.015, 2.6), wall(0.99, 2.6)], 0.045, 0.02, black());
    // A wiper on each, resting low.
    half.tube(black(), &[wall(0.5, 1.8) - Vec3::Z * 0.03, wall(0.86, 1.95) - Vec3::Z * 0.03], &[0.009], 4);
    s.add_both(&half);

    // Signs over the screen and the back door, with the red and amber lamps that stop traffic.
    let lens = |s: &mut Shape, at: Vec3, way: f32, skin: Skin| {
        s.slab(black(), at, Vec3::new(0.108, 0.11, 0.012), 0.01);
        lamp(s, at + Vec3::Z * way * 0.012, Vec3::Z * way, 0.09, black(), skin);
    };
    for (z, way) in [(FORE - 0.175, -1.0), (BACK + 0.008, 1.0)] {
        for side in [1.0, -1.0] {
            lens(s, Vec3::new(0.93 * side, 2.76, z), way, lamp_red());
            lens(s, Vec3::new(0.72 * side, 2.78, z), way, lamp_amber());
        }
        paint(s, black_paint(), "SCHOOL BUS", 0.115, 0.19, |p| Vec3::new(-p.x * -way, 2.8 + p.y, z + way * 0.006));
    }

    // The back door, its two windows, and one either side.
    let z = BACK;
    let mut edge = |x0: f32, x1: f32, y0: f32, y1: f32| s.block(black(), Vec3::new((x0 + x1) * 0.5, (y0 + y1) * 0.5, z), Vec3::new((x1 - x0) * 0.5, (y1 - y0) * 0.5, 0.008));
    let (w, foot, head) = (0.47, 0.9, 2.5);
    edge(-w, -w + 0.025, foot, head);
    edge(w - 0.025, w, foot, head);
    edge(-w, w, head - 0.025, head);
    edge(-w, w, foot, foot + 0.025);
    let pane = |s: &mut Shape, x0: f32, x1: f32, y0: f32, y1: f32| {
        let p = |x: f32, y: f32| Vec3::new(x, y, z + 0.018);
        window(s, [p(x0, y0), p(x1, y0), p(x1, y1), p(x0, y1)], 0.035, 0.015, black());
    };
    pane(s, -0.38, 0.38, 1.75, 2.42);
    pane(s, -0.38, 0.38, 1.02, 1.42);
    pane(s, 0.55, 1.0, 1.75, 2.4);
    pane(s, -1.0, -0.55, 1.75, 2.4);
    s.slab(steel(), Vec3::new(0.33, 1.58, z + 0.03), Vec3::new(0.09, 0.018, 0.02), 0.008);
    for y in [1.1, 1.7, 2.3] {
        s.slab(black(), Vec3::new(-w - 0.02, y, z + 0.01), Vec3::new(0.05, 0.03, 0.016), 0.008);
    }
    // Round lamps, a large one over a small on each side, and an oblong of red glass.
    for side in [1.0, -1.0] {
        lamp(s, Vec3::new(0.93 * side, 1.2, z + 0.01), Vec3::Z, 0.1, black(), lamp_red());
        lamp(s, Vec3::new(0.93 * side, 0.96, z + 0.01), Vec3::Z, 0.085, black(), lamp_amber());
        lamp(s, Vec3::new(0.7 * side, 1.2, z + 0.01), Vec3::Z, 0.085, black(), lamp_red());
        lamp(s, Vec3::new(0.7 * side, 0.96, z + 0.01), Vec3::Z, 0.075, black(), lamp_white());
        lamp(s, Vec3::new(1.0 * side, 2.98 - 0.35, z + 0.01), Vec3::Z, 0.03, black(), lamp_red());
    }
    // The back bumper, turned round the corners.
    s.slab(black(), Vec3::new(0.0, 0.66, 5.64), Vec3::new(1.2, 0.13, 0.05), 0.025);
    for side in [1.0, -1.0] {
        s.slab(black(), Vec3::new(1.185 * side, 0.66, 5.44), Vec3::new(0.035, 0.13, 0.22), 0.025);
    }
}

/// The bonnet: wings over the front wheels, sides that step in above them, and a grille.
fn nose(s: &mut Shape, arch: Arch) {
    const TIP: f32 = -4.72;
    const ROUND: f32 = 0.32;
    let floor = arch.floor;
    let along = stations(&[TIP, TIP + 0.02, TIP + 0.06, TIP + 0.12, -2.95, -2.6], &[arch], 0.3);
    let rows: [(f32, f32); 15] = [
        (1.15, floor), (1.165, 0.8), (1.165, 0.98), (1.16, 1.12), (1.135, 1.22), (1.07, 1.29), (0.98, 1.325), (0.925, 1.345), (0.905, 1.42),
        (0.885, -0.12), (0.85, -0.045), (0.76, 0.0), (0.5, 0.025), (0.25, 0.035), (0.0, 0.04),
    ];
    let at = |z: f32, v: usize| {
        let (x, y) = rows[v];
        let end = ((z - TIP) / ROUND).clamp(0.0, 1.0);
        let full = (1.0 - (1.0 - end) * (1.0 - end)).sqrt();
        // The bonnet falls towards the front, and its lip and the wings' round off.
        let top = 1.71 + (z + 2.6) * 0.085;
        let y = if v >= 9 { top + y - 0.12 * (1.0 - full) } else if v >= 4 { y - 0.1 * (1.0 - full) * ((v - 3) as f32 / 4.0).min(1.0) } else { y.max(sill(&[arch], floor, z)) };
        // The upper parts stand a little back from the lower.
        let back = 0.16 * ((y - 0.8) / 0.8).clamp(0.0, 1.0) * (1.0 - ((z - TIP) / 1.2).clamp(0.0, 1.0));
        Vec3::new(x * (0.86 + 0.14 * full), y, z + back)
    };
    s.sheets(along.len(), rows.len(), |u, v| at(along[u], v), |_, _, _| Some(yellow()));
    const ACROSS: usize = 9;
    s.sheet(ACROSS, rows.len(), |u, v| at(TIP, v) * Vec3::new(2.0 * u as f32 / (ACROSS - 1) as f32 - 1.0, 1.0, 1.0), |_, _| Some(yellow()));

    let face = |y: f32| TIP + 0.16 * ((y - 0.8) / 0.8).clamp(0.0, 1.0);
    // The grille: a dark hollow behind bars, in a frame.
    let p = |x: f32, y: f32, out: f32| Vec3::new(x, y, face(y) - out);
    let corners = [p(0.47, 0.88, 0.02), p(-0.47, 0.88, 0.02), p(-0.42, 1.42, 0.02), p(0.42, 1.42, 0.02)];
    s.quad(shadow(), corners.map(|c| c + Vec3::Z * 0.012));
    grille::fins(s, |x, t, d| p(x * (0.44 - 0.046 * t), 0.9 + 0.50 * t, 0.009 + d), 8, 1);
    for i in 0..4 {
        s.tube(black(), &[corners[i], corners[(i + 1) % 4]], &[0.024], 5);
    }
    for i in 0..6 {
        let y = 0.95 + i as f32 * 0.08;
        s.slab(steel(), p(0.0, y, 0.022), Vec3::new(0.445 - 0.05 * (y - 0.88) / 0.54, 0.013, 0.012), 0.006);
    }
    paint(s, black_paint(), "42", 0.13, 0.17, |q| p(-q.x, 1.505 + q.y, 0.004));
    for side in [1.0, -1.0] {
        s.slab(black(), p(0.74 * side, 1.02, 0.0), Vec3::new(0.17, 0.14, 0.02), 0.012);
        lamp(s, p(0.74 * side, 1.02, 0.02), Vec3::NEG_Z, 0.12, steel(), lamp_white());
        s.slab(lamp_amber(), p(0.74 * side, 1.235, 0.0), Vec3::new(0.12, 0.032, 0.02), 0.01);
        // Slots that let the engine's heat out, and the catch that holds the bonnet down.
        for i in 0..5 {
            s.block(shadow(), Vec3::new(0.897 * side, 1.5, -3.95 + i as f32 * 0.09), Vec3::new(0.006, 0.07, 0.022));
        }
        s.slab(black(), Vec3::new(0.91 * side, 1.44, -3.1), Vec3::new(0.012, 0.05, 0.02), 0.006);
    }
    // The line down the middle and across, where the bonnet opens.
    s.tube(black_paint(), &[at(-2.72, 9) * Vec3::new(1.004, 1.0, 1.0), at(-2.72, 11) + Vec3::Y * 0.001, at(-2.72, 14) + Vec3::Y * 0.001, at(-2.72, 11) * Vec3::new(-1.0, 1.0, 1.0) + Vec3::Y * 0.001, at(-2.72, 9) * Vec3::new(-1.004, 1.0, 1.0)], &[0.006], 4);
    s.slab(black(), Vec3::new(0.0, 0.67, -4.82), Vec3::new(1.17, 0.15, 0.06), 0.03);
    let mut sides = Shape::default();
    arch.well(&mut sides, 1.155, 0.5, 0.045, 0.02, rubber());
    sides.slab(black(), Vec3::new(1.135, 0.67, -4.64), Vec3::new(0.035, 0.15, 0.17), 0.025);
    // The step up beside the engine, and the panel joining the wing to the body.
    sides.slab(black(), Vec3::new(1.1, 0.6, -2.82), Vec3::new(0.09, 0.03, 0.2), 0.015);
    s.add_both(&sides);
}

fn fittings(s: &mut Shape) {
    // Hatches in the roof, two of them.
    for z in [-0.4, 3.3] {
        s.slab(white(), Vec3::new(0.0, roof(0.3) + 0.03, z), Vec3::new(0.34, 0.045, 0.34), 0.03);
        s.slab(black(), Vec3::new(0.0, roof(0.3) + 0.005, z), Vec3::new(0.38, 0.03, 0.38), 0.01);
    }
    // The strobe that is seen over fog.
    s.with(Mat4::from_translation(Vec3::new(0.0, 3.1, 4.7)) * Mat4::from_rotation_z(TAU / 4.0), |s| {
        s.turned(&[(0.12, 0.0, lamp_white()), (0.11, 0.04, lamp_white()), (0.03, 0.055, black()), (0.0, 0.08, black())], 10);
    });
    // Seams over the roof, where one hoop's panels lap the next.
    for i in 0..=5 {
        let z = WINDOWS + i as f32 * 2.0 * PITCH;
        let xs = [1.17, 1.13, 1.03, 0.84, 0.57, 0.28, 0.0];
        for side in [1.0f32, -1.0] {
            for pair in xs.windows(2) {
                let p = |x: f32, dz: f32| Vec3::new(x, if x > 1.16 { 2.56 } else { roof(x) }, z + dz) + Vec3::new(x * 0.004, 0.004, 0.0);
                let seam = Skin(PAINT, hex(0xb9b19c));
                let mut one = Shape::default();
                one.quad(seam, [p(pair[0], 0.012), p(pair[0], -0.012), p(pair[1], -0.012), p(pair[1], 0.012)]);
                s.add(&one, Mat4::from_scale(Vec3::new(side, 1.0, 1.0)));
            }
        }
    }
    // Mirrors: a flat one out from the screen on two arms, and a bowl over each wing.
    let mut side = Shape::default();
    for y in [2.35, 1.95] {
        side.tube(black(), &[Vec3::new(1.1, y, -2.62), Vec3::new(1.42, y - 0.03, -2.86)], &[0.014], 5);
    }
    side.slab(black(), Vec3::new(1.45, 2.13, -2.87), Vec3::new(0.1, 0.24, 0.035), 0.02);
    side.quad(steel(), [Vec3::new(1.37, 1.92, -2.832), Vec3::new(1.53, 1.92, -2.832), Vec3::new(1.53, 2.34, -2.832), Vec3::new(1.37, 2.34, -2.832)]);
    side.tube(black(), &[Vec3::new(1.05, 1.27, -4.3), Vec3::new(1.12, 1.62, -4.55), Vec3::new(1.1, 1.78, -4.62)], &[0.014], 5);
    side.tube(black(), &[Vec3::new(0.86, 1.5, -4.3), Vec3::new(1.1, 1.74, -4.6)], &[0.012], 4);
    side.egg(black(), Vec3::new(1.1, 1.83, -4.62), Vec3::new(0.1, 0.15, 0.08), 10, 6);
    // Small lamps along the edge of the roof.
    for z in [-2.45, 5.38] {
        side.slab(if z < 0.0 { lamp_amber() } else { lamp_red() }, Vec3::new(1.15, 2.68, z), Vec3::new(0.02, 0.02, 0.05), 0.008);
    }
    s.add_both(&side);
    // The arm that swings out to stop traffic, folded against the left side.
    let mid = Vec3::new(-1.245, 1.42, -2.12);
    for (r, out, skin) in [(0.215, 0.0, Skin(PAINT, hex(0xe8e6e0))), (0.19, 0.004, Skin(PAINT, hex(0xb3131a)))] {
        let ring: Vec<Vec3> = (0..8).map(|i| {
            let (sin, cos) = ((i as f32 + 0.5) * TAU / 8.0).sin_cos();
            mid + Vec3::new(-out, sin * r, cos * r)
        }).collect();
        s.facing(skin, &ring, Vec3::ZERO.with_y(1.42));
    }
    s.slab(black(), mid + Vec3::X * 0.025, Vec3::new(0.015, 0.12, 0.17), 0.01);
    paint(s, Skin(PAINT, hex(0xf0eee8)), "STOP", 0.11, 0.17, |p| mid + Vec3::new(-0.008, p.y, p.x));
}

/// What shows when it lies on its side: the frame, axles, shaft, tank and pipe.
fn chassis(s: &mut Shape) {
    let deck = under();
    let floor = |s: &mut Shape, x0: f32, x1: f32, z0: f32, z1: f32| {
        let p = |x: f32, z: f32| Vec3::new(x, 0.66, z);
        s.quad(deck, [p(x0, z0), p(x1, z0), p(x1, z1), p(x0, z1)]);
    };
    floor(s, -0.6, 0.6, -4.7, BACK);
    for (z0, z1) in [(-4.7, -4.32), (-3.08, 1.89), (3.11, BACK)] {
        floor(s, 0.6, 1.18, z0, z1);
        floor(s, -1.18, -0.6, z0, z1);
    }
    let frame = Skin(TRIM, hex(0x1d1b19));
    for side in [1.0, -1.0] {
        s.block(frame, Vec3::new(0.43 * side, 0.6, 0.4), Vec3::new(0.04, 0.09, 5.05));
        // Leaf springs.
        for z in [BUS.axles[0].z, BUS.axles[1].z] {
            s.tube(frame, &[Vec3::new(0.52 * side, 0.6, z - 0.6), Vec3::new(0.52 * side, 0.46, z), Vec3::new(0.52 * side, 0.6, z + 0.6)], &[0.04], 4);
        }
    }
    for i in 0..7 {
        s.block(frame, Vec3::new(0.0, 0.61, -4.0 + i as f32 * 1.5), Vec3::new(0.4, 0.05, 0.04));
    }
    for (z, x) in [(BUS.axles[0].z, 0.86), (BUS.axles[1].z, 0.66)] {
        s.tube(frame, &[Vec3::new(-x, 0.5, z), Vec3::new(x, 0.5, z)], &[0.06], 6);
    }
    s.egg(frame, Vec3::new(0.0, 0.5, 2.5), Vec3::new(0.2, 0.17, 0.24), 8, 5);
    s.tube(steel(), &[Vec3::new(0.0, 0.62, -2.6), Vec3::new(0.0, 0.52, 2.3)], &[0.045], 6);
    s.slab(frame, Vec3::new(0.0, 0.58, -3.2), Vec3::new(0.3, 0.12, 0.7), 0.06);
    // The tank on the right, the batteries on the left, and the pipe to the back.
    s.slab(Skin(TRIM, hex(0x3d3b38)), Vec3::new(0.86, 0.62, 0.9), Vec3::new(0.27, 0.14, 0.6), 0.05);
    s.slab(frame, Vec3::new(-0.9, 0.62, -0.6), Vec3::new(0.24, 0.12, 0.35), 0.03);
    s.tube(Skin(TRIM, hex(0x5b4a3c)), &[Vec3::new(-0.6, 0.56, -2.4), Vec3::new(-0.6, 0.55, 1.4), Vec3::new(-0.6, 0.55, 3.2), Vec3::new(-0.78, 0.5, 4.0), Vec3::new(-0.78, 0.5, 5.6)], &[0.045], 7);
}

fn words(s: &mut Shape) {
    let ink = black_paint();
    for side in [1.0f32, -1.0] {
        let on = |y: f32, z: f32| move |p: Vec2| Vec3::new(1.208 * side, y + p.y, z - p.x * side);
        paint(s, ink, "HARROW COUNTY SCHOOLS", 0.235, 0.2, on(1.43, 1.55));
        paint(s, ink, "42", 0.235, 0.2, on(1.43, 4.95));
        // The same number big enough to read across a field, over the door side's first windows.
        paint(s, ink, "42", 0.2, 0.17, |p: Vec2| Vec3::new((1.18 - (p.y + 0.14) * 0.16) * side, 2.66 + p.y, -1.5 - p.x * side));
    }
    paint(s, ink, "42", 0.16, 0.17, |p| Vec3::new(0.74 + p.x, 1.53 + p.y, BACK + 0.004));
    // On the roof, to be read from the air by whoever comes up behind.
    paint(s, ink, "42", 1.0, 0.17, |p| Vec3::new(p.x, roof(p.x) + 0.022, 1.45 - p.y * 1.7));
}
