//! What the traveller does to the water, and it to them: ripples from each leg and hand, spray,
//! the pack's jets on it, drips, and a coat that is wet up to where it was and dries again.

use mira::{
    audio::{Audio, Playback, Sound},
    glam::{Mat4, Vec2, Vec3, Vec4},
    prelude::*,
    render::{Particle, Particles, Ripples, SurfaceValues},
};

use crate::{
    country::Here,
    motion::{joints, Footfall, Traveller, ARM, CHEST, HIPS, LEG},
    noise::{lerp, mix, smoothstep, unit},
    sound::Sounds,
};

/// How many heights of the body are wet or dry by themselves, and how far apart they are.
const BANDS: usize = 8;
const APART: f32 = 0.235;
/// How long it takes to be nearly dry, in seconds.
const DRIES: f32 = 34.0;
/// What of them can be in the water at a time: legs, arms and trunk.
const PARTS: usize = 5;

#[derive(Default)]
pub struct Wading {
    /// Where each part last met the water.
    last: [Option<Vec3>; PARTS],
    /// How high each sole was.
    soles: [Option<f32>; 2],
    /// How wet the coat is at each height, from the soles up.
    wet: [f32; BANDS],
    drips: f32,
    /// Which stroke was last heard.
    stroked: i32,
    count: u32,
}

/// Where a line from one joint to another goes through a level, if it does.
fn through(a: Vec3, b: Vec3, level: f32) -> Option<Vec3> {
    let (da, db) = (a.y - level, b.y - level);
    ((da > 0.0) != (db > 0.0)).then(|| a.lerp(b, da / (da - db)))
}

fn heard(world: &World, sound: &Sound, volume: f32, pitch: f32) {
    world.resource::<Audio>().play_with(sound, Playback { volume, pitch, ..Default::default() });
}

impl Wading {
    /// The scene has been moved.
    pub fn shift(&mut self, by: Mat4) {
        self.last.iter_mut().flatten().for_each(|p| *p = by.transform_point3(*p));
    }

    /// How wet they are at their wettest.
    #[cfg(test)]
    pub fn soaked(&self) -> f32 {
        self.wet.iter().fold(0.0, |a, b| a.max(*b))
    }

