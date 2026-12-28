//! What the case shows: the gold burial mask of Tutankhamun, on a plain museum stand. It is
//! sculpted here from numbers, looked at beside photographs: a face drawn as a skin over a
//! solid, and round it cloth, collar and beard laid out in strips, so that every inlay has a
//! crisp edge.
//!
//! Lengths are in millimetres until the very end: x to the right of whoever looks at it, y up
//! from the lowest point of the collar, z toward them.

use mira::{
    glam::{Mat4, Quat, Vec2, Vec3},
    prelude::*,
    render::{
        surfaces::{Maps, Pictures, Texel},
        LodLevel, Lods, Mesh, Surface,
    },
};

use crate::{
    case,
    noise::{cells2, fractal2, gradient2, gradient3, mix, on_every_core, smoothstep, unit, Dice},
    shapes::{self, sheet, skin, slab, smooth, tapered, tube, vertex, TAU},
    stuff::{Stuff, Stuffs},
};

/// Gold, as light comes back off it: the body's, and the paler alloy of the face.
const GOLD: Vec3 = Vec3::new(1.0, 0.70, 0.29);
const PALE: Vec3 = Vec3::new(1.0, 0.76, 0.39);
/// What the inlays are cut from.
const LAPIS: Vec3 = Vec3::new(0.008, 0.019, 0.105);
const OBSIDIAN: Vec3 = Vec3::new(0.008, 0.005, 0.004);
const BLUE: Vec3 = Vec3::new(0.006, 0.013, 0.070);
const CARNELIAN: Vec3 = Vec3::new(0.19, 0.027, 0.013);
const TURQUOISE: Vec3 = Vec3::new(0.060, 0.215, 0.225);
const FELDSPAR: Vec3 = Vec3::new(0.105, 0.215, 0.165);
const SLATE: Vec3 = Vec3::new(0.10, 0.12, 0.17);

/// A value between those of a table, without overshooting any of them: (where, what), in order.
fn between(table: &[(f32, f32)], x: f32) -> f32 {
    let n = table.len();
    if x <= table[0].0 {
        return table[0].1;
    }
    if x >= table[n - 1].0 {
        return table[n - 1].1;
    }
    let i = table.partition_point(|p| p.0 <= x) - 1;
    let slope = |i: usize| (table[i + 1].1 - table[i].1) / (table[i + 1].0 - table[i].0);
    // How steep the curve is at a point: level at a peak, else between its two sides.
    let lean = |i: usize| {
        if i == 0 || i == n - 1 {
            return slope(i.min(n - 2));
        }
        let (a, b) = (slope(i - 1), slope(i));
        if a * b <= 0.0 { 0.0 } else { 2.0 * a * b / (a + b) }
    };
    let (wide, t) = (table[i + 1].0 - table[i].0, (x - table[i].0) / (table[i + 1].0 - table[i].0));
    let (a, b) = (table[i].1, table[i + 1].1);
    let (ma, mb) = (lean(i) * wide, lean(i + 1) * wide);
    let (t2, t3) = (t * t, t * t * t);
    a * (2.0 * t3 - 3.0 * t2 + 1.0) + ma * (t3 - 2.0 * t2 + t) + b * (3.0 * t2 - 2.0 * t3) + mb * (t3 - t2)
}

/// The lesser of two, rounded where they meet over about `k`.
fn soft_min(a: f32, b: f32, k: f32) -> f32 {
    let h = (k - (a - b).abs()).max(0.0) / k;
    a.min(b) - h * h * k * 0.25
}

fn soft_max(a: f32, b: f32, k: f32) -> f32 {
    -soft_min(-a, -b, k)
}

/// A soft swelling about a place.
fn swell(x: f32, y: f32, at: (f32, f32), wide: (f32, f32)) -> f32 {
    let (u, v) = ((x - at.0) / wide.0, (y - at.1) / wide.1);
    (-(u * u + v * v) * 0.5).exp()
}

fn ellipsoid(p: Vec3, at: Vec3, size: Vec3) -> f32 {
    let q = (p - at) / size;
    let (far, steep) = (q.length(), (q / size).length());
    if steep < 1e-6 { -size.min_element() } else { far * (far - 1.0) / steep }
}

/// A cone with round ends, from one ball to another.
fn round_cone(p: Vec3, a: Vec3, ra: f32, b: Vec3, rb: f32) -> f32 {
    let along = b - a;
    let t = ((p - a).dot(along) / along.length_squared()).clamp(0.0, 1.0);
    (p - a - along * t).length() - (ra + (rb - ra) * t)
}

/// Half the face's width, how far forward it comes in the middle, where from front to back it
/// is widest, and how square it is, at one height.
#[derive(Clone, Copy)]
struct Slice {
    half: f32,
    front: f32,
    middle: f32,
    square: f32,
    neck: f32,
    throat: f32,
}

/// The head: skull, face, neck and ears, as a solid.
struct Head {
    slices: Vec<Slice>,
}

const FOOT: f32 = 170.0;
const CHIN: f32 = 284.0;

impl Head {
    /// Its slices, read off photographs from the front and the side.
    fn carved() -> Self {
        let half = [(284.0, 34.0), (290.0, 39.5), (300.0, 47.5), (310.0, 54.5), (320.0, 60.5), (330.0, 65.5), (340.0, 69.0), (350.0, 71.7), (365.0, 74.2), (380.0, 75.5), (400.0, 76.0), (420.0, 76.0), (440.0, 75.5), (460.0, 73.5), (480.0, 68.0), (500.0, 56.0)];
        let front = [(284.0, 101.5), (296.0, 102.0), (308.0, 102.0), (325.0, 101.5), (345.0, 97.5), (360.0, 93.5), (380.0, 90.0), (400.0, 87.0), (415.0, 86.0), (430.0, 84.0), (445.0, 81.5), (460.0, 77.0), (480.0, 65.0), (500.0, 45.0)];
        let middle = [(284.0, 44.0), (300.0, 28.0), (320.0, 8.0), (340.0, -4.0), (370.0, -8.0), (400.0, -8.0), (450.0, -12.0)];
        let square = [(284.0, 1.9), (300.0, 1.9), (330.0, 1.95), (360.0, 2.05), (390.0, 2.15), (430.0, 2.2), (460.0, 2.2)];
        let neck = [(170.0, 66.0), (190.0, 58.0), (210.0, 54.0), (240.0, 52.0), (265.0, 53.0), (290.0, 55.0), (330.0, 40.0)];
        let throat = [(170.0, 24.0), (186.0, 19.0), (199.0, 20.0), (230.0, 26.0), (261.0, 33.0), (272.0, 37.0), (290.0, 40.0)];
        let slices = (0..=1400)
            .map(|i| {
                let y = FOOT + i as f32 * 0.25;
                Slice { half: between(&half, y), front: between(&front, y), middle: between(&middle, y), square: between(&square, y), neck: between(&neck, y), throat: between(&throat, y) }
            })
            .collect();
        Self { slices }
    }

    fn slice(&self, y: f32) -> Slice {
        let at = ((y - FOOT) * 4.0).clamp(0.0, self.slices.len() as f32 - 1.001);
        let (i, t) = (at as usize, at.fract());
        let (a, b) = (self.slices[i], self.slices[i + 1]);
        let mix = |a: f32, b: f32| a + (b - a) * t;
        Slice { half: mix(a.half, b.half), front: mix(a.front, b.front), middle: mix(a.middle, b.middle), square: mix(a.square, b.square), neck: mix(a.neck, b.neck), throat: mix(a.throat, b.throat) }
    }

    /// The skull and jaw with no features, as if of soap.
    fn block(&self, p: Vec3) -> f32 {
        let s = self.slice(p.y.max(CHIN));
        let deep = p.z - s.middle;
        let reach = if deep > 0.0 { s.front - s.middle } else { 95.0 };
        let (u, v) = (p.x.abs() / s.half, deep.abs() / reach);
        let far = (u.powf(s.square) + v.powf(s.square)).powf(1.0 / s.square);
        let side = if far < 0.05 { -s.half } else { (1.0 - 1.0 / far) * Vec2::new(p.x, deep).length() };
        // The jaw is cut off underneath, higher toward the ear.
        let under = 278.5 + (34.0 - p.z).max(0.0) * 0.42 + (p.x / 45.0).powi(2) * 13.0 - p.y;
        soft_max(side, under, 22.0)
    }

    fn neck(&self, p: Vec3) -> f32 {
        let s = self.slice(p.y);
        let (u, deep) = (p.x / s.neck, p.z + 24.0);
        let v = deep / if deep > 0.0 { s.throat + 24.0 } else { 40.0 };
        let far = (u * u + v * v).sqrt().max(0.05);
        // Two fine creases that dip toward the front.
        let dip = p.y - p.x.abs() * 0.24;
        let crease = |y: f32| (-((dip - y) / 2.4).powi(2)).exp();
        (1.0 - 1.0 / far) * Vec2::new(p.x, deep).length() + (crease(263.0) + crease(251.0)) * 0.75
    }

    /// How far the sculptor has raised the face over the block, or cut into it.
    fn relief(&self, x: f32, y: f32) -> f32 {
        let mut h = 0.0;
        // The hollows under the brow and beside the nose, and the eye's own roundness in them.
        h -= 1.3 * swell(x, y, (30.0, 413.0), (17.0, 9.0));
        h -= 6.0 * swell(x, y, (17.0, 402.0), (7.0, 10.5));
        h += 3.2 * swell(x, y, (37.0, 400.0), (16.0, 11.0));
        h -= 2.0 * swell(x, y, (36.0, 385.0), (18.0, 6.5));
        h += 0.5 * swell(x, y, (34.0, 427.0), (22.0, 6.0));
        // The fold over the upper lid.
        if (26.0..58.0).contains(&x) {
            let fold = 415.4 - ((x - 36.0) / 17.0).powi(2) * 6.0;
            h -= 1.0 * (-((y - fold) / 1.6).powi(2)).exp() * smoothstep(22.0, 32.0, x) * (1.0 - smoothstep(48.0, 58.0, x));
        }
        // Cheekbones, and the plane that runs down from them.
        h += 3.6 * swell(x, y, (44.0, 372.0), (17.0, 14.0));
        h -= 2.6 * swell(x, y, (38.0, 333.0), (11.0, 16.0));
        // The mouth stands out a little on the teeth, and dimples at its corners.
        h += 13.0 * swell(x, y, (0.0, 335.0), (18.5, 13.5));
        h -= 3.0 * swell(x, y, (29.0, 325.5), (4.2, 5.0));
        // The groove from nose to lip, with its two soft edges.
        h -= 0.9 * swell(x, y, (0.0, 342.0), (2.8, 4.6));
        h += 0.7 * swell(x, y, (6.0, 341.0), (2.4, 5.0));
        // Under the lip, and the chin.
        h -= 1.6 * swell(x, y, (0.0, 309.5), (13.0, 4.0));
        h += 2.6 * swell(x, y, (0.0, 295.0), (19.0, 9.0));
        h + self.lips(x, y)
    }

    fn lips(&self, x: f32, y: f32) -> f32 {
        let u = x / 26.8;
        if u >= 1.08 || !(306.0..344.0).contains(&y) {
            return 0.0;
        }
        let u1 = u.min(1.0);
        let line = 324.6 + 1.1 * swell(u, 0.0, (0.42, 0.0), (0.22, 1.0)) + 0.9 * u1.powi(4);
        let top = line + 0.4 + 12.2 * (1.0 - u1.powf(2.3)).max(0.0).powf(0.8) - 1.7 * swell(u, 0.0, (0.0, 0.0), (0.12, 1.0));
        let low = line - 0.4 - 12.4 * (1.0 - u1.powf(2.5)).max(0.0).powf(0.75);
        let ends = 1.0 - smoothstep(0.72, 1.06, u);
        let mut h = 0.0;
        if y >= line {
            let s = (y - line) / (top - line);
            // Rolls out of the mouth quickly, then slopes gently back to a crisp edge.
            let roll = (1.0 - (1.0 - (s / 0.42).min(1.0)).powi(2)) * 3.3;
            let body = roll - 1.0 * smoothstep(0.4, 1.0, s);
            h += body * (1.0 - smoothstep(0.96, 1.12, s));
        } else {
            let s = (line - y) / (line - low);
            let roll = (1.0 - (1.0 - (s / 0.45).min(1.0)).powi(2)) * 4.6;
            h += (roll - 2.4 * smoothstep(0.5, 1.0, s)) * (1.0 - smoothstep(0.92, 1.16, s));
        }
        // The line of the mouth itself.
        h -= 1.7 * (-((y - line) / 1.25).powi(2)).exp() * (1.0 - smoothstep(0.98, 1.08, u));
        h * ends.max(0.12) 
    }

