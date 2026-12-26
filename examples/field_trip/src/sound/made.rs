//! Each sound of the game, worked out from what makes the noise: cylinders firing into a
//! pipe, stones under a floor, a panel struck.
//!
//! A loop is made so that its end meets its beginning, by running everything that remembers
//! (filters, pipes, things that ring) round it twice and keeping the second time.

use std::f32::consts::{PI, TAU};
use std::sync::atomic::{AtomicUsize, Ordering};

use super::synth::*;

/// The sounds that go on for as long as something does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Loop {
    /// The bus's engine turning with nothing asked of it, and working hard. Both are at
    /// [`ENGINE_RPM`], and are played faster or slower for other speeds.
    EngineIdle,
    EngineLoad,
    /// A police car's engine, at [`PETROL_RPM`].
    Petrol,
    Tarmac,
    Soil,
    Squeal,
    /// A burst tyre, at [`FLAT_SPEED`] metres a second.
    Flat,
    Wind,
    Wail,
    Yelp,
    Armour,
    Rotor,
    Grind,
    Steam,
    Flag,
    Horn,
    /// The nitro burning.
    Jet,
}

/// The sounds of things that happen once.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Shot {
    HeavyCrash,
    LightCrash,
    Glass,
    /// The bus coming down on its springs, and all that is loose in it.
    Landing,
    TyreBurst,
    Gun,
    BulletMetal,
    BulletPass,
    WoodSnap,
    AirBrake,
    /// The warning a police car gives before it rams.
    PoliceHorn,
    /// The radio opening and closing, for a dispatcher's line of text.
    Radio,
    /// The school bell, whole, and running down.
    BellStart,
    BellEnd,
    /// Something chosen on a menu.
    Tick,
    /// Each of the prizes as the bus takes it: gas let into a line, bolts driven home, and a
    /// great piece of steel dropped into its brackets.
    TookNitro,
    TookTyres,
    TookBlade,
    /// Spikes breaking under banded tyres.
    Held,
    /// The blade throwing a car.
    Thrown,
}

pub const ENGINE_RPM: f32 = 1100.0;
pub const PETROL_RPM: f32 = 2400.0;
pub const FLAT_SPEED: f32 = 10.0;

impl Loop {
    pub const ALL: [Self; 17] = [
        Self::EngineIdle,
        Self::EngineLoad,
        Self::Petrol,
        Self::Tarmac,
        Self::Soil,
        Self::Squeal,
        Self::Flat,
        Self::Wind,
        Self::Wail,
        Self::Yelp,
        Self::Armour,
        Self::Rotor,
        Self::Grind,
        Self::Steam,
        Self::Flag,
        Self::Horn,
        Self::Jet,
    ];

    /// Whether several vehicles may sound it at once.
    pub fn shared(self) -> bool {
        matches!(self, Self::Petrol | Self::Wail | Self::Yelp | Self::Armour)
    }
}

impl Shot {
    pub const ALL: [Self; 20] = [
        Self::HeavyCrash,
        Self::LightCrash,
        Self::Glass,
        Self::Landing,
        Self::TyreBurst,
        Self::Gun,
        Self::BulletMetal,
        Self::BulletPass,
        Self::WoodSnap,
        Self::AirBrake,
        Self::PoliceHorn,
        Self::Radio,
        Self::BellStart,
        Self::BellEnd,
        Self::Tick,
        Self::TookNitro,
        Self::TookTyres,
        Self::TookBlade,
        Self::Held,
        Self::Thrown,
    ];

    /// How many of it there are, so that it isn't heard the same twice running.
    pub fn variants(self) -> usize {
        match self {
            Self::HeavyCrash | Self::LightCrash | Self::BulletMetal => 4,
            Self::Glass | Self::Landing | Self::Gun | Self::BulletPass | Self::WoodSnap | Self::Radio => 3,
            Self::TyreBurst | Self::AirBrake | Self::PoliceHorn | Self::Held => 2,
            Self::Thrown => 3,
            Self::BellStart | Self::BellEnd | Self::Tick | Self::TookNitro | Self::TookTyres | Self::TookBlade => 1,
        }
    }
}

/// A sound as it comes from here, before the engine has it.
pub struct Made {
    pub name: String,
    pub looping: bool,
    pub samples: Vec<f32>,
}

fn make_loop(which: Loop) -> Vec<f32> {
    let mut rng = Rng::new(which as u64 + 1);
    let rng = &mut rng;
    match which {
        Loop::EngineIdle => diesel(false, rng),
        Loop::EngineLoad => diesel(true, rng),
        Loop::Petrol => petrol(rng),
        Loop::Tarmac => tarmac(rng),
        Loop::Soil => soil(rng),
        Loop::Squeal => squeal(rng),
        Loop::Flat => flat(rng),
        Loop::Wind => wind(rng),
        Loop::Wail => siren(4.6, rng, |t| {
            // Up quickly and then ever slower, as something heavy being spun; down slowly.
            let up = 0.42;
            let along = if t < up { (1.0 - (-3.0 * t / up).exp()) / (1.0 - (-3.0f32).exp()) } else { 1.0 - smooth((t - up) / (1.0 - up)).powf(0.8) };
            640.0 * (1370.0f32 / 640.0).powf(along)
        }),
        Loop::Yelp => siren(2.24, rng, |t| {
            // Seven to the loop.
            let t = (t * 7.0).fract();
            let along = if t < 0.62 { (t / 0.62).powf(0.8) } else { 1.0 - smooth((t - 0.62) / 0.38) };
            690.0 * (1330.0f32 / 690.0).powf(along)
        }),
        Loop::Armour => armour_horn(rng),
        Loop::Rotor => rotor(rng),
        Loop::Grind => grind(rng),
        Loop::Steam => steam(rng),
        Loop::Flag => flag(rng),
        Loop::Horn => horn(rng),
        Loop::Jet => jet(rng),
    }
}

/// From 0 to 1 with no corner at either end.
fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn times(a: &[f32], b: &[f32]) -> Vec<f32> {
    a.iter().zip(b).map(|(a, b)| a * b).collect()
}

/// A line that wanders, brought between `low` and `high`.
fn between(line: &[f32], low: f32, high: f32) -> Vec<f32> {
    line.iter().map(|x| low + (high - low) * (x * 0.5 + 0.5)).collect()
}

/// One cylinder's exhaust: a push as the valve opens, and the slower pull after it.
fn puff(opens: f32) -> Vec<f32> {
    let bump = |t: f32, long: f32| t / long * (1.0 - t / long).exp();
    (0..frames(0.045)).map(|at| at as f32 / RATE as f32).map(|t| bump(t, opens) - 0.34 * bump(t, opens * 3.0)).collect()
}

/// A pipe open at its far end: what goes down it comes back the other way up, duller.
fn pipe(samples: &[f32], long: f32, back: f32, dull: f32) -> Vec<f32> {
    let mut held = vec![0.0f32; frames(long)];
    let mut end = Filter::low(dull, 0.6);
    let mut at = 0;
    round(samples, |x| {
        let y = x - back * end.run(held[at]);
        held[at] = y;
        at = (at + 1) % held.len();
        y
    })
}

