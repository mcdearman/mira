//! What the sounds are made with: noise, filters, things that ring when struck, and ways of
//! laying them together, going round for a loop or ending for a sound heard once.

use std::f32::consts::{PI, TAU};

/// Frames a second of every sound made here.
pub const RATE: u32 = 48_000;

pub fn frames(seconds: f32) -> usize {
    (seconds * RATE as f32).round() as usize
}

/// Numbers that look like chance and come the same every run.
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Self(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ 0x5851_f42d_4c95_7f2d)
    }

    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// From 0 to 1.
    pub fn unit(&mut self) -> f32 {
        (self.next() >> 40) as f32 / (1u64 << 24) as f32
    }

    pub fn between(&mut self, low: f32, high: f32) -> f32 {
        low + (high - low) * self.unit()
    }

    /// From -1 to 1.
    pub fn both(&mut self) -> f32 {
        self.between(-1.0, 1.0)
    }

    /// Mostly near nought, now and then as far as 1 either way.
    pub fn near(&mut self) -> f32 {
        (self.both() + self.both() + self.both()) / 3.0
    }

    /// A whole number below `n`.
    pub fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
}

pub fn noise(n: usize, rng: &mut Rng) -> Vec<f32> {
    (0..n).map(|_| rng.both()).collect()
}

/// A line that wanders between -1 and 1 about `turns` times over `n` samples, and ends where
/// it began.
pub fn wander(n: usize, turns: usize, rng: &mut Rng) -> Vec<f32> {
    let points: Vec<f32> = (0..turns.max(3)).map(|_| rng.both()).collect();
    let count = points.len();
    (0..n)
        .map(|at| {
            let along = at as f32 / n as f32 * count as f32;
            let (from, t) = (along as usize % count, along.fract());
            let point = |step: usize| points[(from + step) % count];
            let (a, b, c, d) = (point(count - 1), point(0), point(1), point(2));
            // Through every point without a corner (Catmull and Rom's curve).
            (b + 0.5 * t * (c - a + t * (2.0 * a - 5.0 * b + 4.0 * c - d + t * (3.0 * (b - c) + d - a)))).clamp(-1.0, 1.0)
        })
        .collect()
}

/// A two-pole filter.
#[derive(Clone, Copy)]
pub struct Filter {
    b: [f32; 3],
    a: [f32; 2],
    kept: [f32; 2],
}

impl Filter {
    fn with(hertz: f32, q: f32, b: impl Fn(f32, f32) -> [f32; 3]) -> Self {
        let mut filter = Self { b: [0.0; 3], a: [0.0; 2], kept: [0.0; 2] };
        filter.set(hertz, q, b);
        filter
    }

    fn set(&mut self, hertz: f32, q: f32, b: impl Fn(f32, f32) -> [f32; 3]) {
        let (sin, cos) = (TAU * hertz.clamp(5.0, RATE as f32 * 0.45) / RATE as f32).sin_cos();
        let alpha = sin / (2.0 * q);
        let whole = 1.0 + alpha;
        self.b = b(cos, alpha).map(|b| b / whole);
        self.a = [-2.0 * cos / whole, (1.0 - alpha) / whole];
    }

    /// What is below `hertz`; `q` of 0.7 is plain, more rings there.
    pub fn low(hertz: f32, q: f32) -> Self {
        Self::with(hertz, q, |cos, _| [(1.0 - cos) * 0.5, 1.0 - cos, (1.0 - cos) * 0.5])
    }

    pub fn high(hertz: f32, q: f32) -> Self {
        Self::with(hertz, q, |cos, _| [(1.0 + cos) * 0.5, -1.0 - cos, (1.0 + cos) * 0.5])
    }

    /// What is about `hertz`, as loud there as it was.
    pub fn band(hertz: f32, q: f32) -> Self {
        Self::with(hertz, q, |_, alpha| [alpha, 0.0, -alpha])
    }

    /// Moves a band to another pitch while it runs.
    pub fn move_band(&mut self, hertz: f32, q: f32) {
        self.set(hertz, q, |_, alpha| [alpha, 0.0, -alpha]);
    }

    pub fn run(&mut self, x: f32) -> f32 {
        let y = self.b[0] * x + self.kept[0];
        self.kept[0] = still(self.b[1] * x - self.a[0] * y + self.kept[1]);
        self.kept[1] = still(self.b[2] * x - self.a[1] * y);
        y
    }

    /// The whole of a sound through it, which has a beginning.
    pub fn over(mut self, samples: &[f32]) -> Vec<f32> {
        samples.iter().map(|x| self.run(*x)).collect()
    }

    /// The whole of a loop through it, as if it had always been going round.
    pub fn round(mut self, samples: &[f32]) -> Vec<f32> {
        round(samples, |x| self.run(x))
    }
}

/// What has died away to nothing is nothing, not ever smaller and slower numbers.
fn still(value: f32) -> f32 {
    if value.abs() < 1e-18 { 0.0 } else { value }
}

