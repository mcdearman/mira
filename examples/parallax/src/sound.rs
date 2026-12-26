//! Every sound, worked out sample by sample when the demo starts: wind, water, larks, the
//! hall's hum, footsteps, the door, and the ship under way, which is bowed glass, one bowl
//! after another, over rushing air.

use mira::audio::Sound;

use crate::{
    noise::{lerp, on_every_core, smoothstep, Dice},
    shapes::{PI, TAU},
    worlds::Underfoot,
};

pub const RATE: u32 = 44_100;

/// How long the ship is under way, and when in that it sets down.
pub const VOYAGE: f32 = 14.0;
pub const LANDS: f32 = 11.2;

/// Samples for the left ear and the right.
type Pair = [Vec<f32>; 2];

fn seconds(t: f32) -> usize {
    (t * RATE as f32) as usize
}

fn white(dice: &mut Dice) -> f32 {
    dice.unit() * 2.0 - 1.0
}

/// A filter that lets through what is near one pitch.
#[derive(Clone, Copy, Default)]
struct Band {
    low: f32,
    band: f32,
}

impl Band {
    /// `hertz` in the middle; `narrow` from 0, sharp, to 2, wide.
    fn pass(&mut self, input: f32, hertz: f32, narrow: f32) -> f32 {
        let f = 2.0 * (PI * (hertz / RATE as f32).min(0.16)).sin();
        let high = input - self.low - narrow * self.band;
        self.band += f * high;
        self.low += f * self.band;
        self.band
    }
}

/// Lets through what is below a pitch.
#[derive(Clone, Copy, Default)]
struct Low(f32);

impl Low {
    fn pass(&mut self, input: f32, hertz: f32) -> f32 {
        self.0 += (input - self.0) * (1.0 - (-TAU * hertz / RATE as f32).exp());
        self.0
    }
}

/// A slow line that wanders between -1 and 1 and is where it began after `count` samples.
fn wander(dice: &mut Dice, count: usize, turns: usize) -> impl Fn(usize) -> f32 {
    let waves: Vec<(f32, f32, f32)> = (1..=turns).map(|k| (k as f32, dice.unit() * TAU, dice.between(0.4, 1.0) / (k as f32).sqrt())).collect();
    let all: f32 = waves.iter().map(|w| w.2).sum();
    move |i| {
        let t = i as f32 / count as f32 * TAU;
        waves.iter().map(|(k, shift, much)| (t * k + shift).sin() * much).sum::<f32>() / all * 1.6
    }
}

/// Runs a sound's end into its beginning, so that it goes round with no seam.
fn seamless(samples: Vec<f32>, over: usize) -> Vec<f32> {
    let n = samples.len() - over;
    (0..n)
        .map(|i| {
            if i >= over {
                return samples[i];
            }
            let t = i as f32 / over as f32 * PI * 0.5;
            samples[i] * t.sin() + samples[n + i] * t.cos()
        })
        .collect()
}

/// A room about a sound: echoes run together, longer the larger it is.
fn roomy(dry: &[f32], ear: usize, large: f32, tail: f32) -> Vec<f32> {
    let n = dry.len() + seconds(tail);
    let mut out = vec![0.0; n];
    for (k, gap) in [1557usize, 1617, 1491, 1422, 1277, 1356, 1188, 1116].iter().enumerate() {
        let gap = ((*gap + ear * 23) as f32 * large) as usize;
        let keep = 10f32.powf(-3.0 * gap as f32 / RATE as f32 / tail);
        let mut line = vec![0.0f32; gap];
        let mut damp = 0.0;
        let sign = if (k + ear).is_multiple_of(2) { 1.0 } else { -1.0 };
        for i in 0..n {
            let at = i % gap;
            let was = line[at];
            damp += (was - damp) * 0.55;
            line[at] = dry.get(i).copied().unwrap_or(0.0) + damp * keep;
            out[i] += was * sign * 0.125;
        }
    }
    for (gap, g) in [(556usize, 0.5f32), (441, 0.5), (341, 0.5)] {
        let gap = gap + ear * 23;
        let mut line = vec![0.0f32; gap];
        for (i, o) in out.iter_mut().enumerate() {
            let at = i % gap;
            let was = line[at];
            let y = *o * -g + was;
            line[at] = *o + was * g;
            *o = y;
        }
    }
    out
}

fn mixed(dry: &[f32], wet: f32, large: f32, tail: f32) -> Pair {
    [0, 1].map(|ear| {
        let mut out = roomy(dry, ear, large, tail);
        for (o, d) in out.iter_mut().zip(dry) {
            *o = *o * wet + d;
        }
        out
    })
}

/// Brought to a loudness at its loudest, and put together for both ears.
fn finished(pair: Pair, peak: f32) -> Sound {
    let most = pair.iter().flatten().fold(1e-6f32, |a, b| a.max(b.abs()));
    let k = peak / most;
    let samples = pair[0].iter().zip(&pair[1]).flat_map(|(l, r)| [l * k, r * k]).collect();
    Sound::new(RATE, 2, samples)
}

fn single(samples: Vec<f32>, peak: f32) -> Sound {
    let most = samples.iter().fold(1e-6f32, |a, b| a.max(b.abs()));
    Sound::new(RATE, 1, samples.into_iter().map(|s| s * peak / most).collect())
}

