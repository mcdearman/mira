//! How much live lighting a device can afford: a tier that sets what is traced, and a governor
//! that keeps the light probes' rays within the time a frame has to spare.
//!
//! On a phone the frame rate comes first. Live probes there trace in software (phones' cards
//! have no ray queries), on a coarser grid with fewer rays a probe, and within a small budget
//! of rays a frame that the governor scales to the frame time: up while frames come in well
//! under the target, down when they run over it, and off altogether when even the least
//! budget runs over. The probes then keep the light they last held, and tracing comes back
//! once there is room for it again. Fragments read the probes without their visibility
//! (`PHONE_LIGHTING` in the shaders), which would cost them 32 more texture loads. On a
//! computer nothing changes unless asked.
//!
//! The frame time the governor goes by is the card's: how long the card took over the
//! frame's passes, as its clock says a frame or two later (see `card_clock`), given back
//! with the budget that frame was traced at so that frames traced before a change don't
//! count after it. A phone held up by its processor, with the card idle half the frame,
//! then keeps its rays, which would do nothing for the frame rate if cut. Where the card has
//! no clock (or it gives no times), the whole frame is timed instead; there a stop that
//! makes the frames no quicker is undone, as the rays weren't what held them up.
//!
//! `MIRA_LIGHTING_TIER=phone` (or `desktop`) picks the tier, to try a phone's lighting on a
//! computer, and `MIRA_FRAME_TARGET_MS` the governor's target (`0` or `off` turns it off, so
//! the budget is the grid's own, for scripted screenshots on slow cards).

use std::time::Instant;

use super::probes::ProbeGrid;

/// How much live lighting to give a scene; set as `RayTracingSettings::tier`. Phones default
/// to [`LightingTier::Phone`], everything else to [`LightingTier::Desktop`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LightingTier {
    /// Live probes may trace in software, on a grid twice as coarse as asked, with at most
    /// [`PHONE_RAYS_PER_PROBE`] rays a probe, starting at [`PHONE_START_RAYS`] rays a frame
    /// (or the grid's own budget, if less) and kept to the frame target by a governor; with
    /// the governor turned off, at the grid's own budget. No screen probes.
    Phone,
    /// Lit as asked, with no governor unless a frame target is set.
    #[default]
    Desktop,
}

/// The frame a phone must keep to: 30 frames a second.
pub const PHONE_FRAME_TARGET_MS: f32 = 1000.0 / 30.0;
/// Rays a live probe traces each time, on a phone. Fewer rays are noisier, but each pass
/// blends into the last (a quarter at a time while the light holds still), so what a probe
/// shows is about four passes' worth, 128 rays.
pub const PHONE_RAYS_PER_PROBE: u32 = 32;
/// How much farther apart a phone's probes are than asked: twice, an eighth as many.
pub const PHONE_SPACING_SCALE: f32 = 2.0;
/// A phone's probe budget, in rays a frame: where it starts, and the least and most the
/// governor takes it to. 4,096 rays is four rows of a slice of the Paris square's probes at 3
/// m (27 by 11 by 55 probes of 32 rays), so the square is traced over in about 165 frames,
/// five and a half seconds at 30 a second. Traced in software on software Vulkan (lavapipe, four
/// processor cores) that costs about 6.5 ms a frame, of which 2 ms is the same however few
/// rays are traced (about 1.2 million rays a second beyond it); a phone's card, taken to be
/// five to ten times as fast at this, would spend about 1 ms. The least is a row of such a
/// slice (3 ms on lavapipe), the most eight times the start (25 ms on lavapipe).
pub const PHONE_START_RAYS: u32 = 4096;
pub const PHONE_MIN_RAYS: u32 = 1024;
pub const PHONE_MAX_RAYS: u32 = 32768;

impl LightingTier {
    /// The tier for the device this is built for.
    pub fn for_this_device() -> Self {
        if cfg!(any(target_os = "android", target_os = "ios")) {
            Self::Phone
        } else {
            Self::Desktop
        }
    }

    /// The tier `MIRA_LIGHTING_TIER` asks for, if it names one.
    pub(crate) fn from_env() -> Option<Self> {
        Self::parse(std::env::var("MIRA_LIGHTING_TIER").ok()?.as_str())
    }

