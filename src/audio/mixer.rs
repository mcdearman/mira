//! Mixing: every sound that is playing, added together into what the device is given.
//!
//! This is the whole of what makes the sound, and it knows nothing of a device: it is asked
//! for so many frames at the device's rate and fills them. So it can be run, and tested,
//! where there is no device at all.

use std::collections::VecDeque;
use std::sync::Arc;

use super::bus::{AudioBuses, Running, MASTER};

/// A sound that is playing. Kept to change it or stop it; a sound that has ended is simply
/// no longer there, and changing it does nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct VoiceId(pub(crate) u64);

/// Where a voice's samples come from.
pub(crate) enum Source {
    /// A sound held whole: frames of `channels` samples each, at `rate` frames a second.
    Memory { samples: Arc<[f32]>, channels: usize, rate: u32 },
    /// A sound that arrives as it plays, as music read from a file does: what has been
    /// decoded and not yet played, and whether there is no more to come.
    Stream { queue: VecDeque<f32>, channels: usize, rate: u32, ended: bool },
}

struct Voice {
    id: VoiceId,
    source: Source,
    /// How far through the source, in its frames. For a stream, counted from the front of
    /// what is queued.
    at: f64,
    /// How loud in the left ear and the right, as asked, and as it is now: the one follows
    /// the other over a few milliseconds, so that a change does not click.
    asked: [f32; 2],
    now: [f32; 2],
    pitch: f32,
    looping: bool,
    paused: bool,
    /// The bus it plays into, by its place among the mixer's.
    bus: usize,
}

/// A bus as it runs: its parent (by place; `master`, the first, has itself), how loud as
/// asked and as it is now (eased as a voice is), its effects, and what has been played into
/// it this time.
struct Bus {
    name: String,
    parent: usize,
    asked: f32,
    now: f32,
    effects: Vec<Running>,
    heard: Vec<f32>,
}

/// How quickly a voice's loudness follows what is asked of it: the part of the difference
/// made up in one frame of output.
const FOLLOW: f32 = 0.004;

/// A loudness a frame nearer `asked`: there once it is as near as can be heard, so that one
/// eased to silence comes to nothing, not to ever smaller (and slower) numbers.
fn eased(now: f32, asked: f32) -> f32 {
    let next = now + (asked - now) * FOLLOW;
    if (asked - next).abs() < 1e-6 { asked } else { next }
}

/// A gain as it can be heard: a value that is not a number (from a position that is not one,
/// say) is silence, and none is louder than 16 times.
fn heard_gain(gain: f32) -> f32 {
    if gain.is_finite() { gain.clamp(0.0, 16.0) } else { 0.0 }
}

/// A pitch as it can be played: between a hundredth and 16 times as fast; one that is not a
/// number is the sound as it is.
fn heard_pitch(pitch: f32) -> f32 {
    if pitch.is_nan() { 1.0 } else { pitch.clamp(0.01, 16.0) }
}

pub struct Mixer {
    voices: Vec<Voice>,
    next: u64,
    /// `master` first, then the rest as they are set; and the order they are mixed in, each
    /// before the bus it plays into.
    buses: Vec<Bus>,
    order: Vec<usize>,
    /// How they were last set, and at what rate they were made for it.
    settings: AudioBuses,
    made_at: u32,
    /// How many times the buses have been made: set again, or made for another rate.
    pub(crate) made: u64,
    /// Frames a second the output is asked for at.
    pub(crate) rate: u32,
    /// Everything is this loud, 1 being as it is.
    pub(crate) volume: f32,
    /// Everything is held where it is and nothing is heard, as while an app is put away.
    pub(crate) held: bool,
}

impl Mixer {
    pub(crate) fn new(rate: u32) -> Self {
        let master = Bus { name: MASTER.to_owned(), parent: 0, asked: 1.0, now: 1.0, effects: Vec::new(), heard: Vec::new() };
        Self { voices: Vec::new(), next: 1, buses: vec![master], order: vec![0], settings: AudioBuses::default(), made_at: rate.max(1), made: 0, rate: rate.max(1), volume: 1.0, held: false }
    }

    pub(crate) fn play(&mut self, source: Source, gain: [f32; 2], pitch: f32, looping: bool) -> VoiceId {
        self.play_on(source, gain, pitch, looping, 0)
    }

