//! The county police's cars: the tall patrol car and the pickup with the ram bar.

use mira::prelude::*;

use super::common::*;
use super::letters::paint;
use super::shape::{hex, Shape, Skin};
use super::{Beacon, Car};
use crate::specs::{Spec, CRUISER, PICKUP};

fn navy() -> Skin {
    Skin(PAINT, hex(0x131b2e))
}
fn pale() -> Skin {
    Skin(PAINT, hex(0xd9d8cf))
}

/// The lower body of a car, from its sills to its waist and over its bonnet.
struct Lines {
    spec: Spec,
    arch: f32,
    floor: f32,
    half: f32,
    /// How high the bonnet's front edge is, the foot of the screen, and the back.
    waist: [f32; 3],
    /// Where the screen's foot is.
    cowl: f32,
    /// Where a pickup's bed begins, and its floor.
    bed: Option<(f32, f32)>,
}

/// The rows of a body's side: how far out as a part of its half width, and how high as a part
/// of the way from sill to waist. The last few go over the top.
const ROWS: [(f32, f32); 13] = [
    (0.94, 0.0), (0.975, 0.08), (0.992, 0.3), (1.0, 0.48), (1.0, 0.64), (0.998, 0.80), (0.985, 0.9), (0.965, 0.955), (0.925, 0.99),
    (0.86, 1.005), (0.6, 1.02), (0.3, 1.035), (0.0, 1.04),
];
/// The rows between which the pale stripe runs, and those of the lamps at the corners.
const STRIPE: std::ops::Range<usize> = 4..6;

impl Lines {
    fn arches(&self) -> [Arch; 2] {
        self.spec.axles.map(|a| Arch { z: a.z, hub: self.spec.wheel_radius, r: self.arch, floor: self.floor })
    }

    fn waist(&self, z: f32) -> f32 {
        let [tip, cowl, back] = self.waist;
        let t = ((z - self.spec.front) / (self.cowl - self.spec.front)).clamp(0.0, 1.0);
        let u = ((z - self.cowl) / (self.spec.back - self.cowl)).clamp(0.0, 1.0);
        // The bonnet is arched along its length, and drops to its front edge.
        if z < self.cowl { tip + (cowl - tip) * (1.0 - (1.0 - t).powf(2.2)) } else { cowl + (back - cowl) * u }
    }

    fn at(&self, z: f32, v: usize) -> Vec3 {
        let (out, up) = ROWS[v];
        let (tip, tail) = (self.spec.front + 0.06, self.spec.back - 0.06);
        // Rounded off at the corners, more at the front than at the back.
        let round = |from: f32, over: f32, by: f32| {
            let t = 1.0 - (from / over).clamp(0.0, 1.0);
            1.0 - by * (1.0 - (1.0 - t * t).sqrt())
        };
        let wide = round(z - tip, 0.5, 0.2) * round(tail - z, 0.28, 0.1);
        let waist = self.waist(z);
        let y = self.floor + (waist - self.floor) * up;
        let y = if v < 8 { y.max(sill(&self.arches(), self.floor, z)) } else { y };
        // The nose leans back above the bumper and tucks under below it.
        let lean = |y: f32| 0.17 * ((y - 0.62) / 0.4).clamp(0.0, 1.0).powi(2) + 0.1 * ((0.42 - y) / 0.2).clamp(0.0, 1.0);
        let near = |d: f32, over: f32| (1.0 - d / over).clamp(0.0, 1.0);
        let shift = lean(y) * near(z - tip, 0.9) - 0.05 * near(tail - z, 0.5) * ((0.42 - y) / 0.2).clamp(0.0, 1.0);
        let mut p = Vec3::new(out * self.half * wide, y, z + shift);
        if let Some((_, deck)) = self.bed.filter(|b| z > b.0) {
            // Over the rail and down into the bed.
            match v {
                9 => p = Vec3::new(self.half * 0.86, y, z),
                10 => p = Vec3::new(self.half * 0.855, deck, z),
                11 | 12 => (p.x, p.y) = (self.half * 0.855 * (12 - v) as f32 * 0.5, deck),
                _ => {}
            }
        }
        p
    }