    fn parse(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            "phone" => Some(Self::Phone),
            "desktop" => Some(Self::Desktop),
            _ => None,
        }
    }

    /// The probe grid this tier traces for the one asked for. A phone's live probes are twice
    /// as far apart (the grid reaches as far, or a little farther) and trace fewer rays each;
    /// baked probes are only spaced out. The rays a frame are the governor's to choose.
    pub(crate) fn grid(self, asked: ProbeGrid) -> ProbeGrid {
        match self {
            Self::Desktop => asked,
            Self::Phone => {
                let spacing = asked.spacing * PHONE_SPACING_SCALE;
                let mut grid = ProbeGrid { spacing, ..asked };
                if grid.follow {
                    // A grid that follows the camera is centred on it by `min`, which is whole
                    // spacings back from it: kept so at the new spacing.
                    let reach = asked.max - asked.min;
                    let back = (-asked.min / spacing).ceil().max(glam::Vec3::ZERO);
                    grid.min = -back * spacing;
                    grid.max = grid.min + reach;
                }
                if grid.live {
                    grid.rays = grid.rays.min(PHONE_RAYS_PER_PROBE);
                }
                grid
            }
        }
    }

    /// The governor this tier keeps, for the frame target asked for (`None` for the tier's
    /// own; a target of nothing, or not a number, for none).
    pub(crate) fn governor(self, target_ms: Option<f32>, grid: &ProbeGrid) -> Option<FrameGovernor> {
        if !grid.live {
            return None;
        }
        let target = match (self, target_ms) {
            (_, Some(t)) if t.is_finite() && t > 0.0 => t,
            (_, Some(_)) => return None,
            (Self::Phone, None) => PHONE_FRAME_TARGET_MS,
            (Self::Desktop, None) => return None,
        };
        let asked = grid.rays_per_frame.max(1);
        let (start, least, most) = match self {
            Self::Phone => {
                let start = asked.min(PHONE_START_RAYS);
                (start, PHONE_MIN_RAYS.min(start), PHONE_MAX_RAYS)
            }
            // A computer asked to keep to a target starts where it was asked to, and may go
            // from a sixteenth of that to twice it.
            Self::Desktop => (asked, (asked / 16).max(1), asked.saturating_mul(2)),
        };
        Some(FrameGovernor::new(target, start, least, most))
    }
}

/// Frames looked at after each change before they count: the card draws a frame or two behind.
const SETTLE_FRAMES: u32 = 2;
/// Frames whose middle time (their median, which a hitch or two doesn't move) is taken for
/// each decision.
const WINDOW: usize = 8;
/// A window is over the target when its median is more than this much of it: a little over,
/// so that frames held to the display's rate (exactly 33.3 ms at 30 a second) aren't.
const OVER: f32 = 1.03;
/// A window has room to spare when its median is less than this much of the target. More
/// rays are then given, `RAISE` times as many; as frames take at most that much longer,
/// `UNDER * RAISE` below `OVER` keeps a raise from taking them over.
const UNDER: f32 = 0.8;
const RAISE: f32 = 1.2;
/// What a window over the target leaves of the budget, and what one far over it (half as
/// long again) does.
const CUT: f32 = 0.7;
const CUT_HARD: f32 = 0.5;
const FAR_OVER: f32 = 1.5;
/// Windows in a row over the target, at the least budget, before tracing stops.
const STRIKES: u32 = 2;
/// Windows in a row that must have room for the least budget before tracing starts again; this
/// doubles each time it stops again soon after (within `RELAPSE` windows), up to `MOST_WAKE`,
/// and goes back once tracing has kept going for `STEADY` windows.
const WAKE: u32 = 3;
const MOST_WAKE: u32 = 48;
const RELAPSE: u32 = 10;
const STEADY: u32 = 30;
/// A stop that leaves frames quicker by less than this, in milliseconds or this share of the
/// target if that is more, saved nothing: what holds the frames up is not the rays (a slow
/// processor, say, where the card's own time isn't known). Tracing then starts again at the
/// least budget, and for `PINNED` windows frames over the target there don't stop it again.
const SAVED_NOTHING_MS: f32 = 0.5;
const SAVED_NOTHING: f32 = 0.015;
const PINNED: u32 = 30;