    /// Every frame, once it is known how they stand.
    #[allow(clippy::too_many_arguments)]
    pub fn touch(&mut self, world: &mut World, who: &mut Traveller, pose: &[Mat4], here: &Here, sounds: &Sounds, outside: bool, dt: f32) {
        self.count = self.count.wrapping_add(1);
        let p = Vec2::new(who.at.x, who.at.z);
        let ground = here.height(p);
        let water = here.water(p).filter(|water| outside && *water > ground + 0.01);
        let struck = who.struck.take();
        self.dry(world, who, water, struck, dt);
        let Some(water) = water else {
            (self.last, self.soles) = ([None; PARTS], [None; 2]);
            return;
        };
        let j = joints();
        let joint = |b: usize| who.on(pose, b, j[b]);
        // The jets' and the wind's ripples are about whoever is in the middle of them.
        world.resource_mut::<Ripples>().about = Some(who.at.with_y(water));
        if let Some(speed) = struck {
            let ripples = world.resource_mut::<Ripples>();
            let deep = water - ground;
            let much = speed * smoothstep(0.02, 0.5, deep).max(0.25);
            ripples.splash(Vec3::new(who.at.x, water, who.at.z), lerp(0.16, 0.36, smoothstep(0.2, 1.2, deep)), much);
            let loud = smoothstep(0.5, 7.0, speed) * lerp(0.35, 1.0, smoothstep(0.1, 1.0, deep));
            heard(world, &sounds.splash, 0.25 + 0.7 * loud, 1.25 - 0.35 * loud);
        }

        // Each part where it goes through the surface, how wide it is there, and how deep it goes.
        let mut parts: [Option<(Vec3, f32, f32)>; PARTS] = [None; PARTS];
        // And how fast the end of it goes down.
        let mut downs = [0.0f32; PARTS];
        for k in 0..2 {
            let [hip, knee, ankle] = [0, 1, 2].map(|i| joint(LEG[k] + i));
            let sole = ankle - Vec3::Y * 0.08;
            downs[k] = if dt > 0.0 { self.soles[k].map_or(0.0, |was| ((sole.y - was) / dt).clamp(-3.0, 3.0)) } else { 0.0 };
            if dt > 0.0 {
                self.soles[k] = Some(sole.y);
            }
            parts[k] = through(hip, knee, water).map(|p| (p, 0.11, water - sole.y)).or(through(knee, sole, water).map(|p| (p, 0.085, (water - sole.y) * 0.8)));
            let [shoulder, elbow, hand] = [0, 1, 2].map(|i| joint(ARM[k] + i));
            // Swimming, the hands stir the water from just beneath it.
            let near = smoothstep(0.32, 0.05, water - hand.y);
            parts[2 + k] = through(shoulder, elbow, water).or(through(elbow, hand, water)).map(|p| (p, 0.075, 0.12)).or((who.swimming() && hand.y < water && near > 0.0).then_some((hand.with_y(water), 0.09, 0.1 * near)));
        }
        let (hips, chest) = (joint(HIPS), joint(CHEST) + Vec3::Y * 0.12);
        if hips.y < water + 0.05 {
            // The trunk: where it is, or its middle when all of it is under.
            let at = through(hips, chest, water).unwrap_or(hips.lerp(chest, 0.75));
            parts[4] = Some((at.with_y(water), 0.24, (water - hips.y).clamp(0.12, 0.5)));
        }
        if dt > 0.0 {
            let ripples = world.resource_mut::<Ripples>();
            for ((part, last), down) in parts.iter().zip(&mut self.last).zip(downs) {
                let Some((at, radius, deep)) = part else {
                    *last = None;
                    continue;
                };
                let at = at.with_y(water);
                let velocity = last.map_or(Vec3::ZERO, |was| (at - was) / dt);
                *last = Some(at);
                // One who has been put somewhere else has not gone through what is between.
                if velocity.length() < 9.0 {
                    ripples.push(at, *radius * 1.5, *deep, velocity.with_y(down));
                    let stirs = smoothstep(0.9, 2.4, velocity.length()) * smoothstep(0.06, 0.3, *deep);
                    if stirs > 0.05 {
                        ripples.froth(at, *radius * 1.5, stirs * 0.6);
                    }
                }
            }
        }

        // Spray off a shin that is driven through it, and each stroke heard.
        let speed = who.velocity.length();
        if who.afoot() && speed > 1.1 {
            let particles = world.resource_mut::<Particles>();
            for (at, _, deep) in parts[..2].iter().flatten() {
                let much = smoothstep(1.1, 3.2, speed) * smoothstep(0.03, 0.2, *deep) * smoothstep(0.9, 0.5, *deep);
                if particles.random() < much * dt * 60.0 {
                    let ahead = Vec3::new(who.velocity.x, 0.0, who.velocity.y);
                    let (a, b, c) = (particles.random() - 0.5, particles.random(), particles.random());
                    let puff = particles.puff(at.with_y(water + 0.02) + ahead.normalize_or_zero() * 0.08, ahead * (0.5 + 0.5 * b) + Vec3::new(a * 1.4, 0.7 + 1.5 * c, a * -1.1));
                    particles.emit(drop_like(puff, 0.006 + 0.014 * b * b));
                }
            }
        }
        if who.swimming() {
            // The arms pull a quarter of the way through a stroke, and the legs kick at two thirds.
            let half = (who.stroke * 2.0 + 0.55).floor() as i32;
            if half != self.stroked {
                self.stroked = half;
                let going = smoothstep(0.2, 0.7, speed);
                let sound = &sounds.strokes[(mix(half as u32) % 3) as usize];
                heard(world, sound, lerp(0.12, 0.34, going), 0.92 + 0.16 * unit(mix(half as u32 + 7)));
            }
        }
    }

