//! What each frame has of the sky: the light in the scene, how far the eye is used to the
//! dark, the haze, and what the shaders draw the sky from.

use std::time::Instant;

use glam::{Vec2, Vec3, Vec4};

use super::{
    super::{
        environment::{uv_to_direction, GpuEnvironment},
        gpu::Gpu,
        Fog,
    },
    canvas::{Lamp, HIGH},
    look::{self, within, Look},
    paint::{Neighbour, SkySpec},
    pictures::{self, Moment, Pace, Reel, Sheet, FULL, LEVELS},
    Sky,
};
use crate::{ecs::Pool, noise::smoothstep, tasks::Mailbox};

/// The light on level ground below which the eye begins to open to it, and how far it goes.
const DIM: f32 = 1.0;
const OPENS: f32 = 0.72;
const MOST: f32 = 14.0;
/// How bright the moon's face is by day, and what is left of that, and of a neighbour world,
/// as the eye opens at night: a part of what it opens by.
const MOON: f32 = 0.16;
const NEIGHBOUR: f32 = 0.55;

/// Must match `Heavens` in `pbr.wgsl`, which says what each is.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct Heavens {
    pictures: [f32; 4],
    sizes: [f32; 4],
    carried: [f32; 4],
    sun: [f32; 4],
    sun_light: [f32; 4],
    moon: [f32; 4],
    air: [f32; 4],
    pole: [f32; 4],
    turned: [f32; 4],
}

/// The sky as one frame has it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Lighting {
    /// Toward what lights the scene, the sun or the moon, and its light there.
    pub toward: Vec3,
    pub light: Vec3,
    pub sh: [Vec3; 9],
    /// What the picture's own exposure is to be multiplied by.
    pub exposure: f32,
    /// The haze there is where the scene has none of its own.
    pub haze: Fog,
    pub heavens: Heavens,
}

/// A neighbour world's own picture, by itself on a layer of the sky's.
#[derive(Default)]
struct Portrait {
    /// What it was painted as, and under which sun.
    of: Option<(Neighbour, Vec3, Vec3)>,
    /// Whether one is being painted, and those that are done.
    at_work: bool,
    done: Mailbox<Sheet>,
    putting: Option<Sheet>,
    there: bool,
}

/// The pictures of the scene's sky, and what is made of them each frame. A resource, empty in
/// a scene with no sky.
#[derive(Default)]
pub(crate) struct SkyShow {
    reel: Reel,
    done: Mailbox<pictures::Picture>,
    portrait: Portrait,
    pub now: Option<Lighting>,
    /// When the last frame was, and how fast the game's time goes by the clock.
    last: Option<Instant>,
    speed: f64,
    /// How far the wind has carried the clouds, in metres: where they were painted goes by it,
    /// so it lasts as long as the pictures do, whichever entity the sky is on.
    carried: f64,
    /// Paints where there is no card to show it: for tests.
    #[cfg(test)]
    pub anyhow: bool,
}

impl SkyShow {
    /// Whether there is anything to clear away.
    pub fn is_empty(&self) -> bool {
        self.last.is_none()
    }

    /// Goes on by a frame, in which the game's own time went on by so many seconds, to this hour.
    pub(super) fn go_on(&mut self, sky: &Sky, hour: f64, seconds: f64, card: Option<&wgpu::Device>) {
        #[cfg(test)]
        let anyhow = self.anyhow;
        #[cfg(not(test))]
        let anyhow = false;
        if card.is_none() && !anyhow {
            return;
        }
        let clock = Instant::now();
        let passed = self.last.replace(clock).map_or(0.0, |last| (clock - last).as_secs_f64());
        let on = self.on_by(passed, seconds);
        let day = f64::from(sky.day_minutes) * 60.0;
        let hours = if day > 0.0 && day.is_finite() { 24.0 / day.max(1.0) } else { 0.0 };
        // With no clouds there is nothing for it to carry: the air stays where it is.
        let wind = if sky.wind.is_finite() && (sky.clouds > 0.0 || sky.high_clouds > 0.0) { f64::from(sky.wind.clamp(-1e3, 1e3)) } else { 0.0 };
        self.carried += wind * seconds;
        let now = Moment { hour, carried: self.carried };
        let pace = Pace { hours: hours * self.speed, metres: wind * self.speed };

        let look = Look::of(sky);
        while let Ok(picture) = self.done.try_recv() {
            self.reel.take(picture);
        }
        if let Some((order, stop)) = self.reel.step(on, &look, now, pace) {
            pictures::paint(order, stop, card.cloned(), self.done.sender.clone());
        }
        self.portray(sky, &look, now, card);
        self.now = self.lighting(sky, &look, now);
    }

