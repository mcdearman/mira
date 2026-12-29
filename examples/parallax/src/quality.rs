//! What is asked of the machine the game is played on: all of it at a desk, and on a phone what a
//! phone can do thirty times a second.

use crate::{pieces::{self, Fineness}, strew};

/// What is asked for. A resource, there from the start.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Quality {
    /// How wide the pictures laid on things are.
    pub detail: u32,
    /// The part of the window's width and height frames are made at, for the system to make up.
    pub window: f32,
    /// The part of that the scene is drawn at: at first, at the least and at the most. It is changed
    /// as the game goes, to keep to `goal`.
    pub scale: f32,
    pub least: f32,
    pub most: f32,
    /// How long a frame may take before the scene is drawn smaller, and how short it has to be to be
    /// drawn larger again, in seconds.
    pub goal: (f32, f32),
    /// How wide the sun's shadow maps are, and how far off they end.
    pub shadows: (u32, f32),
    /// Whether the great lamp of the hall casts shadows, which are drawn six ways every frame.
    pub lamps: bool,
    /// Whether what is near is lit by, and mirrored in, what else is on the screen.
    pub tracing: bool,
    /// Whether sunlight is seen in the air.
    pub shafts: bool,
    /// The part of the blades of grass that stand, and how far off they end.
    pub grass: (f32, f32),
    /// How finely the ground is cut, what part of the way off stones lie, and how near their finer
    /// shapes are taken up.
    pub ground: Fineness,
    pub stones: (f64, f32),
    /// The picture on the desk's monitor is drawn one frame in this many: while the ship stands, and
    /// while it is flown. It is a whole view more.
    pub monitor: (u32, u32),
    /// Whether shaders leave out what costs more than it shows.
    pub spare: bool,
}

impl Quality {
    pub const DESK: Self = Self { detail: 1024, window: 1.0, scale: 1.0, least: 0.5, most: 1.0, goal: (1.0 / 50.0, 1.0 / 58.5), shadows: (2048, 220.0), lamps: true, tracing: true, shafts: true, grass: (1.0, 72.0), ground: Fineness::DESK, stones: (1.0, 1.0), monitor: (1, 1), spare: false };
    pub const PHONE: Self = Self { detail: 512, window: 0.66, scale: 0.5, least: 0.36, most: 0.8, goal: (1.0 / 36.0, 1.0 / 52.0), shadows: (768, 90.0), lamps: false, tracing: false, shafts: false, grass: (0.5, 44.0), ground: Fineness::PHONE, stones: (0.6, 0.45), monitor: (45, 4), spare: true };
    /// Where the game stopped as it began, the last time.
    pub const CAREFUL: Self = Self { detail: 256, scale: 0.4, shadows: (512, 60.0), ..Self::PHONE };

    /// Has what makes the land go by it, before any of that is made.
    pub fn settle(&self) {
        pieces::cut_so(self.ground);
        strew::reach_so(self.stones);
    }

    /// What suits this machine. `PARALLAX_PHONE=1` has what a phone gets at a desk, and
    /// `PARALLAX_CAREFUL=1` what one gets where the game has failed on it.
    pub fn here() -> Self {
        let asked = |name| std::env::var_os(name).is_some();
        let mut quality = if asked("PARALLAX_CAREFUL") {
            Self::CAREFUL
        } else if crate::PHONE || asked("PARALLAX_PHONE") {
            Self::PHONE
        } else {
            Self::DESK
        };
        if let Some(detail) = std::env::var("PARALLAX_DETAIL").ok().and_then(|v| v.parse().ok()) {
            quality.detail = detail;
        }
        if let Some(scale) = std::env::var("PARALLAX_SCALE").ok().and_then(|v| v.parse().ok()) {
            quality.scale = scale;
        }
        quality
    }
}

/// How long frames take, and the size the scene is drawn at to keep them short.
#[derive(Default)]
pub struct Pace {
    frames: u32,
    time: f32,
    since: f32,
    /// How long a frame was before the scene was last drawn smaller, and at what scale.
    tried: Option<(f32, f32)>,
    /// Seconds yet to leave the scale alone.
    wait: f32,
    /// The scale one has asked for, whatever it costs.
    pub held: Option<f32>,
}

