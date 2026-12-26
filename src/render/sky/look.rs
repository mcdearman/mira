//! What a [`Sky`]'s settings come to: numbers within reason, for a painting to be made from
//! and for each frame's light.

use std::sync::Arc;

use glam::{Quat, Vec2, Vec3};

use super::{
    air::{Air, AirSpec},
    canvas::{Lamp, Scene},
    paint::{Clouds, Neighbour},
    Sky,
};
use crate::noise::{lerp, smoothstep};

/// The sun's light above our own air, so that one half way up the sky gives a surface that
/// faces it 3, as a `DirectionalLight` does: with a little to spare for haze.
const SUNLIGHT: f32 = 3.6;
/// A full moon's: far more than ours has, or nothing could be seen by it, and bluer than it
/// is, as the eye has it.
const MOONLIGHT: Vec3 = Vec3::new(0.052, 0.066, 0.09);
/// What a night sky gives with nothing up in it.
const NIGHT: Vec3 = Vec3::new(0.0007, 0.0010, 0.0018);
/// How far the moon's way across the sky is from the sun's, in radians.
const MOON_ASIDE: f32 = 0.09;

/// All of a sky but the hour.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Look {
    pub air: AirSpec,
    sunlight: Vec3,
    moonlight: Vec3,
    night: Vec3,
    clouds: Clouds,
    overcast: f32,
    veil: f32,
    /// Which way the wind blows, over the plane.
    pub wind: Vec2,
    land: Vec3,
    noon: f32,
    north: f32,
    /// How far behind the sun the moon is, in turns.
    phase: f32,
}

pub(super) fn within(value: f32, least: f32, most: f32, otherwise: f32) -> f32 {
    if value.is_nan() { otherwise } else { value.clamp(least, most) }
}

/// A way along the ground, by how far round from north it is clockwise, as a map has it.
fn bearing(north: f32, degrees: f32) -> Vec3 {
    let (sin, cos) = (north + degrees).to_radians().sin_cos();
    Vec3::new(sin, 0.0, -cos)
}

/// The cover the clouds' shapes are given, for this much of the sky to be covered by them.
/// What they are cut from is spread about as chance spreads things, which this undoes.
fn cover(part: f32, drawn: f32) -> f32 {
    if part <= 0.0 {
        return 0.0;
    }
    let part_in = part.clamp(0.004, 0.985);
    let cut = 0.064 - 0.045 * drawn - 0.122 * (part_in / (1.0 - part_in)).ln() / 1.702 - 0.07;
    // The last of the gaps close as it comes to be all cloud.
    let cut = cut - 0.36 * smoothstep(0.82, 1.0, part);
    (0.42 - cut) / 0.85
}

impl Look {
    pub fn of(sky: &Sky) -> Self {
        let color = |c: crate::render::Color, otherwise: f32| Vec3::from_array([c.r, c.g, c.b].map(|part| within(part, 0.0, 100.0, otherwise)));
        let brightness = within(sky.brightness, 0.0, 1e3, 1.0);
        let haze = within(sky.haze, 0.0, 1.0, 0.0);
        let drawn = within(sky.cloud_streaks, 0.0, 1.0, 0.0);
        let clouds = within(sky.clouds, 0.0, 1.0, 0.0);
        let wind = bearing(within(sky.north, -1e4, 1e4, 0.0), within(sky.wind_toward, -1e4, 1e4, 0.0));
        let thick = within(sky.air, 0.0, 10.0, 1.0);
        Self {
            air: AirSpec {
                scatters: color(sky.air_color, 0.5).min(Vec3::splat(2.0)) * 0.265 * thick,
                haze: if haze > 0.0 { 0.003 + 1.1 * haze * haze } else { 0.0 },
                haze_color: color(sky.haze_color, 1.0).min(Vec3::ONE),
                ozone: thick.min(1.0),
            },
            sunlight: color(sky.sunlight, 1.0) * SUNLIGHT * brightness,
            moonlight: MOONLIGHT * brightness * within(sky.moonlight, 0.0, 1e3, 1.0),
            night: NIGHT * brightness * thick.min(1.0),
            clouds: Clouds { cover: cover(clouds, drawn), size: within(sky.cloud_size, 50.0, 1e5, 1_500.0), depth: within(sky.cloud_thickness, 0.0, 1.0, 0.5), drawn, seed: sky.seed },
            overcast: smoothstep(0.7, 1.0, clouds),
            veil: within(sky.high_clouds, 0.0, 1.0, 0.0),
            wind: Vec2::new(wind.x, wind.z),
            land: color(sky.land, 0.1).min(Vec3::ONE),
            noon: within(sky.noon_height, 0.0, 90.0, 60.0).to_radians(),
            north: within(sky.north, -1e4, 1e4, 0.0),
            phase: within(sky.moon_phase, 0.0, 1.0, 0.5),
        }
    }

