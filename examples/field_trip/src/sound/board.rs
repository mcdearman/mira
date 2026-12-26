//! The mixing: from how things are to what is played, how loud, on which side and how high.
//!
//! The board knows nothing of the engine's mixer: it keeps a list of voices, which
//! [`super::plugin`] makes the engine play, and which the tests and `field_trip sounds` mix
//! for themselves.
//!
//! The engine's buses have no limiter, so the board is its own: it knows how loud every sound
//! is about to be from its envelope, and makes room before it is. What goes on and on gives
//! way first, and comes back slowly.

use super::synth::Rng;
use super::*;

/// Who hears: where, and which way is right.
#[derive(Clone, Copy, Debug)]
pub struct Ear {
    pub at: Vec3,
    pub right: Vec3,
}

/// What a voice is the sound of.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Part {
    Own(Loop),
    Siren(u32, SirenKind),
    Car(u32),
    Once(Shot),
}

/// Something playing.
#[derive(Clone, Debug)]
pub struct Voice {
    /// Told apart from every other there has been.
    pub number: u64,
    pub part: Part,
    /// Its place among [`Sounds`]' clips.
    pub clip: usize,
    /// How loud it is to be played, all told; and where between the ears, and how high.
    pub out: f32,
    pub pan: f32,
    pub pitch: f32,
    /// How loud it is asked to be, and is before room is made for others.
    asked: f32,
    gain: f32,
    /// How long it takes to get most of the way to what is asked, in seconds.
    eases: f32,
    /// How much of the sound has been played, in seconds of it.
    played: f32,
}

/// How many sirens, and how many police engines, are heard at once.
const MOST_SIRENS: usize = 4;
const MOST_CARS: usize = 5;
/// How many sounds of one kind, and how many of all kinds, are heard at once of those heard
/// once: more only make a roar.
const MOST_OF_A_KIND: usize = 4;
const MOST_ONCE: usize = 16;
/// A loop that is to be no louder than this isn't played.
const NOTHING: f32 = 0.0008;
/// All of what is heard once may come to this much, and everything to that.
const ROOM_ONCE: f32 = 0.76;
const ROOM: f32 = 0.97;
/// The sirens together may be this much as loud to an ear as the bus's own engine.
const UNDER_ENGINE: f32 = 0.7;
/// Metres a second.
const SOUND_GOES: f32 = 343.0;

/// The bus's engine idling and as fast as it may go, in turns a minute.
const IDLES: f32 = 700.0;
const RED: f32 = 2600.0;

#[derive(Default)]
pub struct Board {
    pub voices: Vec<Voice>,
    next: u64,
    /// The engine as it is heard: how fast it turns, how hard it works, and whether it runs,
    /// each a little behind what the game says.
    turning: f32,
    working: f32,
    running: f32,
    /// How far off each police vehicle was, and how fast that was closing, in metres a second.
    closing: HashMap<u32, (f32, f32)>,
    /// Which variant of each was last heard.
    last: HashMap<Shot, usize>,
    /// How much of everything that goes on is taken away to make room for what is heard once,
    /// and how much of what is heard once for itself.
    taken: f32,
    taken_once: f32,
}

/// A part of the way from 0 to 1; what is no number is none of it.
fn part(value: f32) -> f32 {
    if value.is_finite() { value.clamp(0.0, 1.0) } else { 0.0 }
}

/// How much of the way to where it is going something gets in `dt`, if it takes `eases` to
/// get most of it.
fn step_of(dt: f32, eases: f32) -> f32 {
    1.0 - (-dt / eases).exp()
}

/// How loud something is `far` off that is as loud as can be within `near`: half as loud each
/// time it is twice as far, and nothing at `range`.
fn over(far: f32, near: f32, range: f32) -> f32 {
    let end = 1.0 - ((far - near) / (range - near)).clamp(0.0, 1.0);
    near / far.max(near) * end.min(0.25) * 4.0
}

impl Ear {
    /// Between the ears: what is beside the hearer is in both.
    fn side(&self, to: Vec3) -> f32 {
        let far = to.length();
        (to / far.max(1e-3)).dot(self.right) * (far / 4.0).min(1.0) * 0.75
    }
}

/// How near a shot must be to be as loud as it can, and how far off it is heard. Nought is a
/// sound that is nowhere: a menu's, a bell for everyone.
fn reach(shot: Shot) -> (f32, f32) {
    match shot {
        Shot::HeavyCrash | Shot::Gun | Shot::Thrown => (28.0, 900.0),
        Shot::LightCrash | Shot::TyreBurst | Shot::PoliceHorn => (22.0, 600.0),
        Shot::Landing | Shot::WoodSnap | Shot::BulletMetal | Shot::Held => (20.0, 350.0),
        Shot::Glass | Shot::AirBrake => (16.0, 250.0),
        Shot::BulletPass => (12.0, 120.0),
        Shot::Radio | Shot::BellStart | Shot::BellEnd | Shot::Tick | Shot::TookNitro | Shot::TookTyres | Shot::TookBlade => (0.0, 0.0),
    }
}

