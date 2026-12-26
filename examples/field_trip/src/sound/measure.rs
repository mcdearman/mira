//! Looking at a sound by numbers, for whoever cannot listen to it: how loud, how high, and
//! whether a loop joins. And writing sounds out as files, for whoever can.

use std::collections::HashMap;
use std::f32::consts::TAU;
use std::path::Path;

use anyhow::Context;

use mira::prelude::{Assets, Sound, Vec3};

use super::{
    board::{Board, Ear},
    made,
    synth::RATE,
    Heard, Shot, Siren, SirenKind, Sounds,
};

pub fn peak(samples: &[f32]) -> f32 {
    samples.iter().fold(0.0, |most, sample| sample.abs().max(most))
}

pub fn rms(samples: &[f32]) -> f32 {
    (samples.iter().map(|sample| (*sample as f64).powi(2)).sum::<f64>() / samples.len().max(1) as f64).sqrt() as f32
}

/// The most in each hundredth of a second: what the mixer goes by to know how much room a
/// sound is about to take.
pub fn envelope(samples: &[f32]) -> Vec<f32> {
    samples.chunks(RATE as usize / 100).map(peak).collect()
}

/// A Fourier transform in place, of a power of two of real and imaginary parts.
fn transform(re: &mut [f32], im: &mut [f32]) {
    let n = re.len();
    assert!(n.is_power_of_two() && im.len() == n);
    let mut to = 0;
    for from in 1..n {
        let mut bit = n >> 1;
        while to & bit != 0 {
            to ^= bit;
            bit >>= 1;
        }
        to |= bit;
        if from < to {
            re.swap(from, to);
            im.swap(from, to);
        }
    }
    let mut size = 2;
    while size <= n {
        let half = size / 2;
        let turns: Vec<(f32, f32)> = (0..half).map(|k| (-TAU * k as f32 / size as f32).sin_cos()).collect();
        for start in (0..n).step_by(size) {
            for (k, (sin, cos)) in turns.iter().enumerate() {
                let (a, b) = (start + k, start + k + half);
                let (x, y) = (re[b] * cos - im[b] * sin, re[b] * sin + im[b] * cos);
                (re[b], im[b]) = (re[a] - x, im[a] - y);
                re[a] += x;
                im[a] += y;
            }
        }
        size *= 2;
    }
}

/// How much sound there is at each pitch, averaged over the whole: `size / 2` steps from
/// nought to half the rate.
pub fn spectrum(samples: &[f32], size: usize) -> Vec<f32> {
    let mut sum = vec![0.0; size / 2];
    let starts: Vec<usize> = (0..samples.len().max(size) - size + 1).step_by(size / 2).collect();
    for start in &starts {
        let mut re: Vec<f32> = (0..size)
            .map(|at| samples.get(start + at).copied().unwrap_or(0.0) * (0.5 - 0.5 * (TAU * at as f32 / size as f32).cos()))
            .collect();
        let mut im = vec![0.0; size];
        transform(&mut re, &mut im);
        for (sum, (re, im)) in sum.iter_mut().zip(re.iter().zip(&im)) {
            *sum += re * re + im * im;
        }
    }
    sum.iter().map(|sum| sum / starts.len() as f32).collect()
}

const SPECTRUM: usize = 4096;

/// The pitch a spectrum's step stands for.
pub fn hertz(step: usize, size: usize) -> f32 {
    step as f32 * RATE as f32 / size as f32
}

/// Where the middle of the sound's power lies in pitch, in hertz: dull or bright.
pub fn centroid(samples: &[f32]) -> f32 {
    let spectrum = spectrum(samples, SPECTRUM);
    let (mut sum, mut all) = (0.0, 1e-20);
    for (step, power) in spectrum.iter().enumerate() {
        sum += power * hertz(step, SPECTRUM);
        all += power;
    }
    sum / all
}

/// How loud it is to an ear, which hears little of what is very low (the A curve), as an RMS.
pub fn loudness(samples: &[f32]) -> f32 {
    let spectrum = spectrum(samples, SPECTRUM);
    let (mut heard, mut all) = (0.0, 1e-20);
    for (step, power) in spectrum.iter().enumerate() {
        let f2 = hertz(step, SPECTRUM).powi(2);
        let weight = 1.2589 * 12_194f32.powi(2) * f2 * f2
            / ((f2 + 20.6f32.powi(2)) * ((f2 + 107.7f32.powi(2)) * (f2 + 737.9f32.powi(2))).sqrt() * (f2 + 12_194f32.powi(2)));
        heard += power * weight * weight;
        all += power;
    }
    rms(samples) * (heard / all).sqrt()
}

