//! The armoured truck: flat plates, small thick windows, and a ring in the roof for whoever
//! shoots.

use std::f32::consts::{FRAC_PI_2, TAU};

use mira::prelude::*;

use super::common::*;
use super::letters::paint;
use super::people::Figure;
use super::shape::{hex, Shape, Skin};
use super::{Beacon, Car, Pieces, MUZZLE, TURRET_AT};
use crate::specs::ARMOUR;

fn plate() -> Skin {
    Skin(PAINT, hex(0x47535f))
}
/// Where plates have been welded and painted again.
fn seam() -> Skin {
    Skin(PAINT, hex(0x36404a))
}
fn pale() -> Skin {
    Skin(PAINT, hex(0xc9ccc8))
}
fn iron() -> Skin {
    Skin(TRIM, hex(0x24272a))
}

const FLOOR: f32 = 0.62;
/// The body's side from its sill to the middle of its roof.
const SECTION: [(f32, f32); 11] = [(0.98, FLOOR), (1.09, 0.8), (1.1, 1.05), (1.1, 1.3), (1.1, 1.52), (1.085, 1.8), (1.07, 2.1), (1.045, 2.36), (0.92, 2.5), (0.46, 2.53), (0.0, 2.54)];
/// The screen's foot, its head, and the flat back.
const COWL: f32 = -1.5;
const SCREEN: f32 = -1.14;
const AFT: f32 = 3.24;
const NOSE: f32 = -2.86;

/// A point on the flat of the side between the waist and the edge of the roof.
fn side(y: f32, z: f32) -> Vec3 {
    let t = ((y - 1.52) / (2.36 - 1.52)).clamp(0.0, 1.0);
    Vec3::new(1.1 + (1.045 - 1.1) * t, y, z)
}

pub fn build() -> Car {
    let arches = ARMOUR.axles.map(|a| Arch { z: a.z, hub: ARMOUR.wheel_radius, r: 0.69, floor: FLOOR });
    let mut s = Shape::default();
    body(&mut s, arches);
    nose(&mut s, arches);
    sides(&mut s, arches);
    back(&mut s);
    on_top(&mut s);
    below(&mut s, arches);
    let y = SECTION[10].1 + 0.075;
    let beacons = [(-0.78, true), (-0.56, true), (0.56, false), (0.78, false)].map(|(x, red)| Beacon { at: Vec3::new(x, y, -0.98), half: Vec3::new(0.1, 0.05, 0.08), red });
    for side in [1.0, -1.0] {
        s.slab(black(), Vec3::new(0.67 * side, y - 0.06, -0.98), Vec3::new(0.24, 0.025, 0.1), 0.012);
    }
    Car {
        body: assemble(&s, 0.62, 1.2),
        wheel: wheel_pieces(&wheel_shape(ARMOUR.wheel_radius, ARMOUR.wheel_width, Hub::Armour)),
        wheel_twin: None,
        beacons: beacons.to_vec(),
        lamps_front: [Vec3::new(0.8, 1.2, NOSE - 0.03), Vec3::new(-0.8, 1.2, NOSE - 0.03)],
        #[cfg(test)]
        lamps_rear: [Vec3::new(0.95, 1.12, AFT + 0.03), Vec3::new(-0.95, 1.12, AFT + 0.03)],
    }
}