    /// Lays down the body. `skin` is given the side, the station's place and the row.
    fn body(&self, s: &mut Shape, skin: impl Fn(f32, f32, usize) -> Option<Skin>) {
        let (tip, tail) = (self.spec.front + 0.06, self.spec.back - 0.06);
        let mut fixed = vec![tip, tip + 0.03, tip + 0.1, tip + 0.22, self.cowl, tail - 0.12, tail - 0.03, tail];
        if let Some((start, _)) = self.bed {
            fixed.extend([start, start + 0.001]);
        }
        let along = stations(&fixed, &self.arches(), 0.3);
        s.sheets(along.len(), ROWS.len(), |u, v| self.at(along[u], v), |side, u, v| skin(side, (along[u] + along[u + 1]) * 0.5, v));
        // The flat of the nose and tail.
        const ACROSS: usize = 9;
        let t = |u: usize| 1.0 - 2.0 * u as f32 / (ACROSS - 1) as f32;
        s.sheet(ACROSS, ROWS.len(), |u, v| self.at(tip, v) * Vec3::new(-t(u), 1.0, 1.0), |_, _| Some(navy()));
        let rows = if self.bed.is_some() { 10 } else { ROWS.len() };
        s.sheet(ACROSS, rows, |u, v| self.at(tail, v) * Vec3::new(t(u), 1.0, 1.0), |_, _| Some(navy()));
        let mut side = Shape::default();
        for arch in self.arches() {
            arch.well(&mut side, self.half * 0.985, self.half * 0.985 - 0.42, 0.045, 0.012, rubber());
        }
        // The black strip along the sill.
        let [front, back] = self.arches();
        let (z0, z1) = (front.z + self.arch + 0.02, back.z - self.arch - 0.02);
        side.slab(rubber(), Vec3::new(self.half * 0.955, self.floor + 0.03, (z0 + z1) * 0.5), Vec3::new(0.035, 0.045, (z1 - z0) * 0.5), 0.02);
        s.add_both(&side);
        self.below(s);
    }

    /// What shows when it is on its back.
    fn below(&self, s: &mut Shape) {
        let y = self.floor + 0.015;
        let (x, tip, tail) = (self.half * 0.55, self.spec.front + 0.12, self.spec.back - 0.1);
        let p = |x: f32, z: f32| Vec3::new(x, y, z);
        s.quad(under(), [p(-x, tip), p(x, tip), p(x, tail), p(-x, tail)]);
        let [a, b] = self.arches();
        for (z0, z1) in [(tip, a.z - a.r), (a.z + a.r, b.z - b.r), (b.z + b.r, tail)] {
            let wide = self.half * 0.93;
            for (x0, x1) in [(-wide, -x), (x, wide)] {
                s.quad(under(), [p(x0, z0), p(x1, z0), p(x1, z1), p(x0, z1)]);
            }
        }
        let dark = Skin(TRIM, hex(0x191817));
        for axle in self.spec.axles {
            s.tube(dark, &[Vec3::new(-axle.half_track + 0.1, self.spec.wheel_radius, axle.z), Vec3::new(axle.half_track - 0.1, self.spec.wheel_radius, axle.z)], &[0.045], 5);
        }
        s.slab(dark, Vec3::new(0.0, y, a.z + 0.1), Vec3::new(0.3, 0.06, 0.5), 0.03);
        s.tube(Skin(TRIM, hex(0x5a5048)), &[Vec3::new(0.25, y - 0.02, a.z + 0.4), Vec3::new(0.25, y - 0.02, b.z - 0.5), Vec3::new(0.55, y, tail)], &[0.04], 6);
        s.slab(Skin(TRIM, hex(0x3d3935)), Vec3::new(0.5, y + 0.01, tail - 0.4), Vec3::new(0.2, 0.06, 0.26), 0.03);
    }

    /// A thin dark line up the side at `z`, between two of the rows: the gap round a door.
    fn gap(&self, s: &mut Shape, z0: f32, z1: f32, rows: std::ops::Range<usize>) {
        let mut one = Shape::default();
        let gap = Skin(PAINT, hex(0x06080c));
        let top = rows.end - rows.start;
        let z = |v: usize| z0 + (z1 - z0) * v as f32 / top as f32;
        let out = Vec3::new(0.003, 0.0, 0.0);
        for v in 0..top {
            let p = |v: usize, d: f32| self.at(z(v) + d, v + rows.start) + out;
            one.quad(gap, [p(v, 0.007), p(v, -0.007), p(v + 1, -0.007), p(v + 1, 0.007)]);
        }
        s.add_both(&one);
    }