/// The bus's engine: a big slow six. Every firing is a puff down a long pipe and a knock in
/// the block, no two quite the same; round that go the intake's breath, the fan, the valves
/// and the turbo. With no load the knock and rattle are most of it; working, the exhaust
/// roars over them and the turbo sings.
fn diesel(load: bool, rng: &mut Rng) -> Vec<f32> {
    let cycle = 120.0 / ENGINE_RPM;
    let cycles = 26;
    let n = frames(cycle * cycles as f32);
    // How each cylinder is against the rest: what makes the lope.
    let strong = [1.0, 0.84, 1.1, 0.9, 1.06, 0.8];
    let late = [0.0, 0.006, -0.004, 0.005, -0.006, 0.003];
    let [mut exhaust, mut knock, mut ticks, mut breath] = [(); 4].map(|_| vec![0.0; n]);
    let puff = puff(if load { 0.0017 } else { 0.0026 });
    let gulp: Vec<f32> = (0..frames(0.016)).map(|at| (PI * at as f32 / frames(0.016) as f32).sin().powi(2)).collect();
    for fire in 0..cycles * 6 {
        let which = fire % 6;
        let vary = if load { 0.10 } else { 0.18 };
        let at = cycle * ((fire as f32 + rng.near() * 0.03) / 6.0 + late[which]);
        let hard = strong[which] * (1.0 + vary * rng.near());
        lay_round(&mut exhaust, at, &puff, hard);
        // The knock comes before the valve lets the puff out.
        let hit = burst(frames(0.0022), 0.0001, 0.002, rng);
        lay_round(&mut knock, at - 0.012, &hit, strong[which] * rng.between(0.6, 1.25));
        // Fuel going in: a click before each, and the pump's after.
        let click = burst(frames(0.0006), 0.0, 0.0006, rng);
        lay_round(&mut ticks, at - 0.0145, &click, rng.between(0.5, 1.0));
        for valve in 0..2 {
            lay_round(&mut ticks, at + cycle * (0.04 + 0.055 * valve as f32), &click, rng.between(0.15, 0.4));
        }
        lay_round(&mut breath, at + cycle * 0.06, &gulp, hard);
    }
    // Down the pipe, through the silencer.
    let flow = times(&noise(n, rng), &Filter::low(190.0, 0.7).round(&exhaust.iter().map(|x| x.max(0.0)).collect::<Vec<_>>()));
    let piped = pipe(&exhaust, 0.0058, if load { 0.62 } else { 0.5 }, if load { 1500.0 } else { 900.0 });
    let roar = driven(&unit(&piped), if load { 3.0 } else { 2.0 });
    let roar = Filter::low(if load { 1900.0 } else { 1100.0 }, 0.8).round(&roar);
    // What a small speaker can give of it: everything over the firing itself.
    let bark = Filter::high(230.0, 0.7).round(&roar);
    let flow = Filter::band(if load { 620.0 } else { 420.0 }, 0.7).round(&flow);
    // The block and its covers.
    let block = [(410.0, 0.034, 0.7), (690.0, 0.03, 0.9), (1130.0, 0.024, 1.0), (1540.0, 0.02, 0.85), (2080.0, 0.016, 0.65), (2790.0, 0.012, 0.45), (3650.0, 0.009, 0.3)];
    let clatter = Ringing::new(&block).round(&knock);
    let tappets = Ringing::new(&[(2350.0, 0.008, 0.6), (3400.0, 0.007, 1.0), (4700.0, 0.005, 0.8), (6100.0, 0.004, 0.5)]).round(&ticks);
    let breath = Filter::band(330.0, 0.9).round(&times(&noise(n, rng), &breath));
    let fan: Vec<f32> = {
        let blades = cycles as f32 * 2.0 * 7.0;
        noise(n, rng).iter().enumerate().map(|(at, x)| x * (1.0 + 0.5 * (TAU * blades * at as f32 / n as f32).sin())).collect()
    };
    let fan = Filter::band(850.0, 0.5).round(&fan);
    // The turbo's note is never quite still.
    let drift = wander(n, 9, rng);
    let whine = sung(n, |t| 2280.0 * (1.0 + 0.008 * drift[((t * n as f32) as usize).min(n - 1)]), |k, _| [1.0, 0.0, 0.22][k - 1], 3);
    let air = Filter::band(3100.0, 2.0).round(&noise(n, rng));
    // Cogs: a thin even note under it all.
    let cogs = sung(n, |_| ENGINE_RPM / 60.0 * 41.0, |k, _| 0.5f32.powi(k as i32), 4);
    let all = if load {
        layers(&[(&roar, 0.3), (&bark, 0.8), (&flow, 0.5), (&clatter, 0.62), (&tappets, 0.1), (&breath, 0.42), (&fan, 0.1), (&whine, 0.045), (&air, 0.06), (&cogs, 0.025)])
    } else {
        layers(&[(&roar, 0.26), (&bark, 0.44), (&flow, 0.16), (&clatter, 1.0), (&tappets, 0.26), (&breath, 0.16), (&fan, 0.13), (&whine, 0.008), (&air, 0.014), (&cogs, 0.02)])
    };
    // Little is kept too high to be played two and a half times as fast.
    finish_loop(&Filter::low(8500.0, 0.7).round(&all), if load { 0.24 } else { 0.2 })
}

/// Brought to a peak of 1.
fn unit(samples: &[f32]) -> Vec<f32> {
    layers(&[(samples, 1.0)])
}

/// A police car's engine: eight cylinders in two banks, which fire left and right unevenly
/// and so burble.
fn petrol(rng: &mut Rng) -> Vec<f32> {
    let cycle = 120.0 / PETROL_RPM;
    let cycles = 44;
    let n = frames(cycle * cycles as f32);
    let banks = [0, 1, 0, 0, 1, 0, 1, 1];
    let strong = [1.0, 0.95, 0.9, 1.07, 1.02, 0.93, 1.05, 0.97];
    let mut sides = [vec![0.0; n], vec![0.0; n]];
    let mut ticks = vec![0.0; n];
    let puff = puff(0.0009);
    for fire in 0..cycles * 8 {
        let at = cycle * (fire as f32 + rng.near() * 0.03) / 8.0;
        lay_round(&mut sides[banks[fire % 8]], at, &puff, strong[fire % 8] * (1.0 + 0.09 * rng.near()));
        let click = burst(frames(0.0007), 0.0, 0.0007, rng);
        lay_round(&mut ticks, at, &click, rng.between(0.3, 1.0));
    }
    let left = pipe(&sides[0], 0.0061, 0.55, 2400.0);
    let right = pipe(&sides[1], 0.0067, 0.55, 2400.0);
    let both = driven(&layers(&[(&left, 1.0), (&right, 0.85)]), 1.5);
    let roar = Filter::low(2100.0, 0.8).round(&both);
    let mut strength = Filter::low(60.0, 0.7);
    let push = round(&both, |x| strength.run(x.abs()));
    let flow = Filter::band(1300.0, 0.6).round(&times(&noise(n, rng), &push));
    let intake = Filter::band(520.0, 1.2).round(&times(&noise(n, rng), &both));
    let tappets = Ringing::new(&[(1900.0, 0.01, 0.8), (3300.0, 0.007, 1.0), (4900.0, 0.005, 0.6)]).round(&ticks);
    let all = layers(&[(&roar, 1.0), (&flow, 0.2), (&intake, 0.2), (&tappets, 0.05)]);
    finish_loop(&Filter::low(8500.0, 0.7).round(&all), 0.24)
}

/// Rubber on a made road: a hiss, with the tread's own dull note in it.
fn tarmac(rng: &mut Rng) -> Vec<f32> {
    let n = frames(3.0);
    let rough = noise(n, rng);
    let hiss = Filter::band(1150.0, 0.45).round(&rough);
    let fine = Filter::high(2600.0, 0.6).round(&Filter::low(6500.0, 0.6).round(&noise(n, rng)));
    let boom = Filter::band(170.0, 0.9).round(&noise(n, rng));
    let tread = Filter::band(410.0, 5.0).round(&noise(n, rng));
    let swell = between(&wander(n, 21, rng), 0.8, 1.0);
    let all = layers(&[(&hiss, 1.0), (&fine, 0.34), (&boom, 0.4), (&tread, 0.3)]);
    finish_loop(&times(&all, &swell), 0.2)
}

/// A field under the wheels: the tyres' low rumble, clods breaking, and stones thrown up
/// against the floor.
fn soil(rng: &mut Rng) -> Vec<f32> {
    let n = frames(4.0);
    let bumps = between(&wander(n, 46, rng), 0.25, 1.0);
    let rumble = Filter::low(150.0, 0.8).round(&noise(n, rng));
    let body = Filter::band(290.0, 0.8).round(&noise(n, rng));
    let [mut clods, mut stones, mut floor] = [(); 3].map(|_| vec![0.0; n]);
    for _ in 0..520 {
        let grit = burst(frames(0.012), 0.0005, rng.between(0.004, 0.016), rng);
        lay_round(&mut clods, rng.between(0.0, 4.0), &grit, rng.unit().powi(3));
    }
    let clods = Filter::band(900.0, 0.5).round(&clods);
    for _ in 0..58 {
        let loud = rng.unit().powi(2) * 0.9 + 0.1;
        let hit = burst(frames(0.0014), 0.0001, 0.0012, rng);
        // The floor is thin steel, and each stone finds another part of it.
        let modes = scattered(7, rng.between(420.0, 900.0), 4200.0, 0.05, rng);
        let mut hit_there = hit.clone();
        hit_there.resize(frames(0.09), 0.0);
        let at = rng.between(0.0, 4.0);
        lay_round(&mut stones, at, &unit(&Ringing::new(&modes).over(&hit_there)), loud);
        lay_round(&mut floor, at, &thump(frames(0.06), 210.0, 130.0, 0.05), loud * 0.5);
    }
    let all = layers(&[(&times(&rumble, &bumps), 1.0), (&times(&body, &bumps), 0.42), (&clods, 0.26), (&stones, 0.42), (&floor, 0.3)]);
    finish_loop(&all, 0.2)
}

