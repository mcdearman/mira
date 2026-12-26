//! What wheels throw up: long pale plumes over dry fields, smoke from sliding tyres, mud;
//! and what a chase throws about besides.
//!
//! All of it is the engine's particles, of which there are sixteen thousand at most, and what
//! they cost is how much of the picture they cover, over and over. So there are few of them
//! and they are large, fewer and larger the further off, and thinner close to the eye, where
//! one would fill the screen.

use mira::{glam::Vec3, prelude::*};

use crate::land::Ground;

/// Past this many in the air, less is let out; past the second, nothing but what is brief.
const ENOUGH: usize = 7_000;
const FULL: usize = 13_000;

/// Dust and smoke. A resource.
#[derive(Default)]
pub struct Dust {
    /// Where it is seen from, for how much is worth letting out.
    pub(super) eye: Vec3,
}

/// The colour of what each ground gives off: paler than the ground, since only the finest of
/// it stays up.
fn colour(ground: Ground) -> Vec3 {
    match ground {
        Ground::Soil => Vec3::new(0.92, 0.86, 0.76),
        Ground::Stubble | Ground::Wheat | Ground::Corn => Vec3::new(0.9, 0.82, 0.69),
        Ground::Gravel | Ground::Tarmac => Vec3::new(0.76, 0.71, 0.63),
        Ground::Grass => Vec3::new(0.7, 0.62, 0.48),
        Ground::Mud => Vec3::new(0.07, 0.05, 0.033),
    }
}

/// A puff turned and shaped at random. What it is given comes first, so that chance may have
/// a part in it.
fn born(at: Vec3, velocity: Vec3, particles: &mut Particles) -> Particle {
    particles.puff(at, velocity)
}

impl Dust {
    /// A number from -1 to 1.
    fn either(particles: &mut Particles) -> f32 {
        particles.random() * 2.0 - 1.0
    }

    fn scatter(particles: &mut Particles) -> Vec3 {
        Vec3::new(Self::either(particles), Self::either(particles), Self::either(particles))
    }

    /// How many to let out now, of so many a second.
    fn due(particles: &mut Particles, rate: f32, dt: f32) -> usize {
        let room = 1.0 - (particles.len() as f32 - ENOUGH as f32) / (FULL - ENOUGH) as f32;
        let many = (rate * dt * room.clamp(0.0, 1.0)).min(12.0);
        many as usize + (particles.random() < many.fract()) as usize
    }

