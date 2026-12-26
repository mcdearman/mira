//! What stands in the fields: trees, bales, barns, silos, houses and fences.

use std::f32::consts::{FRAC_PI_2, PI, TAU};

use mira::{prelude::*, render::Vertex};

mod detail;

use super::shape::{hex, Shape, Skin};
use super::things::{finish, rough};
use super::Pieces;
use crate::land::hash;

/// Between nought and one, the same each time it is asked.
fn chance(a: usize, b: usize, k: u32) -> f32 {
    hash(a as i32, b as i32, k) as f32 / u32::MAX as f32
}

/// `count` ways, spread evenly all round: a spiral from the bottom of a ball to its top.
fn spread(i: usize, count: usize) -> Vec3 {
    let y = 1.0 - 2.0 * (i as f32 + 0.5) / count as f32;
    let out = (1.0 - y * y).sqrt();
    let (sin, cos) = (i as f32 * 2.399_963).sin_cos();
    Vec3::new(cos * out, y, sin * out)
}

/// A tree's bough: where its leaves are gathered, and how big a mass they make.
struct Lobe {
    at: Vec3,
    half: Vec3,
}

/// The three kinds, a broad field oak, a tall poplar and a round-headed maple: their boughs,
/// where the trunk forks, and their darkest and lightest greens.
fn lobes(kind: u8) -> (Vec<Lobe>, f32, [u32; 2]) {
    let ball = |x: f32, y: f32, z: f32, r: f32, flat: f32| Lobe { at: Vec3::new(x, y, z), half: Vec3::new(r, r * flat, r) };
    match kind % 3 {
        0 => (
            vec![
                ball(0.0, 6.9, 0.0, 2.5, 0.8), ball(2.3, 5.6, 0.7, 2.1, 0.7), ball(-2.2, 5.9, 0.9, 2.0, 0.72), ball(0.6, 5.3, 2.4, 1.9, 0.72),
                ball(-0.7, 5.6, -2.3, 2.1, 0.72), ball(1.4, 7.9, -0.9, 1.6, 0.75), ball(-1.4, 7.8, -0.4, 1.7, 0.72), ball(2.2, 4.5, -1.5, 1.4, 0.65), ball(-2.6, 4.6, -0.9, 1.4, 0.65),
            ],
            3.4,
            [0x34481f, 0x7d8f43],
        ),
        1 => (
            vec![
                ball(0.0, 3.4, 0.0, 1.15, 1.4), ball(0.35, 5.2, 0.2, 1.25, 1.35), ball(-0.35, 6.4, -0.2, 1.25, 1.35), ball(0.2, 8.0, -0.2, 1.15, 1.4),
                ball(-0.15, 9.6, 0.15, 0.95, 1.5), ball(0.05, 11.2, 0.0, 0.62, 2.0), ball(-0.4, 4.4, 0.4, 0.95, 1.4),
            ],
            2.2,
            [0x3a5226, 0x8a9d4c],
        ),
        _ => (
            vec![
                ball(0.0, 5.0, 0.0, 2.2, 0.95), ball(1.3, 4.5, 0.9, 1.6, 0.9), ball(-1.4, 4.6, 0.5, 1.6, 0.9), ball(0.1, 4.4, -1.5, 1.6, 0.9),
                ball(0.3, 6.6, 0.2, 1.75, 0.9), ball(-0.6, 7.3, -0.3, 1.2, 0.95), ball(0.0, 3.6, 1.3, 1.3, 0.75),
            ],
            2.5,
            [0x3d4c20, 0x93954a],
        ),
    }
}

