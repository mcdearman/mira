//! The picture of a [`Sky`](super::Sky): its air, worked out, and the clouds in it, lit by
//! whatever is up: the sun, the moon, or for a while at dusk both. The sun and the moon
//! themselves, the stars and a neighbour world are not in it. Each pixel says how much of them
//! shows there, and the card draws them, sharp and where they are at that moment.
//!
//! The clouds are the shapes [`SkySpec`](super::SkySpec) paints; their light is another,
//! which holds for a sun below the horizon and for a sky with no gap in it.

use std::{f32::consts::PI, sync::Arc};

use glam::{Vec2, Vec3, Vec4};

use super::{
    air::{Air, Glow},
    paint::Clouds,
};
use crate::noise::{fractal2, lerp, smoothstep};

/// How high the clouds are thought to be, and the thin ones over them, in metres.
pub(super) const HIGH: f32 = 1_400.0;
const VEIL_HIGH: f32 = 9_000.0;
/// How much of the way down the world has curved for them at the horizon.
const BENDS: f32 = 0.045;
const VEIL_BENDS: f32 = 0.12;

/// How much brighter the air is painted than it works out to be. A photograph of a sky has it
/// so, between its film and whoever took it, and a scene's shadows are the better for the light.
const PAINTED_UP: f32 = 1.6;

/// What lights the sky: which way it is, and its light above the air.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Lamp {
    pub toward: Vec3,
    pub light: Vec3,
}

/// All there is to a picture.
#[derive(Clone)]
pub(super) struct Scene {
    pub air: Arc<Air>,
    pub lamps: Vec<Lamp>,
    /// What the night gives by itself, with nothing up.
    pub night: Vec3,
    pub clouds: Clouds,
    /// How near it is to having no gap in it, 0 to 1. Then the sun is on none of the air
    /// below the clouds, and what is far off is as grey as they are.
    pub overcast: f32,
    /// The thin high layer, 0 to 1.
    pub veil: f32,
    /// Which way the wind blows, over the plane, and how far it has carried the clouds, in
    /// metres.
    pub wind: Vec2,
    pub carried: f32,
    /// The land far off, below the horizon.
    pub land: Vec3,
}

/// A lamp, with what of its light is the same all over the sky.
struct Lit {
    lamp: Lamp,
    glow: Glow,
    ground: Vec3,
    on_clouds: Vec3,
    on_veil: Vec3,
    above: Vec3,
    around: Vec3,
}

pub(super) struct Canvas {
    scene: Scene,
    lit: Vec<Lit>,
    /// The light of the air at the horizon under a sky all cloud.
    grey: Vec3,
}

/// Where a way up meets the clouds' layer, in metres from overhead.
fn over(d: Vec3) -> Vec2 {
    Vec2::new(d.x, d.z) / (d.y + BENDS) * HIGH
}

/// The way in a picture where what is seen toward `d` was, before the clouds had gone this
/// far (in metres). The card does the same sum (`carried` in `pbr.wgsl`).
#[cfg(test)]
pub(super) fn before(d: Vec3, gone: Vec2) -> Vec3 {
    let q = Vec2::new(d.x, d.z) / (d.y.max(0.0) + BENDS) - gone / HIGH;
    let far = q.length_squared();
    let up = ((1.0 + far - far * BENDS * BENDS).max(0.0).sqrt() - far * BENDS) / (1.0 + far);
    Vec3::new(q.x * (up + BENDS), up, q.y * (up + BENDS))
}

impl Lit {
    /// What clouds this thick send down of its light and of the sky's about them, toward an eye
    /// that looks this far up: what has been turned about in them till it comes out below, the
    /// same from every side. It is all the light there is under a sky with no gap in it.
    fn below(&self, thick: f32, depth: f32, up: f32) -> Vec3 {
        let through = (1.0 + 2.0 * up) / 2.4 / (1.0 + thick * (0.5 + 4.5 * depth));
        self.on_clouds * (self.lamp.toward.y.max(0.04) / PI * through) + self.around * lerp(1.0, 0.1, thick * (0.4 + 0.6 * depth))
    }
}

impl Canvas {
    pub fn new(scene: Scene) -> Self {
        let lit = scene.lamps.iter().filter(|lamp| lamp.light != Vec3::ZERO).map(|&lamp| {
            let glow = scene.air.glow(lamp.toward);
            let comes = |height: f32| lamp.light * scene.air.through(height, lamp.toward.y);
            let away = Vec3::new(-lamp.toward.x, 0.35, -lamp.toward.z).normalize();
            let above = lamp.light * glow.toward(Vec3::Y) * PAINTED_UP;
            Lit {
                ground: comes(0.0),
                on_clouds: comes(HIGH),
                on_veil: comes(VEIL_HIGH),
                around: above * 1.1 + lamp.light * glow.toward(away) * PAINTED_UP * 0.6,
                above,
                lamp,
                glow,
            }
        }).collect();
        let mut canvas = Self { scene, lit, grey: Vec3::ZERO };
        canvas.grey = canvas.lit.iter().fold(canvas.scene.night * 0.8, |sum, lit| sum + lit.below(1.0, canvas.scene.clouds.depth, 0.35));
        canvas
    }

