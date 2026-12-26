//! The flag and its pole, and what is found on and beside a road.

use std::f32::consts::{FRAC_PI_2, TAU};

use mira::prelude::*;

use super::common::*;
use super::letters::paint;
use super::people::Figure;
use super::shape::{hex, Shape, Skin};
use super::{Pieces, WIRE_AT};

/// Meshes from a shape, with a look for each; pieces nothing was put in are left out.
pub fn finish(s: &Shape, crease: f32, looks: &[Material]) -> Pieces {
    s.meshes(looks.len(), crease, |_, _, Skin(_, c)| c).into_iter().zip(looks.iter().copied()).filter(|(mesh, _)| !mesh.indices.is_empty()).collect()
}

pub fn rough(roughness: f32) -> Material {
    Material { roughness, ..Default::default() }
}

/// The pole's foot, on the bracket at the bus's back left corner.
const FOOT: Vec3 = Vec3::new(-1.05, 0.7, 5.8);
/// Where the flag's top corner is tied, from the foot.
const HOIST: Vec3 = Vec3::new(0.0, 6.55, 0.23);

pub fn flag_pole() -> (Pieces, Vec3, Vec3) {
    let mut s = Shape::default();
    let steel = Skin(1, hex(0xc4c7c9));
    let dark = Skin(0, hex(0x202224));
    let way = HOIST.normalize();
    let at = |up: f32| way * up;
    let top = HOIST.length() + 0.12;
    s.tube(steel, &[at(0.0), at(3.0), at(3.001), at(top)], &[0.052, 0.05, 0.042, 0.03], 10);
    s.egg(Skin(1, hex(0xc9a23a)), at(top + 0.07), Vec3::splat(0.085), 10, 7);
    // A socket on the bumper, and two arms from the back wall that clamp it.
    s.slab(dark, Vec3::new(0.0, 0.05, -0.02), Vec3::new(0.085, 0.13, 0.1), 0.02);
    for up in [1.1, 1.95] {
        let p = at(up);
        // The wall is this far ahead of the foot.
        let wall = Vec3::new(p.x + 0.07, p.y, 5.57 - FOOT.z);
        s.tube(dark, &[wall, p], &[0.026], 6);
        s.tube(dark, &[wall + Vec3::X * 0.3, p], &[0.02], 5);
        s.slab(dark, wall + Vec3::X * 0.14, Vec3::new(0.22, 0.05, 0.012), 0.008);
        s.tube(dark, &[at(up - 0.05), at(up + 0.05)], &[0.07], 9);
    }
    // The rings the flag's hoist is tied to, and the line that holds it.
    for down in [0.0, 2.72] {
        s.tube(dark, &[at(HOIST.length() - down - 0.03), at(HOIST.length() - down + 0.03)], &[0.05], 8);
    }
    s.tube(dark, &[at(1.0) + Vec3::Z * 0.06, at(top - 0.05) + Vec3::Z * 0.045], &[0.006], 4);
    (finish(&s, 40.0, &[rough(0.6), Material { roughness: 0.3, metallic: 0.6, ..Default::default() }]), FOOT, HOIST)
}