/// How loud a shot is at its loudest, and how much its pitch varies.
fn weight(shot: Shot) -> (f32, f32) {
    match shot {
        Shot::HeavyCrash => (0.85, 0.07),
        Shot::Gun => (0.7, 0.04),
        Shot::Landing => (0.7, 0.05),
        Shot::TyreBurst => (0.68, 0.05),
        Shot::LightCrash => (0.55, 0.08),
        Shot::WoodSnap => (0.5, 0.08),
        Shot::Glass => (0.42, 0.07),
        Shot::BulletMetal => (0.4, 0.09),
        Shot::BulletPass => (0.38, 0.08),
        Shot::PoliceHorn => (0.22, 0.02),
        Shot::AirBrake => (0.17, 0.05),
        Shot::BellStart | Shot::BellEnd => (0.3, 0.0),
        Shot::Radio => (0.14, 0.02),
        Shot::Tick => (0.18, 0.02),
        Shot::TookNitro | Shot::TookTyres | Shot::TookBlade => (0.42, 0.0),
        Shot::Held => (0.5, 0.06),
        Shot::Thrown => (0.8, 0.05),
    }
}

impl Board {
    /// A frame on: `heard` is how things are, or nothing where the game doesn't say, and
    /// `shots` what has just happened.
    pub fn step(&mut self, dt: f32, heard: Option<&Heard>, shots: &[(Shot, Vec3, f32)], ear: Ear, sounds: &Sounds) {
        let heard = heard.filter(|heard| !heard.paused);
        for voice in &mut self.voices {
            voice.played += dt * voice.pitch;
            if !matches!(voice.part, Part::Once(_)) {
                voice.asked = 0.0;
            }
        }
        // One heard once goes when it has been.
        self.voices.retain(|voice| !matches!(voice.part, Part::Once(_)) || voice.played < sounds.clips[voice.clip].seconds + 0.05);
        let newest = self.next;
        match heard {
            Some(heard) => {
                self.own(dt, heard);
                self.police(dt, heard, ear, sounds);
            }
            None => {
                // Everything goes quickly, but for what the person themself has done.
                for voice in &mut self.voices {
                    if voice.part != Part::Once(Shot::Tick) {
                        (voice.asked, voice.eases) = (0.0, 0.07);
                    }
                }
            }
        }
        for voice in &mut self.voices {
            // One just begun begins at nothing.
            if voice.number < newest {
                voice.gain += (voice.asked - voice.gain) * step_of(dt, voice.eases);
            }
        }
        for (shot, at, loud) in shots {
            if heard.is_some() || *shot == Shot::Tick {
                self.begin(*shot, *at, *loud, ear, sounds);
            }
        }
        self.voices.retain(|voice| voice.asked > 0.0 || voice.gain > NOTHING);
        self.make_room(dt, sounds);
    }

    /// How much of what goes on and on is left, for what else there is.
    pub fn kept(&self) -> f32 {
        1.0 - self.taken
    }

    /// Asks for a loop to be as loud as `loud` this frame, beginning it if it isn't playing.
    fn ask(&mut self, part: Part, clip: usize, loud: f32, pan: f32, pitch: f32, eases: f32) {
        let loud = if loud > NOTHING { loud } else { 0.0 };
        match self.voices.iter_mut().find(|voice| voice.part == part) {
            Some(voice) => (voice.asked, voice.pan, voice.pitch, voice.eases) = (loud, pan, pitch, eases),
            None if loud > 0.0 => {
                self.voices.push(Voice { number: self.next, part, clip, out: 0.0, pan, pitch, asked: loud, gain: 0.0, eases, played: 0.0 });
                self.next += 1;
            }
            None => {}
        }
    }