/// Keeps the light probes' rays a frame within the time frames have to spare: fed each
/// frame's time (the card's, or the whole frame's), it answers the budget for the next, or
/// none while tracing is off.
///
/// Each decision looks at a fresh window of frames traced at the budget as it stands (after
/// skipping the frame or two the card is behind). Over the target, the budget is cut; with
/// room to spare, raised by a fifth; in between, kept. Raises are small enough not to take a
/// frame over the target from below `UNDER` of it, so the budget settles rather than swings.
/// At the least budget and still over, tracing stops. While it is off the governor knows what
/// the least budget cost (the frames before it stopped, less those after) and starts it again
/// only when the frames would have room for that; a stop that made the frames no quicker is
/// undone, as the rays were not what held them up.
#[derive(Clone, Debug)]
pub struct FrameGovernor {
    target: f32,
    least: u32,
    most: u32,
    budget: u32,
    on: bool,
    /// Frames skipped after each change, and how many are still to skip.
    settle: u32,
    skip: u32,
    window: Vec<f32>,
    /// The median of the last window decided on.
    last: Option<f32>,
    strikes: u32,
    /// Windows left in which frames over the target at the least budget don't count toward
    /// stopping, after a stop that saved nothing.
    pinned: u32,
    /// While off: the median the least budget ran at when tracing stopped, and the first
    /// window's after; windows in a row with room for it, and how many are needed.
    stopped_at: f32,
    off_first: Option<f32>,
    room: u32,
    wake: u32,
    /// Windows since tracing last started again.
    since_wake: u32,
    /// Decisions made, and changes of budget or state among them.
    pub(crate) decisions: u32,
    pub(crate) changes: u32,
}

impl FrameGovernor {
    /// A governor keeping frames under `target_ms`, starting at `start` rays a frame, between
    /// `least` and `most`.
    pub fn new(target_ms: f32, start: u32, least: u32, most: u32) -> Self {
        let least = least.max(1);
        let most = most.max(least);
        Self {
            target: target_ms,
            least,
            most,
            budget: start.clamp(least, most),
            on: true,
            settle: SETTLE_FRAMES,
            skip: SETTLE_FRAMES,
            window: Vec::with_capacity(WINDOW),
            last: None,
            strikes: 0,
            pinned: 0,
            stopped_at: 0.0,
            off_first: None,
            room: 0,
            wake: WAKE,
            since_wake: STEADY,
            decisions: 0,
            changes: 0,
        }
    }

    /// The probes' rays for the next frame, or none while tracing is off.
    pub fn budget(&self) -> Option<u32> {
        self.on.then_some(self.budget)
    }

    pub fn target_ms(&self) -> f32 {
        self.target
    }

    /// The median frame time of the last window decided on.
    pub fn frame_ms(&self) -> Option<f32> {
        self.last
    }

    /// Frames to skip after each change before they count, and starts a fresh window: none
    /// where each time given is known to be of a frame traced at the budget as it stands.
    pub(crate) fn settle_frames(&mut self, frames: u32) {
        self.settle = frames;
        self.skip = frames;
        self.window.clear();
    }

    /// Takes a frame's time, in milliseconds; answers the budget for the next frame.
    pub fn frame(&mut self, ms: f32) -> Option<u32> {
        if !ms.is_finite() || ms < 0.0 {
            return self.budget();
        }
        if self.skip > 0 {
            self.skip -= 1;
            return self.budget();
        }
        self.window.push(ms);
        if self.window.len() >= WINDOW {
            let mut window = std::mem::take(&mut self.window);
            window.sort_by(f32::total_cmp);
            let median = (window[WINDOW / 2 - 1] + window[WINDOW / 2]) / 2.0;
            self.window = window;
            self.window.clear();
            self.decide(median);
        }
        self.budget()
    }