fn body(s: &mut Shape, arches: [Arch; 2]) {
    let rows = SECTION.len();
    // The front wheel's arch begins ahead of the body, under the nose.
    let mut along = stations(&[COWL, 0.0, AFT], &arches, 0.33);
    along.retain(|&z| z > COWL + 0.02);
    along.insert(0, COWL);
    // The front leans back from the waist up; stations near it are gathered in to match.
    let at = |z: f32, v: usize| {
        let (x, y) = SECTION[v];
        let lean = (SCREEN - COWL) * ((y - 1.52) / (2.5 - 1.52)).clamp(0.0, 1.0);
        let near = 1.0 - ((z - COWL) / 1.4).clamp(0.0, 1.0);
        Vec3::new(x, if v < 6 { y.max(sill(&arches, FLOOR, z)) } else { y }, z + lean * near)
    };
    s.sheets(along.len(), rows, |u, v| at(along[u], v), |_, _, _| Some(plate()));
    const ACROSS: usize = 8;
    let t = |u: usize| 1.0 - 2.0 * u as f32 / (ACROSS - 1) as f32;
    s.sheet(ACROSS, rows, |u, v| at(COWL, v) * Vec3::new(-t(u), 1.0, 1.0), |_, _| Some(plate()));
    s.sheet(ACROSS, rows, |u, v| at(AFT, v) * Vec3::new(t(u), 1.0, 1.0), |_, _| Some(plate()));
    // The screens: two flat panes in heavy bolted frames.
    for x in [0.5f32, -0.5] {
        let on = |x: f32, y: f32| Vec3::new(x, y, COWL + (SCREEN - COWL) * (y - 1.52) / (2.5 - 1.52));
        let c = [on(x + 0.42, 1.68), on(x - 0.42, 1.68), on(x - 0.42, 2.28), on(x + 0.42, 2.28)];
        thick_window(s, c);
    }
}

/// A small window as armour has it: a raised frame with bolts round it and deep glass.
fn thick_window(s: &mut Shape, c: [Vec3; 4]) {
    let n = (c[1] - c[0]).cross(c[3] - c[0]).normalize();
    let proud = c.map(|p| p + n * 0.035);
    for i in 0..4 {
        let j = (i + 1) % 4;
        s.quad(seam(), [c[i], c[j], proud[j], proud[i]]);
    }
    window(s, proud, 0.055, 0.03, iron());
    let bolts = inset(proud, 0.028);
    for i in 0..4 {
        for t in [0.0, 0.5] {
            let at = bolts[i].lerp(bolts[(i + 1) % 4], t) + n * 0.008;
            s.block(seam(), at, Vec3::splat(0.009));
        }
    }
}

fn nose(s: &mut Shape, arches: [Arch; 2]) {
    let rows: [(f32, f32); 8] = [(0.96, FLOOR + 0.04), (1.02, 0.85), (1.02, 1.05), (1.02, 1.3), (0.98, 1.42), (0.88, 1.5), (0.44, 1.53), (0.0, 1.54)];
    let along = stations(&[NOSE, NOSE + 0.12, COWL + 0.05], &arches[..1], 0.3);
    let at = |z: f32, v: usize| {
        let (x, y) = rows[v];
        let t = ((z - NOSE) / (COWL - NOSE)).clamp(0.0, 1.0);
        // The bonnet falls away, and the corners of the nose are cut off.
        let y = if v >= 3 { y - 0.16 * (1.0 - t) } else { y };
        let cut = 1.0 - 0.12 * (1.0 - ((z - NOSE) / 0.12).clamp(0.0, 1.0));
        Vec3::new(x * cut, if v < 5 { y.max(sill(&arches[..1], FLOOR + 0.04, z)) } else { y }, z)
    };
    s.sheets(along.len(), rows.len(), |u, v| at(along[u], v), |_, _, _| Some(plate()));
    const ACROSS: usize = 8;
    s.sheet(ACROSS, rows.len(), |u, v| at(NOSE, v) * Vec3::new(2.0 * u as f32 / (ACROSS - 1) as f32 - 1.0, 1.0, 1.0), |_, _| Some(plate()));
    // Louvres to the engine, on top and in front.
    let p = |x: f32, y: f32, out: f32| Vec3::new(x, y, NOSE - out);
    s.slab(iron(), p(0.0, 1.08, 0.0), Vec3::new(0.5, 0.2, 0.02), 0.01);
    for i in 0..5 {
        s.with(Mat4::from_translation(p(0.0, 0.94 + 0.07 * i as f32, 0.03)) * Mat4::from_rotation_x(-0.6), |s| s.block(plate(), Vec3::ZERO, Vec3::new(0.47, 0.024, 0.005)));
    }
    for i in 0..5 {
        let z = -2.45 + i as f32 * 0.1;
        let y = at(z, 7).y;
        s.slab(seam(), Vec3::new(0.0, y + 0.008, z), Vec3::new(0.32, 0.014, 0.022), 0.008);
    }
    for side in [1.0, -1.0] {
        s.slab(iron(), p(0.72 * side, 1.12, 0.0), Vec3::new(0.15, 0.14, 0.02), 0.012);
        lamp(s, p(0.72 * side, 1.12, 0.02), Vec3::NEG_Z, 0.1, iron(), lamp_white());
        s.slab(lamp_amber(), p(0.72 * side, 0.93, 0.01), Vec3::new(0.1, 0.03, 0.02), 0.008);
        // Bars over the lamps.
        for x in [-0.05, 0.05] {
            s.tube(iron(), &[p(0.72 * side + x, 0.98, 0.01), p(0.72 * side + x, 1.03, 0.075), p(0.72 * side + x, 1.21, 0.075), p(0.72 * side + x, 1.26, 0.01)], &[0.008], 4);
        }
        // Hooks to be towed by.
        s.slab(Skin(BRIGHT, hex(0x9c1f16)), Vec3::new(0.62 * side, 0.6, NOSE - 0.2), Vec3::new(0.035, 0.06, 0.05), 0.02);
    }
    // The bumper: a deep steel beam, and under it a blade.
    s.slab(iron(), Vec3::new(0.0, 0.72, NOSE - 0.1), Vec3::new(1.12, 0.12, 0.07), 0.035);
    s.with(Mat4::from_translation(Vec3::new(0.0, 0.56, NOSE - 0.06)) * Mat4::from_rotation_x(0.35), |s| s.slab(iron(), Vec3::ZERO, Vec3::new(0.8, 0.12, 0.02), 0.01));
}