/// A tree with its foot at the origin. Its crown is masses of leaves on boughs: each a rough
/// dark core, and round that a coat of small sprays, every one a ragged leafy shape turned a
/// little its own way, which make the broken edge a tree has against the sky.
pub fn tree(kind: u8, far: bool) -> Pieces {
    let (lobes, fork, [dark, light]) = lobes(kind);
    let (dark, light) = (hex(dark), hex(light));
    let mut s = Shape::default();
    let bark = Skin(0, hex(0x5a4c3d));
    let middle = lobes.iter().map(|l| l.at).sum::<Vec3>() / lobes.len() as f32;
    let top = lobes.iter().map(|l| l.at.y + l.half.y).fold(0.0, f32::max);
    let low = lobes.iter().map(|l| l.at.y - l.half.y).fold(f32::MAX, f32::min);
    let shade = |p: Vec3, way: Vec3, vary: f32| {
        // Light above and outside, dark beneath and within.
        let up = ((p.y - low) / (top - low)).clamp(0.0, 1.0);
        let exposure = ((p - middle).length() / (top - low)).min(0.6);
        let sun = (0.55 * up + 0.31 * way.y + 0.4 * exposure + 0.32 * (vary - 0.5)).clamp(0.0, 1.0);
        dark.lerp(light, sun) * Vec3::new(0.71 + 0.4 * sun, 0.82 + 0.18 * sun, 1.04 - 0.26 * sun)
    };
    // How many of the leaves' triangles are the boughs' cores, which are put down first.
    let cores;
    if far {
        s.tube(bark, &[Vec3::Y * -0.3, Vec3::Y * (fork + 1.0)], &[0.24, 0.16], 3);
        // One rough mass over all the boughs, that keeps the tree's outline and shading.
        let (sides, rows) = (8, 6);
        let at = |k: usize, r: usize| {
            let turn = TAU * (k % sides) as f32 / sides as f32 + r as f32 * 0.3;
            let way = Vec3::new(turn.cos(), 0.0, turn.sin());
            // Rows gathered towards the top and the bottom, where the outline turns fastest.
            let y = low + (top - low) * (0.5 - 0.5 * (PI * r as f32 / rows as f32).cos());
            // As far out that way, at that height, as any bough reaches.
            let reach = lobes.iter().map(|l| {
                let t = (y - l.at.y) / l.half.y;
                if t.abs() > 1.0 { 0.0 } else { l.at.dot(way) + l.half.x * (1.0 - t * t).sqrt() }
            }).fold(0.0, f32::max);
            if r == 0 || r == rows {
                return Vec3::new(middle.x, y, middle.z);
            }
            Vec3::Y * y + way * reach * (0.8 + 0.2 * chance(k % sides, r, 7 + kind as u32))
        };
        // Lit bough by bough, as the near one is: by which way it lies from the whole tree's middle
        // a tall one would be dark to the waist and bright above it.
        let way = |p: Vec3| {
            let nearest = lobes.iter().min_by(|a, b| ((p - a.at) / a.half).length().total_cmp(&((p - b.at) / b.half).length()));
            nearest.map_or(Vec3::Y, |l| ((p - l.at) / l.half).normalize_or(Vec3::Y))
        };
        // And towards the top a little darker than its leaves, for the near one's shade shows
        // between them there.
        let shade = |p: Vec3, vary: f32| shade(p, way(p), vary) * (1.02 - 0.2 * ((p.y - low) / (top - low)));
        s.sheet(sides + 1, rows + 1, at, |k, r| Some(Skin(1, shade(at(k, r).lerp(at(k + 1, r + 1), 0.5), chance(k, r, 3)))));
        cores = s.count(1);
        // And a few great ragged sprays, to break its edge.
        let tall = top - low;
        let count = 20;
        for i in 0..count {
            let way = spread(i, count);
            let y = low + tall * (0.5 + 0.44 * way.y);
            let out = lobes.iter().map(|l| {
                let t = (y - l.at.y) / l.half.y;
                if t.abs() > 1.0 { 0.0 } else { l.at.dot(Vec3::new(way.x, 0.0, way.z).normalize_or_zero()) + l.half.x * (1.0 - t * t).sqrt() }
            }).fold(0.0, f32::max);
            let at = Vec3::new(middle.x, y, middle.z) + Vec3::new(way.x, 0.0, way.z).normalize_or_zero() * out * 0.72;
            blades(&mut s, at, 1.35 + 0.5 * chance(i, 5, 6), way, shade(at, 0.5), 9000 + i);
        }
    } else {
        s.tube(bark, &[Vec3::Y * -0.4, Vec3::Y * 0.25, Vec3::new(0.05, fork * 0.6, 0.0), Vec3::new(0.0, fork + 0.6, 0.05)], &[0.42, 0.27, 0.21, 0.17], 8);
        for (i, l) in lobes.iter().enumerate() {
            let from = Vec3::Y * (fork * (0.75 + 0.3 * chance(i, 0, 1)));
            detail::branch(&mut s, from, l.at, i, kind);
        }
        // Triangles are few: the coat gets what the cores leave, by how large each bough is.
        let area = |l: &Lobe| l.half.x * l.half.x + 2.0 * l.half.x * l.half.y;
        let all: f32 = lobes.iter().map(area).sum();
        for (i, l) in lobes.iter().enumerate() {
            let (sides, rows) = (7, 5);
            let core = |k: usize, r: usize| {
                let turn = TAU * (k % sides) as f32 / sides as f32 + i as f32;
                let (out, up) = (PI * r as f32 / rows as f32).sin_cos();
                let rough = 0.74 + 0.16 * chance(k % sides + r * 9, i, 5);
                l.at + Vec3::new(out * turn.cos(), -up, out * turn.sin()) * l.half * rough
            };
            s.sheet(sides + 1, rows + 1, core, |k, r| {
                let p = core(k, r);
                Some(Skin(1, shade(p, (p - l.at).normalize_or(Vec3::Y), 0.1) * 0.75))
            });
        }
        cores = s.count(1);
        for (i, l) in lobes.iter().enumerate() {
            let count = (all / area(l)).recip() * 690.0;
            for j in 0..count as usize {
                let way = spread(j, count as usize);
                let at = l.at + way * l.half * (0.84 + 0.2 * chance(i, j, 11));
                // Sprays buried in the next bough would never be seen.
                if lobes.iter().enumerate().any(|(o, other)| o != i && ((at - other.at) / other.half).length() < 0.78) {
                    continue;
                }
                spray(&mut s, at, l, way, shade(at, way, chance(i, j, 13)), i * 997 + j);
            }
        }
    }
    // Leaves are lit as the mass they make up, not each by the way it happens to face: soft,
    // rounded light, and no glitter as it is driven past.
    let mut pieces = finish(&s, 60.0, &[rough(0.95), Material { roughness: 0.85, translucency: 0.35, double_sided: true, ..Default::default() }]);
    if let Some((leaves, _)) = pieces.get_mut(1) {
        *leaves = pictured(leaves, cores);
        for v in &mut leaves.vertices {
            let p = Vec3::from(v.position);
            let nearest = lobes.iter().min_by(|a, b| ((p - a.at) / a.half).length().total_cmp(&((p - b.at) / b.half).length()));
            let own = nearest.map_or(Vec3::Y, |l| ((p - l.at) / l.half).normalize_or(Vec3::Y));
            let whole = ((p - middle) / Vec3::new(1.0, 1.3, 1.0)).normalize_or(Vec3::Y);
            v.normal = (own * 0.6 + whole * 0.4 + Vec3::Y * 0.15).normalize_or(Vec3::Y).into();
        }
    }
    pieces
}