/// Rubber let go of: it sticks and slips several hundred times a second, never quite evenly,
/// on two tyres at once.
fn squeal(rng: &mut Rng) -> Vec<f32> {
    let n = frames(2.4);
    let tyre = |base: f32, rng: &mut Rng| {
        let (slow, fast) = (wander(n, 9, rng), wander(n, 160, rng));
        let place = |t: f32| ((t * n as f32) as usize).min(n - 1);
        let tone = sung(n, |t| base * (1.0 + 0.045 * slow[place(t)] + 0.02 * fast[place(t)]), |k, over| (k as f32).powf(-0.75) * if over > 7000.0 { 0.3 } else { 1.0 }, 14);
        times(&tone, &between(&wander(n, 70, rng), 0.35, 1.0))
    };
    let (one, two) = (tyre(562.0, rng), tyre(688.0, rng));
    let tone = layers(&[(&one, 1.0), (&two, 0.7)]);
    // The carcass sounds loudest about here.
    let tone = layers(&[(&tone, 0.5), (&Filter::band(1250.0, 1.4).round(&tone), 0.8), (&Filter::band(2300.0, 2.0).round(&tone), 0.3)]);
    let scrub = Filter::band(1700.0, 0.5).round(&noise(n, rng));
    finish_loop(&layers(&[(&driven(&tone, 1.3), 1.0), (&scrub, 0.34)]), 0.2)
}

/// What is left of a tyre coming round: a slap where the torn part meets the ground, the
/// rim's knock under it, and rubber dragging until the next.
fn flat(rng: &mut Rng) -> Vec<f32> {
    let turn = TAU * 0.5 / FLAT_SPEED;
    let turns = 5;
    let n = frames(turn) * turns;
    let turn = n as f32 / turns as f32 / RATE as f32;
    let [mut slaps, mut knocks] = [(); 2].map(|_| vec![0.0; n]);
    for k in 0..turns {
        let at = turn * (k as f32 + 0.1 + 0.012 * rng.near());
        let hard = rng.between(0.85, 1.0);
        let slap = Filter::band(620.0, 0.6).over(&burst(frames(0.07), 0.0008, 0.055, rng));
        lay_round(&mut slaps, at, &unit(&slap), hard);
        lay_round(&mut knocks, at, &thump(frames(0.16), 120.0, 62.0, 0.13), hard);
        // The loose end following it round.
        let tail = Filter::band(1500.0, 0.8).over(&burst(frames(0.03), 0.001, 0.02, rng));
        lay_round(&mut slaps, at + turn * rng.between(0.16, 0.24), &unit(&tail), 0.3);
        lay_round(&mut knocks, at + turn * 0.5, &thump(frames(0.1), 90.0, 60.0, 0.08), 0.24);
    }
    let round: Vec<f32> = (0..n).map(|at| 0.45 + 0.55 * (TAU * (turns as f32 * at as f32 / n as f32 - 0.1)).cos().max(0.0)).collect();
    let drag = times(&Filter::band(480.0, 0.6).round(&noise(n, rng)), &round);
    finish_loop(&layers(&[(&slaps, 0.8), (&knocks, 1.0), (&drag, 0.3)]), 0.17)
}

/// Air past a big flat front: a low rush that comes and goes, and the thin note of an edge.
fn wind(rng: &mut Rng) -> Vec<f32> {
    let n = frames(6.0);
    let low = times(&Filter::low(240.0, 0.6).round(&noise(n, rng)), &between(&wander(n, 13, rng), 0.45, 1.0));
    let gusts = wander(n, 11, rng);
    let rush = moving(&noise(n, rng), 0.9, |at| 560.0 * (1.0 + 0.5 * gusts[at]));
    let rush = times(&rush, &between(&gusts, 0.3, 1.0));
    let edges = wander(n, 17, rng);
    let edge = moving(&noise(n, rng), 9.0, |at| 1150.0 * (1.0 + 0.2 * edges[at]));
    let edge = times(&edge, &between(&edges, 0.0, 1.0));
    finish_loop(&layers(&[(&low, 1.0), (&rush, 0.75), (&edge, 0.12)]), 0.2)
}

/// A loop through a band that moves as `hertz` says at each sample.
fn moving(samples: &[f32], q: f32, hertz: impl Fn(usize) -> f32) -> Vec<f32> {
    let n = samples.len();
    let mut band = Filter::band(hertz(0), q);
    let mut at = 0;
    round(samples, |x| {
        // Often enough to be smooth.
        if at % 16 == 0 {
            band.move_band(hertz(at % n), q);
        }
        at += 1;
        band.run(x)
    })
}

/// A siren of this county's own: one line sung by two speakers in a horn, the second a hair
/// behind and flat of the first, with a little of the road's echo going round with it.
fn siren(seconds: f32, rng: &mut Rng, hertz: impl Fn(f32) -> f32) -> Vec<f32> {
    let n = frames(seconds);
    // A square that has lost its corners: the odd overtones over the even.
    let voice = |k: usize, over: f32| (if k % 2 == 1 { 1.0 } else { 0.28 }) / k as f32 * (1.0 / (1.0 + (over / 5200.0).powi(2)));
    let one = sung(n, &hertz, voice, 13);
    let two = sung(n, |t| hertz((t + 0.9965).fract()) * 0.994, voice, 13);
    let both = driven(&layers(&[(&one, 1.0), (&two, 0.42)]), 1.4);
    // The horn: nothing low, and a push where its mouth is.
    let horn = Filter::high(480.0, 0.8).round(&both);
    let horn = layers(&[(&horn, 1.0), (&Filter::band(1500.0, 1.1).round(&horn), 0.5)]);
    finish_loop(&going_round(&horn, 0.16, rng), 0.22)
}

/// A loop with some of the open country's echo in it.
fn going_round(samples: &[f32], much: f32, rng: &mut Rng) -> Vec<f32> {
    let n = samples.len();
    let dull = Filter::low(1300.0, 0.6).round(samples);
    let mut out = samples.to_vec();
    for k in 1..=5 {
        let late = frames(0.06 * k as f32 + 0.05 * rng.unit());
        let loud = much * 0.75f32.powi(k - 1);
        for at in 0..n {
            out[(at + late) % n] += dull[at] * loud;
        }
    }
    out
}

/// The armoured truck's: a horn more than a siren, deep and ragged, that rises and sinks.
fn armour_horn(rng: &mut Rng) -> Vec<f32> {
    let n = frames(3.2);
    let place = |t: f32| 158.0 * (318.0f32 / 158.0).powf(0.5 - 0.5 * (TAU * t).cos());
    let voice = |k: usize, over: f32| (k as f32).powf(-0.55) / (1.0 + (over / 2300.0).powi(2));
    let one = sung(n, place, voice, 24);
    let two = sung(n, |t| place(t) * 1.189, voice, 20);
    // Its flap shuts a couple of dozen times a second.
    let flaps = 77.0;
    let rough: Vec<f32> = (0..n).map(|at| 0.72 + 0.28 * (TAU * flaps * at as f32 / n as f32).sin()).collect();
    let both = times(&layers(&[(&one, 1.0), (&two, 0.6)]), &rough);
    let horn = Filter::high(150.0, 0.7).round(&driven(&both, 2.0));
    let horn = layers(&[(&horn, 1.0), (&Filter::band(640.0, 1.3).round(&horn), 0.7)]);
    finish_loop(&going_round(&horn, 0.18, rng), 0.23)
}

/// A helicopter overhead: two blades slapping the air thirteen times a second between them,
/// the wash, the tail's buzz and the turbine's thin whine.
fn rotor(rng: &mut Rng) -> Vec<f32> {
    let (beats, seconds) = (26, 2.0);
    let n = frames(seconds);
    let [mut slaps, mut push] = [(); 2].map(|_| vec![0.0; n]);
    for beat in 0..beats {
        let at = seconds * (beat as f32 + 0.012 * rng.near()) / beats as f32;
        // The two are never quite alike.
        let hard = [1.0, 0.82][beat % 2] * rng.between(0.88, 1.0);
        lay_round(&mut push, at, &thump(frames(0.07), 118.0, 66.0, 0.06), hard);
        let slap = Filter::band(430.0, 0.55).over(&burst(frames(0.035), 0.002, 0.028, rng));
        lay_round(&mut slaps, at, &unit(&slap), hard);
    }
    let sweep: Vec<f32> = (0..n).map(|at| 0.35 + 0.65 * (0.5 + 0.5 * (TAU * beats as f32 * at as f32 / n as f32 - 0.7).cos()).powi(2)).collect();
    let wash = times(&Filter::band(700.0, 0.4).round(&noise(n, rng)), &sweep);
    let tail = sung(n, |_| 63.0, |k, _| (k as f32).powf(-0.7), 12);
    let turbine = sung(n, |_| 2140.0, |_, _| 1.0, 1);
    finish_loop(&layers(&[(&push, 1.0), (&slaps, 0.55), (&wash, 0.3), (&tail, 0.09), (&turbine, 0.012)]), 0.2)
}

