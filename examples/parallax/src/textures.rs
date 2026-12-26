//! Every surface's pictures, made from noise: colour, height, roughness and metal worked out
//! together at each texel, so that a scratch is bright, smooth and low all at once. From the
//! heights come the normals and the shade in the hollows. All of them tile.

use mira::{
    glam::{Vec2, Vec3},
    render::Image,
};

use crate::noise::{cells2, fractal2, gradient2, lerp, on_every_core, ridged2, smoothstep, unit, mix};

/// What one texel is.
#[derive(Clone, Copy)]
pub struct Texel {
    /// Linear.
    pub color: Vec3,
    /// 0 to 1, of the material's relief.
    pub height: f32,
    pub rough: f32,
    pub metal: f32,
}

/// A material's texels, and how large it is in the world.
pub struct Maps {
    pub size: u32,
    /// Metres across.
    pub across: f32,
    /// Metres from the lowest height to the highest.
    pub relief: f32,
    pub texels: Vec<Texel>,
}

/// The pictures a material is drawn with.
pub struct Pictures {
    /// Colour, with the height as alpha.
    pub color: Image,
    /// Red and green the normal; blue and alpha free for a second material's.
    pub normal: Image,
    /// Red the shade in the hollows, green roughness, blue metal.
    pub finish: Image,
}

fn encode(c: f32) -> u8 {
    (c.clamp(0.0, 1.0).powf(1.0 / 2.2) * 255.0 + 0.5) as u8
}

fn byte(v: f32) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8
}

/// Compressed where the card may read it so; the engine falls back to the pixels where not.
fn ready(mut image: Image) -> Image {
    // Block compression is only for cards that say they take it (phones and some Macs' virtual
    // machines don't), which isn't known on a worker thread: the engine's own upload of plain
    // pixels makes the smaller levels and works everywhere.
    image.processed = None;
    image
}

impl Maps {
    pub fn make(size: u32, across: f32, relief: f32, texel: impl Fn(Vec2) -> Texel + Sync) -> Self {
        let rows = on_every_core(size as usize, |y| (0..size).map(|x| texel(Vec2::new(x as f32 + 0.5, y as f32 + 0.5) / size as f32)).collect::<Vec<_>>());
        Self { size, across, relief, texels: rows.concat() }
    }

    fn at(&self, x: i32, y: i32) -> &Texel {
        let n = self.size as i32;
        &self.texels[(y.rem_euclid(n) * n + x.rem_euclid(n)) as usize]
    }

    /// The normal's lean at each texel, across and down the picture, and the shade there: how
    /// far below its surroundings it lies.
    fn lean_and_shade(&self) -> Vec<(Vec2, f32)> {
        let n = self.size as usize;
        let scale = self.relief / (self.across / self.size as f32);
        // The heights smoothed over a wider and wider square, for the shade.
        let smooth = |from: &[f32], reach: i32| -> Vec<f32> {
            let across: Vec<f32> = on_every_core(n, |y| {
                let row = &from[y * n..(y + 1) * n];
                (0..n as i32).map(|x| (-reach..=reach).map(|d| row[(x + d).rem_euclid(n as i32) as usize]).sum::<f32>() / (2 * reach + 1) as f32).collect::<Vec<_>>()
            })
            .concat();
            on_every_core(n, |y| (0..n).map(|x| (-reach..=reach).map(|d| across[(y as i32 + d).rem_euclid(n as i32) as usize * n + x]).sum::<f32>() / (2 * reach + 1) as f32).collect::<Vec<_>>()).concat()
        };
        let heights: Vec<f32> = self.texels.iter().map(|t| t.height).collect();
        let near = smooth(&heights, 3);
        let wide = smooth(&near, 10);
        on_every_core(n, |y| {
            (0..n)
                .map(|x| {
                    let h = |dx: i32, dy: i32| self.at(x as i32 + dx, y as i32 + dy).height;
                    let lean = Vec2::new(
                        (h(1, -1) + 2.0 * h(1, 0) + h(1, 1) - h(-1, -1) - 2.0 * h(-1, 0) - h(-1, 1)) / 8.0,
                        (h(-1, 1) + 2.0 * h(0, 1) + h(1, 1) - h(-1, -1) - 2.0 * h(0, -1) - h(1, -1)) / 8.0,
                    ) * scale;
                    let i = y * n + x;
                    let below = (near[i] - heights[i]).max(0.0) * 1.6 + (wide[i] - heights[i]).max(0.0) * 1.8;
                    (lean, (1.0 - below).clamp(0.15, 1.0))
                })
                .collect::<Vec<_>>()
        })
        .concat()
    }

