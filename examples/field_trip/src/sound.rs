//! Everything heard. No sound is loaded: each is worked out in code when the game starts
//! (`sound/made.rs`, with the tools in `sound/synth.rs`), and the mixing (`sound/board.rs`)
//! goes by two resources the game keeps: [`Heard`], filled every frame with how the bus and
//! the police are, and [`Shots`], into which it puts each thing that happened once.

mod board;
mod made;
pub mod measure;
mod synth;

use std::collections::HashMap;

use mira::audio::VoiceId;
use mira::prelude::*;

use board::{Board, Ear, Part};
pub use made::{Loop, Shot};

/// How everything that sounds on and on is, this frame. The game fills it every frame: when
/// it stops, everything fades to silence, as it does while `paused`.
#[derive(Clone, Debug, Default)]
pub struct Heard {
    /// How far down the pedal is, 0 to 1.
    pub throttle: f32,
    /// How fast the engine turns: 0 idling, 1 as fast as it may.
    pub engine: f32,
    /// Metres a second.
    pub speed: f32,
    /// How much of the bus is on a made road, 0 to 1. The rest is on soil.
    pub on_road: f32,
    /// How much the tyres slide, 0 to 1.
    pub slip: f32,
    /// How many tyres are flat.
    pub flats: u32,
    /// How hard metal drags along the ground, 0 to 1.
    pub grind: f32,
    pub horn: bool,
    /// The nitro is burning.
    pub jet: bool,
    pub engine_dead: bool,
    /// How near the helicopter sounds, 0 to 1.
    pub rotor: f32,
    pub paused: bool,
    pub sirens: Vec<Siren>,
}

/// A police vehicle with its siren on. The nearest few are heard.
#[derive(Clone, Copy, Debug)]
pub struct Siren {
    /// The same for the same vehicle from frame to frame.
    pub id: u32,
    pub at: Vec3,
    pub kind: SirenKind,
    /// How fast its own engine turns, 0 to 1.
    pub engine: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SirenKind {
    Wail,
    Yelp,
    Armour,
}

/// What has happened since the last frame: what, where, and how loud (1 is the most the game
/// should ask of it). Emptied every frame as they are played.
#[derive(Clone, Debug, Default)]
pub struct Shots(pub Vec<(Shot, Vec3, f32)>);

/// A sound the engine has, and what the mixing needs to know of it.
#[derive(Clone, Debug)]
pub struct Clip {
    pub sound: Handle<Sound>,
    pub seconds: f32,
    /// The most in it, and how loud it is to an ear.
    pub peak: f32,
    pub loud: f32,
    /// The most in each hundredth of a second.
    envelope: Vec<f32>,
}

/// How many copies there are of what several vehicles sound at once, each beginning at
/// another place, so that two cars' sirens don't sweep as one.
const TURNS: usize = 3;

/// Every sound of the game.
#[derive(Clone, Debug)]
pub struct Sounds {
    clips: Vec<Clip>,
}

impl Sounds {
    /// Makes them all: about half a second's work for four cores.
    pub fn make(assets: &mut Assets<Sound>) -> Self {
        let made = made::make_all();
        let mut clips: Vec<Clip> = Vec::with_capacity(made.len() * 2);
        let mut turned = Vec::new();
        for (at, one) in made.into_iter().enumerate() {
            let clip = Clip {
                sound: assets.add(Sound::new(synth::RATE, 1, one.samples.clone())),
                seconds: one.samples.len() as f32 / synth::RATE as f32,
                peak: measure::peak(&one.samples),
                loud: measure::loudness(&one.samples),
                envelope: measure::envelope(&one.samples),
            };
            if Loop::ALL.get(at).is_some_and(|which| which.shared()) {
                for turn in 1..TURNS {
                    let mut samples = one.samples.clone();
                    let by = samples.len() * turn / TURNS;
                    samples.rotate_left(by);
                    turned.push(Clip { sound: assets.add(Sound::new(synth::RATE, 1, samples)), ..clip.clone() });
                }
            }
            clips.push(clip);
        }
        clips.extend(turned);
        Self { clips }
    }

    /// The sound of something that goes on.
    pub fn round(&self, which: Loop) -> &Clip {
        &self.clips[Self::place(which, 0)]
    }

    /// One of a shot's variants.
    #[cfg(test)]
    pub fn once(&self, which: Shot, variant: usize) -> &Clip {
        &self.clips[Self::shot_place(which, variant)]
    }

