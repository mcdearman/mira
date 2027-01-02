use std::time::{Duration, Instant};

use crate::app::{App, Plugin};

/// Frame timing. Updated at the very start of every frame.
pub struct Time {
    last: Option<Instant>,
    delta: Duration,
    elapsed: Duration,
    frame: u64,
    /// When set, every frame lasts exactly this long, whatever the clock says.
    step: Option<Duration>,
    /// How fast game time runs against the clock: 1 is real time.
    scale: f32,
    /// The longest a frame may count as, however long it really took: a phone's app brought
    /// back after minutes away, or a window held while dragged, must not move everything by
    /// minutes at once.
    pub max_delta: Duration,
}

impl Default for Time {
    fn default() -> Self {
        Self {
            last: None,
            delta: Duration::ZERO,
            elapsed: Duration::ZERO,
            frame: 0,
            step: None,
            scale: 1.0,
            max_delta: Duration::from_millis(250),
        }
    }
}

impl Time {
    /// Makes every frame last exactly `step` instead of following the clock (or `None` to
    /// follow it again): for tests that must not depend on how fast they run, and for
    /// rendering offline at a fixed rate.
    pub fn set_fixed_step(&mut self, step: Option<Duration>) {
        self.step = step;
        self.last = None;
    }

    pub(crate) fn tick(&mut self) {
        if let Some(step) = self.step {
            self.advance_by(step);
            return;
        }
        let now = Instant::now();
        // The first frame reports a zero delta so slow startup work doesn't cause a huge jump.
        self.delta = self
            .last
            .map_or(Duration::ZERO, |last| (now - last).min(self.max_delta).mul_f32(self.scale));
        self.last = Some(now);
        self.elapsed += self.delta;
        self.frame += 1;
    }

    /// Starts the clock afresh, as for the first frame: after the app was away.
    pub(crate) fn resync(&mut self) {
        self.last = None;
    }

    /// Puts the clock back: for stepping back to an earlier moment of the game.
    pub(crate) fn rewind_to(&mut self, elapsed: Duration, frame: u64) {
        self.elapsed = elapsed;
        self.frame = frame;
        self.delta = Duration::ZERO;
        self.last = None;
    }

    /// A frame in which no game time passes: the game is paused.
    pub(crate) fn hold(&mut self) {
        self.delta = Duration::ZERO;
        self.last = Some(Instant::now());
    }

    /// Slows game time down or speeds it up: 0.25 is quarter speed. Frames forced to a fixed
    /// step are not scaled.
    /// How fast game time runs against the clock: 0 stops it, 1 is real time. Kept between 0
    /// and [`Time::MAX_SCALE`]; a scale that is not a number is ignored.
    pub fn set_scale(&mut self, scale: f32) {
        if !scale.is_nan() {
            self.scale = scale.clamp(0.0, Self::MAX_SCALE);
        }
    }

    /// The fastest game time may run against the clock.
    pub const MAX_SCALE: f32 = 1000.0;

    pub fn scale(&self) -> f32 {
        self.scale
    }

    /// Steps time by a set amount instead of by the clock: for tests, and for rendering
    /// frames offline at a fixed rate.
    pub fn advance_by(&mut self, delta: Duration) {
        self.delta = delta;
        self.elapsed += delta;
        self.frame += 1;
    }

    pub fn delta(&self) -> Duration {
        self.delta
    }

    pub fn delta_secs(&self) -> f32 {
        self.delta.as_secs_f32()
    }

    pub fn elapsed(&self) -> Duration {
        self.elapsed
    }

    pub fn elapsed_secs(&self) -> f32 {
        self.elapsed.as_secs_f32()
    }

    pub fn frame_count(&self) -> u64 {
        self.frame
    }
}

/// Controls the `FixedUpdate` stage.
pub struct FixedTime {
    pub timestep: Duration,
    /// Upper bound on steps per frame, so a long hitch doesn't turn into a spiral of catch-up work.
    pub max_steps: u32,
    accumulator: Duration,
    /// Whole ticks let go because a frame owed more than `max_steps`.
    dropped: u64,
}

impl Default for FixedTime {
    fn default() -> Self {
        Self::from_hz(60.0)
    }
}

