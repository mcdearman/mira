//! The Surveyor: a field coat of waxed canvas, boots, gloves and a pack, a hood, and a dark
//! glass where a face would be. The body is drawn as a skin over solids described by
//! distances. How it moves is in `motion.rs`.

use std::sync::{Arc, Mutex};

use mira::{
    glam::{Mat4, Quat, Vec2, Vec3},
    prelude::*,
    render::{Mesh, Palette, SkinWeights, Skinned, Surface, Within},
};

use crate::{
    motion::{handle, joints, ANKLE, ARM, BONES, CHEST, FLAME, GRIP, HEAD, HIPS, LEG, NOZZLE, SKIRT, SPINE, TOE},
    noise::{fractal3, gradient3, lerp, on_every_core, smoothstep},
    shapes::{ball, hoop, moved, skin, slab, tube, turned, vertex, PI, TAU},
    stuff::{Stuff, Stuffs},
};

// ---- Solids ---------------------------------------------------------------------------------

mod drape;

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
    let mut d = join(body, shoulders, 0.07) - drape::waist(p);
    for k in 0..2 {
        let (a, b, c) = (j[ARM[k]], j[ARM[k] + 1], j[ARM[k] + 2]);
        let cuff = b.lerp(c, 0.93);
        d = join(d, capsule(p, a, b, 0.072, 0.056), 0.05);
        d = join(d, capsule(p, b, cuff, 0.056, 0.05), 0.02);
        // A turned-back cuff.
        d = join(d, capsule(p, b.lerp(c, 0.72), cuff, 0.054, 0.056), 0.006);
        d -= drape::sleeve(p - b, (c - a).normalize_or(Vec3::NEG_Y));
    }
    // Skirts: a bell, open down the front.
    let t = ((1.04 - p.y) / 0.47).clamp(0.0, 1.0);
    let angle = p.x.atan2(p.z);
    let flare = Vec2::new(lerp(0.165, 0.262, t.powf(0.8)), lerp(0.13, 0.225, t.powf(0.8)));
    let fold = drape::pleats(angle, t);
    let round = (Vec2::new(p.x, p.z) / (flare * fold)).length();
    let wall = (round - 1.0) * flare.min_element();
    let mut bell = (wall.abs() - 0.0105).max(p.y - 1.06).max(0.57 + 0.012 * (angle * 7.0).sin() - p.y);
    let open = if p.z > 0.0 { 0.012 + 0.07 * t * t } else { -1.0 };
    bell = bell.max((open - p.x.abs()) * if t > 0.12 { 1.0 } else { -1.0 }).max(if t > 0.12 { -1.0 } else { wall.abs() - 0.0105 });
    d = join(d, bell, 0.014);
    // Full where the skirts are gathered to the waist, so there is no gap behind their top.
    d = join(d, egg(p, Vec3::new(0.0, 1.0, -0.002), Vec3::new(0.182, 0.085, 0.146)), 0.045);
    // The hood: a shell round the head, open in front, with a deep hem.
    let head = Vec3::new(0.0, 1.655, -0.01);
    let outside = join(egg(p, head + Vec3::new(0.0, 0.012, -0.018), Vec3::new(0.126, 0.153, 0.146)), capsule(p, Vec3::new(0.0, 1.5, -0.035), Vec3::new(0.0, 1.56, -0.03), 0.105, 0.094), 0.05);
    let peak = egg(p, head + Vec3::new(0.0, 0.05, -0.11), Vec3::new(0.078, 0.095, 0.1));
    let outside = join(outside, peak, 0.06);
    let inside = egg(p, head + Vec3::new(0.0, 0.002, 0.02), Vec3::new(0.1005, 0.125, 0.134));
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

/// How high the belt is.
const BELT: f32 = 1.055;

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
    // The belt and the pack's straps, over the shoulders and back under the arms: laid on the
    // coat as it is, folds and all, so that none of it is within the cloth.
    if (1.0..1.56).contains(&p.y) && p.x.abs() < 0.24 {
        let drawn_in = 0.03 * smoothstep(1.3, 1.12, p.y);
        let strap = ((p.x.abs() - 0.112 - drawn_in).abs() - 0.019).max(1.13 - p.y);
        let belt = (p.y - BELT).abs() - 0.024;
        let on = coat(p, j);
        d = d.min((on - 0.0085).max(-0.012 - on).max(strap.min(belt)));
    }
    d
}