    /// The pictures, with a second material's normals and finish in the free channels of the
    /// first's where one is given: two materials for one set of textures, as the ground wants.
    pub fn pictures(&self) -> Pictures {
        let bent = self.lean_and_shade();
        let normal = bent.iter().flat_map(|(lean, _)| {
            let n = Vec3::new(-lean.x, -lean.y, 1.0).normalize();
            // Green points up the picture, as other tools have it.
            [byte(n.x * 0.5 + 0.5), byte(-n.y * 0.5 + 0.5), byte(n.z * 0.5 + 0.5), 255]
        });
        let finish = self.texels.iter().zip(&bent).flat_map(|(t, (_, shade))| [byte(*shade), byte(t.rough), byte(t.metal), 255]);
        Pictures { color: self.color(), normal: ready(Image::from_rgba(self.size, self.size, normal.collect(), false)), finish: ready(Image::from_rgba(self.size, self.size, finish.collect(), false)) }
    }

    /// Colour, with the height as alpha.
    pub fn color(&self) -> Image {
        let color = self.texels.iter().flat_map(|t| [encode(t.color.x), encode(t.color.y), encode(t.color.z), byte(t.height)]).collect();
        ready(Image::from_rgba(self.size, self.size, color, true))
    }

    /// Two materials' normals in one picture (red and green, blue and alpha), and their shade
    /// and roughness in another (red and green, blue and alpha). They must be of one size.
    pub fn together(&self, other: &Maps) -> (Image, Image) {
        assert_eq!(self.size, other.size, "two materials that share pictures are of one size");
        let (mine, theirs) = (self.lean_and_shade(), other.lean_and_shade());
        let flat = |lean: Vec2| {
            let n = Vec3::new(-lean.x, -lean.y, 1.0).normalize();
            [byte(n.x * 0.5 + 0.5), byte(-n.y * 0.5 + 0.5)]
        };
        let normal = mine.iter().zip(&theirs).flat_map(|(a, b)| [flat(a.0), flat(b.0)].concat()).collect();
        let finish = mine.iter().zip(&theirs).zip(self.texels.iter().zip(&other.texels)).flat_map(|((a, b), (s, t))| [byte(a.1), byte(s.rough), byte(b.1), byte(t.rough)]).collect();
        (ready(Image::from_rgba(self.size, self.size, normal, false)), ready(Image::from_rgba(self.size, self.size, finish, false)))
    }
}

fn rgb(r: f32, g: f32, b: f32) -> Vec3 {
    Vec3::new(r, g, b)
}

/// Fine straight scratches lying about one way, 0 to 1: `turns` are how far along and across
/// the picture a scratch goes, whole numbers so that it tiles.
fn scratches(p: Vec2, along: Vec2, fine: f32, seed: u32) -> f32 {
    let across = Vec2::new(-along.y, along.x);
    let q = Vec2::new(p.dot(along), p.dot(across) * fine);
    let line = gradient2(Vec2::new(q.x * 2.0, q.y), 0, seed).abs();
    let there = smoothstep(0.1, 0.45, fractal2(p * 5.0, 5, 3, 0.5, seed + 9));
    (1.0 - smoothstep(0.0, 0.05, line)) * there
}

