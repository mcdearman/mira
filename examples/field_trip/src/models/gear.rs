//! The seized parts: each large, to be seen across a field, and as the bus wears it.

use std::f32::consts::{FRAC_PI_2, TAU};

use mira::prelude::*;

use super::shape::{hex, Shape, Skin};
use super::things::{finish, rough};
use super::Pieces;
use crate::{powers::Power, specs::BUS};

/// Pieces: 0 dull, 1 bright metal, 2 what shines in the part's own colour.
const DARK: usize = 0;
const STEEL: usize = 1;
const LIT: usize = 2;

fn looks(kind: Power, glow: f32) -> [Material; 3] {
    let [r, g, b] = kind.colour();
    [
        rough(0.6),
        Material { roughness: 0.3, metallic: 0.6, ..Default::default() },
        Material { color: Color::rgb(r * 0.5, g * 0.5, b * 0.5), roughness: 0.4, emissive: Color::rgb(r * glow, g * glow, b * glow), ..Default::default() },
    ]
}

fn paint(kind: Power) -> Skin {
    let [r, g, b] = kind.colour();
    Skin(DARK, Vec3::new(r, g, b) * 0.55 + Vec3::splat(0.03))
}

/// A bottle standing up from `foot`, `high` to its shoulder.
fn bottle(s: &mut Shape, high: f32, wide: f32) {
    let (steel, dark, lit) = (Skin(STEEL, hex(0xc4c8cb)), Skin(DARK, hex(0x17191b)), Skin(LIT, Vec3::ONE));
    s.with(Mat4::from_rotation_z(FRAC_PI_2), |s| {
        // Turned about X, so what is along is up.
        let body = paint(Power::Nitro);
        let rim = [
            (high + wide * 1.5, 0.0, steel), (high + wide * 1.5, wide * 0.3, steel), (high + wide * 1.0, wide * 0.34, steel), (high + wide * 0.85, wide * 0.4, body), (high + wide * 0.45, wide * 0.8, body), (high, wide, body),
            (high * 0.78, wide, lit), (high * 0.7, wide, body), (high * 0.3, wide, lit), (high * 0.22, wide, body), (0.04, wide, dark), (0.0, wide * 0.9, dark), (0.0, 0.0, dark),
        ];
        s.turned(&rim, 22);
    });
    let top = high + wide * 1.7;
    s.tube(steel, &[Vec3::Y * (high + wide * 1.2), Vec3::Y * top], &[wide * 0.2], 10);
    s.tube(dark, &[Vec3::new(-wide * 0.62, top, 0.0), Vec3::new(wide * 0.62, top, 0.0)], &[wide * 0.13], 8);
}

/// A ring about X with studs on it.
fn band(s: &mut Shape, radius: f32, half: f32, thick: f32, studs: usize) {
    let (lit, steel) = (Skin(LIT, Vec3::ONE), Skin(STEEL, hex(0xb8bdc0)));
    s.turned(&[(half, radius - thick, lit), (half, radius, lit), (half * 0.55, radius + thick * 0.4, steel), (-half * 0.55, radius + thick * 0.4, lit), (-half, radius, lit), (-half, radius - thick, lit)], 26);
    for k in 0..studs {
        let way = Vec3::Y.rotate_x(TAU * k as f32 / studs as f32);
        let foot = Vec3::X * half * if k % 2 == 0 { 0.4 } else { -0.4 } + way * radius;
        s.tube(steel, &[foot, foot + way * thick * 1.4], &[thick * 0.9, thick * 0.35], 6);
    }
}

/// A blade like a snow plough's, folded in the middle, its nose towards -Z and its foot at 0.
fn plough(s: &mut Shape, half: f32, high: f32, deep: f32) {
    let (steel, lit, dark) = (Skin(STEEL, hex(0x8d9397)), Skin(LIT, Vec3::ONE), Skin(DARK, hex(0x1a1c1e)));
    // Curled back toward the top, as they are to throw things over.
    let rows = [(0.0, 0.0), (0.12, 0.06), (0.5, 0.13), (0.82, 0.05), (1.0, -0.1)];
    for side in [1.0f32, -1.0] {
        let at = |out: f32, row: usize, back: f32| {
            let (up, curl) = rows[row];
            Vec3::new(side * half * out, high * up, deep * out + deep * curl + back)
        };
        let cells = 6;
        for c in 0..cells {
            let (a, b) = (c as f32 / cells as f32, (c + 1) as f32 / cells as f32);
            for row in 0..rows.len() - 1 {
                // A bright cutting edge and top, and stripes between.
                let skin = if row == 0 || row == 3 { lit } else if c % 2 == 0 { paint(Power::Blade) } else { steel };
                let far = Vec3::new(0.0, high * 0.5, 9.0);
                s.facing(skin, &[at(a, row, 0.0), at(b, row, 0.0), at(b, row + 1, 0.0), at(a, row + 1, 0.0)], far);
                s.facing(dark, &[at(a, row, 0.05), at(b, row, 0.05), at(b, row + 1, 0.05), at(a, row + 1, 0.05)], -far);
            }
        }
        for out in [0.35, 0.8] {
            s.tube(dark, &[at(out, 2, 0.04), Vec3::new(side * half * out * 0.75, high * 0.45, deep * 1.35)], &[0.06 * high], 7);
        }
    }
}

