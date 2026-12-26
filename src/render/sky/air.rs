//! The air of a world, worked out: how much of a beam comes through it, and what light it
//! scatters toward the eye from everywhere above, for a sun anywhere, below the horizon too.
//!
//! A ray is walked through shells of air about a round world, its gas thinning upward every
//! eight kilometres or so and its haze every one, and what each step scatters of the sun's
//! light toward the eye is added up. Light that is scattered more than once is worked out as
//! Sébastien Hillaire does it ("A Scalable and Production Ready Sky and Atmosphere Rendering
//! Technique", 2020): the same from every side, for each height and height of the sun. Ozone,
//! which scatters nothing and takes out what is orange, is what makes dusk blue overhead.
//!
//! What depends on the air alone is kept ([`Air`]); what depends on where the sun is
//! ([`Glow`]) is a small table, and takes a few milliseconds.

use std::f32::consts::PI;

use glam::Vec3;

/// What the air is made of.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AirSpec {
    /// How much of each colour the gas overhead scatters out of a beam straight down: our own
    /// air's is mostly blue.
    pub scatters: Vec3,
    /// How much of a beam straight down the haze, dust and droplets in it meet, and the colour
    /// they are.
    pub haze: f32,
    pub haze_color: Vec3,
    /// How much of our own ozone it has.
    pub ozone: f32,
}

impl Default for AirSpec {
    fn default() -> Self {
        Self { scatters: Vec3::new(0.0464, 0.1085, 0.265), haze: 0.03, haze_color: Vec3::new(1.0, 0.95, 0.88), ozone: 1.0 }
    }
}

/// Metres: the world's radius, that of the last of its air, and the height the eye is at.
const GROUND: f32 = 6_360_000.0;
const TOP: f32 = 6_440_000.0;
const EYE: f32 = 80.0;
/// How far up the gas and the haze thin to a third.
const GAS: f32 = 8_000.0;
const HAZE: f32 = 1_200.0;
/// What a metre of our ozone takes out, where it is thickest, 25 km up.
const OZONE: Vec3 = Vec3::new(0.650e-6, 1.881e-6, 0.085e-6);
/// The light the ground sends back up, as a part of what falls on it.
const GROUND_SENDS_BACK: f32 = 0.2;

/// How the tables are laid out: heights by sines, and round by heights of the view.
const THROUGH: (usize, usize) = (24, 192);
const AGAIN: (usize, usize) = (12, 40);
const GLOW: (usize, usize) = (40, 64);

fn exp(v: Vec3) -> Vec3 {
    Vec3::new(v.x.exp(), v.y.exp(), v.z.exp())
}

/// How far a ray goes from a height, up by this sine, till it meets a shell of this radius;
/// less than nought where it never does.
fn reaches(from: f32, sine: f32, shell: f32, far_side: bool) -> f32 {
    let b = from * sine;
    let under = b * b - (from * from - shell * shell);
    if under < 0.0 {
        return -1.0;
    }
    if far_side { -b + under.sqrt() } else { -b - under.sqrt() }
}

/// A table of colours over a square, read between its entries.
struct Table {
    size: (usize, usize),
    cells: Vec<Vec3>,
}

impl Table {
    fn made(size: (usize, usize), of: impl Fn(f32, f32) -> Vec3) -> Self {
        let part = |n: usize, all: usize| n as f32 / (all - 1) as f32;
        let cells = (0..size.0 * size.1).map(|n| of(part(n / size.1, size.0), part(n % size.1, size.1))).collect();
        Self { size, cells }
    }

    fn at(&self, x: f32, y: f32) -> Vec3 {
        let (x, y) = (x.clamp(0.0, 1.0) * (self.size.0 - 1) as f32, y.clamp(0.0, 1.0) * (self.size.1 - 1) as f32);
        let (i, j) = ((x as usize).min(self.size.0 - 2), (y as usize).min(self.size.1 - 2));
        let (u, v) = (x - i as f32, y - j as f32);
        let row = |i: usize| self.cells[i * self.size.1 + j] * (1.0 - v) + self.cells[i * self.size.1 + j + 1] * v;
        row(i) * (1.0 - u) + row(i + 1) * u
    }
}