    fn handle(&self, s: &mut Shape, z: f32) {
        for side in [1.0, -1.0] {
            let p = self.at(z, 7);
            s.slab(black(), Vec3::new((p.x + 0.012) * side, p.y - 0.022, z), Vec3::new(0.016, 0.014, 0.085), 0.008);
        }
    }

    /// The force's words along the stripe, and its plain mark on the front doors.
    fn words(&self, s: &mut Shape, z: f32, mark: f32, number: &str) {
        let (lo, hi) = (self.at(z, STRIPE.start).y, self.at(z, STRIPE.end).y);
        let tall = (hi - lo) * 0.62;
        for side in [1.0f32, -1.0] {
            let on = |z: f32, y: f32| move |p: Vec2| Vec3::new((self.half + 0.004) * side, y + p.y, z - p.x * side);
            paint(s, navy(), "HARROW COUNTY POLICE", tall, 0.17, on(z, (lo + hi) * 0.5));
            paint(s, pale(), number, 0.13, 0.17, |p: Vec2| {
                let z = self.spec.front + 0.95 - p.x * side;
                Vec3::new((self.half + 0.004) * side, 0.0, z) + Vec3::Y * (self.at(z, 7).y - 0.075 + p.y * 0.6) - Vec3::X * side * 0.012
            });
            // The mark: a ring, and in it three furrows meeting.
            let y = lo - 0.17;
            let disc = |r: f32, out: f32| -> Vec<Vec3> {
                (0..16).map(|i| {
                    let (sin, cos) = (std::f32::consts::TAU * i as f32 / 16.0).sin_cos();
                    Vec3::new((self.half * 0.996 + out) * side, y + r * sin, mark + r * cos)
                }).collect()
            };
            let inside = Vec3::new(0.0, y, mark);
            s.facing(pale(), &disc(0.125, 0.004), inside);
            s.facing(navy(), &disc(0.105, 0.007), inside);
            for i in -1..=1 {
                let lean = i as f32;
                let p = |x: f32, up: f32| Vec3::new((self.half * 0.996 + 0.01) * side, y + up, mark + x);
                s.facing(pale(), &[p(lean * 0.012 - 0.008, 0.07), p(lean * 0.012 + 0.008, 0.07), p(lean * 0.06 + 0.014, -0.07), p(lean * 0.06 - 0.014, -0.07)], inside);
            }
        }
    }
}

/// A bar of lamps across the roof, and where its flashing ones are.
fn light_bar(s: &mut Shape, y: f32, z: f32, half: f32) -> Vec<Beacon> {
    s.slab(black(), Vec3::new(0.0, y + 0.02, z), Vec3::new(half, 0.03, 0.13), 0.02);
    s.slab(Skin(TRIM, hex(0x3a3d42)), Vec3::new(0.0, y + 0.08, z), Vec3::new(0.1, 0.045, 0.115), 0.02);
    for side in [1.0, -1.0] {
        s.slab(black(), Vec3::new((half - 0.06) * side, y - 0.02, z), Vec3::new(0.03, 0.05, 0.07), 0.01);
        s.slab(lamp_white(), Vec3::new(0.14 * side, y + 0.08, z), Vec3::new(0.03, 0.035, 0.12), 0.012);
    }
    let lens = (half - 0.18) * 0.25;
    [(-1.0, true), (1.0, false)]
        .into_iter()
        .flat_map(|(side, red)| [1.0, 3.0].map(|k| Beacon { at: Vec3::new(side * (0.18 + lens * k), y + 0.085, z), half: Vec3::new(lens - 0.006, 0.05, 0.125), red }))
        .collect()
}

/// A mirror on the right door.
fn mirror(s: &mut Shape, at: Vec3, size: Vec3) {
    s.tube(black(), &[at - Vec3::new(size.x + 0.1, 0.05, 0.0), at - Vec3::Y * 0.03], &[0.025], 5);
    s.slab(black(), at, size, size.z * 0.5);
    let (z, x, y) = (at.z + size.z + 0.002, size.x * 0.82, size.y * 0.78);
    s.quad(steel(), [Vec3::new(at.x - x, at.y - y, z), Vec3::new(at.x + x, at.y - y, z), Vec3::new(at.x + x, at.y + y, z), Vec3::new(at.x - x, at.y + y, z)]);
}

