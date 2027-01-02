# The simulation clock

One scene, three ways of running it: a game plays it in a window, a film bakes a take of it, a
study runs it with no window at all and measures it. All three step the world the same way, one
tick at a time, so the same inputs at the same ticks give the same world at the same tick.

This is milestone 1 of the simulation roadmap: run a scene independently of rendering.

## Three clocks

| Clock | Kept by | What it is for |
| --- | --- | --- |
| Wall time | `time::Time`, `time::FixedTime` | How many ticks a frame of the game owes |
| Simulation time | `sim::SimClock` | The tick the world is at, and its seconds |
| Presentation time | `sim::Sample` | The moment a view or a film frame shows |

`SimClock` is a whole tick count and a whole rate (ticks a second). Seconds are worked out from
the two, never added up: 2,400 ticks at 240 Hz is exactly 10 s. While a tick is stepped,
`SimClock::tick()` is the tick stepped *from*: stepping from tick N reads the inputs of N and
leaves the state of N + 1. So a system that does something "at tick 100" compares against
`clock.tick()` and lands on the same tick whatever the frame rate.

## One tick

`App::step_tick()` runs the three fixed stages (`FixedFirst`, `FixedUpdate`, `FixedLast`) once and
moves the clock on by one. It is the only way the clock moves.

- **Interactive.** `App::update()` (one frame) asks `FixedTime` how many ticks the frame's wall
  time owes, and runs that many ticks. After `Update`, `PostUpdate` draws each `Interpolate`
  entity between its last two ticks: the blend goes into its `GlobalTransform` only, and its
  `Transform` stays the simulated pose (see `docs/RIGID_BODIES.md`).
- **Offline.** `App::run_to_tick(n)` runs every tick up to `n` as fast as it goes: no frames, no
  `Update`, no drawing, no window, no graphics device. It never skips a tick.
- **Paused.** `Live::pause()` holds the simulation: frames run and draw, and no tick is stepped.
  `Live::step_ticks(n)` runs exactly `n` ticks, one a frame. `Live::step_frames(n)` still steps
  by `Live::step` of game time, as before.

`App::set_tick_rate(hz)` sets both the fixed stages' step and the clock's rate. A `FixedTime`
inserted directly (`FixedTime::from_hz`) is followed by the clock at the next tick.

## Catching up

A frame runs at most `FixedTime::max_steps` ticks (8 by default). A frame that owes more lets the
whole ticks beyond that go, counts them in `FixedTime::dropped_ticks()`, and keeps what is less
than a tick for the next frame. Before that, one frame's wall time counts for at most
`Time::max_delta` (250 ms). The offline runner has no such limit.

After a pause the wall time that passed is not owed: resuming starts the wall clock afresh.

## Starting again

`App::keep_start()` keeps the world at tick 0: its scene (what is registered, as `Scene` keeps it),
its clock, and its random numbers (`sim::SimRng`, a seeded SplitMix64 kept with the run).
`App::reset()` puts all that back, forgets the wall time owed and every waiting event, and makes
afresh what plugins asked for with `App::reset_on_restart` (the physics solver's warm starts).
Entity ids are kept, so the run from there is the same run.

## Sampling

`SimClock::sample_frame(frame, rate)` is the moment frame `frame` of a shot shows, worked out in
whole numbers from the frame's index and a fractional frame rate (`FrameRate::new(24_000, 1001)`
for 23.976), so frame 10,000 is where it should be. At 24 fps and 240 Hz, frames 0..240 sample
ticks 0, 10, ... 2,390, and a ten-second bake ends at tick 2,400.

`sim::sampled_transform(world, entity, sample)` reads where an entity is at that moment, from the
current tick and, for `Interpolate` entities, the one before it. It only reads: sampling as often
as you like changes neither the world nor its random numbers. An older moment is `None` until
takes are baked (milestone 3).

## Tests and the example

```sh
cargo test --test headless            # the five checks, no window or GPU
cargo run --example headless_clock    # a ball read out for each frame of a 24 fps shot
```