/// How thick the air is at a height: what a metre of it scatters of each colour by its gas and
/// by its haze, and what it stops of a beam.
struct Thick {
    gas: Vec3,
    haze: Vec3,
    stops: Vec3,
}

impl AirSpec {
    fn at(&self, height: f32) -> Thick {
        let height = height.max(0.0);
        let gas = self.scatters / GAS * (-height / GAS).exp();
        let haze = self.haze / HAZE * (-height / HAZE).exp();
        let ozone = OZONE * self.ozone * (1.0 - (height - 25_000.0).abs() / 15_000.0).max(0.0);
        // What haze doesn't scatter it takes in: a tenth, and more of the colours it is not.
        Thick { gas, haze: self.haze_color.min(Vec3::ONE) * haze * 0.93, stops: gas + Vec3::splat(haze) + ozone }
    }
}

/// How sines of the sun's height are spread over a table: finely about the horizon, where all
/// changes at once.
fn of_sine(sine: f32) -> f32 {
    0.5 + 0.5 * sine.abs().min(1.0).powf(0.4).copysign(sine)
}

fn to_sine(at: f32) -> f32 {
    let from = at * 2.0 - 1.0;
    from.abs().powf(2.5).copysign(from)
}

/// And heights: finely near the ground.
fn of_height(height: f32) -> f32 {
    (height.max(0.0) / (TOP - GROUND)).min(1.0).sqrt()
}

fn to_height(at: f32) -> f32 {
    at * at * (TOP - GROUND)
}

/// Air worked out as far as it can be before it is known where the sun is.
pub struct Air {
    pub spec: AirSpec,
    through: Table,
    again: Table,
}

impl Air {
    pub fn new(spec: AirSpec) -> Self {
        let through = Table::made(THROUGH, |height, sine| {
            let (from, sine) = (GROUND + to_height(height), to_sine(sine));
            let far = reaches(from, sine, TOP, true).max(0.0);
            // Short steps where the air is thick, near where the ray is lowest.
            let lowest = if sine < 0.0 { (-from * sine).min(far) } else { 0.0 };
            let steps = 48;
            let walk = |span: f32, way: f32| {
                let mut depth = Vec3::ZERO;
                for n in 0..steps {
                    let (a, b) = (n as f32 / steps as f32, (n + 1) as f32 / steps as f32);
                    let (a, b) = (a * a * span, b * b * span);
                    let along = lowest + (a + b) * 0.5 * way;
                    let height = (from * from + along * along + 2.0 * from * along * sine).sqrt() - GROUND;
                    depth += spec.at(height).stops * (b - a);
                }
                depth
            };
            exp(-(walk(far - lowest, 1.0) + walk(lowest, -1.0)))
        });
        let mut air = Self { spec, through, again: Table { size: AGAIN, cells: vec![Vec3::ZERO; AGAIN.0 * AGAIN.1] } };
        air.again = Table::made(AGAIN, |height, sine| air.scattered_again(to_height(height).max(EYE), to_sine(sine)));
        air
    }

    /// What is left of a beam from beyond the air, at a height in metres, that comes from this
    /// far up (the sine of it). A sun as wide as ours goes down in a little while.
    pub fn through(&self, height: f32, sine: f32) -> Vec3 {
        let edge = {
            let part = GROUND / (GROUND + height.max(0.0));
            -(1.0 - part * part).sqrt()
        };
        let shows = ((sine - edge) / 0.0094 + 0.5).clamp(0.0, 1.0);
        if shows <= 0.0 {
            return Vec3::ZERO;
        }
        self.through.at(of_height(height), of_sine(sine.max(edge))) * (shows * shows * (3.0 - 2.0 * shows))
    }