/// The stars and stripes, seen with the hoist on the left.
pub fn flag_picture() -> Image {
    const W: u32 = 512;
    const H: u32 = 272;
    let (red, white, blue) = (Vec3::new(179.0, 25.0, 46.0), Vec3::new(247.0, 246.0, 240.0), Vec3::new(20.0, 34.0, 78.0));
    // In flag heights: the blue is seven stripes deep and two fifths of the length.
    let long = 1.9;
    let (field, deep) = (long * 0.4, 7.0 / 13.0);
    let star = |p: Vec2| {
        // Rows of six and five by turns: nine rows and eleven columns.
        let (dx, dy) = (field / 12.0, deep / 10.0);
        let row = (p.y / dy).round().clamp(1.0, 9.0);
        (0..2).any(|k| {
            let odd = row as i32 % 2;
            let column = ((p.x / dx - odd as f32) / 2.0).floor() as i32 + k;
            let column = (column * 2 + odd).clamp(2 - odd, 10 + odd);
            let q = p - Vec2::new(column as f32 * dx, row * dy);
            // A five-pointed star: fold the plane into one point's wedge, and see which side of
            // its edge this is.
            let r = 0.0616 * 0.5;
            let a = q.x.atan2(-q.y).rem_euclid(TAU / 5.0) - TAU / 10.0;
            let folded = Vec2::new(a.abs(), 0.0);
            let from_tip = TAU / 10.0 - folded.x;
            let (tip, notch) = (Vec2::new(r, 0.0), Vec2::from_angle(TAU / 10.0) * r * 0.382);
            let here = Vec2::from_angle(from_tip) * q.length();
            (notch - tip).perp_dot(here - tip) > 0.0
        })
    };
    let mut data = Vec::with_capacity((W * H * 4) as usize);
    for y in 0..H {
        for x in 0..W {
            let mut sum = Vec3::ZERO;
            for k in 0..9 {
                let p = Vec2::new((x as f32 + (k % 3) as f32 / 3.0 + 0.17) / W as f32 * long, (y as f32 + (k / 3) as f32 / 3.0 + 0.17) / H as f32);
                sum += if p.x < field && p.y < deep {
                    if star(p) { white } else { blue }
                } else if ((p.y * 13.0) as i32) % 2 == 0 {
                    red
                } else {
                    white
                };
            }
            let c = sum / 9.0;
            data.extend([c.x as u8, c.y as u8, c.z as u8, 255]);
        }
    }
    Image::from_rgba(W, H, data, true)
}

/// A folding lattice laid across a road, its spikes up.
pub fn spike_strip() -> Pieces {
    let mut s = Shape::default();
    let bar = Skin(0, hex(0x17181a));
    let spike = Skin(1, hex(0xd6dadd));
    const CELLS: usize = 18;
    const LONG: f32 = 7.4;
    let step = LONG / CELLS as f32;
    let half = 0.145;
    for i in 0..CELLS {
        let x = -LONG * 0.5 + step * i as f32;
        for (z, y) in [(half, 0.008), (-half, 0.02)] {
            let (a, b) = (Vec3::new(x + 0.02, y, z), Vec3::new(x + step - 0.02, y, -z));
            let across = (b - a).normalize().cross(Vec3::Y) * 0.022;
            let up = Vec3::Y * 0.008;
            s.quad(bar, [a + across + up, a - across + up, b - across + up, b + across + up].map(|p| p));
            s.quad(bar, [a - across + up, a - across - up, b - across - up, b - across + up]);
            s.quad(bar, [b + across + up, b + across - up, a + across - up, a + across + up]);
        }
        let mut thorn = |x: f32, z: f32, lean: f32| {
            let foot = Vec3::new(x, 0.024, z);
            s.tube(spike, &[foot, foot + Vec3::new(lean, 0.052, 0.0)], &[0.016, 0.003], 4);
            // The spikes' bright feet are what is made out of it at speed.
            s.block(spike, Vec3::new(x, 0.022, z), Vec3::new(0.026, 0.008, 0.026));
        };
        thorn(x + 0.03, half - 0.01, -0.012);
        thorn(x + 0.03, -half + 0.01, -0.012);
        thorn(x + step * 0.5, 0.0, 0.0);
        thorn(x + step * 0.5 + 0.09, half * 0.45, 0.014);
        thorn(x + step * 0.5 - 0.09, -half * 0.45, -0.014);
    }
    // Pads at the ends, striped so it can be found again, and the cord it is pulled by.
    for side in [1.0f32, -1.0] {
        s.slab(Skin(0, hex(0xd8a018)), Vec3::new((LONG * 0.5 - 0.02) * side, 0.02, 0.0), Vec3::new(0.05, 0.02, 0.175), 0.008);
    }
    finish(&s, 40.0, &[rough(0.6), Material { roughness: 0.25, metallic: 0.5, ..Default::default() }])
}

