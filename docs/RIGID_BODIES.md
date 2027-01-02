# Rigid bodies on the simulation clock

Milestone 2 of the simulation roadmap: connect rigid bodies to the scene. Bodies step once a tick
(`docs/SIMULATION_CLOCK.md`), each `Transform` has one owner at each moment of a frame, and
free fall, a settling stack and a moving platform are checked headless against known answers.

## The backend: Mira's own

Mira keeps its own rigid-body solver (`src/physics/mod.rs`, `step` in set `physics::STEP`). It
already has everything the roadmap asks for at this stage:

| Needed | Where |
| --- | --- |
| Static, kinematic and dynamic bodies | a `Collider` with no body is static; `RigidBody::dynamic()`, `kinematic()`, `animated()` |
| Simple colliders | `Shape::Sphere`, `Cuboid`, `Capsule`, `HalfSpace` (ground), `Convex`, `TriMesh`, `Field`; `Collider::compound` |
| Mass and inertia | `RigidBody::mass`, or worked out from the collider's volume and `density` (kg/m³) |
| Friction, restitution | `Collider::friction` (default 0.6, pairs take the geometric mean), `restitution` (default 0.1, pairs take the larger) |
| Joints | `JointKind::Ball`, `Hinge`, `Distance`, `Fixed`, `Socket`, with `JointMotor` |
| Collision filters | `Collider::with_layers(layers, mask)`; joined bodies don't collide |
| Contact events | `PhysicsWorld::contacts` each tick, and the `mira.Contact` plugin event |

Rapier was not brought in. The solver above is what ropes, cloth, jelly, ragdolls, breakables,
blasts, vehicles, walkers and water are built on, and all of them, their tests and their Idyll
bindings would have to move with it, for no ability this milestone needs. The case for a change
would be cross-platform bit-for-bit determinism (Rapier's `enhanced-determinism`), which Mira's
solver does not promise: see "What the same means" below.

## Units

Inside the engine everything is in metres, kilograms, seconds and radians, with +Y up and
gravity (-9.81 m/s² by default, `PhysicsSettings::gravity`) along -Y.

At import:

- **glTF** (`render/gltf_scene.rs`) is metres and +Y up by its own spec, so nothing is converted.
  Node transforms are kept as they are, so a file that scales itself (Blender's armature node,
  ×0.01 and a quarter turn about X) is honoured through the hierarchy.
- **BVH** motion (`render/bvh.rs`) is kept in the file's units. An import through MCP or the
  remote API with no rig to go onto scales a skeleton taller than 3 units to 1.75 m
  (`remote.rs`). Retargeting scales the hips' travel by the ratio of rest hip heights.
- **Walker models** are sized by leg length (`walker/look.rs`), whatever units they came in.
- There is no OBJ, FBX, USD or Alembic importer yet; each should convert to metres and +Y up
  where it reads the file, and record the factor it used.

## Who writes each transform

A frame runs its ticks, then `Update`, then `PostUpdate` (`docs/SIMULATION_CLOCK.md`). Within a
tick, and between ticks, each pose has one writer:

| When | Writer | Writes | Reads |
| --- | --- | --- | --- |
| Before the step, in `FixedUpdate` set `physics::TARGETS` | animation, scripts, the game | `KinematicTarget` of kinematic bodies | the tick (`SimClock::tick`) |
| The step (`physics::STEP`) | the solver | `Transform` and velocities of every kinematic and dynamic body | targets, forces, colliders, statics' `GlobalTransform` |
| `FixedLast` | `record_simulated_transforms` | `Interpolate` steps (the last two ticks) | `Transform` |
| `PostUpdate`: `interpolate_transforms`, `propagate_transforms` | drawing | `Interpolate::shown` and `GlobalTransform` only | `Interpolate` steps, `Transform` |
| Headless, before each tick: `Stage::Settle` | `settle_transforms` | `GlobalTransform` from `Transform`, nothing blended | `Transform` |

- **Animation supplies kinematic targets before the tick.** Put a `KinematicTarget` (a world
  position and rotation) on a kinematic body and set it in a system `.in_set(physics::TARGETS)`.
  The step moves the body exactly there by the end of the tick, and gives it the velocity and spin
  that took it there (`(target - pose) / dt`), so what it pushes or carries is pushed as hard as it
  was hit. A target left as it is holds the body still. A `RigidBody::animated()` body moved by
  writing its `Transform` still works as before (its velocity is measured, smoothed, and it has
  no spin); a `KinematicTarget` takes precedence over that.
- **Physics supplies dynamic poses after the tick.** The step writes each dynamic and kinematic
  body's `Transform`. A body under a `Parent` is moved in the world and written back in its
  parent's space (world to parent, through the parent's `GlobalTransform` as last worked out),
  before anything propagates children. A body whose parent has not been placed yet waits a tick.
- **Drawing writes only presentation data.** `Interpolate` no longer touches `Transform`: the
  blend of the last two ticks is kept in `Interpolate::shown()` and drawn into `GlobalTransform`,
  and what hangs under the entity is drawn with it. `Transform` stays the pose the last tick
  left, for the game, scripts, saves, rewinds and the next tick to read. What draws a root itself
  reads `Interpolate::drawn(transform, interpolate)` (the walkers' feet, reaching arms and the
  Field Trip camera do). A write to an interpolated entity's `Transform` from outside the ticks
  is still put back before the next tick, as it was; root motion and walker height use
  `Interpolate::shift` and `turn`, which now move the shown pose too.
