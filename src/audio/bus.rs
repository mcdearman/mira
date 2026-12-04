//! Buses: where sounds are gathered to be made louder or quieter, muted, or changed by effects
//! together (all the music, all the footsteps), as a mixer's groups are.
//!
//! Every sound plays into a bus, `master` unless it says another; each bus plays into its
//! parent, and `master` into the speakers. How they are set is [`AudioBuses`], a resource read
//! and set by name (`mira.AudioBuses`) by an agent, a script, a scene and the game alike: a
//! bus by its name, its volume, whether it is muted, its parent's name, and its effects in
//! the order they are heard.

use crate::reflect::Reflect;

/// Something done to the sound passing through a bus.
#[derive(Clone, Debug, PartialEq, Reflect)]
#[reflect(name = "mira.AudioEffect")]
pub enum AudioEffect {
    /// Only what is lower than `cutoff` (Hz) passes: muffled, as through a wall or water.
    LowPass { cutoff: f32 },
    /// Only what is higher than `cutoff` (Hz) passes: thin, as over a radio.
    HighPass { cutoff: f32 },
    /// The sound again after `delay` seconds, `mix` as loud, each repeat `feedback` as loud
    /// as the one before: a canyon, a hall.
    Echo { delay: f32, feedback: f32, mix: f32 },
}

/// One bus: what it is called, how loud it is, whether it is muted, which bus it plays into
/// (empty, or one that isn't there, for `master`), and its effects in order.
#[derive(Clone, Debug, PartialEq, Reflect)]
#[reflect(name = "mira.AudioBus", default)]
pub struct AudioBus {
    pub name: String,
    /// 1 as it is, 0 silent; at most 16.
    pub volume: f32,
    pub muted: bool,
    pub parent: String,
    pub effects: Vec<AudioEffect>,
}

impl Default for AudioBus {
    fn default() -> Self {
        Self { name: String::new(), volume: 1.0, muted: false, parent: String::new(), effects: Vec::new() }
    }
}

impl AudioBus {
    /// A bus playing into `master`, as loud as what plays into it.
    pub fn new(name: impl Into<String>) -> Self {
        Self { name: name.into(), ..Self::default() }
    }

    /// Playing into `parent` instead.
    pub fn into_bus(mut self, parent: impl Into<String>) -> Self {
        self.parent = parent.into();
        self
    }

    pub fn with_volume(mut self, volume: f32) -> Self {
        self.volume = volume;
        self
    }

    pub fn with_effect(mut self, effect: AudioEffect) -> Self {
        self.effects.push(effect);
        self
    }
}

/// How the game's buses are set. A bus named `master` sets the one everything ends in (its
/// parent is not looked at); any other is made as it is named. A sound on a bus not named
/// here plays into `master`.
#[derive(Clone, Debug, Default, PartialEq, Reflect)]
#[reflect(name = "mira.AudioBuses", default)]
pub struct AudioBuses {
    pub buses: Vec<AudioBus>,
}

/// The bus everything ends in.
pub const MASTER: &str = "master";
/// The most buses kept: past it, more are not made.
pub const MOST_BUSES: usize = 64;
/// The most effects on one bus.
pub const MOST_EFFECTS: usize = 8;
/// The longest name of a bus, in bytes.
const LONGEST_NAME: usize = 64;
/// The longest echo, in seconds.
pub const LONGEST_DELAY: f32 = 2.0;
/// The most seconds of echo kept, all buses' echoes together: those past it are left out.
pub const MOST_ECHO: f32 = 16.0;

impl AudioBuses {
    /// As the mixer takes them: at most [`MOST_BUSES`], each named once (the first of a name
    /// is it), every number a number and within reason (volume 0 to 16, a cutoff 10 Hz to
    /// 20 kHz, an echo's delay to [`LONGEST_DELAY`] and its feedback below 1 so it dies away),
    /// at most [`MOST_EFFECTS`] effects to a bus.
    pub fn within_reason(&self) -> Self {
        let mut buses: Vec<AudioBus> = Vec::new();
        let mut echo = 0.0;
        for bus in &self.buses {
            if buses.len() == MOST_BUSES {
                break;
            }
            let name = plain_name(&bus.name);
            if name.is_empty() || buses.iter().any(|known| known.name == name) {
                continue;
            }
            let volume = if bus.volume.is_finite() { bus.volume.clamp(0.0, 16.0) } else { 0.0 };
            let effects = bus
                .effects
                .iter()
                .take(MOST_EFFECTS)
                .map(AudioEffect::within_reason)
                .filter(|effect| match effect {
                    // What echoes is kept for its delay: only so much of it, all told.
                    AudioEffect::Echo { delay, .. } if echo + delay > MOST_ECHO => false,
                    AudioEffect::Echo { delay, .. } => {
                        echo += delay;
                        true
                    }
                    _ => true,
                })
                .collect();
            buses.push(AudioBus { name, volume, muted: bus.muted, parent: cut(bus.parent.trim()), effects });
        }
        Self { buses }
    }
}