/// A road flare, standing on its wire feet and lit.
pub fn flare() -> Pieces {
    let mut s = Shape::default();
    s.tube(Skin(0, hex(0xb5281c)), &[Vec3::new(0.0, 0.03, 0.0), Vec3::new(0.0, 0.23, 0.0)], &[0.016], 8);
    s.tube(Skin(0, hex(0xe8e2d4)), &[Vec3::new(0.0, 0.17, 0.0), Vec3::new(0.0, 0.2, 0.0)], &[0.0168], 8);
    for k in 0..3 {
        let out = Vec3::new(0.09, 0.0, 0.0).rotate_y(TAU * k as f32 / 3.0);
        s.tube(Skin(0, hex(0x55585a)), &[Vec3::Y * 0.06, out + Vec3::Y * 0.004], &[0.004], 4);
    }
    s.egg(Skin(1, Vec3::ONE), Vec3::Y * 0.265, Vec3::new(0.028, 0.05, 0.028), 8, 6);
    finish(&s, 40.0, &[rough(0.7), Material { emissive: Color::rgb(60.0, 9.0, 4.0), ..Default::default() }])
}

pub fn officer() -> Pieces {
    let mut s = Shape::default();
    Figure::standing().draw(&mut s);
    s.recolour(|_, Skin(_, c)| Skin(0, c));
    // Pale bands on the vest, which are what is seen of anyone at the side of a road.
    for y in [1.12, 1.24] {
        s.with(Mat4::from_translation(Vec3::Y * y) * Mat4::from_rotation_z(FRAC_PI_2), |s| {
            let band = Skin(0, hex(0xc9d42a));
            s.turned(&[(0.02, 0.17, band), (0.02, 0.2, band), (-0.02, 0.2, band), (-0.02, 0.17, band)], 10);
        });
    }
    finish(&s, 55.0, &[rough(0.85)])
}

pub fn pole() -> Pieces {
    let mut s = Shape::default();
    let wood = Skin(0, hex(0x6a5a49));
    s.tube(wood, &[Vec3::Y * -0.6, Vec3::Y * 1.0, Vec3::Y * 5.0, Vec3::Y * 9.0], &[0.16, 0.155, 0.13, 0.105], 9);
    let arm = 8.35;
    s.slab(wood, Vec3::new(0.0, arm, 0.13), Vec3::new(1.12, 0.06, 0.045), 0.012);
    for side in [1.0, -1.0] {
        s.tube(Skin(0, hex(0x5d6064)), &[Vec3::new(0.62 * side, arm - 0.04, 0.15), Vec3::new(0.0, arm - 0.62, 0.12)], &[0.014], 4);
        for x in [WIRE_AT[1].x, 0.48] {
            let foot = Vec3::new(x * side, arm + 0.06, 0.13);
            s.with(Mat4::from_translation(foot) * Mat4::from_rotation_z(FRAC_PI_2), |s| {
                let china = Skin(0, hex(0x7fa39a));
                s.turned(&[(0.15, 0.0, china), (0.145, 0.03, china), (0.12, 0.035, china), (0.1, 0.03, china), (0.08, 0.055, china), (0.03, 0.05, china), (0.0, 0.02, china)], 8);
            });
        }
    }
    // A can on one side, that steps the current down for a farm.
    s.with(Mat4::from_translation(Vec3::new(0.0, 7.1, 0.33)) * Mat4::from_rotation_z(FRAC_PI_2), |s| {
        let can = Skin(0, hex(0x8c9296));
        s.turned(&[(0.4, 0.0, can), (0.38, 0.17, can), (0.34, 0.2, can), (-0.34, 0.2, can), (-0.36, 0.0, can)], 12);
    });
    finish(&s, 45.0, &[rough(0.9)])
}

/// A stop sign on a post, its face towards -Z.
pub fn sign() -> Pieces {
    let mut s = Shape::default();
    let post = Skin(0, hex(0x7e8484));
    s.block(post, Vec3::new(0.0, 0.95, 0.02), Vec3::new(0.03, 1.35, 0.006));
    s.block(post, Vec3::new(0.0, 0.95, 0.035), Vec3::new(0.012, 1.35, 0.014));
    let mid = Vec3::new(0.0, 1.93, 0.0);
    let eight = |r: f32, z: f32| -> Vec<Vec3> {
        (0..8).map(|i| {
            let (sin, cos) = ((i as f32 + 0.5) * TAU / 8.0).sin_cos();
            mid + Vec3::new(cos * r, sin * r, z)
        }).collect()
    };
    let r = 0.4;
    s.facing(Skin(0, hex(0xeeece4)), &eight(r, 0.0), Vec3::new(0.0, 1.93, 1.0));
    s.facing(Skin(0, hex(0xb0151d)), &eight(r * 0.94, -0.003), Vec3::new(0.0, 1.93, 1.0));
    s.facing(Skin(0, hex(0x9a9e9d)), &eight(r, 0.008), Vec3::new(0.0, 1.93, -1.0));
    let (front, back) = (eight(r, 0.0), eight(r, 0.008));
    for i in 0..8 {
        let j = (i + 1) % 8;
        s.facing(post, &[front[i], front[j], back[j], back[i]], mid);
    }
    paint(&mut s, Skin(0, hex(0xf2f0ea)), "STOP", 0.26, 0.17, |p| mid + Vec3::new(-p.x * 0.72, p.y, -0.006));
    finish(&s, 40.0, &[rough(0.4)])
}