fn wind() -> Sound {
    let (n, over) = (seconds(18.0), seconds(2.0));
    let pair = [0u32, 1].map(|ear| {
        let mut dice = Dice::new(11 + ear);
        let mut shared = Dice::new(10);
        let gust = wander(&mut shared, n, 5);
        let mut own = Dice::new(20 + ear);
        let drift = wander(&mut own, n, 7);
        let (mut a, mut b, mut c) = (Band::default(), Band::default(), Low::default());
        let samples = (0..n + over)
            .map(|i| {
                let g = 0.5 + 0.5 * gust(i);
                let w = white(&mut dice);
                let deep = c.pass(w, 170.0 + 120.0 * g) * 3.2;
                let body = a.pass(w, 330.0 + 260.0 * g + 60.0 * drift(i), 0.9) * 0.55;
                let hiss = b.pass(w, 2400.0 + 900.0 * g, 1.3) * 0.055 * g;
                (deep + body + hiss) * (0.25 + 0.75 * g * g)
            })
            .collect();
        seamless(samples, over)
    });
    finished(pair, 0.6)
}

/// Wind across an edge: a note that comes and goes and never quite holds.
fn howl() -> Sound {
    let (n, over) = (seconds(22.0), seconds(3.0));
    let pair = [0u32, 1].map(|ear| {
        let mut sum = vec![0.0; n + over];
        for k in 0..3u32 {
            let mut dice = Dice::new(40 + k);
            let (bend, swell) = (wander(&mut dice, n, 4), wander(&mut dice, n, 3));
            let mut dice = Dice::new(50 + k * 7 + ear);
            let mut band = Band::default();
            let base = [262.0, 391.0, 588.0][k as usize];
            for (i, s) in sum.iter_mut().enumerate() {
                let e = (0.5 + 0.55 * swell(i)).max(0.0);
                *s += band.pass(white(&mut dice), base * (1.0 + 0.13 * bend(i)), 0.045) * e * e * [1.0, 0.6, 0.3][k as usize];
            }
        }
        seamless(sum, over)
    });
    finished(pair, 0.4)
}

/// Water running over stone: thousands of small bubbles, each a note that rises as it goes.
fn water() -> Sound {
    let (n, over) = (seconds(12.0), seconds(1.0));
    let pair = [0u32, 1].map(|ear| {
        let mut dice = Dice::new(70 + ear);
        let mut out = vec![0.0f32; n + over];
        for _ in 0..5200 {
            let at = (dice.unit() * (n + over) as f32) as usize;
            let hertz = 420.0 * (dice.unit().powf(1.6) * 2.6).exp();
            let (long, loud) = (dice.between(0.012, 0.05) * (900.0 / hertz).sqrt().max(0.4), dice.unit().powi(3) * 0.6 + 0.04);
            let mut phase = 0.0;
            for k in 0..seconds(long * 3.0) {
                let Some(o) = out.get_mut(at + k) else { break };
                let t = k as f32 / RATE as f32;
                phase += TAU * hertz * (1.0 + t * 5.0) / RATE as f32;
                *o += phase.sin() * loud * (-t / long).exp() * (k as f32 / 40.0).min(1.0);
            }
        }
        let (mut a, mut b) = (Band::default(), Low::default());
        for o in &mut out {
            let w = white(&mut dice);
            *o += a.pass(w, 1250.0, 1.2) * 0.12 + b.pass(w, 260.0) * 0.5;
        }
        seamless(out, over)
    });
    finished(pair, 0.4)
}

/// Larks over the grass, a long way up, and one or two nearer.
fn birds() -> Sound {
    let n = seconds(26.0);
    let mut dry = vec![0.0f32; n];
    let mut dice = Dice::new(91);
    for bird in 0..5 {
        let loud = [1.0, 0.5, 0.35, 0.3, 0.22][bird];
        let pitch = dice.between(3300.0, 4700.0);
        let mut t = dice.between(0.0, 3.0);
        while t < 24.0 {
            // A run of one figure, then another.
            let (sweep, long, gap, wobble) = (dice.between(-900.0, 1100.0), dice.between(0.035, 0.12), dice.between(0.015, 0.07), dice.between(0.0, 260.0));
            let base = pitch * dice.between(0.78, 1.25);
            for _ in 0..(dice.unit() * 8.0) as usize + 2 {
                let first = seconds(t);
                let count = seconds(long);
                let mut phase = 0.0f32;
                for k in 0..count {
                    let f = k as f32 / count as f32;
                    phase += TAU * (base + sweep * f + wobble * (f * 40.0).sin()) / RATE as f32;
                    if let Some(o) = dry.get_mut(first + k) {
                        *o += (phase.sin() + 0.12 * (phase * 2.0).sin()) * (f * PI).sin().powi(2) * loud;
                    }
                }
                t += long + gap;
            }
            t += if dice.unit() < 0.25 { dice.between(1.5, 5.0) } else { dice.between(0.05, 0.4) };
        }
    }
    let mut pair = mixed(&dry, 0.55, 2.3, 1.3);
    for side in &mut pair {
        side.truncate(n);
        let ends = seconds(0.5);
        for i in 0..ends {
            let k = i as f32 / ends as f32;
            side[i] *= k;
            side[n - 1 - i] *= k;
        }
    }
    finished(pair, 0.16)
}

