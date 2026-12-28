# Noise

[`mira::noise`](../src/noise.rs) is what land, rock, clouds and grass are made from when nobody
draws them: numbers that look like chance, change smoothly from place to place, and are always the
same for the same place and seed, on every machine (`gullies` but for its last digits). A saved
seed is a saved world.

```rust
use mira::{glam::{DVec2, DVec3, Vec2, Vec3}, noise::*};
```

Most take a place and a `seed`. Those on the plane, but for `nearest2` and `gullies`, also take a
`period`: what is made repeats after so many units and so tiles without a seam. 0 never repeats. One unit is about the size of the
largest thing in it, so divide a place in metres by how large you want things to be.

Those on the plane, but for `cells2`, take a `DVec2` as well as a `Vec2`, for a world so large that 32
bits are too coarse for it: from some tens of kilometres out for fine things, and on any planet.

| | It looks like | Good for |
|---|---|---|
| [`gradient2`, `gradient3`](#gradient2-gradient3) | Soft blobs, all of a size | Slow changes, bending other noise |
| [`fractal2`, `fractal3`](#fractal2-fractal3) | Hills with hills on them | Land, clouds, stains, almost everything |
| [`ridged2`](#ridged2) | Sharp crests and round valleys | Mountains, veins, cracks |
| [`rolling`, `far3`](#rolling-far3) | The same as `fractal2` and `fractal3` | Planets, and land made coarser far off |
| [`cells2`](#cells2) | Pebbles, or a dried lake bed | Stones, scales, cobbles, froth |
| [`nearest2`](#nearest2) | A place scattered in each square | Trees, rocks, plates of rock |
| [`gullies`](#gullies) | Channels that run downhill | Rain-worn slopes |
| [`hash2`, `hash3`, `unit`](#hash2-hash3-unit) | Snow on a screen | A number for each thing |
| [`Dice`](#dice) | | Choosing, one thing after another |

## gradient2, gradient3

Soft light and dark blobs, one or so to a unit, about -1 to 1, on the plane or in space. By itself
it is smooth and dull; it is what the rest are built from. Use it to vary something slowly, or to
push the place that another noise is asked for, which takes the regularity out of it.

```rust
let damp = 0.5 + 0.5 * gradient2(at / 40.0, 0, seed);
let bend = Vec2::new(gradient2(p, 0, 1), gradient2(p, 0, 2)) * 0.5;
let swirled = fractal2(p + bend, 0, 5, 0.5, seed);
```

## fractal2, fractal3

The same with finer and finer copies on top (`octaves` of them, each twice as fine and `gain` times as
strong), about -1 to 1. A `gain` of 0.5 is land; 0.6 is rough, 0.4 is smooth. Each octave costs as
much as the first, so ask for no more than will be seen. In space, `fractal3` covers a ball or a
boulder with no seam.

```rust
let height = 30.0 * fractal2(at / 400.0, 0, 6, 0.5, seed);
let cloud = smoothstep(0.05, 0.4, fractal2(at / 1_500.0, 0, 7, 0.52, seed));
let stain = fractal3(on_the_ball * 3.0, 4, 0.5, seed);
```

## ridged2

Sharp ridges where the noise passes nought, 0 to 1, with fine ones only high on the wide ones, as
weather leaves them. Mountains when it is height; veins and cracks when only its top is kept.

```rust
let mountains = 900.0 * ridged2(at / 2_500.0, 0, 7, 0.5, seed);
let vein = smoothstep(0.86, 0.94, ridged2(p * 4.0, 4, 3, 0.5, seed));
```

## rolling, far3

`fractal2` and `fractal3` for a place in metres, however far out, with the size of the longest wave
beside it. `cell` is how far apart the places are that are asked for, and waves too short to be shown
at that are left out, so land seen from far off can be made of few points without glittering. `seen`
says how much of a wave is kept, for detail of your own.

```rust
let height = 400.0 * rolling(at, 3_000.0, 9, 0.5, cell, seed);
let country = far3(on_the_globe * RADIUS, 900_000.0, 12, 0.5, cell, seed);
```

## cells2

One point in each square, and for a place: how far the nearest point is, how far the next, and a
number of the nearest's own. The first alone gives round pebbles; the second less the first is nought
along the borders between cells, so it draws cracks and mortar; the number colours each cell.

```rust
let (near, next, whose) = cells2(p * 8.0, 8, seed);
let pebble = 1.0 - smoothstep(0.0, 0.6, near);
let (mortar, shade) = (smoothstep(0.08, 0.02, next - near), 0.8 + 0.2 * unit(whose));
```

## nearest2

The same, but it says which way and how far the nearest point is, which stays out of its square's corners. Go
through the squares of a field and each gives a place for one thing, no two of them close; or let
each place in a cell take the height at the cell's own point, and the land is in plates.

```rust
let middle = square.as_vec2() + 0.5;
let (to, _, whose) = nearest2(middle, seed);
let trunk = middle + to;
let tall = 4.0 + 5.0 * unit(whose);
let (to, _, _) = nearest2(at / 12.0, seed);
let plate = height_at(at + to * 12.0);
```

## gullies

Channels cut down a slope. `across` lies across the way the ground falls, and is as long as it is
steep, so level ground has none. It answers how high (-1 to 1) and how that changes over the plane,
which is enough to add another, finer layer that runs into the first.

```rust
let across = Vec2::new(-slope.y, slope.x);
let (cut, lean) = gullies(at / 30.0, across, seed);
let worn = height + cut * 4.0 * slope.length().min(1.0);
```

## hash2, hash3, unit

A whole number for each square or cube, that tells nothing of its neighbour's, and `unit`, which
makes one from nought up to one of it. For what belongs to one thing and not to a place between:
which kind, which way it is turned, whether it is there.

```rust
let h = hash2(square, seed);
if unit(h) < 0.3 { plant(square, unit(mix(h)) * std::f32::consts::TAU); }
```

## Dice

Numbers one after another, the same ones for the same seed: for choosing in order, when a thing has no
place of its own.

```rust
let mut dice = Dice::new(seed);
let (floors, wide) = (2 + dice.roll() % 5, dice.between(6.0, 14.0));
```

## With them

`smoothstep(low, high, x)` turns a soft noise into a thing with an edge, and `lerp` goes part of the
way from one number to another. `on_every_core` shares work out among the cores, a row of a picture
each, say, and gives the answers in order. It comes back when all is done, so call it from a thread
in the background and not from a system. It leaves one core for the game's own frame;
`leave_cores(0)`, said once at the start, has a game that shows nothing until everything is made
ready the sooner.

Noise costs: a `gradient2` is some 40 to 60 nanoseconds, so a square picture 1,024 across with six
octaves takes a core about a third of a second. Make it once and keep it.