/// The hull's plating: pale fired clay in panels, each a little its own shade, with a groove
/// between them, a bolt at each corner, and hairline crazing under the glaze.
pub fn plating(size: u32) -> Maps {
    Maps::make(size, 2.4, 0.012, |p| {
        // Three courses of panels, tall and short, with their joints in line as a ship's are.
        let y = p.y * 3.0;
        let q = Vec2::new(p.x * 2.0, y);
        let course = y.floor();
        let panel = Vec2::new(q.x.floor().rem_euclid(2.0), course);
        let own = unit(mix(panel.x as u32 * 31 + panel.y as u32 * 7 + 5));
        let f = q - q.floor();
        // Metres to the nearest edge of the panel.
        let edge = (f.x.min(1.0 - f.x) * 1.2).min(f.y.min(1.0 - f.y) * 0.8);
        let groove = 1.0 - smoothstep(0.003, 0.008, edge);
        let pillow = smoothstep(0.0, 0.05, edge);
        let corner = Vec2::new(f.x.min(1.0 - f.x) * 1.2, f.y.min(1.0 - f.y) * 0.8) - Vec2::splat(0.045);
        let bolt = 1.0 - smoothstep(0.010, 0.012, corner.length());
        let slot = if bolt > 0.5 && (corner.x * 0.8 + corner.y * 0.6).abs() < 0.0018 { 1.0 } else { 0.0 };
        let grain = fractal2(p * 24.0, 24, 4, 0.55, 11);
        let (near, next, _) = cells2(p * 22.0, 22, 12);
        let crazing = (1.0 - smoothstep(0.0, 0.035, next - near)) * smoothstep(0.0, 0.35, fractal2(p * 4.0, 4, 3, 0.5, 13));
        let grime = smoothstep(0.02, 0.0, edge - 0.012 * (fractal2(p * 12.0, 12, 3, 0.5, 14) + 0.6)) + smoothstep(0.15, 0.6, fractal2(p * Vec2::new(10.0, 2.0), 2, 4, 0.55, 15)) * 0.25;
        let clay = rgb(0.6, 0.6, 0.585) * (0.93 + own * 0.1) * (1.0 + grain * 0.06);
        let mut color = clay.lerp(rgb(0.23, 0.19, 0.15), (grime * 0.55 + crazing * 0.4).clamp(0.0, 0.85));
        color = color.lerp(rgb(0.03, 0.028, 0.026), groove * 0.9);
        color = color.lerp(rgb(0.72, 0.5, 0.26), bolt);
        Texel {
            color,
            height: (0.55 + pillow * 0.25 + grain * 0.02 - groove * 0.5 + bolt * 0.18 - slot * 0.2 - crazing * 0.03).clamp(0.0, 1.0),
            rough: lerp(0.34 + grain * 0.08 + grime * 0.35, 0.3, bolt).clamp(0.12, 0.95),
            metal: bolt,
        }
    })
}

/// Bronze that has been handled: warm where it is rubbed, brown in between, green in the
/// hollows.
pub fn bronze(size: u32) -> Maps {
    Maps::make(size, 0.6, 0.0012, |p| {
        let brushed = fractal2(Vec2::new(p.x * 4.0, p.y * 256.0), 4, 2, 0.5, 21);
        let blot = fractal2(p * 5.0, 5, 5, 0.55, 22);
        let pits = cells2(p * 60.0, 60, 23);
        let pit = (1.0 - smoothstep(0.05, 0.22, pits.0)) * smoothstep(0.15, 0.5, fractal2(p * 7.0, 7, 3, 0.5, 24));
        let green = smoothstep(0.3, 0.62, blot + pit * 0.25 + fractal2(p * 26.0, 26, 3, 0.5, 25) * 0.18);
        let scratch = scratches(p * 6.0, Vec2::new(0.8, 0.6), 26.0, 26).max(scratches(p * 6.0, Vec2::new(-0.28, 0.96), 30.0, 27));
        let rubbed = rgb(0.8, 0.62, 0.4);
        let brown = rgb(0.36, 0.25, 0.155);
        let worn = smoothstep(-0.35, 0.3, blot + brushed * 0.25);
        let mut color = rubbed.lerp(brown, worn * 0.75).lerp(rubbed * 1.05, scratch * 0.7);
        color = color.lerp(rgb(0.19, 0.36, 0.29), green * 0.8);
        Texel {
            color,
            height: (0.6 + brushed * 0.018 - pit * 0.4 - scratch * 0.2 + green * 0.12).clamp(0.0, 1.0),
            rough: (0.24 + worn * 0.16 + green * 0.45 + brushed * 0.05 - scratch * 0.05).clamp(0.12, 0.95),
            metal: 1.0 - green * 0.85,
        }
    })
}