    /// The night's own light: a little more of it low down, where there is more air to glow.
    fn night(&self, up: f32) -> Vec3 {
        self.scene.night * (1.0 + (1.0 - up.clamp(0.0, 1.0)).powi(4))
    }

    /// The air's light, and under cloud its greyness, more of it the further it is seen through.
    fn glow(&self, d: Vec3) -> Vec3 {
        let air = self.lit.iter().fold(self.night(d.y), |sum, lit| sum + lit.lamp.light * lit.glow.toward(d) * PAINTED_UP);
        air.lerp(self.grey, self.scene.overcast)
    }

    /// The light from a way, and how much of what is beyond the sky shows there.
    pub fn toward(&self, d: Vec3) -> Vec4 {
        if d.y < -0.02 {
            // Far land in the haze: only what is mirrored and what lights from below see it.
            let level = Vec3::new(d.x, 0.0, d.z).normalize_or(Vec3::X);
            let falls = self.lit.iter().fold(self.scene.night * PI, |sum, lit| sum + lit.ground * lit.lamp.toward.y.max(0.0) + lit.above * 2.6);
            return self.glow(level).lerp(self.scene.land * falls / PI, smoothstep(0.0, 0.35, -d.y)).extend(0.0);
        }
        let d = Vec3::new(d.x, d.y.max(0.0), d.z).normalize();
        let air = self.glow(d);
        let (mut light, mut clear) = (air, 1.0);
        let along = |p: Vec2| Vec2::new(p.dot(self.scene.wind), p.dot(self.scene.wind.perp()));

        let veil = self.scene.veil;
        if veil > 0.0 {
            // The wind is stronger there, by so much that both layers cross the sky together.
            let p = along(Vec2::new(d.x, d.z) / (d.y + VEIL_BENDS) * VEIL_HIGH) - Vec2::X * self.scene.carried * (VEIL_HIGH / HIGH) * (1.0 + BENDS) / (1.0 + VEIL_BENDS);
            let streak = fractal2(Vec2::new(p.x / 5_200.0, p.y / 1_500.0) + fractal2(p / 7_000.0, 0, 3, 0.5, 151) * 0.9, 0, 6, 0.58, 152);
            let thick = smoothstep(-0.05, 0.6, streak + (veil - 0.5) * 0.7) * veil * 0.6 * smoothstep(0.0, 0.12, d.y);
            let lit = self.lit.iter().fold(self.scene.night, |sum, lit| {
                let toward = d.dot(lit.lamp.toward).max(0.0);
                sum + lit.on_veil * (0.16 + 0.5 * toward.powi(8)) + lit.above * 0.7
            });
            light = light.lerp(lit, thick);
            clear *= 1.0 - thick * 0.6;
        }

        let c = &self.scene.clouds;
        if c.cover > 0.0 {
            // A layer that bends down with the world, so it thins out to the horizon.
            let p = along(over(d)) - Vec2::X * self.scene.carried;
            let bend = c.bend(p);
            let thick = c.thick(p, bend, 7);
            if thick > 0.003 {
                let powder = 1.0 - (-thick * 3.0f32).exp();
                let lit = self.lit.iter().fold(self.scene.night * 0.8, |sum, lit| {
                    let sun = lit.lamp.toward;
                    // How much cloud stands between here and the light.
                    let way = along(Vec2::new(sun.x, sun.z)) / (sun.y.max(0.0) + 0.25);
                    let shade = [(0.10, 1.0), (0.22, 0.8), (0.42, 0.6)].iter().map(|(step, weight)| c.thick(p + way * c.size * *step, bend, 3) * weight).sum::<f32>();
                    let toward = d.dot(sun).clamp(-1.0, 1.0);
                    let g = 0.72f32;
                    let away = 1.0 + g * g - 2.0 * g * toward;
                    let forward = (1.0 - g * g) / (away * away.sqrt()) * 0.045;
                    let straight = (-(shade * 1.5 + thick * 0.8) * (0.7 + c.depth)).exp() * (0.34 + forward * 2.2) * (0.6 + 0.4 * powder);
                    sum + lit.on_clouds * straight + lit.below(thick, c.depth, d.y)
                });
                let hide = 1.0 - (-thick * (2.2 + 5.0 * c.depth)).exp();
                // Far clouds are seen through as much air as the sky at the horizon.
                let near = smoothstep(0.0, 0.2, d.y);
                let hide = hide * lerp(0.12 * smoothstep(0.0, 0.05, d.y), 1.0, near);
                light = light.lerp(lit.lerp(air, (1.0 - near) * 0.6), hide);
                clear *= 1.0 - hide;
            }
        }
        light.extend(clear)
    }