/// Runs something that remembers over a loop: once round for it to settle, and once more to
/// be kept, so that the end meets the beginning.
pub fn round(samples: &[f32], mut by: impl FnMut(f32) -> f32) -> Vec<f32> {
    for x in samples {
        by(*x);
    }
    samples.iter().map(|x| by(*x)).collect()
}

/// One way a struck thing rings: its pitch, how long until it is a thousandth as loud, and
/// how loud.
pub type Mode = (f32, f32, f32);

/// Everything a struck thing rings with, going on what strikes it.
pub struct Ringing(Vec<[f32; 5]>);

impl Ringing {
    pub fn new(modes: &[Mode]) -> Self {
        Self(
            modes
                .iter()
                .filter(|(hertz, ..)| *hertz < RATE as f32 * 0.45)
                .map(|(hertz, dies, loud)| {
                    let turn = TAU * hertz / RATE as f32;
                    let kept = 0.001f32.powf(1.0 / (dies * RATE as f32));
                    [2.0 * kept * turn.cos(), -kept * kept, loud * turn.sin(), 0.0, 0.0]
                })
                .collect(),
        )
    }

    pub fn run(&mut self, x: f32) -> f32 {
        let mut sum = 0.0;
        for [a, b, g, one, two] in &mut self.0 {
            let y = still(*a * *one + *b * *two + *g * x);
            (*one, *two) = (y, *one);
            sum += y;
        }
        sum
    }

    pub fn over(mut self, samples: &[f32]) -> Vec<f32> {
        samples.iter().map(|x| self.run(*x)).collect()
    }

    pub fn round(mut self, samples: &[f32]) -> Vec<f32> {
        round(samples, |x| self.run(x))
    }
}

/// Ways of ringing scattered between two pitches, more of them higher up, as a sheet of metal
/// or glass has: `dies` is how long the lowest rings, and the higher ones die sooner.
pub fn scattered(count: usize, low: f32, high: f32, dies: f32, rng: &mut Rng) -> Vec<Mode> {
    (0..count)
        .map(|k| {
            let hertz = low * (high / low).powf((k as f32 + rng.unit()) / count as f32);
            (hertz, dies * (low / hertz).powf(0.55) * rng.between(0.6, 1.4), rng.between(0.35, 1.0) * (low / hertz).powf(0.2))
        })
        .collect()
}

/// Adds `what` into a loop at `at` seconds, going round past its end.
pub fn lay_round(into: &mut [f32], at: f32, what: &[f32], loud: f32) {
    let n = into.len();
    let start = (at * RATE as f32).rem_euclid(n as f32) as usize;
    for (step, sample) in what.iter().enumerate() {
        into[(start + step) % n] += sample * loud;
    }
}

/// Adds `what` into a sound at `at` seconds, leaving off what is past its end.
pub fn lay(into: &mut [f32], at: f32, what: &[f32], loud: f32) {
    let start = frames(at.max(0.0)).min(into.len());
    for (into, sample) in into[start..].iter_mut().zip(what) {
        *into += sample * loud;
    }
}

/// Sounds of the same length, each brought to a peak of its own, laid together.
pub fn layers(parts: &[(&[f32], f32)]) -> Vec<f32> {
    let mut sum = vec![0.0; parts.iter().map(|(part, _)| part.len()).max().unwrap_or(0)];
    for (part, loud) in parts {
        let by = loud / biggest(part);
        for (sum, sample) in sum.iter_mut().zip(*part) {
            *sum += sample * by;
        }
    }
    sum
}

fn biggest(samples: &[f32]) -> f32 {
    samples.iter().fold(1e-9, |most, sample| sample.abs().max(most))
}

/// Up at once (over `rises` seconds) and dying away, down to a thousandth after `dies`.
pub fn fading(n: usize, rises: f32, dies: f32) -> impl Iterator<Item = f32> {
    let by = 0.001f32.powf(1.0 / (dies * RATE as f32));
    let rise = (rises * RATE as f32).max(1.0);
    let mut now = 1.0;
    (0..n).map(move |at| {
        now = still(now * by);
        now * (at as f32 / rise).min(1.0)
    })
}

/// Noise that comes at once and dies away.
pub fn burst(n: usize, rises: f32, dies: f32, rng: &mut Rng) -> Vec<f32> {
    fading(n, rises, dies).map(|loud| loud * rng.both()).collect()
}

/// A low knock, falling from one pitch towards another: a weight coming down.
pub fn thump(n: usize, from: f32, to: f32, dies: f32) -> Vec<f32> {
    let mut turn = 0.0f32;
    fading(n, 0.002, dies)
        .enumerate()
        .map(|(at, loud)| {
            let falling = (-(at as f32) / (0.12 * dies * RATE as f32)).exp();
            turn = (turn + TAU * (to + (from - to) * falling) / RATE as f32) % TAU;
            loud * turn.sin()
        })
        .collect()
}