/// Gives each triangle of the leaves its own part of [`leaf_picture`]: the first `cores` the
/// close-set leaves on its right, the rest a spray from its left.
fn pictured(mesh: &Mesh, cores: usize) -> Mesh {
    let mut out = Mesh::default();
    for (i, t) in mesh.indices.chunks(3).enumerate() {
        // The two halves of a square come one after the other.
        let uv = if i >= cores {
            [[0.02, 0.98], [0.25, 0.02], [0.48, 0.98]]
        } else if i % 2 == 0 {
            [[0.52, 0.98], [0.52, 0.02], [0.98, 0.02]]
        } else {
            [[0.52, 0.98], [0.98, 0.02], [0.98, 0.98]]
        };
        for (&k, uv) in t.iter().zip(uv) {
            out.indices.push(out.vertices.len() as u32);
            out.vertices.push(Vertex { uv, ..mesh.vertices[k as usize] });
        }
    }
    out
}

/// Leaves, for a tree's second piece: give its material this as `base_color_texture`, as
/// [`leafed`] does. On the left is a spray, cut out by its alpha, its foot along the bottom and
/// its tip at the top; on the right leaves set close, with no gaps. Pale, for the mesh gives
/// the colour.
pub fn leaf_picture() -> Image {
    const W: usize = 512;
    const H: usize = 256;
    let mut data = vec![0u8; W * H * 4];
    // Under the leaves on the right, and unseen on the left, a middling green-grey: a smaller
    // copy of the picture mixes it in at the leaves' edges.
    for (i, p) in data.chunks_mut(4).enumerate() {
        p.copy_from_slice(&[118, 122, 108, if i % W >= W / 2 { 255 } else { 0 }]);
    }
    let mut leaf = |at: Vec2, turn: f32, long: f32, light: f32| {
        let (way, across) = (Vec2::from_angle(turn), Vec2::from_angle(turn).perp());
        let r = long.ceil() as i32;
        let left = at.x < W as f32 * 0.5;
        for y in (at.y as i32 - r).max(0)..(at.y as i32 + r).min(H as i32) {
            for x in (at.x as i32 - r).max(0)..(at.x as i32 + r).min(W as i32) {
                let p = Vec2::new(x as f32 + 0.5, y as f32 + 0.5) - at;
                let (a, b) = (p.dot(way) / long, p.dot(across) / long);
                // Pointed at the tip, round at the stalk.
                let wide = 0.36 * (1.0 - a * a).max(0.0) * (1.0 - 0.35 * a);
                if a.abs() < 1.0 && b.abs() < wide && (x < W as i32 / 2) == left {
                    let rib = if b.abs() < 0.03 { 0.88 } else if b > 0.0 { 1.0 } else { 0.9 };
                    let c = light * rib;
                    let i = (y as usize * W + x as usize) * 4;
                    data[i..i + 4].copy_from_slice(&[(236.0 * c) as u8, (244.0 * c) as u8, (212.0 * c) as u8, 255]);
                }
            }
        }
    };
    for i in 0..520 {
        let c = |k: u32| chance(i, 1, 40 + k);
        leaf(Vec2::new(256.0 + 256.0 * c(0), 256.0 * c(1)), c(2) * TAU, 13.0 + 9.0 * c(3), 0.55 + 0.42 * c(4));
    }
    for i in 0..150 {
        let c = |k: u32| chance(i, 2, 50 + k);
        // Within the triangle the blade is, and far enough from its edges not to be cut by them.
        let up = c(0).powf(1.4);
        let half = 0.46 * (1.0 - up);
        let at = Vec2::new(128.0 + (c(1) * 2.0 - 1.0) * (half * 230.0 - 14.0).max(0.0), 236.0 - up * 205.0);
        let out = (at.x - 128.0) / 128.0;
        leaf(at, -TAU / 4.0 + out * 1.4 + (c(2) - 0.5) * 1.5, 11.0 + 6.0 * c(3), 0.62 + 0.38 * c(4));
    }
    Image::from_rgba(W as u32, H as u32, data, true)
}