/// Steel dragged along the ground: it catches and lets go, and the whole side of the bus
/// (or a wheel's rim) rings with it.
fn grind(rng: &mut Rng) -> Vec<f32> {
    let n = frames(3.6);
    let mut catches = vec![0.0; n];
    for _ in 0..620 {
        let bite = burst(frames(0.006), 0.0003, 0.005, rng);
        lay_round(&mut catches, rng.between(0.0, 3.6), &bite, rng.unit().powi(2));
    }
    let scrape = times(&noise(n, rng), &between(&wander(n, 120, rng), 0.1, 0.5));
    let push: Vec<f32> = catches.iter().zip(&scrape).map(|(a, b)| a + b * 0.35).collect();
    let plates = Ringing::new(&scattered(34, 170.0, 5200.0, 0.16, rng)).round(&push);
    let surge = between(&wander(n, 16, rng), 0.45, 1.0);
    let howl = moving(&noise(n, rng), 14.0, |at| 830.0 * (0.75 + 0.35 * surge[at]));
    let grit = Filter::high(2400.0, 0.6).round(&push);
    let weight = Filter::low(130.0, 0.8).round(&noise(n, rng));
    let all = times(&layers(&[(&plates, 1.0), (&grit, 0.3), (&howl, 0.26), (&weight, 0.18)]), &surge);
    finish_loop(&driven(&unit(&all), 1.7), 0.2)
}

/// A dead engine: steam let out under pressure, fluttering, over a low fire that spits.
fn steam(rng: &mut Rng) -> Vec<f32> {
    let n = frames(4.0);
    let jet = Filter::high(1800.0, 0.6).round(&Filter::low(9000.0, 0.6).round(&noise(n, rng)));
    let jet = times(&jet, &between(&wander(n, 90, rng), 0.6, 1.0));
    let jet = times(&jet, &between(&wander(n, 7, rng), 0.6, 1.0));
    let flame = times(&Filter::low(260.0, 0.7).round(&noise(n, rng)), &between(&wander(n, 44, rng), 0.15, 1.0));
    let mut spits = vec![0.0; n];
    for _ in 0..70 {
        let spit = Filter::band(rng.between(900.0, 3200.0), 1.2).over(&burst(frames(0.014), 0.0002, rng.between(0.003, 0.012), rng));
        lay_round(&mut spits, rng.between(0.0, 4.0), &unit(&spit), rng.unit().powi(3));
    }
    finish_loop(&layers(&[(&jet, 0.8), (&flame, 0.9), (&spits, 0.7)]), 0.17)
}

/// A very large flag: a slow heave of cloth, and the crack as each fold reaches its end.
fn flag(rng: &mut Rng) -> Vec<f32> {
    let seconds = 4.4;
    let n = frames(seconds);
    let [mut cloth, mut cracks] = [(); 2].map(|_| vec![0.0; n]);
    let folds = 21;
    for fold in 0..folds {
        let at = seconds * (fold as f32 + rng.between(-0.32, 0.32)) / folds as f32;
        let hard = rng.between(0.35, 1.0);
        let long = rng.between(0.09, 0.2);
        // A fold runs down the flag quicker and quicker, and so sounds higher.
        let heave: Vec<f32> = (0..frames(long)).map(|step| (step as f32 / frames(long) as f32).powi(2) * rng.both()).collect();
        let heave = Filter::band(rng.between(190.0, 340.0), 0.7).over(&heave);
        lay_round(&mut cloth, at, &unit(&heave), hard);
        let crack = Filter::band(rng.between(700.0, 1500.0), 0.6).over(&burst(frames(0.05), 0.0006, rng.between(0.016, 0.045), rng));
        lay_round(&mut cracks, at + long, &unit(&crack), hard * hard);
    }
    let rustle = times(&Filter::band(1500.0, 0.5).round(&noise(n, rng)), &between(&wander(n, 30, rng), 0.1, 1.0));
    finish_loop(&layers(&[(&cloth, 0.7), (&cracks, 1.0), (&rustle, 0.14)]), 0.14)
}

/// The bus's own horn: two trumpets a rough third apart, each a buzzing disc in a bell.
fn horn(rng: &mut Rng) -> Vec<f32> {
    let n = frames(1.6);
    let place = |t: f32| ((t * n as f32) as usize).min(n - 1);
    let trumpet = |hertz: f32, rng: &mut Rng| {
        let shake = wander(n, 40, rng);
        let tone = sung(n, |t| hertz * (1.0 + 0.0022 * shake[place(t)]), |k, over| (k as f32).powf(-0.35) / (1.0 + (over / 3400.0).powi(4)), 26);
        let bell = Filter::band(hertz * 2.9, 1.0).round(&tone);
        layers(&[(&tone, 0.7), (&bell, 0.7)])
    };
    let (low, high) = (trumpet(322.0, rng), trumpet(409.0, rng));
    let air = Filter::high(1500.0, 0.6).round(&noise(n, rng));
    let both = driven(&layers(&[(&low, 1.0), (&high, 0.9)]), 1.8);
    finish_loop(&going_round(&layers(&[(&both, 1.0), (&air, 0.025)]), 0.12, rng), 0.26)
}

fn make_shot(which: Shot, variant: usize) -> Vec<f32> {
    let mut rng = Rng::new(1000 + which as u64 * 16 + variant as u64);
    let rng = &mut rng;
    finish_once(&match which {
        Shot::HeavyCrash => crash(true, rng),
        Shot::LightCrash => crash(false, rng),
        Shot::Glass => glass(rng),
        Shot::Landing => landing(rng),
        Shot::TyreBurst => tyre_burst(rng),
        Shot::Gun => gun(rng),
        Shot::BulletMetal => bullet_metal(variant % 2 == 1, rng),
        Shot::BulletPass => bullet_pass(rng),
        Shot::WoodSnap => wood(rng),
        Shot::AirBrake => air_brake(rng),
        Shot::PoliceHorn => police_horn(variant, rng),
        Shot::Radio => radio(variant, rng),
        Shot::BellStart => bell(rng),
        Shot::BellEnd => bell_running_down(rng),
        Shot::Tick => tick(),
        Shot::TookNitro => took_nitro(rng),
        Shot::TookTyres => took_tyres(rng),
        Shot::TookBlade => took_blade(rng),
        Shot::Held => held(rng),
        Shot::Thrown => thrown(rng),
    })
}

/// Many small blows, most of them early: a thing giving way. `count` over about `long`
/// seconds, each as sharp as `sharp` seconds.
fn blows(n: usize, count: usize, long: f32, sharp: f32, rng: &mut Rng) -> Vec<f32> {
    let mut out = vec![0.0; n];
    for k in 0..count {
        let at = if k == 0 { 0.0 } else { long * rng.unit().powf(2.2) };
        let loud = (1.0 - 0.75 * at / long) * if k == 0 { 1.4 } else { rng.between(0.2, 1.0) };
        let hit = burst(frames(sharp * 3.0), sharp * 0.1, sharp * rng.between(0.6, 1.8), rng);
        lay(&mut out, at, &hit, loud);
    }
    out
}

/// Metal meeting metal. The bus against a car is a deep blow, panels folding over a third of
/// a second, and pieces coming down after; two cars, a shorter, thinner one.
fn crash(heavy: bool, rng: &mut Rng) -> Vec<f32> {
    let n = frames(if heavy { 1.7 } else { 0.9 });
    let long = if heavy { rng.between(0.24, 0.36) } else { rng.between(0.07, 0.13) };
    let hits = blows(n, if heavy { 46 } else { 15 }, long, 0.0022, rng);
    // Folding sheet is dead: many pitches, and none of them for long.
    let (count, low, high, dies) = if heavy { (52, 85.0, 4200.0, 0.34) } else { (36, 210.0, 6200.0, 0.2) };
    let panels = Ringing::new(&scattered(count, low, high, dies, rng)).over(&hits);
    // A few parts go on ringing: a bumper, a wheel.
    let parts = Ringing::new(&scattered(5, if heavy { 310.0 } else { 620.0 }, 2600.0, if heavy { 0.9 } else { 0.5 }, rng)).over(&hits);
    let boom = if heavy { thump(n, rng.between(95.0, 120.0), rng.between(40.0, 50.0), 0.42) } else { thump(n, 170.0, 95.0, 0.14) };
    let crunch = {
        let mut band = Filter::band(2000.0, 0.45);
        let mut dull = Filter::low(if heavy { 3200.0 } else { 6500.0 }, 0.6);
        let shape: Vec<f32> = fading(n, 0.001, long * 2.6).collect();
        let raw = blows(n, if heavy { 170 } else { 40 }, long * 1.3, 0.005, rng);
        raw.iter().zip(&shape).enumerate().map(|(at, (x, loud))| {
            if at % 32 == 0 {
                band.move_band(if heavy { 500.0 } else { 1100.0 } + 1500.0 * loud, 0.45);
            }
            dull.run(band.run(*x))
        }).collect::<Vec<_>>()
    };
    let mut pieces = vec![0.0; n];
    for _ in 0..if heavy { 26 } else { 8 } {
        let (at, loud) = (rng.between(0.12, if heavy { 1.25 } else { 0.6 }), rng.unit().powi(2));
        let mut hit = burst(frames(0.001), 0.0, 0.001, rng);
        hit.resize(frames(0.16), 0.0);
        lay(&mut pieces, at, &unit(&Ringing::new(&scattered(6, rng.between(700.0, 2600.0), 8500.0, 0.12, rng)).over(&hit)), loud * (1.0 - at * 0.55));
    }
    let all = if heavy {
        layers(&[(&boom, 0.85), (&panels, 0.95), (&crunch, 1.0), (&parts, 0.24), (&pieces, 0.17)])
    } else {
        layers(&[(&boom, 0.32), (&panels, 0.9), (&crunch, 0.6), (&parts, 0.22), (&pieces, 0.2)])
    };
    outdoors(&driven(&all, if heavy { 2.8 } else { 2.0 }), if heavy { 0.55 } else { 0.4 }, rng)
}