    fn decide(&mut self, median: f32) {
        self.last = Some(median);
        self.decisions += 1;
        let was = (self.on, self.budget);
        let target = self.target;
        if self.on {
            self.since_wake = self.since_wake.saturating_add(1);
            if self.since_wake >= STEADY {
                self.wake = WAKE;
            }
            self.pinned = self.pinned.saturating_sub(1);
            if median > target * OVER {
                if self.budget > self.least {
                    let cut = if median > target * FAR_OVER { CUT_HARD } else { CUT };
                    self.budget = ((self.budget as f32 * cut) as u32).max(self.least);
                    self.strikes = 0;
                } else if self.pinned == 0 {
                    self.strikes += 1;
                    if self.strikes >= STRIKES {
                        self.stop(median);
                    }
                }
            } else {
                self.strikes = 0;
                if median < target * UNDER {
                    self.budget = ((self.budget as f32 * RAISE).ceil() as u32).min(self.most);
                }
            }
        } else if self.off_first.is_none() && self.stopped_at - median < SAVED_NOTHING_MS.max(target * SAVED_NOTHING) {
            // The first window without tracing: no quicker, so the rays weren't the trouble.
            self.on = true;
            self.budget = self.least;
            self.since_wake = 0;
            self.pinned = PINNED;
            log::info!(
                "lighting governor: frames at {median:.1} ms without live light probes, as slow as with them; traced again at {} rays a frame, as something else holds the frames up",
                self.budget
            );
        } else {
            let first = *self.off_first.get_or_insert(median);
            // What the least budget cost: the frames with it, less those without.
            let cost = (self.stopped_at - first).max(0.0);
            if median + cost < target * UNDER {
                self.room += 1;
                if self.room >= self.wake {
                    self.on = true;
                    self.budget = self.least;
                    self.since_wake = 0;
                    log::info!("lighting governor: frames at {median:.1} ms (target {target:.1}), live light probes traced again at {} rays a frame", self.budget);
                }
            } else {
                self.room = 0;
            }
        }
        if (self.on, self.budget) != was {
            self.changes += 1;
            self.skip = self.settle;
            if self.on && was.0 {
                log::debug!("lighting governor: frames at {median:.1} ms (target {target:.1}), {} light probe rays a frame", self.budget);
            }
        }
    }

    fn stop(&mut self, median: f32) {
        self.on = false;
        self.strikes = 0;
        self.room = 0;
        self.stopped_at = median;
        self.off_first = None;
        if self.since_wake < RELAPSE {
            self.wake = (self.wake * 2).min(MOST_WAKE);
        }
        log::info!(
            "lighting governor: frames at {median:.1} ms over the {:.1} ms target with the least light probe budget ({} rays a frame); live probes stop and keep their light",
            self.target,
            self.least
        );
    }
}

/// What a governor measures a frame by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Measure {
    /// The card's own time over the frame's passes, as its clock says a frame or two later:
    /// what the rays add to, and nothing of a processor that holds the frame up, where cutting
    /// rays would only cut the light.
    Card,
    /// The whole frame, from one frame's tracing to the next, the wait for the display
    /// included: where the card has no clock.
    Frame,
}

/// Frames, while the card is timed, after which a clock that has given no time of a frame
/// (or given nothing but zero) is taken to have none, and the whole frame is timed instead.
const CARD_SILENT_FRAMES: u32 = 120;

/// A governor and the clock it measures frames by.
pub(crate) struct Governed {
    pub(crate) governor: FrameGovernor,
    pub(crate) measure: Measure,
    last: Option<Instant>,
    /// When the state was last written to the log at info level.
    told: Option<Instant>,
    /// Frames since the card's clock last gave a time, while the card is timed.
    unanswered: u32,
}

/// How often the governor's state is written to the log at info level, so that a phone's log
/// says what it chose.
const TELL_EVERY_SECS: u64 = 30;

impl Governed {
    pub(crate) fn new(mut governor: FrameGovernor, measure: Measure) -> Self {
        if measure == Measure::Card {
            // Each of the card's times comes with the budget its frame was traced at, so none
            // need be skipped.
            governor.settle_frames(0);
        }
        Self { governor, measure, last: None, told: None, unanswered: 0 }
    }

    /// Which budget the frames traced now are traced at: it changes whenever the budget or
    /// whether tracing is on does. The card's time of a frame is given back with it.
    pub(crate) fn generation(&self) -> u32 {
        self.governor.changes
    }

    /// Notes that a frame is being traced now; answers the budget for it.
    pub(crate) fn tick(&mut self) -> Option<u32> {
        self.tick_at(Instant::now())
    }