/// A tree's pieces with [`leaf_picture`], put among the game's pictures once, on its leaves.
/// Without it a tree is still a tree, its sprays plain pointed blades.
pub fn leafed(mut tree: Pieces, picture: Handle<Image>) -> Pieces {
    if let Some((_, look)) = tree.get_mut(1) {
        (look.base_color_texture, look.alpha_cutoff) = (Some(picture), Some(0.4));
    }
    tree
}

/// A ragged spray of leaves on the outside of a bough: three pointed blades from one place, facing out from the bough.
fn spray(s: &mut Shape, at: Vec3, l: &Lobe, way: Vec3, colour: Vec3, seed: usize) {
    let size = (0.62 + 0.34 * chance(seed, 0, 20)) * (l.half.x / 1.8).clamp(0.75, 1.15);
    blades(s, at, size, way, colour, seed);
}

/// Three blades `size` long about a place, facing about the way it is from the bough's middle.
fn blades(s: &mut Shape, at: Vec3, size: f32, way: Vec3, colour: Vec3, seed: usize) {
    let c = |k: u32| chance(seed, 0, 20 + k);
    let tilt = (way + Vec3::new(c(1) - 0.5, c(2) - 0.35, c(3) - 0.5) * 1.2).normalize_or(Vec3::Y);
    let side = tilt.any_orthonormal_vector();
    let other = tilt.cross(side);
    let turn = c(4) * TAU;
    for k in 0..3 {
        let a = turn + TAU * k as f32 / 3.0 + (chance(seed, k, 31) - 0.5) * 0.9;
        let long = size * (0.8 + 0.6 * chance(seed, k, 32));
        let dir = |a: f32| side * a.cos() + other * a.sin();
        let tip = at + dir(a) * long - tilt * long * 0.25;
        let skin = Skin(1, colour * (0.88 + 0.24 * chance(seed, k, 33)));
        s.tri(skin, [at + dir(a - 1.1) * long * 0.45, tip, at + dir(a + 1.1) * long * 0.45]);
    }
}

/// A round bale on its side: rolled straw, its ends a spiral.
pub fn bale() -> Pieces {
    let mut s = Shape::default();
    let straw = |by: f32| Skin(0, hex(0xc2a25c) * by);
    let sides = 24;
    let (r, h) = (0.75, 0.6);
    s.turned(&[
        (h - 0.05, 0.0, straw(0.62)), (h - 0.02, 0.14, straw(0.85)), (h - 0.035, 0.26, straw(0.66)), (h - 0.005, 0.38, straw(0.9)), (h - 0.03, 0.5, straw(0.7)), (h, 0.6, straw(0.92)),
        (h - 0.02, 0.7, straw(0.95)), (h - 0.08, r, straw(1.0)), (0.2, r - 0.008, straw(0.93)), (-0.2, r - 0.008, straw(1.0)), (-h + 0.08, r, straw(0.95)), (-h + 0.02, 0.7, straw(0.92)),
        (-h, 0.6, straw(0.7)), (-h + 0.03, 0.5, straw(0.9)), (-h + 0.005, 0.38, straw(0.66)), (-h + 0.035, 0.26, straw(0.85)), (-h + 0.02, 0.14, straw(0.62)), (-h + 0.05, 0.0, straw(0.62)),
    ], sides);
    s.recolour(|p, Skin(i, c)| {
        // Streaks along the roll, and a sun-bleached top.
        let a = p.y.atan2(p.z);
        let streak = 0.95 + 0.08 * chance((a * 30.0) as i32 as usize, (p.x * 5.0) as i32 as usize, 4);
        Skin(i, c * streak * (1.0 + 0.1 * p.y))
    });
    finish(&s, 40.0, &[rough(0.95)])
}

/// Upright boards on a flat wall: strips by turns a little lighter and darker, which reads as
/// planks from any way off. `corner` is the wall's bottom left from outside.
fn planks(s: &mut Shape, colour: Vec3, corner: Vec3, along: Vec3, high: impl Fn(f32) -> f32, count: usize, seed: usize) {
    for i in 0..count {
        let t = |k: usize| k as f32 / count as f32;
        let (a, b) = (corner + along * t(i), corner + along * t(i + 1));
        let skin = Skin(0, colour * (0.8 + 0.34 * chance(i, seed, 2)));
        s.quad(skin, [a, b, b + Vec3::Y * high(t(i + 1)), a + Vec3::Y * high(t(i))]);
    }
}

