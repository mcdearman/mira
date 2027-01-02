# Takes

A take is one run of the simulation, baked to a file. Once it is baked, it can be played back,
scrubbed and rendered from as many cameras as you like, as often as you like, with no solver
running. The same moment always shows the same poses.

This is milestone 3 of the simulation roadmap: bake a take and render it repeatedly. It builds
on the simulation clock (`docs/SIMULATION_CLOCK.md`): ticks, `Sample`, `FrameRate`.

## Two kinds of saved data

| Data | Kept in | What it is for |
| --- | --- | --- |
| Playback cache (`take::Take`) | Tracks, and their poses and velocities by tick, in chunks of ticks | Seek, scrub, retime and render |
| Restart checkpoint (`take::checkpoint`) | The whole solver state, the clock, the random numbers, queued inputs | Resume a run, or branch a new take |

They are kept apart. A take holds only what is needed to show a run: where each thing was. It
can't be resumed. A checkpoint holds what is needed to run on, and isn't meant for scrubbing.

For now a take follows rigid bodies only. Meshes that bend, particles and volumes come later,
in the same chunks.

## Checkpoints

Restart checkpoints, the input log and `resume_at` are described in `docs/TAKE_CHECKPOINTS.md`.
A restart from a checkpoint matches the uninterrupted run bit for bit (same build, same machine).

## What a take holds

- **A header**: the format version, the units, the solver version, the fingerprint of what the
  run was made from, the tick rate, how often it was sampled, how long a chunk is, its first and
  last sampled ticks, and whether the bake was finished.
- **Tracks**: one for each body the baker saw. A track's key is its place in the list, the same
  from bake to playback. It has a name (the body's `Name`, if it had one), the tick it was born
  and the tick it was gone (if it went), and enough of a look to draw a stand-in: its collider's
  shapes, its colours, and for a breakable, its stuff and which faces were broken.
- **Chunks**: each covers a range of ticks, `start` up to but not including `end`, and holds a
  frame for each sampled tick in it. A frame is every track there at that tick, by key: its
  translation, rotation, scale, linear and angular velocity, and whether it got there by a jump.

Units are metres, seconds and radians; Y is up, right-handed; a rotation is a unit quaternion
(x, y, z, w). The file says so (`take::UNITS`), so a reader never has to guess.

## The file

Little-endian throughout. `src/take/format.rs` has it byte by byte.

```text
"MIRATAKE"                      8 bytes
format version                  u32 (take::FORMAT_VERSION, now 1)
header length                   u32, then the header:
  units, solver version         strings (u32 length, UTF-8)
  fingerprint                   u64
  hz, sample_every, chunk_ticks u32 each
  first_tick, last_tick         u64 each
  complete                      u8
track count                     u32, then each track:
  name                          u8 (0 none, 1 some), then a string
  born                          u64
  gone                          u8 (0 none, 1 some), then u64
  color, inside                 3 f32 each
  stuff                         u8, then a string
  shape count                   u32, then each: offset 3 f32, turn 4 f32, kind u8 and its numbers
chunk count                     u32, then each chunk:
  start, end                    u64 each
  byte length                   u64: the rest of the chunk, so a reader can step over it
  frame count                   u32, then each: tick u64, pose count u32, then each pose:
    key u32, translation 3 f32, rotation 4 f32, scale 3 f32,
    linear velocity 3 f32, angular velocity 3 f32, flags u8 (1 = teleport)
```

A shape's kind is 0 for a sphere (radius), 1 for a box (half extents), 2 for a capsule (half
height, radius) and 3 for a convex piece (a face count, then for each face whether it was
broken open, a point count and the points).

- **Another version is refused.** A file that doesn't start with `MIRATAKE` is `NotATake`; one
  of another format version is `Version(n)`. Nothing is guessed.