fn sides(s: &mut Shape, arches: [Arch; 2]) {
    let mut one = Shape::default();
    // Wide steel wings standing out over the tyres.
    for (i, arch) in arches.iter().enumerate() {
        let out = if i == 0 { 1.02 } else { 1.09 };
        arch.well(&mut one, out, 0.52, 0.09, 1.215 - out, iron());
    }
    let pane = |s: &mut Shape, z0: f32, z1: f32, y0: f32, y1: f32| thick_window(s, [side(y0, z1), side(y0, z0), side(y1, z0), side(y1, z1)]);
    pane(&mut one, -0.82, -0.28, 1.72, 2.16);
    for z in [0.55, 1.45, 2.35] {
        pane(&mut one, z, z + 0.36, 1.82, 2.12);
        // Under each, a plugged port.
        one.with(Mat4::from_translation(side(1.68, z + 0.18)), |s| {
            s.turned(&[(0.03, 0.0, iron()), (0.03, 0.045, iron()), (0.018, 0.05, seam()), (0.012, 0.085, seam()), (0.0, 0.09, seam())], 10);
        });
    }
    // The cab door: its edges, hinges, handle, and the grab bar beside it.
    let line = |s: &mut Shape, a: Vec3, b: Vec3, wide: f32| {
        let along = (b - a).normalize();
        let across = Vec3::X.cross(along) * wide;
        let out = Vec3::X * 0.004;
        s.quad(seam(), [a - across + out, b - across + out, b + across + out, a + across + out]);
    };
    let (z0, z1) = (-0.96, -0.12);
    for (a, b) in [((1.16, z0), (1.52, z0)), ((1.52, z0), (2.3, z0 + 0.08)), ((1.16, z1), (1.52, z1)), ((1.52, z1), (2.3, z1)), ((2.3, z0 + 0.08), (2.3, z1)), ((1.16, z0), (1.16, z1))] {
        line(&mut one, side(a.0, a.1), side(b.0, b.1), 0.009);
    }
    for y in [1.25, 1.62, 2.18] {
        one.slab(iron(), side(y, z0 + 0.03) + Vec3::X * 0.015, Vec3::new(0.02, 0.05, 0.035), 0.012);
    }
    one.slab(iron(), side(1.5, z1 - 0.1) + Vec3::X * 0.02, Vec3::new(0.02, 0.02, 0.08), 0.01);
    let bar = |s: &mut Shape, z: f32, y0: f32, y1: f32| {
        s.tube(iron(), &[side(y0, z), side(y0 + 0.03, z) + Vec3::X * 0.06, side(y1 - 0.03, z) + Vec3::X * 0.06, side(y1, z)], &[0.014], 5);
    };
    bar(&mut one, 0.02, 1.4, 2.15);
    // Welds between the plates.
    for z in [0.32, 1.22, 2.1, 2.95] {
        line(&mut one, side(1.4, z), side(1.52, z), 0.007);
        line(&mut one, side(1.52, z), side(2.36, z), 0.007);
    }
    line(&mut one, side(1.57, 0.32), side(1.57, AFT), 0.007);
    // A step from wing to wing on brackets, and lockers behind the back wheels.
    one.slab(iron(), Vec3::new(1.08, 0.56, -0.0), Vec3::new(0.13, 0.025, 1.16), 0.012);
    for z in [-0.9, 0.0, 0.9] {
        one.block(iron(), Vec3::new(0.98, 0.6, z), Vec3::new(0.05, 0.05, 0.02));
    }
    one.slab(plate(), Vec3::new(1.1, 0.95, 0.35), Vec3::new(0.035, 0.18, 0.5), 0.015);
    one.slab(iron(), Vec3::new(1.14, 1.0, 0.35), Vec3::new(0.012, 0.02, 0.06), 0.006);
    // A mirror on a stout arm.
    one.tube(iron(), &[Vec3::new(1.05, 1.62, -1.32), Vec3::new(1.27, 1.7, -1.42)], &[0.018], 5);
    one.slab(iron(), Vec3::new(1.27, 1.85, -1.42), Vec3::new(0.085, 0.17, 0.035), 0.02);
    s.add_both(&one);
    for way in [1.0f32, -1.0] {
        let on = |y: f32, z: f32| move |p: Vec2| (side(y + p.y, 0.0) + Vec3::X * 0.005) * Vec3::new(way, 1.0, 0.0) + Vec3::Z * (z - p.x * way);
        paint(s, pale(), "COUNTY POLICE", 0.14, 0.2, on(1.45, 1.4));
        paint(s, pale(), "3", 0.22, 0.2, on(1.42, -0.54));
    }
}