    /// Plays into the bus at `bus` (from [`bus`](Self::bus)).
    pub(crate) fn play_on(&mut self, source: Source, gain: [f32; 2], pitch: f32, looping: bool, bus: usize) -> VoiceId {
        let id = VoiceId(self.next);
        self.next += 1;
        // A sound begins as loud as it is asked to be: only changes are eased.
        let gain = gain.map(heard_gain);
        let bus = if bus < self.buses.len() { bus } else { 0 };
        self.voices.push(Voice { id, source, at: 0.0, asked: gain, now: gain, pitch: heard_pitch(pitch), looping, paused: false, bus });
        id
    }

    /// The place of the bus called `name` (as the buses' names are taken: trimmed, and cut
    /// short as they are): `master`'s for one that isn't there, or none.
    pub(crate) fn bus(&self, name: &str) -> usize {
        let name = super::bus::plain_name(name);
        self.buses.iter().position(|bus| bus.name == name).unwrap_or(0)
    }

    /// The place of the bus a voice plays into, if it is playing.
    #[cfg(test)]
    pub(crate) fn voice_bus(&self, id: VoiceId) -> Option<usize> {
        self.voices.iter().find(|voice| voice.id == id).map(|voice| voice.bus)
    }

    /// Moves a voice to the bus at `bus`.
    pub(crate) fn set_bus(&mut self, id: VoiceId, bus: usize) {
        let bus = if bus < self.buses.len() { bus } else { 0 };
        if let Some(voice) = self.voice(id) {
            voice.bus = bus;
        }
    }

    /// Sets the buses as `settings` say (taken within reason). A bus kept by its name keeps
    /// what its effects hold (an echo still dying away), and how loud it is now; a sound
    /// playing on a bus no longer there plays on into `master`.
    pub(crate) fn set_buses(&mut self, settings: &AudioBuses) {
        let settings = settings.within_reason();
        let mut old: Vec<Bus> = std::mem::take(&mut self.buses);
        let names: Vec<String> = old.iter().map(|bus| bus.name.clone()).collect();
        let mut taken = |name: &str| old.iter().position(|bus| bus.name == name).map(|at| old.swap_remove(at));
        let master_set = settings.buses.iter().find(|bus| bus.name == MASTER);
        let mut buses = Vec::with_capacity(settings.buses.len() + 1);
        for set in std::iter::once(master_set).chain(settings.buses.iter().filter(|bus| bus.name != MASTER).map(Some)) {
            let name = set.map_or(MASTER, |set| set.name.as_str());
            let was = taken(name);
            let asked = set.map_or(1.0, |set| if set.muted { 0.0 } else { set.volume });
            let (now, was_effects) = was.map_or((asked, Vec::new()), |was| (was.now, was.effects));
            // Each effect keeps what the one in its place held.
            let mut was_effects = was_effects.into_iter();
            let effects = set.map_or(&[][..], |set| set.effects.as_slice()).iter().map(|effect| Running::of(effect, self.rate, was_effects.next()));
            buses.push(Bus { name: name.to_owned(), parent: 0, asked, now, effects: effects.collect(), heard: Vec::new() });
        }
        // Each bus's parent by its name; one that isn't there, or that would bring it round
        // to itself, is `master`.
        for at in 1..buses.len() {
            let parent = settings.buses.iter().find(|set| set.name == buses[at].name).map(|set| set.parent.as_str()).unwrap_or_default();
            buses[at].parent = buses.iter().position(|bus| bus.name == parent).filter(|parent| *parent != at).unwrap_or(0);
        }
        for at in 1..buses.len() {
            let mut up = buses[at].parent;
            for _ in 0..buses.len() {
                if up == 0 || up == at {
                    break;
                }
                up = buses[up].parent;
            }
            if up == at {
                buses[at].parent = 0;
            }
        }
        // Mixed deepest first, so that each is done before the bus it plays into.
        let depth = |mut at: usize| {
            let mut depth = 0;
            while at != 0 && depth <= buses.len() {
                at = buses[at].parent;
                depth += 1;
            }
            depth
        };
        let mut order: Vec<usize> = (0..buses.len()).collect();
        order.sort_by_key(|at| std::cmp::Reverse(depth(*at)));
        // Voices keep their bus by its name.
        for voice in &mut self.voices {
            let name = names.get(voice.bus).map_or(MASTER, String::as_str);
            voice.bus = buses.iter().position(|bus| bus.name == name).unwrap_or(0);
        }
        (self.buses, self.order, self.settings, self.made_at) = (buses, order, settings, self.rate);
        self.made += 1;
    }

    fn voice(&mut self, id: VoiceId) -> Option<&mut Voice> {
        self.voices.iter_mut().find(|voice| voice.id == id)
    }

    pub(crate) fn stop(&mut self, id: VoiceId) {
        self.voices.retain(|voice| voice.id != id);
    }