| Test | What it shows |
| --- | --- |
| `headless_execution` | x = 0 at 2 m/s reaches 20 m (within 1 mm) after 2,400 ticks at 240 Hz; no frame ran |
| `frame_independence` | 30, 60 and 144 fps frames and the offline runner give bit-identical state at tick 600, with pushes at set ticks drawn from the seeded random numbers |
| `pause_step_and_reset` | paused frames step no tick, a single step is one tick, reset puts back scene, clock and random numbers, and the run after it is bit-identical |
| `stall` | a two-second frame runs 8 ticks, counts 471 let go, keeps less than a tick; the offline runner visits ticks 1..=480 in order |
| `sampling` | 24 fps and 23.976 fps frames land on the right ticks; reading a sample three times changes nothing |

**What "the same" covers.** The same build, on the same machine, in one process. Nothing here
checks that two platforms, or two compilers, get the same bits.

## Where a frame goes today

For whoever takes the next step, the path of one frame through the engine:

1. `window::Runner` (winit) calls `App::update` once a redraw; `window::going_away` adds a last
   frame when the app is put away.
2. `App::run_frame`: `Live::begin_frame` settles run, step, tick or hold; `Time::tick` reads the
   OS clock (`Instant::now`, the one place the simulation's pace comes from the wall);
   `FixedTime::accumulate` turns it into ticks; `input::play_injected`; `First`, `PreUpdate`.
3. Ticks: `FixedFirst` puts back each `Interpolate` entity's last simulated pose, undoing any
   write from outside the ticks (`transform::restore_simulated_transforms`); `FixedUpdate` runs
   kinematic targets (set `physics::TARGETS`), then physics
   (`physics::step` in set `physics::STEP`, then wind, vehicles, walkers, water, ropes, cloth,
   jelly, ragdolls, breakables, blasts); `FixedLast` records the new pose
   (`record_simulated_transforms`).
4. `Update`: game logic, and `nav::navigate` and `actor::perform` (which move things by frame
   time, not by tick).
5. `PostUpdate`: `place_children`, `interpolate_transforms` (works out `Interpolate::shown`),
   `add_global_transforms`, `propagate_transforms` (draws the shown pose into `GlobalTransform`);
   animation (`render::anim_graph`) and debug drawing.
6. `Extract` (`render::extract` and friends), `Prepare`, `Render`; then panes and extra views.

## Where the simulation reads from outside its bodies

- **Wind.** `physics::wind::blow` times its gusts by `SimClock::seconds()`, and so does the step
  that ropes, cloth and jelly share (`physics::soft` `this_step`). A gusty scene is the same at
  every frame rate and headless.
- **Fixed colliders.** Floors, walls and other colliders with no `RigidBody` are found through
  their `GlobalTransform`. In a frame `PostUpdate` works that out; in the headless runner the
  stage `Stage::Settle` (`add_global_transforms`, `Parent`/`Children`, `propagate_transforms`)
  runs before every tick, so a floor put down before the run, or a collider a tick made, is
  there for the next tick.

Tests: `windy_and_grounded::a_windy_scene_is_the_same_at_every_frame_rate_and_headless` (gusty
wind, a flag, a box on the ground: bit-identical at tick 480 at 30, 60, 144 fps and headless) and
`windy_and_grounded::a_headless_body_lands_on_the_ground_and_stays`.

## Gaps still open

- A game's frames work out places once a frame, after the ticks. So the ticks of a run's very
  first frame (a run started with a fixed frame step, as tests and offline renders do) don't see
  fixed colliders yet, and a static collider made during a tick is seen one frame later: after
  one tick at 144 fps, after up to eight at 30 fps. Settling before the first frame's ticks
  changed how two walker tests and a blast test settle, so it is left for milestone 2, which decides
  who writes each transform.
- `nav::navigate`, `actor::perform`, the walker's player controls, water touch, grass and land
  read frame time (`Time::delta_secs`); they run in neither the offline runner nor a paused
  single tick.
- A reset restores what the scene registry knows. Solver state that plugins keep in
  unregistered components, and pending input that isn't an engine event, is put back only if
  the plugin asks (`reset_on_restart`).
