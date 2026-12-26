//! The Surveyor: a field coat of waxed canvas, boots, gloves and a pack, a hood, and a dark
//! glass where a face would be. The body is drawn as a skin over solids described by
//! distances, and moves by rule rather than from recorded clips: each foot stays where it is
//! set down until it is lifted, and the rest of the body follows from the feet.

use std::sync::{Arc, Mutex};

use mira::{
    glam::{Mat3, Mat4, Quat, Vec2, Vec3},
    prelude::*,
    render::{Mesh, Palette, SkinWeights, Skinned, Surface, Within},
};

use crate::{
    noise::{fractal3, gradient3, lerp, on_every_core, smoothstep},
    shapes::{ball, hoop, moved, skin, slab, tube, turned, vertex, PI, TAU},
    stuff::{Stuff, Stuffs},
};

const HIPS: usize = 0;
const SPINE: usize = 1;
const CHEST: usize = 2;
const HEAD: usize = 3;
/// Upper arm, forearm and hand, of the left and then the right.
const ARM: [usize; 2] = [4, 7];
/// Thigh, shin and foot.
const LEG: [usize; 2] = [10, 13];
/// The coat's skirts: front left and right, back left and right.
const SKIRT: usize = 16;
const BONES: usize = 20;

const THIGH: f32 = 0.435;
const SHIN: f32 = 0.415;
const UPPER: f32 = 0.29;
const FORE: f32 = 0.265;
/// How far out the arms hang as the body is made, from straight down.
const SPREAD: f32 = 0.7;
/// How high the ankle is over the sole.
const ANKLE: f32 = 0.095;

/// Faces +z, with the left hand at +x. Where each bone begins.
fn joints() -> [Vec3; BONES] {
    let mut j = [Vec3::ZERO; BONES];
    j[HIPS] = Vec3::new(0.0, 0.97, 0.0);
    j[SPINE] = Vec3::new(0.0, 1.1, -0.01);
    j[CHEST] = Vec3::new(0.0, 1.27, -0.015);
    j[HEAD] = Vec3::new(0.0, 1.52, -0.005);
    for (k, side) in [1.0f32, -1.0].into_iter().enumerate() {
        let out = Vec3::new(side * SPREAD.sin(), -SPREAD.cos(), 0.0);
        j[ARM[k]] = Vec3::new(side * 0.185, 1.425, -0.015);
        j[ARM[k] + 1] = j[ARM[k]] + out * UPPER;
        j[ARM[k] + 2] = j[ARM[k] + 1] + out * FORE;
        j[LEG[k]] = Vec3::new(side * 0.092, 0.925, 0.0);
        j[LEG[k] + 1] = j[LEG[k]] - Vec3::Y * THIGH + Vec3::Z * 0.004;
        j[LEG[k] + 2] = Vec3::new(side * 0.096, ANKLE, -0.012);
    }
    for (k, (x, z)) in [(0.12, 0.1), (-0.12, 0.1), (0.12, -0.1), (-0.12, -0.1)].into_iter().enumerate() {
        j[SKIRT + k] = Vec3::new(x, 0.98, z);
    }
    j
}

// ---- Solids ---------------------------------------------------------------------------------

fn capsule(p: Vec3, a: Vec3, b: Vec3, ra: f32, rb: f32) -> f32 {
    let t = ((p - a).dot(b - a) / (b - a).length_squared()).clamp(0.0, 1.0);
    p.distance(a.lerp(b, t)) - lerp(ra, rb, t)
}

fn egg(p: Vec3, middle: Vec3, r: Vec3) -> f32 {
    let q = (p - middle) / r;
    let k = q.length();
    (k - 1.0) * k / (q / r).length().max(1e-4)
}

fn block(p: Vec3, middle: Vec3, half: Vec3, round: f32) -> f32 {
    let q = (p - middle).abs() - half + round;
    q.max(Vec3::ZERO).length() + q.max_element().min(0.0) - round
}

/// The nearer of two solids, run together where they meet.
fn join(a: f32, b: f32, soft: f32) -> f32 {
    let h = (0.5 + 0.5 * (b - a) / soft).clamp(0.0, 1.0);
    lerp(b, a, h) - soft * h * (1.0 - h)
}

/// Creases in cloth, deeper where it is bunched: at the elbows, the waist, the knees.
fn creases(p: Vec3, j: &[Vec3; BONES]) -> f32 {
    let near = |q: Vec3, wide: f32| (-(p.distance(q) / wide).powi(2)).exp();
    let m = Vec3::new(p.x.abs(), p.y, p.z);
    let bunched = near(j[ARM[0] + 1].with_x(j[ARM[0] + 1].x * p.x.signum()), 0.1).max(near(j[ARM[0]].with_x(j[ARM[0]].x * p.x.signum()), 0.1) * 0.7).max((-((p.y - 1.06) / 0.06).powi(2)).exp() * 0.7).max(near(j[LEG[0] + 1].with_x(j[LEG[0] + 1].x * p.x.signum()), 0.12)).max((-((p.y - 0.36) / 0.05).powi(2)).exp() * 0.9 * if p.y < 0.6 { 1.0 } else { 0.0 });
    // Folds run round a limb and slant.
    let along = if m.x > 0.22 && p.y > 0.7 { Vec3::new(p.x * 22.0, p.y * 22.0, p.z * 9.0) } else { Vec3::new(p.x * 11.0, p.y * 25.0 + p.x * 9.0, p.z * 11.0) };
    let fold = 1.0 - gradient3(along + gradient3(p * 9.0, 5) * 1.2, 3).abs() * 2.2;
    let loose = fractal3(p * 7.0, 3, 0.5, 8);
    fold.max(0.0) * 0.0085 * (0.18 + bunched) + loose * 0.006
}