fn number_plate(s: &mut Shape, y: f32, z: f32) {
    s.slab(Skin(PAINT, hex(0xd6d4c6)), Vec3::new(0.0, y, z), Vec3::new(0.155, 0.075, 0.008), 0.004);
    paint(s, navy(), "1704", 0.085, 0.17, |p| Vec3::new(p.x, y + p.y, z + 0.011));
}

pub fn cruiser() -> Car {
    let lines = Lines { spec: CRUISER, arch: 0.45, floor: 0.27, half: 0.975, waist: [0.93, 1.13, 1.17], cowl: -1.12, bed: None };
    let mut s = Shape::default();
    let (tip, tail) = (CRUISER.front + 0.06, CRUISER.back - 0.06);
    lines.body(&mut s, |_, z, v| {
        if v >= 9 && z > lines.cowl + 0.3 && z < tail - 0.4 {
            return None; // under the cab
        }
        Some(match v {
            0 | 1 => black(),
            // Lamps let into the corners.
            5 | 6 if z < tip + 0.3 => lamp_white(),
            4 if z < tip + 0.2 => black(),
            5..=7 if z > tail - 0.2 => lamp_red(),
            4 if z > tail - 0.2 => lamp_red(),
            v if STRIPE.contains(&v) && z > tip + 0.4 => pale(),
            _ => navy(),
        })
    });
    let waist = |z: f32| lines.waist(z);
    let levels = [
        Level { y: waist(-1.0) - 0.02, front: -1.2, back: 2.5, half: 0.9 },
        Level { y: waist(-1.0) + 0.045, front: -1.1, back: 2.47, half: 0.888 },
        Level { y: 1.59, front: -0.42, back: 2.2, half: 0.765 },
        Level { y: 1.665, front: -0.27, back: 2.17, half: 0.725 },
        Level { y: 1.715, front: -0.1, back: 2.05, half: 0.64 },
    ];
    use Stop::*;
    let stops = [Front(0.0), Front(0.32), Front(0.64), Front(0.93), After(0.05), After(0.12), At(-0.1), At(0.22), At(0.33), At(0.7), At(1.06), At(1.16), At(1.5), At(1.82), Before(0.05), Back(0.93), Back(0.5), Back(0.0)];
    cab(&mut s, &levels, &stops, 0.03, navy(), |_, u, v| {
        Some(match (v, u) {
            (0, _) => black(),
            (1, 3 | 4) => navy(),
            (1, 7 | 10) => black(),
            (1, 13 | 14) => navy(),
            (1, _) => glass(),
            _ => navy(),
        })
    });
    // Doors.
    lines.gap(&mut s, -0.98, -0.98, 1..9);
    lines.gap(&mut s, 0.27, 0.27, 1..9);
    lines.gap(&mut s, 1.02, 1.1, 5..9);
    for z in [0.12, 0.98] {
        lines.handle(&mut s, z);
    }
    face(&mut s, &lines);
    back(&mut s, &lines);
    push_bar(&mut s, tip, 0.94, 0.36);
    for side in [1.0, -1.0] {
        s.with(Mat4::from_scale(Vec3::new(side, 1.0, 1.0)), |s| mirror(s, Vec3::new(1.04, 1.2, -0.78), Vec3::new(0.1, 0.075, 0.05)));
    }
    // A lamp to point at things by the driver's pillar, two aerials, and rails along the roof.
    s.with(Mat4::from_translation(Vec3::new(-0.9, 1.28, -0.93)), |s| lamp(s, Vec3::ZERO, Vec3::NEG_Z, 0.07, black(), lamp_white()));
    for (x, z) in [(0.0, 1.75), (0.3, 1.5)] {
        s.tube(black(), &[Vec3::new(x, 1.72, z), Vec3::new(x, 1.98, z + 0.06)], &[0.012, 0.004], 4);
    }
    lines.words(&mut s, 0.02, -0.4, "17");
    let beacons = light_bar(&mut s, 1.775, 0.25, 0.62);
    paint(&mut s, pale(), "17", 0.72, 0.17, |p| Vec3::new(p.x, 1.747 - 0.03 * (p.x / 0.64).powi(2), 1.12 - p.y));
    Car {
        body: road_dust(&s, 0.24, 0.85, &CRUISER),
        wheel: wheel_pieces(&wheel_shape(CRUISER.wheel_radius, CRUISER.wheel_width, Hub::Patrol)),
        wheel_twin: None,
        beacons,
        lamps_front: [Vec3::new(0.74, 0.8, -2.36), Vec3::new(-0.74, 0.8, -2.36)],
        #[cfg(test)]
        lamps_rear: [Vec3::new(0.84, 0.95, 2.55), Vec3::new(-0.84, 0.95, 2.55)],
    }
}