/// A bus's name as it is taken: trimmed, and cut short past [`LONGEST_NAME`] bytes.
pub(crate) fn plain_name(name: &str) -> String {
    cut(name.trim())
}

fn cut(name: &str) -> String {
    let mut end = name.len().min(LONGEST_NAME);
    while !name.is_char_boundary(end) {
        end -= 1;
    }
    name[..end].to_owned()
}

impl AudioEffect {
    fn within_reason(&self) -> Self {
        let number = |value: f32, low: f32, high: f32, otherwise: f32| if value.is_finite() { value.clamp(low, high) } else { otherwise };
        match *self {
            Self::LowPass { cutoff } => Self::LowPass { cutoff: number(cutoff, 10.0, 20_000.0, 20_000.0) },
            Self::HighPass { cutoff } => Self::HighPass { cutoff: number(cutoff, 10.0, 20_000.0, 10.0) },
            Self::Echo { delay, feedback, mix } => Self::Echo { delay: number(delay, 0.001, LONGEST_DELAY, 0.25), feedback: number(feedback, 0.0, 0.95, 0.0), mix: number(mix, 0.0, 1.0, 0.0) },
        }
    }
}

/// An effect as it runs: what it keeps from one sample to the next.
pub(crate) enum Running {
    /// Each ear's last output, and how much of the way to the input it goes each sample.
    LowPass { by: f32, held: [f32; 2] },
    HighPass { by: f32, held: [f32; 2] },
    Echo { line: Vec<[f32; 2]>, at: usize, feedback: f32, mix: f32 },
}

impl Running {
    /// `effect` (within reason) run at `rate` frames a second; what `was` kept is kept on
    /// where it is the same kind, so a bus set again doesn't click or lose its echo.
    pub(crate) fn of(effect: &AudioEffect, rate: u32, was: Option<Self>) -> Self {
        let rate = rate.max(1) as f32;
        // A one-pole filter: the part of the way to the input gone each sample.
        let by = |cutoff: f32| 1.0 - (-std::f32::consts::TAU * cutoff.min(rate * 0.49) / rate).exp();
        match (effect, was) {
            (AudioEffect::LowPass { cutoff }, Some(Self::LowPass { held, .. })) => Self::LowPass { by: by(*cutoff), held },
            (AudioEffect::LowPass { cutoff }, _) => Self::LowPass { by: by(*cutoff), held: [0.0; 2] },
            (AudioEffect::HighPass { cutoff }, Some(Self::HighPass { held, .. })) => Self::HighPass { by: by(*cutoff), held },
            (AudioEffect::HighPass { cutoff }, _) => Self::HighPass { by: by(*cutoff), held: [0.0; 2] },
            (AudioEffect::Echo { delay, feedback, mix }, was) => {
                let length = ((delay * rate).round() as usize).max(1);
                let (line, at) = match was {
                    Some(Self::Echo { line, at, .. }) if line.len() == length => (line, at),
                    _ => (vec![[0.0; 2]; length], 0),
                };
                Self::Echo { line, at, feedback: *feedback, mix: *mix }
            }
        }
    }

    /// Changes `frames` (left and right, one after the other) in place.
    pub(crate) fn run(&mut self, frames: &mut [f32]) {
        // What is kept: what has died away to nothing stays nothing (no slow denormal
        // numbers), and what is no number goes.
        let kept = |value: f32| if value.is_finite() && value.abs() > 1e-20 { value } else { 0.0 };
        match self {
            Self::LowPass { by, held } => {
                for frame in frames.as_chunks_mut::<2>().0 {
                    for ear in 0..2 {
                        held[ear] = kept(held[ear] + (frame[ear] - held[ear]) * *by);
                        frame[ear] = held[ear];
                    }
                }
            }
            Self::HighPass { by, held } => {
                for frame in frames.as_chunks_mut::<2>().0 {
                    for ear in 0..2 {
                        held[ear] = kept(held[ear] + (frame[ear] - held[ear]) * *by);
                        frame[ear] -= held[ear];
                    }
                }
            }
            Self::Echo { line, at, feedback, mix } => {
                for frame in frames.as_chunks_mut::<2>().0 {
                    let back = line[*at];
                    for ear in 0..2 {
                        let dry = frame[ear];
                        line[*at][ear] = kept(dry + back[ear] * *feedback);
                        frame[ear] = dry + back[ear] * *mix;
                    }
                    *at = (*at + 1) % line.len();
                }
            }
        }
    }
}