    fn nose(&self, p: Vec3) -> f32 {
        let q = Vec3::new(p.x, p.y, p.z);
        // Narrow along the ridge, wider toward the tip.
        let ridge = round_cone(q * Vec3::new(1.22, 1.0, 1.0), Vec3::new(0.0, 420.0, 71.5), 9.0, Vec3::new(0.0, 368.0, 105.5), 10.0);
        let tip = ellipsoid(q, Vec3::new(0.0, 362.5, 113.0), Vec3::new(12.0, 10.5, 12.3));
        let wing = ellipsoid(q, Vec3::new(11.2, 357.5, 104.0), Vec3::new(6.2, 7.6, 11.0));
        let post = round_cone(q * Vec3::new(0.72, 1.0, 1.0), Vec3::new(0.0, 358.0, 114.0), 5.6, Vec3::new(0.0, 353.2, 105.0), 5.8);
        let body = soft_min(soft_min(ridge, tip, 9.0), post, 7.0);
        let nose = soft_min(body, wing, 6.5);
        let hole = ellipsoid(q, Vec3::new(9.0, 349.4, 109.0), Vec3::new(4.0, 5.2, 6.0));
        soft_max(nose, -hole, 2.2)
    }

    /// Where the eye is open, less than nought.
    fn open(x: f32, y: f32) -> f32 {
        let (low, high) = lids(x);
        if !(EYE_IN..=EYE_OUT).contains(&x) {
            return 5.0;
        }
        (low - y).max(y - high)
    }

    /// The face and neck. `whole` leaves out the openings of the eyes.
    fn away(&self, p: Vec3, whole: bool) -> f32 {
        let q = Vec3::new(p.x.abs(), p.y, p.z);
        let rough = self.block(q);
        let throat = if q.y < 340.0 { self.neck(q) } else { 60.0 };
        if rough.min(throat) > 34.0 {
            return rough.min(throat) - 16.0;
        }
        let mut raised = 0.0;
        if q.z > 10.0 {
            raised = self.relief(q.x, q.y) * smoothstep(10.0, 45.0, q.z);
            if !whole && Self::open(q.x, q.y) < 0.6 {
                raised -= 4.5;
            }
        }
        let mut d = self.block(q - Vec3::Z * raised);
        if (335.0..440.0).contains(&q.y) && q.x < 40.0 && q.z > 50.0 {
            // The root of the nose melts into the brow, its wings meet the cheek in a crease.
            let k = 3.5 + 8.5 * smoothstep(366.0, 405.0, q.y);
            d = soft_min(d, self.nose(q), k);
        }
        soft_min(d, throat, 16.0)
    }

    /// Where a level line from the head's middle comes out of the face: `turn` in degrees from
    /// straight ahead.
    fn onto(&self, turn: f32, y: f32) -> Vec3 {
        let (sin, cos) = turn.to_radians().sin_cos();
        let at = |r: f32| Vec3::new(r * sin, y, r * cos);
        let mut r = 135.0;
        while r > 20.0 && self.away(at(r), true) > 0.0 {
            r -= 2.0;
        }
        let (mut out, mut inside) = (r + 2.0, r);
        for _ in 0..12 {
            let mid = (out + inside) * 0.5;
            if self.away(at(mid), true) > 0.0 { out = mid } else { inside = mid }
        }
        at(out)
    }

    /// The turn at which the face is so far across.
    fn turn(&self, x: f32, y: f32) -> f32 {
        let mut turn = (x / 80.0).atan();
        for _ in 0..5 {
            let r = Vec2::new(self.onto(turn.to_degrees(), y).x, self.onto(turn.to_degrees(), y).z).length();
            turn = (x / r).clamp(-0.999, 0.999).asin();
        }
        turn.to_degrees()
    }

    fn normal(&self, p: Vec3) -> Vec3 {
        let f = |d: Vec3| self.away(p + d, true) - self.away(p - d, true);
        Vec3::new(f(Vec3::X), f(Vec3::Y), f(Vec3::Z)).normalize_or(Vec3::Z)
    }
}

/// How far across the eye's opening begins and ends.
const EYE_IN: f32 = 20.5;
const EYE_OUT: f32 = 55.0;

/// The lower and upper lid's edge, so far across.
fn lids(x: f32) -> (f32, f32) {
    let low = [(20.5, 394.2), (25.0, 393.6), (34.0, 393.4), (44.0, 394.6), (55.0, 398.0)];
    let high = [(20.5, 394.8), (22.5, 399.0), (27.0, 404.2), (34.0, 407.4), (40.0, 407.0), (47.0, 403.7), (55.0, 398.2)];
    (between(&low, x), between(&high, x))
}

fn v3(x: f32, y: f32, z: f32) -> Vec3 {
    Vec3::new(x, y, z)
}

/// A place on a curve through places, each at its own mark.
fn through(marks: &[(f32, Vec3)], at: f32) -> Vec3 {
    let one = |k: fn(Vec3) -> f32| between(&marks.iter().map(|(m, p)| (*m, k(*p))).collect::<Vec<_>>(), at);
    v3(one(|p| p.x), one(|p| p.y), one(|p| p.z))
}

/// A place on a smooth line through places, one to each whole number.
fn flowing(marks: &[Vec3], at: f32) -> Vec3 {
    let last = marks.len() as i32 - 1;
    let i = (at.floor() as i32).clamp(0, last - 1);
    let t = at - i as f32;
    let p = |k: i32| marks[(i + k).clamp(0, last) as usize];
    let (a, b, c, d) = (p(-1), p(0), p(1), p(2));
    b + (c - a) * 0.5 * t + (a - b * 2.5 + c * 2.0 - d * 0.5) * t * t + (b * 1.5 - a * 0.5 - c * 1.5 + d * 0.5) * t * t * t
}

/// A quarter turn from one end to another, `full` how far it bulges past a straight line:
/// what is left of the first end and what there is of the second.
fn quarter(t: f32, full: f32) -> (f32, f32) {
    let (sin, cos) = (t.clamp(0.0, 1.0) * TAU * 0.25).sin_cos();
    (cos.max(0.0).powf(2.0 / full), sin.max(0.0).powf(2.0 / full))
}

/// The headcloth. Its stripes are counted from the middle of the crown outward: seven to the
/// corner of the fold, eight more down its edge to the tip of the wing, and then the finer ones
/// of the lappet before the shoulder.
struct Cloth<'a> {
    head: &'a Head,
}

const CORNER: f32 = 7.0;
const TIP: f32 = 15.0;
const HEM: f32 = 31.0;

impl Cloth<'_> {
    /// The fold's edge: over the crown to the corner, and down to the wing's tip.
    fn edge(s: f32) -> Vec3 {
        if s < CORNER {
            through(&[(-1.0, v3(-20.0, 530.0, -78.0)), (0.0, v3(0.0, 531.0, -78.0)), (1.0, v3(20.0, 530.0, -78.0)), (2.0, v3(40.0, 527.0, -79.0)), (3.0, v3(59.5, 521.5, -80.0)), (4.0, v3(78.0, 514.5, -82.0)), (5.0, v3(95.5, 507.0, -84.0)), (6.0, v3(111.5, 500.0, -86.0)), (7.0, v3(126.0, 493.0, -88.0))], s)
        } else {
            through(&[(7.0, v3(126.0, 493.0, -88.0)), (9.0, v3(143.0, 440.0, -90.0)), (11.0, v3(161.5, 385.0, -92.0)), (13.0, v3(180.0, 330.0, -94.0)), (15.0, v3(196.0, 273.0, -96.0))], s)
        }
    }

    /// Where the stripes begin along the top of the browband.
    fn brow(&self, s: f32) -> Vec3 {
        let turn = between(&[(0.0, 0.0), (1.0, 10.0), (2.0, 20.5), (3.0, 31.5), (4.0, 43.5), (5.0, 58.0), (6.0, 77.0), (7.0, 104.0)], s);
        let p = self.head.onto(turn, Self::band_top(turn));
        p + v3(p.x, 0.0, p.z).normalize() * 1.6
    }

    fn band_top(turn: f32) -> f32 {
        between(&[(0.0, 459.0), (20.0, 457.0), (40.0, 450.0), (58.0, 442.0), (77.0, 433.0), (104.0, 424.0)], turn)
    }

    /// The front of the cloth over the head, from the browband to the fold's edge.
    fn hood(&self, s: f32, t: f32) -> Vec3 {
        let (from, to) = (self.brow(s), Self::edge(s));
        let full = between(&[(0.0, 2.25), (4.0, 2.2), (5.5, 1.95), (7.0, 1.45)], s);
        let (left, there) = quarter(t, full);
        v3(from.x + (to.x - from.x) * there, from.y + (to.y - from.y) * there, to.z + (from.z - to.z) * left)
    }

    /// The cloth behind the fold's edge, gathered in at the nape.
    fn back(s: f32, t: f32) -> Vec3 {
        let from = Self::edge(s);
        let (sin, cos) = (s / TIP * 1.75).sin_cos();
        let to = v3(25.0 * sin, 284.0 + 20.0 * cos, -246.0);
        let (left, there) = quarter(t, 2.12);
        v3(to.x + (from.x - to.x) * left, to.y + (from.y - to.y) * left, from.z + (to.z - from.z) * there)
    }

    /// Where the wing meets what is behind the ear and jaw, at a height.
    fn root(&self, y: f32) -> Vec3 {
        let below = |y: f32| v3(between(&[(273.0, 53.0), (290.0, 57.0), (310.0, 62.0), (330.0, 67.0), (345.0, 70.0), (400.0, 72.0), (424.0, 75.0)], y), y, between(&[(273.0, -17.0), (290.0, -25.0), (310.0, -31.0), (345.0, -36.0), (400.0, -34.0), (424.0, -24.0)], y));
        let ear = self.brow(CORNER);
        if y <= ear.y {
            return below(y).lerp(ear, smoothstep(ear.y - 24.0, ear.y, y));
        }
        let (mut low, mut high) = (0.0, 1.0);
        for _ in 0..14 {
            let mid = (low + high) * 0.5;
            if self.hood(CORNER, mid).y < y { low = mid } else { high = mid }
        }
        self.hood(CORNER, low)
    }

    /// The front of the wing, from behind the ear out to the fold's edge; then the lappet.
    fn wing(&self, s: f32, t: f32) -> Vec3 {
        if s <= TIP {
            let to = Self::edge(s);
            let from = self.root(to.y);
            let mut p = from.lerp(to, t);
            p += v3(0.35, 0.0, 0.94) * (t * TAU * 0.5).sin() * 5.0 * smoothstep(CORNER, CORNER + 2.0, s);
            return p;
        }
        let row = 273.0 + (62.0 - 273.0) * (s - TIP) / (HEM - TIP);
        let inner = 53.0 + 1.5 * smoothstep(273.0, 200.0, row);
        let x = inner + (Self::hem(row) - inner) * t;
        let y = row + 5.0 * (1.0 - t) * smoothstep(TIP, TIP + 4.0, s) - 2.0 * smoothstep(TIP, TIP + 4.0, s);
        v3(x, y, Self::fall(x, row))
    }

    /// How far across the lappet reaches at a height.
    fn hem(y: f32) -> f32 {
        between(&[(60.0, 58.0), (62.0, 64.0), (68.0, 79.0), (81.0, 98.0), (100.0, 113.0), (125.0, 125.0), (165.0, 132.0), (205.0, 140.0), (236.0, 158.0), (250.0, 171.0), (262.0, 185.0), (273.0, 196.0)], y)
    }

    /// How far forward the lappet lies on the chest.
    fn fall(x: f32, y: f32) -> f32 {
        let ridge = between(&[(60.0, 75.0), (102.0, 63.0), (150.0, 47.0), (199.0, 30.0), (230.0, 23.0), (250.0, 13.0), (273.0, -10.5)], y);
        let bend = between(&[(60.0, 0.0045), (102.0, 0.0043), (150.0, 0.0041), (199.0, 0.0041), (230.0, 0.0037), (250.0, 0.0033), (273.0, 0.00223)], y);
        ridge - bend * x * x
    }
}

/// The broad collar: `a` from the middle of the chest round to the shoulder, `r` from the neck
/// out to its border.
fn collar(a: f32, r: f32) -> Vec3 {
    let from = through(&[(-0.2, v3(-40.0, 201.0, 10.0)), (0.0, v3(0.0, 199.0, 21.0)), (0.2, v3(40.0, 201.0, 10.0)), (0.4, v3(70.0, 208.0, -12.0)), (0.6, v3(88.0, 218.0, -36.0)), (0.8, v3(97.0, 228.0, -56.0)), (1.0, v3(104.0, 238.0, -70.0))], a);
    let to = through(&[(-0.15, v3(-52.0, 5.0, 50.0)), (0.0, v3(0.0, 3.0, 66.0)), (0.15, v3(52.0, 5.0, 50.0)), (0.3, v3(99.0, 15.0, 14.0)), (0.45, v3(138.0, 36.0, -22.0)), (0.6, v3(165.0, 66.0, -50.0)), (0.75, v3(181.0, 104.0, -74.0)), (0.9, v3(188.5, 150.0, -95.0)), (1.0, v3(190.0, 199.0, -112.0))], a);
    let (sin, cos) = (a * 1.3).sin_cos();
    let out = between(&[(0.0, 18.0), (0.5, 21.0), (0.8, 17.0), (1.0, 13.0)], a);
    from.lerp(to, r) + v3(sin, 0.0, cos) * out * (r.max(0.0).powf(1.5) * TAU * 0.5).sin()
}