    /// What reaches a height after it has been scattered twice or more, for a sun this far up.
    fn scattered_again(&self, height: f32, sun: f32) -> Vec3 {
        let from = GROUND + height;
        let to_sun = Vec3::new((1.0 - sun * sun).max(0.0).sqrt(), sun, 0.0);
        let (mut light, mut kept) = (Vec3::ZERO, Vec3::ZERO);
        let ways = 48;
        for way in 0..ways {
            let up = 1.0 - (way as f32 + 0.5) * 2.0 / ways as f32;
            let round = way as f32 * 2.399_963;
            let level = (1.0 - up * up).sqrt();
            let d = Vec3::new(round.cos() * level, up, round.sin() * level);
            let ground = reaches(from, up, GROUND, false);
            let far = if ground > 0.0 { ground } else { reaches(from, up, TOP, true) };
            let mut left = Vec3::ONE;
            let steps = 20;
            for n in 0..steps {
                let (a, b) = (n as f32 / steps as f32, (n + 1) as f32 / steps as f32);
                let (a, b) = (a * a * far, b * b * far);
                let p = Vec3::Y * from + d * (a + b) * 0.5;
                let away = p.length();
                let air = self.spec.at(away - GROUND);
                let scatters = air.gas + air.haze;
                let stays = exp(-air.stops * (b - a));
                let within = (Vec3::ONE - stays) / air.stops.max(Vec3::splat(1e-12));
                light += left * scatters * within * self.through(away - GROUND, p.dot(to_sun) / away) / (4.0 * PI);
                kept += left * scatters * within;
                left *= stays;
            }
            if ground > 0.0 {
                let p = (Vec3::Y * from + d * far).normalize();
                light += left * self.through(0.0, p.dot(to_sun)) * p.dot(to_sun).max(0.0) * GROUND_SENDS_BACK / PI;
            }
        }
        let (light, kept) = (light / ways as f32, kept / ways as f32);
        light / (Vec3::ONE - kept.min(Vec3::splat(0.97)))
    }

    /// The light the air sends to an eye on the ground from every way above the horizon, for a
    /// sun this way whose light above the air is 1.
    pub fn glow(&self, sun: Vec3) -> Glow {
        let level = (1.0 - sun.y * sun.y).max(0.0).sqrt();
        let from = GROUND + EYE;
        let mut cells = Vec::with_capacity(GLOW.0 * GLOW.1);
        for round in 0..GLOW.0 {
            let round = (round as f32 / (GLOW.0 - 1) as f32 * PI).cos();
            for up in 0..GLOW.1 {
                let up = up as f32 / (GLOW.1 - 1) as f32;
                let up = up * up;
                let flat = (1.0 - up * up).sqrt();
                let far = reaches(from, up, TOP, true);
                let mut cell = [Vec3::ZERO; 3];
                let mut left = Vec3::ONE;
                let steps = 40;
                for n in 0..steps {
                    let (a, b) = (n as f32 / steps as f32, (n + 1) as f32 / steps as f32);
                    let (a, b) = (a * a * far, b * b * far);
                    let along = (a + b) * 0.5;
                    let away = (from * from + along * along + 2.0 * from * along * up).sqrt();
                    // How high the sun stands there, the world being round.
                    let sine = (from * sun.y + along * (up * sun.y + flat * level * round)) / away;
                    let height = away - GROUND;
                    let air = self.spec.at(height);
                    let stays = exp(-air.stops * (b - a));
                    let within = left * (Vec3::ONE - stays) / air.stops.max(Vec3::splat(1e-12));
                    let beam = self.through(height, sine) * within;
                    cell[0] += beam * air.gas;
                    cell[1] += beam * air.haze;
                    cell[2] += self.again.at(of_height(height), of_sine(sine)) * within * (air.gas + air.haze);
                    left *= stays;
                }
                cells.push(cell);
            }
        }
        Glow { sun, way: Vec3::new(sun.x, 0.0, sun.z).normalize_or(Vec3::Z), cells }
    }
}

