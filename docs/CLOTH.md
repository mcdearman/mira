# Cloth

`mira.Cloth` makes its entity a sheet of cloth: points a few centimetres apart in a grid, held
together by threads along each edge and across each fold, pushed by the air on each face as a
flat plate is, and lying on, draping over and sliding along whatever is solid. It is among the
[features](FEATURES.md) that work as they come, wherever physics is (`PhysicsPlugin`), and is
made of the same points and constraints as everything else that bends ([SOFT.md](SOFT.md)).

## Adding one

In the editor, press Place, then one of:

| Feature | What it is |
|---|---|
| Flag | A flag a metre and a half across on a five-metre pole: it flies out in the day's wind and hangs still down its pole when there is none. The pole is solid |
| Curtain | A heavy curtain held along its top, 2.3 metres up: it sways in a draught and is pushed aside by whoever walks through it |
| Sheet | A bedsheet two metres square, 1.6 metres up, that falls and drapes over whatever is under it |

In a script:

```
let flag = M.place sys "Flag" (Vec3 0.0 0.0 0.0)
```

In Rust:

```rust
commands.spawn((Transform::from_xyz(0.0, 0.0, 0.0), Cloth::flag()));
// A cape on someone: held along its top to them, wherever they go.
commands.spawn((Transform::from_xyz(0.0, 1.45, 0.12), Cloth { width: 0.6, height: 1.0, on: Some(person), ..Cloth::default() }));
```

It brings its own look, and a pole if it is flown from one: children of its entity that are not
saved with the scene. Its settings are, and so is the pole's collider, which it brings where its
entity has none.

## How it lies, and what holds it

As it comes it hangs down from its entity's place: its top edge along its entity's X axis, its
front facing +Z. With `flat` it starts lying level with its middle at its entity's place,
to fall. Flown from a pole, it is beside the pole from the top down.

`held` says which of its points are held: `Free` (none), `Top` (all along its top edge),
`Corners` (its top two), `Pole` (the edge along its pole) or `Points` (those nearest the
places given, each as a fraction of the way across and down). They are held in its own entity's
space, or in that of the entity `on` names, and go wherever that goes: a curtain on a rail that
slides goes with the rail, a cape follows whoever wears it. On a dynamic body, the cloth's weight
pulls the body too. Held to what is gone, it falls.

## Settings

| Setting | What it is | As it comes |
|---|---|---|
| `width`, `height` | Metres | 1.5, 1 |
| `spacing` | How far apart its points are, in metres (at most 64 across or down) | 0.07 |
| `mass` | Kilograms a square metre: silk 0.05, cotton 0.15, velvet 0.3, canvas 0.4 | 0.15 |
| `stretch`, `bend` | Compliances, metres a newton: how easily its threads stretch and it folds. Silk folds as 0.2 does, cotton 0.05, canvas 0.005 | 1e-6, 0.05 |
| `lift` | How much the air pushes it, about 1 for cloth | 1 |
| `thickness` | How far it keeps off what it lies on | 0.004 |
| `friction` | How much it holds on to what it lies on | 0.5 |
| `color`, `double_sided` | Its colour, and whether its back is drawn too | linen, yes |
| `held`, `on`, `flat` | What holds it, and how it lies (above) | its top, its own entity |
| `pole` | How tall a pole to bring, for one held by its pole | 0 (5 for a flag) |
| `self_collide` | Whether it is kept off itself (below) | no (yes for a curtain and a sheet) |

Changing its size, spacing, mass, thickness, what holds it or how it lies lays it out again;
the rest change as it goes. Settings past reason are taken within reason.

`mira.ClothState` is what it is doing, to be read: where each point is in the world, row by row
from its top, and how many it has across and down.

Woven cloth is pulled out of square far more easily than it is stretched, which is how it drapes
and folds: the threads across each square of it give more than those along it. No cloth is quite
flat, either: it is laid a few millimetres off flat, so that it folds as it hangs and falls
instead of staying in its own plane.

## Kept off itself

With `self_collide`, each point is kept most of a grid's width from every point that is not next
to it, found by sorting them into cells each step. That keeps a sheet folded on itself, or
falling in a heap, from passing through itself; one layer lies on another a few centimetres
apart.

## The air

Each face is pushed as a flat plate is by the air going past it, the day's [wind](WIND.md) and
any fan, so a flag flies out and ripples in its gusts, a curtain bellies in a draught, and
cloth is slowed as it falls.

## At rest

Cloth that has been still for two seconds, in still air, with nothing near it moving or come or
gone and what holds it where it was, is let be and costs next to nothing until one of those
changes: a sheet on a table lies there for free until the table is taken away or the wind gets up.

## What it costs

Measured in release with `cargo test --release -p mira --lib -- --ignored what_a_cloth_costs`, on
a machine that four other builds were sharing, so they are high:

| Cloth | Points | Each step | At rest |
|---|---|---|---|
| The flag, 1.5 m by 1 m at 8 cm, in a 6 m/s wind | 247 | 0.4 to 0.6 ms | (never, in a wind) |
| The same at 7 cm | 330 | 0.6 to 0.8 ms | |
| The same kept off itself | 330 | 0.9 ms | |
| The sheet, 2 m square, kept off itself | 900 | 2.9 ms | 7 µs |

Each step is twelve substeps, and almost all of it is the core's work on each point and thread in
each substep (about a thousand instructions a point a substep): a dozen flags blowing in a wind
are about what a frame can spare. A wider spacing costs as the square of it less.

## What it doesn't do yet

- It is kept off itself point by point, not face by face: a thin thing can still pass between
  its points, and a fold is a few centimetres thick.
- It doesn't tear.
- A sail or a parachute pulls on what it is held to by the air on it only as far as its points
  do: there is no lift on what it is held to beyond that.