- **An incomplete take says so.** A bake that was never finished has `complete` 0.
- **A file cut short keeps its whole chunks.** A file that ends partway through a chunk (the
  app closed while it wrote, a copy that stopped) is read up to the last whole chunk, and reads
  as incomplete whatever its header says. Its last tick is read as the last tick it holds.
- **A fault inside a whole chunk is not a cut.** A pose of a track that isn't there, a frame
  outside its chunk's ticks, or a chunk shorter inside than its length says, is `Corrupt`.
- **A write never spoils the file before it.** `Take::write` writes beside the file (its name
  with `.part` after it), then moves that over it.

## Sampling

`Take::sample(key, moment)` is where track `key` is at a `Sample`: a tick and a fraction of the
way to the next.

- **A sampled tick is exact.** The pose kept at that tick, bit for bit, not a blend that rounds.
- **Between two samples, a blend.** Translation, scale and velocities go in a straight line;
  rotation is slerped, the short way round (a quaternion and its negative are the same turn).
- **Sampled every few ticks.** With `sample_every` = 4, ticks 0, 4, 8 ... are kept, and tick 6
  is half way between 4 and 8.
- **Across chunks.** The two samples either side can be in different chunks; that changes
  nothing.
- **Outside the take, nothing.** Before its first sample or after its last, `None`. A fraction of
  a tick or more is moved into the tick (5 + 1.5 is 6 + 0.5).

`Take::sample_pose` is the same with velocities; `Take::sample_all` is every track there, by key.
`Take::frame(tick)` is the frame kept at a sampled tick.

## Boundaries

- **Born.** A body first seen at tick N is born at N: before it, `None`. With `sample_every`
  above 1 a body is first seen at a sampled tick, so it is born at the first sample it was there.
- **Gone.** A body despawned, or no longer a rigid body, is gone from the first tick it isn't
  there: at that tick and after, `None`. This is looked at every tick, sampled or not. Between
  its last sample and the tick it went, it stays where it last was.
- **Teleport.** Put `take::Teleported` on an entity the tick it jumps (a respawn, a reset), and
  its next sample is marked a jump. Nothing is blended into it: right up to the moment of that
  sample, the track stays at the one before. The baker takes the marker off once it has seen it.
  `Interpolate::reset()`, which the engine already asks for after a teleport, counts the same
  for a body that has an `Interpolate`, with no marker. A jump between samples marks the next
  sample.

## Shutter samples

`take::shutter_samples(clock, frame, rate, angle, count)` gives the moments to sample for one
film frame's motion blur. The shutter is open for `angle / 360` of a frame, centred on the
frame's moment. That time is cut into `count` equal parts, and the middle of each is sampled.

At 24 fps and 240 Hz a frame is ten ticks. A 180° shutter is open five ticks: frame 10 (tick
100) with four samples reads ticks 98.125, 99.375, 100.625 and 101.875. A 360° shutter is open
the whole frame, so one frame's samples follow on evenly from the last's with none repeated.
One sample is the frame's own moment. A moment before tick 0 is taken as tick 0.

## History resets

The renderer blends each frame with those before it (temporal anti-aliasing). After a jump in
time, what came before is no guide, so playback sets `render::ResetHistory` and the renderer
forgets.

- **A jump back** of any size is a reset.
- **A jump forward** of more than `Playback::continuous_ticks` (one frame at 24 fps, by default)
  is a reset.
- **A camera cut**, `Playback::cut()`, is a reset on the next frame, even with time going on as
  ever.
- **A small step forward** is not.

`PlaybackStats::history_resets` counts them; `PlaybackStats::frames` counts frames shown.

## Invalidation

The fingerprint (`Baker::fingerprint_of(world, inputs)`) is a hash of what the simulation reads:

- the solver version, and `inputs`, whatever else the run reads (a scripted release's tick,
  recorded input);
- the clock's rate and tick, the seed (`sim::SimRng`), the physics settings;
- every simulated entity, in entity order: each rigid body, collider and joint, with its
  transform and those of what it is under, its body, collider, breakable, motor and joint.