/// The deck: slabs of near-black stone, honed and then polished by feet, with a fleck in it.
pub fn slate(size: u32) -> Maps {
    Maps::make(size, 2.4, 0.004, |p| {
        let q = p * 2.0;
        let f = q - q.floor();
        let own = unit(mix((q.x.floor() as u32) * 13 + (q.y.floor() as u32) * 57 + 3));
        let edge = f.x.min(1.0 - f.x).min(f.y.min(1.0 - f.y)) * 1.2;
        let joint = 1.0 - smoothstep(0.002, 0.0045, edge);
        let vein = ridged2(p * 3.0 + own, 3, 5, 0.55, 31);
        let cloud = fractal2(p * 6.0, 6, 5, 0.55, 32);
        let fleck = cells2(p * 90.0, 90, 33);
        let glint = if unit(fleck.2) > 0.86 { 1.0 - smoothstep(0.1, 0.25, fleck.0) } else { 0.0 };
        let scuff = scratches(p * 8.0, Vec2::new(0.96, 0.28), 30.0, 34) * 0.6 + scratches(p * 8.0, Vec2::new(0.4, -0.92), 34.0, 35) * 0.6;
        let polish = smoothstep(-0.4, 0.4, fractal2(p * 2.0, 2, 4, 0.5, 36));
        let mut color = rgb(0.05, 0.054, 0.06) * (0.8 + own * 0.35 + cloud * 0.3);
        color += rgb(0.16, 0.165, 0.17) * (smoothstep(0.62, 0.95, vein) * 0.35 + glint * 0.3);
        color = color.lerp(rgb(0.015, 0.014, 0.013), joint * 0.8);
        Texel {
            color,
            height: (0.8 + cloud * 0.03 - joint * 0.7 - scuff * 0.04).clamp(0.0, 1.0),
            rough: (0.1 + polish * 0.14 + cloud.abs() * 0.05 + scuff * 0.18 + joint * 0.6).clamp(0.05, 0.95),
            metal: 0.0,
        }
    })
}

/// Oiled dark wood, for the table and the handrails.
pub fn walnut(size: u32) -> Maps {
    Maps::make(size, 1.0, 0.0008, |p| {
        let bend = fractal2(p * Vec2::new(2.0, 2.0), 2, 3, 0.5, 41) * 0.2;
        let ring = ((p.y + bend) * 9.0 * std::f32::consts::TAU).sin() * 0.5 + 0.5;
        let grain = fractal2(Vec2::new(p.x * 6.0, p.y * 160.0), 2, 3, 0.6, 42);
        let pore = smoothstep(0.35, 0.6, fractal2(Vec2::new(p.x * 14.0, p.y * 220.0), 2, 2, 0.5, 43));
        let color = rgb(0.17, 0.085, 0.042).lerp(rgb(0.075, 0.036, 0.02), ring * 0.28 + grain * 0.4 + 0.15).lerp(rgb(0.02, 0.01, 0.006), pore * 0.7);
        Texel { color: color.max(Vec3::splat(0.004)), height: (0.7 + grain * 0.12 - pore * 0.5).clamp(0.0, 1.0), rough: (0.3 + grain * 0.08 + pore * 0.3).clamp(0.15, 0.9), metal: 0.0 }
    })
}

/// Waxed canvas: threads over and under, rubbed pale at the creases.
pub fn canvas(size: u32) -> Maps {
    Maps::make(size, 0.16, 0.0024, |p| {
        const THREADS: f32 = 64.0;
        let wander = Vec2::new(fractal2(p * 8.0, 8, 3, 0.5, 51), fractal2(p * 8.0, 8, 3, 0.5, 52)) * 0.35;
        let q = p * THREADS + wander;
        let over = (q.x.floor() as i32 + q.y.floor() as i32).rem_euclid(2) == 0;
        let f = (q - q.floor()) * 2.0 - 1.0;
        // A thread that is over arches along its own way and is round across.
        let arch = |along: f32, across: f32| (1.0 - across * across).max(0.0).sqrt() * (0.55 + 0.45 * (1.0 - along * along));
        let thread = if over { arch(f.x, f.y) } else { arch(f.y, f.x) };
        let own = unit(mix(if over { q.y.floor() as i32 as u32 } else { (q.x.floor() as i32 as u32).wrapping_add(900) }));
        let rubbed = smoothstep(0.05, 0.5, fractal2(p * 4.0, 4, 5, 0.6, 53));
        let stain = smoothstep(0.1, 0.6, fractal2(p * 3.0, 3, 4, 0.5, 54));
        let color = rgb(0.2, 0.165, 0.105) * (0.75 + 0.3 * own + 0.25 * thread);
        let color = color.lerp(rgb(0.4, 0.34, 0.24), rubbed * 0.4 * thread).lerp(rgb(0.07, 0.055, 0.035), stain * 0.45);
        Texel { color: color * 1.25, height: (0.62 + thread * 0.35).clamp(0.0, 1.0), rough: (0.76 - stain * 0.18 + rubbed * 0.12).clamp(0.3, 1.0), metal: 0.0 }
    })
}