/// The front: a grille between the lamps, and a lower mouth.
fn face(s: &mut Shape, l: &Lines) {
    let tip = l.spec.front + 0.06;
    let on = |x: f32, v: f32, out: f32| {
        let row = v as usize;
        let p = l.at(tip, row).lerp(l.at(tip, row + 1), v.fract());
        Vec3::new(x, p.y, p.z - out)
    };
    let panel = |s: &mut Shape, skin: Skin, x: f32, v0: f32, v1: f32, out: f32| {
        // In steps, to follow the nose.
        for k in 0..4 {
            let v = |k: usize| v0 + (v1 - v0) * k as f32 / 4.0;
            s.quad(skin, [on(x, v(k), out), on(-x, v(k), out), on(-x, v(k + 1), out), on(x, v(k + 1), out)]);
        }
    };
    // The gaps round the bonnet: back along each wing, and across above the lamps.
    let gap = Skin(PAINT, hex(0x05070a));
    let mut one = Shape::default();
    let rail = |z: f32, d: f32| l.at(z, 9).lerp(l.at(z, 10), 0.35) + Vec3::new(d, 0.004, 0.0);
    let step = (l.cowl - 0.02 - tip) / 8.0;
    for i in 0..8 {
        let (z0, z1) = (tip + step * i as f32, tip + step * (i + 1) as f32);
        one.quad(gap, [rail(z0, 0.009), rail(z0, -0.009), rail(z1, -0.009), rail(z1, 0.009)]);
    }
    s.add_both(&one);
    panel(s, gap, 0.72, 6.95, 7.2, 0.004);
    s.slab(steel(), on(0.0, 6.35, 0.008), Vec3::new(0.54, 0.014, 0.012), 0.006);
    panel(s, shadow(), 0.52, 3.6, 6.2, 0.006);
    grille::fins(s, |x, t, d| on(x * 0.52, 3.6 + 2.6 * t, 0.007 + d), 7, 4);
    for i in 0..4 {
        let v = 4.0 + i as f32 * 0.6;
        s.slab(Skin(TRIM, hex(0x3b3e42)), on(0.0, v, 0.012), Vec3::new(0.5, 0.012, 0.012), 0.006);
    }
    panel(s, shadow(), 0.6, 1.3, 2.4, 0.006);
    for side in [1.0, -1.0] {
        lamp(s, on(0.68 * side, 1.9, 0.0) + Vec3::Z * 0.02, Vec3::NEG_Z, 0.05, black(), lamp_white());
    }
}

fn back(s: &mut Shape, l: &Lines) {
    let tail = l.spec.back - 0.06;
    let y = |v: usize| l.at(tail, v).y;
    // The bumper, the line of the hatch above it, and the plate's hollow.
    s.slab(black(), Vec3::new(0.0, (y(1) + y(2)) * 0.5 + 0.04, tail + 0.02), Vec3::new(l.half * 0.86, 0.1, 0.04), 0.025);
    s.block(Skin(PAINT, hex(0x06080c)), Vec3::new(0.0, y(3) - 0.02, tail), Vec3::new(l.half * 0.8, 0.007, 0.004));
    s.slab(black(), Vec3::new(0.0, y(3) + 0.09, tail + 0.002), Vec3::new(0.2, 0.1, 0.012), 0.008);
    number_plate(s, y(3) + 0.09, tail + 0.018);
    let top = (y(5) + y(7)) * 0.5;
    let mid = if l.bed.is_some() { (y(5) + y(6)) * 0.5 } else { top };
    paint(s, pale(), "POLICE", (y(7) - y(5)) * 0.72, 0.17, |p| Vec3::new(p.x, mid + p.y, tail + 0.005));
}