    /// Where a loop's copy lies among the clips.
    fn place(which: Loop, turn: usize) -> usize {
        let turn = turn % TURNS;
        if turn == 0 || !which.shared() {
            return which as usize;
        }
        let before = Loop::ALL[..which as usize].iter().filter(|which| which.shared()).count();
        let singles = Loop::ALL.len() + Shot::ALL.iter().map(|shot| shot.variants()).sum::<usize>();
        singles + before * (TURNS - 1) + turn - 1
    }

    fn shot_place(which: Shot, variant: usize) -> usize {
        Loop::ALL.len() + Shot::ALL[..which as usize].iter().map(|shot| shot.variants()).sum::<usize>() + variant % which.variants()
    }
}

/// Makes every sound as the game starts, and from then on plays what [`Heard`] and
/// [`Shots`] say. Needs the engine's own sound (which `DefaultPlugins` has).
pub fn plugin(app: &mut App) {
    app.init_resource::<Heard>().init_resource::<Shots>().init_resource::<Board>().add_systems(Stage::Startup, make).add_systems(Stage::Last, play);
}

fn make(mut commands: Commands, mut assets: ResMut<Assets<Sound>>) {
    commands.insert_resource(Sounds::make(&mut assets));
}

/// How long the game may go without saying how things are before they are taken to be over:
/// longer than a slow frame, so that a game that fills [`Heard`] at a fixed rate isn't cut up.
const LEFT_AFTER: f32 = 0.2;

/// What [`play`] keeps from frame to frame.
#[derive(Default)]
struct Kept {
    /// What the engine is playing, by the board's number for it.
    voices: HashMap<u64, VoiceId>,
    /// How long since the game said how things are; nothing until it first has.
    since: Option<f32>,
    begun: bool,
}

/// A frame of the board, and the engine's voices made to follow it.
#[allow(clippy::too_many_arguments)]
fn play(
    time: Res<Time>,
    heard: Res<Heard>,
    mut shots: ResMut<Shots>,
    mut board: ResMut<Board>,
    mut audio: ResMut<Audio>,
    sounds: Res<Sounds>,
    assets: Res<Assets<Sound>>,
    listeners: Query<&GlobalTransform, With<AudioListener>>,
    cameras: Query<(&Camera, &GlobalTransform)>,
    mut kept: Local<Kept>,
) {
    // Time held still (as a pause may do) is no reason for a sound not to fade.
    let dt = if time.delta_secs() > 0.0 { time.delta_secs() } else { 1.0 / 60.0 };
    // As made with the app it says nothing yet.
    if heard.is_changed() && kept.begun {
        kept.since = Some(0.0);
    } else if let Some(since) = &mut kept.since {
        *since += dt;
    }
    kept.begun = true;
    let saying = kept.since.is_some_and(|since| since < LEFT_AFTER);

    let listener = listeners.iter().next().or_else(|| cameras.iter().find(|(camera, _)| camera.active).map(|(_, at)| at));
    let ear = listener.map_or(Ear { at: Vec3::ZERO, right: Vec3::X }, |at| Ear { at: at.translation(), right: at.0.transform_vector3(Vec3::X).normalize_or(Vec3::X) });
    let happened = std::mem::take(&mut shots.0);
    board.step(dt, saying.then_some(&*heard), &happened, ear, &sounds);

    kept.voices.retain(|number, voice| {
        let on = board.voices.iter().any(|on| on.number == *number);
        if !on {
            audio.stop(*voice);
        }
        on
    });
    for voice in &board.voices {
        match kept.voices.get(&voice.number) {
            Some(id) => {
                audio.set_volume(*id, voice.out, voice.pan);
                audio.set_pitch(*id, voice.pitch);
            }
            None => {
                let Some(sound) = assets.get(sounds.clips[voice.clip].sound) else { continue };
                let how = Playback { volume: voice.out, pitch: voice.pitch, looping: !matches!(voice.part, Part::Once(_)), pan: voice.pan };
                kept.voices.insert(voice.number, audio.play_with(sound, how));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mira::audio::SilentAudioPlugin;
    use mira::time::TimePlugin;
    use mira::transform::TransformPlugin;

    /// The game's sound with nobody hearing it: no window and no output.
    fn quiet_app() -> App {
        let mut app = App::new();
        app.add_plugins(TimePlugin).add_plugins(TransformPlugin).add_plugins(SilentAudioPlugin).add_plugins(plugin);
        app.world.resource_mut::<Time>().set_fixed_step(Some(std::time::Duration::from_secs_f32(1.0 / 60.0)));
        app
    }

    fn drive(app: &mut App, frames: usize, heard: &Heard) {
        for _ in 0..frames {
            *app.world.resource_mut::<Heard>() = heard.clone();
            app.update();
        }
    }

    fn playing(app: &App) -> usize {
        app.world.resource::<Audio>().playing()
    }

    fn chase() -> Heard {
        let sirens = (0..3).map(|id| Siren { id, at: Vec3::new(5.0, 0.0, id as f32), kind: SirenKind::Yelp, engine: 0.5 }).collect();
        Heard { throttle: 1.0, engine: 0.7, speed: 18.0, on_road: 1.0, horn: true, sirens, ..Default::default() }
    }

    #[test]
    fn the_engine_plays_what_the_board_says_and_no_more() {
        let mut app = quiet_app();
        drive(&mut app, 60, &chase());
        assert_eq!(playing(&app), app.world.resource::<Board>().voices.len());
        // The two of the engine, the road, wind, flag and horn, and two for each car.
        assert_eq!(playing(&app), 12);
        app.world.resource_mut::<Shots>().0.push((Shot::HeavyCrash, Vec3::Z, 1.0));
        drive(&mut app, 1, &chase());
        assert_eq!(playing(&app), 13);
        assert!(app.world.resource::<Shots>().0.is_empty(), "played once");
        drive(&mut app, 180, &chase());
        assert_eq!(playing(&app), 12);
    }

    #[test]
    fn nothing_is_left_playing_when_the_game_is_paused_or_says_nothing() {
        let mut app = quiet_app();
        drive(&mut app, 60, &chase());
        drive(&mut app, 90, &Heard { paused: true, ..chase() });
        assert_eq!(playing(&app), 0);
        // On again; and then the game stops saying how things are.
        drive(&mut app, 60, &chase());
        assert_eq!(playing(&app), 12);
        for _ in 0..120 {
            app.update();
        }
        assert_eq!(playing(&app), 0);
    }

    #[test]
    fn nothing_plays_before_the_game_begins() {
        let mut app = quiet_app();
        for _ in 0..30 {
            app.update();
            assert_eq!(playing(&app), 0);
        }
    }

    /// What is on the hearer's right is heard there: the listener's right, not the world's.
    #[test]
    fn the_listener_hears() {
        let mut app = quiet_app();
        app.world.spawn((Transform::from_xyz(0.0, 0.0, 10.0).looking_at(Vec3::new(10.0, 0.0, 10.0), Vec3::Y), AudioListener));
        let siren = Siren { id: 1, at: Vec3::new(0.0, 0.0, 40.0), kind: SirenKind::Wail, engine: 0.5 };
        drive(&mut app, 30, &Heard { sirens: vec![siren], ..chase() });
        let board = app.world.resource::<Board>();
        let voice = board.voices.iter().find(|voice| matches!(voice.part, Part::Siren(..))).unwrap();
        assert!(voice.pan > 0.5, "looking along +X, +Z is on the right: {}", voice.pan);
    }

    /// Making them, and measuring them for the board, keeps the game waiting no longer than
    /// it may: 1.5 s by itself. The rest is for a machine busy with other work.
    #[test]
    fn the_sounds_are_made_quickly() {
        let began = std::time::Instant::now();
        let sounds = Sounds::make(&mut Assets::default());
        let took = began.elapsed().as_secs_f32();
        println!("{} sounds in {took:.2} s", sounds.clips.len());
        // Unoptimized, as the whole suite is run, it says nothing of what a player waits for.
        assert!(cfg!(debug_assertions) || took < 6.0, "{took}");
        // Each is where it is looked for.
        let end = Sounds::place(Loop::Armour, TURNS - 1);
        assert_eq!(sounds.clips.len(), end + 1);
        assert!(sounds.once(Shot::Tick, 0).seconds < 0.1 && sounds.once(Shot::HeavyCrash, 0).seconds > 1.0);
        assert_eq!(sounds.round(Loop::Wail).seconds, sounds.clips[Sounds::place(Loop::Wail, 2)].seconds);
    }
}