/// The plate over the shoulders and down the back: `u` from the spine to the arch over the
/// shoulder, `v` from under the headcloth to its border.
fn plate(u: f32, v: f32) -> Vec3 {
    let (side, u) = (if u < 0.0 { -1.0 } else { 1.0 }, u.abs());
    let from = through(&[(-0.2, v3(-62.0, 278.0, -226.0)), (0.0, v3(0.0, 279.0, -238.0)), (0.2, v3(62.0, 278.0, -226.0)), (0.4, v3(112.0, 276.0, -196.0)), (0.6, v3(146.0, 272.0, -160.0)), (0.8, v3(164.0, 264.0, -128.0)), (1.0, v3(172.0, 254.0, -106.0))], u);
    let to = plate_edge(u);
    let mut p = from.lerp(to, v);
    // It falls steeply at first, then leans out over the back.
    let lie = smoothstep(0.75, 0.4, u);
    p += v3(p.x * 0.05, 1.0, 0.45) * (v * TAU * 0.5).sin() * 9.0 * lie;
    v3(p.x * side, p.y, p.z)
}

/// The border of the plate: along the bottom to its corner, then up over the shoulder.
fn plate_edge(u: f32) -> Vec3 {
    if u < 0.45 {
        through(&[(-0.22, v3(-76.0, 42.0, -351.0)), (0.0, v3(0.0, 40.0, -353.0)), (0.22, v3(76.0, 42.0, -351.0)), (0.45, v3(146.0, 50.0, -342.0))], u)
    } else {
        through(&[(0.45, v3(146.0, 50.0, -342.0)), (0.55, v3(153.0, 118.0, -315.0)), (0.67, v3(164.0, 188.0, -268.0)), (0.78, v3(173.0, 227.0, -220.0)), (0.89, v3(180.0, 240.0, -178.0)), (1.0, v3(185.0, 236.0, -140.0))], u)
    }
}

/// The mask in pieces, by what they are made of.
#[derive(Default)]
struct Parts {
    gold: Mesh,
    /// The face, neck and ears, of the paler gold and more softly polished.
    face: Mesh,
    glass: Mesh,
    /// The plate at the back, whose signs are in its own pictures.
    plate: Mesh,
}

impl Parts {
    fn make(fine: bool) -> Self {
        let mut parts = Self::default();
        let head = Head::carved();
        parts.face(&head, if fine { 1.55 } else { 3.4 });
        let coarse = if fine { 1 } else { 2 };
        parts.eyes(&head, coarse);
        parts.ears(if fine { 1.85 } else { 3.4 });
        parts.cloth(&head, coarse);
        parts.collar(coarse);
        parts.shoulders(coarse);
        parts.queue(coarse);
        parts.brow(&head, if fine { 1.7 } else { 3.2 }, coarse);
        parts.beard(coarse);
        // Beaten metal is never quite flat, the cloth's less than the face's.
        for (mesh, sway) in [(&mut parts.gold, 0.026), (&mut parts.face, 0.006), (&mut parts.plate, 0.045)] {
            for v in &mut mesh.vertices {
                let p = Vec3::from(v.position);
                let lean = |fine: f32, seed: u32| v3(gradient3(p * fine, seed), gradient3(p * fine, seed + 1), gradient3(p * fine, seed + 2));
                v.normal = (Vec3::from(v.normal) + (lean(0.075, 901) + lean(0.19, 904) * 0.6) * sway).normalize_or(Vec3::Y).into();
            }
        }
        for mesh in [&mut parts.gold, &mut parts.face, &mut parts.glass] {
            for v in &mut mesh.vertices {
                v.uv = v.uv.map(|c| c * 0.001 / GOLD_ACROSS);
            }
        }
        for mesh in [&mut parts.gold, &mut parts.face, &mut parts.glass, &mut parts.plate] {
            for v in &mut mesh.vertices {
                v.position = v.position.map(|c| c * 0.001);
            }
        }
        parts
    }

    /// A strip of inlay laid along the face, standing a little proud: its middle as turns from
    /// straight ahead and heights, and half its width at each.
    fn ribbon(&mut self, head: &Head, line: &[(f32, f32, f32)], steps: u32, lift: f32, color: Vec3) {
        let settle = |mut p: Vec3, n: Vec3| {
            for _ in 0..4 {
                p -= n * head.away(p, true) * 0.9;
            }
            p
        };
        let last = (line.len() - 1) as f32;
        let across = [(-1.0, -0.9), (-0.94, 0.55), (-0.5, 0.92), (0.0, 1.0), (0.5, 0.92), (0.94, 0.55), (1.0, -0.9)];
        let row = |t: f32| {
            let at = |k: fn(&(f32, f32, f32)) -> f32, t: f32| between(&line.iter().enumerate().map(|(i, p)| (i as f32, k(p))).collect::<Vec<_>>(), t * last);
            let middle = |t: f32| head.onto(at(|p| p.0, t), at(|p| p.1, t));
            let (p, wide) = (middle(t), at(|p| p.2, t));
            let along = (middle((t + 0.02).min(1.0)) - middle((t - 0.02).max(0.0))).normalize_or(Vec3::Y);
            let n = head.normal(p);
            let side = n.cross(along).normalize_or(Vec3::Y);
            across.map(|(w, up)| settle(p - side * w * wide, n) + n * up * lift)
        };
        let rows: Vec<[Vec3; 7]> = (0..=steps).map(|i| row(i as f32 / steps as f32)).collect();
        let mut strip = sheet(6, steps, |u, v| (rows[(v * steps as f32).round() as usize][(u * 6.0).round() as usize], Vec2::ZERO));
        // Its two ends, shut.
        for (row, turned) in [(0, true), (steps, false)] {
            let first = row * 7;
            for i in 1..6 {
                strip.indices.extend(if turned { [first, first + i + 1, first + i] } else { [first, first + i, first + i + 1] });
            }
        }
        tint(&mut strip, color);
        self.glass.append(&both(&strip), Mat4::IDENTITY);
    }

    /// Eyes of quartz and obsidian, their painted edges and the brows, of lapis.
    fn eyes(&mut self, head: &Head, coarse: u32) {
        let turned = |points: &[(f32, f32, f32)]| points.iter().map(|(x, y, w)| (head.turn(*x, *y), *y, *w)).collect::<Vec<_>>();
        let mut brow = turned(&[(12.5, 422.6, 2.0), (15.0, 424.2, 2.9), (23.0, 428.9, 3.3), (34.0, 432.2, 3.5), (46.0, 430.6, 3.4), (56.0, 424.4, 3.3), (64.0, 416.6, 3.2)]);
        brow.push((71.0, 407.6, 3.0));
        self.ribbon(head, &brow, 40 / coarse, 1.0, LAPIS);
        let mut upper: Vec<(f32, f32, f32)> = [(17.8f32, 0.9f32), (19.6, 1.5), (23.0, 1.9), (28.0, 2.1), (34.0, 2.2), (40.0, 2.2), (47.0, 2.1), (54.0, 2.1)].map(|(x, w)| (x, if x < EYE_IN { 394.0 + (x - 17.8) * 1.6 } else { lids(x).1 + w * 0.95 }, w)).to_vec();
        upper = turned(&upper);
        upper.extend([(48.5, 398.6, 2.5), (57.0, 397.4, 2.9), (67.0, 395.6, 3.2)]);
        self.ribbon(head, &upper, 48 / coarse, 1.0, LAPIS);
        let lower: Vec<(f32, f32, f32)> = [(18.0f32, 0.8f32), (20.0, 1.3), (24.0, 1.5), (30.0, 1.5), (37.0, 1.5), (46.0, 1.5), (53.0, 1.4), (58.0, 0.5)].map(|(x, w)| (x, lids(x.clamp(EYE_IN, EYE_OUT)).0 - w * 0.95, w)).to_vec();
        self.ribbon(head, &turned(&lower), 32 / coarse, 0.9, LAPIS);

        let middle = Vec2::new(35.8, 400.6);
        // The ball lies just under where the lids would close over it.
        let place = |x: f32, y: f32| {
            let p = head.onto(head.turn(x, y), y);
            p - head.normal(p) * 1.3
        };
        let mut white = sheet(30 / coarse, 10 / coarse, |u, v| {
            let x = EYE_IN - 0.8 + (EYE_OUT - EYE_IN + 1.6) * u;
            let (low, high) = lids(x.clamp(EYE_IN, EYE_OUT));
            (place(x, low - 1.0 + (high - low + 2.0) * v), Vec2::ZERO)
        });
        let round = |p: [f32; 3]| Vec3::new((p[0] - 33.0) / 30.0, (p[1] - 400.0) / 24.0, 1.0).normalize().into();
        for v in &mut white.vertices {
            let x = v.position[0];
            let red = 0.75 * (1.0 - smoothstep(21.0, 26.5, x)) + 0.6 * smoothstep(49.0, 54.5, x);
            v.normal = round(v.position);
            v.color = Vec3::new(0.72, 0.68, 0.61).lerp(Vec3::new(0.42, 0.07, 0.05), red).into();
        }
        // The dark of the eye, a disc a hair's breadth proud of the white.
        let rings = [0.0, 0.55, 0.93, 1.0];
        let mut dark = sheet(36 / coarse, 3, |u, v| {
            let way = Vec2::from_angle(-u * TAU) * rings[(v * 3.0).round() as usize] * 9.1;
            (place(middle.x + way.x, middle.y + way.y) + Vec3::Z * if v > 0.99 { -0.1 } else { 0.35 }, Vec2::ZERO)
        });
        tint(&mut dark, OBSIDIAN);
        dark.vertices.iter_mut().for_each(|v| v.normal = round(v.position));
        for mesh in [white, dark] {
            self.glass.append(&both(&mesh), Mat4::IDENTITY);
        }
    }

    fn ears(&mut self, step: f32) {
        // The ear's own ways: toward its back, up it, and out of it.
        let (back, out) = (Vec3::new(0.44, 0.0, -0.90), Vec3::new(0.90, 0.0, 0.44));
        let lean = Quat::from_axis_angle(out, -0.22);
        let (back, up) = (lean * back, lean * Vec3::Y);
        let at = Vec3::new(83.5, 386.5, -26.0);
        let laid = |p: Vec3| (p - at).dot(back);
        let mut mesh = fitted(Vec3::new(62.0, 338.0, -62.0), Vec3::new(108.0, 434.0, 10.0), step, |p| ear(laid(p), (p - at).dot(up), (p - at).dot(out)));
        for v in &mut mesh.vertices {
            let (p, n) = (Vec3::from(v.position), Vec3::from(v.normal));
            let open = [2.5f32, 6.0, 11.0].iter().map(|d| { let q = p + n * *d - at; (ear(q.dot(back), q.dot(up), q.dot(out)) / d).clamp(0.0, 1.0) }).sum::<f32>() / 3.0;
            v.color = deepened(PALE, open).into();
            v.uv = [(p - at).dot(back), p.y];
        }
        // Its back lies against the cloth.
        let mesh = without_faces(&mesh, |n| n.dot(out) < -0.35);
        self.face.append(&both(&mesh), Mat4::IDENTITY);
    }

    /// Bands side by side over a surface, gold standing over glass: each from and to a count
    /// across. `place` gives the surface at a count and a part of the way along; to its front
    /// counts go up leftward of the way along, or rightward if `turned`.
    fn bands(&mut self, bands: &[(f32, f32, Option<Vec3>)], along: u32, high: f32, turned: bool, place: &dyn Fn(f32, f32) -> Vec3) {
        for (i, (from, to, glass)) in bands.iter().enumerate() {
            let rows: &[(f32, f32)] = if glass.is_some() { &[(0.0, -0.75), (0.5, -0.3), (1.0, -0.75)] } else { &[(0.0, -1.0), (0.03, 0.42), (0.5, 0.62), (0.97, 0.42), (1.0, -1.0)] };
            let across = rows.len() as u32 - 1;
            let mut strip = sheet(across, along, |u, t| {
                let (part, up) = rows[(u * across as f32).round() as usize];
                let part = if turned { 1.0 - part } else { part };
                let s = from + (to - from) * part;
                let p = place(s, t);
                let e = 0.02;
                let (ta, tb) = ((t - e).max(0.0), (t + e).min(1.0));
                let n = (place(s, tb) - place(s, ta)).cross(place(s + e, t) - place(s - e, t)).normalize_or(Vec3::Z);
                let n = if turned { n } else { -n };
                (p + n * up * high, Vec2::new(part * 14.0 + i as f32 * 31.7, 0.0))
            });
            let row = across + 1;
            let mut gone = 0.0;
            for j in 0..=along {
                let first = (j * row) as usize;
                if j > 0 {
                    gone += Vec3::from(strip.vertices[first + 1].position).distance(strip.vertices[first + 1 - row as usize].position.into());
                }
                for k in 0..row as usize {
                    let v = &mut strip.vertices[first + k];
                    v.uv[1] = gone + i as f32 * 17.3;
                    v.color = match glass {
                        Some(color) => (*color * (0.8 + 0.45 * unit(mix(i as u32 * 97 + (gone / 46.0) as u32)))).into(),
                        None => deepened(GOLD, if rows[k].1 < 0.0 { 0.35 } else { 0.97 }).into(),
                    };
                }
            }
            if glass.is_some() { &mut self.glass } else { &mut self.gold }.append(&strip, Mat4::IDENTITY);
        }
    }