impl Pace {
    /// Hears of a frame, and says how long each has taken and what scale to draw at, now and then.
    /// `card` is how long the card takes over one, where that is known: drawing fewer points spares
    /// only the card, so where the processor is what is slow the picture is left as it is.
    pub fn hear(&mut self, dt: f32, was: f32, quality: &Quality, card: Option<f32>) -> Option<(f32, f32)> {
        self.frames += 1;
        self.time += dt;
        self.since += dt;
        self.wait -= dt;
        if self.time < 0.5 {
            return None;
        }
        let each = self.time / self.frames as f32;
        (self.frames, self.time) = (0, 0.0);
        let mut scale = was;
        if let Some(held) = self.held {
            scale = held;
        } else if self.since > 1.4 {
            // Drawing less that made no frame shorter is taken back: the screen itself is slow,
            // or something else is, and it is left alone for a while.
            if let Some((before, larger)) = self.tried.take().filter(|(before, _)| each > before * 0.97) {
                log::debug!("drawing at {was:.2} was no quicker than at {larger:.2}: {each:.4} s, {before:.4} s before");
                scale = larger;
                self.wait = 8.0;
            } else if each > quality.goal.0 && card.is_none_or(|card| card > quality.goal.0 * 0.7) && self.wait <= 0.0 && was > quality.least {
                self.tried = Some((each, was));
                // The further off, the more at once.
                let step = if each > quality.goal.0 * 1.5 { 0.14 } else { 0.08 };
                scale = (was - step).max(quality.least);
            } else if (each < quality.goal.1 || card.is_some_and(|card| card < quality.goal.0 * 0.35)) && was < quality.most {
                scale = (was + 0.04).min(quality.most);
            }
            if scale != was {
                self.since = 0.0;
            }
        }
        Some((each, scale))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Plays so many seconds on a machine that takes `takes` seconds over a frame at a scale.
    fn play(pace: &mut Pace, quality: &Quality, mut scale: f32, seconds: f32, takes: impl Fn(f32) -> f32) -> f32 {
        let mut gone = 0.0;
        while gone < seconds {
            let dt = takes(scale);
            gone += dt;
            if let Some((_, next)) = pace.hear(dt, scale, quality, None) {
                scale = next;
            }
        }
        scale
    }

    #[test]
    fn a_phone_that_is_slow_draws_less_and_one_that_is_quick_more() {
        let q = Quality::PHONE;
        // As much as the points drawn, and a little beside: too slow, just right, and quick.
        let scale = play(&mut Pace::default(), &q, q.scale, 60.0, |s| 0.005 + s * s * 0.3);
        assert_eq!(scale, q.least);
        let scale = play(&mut Pace::default(), &q, q.scale, 60.0, |s| 0.005 + s * s * 0.12);
        assert!((q.least..=q.scale).contains(&scale) && 0.005 + scale * scale * 0.12 <= q.goal.0, "{scale}");
        assert_eq!(play(&mut Pace::default(), &q, q.scale, 60.0, |s| 0.004 + s * s * 0.01), q.most);
    }

    #[test]
    fn a_slow_processor_does_not_make_the_picture_small() {
        let q = Quality::PHONE;
        let play = |work: f32, card: f32| {
            let (mut pace, mut scale) = (Pace::default(), q.scale);
            for _ in 0..1500 {
                let card = card * scale * scale / (q.scale * q.scale);
                scale = pace.hear(work.max(card), scale, &q, Some(card)).map_or(scale, |(_, next)| next);
            }
            scale
        };
        assert_eq!(play(0.04, 0.015), q.scale, "the card has time enough, and none to give away");
        assert!(play(0.04, 0.005) > q.scale, "the card is hardly at work");
        assert!(play(0.01, 0.035) < q.scale, "the card is what is slow");
    }

    #[test]
    fn drawing_less_that_does_not_help_is_taken_back() {
        let q = Quality::DESK;
        let mut pace = Pace::default();
        let scale = play(&mut pace, &q, 1.0, 6.0, |_| 1.0 / 30.0);
        assert_eq!(scale, 1.0);
        pace.held = Some(0.5);
        assert_eq!(play(&mut pace, &q, 1.0, 1.0, |_| 1.0 / 30.0), 0.5);
    }
}