/// How much of what haze scatters goes each way, by the cosine of the turn: most of it on.
fn by_haze(toward: f32) -> f32 {
    let lobe = |g: f32| {
        let away = 1.0 + g * g - 2.0 * g * toward;
        (1.0 - g * g) / (4.0 * PI * away * away.sqrt())
    };
    lobe(0.78) * 0.75 + lobe(0.35) * 0.25
}

/// The light of the air for one place of the sun: what the gas scatters and what the haze does,
/// apart, since each sends it another way, and what has been scattered again.
pub struct Glow {
    sun: Vec3,
    way: Vec3,
    cells: Vec<[Vec3; 3]>,
}

impl Glow {
    /// The air's light from `d`, at or above the horizon.
    pub fn toward(&self, d: Vec3) -> Vec3 {
        let level = (d.x * d.x + d.z * d.z).sqrt();
        let round = if level > 1e-6 { ((d.x * self.way.x + d.z * self.way.z) / level).clamp(-1.0, 1.0).acos() / PI } else { 0.0 };
        let (x, y) = (round * (GLOW.0 - 1) as f32, d.y.clamp(0.0, 1.0).sqrt() * (GLOW.1 - 1) as f32);
        let (i, j) = ((x as usize).min(GLOW.0 - 2), (y as usize).min(GLOW.1 - 2));
        let (u, v) = (x - i as f32, y - j as f32);
        let cell = |i: usize, j: usize| &self.cells[i * GLOW.1 + j];
        let near = [(cell(i, j), (1.0 - u) * (1.0 - v)), (cell(i, j + 1), (1.0 - u) * v), (cell(i + 1, j), u * (1.0 - v)), (cell(i + 1, j + 1), u * v)];
        let part = |n: usize| near.iter().fold(Vec3::ZERO, |sum, (cell, weight)| sum + cell[n] * *weight);
        let toward = d.dot(self.sun).clamp(-1.0, 1.0);
        part(0) * (3.0 / (16.0 * PI) * (1.0 + toward * toward)) + part(1) * by_haze(toward) + part(2)
    }
}

#[cfg(test)]
mod tests {
    use std::f32::consts::TAU;

    use super::*;

    fn sine(degrees: f32) -> f32 {
        degrees.to_radians().sin()
    }

    /// Toward a height above the horizon, on the sun's side (0) or away from it (180).
    fn toward(height: f32, aside: f32) -> Vec3 {
        let (sin, cos) = height.to_radians().sin_cos();
        let (x, z) = aside.to_radians().sin_cos();
        Vec3::new(x * cos, sin, z * cos)
    }

    fn sky(spec: AirSpec, sun: f32) -> impl Fn(f32, f32) -> Vec3 {
        let glow = Air::new(spec).glow(toward(sun, 0.0));
        move |height, aside| glow.toward(toward(height, aside))
    }

    fn luminance(c: Vec3) -> f32 {
        c.dot(Vec3::new(0.2126, 0.7152, 0.0722))
    }

    /// What the whole sky gives level ground, for a sun that gives a surface facing it 1
    /// above the air.
    fn light_from(sky: &impl Fn(f32, f32) -> Vec3) -> f32 {
        let many = 4_000;
        (0..many).map(|n| {
            let height = (n as f32 + 0.5) / many as f32;
            luminance(sky(height.asin().to_degrees(), n as f32 * 137.508)) * height * TAU / many as f32
        }).sum()
    }

    #[test]
    fn what_comes_through_is_the_colour_the_air_has_left() {
        let air = Air::new(AirSpec::default());
        let noon = air.through(0.0, 1.0);
        assert!(noon.x > noon.y && noon.y > noon.z && noon.z > 0.65 && noon.x < 0.97, "{noon}");
        let low = air.through(0.0, sine(4.0));
        assert!(low.x > low.z * 6.0, "a low sun is red: {low}");
        assert_eq!(air.through(0.0, sine(-2.0)), Vec3::ZERO, "one that has set is gone");
        assert!(air.through(2_000.0, sine(-1.0)).x > 0.0, "but not for a cloud, which sees over the edge");
    }

