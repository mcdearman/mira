//! Sound.
//!
//! A [`Sound`] is read from a file, or made, and kept in `Assets<Sound>`. It is played by
//! giving an entity an [`AudioSource`], which plays for as long as the entity has it and is
//! heard from where the entity is; or at once, through [`Audio`], for a sound that belongs
//! to nothing: a click in a menu, a shot. Music, which is long, is read from its file as it
//! plays ([`Audio::play_music`]).
//!
//! What is heard is heard by the [`AudioListener`], or by the camera where there is none: a
//! source with a `range` is quieter the further off it is, silent at its range, and louder
//! in the ear it is on the side of.
//!
//! Everything playing is mixed in one place (`mixer`), which the machine's sound output asks
//! for a few milliseconds at a time. Where there is no output, or `MIRA_AUDIO=0`, the mixer
//! is run from the frame instead, to no one: sounds still begin, last and end as they would.

mod device;
mod bus;
mod mixer;
mod sound;

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard};

use glam::Vec3;

pub use bus::{AudioBus, AudioBuses, AudioEffect, LONGEST_DELAY, MASTER, MOST_BUSES, MOST_ECHO, MOST_EFFECTS};
pub use mixer::VoiceId;
pub use sound::Sound;

/// The sounds that were asked for by name (a file's, or a tone's pitch and length), so that
/// asking again gives the same one: a plugin loaded anew gets the sounds it had.
#[derive(Default)]
pub(crate) struct SoundNames(pub(crate) std::collections::HashMap<String, Handle<Sound>>);

use crate::{
    app::{App, Plugin, Stage},
    assets::{Assets, Handle},
    ecs::{Component, Entity, IntoSystems, Local, Query, Res, ResMut, With, World},
    render::Camera,
    time::Time,
    transform::GlobalTransform,
};
use mixer::{Mixer, Source};

/// How a sound is played.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Playback {
    /// How loud: 1 as it was recorded.
    pub volume: f32,
    /// How fast, and so how high: 1 as it was recorded, 2 twice as fast and an octave up.
    pub pitch: f32,
    /// Whether it begins again when it ends, until it is stopped.
    pub looping: bool,
    /// Where between the ears: -1 the left, 0 both alike, 1 the right.
    pub pan: f32,
}

impl Default for Playback {
    fn default() -> Self {
        Self { volume: 1.0, pitch: 1.0, looping: false, pan: 0.0 }
    }
}

/// How loud a sound is in each ear, from how loud it is and where between them: as much
/// sound in all wherever it is.
fn ears(volume: f32, pan: f32) -> [f32; 2] {
    let across = (pan.clamp(-1.0, 1.0) + 1.0) * std::f32::consts::FRAC_PI_4;
    // Both ears alike is each at 0.707 of the whole: brought back up so that a sound not
    // placed anywhere is as loud as it was recorded.
    [volume * across.cos() * std::f32::consts::SQRT_2, volume * across.sin() * std::f32::consts::SQRT_2]
}

/// Music being read from its file as it plays.
struct Music {
    voice: VoiceId,
    reader: lewton::inside_ogg::OggStreamReader<std::io::BufReader<std::fs::File>>,
    looping: bool,
    done: bool,
}

/// Plays sounds and says how loud everything is.
pub struct Audio {
    mixer: Arc<Mutex<Mixer>>,
    /// Whether the machine's sound output is playing the mixer. Where it is not, the frame
    /// runs it.
    heard: bool,
    music: Vec<Music>,
    /// Where what the mixer makes goes when no output is asking for it.
    scratch: Vec<f32>,
}

impl Default for Audio {
    fn default() -> Self {
        Self { mixer: Arc::new(Mutex::new(Mixer::new(48_000))), heard: false, music: Vec::new(), scratch: Vec::new() }
    }
}

impl Audio {
    fn mixer(&self) -> MutexGuard<'_, Mixer> {
        self.mixer.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Whether anyone can hear: the machine has a sound output and it is open.
    pub fn is_heard(&self) -> bool {
        self.heard
    }

    /// Plays a sound once, as it was recorded.
    pub fn play(&self, sound: &Sound) -> VoiceId {
        self.play_with(sound, Playback::default())
    }

    pub fn play_with(&self, sound: &Sound, how: Playback) -> VoiceId {
        self.play_on_bus(sound, how, MASTER)
    }