/// The pack: a canvas box between two jets, with a rolled blanket on it.
fn pack(p: Vec3, _: &[Vec3; BONES]) -> f32 {
    let bulge = 0.01 * (1.0 - ((p.x / 0.12).powi(2) + ((p.y - 1.28) / 0.18).powi(2)).min(1.0));
    let body = block(p, Vec3::new(0.0, 1.285, -0.215), Vec3::new(0.118, 0.16, 0.066), 0.032) - bulge;
    let lid = block(p, Vec3::new(0.0, 1.425, -0.215), Vec3::new(0.124, 0.03, 0.074), 0.024);
    let pocket = block(p, Vec3::new(0.0, 1.235, -0.288), Vec3::new(0.078, 0.07, 0.022), 0.018);
    let roll = {
        let q = p - Vec3::new(0.0, 1.5, -0.215);
        let r = Vec2::new(q.y, q.z).length();
        let coil = 0.0025 * (r * 420.0).sin();
        (r - 0.05 - 0.004 * (q.x * 30.0).sin().abs()).max(q.x.abs() - 0.15 + coil)
    };
    let d = join(join(body, lid, 0.008), pocket, 0.008).min(roll);
    d - (1.0 - gradient3(p * 17.0, 21).abs() * 2.4).max(0.0) * 0.0035 - fractal3(p * 6.0, 3, 0.5, 22) * 0.006
}