It leaves out cameras, lights, visual materials, names and anything else only drawing reads. So
moving a camera, relighting, or changing a material keeps a take good; changing a mass, a
collider, a starting pose, the seed or an input does not. Entities are counted by their place
among the simulated ones, so adding a camera before them changes nothing.

`Take::matches(fingerprint)` says whether a take was baked from that fingerprint by this
build's solver. Work the fingerprint out once the scene is set up, before the first tick, as
the bake starts: a body's pose and velocity are in it.

The hash is FNV-1a, 64 bits: the same numbers for the same bytes on every machine. What goes
into it is the components' `Debug` text, so a change to how one of them prints changes every
fingerprint. Raise `take::SOLVER_VERSION` when the physics step changes what it gives for the
same inputs.

## Baking, in code

```rust
use mira::take::{Baker, Take, TakePlugin};

app.add_plugins(TakePlugin);
// ... build the scene at tick 0 ...
let fingerprint = Baker::fingerprint_of(&mut app.world, b"release at tick 48");
// 240 Hz, every tick kept, chunks of a quarter second, written as each chunk fills.
app.insert_resource(Baker::new(240, 1, 60, fingerprint).writing_to("facade.take"));
Baker::begin(&mut app.world); // the scene as it is now is tick 0's sample
app.run_to_tick(2400);        // ten seconds, no window
let take = app.world.remove_resource::<Baker>().unwrap().finish()?;
```

The baker runs in `FixedLast`, after the tick's poses are recorded (`take::BAKE`). Stepping from
tick N leaves the state of N + 1, so that is the tick it keeps. Each body gets a track the first
time the baker sees it, in entity order, so the same run gives the same keys.
`Baker::key(entity)` is an entity's key while it is followed.

With `writing_to`, the take is written, marked incomplete, each time a chunk fills. If the app
closes before `finish`, the file has every chunk filled so far. `finish` closes the last chunk,
marks the take complete and writes it.

## Playing back, in code

```rust
use std::sync::Arc;
use mira::take::{Playback, Take, TakePlugin};

app.add_plugins(TakePlugin);
let take = Take::read("facade.take")?;
let mut playback = Playback::new(Arc::new(take));
playback.dress = true; // give the stand-ins meshes (false for a check with no renderer)
app.insert_resource(playback);

// each frame:
app.world.resource_mut::<Playback>().seek_frame(frame, FrameRate::new(24, 1));
```

Each frame, in `PostUpdate` before transforms are propagated, every track there at
`Playback::at` gets a stand-in entity (`take::Proxy { key }`) put where the take says. A
stand-in is made when its track is born and despawned when it goes. `Playback::proxy(key)` is
its entity. Playback steps no tick of its own, and while a `Playback` resource is in the world
the rigid-body step does not run (`PhysicsWorld::steps()` stays where it was). Only that step
is held: an app that plays a take back should hold no live bodies of its own.

## Tests

```sh
cargo test -p mira --lib take     # the file, chunks, sampling, shutter samples
cargo test --test takes           # a real run baked, and played back with no solver
```