    /// How far a frame takes what is shown on, in seconds of the clock, and with it how fast the
    /// game's time goes by the clock: the clock went on by `passed`, and the game by `seconds`.
    fn on_by(&mut self, passed: f64, seconds: f64) -> f64 {
        self.speed = match (seconds > 0.0, self.speed > 0.0) {
            (false, _) => 0.0,
            (true, false) => 1.0,
            (true, true) => self.speed + (seconds / passed.max(1e-4) - self.speed).clamp(-10.0, 10.0) * 0.05,
        };
        // As far as the game went at that pace, so that however long its frames take, what is
        // shown is of the time it is. One frame that was held up doesn't hurry it on.
        if self.speed > 0.0 { seconds / self.speed } else { passed.min(0.1) }
    }

    /// Whether there is a sky with nothing to be seen of it yet.
    pub fn is_awaited(&self) -> bool {
        !self.is_empty() && self.now.is_none()
    }

    /// Keeps the neighbour's picture as its settings and the sun have it.
    fn portray(&mut self, sky: &Sky, look: &Look, now: Moment, card: Option<&wgpu::Device>) {
        let portrait = &mut self.portrait;
        if let Ok(done) = portrait.done.try_recv() {
            portrait.at_work = false;
            portrait.putting = Some(done);
        }
        let Some(neighbour) = look::neighbour(sky) else {
            (portrait.of, portrait.there, portrait.putting) = (None, false, None);
            return;
        };
        let [sun, _] = look.lamps(now.hour);
        let sun = Lamp { toward: look.sun(now.hour), ..sun };
        // Two degrees more of the sun's way changes nothing that is seen.
        let same = portrait.of.is_some_and(|(was, light, toward)| was == neighbour && light == sun.light && toward.dot(sun.toward) > 0.9994);
        if same || portrait.at_work {
            return;
        }
        portrait.of = Some((neighbour, sun.light, sun.toward));
        portrait.at_work = true;
        let (card, sender) = (card.cloned(), portrait.done.sender.clone());
        Pool::global().spawn(move || {
            let _ = sender.send(portrait_of(neighbour, sun.toward, sun.light, card.as_ref()));
        });
    }

    fn lighting(&self, sky: &Sky, look: &Look, now: Moment) -> Option<Lighting> {
        let shown = self.reel.shown()?;
        let ([sun, moon], sun_is) = (look.lamps(now.hour), look.sun(now.hour));
        let [sun_left, moon_left] = shown.left([sun.toward.y, moon.toward.y]);
        let lights = [(sun.toward, sun.light * sun_left), (moon.toward, moon.light * moon_left)];
        let brighter = usize::from(lights[1].1.max_element() > lights[0].1.max_element());
        let (toward, light) = lights[brighter];
        // One on the horizon lights nothing from below, and its shadows end somewhere.
        let lights_from = toward.with_y(toward.y.max(0.03)).normalize();
        let sh = shown.sh();

        let bright = |c: Vec3| c.dot(Vec3::new(0.2126, 0.7152, 0.0722)).max(0.0);
        let falls = bright(light) * lights_from.y + bright(sh[0] * 0.282_095 + sh[1] * 0.488_603) * std::f32::consts::PI;
        let brightness = within(sky.brightness, 1e-3, 1e3, 1.0);
        let dim = DIM * brightness;
        let opened = (1.0 + (dim / falls.max(1e-6)).powi(2)).powf(OPENS * 0.5).min(MOST);
        let exposure = opened.powf(within(sky.night_sight, 0.0, 2.0, 1.0));

        let air = look.air;
        // Haze that thins to a third in twelve hundred metres, and air that hardly does.
        let near = air.haze / 1_200.0 + air.scatters.y / 8_000.0;
        let four = |v: Vec3, w: f32| v.extend(w).to_array();
        let gone = |picture: &pictures::Picture| look.wind * ((now.carried - picture.moment.carried) as f32 / HIGH);
        let (from, to): (Vec2, Vec2) = (gone(shown.from), gone(shown.to));
        let size = |size: f32, looks: f32| within(size, 0.0, 200.0, 1.0) * looks;
        // The stars go out as the air about them gets light; without air they never do.
        let lit = smoothstep(-0.24, -0.09, sun_is.y) * ((air.scatters.y + air.haze) * 12.0).min(1.0);
        let stars = within(sky.stars, 0.0, 100.0, 1.0) * (1.0 - lit);
        // What shines by the sun is as bright by night: the eye opens to all else.
        let shines = exposure.powf(-0.55) * brightness;
        let heavens = Heavens {
            pictures: [shown.layers[0] as f32, shown.layers[1] as f32, shown.part, 1.0],
            sizes: [shown.from.floor() as f32, shown.to.floor() as f32, if self.portrait.there || self.portrait.putting.is_some() { 2.0 } else { -1.0 }, size(sky.sun_size, 0.0047).max(1e-4)],
            carried: Vec4::new(from.x, from.y, to.x, to.y).to_array(),
            sun: four(sun_is, stars),
            sun_light: four(sun.light * shown.to.air.through(0.0, sun_is.y.max(-0.002)), size(sky.moon_size, 0.0045)),
            moon: four(moon.toward, MOON * shines),
            air: four(air.scatters + Vec3::splat(air.haze), NEIGHBOUR * shines),
            pole: four(look.pole(), 0.0),
            turned: Vec4::from(look.stars_turned(now.hour)).to_array(),
        };
        Some(Lighting { toward: lights_from, light, sh, exposure, haze: Fog { density: near, height_falloff: 1.0 / 2_500.0, base_height: 0.0, start: 0.0 }, heavens })
    }
}