const BARN: Vec3 = Vec3::new(5.2, 4.2, 8.0); // half across, height to the eaves, half along

/// A red barn, its big doors towards -Z, its roof in two slopes a side.
pub fn barn() -> Pieces {
    let mut s = Shape::default();
    let red = hex(0x8c2a20);
    let white = Skin(0, hex(0xded9cb));
    let roof = [Vec2::new(BARN.x + 0.45, BARN.y - 0.2), Vec2::new(3.5, 7.0), Vec2::new(0.0, 8.9)];
    let height = |x: f32| {
        let x = x.abs();
        let (a, b) = if x > roof[1].x { (roof[0], roof[1]) } else { (roof[1], roof[2]) };
        a.y + (b.y - a.y) * (a.x - x) / (a.x - b.x) - 0.05
    };
    let w = BARN.x;
    let l = BARN.z;
    let foot = -0.4;
    // Ends, cut to the roof's line at each plank, so the count is chosen to hit its corners.
    for (z, way, seed) in [(-l, -1.0f32, 1), (l, 1.0, 2)] {
        let corner = Vec3::new(-w * way, foot, z);
        planks(&mut s, red, corner, Vec3::X * 2.0 * w * way, |t| height(w * (2.0 * t - 1.0)) - foot, 52, seed);
    }
    for (x, way, seed) in [(w, 1.0f32, 3), (-w, -1.0, 4)] {
        planks(&mut s, red, Vec3::new(x, foot, l * way), Vec3::Z * -2.0 * l * way, |_| BARN.y - foot, 60, seed);
        // Stone below the boards.
        s.block(Skin(0, hex(0x8b8478)), Vec3::new(x, 0.1, 0.0), Vec3::new(0.06, 0.5, l + 0.05));
        // Small windows, white round.
        for z in [-5.0, -1.7, 1.7, 5.0] {
            s.block(white, Vec3::new(x, 2.3, z), Vec3::new(0.05, 0.55, 0.45));
            s.block(Skin(1, hex(0x1b2226)), Vec3::new(x, 2.3, z), Vec3::new(0.058, 0.45, 0.35));
            s.block(white, Vec3::new(x, 2.3, z), Vec3::new(0.066, 0.45, 0.025));
            s.block(white, Vec3::new(x, 2.3, z), Vec3::new(0.066, 0.025, 0.35));
        }
        s.block(white, Vec3::new(x, 1.9, l), Vec3::new(0.1, 2.3, 0.1));
        s.block(white, Vec3::new(x, 1.9, -l), Vec3::new(0.1, 2.3, 0.1));
    }
    // The roof: grey metal, laid in strips, standing out past the walls.
    let over = l + 0.5;
    let strips = 20;
    for side in [1.0f32, -1.0] {
        for (k, pair) in roof.windows(2).enumerate() {
            for i in 0..strips {
                let (z0, z1) = (over - 2.0 * over * i as f32 / strips as f32, over - 2.0 * over * (i + 1) as f32 / strips as f32);
                let tin = Skin(2, hex(0x9aa0a2) * (0.82 + 0.26 * chance(i, k, 9 + side as i32 as u32 % 2)));
                let p = |q: Vec2, z: f32| Vec3::new(q.x * side, q.y, z);
                if i > 0 {
                    detail::seam(&mut s, p(pair[0], z0), p(pair[1], z0), side);
                }
                let mut c = [p(pair[0], z0), p(pair[0], z1), p(pair[1], z1), p(pair[1], z0)];
                if side < 0.0 {
                    c.reverse();
                }
                s.quad(tin, c);
                // Its underside, seen at the eaves.
                if i == 0 || i == strips - 1 || k == 0 {
                    c.reverse();
                    s.quad(Skin(0, hex(0x4a4038)), c.map(|p| p - Vec3::Y * 0.1));
                }
            }
            // White boards along the edge at each end.
            for z in [over, -over] {
                let (a, b) = (pair[0], pair[1]);
                let c = [Vec3::new(a.x * side, a.y + 0.03, z), Vec3::new(b.x * side, b.y + 0.03, z), Vec3::new(b.x * side, b.y - 0.25, z), Vec3::new(a.x * side, a.y - 0.25, z)];
                s.facing(white, &c, Vec3::new(0.0, 5.0, 0.0));
            }
        }
    }
    s.tube(Skin(2, hex(0x858b8d)), &[Vec3::new(0.0, 8.88, over), Vec3::new(0.0, 8.88, -over)], &[0.12], 6);
    // Turrets that let the hay breathe.
    for z in [-3.6, 3.6] {
        s.block(white, Vec3::new(0.0, 9.2, z), Vec3::new(0.5, 0.55, 0.5));
        for i in 0..3 {
            s.block(Skin(0, hex(0x6d6a62)), Vec3::new(0.0, 9.15 + 0.17 * i as f32, z), Vec3::new(0.51, 0.045, 0.36));
        }
        let tip = Vec3::new(0.0, 10.5, z);
        let c = [Vec3::new(-0.68, 9.72, z + 0.68), Vec3::new(0.68, 9.72, z + 0.68), Vec3::new(0.68, 9.72, z - 0.68), Vec3::new(-0.68, 9.72, z - 0.68)];
        for i in 0..4 {
            s.tri(Skin(2, hex(0x858b8d)), [c[i], c[(i + 1) % 4], tip]);
        }
    }
    // The doors: two leaves on a rail, each with its white cross, and the loft's above.
    let leaf = |s: &mut Shape, x: f32, y: f32, half: Vec2| {
        let z = -l - 0.07;
        let at = Vec3::new(x, y, z);
        s.block(Skin(0, red * 0.72), at, half.extend(0.06));
        for (a, b, wide) in [
            (Vec2::new(-1.0, -1.0), Vec2::new(1.0, -1.0), 0.09), (Vec2::new(-1.0, 1.0), Vec2::new(1.0, 1.0), 0.09), (Vec2::new(-1.0, -1.0), Vec2::new(-1.0, 1.0), 0.09), (Vec2::new(1.0, -1.0), Vec2::new(1.0, 1.0), 0.09),
            (Vec2::new(-1.0, -1.0), Vec2::new(1.0, 1.0), 0.075), (Vec2::new(-1.0, 1.0), Vec2::new(1.0, -1.0), 0.075),
        ] {
            let inner = half - Vec2::splat(0.09);
            let (a, b) = (a * inner, b * inner);
            let mid = (a + b) * 0.5;
            let turn = (b - a).to_angle();
            s.with(Mat4::from_translation(at + mid.extend(-0.07)) * Mat4::from_rotation_z(turn), |s| s.block(white, Vec3::ZERO, Vec3::new((b - a).length() * 0.5 + wide * 0.5, wide, 0.02)));
        }
    };
    leaf(&mut s, 1.32, 1.95, Vec2::new(1.28, 1.95));
    leaf(&mut s, -1.32, 1.95, Vec2::new(1.28, 1.95));
    leaf(&mut s, 0.0, 6.0, Vec2::new(0.8, 0.95));
    s.block(Skin(0, hex(0x3a3836)), Vec3::new(0.0, 4.05, -l - 0.1), Vec3::new(3.6, 0.08, 0.1));
    finish(&s, 25.0, &[rough(0.9), rough(0.1), rough(0.5)])
}