/// The hall at rest: a low chord that hardly moves, and air in it.
fn hum() -> Sound {
    let (n, over) = (seconds(16.0), 0);
    let pair = [0u32, 1].map(|ear| {
        let mut dice = Dice::new(120 + ear);
        // Whole numbers of waves to the loop, so that it closes.
        let whole = |hertz: f32| (hertz * 16.0).round() / 16.0;
        let notes: Vec<(f32, f32, f32)> = [(49.0, 1.0), (73.5, 0.55), (98.1, 0.42), (146.9, 0.16), (196.1, 0.1), (293.7, 0.035)].iter().map(|(h, l)| (whole(h + ear as f32 * 0.13), *l, dice.unit() * TAU)).collect();
        let (mut a, mut b) = (Low::default(), Band::default());
        let slow = wander(&mut dice, n, 3);
        let air: Vec<f32> = seamless((0..n + seconds(1.0)).map(|_| { let w = white(&mut dice); a.pass(w, 210.0) * 1.1 + b.pass(w, 620.0, 1.0) * 0.05 }).collect(), seconds(1.0));
        let _ = over;
        (0..n)
            .map(|i| {
                let t = i as f32 / RATE as f32;
                notes.iter().map(|(h, l, s)| (t * h * TAU + s).sin() * l).sum::<f32>() * (0.85 + 0.15 * slow(i)) * 0.3 + air[i]
            })
            .collect()
    });
    finished(pair, 0.32)
}

/// One footstep.
fn step(ground: Underfoot, kind: u32) -> Sound {
    let mut dice = Dice::new(200 + kind * 13 + ground as u32 * 101);
    let n = seconds(0.42);
    let mut out = vec![0.0f32; n];
    // The heel, then the ball of the foot.
    let falls = [(0.0, 1.0), (dice.between(0.055, 0.085), dice.between(0.5, 0.75))];
    let mut deep = Low::default();
    let (mut a, mut b) = (Band::default(), Band::default());
    match ground {
        Underfoot::Stone | Underfoot::Deck => {
            let deck = ground == Underfoot::Deck;
            for (at, loud) in falls {
                let first = seconds(at);
                let tone = dice.between(0.9, 1.1);
                for k in 0..n - first {
                    let t = k as f32 / RATE as f32;
                    let w = white(&mut dice);
                    let thud = (TAU * 88.0 * tone * t).sin() * (-t / 0.028).exp() * if deck { 1.1 } else { 0.8 };
                    let click = a.pass(w, 1750.0 * tone, 0.5) * (-t / 0.007).exp() * 0.8;
                    let grit = b.pass(w, 4200.0, 0.9) * (-t / 0.035).exp() * if deck { 0.03 } else { 0.16 };
                    out[first + k] += (thud + click + grit) * loud;
                }
            }
        }
        _ => {
            // Many small breaks: blades, grains or crystals.
            let (count, low, high, long, body) = match ground {
                Underfoot::Grass => (240, 900.0, 3800.0, 0.0022, 0.55),
                Underfoot::Snow => (520, 500.0, 2600.0, 0.0035, 0.8),
                _ => (700, 1400.0, 5200.0, 0.0014, 0.45),
            };
            for _ in 0..count {
                let (at, loud) = falls[(dice.unit() > 0.6) as usize];
                let first = seconds(at + 0.012 + dice.unit().powf(1.7) * 0.17);
                let hertz = dice.between(low, high);
                let much = dice.unit().powi(4) * loud;
                for k in 0..seconds(long * 5.0) {
                    let t = k as f32 / RATE as f32;
                    if let Some(o) = out.get_mut(first + k) {
                        *o += (TAU * hertz * t).sin() * (-t / long).exp() * much;
                    }
                }
            }
            for (at, loud) in falls {
                for k in 0..n - seconds(at) {
                    let t = k as f32 / RATE as f32;
                    let w = white(&mut dice);
                    out[seconds(at) + k] += (deep.pass(w, 240.0) * 6.0 * (-t / 0.03).exp() + a.pass(w, 1500.0, 1.4) * 0.12 * (-t / 0.06).exp()) * loud * body;
                }
            }
        }
    }
    for (i, o) in out.iter_mut().enumerate() {
        *o *= smoothstep(1.0, 0.75, i as f32 / n as f32);
    }
    if ground == Underfoot::Deck {
        return finished(mixed(&out, 0.35, 1.7, 1.5), 0.5);
    }
    single(out, 0.45)
}