/// How sharply a loop turns where its end meets its beginning, against how sharply it turns
/// anywhere else but its hundred sharpest places a second: over 1, the join could be heard.
pub fn join(samples: &[f32]) -> f32 {
    let n = samples.len();
    let bend = |at: usize| (samples[(at + 1) % n] - 2.0 * samples[at % n] + samples[(at + n - 1) % n]).abs();
    let mut bends: Vec<f32> = (2..n - 2).map(bend).collect();
    bends.sort_by(f32::total_cmp);
    let usual = bends[(bends.len() - 1).saturating_sub(n * 100 / RATE as usize)];
    bend(n - 1).max(bend(0)) / usual.max(1e-9)
}

/// How much of `hertz` is in a sound, as the size of a sine that would give as much.
#[cfg(test)]
pub fn tone(samples: &[f32], hertz: f32) -> f32 {
    let (mut re, mut im) = (0.0f64, 0.0f64);
    let n = samples.len();
    for (at, sample) in samples.iter().enumerate() {
        let window = 1.0 - (TAU * at as f32 / n as f32).cos();
        let (sin, cos) = (std::f64::consts::TAU * hertz as f64 * at as f64 / RATE as f64).sin_cos();
        re += (sample * window) as f64 * cos;
        im += (sample * window) as f64 * sin;
    }
    (2.0 * (re * re + im * im).sqrt() / n as f64) as f32
}

/// The pitch of a sound that has one, between two bounds, by how far on it is most like
/// itself.
#[cfg(test)]
pub fn pitch(samples: &[f32], low: f32, high: f32) -> f32 {
    let like = |lag: usize| {
        let (a, b) = (&samples[..samples.len() - lag], &samples[lag..]);
        let sum: f32 = a.iter().zip(b).map(|(a, b)| a * b).sum();
        sum / (rms(a) * rms(b) * a.len() as f32).max(1e-9)
    };
    let (short, long) = ((RATE as f32 / high) as usize, (RATE as f32 / low) as usize);
    let likes: Vec<f32> = (short..=long).map(like).collect();
    let most = likes.iter().copied().fold(0.0, f32::max);
    // It is as like itself two turns on as one: the first is the pitch.
    let turning = |at: usize| likes[at] > most * 0.93 && likes.get(at + 1).is_none_or(|next| *next <= likes[at]);
    let best = (0..likes.len()).find(|at| turning(*at)).unwrap_or(0);
    RATE as f32 / (short + best) as f32
}

/// Mixes a [`Board`] as the engine does (each voice eased to its loudness over a few
/// milliseconds, begun at once at the loudness it has first), for the tests and for writing
/// out what a drive sounds like. What it makes is not held within 1, so that whether it
/// would have been can be seen.
#[derive(Default)]
pub struct Desk {
    /// By voice: how far through its sound, and how loud in each ear now.
    playing: HashMap<u64, (f64, [f32; 2])>,
}

impl Desk {
    /// Adds `seconds` more to `out`: left and right, one after the other.
    pub fn mix(&mut self, board: &Board, sounds: &Sounds, assets: &Assets<Sound>, seconds: f32, out: &mut Vec<f32>) {
        let from = out.len();
        out.resize(from + (seconds * RATE as f32).round() as usize * 2, 0.0);
        self.playing.retain(|number, _| board.voices.iter().any(|voice| voice.number == *number));
        for voice in &board.voices {
            let across = (voice.pan.clamp(-1.0, 1.0) + 1.0) * std::f32::consts::FRAC_PI_4;
            let asked = [across.cos(), across.sin()].map(|ear| ear * voice.out * std::f32::consts::SQRT_2);
            let Some(sound) = assets.get(sounds.clips[voice.clip].sound) else { continue };
            let n = sound.samples.len();
            let round = !matches!(voice.part, super::board::Part::Once(_));
            let (at, now) = self.playing.entry(voice.number).or_insert((0.0, asked));
            for frame in out[from..].as_chunks_mut::<2>().0 {
                if round {
                    *at %= n as f64;
                }
                let (first, part) = (*at as usize, at.fract() as f32);
                if first >= n {
                    break;
                }
                let next = if round { (first + 1) % n } else { (first + 1).min(n - 1) };
                let heard = sound.samples[first] * (1.0 - part) + sound.samples[next] * part;
                for ear in 0..2 {
                    now[ear] += (asked[ear] - now[ear]) * 0.004;
                    frame[ear] += heard * now[ear];
                }
                *at += voice.pitch as f64;
            }
        }
    }
}