    /// Plays a sound into the bus called `bus` ([`AudioBuses`]): `master` if there is none
    /// of that name.
    pub fn play_on_bus(&self, sound: &Sound, how: Playback, bus: &str) -> VoiceId {
        let source = Source::Memory { samples: sound.samples.clone(), channels: sound.channels as usize, rate: sound.rate };
        let mut mixer = self.mixer();
        let bus = mixer.bus(bus);
        mixer.play_on(source, ears(how.volume, how.pan), how.pitch, how.looping, bus)
    }

    /// Moves a sound that is playing to the bus called `bus`.
    pub fn set_bus(&self, voice: VoiceId, bus: &str) {
        let mut mixer = self.mixer();
        let bus = mixer.bus(bus);
        mixer.set_bus(voice, bus);
    }

    /// Plays music from an Ogg Vorbis file, reading it as it goes. It may be changed and
    /// stopped as any sound may.
    pub fn play_music(&mut self, path: impl AsRef<std::path::Path>, how: Playback) -> anyhow::Result<VoiceId> {
        use anyhow::Context;
        let path = path.as_ref();
        let file = std::fs::File::open(path).with_context(|| format!("opening {}", path.display()))?;
        let reader = lewton::inside_ogg::OggStreamReader::new(std::io::BufReader::new(file)).with_context(|| format!("{} is not Ogg Vorbis", path.display()))?;
        let source = Source::Stream {
            queue: VecDeque::new(),
            channels: reader.ident_hdr.audio_channels as usize,
            rate: reader.ident_hdr.audio_sample_rate,
            ended: false,
        };
        let voice = self.mixer().play(source, ears(how.volume, how.pan), how.pitch, false);
        self.music.push(Music { voice, reader, looping: how.looping, done: false });
        self.feed();
        Ok(voice)
    }

    /// Stops a sound. One that has ended already is not there to stop.
    pub fn stop(&mut self, voice: VoiceId) {
        self.mixer().stop(voice);
        self.music.retain(|music| music.voice != voice);
    }

    pub fn is_playing(&self, voice: VoiceId) -> bool {
        self.mixer().is_playing(voice)
    }

    /// How many sounds are playing.
    pub fn playing(&self) -> usize {
        self.mixer().playing()
    }

    pub fn set_volume(&self, voice: VoiceId, volume: f32, pan: f32) {
        self.mixer().set_gain(voice, ears(volume, pan));
    }

    pub fn set_pitch(&self, voice: VoiceId, pitch: f32) {
        self.mixer().set_pitch(voice, pitch);
    }

    pub fn set_paused(&self, voice: VoiceId, paused: bool) {
        self.mixer().set_paused(voice, paused);
    }

    /// How loud everything is: 1 as it is, 0 silent.
    pub fn set_master_volume(&self, volume: f32) {
        self.mixer().volume = volume.max(0.0);
    }

    pub fn master_volume(&self) -> f32 {
        self.mixer().volume
    }

    /// Holds every sound where it is, silent, or lets them go on: what is done while an app
    /// is put away on a phone, and brought back. The engine does this itself then.
    pub fn set_held(&self, held: bool) {
        self.mixer().held = held;
    }

    pub fn is_held(&self) -> bool {
        self.mixer().held
    }

    /// Reads more of each piece of music, so that a second of it is always ready to play.
    fn feed(&mut self) {
        let mixer = self.mixer.clone();
        let mut mixer = mixer.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        self.music.retain_mut(|music| {
            let rate = music.reader.ident_hdr.audio_sample_rate as usize;
            // Rounds gone again from the beginning without a sample heard: a piece with no
            // sound in it would otherwise be gone round for ever.
            let mut silent_rounds = 0;
            while !music.done && mixer.queued(music.voice).is_some_and(|queued| queued < rate) {
                match music.reader.read_dec_packet_itl() {
                    Ok(Some(packet)) => {
                        if !packet.is_empty() {
                            silent_rounds = 0;
                        }
                        let samples: Vec<f32> = packet.into_iter().map(|sample| sample as f32 / 32_768.0).collect();
                        mixer.feed(music.voice, &samples, false);
                    }
                    // The end: round again from the beginning, or no more.
                    Ok(None) if music.looping && silent_rounds < 2 && music.reader.seek_absgp_pg(0).is_ok() => {
                        silent_rounds += 1;
                    }
                    Ok(None) => music.done = true,
                    Err(err) => {
                        log::error!("music stopped: {err}");
                        music.done = true;
                    }
                }
            }
            if music.done {
                mixer.feed(music.voice, &[], true);
            }
            mixer.is_playing(music.voice)
        });
    }