    /// A gold wire or rim along a line of places.
    fn wire(&mut self, points: &[Vec3], radius: f32, sides: u32) {
        let mut wire = tube(points, radius, sides);
        tint(&mut wire, deepened(GOLD, 0.9));
        self.gold.append(&wire, Mat4::IDENTITY);
    }

    fn cloth(&mut self, head: &Head, coarse: u32) {
        let cloth = Cloth { head };
        let stripes = |from: f32, to: f32| {
            let mut bands: Vec<(f32, f32, Option<Vec3>)> = Vec::new();
            let mut s = from;
            while s < to - 0.01 {
                bands.push(((s - 0.27).max(from.min(-CORNER)), s + 0.27, None));
                bands.push((s + 0.27, s + 0.73, Some(BLUE)));
                s += 1.0;
            }
            bands.push((to - 0.27, to, None));
            bands
        };
        let half = |s: f32, p: Vec3| if s < 0.0 { v3(-p.x, p.y, p.z) } else { p };
        let mut over = stripes(-CORNER, CORNER);
        over[0].0 = -CORNER;
        self.bands(&over, 26 / coarse, 1.0, false, &|s, t| half(s, cloth.hood(s.abs().min(CORNER), t)));
        let mut behind = stripes(-TIP, TIP);
        behind[0].0 = -TIP;
        self.bands(&behind, 26 / coarse, 1.0, false, &|s, t| half(s, Cloth::back(s.abs().min(TIP), t)));
        let mut side = Self::default();
        let mut down = stripes(CORNER, HEM);
        down[0].0 = CORNER;
        side.bands(&down, 14 / coarse, 1.0, false, &|s, t| cloth.wing(s.clamp(CORNER, HEM), t));
        // The plain hem inside, and the edge all round.
        let hem: Vec<Vec3> = (0..=40 / coarse).map(|i| 345.0 + (62.0 - 345.0) * i as f32 / (40 / coarse) as f32).map(|y| if y > 273.0 { cloth.root(y) } else { cloth.wing(TIP + (273.0 - y) / (273.0 - 62.0) * (HEM - TIP), 0.0) }).collect();
        let rows = [(-7.0, -5.0), (-6.4, 0.6), (-3.0, 1.7), (1.0, 1.6), (2.2, -0.5)];
        let mut strip = sheet(4, hem.len() as u32 - 1, |u, t| {
            let (x, z) = rows[(u * 4.0).round() as usize];
            let p = hem[(t * (hem.len() - 1) as f32).round() as usize];
            (p + v3(x, 0.0, z + 0.4), Vec2::new(x, p.y))
        });
        for t in strip.indices.as_chunks_mut::<3>().0 {
            t.swap(1, 2);
        }
        smooth(&mut strip);
        tint(&mut strip, deepened(GOLD, 0.95));
        side.gold.append(&strip, Mat4::IDENTITY);
        let round: Vec<Vec3> = (0..=30 / coarse).map(|i| cloth.wing(TIP + (HEM - TIP) * i as f32 / (30 / coarse) as f32, 1.0)).chain((1..=4).map(|i| cloth.wing(HEM, 1.0 - i as f32 / 4.0) - Vec3::Y)).collect();
        side.wire(&round, 1.9, 8 / coarse);
        // Its thickness, down to the shoulder.
        let mut skirt = sheet(1, round.len() as u32 - 1, |u, t| {
            let p = round[(t * (round.len() - 1) as f32).round() as usize];
            (p - v3(0.12, 0.0, 0.9) * u * 16.0, Vec2::new(u * 16.0, p.y))
        });
        skirt.indices.as_chunks_mut::<3>().0.iter_mut().for_each(|t| t.swap(1, 2));
        smooth(&mut skirt);
        tint(&mut skirt, deepened(GOLD, 0.45));
        side.gold.append(&skirt, Mat4::IDENTITY);
        // Under the back of the cloth, a ledge in to the plate.
        let mut ledge = sheet(2, 24 / coarse, |u, t| {
            let p = Cloth::back(TIP, t);
            let far = 1.0 - 0.10 * u;
            (v3(p.x * far, p.y + 3.0 * u, -96.0 + (p.z + 96.0) * far), Vec2::new(u * 16.0, t * 200.0))
        });
        smooth(&mut ledge);
        tint(&mut ledge, deepened(GOLD, 0.4));
        side.gold.append(&ledge, Mat4::IDENTITY);
        self.gold.append(&both(&side.gold), Mat4::IDENTITY);
        self.glass.append(&both(&side.glass), Mat4::IDENTITY);
        self.browband(head, coarse);
    }

    fn browband(&mut self, head: &Head, coarse: u32) {
        let foot = |turn: f32| between(&[(0.0, 445.5), (30.0, 444.6), (42.0, 441.0), (54.0, 434.0), (66.0, 425.5), (73.0, 418.5), (76.5, 410.0), (78.0, 402.0), (79.5, 400.6), (90.0, 396.5), (96.0, 402.0), (104.0, 414.0)], turn);
        let rows = [(0.0, -0.8), (0.03, 1.7), (0.5, 2.3), (0.95, 2.1), (1.0, -0.6)];
        let steps = 84 / coarse;
        let mut band = sheet(steps, 4, |u, v| {
            let turn = (u * 2.0 - 1.0) * 104.0;
            let (part, up) = rows[(v * 4.0).round() as usize];
            let (low, high) = (foot(turn.abs()), Cloth::band_top(turn.abs()) + 1.0);
            let p = head.onto(turn, low + (high - low) * part);
            (p + v3(p.x, 0.0, p.z).normalize() * up, Vec2::new(turn * 1.4, p.y))
        });
        tint(&mut band, deepened(GOLD, 0.95));
        self.gold.append(&band, Mat4::IDENTITY);
    }

    /// Rows of cut stone and glass between gold wires, and a border of drops.
    fn collar(&mut self, coarse: u32) {
        const ROWS: [Vec3; 11] = [BLUE, CARNELIAN, BLUE, TURQUOISE, BLUE, CARNELIAN, BLUE, FELDSPAR, BLUE, CARNELIAN, BLUE];
        let ring = |i: usize| 0.035 + 0.84 * i as f32 / 11.0;
        // Nothing is laid where the lappets hide it.
        let hidden = |p: Vec3| p.y > 74.0 && p.x > 60.0 && p.x < Cloth::hem(p.y) - 9.0 || p.y > 240.0;
        let shown = |a: f32, r: f32| !hidden(collar(a, r));
        let out = |a: f32, r: f32| (collar(a + 0.01, r) - collar(a - 0.01, r)).cross(collar(a, r - 0.01) - collar(a, r + 0.01)).normalize_or(Vec3::Z);
        let mut side = Self::default();
        for (row, color) in ROWS.iter().enumerate() {
            let (top, low) = (ring(row), ring(row + 1));
            let mid = (top + low) * 0.5;
            let mut a = 0.0;
            let mut bead = 0;
            while a < 1.0 {
                let wide = if *color == CARNELIAN { 3.4 } else { 3.0 } * coarse as f32;
                let next = a + wide / (collar(a + 0.005, mid).distance(collar(a - 0.005, mid)) / 0.01);
                if shown(a, mid) && next <= 1.004 {
                    // Cut in lengths of several ribs, no two quite of a colour.
                    let own = mix(row as u32 * 7919 + bead / 7);
                    let tone = *color * (0.72 + 0.62 * unit(own)) * (0.93 + 0.14 * unit(mix(own + bead)));
                    let tone = if *color == CARNELIAN { tone.lerp(v3(0.16, 0.05, 0.06), unit(mix(own + 5)) * 0.7) } else { tone };
                    let n = out((a + next) * 0.5, mid);
                    let along = (collar(next, mid) - collar(a, mid)).normalize();
                    let first = side.glass.vertices.len() as u32;
                    for (part, up, lean) in [(0.03, -0.5, -0.9), (0.5, 0.35, 0.0), (0.97, -0.5, 0.9)] {
                        for r in [top, low] {
                            let i = vertex(&mut side.glass, collar(a + (next - a) * part, r) + n * up, (n + along * lean).normalize(), Vec2::new(a * 300.0, r * 200.0));
                            side.glass.vertices[i as usize].color = tone.into();
                        }
                    }
                    for k in [0, 2] {
                        let v = first + k;
                        side.glass.indices.extend([v, v + 1, v + 3, v, v + 3, v + 2]);
                    }
                }
                bead += 1;
                a = next;
            }
        }
        // The gold between them: wires over a ground that shows in the gaps.
        let steps = 90 / coarse;
        let line = |side: &mut Self, r: f32, wide: f32, high: f32| {
            let mut run: Vec<f32> = Vec::new();
            for i in 0..=steps + 1 {
                let a = i as f32 / steps as f32;
                if i <= steps && shown(a, r) {
                    run.push(a);
                    continue;
                }
                if run.len() > 1 {
                    let across = [(-1.0, -0.5), (-0.55, 0.8), (0.55, 0.8), (1.0, -0.5)];
                    let mut strip = sheet(3, run.len() as u32 - 1, |u, t| {
                        let (w, up) = across[(u * 3.0).round() as usize];
                        let a = run[(t * (run.len() - 1) as f32).round() as usize];
                        (collar(a, r + w * wide / 200.0) + out(a, r) * up * high, Vec2::new(w * wide, a * 420.0))
                    });
                    tint(&mut strip, deepened(GOLD, 0.92));
                    side.gold.append(&strip, Mat4::IDENTITY);
                }
                run.clear();
            }
        };
        for i in 0..=11 {
            line(&mut side, ring(i), 1.25, 1.0);
        }
        line(&mut side, 0.018, 1.6, 1.4);
        line(&mut side, 0.004, 1.6, 1.4);
        self.drops(&mut side, ring(11), coarse, &out);
        for (mine, theirs) in [(&mut self.gold, &side.gold), (&mut self.glass, &side.glass)] {
            mine.append(&both(theirs), Mat4::IDENTITY);
        }
    }

    /// The collar's border: petals with a red bead in each, and turquoise between them.
    fn drops(&mut self, side: &mut Self, top: f32, coarse: u32, out: &dyn Fn(f32, f32) -> Vec3) {
        let mut ground = sheet(60 / coarse, 2, |u, v| (collar(1.0 - u, top + (1.0 - top) * (1.0 - v)) + out(1.0 - u, 0.94) * 0.1, Vec2::new(u * 420.0, v * 20.0)));
        ground.indices.as_chunks_mut::<3>().0.iter_mut().for_each(|t| t.swap(1, 2));
        smooth(&mut ground);
        tint(&mut ground, deepened(GOLD, 0.8));
        side.gold.append(&ground, Mat4::IDENTITY);
        let mut flat = |a: f32, wide: f32, shape: &[(f32, f32)], color: Vec3, up: f32| {
            let n = out(a, 0.94);
            let middle = shape.iter().fold(Vec2::ZERO, |sum, p| sum + Vec2::from(*p)) / shape.len() as f32;
            let first = side.glass.vertices.len() as u32;
            for (i, p) in std::iter::once(middle).chain(shape.iter().map(|p| Vec2::from(*p))).enumerate() {
                let at = collar(a + p.x * wide, top + (0.985 - top) * p.y) + n * (up + if i == 0 { 0.35 } else { 0.0 });
                let k = vertex(&mut side.glass, at, n, Vec2::new(a * 300.0 + p.x, p.y));
                side.glass.vertices[k as usize].color = color.into();
            }
            let count = shape.len() as u32;
            side.glass.indices.extend((0..count).flat_map(|i| [first, first + 1 + i, first + 1 + (i + 1) % count]));
        };
        let mut a = 0.0;
        let mut which = 0u32;
        while a < 0.995 {
            let wide = 7.6 / (collar(a + 0.005, 0.94).distance(collar(a - 0.005, 0.94)) / 0.01);
            let tone = 0.75 + 0.5 * unit(mix(which + 71));
            if a == 0.0 {
                a = wide * 0.5;
            }
            flat(a, wide, &[(0.0, 0.10), (-0.24, 0.42), (-0.38, 0.78), (-0.2, 0.95), (0.2, 0.95), (0.38, 0.78), (0.24, 0.42)], v3(0.065, 0.045, 0.085) * tone, 0.5);
            let bead: Vec<(f32, f32)> = (0..8).map(|i| Vec2::from_angle(-TAU * i as f32 / 8.0)).map(|p| (p.x * 0.23, 0.76 + p.y * 0.14)).collect();
            flat(a, wide, &bead, CARNELIAN * tone * 1.2, 0.9);
            flat(a - wide * 0.5, wide, &[(-0.38, 0.06), (0.0, 0.66), (0.38, 0.06)], TURQUOISE * tone * 1.15, 0.55);
            a += wide;
            which += 1;
        }
    }