/// A tower of concrete staves, hooped with iron, under a tin dome.
pub fn silo() -> Pieces {
    let mut s = Shape::default();
    let sides = 24;
    let (r, h) = (2.2, 12.0);
    let up = Mat4::from_rotation_z(FRAC_PI_2);
    s.with(up, |s| {
        let wall = Skin(0, hex(0xbab4a6));
        let tin = Skin(1, hex(0xaeb3b5));
        let mut rim = vec![(h + 1.9, 0.0, tin)];
        for i in 1..=5 {
            let (sin, cos) = (FRAC_PI_2 * i as f32 / 5.0).sin_cos();
            rim.push((h + 1.9 * cos, (r + 0.06) * sin, tin));
        }
        rim.extend([(h - 0.12, r + 0.06, tin), (h - 0.12, r, wall)]);
        for i in 1..=6 {
            rim.push((h - 0.12 - (h + 0.4) * i as f32 / 6.0, r, wall));
        }
        s.turned(&rim, sides);
    });
    s.recolour(|p, Skin(i, c)| {
        let k = ((p.z.atan2(p.x) / TAU + 1.0) * sides as f32) as usize;
        let row = (p.y * 0.5) as i32 as usize;
        // Streaked where the rain runs down.
        Skin(i, c * (0.84 + 0.22 * chance(k, if i == 0 { row } else { 0 }, 6)))
    });
    for i in 0..13 {
        let y = 0.5 + i as f32 * 0.9;
        s.with(Mat4::from_translation(Vec3::Y * y) * up, |s| {
            let iron = Skin(0, hex(0x6d5a4b));
            s.turned(&[(0.03, r, iron), (0.03, r + 0.03, iron), (-0.03, r + 0.03, iron), (-0.03, r, iron)], sides);
        });
    }
    // The chute down one side, and its ladder.
    s.block(Skin(0, hex(0x9da2a2)), Vec3::new(0.0, 5.9, -r - 0.22), Vec3::new(0.38, 6.0, 0.3));
    for i in 0..5 {
        s.block(Skin(0, hex(0x2c2c2a)), Vec3::new(0.0, 1.5 + 2.2 * i as f32, -r - 0.525), Vec3::new(0.2, 0.3, 0.01));
    }
    finish(&s, 30.0, &[rough(0.9), Material { roughness: 0.35, metallic: 0.5, ..Default::default() }])
}