/// The coat's body, sleeves and hood.
fn coat(p: Vec3, j: &[Vec3; BONES]) -> f32 {
    let body = join(egg(p, Vec3::new(0.0, 1.31, -0.012), Vec3::new(0.205, 0.225, 0.142)), egg(p, Vec3::new(0.0, 1.08, -0.005), Vec3::new(0.172, 0.2, 0.135)), 0.09);
    let shoulders = capsule(p, Vec3::new(-0.15, 1.445, -0.02), Vec3::new(0.15, 1.445, -0.02), 0.082, 0.082);
    let mut d = join(body, shoulders, 0.07);
    for k in 0..2 {
        let (a, b, c) = (j[ARM[k]], j[ARM[k] + 1], j[ARM[k] + 2]);
        let cuff = b.lerp(c, 0.93);
        d = join(d, capsule(p, a, b, 0.072, 0.056), 0.05);
        d = join(d, capsule(p, b, cuff, 0.056, 0.05), 0.02);
        // A turned-back cuff.
        d = join(d, capsule(p, b.lerp(c, 0.72), cuff, 0.054, 0.056), 0.006);
    }
    // Skirts: a bell, open down the front and vented behind.
    let t = ((1.04 - p.y) / 0.47).clamp(0.0, 1.0);
    let angle = p.x.atan2(p.z);
    let flare = Vec2::new(lerp(0.165, 0.262, t.powf(0.8)), lerp(0.13, 0.225, t.powf(0.8)));
    let fold = 1.0 + t * (0.055 * (angle * 7.0 + 0.6).sin() + 0.03 * (angle * 13.0).sin());
    let round = (Vec2::new(p.x, p.z) / (flare * fold)).length();
    let wall = (round - 1.0) * flare.min_element();
    let mut bell = (wall.abs() - 0.0085).max(p.y - 1.06).max(0.57 + 0.012 * (angle * 7.0).sin() - p.y);
    let open = if p.z > 0.0 { 0.012 + 0.07 * t * t } else { 0.006 + 0.04 * t * t };
    bell = bell.max((open - p.x.abs()) * if t > 0.12 { 1.0 } else { -1.0 }).max(if t > 0.12 { -1.0 } else { wall.abs() - 0.0085 });
    d = join(d, bell, 0.014);
    // The hood: a shell round the head, open in front, with a deep hem.
    let head = Vec3::new(0.0, 1.655, -0.01);
    let outside = join(egg(p, head + Vec3::new(0.0, 0.012, -0.018), Vec3::new(0.126, 0.153, 0.146)), capsule(p, Vec3::new(0.0, 1.5, -0.035), Vec3::new(0.0, 1.56, -0.03), 0.105, 0.094), 0.05);
    let peak = egg(p, head + Vec3::new(0.0, 0.05, -0.11), Vec3::new(0.078, 0.095, 0.1));
    let outside = join(outside, peak, 0.06);
    let inside = egg(p, head + Vec3::new(0.0, 0.002, 0.02), Vec3::new(0.106, 0.131, 0.138));
    let front = egg(p, head + Vec3::new(0.0, -0.005, 0.15), Vec3::new(0.097, 0.122, 0.12));
    let hood = outside.max(-inside).max(-front);
    d = join(d, hood, 0.02);
    // Bunched where it falls at the neck.
    let collar = {
        let q = p - Vec3::new(0.0, 1.5, -0.012);
        let r = Vec2::new(Vec2::new(q.x, q.z * 1.05).length() - 0.112, q.y - 0.02 * (q.z * 9.0));
        r.length() - 0.03
    };
    d = join(d, collar, 0.025);
    // Pockets, and a flap down the front that the buttons are on.
    for side in [-1.0f32, 1.0] {
        d = join(d, block(p, Vec3::new(side * 0.095, 1.335, 0.122), Vec3::new(0.045, 0.05, 0.016), 0.01), 0.008);
    }
    d = join(d, block(p, Vec3::new(0.018, 1.27, 0.133), Vec3::new(0.026, 0.19, 0.012), 0.006), 0.012);
    d - creases(p, j)
}

fn trousers(p: Vec3, j: &[Vec3; BONES]) -> f32 {
    let mut d = egg(p, Vec3::new(0.0, 0.97, 0.0), Vec3::new(0.158, 0.13, 0.12));
    for k in 0..2 {
        let (a, b, c) = (j[LEG[k]], j[LEG[k] + 1], j[LEG[k] + 2]);
        d = join(d, capsule(p, a, b, 0.089, 0.064), 0.05);
        d = join(d, capsule(p, b, b.lerp(c, 0.5), 0.064, 0.066), 0.02);
    }
    d - creases(p, j)
}

/// Boots, gloves, belt and straps.
fn leathers(p: Vec3, j: &[Vec3; BONES]) -> f32 {
    let mut d = 9.0f32;
    for k in 0..2 {
        let (knee, ankle) = (j[LEG[k] + 1], j[LEG[k] + 2]);
        let side = if k == 0 { 1.0 } else { -1.0 };
        // The shaft, its turned top, and the foot on its sole.
        let shaft = capsule(p, knee.lerp(ankle, 0.42), ankle + Vec3::Y * 0.02, 0.07, 0.052);
        let top = {
            let q = p - knee.lerp(ankle, 0.42);
            Vec2::new(Vec2::new(q.x, q.z).length() - 0.066, q.y * 0.8).length() - 0.013
        };
        let q = p - ankle;
        let foot = join(egg(p, ankle + Vec3::new(side * 0.004, -0.032, 0.105), Vec3::new(0.05, 0.047, 0.115)), egg(p, ankle + Vec3::new(0.0, -0.036, -0.012), Vec3::new(0.043, 0.055, 0.057)), 0.06);
        let sole = {
            // Longer than it is wide, waisted, with a heel.
            let t = ((q.z + 0.07) / 0.29).clamp(0.0, 1.0);
            let wide = 0.038 + 0.016 * (t * PI * 1.1 - 0.5).sin().max(-0.35) + 0.004;
            let flat = Vec2::new((q.x - side * 0.004).abs() - wide, (q.z - 0.075).abs() - 0.148);
            let plan = flat.max(Vec2::ZERO).length() + flat.max_element().min(0.0) - 0.004;
            let under = if q.z < 0.0 { ANKLE } else { ANKLE - 0.008 };
            plan.max(-(q.y + under)).max(q.y + 0.07)
        };
        let boot = join(join(shaft, foot, 0.045), top, 0.008).max(-(q.y + 0.08));
        d = d.min(join(boot - gradient3(p * Vec3::new(20.0, 60.0, 30.0), 4).abs() * 0.0025, sole, 0.004));
        // Gloves: a gauntlet, the palm, a thumb and four fingers half closed.
        let (elbow, wrist) = (j[ARM[k] + 1], j[ARM[k] + 2]);
        let way = (wrist - elbow).normalize();
        let forward = Vec3::Z;
        let out = way.cross(forward) * side;
        let palm = wrist + way * 0.048;
        let mut hand = join(capsule(p, wrist - way * 0.075, wrist, 0.046, 0.033), {
            let q = p - palm;
            let local = Vec3::new(q.dot(out), q.dot(way), q.dot(forward));
            block(local, Vec3::ZERO, Vec3::new(0.017, 0.043, 0.041), 0.015)
        }, 0.022);
        for f in 0..4 {
            let base = palm + way * 0.04 + forward * (0.029 - f as f32 * 0.0195);
            let long = [0.036, 0.04, 0.037, 0.03][f];
            let mid = base + way * long * 0.95 - out * 0.008;
            let tip = mid + way * long * 0.5 - out * long * 0.72;
            hand = join(hand, capsule(p, base, mid, 0.0105, 0.0098), 0.006);
            hand = join(hand, capsule(p, mid, tip, 0.0098, 0.0088), 0.004);
        }
        let thumb = palm - way * 0.012 + forward * 0.034;
        hand = join(hand, capsule(p, thumb, thumb + way * 0.036 + forward * 0.02 - out * 0.012, 0.0125, 0.0105), 0.012);
        d = d.min(hand);
    }
    // Belt.
    let ring = Vec2::new(p.x, p.z * 1.27).length() - 0.176;
    d = d.min((ring.abs() - 0.0065).max((p.y - 1.055).abs() - 0.024));
    // The pack's straps, over the shoulders and under the arms.
    for side in [-1.0f32, 1.0] {
        let q = p - Vec3::new(side * 0.105, 1.32, -0.01);
        let loopy = Vec2::new(q.y / 1.02, q.z).length() - 0.176;
        d = d.min((loopy.abs() - 0.005).max((q.x - side * q.y * 0.1).abs() - 0.02));
    }
    d
}