    pub(crate) fn set_gain(&mut self, id: VoiceId, gain: [f32; 2]) {
        if let Some(voice) = self.voice(id) {
            voice.asked = gain.map(heard_gain);
        }
    }

    pub(crate) fn set_pitch(&mut self, id: VoiceId, pitch: f32) {
        if let Some(voice) = self.voice(id) {
            voice.pitch = heard_pitch(pitch);
        }
    }

    pub(crate) fn set_paused(&mut self, id: VoiceId, paused: bool) {
        if let Some(voice) = self.voice(id) {
            voice.paused = paused;
        }
    }

    pub(crate) fn is_playing(&self, id: VoiceId) -> bool {
        self.voices.iter().any(|voice| voice.id == id)
    }

    pub(crate) fn playing(&self) -> usize {
        self.voices.len()
    }

    /// How many frames a stream has decoded and not yet played, or none if it is not there.
    pub(crate) fn queued(&self, id: VoiceId) -> Option<usize> {
        self.voices.iter().find(|voice| voice.id == id).and_then(|voice| match &voice.source {
            Source::Stream { queue, channels, .. } => Some(queue.len() / channels.max(&1)),
            Source::Memory { .. } => None,
        })
    }

    /// Gives a stream more of its sound, and says whether that is the end of it.
    pub(crate) fn feed(&mut self, id: VoiceId, samples: &[f32], last: bool) {
        if let Some(Source::Stream { queue, ended, .. }) = self.voice(id).map(|voice| &mut voice.source) {
            queue.extend(samples);
            *ended |= last;
        }
    }