    /// What one wheel raises: called every frame for each that touches the ground. `amount`
    /// is how hard it works it, 0 rolling free to 1 locked or spinning.
    #[allow(clippy::too_many_arguments)]
    pub fn wheel(&mut self, particles: &mut Particles, at: Vec3, velocity: Vec3, ground: Ground, amount: f32, dt: f32) {
        let speed = velocity.length();
        let amount = amount.clamp(0.0, 1.0);
        let away = at.distance(self.eye);
        match ground {
            Ground::Tarmac => self.tyre_smoke(particles, at, velocity, amount, dt),
            Ground::Mud => {
                if speed + amount * 8.0 < 3.0 || away > 160.0 {
                    return;
                }
                for _ in 0..Self::due(particles, (speed * 0.8 + 12.0 * amount).min(26.0), dt) {
                    let aside = Self::scatter(particles);
                    let mut clod = born(at + Vec3::Y * 0.2, velocity * -0.12 + aside * 1.6 + Vec3::Y * (2.2 + 2.4 * amount), particles);
                    (clod.life, clod.size, clod.spread, clod.opacity) = (0.75, 0.07 + 0.08 * particles.random(), 1.8, 1.0);
                    (clod.color, clod.rise, clod.drag) = (colour(ground), -2.6, 0.7);
                    particles.emit(clod);
                }
            }
            _ => {
                let dusty = ground.feel().dust;
                // Nothing rises behind a wheel that barely turns.
                let stirred = dusty * (((speed - 2.5) / 13.0).clamp(0.0, 1.0) + amount * 0.55 * ((speed + amount * 4.0) / 5.0).min(1.0));
                if stirred < 0.03 {
                    return;
                }
                // Further off, fewer and larger.
                let far = (away / 45.0).clamp(1.0, 2.6);
                let close = ((away - 5.0) / 22.0).clamp(0.0, 1.0);
                let rate = (2.0 + speed * 0.36) * stirred.min(1.2) / far;
                for _ in 0..Self::due(particles, rate, dt) {
                    let aside = Self::scatter(particles);
                    let back = particles.random();
                    let from = at - velocity * dt * back + Vec3::new(aside.x * 0.5, 0.35, aside.z * 0.5);
                    let mut puff = born(from, velocity * (0.1 + 0.12 * particles.random()) + Vec3::new(aside.x * 2.4, 0.8 + 2.2 * particles.random(), aside.z * 2.4), particles);
                    puff.life = 9.5 + 5.0 * particles.random();
                    puff.size = (0.55 + 0.75 * particles.random()) * far.sqrt();
                    puff.spread = (4.8 + 3.6 * particles.random()) * (0.75 + 0.25 * close);
                    puff.opacity = (0.46 + 0.5 * stirred).min(0.95) * (0.42 + 0.58 * close);
                    puff.color = colour(ground) * (0.92 + 0.14 * particles.random());
                    (puff.rise, puff.drag) = (0.16, 1.25);
                    particles.emit(puff);
                }
                // Clods and stalks, only where they can be seen.
                if away < 60.0 {
                    for _ in 0..Self::due(particles, 7.0 * amount * stirred, dt) {
                        let aside = Self::scatter(particles);
                        let mut clod = born(at + Vec3::Y * 0.1, velocity * 0.25 + aside * 2.0 + Vec3::Y * 2.6, particles);
                        (clod.life, clod.size, clod.spread, clod.opacity) = (0.6, 0.05 + 0.06 * particles.random(), 1.3, 1.0);
                        (clod.color, clod.rise, clod.drag) = (colour(ground) * 0.55, -2.8, 0.5);
                        particles.emit(clod);
                    }
                }
            }
        }
    }

    fn tyre_smoke(&mut self, particles: &mut Particles, at: Vec3, velocity: Vec3, amount: f32, dt: f32) {
        if amount < 0.25 {
            return;
        }
        let far = (at.distance(self.eye) / 45.0).clamp(1.0, 2.6);
        for _ in 0..Self::due(particles, 20.0 * (amount - 0.15) / far, dt) {
            let aside = Self::scatter(particles);
            let mut puff = born(at + Vec3::Y * 0.12, velocity * 0.22 + aside * 0.7 + Vec3::Y * 0.5, particles);
            puff.life = 1.6 + 1.8 * particles.random();
            (puff.size, puff.spread) = (0.24 * far.sqrt(), 7.0);
            puff.opacity = 0.5 * amount;
            puff.color = Vec3::new(0.74, 0.74, 0.76);
            (puff.rise, puff.drag) = (0.45, 1.8);
            particles.emit(puff);
        }
    }

    /// Metal on metal, or on the road: a handful of sparks thrown the way `velocity` goes.
    pub fn spark(&mut self, particles: &mut Particles, at: Vec3, velocity: Vec3, count: u32) {
        for _ in 0..count.min(60) {
            let aside = Self::scatter(particles);
            let mut spark = born(at, velocity * (0.3 + 0.7 * particles.random()) + aside * 3.4 + Vec3::Y * 1.6, particles);
            (spark.life, spark.size, spark.spread) = (0.18 + 0.4 * particles.random(), 0.035, 0.7);
            (spark.color, spark.opacity) = (Vec3::new(34.0, 17.0, 5.0), 1.0);
            (spark.rise, spark.drag, spark.flash) = (-1.6, 1.0, true);
            particles.emit(spark);
        }
    }