/// The pack: a canvas box with a rolled blanket on it.
fn pack(p: Vec3, _: &[Vec3; BONES]) -> f32 {
    let bulge = 0.012 * (1.0 - ((p.x / 0.14).powi(2) + ((p.y - 1.28) / 0.18).powi(2)).min(1.0));
    let body = block(p, Vec3::new(0.0, 1.275, -0.225), Vec3::new(0.142, 0.17, 0.076), 0.035) - bulge;
    let lid = block(p, Vec3::new(0.0, 1.425, -0.225), Vec3::new(0.148, 0.03, 0.084), 0.024);
    let pocket = block(p, Vec3::new(0.0, 1.215, -0.31), Vec3::new(0.09, 0.075, 0.026), 0.02);
    let roll = {
        let q = p - Vec3::new(0.0, 1.505, -0.225);
        let r = Vec2::new(q.y, q.z).length();
        let coil = 0.0025 * (r * 420.0).sin();
        (r - 0.055 - 0.004 * (q.x * 30.0).sin().abs()).max(q.x.abs() - 0.175 + coil)
    };
    let d = join(join(body, lid, 0.008), pocket, 0.008).min(roll);
    d - (1.0 - gradient3(p * 17.0, 21).abs() * 2.4).max(0.0) * 0.0035 - fractal3(p * 6.0, 3, 0.5, 22) * 0.006
}

// ---- Weights --------------------------------------------------------------------------------

/// Which bones move a place on the skin: the near ones among those allowed, the nearer more.
fn weigh(p: Vec3, among: &[usize], j: &[Vec3; BONES], soft: f32) -> ([u16; 4], [f32; 4]) {
    let end = |b: usize| -> Vec3 {
        match b {
            HIPS => j[SPINE],
            SPINE => j[CHEST],
            CHEST => j[HEAD] - Vec3::Y * 0.05,
            HEAD => j[HEAD] + Vec3::Y * 0.2,
            b if b >= SKIRT => j[b] - Vec3::Y * 0.4,
            b if b == LEG[0] + 2 || b == LEG[1] + 2 => j[b] + Vec3::new(0.0, -0.05, 0.14),
            b if b == ARM[0] + 2 || b == ARM[1] + 2 => j[b] + (j[b] - j[b - 1]) * 0.35,
            b => j[b + 1],
        }
    };
    let mut near: Vec<(f32, usize)> = among
        .iter()
        .filter(|b| match **b {
            // Never the other side's limb.
            b if (ARM[0]..ARM[0] + 3).contains(&b) || (LEG[0]..LEG[0] + 3).contains(&b) => p.x > -0.02,
            b if (ARM[1]..ARM[1] + 3).contains(&b) || (LEG[1]..LEG[1] + 3).contains(&b) => p.x < 0.02,
            _ => true,
        })
        .map(|b| {
            // A bone's own half of the skin round a joint goes with it.
            let (a, z) = (j[*b], end(*b));
            let t = ((p - a).dot(z - a) / (z - a).length_squared()).clamp(0.0, 1.0);
            (p.distance(a.lerp(z, t)), *b)
        })
        .collect();
    near.sort_by(|a, b| a.0.total_cmp(&b.0));
    near.truncate(4);
    let least = near[0].0;
    let mut out = ([0u16; 4], [0f32; 4]);
    for (i, (d, b)) in near.iter().enumerate() {
        out.0[i] = *b as u16;
        out.1[i] = (-(d - least) / soft).exp();
    }
    let all: f32 = out.1.iter().sum();
    out.1 = out.1.map(|w| w / all);
    out
}

/// One part of the body: its mesh and what moves it.
struct Part {
    mesh: Mesh,
    weights: SkinWeights,
    stuff: Stuff,
    surface: Option<&'static str>,
    shadow: bool,
}

fn stiff(mesh: Mesh, bone: usize, stuff: Stuff) -> Part {
    let n = mesh.vertices.len();
    Part { mesh, weights: SkinWeights { joints: vec![[bone as u16, 0, 0, 0]; n], weights: vec![[1.0, 0.0, 0.0, 0.0]; n] }, stuff, surface: None, shadow: true }
}

/// The body before it is on the card.
pub struct Figure(Vec<Part>);

impl Figure {