/// The two jets: a brass bottle each with a cage and an intake, on a bronze frame; below them
/// bells that turn, and arms with handles that come down when they are lit. Each piece with what
/// moves it.
fn jets(s: &Stuffs) -> Vec<Part> {
    let v = Vec3::new;
    let j = joints();
    let lathe = |line: &[(f32, f32)], n: u32| turned(&line.iter().map(|p| Vec2::from(*p)).collect::<Vec<_>>(), 0.0, TAU, n);
    let (mut brass, mut bronze, mut iron) = (Mesh::default(), Mesh::default(), Mesh::default());
    let mut parts = vec![];
    for k in 0..2 {
        let side = if k == 0 { 1.0 } else { -1.0 };
        let at = |y: f32| Mat4::from_translation(v(side * 0.205, y, -0.285));
        // The bottle, turned with shoulders, and seams where its halves meet.
        let bottle = [(0.028, 1.118), (0.05, 1.125), (0.058, 1.14), (0.06, 1.17), (0.06, 1.3), (0.0625, 1.302), (0.0625, 1.312), (0.06, 1.314), (0.06, 1.41), (0.056, 1.435), (0.043, 1.455), (0.03, 1.463), (0.03, 1.476)];
        brass.append(&lathe(&bottle, 40), at(0.0));
        // Bands round it, and the intake: a grille under a raised cap.
        for y in [1.165, 1.4] {
            bronze.append(&lathe(&[(0.0605, y - 0.011), (0.0655, y - 0.009), (0.0655, y + 0.009), (0.0605, y + 0.011)], 40), at(0.0));
        }
        iron.append(&lathe(&[(0.036, 1.474), (0.04, 1.478), (0.04, 1.502), (0.036, 1.506)], 32), at(0.0));
        for i in 0..14 {
            let a = TAU * i as f32 / 14.0;
            let o = v(a.sin() * 0.041, 0.0, a.cos() * 0.041);
            bronze.append(&tube(&[o + Vec3::Y * 1.474, o + Vec3::Y * 1.507], 0.0025, 6), at(0.0));
        }
        brass.append(&lathe(&[(0.0, 1.503), (0.052, 1.503), (0.053, 1.508), (0.046, 1.521), (0.026, 1.534), (0.0, 1.538)], 36), at(0.0));
        // The frame that ties it to the pack.
        for y in [1.17, 1.38] {
            let line = [v(side * 0.07, y, -0.262), v(side * 0.12, y, -0.292), v(side * 0.152, y, -0.293)];
            bronze.append(&tube(&line, 0.009, 10), Mat4::IDENTITY);
        }
        // A pipe from its shoulder down to the bell's collar.
        let pipe: Vec<Vec3> = (0..=16)
            .map(|i| {
                let t = i as f32 / 16.0;
                v(side * (0.205 - 0.074 * (t * PI).sin().powf(0.35) * 0.92), 1.43 - 0.325 * t, -0.285 - 0.045 * (t * PI).sin().powf(0.5))
            })
            .collect();
        iron.append(&tube(&pipe, 0.0065, 8), Mat4::IDENTITY);
        bronze.append(&lathe(&[(0.0, 1.09), (0.034, 1.09), (0.039, 1.096), (0.039, 1.114), (0.03, 1.122)], 32), at(0.0));

        // The bell: thin, flared, and burnt within.
        let mut bell = lathe(&[(0.058, 0.965), (0.06, 0.968), (0.054, 0.99), (0.043, 1.02), (0.032, 1.045), (0.026, 1.062), (0.03, 1.072), (0.03, 1.084), (0.0, 1.092)], 40);
        for y in [0.985f32, 1.012] {
            let r = lerp(0.056, 0.046, (y - 0.985) / 0.027);
            bell.append(&hoop(r + 0.001, 0.0022, 40, 6), Mat4::from_translation(Vec3::Y * y));
        }
        parts.push(stiff(crate::shapes::boxed(&moved(&bell, at(0.0))), NOZZLE + k, s.bronze));
        let within = lathe(&[(0.0, 1.06), (0.02, 1.055), (0.028, 1.04), (0.04, 1.015), (0.051, 0.988), (0.0575, 0.966)], 40);
        parts.push(stiff(moved(&within, at(0.0)), NOZZLE + k, Stuff::plain(v(0.05, 0.045, 0.042), 0.55, 0.6)));

        // The arm: from a pin on the pack's side, forward under the elbow to an upright handle.
        let pin = j[GRIP + k];
        let hand = handle(k);
        let mut arm = tube(&[pin, pin + v(side * 0.045, -0.02, 0.05), v(side * 0.285, 1.075, -0.06), v(side * 0.292, 1.035, 0.1), hand + v(side * 0.012, -0.062, 0.0)], 0.0095, 12);
        arm.append(&hoop(0.016, 0.006, 24, 8), Mat4::from_translation(pin) * Mat4::from_rotation_z(PI * 0.5));
        arm.append(&ball(2), Mat4::from_translation(hand + v(side * 0.012, -0.062, 0.0)) * Mat4::from_scale(Vec3::splat(0.014)));
        parts.push(stiff(crate::shapes::boxed(&arm), GRIP + k, s.bronze));
        let grip = lathe(&[(0.0, -0.058), (0.015, -0.056), (0.0165, -0.045), (0.0145, -0.02), (0.016, 0.0), (0.0145, 0.022), (0.0165, 0.045), (0.013, 0.058), (0.0, 0.06)], 20);
        parts.push(stiff(moved(&grip, Mat4::from_translation(hand) * Mat4::from_rotation_x(0.18)), GRIP + k, s.leather));
        let cap = lathe(&[(0.0, 0.06), (0.012, 0.061), (0.012, 0.069), (0.0, 0.071)], 16);
        parts.push(stiff(moved(&cap, Mat4::from_translation(hand) * Mat4::from_rotation_x(0.18)), GRIP + k, s.brass));

        // The flame, of its full length: its bone draws it in and out.
        let top = j[FLAME + k].y + 0.012;
        let line: Vec<Vec2> = (0..=28)
            .map(|i| {
                let t = i as f32 / 28.0;
                Vec2::new((0.046 * (1.0 - t).powf(0.55) * (1.0 + 0.5 * t)).max(0.0), top - 0.62 * t)
            })
            .rev()
            .collect();
        let mut fire = turned(&line, 0.0, TAU, 28);
        for q in &mut fire.vertices {
            // How far down it is, for its shader.
            q.color = [(top - q.position[1]) / 0.62, k as f32, 0.0];
        }
        let mut hot = Stuff::glowing(Vec3::ZERO, v(5.0, 9.0, 22.0));
        hot.material.roughness = 1.0;
        let mut flame = stiff(moved(&fire, at(0.0)), FLAME + k, hot);
        flame.surface = Some("parallax::flame");
        flame.shadow = false;
        parts.push(flame);
    }
    parts.push(stiff(crate::shapes::boxed(&brass), CHEST, s.brass));
    parts.push(stiff(crate::shapes::boxed(&bronze), CHEST, s.bronze));
    parts.push(stiff(crate::shapes::boxed(&iron), CHEST, s.iron));
    parts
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
            b if (SKIRT..SKIRT + 4).contains(&b) => j[b] - Vec3::Y * 0.4,
            b if b == TOE || b == TOE + 1 => j[b] + Vec3::Z * 0.09,
            b if b == LEG[0] + 2 || b == LEG[1] + 2 => j[b] + Vec3::new(0.0, -0.06, 0.1),
            b if b == ARM[0] + 2 || b == ARM[1] + 2 => j[b] + (j[b] - j[b - 1]) * 0.35,
            b => j[b + 1],
        }
    };
    let mut near: Vec<(f32, usize)> = among
        .iter()
        .filter(|b| match **b {
            // Never the other side's limb.
            b if (ARM[0]..ARM[0] + 3).contains(&b) || (LEG[0]..LEG[0] + 3).contains(&b) || b == TOE => p.x > -0.02,
            b if (ARM[1]..ARM[1] + 3).contains(&b) || (LEG[1]..LEG[1] + 3).contains(&b) || b == TOE + 1 => p.x < 0.02,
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
    /// Which pattern its seams follow: 1 the coat's, 2 the pack's, 0 none.
    sewn: f32,
}

fn stiff(mesh: Mesh, bone: usize, stuff: Stuff) -> Part {
    let n = mesh.vertices.len();
    Part { mesh, weights: SkinWeights { joints: vec![[bone as u16, 0, 0, 0]; n], weights: vec![[1.0, 0.0, 0.0, 0.0]; n] }, stuff, surface: None, shadow: true, sewn: 0.0 }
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
            parts.push(Part { mesh, weights: SkinWeights { joints, weights }, stuff, surface: Some("parallax::cloth"), shadow: true, sewn: 0.0 });
        };
        let v = Vec3::new;
        let coat_bones = [HIPS, SPINE, CHEST, HEAD, ARM[0], ARM[0] + 1, ARM[1], ARM[1] + 1];
        let clothed = |p: Vec3| {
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
        };
        drawn(&coat, v(-0.62, 0.53, -0.34), v(0.62, 1.88, 0.34), step, s.canvas, &clothed);
        let legs = [HIPS, LEG[0], LEG[0] + 1, LEG[1], LEG[1] + 1];
        drawn(&trousers, v(-0.25, 0.26, -0.2), v(0.25, 1.12, 0.2), step * 1.2, s.canvas.tinted(Vec3::new(0.62, 0.6, 0.62)), &|p| weigh(p, &legs, &j, 0.022));
        let ends = [LEG[0] + 1, LEG[0] + 2, TOE, LEG[1] + 1, LEG[1] + 2, TOE + 1];
        let hands = [ARM[0] + 1, ARM[0] + 2, ARM[1] + 1, ARM[1] + 2];
        drawn(&leathers, v(-0.72, -0.01, -0.28), v(0.72, 1.55, 0.28), step * 0.85, s.leather, &|p| {
            if p.y < 0.6 {
                weigh(p, &ends, &j, 0.016)
            } else if p.x.abs() > 0.3 {
                weigh(p, &hands, &j, 0.012)
            } else {
                // It goes with the coat it lies on.
                clothed(p)
            }
        });
        drawn(&pack, v(-0.22, 1.05, -0.4), v(0.22, 1.6, -0.1), step, s.canvas.tinted(Vec3::new(0.9, 0.72, 0.5)), &|_| ([CHEST as u16, 0, 0, 0], [1.0, 0.0, 0.0, 0.0]));

        // The coat was drawn first, and the pack last.
        parts[0].sewn = 1.0;
        parts.last_mut().unwrap().sewn = 2.0;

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
        // The buckle lies on the belt, wherever the coat has put that.
        let front = (0..200).map(|i| 0.25 - i as f32 * 0.001).find(|z| coat(v(0.0, BELT, *z), &j) < 0.0085).unwrap_or(0.147) + 0.003;
        for (x, y, z, w, h) in [(0.0, BELT, front, 0.056, 0.058), (0.105, 1.24, -0.306, 0.0, 0.0)] {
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
        lamp.append(&tube(&[v(0.0, 0.095, 0.0), v(0.0, 0.125, 0.012), v(0.0, 0.135, 0.05)], 0.005, 8), Mat4::IDENTITY);
        let hung = Mat4::from_translation(LANTERN);
        parts.push(stiff(moved(&crate::shapes::boxed(&lamp), hung), CHEST, s.brass));
        parts.extend(jets(s));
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
            if part.surface == Some("parallax::cloth") {
                material.flow = Vec2::new(1.0 / across, part.sewn);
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
        commands.spawn((Transform::IDENTITY, PointLight { color: Color::rgb(0.55, 0.72, 1.0), intensity: 0.0, range: 7.0, shadows: false }, Fire, Within::Outside));
        palette
    }
}

/// Where the pack's lamp hangs, at rest.
pub const LANTERN: Vec3 = Vec3::new(0.0, 1.2, -0.355);

/// Every entity of the body.
pub struct Bodily;
impl Component for Bodily {}

/// The one that stands where the traveller does, which the rest hang from.
pub struct Root;
impl Component for Root {}

/// The light its jets give.
pub struct Fire;
impl Component for Fire {}

/// The light the pack's lamp gives.
pub struct PackLamp;
impl Component for PackLamp {}

pub const SHADERS: [(&str, &str); 2] = [("parallax::cloth", include_str!("cloth.wgsl")), ("parallax::flame", include_str!("flame.wgsl"))];