    /// The bus's own sounds, which are heard the same from wherever the camera is.
    fn own(&mut self, dt: f32, heard: &Heard) {
        let (throttle, slip, grind, on_road) = (part(heard.throttle), part(heard.slip), part(heard.grind), part(heard.on_road));
        let speed = if heard.speed.is_finite() { heard.speed.abs().min(60.0) } else { 0.0 };
        let dead = heard.engine_dead;
        self.turning += (part(heard.engine) - self.turning) * step_of(dt, 0.06);
        self.working += (throttle - self.working) * step_of(dt, 0.12);
        self.running += (if dead { 0.0 } else { 1.0 } - self.running) * step_of(dt, if dead { 0.55 } else { 0.15 });
        let (turning, working, running) = (self.turning, self.working, if self.running < 0.03 { 0.0 } else { self.running });
        let mut own = |which: Loop, loud: f32, pitch: f32, eases: f32| {
            self.ask(Part::Own(which), Sounds::place(which, 0), loud, 0.0, pitch, eases);
        };
        // The engine's two sounds are kept together all the while it runs, so that they stay
        // in step with one another.
        let pitch = (IDLES + (RED - IDLES) * turning) / made::ENGINE_RPM * (0.35 + 0.65 * running);
        let fast = 0.7 + 0.3 * turning;
        own(Loop::EngineIdle, running * (0.40 - 0.2 * working) * fast, pitch, 0.05);
        own(Loop::EngineLoad, running * (0.05 + 0.45 * working.powf(0.8)) * fast, pitch, 0.05);

        // On its side the bus isn't on its tyres.
        let rolling = 1.0 - 0.8 * grind;
        let fast = (speed / 25.0).min(1.3);
        own(Loop::Tarmac, 0.12 * on_road * fast.powf(1.3) * rolling, 0.7 + 0.4 * fast, 0.08);
        own(Loop::Soil, (0.36 * fast.powf(0.8) + 0.1 * slip * fast.min(0.5)) * (1.0 - on_road) * rolling, 0.72 + 0.4 * fast, 0.08);
        // A little sliding is only heard as more hiss.
        let sliding = ((slip - 0.22) / 0.6).clamp(0.0, 1.0);
        own(Loop::Squeal, 0.21 * sliding * on_road * (speed / 5.0).min(1.0), 0.86 + 0.16 * slip + 0.1 * fast, 0.06);
        let flats = (heard.flats.min(6) as f32).sqrt() / 6f32.sqrt();
        own(Loop::Flat, if heard.flats > 0 { (0.24 + 0.22 * flats) * (speed / 3.0).min(1.0) * rolling } else { 0.0 }, (speed / made::FLAT_SPEED).clamp(0.3, 2.4), 0.06);
        own(Loop::Wind, 0.17 * fast.powf(1.6), 0.75 + 0.45 * fast, 0.2);
        own(Loop::Flag, 0.05 + 0.13 * fast, 0.6 + 0.6 * fast, 0.2);
        own(Loop::Grind, 0.36 * grind * (0.35 + 0.65 * (speed / 8.0).min(1.0)), 0.8 + 0.25 * fast, 0.05);
        own(Loop::Rotor, 0.3 * part(heard.rotor), 1.0, 0.25);
        own(Loop::Steam, if dead { 0.3 } else { 0.0 }, 1.0, if dead { 0.5 } else { 0.1 });
        own(Loop::Jet, if heard.jet { 0.5 } else { 0.0 }, 0.92 + 0.14 * fast, 0.05);
        own(Loop::Horn, if heard.horn { 0.36 } else { 0.0 }, 1.0, 0.018);
    }