    /// `step` is how fine the cloth is, in metres.
    pub fn make(s: &Stuffs, step: f32) -> Self {
        let j = joints();
        let mut parts = vec![];
        let mut drawn = |solid: &(dyn Fn(Vec3, &[Vec3; BONES]) -> f32 + Sync), low: Vec3, high: Vec3, step: f32, stuff: Stuff, weight: &(dyn Fn(Vec3) -> ([u16; 4], [f32; 4]) + Sync)| {
            let mut mesh = skin(low, high, step, |p| solid(p, &j));
            for v in &mut mesh.vertices {
                // Where it is at rest, so the cloth's own shader can lay its threads on.
                v.color = v.position;
            }
            let (joints, weights) = on_every_core(mesh.vertices.len(), |i| weight(mesh.vertices[i].position.into())).into_iter().unzip();
            parts.push(Part { mesh, weights: SkinWeights { joints, weights }, stuff, surface: Some("parallax::cloth"), shadow: true });
        };
        let v = Vec3::new;
        let coat_bones = [HIPS, SPINE, CHEST, HEAD, ARM[0], ARM[0] + 1, ARM[1], ARM[1] + 1];
        drawn(&coat, v(-0.62, 0.53, -0.34), v(0.62, 1.88, 0.34), step, s.canvas, &|p| {
            let t = smoothstep(1.03, 0.82, p.y);
            let arm = p.x.abs() > 0.29 && p.y < 1.4;
            if arm || t <= 0.0 {
                return weigh(p, if p.y > 1.56 && p.x.abs() < 0.17 { &[HEAD, CHEST] } else { &coat_bones }, &j, if p.y > 1.4 { 0.035 } else { 0.022 });
            }
            // Down the skirts, from the hips to the four flaps.
            let round = Vec2::new(p.x, p.z).normalize_or(Vec2::X);
            let share = [(1.0, 1.0), (-1.0, 1.0), (1.0, -1.0), (-1.0, -1.0)].map(|(x, z)| (0.5 + 0.9 * round.x * x).clamp(0.0, 1.0) * (0.5 + 0.9 * round.y * z).clamp(0.0, 1.0));
            let all: f32 = share.iter().sum();
            let mut w = share.map(|s| s / all * t);
            let mut b = [SKIRT as u16, SKIRT as u16 + 1, SKIRT as u16 + 2, SKIRT as u16 + 3];
            // The hips take the place of the one with least.
            let least = (0..4).min_by(|a, b| w[*a].total_cmp(&w[*b])).unwrap();
            let lost = w[least];
            (b[least], w[least]) = (HIPS as u16, 1.0 - t + lost);
            (b, w)
        });
        let legs = [HIPS, LEG[0], LEG[0] + 1, LEG[1], LEG[1] + 1];
        drawn(&trousers, v(-0.25, 0.26, -0.2), v(0.25, 1.12, 0.2), step * 1.2, s.canvas.tinted(Vec3::new(0.62, 0.6, 0.62)), &|p| weigh(p, &legs, &j, 0.022));
        let ends = [LEG[0] + 1, LEG[0] + 2, LEG[1] + 1, LEG[1] + 2];
        let hands = [ARM[0] + 1, ARM[0] + 2, ARM[1] + 1, ARM[1] + 2];
        drawn(&leathers, v(-0.72, -0.01, -0.28), v(0.72, 1.55, 0.28), step * 0.85, s.leather, &|p| {
            if p.y < 0.6 {
                weigh(p, &ends, &j, 0.016)
            } else if p.x.abs() > 0.3 {
                weigh(p, &hands, &j, 0.012)
            } else {
                weigh(p, &[HIPS, SPINE, CHEST], &j, 0.03)
            }
        });
        drawn(&pack, v(-0.22, 1.05, -0.4), v(0.22, 1.6, -0.1), step, s.canvas.tinted(Vec3::new(0.9, 0.72, 0.5)), &|_| ([CHEST as u16, 0, 0, 0], [1.0, 0.0, 0.0, 0.0]));

        // The glass, and the ring it is set in.
        let face = Mat4::from_translation(v(0.0, 1.652, 0.028)) * Mat4::from_scale(v(0.096, 0.118, 0.108));
        let mut glass = Stuff::plain(v(0.006, 0.007, 0.009), 0.045, 0.0);
        glass.material.subsurface = 0.0;
        parts.push(stiff(moved(&ball(5), face), HEAD, glass));
        let mut brass = Mesh::default();
        let rim: Vec<Vec3> = (0..=64)
            .map(|i| {
                let (sin, cos) = (TAU * i as f32 / 64.0).sin_cos();
                let bow = 0.055 - 0.032 * (cos * cos) - 0.012 * sin * sin;
                v(cos * 0.0915, 1.65 + sin * 0.1155, 0.028 + bow + 0.024)
            })
            .collect();
        brass.append(&tube(&rim, 0.0068, 10), Mat4::IDENTITY);
        parts.push(stiff(crate::shapes::boxed(&brass), HEAD, s.brass));
        // Buttons, a buckle, and the lamp's mount.
        let mut metal = Mesh::default();
        for y in [1.42, 1.34, 1.26, 1.18, 1.11] {
            let button = turned(&[(0.0105, 0.0), (0.0105, 0.003), (0.007, 0.0055), (0.0, 0.006)].map(Vec2::from), 0.0, TAU, 20);
            metal.append(&button, Mat4::from_rotation_translation(Quat::from_rotation_x(PI * 0.5), v(0.024, y, 0.1475 - (y - 1.28).abs() * 0.03)));
        }
        for (x, y, z, w, h) in [(0.0, 1.055, 0.147, 0.056, 0.058), (0.105, 1.24, -0.306, 0.0, 0.0)] {
            if w > 0.0 {
                let mut frame = Mesh::default();
                for (dx, dy, sx, sy) in [(0.0, h * 0.5, w, 0.007), (0.0, -h * 0.5, w, 0.007), (w * 0.5, 0.0, 0.007, h), (-w * 0.5, 0.0, 0.007, h), (0.0, 0.0, 0.006, h)] {
                    slab(&mut frame, v(sx, sy, 0.007), 0.002, Mat4::from_translation(v(dx, dy, 0.0)));
                }
                metal.append(&frame, Mat4::from_translation(v(x, y, z)));
            }
        }
        parts.push(stiff(crate::shapes::boxed(&metal), SPINE, s.brass));
        let mut lamp = turned(&[(0.026, -0.05), (0.03, -0.044), (0.03, -0.034), (0.024, -0.03)].map(Vec2::from), 0.0, TAU, 28);
        lamp.append(&turned(&[(0.024, 0.032), (0.03, 0.036), (0.028, 0.048), (0.012, 0.06), (0.0, 0.062)].map(Vec2::from), 0.0, TAU, 28), Mat4::IDENTITY);
        for i in 0..5 {
            let a = TAU * i as f32 / 5.0;
            let o = v(a.sin() * 0.0275, 0.0, a.cos() * 0.0275);
            lamp.append(&tube(&[o - Vec3::Y * 0.04, o + Vec3::Y * 0.042], 0.0022, 6), Mat4::IDENTITY);
        }
        lamp.append(&hoop(0.018, 0.0025, 24, 6), Mat4::from_translation(v(0.0, 0.075, 0.0)) * Mat4::from_rotation_x(PI * 0.5));
        lamp.append(&tube(&[v(0.0, 0.095, 0.0), v(0.0, 0.125, 0.012), v(-0.02, 0.135, 0.05)], 0.005, 8), Mat4::IDENTITY);
        let hung = Mat4::from_translation(LANTERN);
        parts.push(stiff(moved(&crate::shapes::boxed(&lamp), hung), CHEST, s.brass));
        let mut flame = stiff(moved(&ball(3), hung * Mat4::from_scale(v(0.0195, 0.031, 0.0195))), CHEST, Stuff::glowing(Vec3::ONE, v(20.0, 11.5, 4.8)));
        flame.shadow = false;
        parts.push(flame);
        let _ = vertex;
        Self(parts)
    }

    /// Puts the body in the world, and gives what moves it.
    pub fn stand(self, commands: &mut Commands, meshes: &mut Assets<Mesh>) -> Palette {
        let palette: Palette = Arc::new(Mutex::new(vec![Mat4::IDENTITY; BONES]));
        let root = commands.spawn((Transform::IDENTITY, Root)).id();
        for part in self.0 {
            let across = part.stuff.across;
            let mesh = if part.surface.is_some() { part.mesh } else { part.stuff.on(&part.mesh) };
            let source = meshes.add(mesh.clone());
            let posed = meshes.add(mesh);
            let mut material = part.stuff.material;
            if part.surface.is_some() {
                material.flow = Vec2::new(1.0 / across, 0.0);
                material.normal_strength = 0.0;
                (material.emissive, material.color) = (Color::rgb(material.color.r, material.color.g, material.color.b), Color::WHITE);
            }
            let mut made = commands.spawn((Transform::IDENTITY, Mesh3d(posed), material, Skinned { source, weights: Arc::new(part.weights), palette: palette.clone() }, Parent(root), Bodily, Within::Both));
            if let Some(name) = part.surface {
                made.insert(Surface::new(name));
            }
            if !part.shadow {
                made.insert(NotShadowCaster);
            }
        }
        commands.spawn((Transform::IDENTITY, PointLight { color: Color::rgb(1.0, 0.66, 0.34), intensity: 0.13, range: 4.0, shadows: false }, PackLamp, Within::Outside));
        palette
    }
}