/// The glass door: a brass latch, the sheet ringing faintly, its hinges.
fn door(shuts: bool) -> Sound {
    let n = seconds(1.9);
    let mut dice = Dice::new(300 + shuts as u32);
    let mut out = vec![0.0f32; n];
    let latch = if shuts { 1.35 } else { 0.04 };
    for (at, loud, tone) in [(latch, 1.0, 1.0), (latch + 0.045, 0.6, 1.31)] {
        for k in 0..seconds(0.35) {
            let t = k as f32 / RATE as f32;
            if let Some(o) = out.get_mut(seconds(at) + k) {
                let ring: f32 = [(1180.0, 0.02), (2730.0, 0.012), (4410.0, 0.008)].iter().map(|(h, d)| (TAU * h * tone * t).sin() * (-t / d).exp()).sum();
                *o += (ring * 0.5 + white(&mut dice) * (-t / 0.003).exp() * 0.5 + (TAU * 105.0 * t).sin() * (-t / 0.05).exp() * if shuts { 1.1 } else { 0.3 }) * loud;
            }
        }
    }
    // The sheet: low modes that sound as it moves.
    let (mut a, mut air) = (Band::default(), Low::default());
    for (i, o) in out.iter_mut().enumerate() {
        let t = i as f32 / RATE as f32;
        let moving = smoothstep(0.05, 0.4, t) * smoothstep(1.4, 1.0, t);
        let w = white(&mut dice);
        *o += air.pass(w, 380.0) * 1.1 * moving + a.pass(w, 730.0 + 160.0 * t, 0.03) * 0.05 * moving;
        for (h, d, l) in [(212.0, 0.5, 0.1), (367.0, 0.4, 0.06), (611.0, 0.3, 0.035)] {
            let since = t - latch;
            if since > 0.0 {
                *o += (TAU * h * since).sin() * (-since / d).exp() * l;
            }
        }
    }
    finished(mixed(&out, 0.22, 1.3, 1.1), 0.5)
}

/// A brass key or lever on the desk.
fn click() -> Sound {
    let mut dice = Dice::new(400);
    let out: Vec<f32> = (0..seconds(0.25))
        .map(|k| {
            let t = k as f32 / RATE as f32;
            let ring: f32 = [(1650.0, 0.03, 0.5), (3180.0, 0.018, 0.3), (5230.0, 0.01, 0.2)].iter().map(|(h, d, l)| (TAU * h * t).sin() * (-t / d).exp() * l).sum();
            ring + white(&mut dice) * (-t / 0.002).exp() * 0.5
        })
        .collect();
    finished(mixed(&out, 0.3, 1.7, 1.2), 0.3)
}

/// The pack's jets, going steadily: gas torn into noise at the bells' mouths, a low flutter
/// under it, and the bottles' own faint note.
fn jets() -> Sound {
    let (n, over) = (seconds(6.0), seconds(0.8));
    let pair = [0u32, 1].map(|ear| {
        let mut dice = Dice::new(500 + ear);
        let mut shared = Dice::new(510);
        let uneven = wander(&mut shared, n, 60);
        let quick = wander(&mut shared, n, 190);
        let (mut deep, mut body, mut tear, mut hiss) = (Low::default(), Band::default(), Band::default(), Band::default());
        let mut gone = 0.0f32;
        let samples = (0..n + over)
            .map(|i| {
                let w = white(&mut dice);
                let t = i as f32 / RATE as f32;
                let loud = 1.0 + 0.22 * uneven(i) + 0.16 * quick(i);
                // Now and then the flame snaps.
                gone = if dice.unit() < 14.0 / RATE as f32 { 1.0 } else { gone * 0.9985 };
                let low = deep.pass(w, 95.0) * 7.5;
                let roar = body.pass(w, 240.0 + 40.0 * uneven(i), 1.3) * 0.85;
                let torn = tear.pass(w, 900.0 + 160.0 * quick(i), 1.5) * (0.3 + 0.35 * gone);
                let air = hiss.pass(w, 4300.0, 1.5) * 0.085;
                let note = ((TAU * 172.0 * t).sin() + 0.5 * (TAU * 344.0 * t).sin()) * 0.02;
                (low + roar + torn + air) * loud + note
            })
            .collect();
        seamless(samples, over)
    });
    finished(pair, 0.7)
}

/// Air past the ears of one who flies.
fn rush() -> Sound {
    let (n, over) = (seconds(7.0), seconds(1.0));
    let pair = [0u32, 1].map(|ear| {
        let mut dice = Dice::new(530 + ear);
        let mut own = Dice::new(540 + ear);
        let flutter = wander(&mut own, n, 40);
        let (mut a, mut b) = (Band::default(), Low::default());
        let samples = (0..n + over)
            .map(|i| {
                let w = white(&mut dice);
                (a.pass(w, 620.0 + 130.0 * flutter(i), 1.2) * 0.6 + b.pass(w, 210.0) * 2.4) * (0.8 + 0.35 * flutter(i))
            })
            .collect();
        seamless(samples, over)
    });
    finished(pair, 0.55)
}

/// The jets lighting: a valve, a breath of gas, and the thump as it takes.
fn lights() -> Sound {
    let mut dice = Dice::new(550);
    let (mut a, mut b, mut c) = (Band::default(), Low::default(), Band::default());
    let out: Vec<f32> = (0..seconds(1.0))
        .map(|k| {
            let t = k as f32 / RATE as f32;
            let w = white(&mut dice);
            let valve = [(1420.0, 0.012), (3350.0, 0.006)].iter().map(|(h, d)| (TAU * h * t).sin() * (-t / d).exp()).sum::<f32>() * 0.35;
            let gas = c.pass(w, 3600.0, 1.2) * 0.35 * smoothstep(0.0, 0.03, t) * smoothstep(0.12, 0.08, t);
            let since = (t - 0.075).max(0.0);
            let takes = smoothstep(0.0, 0.008, since);
            let thump = (TAU * (62.0 * since + 9.0 * (1.0 - (-since / 0.05).exp()) / 6.0)).sin() * (-since / 0.13).exp() * 1.3;
            let roar = (b.pass(w, 420.0) * 4.0 + a.pass(w, 800.0, 1.4) * 0.6) * (-since / 0.22).exp();
            valve + gas + (thump + roar) * takes
        })
        .collect();
    finished(mixed(&out, 0.12, 1.2, 0.7), 0.7)
}

