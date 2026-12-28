//! Skies, painted pixel by pixel: air that scatters the sun's light, clouds lit from the
//! side the sun is on, stars where it is dark enough for them, and a neighbour world with its
//! rings where there is one.

use glam::{Mat3, Vec2, Vec3, Vec4};

use super::super::environment::{uv_to_direction, Environment};
use crate::noise::{fractal2, fractal3, gradient2, hash3, lerp, on_every_core, smoothstep, unit};

/// A world seen from this one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Neighbour {
    pub toward: Vec3,
    /// How large it looks: its radius, in radians.
    pub radius: f32,
    pub pale: Vec3,
    pub dark: Vec3,
    /// How many bands it has; none for a rocky moon.
    pub bands: f32,
    /// Its rings' inner and outer edges, in its own radii, and the way they face; none for
    /// one with none.
    pub rings: Option<(f32, f32, Vec3)>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Clouds {
    /// How much of the sky they cover, 0 to 1.
    pub cover: f32,
    /// How large they are: metres across, about.
    pub size: f32,
    /// How thick, 0 to 1.
    pub depth: f32,
    /// Streaked along the wind, from 0 to 1.
    pub drawn: f32,
    pub seed: u32,
}

impl Clouds {
    /// A place in their layer, in metres, as they are laid out over it.
    fn laid(&self, p: Vec2) -> Vec2 {
        let q = p / self.size;
        Vec2::new(q.x, q.y * lerp(1.0, 3.2, self.drawn))
    }

    /// How they are pulled about at a place, which changes slowly over it.
    pub(super) fn bend(&self, p: Vec2) -> Vec2 {
        let q = self.laid(p);
        Vec2::new(fractal2(q * 0.7, 0, 3, 0.5, self.seed.wrapping_add(1)), fractal2(q * 0.7, 0, 3, 0.5, self.seed.wrapping_add(2))) * 0.6
    }