/// What turns over the place: about its own middle, two metres and a half high or so.
pub fn prize(kind: Power) -> Pieces {
    let mut s = Shape::default();
    match kind {
        Power::Nitro => {
            for side in [-0.5, 0.5] {
                s.with(Mat4::from_translation(Vec3::new(side, -1.3, 0.0)), |s| bottle(s, 1.75, 0.44));
            }
        }
        Power::Tyres => {
            let tyre = super::common::wheel_shape(1.05, 0.62, super::common::Hub::Lorry);
            s.add(&tyre, Mat4::IDENTITY);
            band(&mut s, 1.1, 0.27, 0.14, 14);
        }
        Power::Blade => s.with(Mat4::from_translation(Vec3::new(0.0, -0.95, -0.6)), |s| plough(s, 1.65, 1.9, 1.1)),
    }
    finish(&s, 40.0, &looks(kind, 5.0))
}

/// The bottles on the bus's back corners, from the ground under the middle of its weight.
pub fn bottles() -> Pieces {
    let mut s = Shape::default();
    for side in [-1.0, 1.0] {
        // On their sides, their necks to the back.
        s.with(Mat4::from_translation(Vec3::new(side * 0.72, 0.86, BUS.back - 0.62)) * Mat4::from_rotation_x(FRAC_PI_2), |s| bottle(s, 0.62, 0.19));
    }
    finish(&s, 40.0, &looks(Power::Nitro, 2.5))
}

/// Where the flames come out, from the same place.
pub const JETS: [Vec3; 2] = [Vec3::new(-0.72, 0.86, BUS.back + 0.34), Vec3::new(0.72, 0.86, BUS.back + 0.34)];

/// A flame a metre long from 0 toward +Z: a white heart in a coat of blue.
pub fn flame() -> Pieces {
    let mut s = Shape::default();
    let cone = |s: &mut Shape, piece: usize, wide: f32, long: f32| {
        s.with(Mat4::from_rotation_y(FRAC_PI_2), |s| {
            let skin = Skin(piece, Vec3::ONE);
            s.turned(&[(0.0, 0.0, skin), (0.0, wide * 0.55, skin), (-long * 0.22, wide, skin), (-long * 0.6, wide * 0.55, skin), (-long, 0.0, skin)], 12);
        });
    };
    cone(&mut s, 0, 0.17, 0.9);
    cone(&mut s, 1, 0.09, 1.15);
    let light = |r: f32, g: f32, b: f32| Material { color: Color::BLACK, emissive: Color::rgb(r, g, b), ..Default::default() };
    finish(&s, 60.0, &[light(0.6, 7.0, 16.0), light(26.0, 32.0, 36.0)])
}

/// The blade across the bus's front, from the ground under the middle of its weight.
pub fn blade() -> Pieces {
    let mut s = Shape::default();
    s.with(Mat4::from_translation(Vec3::new(0.0, 0.22, BUS.front - 0.95)), |s| plough(s, 1.42, 1.15, 0.72));
    finish(&s, 40.0, &looks(Power::Blade, 2.2))
}

/// The band on one wheel of the bus, about its hub; twice as broad on a pair.
pub fn bands(twin: bool) -> Pieces {
    let mut s = Shape::default();
    let half = BUS.wheel_width * 0.5 * if twin { 2.2 } else { 1.0 };
    band(&mut s, BUS.wheel_radius + 0.02, half * 0.92, 0.055, if twin { 18 } else { 14 });
    // Clamps over the side, that show it from there.
    for k in 0..7 {
        s.with(Mat4::from_rotation_x(TAU * k as f32 / 7.0), |s| s.block(Skin(LIT, Vec3::ONE), Vec3::new(half + 0.012, BUS.wheel_radius * 0.84, 0.0), Vec3::new(0.012, 0.075, 0.03)));
    }
    finish(&s, 40.0, &looks(Power::Tyres, 2.2))
}