    /// The nearest sirens and police engines.
    fn police(&mut self, dt: f32, heard: &Heard, ear: Ear, sounds: &Sounds) {
        let mut near: Vec<(Siren, Vec3, f32)> = heard.sirens.iter().filter(|siren| siren.at.is_finite()).map(|siren| (*siren, siren.at - ear.at, (siren.at - ear.at).length())).collect();
        near.sort_by_key(|(siren, ..)| siren.id);
        near.dedup_by_key(|(siren, ..)| siren.id);
        let was = std::mem::take(&mut self.closing);
        for (siren, _, far) in &near {
            let speed = was.get(&siren.id).map_or(0.0, |(before, speed)| {
                let now = (before - far) / dt;
                // Faster than anything here goes is the camera cutting elsewhere.
                if now.abs() > 90.0 { 0.0 } else { speed + (now - speed) * step_of(dt, 0.15) }
            });
            self.closing.insert(siren.id, (*far, speed));
        }
        // Whoever is heard already keeps their place against one only a little nearer.
        let mut nearest = |heard: &dyn Fn(&Part) -> Option<u32>, most: usize| {
            let playing: Vec<u32> = self.voices.iter().filter_map(|voice| heard(&voice.part)).collect();
            let place = |siren: &Siren, far: f32| if playing.contains(&siren.id) { far * 0.85 - 1.0 } else { far };
            near.sort_by(|a, b| place(&a.0, a.2).total_cmp(&place(&b.0, b.2)));
            near.iter().take(most).copied().collect::<Vec<_>>()
        };
        let sirens = nearest(&|part| if let Part::Siren(id, _) = part { Some(*id) } else { None }, MOST_SIRENS);
        let cars = nearest(&|part| if let Part::Car(id) = part { Some(*id) } else { None }, MOST_CARS);

        let pitch = |closing: &HashMap<u32, (f32, f32)>, id: u32| {
            let speed = closing.get(&id).map_or(0.0, |(_, speed)| *speed);
            // No two vehicles' are quite the same.
            SOUND_GOES / (SOUND_GOES - speed) * (1.0 + 0.012 * ((id * 5 % 7) as f32 - 3.0) / 3.0)
        };
        let of = |kind| match kind {
            SirenKind::Wail => Loop::Wail,
            SirenKind::Yelp => Loop::Yelp,
            SirenKind::Armour => Loop::Armour,
        };
        // Together the sirens are kept under the engine (or, where that is dead, under what
        // it was idling), and the more there are the less each is.
        let engine = [(Loop::EngineIdle, 0.2), (Loop::EngineLoad, 0.03)].map(|(which, least)| {
            let now = self.voices.iter().find(|voice| voice.part == Part::Own(which)).map_or(0.0, |voice| voice.asked);
            now.max(least) * sounds.round(which).loud
        });
        let most = UNDER_ENGINE * engine[0].hypot(engine[1]);
        let asked: Vec<f32> = sirens.iter().map(|(_, _, far)| 0.2 * over(*far, 14.0, 520.0) / (sirens.len() as f32).sqrt()).collect();
        let sum = sirens.iter().zip(&asked).map(|((siren, ..), loud)| (loud * sounds.round(of(siren.kind)).loud).powi(2)).sum::<f32>().sqrt();
        let held = (most / sum.max(1e-6)).min(1.0);
        for ((siren, to, _), loud) in sirens.iter().zip(&asked) {
            let which = of(siren.kind);
            let pitch = pitch(&self.closing, siren.id);
            self.ask(Part::Siren(siren.id, siren.kind), Sounds::place(which, siren.id as usize), loud * held, ear.side(*to), pitch, 0.1);
        }
        for (siren, to, far) in &cars {
            let engine = part(siren.engine);
            let pitch = pitch(&self.closing, siren.id) * (0.36 + 1.9 * engine);
            let loud = 0.27 * (0.45 + 0.55 * engine) * over(*far, 7.0, 130.0) / (cars.len() as f32).powf(0.35);
            self.ask(Part::Car(siren.id), Sounds::place(Loop::Petrol, siren.id as usize), loud, ear.side(*to), pitch, 0.1);
        }
    }

    /// Something has happened: plays one of its sounds, not the one it had last time.
    fn begin(&mut self, shot: Shot, at: Vec3, loud: f32, ear: Ear, sounds: &Sounds) {
        let (most, varies) = weight(shot);
        let (near, range) = reach(shot);
        let to = at - ear.at;
        let (loud, pan) = match range {
            0.0 => (most * part(loud), 0.0),
            _ if !at.is_finite() => return,
            _ => (most * part(loud) * over(to.length(), near, range), ear.side(to)),
        };
        if loud < NOTHING {
            return;
        }
        // Where there are enough already, the least of them gives way, if it is less.
        let left = |voice: &Voice| voice.gain * sounds.clips[voice.clip].about(voice.played, 0.0, 0.15);
        let once: Vec<usize> = (0..self.voices.len()).filter(|at| matches!(self.voices[*at].part, Part::Once(_)) && self.voices[*at].asked > 0.0).collect();
        let same: Vec<usize> = once.iter().copied().filter(|at| self.voices[*at].part == Part::Once(shot)).collect();
        for (many, may) in [(same, MOST_OF_A_KIND), (once, MOST_ONCE)] {
            if many.len() < may {
                continue;
            }
            let least = many.into_iter().min_by(|a, b| left(&self.voices[*a]).total_cmp(&left(&self.voices[*b])));
            match least {
                Some(least) if left(&self.voices[least]) < loud * 0.9 => {
                    (self.voices[least].asked, self.voices[least].eases) = (0.0, 0.01);
                    break;
                }
                _ => return,
            }
        }
        let mut rng = Rng::new(self.next);
        let last = self.last.get(&shot).copied();
        let variant = match (shot.variants(), last) {
            (1, _) => 0,
            (many, None) => rng.below(many),
            // Any but the last.
            (many, Some(last)) => (last + 1 + rng.below(many - 1)) % many,
        };
        self.last.insert(shot, variant);
        let pitch = 1.0 + varies * rng.both();
        self.voices.push(Voice { number: self.next, part: Part::Once(shot), clip: Sounds::shot_place(shot, variant), out: 0.0, pan, pitch, asked: loud, gain: loud, eases: 0.05, played: 0.0 });
        self.next += 1;
    }