    /// The falcons' heads at the shoulders, the plate behind and the rim round it all.
    fn shoulders(&mut self, coarse: u32) {
        let shape = |inward: f32, coarse: u32| {
            sheet(72 / coarse, 26 / coarse, move |u, v| {
                // Closer together where it bends over the shoulder; both corners kept.
                let u = u * 2.0 - 1.0;
                let p = plate(u, 1.0 - v);
                let q = v3(p.x * (1.0 - inward), p.y - inward * 40.0, p.z + inward * 60.0);
                (q, Vec2::new(0.5 - p.x / SIGNS, 0.5 - (p.y - 160.0) / SIGNS))
            })
        };
        let mut outer = shape(0.0, coarse);
        for t in outer.indices.as_chunks_mut::<3>().0 {
            t.swap(1, 2);
        }
        smooth(&mut outer);
        tint(&mut outer, GOLD);
        self.plate = outer;
        let mut inner = shape(0.05, 2);
        tint(&mut inner, deepened(GOLD, 0.45));
        self.gold.append(&inner, Mat4::IDENTITY);
        // The collar's own back, seen under the shoulder from behind.
        let mut back = sheet(48 / coarse, 10, |u, v| {
            let a = u * 2.0 - 1.0;
            let p = collar(a.abs(), 0.05 + 0.94 * v);
            (v3(p.x * a.signum() * 0.97, p.y + 2.0, p.z - 4.0), Vec2::new(a * 300.0, v * 200.0))
        });
        smooth(&mut back);
        tint(&mut back, deepened(GOLD, 0.45));
        self.gold.append(&back, Mat4::IDENTITY);
        // What closes the head from below.
        let mut lid = sheet(20 / coarse, 12 / coarse, |u, v| {
            let x = (u * 2.0 - 1.0) * 160.0;
            let (back, front) = (-226.0 + 100.0 * (x / 165.0).powi(2), 2.0 - 72.0 * (x.abs() / 104.0).powf(1.15));
            (v3(x, 238.0, back + (front.max(back) - back) * v), Vec2::new(u * 300.0, v * 200.0))
        });
        smooth(&mut lid);
        tint(&mut lid, deepened(GOLD, 0.2) * 0.35);
        self.gold.append(&lid, Mat4::IDENTITY);
        let mut side = Self::default();
        side.falcon(coarse);
        self.gold.append(&both(&side.gold), Mat4::IDENTITY);
        self.glass.append(&both(&side.glass), Mat4::IDENTITY);
        // One rim right round: the collar's border, up past the falcon, over the arch and along
        // the bottom of the back.
        let count = 60 / coarse;
        let mut half: Vec<Vec3> = (0..=count).map(|i| collar(i as f32 / count as f32, 1.0)).collect();
        half.push(v3(188.5, 219.0, -128.0));
        half.extend((0..=count).map(|i| plate_edge(1.0 - i as f32 / count as f32)));
        let mut whole = half.clone();
        whole.extend(half.iter().rev().skip(1).take(half.len() - 2).map(|p| v3(-p.x, p.y, p.z)));
        let mut rim = tapered(&whole.iter().map(|p| (*p, 2.3)).collect::<Vec<_>>(), 8 / coarse, true);
        tint(&mut rim, deepened(GOLD, 0.95));
        self.gold.append(&rim, Mat4::IDENTITY);
    }

    fn falcon(&mut self, coarse: u32) {
        // Where its eye is on the patch, and the patch's size.
        const EYE: (f32, f32) = (0.62, 0.52);
        const SPAN: (f32, f32) = (86.0, 58.0);
        // `u` from its cheek, by the lappet, out to the rim; `v` from the collar up.
        let ground = |u: f32, v: f32| {
            let low = collar(1.0, 0.30 + 0.70 * u);
            let high = v3(118.0 + 66.0 * u, 268.0 - 28.0 * u * u, -62.0 - 74.0 * u);
            let mid = low.lerp(high, v);
            mid + v3(0.62, 0.35, 0.5) * (v * TAU * 0.5).sin() * 5.0
        };
        let relief = |u: f32, v: f32| {
            let eye = Vec2::new((u - EYE.0) * SPAN.0, (v - EYE.1) * SPAN.1);
            // The head's own outline, its brow, the ring of the eye and the line of the beak.
            let mass = smoothstep(1.35, 0.75, Vec2::new((eye.x + 2.0) / 27.0, (eye.y + 3.0) / 22.0).length());
            let ring = (-((eye.length() - 9.4) / 1.5).powi(2)).exp();
            let brow = (-((eye.y - 14.0 + eye.x.abs() * 0.2) / 2.2).powi(2)).exp() * smoothstep(18.0, 9.0, eye.x.abs());
            let beak = (-((eye.y + 15.5 - eye.x * 0.18) / 1.2).powi(2)).exp() * smoothstep(20.0, 8.0, (eye.x - 3.0).abs());
            4.2 * mass * smoothstep(0.0, 0.1, v) + ring * 0.9 + brow * 1.3 - beak * 1.6 + swell(eye.x, eye.y, (0.0, 0.0), (3.2, 3.2)) * 1.2
        };
        let (across, up) = (26 / coarse, 22 / coarse);
        let n = v3(0.72, 0.3, 0.62).normalize();
        let mut head = sheet(across, up, |u, v| (ground(u, v) + n * relief(u, v), Vec2::new(u * 60.0, v * 50.0)));
        smooth(&mut head);
        tint(&mut head, deepened(GOLD, 0.96));
        self.gold.append(&head, Mat4::IDENTITY);
        // The dark of its eye, and the marks before and behind it.
        for (shape, color) in [
            (arc(0.2, 6.6, 5.0, 8.4), BLUE * 0.35),
            ([(-7.0, -5.0), (-3.0, -8.6), (-5.0, -13.5), (-12.0, -19.0), (-15.0, -17.5), (-9.5, -11.0)].map(Vec2::from).to_vec(), BLUE * 0.35),
            ([(10.5, -3.0), (13.5, -1.0), (17.0, -8.0), (15.0, -11.0), (11.5, -8.0)].map(Vec2::from).to_vec(), BLUE * 0.35),
            ([(-17.0, 8.0), (-11.5, 9.0), (-12.0, 1.0), (-16.5, -3.0)].map(Vec2::from).to_vec(), BLUE * 0.35),
        ] {
            let place = |p: Vec2, up: f32| {
                let (u, v) = (EYE.0 + p.x / SPAN.0, EYE.1 + p.y / SPAN.1);
                ground(u, v) + n * (relief(u, v) + up)
            };
            // A ring is a strip from edge to edge; anything else is filled from its middle.
            let first = self.glass.vertices.len() as u32;
            let count = shape.len() as u32;
            let mut put = |p: Vec2, up: f32| {
                let k = vertex(&mut self.glass, place(p, up), n, p);
                self.glass.vertices[k as usize].color = color.into();
            };
            if count > 10 {
                shape.iter().for_each(|p| put(*p, 0.5));
                self.glass.indices.extend((0..count - 2).flat_map(|i| if i % 2 == 0 { [first + i, first + i + 1, first + i + 2] } else { [first + i + 1, first + i, first + i + 2] }));
            } else {
                let mut shape = shape;
                if (0..shape.len()).map(|i| shape[i].perp_dot(shape[(i + 1) % shape.len()])).sum::<f32>() < 0.0 {
                    shape.reverse();
                }
                put(shape.iter().sum::<Vec2>() / count as f32, 0.9);
                shape.iter().for_each(|p| put(*p, 0.45));
                self.glass.indices.extend((0..count).flat_map(|i| [first, first + 1 + i, first + 1 + (i + 1) % count]));
            }
        }
    }

    /// The cloth's end, bound round and hanging down the back.
    fn queue(&mut self, coarse: u32) {
        let mut bands: Vec<(f32, f32, Option<Vec3>)> = Vec::new();
        for i in 0..25 {
            bands.push((i as f32, i as f32 + 0.66, None));
            bands.push((i as f32 + 0.66, i as f32 + 1.0, Some(BLUE)));
        }
        bands.push((25.0, 26.0, None));
        let place = |s: f32, t: f32| {
            let v = 0.02 + 0.86 * s / 26.0;
            let p = plate(0.0, v);
            let wide = between(&[(0.0, 27.0), (1.0, 23.0), (3.0, 20.5), (20.0, 18.5), (25.3, 17.5), (26.0, 15.0)], s);
            let deep = between(&[(0.0, 18.0), (2.0, 15.0), (25.0, 14.0), (26.0, 9.0)], s);
            let (sin, cos) = ((t - 0.5) * TAU * 0.56).sin_cos();
            v3(wide * sin, p.y + 6.0 * cos, p.z - deep * cos)
        };
        self.bands(&bands, 14 / coarse, 1.1, true, &place);
        // The knot where the stripes meet, and the other end, shut.
        let mut knot = sheet(16 / coarse, 5, |u, v| {
            let (sin, cos) = ((u - 0.5) * 3.7).sin_cos();
            let low = place(0.0, u);
            (v3(28.0 * sin, 283.0 + 23.0 * cos, -243.0).lerp(low, v) - Vec3::Z * (v * TAU * 0.5).sin() * 5.0, Vec2::new(u * 60.0, v * 20.0))
        });
        let mut end = sheet(12 / coarse, 1, |u, v| (place(26.0, u).lerp(place(26.0, 0.5) + Vec3::Z * 12.0, v), Vec2::new(u * 40.0, v * 14.0)));
        for mesh in [&mut knot, &mut end] {
            smooth(mesh);
            tint(mesh, deepened(GOLD, 0.85));
            self.gold.append(mesh, Mat4::IDENTITY);
        }
    }

    /// Splits a skin between gold and glass, triangle by triangle.
    fn divided(&mut self, mesh: &Mesh, glass: impl Fn(Vec3) -> Option<Vec3>) {
        let mut parts = [Mesh::default(), Mesh::default()];
        for t in mesh.indices.as_chunks::<3>().0 {
            let middle = t.iter().map(|i| Vec3::from(mesh.vertices[*i as usize].position)).sum::<Vec3>() / 3.0;
            let color = glass(middle);
            let part = &mut parts[color.is_some() as usize];
            for i in t {
                let mut v = mesh.vertices[*i as usize];
                if let Some(color) = color {
                    v.color = color.into();
                }
                part.indices.push(part.vertices.len() as u32);
                part.vertices.push(v);
            }
        }
        self.gold.append(&welded(&parts[0]), Mat4::IDENTITY);
        self.glass.append(&welded(&parts[1]), Mat4::IDENTITY);
    }

    /// A small thing cast in the round.
    fn cast(&mut self, low: Vec3, high: Vec3, step: f32, away: impl Fn(Vec3) -> f32 + Sync, glass: impl Fn(Vec3) -> Option<Vec3>) {
        let mut mesh = fitted(low, high, step, &away);
        for v in &mut mesh.vertices {
            let (p, n) = (Vec3::from(v.position), Vec3::from(v.normal));
            let open: f32 = [2.0, 5.0].iter().map(|d| (away(p + n * *d) / d).clamp(0.0, 1.0)).sum::<f32>() / 2.0;
            v.color = deepened(GOLD, open).into();
            v.uv = [p.x + p.z, p.y];
        }
        self.divided(&mesh, glass);
    }