- **An animated object that becomes dynamic keeps its release pose and velocity.**
  `RigidBody::release()` makes a kinematic body dynamic from the next tick, starting from the
  pose the last tick left it in, with the velocity and spin its target gave it. (One moved by its
  `Transform` keeps only its measured velocity.) Ragdolls made from a walker (`go_down`) already
  take each part's velocity from the walker's last two ticks.
- **A sleeper moved by something animated wakes.** A body asleep on or against a kinematic body
  that moves now stays awake from that tick: before, a crate asleep on a platform that slid
  sideways was woken and fell straight back asleep, as the wake gave it no weight on the platform
  for friction to carry it by.

## Waking together

A sleeping body costs nothing: its contacts with what else is at rest (the ground, the crate
it sits on, another sleeper) are not looked for. When something moving touches a sleeper, the
step now wakes, at once and with its weight, every sleeper it rests in with: the board under a
weight, the whole stack a crate lands on. Those are found by the pairs of resting things the
broad phase saw overlapping this tick. Their contacts with what they lie on are then looked for
in the same tick, so nothing woken is pushed into what holds it up, and each stays awake until it
has been still for 0.6 s again. Before, a sleeper woken by a touch had nothing under it for that
tick: a board a 50 kg crate landed on went 2.4 cm down through the ground and slept again there.

Tests (in `src/physics/tests.rs`, at 60 ticks a second):
`what_is_woken_by_a_weight_landing_on_it_is_held_by_the_ground` (a woken board sinks no more
than 5 mm: it sinks 0.75 mm, against 2.4 cm before), and
`a_weight_on_a_sleeping_stack_wakes_the_stack_together` (no crate of a sleeping stack hit from
above is pushed more than 5 mm into the one below, and a stack beside it that nothing touched
sleeps on, unmoved; the stack sinks at most 0.75 mm, against 5.4 mm before).

## Tests

```sh
cargo test --test rigid_bodies    # no window, GPU or assets
```

Every test runs at **240 ticks a second** (dt = 1/240 s) with the solver's default settings:
**12 passes a step**, contact margin **2 cm**, push-out at most 5 m/s, friction 0.6,
restitution 0.1, density 1000 kg/m³, gravity -9.81 m/s². Free fall and the released body use no
damping; the rest use the defaults (linear 0.02, angular 0.05 a second).

| Test | What it shows | Tolerance |
| --- | --- | --- |
| `free_fall_matches_the_analytic_answer` | a ball dropped from 100 m after 1, 2 and 3 s: y against the step's own sum y₀ + g·dt²·n(n+1)/2, v against g·t, and y against the exact y₀ + g·t²/2 | 2 mm of the sum (f32 over 720 steps); 1 mm/s; the semi-implicit Euler lag g·dt·t/2 (2 cm at 1 s) + 1 mm; no sideways motion at all |
| `a_stack_settles_on_the_floor` | four 0.5 m crates put down 2 mm apart on the ground, after 5 s | each within 2.5 cm of resting on the one below, 1 cm of the column sideways (the top one drifts about 6 mm), under 1° turned, asleep or under 1 cm/s |
| `a_moving_platform_carries_a_body` | a crate asleep on a platform that speeds up to 1 m/s (1 m/s², under μg) and goes 1.5 m | carried as far as the platform to 1 cm, at its speed to 1 cm/s, height kept to 2.5 mm; the platform ends on its target to 0.1 mm |
| `a_lifting_platform_raises_a_body` | the same, lifting at up to 0.5 m/s, 0.75 m | 1 cm |
| `a_kinematic_body_ends_each_tick_on_its_target` | a target moving at (3, 0, 1) m/s and turning 2 rad/s | pose 1e-5 m, 1e-5 rad; velocities 1e-3 |
| `a_released_body_keeps_its_pose_and_velocity` | released after 60 ticks, then one free tick | velocity and spin 1e-3; first free step from the release pose 1e-4 m |
| `a_parented_body_falls_in_the_world` | a ball under a parent turned a quarter round falls as a root ball does | 1 mm |
| `drawing_writes_only_what_is_drawn` | 40 frames a second over 60 ticks: `Transform` is the last tick's pose exactly, `GlobalTransform` between the last two | exact; 1e-6 m |

**What the same means.** As in milestone 1: the same build, on the same machine, in one process.
The solver keeps warm starts in `HashMap`s and gathers bodies in query order; nothing here checks
that another platform or compiler gets the same bits.

## Gaps left for later changes

- Idyll scripts and native plugins can read only `mira.Transform`, not `GlobalTransform`, so a
  script camera that follows an interpolated car now follows its simulated pose. At a display
  rate equal to the tick rate that is the same; at others it steps a little. Exporting the drawn
  pose to scripts is the fix.
- Root motion on a dynamic body is a teleport, not a velocity. Breakables let go from a kinematic
  or animated body lose its velocity (only a dynamic body's is passed to the pieces). A plugin's
  `set_body` replaces the whole body, keeping only its linear velocity.
- Editor, MCP and remote writes to an interpolated entity's `Transform` are put back before the
  next tick unless `Interpolate::reset` is called; they should reset it themselves.
- `nav::navigate` and `actor::perform` still move by frame time (another change moves them onto
  ticks).
