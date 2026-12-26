//! Pictures made of noise, which the ground's shader reads in place of working noise out for
//! every pixel: the card makes the far ones smooth by itself, so nothing shimmers. And the
//! pictures of stalks that the crops are cut from.

use mira::{
    glam::{Vec2, Vec3},
    render::Image,
};

use crate::land::chance;

const SIZE: usize = 512;

fn fade(t: f32) -> f32 {
    t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
}

/// Smooth noise from nought to one that comes round again after `cells` cells.
fn smooth(x: f32, y: f32, cells: i32, k: u32) -> f32 {
    let (cx, cy) = (x.floor(), y.floor());
    let (fx, fy) = (fade(x - cx), fade(y - cy));
    let slope = |i: i32, j: i32| {
        let turn = chance((cx as i32 + i).rem_euclid(cells), (cy as i32 + j).rem_euclid(cells), k) * std::f32::consts::TAU;
        turn.cos() * (x - cx - i as f32) + turn.sin() * (y - cy - j as f32)
    };
    let top = slope(0, 0) + (slope(1, 0) - slope(0, 0)) * fx;
    let bottom = slope(0, 1) + (slope(1, 1) - slope(0, 1)) * fx;
    ((top + (bottom - top) * fy) * 0.75 + 0.5).clamp(0.0, 1.0)
}

/// The same, layer on finer layer.
fn layered(u: f32, v: f32, cells: i32, layers: u32, k: u32) -> f32 {
    let (mut sum, mut weight, mut total) = (0.0, 0.5, 0.0);
    for layer in 0..layers {
        let c = cells << layer;
        sum += smooth(u * c as f32, v * c as f32, c, k + layer) * weight;
        total += weight;
        weight *= 0.55;
    }
    // Layers added together crowd about the middle: spread out again.
    ((sum / total - 0.5) * 1.7 + 0.5).clamp(0.0, 1.0)
}

/// How far to the nearest and the next of points strewn one to a cell: (nearest, the gap).
fn cells(u: f32, v: f32, count: i32, k: u32) -> (f32, f32) {
    let (x, y) = (u * count as f32, v * count as f32);
    let (cx, cy) = (x.floor() as i32, y.floor() as i32);
    let (mut first, mut second) = (9.0f32, 9.0f32);
    for j in -1..=1 {
        for i in -1..=1 {
            let (a, b) = ((cx + i).rem_euclid(count), (cy + j).rem_euclid(count));
            let at = Vec2::new((cx + i) as f32 + chance(a, b, k), (cy + j) as f32 + chance(a, b, k + 1));
            let away = at.distance(Vec2::new(x, y));
            if away < first {
                (first, second) = (away, first);
            } else {
                second = second.min(away);
            }
        }
    }
    (first, second - first)
}

/// A picture worked out a row at a time on every core there is.
fn picture(size: usize, of: impl Fn(f32, f32) -> [f32; 4] + Sync) -> Vec<u8> {
    let mut data = vec![0u8; size * size * 4];
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
    let rows = size.div_ceil(threads);
    std::thread::scope(|scope| {
        for (part, chunk) in data.chunks_mut(rows * size * 4).enumerate() {
            let of = &of;
            scope.spawn(move || {
                for (n, pixel) in chunk.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                    let (x, y) = (n % size, part * rows + n / size);
                    let value = of((x as f32 + 0.5) / size as f32, (y as f32 + 0.5) / size as f32);
                    *pixel = value.map(|v| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8);
                }
            });
        }
    });
    data
}

/// Four noises in one picture: broad, the same again of another shape, fine, and speckled.
pub fn mottle() -> Image {
    let data = picture(SIZE, |u, v| {
        let speckle = chance((u * SIZE as f32) as i32, (v * SIZE as f32) as i32, 507);
        [layered(u, v, 4, 6, 501), layered(u, v, 5, 6, 511), layered(u, v, 32, 3, 521), speckle * 0.6 + layered(u, v, 64, 2, 531) * 0.4]
    });
    Image::from_rgba(SIZE as u32, SIZE as u32, data, false)
}