/// Leather: pebbled, creased, darker in the creases, shiny where it is worn.
pub fn leather(size: u32) -> Maps {
    Maps::make(size, 0.2, 0.0012, |p| {
        let (near, next, own) = cells2(p * 48.0 + Vec2::splat(fractal2(p * 6.0, 6, 3, 0.5, 61) * 0.5), 48, 62);
        let pebble = smoothstep(0.0, 0.3, next - near);
        let crease = smoothstep(0.72, 0.98, ridged2(p * 4.0, 4, 4, 0.5, 63));
        let worn = smoothstep(0.0, 0.5, fractal2(p * 5.0, 5, 4, 0.55, 64));
        let color = rgb(0.13, 0.062, 0.03) * (0.75 + 0.3 * unit(own)) * (0.55 + 0.45 * pebble);
        let color = color.lerp(rgb(0.3, 0.165, 0.085), worn * 0.45 * pebble) * (1.0 - crease * 0.5);
        Texel { color, height: (0.25 + pebble * 0.6 - crease * 0.4).clamp(0.0, 1.0), rough: (0.5 - worn * 0.18 + (1.0 - pebble) * 0.25).clamp(0.2, 0.95), metal: 0.0 }
    })
}

/// Pale limestone, sawn square and weathered: for the plinth and the standing stones.
pub fn limestone(size: u32) -> Maps {
    Maps::make(size, 2.4, 0.045, |p| {
        let broad = fractal2(p * 3.0, 3, 4, 0.5, 70);
        let rough = fractal2(p * 10.0, 10, 6, 0.62, 71);
        // Solution pits, in clusters, of every size; and flutes where the rain runs down.
        let there = smoothstep(0.0, 0.45, fractal2(p * 5.0, 5, 3, 0.5, 73));
        let pit = |many: i32, seed: u32| {
            let c = cells2(p * many as f32 + Vec2::splat(rough * 0.5), many, seed);
            (1.0 - smoothstep(0.02, 0.1 + 0.3 * unit(mix(c.2)).powi(3), c.0)) * there
        };
        let pit = pit(23, 72).max(pit(61, 77) * 0.6);
        let flute = fractal2(Vec2::new(p.x * 13.0 + broad * 0.6, p.y * 1.0), 1, 3, 0.5, 78);
        let crack = smoothstep(0.88, 0.99, ridged2(p * 2.0, 2, 5, 0.5, 74));
        // Lichen: crusts that have grown into one another, grey, some few of them orange.
        let crust = |many: i32, seed: u32, least: f32| {
            let q = p * many as f32 + Vec2::new(rough, fractal2(p * 12.0, 12, 3, 0.5, seed + 4)) * 0.55;
            let (near, _, own) = cells2(q, many, seed);
            let wide = 0.08 + 0.34 * unit(own).powi(2);
            (1.0 - smoothstep(wide * 0.75, wide, near + rough * 0.06)) * if unit(mix(own)) > least { 1.0 } else { 0.0 }
        };
        let (grey, orange) = (crust(9, 75, 0.35).max(crust(21, 79, 0.5)), crust(13, 80, 0.86));
        let stain = smoothstep(-0.1, 0.6, fractal2(p * Vec2::new(9.0, 2.0), 1, 4, 0.55, 76));
        let mut color = rgb(0.4, 0.375, 0.325) * (1.0 + rough * 0.3 + broad * 0.35 + flute * 0.2);
        color = color.lerp(rgb(0.15, 0.145, 0.125), stain * 0.5 + pit * 0.45);
        color = color.lerp(rgb(0.47, 0.48, 0.41) * (0.9 + rough * 0.6), grey * 0.5);
        color = color.lerp(rgb(0.42, 0.27, 0.07) * (0.9 + rough * 0.6), orange * 0.55);
        color = color.lerp(rgb(0.05, 0.045, 0.04), crack * 0.75);
        let height = 0.55 + broad * 0.22 + rough * 0.24 + flute * 0.16 - pit * 0.3 - crack * 0.4 + grey * 0.03;
        Texel { color: color.max(Vec3::splat(0.01)), height: height.clamp(0.0, 1.0), rough: (0.88 + rough * 0.1).clamp(0.5, 1.0), metal: 0.0 }
    })
}