    /// The vulture and the cobra on the brow: the two lands' own goddesses.
    fn brow(&mut self, head: &Head, step: f32, coarse: u32) {
        // The vulture's head and bent neck.
        let bird = |p: Vec3| {
            let q = v3((p.x + 17.5).abs(), p.y, p.z);
            let slim = v3(q.x * 1.25, q.y, q.z);
            let skull = soft_min(ellipsoid(q, v3(0.0, 506.5, 85.0), v3(10.2, 9.8, 12.5)), ellipsoid(q, v3(5.0, 511.5, 90.0), v3(5.0, 3.0, 9.0)), 5.0);
            let upper = soft_min(round_cone(slim, v3(0.0, 507.0, 95.0), 7.0, v3(0.0, 505.5, 111.0), 5.0), round_cone(slim, v3(0.0, 505.0, 112.0), 4.6, v3(0.0, 498.5, 118.2), 1.1), 3.0);
            let lower = round_cone(slim, v3(0.0, 500.0, 92.0), 5.2, v3(0.0, 497.8, 110.0), 2.2);
            let mut d = soft_min(skull, soft_min(upper, lower, 1.2), 3.0);
            let ribs = 0.3 * (p.y * TAU / 5.6).sin();
            let neck = round_cone(q, v3(0.0, 499.0, 81.0), 8.6, v3(0.0, 478.0, 89.0), 8.2).min(round_cone(q, v3(0.0, 478.0, 89.0), 8.2, v3(0.0, 461.0, 90.0), 8.6)).min(round_cone(q, v3(0.0, 461.0, 90.0), 8.6, v3(0.0, 451.0, 80.0), 9.0)) + ribs;
            d = soft_min(d, neck, 5.0);
            // Its eye, ringed.
            let eye = q - v3(9.3, 508.5, 88.0);
            d = d.min(Vec2::new(Vec2::new(eye.y, eye.z).length() - 4.2, eye.x).length() - 1.0);
            d.min(ellipsoid(q, v3(8.6, 508.5, 88.0), v3(1.8, 3.5, 3.5)))
        };
        self.cast(v3(-31.0, 440.0, 66.0), v3(-4.0, 522.0, 123.0), step, bird, |p| {
            let side = (p.x + 17.5).abs();
            if Vec2::new(p.y - 508.5, p.z - 88.0).length() < 3.6 && side > 8.6 {
                Some(OBSIDIAN)
            } else if p.z > 98.5 && p.y > 501.5 - (p.z - 112.0).max(0.0) * 1.2 {
                Some(v3(0.045, 0.075, 0.16))
            } else {
                None
            }
        });

        // The cobra, reared, her hood spread flat.
        let (wide, stand) = (|y: f32| between(&[(438.0, 11.5), (450.0, 12.2), (462.0, 13.4), (475.0, 15.8), (488.0, 18.8), (500.0, 20.4), (507.0, 18.6), (513.0, 13.0), (518.0, 9.4), (526.0, 8.0)], y), |y: f32| between(&[(438.0, 90.0), (455.0, 90.5), (470.0, 87.5), (485.0, 84.5), (500.0, 83.5), (512.0, 86.0), (522.0, 92.0)], y));
        let snake = |p: Vec3| {
            let q = v3((p.x - 17.0).abs(), p.y, p.z);
            let (w, deep) = (wide(p.y), between(&[(500.0, 4.4), (515.0, 7.0)], p.y));
            let far = ((q.x / w).powf(2.6) + ((p.z - stand(p.y)).abs() / deep).powf(2.6)).powf(1.0 / 2.6).max(0.05);
            let hood = soft_max((1.0 - 1.0 / far) * Vec2::new(q.x, p.z - stand(p.y)).length(), (p.y - 524.0).max(438.5 - p.y), 3.0);
            let skull = soft_min(ellipsoid(q, v3(0.0, 528.5, 93.0), v3(10.8, 8.6, 13.5)), round_cone(q * v3(1.0, 1.25, 1.0), v3(0.0, 527.5 * 1.25, 97.0), 8.6, v3(0.0, 525.8 * 1.25, 105.5), 6.0), 5.0);
            let skull = soft_max(skull, p.y - 537.0, 4.0);
            let eye = ellipsoid(q, v3(9.0, 530.5, 99.5), v3(3.0, 3.4, 3.4));
            soft_min(hood, skull, 4.0).min(eye)
        };
        self.cast(v3(-6.0, 436.0, 74.0), v3(40.0, 542.0, 116.0), step, snake, |p| {
            let q = v3((p.x - 17.0).abs(), p.y, p.z);
            if q.distance(v3(9.0, 530.5, 99.5)) < 3.7 && q.x > 10.0 {
                Some(OBSIDIAN)
            } else if p.y > 519.0 && (p.y > 530.0 || q.x > 2.0 + (530.0 - p.y) * 0.8 || p.z < 97.0) {
                Some(v3(0.018, 0.040, 0.085))
            } else {
                None
            }
        });
        let front = |x: f32, y: f32| v3(17.0 + x, y, stand(y) + 4.4 * (1.0 - (x.abs() / wide(y)).min(1.0).powf(2.6)).powf(1.0 / 2.6));
        let mut panel = |low: f32, high: f32, inner: &dyn Fn(f32) -> f32, outer: &dyn Fn(f32) -> f32, color: Vec3| {
            let mut inlay = sheet(5, ((high - low) / 3.0).ceil() as u32, |u, v| {
                let y = low + (high - low) * v;
                (front(inner(y) + (outer(y) - inner(y)) * u, y) + Vec3::Z * 0.55, Vec2::new(u, v))
            });
            tint(&mut inlay, color);
            self.glass.append(&inlay, Mat4::IDENTITY);
        };
        for side in [-1.0, 1.0] {
            let (inner, outer) = (move |_: f32| 5.2 * side, move |y: f32| (wide(y) - 2.6) * side);
            let (from, to): (&dyn Fn(f32) -> f32, &dyn Fn(f32) -> f32) = if side > 0.0 { (&inner, &outer) } else { (&outer, &inner) };
            panel(443.0, 459.0, from, to, TURQUOISE);
            panel(461.0, 482.0, from, to, CARNELIAN * 0.8);
            panel(484.0, 508.0, from, to, SLATE * 0.6);
        }
        for i in 0..20 / coarse {
            let y = 443.0 + i as f32 * 3.4 * coarse as f32;
            panel(y, y + 2.1 * coarse as f32, &|_| -4.0, &|_| 4.0, BLUE * 0.7);
        }
        // Her body, looped beside the hood and drawn out along the crown.
        let cloth = Cloth { head };
        let line = [(1.2, 0.02, 5.4), (2.3, 0.02, 5.7), (3.1, 0.07, 5.7), (3.35, 0.15, 5.6), (2.8, 0.23, 5.4), (1.6, 0.265, 5.3), (0.0, 0.29, 5.2), (-1.0, 0.34, 5.0), (-0.9, 0.42, 4.8), (0.0, 0.48, 4.6), (0.35, 0.56, 4.4), (0.0, 0.66, 4.2), (-0.25, 0.76, 4.0), (0.0, 0.87, 3.7), (0.0, 1.0, 3.2)];
        let marks = line.map(Vec3::from);
        let steps = 150 / coarse;
        let run: Vec<(Vec3, f32)> = (0..=steps)
            .map(|i| {
                let p = flowing(&marks, i as f32 / steps as f32 * 14.0);
                let p = v3(p.x, p.y.clamp(0.0, 1.0), p.z);
                let on = cloth.hood(p.x.abs(), p.y);
                let on = v3(on.x * p.x.signum(), on.y, on.z);
                let out = (on - v3(on.x * 0.3, 400.0, -40.0)).normalize();
                (on + out * (p.z * 0.75), p.z + if i % 2 == 0 { 0.22 } else { -0.22 })
            })
            .collect();
        let mut body = tapered(&run, 12 / coarse, false);
        tint(&mut body, deepened(GOLD, 0.85));
        self.gold.append(&body, Mat4::IDENTITY);
    }

    /// The plaited beard of a god: glass between gold wires, its end curled forward.
    fn beard(&mut self, coarse: u32) {
        let place = |t: f32, turn: f32, out: f32| {
            // From under the chin to where the end begins, then round the end.
            let y = 288.0 - 162.0 * t;
            let middle = between(&[(0.0, 87.0), (0.4, 86.5), (0.8, 91.0), (1.0, 96.0), (1.15, 100.5)], t);
            let wide = between(&[(0.0, 23.5), (0.5, 18.8), (0.97, 15.6), (1.04, 17.2), (1.10, 15.5), (1.145, 9.0), (1.16, 0.5)], t) + out;
            let deep = between(&[(0.0, 14.5), (0.5, 12.5), (0.97, 11.5), (1.04, 13.5), (1.10, 12.0), (1.145, 7.0), (1.16, 0.5)], t) + out;
            let (sin, cos) = turn.sin_cos();
            let square = |v: f32| v.signum() * v.abs().powf(0.82);
            v3(wide * square(sin), y, middle + deep * square(cos))
        };
        let round = 40 / coarse;
        let mut part = |from: f32, to: f32, steps: u32, ribs: f32, color: Vec3, gold: bool, out: f32| {
            let mut mesh = sheet(round, steps, |u, v| {
                let turn = u * TAU;
                (place(to + (from - to) * v, turn, out + ribs * (turn * 20.0).cos()), Vec2::new(u * 110.0, (to + (from - to) * v) * 160.0))
            });
            for v in &mut mesh.vertices {
                // The glass has weathered, not all alike.
                let p = Vec3::from(v.position);
                v.color = (color * if gold { 1.0 } else { 0.95 + 0.55 * gradient3(p * 0.11, 77) + 0.35 * gradient3(p * 0.3, 78) }).into();
            }
            if gold { &mut self.gold } else { &mut self.glass }.append(&mesh, Mat4::IDENTITY);
        };
        part(0.05, 0.975, 40 / coarse, 0.0, v3(0.060, 0.070, 0.115), false, 0.0);
        part(0.0, 0.07, 2, 0.0, deepened(GOLD, 0.95), true, 0.8);
        part(0.955, 1.16, 12 / coarse, 0.28, deepened(v3(1.0, 0.62, 0.30), 0.9), true, 0.5);
        for i in -1..11 {
            for way in [-1.0, 1.0] {
                let run: Vec<Vec3> = (0..=18 / coarse)
                    .map(|k| (k as f32 / (18 / coarse) as f32 - 0.5) * 2.0)
                    .map(|u| (0.105 + i as f32 * 0.088 + u * way * 0.075 - u * u * 0.03, u * 2.2))
                    .filter(|(t, _)| (0.06..0.965).contains(t))
                    .map(|(t, turn)| place(t, turn, 0.25))
                    .collect();
                if run.len() > 2 {
                    self.wire(&run, 0.62, 5);
                }
            }
        }
    }

    /// The face, finest about the eyes, nose and mouth.
    fn face(&mut self, head: &Head, step: f32) {
        // Under the band, behind the ears and the cloth's hem, and beneath the collar.
        let hidden = |p: Vec3| p.y > 449.0 || p.z < -40.0 || p.y < 330.0 && p.x.abs() > 62.0 && p.z < -33.0 || p.y < 268.0 && p.x.abs() > 53.0 || p.y < 195.0;
        let features = |p: Vec3, by: f32| p.x.abs() < 58.0 - by && p.y > 303.0 + by && p.y < 421.0 - by && p.z > 60.0 + by;
        let mouth = |p: Vec3, by: f32| p.x.abs() < 31.0 - by && p.y > 307.0 + by && p.y < 342.0 - by && p.z > 70.0 + by;
        let lid = |p: Vec3, by: f32| p.x.abs() > 17.0 + by && p.x.abs() < 55.0 - by && p.y > 402.0 + by && p.y < 420.0 - by && p.z > 61.0 + by;
        // Each laps a little under the next finer.
        let wide = fitted(v3(-84.0, 186.0, -46.0), v3(84.0, 456.0, 130.0), step * 1.9, |p| head.away(p, false));
        let fine = fitted(v3(-62.0, 299.0, 56.0), v3(62.0, 425.0, 130.0), step, |p| head.away(p, false));
        let finest = |low: Vec3, high: Vec3| fitted(low, high, step * 0.6, |p| head.away(p, false));
        let (lips, lids) = (finest(v3(-34.0, 304.0, 66.0), v3(34.0, 345.0, 130.0)), finest(v3(-58.0, 399.0, 56.0), v3(58.0, 423.0, 110.0)));
        for mut mesh in [without(&wide, |p| hidden(p) || features(p, 3.5)), without(&fine, |p| !features(p, 0.0) || mouth(p, 2.0) || lid(p, 2.0)), without(&lips, |p| !mouth(p, 0.0)), without(&lids, |p| !lid(p, 0.0))] {
            for v in &mut mesh.vertices {
                let (p, n) = (Vec3::from(v.position), Vec3::from(v.normal));
                // Hollows see themselves: less light gets in, and it comes back redder.
                let open: f32 = [3.0, 7.0, 14.0].iter().map(|d| (head.away(p + n * *d, true) / d).clamp(0.0, 1.0)).sum::<f32>() / 3.0;
                v.color = deepened(PALE, open).into();
                v.uv = [p.x.atan2(p.z) * 78.0, p.y];
            }
            self.face.append(&mesh, Mat4::IDENTITY);
        }
    }
}

/// A strip bent round, as pairs of places inside and out.
fn arc(from: f32, to: f32, inner: f32, outer: f32) -> Vec<Vec2> {
    (0..=18).map(|i| Vec2::from_angle(from + (to - from) * i as f32 / 18.0)).flat_map(|way| [way * inner, way * outer]).collect()
}

/// One vertex where several are the same.
fn welded(mesh: &Mesh) -> Mesh {
    let mut out = Mesh::default();
    let mut made = std::collections::HashMap::new();
    for i in &mesh.indices {
        let v = mesh.vertices[*i as usize];
        let at = *made.entry(v.position.map(f32::to_bits)).or_insert_with(|| {
            out.vertices.push(v);
            out.vertices.len() as u32 - 1
        });
        out.indices.push(at);
    }
    out
}

/// A mesh without the triangles nobody can see.
fn without(mesh: &Mesh, hidden: impl Fn(Vec3) -> bool) -> Mesh {
    let mut out = Mesh { vertices: mesh.vertices.clone(), ..Default::default() };
    out.indices = mesh.indices.as_chunks::<3>().0.iter().filter(|t| !t.iter().all(|i| hidden(mesh.vertices[*i as usize].position.into()))).flatten().copied().collect();
    welded(&out)
}

