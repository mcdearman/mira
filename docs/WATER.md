# Water

`mira.Lake` is water that works as it comes: a pond, a lake or a sea. Put it down and there is
water there, lying in what is lower than its level. It moves by the wind, one sees through it to
what is really beneath, it mirrors the sky and the shore, things float in it, and whoever wades,
falls or drives in stirs it up. It is among the [features](FEATURES.md) that work as they come,
wherever physics is (`PhysicsPlugin`, which `mira-play` and the editor add).

```sh
cargo run --bin mira-play -- examples/lake
```

[`examples/lake/Lake.idl`](../examples/lake/Lake.idl) is a whole small game to copy: a lake in a
meadow to wade into, crates and buoys that float on it, and a car that goes round through its
shallows. A game that would rather say all of it itself has [the parts it is made
of](#a-sheet-of-water), as the demo game [Parallax](PARALLAX.md) has and `examples/pool` in the
least there is to it.

## Adding one

In the editor, press Place, then Water. In a script:

```
let lake = M.place sys "Water" (Vec3 0.0 0.0 0.0)
```

In Rust, or in a scene file as `"mira.Lake": {}`:

```rust
commands.spawn((Transform::IDENTITY, Lake::default()));
```

`Lake::sea()` is the sea at the height of its entity, and `Lake::pool()` is clear water for walls
of the game's own. [Land](LAND.md) in the style `islands` has a sea by itself.

**Put it down on the bottom.** It stands `deep` metres over the place of its entity, and goes from
there as far as the ground, or a wall, lets it, out to `across`:

- In a hollow of the land, or of a mesh, it fills that to its level, and the ground is its shore.
- On the floor of a basin or a room it fills that from wall to wall, however thin the walls are.
- On level ground, or on a hillside, there is nothing to hold it. There it has a bank of earth put
  up round it, somewhat higher than the water and gentle enough to walk and drive over. On a
  hillside that is a dam on the lower side, so a hollow is the better place. The bank is solid and
  goes with it, and `bank: ""` has none.

What is solid and stays where it is is gone round, and so is what is built in it later, or taken
away. What only the eye sees, with no collider, is not known to be there.

## Settings

| Setting | What it does | As it comes |
|---|---|---|
| `kind` | `lake`, a little green; `clear`, as a spring or a tank is; `sea`, which runs up its shores | `lake` |
| `across` | How far across it may go, in metres, up to 4000. At 0 it is everywhere that is lower, as a sea is, and has no bank | 26 |
| `deep` | How high it stands over the place of its entity, in metres. At 0 its entity is at its level | 0.6 |
| `bank` | What the bank is made of where one is needed, by the names of [`MadeOf`](SURFACES.md); empty for none | `soil` |
| `seed` | Another number, a pond of another outline | 0 |
| `rough` | How rough the wind makes it: 0 for a mirror. A pond has less of the wind than a sea by itself | 1 |
| `clear` | How clear it is: 2 to see twice as far down | 1 |
| `shallow`, `bottomless` | The colour of a white bottom under a metre of it, and the colour where no bottom is seen. At an alpha of 0 they are its kind's own | Its kind's |
| `flows` | Whether it [flows](#water-that-flows): it sloshes, runs out where its bank or wall is broken, rises where a spring feeds it, and is heaped up by what goes through it. A sea does not | `false` |

Its look changes at once, also while the game is paused. How far it goes is worked out on a thread
of its own, in some milliseconds, and what was there stays until then. A scene keeps the settings
and nothing else.

The wind on it is that of the scene's [sky](SKY.md), or a light one where there is none. A game
that sets [`Waves`](#the-wind) itself has its own.

## What it does by itself

- **It bears things up.** A `RigidBody` that is dynamic floats as deep as it is heavy: at a
  `density` of 600, as wood has, six tenths of it are under. It rights itself, bobs and comes to
  rest. What is heavier than water (1000, which is what a body is that says nothing) sinks, slower
  than it would fall. A body with a `mass` of its own goes by that and by the size of its collider.
- **It holds back** whatever goes through it, the more the broader that is.
- **Who wades goes slower** the deeper it is: at a run to the ankles, at a stroll to the waist. Out
  of their depth they are held up with their head over it, and go on where they are steered,
  slowly. From there they come up the side of a pool that is no more than a step over the water;
  where they stand in it no deeper than to the waist they have to jump. That is so for a
  [`mira.Walker`](WALKING.md) and for any other `CharacterController`; what the game asked of
  either is not written over.
- **Vehicles drive through it** and are held back. They are no boats: in deep water they go to the
  bottom, and their engine goes on.
- **All of them stir it**: legs, wheels and hulls heap it up before them and leave a wake, feet and
  wheels throw spray, and what falls in splashes.
- **[Grass](GRASS.md)** does not grow in it, and `mira::ground::at` says of every place how high
  the water stands.

Whatever is in it has a `mira.InWater` for as long as it is, which says how high the water stands
(`level`) and how far under that the lowest of it is (`deep`). That is where a game plugs in what
else water should do: a sound, a light that goes out, an engine that stalls.

```rust
fn stall(mut cars: Query<(&InWater, &mut VehicleControls)>) {
    for (water, mut controls) in &mut cars {
        if water.deep > 1.0 {
            controls.throttle = 0.0;
        }
    }
}
```

`mira::water::at(world, place)` says how high the water stands at a place, and none where there is
none, or only beneath the bed of a lake; where two lakes go over one another, the higher counts.
`mira.LakeState` says whether it is `ready`, its `level`, how deep it is where it is
`deepest`, and whether it was `banked`.

## Water that flows

A `Lake` with `flows: true`, and a `mira.Spring`, are water that moves as water does. It runs
downhill, along a hollow and round what stands in it, pools where the ground is lower, spills over
a dam or out through a gap, and goes on beyond. A flood runs out over dry ground about as fast as
the dam-break of the textbooks has it, and white water is made where it runs fast or falls over a
step.

```sh
cargo run --release -p river
```

[`examples/river`](../examples/river/src/main.rs) is a valley to walk in: a spring high up feeds a
pond held back by a stone dam, a brook spills from the dam's notch and goes down over a fall into a
lake. E throws a log in, which the brook takes down with it; R breaks the dam.

```rust
use mira::water::{Lake, Spring};

// A pond that flows, filled to its level, out to 30 m across.
commands.spawn((Transform::from_xyz(0.0, 0.0, 0.0), Lake { across: 30.0, flows: true, ..Lake::default() }));
// Where a brook rises on the hillside: so many cubic metres a second.
commands.spawn((Transform::from_xyz(0.0, 12.0, -60.0), Spring { rate: 0.8, ..Spring::default() }));
```

| `mira.Spring` | What it does | As it comes |
|---|---|---|
| `rate` | Cubic metres a second: 0.05 is a brook, 1 a stream, 20 a river. Under nought it drains | 0.4 |
| `wide` | How far out from its place it comes up, in metres | 0.8 |
| `reach` | How far it is followed, in metres across, up to 600. Beyond that the water it gives is gone | 70 |
| `kind` | `clear`, `lake` or `muddy` | `clear` |

A spring in a lake that flows feeds that lake. Water that runs out of the stretch of one spring or
lake into that of another goes on there, so a brook comes into the lake below it.

**Everything in it is in it.** What floats is borne up by the water as high as it stands under
each part of it, so it rocks on waves and tilts in rapids. It is carried along at the pace of the
water, and held back as it goes faster or slower than that, so logs go down a brook and a car is
pushed by a flood. Whatever is in the water takes up room in it, as a hull and someone wading do:
the water heaps up before what moves and is left behind it in a wake, and that is what bears it
up. Whoever wades is pushed along by a current, the more the deeper they are in it, and one who is
out of their depth goes with it. `mira.InWater` says how fast the water goes where they are
(`moving`), and so does `mira::water::moving(world, place)`.

**How it is done.** Each lake that flows and each spring has a stretch of ground about it, in
squares of 20 cm and up: as many as make 176 along a side, so that a pond is fine and a long valley
coarser. Each square has its bed, which is the highest of the ground and of what is solid there,
how deep the water is, and how much of it what is in the water takes up; between each two there is
how fast the water goes. These follow the shallow-water equations, as Chentanez and Müller worked
them out for games ("Real-time simulation of large bodies of water with small scale details",
2010): what goes over each side is carried on along the way it goes, the water is pushed from
where it stands higher to where it stands lower, the bed holds it back the more the shallower it
is, and no square gives more than it has, so that no water is made or lost but at a spring or an
edge. Water at rest over a bed of any shape stays at rest. The sheet is drawn as the water stands
each frame, with the wind's waves and the froth carried along by it.

What is built in it or taken away is heeded: break a dam, and what it held goes out. A stretch
that a spring has of its own moves along with the spring.

## A look of your own

`kind`, `shallow`, `bottomless`, `clear` and `rough` go a long way: a swimming pool is `clear` with
a `shallow` of light blue, a moor's tarn is a `bottomless` near black with `clear` at 0.4. Its bank
is of any surface there is, or of the game's own (`App::add_surface`); or put `bank: ""` in a hole
that the game has made itself. For more than that, `Water` below is the sheet itself, with froth,
laps and the net of light to set one by one, and [`Ripples`](#what-touches-it) is there for
whatever else a game has touch the water: a `Lake`'s and the game's own go into the same.

## What it costs a game

Nothing where there is none. What was measured on four cores of a server, as it comes:

| | |
|---|---|
| Working out how far a pond goes, on a background thread | 13 ms, once, and again as it or what is built in it changes |
| The sea, as one goes along by it | 30 ms on a background thread every 16 m |
| On the main thread, standing still | 0.02 ms a frame |
| Bearing up a hundred things that move in it | 0.08 ms a step, and nothing for those that have come to rest |
| Telling the ripples of them | 0.07 ms a frame |

What drawing it costs is [further down](#what-it-costs).

## Not yet

- Swimming: who is out of their depth is held up and goes on, and makes no strokes.
- Water that flows is not deep water's waves: a swell, or the waves a boat leaves on a lake, go no
  faster than the shallows let them, and waves shorter than two squares are the wind's and the
  ripples', for the eye alone.
- A spring is followed only as far as its `reach`, and a lake that flows out to some way beyond its
  bank: what goes out of the last of them is gone. A sea does not flow.
- Water that flows does not fall through the air: over a cliff it is a steep sheet, and no spray is
  thrown up where it lands.
- Boats that plane, and things that drift with the wind.
- A lake a kilometre across is worked out in squares of nine metres, so what is smaller than that
  on its shore is not known to it. What one sees goes by the ground itself, and is right.
- It knows nothing of the blocks of a [voxel world](VOXELS.md), and finds no bottom there.
- A sea put down by hand over a cellar or a tunnel is in there too.

## A sheet of water

What follows is what a `Lake` is made of, for a game that has water of a shape of its own.

```rust
use mira::render::{Ripples, Water, Waves};

commands.spawn((Transform::from_xyz(0.0, 12.0, 0.0), Water::lake(meshes.add(sheet))));
```

`Water` stands in place of a `Mesh3d` and a `Material`. The mesh is level, faces up, and goes on
a little way under the ground at its shores. Where the shore is, how far down one sees and what
colour that gives are found at every pixel from the ground that is there, so the ground needs no
shader of its own and the mesh need not follow the shore closely.

- `Water::clear` is a brook or a tank, `Water::lake` a little green, and `Water::sea` runs up its
  shores. `.colored(shallow, deep, depth)` says it by how it looks: the colour of a white bottom
  under `depth` metres of it, and the colour where no bottom is seen.
- `absorbs` and `scatters` say the same as light does it: what a metre takes of each colour, and
  what it gives back.
- `waves` is how much of the wind there is on it (less for a sheltered pool), `froth` how much
  foam stays, `laps` how far it runs up and back at a shore, in metres of height, and `caustics`
  how bright the net of light on the bottom is.

The red of a vertex's colour is the depth there in metres, nought or less for no water. Only the
ripples go by it, to know where they are thrown back; a mesh that says nothing is a metre deep.

## The wind

```rust
app.insert_resource(Waves { wind: 6.5, toward: Vec2::new(0.9, 0.4), swell: 0.8, swell_length: 46.0, gusts: 0.6 });
```

One wind for all water there is. A wind of 1 m/s hardly breaks a mirror, 4 is a breeze, from 8 on
there are white crests. A swell comes from somewhere else and may be long and high in no wind.

## What touches it

```rust
fn wade(mut ripples: ResMut<Ripples>, walker: Query<(&Transform, &Walker)>) {
    // Every frame, for each thing in the water: where it meets the surface, how wide it is,
    // how far down it reaches, and how it moves.
    ripples.push(shin, 0.09, 0.4, velocity);
    // Once, when something strikes it: how wide, and how fast.
    ripples.splash(landing, 0.35, 6.0);
    // A jet, or a rotor over it. And foam that is only left there.
    ripples.press(under_the_jet, 0.5, 60.0);
    ripples.froth(landing, 0.6, 0.8);
}
```

The heap before a wader, the wake, the rings, and how they come back from a wall are the water's
own doing. Said of a place where there is no water, all this does nothing. At most 48 things
touch it in a frame.

The ripples live on a square about `Ripples::about` (the camera, unless a game names a place, or a
`Lake` has something in it, which is then in the middle),
`cells` squares along a side, `cell` metres each: 384 of 4 cm, about 15 m, unless told. Water
beyond has only the wind's waves. Fourteen seconds after the last touch they are put to sleep,
and cost nothing until the next.

A splash throws drops up as [particles](PARTICLES.md) with a `fall`, which is there for sparks
and gravel as well.

This is for the eye alone. What the water does to a walker, how deep it is and where it can be
swum is said by a `Lake`, or else is the game's to say; Parallax does it in `motion.rs`, `swim.rs`
and `wading.rs`. Physics has a small basin of its own whose surface rises and falls as it is
struck, `WaterSurface`; it knows nothing of this one.

## What it goes with

- Several samples a pixel (`Multisampling`, which is how a game begins), or one. With several, what
  is under the water is copied with one, so where something stands in water its edge there is as
  sharp as with none, and `PostProcess::taa` smooths it. `Multisampling(false)` saves two passes.
- `Passage`: say `Within::Outside` or `Within::Room`, as for anything else.
- `Shifted`, for worlds whose origin moves: waves and ripples stay over the ground they were on.
  Say what touches the water by where it is after the shift.
- Smoke and spray are drawn over the water, haze and shafts of light by how far off it is.
- What it mirrors beyond the sky is only what is on the screen. It has no need of
  `ScreenTracing`.

## What it costs

Nothing when no water is in sight. Otherwise a copy of the picture and its depth, the tiles of
waves, the ripples while something stirs them, the net of light where water is within 45 m, and
then the water's own pixels. `mira-debug passes` tells it as the pass `water`. `caustics: 0.0`
and fewer `cells` are the first things to spare.

## What it does not do

It has no view from under the surface, and no surf that rolls over. The surface is level in its
shape: swell and ripples are seen by how they lean, and do not rise against the horizon. It needs
a camera with perspective. Something seen through the water at the edge of the picture, or
behind a thing that stands in it, is guessed at from what is beside it.