/// Turf seen from above between the blades: roots, dead stalks, dark soil, worm casts.
pub fn turf(size: u32) -> Maps {
    Maps::make(size, 1.5, 0.05, |p| {
        let clump = fractal2(p * 9.0, 9, 5, 0.6, 81);
        let straw = (0..3)
            .map(|i| {
                let way = [Vec2::new(1.0, 0.0), Vec2::new(0.0, 1.0), Vec2::new(0.707, 0.707)][i];
                let across = Vec2::new(-way.y, way.x);
                let q = Vec2::new(p.dot(way) * 12.0, p.dot(across) * 110.0) + Vec2::splat(clump * 1.5);
                smoothstep(0.35, 0.6, gradient2(q, 0, 82 + i as u32))
            })
            .fold(0.0, f32::max);
        let soil = smoothstep(0.1, -0.35, clump + fractal2(p * 30.0, 30, 3, 0.5, 86) * 0.3);
        let green = rgb(0.055, 0.085, 0.02).lerp(rgb(0.1, 0.12, 0.035), clump * 0.5 + 0.5);
        let color = green.lerp(rgb(0.27, 0.215, 0.11), straw * 0.55).lerp(rgb(0.055, 0.038, 0.024), soil * 0.85);
        Texel { color, height: (0.45 + clump * 0.35 + straw * 0.12 - soil * 0.2).clamp(0.0, 1.0), rough: (0.92 - soil * 0.08).clamp(0.6, 1.0), metal: 0.0 }
    })
}

/// Bedded rock, seen from the side: layers of their own hardness and shade, broken by joints.
/// `pale` and `dark` are the beds' colours.
pub fn strata(size: u32, pale: Vec3, dark: Vec3, seed: u32) -> Maps {
    Maps::make(size, 6.0, 0.4, |p| {
        let bend = fractal2(p * 2.0, 2, 4, 0.5, seed) * 0.05;
        let y = p.y + bend;
        let bed = gradient2(Vec2::new(0.5, y * 14.0), 14, seed + 1) * 0.6 + gradient2(Vec2::new(0.5, y * 42.0), 42, seed + 2) * 0.4;
        let joint = smoothstep(0.78, 0.96, ridged2(Vec2::new(p.x * 5.0, p.y * 1.0) + Vec2::splat(bend), 1, 4, 0.55, seed + 3));
        let chipped = fractal2(p * 14.0, 14, 5, 0.6, seed + 4);
        let ledge = smoothstep(-0.15, 0.2, bed + chipped * 0.2);
        let color = dark.lerp(pale, (ledge * 0.75 + bed * 0.4 + chipped * 0.25 + 0.1).clamp(0.0, 1.0)) * (1.0 - joint * 0.45);
        Texel { color: color.max(Vec3::splat(0.004)), height: (0.3 + ledge * 0.4 + bed * 0.15 + chipped * 0.18 - joint * 0.3).clamp(0.0, 1.0), rough: (0.88 + chipped * 0.1).clamp(0.55, 1.0), metal: 0.0 }
    })
}

/// Blown sand: ripples that fork and join, steeper to leeward.
pub fn sand(size: u32, color: Vec3, seed: u32) -> Maps {
    Maps::make(size, 2.2, 0.03, |p| {
        let wander = fractal2(p * 3.0, 3, 4, 0.5, seed) * 0.12 + fractal2(p * 9.0, 9, 2, 0.5, seed + 1) * 0.02;
        let phase = ((p.y + wander) * 14.0).rem_euclid(1.0);
        let ripple = if phase < 0.7 { phase / 0.7 } else { (1.0 - phase) / 0.3 };
        let ripple = smoothstep(0.0, 1.0, ripple) * smoothstep(-0.6, 0.1, fractal2(p * 2.0, 2, 3, 0.5, seed + 2));
        let grain = unit(mix((p.x * 4096.0) as u32 ^ mix((p.y * 4096.0) as u32)));
        let pebble = cells2(p * 40.0, 40, seed + 3);
        let stone = if unit(pebble.2) > 0.93 { 1.0 - smoothstep(0.12, 0.3, pebble.0) } else { 0.0 };
        let mut c = color * (0.82 + ripple * 0.2 + (grain - 0.5) * 0.22);
        c = c.lerp(color * 0.4, stone * 0.8);
        Texel { color: c, height: (0.2 + ripple * 0.55 + (grain - 0.5) * 0.03 + stone * 0.3).clamp(0.0, 1.0), rough: (0.93 - stone * 0.2 + (grain - 0.5) * 0.1).clamp(0.5, 1.0), metal: 0.0 }
    })
}