/// Small parts to be flung about: a bumper, a mirror, a hubcap, half a light bar, a bent
/// panel and a wheel cover, each about its own middle.
pub fn debris() -> Vec<Pieces> {
    let looks = [rough(0.35), rough(0.7), rough(0.06), Material { roughness: 0.25, metallic: 0.4, ..Default::default() }];
    let each = |make: &dyn Fn(&mut Shape)| {
        let mut s = Shape::default();
        make(&mut s);
        finish(&s, 38.0, &looks)
    };
    // Something thin, seen from both sides.
    let both = |s: &mut Shape, across: usize, up: usize, front: Skin, behind: Skin, at: &dyn Fn(usize, usize) -> Vec3| {
        s.sheet(across, up, at, |_, _| Some(front));
        s.sheet(across, up, |u, v| at(across - 1 - u, v), |_, _| Some(behind));
    };
    let navy = Skin(PAINT, hex(0x131b2e));
    vec![
        each(&|s| {
            s.tube(black(), &[Vec3::new(-0.8, 0.0, 0.16), Vec3::new(-0.68, 0.0, 0.02), Vec3::new(-0.2, 0.02, -0.05), Vec3::new(0.25, -0.03, 0.0), Vec3::new(0.7, 0.05, 0.06), Vec3::new(0.78, 0.07, 0.2)], &[0.07, 0.085, 0.09, 0.09, 0.085, 0.07], 6);
        }),
        each(&|s| {
            s.slab(black(), Vec3::ZERO, Vec3::new(0.1, 0.075, 0.05), 0.025);
            s.quad(glass(), [Vec3::new(-0.08, -0.055, 0.052), Vec3::new(0.08, -0.055, 0.052), Vec3::new(0.08, 0.055, 0.052), Vec3::new(-0.08, 0.055, 0.052)]);
            s.tube(black(), &[Vec3::new(-0.08, -0.03, 0.0), Vec3::new(-0.2, -0.07, 0.01)], &[0.022], 5);
        }),
        each(&|s| {
            let bright = steel();
            s.turned(&[(0.03, 0.0, bright), (0.028, 0.05, bright), (0.012, 0.06, bright), (0.02, 0.15, bright), (0.0, 0.19, bright), (-0.012, 0.18, black()), (0.004, 0.06, black()), (0.004, 0.0, black())], 14);
        }),
        each(&|s| {
            s.slab(black(), Vec3::new(0.0, -0.05, 0.0), Vec3::new(0.32, 0.025, 0.12), 0.015);
            s.slab(lamp_red(), Vec3::new(-0.16, 0.015, 0.0), Vec3::new(0.14, 0.045, 0.11), 0.015);
            s.slab(lamp_white(), Vec3::new(0.09, 0.01, 0.0), Vec3::new(0.07, 0.035, 0.1), 0.012);
        }),
        each(&|s| {
            let at = |u: usize, v: usize| {
                let (a, b) = (u as f32 / 6.0 - 0.5, v as f32 / 5.0 - 0.5);
                Vec3::new(0.12 * (a * 5.0 + b * 2.0).sin() + 0.1 * a * b, b * 0.55, a * 0.8)
            };
            both(s, 7, 6, navy, black(), &at);
        }),
        each(&|s| {
            let at = |u: usize, v: usize| {
                let a = 0.4 + u as f32 / 8.0 * 2.3;
                let r = 0.46 + 0.02 * (a * 3.0).sin();
                Vec3::new(v as f32 * 0.09 - 0.09, a.sin() * r - 0.3, -a.cos() * r)
            };
            both(s, 9, 3, rubber(), black(), &at);
        }),
    ]
}