/// Two boots and what they carry coming down: a deep blow, straps and buckles after it.
fn lands() -> Sound {
    let mut dice = Dice::new(560);
    let (mut a, mut b) = (Low::default(), Band::default());
    let rattle: Vec<(f32, f32, f32)> = (0..9).map(|_| (0.02 + 0.14 * dice.unit(), dice.between(1900.0, 5200.0), dice.between(0.02, 0.09))).collect();
    let out: Vec<f32> = (0..seconds(0.7))
        .map(|k| {
            let t = k as f32 / RATE as f32;
            let w = white(&mut dice);
            let blow = |at: f32, tone: f32| {
                let s = (t - at).max(0.0);
                (TAU * tone * s * (1.0 + 0.5 * (-s / 0.02).exp())).sin() * (-s / 0.055).exp() * smoothstep(0.0, 0.002, t - at)
            };
            let cloth = b.pass(w, 1100.0, 1.5) * 0.3 * smoothstep(0.0, 0.03, t) * (-t / 0.09).exp();
            let dull = a.pass(w, 300.0) * 5.0 * (-t / 0.03).exp();
            let buckles: f32 = rattle.iter().map(|(at, h, l)| if t > *at { (TAU * h * (t - at)).sin() * (-(t - at) / 0.012).exp() * l } else { 0.0 }).sum();
            blow(0.0, 58.0) * 1.2 + blow(0.022, 71.0) * 0.8 + dull + cloth + buckles
        })
        .collect();
    finished(mixed(&out, 0.08, 1.0, 0.5), 0.6)
}

/// Bubbles that come up in water: each rings at a note of its own, higher the smaller it is, that
/// dies away and rises a little as it nears the top. `spread` says when, from 0 to 1, by a
/// number from 0 to 1.
fn bubbles(out: &mut [f32], dice: &mut Dice, count: usize, (low, high): (f32, f32), loud: f32, spread: impl Fn(f32) -> f32) {
    let n = out.len() as f32;
    for _ in 0..count {
        let at = (spread(dice.unit()).clamp(0.0, 1.0) * n) as usize;
        // Many small ones and few large.
        let hertz = low * (high / low).powf(dice.unit().powf(0.7));
        let long = 0.013 * (1400.0 / hertz).powf(0.8).clamp(0.25, 5.0);
        let much = loud * dice.unit().powi(3) * (900.0 / hertz).powf(0.35).min(2.0);
        let rises = dice.between(1.5, 9.0);
        let mut phase = 0.0f32;
        for k in 0..seconds(long * 5.0) {
            let Some(o) = out.get_mut(at + k) else { break };
            let t = k as f32 / RATE as f32;
            phase += TAU * hertz * (1.0 + t * rises) / RATE as f32;
            *o += phase.sin() * much * (-t / long).exp() * (k as f32 / 24.0).min(1.0);
        }
    }
}

/// A leg put down in water and drawn through it: a soft slap, the slosh that follows, and what
/// runs back.
fn wade(kind: u32) -> Sound {
    let mut dice = Dice::new(600 + kind * 17);
    let n = seconds(0.95);
    let mut out = vec![0.0f32; n];
    let (mut a, mut b, mut c) = (Band::default(), Band::default(), Low::default());
    let (pushes, tone) = (dice.between(0.13, 0.2), dice.between(0.85, 1.15));
    for (i, o) in out.iter_mut().enumerate() {
        let t = i as f32 / RATE as f32;
        let w = white(&mut dice);
        let slap = c.pass(w, 520.0) * 3.0 * smoothstep(0.0, 0.004, t) * (-t / 0.028).exp();
        // The slosh swells as the shin pushes on, and its pitch goes up and falls back.
        let e = smoothstep(0.02, pushes, t) * (-(t - pushes).max(0.0) / 0.2).exp();
        let slosh = a.pass(w, (480.0 + 900.0 * e) * tone, 0.75) * 0.75 * e + b.pass(w, 3100.0 * tone, 1.5) * 0.13 * e;
        *o = slap + slosh;
    }
    bubbles(&mut out, &mut dice, 130, (420.0, 3800.0), 0.7, |u| 0.03 + 0.8 * u.powf(1.5));
    out.iter_mut().enumerate().for_each(|(i, o)| *o *= smoothstep(1.0, 0.7, i as f32 / n as f32));
    single(out, 0.5)
}