/// Where the pack's lamp hangs, at rest.
const LANTERN: Vec3 = Vec3::new(0.185, 1.33, -0.27);

/// Every entity of the body.
pub struct Bodily;
impl Component for Bodily {}

/// The one that stands where the traveller does, which the rest hang from.
pub struct Root;
impl Component for Root {}

/// The light the pack's lamp gives.
pub struct PackLamp;
impl Component for PackLamp {}

pub const SHADERS: [(&str, &str); 1] = [("parallax::cloth", include_str!("cloth.wgsl"))];

// ---- Movement -------------------------------------------------------------------------------

/// A foot: down where it was put, or on its way to the next place.
#[derive(Clone, Copy, Debug)]
struct Foot {
    /// Where the ankle's place on the ground is, and the way the foot points.
    at: Vec3,
    way: f32,
    from: Vec3,
    from_way: f32,
    /// How far through its swing, and nothing when it is down.
    swing: Option<f32>,
    /// How far through its time on the ground, 0 to 1.
    stood: f32,
}

/// A foot coming down.
#[derive(Clone, Copy, Debug)]
pub struct Footfall {
    pub at: Vec3,
    /// 0 for a soft step to 1 at a run.
    pub hard: f32,
    pub left: bool,
}

/// How the traveller stands and moves.
pub struct Traveller {
    pub at: Vec3,
    /// Which way they face, turning from +z toward +x.
    pub facing: f32,
    pub velocity: Vec2,
    feet: [Foot; 2],
    phase: f32,
    /// How much of a gait there is, 0 standing to 1.
    going: f32,
    clock: f32,
    turning: f32,
    lean: Vec2,
    skirts: [[f32; 2]; 4],
    drop: f32,
    /// Where the hands reach to, and how far they have got.
    pub reach: [Option<Vec3>; 2],
    reached: [(Vec3, f32); 2],
    /// The way they look, over the way they face: aside and up.
    pub gaze: Vec2,
    looking: Vec2,
}

pub const WALK: f32 = 1.6;
pub const RUN: f32 = 4.5;

fn turn_between(from: f32, to: f32) -> f32 {
    (to - from + PI).rem_euclid(TAU) - PI
}

fn toward(way: f32) -> Vec2 {
    Vec2::new(way.sin(), way.cos())
}

/// The turn that takes one direction to another, and a side of it to a side.
fn aim(from: Vec3, side: Vec3, to: Vec3, to_side: Vec3) -> Quat {
    let frame = |d: Vec3, s: Vec3| {
        let d = d.normalize();
        let s = s.reject_from(d).normalize_or(d.any_orthonormal_vector());
        Mat3::from_cols(d, s, d.cross(s))
    };
    Quat::from_mat3(&(frame(to, to_side) * frame(from, side).transpose()))
}

/// Where the middle joint of a limb is that reaches from one place toward another, bending
/// the way `pole` points; and the end it can reach.
fn bend(root: Vec3, end: Vec3, a: f32, b: f32, pole: Vec3) -> (Vec3, Vec3) {
    let d = (end - root).length().clamp((a - b).abs() + 1e-3, (a + b) * 0.9995);
    let way = (end - root).normalize_or(Vec3::NEG_Y);
    let along = (a * a - b * b + d * d) / (2.0 * d);
    let out = (a * a - along * along).max(0.0).sqrt();
    let side = pole.reject_from(way).normalize_or(way.any_orthonormal_vector());
    (root + way * along + side * out, root + way * d)
}

impl Traveller {
    pub fn new(at: Vec3, facing: f32) -> Self {
        let foot = |side: f32| {
            let across = Vec2::from_angle(-facing) * side * 0.1;
            let p = at + Vec3::new(across.x, 0.0, across.y);
            Foot { at: p, way: facing, from: p, from_way: facing, swing: None, stood: 0.0 }
        };
        Self {
            at,
            facing,
            velocity: Vec2::ZERO,
            feet: [foot(1.0), foot(-1.0)],
            phase: 0.0,
            going: 0.0,
            clock: 0.0,
            turning: 0.0,
            lean: Vec2::ZERO,
            skirts: [[0.0; 2]; 4],
            drop: 0.0,
            reach: [None; 2],
            reached: [(at, 0.0); 2],
            gaze: Vec2::ZERO,
            looking: Vec2::ZERO,
        }
    }

    /// To their left, level.
    fn left(&self) -> Vec2 {
        Vec2::new(self.facing.cos(), -self.facing.sin())
    }

    /// Moves toward the velocity wished for, over ground of the given height. What stands in
    /// the way is `blocked`: how far outside it a place is, more than nought being free.
    pub fn step(&mut self, dt: f32, wish: Vec2, ground: &dyn Fn(Vec2) -> f32, blocked: &dyn Fn(Vec2) -> f32) -> Vec<Footfall> {
        self.clock += dt;
        let was = self.velocity;
        // Quicker to stop than to start.
        let quick = if wish.length() < self.velocity.length() { 11.0 } else { 6.5 };
        self.velocity += (wish - self.velocity) * (1.0 - (-quick * dt).exp());
        if wish == Vec2::ZERO && self.velocity.length() < 0.05 {
            self.velocity = Vec2::ZERO;
        }
        let level = Vec2::new(self.at.x, self.at.z);
        let mut next = level + self.velocity * dt;
        // Slide along whatever is in the way.
        for _ in 0..3 {
            let into = blocked(next);
            if into >= 0.0 {
                break;
            }
            let e = 0.02;
            let slope = Vec2::new(blocked(next + Vec2::X * e) - blocked(next - Vec2::X * e), blocked(next + Vec2::Y * e) - blocked(next - Vec2::Y * e));
            next += slope.normalize_or_zero() * (-into + 0.001);
        }
        if blocked(next) < -0.05 && blocked(level) > blocked(next) {
            next = level;
        }
        let went = if dt > 0.0 { (next - level) / dt } else { Vec2::ZERO };
        self.velocity = self.velocity.clamp_length_max(went.length() + 0.4);
        let speed = went.length();
        let floor = ground(next);
        // Feet on a stair or a sill take the body up over a stride, not at once.
        let rise = floor - self.at.y;
        self.at = Vec3::new(next.x, if rise.abs() > 1.0 { floor } else { self.at.y + rise * (1.0 - (-9.0 * dt).exp()) }, next.y);
        if speed > 0.15 {
            let to = went.x.atan2(went.y);
            let turn = turn_between(self.facing, to);
            let by = turn * (1.0 - (-8.0 * dt).exp());
            self.facing += by;
            self.turning += (by / dt.max(1e-4) - self.turning) * (1.0 - (-6.0 * dt).exp());
        } else {
            self.turning *= (-6.0 * dt).exp();
        }
        let push = (self.velocity - was) / dt.max(1e-4);
        let (ahead, left) = (toward(self.facing), self.left());
        let want = Vec2::new(push.dot(left) * 0.012 + self.turning * speed * 0.018, push.dot(ahead) * 0.014 + smoothstep(1.5, 4.5, speed) * 0.16 + speed * 0.018);
        self.lean += (want.clamp(Vec2::new(-0.22, -0.2), Vec2::new(0.22, 0.34)) - self.lean) * (1.0 - (-7.0 * dt).exp());
        self.going += (smoothstep(0.1, 0.8, speed) - self.going) * (1.0 - (-9.0 * dt).exp());

        let falls = self.walk(dt, speed, went, ground);
        self.swing_skirts(dt, speed);
        for k in 0..2 {
            let (place, much) = &mut self.reached[k];
            if let Some(to) = self.reach[k] {
                *place = if *much < 0.02 { to } else { place.lerp(to, 1.0 - (-7.0 * dt).exp()) };
                *much += (1.0 - *much) * (1.0 - (-5.0 * dt).exp());
            } else {
                *much *= (-5.0 * dt).exp();
            }
        }
        self.looking += (self.gaze.clamp(Vec2::new(-1.0, -0.6), Vec2::new(1.0, 0.5)) - self.looking) * (1.0 - (-5.0 * dt).exp());
        falls
    }