/// A dried sea's crust: plates of salt with raised lips where they press on each other.
pub fn salt(size: u32) -> Maps {
    Maps::make(size, 5.0, 0.09, |p| {
        let bend = Vec2::new(fractal2(p * 6.0, 6, 4, 0.55, 91), fractal2(p * 6.0, 6, 4, 0.55, 92)) * 0.35;
        let (near, next, own) = cells2(p * 5.0 + bend, 5, 93);
        let lip = 1.0 - smoothstep(0.0, 0.13, next - near);
        let split = 1.0 - smoothstep(0.0, 0.018, next - near);
        let bubbled = fractal2(p * 40.0, 40, 4, 0.6, 94);
        let dusty = smoothstep(-0.2, 0.5, fractal2(p * 3.0, 3, 4, 0.5, 95) + (unit(own) - 0.5) * 0.5);
        let color = rgb(0.66, 0.6, 0.54).lerp(rgb(0.36, 0.24, 0.17), dusty * 0.6 * (1.0 - lip * 0.7)) * (1.0 + bubbled * 0.12);
        let color = color.lerp(rgb(0.12, 0.08, 0.06), split * 0.8);
        Texel { color, height: (0.3 + lip * 0.45 + bubbled * 0.1 - split * 0.4).clamp(0.0, 1.0), rough: (0.62 + dusty * 0.3 - lip * 0.1 + bubbled * 0.08).clamp(0.3, 1.0), metal: 0.0 }
    })
}

/// Old ice, or wind-packed snow: `snow` from 0 to 1.
pub fn ice(size: u32, snow: f32) -> Maps {
    Maps::make(size, 4.0, 0.06, |p| {
        let drift = fractal2(Vec2::new(p.x * 3.0, p.y * 8.0), 1, 5, 0.55, 101);
        let crack = smoothstep(0.88, 0.99, ridged2(p * 3.0, 3, 5, 0.55, 102));
        let deep = smoothstep(-0.4, 0.4, fractal2(p * 4.0, 4, 4, 0.5, 103));
        let sparkle = unit(mix((p.x * 2048.0) as u32 ^ mix((p.y * 2048.0) as u32 + 7)));
        let bare = rgb(0.22, 0.42, 0.52).lerp(rgb(0.07, 0.2, 0.3), deep).lerp(rgb(0.75, 0.86, 0.9), crack * 0.8);
        let covered = rgb(0.78, 0.83, 0.88) * (0.94 + drift * 0.1 + (sparkle - 0.5) * 0.05);
        let cover = smoothstep(0.55, 0.35, 1.0 - snow + drift * 0.35 * (1.0 - snow));
        let color = bare.lerp(covered, cover);
        Texel { color, height: (0.5 + drift * 0.35 * cover - crack * 0.12 * (1.0 - cover)).clamp(0.0, 1.0), rough: lerp(0.12 + crack * 0.4, 0.72, cover), metal: 0.0 }
    })
}

/// Black lava stone, broken into blocks.
pub fn basalt(size: u32) -> Maps {
    Maps::make(size, 3.0, 0.16, |p| {
        let bend = Vec2::splat(fractal2(p * 5.0, 5, 3, 0.5, 111) * 0.25);
        let (near, next, own) = cells2(p * 6.0 + bend, 6, 112);
        let gap = 1.0 - smoothstep(0.0, 0.09, next - near);
        let grain = fractal2(p * 20.0, 20, 5, 0.6, 113);
        let bubbles = cells2(p * 60.0, 60, 114);
        let hole = (1.0 - smoothstep(0.1, 0.28, bubbles.0)) * smoothstep(0.0, 0.4, fractal2(p * 5.0, 5, 3, 0.5, 115));
        let rust = smoothstep(0.2, 0.7, fractal2(p * 4.0, 4, 4, 0.55, 116));
        let color = rgb(0.052, 0.052, 0.056) * (0.75 + 0.5 * unit(own) + grain * 0.4);
        let color = color.lerp(rgb(0.12, 0.065, 0.035), rust * 0.35).max(Vec3::splat(0.006)) * (1.0 - hole * 0.5) * (1.0 - gap * 0.7);
        Texel { color, height: (0.55 + unit(own) * 0.25 + grain * 0.2 - gap * 0.5 - hole * 0.15).clamp(0.0, 1.0), rough: (0.72 + grain * 0.18).clamp(0.4, 1.0), metal: 0.0 }
    })
}