    /// Smoke from a hurt engine, let out steadily: `hurt` is how badly, 0 to 1, going from
    /// steam to black.
    pub fn smoke_plume(&mut self, particles: &mut Particles, at: Vec3, velocity: Vec3, hurt: f32, dt: f32) {
        let hurt = hurt.clamp(0.0, 1.0);
        for _ in 0..Self::due(particles, 3.0 + 9.0 * hurt, dt) {
            let aside = Self::scatter(particles);
            let mut puff = born(at + aside * 0.18, velocity * 0.55 + aside * 0.35 + Vec3::Y * 1.3, particles);
            puff.life = 3.0 + 4.0 * hurt + particles.random();
            (puff.size, puff.spread) = (0.28 + 0.14 * particles.random(), 7.5);
            puff.opacity = 0.4 + 0.45 * hurt;
            puff.color = Vec3::splat(0.62).lerp(Vec3::new(0.035, 0.033, 0.032), (hurt * 1.4).min(1.0));
            (puff.rise, puff.drag) = (1.5, 1.1);
            particles.emit(puff);
        }
    }

    /// A window going: bright crumbs that fall.
    pub fn glass(&mut self, particles: &mut Particles, at: Vec3, velocity: Vec3) {
        for n in 0..26 {
            let aside = Self::scatter(particles);
            let mut crumb = born(at + aside * 0.3, velocity * 0.7 + aside * 2.2 + Vec3::Y * 0.8, particles);
            (crumb.life, crumb.size, crumb.spread, crumb.opacity) = (0.5 + 0.4 * particles.random(), 0.018 + 0.022 * particles.random(), 1.0, 1.0);
            // Most only pale, and some that catch the sun.
            (crumb.color, crumb.flash) = if n % 4 == 0 { (Vec3::new(3.4, 3.2, 2.8), true) } else { (Vec3::new(0.7, 0.82, 0.8), false) };
            (crumb.rise, crumb.drag) = (-2.4, 0.5);
            particles.emit(crumb);
        }
    }

    /// Something heavy comes down: earth thrown out all round. `force` 1 is a bus that has
    /// left the ground, landing.
    pub fn dirt_burst(&mut self, particles: &mut Particles, at: Vec3, ground: Ground, force: f32) {
        let force = force.clamp(0.0, 2.0);
        let soft = if ground == Ground::Tarmac { 0.35 } else { 1.0 };
        for n in 0..(16.0 * force * soft) as usize {
            let turn = n as f32 * 2.4;
            let out = Vec3::new(turn.cos(), 0.0, turn.sin()) * (2.0 + 3.5 * particles.random()) * (0.5 + 0.5 * force);
            let mut puff = born(at + out * 0.2 + Vec3::Y * 0.2, out + Vec3::Y * (0.8 + 1.6 * particles.random()), particles);
            puff.life = 4.0 + 4.0 * particles.random();
            (puff.size, puff.spread) = (0.6 + 0.4 * particles.random(), 4.5);
            puff.opacity = 0.62;
            puff.color = colour(ground);
            (puff.rise, puff.drag) = (0.1, 1.9);
            particles.emit(puff);
        }
        for _ in 0..(22.0 * force * soft) as usize {
            let aside = Self::scatter(particles);
            let mut clod = born(at, aside * 3.6 + Vec3::Y * (2.5 + 2.5 * particles.random()), particles);
            (clod.life, clod.size, clod.spread, clod.opacity) = (0.8, 0.06 + 0.09 * particles.random(), 1.2, 1.0);
            (clod.color, clod.rise, clod.drag) = (colour(ground) * 0.5, -3.0, 0.5);
            particles.emit(clod);
        }
    }