    /// Lifts and sets down the feet.
    fn walk(&mut self, dt: f32, speed: f32, went: Vec2, ground: &dyn Fn(Vec2) -> f32) -> Vec<Footfall> {
        let mut falls = vec![];
        let run = smoothstep(2.0, 3.6, speed);
        // A stride (two steps) is longer the faster one goes, and at a run each foot is on
        // the ground for less of it.
        let stride = lerp(0.7 + speed * 0.4, 1.3 + speed * 0.27, run);
        let down = lerp(0.61, 0.33, run);
        let (ahead, left) = (toward(self.facing), self.left());
        if speed > 0.12 {
            let before = self.phase;
            self.phase = (self.phase + speed * dt / stride).fract();
            let time = stride / speed;
            for k in 0..2 {
                let side = if k == 0 { 1.0 } else { -1.0 };
                let own = |phase: f32| (phase + k as f32 * 0.5).fract();
                let (p, was) = (own(self.phase), own(before));
                let foot = &mut self.feet[k];
                if p < down {
                    if foot.swing.is_some() || was > p && foot.stood > 0.5 {
                        // It lands where it was going.
                        if foot.swing.take().is_some() {
                            falls.push(Footfall { at: foot.at, hard: lerp(0.35, 1.0, run), left: k == 0 });
                        }
                    }
                    foot.stood = p / down;
                } else {
                    if foot.swing.is_none() {
                        (foot.from, foot.from_way) = (foot.at, foot.way);
                    }
                    let t = (p - down) / (1.0 - down);
                    foot.swing = Some(t);
                    foot.stood = 0.0;
                    // Down again half its time on the ground ahead of the body, wherever the
                    // body will be by then.
                    let left_to_go = (1.0 - t) * (1.0 - down) * time;
                    let narrow = lerp(0.082, 0.045, run);
                    let place = Vec2::new(self.at.x, self.at.z) + went * (left_to_go + down * time * lerp(0.5, 0.36, run)) + left * side * narrow - ahead * 0.02;
                    foot.at = Vec3::new(place.x, ground(place), place.y);
                    foot.way = self.facing + self.turning * left_to_go * 0.6 + side * 0.1;
                }
            }
        } else {
            // Standing: a foot left behind steps under the body, one at a time.
            for k in 0..2 {
                let side = if k == 0 { 1.0 } else { -1.0 };
                let place = Vec2::new(self.at.x, self.at.z) + left * side * 0.105 + ahead * if k == 0 { 0.035 } else { -0.045 };
                let way = self.facing + side * 0.2;
                let other = self.feet[1 - k].swing.is_some();
                let foot = &mut self.feet[k];
                match foot.swing {
                    Some(t) => {
                        let t = t + dt / 0.34;
                        foot.at = Vec3::new(place.x, ground(place), place.y);
                        foot.way = way;
                        foot.swing = (t < 1.0).then_some(t);
                        if t >= 1.0 {
                            falls.push(Footfall { at: foot.at, hard: 0.2, left: k == 0 });
                        }
                    }
                    None => {
                        let off = Vec2::new(foot.at.x, foot.at.z).distance(place);
                        if !other && (off > 0.09 || turn_between(foot.way, way).abs() > 0.5) {
                            (foot.from, foot.from_way) = (foot.at, foot.way);
                            foot.swing = Some(0.0);
                        }
                    }
                }
                foot.stood = 0.3;
            }
        }
        falls
    }

    fn swing_skirts(&mut self, dt: f32, speed: f32) {
        // Each flap hangs from the hips and is pushed by the thigh before or behind it.
        let run = smoothstep(2.0, 3.6, speed);
        let swing = self.going * lerp(0.42, 0.75, run);
        let steps = (dt / 0.008).ceil().clamp(1.0, 12.0);
        for k in 0..4 {
            let leg = if k % 2 == 0 { 0.0 } else { 0.5 };
            let thigh = (TAU * (self.phase + leg)).cos() * swing;
            let blown = 0.03 * (self.clock * 1.7 + k as f32 * 1.9).sin() + 0.02 * (self.clock * 4.1 + k as f32).sin() * (1.0 + speed);
            let rest = if k < 2 { (thigh * 0.85).max(-0.05) } else { (thigh * 0.6).min(0.0) - speed * 0.05 - run * 0.12 } + blown;
            let [angle, rate] = &mut self.skirts[k];
            for _ in 0..steps as usize {
                let h = dt / steps;
                *rate += ((rest - *angle) * 150.0 - *rate * 13.0) * h;
                *angle += *rate * h;
            }
        }
    }

