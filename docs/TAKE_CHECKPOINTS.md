# Restart checkpoints

A take keeps two kinds of saved data apart. The playback cache (`take::Take`) is poses by tick,
for seeking, scrubbing and rendering; nothing simulates while it plays. A restart checkpoint
(`take::checkpoint::Checkpoint`) is the whole state of a run at one tick, to go on from: resume a
run, or branch a new take from it. This is that second kind, from milestone 3 of the simulation
roadmap.

## What a checkpoint keeps

- The tick and the tick rate (`SimClock`).
- The run's random numbers (`SimRng`): its seed and how far it has got.
- `PhysicsSettings` (gravity, solver passes).
- Every rigid body whole: `Transform`, `RigidBody` with the solver's own state of it (asleep,
  how long it has been still, where it went to sleep, forces and pushes waiting, where a
  transform-following body last was), `Collider`, `Interpolate` with its last two poses, `Name`,
  `NotSaved`, and for a broken piece its `Piece` (age, how long it stays, how long it has lain
  still). Convex hulls are kept number for number, not made again from their points.
- Every collider with no body: its `Transform`, `GlobalTransform`, `Collider` and `Name`, so that
  a pane that broke after the checkpoint comes back. One of triangles or of worked-out ground is
  not kept: the scene has to have it.
- What breaks: `Breakable`, and `Breaking`'s age and cut faces.
- Every `Joint` and `JointMotor`.
- The solver's warm starts: each contact's points and impulses, each weld's rest, each motored
  joint's impulses, and what the last step had to rest on. Sorted by entity, so the file is the
  same however the solver's maps are laid out.