    /// Turns things down before they are more than the speakers can give: first what goes on
    /// and on, then what is heard once. Down at once, and up again slowly.
    fn make_room(&mut self, dt: f32, sounds: &Sounds) {
        let (mut once, mut on, mut squares) = (0.0, 0.0, 0.0);
        for voice in &self.voices {
            let clip = &sounds.clips[voice.clip];
            // On one side, a sound is louder in that ear than it is in either in the middle.
            let ear = (1.0 + voice.pan.abs()).min(std::f32::consts::SQRT_2);
            match voice.part {
                // The speakers may be a few hundredths of a second behind or ahead of here.
                Part::Once(_) => once += voice.gain * ear * clip.about(voice.played, 0.05, 0.06 + dt),
                _ => {
                    let most = voice.gain.max(voice.asked) * ear * clip.peak;
                    on += most;
                    squares += most * most;
                }
            }
        }
        // Loops are never all at their most together: what so many unlike sounds come to, and a
        // little over (`field_trip sounds` prints what a drive really comes to).
        let on = squares.sqrt() * 0.85 + on * 0.15;
        let room_once = (ROOM_ONCE / f32::max(once, 1e-6)).min(1.0);
        let room = ((ROOM - once * room_once) / f32::max(on, 1e-6)).min(1.0);
        let back = |was: f32, now: f32, eases: f32| if now > was { now } else { was + (now - was) * step_of(dt, eases) };
        self.taken_once = back(self.taken_once, 1.0 - room_once, 0.12);
        self.taken = back(self.taken, 1.0 - room, 0.14);
        for voice in &mut self.voices {
            voice.out = voice.gain * (1.0 - if matches!(voice.part, Part::Once(_)) { self.taken_once } else { self.taken });
        }
    }
}

impl Clip {
    /// The most in it from `before` seconds ahead of `at` to `after` seconds past it.
    fn about(&self, at: f32, before: f32, after: f32) -> f32 {
        let step = |seconds: f32| (seconds.max(0.0) * 100.0) as usize;
        self.envelope.iter().take(step(at + after) + 1).skip(step(at - before)).copied().fold(0.0, f32::max)
    }
}

#[cfg(test)]
mod tests {
    use super::super::measure::Desk;
    use super::super::synth::Rng;
    use super::*;
    use std::sync::OnceLock;

    const FRAME: f32 = 1.0 / 60.0;
    const EAR: Ear = Ear { at: Vec3::ZERO, right: Vec3::X };