    /// Toward something that goes round with the sun, `turn` of a day behind it: up in the
    /// east at six, highest to the south at noon, and down in the west at eighteen.
    fn round(&self, hour: f64, turn: f32) -> Vec3 {
        let turned = ((hour / 24.0 - 0.25 - turn as f64).rem_euclid(1.0) * std::f64::consts::TAU) as f32;
        let (sin, cos) = turned.sin_cos();
        let noon = bearing(self.north, 180.0) * self.noon.cos() + Vec3::Y * self.noon.sin();
        bearing(self.north, 90.0) * cos + noon * sin
    }

    pub fn sun(&self, hour: f64) -> Vec3 {
        self.round(hour, 0.0)
    }

    pub fn moon(&self, hour: f64) -> Vec3 {
        let pole = self.pole();
        (self.round(hour, self.phase) * MOON_ASIDE.cos() + pole * MOON_ASIDE.sin()).normalize()
    }

    /// What the sky turns about: toward the north, as high as the noon sun is from overhead.
    pub fn pole(&self) -> Vec3 {
        bearing(self.north, 0.0) * self.noon.sin() + Vec3::Y * self.noon.cos()
    }

    /// How the stars have turned since midnight.
    pub fn stars_turned(&self, hour: f64) -> Quat {
        Quat::from_axis_angle(self.pole(), -((hour / 24.0).rem_euclid(1.0) * std::f64::consts::TAU) as f32)
    }

    /// How much of the moon's face is lit, 0 to 1.
    pub fn moon_lit(&self, hour: f64) -> f32 {
        (1.0 - self.sun(hour).dot(self.moon(hour))) * 0.5
    }

    /// What there is to light it: the sun's light above the air, and the moon's, which the night brings up: by day it
    /// would not be seen.
    pub fn lamps(&self, hour: f64) -> [Lamp; 2] {
        let (sun, moon) = (self.sun(hour), self.moon(hour));
        let dark = 1.0 - smoothstep(-0.2, -0.08, sun.y);
        // Dusk is drawn out: a picture has not the reach of an eye, which sees the last of it
        // for as long as the sun is within some twelve degrees of the horizon.
        let sun = if sun.y < 0.0 { sun.with_y(sun.y * 0.55).normalize() } else { sun };
        [Lamp { toward: sun, light: self.sunlight }, Lamp { toward: moon, light: self.moonlight * self.moon_lit(hour).powf(1.5) * dark }]
    }

    /// What there is to paint at an hour, with the clouds this far on their way.
    pub fn scene(&self, hour: f64, carried: f64, air: Arc<Air>) -> Scene {
        let [sun, moon] = self.lamps(hour);
        // One so far down that nothing of it is left is not worth the time.
        let lamps = [sun, moon].into_iter().filter(|lamp| lamp.light != Vec3::ZERO && lamp.toward.y > -0.2).collect();
        Scene { air, lamps, night: self.night, clouds: self.clouds, overcast: self.overcast, veil: self.veil, wind: self.wind, carried: carried as f32, land: self.land }
    }
}