| Test | What it shows |
| --- | --- |
| `a_take_reads_back_as_it_was_written` | every part of a take (all shapes, a broken face, no name, a teleport) comes back equal, in memory and through a file |
| `an_incomplete_take_says_so` | a take marked incomplete reads back marked incomplete |
| `a_file_cut_off_mid_chunk_reads_up_to_the_last_whole_chunk` | cut anywhere in the last chunk, or just before it, two whole chunks are read, marked incomplete, ending at their last tick |
| `a_file_cut_off_anywhere_never_panics_and_keeps_whole_chunks_only` | every length of the file either fails or reads whole chunks only |
| `another_file_or_version_is_refused` | empty, short or wrong magic is `NotATake`; another version is `Version` |
| `a_pose_of_no_track_is_corrupt` | a pose of a key with no track is `Corrupt` |
| `chunks_are_found_by_tick_range` | each tick is found in the chunk whose range holds it |
| `sampling_every_few_ticks` | every third tick kept; between them a blend; across a chunk's end; nothing past the last |
| `a_sampled_tick_is_exact` | at a sampled tick, the kept pose bit for bit |
| `between_two_samples_is_half_of_each` | half way (and a quarter) between samples, for translation, rotation and velocity, across a chunk's end too |
| `a_turn_goes_the_short_way_round` | 170° to -170° blends through 180°; q to -q stays q |
| `a_track_is_there_from_its_birth_until_it_is_gone` | `None` before born and from gone on, sampled every 1, 2 and 4 ticks; nothing outside the take |
| `a_teleport_is_not_blended_into` | the pose before a jump holds right up to it; after it, blending goes on |
| `shutter_samples_spread_over_the_open_shutter` | 180° and 360° at 24 fps and 240 Hz, one sample, a closed shutter, 23.976 fps |
| `a_fingerprint_is_the_same_for_the_same_bytes` | the hash is FNV-1a, the same for the same bytes |
| `a_bake_keeps_every_tick_as_it_was` | boxes dropped on a box and balls rolled into each other at 240 Hz: every baked pose equals the live transform at its tick, bit for bit; the file reads back as the take |
| `the_same_run_bakes_the_same_take` | two bakes of the same run are equal, keys and all |
| `boundaries_are_kept_at_their_ticks` | a ball despawned stepping from 150 is gone at 151; one spawned stepping from 200 is born at 201; a jump is a teleport sample, not blended into, and its marker is taken off |
| `a_bake_sampled_every_few_ticks` | every fourth tick kept exactly, blended between; gone still at 151; born at 204 |
| `a_bake_cut_short_keeps_what_it_had` | a bake never finished leaves a file marked incomplete with every chunk filled so far, and nothing past them |
| `playback_shows_the_take_with_no_solver` | seeking forward, back and forward again, every proxy is where `Take::sample` says; a second load of the file shows the same bits; a history reset at each jump back, each big jump forward and a cut, not at small steps; proxies come and go at births and goings; the solver never steps though ticks run |
| `without_playback_the_solver_steps` | the same app with no playback steps the solver every tick |
| `a_fingerprint_covers_what_the_simulation_reads` | same scene, same fingerprint; a mass, the seed, the floor or the inputs change it; a camera (even added first), lights or a material do not; `Take::matches` |
| `shutter_samples_read_the_take` | a rolling ball read at a 180° shutter's four moments is further on at each |

**What "the same" covers.** The same build, on the same machine, in one process, reading back a
file that process wrote. A sampled tick reads back the bits that were stored; a blend between
two is worked out in `f32` when it is read. Nothing here checks that two platforms, or two
compilers, bake the same bits from the same scene, or blend to the same bits.

## The first cinematic demo

`examples/takes_facade` is a three-bay Paris stone façade (87 blocks cut beforehand into 263
convex pieces, points drawn from `SimRng`), held kinematic until tick 240 and then let go with a
blast behind the shop floor. It is baked headless for ten seconds at 240 Hz, then played back in
another process from two cameras, with no body in the world and no solver step.

```sh
cargo run --release --example takes_facade -- --bake facade.mtake
cargo run --release --example takes_facade -- --check facade.mtake
DISPLAY=:99 GALLIUM_OVERRIDE_CPU_CAPS=avx cargo run --release --example takes_facade -- --play facade.mtake --pictures frames/
```

`--check` loads the file twice and compares every stand-in's pose, straight through and scrubbed
(frames 180, 60, 200, 100, then backward), against each other and against `Take::sample_all`; it
checks that `PhysicsWorld::steps()` stays 0 and that history is reset on each jump and cut and on
no other frame.

