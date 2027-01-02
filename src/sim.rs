//! The simulation clock: whole ticks at a set rate, apart from the clock on the wall and from
//! the moment that is shown.
//!
//! | Clock | Kept by | What it is for |
//! | --- | --- | --- |
//! | Wall time | [`crate::time::Time`], [`crate::time::FixedTime`] | How many ticks a frame owes |
//! | Simulation time | [`SimClock`] | The tick the world is at, and its seconds |
//! | Presentation time | [`Sample`] | The moment a view or a film frame shows |
//!
//! One tick is one run of the fixed stages ([`crate::app::App::step_tick`]). The game's frames
//! run as many as the wall clock says are due; [`crate::app::App::run_to_tick`] runs every
//! tick up to a target as fast as it can, with no window, no frames and nothing drawn. Both
//! step the same way, so the same tick-indexed inputs give the same world at the same tick.
//! See `docs/SIMULATION_CLOCK.md`.

use std::time::Duration;

use crate::{
    ecs::{Entity, World},
    transform::{Interpolate, Transform},
};

/// The simulation's clock: which tick the world is at, and how many ticks make a second.
///
/// While a tick is being stepped, [`SimClock::tick`] is the tick stepped from: stepping from
/// tick N reads the inputs of N and leaves the state of N + 1. Seconds are worked out from
/// the two whole numbers, never added up, so they don't drift.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SimClock {
    tick: u64,
    hz: u32,
}

impl Default for SimClock {
    fn default() -> Self {
        Self { tick: 0, hz: 60 }
    }
}

impl SimClock {
    /// The fewest and most ticks a second.
    pub const MIN_HZ: u32 = 1;
    pub const MAX_HZ: u32 = 10_000;

    pub fn new(hz: u32) -> Self {
        Self { tick: 0, hz: hz.clamp(Self::MIN_HZ, Self::MAX_HZ) }
    }

    pub fn tick(&self) -> u64 {
        self.tick
    }

    /// Ticks a second.
    pub fn hz(&self) -> u32 {
        self.hz
    }

    /// How long a tick is, to the nanosecond.
    pub fn timestep(&self) -> Duration {
        Self::timestep_of(self.hz)
    }

    fn timestep_of(hz: u32) -> Duration {
        let hz = u64::from(hz.max(1));
        Duration::from_nanos((1_000_000_000 + hz / 2) / hz)
    }

    /// Seconds of simulation at the current tick.
    pub fn seconds(&self) -> f64 {
        self.seconds_at(self.tick)
    }

    /// Seconds of simulation at `tick`.
    pub fn seconds_at(&self, tick: u64) -> f64 {
        tick as f64 / f64::from(self.hz)
    }

    /// The moment a film frame shows: frame `frame` of a shot at `rate` starting at tick 0.
    /// Worked out from the frame's index in whole numbers, so frame 10,000 of a 23.976 fps
    /// shot is where it should be and not where 10,000 rounded frame lengths add up to.
    pub fn sample_frame(&self, frame: u64, rate: FrameRate) -> Sample {
        // frame * den / num seconds, times hz ticks a second.
        let ticks = u128::from(frame) * u128::from(rate.den) * u128::from(self.hz);
        let num = u128::from(rate.num);
        Sample { tick: (ticks / num) as u64, fraction: (ticks % num) as f64 / num as f64 }
    }

    /// The moment `seconds` after tick 0. Negative or not a number is tick 0.
    pub fn sample_seconds(&self, seconds: f64) -> Sample {
        let ticks = (seconds * f64::from(self.hz)).max(0.0);
        let ticks = if ticks.is_finite() { ticks } else { 0.0 };
        let tick = ticks.floor();
        Sample { tick: tick as u64, fraction: ticks - tick }
    }

    /// Changes the rate. The tick count stays as it is.
    pub(crate) fn set_hz(&mut self, hz: u32) {
        self.hz = hz.clamp(Self::MIN_HZ, Self::MAX_HZ);
    }

    /// Follows a fixed timestep set directly (as `FixedTime::from_hz` does), so seconds agree
    /// with the step the systems take.
    pub(crate) fn follow(&mut self, timestep: Duration) {
        if timestep.is_zero() || timestep == self.timestep() {
            return;
        }
        let hz = (1.0 / timestep.as_secs_f64()).round();
        if hz.is_finite() {
            self.set_hz(hz as u32);
        }
    }

    pub(crate) fn advance(&mut self) {
        self.tick += 1;
    }