/// A window going: the crack through it, then its pieces falling for half a second.
fn glass(rng: &mut Rng) -> Vec<f32> {
    let n = frames(1.15);
    let crack = Filter::high(1800.0, 0.7).over(&burst(n, 0.0002, 0.05, rng));
    let mut pane = blows(n, 10, 0.03, 0.0008, rng);
    pane = Ringing::new(&scattered(18, 900.0, 9000.0, 0.09, rng)).over(&pane);
    let mut pieces = vec![0.0; n];
    for _ in 0..95 {
        let at = 0.015 + 0.8 * rng.unit().powf(1.7);
        let base = rng.between(2600.0, 7600.0);
        // A splinter has a few pitches of its own, none a simple part of another.
        let modes = [(base, rng.between(0.03, 0.11), 1.0), (base * rng.between(1.4, 1.7), 0.05, 0.6), (base * rng.between(2.1, 2.7), 0.03, 0.4)];
        let mut hit = vec![1.0];
        hit.resize(frames(0.1), 0.0);
        lay(&mut pieces, at, &Ringing::new(&modes).over(&hit), rng.unit().powi(2) * (1.0 - at));
    }
    outdoors(&layers(&[(&crack, 0.9), (&pane, 0.6), (&pieces, 0.75)]), 0.12, rng)
}

/// Ten tonnes coming down on its springs: the blow, the springs' clank, and then every seat,
/// window and panel in the bus shaking itself still.
fn landing(rng: &mut Rng) -> Vec<f32> {
    let n = frames(1.3);
    let down = thump(n, rng.between(88.0, 100.0), rng.between(38.0, 46.0), 0.36);
    let mut again = vec![0.0; n];
    lay(&mut again, rng.between(0.21, 0.27), &thump(frames(0.4), 70.0, 42.0, 0.25), 1.0);
    let clank = Ringing::new(&scattered(12, 180.0, 1900.0, 0.24, rng)).over(&blows(n, 4, 0.05, 0.0035, rng));
    let mut rattle = vec![0.0; n];
    for _ in 0..7 {
        // Each loose thing knocks quicker and softer until it lies still.
        let (mut at, mut gap, mut loud) = (rng.between(0.0, 0.07), rng.between(0.045, 0.1), rng.between(0.4, 1.0));
        let modes = scattered(6, rng.between(260.0, 1100.0), 4400.0, 0.06, rng);
        while loud > 0.03 && at < 1.15 {
            let mut hit = burst(frames(0.0012), 0.0, 0.0012, rng);
            hit.resize(frames(0.08), 0.0);
            lay(&mut rattle, at, &unit(&Ringing::new(&modes).over(&hit)), loud);
            at += gap * rng.between(0.85, 1.15);
            (gap, loud) = (gap * 0.93, loud * 0.8);
        }
    }
    let creak = Filter::band(340.0, 3.0).over(&burst(n, 0.05, 0.5, rng));
    outdoors(&driven(&layers(&[(&down, 1.0), (&again, 0.4), (&clank, 0.42), (&rattle, 0.36), (&creak, 0.12)]), 2.0), 0.2, rng)
}

/// A tyre going: a bang, the air rushing out after it, and the rubber beating as it empties.
fn tyre_burst(rng: &mut Rng) -> Vec<f32> {
    let n = frames(1.5);
    let bang = Filter::low(2600.0, 0.6).over(&burst(n, 0.0002, 0.075, rng));
    let push = thump(n, 190.0, 70.0, 0.13);
    let mut band = Filter::band(4000.0, 0.7);
    let beats = rng.between(24.0, 30.0);
    let air: Vec<f32> = fading(n, 0.012, 1.25).enumerate().map(|(at, loud)| {
        let t = at as f32 / RATE as f32;
        if at % 32 == 0 {
            // Lower and lower as there is less behind it.
            band.move_band(900.0 + 3600.0 * (-2.6 * t).exp(), 0.7);
        }
        let beat = 1.0 - 0.55 * smooth(t / 0.25) * (0.5 + 0.5 * (TAU * beats * t * (1.0 - 0.22 * t)).sin());
        band.run(rng.both()) * loud * beat
    }).collect();
    outdoors(&driven(&layers(&[(&bang, 1.0), (&push, 0.8), (&air, 0.42)]), 2.0), 0.5, rng)
}

/// One heavy round fired out of doors: the front of the blast, a short dull roar behind it,
/// and the country answering.
fn gun(rng: &mut Rng) -> Vec<f32> {
    let n = frames(0.42);
    let long = rng.between(0.0028, 0.0036);
    // Up in an instant, down through nothing to as far below, and back.
    let mut front: Vec<f32> = (0..n).map(|at| at as f32 / RATE as f32 / long).map(|t| if t < 2.6 { (1.0 - t) * (-0.9 * t).exp() } else { 0.0 }).collect();
    front = Filter::low(9000.0, 0.7).over(&front);
    let roar = Filter::low(rng.between(1250.0, 1600.0), 0.7).over(&burst(n, 0.0004, 0.12, rng));
    let snap = Filter::high(2600.0, 0.7).over(&burst(n, 0.0001, 0.016, rng));
    let push = thump(n, 150.0, 60.0, 0.11);
    let mut action = vec![0.0; n];
    // The works going back and forward again.
    for (at, loud) in [(0.055, 1.0), (0.098, 0.7)] {
        let mut hit = burst(frames(0.001), 0.0, 0.001, rng);
        hit.resize(frames(0.06), 0.0);
        lay(&mut action, at + rng.near() * 0.004, &Ringing::new(&scattered(6, 1700.0, 6500.0, 0.04, rng)).over(&hit), loud);
    }
    outdoors(&driven(&layers(&[(&front, 1.0), (&roar, 0.8), (&snap, 0.5), (&push, 0.6), (&action, 0.05)]), 2.8), 0.8, rng)
}

/// A round striking the bus: a hard tick and the panel ringing; now and then it glances and
/// goes off singing.
fn bullet_metal(glances: bool, rng: &mut Rng) -> Vec<f32> {
    let n = frames(0.55);
    let tick = Filter::high(1500.0, 0.7).over(&burst(n, 0.0001, 0.008, rng));
    let base = rng.between(520.0, 940.0);
    let panel = Ringing::new(&scattered(22, base, 8200.0, 0.3, rng)).over(&burst(n, 0.0001, 0.0016, rng));
    let thud = thump(n, 320.0, 170.0, 0.05);
    let (from, to) = (rng.between(2900.0, 3700.0), rng.between(1200.0, 1700.0));
    let mut turn = 0.0f32;
    let wobble = rng.between(70.0, 110.0);
    let song: Vec<f32> = fading(n, 0.02, 0.55).enumerate().map(|(at, loud)| {
        let t = at as f32 / RATE as f32;
        // Tumbling, so its note shakes.
        let hertz = to + (from - to) * (-5.0 * t).exp() + 60.0 * (TAU * wobble * t).sin();
        turn = (turn + TAU * hertz / RATE as f32) % TAU;
        loud * (turn.sin() + 0.35 * (2.0 * turn).sin() + 0.4 * rng.both())
    }).collect();
    let song = Filter::band(2200.0, 0.8).over(&song);
    outdoors(&layers(&[(&tick, 0.9), (&panel, 0.8), (&thud, 0.35), (&song, if glances { 0.4 } else { 0.0 })]), 0.2, rng)
}