/// A white boarded farmhouse of two floors, its porch towards -Z.
pub fn house() -> Pieces {
    let mut s = Shape::default();
    let board = hex(0xe3dfd3);
    let trim = Skin(0, hex(0xf3f1ea));
    let tile = |k: f32| Skin(0, hex(0x4c4a4c) * k);
    let (w, d, h) = (4.6, 3.6, 5.6);
    let (peak, foot) = (8.4, -0.4);
    let row = 0.4;
    // Boards laid level, each a shade off the next so that they read.
    let wall = |s: &mut Shape, a: Vec3, b: Vec3, high: f32| {
        let n = (high / row) as usize;
        for i in 0..n {
            let y = |k: usize| Vec3::Y * (high * k as f32 / n as f32);
            s.quad(Skin(0, board * if i % 2 == 0 { 1.0 } else { 0.9 }), [a + y(i), b + y(i), b + y(i + 1), a + y(i + 1)]);
        }
    };
    let c = |x: f32, z: f32| Vec3::new(x, 0.0, z);
    wall(&mut s, c(-w, d), c(w, d), h);
    wall(&mut s, c(w, d), c(w, -d), h);
    wall(&mut s, c(w, -d), c(-w, -d), h);
    wall(&mut s, c(-w, -d), c(-w, d), h);
    s.block(Skin(0, hex(0x8d867b)), Vec3::new(0.0, foot * 0.5 + 0.1, 0.0), Vec3::new(w + 0.05, 0.3, d + 0.05));
    for side in [1.0f32, -1.0] {
        // The gables, at the ends.
        for i in 0..7 {
            let y = |k: usize| h + (peak - h) * k as f32 / 7.0;
            let z = |k: usize| d * (1.0 - k as f32 / 7.0);
            let x = w * side;
            let corners = [Vec3::new(x, y(i), z(i)), Vec3::new(x, y(i), -z(i)), Vec3::new(x, y(i + 1), -z(i + 1)), Vec3::new(x, y(i + 1), z(i + 1))];
            s.facing(Skin(0, board * if i % 2 == 0 { 0.9 } else { 1.0 }), &corners, Vec3::Y * 6.0);
        }
        // The roof, in courses.
        let out = 0.45;
        let slope = (peak - h) / d;
        for i in 0..9 {
            let z = |k: usize| (d + out) * (1.0 - k as f32 / 9.0);
            let y = |k: usize| peak + 0.1 - z(k) * slope;
            let x = w + 0.35;
            let corners = [Vec3::new(-x, y(i), z(i) * side), Vec3::new(x, y(i), z(i) * side), Vec3::new(x, y(i + 1), z(i + 1) * side), Vec3::new(-x, y(i + 1), z(i + 1) * side)];
            s.facing(tile(0.85 + 0.3 * chance(i, 1, 3)), &corners, Vec3::Y * 4.0);
        }
        let eave = peak + 0.1 - (d + out) * slope;
        s.facing(trim, &[Vec3::new(-w - 0.35, eave - 0.02, (d + out) * side), Vec3::new(w + 0.35, eave - 0.02, (d + out) * side), Vec3::new(w + 0.35, eave - 0.05, d * side), Vec3::new(-w - 0.35, eave - 0.05, d * side)], Vec3::Y * 9.0);
        s.block(trim, Vec3::new(0.0, eave - 0.06, (d + out) * side), Vec3::new(w + 0.35, 0.1, 0.03));
        for x in [w + 0.35, -w - 0.35] {
            let (a, b) = (Vec3::new(x, eave, (d + out) * side), Vec3::new(x, peak + 0.1, 0.0));
            s.facing(trim, &[a, b, b - Vec3::Y * 0.25, a - Vec3::Y * 0.2], Vec3::Y * 5.0);
            s.facing(tile(0.6), &[a, b, b - Vec3::Y * 0.2 - Vec3::X * x.signum() * 0.35, a - Vec3::Y * 0.2 - Vec3::X * x.signum() * 0.35], Vec3::new(0.0, 30.0, 0.0));
        }
        for z in [d, -d] {
            s.block(trim, Vec3::new(w * side, h * 0.5, z), Vec3::new(0.09, h * 0.5, 0.09));
        }
    }
    // Windows, each in a white frame, with shutters on the front.
    let opening = |s: &mut Shape, at: Vec3, way: f32, across: bool, shutters: bool| {
        let turn = if across { if way > 0.0 { 0.0 } else { PI } } else { way * FRAC_PI_2 };
        s.with(Mat4::from_translation(at) * Mat4::from_rotation_y(turn), |s| {
            s.block(trim, Vec3::ZERO, Vec3::new(0.52, 0.82, 0.05));
            s.block(Skin(1, hex(0x222b31)), Vec3::ZERO, Vec3::new(0.42, 0.72, 0.056));
            s.block(trim, Vec3::ZERO, Vec3::new(0.42, 0.03, 0.065));
            s.block(trim, Vec3::Y * -0.86, Vec3::new(0.6, 0.05, 0.1));
            if shutters {
                for x in [0.74, -0.74] {
                    s.block(Skin(0, hex(0x33443a)), Vec3::new(x, 0.0, 0.0), Vec3::new(0.2, 0.8, 0.045));
                }
            }
        });
    };
    for x in [-3.0, 0.0, 3.0] {
        opening(&mut s, Vec3::new(x, 4.2, -d), -1.0, true, true);
        opening(&mut s, Vec3::new(x, 4.2, d), 1.0, true, false);
        opening(&mut s, Vec3::new(x, 1.5, d), 1.0, true, false);
        if x != 0.0 {
            opening(&mut s, Vec3::new(x, 1.5, -d), -1.0, true, true);
        }
    }
    for side in [1.0, -1.0] {
        for z in [-1.7, 1.7] {
            for y in [1.5, 4.2] {
                opening(&mut s, Vec3::new(w * side, y, z), side, false, false);
            }
        }
    }
    s.block(Skin(0, hex(0x5b2b25)), Vec3::new(0.0, 1.25, -d), Vec3::new(0.5, 1.05, 0.06));
    s.block(trim, Vec3::new(0.0, 1.3, -d), Vec3::new(0.62, 1.15, 0.04));
    // The porch: a floor, posts, a rail, and its own lean-to roof.
    let front = -d - 2.0;
    s.block(Skin(0, hex(0x8f8a80)), Vec3::new(0.0, 0.05, -d - 1.0), Vec3::new(w, 0.15, 1.0));
    s.block(Skin(0, hex(0x7c776e)), Vec3::new(0.0, -0.1, front - 0.25), Vec3::new(0.9, 0.12, 0.3));
    for x in [-w + 0.1, -1.55, 1.55, w - 0.1] {
        s.block(trim, Vec3::new(x, 1.45, front + 0.1), Vec3::new(0.075, 1.35, 0.075));
    }
    for (x0, x1) in [(-w + 0.1, -1.55), (1.55, w - 0.1)] {
        s.block(trim, Vec3::new((x0 + x1) * 0.5, 0.95, front + 0.1), Vec3::new((x1 - x0) * 0.5, 0.045, 0.04));
        for i in 1..9 {
            s.block(trim, Vec3::new(x0 + (x1 - x0) * i as f32 / 9.0, 0.55, front + 0.1), Vec3::new(0.025, 0.38, 0.025));
        }
    }
    let lean = [Vec3::new(-w - 0.2, 2.75, front - 0.2), Vec3::new(w + 0.2, 2.75, front - 0.2), Vec3::new(w + 0.2, 3.25, -d), Vec3::new(-w - 0.2, 3.25, -d)];
    s.facing(tile(1.0), &lean, Vec3::ZERO);
    s.facing(trim, &lean.map(|p| p - Vec3::Y * 0.12), Vec3::Y * 9.0);
    s.block(trim, Vec3::new(0.0, 2.7, front - 0.2), Vec3::new(w + 0.2, 0.09, 0.03));
    // The chimney.
    s.block(Skin(0, hex(0x7d4a3c)), Vec3::new(2.6, 8.4, 0.6), Vec3::new(0.38, 1.1, 0.38));
    s.block(Skin(0, hex(0x6b6660)), Vec3::new(2.6, 9.5, 0.6), Vec3::new(0.45, 0.08, 0.45));
    finish(&s, 25.0, &[rough(0.85), rough(0.08)])
}

/// Four metres of post and rail, from one post's middle up to where the next one's will be.
pub fn fence() -> Pieces {
    let mut s = Shape::default();
    let wood = |k: f32| Skin(0, hex(0x8a7d6b) * k);
    for (i, x) in [-2.0, 0.0].into_iter().enumerate() {
        s.slab(wood(0.85 + 0.1 * i as f32), Vec3::new(x, 0.42, 0.0), Vec3::new(0.065, 0.82, 0.065), 0.015);
    }
    for (i, y) in [0.4, 0.75, 1.1].into_iter().enumerate() {
        // Old rails do not lie quite level.
        let sag = [0.012, -0.018, 0.01][i];
        s.with(Mat4::from_translation(Vec3::new(0.0, y, -0.08)) * Mat4::from_rotation_z(sag), |s| s.block(wood(0.95 + 0.06 * i as f32), Vec3::ZERO, Vec3::new(2.02, 0.062, 0.02)));
    }
    finish(&s, 40.0, &[rough(0.92)])
}