/// Broken ground: the slopes of clods and stones in red and green (a half is level), how
/// high they stand in blue, and cracks in alpha.
pub fn clods() -> Image {
    let high = |u: f32, v: f32| {
        let lump = |count, k, wide: f32| (1.0 - cells(u, v, count, k).0 / wide).max(0.0).sqrt();
        let warp = layered(u, v, 8, 4, 601);
        warp * 0.5 + lump(19, 611, 0.62) * 0.55 * chance((u * 19.0) as i32, (v * 19.0) as i32, 5).max(0.3) + lump(47, 621, 0.6) * 0.28 + lump(96, 631, 0.7) * 0.12
    };
    let data = picture(SIZE, |u, v| {
        let d = 1.0 / SIZE as f32;
        let h = high(u, v);
        let slope = |by: f32| 0.5 + by * 7.0;
        // Cracks: the borders between cells, bent, and only some of them open.
        let bend = Vec2::new(layered(u, v, 6, 4, 641) - 0.5, layered(u, v, 6, 4, 651) - 0.5) * 0.09;
        let gap = cells((u + bend.x).rem_euclid(1.0), (v + bend.y).rem_euclid(1.0), 5, 661).1;
        let open = ((layered(u, v, 4, 3, 671) - 0.38) * 3.2).clamp(0.0, 1.0);
        let crack = (1.0 - gap / 0.035).max(0.0) * open;
        [slope(high((u + d).rem_euclid(1.0), v) - h), slope(high(u, (v + d).rem_euclid(1.0)) - h), h * 0.75, crack]
    });
    Image::from_rgba(SIZE as u32, SIZE as u32, data, false)
}

/// Stalks and leaves drawn from the bottom of a picture up, going round at its sides.
struct Sheet {
    wide: i32,
    tall: i32,
    /// Colour, not covered yet where `alpha` is nought.
    pixels: Vec<(Vec3, f32)>,
}

impl Sheet {
    fn new(wide: i32, tall: i32, under: Vec3) -> Self {
        Self { wide, tall, pixels: vec![(under, 0.0); (wide * tall) as usize] }
    }

    /// A line from one place to another, `from` and `to` pixels across at its ends, lit more
    /// on one side.
    fn stroke(&mut self, a: Vec2, b: Vec2, from: f32, to: f32, colour: Vec3) {
        let steps = (a.distance(b) * 1.5).ceil().max(1.0) as i32;
        for step in 0..=steps {
            let t = step as f32 / steps as f32;
            let at = a.lerp(b, t);
            let half = (from + (to - from) * t) * 0.5;
            let reach = half.ceil() as i32 + 1;
            for dy in -reach..=reach {
                for dx in -reach..=reach {
                    let (x, y) = (at.x.floor() as i32 + dx, at.y.floor() as i32 + dy);
                    if y < 0 || y >= self.tall {
                        continue;
                    }
                    let off = Vec2::new(x as f32 + 0.5, y as f32 + 0.5) - at;
                    let cover = (half + 0.5 - off.length()).clamp(0.0, 1.0);
                    if cover <= 0.0 {
                        continue;
                    }
                    let lit = 1.0 + 0.22 * (off.x / (half + 0.5));
                    let pixel = &mut self.pixels[(y * self.wide + x.rem_euclid(self.wide)) as usize];
                    pixel.0 = pixel.0.lerp(colour * lit, cover);
                    pixel.1 = pixel.1.max(cover);
                }
            }
        }
    }

    /// A leaf that rises, bends over and hangs.
    fn leaf(&mut self, root: Vec2, along: Vec2, droop: f32, width: f32, colour: Vec3) {
        let mut last = root;
        for step in 1..=10 {
            let t = step as f32 / 10.0;
            let at = root + along * t + Vec2::new(0.0, -droop * t * t);
            let wide = |t: f32| width * (4.0 * t * (1.0 - t)).max(0.12).sqrt();
            self.stroke(last, at, wide(t - 0.1), wide(t), colour * (0.85 + 0.3 * t));
            last = at;
        }
    }

    fn image(self) -> Image {
        // The top of a picture is its first row.
        let encode = |c: f32| (c.clamp(0.0, 1.0).powf(1.0 / 2.2) * 255.0 + 0.5) as u8;
        let mut data = Vec::with_capacity(self.pixels.len() * 4);
        for y in (0..self.tall).rev() {
            for x in 0..self.wide {
                let (colour, alpha) = self.pixels[(y * self.wide + x) as usize];
                data.extend([encode(colour.x), encode(colour.y), encode(colour.z), (alpha * 255.0) as u8]);
            }
        }
        Image::from_rgba(self.wide as u32, self.tall as u32, data, true)
    }
}