    /// Runs the mixer for a frame where no output is asking it to, so that sounds last as
    /// long as they would.
    fn run_unheard(&mut self, seconds: f32) {
        if self.heard {
            return;
        }
        let frames = (seconds.clamp(0.0, 0.25) * self.mixer().rate as f32) as usize;
        self.scratch.resize(frames * 2, 0.0);
        let mixer = self.mixer.clone();
        mixer.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).mix(&mut self.scratch, 2);
    }
}

/// Plays a sound for as long as its entity has it, heard from where the entity is.
///
/// Saved in scenes by its sound's name, with whether it has played to its end (so that one
/// played already isn't heard again when a game is loaded or stepped back). Set again (by an
/// agent, the inspector or a script) with the same sound, looping as it was, it goes on
/// playing as it now says; otherwise the old one stops and the new one begins.
#[derive(Clone, Debug)]
pub struct AudioSource {
    pub sound: Handle<Sound>,
    pub volume: f32,
    pub pitch: f32,
    pub looping: bool,
    /// How far off it can be heard, in metres: quieter with distance, silent there, and
    /// louder in the ear on its side. Nought is a sound heard the same wherever the listener
    /// is, as music is.
    pub range: f32,
    /// The bus it plays into ([`AudioBuses`]): empty, or one that isn't there, for `master`.
    pub bus: String,
    voice: Option<VoiceId>,
    begun: bool,
}

/// An [`AudioSource`] as it is saved.
#[derive(crate::reflect::Reflect)]
#[reflect(name = "mira.AudioSource")]
struct SavedSource {
    sound: Handle<Sound>,
    volume: f32,
    pitch: f32,
    looping: bool,
    range: f32,
    /// Played to its end.
    #[reflect(default)]
    finished: bool,
    #[reflect(default)]
    bus: String,
}

impl crate::reflect::Reflect for AudioSource {
    fn type_name() -> &'static str {
        SavedSource::type_name()
    }

    fn to_value(&self) -> crate::reflect::Value {
        let AudioSource { sound, volume, pitch, looping, range, .. } = *self;
        SavedSource { sound, volume, pitch, looping, range, finished: self.is_finished(), bus: self.bus.clone() }.to_value()
    }

    fn from_value(value: &crate::reflect::Value) -> Result<Self, crate::reflect::ReflectError> {
        let SavedSource { sound, volume, pitch, looping, range, finished, bus } = SavedSource::from_value(value)?;
        // One that has played to its end has begun, and has nothing playing.
        Ok(Self { sound, volume, pitch, looping, range, bus, voice: None, begun: finished && !looping })
    }

    fn schema() -> crate::reflect::Schema {
        SavedSource::schema()
    }
}

impl Component for AudioSource {}

impl AudioSource {
    /// The sound, once, heard the same everywhere.
    pub fn new(sound: Handle<Sound>) -> Self {
        Self { sound, volume: 1.0, pitch: 1.0, looping: false, range: 0.0, bus: String::new(), voice: None, begun: false }
    }

    /// Played into the bus called `bus`.
    pub fn on_bus(mut self, bus: impl Into<String>) -> Self {
        self.bus = bus.into();
        self
    }

    /// Heard from where the entity is, as far off as `range` metres.
    pub fn heard_within(mut self, range: f32) -> Self {
        self.range = range;
        self
    }

    pub fn looping(mut self) -> Self {
        self.looping = true;
        self
    }

    pub fn with_volume(mut self, volume: f32) -> Self {
        self.volume = volume;
        self
    }

    /// Whether it has played to its end. A looping sound never has.
    pub fn is_finished(&self) -> bool {
        self.begun && self.voice.is_none()
    }
}

/// Where sound is heard from, and which way the hearer faces. Where no entity has one, the
/// active camera hears.
#[derive(Clone, Copy, Debug, Default)]
pub struct AudioListener;

impl crate::reflect::Reflect for AudioListener {
    fn type_name() -> &'static str {
        "mira.AudioListener"
    }

    fn to_value(&self) -> crate::reflect::Value {
        crate::reflect::Value::Map(Vec::new())
    }

    fn from_value(_: &crate::reflect::Value) -> Result<Self, crate::reflect::ReflectError> {
        Ok(Self)
    }

    fn schema() -> crate::reflect::Schema {
        crate::reflect::Schema::Struct { name: "mira.AudioListener", fields: Box::new(crate::reflect::Schema::Fields(Vec::new())) }
    }
}