    /// A shot, going `way`: a flash gone in a blink, and a wisp.
    pub fn muzzle(&mut self, particles: &mut Particles, at: Vec3, way: Vec3) {
        for n in 0..3 {
            let mut flash = born(at + way * (0.12 + 0.2 * n as f32), way * 2.0, particles);
            // Born a little way through its life, for a puff takes a moment to show.
            (flash.age, flash.life) = (0.1, 0.17);
            (flash.size, flash.spread) = (0.2 - 0.05 * n as f32, 1.6);
            (flash.color, flash.opacity, flash.flash) = (Vec3::new(30.0, 18.0, 7.0), 1.0, true);
            particles.emit(flash);
        }
        let mut wisp = born(at + way * 0.3, way * 3.0, particles);
        (wisp.life, wisp.size, wisp.spread, wisp.opacity) = (0.9, 0.1, 6.0, 0.22);
        (wisp.color, wisp.rise, wisp.drag) = (Vec3::splat(0.6), 0.5, 3.0);
        particles.emit(wisp);
    }

    /// A burning flare on the ground, let out steadily: red light and thin pink smoke.
    pub fn flare_smoke(&mut self, particles: &mut Particles, at: Vec3, dt: f32) {
        for _ in 0..Self::due(particles, 5.0, dt) {
            let aside = Self::scatter(particles);
            let mut puff = born(at + Vec3::Y * 0.1, aside * 0.18 + Vec3::Y * 0.9, particles);
            puff.life = 5.0 + 3.0 * particles.random();
            (puff.size, puff.spread, puff.opacity) = (0.12, 12.0, 0.32);
            (puff.color, puff.rise, puff.drag) = (Vec3::new(0.78, 0.5, 0.47), 0.8, 0.8);
            particles.emit(puff);
        }
        for _ in 0..Self::due(particles, 22.0, dt) {
            let aside = Self::scatter(particles);
            let mut glow = born(at + Vec3::Y * 0.12, aside * 0.5 + Vec3::Y * 0.7, particles);
            (glow.age, glow.life) = (0.08, 0.26);
            (glow.size, glow.spread) = (0.09 + 0.05 * particles.random(), 1.4);
            (glow.color, glow.opacity, glow.flash) = (Vec3::new(26.0, 2.6, 1.2), 1.0, true);
            particles.emit(glow);
        }
    }

    /// A smoke of a colour let out of the ground, to be seen from far off.
    pub fn marker(&mut self, particles: &mut Particles, at: Vec3, colour: Vec3, dt: f32) {
        for _ in 0..Self::due(particles, 7.0, dt) {
            let aside = Self::scatter(particles);
            let mut puff = born(at + Vec3::new(aside.x * 0.9, 0.2, aside.z * 0.9), Vec3::new(aside.x * 0.4, 1.7, aside.z * 0.4), particles);
            puff.life = 4.0 + 2.0 * particles.random();
            (puff.size, puff.spread, puff.opacity) = (0.35, 6.0, 0.34);
            (puff.color, puff.rise, puff.drag) = (colour * 0.75 + Vec3::splat(0.12), 1.4, 0.5);
            particles.emit(puff);
        }
    }

    /// Everything let go of at once, as a prize is taken.
    pub fn gathered(&mut self, particles: &mut Particles, at: Vec3, colour: Vec3) {
        for n in 0..34 {
            let aside = Self::scatter(particles);
            let mut spark = born(at + aside * 0.5, aside * 9.0 + Vec3::Y * 2.0, particles);
            (spark.age, spark.life) = (0.05, 0.35 + 0.4 * particles.random());
            (spark.size, spark.spread, spark.drag) = (if n % 3 == 0 { 0.3 } else { 0.12 }, 1.2, 2.5);
            (spark.color, spark.opacity, spark.flash) = (colour * 16.0 + Vec3::splat(1.0), 1.0, true);
            particles.emit(spark);
        }
    }

