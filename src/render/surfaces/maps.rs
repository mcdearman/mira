//! A surface's texels, and the pictures a card draws it with.

use glam::{Vec2, Vec3};

use crate::{
    noise::{cells2, fractal2, gradient2, mix, on_every_core, smoothstep, unit},
    render::Image,
};

/// What one texel is.
#[derive(Clone, Copy, Debug)]
pub struct Texel {
    /// Linear.
    pub color: Vec3,
    /// 0 to 1, of the relief.
    pub height: f32,
    /// 0 for a mirror to 1 for chalk.
    pub rough: f32,
    /// 0, or 1 for bare metal.
    pub metal: f32,
}

/// A surface's texels, a square of them that goes on from each edge to the opposite one, and how
/// large it is in the world.
#[derive(Clone, Debug)]
pub struct Maps {
    /// Texels along each side.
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
    /// The normal, green up the picture.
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

impl Maps {
    /// Works out each texel. `texel` is asked about places from 0 to 1 across the picture and
    /// down it; made of the noises that repeat, with whole numbers for their periods, it tiles.
    /// Takes every core but one: for a background thread, not a frame.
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

    /// The pictures of it.
    pub fn pictures(&self) -> Pictures {
        let bent = self.lean_and_shade();
        let normal = bent.iter().flat_map(|(lean, _)| {
            let n = Vec3::new(-lean.x, -lean.y, 1.0).normalize();
            // Green points up the picture, as other tools have it.
            [byte(n.x * 0.5 + 0.5), byte(-n.y * 0.5 + 0.5), byte(n.z * 0.5 + 0.5), 255]
        });
        let finish = self.texels.iter().zip(&bent).flat_map(|(t, (_, shade))| [byte(*shade), byte(t.rough), byte(t.metal), 255]);
        Pictures { color: self.color(), normal: Image::from_rgba(self.size, self.size, normal.collect(), false), finish: Image::from_rgba(self.size, self.size, finish.collect(), false) }
    }

    /// A picture of it lit by a low light from the upper left, as bytes to show (red, green,
    /// blue, alpha): its bumps, its shade in the hollows and its shine, for a preview.
    pub fn lit(&self) -> Vec<u8> {
        let light = Vec3::new(-0.55, -0.45, 0.7).normalize();
        let eye = Vec3::Z;
        let half = (light + eye).normalize();
        self.texels
            .iter()
            .zip(self.lean_and_shade())
            .flat_map(|(t, (lean, shade))| {
                let n = Vec3::new(-lean.x, -lean.y, 1.0).normalize();
                let diffuse = n.dot(light).max(0.0);
                let rough = t.rough.clamp(0.04, 1.0);
                let power = 2.0 / (rough * rough * rough * rough) - 2.0;
                let shine = n.dot(half).max(0.0).powf(power.clamp(1.0, 4096.0)) * (power + 8.0) / 8.0 * 0.04_f32.max(t.metal);
                let base = t.color * (1.0 - t.metal);
                let tint = Vec3::ONE.lerp(t.color, t.metal);
                let c = (base * (diffuse * 2.6 + 0.35) * shade + tint * shine * diffuse * 2.6) / (Vec3::ONE + base * 0.3);
                [encode(c.x), encode(c.y), encode(c.z), 255]
            })
            .collect()
    }

    /// Colour, with the height as alpha.
    pub fn color(&self) -> Image {
        let color = self.texels.iter().flat_map(|t| [encode(t.color.x), encode(t.color.y), encode(t.color.z), byte(t.height)]).collect();
        Image::from_rgba(self.size, self.size, color, true)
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
        (Image::from_rgba(self.size, self.size, normal, false), Image::from_rgba(self.size, self.size, finish, false))
    }
}

pub(super) fn rgb(r: f32, g: f32, b: f32) -> Vec3 {
    Vec3::new(r, g, b)
}

/// Fine straight scratches lying about one way, 0 to 1.
pub(super) fn scratches(p: Vec2, along: Vec2, fine: f32, seed: u32) -> f32 {
    // Whole numbers across and along, so that they meet again at the picture's edges.
    let across = Vec2::new(-along.y, along.x);
    let q = Vec2::new(p.dot((along * 2.0).round()), p.dot((across * fine).round()));
    let line = gradient2(q, 1, seed).abs();
    let there = smoothstep(0.08, 0.38, fractal2(p * 5.0, 5, 3, 0.5, seed + 9));
    (1.0 - smoothstep(0.01, 0.095, line)) * there
}

/// Bends a place about, by octaves of noise, before it is asked anything else.
pub(super) fn bent(p: Vec2, often: i32, by: f32, seed: u32) -> Vec2 {
    let q = p * often as f32;
    p + Vec2::new(fractal2(q, often, 4, 0.5, seed), fractal2(q, often, 4, 0.5, seed + 1)) * by
}

/// Cracks round cells: 1 in the crack, falling to nought `wide` away, and the cell's number.
pub(super) fn cracks(p: Vec2, many: Vec2, wide: f32, seed: u32) -> (f32, f32) {
    // The cells repeat over a square, so both ways must be whole numbers of the wider one.
    let (near, next, own) = cells2(p * many.max_element(), many.max_element() as i32, seed);
    (1.0 - smoothstep(wide * 0.25, wide, next - near), unit(mix(own)))
}