    fn all() -> &'static (Sounds, Assets<Sound>) {
        static ALL: OnceLock<(Sounds, Assets<Sound>)> = OnceLock::new();
        ALL.get_or_init(|| {
            let mut assets = Assets::default();
            (Sounds::make(&mut assets), assets)
        })
    }

    fn driving() -> Heard {
        Heard { throttle: 0.8, engine: 0.6, speed: 20.0, on_road: 1.0, ..Default::default() }
    }

    fn siren(id: u32, at: Vec3) -> Siren {
        Siren { id, at, kind: SirenKind::Wail, engine: 0.6 }
    }

    /// Runs so many seconds of the same thing.
    fn run(board: &mut Board, seconds: f32, heard: &Heard) {
        for _ in 0..(seconds / FRAME) as usize {
            board.step(FRAME, Some(heard), &[], EAR, &all().0);
        }
    }

    fn of(board: &Board, part: Part) -> Option<&Voice> {
        board.voices.iter().find(|voice| voice.part == part)
    }

    /// Everything going at once, as badly as it could.
    fn bedlam() -> Heard {
        Heard {
            throttle: 1.0,
            engine: 1.0,
            speed: 28.0,
            on_road: 0.5,
            slip: 1.0,
            flats: 6,
            grind: 1.0,
            horn: true,
            rotor: 1.0,
            sirens: (0..12).map(|id| Siren { kind: [SirenKind::Wail, SirenKind::Yelp, SirenKind::Armour][id as usize % 3], ..siren(id, Vec3::new(id as f32 - 6.0, 0.0, 5.0)) }).collect(),
            ..Default::default()
        }
    }

    #[test]
    fn the_engine_idles_at_700_and_ends_at_2600() {
        for (engine, rpm) in [(0.0, 700.0), (1.0, 2600.0)] {
            let mut board = Board::default();
            run(&mut board, 2.0, &Heard { engine, ..Default::default() });
            let pitch = of(&board, Part::Own(Loop::EngineIdle)).expect("an engine").pitch;
            assert!((pitch * made::ENGINE_RPM - rpm).abs() < 60.0, "{}", pitch * made::ENGINE_RPM);
        }
    }

    #[test]
    fn asking_more_of_the_engine_brings_up_its_working_sound() {
        let ratio = |throttle| {
            let mut board = Board::default();
            run(&mut board, 1.0, &Heard { throttle, ..driving() });
            of(&board, Part::Own(Loop::EngineLoad)).map_or(0.0, |voice| voice.out) / of(&board, Part::Own(Loop::EngineIdle)).unwrap().out
        };
        assert!(ratio(1.0) > 4.0 * ratio(0.0).max(0.01), "{} {}", ratio(1.0), ratio(0.0));
    }

    #[test]
    fn everything_fades_to_nothing_when_paused_or_left() {
        for left in [false, true] {
            let mut board = Board::default();
            let going = bedlam();
            run(&mut board, 1.0, &going);
            board.step(FRAME, Some(&going), &[(Shot::HeavyCrash, Vec3::Z, 1.0)], EAR, &all().0);
            assert!(board.voices.len() > 12);
            let still = Heard { paused: true, ..going.clone() };
            let mut before = f32::MAX;
            for frame in 0..60 {
                board.step(FRAME, if left { None } else { Some(&still) }, &[], EAR, &all().0);
                let sum: f32 = board.voices.iter().map(|voice| voice.out).sum();
                assert!(sum <= before + 1e-6, "ever quieter");
                assert!(frame < 45 || sum < 0.001, "{sum} after {frame} frames");
                before = sum;
            }
            assert!(board.voices.is_empty(), "{:?}", board.voices);
            // And comes back.
            run(&mut board, 0.5, &going);
            assert!(board.voices.len() > 12);
        }
    }

    #[test]
    fn a_menu_is_heard_while_paused_and_a_crash_is_not() {
        let mut board = Board::default();
        let still = Heard { paused: true, ..Default::default() };
        board.step(FRAME, Some(&still), &[(Shot::Tick, Vec3::ZERO, 1.0), (Shot::HeavyCrash, Vec3::ZERO, 1.0)], EAR, &all().0);
        assert!(board.voices.len() == 1 && board.voices[0].part == Part::Once(Shot::Tick) && board.voices[0].out > 0.05);
    }

    /// A loop begins at nothing and no voice's loudness jumps, however what is heard does.
    #[test]
    fn loudness_never_jumps() {
        let mut board = Board::default();
        let mut last: HashMap<u64, f32> = HashMap::new();
        let mut rng = Rng::new(5);
        for frame in 0..600 {
            let heard = if frame % 20 < 10 { bedlam() } else { Heard { on_road: rng.unit(), throttle: rng.unit(), ..Default::default() } };
            board.step(FRAME, Some(&heard), &[], EAR, &all().0);
            for voice in &board.voices {
                let was = last.insert(voice.number, voice.out);
                let from = was.unwrap_or(0.0);
                assert!((voice.out - from).abs() < 0.25 && (was.is_some() || voice.out == 0.0), "{:?} from {from} to {}", voice.part, voice.out);
            }
        }
    }

    #[test]
    fn the_nearest_four_sirens_and_five_engines_are_heard() {
        let mut board = Board::default();
        let sirens: Vec<Siren> = (0..12).map(|id| siren(id, Vec3::new(0.0, 0.0, 10.0 + 4.0 * ((id * 7) % 12) as f32))).collect();
        let heard = Heard { sirens: sirens.clone(), ..driving() };
        run(&mut board, 1.0, &heard);
        let mut near: Vec<u32> = sirens.iter().map(|siren| siren.id).collect();
        near.sort_by(|a, b| sirens[*a as usize].at.z.total_cmp(&sirens[*b as usize].at.z));
        let ids = |of: fn(&Part) -> Option<u32>| {
            let mut ids: Vec<u32> = board.voices.iter().filter_map(|voice| of(&voice.part)).collect();
            ids.sort_by_key(|id| near.iter().position(|near| near == id));
            ids
        };
        assert_eq!(ids(|part| if let Part::Siren(id, _) = part { Some(*id) } else { None }), near[..4]);
        assert_eq!(ids(|part| if let Part::Car(id) = part { Some(*id) } else { None }), near[..5]);
    }

    /// Two cars side by side don't swap the last place between them every frame.
    #[test]
    fn a_siren_heard_isnt_dropped_for_one_as_near() {
        let mut board = Board::default();
        let mut begun = 0;
        for frame in 0..600 {
            let nudge = if frame % 2 == 0 { 0.3 } else { -0.3 };
            let sirens = (0..5).map(|id| siren(id, Vec3::new(0.0, 0.0, if id < 3 { 10.0 } else if id == 3 { 20.0 + nudge } else { 20.0 - nudge }))).collect();
            let before: Vec<u64> = board.voices.iter().map(|voice| voice.number).collect();
            board.step(FRAME, Some(&Heard { sirens, ..driving() }), &[], EAR, &all().0);
            begun += board.voices.iter().filter(|voice| matches!(voice.part, Part::Siren(..)) && !before.contains(&voice.number)).count();
        }
        assert!(begun <= 5, "{begun}");
    }

    #[test]
    fn however_many_sirens_there_are_the_engine_is_over_them() {
        for (count, engine) in [(1, 0.3), (4, 0.0), (12, 0.8)] {
            let mut board = Board::default();
            let sirens = (0..count).map(|id| siren(id, Vec3::new(2.0, 0.0, 3.0))).collect();
            run(&mut board, 2.0, &Heard { sirens, engine, throttle: engine, ..driving() });
            let loud = |of: fn(&Part) -> bool| {
                board.voices.iter().filter(|voice| of(&voice.part)).map(|voice| (voice.out * all().0.clips[voice.clip].loud).powi(2)).sum::<f32>().sqrt()
            };
            let engine = loud(|part| matches!(part, Part::Own(Loop::EngineIdle | Loop::EngineLoad)));
            let sirens = loud(|part| matches!(part, Part::Siren(..)));
            assert!(sirens < engine && sirens > 0.15 * engine, "{count}: {sirens} against {engine}");
        }
    }

    #[test]
    fn a_siren_is_heard_on_its_side_and_higher_as_it_comes() {
        let mut board = Board::default();
        for frame in 0..60 {
            let at = Vec3::new(100.0 - 30.0 * FRAME * frame as f32, 0.0, 0.0);
            board.step(FRAME, Some(&Heard { sirens: vec![siren(1, at)], ..driving() }), &[], EAR, &all().0);
        }
        let voice = of(&board, Part::Siren(1, SirenKind::Wail)).expect("a siren");
        assert!(voice.pan > 0.5, "{}", voice.pan);
        let (coming, own) = (voice.pitch, voice.pitch / (343.0 / (343.0 - 30.0)));
        assert!(coming > 1.03 && (0.94..1.06).contains(&own), "{coming}");
        // The camera cutting to somewhere else isn't anything flying past.
        let there = Ear { at: Vec3::new(-300.0, 80.0, 0.0), right: Vec3::X };
        for _ in 0..2 {
            board.step(FRAME, Some(&Heard { sirens: vec![siren(1, Vec3::new(70.0, 0.0, 0.0))], ..driving() }), &[], there, &all().0);
            assert!(of(&board, Part::Siren(1, SirenKind::Wail)).is_none_or(|voice| (0.9..1.12).contains(&voice.pitch)));
        }
    }

    #[test]
    fn far_things_are_quieter_and_very_far_ones_not_there() {
        let loud = |far: f32| {
            let mut board = Board::default();
            board.step(FRAME, Some(&driving()), &[(Shot::LightCrash, Vec3::new(0.0, 0.0, far), 1.0)], EAR, &all().0);
            of(&board, Part::Once(Shot::LightCrash)).map_or(0.0, |voice| voice.out)
        };
        assert!(loud(5.0) > 1.5 * loud(60.0) && loud(60.0) > 1.5 * loud(200.0) && loud(200.0) > 0.0 && loud(3000.0) == 0.0);
    }

    #[test]
    fn the_same_crash_isnt_heard_twice_running() {
        let mut board = Board::default();
        let mut heard: Vec<(usize, f32)> = Vec::new();
        for _ in 0..40 {
            board.step(FRAME, Some(&driving()), &[(Shot::HeavyCrash, Vec3::Z, 1.0)], EAR, &all().0);
            let newest = board.voices.iter().filter(|voice| voice.part == Part::Once(Shot::HeavyCrash)).max_by_key(|voice| voice.number).unwrap();
            heard.push((newest.clip, newest.pitch));
            run(&mut board, 2.0, &driving());
        }
        assert!(heard.windows(2).all(|pair| pair[0].0 != pair[1].0 && pair[0].1 != pair[1].1));
        assert!(heard.iter().all(|(_, pitch)| (0.85..1.15).contains(pitch)));
        let kinds: std::collections::HashSet<usize> = heard.iter().map(|(clip, _)| *clip).collect();
        assert_eq!(kinds.len(), Shot::HeavyCrash.variants());
    }

    #[test]
    fn the_horn_sounds_while_it_is_held() {
        let mut board = Board::default();
        run(&mut board, 5.0, &Heard { horn: true, ..driving() });
        assert!(of(&board, Part::Own(Loop::Horn)).expect("held").out > 0.1);
        run(&mut board, 1.0, &driving());
        assert!(of(&board, Part::Own(Loop::Horn)).is_none());
    }

    #[test]
    fn a_dead_engine_runs_down_and_steams() {
        let mut board = Board::default();
        run(&mut board, 1.0, &driving());
        run(&mut board, 4.0, &Heard { engine_dead: true, ..driving() });
        assert!(of(&board, Part::Own(Loop::EngineIdle)).is_none() && of(&board, Part::Own(Loop::EngineLoad)).is_none());
        assert!(of(&board, Part::Own(Loop::Steam)).is_some());
        // Another try: the engine runs and nothing is left of the last.
        run(&mut board, 2.0, &Heard::default());
        let left: Vec<Part> = board.voices.iter().map(|voice| voice.part).collect();
        assert!(left.iter().all(|part| matches!(part, Part::Own(Loop::EngineIdle | Loop::EngineLoad | Loop::Flag | Loop::Wind))), "{left:?}");
    }

    /// Five minutes of a chase: cars coming and going, sirens changing, things hitting one
    /// another several times a second.
    #[test]
    fn voices_do_not_pile_up() {
        let mut board = Board::default();
        let mut rng = Rng::new(9);
        let mut most = 0;
        for frame in 0..5 * 60 * 60 {
            let moment = frame as f32 * FRAME;
            let sirens = (0..10)
                .map(|slot| Siren {
                    id: slot + (frame / 300) as u32 * 10,
                    at: Vec3::new((moment * 0.7 + slot as f32).sin() * 60.0, 0.0, (moment * 0.4 + slot as f32 * 2.3).sin() * 60.0),
                    kind: if (frame / 90 + slot as usize).is_multiple_of(2) { SirenKind::Wail } else { SirenKind::Yelp },
                    engine: rng.unit(),
                })
                .collect();
            let shots: Vec<_> = (0..rng.below(3)).map(|_| (Shot::ALL[rng.below(Shot::ALL.len())], Vec3::X * rng.between(0.0, 90.0), rng.unit())).collect();
            board.step(FRAME, Some(&Heard { sirens, horn: frame % 200 < 40, slip: rng.unit(), ..driving() }), &shots, EAR, &all().0);
            most = most.max(board.voices.len());
        }
        assert!(most < 64, "{most}");
        run(&mut board, 6.0, &driving());
        assert!(board.voices.len() < 9, "{:?}", board.voices);
    }

    /// Ten crashes in one frame, over everything else there is, mixed as the engine mixes
    /// them: nothing is cut off flat.
    #[test]
    fn ten_crashes_at_once_do_not_clip() {
        let (sounds, assets) = all();
        for heard in [bedlam(), driving(), Heard { on_road: 0.0, ..bedlam() }] {
            let mut board = Board::default();
            let mut desk = Desk::default();
            let mut out = Vec::new();
            for frame in 0..240 {
                let many: Vec<_> = if frame % 80 == 60 { (0..10).map(|k| ([Shot::HeavyCrash, Shot::HeavyCrash, Shot::Gun, Shot::Glass][k % 4], Vec3::new(k as f32 - 5.0, 0.0, 1.0), 1.0)).collect() } else { Vec::new() };
                board.step(FRAME, Some(&heard), &many, EAR, sounds);
                desk.mix(&board, sounds, assets, FRAME, &mut out);
            }
            let peak = measure::peak(&out);
            assert!(peak < 1.0 && peak > 0.5, "{peak}");
        }
    }

    #[test]
    fn what_is_no_number_is_heard_as_nothing() {
        let mut board = Board::default();
        let bad = f32::NAN;
        let heard = Heard { throttle: bad, engine: bad, speed: f32::INFINITY, on_road: bad, slip: bad, grind: bad, rotor: bad, sirens: vec![siren(1, Vec3::NAN), siren(2, Vec3::Z)], ..Default::default() };
        for _ in 0..60 {
            board.step(FRAME, Some(&heard), &[(Shot::Gun, Vec3::NAN, 1.0), (Shot::Gun, Vec3::Z, bad)], EAR, &all().0);
            assert!(board.voices.iter().all(|voice| voice.out.is_finite() && voice.pan.is_finite() && voice.pitch.is_finite() && voice.pitch > 0.0));
        }
        run(&mut board, 1.0, &driving());
        assert!(of(&board, Part::Own(Loop::EngineIdle)).unwrap().pitch > 1.0);
    }
}