/// Bars to push with, bolted ahead of the bumper.
fn push_bar(s: &mut Shape, tip: f32, top: f32, foot: f32) {
    let z = tip - 0.1;
    for side in [1.0, -1.0] {
        s.slab(black(), Vec3::new(0.3 * side, (top + foot) * 0.5, z), Vec3::new(0.028, (top - foot) * 0.5, 0.05), 0.012);
        s.block(black(), Vec3::new(0.3 * side, foot + 0.12, z + 0.08), Vec3::new(0.022, 0.05, 0.08));
        s.tube(black(), &[Vec3::new(0.3 * side, top - 0.06, z), Vec3::new(0.62 * side, top - 0.12, z + 0.02), Vec3::new(0.72 * side, foot + 0.18, z + 0.08), Vec3::new(0.3 * side, foot + 0.1, z)], &[0.024], 6);
    }
    for t in [0.12, 0.5, 0.9] {
        s.slab(black(), Vec3::new(0.0, foot + (top - foot) * t, z), Vec3::new(0.3, 0.035, 0.03), 0.012);
    }
    s.slab(rubber(), Vec3::new(0.0, foot + (top - foot) * 0.5, z - 0.035), Vec3::new(0.34, 0.03, 0.015), 0.01);
}

pub fn pickup() -> Car {
    const BED: f32 = 0.98;
    let lines = Lines { spec: PICKUP, arch: 0.51, floor: 0.4, half: 1.0, waist: [1.08, 1.25, 1.25], cowl: -1.3, bed: Some((BED, 0.8)) };
    let mut s = Shape::default();
    let (tip, tail) = (PICKUP.front + 0.06, PICKUP.back - 0.06);
    lines.body(&mut s, |_, z, v| {
        if v >= 9 && z > lines.cowl + 0.3 && z < BED - 0.31 {
            return None;
        }
        if v >= 9 && z > BED {
            return Some(rubber()); // the lining of the bed
        }
        Some(match v {
            0 | 1 => black(),
            4..=6 if z < tip + 0.24 => if v == 4 { lamp_amber() } else { lamp_white() },
            4..=6 if z > tail - 0.14 => lamp_red(),
            v if STRIPE.contains(&v) && z > tip + 0.4 => pale(),
            _ => navy(),
        })
    });
    let levels = [
        Level { y: 1.225, front: -1.42, back: 0.94, half: 0.925 },
        Level { y: 1.29, front: -1.3, back: 0.93, half: 0.91 },
        Level { y: 1.74, front: -0.68, back: 0.8, half: 0.79 },
        Level { y: 1.81, front: -0.54, back: 0.76, half: 0.75 },
        Level { y: 1.855, front: -0.38, back: 0.68, half: 0.67 },
    ];
    use Stop::*;
    let stops = [Front(0.0), Front(0.32), Front(0.64), Front(0.93), After(0.05), After(0.12), At(-0.35), At(-0.12), At(-0.02), At(0.3), Before(0.12), Before(0.05), Back(0.93), Back(0.5), Back(0.0)];
    cab(&mut s, &levels, &stops, 0.03, navy(), |_, u, v| {
        Some(match (v, u) {
            (0, 0..=11) => black(),
            (1, 3 | 4) => navy(),
            (1, 7) => black(),
            (1, 10..=12) => navy(),
            (1, _) => glass(),
            _ => navy(),
        })
    });
    lines.gap(&mut s, -1.16, -1.16, 1..9);
    lines.gap(&mut s, -0.07, -0.07, 1..9);
    lines.gap(&mut s, 0.8, 0.8, 1..9);
    lines.gap(&mut s, BED, BED, 1..9);
    for z in [-0.22, 0.64] {
        lines.handle(&mut s, z);
    }
    face(&mut s, &lines);
    back(&mut s, &lines);
    // The back wall of the cab below its window, the tailgate, and the bed's front.
    let top = lines.waist(tail);
    s.block(navy(), Vec3::new(0.0, 1.06, BED - 0.02), Vec3::new(0.88, 0.2, 0.02));
    s.slab(navy(), Vec3::new(0.0, (top + 0.8) * 0.5 - 0.004, tail - 0.045), Vec3::new(0.855, (top - 0.8) * 0.5, 0.04), 0.01);
    // A rack behind the cab, a chest under it, a spare wheel lying in the bed and a wide step.
    let rack = BED + 0.08;
    s.tube(black(), &[Vec3::new(0.9, 1.24, rack), Vec3::new(0.76, 1.82, rack), Vec3::new(0.0, 1.85, rack), Vec3::new(-0.76, 1.82, rack), Vec3::new(-0.9, 1.24, rack)], &[0.032], 6);
    s.tube(black(), &[Vec3::new(0.8, 1.5, rack), Vec3::new(-0.8, 1.5, rack)], &[0.022], 5);
    for x in [-0.4, 0.0, 0.4] {
        s.tube(black(), &[Vec3::new(x, 1.24, rack), Vec3::new(x, 1.83, rack)], &[0.018], 5);
    }
    s.slab(Skin(TRIM, hex(0x4a4d50)), Vec3::new(0.0, 1.06, BED + 0.36), Vec3::new(0.82, 0.25, 0.24), 0.02);
    let spare = wheel_shape(PICKUP.wheel_radius * 0.95, 0.25, Hub::Patrol);
    let mut turned = Shape::default();
    turned.add(&spare, Mat4::from_translation(Vec3::new(0.0, 0.94, 2.1)) * Mat4::from_rotation_z(std::f32::consts::FRAC_PI_2));
    turned.recolour(|_, Skin(_, c)| Skin(TRIM, c));
    s.add(&turned, Mat4::IDENTITY);
    s.slab(black(), Vec3::new(0.0, 0.56, tail + 0.05), Vec3::new(0.93, 0.085, 0.07), 0.025);
    let mut side = Shape::default();
    side.tube(black(), &[Vec3::new(0.86, 0.42, -1.15), Vec3::new(1.0, 0.38, -1.0), Vec3::new(1.0, 0.38, 0.75), Vec3::new(0.86, 0.42, 0.9)], &[0.045], 6);
    for arch in lines.arches() {
        // Wider lips than the car's, over wider tyres.
        arch.well(&mut side, 0.99, 0.6, 0.075, 0.025, rubber());
    }
    mirror(&mut side, Vec3::new(1.1, 1.38, -0.98), Vec3::new(0.1, 0.12, 0.05));
    s.add_both(&side);
    ram_bar(&mut s, tip);
    lines.words(&mut s, 0.1, -0.62, "9");
    let beacons = light_bar(&mut s, 1.915, -0.02, 0.66);
    paint(&mut s, pale(), "9", 0.62, 0.17, |p| Vec3::new(p.x, 1.888 - 0.03 * (p.x / 0.64).powi(2), 0.43 - p.y));
    Car {
        body: road_dust(&s, 0.26, 1.0, &PICKUP),
        wheel: wheel_pieces(&wheel_shape(PICKUP.wheel_radius, PICKUP.wheel_width, Hub::Patrol)),
        wheel_twin: None,
        beacons,
        lamps_front: [Vec3::new(0.78, 0.92, -2.8), Vec3::new(-0.78, 0.92, -2.8)],
        #[cfg(test)]
        lamps_rear: [Vec3::new(0.9, 0.95, 2.96), Vec3::new(-0.9, 0.95, 2.96)],
    }
}