/// Paints a neighbour world by itself, lit by this sun: its light, and how much of what is
/// beyond it shows.
fn portrait_of(neighbour: Neighbour, sun: Vec3, sunlight: Vec3, card: Option<&wgpu::Device>) -> Sheet {
    let spec = SkySpec { sun, sunlight, sun_radius: 0.0, air: Vec3::ZERO, dust: 0.0, dust_color: Vec3::ONE, clouds: None, veil: 0.0, stars: 0.0, neighbour: Some(neighbour), land: Vec3::ZERO };
    let (wide, high) = (FULL as usize, FULL as usize / 2);
    let texel = std::f32::consts::TAU / wide as f32;
    // How far from its middle anything of it is: its rings, or its edge and a little over.
    let far = (neighbour.radius.sin() * neighbour.rings.map_or(1.0, |rings| rings.1) * 1.1 + 0.02).atan().cos();
    let pixels = (0..wide * high).map(|n| {
        let at = |across: f32, down: f32| uv_to_direction(Vec2::new((n % wide) as f32 + across, (n / wide) as f32 + down) / Vec2::new(wide as f32, high as f32));
        if at(0.5, 0.5).dot(neighbour.toward) < far {
            return Vec4::W;
        }
        // Its edge and its rings are finer than a pixel.
        [(0.25, 0.25), (0.75, 0.25), (0.25, 0.75), (0.75, 0.75)].into_iter().fold(Vec4::ZERO, |sum, (across, down)| {
            let (light, hides) = spec.neighbour(at(across, down), texel);
            sum + light.extend(1.0 - hides) * 0.25
        })
    }).collect();
    Sheet::new(pixels, wide, card, |_, _| {})
}

/// The card's side of it: a texture with a layer for each of the two pictures, and one for a
/// neighbour world where there is one.
pub(crate) struct Painted {
    texture: wgpu::Texture,
    pub shown: GpuEnvironment,
}

impl Painted {
    fn new(gpu: &Gpu, layers: u32) -> Self {
        let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("painted sky"),
            size: wgpu::Extent3d { width: FULL, height: FULL / 2, depth_or_array_layers: layers },
            mip_level_count: LEVELS,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba16Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor { dimension: Some(wgpu::TextureViewDimension::D2Array), ..Default::default() });
        Self { texture, shown: GpuEnvironment { view, mip_count: LEVELS, generation: 0 } }
    }

    /// Puts on the card what a frame is to show, if the scene has a sky, and lets go of what is
    /// there if it has none. Answers whether there is another texture to bind.
    pub fn keep_up(painted: &mut Option<Self>, gpu: &Gpu, show: &mut SkyShow) -> bool {
        if show.now.is_none() {
            return painted.take().is_some();
        }
        let layers = if show.portrait.of.is_some() { 3 } else { 2 };
        let had = painted.take_if(|painted| painted.texture.depth_or_array_layers() != layers);
        let fresh = painted.is_none();
        let there = painted.get_or_insert_with(|| Self::new(gpu, layers));
        if !fresh && show.reel.on_the_card() && show.portrait.putting.is_none() {
            return false;
        }
        let mut encoder = gpu.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("sky pictures") });
        if let Some(had) = had {
            for level in 0..LEVELS {
                let of = |texture| wgpu::TexelCopyTextureInfo { texture, mip_level: level, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All };
                encoder.copy_texture_to_texture(of(&had.texture), of(&there.texture), wgpu::Extent3d { width: FULL >> level, height: (FULL / 2) >> level, depth_or_array_layers: 2 });
            }
        }
        show.reel.put(&mut encoder, &there.texture);
        if let Some(sheet) = show.portrait.putting.take() {
            sheet.put(&mut encoder, &there.texture, 2);
            show.portrait.there = true;
        }
        gpu.queue.submit([encoder.finish()]);
        fresh
    }
}