    pub(crate) fn tick_at(&mut self, now: Instant) -> Option<u32> {
        let since = self.last.replace(now).map(|last| now.duration_since(last).as_secs_f32() * 1000.0);
        match self.measure {
            Measure::Frame => {
                if let Some(ms) = since {
                    self.governor.frame(ms);
                }
            }
            Measure::Card => {
                self.unanswered += 1;
                if self.unanswered > CARD_SILENT_FRAMES {
                    log::info!("lighting governor: the card's clock gives no times; frames are timed whole instead");
                    self.measure = Measure::Frame;
                    self.governor.settle_frames(SETTLE_FRAMES);
                }
            }
        }
        let told = *self.told.get_or_insert(now);
        if now.duration_since(told).as_secs() >= TELL_EVERY_SECS {
            self.told = Some(now);
            let g = &self.governor;
            let what = match self.measure {
                Measure::Card => "the card's frames",
                Measure::Frame => "frames",
            };
            match (g.budget(), g.frame_ms()) {
                (Some(rays), Some(ms)) => log::info!("lighting governor: {what} at {ms:.1} ms (target {:.1}), {rays} light probe rays a frame", g.target),
                (None, Some(ms)) => log::info!("lighting governor: {what} at {ms:.1} ms (target {:.1}), live light probes off", g.target),
                _ => {}
            }
        }
        self.governor.budget()
    }

    /// The card's time over a frame's passes, in milliseconds, which the frame was traced in
    /// at `generation`. Times of frames traced at another budget than the present one are let
    /// go; so is everything while the whole frame is timed.
    pub(crate) fn card(&mut self, ms: f32, generation: u32) {
        if self.measure != Measure::Card || !ms.is_finite() || ms <= 0.0 {
            return;
        }
        self.unanswered = 0;
        if generation == self.generation() {
            self.governor.frame(ms);
        }
    }
}

/// The frame target `MIRA_FRAME_TARGET_MS` asks for: a number of milliseconds, or `0` or
/// `off` for none (as a target of nothing).
pub(crate) fn frame_target_from_env() -> Option<f32> {
    parse_target(std::env::var("MIRA_FRAME_TARGET_MS").ok()?.as_str())
}