/// A body falling in: the slap, the hollow that closes over it with a deep note, and the crown of
/// drops coming down again.
fn splash() -> Sound {
    let n = seconds(2.3);
    let pair = [0u32, 1].map(|ear| {
        // What is heard by both ears, and what by each.
        let mut both = Dice::new(640);
        let mut dice = Dice::new(641 + ear);
        let mut out = vec![0.0f32; n];
        let (mut a, mut b, mut c, mut d) = (Band::default(), Band::default(), Low::default(), Low::default());
        for (i, o) in out.iter_mut().enumerate() {
            let t = i as f32 / RATE as f32;
            let (w, own) = (white(&mut both), white(&mut dice));
            let slap = (c.pass(w, 900.0) * 3.2 + d.pass(w, 170.0) * 6.0) * smoothstep(0.0, 0.003, t) * (-t / 0.045).exp();
            let since = (t - 0.11).max(0.0);
            let closes = (TAU * (74.0 * since + 60.0 * since * since)).sin() * smoothstep(0.0, 0.03, since) * (-since / 0.12).exp() * 1.5;
            let rush = a.pass(own, 1500.0 - 700.0 * smoothstep(0.0, 0.7, t), 1.1) * 1.1 * smoothstep(0.0, 0.05, t) * (-t / 0.26).exp();
            // The drops fall back over most of a second.
            let falls = smoothstep(0.2, 0.55, t) * smoothstep(1.7, 0.7, t);
            *o = slap + closes + rush + b.pass(own, 3600.0, 1.5) * 0.16 * falls;
        }
        bubbles(&mut out, &mut dice, 420, (180.0, 1500.0), 0.8, |u| 0.05 + 0.4 * u.powf(1.3));
        bubbles(&mut out, &mut dice, 520, (900.0, 5200.0), 0.55, |u| 0.12 + 0.62 * u.powf(0.8));
        out.iter_mut().enumerate().for_each(|(i, o)| *o *= smoothstep(1.0, 0.65, i as f32 / n as f32));
        out
    });
    finished(pair, 0.8)
}

/// A stroke: water drawn past the hands, with hardly an edge to it, and a few bubbles.
fn stroke(kind: u32) -> Sound {
    let mut dice = Dice::new(660 + kind * 11);
    let n = seconds(1.0);
    let mut out = vec![0.0f32; n];
    let (mut a, mut b) = (Band::default(), Band::default());
    let middle = dice.between(0.24, 0.34);
    for (i, o) in out.iter_mut().enumerate() {
        let t = i as f32 / RATE as f32;
        let w = white(&mut dice);
        let e = (-((t - middle) / 0.15).powi(2)).exp();
        *o = a.pass(w, 330.0 + 520.0 * e, 0.9) * 0.9 * e + b.pass(w, 2300.0, 1.5) * 0.1 * e * e;
    }
    bubbles(&mut out, &mut dice, 90, (240.0, 2300.0), 0.7, |u| 0.2 + 0.6 * u);
    out.iter_mut().enumerate().for_each(|(i, o)| *o *= smoothstep(1.0, 0.7, i as f32 / n as f32));
    single(out, 0.45)
}

/// The jets on water, going steadily: a broad seething roar that gulps.
fn gush() -> Sound {
    let (n, over) = (seconds(5.0), seconds(0.6));
    let pair = [0u32, 1].map(|ear| {
        let mut dice = Dice::new(680 + ear);
        let mut shared = Dice::new(690);
        let gulps = wander(&mut shared, n, 38);
        let (mut a, mut b, mut c) = (Band::default(), Band::default(), Low::default());
        let mut samples: Vec<f32> = (0..n + over)
            .map(|i| {
                let w = white(&mut dice);
                let g = gulps(i);
                (a.pass(w, 760.0 + 240.0 * g, 1.3) * 0.8 + b.pass(w, 3300.0, 1.4) * 0.42 + c.pass(w, 150.0) * 3.0 * (0.6 + 0.4 * g)) * (0.85 + 0.25 * g)
            })
            .collect();
        bubbles(&mut samples, &mut dice, 2600, (260.0, 2600.0), 0.8, |u| u);
        seamless(samples, over)
    });
    finished(pair, 0.6)
}