fn back(s: &mut Shape) {
    let z = AFT;
    // Two doors with a small window in each, long hinges and a bar to lock them.
    for (x0, x1, y0, y1) in [(-0.8, 0.8, 2.3, 2.32), (-0.8, 0.8, 0.86, 0.88), (-0.81, -0.79, 0.86, 2.32), (0.79, 0.81, 0.86, 2.32), (-0.01, 0.01, 0.86, 2.32)] {
        s.block(seam(), Vec3::new((x0 + x1) * 0.5, (y0 + y1) * 0.5, z), Vec3::new((x1 - x0) * 0.5, (y1 - y0) * 0.5, 0.006));
    }
    for side in [1.0, -1.0] {
        let x = 0.4 * side;
        thick_window(s, [Vec3::new(x - 0.17, 1.82, z), Vec3::new(x + 0.17, 1.82, z), Vec3::new(x + 0.17, 2.12, z), Vec3::new(x - 0.17, 2.12, z)]);
        for y in [1.05, 1.6, 2.2] {
            s.slab(iron(), Vec3::new(0.76 * side, y, z + 0.02), Vec3::new(0.13, 0.03, 0.02), 0.012);
        }
        s.tube(iron(), &[Vec3::new(0.1 * side, 1.0, z + 0.04), Vec3::new(0.1 * side, 2.2, z + 0.04)], &[0.016], 5);
        lamp(s, Vec3::new(0.95 * side, 1.12, z + 0.01), Vec3::Z, 0.085, iron(), lamp_red());
        lamp(s, Vec3::new(0.95 * side, 0.92, z + 0.01), Vec3::Z, 0.07, iron(), lamp_amber());
        // Steps down.
        s.block(iron(), Vec3::new(0.45 * side, 0.52, z + 0.08), Vec3::new(0.02, 0.12, 0.03));
    }
    paint(s, pale(), "POLICE", 0.19, 0.17, |p| Vec3::new(p.x, 1.42 + p.y, z + 0.008));
    s.slab(iron(), Vec3::new(0.0, 0.7, z + 0.06), Vec3::new(1.05, 0.1, 0.05), 0.025);
    s.slab(iron(), Vec3::new(0.0, 0.42, z + 0.08), Vec3::new(0.5, 0.02, 0.07), 0.01);
}

