# Things that break

`mira.Breakable` makes its entity something that breaks: a pane of glass that shatters at a
thrown stone, a crate that bursts into boards when a car hits it or it falls from a roof, a block
of stone that cracks into rubble. It is among the [features](FEATURES.md) that work as they come,
wherever physics is.

| Feature | What it is |
|---|---|
| Glass pane | A pane a metre wide and a metre and a half high, 6 mm thick, held where it stands, that shatters at a knock |
| Crate | A wooden crate of 80 cm, its boards 2.5 cm thick, about 50 kg, that bursts into boards and splinters |
| Wall | A brick wall 3 m long and 2 m high, laid block on block, that a car at 50 km/h goes through |

In the editor, press Place, then one of them. In a script, `M.place sys "Crate" (Vec3 0.0 0.0 0.0)`.
In Rust:

```rust
commands.spawn((Transform::from_xyz(0.0, 0.4, 0.0), Breakable::crate_box()));
commands.spawn((Transform::from_xyz(2.0, 1.0, 0.0), Breakable { stuff: Stuff::Stone, size: Vec3::new(1.0, 0.5, 0.5), ..Default::default() }));
```

It is given what it lacks, and what the entity has already is left as it is: a box collider of its
`size`, a body if it `moves` (one that doesn't stays where it is until it breaks, as glass in a
window does, and its pieces fall), and a plain look of its stuff (wood, rock, sandstone, or dark
glass) while it has no mesh, model or prefab of its own. A collider of its own must be a box
(`mira.Shape` `Cuboid`) or a convex hull (`Convex`), as these are what it can be broken up from.

## When it breaks

Each step, every contact that pushed on it is looked at, and every [blast](BLASTS.md) that reached
it. When one pushed harder than its `strength`, in newton-seconds in that step, it is gone, and in
its place are its pieces. That is about how heavy what hits it is times how fast it comes:

| Stuff | `strength` | Heavy as | For instance |
|---|---|---|---|
| Glass | 1 | 2500 kg/m³ | a stone of 200 g thrown at it at 12 m/s breaks it and goes on through; a ball rolled into it at 1 m/s does not |
| Wood | 300 | 550 kg/m³ | a crate dropped 30 cm holds, and one dropped from 8 m bursts |
| Brick | 700 | 1900 kg/m³ | a car at 50 km/h knocks blocks out of a wall and breaks some |
| Stone | 1500 | 2500 kg/m³ | takes a car going hard, or a blast beside it |

Only pushes count, not weights: a crate of 50 kg on a pane of glass pushes on it 8 N·s each step,
and breaks it. Give a shelf of glass a `strength` over what it holds.

What ran into it goes on through, less what it took to break it: a stone through a window keeps
most of its speed, and a car knocks through a wall. Nothing is made from nothing: the pieces go as
the whole was going, with what of the push it kept, and burst apart a little from where it was
hit, those nearest the hit the most; a blast's push goes to its pieces whole. What rested on it is
woken, and falls.

## Its pieces

The pieces are worked out when it breaks and not before, so a breakable costs nothing until then
but a look at the step's contacts. Points are scattered through its shape, more of them near
where it was hit, and each piece is the part of the shape nearer one point than any other
(a Voronoi cell): a convex body of its own, as heavy as its part of the whole, drawn with the
outside as the whole was and its broken faces paler.

- **Glass** has its points in rings round the hit, so it breaks into shards that point at it,
  each right through the pane.
- **Wood** measures distances along its grain (its longest way) as less, so it splits into long
  splinters. A `hollow` crate breaks wall by wall, into boards.
- **Stone** and **brick** break into chunky rubble.

A piece more than a twelfth of the whole can break again, `again` times, as strong as its
cross-section is to the whole's. New pieces cannot break for 0.15 s, so that they are not broken
again by knocking together as they come apart. Pieces smaller than two litres go after `linger`
seconds, shrinking away over their last; 0 keeps them. A heap of rubble that has stopped moving
is put to sleep all at once.