/// A round going by: the crack it drags with it, and the air closing behind.
fn bullet_pass(rng: &mut Rng) -> Vec<f32> {
    let n = frames(0.4);
    let long = 0.00045;
    let crack: Vec<f32> = (0..n).map(|at| at as f32 / RATE as f32 / long).map(|t| if t < 2.0 { 1.0 - t } else { 0.0 }).collect();
    let snap = Filter::high(1800.0, 0.7).over(&burst(n, 0.0001, 0.02, rng));
    let mut band = Filter::band(3000.0, 1.5);
    let from = rng.between(3000.0, 4200.0);
    let rush: Vec<f32> = fading(n, 0.006, 0.3).enumerate().map(|(at, loud)| {
        if at % 16 == 0 {
            band.move_band(700.0 + from * (-11.0 * at as f32 / RATE as f32).exp(), 1.5);
        }
        band.run(rng.both()) * loud
    }).collect();
    outdoors(&layers(&[(&crack, 0.8), (&snap, 0.5), (&rush, 0.6)]), 0.35, rng)
}

/// A fence rail or a signpost breaking: a few cracks one on another and splinters tearing.
fn wood(rng: &mut Rng) -> Vec<f32> {
    let n = frames(0.6);
    let mut cracks = vec![0.0; n];
    let mut at = 0.0;
    for k in 0..4 + rng.below(3) {
        let modes = scattered(9, rng.between(230.0, 420.0), 3600.0, 0.055, rng);
        let mut hit = burst(frames(0.0016), 0.0001, 0.0016, rng);
        hit.resize(frames(0.12), 0.0);
        lay(&mut cracks, at, &unit(&Ringing::new(&modes).over(&hit)), if k == 0 { 1.0 } else { rng.between(0.3, 0.8) });
        at += rng.between(0.012, 0.06);
    }
    let tearing = Filter::band(1900.0, 0.6).over(&blows(n, 60, 0.26, 0.0012, rng));
    let knock = thump(n, 230.0, 120.0, 0.07);
    // The pieces coming down.
    let mut falls = vec![0.0; n];
    for _ in 0..4 {
        let modes = scattered(5, rng.between(420.0, 800.0), 2600.0, 0.04, rng);
        let mut hit = burst(frames(0.0015), 0.0, 0.0015, rng);
        hit.resize(frames(0.08), 0.0);
        lay(&mut falls, rng.between(0.25, 0.5), &unit(&Ringing::new(&modes).over(&hit)), rng.between(0.3, 1.0));
    }
    outdoors(&layers(&[(&cracks, 1.0), (&tearing, 0.45), (&knock, 0.5), (&falls, 0.16)]), 0.3, rng)
}

/// The brakes letting their air go: a valve's click, a hard hiss, and a last breath.
fn air_brake(rng: &mut Rng) -> Vec<f32> {
    let n = frames(0.85);
    let mut band = Filter::band(5000.0, 0.5);
    let long = rng.between(0.34, 0.46);
    let hiss: Vec<f32> = (0..n).map(|at| {
        let t = at as f32 / RATE as f32;
        if at % 32 == 0 {
            band.move_band(2600.0 + 3400.0 * (-3.0 * t).exp(), 0.5);
        }
        let loud = (t / 0.006).min(1.0) * if t < long { 1.0 - 0.45 * t / long } else { 0.55 * (-(t - long) / 0.05).exp() };
        band.run(rng.both()) * loud
    }).collect();
    let mut last = vec![0.0; n];
    lay(&mut last, long + 0.09, &burst(frames(0.2), 0.012, 0.13, rng), 1.0);
    let last = Filter::band(1900.0, 0.6).over(&last);
    let valve = Ringing::new(&scattered(7, 480.0, 3800.0, 0.05, rng)).over(&blows(n, 2, 0.01, 0.0015, rng));
    outdoors(&layers(&[(&hiss, 1.0), (&last, 0.35), (&valve, 0.4)]), 0.15, rng)
}

/// Two short rising calls on the siren's horn, or one and a held note.
fn police_horn(variant: usize, rng: &mut Rng) -> Vec<f32> {
    let n = frames(0.62);
    let calls: &[(f32, f32, f32, f32)] = if variant == 0 { &[(0.0, 0.2, 560.0, 1180.0), (0.25, 0.26, 560.0, 1260.0)] } else { &[(0.0, 0.17, 600.0, 1240.0), (0.21, 0.32, 760.0, 740.0)] };
    let mut out = vec![0.0; n];
    for (at, long, from, to) in calls {
        let many = frames(*long);
        let line = |t: f32| from * (to / from).powf(t.powf(0.7));
        let tone = sung(many, line, |k, over| (if k % 2 == 1 { 1.0 } else { 0.35 }) / k as f32 / (1.0 + (over / 5200.0).powi(2)), 13);
        let shaped: Vec<f32> = tone.iter().enumerate().map(|(step, x)| x * (step.min(many - step) as f32 / frames(0.012) as f32).min(1.0)).collect();
        lay(&mut out, *at, &unit(&shaped), 1.0);
    }
    let horn = Filter::high(480.0, 0.8).over(&driven(&out, 1.4));
    outdoors(&layers(&[(&horn, 1.0), (&Filter::band(1500.0, 1.1).over(&horn), 0.5)]), 0.35, rng)
}

/// The radio: the key going down, a wash of static that opens and shuts, the key coming up.
/// Nobody speaks.
fn radio(variant: usize, rng: &mut Rng) -> Vec<f32> {
    let long = [0.34, 0.5, 0.24][variant % 3];
    let n = frames(long + 0.12);
    let mut clicks = vec![0.0; n];
    for at in [0.0, 0.028, long + 0.03] {
        lay(&mut clicks, at, &burst(frames(0.0015), 0.0, 0.0012, rng), rng.between(0.6, 1.0));
    }
    let clicks = Ringing::new(&[(1150.0, 0.012, 1.0), (2300.0, 0.008, 0.8), (3100.0, 0.006, 0.5)]).over(&clicks);
    let steps: Vec<f32> = (0..40).map(|_| rng.between(0.35, 1.0)).collect();
    let hiss: Vec<f32> = (0..n).map(|at| {
        let t = at as f32 / RATE as f32;
        let open = smooth((t - 0.035) / 0.006) * (1.0 - smooth((t - long) / 0.004));
        let tail = if t > long - 0.07 { 1.5 } else { 0.55 };
        // It crackles as the signal comes and goes.
        open * tail * steps[(t * 85.0) as usize % steps.len()] * rng.both()
    }).collect();
    let hiss = Filter::low(3300.0, 1.1).over(&Filter::high(520.0, 0.9).over(&hiss));
    driven(&layers(&[(&hiss, 0.9), (&clicks, 0.8)]), 1.5)
}

/// What the bell's gong rings with: a struck steel dome's pitches, in no simple order.
const GONG: [Mode; 8] = [(655.0, 1.1, 0.35), (1240.0, 1.5, 1.0), (1251.0, 1.4, 0.7), (2130.0, 1.0, 0.8), (3270.0, 0.7, 0.75), (4610.0, 0.45, 0.55), (6080.0, 0.3, 0.4), (7690.0, 0.2, 0.3)];

/// The bell on the school's wall, rung by a hammer that an electric magnet keeps throwing.
fn bell(rng: &mut Rng) -> Vec<f32> {
    let n = frames(2.5);
    let mut hits = vec![0.0; n];
    let mut at = 0.0;
    while at < 1.45 {
        lay(&mut hits, at, &burst(frames(0.0009), 0.0, 0.0009, rng), rng.between(0.75, 1.0));
        at += 1.0 / 17.0 * rng.between(0.96, 1.04);
    }
    struck(&hits, 0.35, rng)
}

fn struck(hits: &[f32], much: f32, rng: &mut Rng) -> Vec<f32> {
    let gong = Ringing::new(&GONG).over(hits);
    let hammer = Ringing::new(&[(820.0, 0.02, 0.7), (1900.0, 0.012, 1.0), (3300.0, 0.008, 0.6)]).over(hits);
    outdoors(&driven(&layers(&[(&gong, 1.0), (&hammer, 0.3)]), 1.2), much, rng)
}

/// The same bell with its battery dying: the hammer slows and tires, the note sags, and a
/// last stroke hardly lands.
fn bell_running_down(rng: &mut Rng) -> Vec<f32> {
    let n = frames(3.4);
    let mut hits = vec![0.0; n];
    let (mut at, mut gap, mut loud) = (0.0, 1.0 / 16.0, 1.0);
    while at < 2.7 {
        lay(&mut hits, at, &burst(frames(0.0009), 0.0, 0.0009, rng), loud);
        at += gap;
        (gap, loud) = (gap * 1.115, loud * 0.93);
    }
    let whole = struck(&hits, 0.25, rng);
    // Played slower and slower: by the end, a good way flat.
    let mut out = Vec::with_capacity(whole.len() * 3 / 2);
    let mut from = 0.0f32;
    while (from as usize) + 1 < whole.len() {
        let (first, part) = (from as usize, from.fract());
        out.push(whole[first] * (1.0 - part) + whole[first + 1] * part);
        from += 1.0 - 0.42 * smooth(from / RATE as f32 / 2.8);
    }
    out
}

