# Soft bodies

`mira.SoftBody` makes its entity something that squashes, wobbles and springs back: a jelly, a
cushion, a ball, or a game's own model. It is among the [features](FEATURES.md) that work as they
come, wherever physics is (`PhysicsPlugin`). It is made of points held together by the
[soft core](SOFT.md), stepped after the rigid bodies.

| Feature | What it is |
|---|---|
| Jelly | A 40 cm cube of green jelly (67 kg, as that much jelly weighs) that wobbles when it is knocked and squashes under what is put on it |
| Ball | A football: 22 cm, 430 g, blown hard; it bounces, rolls and can be kicked about |
| Beach ball | A big light ball that bounces softly and goes with the wind |
| Cushion | A metre square of foam 20 cm deep that a crate or someone sinks into |

## Adding one

In the editor, press Place, then Jelly. In a script:

```
let jelly = M.place sys "Jelly" (Vec3 0.0 0.0 0.0)
```

In Rust or a scene, its component, by name: `"mira.SoftBody": {}` is the jelly.

```rust
commands.spawn((Transform::from_xyz(0.0, 0.11, 0.0), SoftBody::ball()));
commands.spawn((Transform::from_xyz(2.0, 0.1, 0.0), SoftBody { mass: 12.0, ..SoftBody::cushion() }));
```

## What it is made as

| `shape` | Made of | Like |
|---|---|---|
| `Ball` | A skin of linked points round a sphere of its `size` (an egg, if the sizes differ), kept full by its air | A football, a beach ball, a balloon |
| `Block` | A grid of points as big as its `size`, each cube of them cut into five tetrahedra that keep their volume, every edge a link | Jelly, a cushion, a mattress |
| `Mesh` | The entity's own mesh: points where its vertices are and across its bigger faces, no more than 400, kept in their shape as a whole by shape matching (Müller et al. 2005) | A game's own model that squashes. With no mesh it is a block |

| Setting | What it is | Jelly | Ball | Cushion |
|---|---|---|---|---|
| `size` | How wide, high and deep it is at rest, metres. A mesh is as big as it is made | 0.4 | 0.22 | 1 × 0.2 × 1 |
| `mass` | Kilograms | 67 | 0.43 | 4 |
| `stiffness` | How hard it is to squash, in pascals (Young's modulus). For a ball, its skin's (taken as 2 mm thick) | 30 000 | 500 million | 15 000 |
| `damping` | How quickly a wobble dies away, a second. It doesn't slow falling, sliding or a ball rolling | 4 | 0.6 | 30 |
| `plasticity` | How much of a dent it keeps, 0 to 1; a ball always springs back | 0 | 0 | 0 |
| `pressure` | How hard a ball is blown up, kilopascals over the air's | | 70 | |
| `friction` | How much it holds on to what it slides over | 0.7 | 0.6 | 0.8 |
| `color`, `roughness`, `see_through` | Its look while it has no mesh of its own | green, 0.12, 0.7 | | |

Every setting is taken within reason: no number is the shape's own default, and what is past
reason is the most there may be. A block that is light for its size (mostly air, as foam is)
squashes all round more easily than a dense one (jelly keeps its volume). A ball's `pressure`
sets how hard its air keeps its volume and how stiffly its skin bends: a ball at 0 kPa is flat,
squashes where it lands and bounces low.

`mira.SoftBodyState`, which scenes don't keep, says how it is doing: `squash`, how far the point
furthest out of its place in its shape is from it, as a part of its size, and `speed`, metres a
second.

## How it behaves

- It falls, rolls and comes to rest on whatever is solid: the ground, land (worked-out fields),
  meshes and rigid bodies.
- Its entity's place follows the middle of its mass, and its turn the way it has turned as a
  whole, so what is under it in the scene goes with it. Moved or turned by hand (in the editor,
  by a script), all of it goes there, at rest.
- Put down in something (half in the ground, in a wall), it is eased out before it moves:
  moved out as a whole, then pushed out and pulled back into shape a few times over, so that it
  isn't flung.
- It has no body or collider of its own. Rigid bodies are pushed by its points and it by them,
  both ways at once inside each step: a crate dropped on a cushion sinks into it and is held up,
  and a heavy body is moved and turned by what it presses on as it presses. What it pushes away
  as it springs back, it pushes less hard than what pushed into it, the more so the more it is
  damped, as foam does: a crate doesn't bounce off a cushion as off a spring.
- Wind pushes on a ball's skin; a beach ball goes with it, a football hardly.

## How it looks

With no mesh of its own, it is drawn by a child entity named "Soft body", not saved, whose mesh
follows its outside with smoothed normals, made again each frame. With a mesh of its own (on the
entity itself), the mesh is copied and the copy is bent and drawn in its place; the mesh it had
is left as it was, scenes save the entity with that mesh, and taking the `SoftBody` off gives it
back. Each vertex of a mesh goes with the point nearest it, turned as the whole has turned.

## What it costs

Measured in release mode on one core of the build machine, a step at 60 Hz, each alone on the
ground (`cargo test --release -p mira --lib -- --ignored a_step_of_each_costs --nocapture`):

| One | Points | Links | Tetrahedra | A step, awake | Drawing it |
|---|---|---|---|---|---|
| Jelly | 125 | 540 | 320 | 340 µs | 2 µs |
| Ball, Beach ball | 162 | 480 (and as many bends) | | 390 µs | 4 µs |
| Cushion | 300 | 1 343 | 810 | 860 µs | 6 µs |
| A mesh of 561 vertices (a sphere, 32 by 16) | 124 | | | 64 µs | 11 µs |

One that has been still for a second, touching nothing that moves, sleeps, and costs next to
nothing until a body that moves comes near it, it is moved by hand, or (for a ball) the wind
picks up: dozens at rest cost no more than a few awake. One holding something up, as a cushion
under a crate, doesn't sleep.

A plain look costs a few more microseconds a frame to draw; an own mesh as much more as it has
vertices. Nothing is stepped where there are no soft bodies.

## What it doesn't do (yet)

- Two soft bodies don't touch each other: one goes through the other.
- Someone walking on a cushion doesn't sink into it: a walker stands on colliders, and a soft body
  has none.
- A football is as hard as the solver gets in its substeps, not as hard as a real one: it gives
  a few centimetres where it lands.
- A crate on a cushion may rock a degree or two as it rests.
- Only a mesh on the entity itself is bent, not one on a child (a model's parts).

## Writing your own

`Soft::add_shape(points, compliance)` keeps any points in the shape they are in now, as a
`ShapeMatch` among a `Soft`'s constraints, and `soft::fit` finds where a set of points is and
how it has turned. `SoftSettings::viscous` damps links and tetrahedra as foam is damped. To push
rigid bodies both ways, give the step bodies made by `soft::view_of` (they carry how easily each
turns), and give each `Push` its `impulse` at its middle, its `turning`, and move and turn the
body by `moved` and `turned`.