## Settings

Every one has a default. [`Breakable`](../src/physics/breakable/mod.rs) says what each is in full.

| Setting | What it does | As it comes |
|---|---|---|
| `stuff` | `Glass`, `Wood`, `Stone` or `Brick`: how heavy, how strong, how it breaks and looks | `Stone` |
| `strength` | How hard a push breaks it, in N·s; 0 for its stuff's own | 0 |
| `pieces` | About how many pieces, 2 to 64; 0 for its stuff's own (24, 12, 14, 6) | 0 |
| `again` | How many times its big pieces break again | 1 |
| `linger` | Seconds its small pieces stay; 0 keeps them | 30 |
| `size` | Its box, where it has no collider of its own, in metres | 1 m each way |
| `hollow` | How thick its walls are, for one empty inside; 0 for solid | 0 |
| `moves` | Whether it is given a body that falls | true |
| `plain` | Whether it is drawn plainly while it has no look of its own | true |

`Breakable::pane()`, `crate_box()` and `brick(size)` are three to start from.

## A wall

`mira.Wall` lays a wall at its entity, the middle of its foot there, running along its X: each
block a breakable body of its own, laid half a block over from those below. The blocks sleep
until something comes, so it costs nothing standing; a car knocks blocks out and those above
them fall, and a blast brings it down. Its blocks are laid anew when a scene is loaded, and while
none has moved, they follow the wall where it is put and as its settings say.

| Setting | What it does | As it comes |
|---|---|---|
| `size` | How long, high and thick, in metres | 3 × 2 × 0.25 |
| `stuff` | What its blocks are | `Brick` |
| `block` | How long and high each block is, about: they are made to fit | 0.5 × 0.4 |
| `strength` | How hard a push breaks a block; 0 for its stuff's own | 0 |

`Wall::stone()` is a dry stone wall of bigger blocks. The blocks are bigger than real bricks, so
that a wall is thirty bodies and not a thousand; and the fewer rows, the steadier it stands. A wall
of five rows or fewer, woken all at once, settles by about a centimetre and sleeps again within
a few seconds; one of eight rows creeps a few centimetres and is slow to settle.

## Convex shapes

The pieces are `mira.Shape` `Convex`: a hull of points, the faces between them and their edges.
It meets every other shape (a ball, a capsule, a box, another hull, the ground, land and triangle
meshes), so that pieces lie flat and still on each other and on whatever they fall on. It is any
game's to use for a rock, a barrel or a post: `Shape::convex(ConvexHull::around(&points))`, or
`ConvexHull::cuboid(half)` and `ConvexHull::prism(radius, half_height, sides)`. A hull is best made
about its centre of mass and turned to its axes, as a body turns about its entity's place:
`hull.centred()` gives it so, with where and how it was. A scene keeps a hull as its points.

## What it costs

Measured in release on four cores of a busy server (`cargo test --release -p mira --lib --
--ignored what_breaking_costs --nocapture`):

| | |
|---|---|
| Breaking a crate (15 boards and splinters) | 0.13 to 0.25 ms |
| Breaking a pane (24 shards) | 0.5 ms |
| Breaking a block of stone into 24, or a stone wall 3 m by 2 m in one into 40 | 1 to 1.5 ms |
| Breaking a brick (6) | 0.1 ms |
| A frame with 200 pieces in a heap, settling | 5 to 9 ms |
| The same, with them all asleep | 0.3 ms (the frame alone is 0.03 to 0.1 ms) |

That is with no window, so without the pieces' meshes, which a game that draws makes as well, one
for each piece. A heap of rubble costs while it moves: pieces resting awake on each other are met by their
faces and edges each step. A block's rubble is all asleep within a few seconds; a loose heap of two
hundred, piled two metres high, still has a third of it creeping a little twenty seconds on.

## Not yet

Cracks that spread before it breaks, glass that cracks and stays in its frame, bending metal,
sounds, and pieces cut from a mesh of the game's own (they are cut from its collider).