    /// A clock at `tick`, for a restart checkpoint (`take::checkpoint`).
    pub(crate) fn at(tick: u64, hz: u32) -> Self {
        Self { tick, ..Self::new(hz) }
    }

}

/// Frames a second as a fraction: 24/1, or 24000/1001 for 23.976.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrameRate {
    pub num: u32,
    pub den: u32,
}

impl FrameRate {
    /// `num / den` frames a second. Zeros are taken as ones.
    pub fn new(num: u32, den: u32) -> Self {
        Self { num: num.max(1), den: den.max(1) }
    }
}

/// A moment to show: `fraction` of the way from the state of `tick` to the state of the tick
/// after it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sample {
    pub tick: u64,
    pub fraction: f64,
}

/// Where `entity` is at the moment `sample`, read from the states the world holds now: the
/// current tick's, and the one before it for entities with [`Interpolate`]. `None` for a
/// moment neither covers (going further back takes a baked take, which is later work).
///
/// Only reads: sampling as often as you like changes neither the world nor its random numbers.
pub fn sampled_transform(world: &World, entity: Entity, sample: Sample) -> Option<Transform> {
    let now = world.get_resource::<SimClock>().map_or(0, SimClock::tick);
    let current = *world.get::<Transform>(entity)?;
    let steps = world.get::<Interpolate>(entity).and_then(Interpolate::steps);
    if sample.tick == now && sample.fraction == 0.0 {
        return Some(steps.map_or(current, |(_, current)| current));
    }
    if sample.tick + 1 == now {
        let (previous, current) = steps?;
        let t = sample.fraction as f32;
        return Some(Transform {
            translation: previous.translation.lerp(current.translation, t),
            rotation: previous.rotation.slerp(current.rotation, t),
            scale: previous.scale.lerp(current.scale, t),
        });
    }
    None
}

/// The run's random numbers: seeded, kept with the run, put back by a reset. Draw from it in
/// the fixed stages so a run's draws follow its ticks and not its frames.
///
/// SplitMix64: small, and the same numbers on every platform for the same seed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SimRng {
    seed: u64,
    state: u64,
}

impl Default for SimRng {
    fn default() -> Self {
        Self::new(0)
    }
}

impl SimRng {
    pub fn new(seed: u64) -> Self {
        Self { seed, state: seed }
    }

    /// The seed the run started from.
    pub fn seed(&self) -> u64 {
        self.seed
    }

    /// Where it has got to, for a restart checkpoint (`take::checkpoint`).
    pub(crate) fn state(&self) -> u64 {
        self.state
    }

    /// Numbers from `seed`, got to `state`, for a restart checkpoint.
    pub(crate) fn resumed(seed: u64, state: u64) -> Self {
        Self { seed, state }
    }

    pub fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// In `0..1`.
    pub fn next_f32(&mut self) -> f32 {
        (self.next_u64() >> 40) as f32 / (1u64 << 24) as f32
    }
}

/// The world as it was when [`crate::app::App::keep_start`] was called, for a reset.
pub(crate) struct Start {
    pub(crate) scene: Option<crate::reflect::Scene>,
    pub(crate) clock: SimClock,
    pub(crate) random: Option<SimRng>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seconds_come_from_whole_ticks() {
        let mut clock = SimClock::new(240);
        for _ in 0..2400 {
            clock.advance();
        }
        assert_eq!(clock.seconds(), 10.0);
        assert_eq!(SimClock::new(240).timestep(), Duration::from_nanos(4_166_667));
        assert_eq!(SimClock::new(0).hz(), SimClock::MIN_HZ);
    }

    #[test]
    fn a_fixed_timestep_set_directly_is_followed() {
        let mut clock = SimClock::new(60);
        clock.follow(Duration::from_secs_f64(1.0 / 240.0));
        assert_eq!(clock.hz(), 240);
        clock.follow(Duration::ZERO);
        assert_eq!(clock.hz(), 240);
    }

    #[test]
    fn the_same_seed_draws_the_same_numbers() {
        let (mut a, mut b) = (SimRng::new(3), SimRng::new(3));
        let drawn: Vec<u64> = (0..5).map(|_| a.next_u64()).collect();
        assert_eq!(drawn, (0..5).map(|_| b.next_u64()).collect::<Vec<_>>());
        assert!((0..1000).map(|_| a.next_f32()).all(|x| (0.0..1.0).contains(&x)));
    }
}