/// The same, by which way they face.
fn without_faces(mesh: &Mesh, hidden: impl Fn(Vec3) -> bool) -> Mesh {
    let mut out = Mesh { vertices: mesh.vertices.clone(), ..Default::default() };
    out.indices = mesh.indices.as_chunks::<3>().0.iter().filter(|t| !t.iter().all(|i| hidden(mesh.vertices[*i as usize].normal.into()))).flatten().copied().collect();
    welded(&out)
}

/// One side's mesh, and the other's like it in a mirror.
fn both(mesh: &Mesh) -> Mesh {
    let mut out = mesh.clone();
    let first = mesh.vertices.len() as u32;
    out.vertices.extend(mesh.vertices.iter().map(|v| {
        let mut v = *v;
        v.position[0] = -v.position[0];
        v.normal[0] = -v.normal[0];
        v
    }));
    out.indices.extend(mesh.indices.as_chunks::<3>().0.iter().flat_map(|t| [t[0] + first, t[2] + first, t[1] + first]));
    out
}

/// An ear laid flat: how far outside it a place is, `u` toward the back of the head, `v` up and
/// `w` out from the skull.
fn ear(u: f32, v: f32, w: f32) -> f32 {
    let p = Vec3::new(u, v, 0.0);
    let flat = |at: (f32, f32), size: (f32, f32)| ellipsoid(p, Vec3::new(at.0, at.1, 0.0), Vec3::new(size.0, size.1, 1e4));
    let edge = soft_min(flat((0.0, 7.0), (23.5, 33.0)), flat((-3.0, -25.0), (13.0, 15.0)), 16.0);
    let lobe = smoothstep(-10.0, -20.0, v);
    // The leaf of it, dished, thin toward the edge.
    let floor = -2.5 + 2.0 * lobe + (u * 0.05).max(0.0);
    let leaf = soft_max(edge + 1.0, (w - floor).abs() - 2.4 - lobe * 1.2, 3.0);
    // The rolled rim, from over the ear's root round the back to the lobe.
    let round = u.atan2(v - 4.0);
    let there = smoothstep(-2.0, -1.5, round) * (1.0 - smoothstep(2.35, 2.8, round));
    let rim = Vec2::new(edge + 3.4, w - 2.6).length() - 3.4 * there.max(0.5);
    let mut d = soft_min(leaf, rim, 2.2);
    // The inner fold, forked at the top.
    let inner = flat((-3.0, 1.0), (13.5, 21.0));
    let there = smoothstep(-0.35, 0.15, u.atan2(v - 1.0)) * (1.0 - smoothstep(2.6, 3.0, u.atan2(v - 1.0)));
    d = soft_min(d, Vec2::new(inner, w - 1.4).length() - 3.3 * there.max(0.1), 3.4);
    // The bowl, and the small flap before it.
    d = soft_max(d, -ellipsoid(Vec3::new(u, v, w), Vec3::new(-6.5, -3.0, 2.5), Vec3::new(9.0, 11.0, 7.5)), 3.0);
    d = soft_min(d, ellipsoid(Vec3::new(u, v, w), Vec3::new(-6.0, -3.0, -8.5), Vec3::new(13.0, 15.0, 5.5)), 1.0);
    d = soft_min(d, ellipsoid(Vec3::new(u, v, w), Vec3::new(-15.5, -4.0, 1.5), Vec3::new(4.5, 7.5, 3.6)), 3.5);
    // The lobe is pierced.
    soft_max(d, 3.5 - Vec2::new(u + 3.0, v + 25.0).length(), 1.2)
}

fn tint(mesh: &mut Mesh, color: Vec3) {
    for v in &mut mesh.vertices {
        v.color = color.into();
    }
}

/// A skin whose vertices lie on the solid itself, so that a crease runs true and not from
/// step to step.
fn fitted(low: Vec3, high: Vec3, step: f32, away: impl Fn(Vec3) -> f32 + Sync) -> Mesh {
    let mut mesh = skin(low, high, step, &away);
    let way = |p: Vec3, e: f32| Vec3::new(away(p + Vec3::X * e) - away(p - Vec3::X * e), away(p + Vec3::Y * e) - away(p - Vec3::Y * e), away(p + Vec3::Z * e) - away(p - Vec3::Z * e)) / (2.0 * e);
    let better = on_every_core(mesh.vertices.len(), |i| {
        let from = Vec3::from(mesh.vertices[i].position);
        let mut p = from;
        for _ in 0..3 {
            let slope = way(p, 0.2);
            p -= slope * away(p) / slope.length_squared().max(0.2);
        }
        // Never out of its own cell.
        p = from + (p - from).clamp_length_max(step * 0.5);
        (p, way(p, step * 0.45).normalize_or(Vec3::Y))
    });
    // Each normal shares a little of its neighbours', as polishing does to an edge.
    let mut shared: Vec<Vec3> = better.iter().map(|(_, n)| *n * 2.0).collect();
    for t in mesh.indices.as_chunks::<3>().0 {
        for k in 0..3 {
            shared[t[k] as usize] += (better[t[(k + 1) % 3] as usize].1 + better[t[(k + 2) % 3] as usize].1) * 0.5;
        }
    }
    for (v, ((p, _), n)) in mesh.vertices.iter_mut().zip(better.iter().zip(shared)) {
        (v.position, v.normal) = ((*p).into(), n.normalize_or(Vec3::Y).into());
    }
    mesh
}

/// A gold as it looks where only so much of the sky reaches it.
fn deepened(gold: Vec3, open: f32) -> Vec3 {
    let shut = 1.0 - open;
    Vec3::new(gold.x.powf(1.0 + shut), gold.y.powf(1.0 + shut * 1.3), gold.z.powf(1.0 + shut * 1.5)) * (0.35 + 0.65 * open)
}

/// How many metres the gold's pictures cover, and how many millimetres the engraved plate's do.
const GOLD_ACROSS: f32 = 0.16;
const SIGNS: f32 = 380.0;

/// Gold beaten thin and burnished: shallow dents, fine scratches, and dullness where no cloth
/// has reached. `cut` says how deep a sign is cut at a place, 0 to 1.
fn beaten(size: u32, across: f32, cut: impl Fn(Vec2) -> f32 + Sync) -> Maps {
    // The noise repeats a whole number of times across the picture, whatever that covers.
    let times = (across / GOLD_ACROSS).round().max(1.0);
    Maps::make(size, across, 0.0005, |p| {
        let q = p * times;
        let n = times as i32;
        let dent = |fine: i32, seed: u32| cells2(q * fine as f32, fine * n, seed).0;
        let hammer = dent(17, 501) * 0.7 + dent(29, 502) * 0.3;
        let grain = fractal2(q * 48.0, 48 * n, 3, 0.5, 503);
        let hair = |way: Vec2, fine: f32, seed: u32| {
            let r = Vec2::new(q.dot(way), q.dot(way.perp()) * fine);
            let there = smoothstep(0.16, 0.5, fractal2(q * 7.0, 7 * n, 3, 0.5, seed + 7));
            (1.0 - smoothstep(0.0, 0.07, gradient2(r * 5.0, 0, seed).abs())) * there
        };
        let scratch = hair(Vec2::new(0.94, 0.34), 26.0, 504).max(hair(Vec2::new(-0.5, 0.87), 30.0, 505)) * 0.8;
        let dull = smoothstep(-0.2, 0.55, fractal2(q * 4.0, 4 * n, 5, 0.55, 506));
        let cut = cut(p);
        let warm = Vec3::new(1.0, 0.985 - dull * 0.05, 0.96 - dull * 0.12);
        Texel {
            color: warm * (1.0 - dull * 0.08 - scratch * 0.05) * (1.0 - cut * 0.5),
            height: (0.7 + hammer * 0.10 + grain * 0.006 - scratch * 0.012 - cut * 0.62).clamp(0.0, 1.0),
            rough: (0.215 + dull * 0.105 + grain * 0.03 + scratch * 0.10 + cut * 0.22).clamp(0.14, 0.7),
            metal: 1.0,
        }
    })
}

/// The signs on the back: lines to cut, each sign so wide and high and drawn in a square from
/// 0 to 1. None of them says anything.
const DRAWN: &[(f32, f32, &[&[(f32, f32)]])] = &[
    // Birds, standing.
    (17.0, 17.0, &[&[(0.62, 0.80), (0.70, 0.93), (0.84, 0.92), (0.98, 0.82), (0.84, 0.78), (0.78, 0.60), (0.66, 0.40), (0.44, 0.26), (0.10, 0.12), (0.02, 0.18), (0.30, 0.46), (0.50, 0.72), (0.62, 0.80)], &[(0.52, 0.28), (0.52, 0.04), (0.70, 0.04)], &[(0.40, 0.24), (0.38, 0.04), (0.52, 0.04)], &[(0.30, 0.40), (0.52, 0.42), (0.62, 0.58)]]),
    (17.0, 16.0, &[&[(0.56, 0.72), (0.58, 0.95), (0.80, 0.98), (0.90, 0.86), (0.82, 0.74), (0.86, 0.50), (0.70, 0.28), (0.40, 0.20), (0.04, 0.20), (0.30, 0.44), (0.56, 0.72)], &[(0.60, 0.24), (0.62, 0.03), (0.82, 0.03)], &[(0.46, 0.22), (0.46, 0.03)]]),
    // A reed, a feather and a blade.
    (6.0, 17.0, &[&[(0.35, 0.02), (0.35, 0.40), (0.05, 0.55), (0.15, 0.90), (0.60, 0.99), (0.85, 0.70), (0.65, 0.40), (0.65, 0.02), (0.35, 0.02)]]),
    // Water.
    (19.0, 4.0, &[&[(0.0, 0.2), (0.1, 0.8), (0.2, 0.2), (0.3, 0.8), (0.4, 0.2), (0.5, 0.8), (0.6, 0.2), (0.7, 0.8), (0.8, 0.2), (0.9, 0.8), (1.0, 0.2)]]),
    // A mouth, and an eye.
    (19.0, 5.0, &[&[(0.0, 0.5), (0.25, 0.92), (0.5, 1.0), (0.75, 0.92), (1.0, 0.5), (0.75, 0.08), (0.5, 0.0), (0.25, 0.08), (0.0, 0.5)]]),
    (19.0, 6.0, &[&[(0.0, 0.4), (0.25, 0.85), (0.5, 0.95), (0.8, 0.8), (1.0, 0.6), (0.75, 0.2), (0.5, 0.05), (0.2, 0.15), (0.0, 0.4)], &[(0.40, 0.5), (0.50, 0.8), (0.62, 0.5), (0.50, 0.2), (0.40, 0.5)]]),
    // A loaf, a disc and a stool.
    (10.0, 5.5, &[&[(0.0, 0.05), (0.08, 0.55), (0.3, 0.92), (0.5, 1.0), (0.7, 0.92), (0.92, 0.55), (1.0, 0.05), (0.0, 0.05)]]),
    (9.0, 9.0, &[&[(0.5, 0.0), (0.85, 0.15), (1.0, 0.5), (0.85, 0.85), (0.5, 1.0), (0.15, 0.85), (0.0, 0.5), (0.15, 0.15), (0.5, 0.0)], &[(0.42, 0.5), (0.58, 0.5)]]),
    (8.0, 8.0, &[&[(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0), (0.0, 0.0)], &[(0.25, 0.25), (0.75, 0.25)], &[(0.25, 0.5), (0.75, 0.5)], &[(0.25, 0.75), (0.75, 0.75)]]),
    // Someone sitting.
    (14.0, 18.0, &[&[(0.42, 0.72), (0.36, 0.86), (0.48, 0.99), (0.64, 0.95), (0.66, 0.80), (0.56, 0.70), (0.62, 0.50), (0.90, 0.52), (0.70, 0.30), (0.98, 0.05), (0.05, 0.05), (0.12, 0.40), (0.42, 0.72)], &[(0.56, 0.62), (0.88, 0.72)]]),
    // A basket with a handle.
    (19.0, 7.5, &[&[(0.0, 0.95), (1.0, 0.95), (0.88, 0.45), (0.62, 0.08), (0.38, 0.08), (0.12, 0.45), (0.0, 0.95)], &[(0.05, 0.75), (-0.04, 0.45), (0.05, 0.25)], &[(0.18, 0.62), (0.82, 0.62)]]),
    // Three strokes.
    (15.0, 7.0, &[&[(0.1, 0.0), (0.1, 1.0)], &[(0.5, 0.0), (0.5, 1.0)], &[(0.9, 0.0), (0.9, 1.0)]]),
    // A viper, a foot, an arm.
    (19.0, 6.5, &[&[(0.0, 0.35), (0.12, 0.10), (0.55, 0.10), (0.70, 0.30), (0.82, 0.75), (0.95, 0.80), (1.0, 0.62), (0.88, 0.55)], &[(0.86, 0.80), (0.80, 1.0)], &[(0.94, 0.82), (0.96, 1.0)]]),
    (8.0, 13.0, &[&[(0.2, 1.0), (0.2, 0.25), (0.1, 0.02), (0.98, 0.02), (0.90, 0.16), (0.52, 0.28), (0.52, 1.0), (0.2, 1.0)]]),
    (19.0, 5.0, &[&[(0.0, 0.0), (0.0, 1.0), (0.16, 1.0), (0.16, 0.42), (0.80, 0.42), (1.0, 0.58), (1.0, 0.18), (0.80, 0.14), (0.0, 0.0)]]),
    // The looped cross, a pennant, a twist of flax.
    (8.0, 16.0, &[&[(0.5, 0.0), (0.5, 0.56), (0.18, 0.76), (0.22, 0.95), (0.5, 1.0), (0.78, 0.95), (0.82, 0.76), (0.5, 0.56)], &[(0.05, 0.52), (0.95, 0.52)]]),
    (8.0, 17.0, &[&[(0.2, 0.0), (0.2, 1.0), (0.95, 0.86), (0.95, 0.70), (0.2, 0.72)]]),
    (6.0, 17.0, &[&[(0.0, 0.0), (1.0, 0.30), (0.0, 0.62), (0.5, 0.98), (1.0, 0.62), (0.0, 0.30), (1.0, 0.0)]]),
    // A house, and a sledge's runner.
    (14.0, 8.0, &[&[(0.35, 0.0), (0.0, 0.0), (0.0, 1.0), (1.0, 1.0), (1.0, 0.0), (0.65, 0.0)]]),
    (19.0, 4.5, &[&[(0.0, 0.8), (0.1, 0.2), (1.0, 0.2)], &[(0.12, 0.62), (0.96, 0.62)]]),
];