impl Component for AudioListener {}

/// How loud a source at `at` is in each ear of a listener at `from` who has `right` on the
/// right hand.
fn heard_from(source: &AudioSource, at: Vec3, from: Vec3, right: Vec3) -> [f32; 2] {
    if source.range <= 0.0 {
        return ears(source.volume, 0.0);
    }
    let to = at - from;
    let away = to.length();
    // Quieter with distance, and brought to nothing at its range.
    let near = (1.0 - away / source.range).clamp(0.0, 1.0);
    // Right beside the listener it is in both ears; further off, in the one on its side.
    let side = if away > 1e-4 { (to / away).dot(right) * (away / 0.5).min(1.0) } else { 0.0 };
    ears(source.volume * near * near, side * 0.8)
}

/// What a source last had playing: its voice, the sound, and whether it looped.
type Heard = (VoiceId, Handle<Sound>, bool);

/// Begins the sources that have not begun, places every one that is heard from somewhere,
/// and notes those that have ended.
fn play_sources(
    audio: Res<Audio>,
    sounds: Res<Assets<Sound>>,
    listeners: Query<&GlobalTransform, With<AudioListener>>,
    cameras: Query<(&Camera, &GlobalTransform)>,
    mut sources: Query<(Entity, &mut AudioSource, Option<&GlobalTransform>)>,
    mut playing: Local<std::collections::HashMap<Entity, Heard>>,
) {
    let listener = listeners.iter().next().or_else(|| cameras.iter().find(|(camera, _)| camera.active).map(|(_, at)| at));
    let (from, right) = listener.map_or((Vec3::ZERO, Vec3::X), |at| (at.translation(), at.0.transform_vector3(Vec3::X).normalize_or(Vec3::X)));
    let mut mixer = audio.mixer();
    let mut seen = std::collections::HashMap::with_capacity(playing.len());
    for (entity, mut source, at) in &mut sources {
        // A source put in another's place (set again from outside, which a removal doesn't
        // tell of): the same sound goes on as the new one says, another sound stops.
        if let Some((voice, sound, looping)) = playing.remove(&entity).filter(|(voice, ..)| source.voice != Some(*voice)) {
            // A voice can't be made to loop, or not, once it plays: one that should now is
            // begun again.
            match source.voice.is_none() && !source.begun && sound == source.sound && looping == source.looping && mixer.is_playing(voice) {
                true => {
                    source.voice = Some(voice);
                    source.begun = true;
                }
                false => mixer.stop(voice),
            }
        }
        let gain = heard_from(&source, at.map_or(from, |at| at.translation()), from, right);
        match source.voice {
            None if !source.begun => {
                // Not begun until its sound is there to play.
                if let Some(sound) = sounds.get(source.sound) {
                    let memory = Source::Memory { samples: sound.samples.clone(), channels: sound.channels as usize, rate: sound.rate };
                    let bus = mixer.bus(&source.bus);
                    source.voice = Some(mixer.play_on(memory, gain, source.pitch, source.looping, bus));
                    source.begun = true;
                }
            }
            None => {}
            Some(voice) if mixer.is_playing(voice) => {
                mixer.set_gain(voice, gain);
                mixer.set_pitch(voice, source.pitch);
                let bus = mixer.bus(&source.bus);
                mixer.set_bus(voice, bus);
            }
            Some(_) => source.voice = None,
        }
        if let Some(voice) = source.voice {
            seen.insert(entity, (voice, source.sound, source.looping));
        }
    }
    // Those whose sources have gone: stopped as they went, unless the source was put in
    // another's place before it went, which left it no voice to stop.
    for (voice, ..) in playing.values() {
        mixer.stop(*voice);
    }
    *playing = seen;
}

/// Sets the mixer's buses as [`AudioBuses`] says, when that has changed: as they are taken
/// (within reason), so that a value that is no number, which is never equal to itself, isn't
/// a change every frame.
fn keep_buses(buses: Res<AudioBuses>, audio: Res<Audio>, mut set: Local<Option<AudioBuses>>) {
    if set.is_some() && !buses.is_changed() {
        return;
    }
    let taken = buses.within_reason();
    if set.as_ref() != Some(&taken) {
        audio.mixer().set_buses(&taken);
        *set = Some(taken);
    }
}