/// The ship under way: glass bowls that are bowed, each begun before the last has died, over
/// a rush of air that rises and falls once; then a great weight set down softly.
pub fn voyage() -> Sound {
    // A bowl's own notes: not the whole-number ones of a string.
    const MODES: [(f32, f32); 5] = [(1.0, 1.0), (2.32, 0.42), (4.25, 0.17), (6.63, 0.07), (9.38, 0.03)];
    // Pitch, when it is begun, how long it takes to speak, where between the ears.
    const BOWLS: [(f32, f32, f32, f32); 7] = [(98.0, 0.2, 2.6, 0.0), (146.8, 1.7, 2.4, -0.5), (220.0, 3.1, 2.3, 0.5), (293.7, 4.7, 2.1, -0.75), (369.9, 6.1, 2.0, 0.7), (440.0, 7.4, 1.9, -0.25), (659.3, 8.6, 1.7, 0.3)];
    let n = seconds(VOYAGE + 1.5);
    let bowls = on_every_core(BOWLS.len(), |b| {
        let (hertz, begun, speaks, pan) = BOWLS[b];
        let mut dice = Dice::new(500 + b as u32);
        let mut phase = [0.0f32; MODES.len()];
        let mut bands = [Band::default(); 3];
        let quiver = wander(&mut dice, n, 5);
        let samples: Vec<f32> = (0..n)
            .map(|i| {
                let t = i as f32 / RATE as f32;
                // Bowed until it sets down; then it rings on by itself.
                let bowed = smoothstep(begun, begun + speaks, t);
                let left = if t > LANDS { (-(t - LANDS) / (1.3 - b as f32 * 0.11)).exp() } else { 1.0 };
                let loud = bowed * left;
                if loud < 1e-5 {
                    return 0.0;
                }
                // Drawn up a little as the ship gathers way, and back.
                let bend = 1.0 + 0.028 * smoothstep(2.0, 8.0, t) * smoothstep(LANDS, 8.8, t) + 0.0016 * quiver(i);
                let mut sum = 0.0;
                for (k, (ratio, much)) in MODES.iter().enumerate() {
                    phase[k] = (phase[k] + TAU * hertz * ratio * bend / RATE as f32) % TAU;
                    sum += phase[k].sin() * much * bowed.powf(k as f32 * 0.7);
                }
                let w = white(&mut dice);
                let hair: f32 = bands.iter_mut().zip([1.0f32, 2.32, 4.25]).map(|(band, r)| band.pass(w, hertz * r * bend, 0.02) * 0.045 / r).sum();
                (sum + hair * left) * loud * (98.0 / hertz).powf(0.42)
            })
            .collect();
        (samples, pan)
    });
    let mut dry: Pair = [vec![0.0; n], vec![0.0; n]];
    for (samples, pan) in &bowls {
        for (ear, side) in dry.iter_mut().enumerate() {
            let k = if ear == 0 { 1.0 - pan } else { 1.0 + pan } * 0.5 + 0.25;
            for (o, s) in side.iter_mut().zip(samples) {
                *o += s * k * 0.3;
            }
        }
    }
    let pair: Vec<Vec<f32>> = on_every_core(2, |ear| {
        let mut dice = Dice::new(560 + ear as u32);
        let (mut a, mut b, mut c, mut d) = (Band::default(), Band::default(), Low::default(), Low::default());
        let mut side = dry[ear].clone();
        for (i, o) in side.iter_mut().enumerate() {
            let t = i as f32 / RATE as f32;
            let way = smoothstep(0.4, 6.5, t) * smoothstep(LANDS + 0.5, 9.0, t);
            let w = white(&mut dice);
            *o += a.pass(w, lerp(240.0, 860.0, way), 0.55) * 0.2 * way + b.pass(w, lerp(900.0, 3100.0, way), 0.8) * 0.05 * way * way + c.pass(w, 120.0) * 1.5 * way;
            // The floor under it all.
            *o += (TAU * 41.2 * t).sin() * 0.34 * way.sqrt();
            let since = t - LANDS;
            if since > 0.0 {
                // Set down: a slow heavy blow, and grit under it.
                let fall = 36.0 * since + 34.0 * 0.07 * (1.0 - (-since / 0.07).exp());
                *o += (TAU * fall).sin() * (-since / 0.42).exp() * 0.95 * (since / 0.004).min(1.0);
                *o += d.pass(w, 520.0) * (-since / 0.11).exp() * 1.7;
            }
        }
        let wet = roomy(&side, ear, 1.9, 2.8);
        side.iter().zip(wet).map(|(s, w)| s + w * 0.5).collect()
    });
    let mut pair: Pair = pair.try_into().unwrap();
    for side in &mut pair {
        for (i, o) in side.iter_mut().enumerate() {
            let t = i as f32 / RATE as f32;
            *o *= smoothstep(0.0, 0.15, t) * smoothstep(VOYAGE + 1.5, VOYAGE - 0.2, t);
        }
    }
    finished(pair, 0.82)
}

/// All of them, made at once.
/// How long before it sets down the ship is heard coming.
pub const COMES: f32 = 3.2;

fn comes(voyage: &Sound) -> Sound {
    let ears = voyage.channels as usize;
    let from = seconds(LANDS - COMES) * ears;
    let samples = voyage.samples[from..].iter().enumerate().map(|(i, x)| x * smoothstep(0.0, 1.8, (i / ears) as f32 / RATE as f32)).collect();
    Sound::new(voyage.rate, voyage.channels, samples)
}

pub struct Sounds {
    pub wind: Sound,
    pub howl: Sound,
    pub water: Sound,
    pub birds: Sound,
    pub hum: Sound,
    pub voyage: Sound,
    /// The end of it, as heard by one the ship comes to.
    pub comes: Sound,
    pub opens: Sound,
    pub shuts: Sound,
    pub click: Sound,
    pub jets: Sound,
    pub rush: Sound,
    pub lights: Sound,
    pub lands: Sound,
    /// A leg through water, a body into it, a swimmer's strokes, and the jets on it.
    pub wades: Vec<Sound>,
    pub splash: Sound,
    pub strokes: Vec<Sound>,
    pub gush: Sound,
    steps: Vec<Sound>,
}

const GROUNDS: [Underfoot; 5] = [Underfoot::Grass, Underfoot::Stone, Underfoot::Sand, Underfoot::Snow, Underfoot::Deck];