/// Ripe wheat from the side: two metres of a row, a metre tall.
pub fn wheat() -> Image {
    let mut sheet = Sheet::new(512, 256, Vec3::new(0.33, 0.23, 0.1));
    for n in 0..210 {
        let pick = |k: u32| chance(n, 3, 700 + k);
        let root = Vec2::new(pick(1) * 512.0, -2.0);
        let tall = 185.0 + 52.0 * pick(2);
        let lean = (pick(3) - 0.5) * 38.0;
        let shade = 0.6 + 0.55 * pick(4);
        let straw = Vec3::new(0.6, 0.44, 0.2) * shade;
        let neck = root + Vec2::new(lean * 0.6, tall * 0.8);
        sheet.stroke(root, neck, 2.6, 1.9, straw);
        let head = neck + Vec2::new(lean * 0.45 + (pick(5) - 0.5) * 9.0, tall * 0.2);
        // The ear, fat in the middle, and its beard.
        let ear = Vec3::new(0.72, 0.5, 0.22) * (0.75 + 0.4 * pick(6));
        let middle = neck.lerp(head, 0.5);
        sheet.stroke(neck, middle, 3.2, 6.4, ear);
        sheet.stroke(middle, head, 6.4, 2.6, ear * 1.1);
        for beard in 0..4u32 {
            let out = Vec2::new((beard as f32 - 1.5) * 3.6, 13.0 + 6.0 * pick(7 + beard));
            sheet.stroke(middle.lerp(head, 0.5), head + out, 1.3, 0.9, ear * 1.15);
        }
        if pick(12) < 0.55 {
            let way = if pick(13) < 0.5 { -1.0 } else { 1.0 };
            sheet.leaf(root + Vec2::new(lean * 0.3, tall * (0.25 + 0.3 * pick(14))), Vec2::new(way * 26.0, 30.0), 34.0, 3.4, straw * 0.9);
        }
    }
    sheet.image()
}

/// Corn from the side: two and a half metres of a row, as tall.
pub fn corn() -> Image {
    let mut sheet = Sheet::new(512, 512, Vec3::new(0.05, 0.075, 0.02));
    for n in 0..13 {
        let pick = |k: u32| chance(n, 5, 720 + k);
        let root = Vec2::new((n as f32 + 0.5 + (pick(1) - 0.5) * 0.5) * 512.0 / 13.0, -3.0);
        let tall = 420.0 + 50.0 * pick(2);
        let top = root + Vec2::new((pick(3) - 0.5) * 22.0, tall);
        let green = Vec3::new(0.13, 0.19, 0.045) * (0.7 + 0.5 * pick(4));
        // Late summer: the lowest leaves have dried.
        let dry = Vec3::new(0.42, 0.32, 0.14);
        for leaf in 0..11 {
            let up = 0.1 + 0.082 * leaf as f32;
            let vary = |k: u32| chance(n, leaf, 740 + k);
            let way = if (leaf + n) % 2 == 0 { 1.0 } else { -1.0 };
            let long = (52.0 + 34.0 * vary(1)) * (1.0 - (up - 0.5).abs() * 0.7);
            let colour = dry.lerp(green * (0.75 + 0.6 * vary(2)), ((up - 0.12) * 3.5).clamp(0.0, 1.0));
            sheet.leaf(root.lerp(top, up), Vec2::new(way * long, 58.0 + 24.0 * vary(3)), 66.0 + 44.0 * vary(4), 9.5, colour);
        }
        sheet.stroke(root, top, 7.5, 3.6, green * 1.25);
        for spike in 0..6 {
            let out = Vec2::new((spike as f32 - 2.5) * 7.5, 34.0 - (spike as f32 - 2.5).abs() * 5.0);
            sheet.stroke(top, top + out, 2.4, 1.7, Vec3::new(0.52, 0.41, 0.19));
        }
    }
    sheet.image()
}

/// Dry summer grass from the side: a tuft and a half, half a metre of it.
pub fn grass() -> Image {
    let mut sheet = Sheet::new(256, 128, Vec3::new(0.2, 0.17, 0.07));
    for n in 0..130 {
        let pick = |k: u32| chance(n, 7, 760 + k);
        let root = Vec2::new(pick(1) * 256.0, -2.0);
        let tall = 45.0 + 74.0 * pick(2) * pick(6).sqrt();
        let colour = Vec3::new(0.2, 0.2, 0.09).lerp(Vec3::new(0.56, 0.47, 0.29), pick(3).sqrt()) * (0.7 + 0.5 * pick(4));
        let lean = (pick(5) - 0.5) * 70.0;
        let middle = root + Vec2::new(lean * 0.35, tall * 0.6);
        sheet.stroke(root, middle, 3.0, 2.3, colour * 0.85);
        sheet.stroke(middle, root + Vec2::new(lean, tall), 2.3, 1.0, colour);
    }
    sheet.image()
}

/// A tyre's track across: how much of it shows, from one side to the other, and from faint
/// at the first row to plain at the last. White; the ribbon's own shader colours it.
pub fn tread() -> Image {
    const ACROSS: usize = 64;
    const DOWN: usize = 32;
    let mut data = Vec::with_capacity(ACROSS * DOWN * 4);
    for y in 0..DOWN {
        let strength = y as f32 / (DOWN - 1) as f32;
        for x in 0..ACROSS {
            let side = ((x as f32 + 0.5) / ACROSS as f32 * 2.0 - 1.0).abs();
            let alpha = ((1.0 - side) / 0.22).clamp(0.0, 1.0);
            data.extend([255, 255, 255, (alpha * alpha * (3.0 - 2.0 * alpha) * strength * 255.0) as u8]);
        }
    }
    Image::from_rgba(ACROSS as u32, DOWN as u32, data, false)
}