#[cfg(test)]
mod tests {
    use super::{super::tests::{app, until}, *};

    #[test]
    fn a_sky_put_back_as_it_was_has_its_clouds_where_they_were() {
        // As a scene does that is loaded again, or stepped back to: one goes and one like it
        // comes, between two frames, and what is shown goes on with the same pictures.
        let mut app = app();
        let windy = Sky { wind: 900.0, ..Sky::default() };
        let sky = app.world.spawn(windy.clone());
        for _ in 0..100 {
            app.update();
        }
        let before = app.world.resource::<SkyShow>().carried;
        app.world.despawn(sky);
        app.world.spawn(windy);
        app.update();
        let on = app.world.resource::<SkyShow>().carried - before;
        assert!((on - 45.0).abs() < 1e-6, "a frame's wind further on, not {on} metres");
    }

    #[test]
    fn the_wind_carries_nothing_off_where_there_is_no_cloud() {
        let mut app = app();
        app.world.spawn(Sky { wind: 900.0, clouds: 0.0, high_clouds: 0.0, ..Sky::default() });
        until(&mut app, |_| true);
        for _ in 0..100 {
            app.update();
        }
        assert_eq!(app.world.resource::<SkyShow>().now.unwrap().heavens.carried, [0.0; 4], "the air stays where it is");
    }

    #[test]
    fn what_is_shown_keeps_up_with_the_game_however_long_a_frame_takes() {
        // A film drawn a frame at a time, two seconds each, for a twenty-fourth of one.
        let mut show = SkyShow::default();
        for _ in 0..300 {
            let on = show.on_by(2.0, 1.0 / 24.0);
            assert!((on * show.speed - 1.0 / 24.0).abs() < 1e-6, "{on} at {}", show.speed);
        }
        // But one frame that was held up, which the game cuts short, doesn't hurry it on.
        let mut show = SkyShow::default();
        (0..10).for_each(|_| _ = show.on_by(1.0 / 60.0, 1.0 / 60.0));
        assert!(show.on_by(3.0, 0.25) < 0.3);
        // Nor does one while the game stands still.
        assert!(show.on_by(3.0, 0.0) <= 0.1);
    }

    #[test]
    fn a_sky_is_awaited_until_there_is_something_of_it() {
        let mut app = app();
        app.update();
        assert!(!app.world.resource::<SkyShow>().is_awaited(), "there is none");
        let sky = app.world.spawn(Sky::default());
        app.update();
        assert!(app.world.resource::<SkyShow>().is_awaited());
        until(&mut app, |_| true);
        assert!(!app.world.resource::<SkyShow>().is_awaited());
        app.world.despawn(sky);
        app.update();
        assert!(!app.world.resource::<SkyShow>().is_awaited());
    }

    #[test]
    fn settings_out_of_all_reason_still_give_a_light() {
        for (hour, day_minutes) in [(-1.0, -5.0), (f32::NAN, 0.0), (f32::INFINITY, f32::NAN), (1e30, f32::INFINITY), (24.0, 1e-30), (5.0, 1e30)] {
            let mut app = app();
            let sky = app.world.spawn(Sky { hour, day_minutes, wind: f32::NAN, clouds: -3.0, ..Sky::default() });
            until(&mut app, |_| true);
            for _ in 0..40 {
                app.update();
                let now = app.world.resource::<SkyShow>().now.expect("it stays");
                let heavens: &[f32] = bytemuck::cast_slice(bytemuck::bytes_of(&now.heavens));
                assert!(now.light.is_finite() && now.toward.is_finite() && now.exposure.is_finite() && now.sh.iter().all(|c| c.is_finite()) && heavens.iter().all(|part| part.is_finite()), "{hour} {day_minutes}: {now:?}");
            }
            let state = app.world.get::<super::super::SkyState>(sky).unwrap();
            assert!(state.sun.is_normalized() && state.moon.is_normalized() && state.daylight.is_finite(), "{hour} {day_minutes}: {state:?}");
        }
    }
}