    /// Where a foot is now, how it is pitched (toe up is more than nought) and turned.
    fn foot(&self, k: usize) -> (Vec3, f32, f32) {
        let foot = &self.feet[k];
        let speed = self.velocity.length();
        let run = smoothstep(2.0, 3.6, speed);
        match foot.swing {
            Some(t) => {
                let ease = t * t * (3.0 - 2.0 * t);
                let going = self.going.max(0.3);
                let lift = lerp(0.075, 0.24, run) * going * (PI * t.powf(0.8)).sin().max(0.0);
                // The heel trails up behind at first and leads down at the end.
                let trail = lerp(0.03, 0.2, run) * (PI * (t * 1.35).min(1.0)).sin().max(0.0) * going;
                let mut at = foot.from.lerp(foot.at, ease);
                at.y = lerp(foot.from.y, foot.at.y, smoothstep(0.1, 0.75, t)).max(foot.from.y.min(foot.at.y)) + lift + trail * 0.5;
                let leaving = -lerp(0.85, 1.15, run) * going * (1.0 - smoothstep(0.0, 0.55, t));
                let coming = lerp(0.33, 0.06, run) * going * smoothstep(0.55, 0.95, t);
                (at, leaving + coming, foot.from_way + turn_between(foot.from_way, foot.way) * ease)
            }
            None => {
                let strike = lerp(0.33, 0.06, run) * self.going * (1.0 - smoothstep(0.0, 0.16, foot.stood));
                let off = -lerp(0.85, 1.15, run) * self.going * smoothstep(0.62, 1.0, foot.stood).powf(1.4);
                (foot.at, strike + off, foot.way)
            }
        }
    }

    /// Every bone, from where it was made to where it is, about the traveller's place.
    pub fn pose(&mut self, dt: f32) -> Vec<Mat4> {
        let j = joints();
        let home = Quat::from_rotation_y(-self.facing);
        let local = |p: Vec3| home * (p - self.at);
        let speed = self.velocity.length();
        let run = smoothstep(2.0, 3.6, speed);
        let go = self.going;
        let wave = |k: f32, shift: f32| (TAU * (self.phase * k + shift)).cos();
        let breath = (self.clock * 1.35).sin();

        // The ankles, from the feet: a pitched foot turns about its ball or its heel.
        let mut ankles = [(Vec3::ZERO, Quat::IDENTITY); 2];
        for k in 0..2 {
            let (at, pitch, way) = self.foot(k);
            let turn = Quat::from_rotation_y(way - self.facing) * Quat::from_rotation_x(-pitch);
            let flat = Quat::from_rotation_y(way - self.facing);
            let pivot = if pitch < 0.0 { Vec3::new(0.0, -ANKLE, 0.13) } else { Vec3::new(0.0, -ANKLE, -0.05) };
            ankles[k] = (local(at) + Vec3::Y * ANKLE + flat * pivot - turn * pivot, turn);
        }
        // The hips ride over the feet: lowest as both are down, a little toward the one that
        // bears, and never so high that a leg can't reach.
        let bob = lerp(-0.018 * wave(2.0, 0.0 - 0.02), -0.045 * wave(2.0, -lerp(0.0, 0.18, 1.0)), run) * go;
        let shift = 0.026 * go * wave(1.0, -0.15) * (1.0 - run * 0.4) + (1.0 - go) * 0.018 * (self.clock * 0.31).sin();
        let mut hips = Vec3::new(shift, j[HIPS].y + 0.02 - 0.065 * run - go * 0.012 + bob + (1.0 - go) * breath * 0.0015, self.lean.y * 0.1 * (1.0 - run) - 0.01);
        let swing_hips = 0.13 * go * (1.0 + run * 0.4);
        let hip_turn = Quat::from_rotation_y(-swing_hips * wave(1.0, 0.0)) * Quat::from_rotation_z(-0.05 * go * wave(1.0, -0.15) - self.lean.x * 0.4) * Quat::from_rotation_x(self.lean.y * 0.35 + run * 0.05);
        let hip = |k: usize, hips: Vec3| hips + hip_turn * (j[LEG[k]] - j[HIPS]);
        let mut need: f32 = 0.0;
        for (k, (ankle, _)) in ankles.iter().enumerate() {
            let h = hip(k, hips);
            let level = Vec2::new(h.x - ankle.x, h.z - ankle.z).length();
            let most = ((THIGH + SHIN) * 0.992).powi(2) - level * level;
            need = need.max(h.y - ankle.y - most.max(0.04).sqrt());
        }
        let need = need.clamp(0.0, 0.45);
        self.drop = if need > self.drop { need } else { self.drop + (need - self.drop) * (1.0 - (-14.0 * dt).exp()) };
        hips.y -= self.drop;

        let mut place = [Vec3::ZERO; BONES];
        let mut turn = [Quat::IDENTITY; BONES];
        (place[HIPS], turn[HIPS]) = (hips, hip_turn);
        // The back takes the lean and turns against the hips.
        let twist = swing_hips * 1.55 * wave(1.0, 0.0);
        let spine = Quat::from_rotation_y(twist * 0.5) * Quat::from_rotation_x(self.lean.y * 0.55) * Quat::from_rotation_z(-self.lean.x * 0.4);
        let hand_up = self.reached[0].1.max(self.reached[1].1);
        let chest = Quat::from_rotation_y(twist * 0.55 + self.looking.x * 0.12) * Quat::from_rotation_x(self.lean.y * 0.3 + hand_up * 0.1 + breath * 0.008 + 0.02);
        let hang = |parent: usize, child: usize, own: Quat, place: &mut [Vec3; BONES], turn: &mut [Quat; BONES]| {
            place[child] = place[parent] + turn[parent] * (j[child] - j[parent]);
            turn[child] = turn[parent] * own;
        };
        // Leave out most of the hips' own turn, so the shoulders stay the way one goes.
        hang(HIPS, SPINE, hip_turn.inverse().slerp(Quat::IDENTITY, 0.25) * spine, &mut place, &mut turn);
        hang(SPINE, CHEST, chest, &mut place, &mut turn);
        // The head keeps level, and looks where they look.
        hang(CHEST, HEAD, Quat::IDENTITY, &mut place, &mut turn);
        let level = Quat::from_rotation_y(self.looking.x * 0.8) * Quat::from_rotation_x(-self.looking.y * 0.8 + run * 0.05 + 0.03) * Quat::from_rotation_z(0.02 * go * wave(1.0, 0.1));
        turn[HEAD] = turn[HEAD].slerp(level, 0.86);

        for k in 0..2 {
            let side = if k == 0 { 1.0 } else { -1.0 };
            // Leg.
            let h = hip(k, hips);
            let (ankle, sole) = ankles[k];
            let ahead = (sole * Vec3::Z).with_y(0.0).normalize_or(Vec3::Z);
            let pole = (ahead + Vec3::Z * 0.6 + Vec3::X * side * 0.06).normalize();
            let (knee, ankle) = bend(h, ankle, THIGH, SHIN, pole);
            let (thigh, shin, foot) = (LEG[k], LEG[k] + 1, LEG[k] + 2);
            place[thigh] = h;
            turn[thigh] = aim(j[shin] - j[thigh], Vec3::Z, knee - h, pole);
            place[shin] = knee;
            turn[shin] = aim(j[foot] - j[shin], Vec3::Z, ankle - knee, pole);
            place[foot] = ankle;
            turn[foot] = sole;

            // Arm: it swings with the other leg, the elbow closing as one runs.
            let (upper, fore, hand) = (ARM[k], ARM[k] + 1, ARM[k] + 2);
            place[upper] = place[CHEST] + turn[CHEST] * (j[upper] - j[CHEST]);
            let swing = wave(1.0, if k == 0 { 0.5 } else { 0.0 } - 0.02) * go * lerp(0.33, 0.66, run) + 0.02 + (1.0 - go) * 0.012 * breath - run * 0.1;
            let flex = lerp(0.24 + 0.16 * go * (0.5 + 0.5 * wave(1.0, if k == 0 { 0.42 } else { 0.92 })), 1.5 + 0.25 * wave(1.0, if k == 0 { 0.5 } else { 0.0 }), run);
            let steady = Quat::from_rotation_y(twist * 0.4);
            let away = lerp(0.2, 0.17, go) + (1.0 - go) * 0.01 * (self.clock * 0.7 + side).sin();
            let down = steady * Vec3::new(side * away, -swing.cos(), swing.sin()).normalize();
            let hinge = steady * Vec3::new(-1.0, 0.0, side * -0.32).normalize();
            let back = hinge.cross(down).normalize();
            let back = if back.z > 0.0 { -back } else { back };
            let lower = (down * flex.cos() - back * flex.sin() - steady * Vec3::X * side * flex.sin() * 0.22 * (0.4 + run)).normalize();
            let mut elbow = place[upper] + down * UPPER;
            let mut wrist = elbow + lower * FORE;
            let (to, much) = self.reached[k];
            if much > 0.001 {
                let ease = much * much * (3.0 - 2.0 * much);
                let target = wrist.lerp(local(to) + Vec3::new(0.0, 0.035, -0.09), ease);
                (elbow, wrist) = bend(place[upper], target, UPPER, FORE, back.lerp(Vec3::new(side * 0.7, -0.75, -0.25), ease));
            }
            let pole = (elbow - place[upper].lerp(wrist, 0.5)).normalize_or(back);
            // As it was made the arm is straight, and its elbow would point back.
            turn[upper] = aim(j[fore] - j[upper], Vec3::NEG_Z, elbow - place[upper], pole);
            place[fore] = elbow;
            turn[fore] = aim(j[hand] - j[fore], Vec3::NEG_Z, wrist - elbow, pole);
            place[hand] = wrist;
            turn[hand] = turn[fore] * Quat::from_rotation_y(0.0) * Quat::from_axis_angle(Vec3::Z, side * (0.08 + much * -0.35));
        }
        for k in 0..4 {
            let b = SKIRT + k;
            place[b] = hips + hip_turn * (j[b] - j[HIPS]);
            let aside = if k % 2 == 0 { 1.0 } else { -1.0 };
            turn[b] = hip_turn.slerp(Quat::IDENTITY, 0.5) * Quat::from_rotation_x(-self.skirts[k][0]) * Quat::from_rotation_z(aside * 0.35 * self.skirts[k][0].abs());
        }
        (0..BONES).map(|b| Mat4::from_rotation_translation(turn[b], place[b]) * Mat4::from_translation(-j[b])).collect()
    }