/// A WAV file of 16-bit samples.
pub fn write_wav(path: &Path, channels: u16, samples: &[f32]) -> anyhow::Result<()> {
    let length = samples.len() as u32 * 2;
    let mut file = Vec::with_capacity(44 + length as usize);
    file.extend(b"RIFF");
    file.extend((36 + length).to_le_bytes());
    file.extend(b"WAVEfmt ");
    file.extend(16u32.to_le_bytes());
    file.extend(1u16.to_le_bytes());
    file.extend(channels.to_le_bytes());
    file.extend(RATE.to_le_bytes());
    file.extend((RATE * channels as u32 * 2).to_le_bytes());
    file.extend((channels * 2).to_le_bytes());
    file.extend(16u16.to_le_bytes());
    file.extend(b"data");
    file.extend(length.to_le_bytes());
    file.extend(samples.iter().flat_map(|sample| ((sample.clamp(-1.0, 1.0) * 32_767.0).round() as i16).to_le_bytes()));
    std::fs::write(path, file).with_context(|| format!("writing {}", path.display()))
}

/// `field_trip sounds <folder>`: every sound as a file, and a table of what each is like.
pub fn write_all(folder: &Path) -> anyhow::Result<()> {
    std::fs::create_dir_all(folder).with_context(|| format!("making {}", folder.display()))?;
    let began = std::time::Instant::now();
    let all = made::make_all();
    println!("{} sounds made in {:.2} s\n", all.len(), began.elapsed().as_secs_f32());
    println!("{:<16} {:>7} {:>6} {:>6} {:>6} {:>8} {:>5}", "", "seconds", "peak", "rms", "loud", "centroid", "join");
    for one in &all {
        let samples = &one.samples;
        let join = if one.looping { format!("{:.2}", join(samples)) } else { String::new() };
        println!(
            "{:<16} {:>7.2} {:>6.3} {:>6.3} {:>6.3} {:>8.0} {:>5}",
            one.name,
            samples.len() as f32 / RATE as f32,
            peak(samples),
            rms(samples),
            loudness(samples),
            centroid(samples),
            join
        );
        write_wav(&folder.join(format!("{}.wav", one.name)), 1, samples)?;
    }

    let mut assets = Assets::default();
    let sounds = Sounds::make(&mut assets);
    let (mut board, mut desk, mut out) = (Board::default(), Desk::default(), Vec::new());
    let ear = Ear { at: Vec3::new(0.0, 4.0, 12.0), right: Vec3::X };
    println!("\n{:<6} {:>6} {:>6} {:>6} {:>7} {:>6}", "chase", "peak", "rms", "loud", "voices", "kept");
    for second in 0..DRIVE {
        let from = out.len();
        for frame in 0..60 {
            let (heard, shots) = a_drive(second as f32 + frame as f32 / 60.0);
            board.step(1.0 / 60.0, Some(&heard), &shots, ear, &sounds);
            desk.mix(&board, &sounds, &assets, 1.0 / 60.0, &mut out);
        }
        let left: Vec<f32> = out[from..].iter().step_by(2).copied().collect();
        println!("{second:<6} {:>6.3} {:>6.3} {:>6.3} {:>7} {:>6.2}", peak(&out[from..]), rms(&left), loudness(&left), board.voices.len(), board.kept());
    }
    write_wav(&folder.join("chase.wav"), 2, &out)
}

/// How long [`a_drive`] is, in seconds.
const DRIVE: usize = 44;