    /// How much of the light of something this way comes through the clouds before it.
    pub fn open(&self, toward: Vec3) -> f32 {
        let side = toward.any_orthonormal_vector();
        (0..16).map(|i| {
            let turn = Vec2::from_angle(i as f32 * 2.4) * (i as f32 / 16.0).sqrt() * 0.02;
            self.toward((toward + side * turn.x + toward.cross(side) * turn.y).with_y(toward.y.max(0.0)).normalize()).w / 16.0
        }).sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::sky::air::AirSpec;

    fn luminance(c: Vec3) -> f32 {
        c.dot(Vec3::new(0.2126, 0.7152, 0.0722))
    }

    fn scene(sun: f32, cover: f32) -> Scene {
        let (sin, cos) = sun.to_radians().sin_cos();
        Scene {
            air: Arc::new(Air::new(AirSpec::default())),
            lamps: vec![Lamp { toward: Vec3::new(0.0, sin, cos), light: Vec3::splat(4.0) }],
            night: Vec3::ZERO,
            clouds: Clouds { cover, size: 1_700.0, depth: 0.6, drawn: 0.2, seed: 12 },
            overcast: 0.0,
            veil: 0.0,
            wind: Vec2::X,
            carried: 0.0,
            land: Vec3::splat(0.15),
        }
    }

    /// Ways all over the upper part of the sky, evenly.
    fn ways() -> impl Iterator<Item = Vec3> {
        (0..600).map(|n| {
            let up = 0.25 + 0.75 * (n as f32 + 0.5) / 600.0;
            let (sin, cos) = (n as f32 * 2.399_963).sin_cos();
            let level = (1.0 - up * up).sqrt();
            Vec3::new(cos * level, up, sin * level)
        })
    }

    #[test]
    fn a_sky_all_cloud_is_grey_and_hides_the_sun() {
        let sky = Canvas::new(Scene { overcast: 1.0, ..scene(45.0, 2.0) });
        let clear = Canvas::new(scene(45.0, 0.0));
        assert!(sky.open(sky.scene.lamps[0].toward) < 0.05 && clear.open(sky.scene.lamps[0].toward) == 1.0);
        let mean = |sky: &Canvas| ways().fold(Vec3::ZERO, |sum, d| sum + sky.toward(d).truncate() / 600.0);
        let (grey, blue) = (mean(&sky), mean(&clear));
        assert!(grey.z < grey.x * 1.35 && blue.z > blue.x * 1.8, "{grey} {blue}");
        assert!((0.12..0.6).contains(&luminance(grey)), "as bright as a grey day: {grey}");
    }

    #[test]
    fn clouds_are_lit_from_below_once_the_sun_has_set() {
        let sky = Canvas::new(scene(-0.8, 0.55));
        assert_eq!(sky.lit[0].ground, Vec3::ZERO);
        let clear = Canvas::new(scene(-0.8, 0.0));
        let redder = ways().filter(|d| { let c = sky.toward(*d); c.w < 0.4 && c.x / c.z > 1.5 * clear.toward(*d).x / clear.toward(*d).z }).count();
        assert!(redder > 60, "{redder} of 600");
    }

    #[test]
    fn what_the_wind_has_carried_off_is_found_where_it_was() {
        let was = Canvas::new(scene(45.0, 0.6));
        let now = Canvas::new(Scene { carried: 180.0, ..scene(45.0, 0.6) });
        for d in ways() {
            let from = before(d, Vec2::X * 180.0);
            assert!((from.length() - 1.0).abs() < 1e-3, "{from}");
            assert!((now.toward(d).w - was.toward(from).w).abs() < 0.04, "{d}");
        }
        let level = before(Vec3::new(1.0, 0.0, 0.0), Vec2::new(-300.0, 0.0));
        assert!(level.is_finite() && level.y >= -0.02, "{level}");
    }

    #[test]
    fn two_lamps_light_it_as_both_would() {
        let sun = scene(-3.0, 0.4);
        let moon = Lamp { toward: Vec3::new(0.3, 0.8, -0.5).normalize(), light: Vec3::splat(0.05) };
        let of = |lamps: Vec<Lamp>| Canvas::new(Scene { lamps, ..sun.clone() });
        let (one, other, both) = (of(sun.lamps.clone()), of(vec![moon]), of(vec![sun.lamps[0], moon]));
        for d in ways().step_by(20) {
            let sum = one.toward(d).truncate() + other.toward(d).truncate();
            assert!(both.toward(d).truncate().distance(sum) < 1e-4 * (1.0 + sum.length()), "{d}");
        }
    }
}