/// The case's plinth: fine grey-cream stone, sawn and honed, with the ghosts of shells in it.
pub fn sawn(size: u32) -> Maps {
    Maps::make(size, 1.2, 0.0012, |p| {
        let cloud = fractal2(p * 5.0, 5, 5, 0.55, 131);
        let grain = fractal2(p * 90.0, 90, 3, 0.6, 132);
        let (near, next, own) = cells2(p * 40.0, 40, 133);
        let shell = (1.0 - smoothstep(0.0, 0.06, (near - 0.25).abs())) * if unit(own) > 0.82 { 1.0 } else { 0.0 };
        let pit = (1.0 - smoothstep(0.04, 0.13, near)) * if unit(own) < 0.12 { 1.0 } else { 0.0 };
        let vein = smoothstep(0.84, 0.99, ridged2(p * 2.0, 2, 4, 0.5, 134)) * 0.5;
        let kerf = fractal2(Vec2::new(p.x * 2.0, p.y * 200.0), 2, 2, 0.5, 135);
        let color = rgb(0.5, 0.475, 0.425) * (1.0 + cloud * 0.16 + grain * 0.1 + shell * 0.2);
        let color = color.lerp(rgb(0.22, 0.2, 0.17), pit * 0.7 + vein * 0.4 + (next - near).min(0.1) * 0.0);
        Texel { color, height: (0.7 + grain * 0.12 + kerf * 0.1 - pit * 0.6).clamp(0.0, 1.0), rough: (0.52 + grain * 0.1 - shell * 0.12 + pit * 0.3).clamp(0.2, 1.0), metal: 0.0 }
    })
}

/// Stone laid down by running water: smooth lobes with fine terraces, cream to rust.
pub fn travertine(size: u32) -> Maps {
    Maps::make(size, 3.0, 0.08, |p| {
        let flow = fractal2(p * 3.0, 3, 5, 0.5, 121);
        let step = (flow * 9.0).rem_euclid(1.0);
        let terrace = smoothstep(0.0, 0.25, step) * (1.0 - smoothstep(0.85, 1.0, step));
        let beads = cells2(p * 50.0, 50, 122);
        let hue = fractal2(p * 2.0, 2, 4, 0.5, 123) * 0.5 + 0.5;
        let color = rgb(0.68, 0.6, 0.47).lerp(rgb(0.52, 0.25, 0.09), smoothstep(0.45, 0.85, hue)) * (0.8 + terrace * 0.2 + (0.5 - beads.0) * 0.12);
        Texel { color, height: (0.3 + terrace * 0.35 + flow * 0.3 - beads.0 * 0.06).clamp(0.0, 1.0), rough: (0.55 + beads.0 * 0.25).clamp(0.2, 1.0), metal: 0.0 }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Across the seam a picture changes no more than it does inside.
    #[test]
    fn every_material_tiles_and_stays_in_range() {
        let warm = Vec3::new(0.5, 0.3, 0.2);
        let all: [(&str, Maps); 14] = [
            ("sawn", sawn(128)),
            ("plating", plating(128)),
            ("bronze", bronze(128)),
            ("slate", slate(128)),
            ("walnut", walnut(128)),
            ("canvas", canvas(128)),
            ("leather", leather(128)),
            ("limestone", limestone(128)),
            ("turf", turf(128)),
            ("strata", strata(128, warm, warm * 0.5, 5)),
            ("sand", sand(128, warm, 6)),
            ("salt", salt(128)),
            ("ice", ice(128, 0.5)),
            ("basalt", basalt(128)),
        ];
        for (name, maps) in &all {
            for t in &maps.texels {
                assert!(t.color.is_finite() && t.color.min_element() >= 0.0 && t.color.max_element() <= 1.3, "{name}: {}", t.color);
                assert!((0.0..=1.0).contains(&t.height) && (0.0..=1.0).contains(&t.rough) && (0.0..=1.0).contains(&t.metal), "{name}");
            }
            let n = maps.size as i32;
            let step = |x: i32| (0..n).map(|y| (maps.at(x, y).height - maps.at(x + 1, y).height).abs()).sum::<f32>() / n as f32;
            let inside = (0..n - 1).map(step).fold(0.0, f32::max);
            assert!(step(n - 1) <= inside * 1.5 + 0.01, "{name} has a seam: {} against {inside}", step(n - 1));
            let pictures = maps.pictures();
            assert_eq!(pictures.normal.data.len(), pictures.color.data.len());
        }
        assert!(travertine(64).texels.iter().all(|t| t.color.is_finite()));
    }
}