impl FixedTime {
    /// Steps `hz` times a second: kept between once a second and 10,000 times.
    pub fn from_hz(hz: f64) -> Self {
        let hz = if hz.is_finite() { hz.clamp(1.0, 10_000.0) } else { 60.0 };
        Self {
            timestep: Duration::from_secs_f64(1.0 / hz),
            max_steps: 8,
            accumulator: Duration::ZERO,
            dropped: 0,
        }
    }

    pub fn timestep_secs(&self) -> f32 {
        self.timestep.as_secs_f32()
    }

    /// How far we are into the next step, in `0..1`. Useful for interpolating rendered positions.
    pub fn overstep_fraction(&self) -> f32 {
        if self.timestep.is_zero() {
            return 0.0;
        }
        self.accumulator.as_secs_f32() / self.timestep_secs()
    }

    /// Whole ticks let go so far because frames owed more than `max_steps`: time the
    /// simulation will never catch up on. See `docs/SIMULATION_CLOCK.md`.
    pub fn dropped_ticks(&self) -> u64 {
        self.dropped
    }

    /// Forgets the time owed, as a reset of the simulation does.
    pub(crate) fn clear(&mut self) {
        self.accumulator = Duration::ZERO;
    }

    /// Makes the next frame step at least once, however little time it takes.
    pub(crate) fn owe_a_step(&mut self) {
        self.accumulator = self.accumulator.max(self.timestep);
    }

    pub(crate) fn accumulate(&mut self, delta: Duration) -> u32 {
        self.accumulator += delta;
        // No step at all would be stepped for ever; no limit is a limit of one.
        if self.timestep.is_zero() {
            self.accumulator = Duration::ZERO;
            return 1;
        }
        let most = self.max_steps.max(1);
        let mut steps = 0;
        while self.accumulator >= self.timestep && steps < most {
            self.accumulator -= self.timestep;
            steps += 1;
        }
        // More owed than a frame may run: the whole ticks left are let go, and counted; what is
        // less than a tick is kept, as on any other frame.
        let left = self.accumulator.as_nanos() / self.timestep.as_nanos();
        if left > 0 {
            self.dropped += left as u64;
            self.accumulator = Duration::from_nanos((self.accumulator.as_nanos() % self.timestep.as_nanos()) as u64);
            log::debug!("{left} simulation ticks let go: the frame owed more than {most}");
        }
        steps
    }
}

pub struct TimePlugin;

impl Plugin for TimePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Time>().init_resource::<FixedTime>().init_resource::<crate::sim::SimClock>();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A frame after a long gap (an app brought back, a window held) counts as no more than
    /// `max_delta`.
    #[test]
    fn a_long_gap_is_not_one_huge_frame() {
        let mut time = Time { max_delta: Duration::from_millis(50), ..Default::default() };
        time.tick();
        std::thread::sleep(Duration::from_millis(120));
        time.tick();
        assert_eq!(time.delta(), Duration::from_millis(50));
        // Taken up afresh, the next frame counts nothing of the time away.
        std::thread::sleep(Duration::from_millis(30));
        time.resync();
        time.tick();
        assert_eq!(time.delta(), Duration::ZERO);
    }

    /// A frame that owes more ticks than it may run lets the whole ones go, counted, and
    /// keeps what is less than a tick, as any other frame does.
    #[test]
    fn a_frame_owing_too_much_counts_what_it_lets_go_and_keeps_the_rest() {
        let mut fixed = FixedTime::from_hz(100.0);
        fixed.max_steps = 2;
        assert_eq!(fixed.accumulate(Duration::from_millis(55)), 2);
        assert_eq!(fixed.dropped_ticks(), 3);
        assert!((fixed.overstep_fraction() - 0.5).abs() < 1e-4, "{}", fixed.overstep_fraction());
        assert_eq!(fixed.accumulate(Duration::from_millis(5)), 1);
        assert_eq!(fixed.dropped_ticks(), 3);
    }

    #[test]
    fn fixed_steps_with_settings_that_make_no_sense_still_step() {
        for hz in [0.0, -5.0, f64::NAN, f64::INFINITY] {
            let fixed = FixedTime::from_hz(hz);
            assert!(fixed.timestep > Duration::ZERO, "{hz}");
        }
        let mut fixed = FixedTime::from_hz(60.0);
        fixed.max_steps = 0;
        assert_eq!(fixed.accumulate(Duration::from_secs(10)), 1);
        fixed.timestep = Duration::ZERO;
        assert!(fixed.overstep_fraction().is_finite());
        assert_eq!(fixed.accumulate(Duration::from_secs(1)), 1);
    }
}