fn on_top(s: &mut Shape) {
    // The ring the gunner stands in is let into a raised collar.
    let collar = Mat4::from_translation(TURRET_AT - Vec3::Y * 0.05) * Mat4::from_rotation_z(FRAC_PI_2);
    s.with(collar, |s| s.turned(&[(0.05, 0.42, shadow()), (0.052, 0.62, iron()), (0.04, 0.66, iron()), (0.0, 0.7, plate())], 20));
    let top = SECTION[10].1;
    s.slab(plate(), Vec3::new(0.0, top + 0.015, 2.2), Vec3::new(0.36, 0.04, 0.36), 0.02);
    s.tube(iron(), &[Vec3::new(-0.12, top + 0.05, 2.45), Vec3::new(-0.12, top + 0.1, 2.45), Vec3::new(0.12, top + 0.1, 2.45), Vec3::new(0.12, top + 0.05, 2.45)], &[0.012], 4);
    for side in [1.0, -1.0] {
        // Rails to hold on by, and lamps at the front corners.
        s.tube(iron(), &[Vec3::new(0.86 * side, top - 0.03, 1.3), Vec3::new(0.86 * side, top + 0.07, 1.34), Vec3::new(0.86 * side, top + 0.07, 2.9), Vec3::new(0.86 * side, top - 0.03, 2.94)], &[0.016], 5);
        s.tube(iron(), &[Vec3::new(0.8 * side, top, 2.98), Vec3::new(0.8 * side, top + 0.48, 3.04)], &[0.012, 0.005], 4);
    }
    paint(s, pale(), "3", 0.8, 0.17, |p| Vec3::new(p.x, top + 0.012 - 0.01 * p.x.abs(), 1.45 - p.y * 0.8));
}

fn below(s: &mut Shape, arches: [Arch; 2]) {
    let y = FLOOR + 0.02;
    let floor = |s: &mut Shape, x0: f32, x1: f32, z0: f32, z1: f32| {
        let p = |x: f32, z: f32| Vec3::new(x, y, z);
        s.quad(under(), [p(x0, z0), p(x1, z0), p(x1, z1), p(x0, z1)]);
    };
    floor(s, -0.53, 0.53, NOSE, AFT);
    let [a, b] = arches;
    for (z0, z1) in [(NOSE, a.z - 0.68), (a.z + 0.68, b.z - 0.68), (b.z + 0.68, AFT)] {
        floor(s, 0.53, 0.99, z0, z1);
        floor(s, -0.99, -0.53, z0, z1);
    }
    let dark = Skin(TRIM, hex(0x1a1918));
    for side in [1.0, -1.0] {
        s.block(dark, Vec3::new(0.4 * side, 0.58, 0.2), Vec3::new(0.045, 0.09, 2.9));
    }
    for arch in arches {
        s.tube(dark, &[Vec3::new(-0.85, 0.55, arch.z), Vec3::new(0.85, 0.55, arch.z)], &[0.07], 6);
        s.egg(dark, Vec3::new(0.12, 0.55, arch.z), Vec3::new(0.19, 0.16, 0.2), 8, 4);
    }
    s.tube(steel(), &[Vec3::new(0.12, 0.56, a.z), Vec3::new(0.12, 0.56, b.z)], &[0.04], 6);
    s.slab(dark, Vec3::new(0.0, 0.56, -0.6), Vec3::new(0.3, 0.1, 0.5), 0.05);
    s.slab(Skin(TRIM, hex(0x3d3b38)), Vec3::new(-0.72, 0.6, 0.1), Vec3::new(0.2, 0.12, 0.6), 0.05);
}