/// A short chase that has a little of everything in it, to hear how it all sits together:
/// how things are `t` seconds in, and what happens then.
fn a_drive(t: f32) -> (Heard, Vec<(Shot, Vec3, f32)>) {
    let during = |from: f32, to: f32| t >= from && t < to;
    let up = |from: f32, to: f32| ((t - from) / (to - from)).clamp(0.0, 1.0);
    let field = during(16.0, 25.0);
    let dead = t >= 38.0;
    let speed = 24.0 * up(2.0, 14.0) * if field { 0.6 } else { 1.0 } * (1.0 - up(33.5, 38.0));
    // Three gears, taken as the speed comes.
    let engine = if t < 2.0 { 0.0 } else { 0.25 + 0.65 * (speed / 8.01).fract() };
    let far = |id: u32| Vec3::new([-6.0, 7.0, -14.0, 11.0, 3.0][id as usize], 0.0, 100.0 - 85.0 * up(5.0 + 2.5 * id as f32, 12.0 + 2.5 * id as f32));
    let sirens = (0..5)
        .filter(|id| t > 4.0 + 2.0 * *id as f32)
        .map(|id| Siren { id, at: far(id), kind: if id == 4 { SirenKind::Armour } else if (t / 7.0 + id as f32 * 0.5) % 2.0 < 1.0 { SirenKind::Wail } else { SirenKind::Yelp }, engine: 0.35 + 0.4 * (t * 0.37 + id as f32).sin().abs() })
        .collect();
    let heard = Heard {
        throttle: if during(2.0, 33.5) { if (t * 0.5).fract() < 0.12 { 0.1 } else { 0.95 } } else { 0.0 },
        engine,
        speed,
        on_road: if field { 0.0 } else { 1.0 },
        slip: if during(14.5, 16.0) || during(26.0, 27.5) { 0.9 } else { 0.1 },
        flats: if t > 30.0 { 2 } else { 0 },
        grind: if during(34.0, 38.0) { 0.9 } else { 0.0 },
        horn: during(12.0, 13.2),
        jet: during(9.0, 11.5),
        engine_dead: dead,
        rotor: up(18.0, 22.0) * 0.7,
        paused: t > 42.0,
        sirens,
    };
    let near = Vec3::new(3.0, 0.0, 6.0);
    let happens = [
        (0.2, Shot::BellStart, 1.0),
        (1.6, Shot::AirBrake, 1.0),
        (3.2, Shot::Radio, 1.0),
        (8.0, Shot::TookNitro, 1.0),
        (13.6, Shot::PoliceHorn, 1.0),
        (15.0, Shot::HeavyCrash, 0.9),
        (15.05, Shot::Glass, 0.8),
        (16.2, Shot::WoodSnap, 1.0),
        (17.4, Shot::Landing, 1.0),
        (20.0, Shot::LightCrash, 1.0),
        (20.8, Shot::TookTyres, 1.0),
        (22.5, Shot::HeavyCrash, 1.0),
        (24.0, Shot::Held, 1.0),
        (24.6, Shot::TookBlade, 1.0),
        (26.0, Shot::Thrown, 1.0),
        (28.0, Shot::Gun, 1.0),
        (28.02, Shot::BulletPass, 1.0),
        (28.6, Shot::Gun, 1.0),
        (28.65, Shot::BulletMetal, 1.0),
        (29.2, Shot::Gun, 1.0),
        (29.25, Shot::BulletMetal, 1.0),
        (30.0, Shot::TyreBurst, 1.0),
        (33.9, Shot::HeavyCrash, 1.0),
        (33.95, Shot::Glass, 1.0),
        (34.1, Shot::Landing, 1.0),
        (38.5, Shot::BellEnd, 1.0),
    ];
    let now = happens.iter().filter(|(at, ..)| during(*at, at + 0.9999 / 60.0)).map(|(_, shot, loud)| (*shot, near, *loud)).collect();
    (heard, now)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(hertz: f32, size: f32, seconds: f32) -> Vec<f32> {
        (0..(seconds * RATE as f32) as usize).map(|at| (TAU * hertz * at as f32 / RATE as f32).sin() * size).collect()
    }

    /// The measures say what is known of a plain sine; the tests of the sounds rest on them.
    #[test]
    fn a_sine_measures_as_it_should() {
        let sine = sine(1000.0, 0.5, 1.0);
        assert!((peak(&sine) - 0.5).abs() < 1e-3);
        assert!((rms(&sine) - 0.5 / 2f32.sqrt()).abs() < 1e-3);
        assert!((loudness(&sine) - rms(&sine)).abs() < 0.01, "the curve is 1 at 1 kHz: {}", loudness(&sine));
        assert!((centroid(&sine) - 1000.0).abs() < 60.0, "{}", centroid(&sine));
        assert!((tone(&sine, 1000.0) - 0.5).abs() < 0.01 && tone(&sine, 1200.0) < 0.01);
        assert!((pitch(&sine, 700.0, 1400.0) - 1000.0).abs() < 12.0);
    }

    #[test]
    fn a_low_sound_is_less_loud_to_an_ear() {
        assert!(loudness(&sine(50.0, 0.5, 1.0)) < 0.05 * loudness(&sine(1000.0, 0.5, 1.0)));
    }

    #[test]
    fn a_loop_cut_short_is_heard_to_click() {
        let whole = sine(100.0, 0.5, 1.0);
        assert!(join(&whole) < 1.1, "{}", join(&whole));
        assert!(join(&whole[..RATE as usize - 120]) > 10.0);
    }

    #[test]
    fn a_written_sound_reads_back() {
        let path = std::env::temp_dir().join(format!("field_trip_{}.wav", std::process::id()));
        write_wav(&path, 1, &[0.0, 0.5, -0.5]).unwrap();
        let read = mira::audio::Sound::load(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        assert_eq!((read.rate, read.channels, read.samples.len()), (RATE, 1, 3));
        assert!((read.samples[1] - 0.5).abs() < 1e-3);
    }
}