    /// Fills `out` with what is playing: frames of `channels` samples, the first two of each
    /// the left ear and the right, any others silent. Each sound plays into its bus, each bus
    /// (through its effects, as loud as it is) into its parent, and `master` out. Sounds that
    /// end in it are let go.
    pub fn mix(&mut self, out: &mut [f32], channels: usize) {
        out.fill(0.0);
        if self.held {
            return;
        }
        // Made again for a rate that has changed (the output opened at its own).
        if self.made_at != self.rate {
            let settings = self.settings.clone();
            self.set_buses(&settings);
        }
        let channels = channels.max(1);
        let frames = out.len() / channels;
        for bus in &mut self.buses {
            bus.heard.clear();
            bus.heard.resize(frames * 2, 0.0);
        }
        let rate = self.rate as f64;
        let buses = &mut self.buses;
        self.voices.retain_mut(|voice| {
            if voice.paused {
                return true;
            }
            let (of, from_rate) = match &voice.source {
                Source::Memory { channels, rate, .. } | Source::Stream { channels, rate, .. } => ((*channels).max(1), *rate as f64),
            };
            let step = voice.pitch as f64 * from_rate / rate;
            let last = buses.len() - 1;
            let into = &mut buses[voice.bus.min(last)].heard;
            for frame in into.as_chunks_mut::<2>().0 {
                let held = match &voice.source {
                    Source::Memory { samples, .. } => samples.len() / of,
                    Source::Stream { queue, .. } => queue.len() / of,
                };
                // A sound that goes round begins again where it ends.
                if voice.looping && held > 0 && matches!(voice.source, Source::Memory { .. }) {
                    voice.at %= held as f64;
                }
                // The two frames of the source that this moment lies between.
                let (first, between) = (voice.at.floor() as usize, voice.at.fract() as f32);
                if first >= held {
                    match &voice.source {
                        Source::Memory { .. } => return false,
                        // A stream that has run dry waits for more, unless there is none.
                        Source::Stream { ended, .. } => {
                            if *ended {
                                return false;
                            }
                            break;
                        }
                    }
                }
                let second = match &voice.source {
                    Source::Memory { .. } if voice.looping => (first + 1) % held,
                    _ => (first + 1).min(held - 1),
                };
                let sample = |at: usize, channel: usize| match &voice.source {
                    Source::Memory { samples, .. } => samples[at * of + channel.min(of - 1)],
                    Source::Stream { queue, .. } => queue[at * of + channel.min(of - 1)],
                };
                for (ear, into) in frame.iter_mut().enumerate() {
                    voice.now[ear] = eased(voice.now[ear], voice.asked[ear]);
                    // One channel is heard in both ears; of two, each ear has its own.
                    let heard = sample(first, ear) * (1.0 - between) + sample(second, ear) * between;
                    *into += heard * voice.now[ear];
                }
                voice.at += step;
                // What a stream has played is let go of.
                if let Source::Stream { queue, .. } = &mut voice.source {
                    let played = voice.at.floor() as usize;
                    if played > 0 {
                        queue.drain(..(played * of).min(queue.len()));
                        voice.at -= played as f64;
                    }
                }
            }
            true
        });
        // Each bus through its effects and as loud as it is, into its parent; `master` last.
        for &at in &self.order {
            let mut heard = std::mem::take(&mut self.buses[at].heard);
            let bus = &mut self.buses[at];
            for effect in &mut bus.effects {
                effect.run(&mut heard);
            }
            for frame in heard.as_chunks_mut::<2>().0 {
                bus.now = eased(bus.now, bus.asked);
                frame[0] *= bus.now;
                frame[1] *= bus.now;
            }
            match at {
                0 => {
                    for (frame, heard) in out.chunks_exact_mut(channels).zip(heard.as_chunks::<2>().0) {
                        match channels {
                            // One speaker: both ears in it, at half each.
                            1 => frame[0] = (heard[0] + heard[1]) * 0.5 * self.volume,
                            _ => {
                                frame[0] = heard[0] * self.volume;
                                frame[1] = heard[1] * self.volume;
                            }
                        }
                    }
                }
                _ => {
                    let parent = bus.parent;
                    for (into, from) in self.buses[parent].heard.iter_mut().zip(&heard) {
                        *into += from;
                    }
                }
            }
            self.buses[at].heard = heard;
        }
        for sample in out.iter_mut() {
            // Nothing that is not a number reaches the speakers, whatever went wrong above.
            *sample = if sample.is_finite() { sample.clamp(-1.0, 1.0) } else { 0.0 };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn memory(samples: &[f32], channels: usize, rate: u32) -> Source {
        Source::Memory { samples: samples.into(), channels, rate }
    }

    #[test]
    fn a_nan_or_endless_voice_does_not_poison_the_mix() {
        let mut mixer = Mixer::new(100);
        let _endless = mixer.play(memory(&[0.5; 10], 1, 100), [1.0, 1.0], f32::INFINITY, true);
        let b = mixer.play(memory(&[0.5; 10], 1, 100), [1.0, 1.0], 1.0, true);
        mixer.set_gain(b, [f32::NAN, f32::NAN]);
        let mut out = [0.0; 40];
        mixer.mix(&mut out, 2);
        assert!(out.iter().all(|s| s.is_finite()), "{out:?}");
        mixer.set_gain(b, [1.0, 1.0]);
        mixer.set_pitch(b, f32::NAN);
        mixer.mix(&mut out, 2);
        assert!(out.iter().all(|s| s.is_finite()), "{out:?}");
        assert!(out.iter().any(|s| *s != 0.0), "heard again once its gain is a number");
    }

    #[test]
    fn a_sound_plays_through_once_and_is_let_go() {
        let mut mixer = Mixer::new(100);
        let voice = mixer.play(memory(&[0.5, 0.25, -0.5, 1.0], 1, 100), [1.0, 0.5], 1.0, false);
        let mut out = [9.0; 12];
        mixer.mix(&mut out, 2);
        // Each of its frames in both ears, as loud as each was asked; then silence.
        assert_eq!(&out[..8], &[0.5, 0.25, 0.25, 0.125, -0.5, -0.25, 1.0, 0.5]);
        assert_eq!(&out[8..], &[0.0; 4]);
        assert!(!mixer.is_playing(voice) && mixer.playing() == 0);
    }

    #[test]
    fn a_looping_sound_goes_round_and_stops_when_told() {
        let mut mixer = Mixer::new(10);
        let voice = mixer.play(memory(&[1.0, 0.0, -1.0], 1, 10), [0.5, 0.5], 1.0, true);
        let mut out = [0.0; 14];
        mixer.mix(&mut out, 2);
        let left: Vec<f32> = out.chunks(2).map(|frame| frame[0]).collect();
        assert_eq!(left, [0.5, 0.0, -0.5, 0.5, 0.0, -0.5, 0.5]);
        assert!(mixer.is_playing(voice));
        mixer.stop(voice);
        mixer.mix(&mut out, 2);
        assert_eq!(out, [0.0; 14]);
    }

    #[test]
    fn a_sound_at_another_rate_or_pitch_is_heard_at_the_right_speed() {
        // A ramp at 50 frames a second, into output at 100: each step takes two frames, the
        // one between them halfway.
        let mut mixer = Mixer::new(100);
        mixer.play(memory(&[0.0, 0.2, 0.4, 0.6], 1, 50), [1.0, 1.0], 1.0, false);
        let mut out = [0.0; 8];
        mixer.mix(&mut out, 1);
        for (heard, wanted) in out.iter().zip([0.0, 0.1, 0.2, 0.3, 0.4, 0.5, 0.6, 0.6]) {
            assert!((heard - wanted).abs() < 1e-6, "{out:?}");
        }
        // Twice the pitch is twice as fast, and so over in half the time.
        let mut mixer = Mixer::new(100);
        let voice = mixer.play(memory(&[0.0, 0.2, 0.4, 0.6], 1, 100), [1.0, 1.0], 2.0, false);
        mixer.mix(&mut out, 1);
        assert_eq!(&out[..3], &[0.0, 0.4, 0.0]);
        assert!(!mixer.is_playing(voice));
    }

    #[test]
    fn two_channels_keep_their_ears_and_sounds_add_up_without_going_over() {
        let mut mixer = Mixer::new(10);
        mixer.play(memory(&[0.25, -0.25, 0.5, -0.5], 2, 10), [1.0, 1.0], 1.0, false);
        mixer.play(memory(&[0.5, 0.75], 1, 10), [1.0, 1.0], 1.0, false);
        let mut out = [0.0; 4];
        mixer.mix(&mut out, 2);
        assert_eq!(out, [0.75, 0.25, 1.0, 0.25], "the second frame's left is held at one");
        // Everything is as loud as the mixer's volume says.
        let mut quiet = Mixer::new(10);
        quiet.volume = 0.5;
        quiet.play(memory(&[1.0], 1, 10), [1.0, 1.0], 1.0, false);
        quiet.mix(&mut out[..2], 2);
        assert_eq!(&out[..2], &[0.5, 0.5]);
    }

    #[test]
    fn loudness_asked_for_later_is_come_to_without_a_jump() {
        let mut mixer = Mixer::new(1000);
        let voice = mixer.play(memory(&[1.0; 4000], 1, 1000), [1.0, 1.0], 1.0, false);
        mixer.set_gain(voice, [0.0, 1.0]);
        let mut out = [0.0; 4000];
        mixer.mix(&mut out, 2);
        let left: Vec<f32> = out.chunks(2).map(|frame| frame[0]).collect();
        assert!(left[0] > 0.99 && left[1999] < 0.01);
        assert!(left.windows(2).all(|pair| pair[1] <= pair[0] && pair[0] - pair[1] < 0.005));
        assert!(out.chunks(2).all(|frame| frame[1] == 1.0));
    }

    #[test]
    fn a_stream_plays_what_it_is_given_waits_for_more_and_ends() {
        let mut mixer = Mixer::new(10);
        let voice = mixer.play(Source::Stream { queue: VecDeque::new(), channels: 1, rate: 10, ended: false }, [1.0, 1.0], 1.0, false);
        let mut out = [0.0; 4];
        mixer.mix(&mut out, 1);
        assert!(out == [0.0; 4] && mixer.is_playing(voice), "nothing yet, and it waits");
        mixer.feed(voice, &[0.25, 0.5, 0.75], false);
        assert_eq!(mixer.queued(voice), Some(3));
        mixer.mix(&mut out[..2], 1);
        assert_eq!(&out[..2], &[0.25, 0.5]);
        assert_eq!(mixer.queued(voice), Some(1), "what was played is let go of");
        mixer.feed(voice, &[1.0], true);
        mixer.mix(&mut out, 1);
        assert_eq!(out, [0.75, 1.0, 0.0, 0.0]);
        assert!(!mixer.is_playing(voice), "its end reached, it is gone");
    }

    #[test]
    fn everything_held_is_silent_and_goes_on_from_where_it_was() {
        let mut mixer = Mixer::new(10);
        mixer.play(memory(&[0.25, 0.5], 1, 10), [1.0, 1.0], 1.0, false);
        let mut out = [0.0; 1];
        mixer.mix(&mut out, 1);
        mixer.held = true;
        out = [9.0];
        mixer.mix(&mut out, 1);
        assert_eq!((out, mixer.playing()), ([0.0], 1));
        mixer.held = false;
        mixer.mix(&mut out, 1);
        assert_eq!(out, [0.5]);
    }

    #[test]
    fn a_paused_sound_keeps_its_place() {
        let mut mixer = Mixer::new(10);
        let voice = mixer.play(memory(&[0.25, 0.5], 1, 10), [1.0, 1.0], 1.0, false);
        let mut out = [0.0; 1];
        mixer.mix(&mut out, 1);
        mixer.set_paused(voice, true);
        mixer.mix(&mut out, 1);
        assert_eq!(out, [0.0]);
        mixer.set_paused(voice, false);
        mixer.mix(&mut out, 1);
        assert_eq!(out, [0.5]);
    }

    fn buses(list: Vec<crate::audio::AudioBus>) -> AudioBuses {
        AudioBuses { buses: list }
    }

    /// The left ear of what is heard.
    fn left(mixer: &mut Mixer, frames: usize) -> Vec<f32> {
        let mut out = vec![0.0; frames * 2];
        mixer.mix(&mut out, 2);
        out.chunks(2).map(|frame| frame[0]).collect()
    }

    #[test]
    fn a_sound_on_a_bus_is_as_loud_as_its_bus_and_every_bus_it_plays_into() {
        use crate::audio::AudioBus;
        let mut mixer = Mixer::new(10);
        mixer.set_buses(&buses(vec![
            AudioBus::new("sounds").with_volume(0.5),
            AudioBus::new("steps").into_bus("sounds").with_volume(0.5),
            AudioBus::new("master").with_volume(0.5),
            AudioBus::new("music").with_volume(0.25),
        ]));
        let steps = mixer.bus("steps");
        mixer.play_on(memory(&[1.0; 4000], 1, 10), [1.0, 1.0], 1.0, false, steps);
        // `master` was there already, and comes to its new loudness without a jump.
        let heard = left(&mut mixer, 4000);
        assert!(heard[0] > 0.2 && (heard[3999] - 0.125).abs() < 1e-3, "a half of a half of a half: {} {}", heard[0], heard[3999]);
        let mut mixer = Mixer::new(10);
        mixer.set_buses(&buses(vec![AudioBus::new("music").with_volume(0.25)]));
        let music = mixer.bus("music");
        let voice = mixer.play_on(memory(&[1.0; 8], 1, 10), [1.0, 1.0], 1.0, false, music);
        assert_eq!(left(&mut mixer, 1), [0.25]);
        // Moved to master: as loud as it is.
        mixer.set_bus(voice, mixer.bus("nothing called this"));
        assert_eq!(left(&mut mixer, 1), [1.0]);
        // A bus muted is silent, after a moment's easing.
        mixer.set_bus(voice, music);
        mixer.set_buses(&buses(vec![AudioBus { muted: true, ..AudioBus::new("music") }]));
        let mut out = vec![0.0; 4000];
        mixer.play_on(memory(&[1.0; 4000], 1, 10), [1.0, 1.0], 1.0, false, music);
        mixer.mix(&mut out, 1);
        assert!(out[0] > 0.0 && out[3999].abs() < 1e-3, "{} {}", out[0], out[3999]);
    }

    #[test]
    fn buses_that_go_round_or_name_none_play_into_master() {
        use crate::audio::AudioBus;
        let mut mixer = Mixer::new(10);
        mixer.set_buses(&buses(vec![
            AudioBus::new("a").into_bus("b").with_volume(0.5),
            AudioBus::new("b").into_bus("a").with_volume(0.5),
            AudioBus::new("c").into_bus("c"),
            AudioBus::new("d").into_bus("nowhere"),
        ]));
        for name in ["a", "b", "c", "d"] {
            let at = mixer.bus(name);
            assert_ne!(at, 0, "{name} is made");
            let mut up = mixer.buses[at].parent;
            for _ in 0..10 {
                up = mixer.buses[up].parent;
            }
            assert_eq!(up, 0, "{name} comes to master");
        }
        // Every bus is mixed before the one it plays into.
        for (place, &at) in mixer.order.iter().enumerate() {
            if at != 0 {
                let parent = mixer.buses[at].parent;
                assert!(mixer.order.iter().position(|&known| known == parent).unwrap() > place);
            }
        }
        assert_eq!(*mixer.order.last().unwrap(), 0);
        // A sound plays on through what can be heard of both.
        let a = mixer.bus("a");
        mixer.play_on(memory(&[1.0; 4], 1, 10), [1.0, 1.0], 1.0, false, a);
        let heard = left(&mut mixer, 1);
        assert!(heard[0] > 0.0 && heard[0] <= 0.5, "{heard:?}");
    }

    #[test]
    fn sounds_keep_their_bus_by_its_name_when_buses_are_set_again() {
        use crate::audio::AudioBus;
        let mut mixer = Mixer::new(10);
        mixer.set_buses(&buses(vec![AudioBus::new("x"), AudioBus::new("music").with_volume(0.5)]));
        let voice = mixer.play_on(memory(&[1.0; 8], 1, 10), [1.0, 1.0], 1.0, false, mixer.bus("music"));
        // Set again in another order, and `x` gone: still on `music`.
        mixer.set_buses(&buses(vec![AudioBus::new("music").with_volume(0.5), AudioBus::new("y")]));
        assert_eq!(mixer.voices.iter().find(|known| known.id == voice).unwrap().bus, mixer.bus("music"));
        assert_eq!(left(&mut mixer, 1), [0.5]);
        // `music` gone: on master.
        mixer.set_buses(&buses(vec![AudioBus::new("y")]));
        assert_eq!(mixer.voices.iter().find(|known| known.id == voice).unwrap().bus, 0);
        // Asked for on a bus past those there are: master.
        let stray = mixer.play_on(memory(&[1.0], 1, 10), [1.0, 1.0], 1.0, false, 99);
        assert_eq!(mixer.voices.iter().find(|known| known.id == stray).unwrap().bus, 0);
    }

    #[test]
    fn a_low_pass_keeps_what_is_low_and_a_high_pass_what_is_high() {
        use crate::audio::{AudioBus, AudioEffect};
        // The highest a rate can carry (each frame the other way) and the lowest (all one way).
        let high: Vec<f32> = (0..2000).map(|at| if at % 2 == 0 { 0.5 } else { -0.5 }).collect();
        let low = vec![0.5; 2000];
        let heard = |effect: AudioEffect, samples: &[f32]| {
            let mut mixer = Mixer::new(1000);
            mixer.set_buses(&buses(vec![AudioBus::new("fx").with_effect(effect)]));
            mixer.play_on(memory(samples, 1, 1000), [1.0, 1.0], 1.0, false, mixer.bus("fx"));
            let all = left(&mut mixer, 2000);
            // How loud, once it has settled.
            all[1000..].iter().map(|sample| sample.abs()).fold(0.0f32, f32::max)
        };
        let low_pass = AudioEffect::LowPass { cutoff: 20.0 };
        assert!(heard(low_pass.clone(), &high) < 0.05, "{}", heard(low_pass.clone(), &high));
        assert!(heard(low_pass, &low) > 0.49);
        let high_pass = AudioEffect::HighPass { cutoff: 20.0 };
        assert!(heard(high_pass.clone(), &high) > 0.4);
        assert!(heard(high_pass, &low) < 0.01);
    }

    #[test]
    fn an_echo_is_heard_after_its_delay_and_dies_away() {
        use crate::audio::{AudioBus, AudioEffect};
        let mut mixer = Mixer::new(100);
        mixer.set_buses(&buses(vec![AudioBus::new("hall").with_effect(AudioEffect::Echo { delay: 0.1, feedback: 0.5, mix: 0.5 })]));
        mixer.play_on(memory(&[1.0], 1, 100), [1.0, 1.0], 1.0, false, mixer.bus("hall"));
        let heard = left(&mut mixer, 40);
        assert_eq!(heard[0], 1.0);
        assert!(heard[1..10].iter().all(|sample| *sample == 0.0));
        assert_eq!((heard[10], heard[20], heard[30]), (0.5, 0.25, 0.125), "{heard:?}");
        // Set again with the same delay, its echo goes on; with a feedback past reason, it
        // still dies away.
        mixer.set_buses(&buses(vec![AudioBus::new("hall").with_effect(AudioEffect::Echo { delay: 0.1, feedback: 7.0, mix: 1.0 })]));
        let later = left(&mut mixer, 2000);
        assert!(later[0] > 0.0, "what it held is kept");
        assert!(later[1900..].iter().all(|sample| sample.abs() < 1e-3), "it dies away");
    }

    #[test]
    fn buses_past_reason_are_taken_within_it() {
        use crate::audio::{AudioBus, AudioEffect, LONGEST_DELAY, MOST_BUSES, MOST_EFFECTS};
        let mut many: Vec<AudioBus> = (0..200).map(|at| AudioBus::new(format!("b{at}"))).collect();
        many.insert(0, AudioBus { volume: f32::NAN, ..AudioBus::new("b0") });
        many[1].effects = vec![AudioEffect::Echo { delay: 1e9, feedback: f32::INFINITY, mix: -3.0 }; 50];
        many.push(AudioBus::new(" "));
        let taken = buses(many).within_reason();
        assert_eq!(taken.buses.len(), MOST_BUSES);
        assert_eq!(taken.buses[0].volume, 0.0, "the first of a name is it; no number is silence");
        assert_eq!(taken.buses.iter().filter(|bus| bus.name == "b0").count(), 1);
        assert!(taken.buses.iter().all(|bus| !bus.name.trim().is_empty()));
        let mixer = &mut Mixer::new(48_000);
        let long = buses(vec![AudioBus::new("x").with_effect(AudioEffect::Echo { delay: 1e9, feedback: f32::INFINITY, mix: -3.0 }); 1]);
        assert_eq!(long.within_reason().buses[0].effects[0], AudioEffect::Echo { delay: LONGEST_DELAY, feedback: 0.0, mix: 0.0 });
        let crowded = buses(vec![AudioBus { effects: vec![AudioEffect::LowPass { cutoff: f32::NAN }; 50], ..AudioBus::new("x") }]);
        assert_eq!(crowded.within_reason().buses[0].effects.len(), MOST_EFFECTS);
        // Every bus full of the longest echoes: only so much echo is kept, all told.
        let echoing: Vec<AudioBus> = (0..MOST_BUSES).map(|at| AudioBus { effects: vec![AudioEffect::Echo { delay: LONGEST_DELAY, feedback: 0.5, mix: 0.5 }; MOST_EFFECTS], ..AudioBus::new(format!("e{at}")) }).collect();
        let kept: f32 = buses(echoing)
            .within_reason()
            .buses
            .iter()
            .flat_map(|bus| &bus.effects)
            .map(|effect| match effect {
                AudioEffect::Echo { delay, .. } => *delay,
                _ => 0.0,
            })
            .sum();
        assert!(kept > 0.0 && kept <= crate::audio::MOST_ECHO, "{kept}");
        // Set as they are: the mixer takes them within reason, and an echo's line is no
        // longer than the longest delay.
        mixer.set_buses(&long);
        match &mixer.buses[mixer.bus("x")].effects[0] {
            Running::Echo { line, .. } => assert_eq!(line.len(), (LONGEST_DELAY * 48_000.0) as usize),
            _ => panic!("not an echo"),
        }
        // And made again for another rate.
        mixer.rate = 100;
        let mut out = [0.0; 2];
        mixer.mix(&mut out, 2);
        match &mixer.buses[mixer.bus("x")].effects[0] {
            Running::Echo { line, .. } => assert_eq!(line.len(), (LONGEST_DELAY * 100.0) as usize),
            _ => panic!("not an echo"),
        }
    }

    /// Set again as it was, every effect of a bus keeps what it held: an echo late in a bus's
    /// list goes on dying away.
    #[test]
    fn every_effect_of_a_bus_set_again_keeps_what_it_held() {
        use crate::audio::{AudioBus, AudioEffect};
        let hall = buses(vec![AudioBus::new("hall")
            .with_effect(AudioEffect::LowPass { cutoff: 20_000.0 })
            .with_effect(AudioEffect::HighPass { cutoff: 10.0 })
            .with_effect(AudioEffect::Echo { delay: 0.1, feedback: 0.0, mix: 1.0 })]);
        let mut mixer = Mixer::new(100);
        mixer.set_buses(&hall);
        mixer.play_on(memory(&[1.0], 1, 100), [1.0, 1.0], 1.0, false, mixer.bus("hall"));
        let first = left(&mut mixer, 3);
        mixer.set_buses(&hall);
        let then = left(&mut mixer, 12);
        assert!(first[0] > 0.5, "{first:?}");
        assert!(then[7].abs() > 0.3, "the echo, ten frames on, is still to come: {then:?}");
    }

    /// A bus or a sound eased to silence comes to nothing, not to ever smaller numbers that
    /// are slow to work with.
    #[test]
    fn what_is_eased_to_silence_comes_to_nothing() {
        use crate::audio::AudioBus;
        let mut mixer = Mixer::new(1000);
        mixer.set_buses(&buses(vec![AudioBus::new("quiet")]));
        let voice = mixer.play_on(memory(&[1.0; 10], 1, 1000), [1.0, 1.0], 1.0, true, mixer.bus("quiet"));
        mixer.set_buses(&buses(vec![AudioBus { muted: true, ..AudioBus::new("quiet") }]));
        mixer.set_gain(voice, [0.0, 0.0]);
        left(&mut mixer, 6000);
        assert_eq!(mixer.buses[mixer.bus("quiet")].now, 0.0);
        assert_eq!(mixer.voices[0].now, [0.0, 0.0]);
        assert_eq!(eased(0.5, 0.5), 0.5);
        assert!(eased(1.0, 0.0) < 1.0);
    }

    /// A bus is found by its name as the buses' names are taken (trimmed, cut short).
    #[test]
    fn a_bus_is_found_by_its_name_as_names_are_taken() {
        use crate::audio::AudioBus;
        let long = "n".repeat(300);
        let mut mixer = Mixer::new(10);
        mixer.set_buses(&buses(vec![AudioBus::new(" music "), AudioBus::new(long.clone())]));
        assert_ne!(mixer.bus("music"), 0);
        assert_eq!(mixer.bus(" music"), mixer.bus("music"));
        assert_ne!(mixer.bus(&long), 0);
    }
}