/// Where a neighbour world is, for the painter.
pub(super) fn neighbour(sky: &Sky) -> Option<Neighbour> {
    let world = &sky.neighbour;
    let radius = (within(world.size, 0.0, 90.0, 0.0) * 0.5).to_radians();
    if radius <= 0.0 {
        return None;
    }
    let (sin, cos) = within(world.height, -20.0, 90.0, 30.0).to_radians().sin_cos();
    let toward = bearing(within(sky.north, -1e4, 1e4, 0.0), within(world.toward, -1e4, 1e4, 0.0)) * cos + Vec3::Y * sin;
    let vec = |c: crate::render::Color| Vec3::from_array([c.r, c.g, c.b].map(|part| within(part, 0.0, 1.0, 0.5)));
    // Its rings lean, and are opened toward whoever looks.
    let lean = Quat::from_axis_angle(toward, within(world.tilt, -1e4, 1e4, 20.0).to_radians());
    let side = toward.cross(Vec3::Y).normalize_or(Vec3::X);
    let axis = (lean * (side.cross(toward) - toward * 0.24)).normalize();
    let far = within(world.rings, 0.0, 10.0, 0.0);
    let bands = within(world.bands, 0.0, 100.0, 0.0);
    Some(Neighbour { toward, radius, pale: vec(world.color), dark: vec(world.dark), bands, rings: (far > 1.05).then_some((lerp(1.0, far, 0.23), far, axis)) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sun_comes_up_in_the_east_and_goes_down_in_the_west() {
        let look = Look::of(&Sky { noon_height: 60.0, ..Sky::default() });
        let near = |hour: f64, way: Vec3| assert!(look.sun(hour).distance(way) < 1e-4, "at {hour}: {}", look.sun(hour));
        near(6.0, Vec3::X);
        near(18.0, Vec3::NEG_X);
        near(12.0, Vec3::new(0.0, 0.866_025, 0.5));
        near(0.0, Vec3::new(0.0, -0.866_025, -0.5));
        near(24.0, look.sun(0.0));
        // North turned to the east: it comes up where south was.
        let turned = Look::of(&Sky { north: 90.0, ..Sky::default() });
        assert!(turned.sun(6.0).distance(Vec3::Z) < 1e-4, "{}", turned.sun(6.0));
    }

    #[test]
    fn a_full_moon_is_up_all_night_and_a_new_one_is_by_the_sun() {
        let full = Look::of(&Sky { moon_phase: 0.5, ..Sky::default() });
        assert!(full.moon(0.0).y > 0.7 && full.moon(12.0).y < 0.0 && full.moon_lit(0.0) > 0.99);
        let new = Look::of(&Sky { moon_phase: 0.0, ..Sky::default() });
        assert!(new.moon(14.0).dot(new.sun(14.0)) > 0.99 && new.moon_lit(14.0) < 0.01);
        // Half full, it is highest as the sun goes down.
        let half = Look::of(&Sky { moon_phase: 0.25, ..Sky::default() });
        assert!((half.moon_lit(18.0) - 0.5).abs() < 0.01 && half.moon(18.0).y > half.moon(16.0).y && half.moon(18.0).y > half.moon(20.0).y);
        // By day it gives nothing, and there is one lamp to paint by; at night, only it.
        let lamps = |hour| full.scene(hour, 0.0, Arc::new(Air::new(full.air))).lamps.len();
        assert_eq!([12.0, 18.7, 0.0].map(lamps), [1, 2, 1]);
    }

    #[test]
    fn clouds_cover_as_much_of_the_sky_as_they_are_asked_to() {
        for (asked, streaks) in [(0.2, 0.0), (0.5, 0.1), (0.8, 0.0), (0.5, 1.0), (0.0, 0.0), (1.0, 0.3)] {
            let look = Look::of(&Sky { clouds: asked, cloud_streaks: streaks, cloud_size: 100.0, ..Sky::default() });
            let many = 6_000;
            let over = (0..many).filter(|n| {
                let p = Vec2::new((n % 77) as f32 * 41.3, (n / 77) as f32 * 47.7);
                look.clouds.cover > 0.0 && look.clouds.thick(p, look.clouds.bend(p), 5) > 0.06
            }).count();
            let part = over as f32 / many as f32;
            assert!((part - asked).abs() < 0.07, "{asked} asked with {streaks}, and {part} covered");
        }
    }

    #[test]
    fn settings_that_make_no_sense_still_make_a_sky() {
        let nan = f32::NAN;
        let sky = Sky { hour: nan, noon_height: nan, north: nan, brightness: nan, air: nan, haze: nan, clouds: nan, cloud_size: 0.0, cloud_thickness: nan, wind_toward: f32::INFINITY, moon_phase: nan, air_color: crate::render::Color::rgb(nan, -1.0, 1e9), ..Sky::default() };
        let look = Look::of(&sky);
        assert_eq!(look, look, "nothing in it is not a number");
        let canvas = super::super::canvas::Canvas::new(look.scene(9.0, 0.0, Arc::new(Air::new(look.air))));
        assert!(canvas.toward(Vec3::new(0.3, 0.5, 0.2).normalize()).is_finite());
    }

    #[test]
    fn any_number_gives_clouds() {
        let look = Look::of(&Sky { seed: u32::MAX, ..Sky::default() });
        let canvas = super::super::canvas::Canvas::new(look.scene(9.0, 0.0, Arc::new(Air::new(look.air))));
        assert!(canvas.toward(Vec3::new(0.3, 0.5, 0.2).normalize()).is_finite());
    }
}