/// A line of tone whose pitch goes as `hertz` says at each part of the way round (0 to 1),
/// made of whole turns over the loop so that it joins. `voice` gives each overtone's size at
/// the pitch it would have.
pub fn sung(n: usize, hertz: impl Fn(f32) -> f32, voice: impl Fn(usize, f32) -> f32, overtones: usize) -> Vec<f32> {
    let line: Vec<f32> = (0..n).map(|at| hertz(at as f32 / n as f32)).collect();
    let turns = line.iter().map(|hertz| *hertz as f64).sum::<f64>() / RATE as f64;
    let whole = turns.round().max(1.0) / turns;
    // Overtones that all began together would make a spike of every turn.
    let astray = |k: usize| (k * k) as f64 * 0.31;
    let mut turn = 0.0f64;
    line.iter()
        .map(|hertz| {
            let hertz = *hertz * whole as f32;
            turn = (turn + hertz as f64 / RATE as f64).fract();
            (1..=overtones)
                .map(|k| (k, k as f32 * hertz))
                .take_while(|(_, over)| *over < 14_000.0)
                .map(|(k, over)| voice(k, over) * (((turn * k as f64 + astray(k)).fract() * std::f64::consts::TAU) as f32).sin())
                .sum()
        })
        .collect()
}

/// A little of the country round about: the ground throwing it back at once, then a treeline
/// and a barn or two, each duller than the last, over a ragged wash that dies away.
pub fn outdoors(samples: &[f32], much: f32, rng: &mut Rng) -> Vec<f32> {
    let longest = 0.7;
    let mut out = samples.to_vec();
    out.resize(samples.len() + frames(longest) + 1, 0.0);
    let duller = [3200.0, 1700.0, 900.0].map(|hertz| Filter::low(hertz, 0.6).over(samples));
    lay(&mut out, 0.007, &duller[0], 0.35 * much);
    for (at, loud) in [(0.071, 0.2), (0.134, 0.16), (0.227, 0.15), (0.341, 0.08)] {
        lay(&mut out, at * rng.between(0.9, 1.1), &duller[1], loud * much * rng.between(0.7, 1.0));
    }
    let count = 380;
    for k in 0..count {
        let at = 0.025 + (longest - 0.025) * (k as f32 + rng.unit()) / count as f32;
        let sign = if rng.unit() < 0.5 { -1.0 } else { 1.0 };
        let from = if at < 0.2 { &duller[1] } else { &duller[2] };
        lay(&mut out, at, from, sign * much * 0.075 * (-6.0 * at).exp());
    }
    out
}

/// Pushed towards its ends without going past them, as a speaker or an ear too near is.
pub fn driven(samples: &[f32], by: f32) -> Vec<f32> {
    samples.iter().map(|x| (x * by).tanh()).collect()
}

/// Ready to be gone round: nothing lower than can be heard, and as loud as asked (as an
/// RMS), with its odd peaks bent over rather than let go past 0.9.
pub fn finish_loop(samples: &[f32], loud: f32) -> Vec<f32> {
    let level = Filter::high(22.0, 0.7).round(samples);
    let by = loud / super::measure::rms(&level).max(1e-9);
    // Bending can leave it leaning to one side.
    let mut bent: Vec<f32> = level.iter().map(|x| bend(x * by)).collect();
    let middle = bent.iter().sum::<f32>() / bent.len() as f32;
    bent.iter_mut().for_each(|x| *x -= middle);
    bent
}

/// As it is up to 0.6, then ever less more, never as much as 0.9.
fn bend(x: f32) -> f32 {
    let over = x.abs() - 0.6;
    if over <= 0.0 { x } else { x.signum() * (0.6 + 0.3 * (over / 0.3).tanh()) }
}

/// How long every sound heard once waits before it begins: too short to notice, and long
/// enough for the mixer to have made room for it.
pub const LEAD: f32 = 0.012;

/// Ready to be heard once: nothing too low to hear, its end faded, and its peak at 0.92.
pub fn finish_once(samples: &[f32]) -> Vec<f32> {
    let level = Filter::high(28.0, 0.7).over(samples);
    let most = biggest(&level);
    let last = level.iter().rposition(|x| x.abs() > most * 0.0012).unwrap_or(0) + 1;
    let (rise, fall) = (frames(0.0003), frames(0.03).min(last));
    let edged = level[..last].iter().enumerate().map(|(at, x)| {
        let end = ((last - at) as f32 / fall as f32).min(1.0);
        x * (at as f32 / rise as f32).min(1.0) * (0.5 - 0.5 * (PI * end).cos())
    });
    let mut out = vec![0.0; frames(LEAD)];
    out.extend(edged);
    let by = 0.92 / biggest(&out);
    out.iter_mut().for_each(|x| *x *= by);
    out
}