    /// Fire from a nozzle, blown `way`, from something going at `velocity`.
    pub fn jet(&mut self, particles: &mut Particles, at: Vec3, way: Vec3, velocity: Vec3, dt: f32) {
        for _ in 0..Self::due(particles, 55.0, dt) {
            let aside = Self::scatter(particles);
            let back = particles.random();
            let mut lick = born(at + way * (0.8 + back * 1.4) + aside * 0.1, velocity + way * 13.0 + aside * 1.3, particles);
            (lick.age, lick.life) = (0.03, 0.12 + 0.16 * particles.random());
            (lick.size, lick.spread) = (0.17, 2.2);
            (lick.color, lick.opacity, lick.flash) = (Vec3::new(1.0, 9.0, 20.0).lerp(Vec3::new(22.0, 9.0, 3.0), back), 1.0, true);
            particles.emit(lick);
        }
        for _ in 0..Self::due(particles, 12.0, dt) {
            let aside = Self::scatter(particles);
            let mut wisp = born(at + way * 3.0 + aside * 0.3, velocity * 0.4 + way * 5.0 + aside, particles);
            (wisp.life, wisp.size, wisp.spread, wisp.opacity) = (1.3, 0.3, 5.0, 0.2);
            (wisp.color, wisp.rise, wisp.drag) = (Vec3::splat(0.75), 0.6, 1.5);
            particles.emit(wisp);
        }
    }
}

/// Tells the dust where it is seen from.
pub fn follow(focus: Res<super::Focus>, mut dust: ResMut<Dust>) {
    dust.eye = focus.eye;
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: f32 = 1.0 / 60.0;

    fn raised(ground: Ground, speed: f32, amount: f32) -> usize {
        let (mut dust, mut particles) = (Dust::default(), Particles::default());
        for _ in 0..240 {
            dust.wheel(&mut particles, Vec3::new(20.0, 0.0, 0.0), Vec3::X * speed, ground, amount, FRAME);
        }
        particles.len()
    }

    #[test]
    fn dry_ground_is_dusty_and_a_road_is_not_until_a_tyre_slides() {
        assert!(raised(Ground::Soil, 25.0, 0.0) > 15);
        assert!(raised(Ground::Soil, 25.0, 0.0) > raised(Ground::Grass, 25.0, 0.0) * 2);
        assert_eq!(raised(Ground::Soil, 1.0, 0.0), 0);
        assert_eq!(raised(Ground::Tarmac, 30.0, 0.0), 0);
        assert!(raised(Ground::Tarmac, 20.0, 0.9) > 15);
        assert!(raised(Ground::Mud, 15.0, 0.5) > 15);
    }

    #[test]
    fn a_whole_chase_leaves_room_in_the_air() {
        let (mut dust, mut particles) = (Dust::default(), Particles::default());
        // Fourteen vehicles, six wheels each, for the life of the longest puff, none dying.
        for _ in 0..(12.5 / FRAME) as usize {
            for wheel in 0..84 {
                dust.wheel(&mut particles, Vec3::new(30.0 + wheel as f32, 0.0, 0.0), Vec3::X * 27.0, Ground::Soil, 0.2, FRAME);
            }
        }
        assert!(particles.len() < FULL, "{}", particles.len());
    }

    #[test]
    fn everything_let_out_is_a_number_and_ends() {
        let (mut dust, mut particles) = (Dust::default(), Particles::default());
        dust.spark(&mut particles, Vec3::ZERO, Vec3::X, 12);
        dust.glass(&mut particles, Vec3::ZERO, Vec3::X);
        dust.dirt_burst(&mut particles, Vec3::ZERO, Ground::Soil, 1.0);
        dust.muzzle(&mut particles, Vec3::ZERO, Vec3::X);
        for _ in 0..60 {
            dust.smoke_plume(&mut particles, Vec3::ZERO, Vec3::ZERO, 1.0, FRAME);
            dust.flare_smoke(&mut particles, Vec3::ZERO, FRAME);
        }
        assert!((60..200).contains(&particles.len()), "{}", particles.len());
    }
}