fn parse_target(s: &str) -> Option<f32> {
    match s.trim() {
        "off" | "none" => Some(0.0),
        s => s.parse().ok(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Vec3;

    /// A frame's time for a budget: a fixed part, and a part for each ray.
    fn frame_time(base: f32, per_ray: f32, budget: Option<u32>) -> f32 {
        base + per_ray * budget.unwrap_or(0) as f32
    }

    /// Runs `frames` frames of a scene whose frames take `base` ms and `per_ray` ms a ray,
    /// answering each budget given.
    fn run(governor: &mut FrameGovernor, frames: u32, base: f32, per_ray: f32) -> Vec<Option<u32>> {
        (0..frames)
            .map(|_| {
                let ms = frame_time(base, per_ray, governor.budget());
                governor.frame(ms)
            })
            .collect()
    }

    fn phone() -> FrameGovernor {
        FrameGovernor::new(PHONE_FRAME_TARGET_MS, PHONE_START_RAYS, PHONE_MIN_RAYS, PHONE_MAX_RAYS)
    }

    #[test]
    fn the_budget_falls_when_frames_are_slow() {
        let mut g = phone();
        // 20 ms without lighting and 5 µs a ray: 4,096 rays take it to 40 ms, over the target.
        let budgets = run(&mut g, 200, 20.0, 0.005);
        let last = budgets.last().unwrap().expect("still on: the least budget fits");
        assert!(last < PHONE_START_RAYS, "{last}");
        let ms = frame_time(20.0, 0.005, Some(last));
        assert!(ms <= PHONE_FRAME_TARGET_MS * OVER, "settled at {last} rays, {ms:.1} ms a frame");
        // And not far under, where a raise would still have fitted.
        assert!(ms >= PHONE_FRAME_TARGET_MS * UNDER, "settled at {last} rays, {ms:.1} ms, with room to spare");
    }

    #[test]
    fn the_budget_rises_while_there_is_room_up_to_the_most() {
        let mut g = phone();
        let budgets = run(&mut g, 400, 10.0, 0.0001);
        assert_eq!(*budgets.last().unwrap(), Some(PHONE_MAX_RAYS));
    }

    #[test]
    fn tracing_stops_when_even_the_least_budget_is_too_much() {
        let mut g = phone();
        // Over the target with no lighting at all: nothing the governor can do but stop.
        let budgets = run(&mut g, 200, 40.0, 0.001);
        assert_eq!(*budgets.last().unwrap(), None);
        // Cut to the least on the way, not stopped from the start.
        assert!(budgets.contains(&Some(PHONE_MIN_RAYS)));
        // And it stays off while frames stay slow.
        assert!(run(&mut g, 400, 40.0, 0.001).iter().all(Option::is_none));
    }

    #[test]
    fn tracing_comes_back_when_there_is_room_again() {
        let mut g = phone();
        run(&mut g, 200, 40.0, 0.001);
        assert_eq!(g.budget(), None);
        // The scene gets lighter: room for the least budget and more.
        let budgets = run(&mut g, 400, 12.0, 0.001);
        assert!(budgets.last().unwrap().is_some_and(|b| b > PHONE_MIN_RAYS), "{:?}", budgets.last());
    }

    #[test]
    fn tracing_does_not_flap_on_and_off() {
        let mut g = phone();
        // 25 ms without lighting, under the target and the governor's room to spare (26.7
        // ms), but the least budget costs 10 ms: on, it runs at 35 ms, over the target. So it
        // must stop, and not start again to find that out over and over.
        let budgets = run(&mut g, 2000, 25.0, 10.0 / PHONE_MIN_RAYS as f32);
        let starts = budgets.windows(2).filter(|w| w[0].is_none() && w[1].is_some()).count();
        assert_eq!(*budgets.last().unwrap(), None);
        assert!(starts <= 1, "started again {starts} times in 2,000 frames");
    }

    #[test]
    fn the_budget_settles_rather_than_swings() {
        // Scenes from light to heavy, whose rays a frame at the target lie anywhere in the
        // governor's range.
        let mut scenes = Vec::new();
        for base in [0.0, 4.0, 8.0, 12.0, 16.0, 20.0, 24.0, 28.0] {
            for fits in [1200.0, 1800.0, 2500.0, 3300.0, 4500.0, 6000.0, 8000.0, 11000.0, 15000.0, 21000.0, 30000.0] {
                scenes.push((base, (PHONE_FRAME_TARGET_MS - base) / fits));
            }
        }
        for (base, per_ray) in scenes {
            let mut g = phone();
            let budgets = run(&mut g, 600, base, per_ray);
            let before = g.changes;
            let later = run(&mut g, 1000, base, per_ray);
            assert!(g.changes == before, "{base} ms + {per_ray} ms a ray: {} changes in 1,000 settled frames", g.changes - before);
            assert_eq!(budgets.last(), later.last());
        }
    }

    #[test]
    fn a_hitch_or_two_changes_nothing() {
        let mut g = phone();
        run(&mut g, 300, 10.0, 0.002);
        let settled = g.budget();
        let changes = g.changes;
        // A 200 ms hitch every 20 frames: at most two in any window of eight.
        for i in 0..400 {
            let ms = if i % 20 == 0 { 200.0 } else { frame_time(10.0, 0.002, g.budget()) };
            g.frame(ms);
        }
        assert_eq!(g.budget(), settled);
        assert_eq!(g.changes, changes);
    }

    #[test]
    fn noisy_frames_settle_too() {
        // Frames that jitter by a couple of milliseconds either way.
        let mut g = phone();
        let mut seed = 12345u32;
        let mut noise = || {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            (seed >> 8) as f32 / (1u32 << 24) as f32 * 4.0 - 2.0
        };
        for _ in 0..600 {
            let ms = frame_time(12.0, 0.002, g.budget()) + noise();
            g.frame(ms);
        }
        let before = g.changes;
        for _ in 0..1000 {
            let ms = frame_time(12.0, 0.002, g.budget()) + noise();
            g.frame(ms);
        }
        assert!(g.changes - before <= 3, "{} changes in 1,000 noisy frames", g.changes - before);
        assert!(g.budget().is_some());
    }

    #[test]
    fn frames_held_to_the_display_rate_are_not_over() {
        // Vsync at 60 Hz: frames that take longer than 16.7 ms show for 33.3 ms.
        let mut g = phone();
        for _ in 0..600 {
            let work = frame_time(10.0, 0.002, g.budget());
            let shown = (work / (1000.0 / 60.0)).ceil() * (1000.0 / 60.0);
            g.frame(shown);
        }
        assert!(g.budget().is_some_and(|b| b >= PHONE_START_RAYS), "{:?}", g.budget());
    }

    #[test]
    fn frames_that_are_not_times_are_ignored() {
        let mut g = phone();
        for ms in [f32::NAN, f32::INFINITY, -1.0] {
            for _ in 0..100 {
                assert_eq!(g.frame(ms), Some(PHONE_START_RAYS));
            }
        }
        assert_eq!(g.decisions, 0);
    }

    #[test]
    fn a_stop_that_saves_nothing_is_undone() {
        let mut g = phone();
        // 39 ms frames however many rays are traced: something else holds them up. Cut to the
        // least and stopped, the frames are no quicker, so tracing starts again at the least
        // and keeps going.
        let budgets = run(&mut g, 2000, 39.0, 0.0);
        assert_eq!(*budgets.last().unwrap(), Some(PHONE_MIN_RAYS));
        let off = budgets.iter().filter(|b| b.is_none()).count();
        assert!(off < 100, "off for {off} of 2,000 frames");
    }

    /// A frame of a game whose processor takes `cpu_ms` a frame and whose card takes `base`
    /// ms and `per_ray` ms a ray, run through a governor measuring as `measure`. The card's
    /// time of each frame comes back `late` frames after it, as its clock's does.
    fn run_governed(governed: &mut Governed, frames: u32, cpu_ms: f32, base: f32, per_ray: f32, late: usize) -> Vec<Option<u32>> {
        let start = Instant::now();
        let mut asked: std::collections::VecDeque<(f32, u32)> = Default::default();
        let mut budgets = Vec::new();
        for i in 0..frames {
            let now = start + std::time::Duration::from_secs_f32(i as f32 * cpu_ms.max(base) / 1000.0);
            let budget = governed.tick_at(now);
            budgets.push(budget);
            asked.push_back((frame_time(base, per_ray, budget), governed.generation()));
            // The clock answers for one frame in two.
            if asked.len() > late {
                let (ms, generation) = asked.pop_front().unwrap();
                if i % 2 == 0 {
                    governed.card(ms, generation);
                }
            }
        }
        budgets
    }

    #[test]
    fn a_slow_processor_and_a_quick_card_keep_the_rays_when_the_card_is_timed() {
        // The phone measured: 38 ms of processor a frame, the card's 17 ms of it (which rays
        // add to at 1 µs each).
        let mut card = Governed::new(phone(), Measure::Card);
        let budgets = run_governed(&mut card, 600, 38.0, 17.0, 0.001, 2);
        assert!(budgets.iter().all(|b| b.is_some_and(|b| b >= PHONE_START_RAYS)), "the rays were cut: {:?}", budgets.iter().min());
        let last = budgets.last().unwrap().unwrap();
        assert!(last > PHONE_START_RAYS, "{last}");
        assert!(frame_time(17.0, 0.001, Some(last)) <= PHONE_FRAME_TARGET_MS * OVER, "the card was taken over the target, at {last} rays");
        // Timed by the whole frame, the same frames would cut the rays to the least.
        let mut frame = Governed::new(phone(), Measure::Frame);
        let budgets = run_governed(&mut frame, 600, 38.0, 17.0, 0.001, 2);
        assert_eq!(*budgets.last().unwrap(), Some(PHONE_MIN_RAYS));
    }

    #[test]
    fn a_slow_card_is_cut_when_timed() {
        let mut card = Governed::new(phone(), Measure::Card);
        // 20 ms of card without rays and 5 µs a ray: 4,096 rays take it to 40 ms.
        let budgets = run_governed(&mut card, 600, 10.0, 20.0, 0.005, 3);
        let last = budgets.last().unwrap().expect("the least budget fits");
        let ms = frame_time(20.0, 0.005, Some(last));
        assert!((PHONE_FRAME_TARGET_MS * UNDER..=PHONE_FRAME_TARGET_MS * OVER).contains(&ms), "settled at {last} rays, {ms:.1} ms");
    }

    #[test]
    fn the_cards_times_of_frames_traced_at_another_budget_do_not_count() {
        let mut card = Governed::new(phone(), Measure::Card);
        let was = card.generation();
        for _ in 0..WINDOW {
            card.card(50.0, was);
        }
        assert!(card.governor.budget().unwrap() < PHONE_START_RAYS, "not cut");
        let (decisions, budget) = (card.governor.decisions, card.governor.budget());
        // Frames that were on the card before the cut answer late: they say nothing of it.
        for _ in 0..4 * WINDOW {
            card.card(50.0, was);
        }
        assert_eq!((card.governor.decisions, card.governor.budget()), (decisions, budget));
    }

    #[test]
    fn a_card_whose_clock_says_nothing_is_timed_by_the_frame() {
        let mut card = Governed::new(phone(), Measure::Card);
        let start = Instant::now();
        let mut now = start;
        for _ in 0..CARD_SILENT_FRAMES + 1 {
            now += std::time::Duration::from_millis(50);
            card.tick_at(now);
            // A clock that answers nothing but zero is no clock.
            card.card(0.0, card.generation());
        }
        assert_eq!(card.measure, Measure::Frame);
        // And 50 ms frames then cut the rays.
        for _ in 0..40 {
            now += std::time::Duration::from_millis(50);
            card.tick_at(now);
        }
        assert!(card.governor.budget().is_none_or(|b| b < PHONE_START_RAYS), "{:?}", card.governor.budget());
    }

    #[test]
    fn a_phone_traces_a_coarser_grid_with_fewer_rays() {
        let asked = ProbeGrid::new(Vec3::new(-32.0, -0.5, -110.0), Vec3::new(46.0, 27.0, 50.0), 1.5);
        let phone = LightingTier::Phone.grid(asked);
        assert_eq!(phone.spacing, 3.0);
        assert_eq!(phone.rays, PHONE_RAYS_PER_PROBE);
        assert_eq!(phone.rays_per_frame, asked.rays_per_frame, "the governor's to choose");
        assert_eq!((phone.min, phone.max), (asked.min, asked.max));
        let (a, p) = (asked.dims(), phone.dims());
        let count = |d: [u32; 3]| d.iter().product::<u32>();
        assert!(count(p) * 7 < count(a), "{p:?} of {a:?}");
        // A computer's is as asked.
        let desktop = LightingTier::Desktop.grid(asked);
        assert_eq!((desktop.spacing, desktop.rays, desktop.rays_per_frame), (asked.spacing, asked.rays, asked.rays_per_frame));
    }

    #[test]
    fn a_phones_grid_that_follows_the_camera_still_surrounds_it() {
        let asked = ProbeGrid::around_camera(1.0, [12, 4, 12]);
        let phone = LightingTier::Phone.grid(asked);
        assert!(phone.follow);
        assert!(phone.min.cmple(Vec3::ZERO).all() && phone.max.cmpge(Vec3::ZERO).all(), "{phone:?}");
        // Whole spacings back from the camera, so the grid still lands on its spacing.
        let back = -phone.min / phone.spacing;
        assert_eq!(back, back.round());
        // Reaching as far as the grid asked for.
        assert!((phone.max - phone.min).cmpge(asked.max - asked.min).all());
    }

    #[test]
    fn only_a_phone_or_a_target_brings_a_governor() {
        let grid = ProbeGrid::new(Vec3::ZERO, Vec3::splat(10.0), 1.0);
        assert!(LightingTier::Desktop.governor(None, &grid).is_none());
        let phone = LightingTier::Phone.governor(None, &LightingTier::Phone.grid(grid)).unwrap();
        assert_eq!(phone.target_ms(), PHONE_FRAME_TARGET_MS);
        assert_eq!(phone.budget(), Some(PHONE_START_RAYS));
        // A grid that asks for less starts there.
        let few = ProbeGrid { rays_per_frame: 500, ..grid };
        assert_eq!(LightingTier::Phone.governor(None, &few).unwrap().budget(), Some(500));
        assert_eq!(LightingTier::Desktop.governor(Some(16.0), &grid).unwrap().target_ms(), 16.0);
        for off in [0.0, -1.0, f32::NAN] {
            assert!(LightingTier::Phone.governor(Some(off), &grid).is_none(), "{off}");
        }
        // Baked probes aren't governed.
        assert!(LightingTier::Phone.governor(None, &ProbeGrid::baked(Vec3::ZERO, Vec3::ONE, 1.0)).is_none());
    }

    #[test]
    fn tiers_and_targets_read_from_their_names() {
        assert_eq!(LightingTier::parse("phone"), Some(LightingTier::Phone));
        assert_eq!(LightingTier::parse(" Desktop "), Some(LightingTier::Desktop));
        assert_eq!(LightingTier::parse("toaster"), None);
        assert_eq!(parse_target("50"), Some(50.0));
        assert_eq!(parse_target("off"), Some(0.0));
        assert_eq!(parse_target("fast"), None);
    }
}