/// Reads on in the music, and runs the mixer where no output does.
fn keep_playing(time: Res<Time>, mut audio: ResMut<Audio>) {
    audio.feed();
    audio.run_unheard(time.delta_secs());
}

/// A source's sound stops when the source is taken from its entity, or the entity goes.
fn stop_source(world: &mut World, entity: Entity) {
    let voice = world.get::<AudioSource>(entity).and_then(|source| source.voice);
    if let (Some(voice), Some(audio)) = (voice, world.get_resource_mut::<Audio>()) {
        audio.stop(voice);
    }
}

pub struct AudioPlugin;

/// Sound with no output opened, whatever the machine has: everything plays as it would and
/// is heard by no one. For tests and tools.
pub struct SilentAudioPlugin;

impl Plugin for SilentAudioPlugin {
    fn build(&self, app: &mut App) {
        set_up(app, false);
    }
}

impl Plugin for AudioPlugin {
    fn build(&self, app: &mut App) {
        // `MIRA_AUDIO=0` is for tests and machines that should stay quiet.
        set_up(app, std::env::var("MIRA_AUDIO").as_deref() != Ok("0"));
    }
}

fn set_up(app: &mut App, heard: bool) {
    {
        let mut audio = Audio::default();
        if heard {
            match device::open(audio.mixer.clone()) {
                Ok(rate) => {
                    audio.heard = true;
                    log::info!("sound is playing at {rate} Hz");
                }
                Err(why) => log::warn!("no sound: {why}"),
            }
        }
        app.world.insert_resource(audio);
        app.init_resource::<Assets<Sound>>()
            .init_resource::<SoundNames>()
            .init_resource::<AudioBuses>()
            .register_resource_type::<AudioBuses>()
            .add_systems(Stage::Last, (keep_buses, play_sources, keep_playing).chain());
        app.world.on_remove::<AudioSource>(stop_source);
        app.register_type::<AudioSource>().register_type::<AudioListener>();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn quiet_app() -> App {
        let mut app = App::new();
        app.add_plugins(crate::time::TimePlugin).add_plugins(crate::transform::TransformPlugin);
        app.world.insert_resource(Audio::default());
        app.init_resource::<Assets<Sound>>()
            .init_resource::<SoundNames>()
            .init_resource::<AudioBuses>()
            .register_resource_type::<AudioBuses>()
            .add_systems(Stage::Last, (keep_buses, play_sources, keep_playing).chain());
        app.world.on_remove::<AudioSource>(stop_source);
        app.world.resource_mut::<Time>().set_fixed_step(Some(std::time::Duration::from_millis(20)));
        app
    }

    /// The game's buses are as `AudioBuses` says, set again when it changes; a source plays
    /// into its bus, moves when its bus is changed, and is saved with it.
    #[test]
    fn sources_play_into_the_buses_the_game_sets() {
        use crate::reflect::Reflect;
        let mut app = quiet_app();
        let hum = app.world.resource_mut::<Assets<Sound>>().add(Sound::tone(220.0, 60.0));
        app.world.resource_mut::<AudioBuses>().buses = vec![AudioBus::new("music").with_volume(0.5), AudioBus::new("steps").with_effect(AudioEffect::LowPass { cutoff: 500.0 })];
        let entity = app.world.spawn(AudioSource::new(hum).looping().on_bus("music"));
        app.update();
        let bus_of = |app: &App| {
            let audio = app.world.resource::<Audio>();
            let voice = app.world.get::<AudioSource>(entity).and_then(|source| source.voice).expect("playing");
            let mixer = audio.mixer();
            (mixer.voice_bus(voice), mixer.bus("music"), mixer.bus("steps"))
        };
        let (on, music, steps) = bus_of(&app);
        assert!(music != 0 && steps != 0 && on == Some(music));
        app.world.get_mut::<AudioSource>(entity).unwrap().bus = "steps".into();
        app.update();
        let (on, _, steps) = bus_of(&app);
        assert_eq!(on, Some(steps));
        // Buses set again: `steps` gone, the source plays on into master.
        app.world.resource_mut::<AudioBuses>().buses.pop();
        app.update();
        assert_eq!(bus_of(&app).0, Some(0));
        // Saved with its bus, and an old save without one is on master.
        let saved = app.world.get::<AudioSource>(entity).unwrap().to_value();
        assert_eq!(saved.field("bus"), Some(&crate::reflect::Value::Text("steps".into())));
        let mut old = saved.clone();
        if let crate::reflect::Value::Map(fields) = &mut old {
            fields.retain(|(name, _)| name != "bus");
        }
        assert_eq!(AudioSource::from_value(&old).unwrap().bus, "");
        // The buses themselves are saved and read by name.
        let buses = app.world.resource::<AudioBuses>().to_value();
        assert_eq!(AudioBuses::from_value(&buses).unwrap(), *app.world.resource::<AudioBuses>());
    }

    /// Buses set with a value that is no number are made once, not again every frame (no
    /// number is never equal to itself).
    #[test]
    fn buses_with_no_number_in_them_are_made_once() {
        let mut app = quiet_app();
        app.update();
        let before = app.world.resource::<Audio>().mixer().made;
        app.world.resource_mut::<AudioBuses>().buses = vec![AudioBus { volume: f32::NAN, ..AudioBus::new("odd") }.with_effect(AudioEffect::Echo { delay: f32::NAN, feedback: 0.1, mix: 0.5 })];
        for _ in 0..5 {
            app.update();
        }
        assert_eq!(app.world.resource::<Audio>().mixer().made, before + 1);
        // Set again to something else: made again.
        app.world.resource_mut::<AudioBuses>().buses[0].volume = 0.5;
        app.update();
        assert_eq!(app.world.resource::<Audio>().mixer().made, before + 2);
    }

    #[test]
    fn a_sound_is_as_loud_in_all_wherever_it_is_between_the_ears() {
        let middle = ears(1.0, 0.0);
        assert!((middle[0] - 1.0).abs() < 1e-6 && (middle[1] - 1.0).abs() < 1e-6);
        let (left, right) = (ears(1.0, -1.0), ears(1.0, 1.0));
        assert!(left[1].abs() < 1e-6 && right[0].abs() < 1e-6 && left[0] > 1.0);
        for pan in [-1.0, -0.4, 0.0, 0.7, 1.0] {
            let [l, r] = ears(0.5, pan);
            assert!((l * l + r * r - 0.5).abs() < 1e-5, "at {pan}");
        }
    }

    #[test]
    fn a_source_is_quieter_further_off_and_louder_on_its_side() {
        let source = AudioSource::new(Handle::from_id(0)).heard_within(20.0);
        let at = |x: f32, z: f32| heard_from(&source, Vec3::new(x, 0.0, z), Vec3::ZERO, Vec3::X);
        let (near, far, gone) = (at(0.0, -2.0), at(0.0, -10.0), at(0.0, -25.0));
        assert!(near[0] > far[0] && far[0] > 0.0 && gone == [0.0, 0.0]);
        assert!((near[0] - near[1]).abs() < 1e-6, "ahead is in both ears alike");
        let (right, left) = (at(5.0, 0.0), at(-5.0, 0.0));
        assert!(right[1] > right[0] * 2.0 && left[0] > left[1] * 2.0);
        // One with no range is heard the same wherever it is.
        let everywhere = AudioSource::new(Handle::from_id(0)).with_volume(0.5);
        assert_eq!(heard_from(&everywhere, Vec3::new(900.0, 0.0, 0.0), Vec3::ZERO, Vec3::X), ears(0.5, 0.0));
    }

    #[test]
    fn a_source_plays_once_its_sound_is_there_ends_and_stops_with_its_entity() {
        let mut app = quiet_app();
        let (short, long) = {
            let sounds = app.world.resource_mut::<Assets<Sound>>();
            (sounds.add(Sound::tone(440.0, 0.1)), sounds.add(Sound::tone(220.0, 60.0)))
        };
        let once = app.world.spawn(AudioSource::new(short));
        let humming = app.world.spawn((crate::transform::Transform::from_xyz(3.0, 0.0, 0.0), AudioSource::new(long).looping().heard_within(30.0)));
        app.update();
        assert_eq!(app.world.resource::<Audio>().playing(), 2);
        assert!(!app.world.get::<AudioSource>(once).unwrap().is_finished());
        // No output is open here, so the frame runs the mixer: a tenth of a second on, the
        // short one is over, and says so.
        for _ in 0..8 {
            app.update();
        }
        assert_eq!(app.world.resource::<Audio>().playing(), 1);
        assert!(app.world.get::<AudioSource>(once).unwrap().is_finished());
        assert!(!app.world.get::<AudioSource>(humming).unwrap().is_finished());
        // Its entity gone, the other stops.
        app.world.despawn(humming);
        assert_eq!(app.world.resource::<Audio>().playing(), 0);
    }

    /// A source set again from outside (as an agent or the inspector does, by its name) with
    /// the same sound goes on playing as it now says, not twice over; with another sound, the
    /// old one stops and the new one plays.
    #[test]
    fn a_source_set_again_goes_on_or_stops_and_is_never_heard_twice() {
        use crate::reflect::Reflect;
        let mut app = quiet_app();
        app.register_type::<AudioSource>();
        let (hum, bell) = {
            let sounds = app.world.resource_mut::<Assets<Sound>>();
            (sounds.add(Sound::tone(220.0, 60.0)), sounds.add(Sound::tone(880.0, 60.0)))
        };
        let source = app.world.spawn(AudioSource::new(hum).looping());
        app.update();
        let voice = app.world.get::<AudioSource>(source).unwrap().voice;
        assert!(voice.is_some());
        // Set again by name, louder: the same voice goes on.
        let mut value = app.world.get::<AudioSource>(source).unwrap().to_value();
        if let crate::reflect::Value::Map(fields) = &mut value {
            fields.retain(|(key, _)| key != "volume");
            fields.push(("volume".into(), crate::reflect::Value::Float(0.5)));
        }
        let insert = |app: &mut App, value: &crate::reflect::Value| {
            let registry = app.world.remove_resource::<crate::reflect::TypeRegistry>().unwrap();
            (registry.get("mira.AudioSource").unwrap().insert)(&mut app.world, source, value).unwrap();
            app.world.insert_resource(registry);
        };
        insert(&mut app, &value);
        app.update();
        assert_eq!(app.world.resource::<Audio>().playing(), 1, "not heard twice");
        assert_eq!(app.world.get::<AudioSource>(source).unwrap().voice, voice, "the same voice goes on");
        assert_eq!(app.world.get::<AudioSource>(source).unwrap().volume, 0.5);
        // Another sound in its place: the hum stops, the bell plays.
        insert(&mut app, &AudioSource::new(bell).looping().to_value());
        app.update();
        assert_eq!(app.world.resource::<Audio>().playing(), 1, "the old one stopped");
        let now = app.world.get::<AudioSource>(source).unwrap().voice;
        assert!(now.is_some() && now != voice);
        // And the source gone, nothing.
        app.world.despawn(source);
        app.update();
        assert_eq!(app.world.resource::<Audio>().playing(), 0);
    }

    /// A source set again and gone in the same frame, before it was heard again, leaves no
    /// sound playing that nothing can stop.
    #[test]
    fn a_source_set_again_and_gone_at_once_stops() {
        use crate::reflect::Reflect;
        let mut app = quiet_app();
        app.register_type::<AudioSource>();
        let hum = app.world.resource_mut::<Assets<Sound>>().add(Sound::tone(220.0, 60.0));
        let source = app.world.spawn(AudioSource::new(hum).looping());
        app.update();
        assert_eq!(app.world.resource::<Audio>().playing(), 1);
        let value = AudioSource::new(hum).looping().to_value();
        let registry = app.world.remove_resource::<crate::reflect::TypeRegistry>().unwrap();
        (registry.get("mira.AudioSource").unwrap().insert)(&mut app.world, source, &value).unwrap();
        app.world.insert_resource(registry);
        app.world.despawn(source);
        app.update();
        assert_eq!(app.world.resource::<Audio>().playing(), 0);
    }

    /// A source set again to loop no more is begun again so: it plays to its end, and says
    /// it has.
    #[test]
    fn a_source_set_to_loop_no_more_ends() {
        let mut app = quiet_app();
        let short = app.world.resource_mut::<Assets<Sound>>().add(Sound::tone(440.0, 0.1));
        let source = app.world.spawn(AudioSource::new(short).looping());
        app.update();
        app.world.insert(source, AudioSource::new(short));
        for _ in 0..20 {
            app.update();
        }
        assert!(app.world.get::<AudioSource>(source).unwrap().is_finished());
        assert_eq!(app.world.resource::<Audio>().playing(), 0);
    }

    /// One played to its end is saved so, and made from that it is not heard again (a game
    /// loaded, a step back); one that loops is.
    #[test]
    fn a_source_played_to_its_end_is_not_heard_again_when_made_again() {
        use crate::reflect::Reflect;
        let mut app = quiet_app();
        let short = app.world.resource_mut::<Assets<Sound>>().add(Sound::tone(440.0, 0.1));
        let once = app.world.spawn(AudioSource::new(short));
        for _ in 0..10 {
            app.update();
        }
        let saved = app.world.get::<AudioSource>(once).unwrap().to_value();
        assert_eq!(saved.field("finished"), Some(&crate::reflect::Value::Bool(true)));
        app.world.insert(once, AudioSource::from_value(&saved).unwrap());
        app.update();
        assert_eq!(app.world.resource::<Audio>().playing(), 0, "not heard again");
        let mut looped = AudioSource::new(short).looping().to_value();
        if let crate::reflect::Value::Map(fields) = &mut looped {
            fields.retain(|(key, _)| key != "finished");
            fields.push(("finished".into(), crate::reflect::Value::Bool(true)));
        }
        app.world.spawn(AudioSource::from_value(&looped).unwrap());
        app.update();
        assert_eq!(app.world.resource::<Audio>().playing(), 1, "a loop is heard again");
    }

    /// Reads real files, where there are any to read: `MIRA_TEST_WAV` and `MIRA_TEST_OGG`
    /// name one of each. Without them it checks nothing, since none are kept with the engine.
    #[test]
    fn real_files_are_read_and_music_plays_to_its_end() {
        if let Ok(path) = std::env::var("MIRA_TEST_WAV") {
            let sound = Sound::load(&path).unwrap();
            assert!(sound.seconds() > 0.05 && sound.samples.iter().any(|sample| sample.abs() > 0.01), "{path}");
            assert!(sound.samples.iter().all(|sample| sample.abs() <= 1.0));
        }
        if let Ok(path) = std::env::var("MIRA_TEST_OGG") {
            let whole = Sound::load(&path).unwrap();
            assert!(whole.seconds() > 0.05 && whole.samples.iter().any(|sample| sample.abs() > 0.01), "{path}");
            // The same file as music: read as it plays, it lasts as long and then is gone.
            let mut audio = Audio::default();
            audio.mixer().rate = whole.rate;
            let voice = audio.play_music(&path, Playback::default()).unwrap();
            let mut played = 0.0;
            while audio.is_playing(voice) && played < whole.seconds() + 5.0 {
                audio.feed();
                audio.run_unheard(0.05);
                played += 0.05;
            }
            assert!(!audio.is_playing(voice), "music still playing after {played} s");
            assert!((played - whole.seconds()).abs() < 0.2, "played for {played} s, the file is {} s", whole.seconds());
            // And what was reading it is let go of the next time the music is looked to.
            audio.feed();
            assert!(audio.music.is_empty());

            // Its first pages alone (the headers, whose granule positions are 0): music with
            // no sound in it, played round and round, ends rather than holding the game.
            let bytes = std::fs::read(&path).unwrap();
            let mut at = 0;
            while at + 27 <= bytes.len() && &bytes[at..at + 4] == b"OggS" {
                let granule = u64::from_le_bytes(bytes[at + 6..at + 14].try_into().unwrap());
                if granule != 0 {
                    break;
                }
                let segments = bytes[at + 26] as usize;
                let body: usize = bytes[at + 27..at + 27 + segments].iter().map(|&len| len as usize).sum();
                at += 27 + segments + body;
            }
            let silent = std::env::temp_dir().join(format!("mira-silent-{}.ogg", std::process::id()));
            std::fs::write(&silent, &bytes[..at]).unwrap();
            let (done, finished) = std::sync::mpsc::channel();
            let file = silent.clone();
            std::thread::spawn(move || {
                let mut audio = Audio::default();
                let played = audio.play_music(&file, Playback { looping: true, ..Default::default() });
                if played.is_ok() {
                    audio.feed();
                }
                let _ = done.send(());
            });
            assert!(finished.recv_timeout(std::time::Duration::from_secs(10)).is_ok(), "looping silence held the game");
            let _ = std::fs::remove_file(&silent);
        }
    }

    #[test]
    fn sounds_played_at_once_can_be_changed_and_stopped() {
        let mut audio = Audio::default();
        let voice = audio.play_with(&Sound::tone(440.0, 1.0), Playback { looping: true, ..Default::default() });
        assert!(audio.is_playing(voice) && !audio.is_heard());
        audio.set_paused(voice, true);
        audio.run_unheard(0.2);
        audio.set_master_volume(0.25);
        assert_eq!(audio.master_volume(), 0.25);
        audio.stop(voice);
        assert!(!audio.is_playing(voice));
        assert!(audio.play_music("no/such/music.ogg", Playback::default()).is_err());
    }
}