    /// A foot coming down in water, if there is any there. Gives whether that is all there is to it.
    pub fn footfall(&mut self, world: &mut World, fall: &Footfall, water: Option<f32>, sounds: &Sounds, which: u32) -> bool {
        let Some(water) = water else { return false };
        let deep = water - fall.at.y;
        if deep < 0.015 {
            return false;
        }
        let at = fall.at.with_y(water);
        let shallow = smoothstep(0.5, 0.12, deep);
        world.resource_mut::<Ripples>().splash(at, 0.09, lerp(0.35, 1.9, fall.hard.min(1.0)) * shallow.max(0.2));
        let sound = &sounds.wades[(which % 4) as usize];
        // Deep in, less is heard, and lower.
        heard(world, sound, lerp(0.2, 0.5, fall.hard.min(1.0)) * lerp(0.55, 1.0, shallow), lerp(0.8, 1.05, shallow) * (0.93 + 0.14 * unit(which)));
        deep > 0.06
    }

    /// Wets what is under water, and dries the rest; and what is wet drips.
    fn dry(&mut self, world: &mut World, who: &Traveller, water: Option<f32>, struck: Option<f32>, dt: f32) {
        // How far up the body, as it was made, the water comes.
        let up = match water {
            Some(_) if who.swimming() => 1.42,
            Some(water) => (water - who.at.y).max(0.0),
            None => 0.0,
        };
        let thrown = struck.map_or(0.0, |speed| if water.is_some_and(|w| w - who.at.y > 0.4) || who.swimming() { smoothstep(1.0, 5.0, speed) * 1.9 } else { 0.3 });
        for (k, wet) in self.wet.iter_mut().enumerate() {
            let height = k as f32 * APART;
            // It draws up a little way.
            let soaks = smoothstep(height - 0.05, height + 0.12, up.max(thrown)) * smoothstep(0.0, 0.03, up.max(thrown));
            *wet = if soaks > *wet { *wet + (soaks - *wet) * (1.0 - (-14.0 * dt).exp()).max(if struck.is_some() { 1.0 } else { 0.0 }) } else { (*wet * (-dt / DRIES).exp() - 0.004 * dt).max(soaks.min(*wet)).max(0.0) };
        }
        let values = world.resource_mut::<SurfaceValues>();
        values.0[2] = Vec4::from_slice(&self.wet[..4]);
        values.0[3] = Vec4::from_slice(&self.wet[4..]);

        // From the hem and the cuffs, less and less.
        let runs = self.wet[2..6].iter().sum::<f32>() * 0.25;
        let out = water.is_none_or(|water| who.at.y + 0.55 > water);
        if dt > 0.0 && out && runs > 0.35 && !who.swimming() {
            self.drips += dt * 60.0 * smoothstep(0.35, 1.0, runs).powi(2);
            while self.drips > 1.0 {
                self.drips -= 1.0;
                let particles = world.resource_mut::<Particles>();
                let (a, b, c) = (particles.random(), particles.random(), particles.random());
                let turn = a * std::f32::consts::TAU;
                let from = who.at + Vec3::new(turn.sin() * 0.21, 0.58 + 0.08 * b, turn.cos() * 0.21);
                let puff = particles.puff(from, Vec3::new(who.velocity.x, 0.0, who.velocity.y) * 0.8);
                particles.emit(Particle { life: 0.34, ..drop_like(puff, 0.004 + 0.004 * c) });
                if let Some(water) = water.filter(|_| b > 0.6) {
                    world.resource_mut::<Ripples>().splash(from.with_y(water), 0.03, 0.05);
                }
            }
        }
    }
}

