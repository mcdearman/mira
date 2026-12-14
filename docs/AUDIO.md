# Sound

```sh
cargo run --bin mira-play -- examples/sound               # a few notes, and a hum that goes round you
MIRA_AUDIO=0 cargo run --bin mira-play -- examples/sound  # the same, with no sound out
```

## A sound

A `Sound` is read from a file or made, and kept in `Assets<Sound>`:

```rust
let shot = sounds.add(Sound::load("res/shot.wav")?);     // WAV, or Ogg Vorbis (.ogg)
let beep = sounds.add(Sound::tone(440.0, 0.2));          // a plain tone, for trying things
```

WAV files of whole numbers (8, 16, 24 or 32 bits) and of 32-bit floats are read, with any
number of channels at any rate. A sound of one channel is heard in both ears; of two, each
ear has its own.

## Playing one

From an entity, for as long as the entity has it, heard from where the entity is:

```rust
commands.spawn((
    Transform::from_xyz(4.0, 1.0, 0.0),
    AudioSource::new(hum).looping().heard_within(12.0).with_volume(0.6),
));
```

| | |
|---|---|
| `volume`, `pitch` | how loud and how fast, 1 as it was recorded; they may be changed while it plays |
| `looping` | whether it begins again when it ends |
| `range` (`heard_within`) | how far off it is heard, in metres: quieter with distance, silent there, louder in the ear on its side. Nought, the default, is heard the same wherever the listener is |

It stops when the `AudioSource` is taken away or the entity despawned. One that does not
loop plays once; `is_finished()` then says so.

A source is saved in a scene (`mira.AudioSource`) by its sound's file name, when the sound
was read by name: `AssetServer::load_sound(sounds, "sounds/hum.wav")`, or a script's
`sound_load`. A later run reads the file by that name. Set again from outside (by an agent,
the inspector or a script) with the same sound, a source goes on playing as it now says;
with another sound, the old one stops and the new one begins. `mira.AudioListener` is
saved too.

At once, for a sound that belongs to nothing, through the `Audio` resource:

```rust
fn click(audio: Res<Audio>, sounds: Res<Assets<Sound>>, ...) {
    if let Some(sound) = sounds.get(beep) {
        let voice = audio.play_with(sound, Playback { volume: 0.5, pan: -0.3, ..Default::default() });
    }
}
```

`play` and `play_with` answer a `VoiceId`, with which the sound may be stopped, paused, and
made louder, quieter, higher or lower while it plays. A sound that has ended is simply no
longer there.

## Who hears

The entity with an `AudioListener`, where it is and the way it faces. Where none has one,
the active camera hears.

## Music

Music is long, and is read from its file as it plays, a second ahead:

```rust
let music = audio.play_music("res/theme.ogg", Playback { looping: true, volume: 0.4, ..Default::default() })?;
```

Ogg Vorbis only. It is changed and stopped as any sound is.

## How loud everything is

`audio.set_master_volume(0.5)`. `audio.set_held(true)` holds every sound where it is, silent,
until it is let go again: the engine does so itself while an app is put away on a phone.

## Buses and effects

Sounds are gathered into buses, as a mixer's groups: all the music, all the footsteps, made
louder or quieter, muted, or changed together. Every sound plays into a bus (`master` unless
it says another), each bus into its parent, and `master` into the speakers. How they are set
is the resource `AudioBuses` (`mira.AudioBuses`), read and set by name by an agent, a script,
a scene and the game's own code alike:

```rust
app.world.resource_mut::<AudioBuses>().buses = vec![
    AudioBus::new("music").with_volume(0.6),
    AudioBus::new("world"),
    AudioBus::new("steps").into_bus("world").with_effect(AudioEffect::LowPass { cutoff: 800.0 }),
    AudioBus::new("cave").into_bus("world").with_effect(AudioEffect::Echo { delay: 0.3, feedback: 0.4, mix: 0.5 }),
];
commands.spawn(AudioSource::new(steps).on_bus("steps"));
audio.play_on_bus(&click, Playback::default(), "menu");
```

- A bus is its `name`, `volume` (1 as it is, at most 16), `muted`, `parent` (empty, or a bus
  that isn't there, for `master`; one that would go round to itself is `master` too), and
  `effects` in the order they are heard. A bus named `master` sets the last one.
- Effects: `LowPass { cutoff }` (only what is below `cutoff` Hz, muffled as through a wall),
  `HighPass { cutoff }` (thin, as over a radio), and `Echo { delay, feedback, mix }` (the
  sound again after `delay` seconds, at most 2, `mix` as loud, each repeat `feedback` as loud
  as the one before, below 1 so that it dies away).
- A change of volume or mute is eased over a few milliseconds, as a sound's is, so it doesn't
  click; a bus set again keeps its echo still dying away.
- A source's `bus` is saved with it in scenes; one moved to another bus moves at once. A
  sound on a bus that is taken away plays on into `master`.
- Values past reason are taken within it: at most 64 buses, eight effects to a bus, a cutoff
  of 10 Hz to 20 kHz, and 16 seconds of echo all told (echoes past that are left out). A
  bus's name is taken trimmed and at most 64 bytes long, and a source's `bus` is matched the
  same way.

## Where there is no one to hear

`MIRA_AUDIO=0`, or a machine with no sound output, opens nothing: `audio.is_heard()` is
false. Sounds still begin, last as long and end as they would, so a game behaves the same
in a test as it does out loud.

## From a script

The example is a script ([`examples/sound/Sound.mw`](../examples/sound/Sound.mw), and in
Haskell [`examples/haskell/sound/Sound.hs`](../examples/haskell/sound/Sound.hs)), and
everything above can be done from one. In Meadow:

```
let hum = M.soundTone sys 110.0 2.0 in               -- or: M.soundLoad sys "sounds/hum.ogg"
let u1 = M.setSoundSource sys ball hum 0.6 12.0 True in  -- from where the ball is, within 12 metres
let u2 = M.setListener sys eye in                    -- the camera is the ears
let voice = M.playSound sys (M.soundTone sys 440.0 0.22) 0.5 in   -- at once, not from anywhere
let still = M.soundPlaying sys voice in
let u3 = M.stopSound sys voice in
M.setMasterVolume sys 0.5
```

In Haskell:

```haskell
hum <- soundTone sys 110 2                     -- or: loadSound sys "sounds/hum.ogg"
setSoundSource sys ball hum 0.6 12 True         -- from where the ball is, within 12 metres, going round
setListener sys eye                             -- the camera is the ears
note <- soundTone sys 440 0.22
voice <- playSound sys note 0.5                 -- at once, not from anywhere
still <- soundPlaying sys voice
stopSound sys voice
setMasterVolume sys 0.5
```

The same sound is given for the same name, or the same pitch and length, however often it
is asked for, so a script loaded anew has the sounds it had. In C these are `sound_tone`,
`sound_load`, `sound_play`, `sound_stop`, `sound_playing`, `set_sound_source`,
`set_listener` and `set_master_volume` in `include/mira.h`; in a Rust plugin, methods of
`System` by those names.

## What there is not yet

- Sounds loaded by name in the background, as models and pictures are, and sources saved in
  scenes.
- Reverb as a room has it, and sound that bends round or is muffled by what stands in the
  way.
- Formats other than WAV and Ogg Vorbis.