impl Sounds {
    pub fn make() -> Self {
        let makers: [fn() -> Sound; 15] = [voyage, wind, howl, water, birds, hum, || door(false), || door(true), click, jets, rush, lights, lands, splash, gush];
        let mut made = on_every_core(makers.len(), |i| makers[i]()).into_iter();
        let mut next = || made.next().unwrap();
        let voyage = next();
        Self {
            comes: comes(&voyage),
            voyage,
            wind: next(),
            howl: next(),
            water: next(),
            birds: next(),
            hum: next(),
            opens: next(),
            shuts: next(),
            click: next(),
            jets: next(),
            rush: next(),
            lights: next(),
            lands: next(),
            splash: next(),
            gush: next(),
            wades: on_every_core(4, |i| wade(i as u32)),
            strokes: on_every_core(3, |i| stroke(i as u32)),
            steps: on_every_core(GROUNDS.len() * 4, |i| step(GROUNDS[i / 4], i as u32 % 4)),
        }
    }

    pub fn step(&self, ground: Underfoot, which: u32) -> &Sound {
        let row = GROUNDS.iter().position(|g| *g == ground).unwrap_or(0);
        &self.steps[row * 4 + which as usize % 4]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How strong a pitch is in a stretch of one ear.
    fn strength(s: &Sound, hertz: f32, from: f32, to: f32) -> f32 {
        let (a, b) = (seconds(from), seconds(to));
        let (mut re, mut im) = (0.0f64, 0.0f64);
        for i in a..b {
            let x = s.samples[i * s.channels as usize] as f64;
            let w = 0.5 - 0.5 * (std::f64::consts::TAU * (i - a) as f64 / (b - a) as f64).cos();
            let t = std::f64::consts::TAU * hertz as f64 * i as f64 / RATE as f64;
            re += x * w * t.cos();
            im += x * w * t.sin();
        }
        ((re * re + im * im).sqrt() / (b - a) as f64) as f32
    }

    /// The loudness of each fiftieth of a second.
    fn loudness(s: &Sound) -> Vec<f32> {
        let step = RATE as usize / 50 * s.channels as usize;
        s.samples.chunks(step).map(|c| (c.iter().map(|x| x * x).sum::<f32>() / c.len() as f32).sqrt()).collect()
    }

    #[test]
    fn nothing_clips_and_nothing_is_silent() {
        let s = Sounds::make();
        for (name, sound) in [("wind", &s.wind), ("howl", &s.howl), ("water", &s.water), ("birds", &s.birds), ("hum", &s.hum), ("voyage", &s.voyage), ("opens", &s.opens), ("shuts", &s.shuts), ("click", &s.click), ("jets", &s.jets), ("rush", &s.rush), ("lights", &s.lights), ("lands", &s.lands), ("splash", &s.splash), ("gush", &s.gush)].into_iter().chain(s.steps.iter().map(|x| ("a step", x))).chain(s.wades.iter().map(|x| ("wading", x))).chain(s.strokes.iter().map(|x| ("a stroke", x))) {
            let peak = sound.samples.iter().fold(0.0f32, |a, b| a.max(b.abs()));
            assert!(sound.samples.iter().all(|x| x.is_finite()) && (0.05..0.95).contains(&peak), "{name}: {peak}");
        }
        // What goes round has no click where it does.
        for (name, sound) in [("wind", &s.wind), ("howl", &s.howl), ("water", &s.water), ("hum", &s.hum), ("jets", &s.jets), ("rush", &s.rush), ("gush", &s.gush)] {
            let n = sound.samples.len();
            let most = (2..n).map(|i| (sound.samples[i] - sound.samples[i - 2]).abs()).fold(0.0, f32::max);
            assert!((sound.samples[0] - sound.samples[n - 2]).abs() <= most * 1.05, "{name} clicks at its seam");
        }
    }

    /// The ship's sound is bowls of glass at their own notes, entering one above another; it
    /// swells once and does not beat.
    #[test]
    fn the_voyage_is_glass_and_one_long_swell() {
        let s = voyage();
        let between = |hertz: f32, from: f32, to: f32| strength(&s, hertz * 1.17, from, to).max(1e-7);
        assert!(strength(&s, 98.0, 1.5, 3.0) > 8.0 * between(98.0, 1.5, 3.0), "the first bowl sounds");
        assert!(strength(&s, 440.0, 0.5, 3.0) < 0.2 * [1.0f32, 1.01, 1.02, 1.028].iter().map(|k| strength(&s, 440.0 * k, 8.5, 11.0)).fold(0.0, f32::max), "the high ones come later");
        // No pulse: take the slow swell out of the loudness and see what is left between a
        // half and four times a second, before it sets down.
        let loud = loudness(&s);
        let part = &loud[75..530];
        let mean = part.iter().sum::<f32>() / part.len() as f32;
        let slow: Vec<f32> = (0..part.len()).map(|i| { let (a, b) = (i.saturating_sub(50), (i + 50).min(part.len())); part[a..b].iter().sum::<f32>() / (b - a) as f32 }).collect();
        for k in 0..36 {
            let hertz = 0.5 + k as f32 * 0.1;
            let (mut re, mut im) = (0.0, 0.0);
            for (i, (x, m)) in part.iter().zip(&slow).enumerate() {
                let t = TAU * hertz * i as f32 / 50.0;
                re += (x - m) * t.cos();
                im += (x - m) * t.sin();
            }
            let depth = 2.0 * (re * re + im * im).sqrt() / part.len() as f32 / mean;
            assert!(depth < 0.09, "it beats {hertz:.1} times a second, by {depth:.3}");
        }
    }
}