/// A drop of water in the air.
fn drop_like(puff: Particle, size: f32) -> Particle {
    Particle { life: 0.12 + puff.velocity.y.max(0.0) * 0.21, size, spread: 1.0, color: Vec3::splat(0.95), opacity: 0.75, rise: 0.0, drag: 0.3, fall: 9.81, ..puff }
}

/// The pack's jets on the water beneath them: they press it into a bowl, and tear drops and mist
/// from its rim. `much` is how hard they reach it, 0 to 1.
pub fn jets(world: &mut World, at: Vec3, water: f32, much: f32, dt: f32) {
    if much < 0.03 {
        return;
    }
    let under = Vec3::new(at.x, water, at.z);
    world.resource_mut::<Ripples>().about = Some(under);
    // Two jets, each torn about by its own noise: the bowl never holds still, and rings leave it.
    let much = much.sqrt();
    let mut jitter = [0.0f32; 6];
    let particles = world.resource_mut::<Particles>();
    jitter.iter_mut().for_each(|j| *j = particles.random() - 0.5);
    let ripples = world.resource_mut::<Ripples>();
    for k in 0..2 {
        let [x, z, hard] = [jitter[k * 3], jitter[k * 3 + 1], jitter[k * 3 + 2]];
        let side = if k == 0 { 0.22 } else { -0.22 };
        ripples.press(under + Vec3::new(side + x * 0.34, 0.0, z * 0.5), 0.34, 62.0 * much * (1.0 + 1.5 * hard));
    }
    let particles = world.resource_mut::<Particles>();
    let many = much * dt * 520.0;
    for _ in 0..(many + particles.random()) as usize {
        let turn = particles.random() * std::f32::consts::TAU;
        let (sin, cos) = turn.sin_cos();
        let (a, b) = (particles.random(), particles.random());
        let out = Vec3::new(sin, 0.0, cos);
        let from = under + out * (0.42 + 0.3 * a) + Vec3::Y * 0.03;
        if b < 0.3 {
            // Mist, blown out low over the water.
            let puff = particles.puff(from, out * (2.4 + 3.0 * a) + Vec3::Y * (0.35 + 0.6 * a));
            particles.emit(Particle { life: 0.8 + 0.9 * a, size: 0.16 + 0.16 * a, spread: 4.5, color: Vec3::splat(0.95), opacity: 0.6 * much, rise: 0.05, drag: 2.2, ..puff });
        } else {
            let puff = particles.puff(from, out * (1.6 + 3.4 * a) + Vec3::Y * (0.8 + 2.6 * b * a));
            particles.emit(drop_like(puff, 0.006 + 0.016 * a * b));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shin_meets_the_water_where_it_goes_through() {
        let p = through(Vec3::new(0.0, 0.5, 0.0), Vec3::new(1.0, -0.5, 0.0), 0.25).unwrap();
        assert!(p.distance(Vec3::new(0.25, 0.25, 0.0)) < 1e-6);
        assert!(through(Vec3::Y, Vec3::Y * 0.5, 0.25).is_none());
    }

    #[test]
    fn a_wet_coat_dries_in_a_minute_or_so() {
        let mut world = World::new();
        world.insert_resource(SurfaceValues::default());
        world.insert_resource(Particles::default());
        world.insert_resource(Ripples::default());
        let mut wading = Wading::default();
        let who = Traveller::new(Vec3::ZERO, 0.0);
        let mut go = |wading: &mut Wading, water, seconds: f32| (0..(seconds * 30.0) as usize).for_each(|_| wading.dry(&mut world, &who, water, None, 1.0 / 30.0));
        go(&mut wading, Some(0.8), 1.0);
        assert!(wading.wet[0] > 0.95 && wading.wet[3] > 0.9 && wading.wet[5] < 0.05, "wet up to where it was: {:?}", wading.wet);
        go(&mut wading, None, 20.0);
        assert!((0.3..0.8).contains(&wading.soaked()), "{:?}", wading.wet);
        go(&mut wading, None, 70.0);
        assert!(wading.soaked() < 0.06, "{:?}", wading.wet);
    }
}