/// A beam on brackets the width of the truck, with hoops over the lamps: made to hit things.
fn ram_bar(s: &mut Shape, tip: f32) {
    let z = tip - 0.16;
    let iron = Skin(TRIM, hex(0x26282b));
    s.slab(iron, Vec3::new(0.0, 0.6, z), Vec3::new(0.97, 0.13, 0.06), 0.03);
    s.slab(rubber(), Vec3::new(0.0, 0.6, z - 0.065), Vec3::new(0.72, 0.05, 0.02), 0.012);
    for side in [1.0, -1.0] {
        s.block(iron, Vec3::new(0.45 * side, 0.58, z + 0.12), Vec3::new(0.04, 0.07, 0.1));
        s.tube(iron, &[Vec3::new(0.92 * side, 0.68, z), Vec3::new(0.92 * side, 0.98, z + 0.05), Vec3::new(0.82 * side, 1.08, z + 0.08), Vec3::new(0.42 * side, 1.08, z + 0.02)], &[0.034], 6);
        s.tube(iron, &[Vec3::new(0.42 * side, 0.68, z), Vec3::new(0.42 * side, 1.16, z + 0.02)], &[0.034], 6);
        lamp(s, Vec3::new(0.2 * side, 1.0, z + 0.0), Vec3::NEG_Z, 0.085, black(), lamp_white());
    }
    s.tube(iron, &[Vec3::new(0.42, 1.16, z + 0.02), Vec3::new(-0.42, 1.16, z + 0.02)], &[0.034], 6);
    s.tube(iron, &[Vec3::new(0.42, 0.88, z), Vec3::new(-0.42, 0.88, z)], &[0.028], 6);
}