    #[test]
    fn by_day_it_is_blue_overhead_and_pale_at_the_horizon() {
        let sky = sky(AirSpec::default(), 45.0);
        let (above, level) = (sky(90.0, 0.0), sky(2.0, 180.0));
        assert!(above.z > above.x * 2.5, "{above}");
        assert!(luminance(level) > luminance(above) * 1.8, "{level} {above}");
        assert!(level.z < level.x * 1.9, "{level}");
        // The ground under it gets some tenth as much from the sky as from the sun.
        let part = light_from(&sky) / (luminance(Air::new(AirSpec::default()).through(0.0, sine(45.0))) * sine(45.0));
        assert!((0.08..0.3).contains(&part), "{part}");
    }

    #[test]
    fn at_dusk_it_is_orange_where_the_sun_went_and_deep_blue_overhead() {
        let sky = sky(AirSpec::default(), -4.0);
        let (there, above, behind) = (sky(2.0, 0.0), sky(90.0, 0.0), sky(10.0, 180.0));
        assert!(there.x > there.z * 2.0, "{there}");
        assert!(above.z > above.x * 1.4 && above.z > above.y, "{above}");
        assert!(luminance(there) > luminance(behind) * 4.0, "{there} {behind}");
        // And it goes on getting darker, a great deal, till it is night.
        let light = |sun| light_from(&super::tests::sky(AirSpec::default(), sun));
        let fell = [2.0, -2.0, -6.0, -12.0].map(light);
        assert!(fell.windows(2).all(|two| two[1] < two[0] * 0.6), "{fell:?}");
        assert!(fell[3] < fell[0] * 1e-3);
    }

    #[test]
    fn haze_whitens_it_and_no_air_is_black() {
        let hazy = sky(AirSpec { haze: 0.4, ..Default::default() }, 45.0);
        let clear = sky(AirSpec { haze: 0.01, ..Default::default() }, 45.0);
        let blue = |c: Vec3| c.z / c.x;
        assert!(blue(hazy(60.0, 90.0)) < blue(clear(60.0, 90.0)) * 0.75);
        // Brightest about the sun.
        assert!(luminance(hazy(50.0, 0.0)) > luminance(hazy(50.0, 180.0)) * 3.0);
        let none = AirSpec { scatters: Vec3::ZERO, haze: 0.0, ozone: 0.0, ..Default::default() };
        assert_eq!(sky(none, 45.0)(30.0, 40.0), Vec3::ZERO);
        assert_eq!(Air::new(none).through(0.0, sine(3.0)), Vec3::ONE);
    }

    #[test]
    fn it_changes_little_where_the_sun_moves_little_and_is_always_a_light() {
        let air = Air::new(AirSpec::default());
        for tenth in -200..900 {
            let sun = |more: f32| air.glow(toward(tenth as f32 * 0.1 + more, 30.0));
            if tenth % 25 != 0 {
                continue;
            }
            let (now, next) = (sun(0.0), sun(0.1));
            for (height, aside) in [(0.0, 0.0), (1.0, 170.0), (12.0, 40.0), (89.0, 0.0), (90.0, 0.0)] {
                let (a, b) = (now.toward(toward(height, aside)), next.toward(toward(height, aside)));
                // Dusk halves in some two thirds of a degree, and nothing is quicker than that.
                // What is darker than a part in thirty thousand of the sun's is lost in the night's own light.
                assert!(a.is_finite() && a.min_element() >= 0.0, "{a}");
                assert!((luminance(a) - luminance(b)).abs() <= 0.16 * luminance(a).max(3e-5), "sun at {}: {a} {b}", tenth as f32 * 0.1);
            }
        }
    }
}