    /// How thick they are at a place, 0 for none.
    pub(super) fn thick(&self, p: Vec2, bend: Vec2, octaves: u32) -> f32 {
        let c = self;
        let q = self.laid(p);
        let billow = fractal2(q + bend, 0, octaves, 0.52, c.seed) * 0.75;
        // Heaped tops: the noise folded, so its valleys are sharp and its hills round.
        let heaps = 1.0 - (fractal2(q * 2.3 + bend, 0, octaves.saturating_sub(1).max(1), 0.5, c.seed.wrapping_add(3)) * 1.9).abs();
        let raw = billow * 0.8 + (heaps - 0.55) * 0.35 * (1.0 - c.drawn * 0.7);
        smoothstep(0.0, 0.5, raw - (0.42 - c.cover * 0.85))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SkySpec {
    /// Toward the sun.
    pub sun: Vec3,
    /// Its light above the air.
    pub sunlight: Vec3,
    /// Its radius, in radians.
    pub sun_radius: f32,
    /// How much of each colour the air overhead scatters from a beam.
    pub air: Vec3,
    /// And the dust in it: how much, and its colour.
    pub dust: f32,
    pub dust_color: Vec3,
    pub clouds: Option<Clouds>,
    /// A thin high layer besides.
    pub veil: f32,
    /// How bright the stars are: 1 for a clear dark night's.
    pub stars: f32,
    pub neighbour: Option<Neighbour>,
    /// The land far off, seen through the haze below the horizon.
    pub land: Vec3,
}

fn luminance(c: Vec3) -> f32 {
    c.dot(Vec3::new(0.2126, 0.7152, 0.0722))
}

/// How many thicknesses of air a ray crosses at this height above the horizon.
fn air_mass(up: f32) -> f32 {
    let up = up.clamp(0.0, 1.0);
    1.0 / (up + 0.505_72 * (96.079_95 - up.acos().to_degrees()).powf(-1.636_4))
}

fn exp(v: Vec3) -> Vec3 {
    Vec3::new(v.x.exp(), v.y.exp(), v.z.exp())
}

impl SkySpec {
    /// What is left of a beam that comes through the air at this height above the horizon.
    fn through(&self, up: f32) -> Vec3 {
        exp(-(self.air + (Vec3::splat(1.15) - self.dust_color).max(Vec3::splat(0.1)) * self.dust) * air_mass(up))
    }

    /// The sun's light on a surface facing it on the ground, before clouds.
    pub fn sun_on_the_ground(&self) -> Vec3 {
        self.sunlight * self.through(self.sun.y) * smoothstep(-0.08, 0.02, self.sun.y)
    }

    /// The air's own light toward `d`, at or above the horizon.
    fn glow(&self, d: Vec3) -> Vec3 {
        let toward = d.dot(self.sun).clamp(-1.0, 1.0);
        let by_air = 0.0597 * (1.0 + toward * toward);
        let lobe = |g: f32| (1.0 - g * g) / (12.566 * (1.0 + g * g - 2.0 * g * toward).powf(1.5));
        let by_dust = lobe(0.78) * 0.75 + lobe(0.35) * 0.25;
        let depth = self.air + Vec3::splat(self.dust);
        let scattered = (self.air * by_air + self.dust_color * self.dust * by_dust) / depth.max(Vec3::splat(1e-5));
        let mass = air_mass(d.y);
        let reached = Vec3::ONE - exp(-depth * mass);
        // The beam that is scattered low down has come a long way already; higher up, less.
        let beam = self.sunlight * self.through(self.sun.y.max(0.0)).lerp(Vec3::ONE, 0.18 * smoothstep(0.0, 0.5, d.y)) * smoothstep(-0.14, 0.06, self.sun.y);
        let mut light = beam * scattered * reached * 2.1;
        let low = (1.0 - d.y.clamp(0.0, 1.0)).powi(6);
        light = light.lerp(Vec3::splat(luminance(light)) * (Vec3::ONE.lerp(self.dust_color, 0.6)), low * 0.35) * (1.0 + low * 0.7);
        light
    }

    /// The stars toward `d`, in a sky with no air.
    fn stars(&self, d: Vec3, texel: f32) -> Vec3 {
        if self.stars <= 0.0 {
            return Vec3::ZERO;
        }
        let mut light = Vec3::ZERO;
        for (scale, few, bright) in [(90.0, 0.985, 0.3), (210.0, 0.982, 0.1)] {
            let q = d * scale;
            let cell = q.floor();
            let h = hash3(cell.as_ivec3(), 7);
            if unit(h) > few {
                let at = cell + Vec3::new(unit(h.rotate_left(7)), unit(h.rotate_left(13)), unit(h.rotate_left(21))) * 0.6 + 0.2;
                let size = (texel * 0.55).max(0.0004) * scale;
                let away = (at.normalize() * scale).distance(q) / size;
                let mag = unit(h.rotate_left(3)).powi(5) * 6.0 + 0.4;
                let tint = Vec3::new(1.1, 0.92, 0.75).lerp(Vec3::new(0.72, 0.86, 1.2), unit(h.rotate_left(17)));
                light += tint * bright * mag * (-away * away).exp();
            }
        }
        // The band of the ones too faint to tell apart.
        let across = d.dot(Vec3::new(0.45, 0.62, 0.64));
        let band = (-across * across * 14.0).exp();
        if band > 0.02 {
            let cloud = fractal3(d * 4.0, 5, 0.55, 31) * 0.5 + 0.5;
            let dark = smoothstep(0.02, 0.35, fractal3(d * 6.0 + 3.0, 5, 0.55, 32)) * (-across * across * 90.0).exp();
            light += Vec3::new(0.021, 0.018, 0.02) * band * cloud * (1.0 - dark * 0.8);
        }
        light * self.stars
    }

    /// The neighbour toward `d`: its light, and how much of the sky beyond it hides.
    pub(super) fn neighbour(&self, d: Vec3, texel: f32) -> (Vec3, f32) {
        let Some(n) = &self.neighbour else { return (Vec3::ZERO, 0.0) };
        let toward = n.toward.normalize();
        // It stands at one unit's distance, so `radius` is its size there.
        let along = d.dot(toward);
        if along < 0.2 {
            return (Vec3::ZERO, 0.0);
        }
        let r = n.radius.sin();
        let b = along;
        let c = 1.0 - r * r;
        let inside = b * b - c;
        let soft = texel * r * 1.4;
        let (mut light, mut hides) = (Vec3::ZERO, 0.0);
        // Ring shadow and rings are worked out in the plane they lie in.
        let on_ring = |p: Vec3| -> f32 {
            let Some((near, far, _)) = n.rings else { return 0.0 };
            let q = (p - toward).length() / r;
            if q < near || q > far {
                return 0.0;
            }
            let f = (q - near) / (far - near);
            let fine = 0.62 + 0.5 * gradient2(Vec2::new(f * 60.0, 0.5), 0, 71) + 0.35 * gradient2(Vec2::new(f * 170.0, 3.5), 0, 72);
            let gap = 1.0 - (smoothstep(0.55, 0.57, f) - smoothstep(0.62, 0.64, f)) * 0.93;
            let ends = smoothstep(0.0, 0.05, f) * smoothstep(1.0, 0.97, f);
            (fine * gap * ends * lerp(0.35, 1.0, smoothstep(0.1, 0.4, f))).clamp(0.0, 0.95)
        };
        let edge = smoothstep(-soft, soft, inside);
        if edge > 0.0 {
            let t = b - inside.max(0.0).sqrt();
            let p = d * t;
            let normal = ((p - toward) / r).normalize();
            let lit = normal.dot(self.sun);
            let axis = n.rings.map_or(Vec3::new(0.2, 0.95, 0.1).normalize(), |ring| ring.2.normalize());
            let side = axis.any_orthonormal_vector();
            let frame = Mat3::from_cols(side, axis, side.cross(axis)).transpose();
            let q = frame * normal;
            let color = if n.bands > 0.0 {
                let wave = fractal3(Vec3::new(q.x * 2.5, q.y * 9.0, q.z * 2.5), 5, 0.55, 81);
                let swirl = fractal3(Vec3::new(q.x * 7.0, q.y * 24.0, q.z * 7.0) + wave * 0.8, 4, 0.55, 82);
                let latitude = q.y + wave * 0.035;
                let band = (latitude * n.bands).sin() * 0.55 + (latitude * n.bands * 2.7 + 1.0).sin() * 0.3 + swirl * 0.5;
                n.dark.lerp(n.pale, smoothstep(-0.8, 0.8, band))
            } else {
                let maria = smoothstep(-0.1, 0.25, fractal3(q * 1.8, 4, 0.5, 83));
                let rough = fractal3(q * 9.0, 5, 0.6, 84);
                n.dark.lerp(n.pale, (0.35 + maria * 0.6 + rough * 0.3).clamp(0.0, 1.0))
            };
            // A soft edge of night, and the limb darker.
            let day = smoothstep(-0.06, 0.3, lit) * lit.max(0.0).powf(0.7);
            let limb = lerp(0.45, 1.0, normal.dot(-d).max(0.0).powf(0.45));
            let mut shade = 1.0;
            if let Some((_, _, axis)) = n.rings {
                let axis = axis.normalize();
                let down = -(p - toward).dot(axis) / self.sun.dot(axis);
                if down > 0.0 {
                    shade -= on_ring(p + self.sun * down) * 0.75;
                }
            }
            light = color * self.sunlight * day * limb * shade * 0.32;
            hides = edge;
        }
        if let Some((_, _, axis)) = n.rings {
            let axis = axis.normalize();
            let t = toward.dot(axis) / d.dot(axis);
            let before = inside <= 0.0 || t < b;
            if t > 0.0 && before {
                let p = d * t;
                let thick = on_ring(p);
                if thick > 0.0 {
                    // In the world's own shadow?
                    let from = p - toward;
                    let back = -from.dot(self.sun);
                    let beside = (from + self.sun * back).length() / r;
                    let dark = if back > 0.0 { 1.0 - smoothstep(0.96, 1.02, beside) } else { 0.0 };
                    let ring = n.pale.lerp(Vec3::new(0.75, 0.68, 0.58), 0.5) * self.sunlight * 0.3 * (0.35 + 0.65 * self.sun.dot(axis).abs()) * (1.0 - dark * 0.96);
                    light = light.lerp(ring, thick);
                    hides = hides.max(thick);
                }
            }
        }
        (light, hides)
    }

    /// How thick the clouds are at a place in their layer, 0 for none.
    fn cloud(c: &Clouds, p: Vec2, octaves: u32) -> f32 {
        c.thick(p, c.bend(p), octaves)
    }

    /// The light that comes from `d`, in a picture whose pixels are `texel` radians wide, and
    /// how much of the sun or a star behind it would show there.
    pub fn toward(&self, d: Vec3, texel: f32) -> Vec4 {
        let up = d.y;
        if up < -0.02 {
            // Far land in the haze: only what is mirrored and what lights from below see it.
            let level = Vec3::new(d.x, 0.0, d.z).normalize_or(Vec3::X);
            let near = smoothstep(0.0, 0.35, -up);
            let sky = self.glow(level);
            let lit = self.land * (self.sun_on_the_ground() * self.sun.y.max(0.0) + self.glow(Vec3::Y) * 2.6) / std::f32::consts::PI;
            return sky.lerp(lit, near).extend(0.0);
        }
        let d = Vec3::new(d.x, up.max(0.0), d.z).normalize();
        let air = self.through(d.y);
        let mut clear = 1.0;
        // A ring seen nearly edge on is finer than the picture: looked at in nine places.
        let (world, hides) = if self.neighbour.as_ref().is_some_and(|n| n.rings.is_some()) {
            let (side, over) = (d.cross(Vec3::Y).normalize_or(Vec3::X), Vec3::Y);
            let mut sum = (Vec3::ZERO, 0.0);
            for k in 0..9 {
                let off = Vec2::new((k % 3) as f32 - 1.0, (k / 3) as f32 - 1.0) * texel / 3.0;
                let (light, hides) = self.neighbour((d + side * off.x + over * off.y).normalize(), texel);
                sum = (sum.0 + light / 9.0, sum.1 + hides / 9.0);
            }
            sum
        } else {
            self.neighbour(d, texel)
        };
        let beyond = self.stars(d, texel) * (1.0 - hides) + world;
        clear *= 1.0 - hides;
        let mut light = self.glow(d);
        // The stars drown in a bright sky.
        light += beyond * air;

        if self.veil > 0.0 {
            let p = Vec2::new(d.x, d.z) / (d.y + 0.12) * 9000.0;
            let streak = fractal2(Vec2::new(p.x / 5200.0, p.y / 1500.0) + fractal2(p / 7000.0, 0, 3, 0.5, 151) * 0.9, 0, 6, 0.58, 152);
            let thick = smoothstep(-0.05, 0.6, streak + (self.veil - 0.5) * 0.7) * self.veil * 0.6 * smoothstep(0.0, 0.12, d.y);
            let toward = d.dot(self.sun).max(0.0);
            let lit = (self.sun_on_the_ground() + self.sunlight * 0.06) * (0.16 + 0.5 * toward.powi(8)) + self.glow(Vec3::Y) * 0.7;
            light = light.lerp(lit, thick);
            clear *= 1.0 - thick * 0.6;
        }
        if let Some(c) = &self.clouds {
            const HIGH: f32 = 1400.0;
            // A layer that bends down with the world, so it thins out to the horizon.
            let p = Vec2::new(d.x, d.z) / (d.y + 0.045) * HIGH;
            let thick = Self::cloud(c, p, 7);
            if thick > 0.003 {
                // How much cloud stands between here and the sun.
                let way = Vec2::new(self.sun.x, self.sun.z) / (self.sun.y.max(0.0) + 0.25);
                let mut shade = 0.0;
                for (step, weight) in [(0.10, 1.0), (0.22, 0.8), (0.42, 0.6)] {
                    shade += Self::cloud(c, p + way * c.size * step, 5) * weight;
                }
                let toward = d.dot(self.sun).clamp(-1.0, 1.0);
                let g = 0.72;
                let forward = (1.0 - g * g) / (1.0 + g * g - 2.0 * g * toward).powf(1.5) * 0.045;
                let powder = 1.0 - (-thick * 3.0f32).exp();
                let sun = (self.sun_on_the_ground() + self.sunlight * self.through(0.12) * 0.25 * smoothstep(-0.1, 0.05, self.sun.y)) * (-(shade * 1.5 + thick * 0.8) * (0.7 + c.depth)).exp();
                let around = self.glow(Vec3::new(0.0, 1.0, 0.0)) * 1.4 + self.glow(Vec3::new(-self.sun.x, 0.25, -self.sun.z).normalize()) * 0.5;
                let lit = sun * (0.34 + forward * 2.2) * (0.6 + 0.4 * powder) + around * lerp(0.95, 0.42, thick * c.depth);
                let hide = 1.0 - (-thick * (2.2 + 5.0 * c.depth)).exp();
                // Far clouds are seen through as much air as the sky at the horizon.
                let near = smoothstep(0.0, 0.2, d.y);
                let hide = hide * lerp(0.12, 1.0, near);
                light = light.lerp(lit.lerp(self.glow(d), (1.0 - near) * 0.6), hide);
                clear *= 1.0 - hide;
            }
        }
        light.extend(clear)
    }

    /// The same sky with its sun as high as it stands somewhere else, or at some other hour.
    pub fn with_sun(&self, sun: Vec3) -> Self {
        // Where it is night there are stars, and what light there is, is theirs.
        let night = smoothstep(0.02, -0.16, sun.y);
        Self { sun, stars: self.stars.max(night), ..self.clone() }
    }

    /// What lights a thing high over the planet that this is the sky of, and shines back from it:
    /// black, but for the side the planet is on.
    pub fn space_light(&self) -> Environment {
        let (width, height) = (256, 128);
        let lit = (self.land * 0.7 + self.air * 0.6) * self.sunlight * self.sun.y.max(0.0) / std::f32::consts::PI;
        let pixels: Vec<Vec4> = (0..width * height)
            .map(|i| {
                let d = uv_to_direction(Vec2::new(((i % width) as f32 + 0.5) / width as f32, ((i / width) as f32 + 0.5) / height as f32));
                let below = smoothstep(-0.25, -0.5, d.y);
                let rim = smoothstep(0.1, 0.0, (d.y + 0.36).abs()) * 0.6;
                (lit * below + self.air * self.sunlight * rim * smoothstep(-0.3, 0.5, d.dot(self.sun)) * 0.2 + Vec3::splat(0.004)).extend(1.0)
            })
            .collect();
        Environment::painted(width, height, &pixels, self.sun, self.sunlight, self.sun_radius)
    }

    /// Paints it. Takes every core, and a second or two for one 4096 wide.
    pub fn paint(&self, width: u32) -> Environment {
        let height = width / 2;
        let texel = std::f32::consts::TAU / width as f32;
        let rows = on_every_core(height as usize, |y| (0..width).map(|x| self.toward(uv_to_direction(Vec2::new((x as f32 + 0.5) / width as f32, (y as f32 + 0.5) / height as f32)), texel)).collect::<Vec<_>>());
        let pixels = rows.concat();
        // What of the sun's light comes through whatever cloud stands before it.
        let mut before = 0.0;
        let side = self.sun.any_orthonormal_vector();
        for i in 0..16 {
            let turn = Vec2::from_angle(i as f32 * 2.4) * (i as f32 / 16.0).sqrt() * self.sun_radius.max(0.02);
            let d = (self.sun + side * turn.x + self.sun.cross(side) * turn.y).normalize();
            before += self.toward(d, texel).w / 16.0;
        }
        Environment::painted(width, height, &pixels, self.sun, self.sun_on_the_ground() * lerp(0.12, 1.0, before), self.sun_radius)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn morning() -> SkySpec {
        SkySpec {
            sun: Vec3::new(0.0, 0.3, 1.0).normalize(),
            sunlight: Vec3::splat(4.0),
            sun_radius: 0.0047,
            air: Vec3::new(0.046, 0.108, 0.265),
            dust: 0.03,
            dust_color: Vec3::new(1.0, 0.95, 0.88),
            clouds: Some(Clouds { cover: 0.4, size: 1500.0, depth: 0.6, drawn: 0.2, seed: 3 }),
            veil: 0.3,
            stars: 0.0,
            neighbour: None,
            land: Vec3::splat(0.2),
        }
    }

    fn night() -> SkySpec {
        let rings = Some((1.3, 2.3, Vec3::new(0.3, 1.0, 0.2)));
        let neighbour = Neighbour { toward: Vec3::new(0.3, 0.5, 1.0), radius: 0.3, pale: Vec3::splat(0.7), dark: Vec3::splat(0.3), bands: 18.0, rings };
        SkySpec { sun: Vec3::new(0.8, -0.05, 0.4).normalize(), stars: 1.0, clouds: None, neighbour: Some(neighbour), ..morning() }
    }

    /// What Parallax's own painter gave for these two skies before it was the engine's: its
    /// places are to go on looking as they did.
    #[test]
    fn the_same_settings_give_the_pixels_they_gave_in_the_game() {
        type Pixels = [((usize, usize), [f32; 4]); 6];
        let day: Pixels = [
            ((200, 40), [0.087_585, 0.110_535, 0.126_953, 0.964_355]),
            ((64, 50), [0.632_813, 0.561_523, 0.403_809, 0.343_018]),
            ((30, 62), [0.778_320, 0.740_234, 0.522_949, 0.999_512]),
            ((170, 20), [0.033_325, 0.050_934, 0.069_641, 0.994_629]),
            ((128, 100), [0.066_284, 0.057_098, 0.039_490, 0.0]),
            ((143, 36), [0.802_734, 0.690_918, 0.472_656, 0.086_121]),
        ];
        let dark: Pixels = [
            ((200, 40), [0.015_129, 0.014_954, 0.024_445, 0.989_746]),
            ((64, 50), [0.016_144, 0.016_556, 0.026_382, 0.996_094]),
            ((30, 62), [0.024_643, 0.006_050, 0.002_909, 0.999_512]),
            ((170, 20), [0.004_570, 0.005_333, 0.010_086, 0.994_629]),
            ((128, 100), [0.000_537, 0.000_679, 0.001_369, 0.0]),
            ((143, 36), [0.011_314, 0.011_101, 0.016_388, 0.982_422]),
        ];
        let suns = [Vec3::new(3.091_644, 2.484_392, 1.436_391), Vec3::new(0.010_410, 0.000_937, 0.0)];
        for ((sky, pixels), sun) in [(morning(), day), (night(), dark)].into_iter().zip(suns) {
            let painted = sky.paint(256);
            for ((x, y), was) in pixels {
                let now = painted.mips[0].2[y * 256 + x].map(|part| part.to_f32());
                assert!(now.iter().zip(was).all(|(now, was)| (now - was).abs() < 0.002 * was.max(0.01)), "at {x}, {y}: {now:?}, and it was {was:?}");
            }
            assert!(painted.sun_illuminance.distance(sun) < 0.002, "{}", painted.sun_illuminance);
        }
    }

    #[test]
    fn a_clear_morning_is_blue_overhead_and_warm_by_the_sun() {
        let sky = SkySpec { clouds: None, veil: 0.0, ..morning() };
        let (above, by) = (sky.toward(Vec3::Y, 0.001), sky.toward(sky.sun, 0.001));
        assert!(above.z > above.x * 2.0, "{above}");
        assert!(by.x > above.x * 3.0, "{by}");
        let low = SkySpec { sun: Vec3::new(0.0, 0.05, 1.0).normalize(), ..sky.clone() };
        let (high, set) = (sky.sun_on_the_ground(), low.sun_on_the_ground());
        assert!(set.z / set.x < 0.7 * high.z / high.x, "a low sun is redder: {high} {set}");
    }

    #[test]
    fn where_its_sun_is_down_it_is_dark_and_has_stars() {
        let day = morning();
        let set = day.with_sun(Vec3::new(0.0, -0.4, 1.0).normalize());
        assert_eq!((set.stars, set.land), (1.0, day.land));
        assert_eq!(day.with_sun(Vec3::Y), SkySpec { sun: Vec3::Y, ..day.clone() }, "by day it is the same sky, and has no stars");
        assert!(set.sun_on_the_ground().max_element() < 1e-3 && set.toward(Vec3::Y, 0.01).max_element() < 1.01);
    }

    #[test]
    fn high_over_a_planet_light_comes_from_the_sun_and_from_below() {
        let day = morning();
        let light = day.space_light();
        assert_eq!(light.sun_illuminance, day.sunlight, "no air is in its way");
        let (_, _, pixels) = &light.mips[0];
        let at = |row: usize| Vec3::from_array([0, 1, 2].map(|k| pixels[row * 256 + 128][k].to_f32()));
        assert!(at(10).max_element() < 0.01, "black over it: {}", at(10));
        assert!(at(120).min_element() > at(10).max_element() * 5.0, "and the planet under it: {}", at(120));
    }

    #[test]
    fn every_pixel_is_a_light() {
        for sky in [morning(), night()] {
            let painted = sky.paint(64);
            assert!(painted.sh.iter().all(|c| c.is_finite()) && painted.sun_illuminance.min_element() >= 0.0);
        }
    }
}