/// Gas burning at two nozzles: a tearing roar, the flutter of the flame going back and forward,
/// and over it the thin scream of the valves.
fn jet(rng: &mut Rng) -> Vec<f32> {
    let n = frames(2.6);
    let flutter = between(&wander(n, 150, rng), 0.35, 1.0);
    let body = times(&Filter::band(240.0, 0.5).round(&noise(n, rng)), &flutter);
    let tear = times(&Filter::band(1300.0, 0.45).round(&noise(n, rng)), &between(&wander(n, 260, rng), 0.3, 1.0));
    let hiss = Filter::high(4200.0, 0.6).round(&noise(n, rng));
    let drift = wander(n, 13, rng);
    let scream = sung(n, |t| 1870.0 * (1.0 + 0.012 * drift[((t * n as f32) as usize).min(n - 1)]), |k, _| [1.0, 0.35, 0.2][k - 1], 3);
    finish_loop(&driven(&layers(&[(&body, 1.0), (&tear, 0.8), (&hiss, 0.25), (&scream, 0.12)]), 1.8), 0.2)
}

/// A valve thrown open, and gas filling a line: the note climbs as it fills, and stops short.
fn took_nitro(rng: &mut Rng) -> Vec<f32> {
    let n = frames(1.1);
    let valve = Ringing::new(&scattered(9, 700.0, 5200.0, 0.09, rng)).over(&blows(n, 3, 0.05, 0.0015, rng));
    let mut band = Filter::band(700.0, 3.0);
    let long = 0.72;
    let fill: Vec<f32> = (0..n).map(|at| {
        let t = at as f32 / RATE as f32;
        if at % 32 == 0 {
            band.move_band(600.0 * (4600.0f32 / 600.0).powf((t / long).min(1.0)), 2.6);
        }
        let loud = smooth(t / 0.03) * if t < long { 0.4 + 0.6 * t / long } else { (-(t - long) / 0.035).exp() };
        band.run(rng.both()) * loud
    }).collect();
    let note = sung(n, |t| 330.0 * (1980.0f32 / 330.0).powf((t * 1.1 / long).min(1.0)), |k, _| 0.55f32.powi(k as i32), 5);
    let note: Vec<f32> = note.iter().enumerate().map(|(at, x)| {
        let t = at as f32 / RATE as f32;
        x * smooth(t / 0.05) * if t < long { 0.5 + 0.5 * t / long } else { (-(t - long) / 0.09).exp() }
    }).collect();
    outdoors(&layers(&[(&valve, 0.7), (&fill, 0.9), (&note, 0.42)]), 0.25, rng)
}

/// A wheel gun: three quick runs of hammering, each ending higher as its bolt comes tight.
fn took_tyres(rng: &mut Rng) -> Vec<f32> {
    let n = frames(1.15);
    let mut hits = vec![0.0; n];
    let mut motor = vec![0.0; n];
    for k in 0..3 {
        let from = 0.33 * k as f32;
        let mut at = from;
        while at < from + 0.24 {
            lay(&mut hits, at, &burst(frames(0.0012), 0.0, 0.0011, rng), rng.between(0.7, 1.0));
            at += 1.0 / (31.0 + 26.0 * (at - from) / 0.24);
        }
        let whirr = sung(frames(0.27), |t| 260.0 + 210.0 * t, |k, _| 1.0 / k as f32, 12);
        let whirr: Vec<f32> = whirr.iter().enumerate().map(|(at, x)| x * smooth(at as f32 / frames(0.02) as f32) * (1.0 - smooth((at as f32 / frames(0.27) as f32 - 0.85) / 0.15))).collect();
        lay(&mut motor, from, &whirr, 1.0);
    }
    let socket = Ringing::new(&[(1420.0, 0.05, 0.8), (2210.0, 0.045, 1.0), (3370.0, 0.035, 0.8), (5120.0, 0.02, 0.5), (640.0, 0.04, 0.5)]).over(&hits);
    let mut home = vec![0.0; n];
    lay(&mut home, 0.94, &Ringing::new(&[(880.0, 0.3, 1.0), (1320.0, 0.26, 0.8), (2640.0, 0.16, 0.4)]).over(&{
        let mut hit = burst(frames(0.001), 0.0, 0.001, rng);
        hit.resize(frames(0.2), 0.0);
        hit
    }), 1.0);
    outdoors(&driven(&layers(&[(&socket, 1.0), (&motor, 0.28), (&home, 0.7)]), 1.4), 0.2, rng)
}

/// Half a tonne of steel dropped into its brackets, and ringing.
fn took_blade(rng: &mut Rng) -> Vec<f32> {
    let n = frames(1.5);
    let mut hits = blows(n, 5, 0.03, 0.003, rng);
    lay(&mut hits, 0.19, &burst(frames(0.006), 0.0, 0.004, rng), 0.7);
    let plate = Ringing::new(&[(196.0, 1.3, 1.0), (311.0, 1.1, 0.8), (523.0, 0.9, 0.75), (741.0, 0.7, 0.6), (1187.0, 0.5, 0.5), (1890.0, 0.3, 0.35), (2960.0, 0.2, 0.25)]).over(&hits);
    let drop = thump(n, 120.0, 46.0, 0.4);
    outdoors(&driven(&layers(&[(&plate, 1.0), (&drop, 0.9)]), 1.8), 0.4, rng)
}

/// A lattice of spikes flattened by something that does not mind: a run of small hard snaps
/// and the strip slapping the ground.
fn held(rng: &mut Rng) -> Vec<f32> {
    let n = frames(0.6);
    let snaps = Ringing::new(&scattered(14, 1300.0, 7800.0, 0.07, rng)).over(&blows(n, 26, 0.2, 0.0009, rng));
    let slap = Filter::band(900.0, 0.6).over(&burst(n, 0.0004, 0.05, rng));
    let rubber = thump(n, 160.0, 82.0, 0.13);
    outdoors(&driven(&layers(&[(&snaps, 1.0), (&slap, 0.6), (&rubber, 0.7)]), 1.6), 0.25, rng)
}

/// A car leaving the ground: the blade's own deep note, and the weight going.
fn thrown(rng: &mut Rng) -> Vec<f32> {
    let n = frames(1.4);
    let hits = blows(n, 7, 0.05, 0.004, rng);
    let by = rng.between(0.93, 1.07);
    let plate = Ringing::new(&[(131.0 * by, 1.1, 1.0), (207.0 * by, 0.9, 0.9), (349.0 * by, 0.7, 0.7), (612.0 * by, 0.45, 0.5), (1040.0 * by, 0.3, 0.35)]).over(&hits);
    let boom = thump(n, rng.between(130.0, 150.0), 34.0, 0.7);
    let mut band = Filter::band(300.0, 0.7);
    let rush: Vec<f32> = fading(n, 0.08, 0.7).enumerate().map(|(at, loud)| {
        if at % 32 == 0 {
            band.move_band(250.0 + 1500.0 * smooth(at as f32 / RATE as f32 / 0.35), 0.7);
        }
        band.run(rng.both()) * loud
    }).collect();
    outdoors(&driven(&layers(&[(&plate, 0.9), (&boom, 1.0), (&rush, 0.45)]), 2.2), 0.6, rng)
}

/// A small dry knock, as of a switch on a dashboard.
fn tick() -> Vec<f32> {
    let mut hit: Vec<f32> = (0..30).map(|at| (PI * at as f32 / 30.0).sin().powi(2)).collect();
    hit.resize(frames(0.05), 0.0);
    Filter::high(400.0, 0.7).over(&Ringing::new(&[(980.0, 0.02, 0.7), (1760.0, 0.014, 1.0), (3050.0, 0.007, 0.5)]).over(&hit))
}