    /// Where the traveller stands in the world.
    pub fn stands(&self) -> Transform {
        Transform::from_translation(self.at).with_rotation(Quat::from_rotation_y(self.facing))
    }

    pub fn tell(&self) -> String {
        format!("{:?} v {} drop {} feet {:?} {:?} {:?} {:?} phase {} going {}", self.at, self.velocity, self.drop, self.feet[0].at, self.feet[0].swing, self.feet[1].at, self.feet[1].swing, self.phase, self.going)
    }

    /// The eyes, and the pack's lamp, in the world, from the pose given.
    pub fn eyes(&self, pose: &[Mat4]) -> Vec3 {
        self.stands().matrix().transform_point3(pose[HEAD].transform_point3(Vec3::new(0.0, 1.665, 0.05)))
    }

    pub fn lamp(&self, pose: &[Mat4]) -> Vec3 {
        self.stands().matrix().transform_point3(pose[CHEST].transform_point3(LANTERN + Vec3::new(0.02, 0.0, -0.05)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn go(speed: f32, seconds: f32) -> (Traveller, Vec<Vec<(Vec3, bool)>>, usize) {
        let mut t = Traveller::new(Vec3::ZERO, 0.0);
        let (mut feet, mut falls) = (vec![vec![], vec![]], 0);
        for _ in 0..(seconds * 60.0) as usize {
            falls += t.step(1.0 / 60.0, Vec2::new(0.0, speed), &|_| 0.0, &|_| 1.0).len();
            let pose = t.pose(1.0 / 60.0);
            assert!(pose.iter().all(|m| m.is_finite()));
            for k in 0..2 {
                let sole = joints()[LEG[k] + 2] + Vec3::new(0.0, -ANKLE, 0.13);
                feet[k].push((t.stands().matrix().transform_point3(pose[LEG[k] + 2].transform_point3(sole)), t.feet[k].swing.is_none()));
            }
        }
        (t, feet, falls)
    }

    /// The ball of a foot that is down stays where it is, at a walk and at a run.
    #[test]
    fn feet_stay_put_while_they_bear() {
        for speed in [WALK, RUN] {
            let (t, feet, falls) = go(speed, 6.0);
            assert!((t.velocity.y - speed).abs() < 0.1 && t.at.z > speed * 5.0);
            assert!((8..40).contains(&falls), "{falls} steps in six seconds");
            for foot in feet {
                for pair in foot[120..].windows(2) {
                    if pair[0].1 && pair[1].1 {
                        assert!(pair[0].0.distance(pair[1].0) < 0.02, "at {speed} a foot slid from {} to {}", pair[0].0, pair[1].0);
                    }
                    assert!(pair[1].0.y > -0.06, "a foot is in the ground: {}", pair[1].0);
                }
            }
        }
    }

    #[test]
    fn standing_still_is_still() {
        let mut t = Traveller::new(Vec3::ZERO, 0.0);
        for _ in 0..120 {
            t.step(1.0 / 60.0, Vec2::ZERO, &|_| 0.0, &|_| 1.0);
        }
        let a = t.pose(1.0 / 60.0);
        t.step(1.0 / 60.0, Vec2::ZERO, &|_| 0.0, &|_| 1.0);
        let b = t.pose(1.0 / 60.0);
        for (x, y) in a.iter().zip(&b) {
            assert!(x.transform_point3(Vec3::Y).distance(y.transform_point3(Vec3::Y)) < 0.004);
        }
    }

    #[test]
    fn one_slides_along_a_wall_and_not_through_it() {
        let mut t = Traveller::new(Vec3::ZERO, 0.0);
        for _ in 0..240 {
            t.step(1.0 / 60.0, Vec2::new(1.0, 1.2), &|_| 0.0, &|p| 1.0 - p.y);
        }
        assert!(t.at.z < 1.02 && t.at.x > 2.0, "{}", t.at);
    }
}