/// Where a sign or a rule is cut into the plate, as a picture's own rule: columns down it on
/// either side of the queue, filled from the top.
fn engraving() -> impl Fn(Vec2) -> f32 + Sync {
    const CELL: f32 = 6.0;
    let across = (SIGNS / CELL) as i32 + 1;
    let mut cells: Vec<Vec<(Vec2, Vec2, f32)>> = vec![Vec::new(); (across * across) as usize];
    let mut cut = |a: Vec2, b: Vec2, wide: f32| {
        let (low, high) = (((a.min(b) - 2.0) / CELL).floor().as_ivec2(), ((a.max(b) + 2.0) / CELL).floor().as_ivec2());
        for y in low.y.max(0)..=high.y.min(across - 1) {
            for x in low.x.max(0)..=high.x.min(across - 1) {
                cells[(y * across + x) as usize].push((a, b, wide));
            }
        }
    };
    // Millimetres from the picture's top left; the plate's middle is the picture's.
    let place = |x: f32, y: f32| Vec2::new(SIGNS * 0.5 + x, SIGNS * 0.5 - (y - 160.0));
    const WIDE: f32 = 25.5;
    let mut dice = Dice::new(1323);
    for side in [-1.0, 1.0] {
        for column in 0..=5 {
            let x = side * (24.0 + column as f32 * WIDE);
            // The rules lean in toward the top, as the plate does.
            let lean = |y: f32| x * (1.0 - 0.0005 * (y - 60.0).max(0.0));
            for i in 0..11 {
                let (y, next) = (52.0 + i as f32 * 20.0, 72.0 + i as f32 * 20.0);
                cut(place(lean(y), y), place(lean(next), next), 0.45);
            }
            if column == 5 {
                break;
            }
            let mut y = 268.0;
            let mut before = usize::MAX;
            while y > 66.0 {
                let mut which = (dice.unit() * DRAWN.len() as f32) as usize;
                if which == before {
                    which = (which + 5) % DRAWN.len();
                }
                before = which;
                // Narrow signs stand two together.
                let mut row = vec![which];
                if DRAWN[which].0 < 10.5 {
                    let mate = (which + 1..which + DRAWN.len()).map(|k| k % DRAWN.len()).find(|k| DRAWN[*k].0 < 10.5 && dice.unit() < 0.5);
                    row.extend(mate);
                }
                let high = row.iter().map(|k| DRAWN[*k].1).fold(0.0, f32::max);
                if y - high < 56.0 {
                    break;
                }
                let whole: f32 = row.iter().map(|k| DRAWN[*k].0).sum::<f32>() + 2.5 * (row.len() - 1) as f32;
                let mut left = lean(y - high * 0.5) + side * WIDE * 0.5 - whole * 0.5;
                for k in row {
                    let (wide, tall, lines) = DRAWN[k];
                    let spot = |p: &(f32, f32)| place(left + p.0 * wide, y - high + (high - tall) * 0.5 + p.1 * tall);
                    for line in lines {
                        line.windows(2).for_each(|pair| cut(spot(&pair[0]), spot(&pair[1]), 0.62));
                    }
                    left += wide + 2.5;
                }
                y -= high + 3.2;
            }
        }
    }
    move |p: Vec2| {
        let at = p * SIGNS;
        let cell = (at / CELL).floor().as_ivec2();
        let Some(near) = cells.get((cell.y * across + cell.x) as usize) else { return 0.0 };
        near.iter()
            .map(|(a, b, wide)| {
                let along = *b - *a;
                let t = ((at - a).dot(along) / along.length_squared().max(1e-6)).clamp(0.0, 1.0);
                1.0 - smoothstep(wide * 0.35, wide * 1.25, at.distance(*a + along * t))
            })
            .fold(0.0, f32::max)
    }
}

/// What the mask needs that the engine's own shading does not do.
pub const SHADERS: [(&str, &str); 1] = [("parallax::burnished", include_str!("burnished.wgsl"))];

/// The mask, near and far, and its pictures: made on any thread.
pub struct Mask {
    near: Parts,
    far: Parts,
    gold: Pictures,
    signs: Pictures,
}

/// How far off the plainer mask takes over.
const FAR: f32 = 4.5;
/// The stand: how wide it is, how high, and how high above the case's floor the mask's lowest
/// point hangs over it, so that its eyes are at one's own.
const PLINTH: f32 = 0.44;
const STAND: f32 = 0.95;
const HUNG: f32 = 1.115;
/// How far forward of the stand's middle the mask's own middle is.
const FORWARD: f32 = 0.11;

impl Mask {
    pub fn make(size: u32) -> Self {
        let begun = std::time::Instant::now();
        let mask = Self { near: Parts::make(true), far: Parts::make(false), gold: beaten(size, GOLD_ACROSS, |_| 0.0).pictures(), signs: beaten(size * 2, SIGNS * 0.001, engraving()).pictures() };
        log::info!("the mask took {:.1?}", begun.elapsed());
        mask
    }

    /// Sets it on its stand in the case.
    pub fn stand(self, commands: &mut Commands, meshes: &mut Assets<Mesh>, images: &mut Assets<Image>, stuffs: &Stuffs) {
        let foot = Vec3::new(0.0, case::SILL, -case::DEPTH * 0.5);
        let mut worn = |pictures: Pictures| Material {
            color: Color::WHITE,
            roughness: 1.0,
            metallic: 1.0,
            base_color_texture: Some(images.add(pictures.color)),
            normal_texture: Some(images.add(pictures.normal)),
            normal_strength: 1.0,
            metallic_roughness_texture: Some(images.add(pictures.finish)),
            ..Default::default()
        };
        let (gold, signs) = (worn(self.gold), worn(self.signs));
        let glass = Material { color: Color::WHITE, roughness: 0.13, metallic: 0.0, ..Default::default() };
        let at = Transform::from_translation(foot + Vec3::new(0.0, HUNG, FORWARD));
        let mut hang = |near: Mesh, far: Mesh, material: Material| {
            let levels = vec![LodLevel { mesh: meshes.add(near), material, max_distance: FAR }, LodLevel { mesh: meshes.add(far), material, max_distance: 400.0 }];
            commands.spawn((at, Lods(levels))).id()
        };
        let golden = [
            hang(self.near.gold, self.far.gold, Material { roughness: 1.25, ..gold }),
            hang(self.near.face, self.far.face, Material { roughness: 2.0, ..gold }),
            hang(self.near.plate, self.far.plate, signs),
        ];
        hang(self.near.glass, self.far.glass, glass);
        for part in golden {
            commands.entity(part).insert(Surface::new("parallax::burnished"));
        }

        // The case's own lamp, warm and small, over the door. It reaches little but the mask.
        let lamp = PointLight { color: Color::rgb(1.0, 0.90, 0.76), intensity: 0.55, range: 1.7, shadows: false };
        commands.spawn((Transform::from_xyz(0.32, 2.42, -0.10), lamp));

        // The stand: painted wood on a dark foot set back beneath it.
        let mut block = Mesh::default();
        slab(&mut block, Vec3::new(PLINTH, STAND - 0.02, PLINTH), 0.0022, Mat4::from_translation(foot + Vec3::Y * (STAND + 0.02) * 0.5));
        let paint = Stuff::plain(Vec3::new(0.060, 0.062, 0.066), 0.55, 0.0);
        commands.spawn((Transform::IDENTITY, Mesh3d(meshes.add(block)), paint.material));
        let mut reveal = Mesh::default();
        slab(&mut reveal, Vec3::new(PLINTH - 0.03, 0.04, PLINTH - 0.03), 0.001, Mat4::from_translation(foot + Vec3::Y * 0.012));
        // The rod with its collar, and the cradle inside that the mask hangs on.
        let mut brass = Mesh::default();
        let rod = [Vec2::new(0.034, 0.0), Vec2::new(0.034, 0.004), Vec2::new(0.031, 0.006), Vec2::new(0.012, 0.0075), Vec2::new(0.0085, 0.012), Vec2::new(0.0085, 0.39)];
        brass.append(&shapes::turned(&rod, 0.0, TAU, 32), Mat4::from_translation(foot + Vec3::Y * STAND));
        for (a, b) in [(Vec3::new(-0.055, 0.385, 0.0), Vec3::new(0.055, 0.385, 0.0)), (Vec3::new(0.0, 0.33, 0.0), Vec3::new(0.0, 0.345, 0.125))] {
            brass.append(&tube(&[a, b], 0.004, 12), Mat4::from_translation(foot + Vec3::Y * STAND));
        }
        commands.spawn((Transform::IDENTITY, Mesh3d(meshes.add(stuffs.brass.on(&brass))), stuffs.brass.material));
        commands.spawn((Transform::IDENTITY, Mesh3d(meshes.add(reveal)), Stuff::plain(Vec3::splat(0.012), 0.7, 0.0).material));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_the_size_of_the_real_one_and_faces_outward() {
        let (near, far) = (Parts::make(true), Parts::make(false));
        for (parts, most) in [(&near, 160_000), (&far, 60_000)] {
            let meshes = [&parts.gold, &parts.face, &parts.glass, &parts.plate];
            let (mut low, mut high) = (Vec3::MAX, Vec3::MIN);
            for v in meshes.iter().flat_map(|m| &m.vertices) {
                let p = Vec3::from(v.position);
                assert!(p.is_finite() && (Vec3::from(v.normal).length() - 1.0).abs() < 1e-3);
                (low, high) = (low.min(p), high.max(p));
            }
            let size = high - low;
            assert!((size - Vec3::new(0.393, 0.54, 0.485)).abs().max_element() < 0.01, "{size}");
            assert!(meshes.iter().map(|m| m.indices.len() / 3).sum::<usize>() < most);
            for mesh in meshes {
                let triangles = mesh.indices.as_chunks::<3>().0;
                let good = triangles.iter().filter(|t| {
                    let [a, b, c] = t.map(|i| Vec3::from(mesh.vertices[i as usize].position));
                    (b - a).cross(c - a).dot(t.iter().map(|i| Vec3::from(mesh.vertices[*i as usize].normal)).sum()) >= 0.0
                });
                assert!(good.count() as f32 > triangles.len() as f32 * 0.985);
            }
        }
    }

    #[test]
    fn the_profile_is_his() {
        // Heights and depths down the middle, read off a photograph from the side.
        let head = Head::carved();
        for (y, z) in [(444.7, 81.5), (409.5, 91.4), (380.8, 107.9), (363.2, 125.1), (340.0, 111.9), (328.0, 113.6), (311.4, 105.7), (296.0, 105.7), (261.0, 33.0)] {
            let here = head.onto(0.0, y).z;
            assert!((here - z).abs() < 3.0, "at {y}: {here}, not {z}");
        }
    }

    #[test]
    fn signs_are_cut_beside_the_queue_and_not_under_it() {
        let cut = engraving();
        let part = |from: f32, to: f32| {
            let places = (0..4000).map(|i| Vec2::new(from + (to - from) * (i % 50) as f32 / 50.0, 0.3 + 0.4 * (i / 50) as f32 / 80.0));
            places.filter(|p| cut(*p) > 0.5).count() as f32 / 4000.0
        };
        assert!(part(0.6, 0.8) > 0.06 && part(0.2, 0.4) > 0.06);
        assert_eq!(part(0.46, 0.54), 0.0);
    }
}