- The inputs still to be read (`InputLog`, from the checkpoint's tick on).
- Which entity ids are in use, and the order they are handed out next.
- The order each kind of thing is walked in (bodies, colliders, joints, breakables, pieces...).

Take one between ticks, after `App::step_tick` or `App::run_to_tick`, with
`Checkpoint::capture(&app.world)`. Never from inside a system.

## Why ids and orders

The same numbers in another order are another run. The solver solves contacts and joints in the
order it finds them, and it finds them in the order it walks the bodies. A breakable breaks in a
pattern worked out from its entity's id, and a broken piece that breaks again does the same with
its own id, which is whatever the world hands out next. Shards that go free their ids, and the
next pieces take them. So a restored world has the run's ids, hands out the ids the run would
have, and walks everything in the run's order. The ECS has two small additions for this:
`World::entity_allocation` and `World::set_entity_allocation`, and `World::reorder`, which puts a
component's entities in a given order without running any hooks.

## Restoring and resuming

`Checkpoint::restore(&mut app)` puts a checkpoint into an app whose engine and static scene were
built as the run's were (the same plugins, systems and statics, spawned the same way). It:

- despawns what the run did not have at that tick (what broke since, its pieces);
- takes on the run's entity ids; ids the run had in use that the checkpoint keeps nothing of
  (what is only looked at, as a piece's mesh) stay in use with nothing on them;
- puts every body, static, breakable and joint back under its own id, spawning what is missing;
- puts each kind back in the run's walk order;
- sets the clock, rate, random numbers, settings, warm starts and input log, and forgets any wall
  time owed.

It reports what it despawned, how many ids it kept empty, and any static collider the run had that
this app has not (its scene was not built the same way).

`resume_at(&mut app, tick, &checkpoints)` restores the latest checkpoint at or before `tick` and
runs the rest with `run_to_tick`, the restored input log read as the run read it.
`keep_checkpoints(&mut app, to_tick, every)` steps a run and keeps a checkpoint every `every`
ticks; whatever else steps with the ticks (a `Baker`) goes on as it would.

To branch a new take, restore a checkpoint with other inputs after it:
`checkpoint.set_inputs(log)` before restoring, or record into the restored app's `InputLog`.

## The input log

`take::InputLog` is a resource of inputs by tick: each a tick, a kind the game names
(`"launch"`, `"player.jump"`) and whatever bytes it needs. A game records into it, a script its
events ahead of time and a player's play as it comes in:

```rust
log.record(700, "launch", data);
```

Systems in the fixed stages read the inputs of the tick being stepped, never the frame's:

```rust
fn play_inputs(clock: Res<SimClock>, log: Res<InputLog>, mut bodies: Query<&mut RigidBody>) {
    for data in log.kind_at(clock.tick(), "launch") {
        // ...
    }
}
```

So a run stepped again from a checkpoint, with the same log, sees the same inputs at the same
ticks. `InputLog::to_bytes` gives the log as bytes for a take's fingerprint.

## Files

A checkpoint is its own file, never inside the playback cache. `Checkpoint::write` and `read`,
`to_bytes` and `from_bytes`. The layout is in `src/take/checkpoint.rs`: `"MIRACHKP"`, the format
version, the solver version (`take::SOLVER_VERSION`), then the parts above, little-endian, floats
by their bits. A reader refuses another magic, another format version, another solver version,
and a file cut short or with bytes after its end.

Several checkpoints go in one file with `write_all` and `read_all` (`"MIRACHKS"`). A take's are
kept beside it: `checkpoints_path("shot.take")` is `shot.checkpoints`.

## Tests

```sh
cargo test --test take_checkpoints
cargo test -p mira --lib checkpoint
```

The scene, at 240 Hz: a ground, a stack of four boxes, a pane of glass standing on its own, a
stone block that breaks, three balls sent off by inputs in the log (with a little of the run's
random numbers in each), a pendulum on a motored joint, and two boxes welded together.

| Test | What it shows |
| --- | --- |
| `a_restart_from_a_checkpoint_is_the_run_bit_for_bit` | Checkpoint at 600, through a file, into a fresh app: at 1,200 every body's place, turn and velocities are the uninterrupted run's, bit for bit; the pane shattered, its shards went, the block broke and its pieces took the shards' ids; same ids, same random numbers |
| `restarts_mid_contact_asleep_and_mid_break_are_the_run` | The same from 208 (a ball in the stack), 690 (most things asleep) and 815 (shards flying) |
| `a_restart_without_the_warm_starts_goes_another_way` | Restarted at 208 without the warm starts, the run differs: the check above is worth something |
| `a_run_rewound_in_place_goes_on_the_same` | The run at 1,200 restored to its own 600 goes to the same 1,200 again |
| `resume_at_starts_from_the_nearest_earlier_checkpoint` | Checkpoints every 300 ticks, through one file: resuming at 1,000 starts from 900, at 299 from 0, and each is the run |
| `a_checkpoint_with_other_inputs_branches` | Other inputs after the checkpoint make another run |
| `a_restore_walks_bodies_in_the_runs_order` (lib) | Bodies despawned out of order are walked, restored, as the run walked them |

**What "the same" covers.** The same build, on the same machine, in one process, as for the
simulation clock. Nothing here checks that two platforms get the same bits.

## Limits

- Only rigid bodies, their colliders, breakables and pieces, and joints are kept. Wind, vehicles,
  walkers, water, ropes, cloth, soft bodies, ragdolls' own state, blasts and fluids are not: a
  scene with them restores their bodies but not the rest of their state.
- A game's own components are not kept. A body restored under an id this app already has keeps
  the game's components there; one spawned afresh (a piece made after the scene was built) has
  only what the checkpoint keeps.
- Hierarchy (`Parent`) is not kept. Bodies must be roots anyway; a static collider under a parent
  keeps the parent this app gave it.
- A body with a collider of triangles or of worked-out ground can't be kept (`capture` says so).
- What the last step found (`PhysicsWorld::contacts`, `sensor_overlaps`, `colliders`) is not
  kept: it is made again by the next step. A ray cast or an overlap query made before the first
  step after a restore finds nothing.
- The solver step counter (`PhysicsWorld::steps`) starts again at 0.
- Waiting events are not kept. Restore into a fresh app, or expect none.
- How things look (a piece's mesh, a breakable's plain look, dust) is not kept.