/// Every sound, in the order of [`Loop::ALL`] and then [`Shot::ALL`] with each one's
/// variants together; shared out between a few threads, so that the game isn't kept waiting.
pub fn make_all() -> Vec<Made> {
    enum Job {
        Round(Loop),
        Once(Shot, usize),
    }
    let mut jobs: Vec<Job> = Loop::ALL.map(Job::Round).into();
    jobs.extend(Shot::ALL.iter().flat_map(|shot| (0..shot.variants()).map(|variant| Job::Once(*shot, variant))));
    let next = AtomicUsize::new(0);
    let threads = std::thread::available_parallelism().map_or(2, |cores| cores.get()).clamp(1, 6);
    let mut made: Vec<(usize, Made)> = std::thread::scope(|scope| {
        let work = || {
            let mut mine = Vec::new();
            loop {
                let at = next.fetch_add(1, Ordering::Relaxed);
                let Some(job) = jobs.get(at) else { return mine };
                mine.push((
                    at,
                    match job {
                        Job::Round(which) => Made { name: format!("{which:?}"), looping: true, samples: make_loop(*which) },
                        Job::Once(which, variant) => Made { name: format!("{which:?}{}", variant + 1), looping: false, samples: make_shot(*which, *variant) },
                    },
                ));
            }
        };
        let workers: Vec<_> = (0..threads).map(|_| scope.spawn(work)).collect();
        workers.into_iter().flat_map(|worker| worker.join().expect("making a sound")).collect()
    });
    made.sort_by_key(|(at, _)| *at);
    made.into_iter().map(|(_, made)| made).collect()
}

#[cfg(test)]
mod tests {
    use super::super::measure::*;
    use super::*;
    use std::sync::OnceLock;

    fn all() -> &'static [Made] {
        static ALL: OnceLock<Vec<Made>> = OnceLock::new();
        ALL.get_or_init(make_all)
    }

    fn sound(which: Loop) -> &'static [f32] {
        let name = format!("{which:?}");
        &all().iter().find(|made| made.name == name).unwrap().samples
    }

    fn shot(which: Shot, variant: usize) -> &'static [f32] {
        let name = format!("{which:?}{}", variant + 1);
        &all().iter().find(|made| made.name == name).unwrap().samples
    }

    #[test]
    fn every_loop_joins_without_a_click() {
        for made in all().iter().filter(|made| made.looping) {
            assert!(rms(&made.samples) > 0.01, "{} is silent", made.name);
            assert!(join(&made.samples) < 1.2, "{}: {}", made.name, join(&made.samples));
        }
    }

    #[test]
    fn no_sound_goes_past_its_ends_or_leans_to_one_side() {
        for Made { name, samples, .. } in all() {
            assert!(samples.iter().all(|x| x.is_finite() && x.abs() <= 0.96), "{name}: {}", peak(samples));
            let middle = samples.iter().sum::<f32>() / samples.len() as f32;
            assert!(middle.abs() < 0.004, "{name} leans by {middle}");
        }
    }

    #[test]
    fn nothing_is_silent() {
        for Made { name, samples, looping } in all() {
            assert!(peak(samples) > 0.25, "{name}: {}", peak(samples));
            assert!(rms(samples) > if *looping { 0.08 } else { 0.01 }, "{name}: {}", rms(samples));
        }
    }

    /// One heard once ends in silence, and waits to begin for as long as the mixer needs.
    #[test]
    fn a_sound_heard_once_begins_and_ends_quietly() {
        for made in all().iter().filter(|made| !made.looping) {
            let (first, last) = (made.samples[..frames(LEAD)].iter(), made.samples.iter().rev().take(20));
            assert!(peak(&made.samples) > 0.9 && first.chain(last).all(|x| x.abs() < 0.002), "{}", made.name);
        }
    }

    #[test]
    fn no_two_variants_are_the_same_sound() {
        for which in Shot::ALL {
            for (a, b) in (0..which.variants()).flat_map(|b| (0..b).map(move |a| (a, b))) {
                assert_ne!(shot(which, a), shot(which, b), "{which:?}");
            }
        }
    }

    /// A six-cylinder four-stroke fires three times a turn: 55 times a second at 1100 rpm,
    /// and so 35 played as slow as 700 rpm. It is also a little uneven from cylinder to
    /// cylinder, and so is heard once every two turns.
    #[test]
    fn the_bus_fires_three_times_a_turn() {
        for which in [Loop::EngineIdle, Loop::EngineLoad] {
            let samples = sound(which);
            let fires = ENGINE_RPM / 60.0 * 3.0;
            assert!((fires * 700.0 / ENGINE_RPM - 35.0).abs() < 0.01);
            let (at, off) = (tone(samples, fires), tone(samples, fires * 1.27).max(tone(samples, fires * 0.8)));
            assert!(at > 0.02 && at > 8.0 * off, "{which:?}: {at} against {off}");
            let strongest = (80..150).map(|half| half as f32 * 0.5).max_by(|a, b| tone(samples, *a).total_cmp(&tone(samples, *b))).unwrap();
            assert_eq!(strongest, fires, "{which:?}");
            let cycle = tone(samples, ENGINE_RPM / 120.0 * 4.0);
            assert!(cycle > 3.0 * tone(samples, ENGINE_RPM / 120.0 * 3.6), "{which:?} is too even: {cycle}");
        }
    }

    #[test]
    fn the_police_cars_eight_fires_four_times_a_turn() {
        let fires = PETROL_RPM / 60.0 * 4.0;
        let samples = sound(Loop::Petrol);
        assert!(tone(samples, fires) > 8.0 * tone(samples, fires * 1.13), "{}", tone(samples, fires));
    }

    /// The pitch of a siren every twentieth of a second.
    fn line(samples: &[f32], low: f32, high: f32) -> Vec<f32> {
        samples.chunks_exact(frames(0.05)).map(|part| pitch(part, low, high)).collect()
    }

    #[test]
    fn the_wail_sweeps_slowly_and_the_yelp_fast() {
        let ends = |line: &[f32]| (line.iter().copied().fold(f32::MAX, f32::min), line.iter().copied().fold(0.0, f32::max));
        let wail = line(sound(Loop::Wail), 450.0, 1700.0);
        let (low, high) = ends(&wail);
        assert!((560.0..720.0).contains(&low) && (1250.0..1450.0).contains(&high), "{low} to {high}");
        let falls = |line: &[f32], middle: f32| line.windows(2).filter(|pair| pair[0] >= middle && pair[1] < middle).count() as f32;
        let seconds = |which| sound(which).len() as f32 / RATE as f32;
        let slow = falls(&wail, 1000.0) / seconds(Loop::Wail);
        let fast = falls(&line(sound(Loop::Yelp), 450.0, 1700.0), 1000.0) / seconds(Loop::Yelp);
        assert!((0.12..0.35).contains(&slow) && (2.0..4.5).contains(&fast), "{slow} and {fast} a second");
        let (low, high) = ends(&line(sound(Loop::Armour), 80.0, 700.0));
        assert!(low > 70.0 && high < 520.0, "the armoured truck's is deeper: {low} to {high}");
    }

    /// Dull things are dull and bright ones bright, as they are to one another.
    #[test]
    fn sounds_lie_where_the_real_ones_do() {
        let of = |samples: &[f32]| centroid(samples);
        assert!(of(sound(Loop::Soil)) < 0.7 * of(sound(Loop::Tarmac)), "soil rumbles, tarmac hisses");
        assert!(of(sound(Loop::Wind)) < of(sound(Loop::Steam)));
        assert!(of(sound(Loop::Rotor)) < 1500.0);
        assert!(of(shot(Shot::HeavyCrash, 0)) < of(shot(Shot::LightCrash, 0)));
        assert!(of(shot(Shot::LightCrash, 0)) < of(shot(Shot::Glass, 0)));
        assert!(of(shot(Shot::Glass, 0)) > 4000.0);
        assert!(of(shot(Shot::Landing, 0)) < 2200.0);
    }

    #[test]
    fn the_flat_tyre_slaps_once_a_turn() {
        // The bus's wheel, half a metre from its middle to the ground.
        let turn = std::f32::consts::TAU * 0.5 / FLAT_SPEED;
        let samples = sound(Loop::Flat);
        let turns = samples.len() as f32 / RATE as f32 / turn;
        assert!((turns - turns.round()).abs() < 0.001, "{turns} turns");
        // Loudest at the same place in every turn.
        let most: Vec<f32> = samples
            .chunks((turn * RATE as f32).round() as usize)
            .filter(|part| part.len() > 1000)
            .map(|part| part.iter().enumerate().max_by(|a, b| a.1.abs().total_cmp(&b.1.abs())).unwrap().0 as f32 / part.len() as f32)
            .collect();
        assert!(most.len() >= 3 && most.iter().all(|at| (at - most[0]).abs() < 0.12), "{most:?}");
    }

    /// The bell at the end runs down: its strokes come further and further apart.
    #[test]
    fn the_last_bell_runs_down() {
        let (start, end) = (shot(Shot::BellStart, 0), shot(Shot::BellEnd, 0));
        assert!(centroid(&end[end.len() / 2..end.len() * 3 / 4]) < 0.85 * centroid(&start[..start.len() / 2]));
    }
}
