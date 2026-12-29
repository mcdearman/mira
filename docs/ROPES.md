# Ropes and chains

`mira.Rope` makes its entity a rope, a chain or a cable: a line of points a few thicknesses
apart, held by links that only pull, so it hangs, swings, lies on the ground, drapes over what
it falls on and streams out in the wind. It is among the [features](FEATURES.md) that work as
they come, wherever physics is (`PhysicsPlugin`), and is made of the same points and
constraints as everything else that bends ([SOFT.md](SOFT.md)).

## Adding one

In the editor, press Place, then Rope or Chain. Each hangs three metres down from where it is
put, which is three and a half metres up; the rope has a kilogram weight on its end, so it
swings when something bumps it. In a script:

```
let rope = M.place sys "Rope" (Vec3 0.0 0.0 0.0)
```

In Rust:

```rust
// Hanging from where its entity is.
commands.spawn((Transform::from_xyz(0.0, 4.0, 0.0), Rope::default()));
// A crate on the end of it, tied by the middle of its top.
commands.spawn(Rope {
    length: 2.5,
    start: RopeEnd::World(Vec3::new(0.0, 6.0, 0.0)),
    end: RopeEnd::On { entity: crate_entity, local: Vec3::Y * 0.25 },
    ..Rope::default()
});
// Two bodies tied together, no more than four metres apart.
commands.spawn(Rope::between(boat, buoy, 4.0));
```

It brings its own look, a child entity that is not saved with the scene; the rope's settings
are.

## Its ends

Each of `start` and `end` is a `mira.RopeEnd`:

| End | What it is tied to |
|---|---|
| `Free` | Nothing: it goes where it is pulled |
| `Here(local)` | A spot in the rope's own entity's space, so it goes where its entity goes (the default `start`) |
| `World(at)` | A place in the world |
| `On { entity, local }` | A spot on another entity, in its own space |

A rope tied on a dynamic body pulls it and is pulled by it, both ways and with the body's mass
and how hard it is to turn: a crate swings on it, turns as it swings, and hangs still at the
rope's length; two bodies tied together are held no further apart than the rope is long. On
anything else (a wall, a kinematic hook, a person who walks) the end goes where that goes.
Tied by one end only, it hangs down from it; tied by both, it is laid between them in a V as long
as it is, and settles. Tied to nothing, it is laid along its entity's X and falls.

Measured from an end that doesn't give, no point of it is ever further away than the rope between
them, so a long rope with a heavy load holds its length: 25 metres of rope holding a fifth of a
tonne hangs within a few centimetres of 25 metres, as hemp does.

## Settings

| Setting | What it is | As it comes |
|---|---|---|
| `length`, `thickness` | Metres; a chain's thickness is how wide each link is | 3, 0.012 |
| `mass` | Kilograms a metre: hemp as thick as a thumb 0.1, chain of 8 mm wire 1.4, 10 mm steel cable 0.4 | 0.1 |
| `stretch` | How far a metre of it gives under a newton's pull, in metres: hemp 2e-6, climbing rope 3e-5 | 2e-6 |
| `bend` | 0 bends freely (rope, chain) to 1 keeps its line; a steel cable is 0.9 | 0.05 |
| `links` | How many links it is made of; 0 works it out from its length and thickness (at most 160) | 0 |
| `weight` | Kilograms on its end, drawn as an iron ball | 0 |
| `friction` | How much it holds on to what it lies on | 0.6 |
| `look`, `color` | `Rope`, `Chain` or `Cable`, and its colour | rope, hemp |

`Rope::chain()` and `Rope::cable()` are the others to start from. Changing its length, thickness,
mass, weight or links lays it out again; the rest change as it goes. Settings past reason (no
number, less than nothing, a million links) are taken within reason.

`mira.RopeState` is what it is doing, to be read: where each of its points is in the world, from
its start to its end, and how long it is along them (`stretched`).

## The air

It is dragged by the air as a cylinder is, as the square of how fast the air goes past it, so
it streams out in the day's [wind](WIND.md), stirs in a fan's draught, and is slowed a little
as it swings in still air.

## At rest

A rope that has been still for two seconds, in still air, with nothing near it moving or come or
gone and nothing it is tied to moved, is let be and costs nothing to speak of until one of those
changes.

## What it costs

Measured in release with `cargo test --release -p mira --lib -- --ignored what_a_rope_costs`, on
a machine shared with other builds:

| Rope | Points | Substeps | Each step | At rest |
|---|---|---|---|---|
| 3 m of rope with a weight | 33 | 21 | 20 µs | 0.5 µs |
| 3 m of chain | 26 | 20 | 15 µs | 0.4 µs |
| 25 m of rope holding 50 kg | 161 | 40 | 250 µs | (it never quite stops) |

Dozens of ropes cost a frame little; a long one costs as its links do, and its links are at most
160.

## What it doesn't do yet

- A rope doesn't collide with what it is tied to, so a rope tied to the top of a crate passes
  through the crate if it falls down its side.
- The weight on its end collides as the rope does, as a point as thick as the rope.
- A body tied on that is under another entity is moved in that entity's space, but a body under
  a moving one may lag.
- It doesn't collide with itself, or with other ropes.