/// What turns on the roof: the ring, the shield, the long gun, and whoever is behind it.
pub fn turret() -> Pieces {
    let mut s = Shape::default();
    let upright = Mat4::from_rotation_z(FRAC_PI_2);
    s.with(upright, |s| s.turned(&[(0.07, 0.40, iron()), (0.075, 0.55, iron()), (0.06, 0.58, iron()), (0.0, 0.58, iron())], 20));
    s.with(upright, |s| s.turned(&[(0.075, 0.41, shadow()), (0.0, 0.40, shadow())], 20));
    s.with(Mat4::from_translation(Vec3::Y * 0.012), |s| {
        let ring: Vec<Vec3> = (0..20).map(|i| Vec3::new(0.0, 0.0, 0.41).rotate_y(TAU * i as f32 / 20.0)).collect();
        s.facing(shadow(), &ring, Vec3::NEG_Y);
    });
    // Three plates to stand behind, a slot in the middle one for the gun.
    let sheet = |s: &mut Shape, by: Mat4, half: Vec3| s.with(by, |s| s.slab(plate(), Vec3::ZERO, half, 0.012));
    let front = |x: f32, y: f32| Mat4::from_translation(Vec3::new(x, y, -0.52)) * Mat4::from_rotation_x(-0.16);
    sheet(&mut s, front(0.2, 0.36), Vec3::new(0.13, 0.3, 0.016));
    sheet(&mut s, front(-0.2, 0.36), Vec3::new(0.13, 0.3, 0.016));
    sheet(&mut s, front(0.0, 0.18), Vec3::new(0.08, 0.12, 0.016));
    for side in [1.0f32, -1.0] {
        let by = Mat4::from_translation(Vec3::new(0.46 * side, 0.34, -0.36)) * Mat4::from_rotation_y(-0.85 * side) * Mat4::from_rotation_x(-0.12);
        sheet(&mut s, by, Vec3::new(0.2, 0.28, 0.016));
        s.block(iron(), Vec3::new(0.2 * side, 0.1, -0.48), Vec3::new(0.02, 0.1, 0.04));
    }
    // The gun on its post.
    let y = MUZZLE.y;
    let metal = Skin(TRIM, hex(0x1a1b1d));
    s.tube(iron(), &[Vec3::new(0.0, 0.05, -0.45), Vec3::new(0.0, y - 0.06, -0.45)], &[0.03], 6);
    s.slab(metal, Vec3::new(0.0, y - 0.01, -0.36), Vec3::new(0.04, 0.06, 0.24), 0.012);
    s.slab(metal, Vec3::new(0.0, y - 0.05, -0.02), Vec3::new(0.025, 0.05, 0.12), 0.012);
    s.slab(Skin(TRIM, hex(0x4a4c40)), Vec3::new(-0.12, y - 0.05, -0.4), Vec3::new(0.07, 0.08, 0.1), 0.012);
    s.tube(metal, &[Vec3::new(0.0, y, -0.58), Vec3::new(0.0, y, -0.95), Vec3::new(0.0, y, -0.96), Vec3::new(0.0, y, MUZZLE.z + 0.14), Vec3::new(0.0, y, MUZZLE.z + 0.139), Vec3::new(0.0, y, MUZZLE.z)], &[0.036, 0.036, 0.02, 0.018, 0.03, 0.03], 8);
    s.tube(metal, &[Vec3::new(0.0, y + 0.1, -0.5), Vec3::new(0.0, y + 0.1, -0.22)], &[0.026, 0.03], 7);
    s.block(metal, Vec3::new(0.0, y + 0.065, -0.36), Vec3::new(0.01, 0.02, 0.05));
    Figure::gunner(y).draw(&mut s);
    assemble(&s, 0.62, 0.001).into_iter().filter(|(mesh, _)| !mesh.indices.is_empty()).collect()
}
