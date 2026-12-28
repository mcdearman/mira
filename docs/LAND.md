# Land

`mira.Land` is ground without end. Put it on an entity and there is ground from there to the
horizon, whichever way one goes and however far: solid at once, and drawn in pieces that are made
as one comes to them. It is among the [features](FEATURES.md) that work as they come, wherever
physics is (`PhysicsPlugin`, which `mira-play` and the editor add).

```sh
cargo run --bin mira-play -- examples/land
```

[`examples/land/Land.idl`](../examples/land/Land.idl) is a whole small game to copy: hills, a car
to go over them in, and a camera behind it that keeps above the ground.

## Adding one

In the editor, press Place, then Land. In a script:

```
let land = M.place sys "Land" (Vec3 0.0 0.0 0.0)
```

In Rust, or in a scene file as `"mira.Land": {}`:

```rust
commands.spawn((Transform::IDENTITY, Land::new("mountains")));
```

The height of the entity is the land's own level, and its place is the land's middle. How it is
turned or scaled is not heeded. Round the middle the ground is level, so that what a game has put
there already goes on standing: a clearing, whose size is a setting.

## Settings

A number left at 0 and a name left empty are the style's own, so another style can be tried by its
name alone.

| Setting | What it does | As it comes |
|---|---|---|
| `style` | `hills`, `mountains`, `mesas`, `dunes`, `plains`, `islands`, or one of the game's own | `hills` |
| `seed` | Another number, other land of the same kind | 0 |
| `high` | How far it goes up and down, in metres | The style's: 84 for hills, 520 for mountains |
| `broad` | About how far it is from one hill to the next, in metres | The style's |
| `rough` | How rough it is up close: 0 is smooth | 1 |
| `clearing` | How far from its entity it is level, in metres; past that it rises little by little, over a longer way the higher the land. 0 for none | 24 |
| `far` | How far off it is made, in metres. It goes into the colour of the sky before it ends | 6000 |
| `squares` | How wide the squares are that it is made of near by, in metres | 2 |
| `detail` | How fine it is further off: 2 is squares half as large in the eye, and about four times as many | 1 |
| `level_ground`, `steep_ground`, `other_ground` | What it is made of: where it is level, where it is steep, and what the style puts a third to (worn earth, snow, rubble, a beach) | The style's |

What it is made of goes by the names [`mira.MadeOf`](SURFACES.md) has, a game's own among them, and
five that are only land's: `meadow`, `scree`, `red_scree`, `red_sand` and `dune_sand`.

Change a setting and the land is made again beside what is there, which goes on being stood on and
seen until all of the new is ready. Then the one takes the place of the other, in what is seen and
what is solid at once. What it lands on top of climbs out. A shape or a surface of the game's own that
is added late, or put in the place of another of its name, is taken up in the same way. With no camera
to see it, the new is there at once.

A scene keeps the settings and nothing else, and the land is made again when it is loaded.

## What stands on it

Everything that collides: bodies, [vehicles](VEHICLES.md), characters, rays. It stands on the very
triangles that are drawn near by. Nothing has to be there first, so what is put down or moved a long
way off is on solid ground at once. Below the ground is solid too, so nothing falls through, however
fast it comes.

A car, a person or anything else that stands on the ground, put down by the editor's Place, by a script
or by an agent where a hill is higher, is put on top of the hill.

A ray is followed over 8192 squares of it, 16 km as it comes, and then meets nothing. The first long
one over ground where nothing has been has all the heights under it to work out: see what it costs.

A vehicle feels what the ground is: grass, sand, rock and snow each hold as they do. A
`mira.Footing` on the land's entity makes it all of one kind.

Land is made round every camera that is active. `mira.LandViewer` on anything else has it kept round
that too, for a view that is about to be cut to. Being solid needs neither.

`mira.LandState` says how far it has got: `ready` once all that is wanted has been made with the
settings as they are, and how many pieces and triangles there are. It stays ready as one goes, and
when a camera is put somewhere else, though the ground there is coarse for a moment.

## Asking what the ground is

Anything that grows on the ground, floats over it or leaves marks in it asks one question, on any
level:

```rust
if let Some(here) = mira::ground::at(world, Vec2::new(x, z)) {
    // here.height, here.normal, here.water, here.kind (grass, rock, sand...), here.grass
}
```

Land answers it. So does whatever a game puts among the `Grounds` (a globe, a county of roads), by
the trait `mira::ground::Ground`, of which only `height` has to be written. Where there is neither, a
ray is sent down through the physics. To ask thousands of times, or from other threads, take a copy
of the resource `Grounds` and call its `at`.

`grass` is how thick grass would grow, 0 to 1. `water` is the level of the sea, for `islands`, or
of a [lake](WATER.md), and only where it is over the ground.

## A look of your own

**A shape of your own** is a function that says how high it is at a place, in metres from the land's
middle:

```rust
app.add_land("furrows", |place: Vec2, _seed: u32| (place.x * 0.8).sin() * 0.15);
commands.spawn((Transform::IDENTITY, Land { clearing: 0.0, ..Land::new("furrows") }));
```

It is asked from many threads at once and must say the same of the same place each time. It is then
land like any other: solid, endless, drawn near and far, and rock where it is steep. Set `clearing`
to 0 to have the middle as the function has it.

One that says what the ground is too, or heeds the settings, is a `LandShape`:

```rust
use mira::{land::{Cover, LandShape, Lie, Usual}, noise::fractal2};

struct County { roads: Roads }

impl LandShape for County {
    fn height(&self, place: Vec2, lie: &Lie) -> f32 {
        self.roads.level(place, fractal2(place / lie.broad, 0, 4, 0.5, lie.seed) * lie.high)
    }
    // How much of the steep and of the third ground covers a place, 0 to 1.
    fn cover(&self, place: Vec3, up: Vec3, _: &Lie) -> Cover {
        Cover { third: self.roads.at(place), ..Cover::where_steep(up, 0.86, 0.7) }
    }
    // What it is like when nothing is said.
    fn usual(&self) -> Usual {
        Usual { high: 30.0, broad: 600.0, third: "soil", ..Default::default() }
    }
}

app.add_land("county", County { roads });
```

`water` gives it a [sea](WATER.md) at a level, and `highest` makes rays that miss it quicker.

**Ground of your own** is a recipe: `app.add_surface("moss", ...)`, as [SURFACES.md](SURFACES.md)
says, and then `level_ground: "moss"`.

**Pieces of your own**, for a game that draws its ground some other way: `mira::land::pieces` has the
cutting and the choosing apart from what shapes them. `Cut` is every number there is to it (how wide a
square is, how many to a piece, how near each size is drawn, how many are made at once), `mesh` cuts
any height into a piece, and `Pieces` says each frame which to draw, which to make and which to let
go of. `physics::Field` is what makes a height solid.

## Air

With no `mira.Fog`, land has a haze of its own that takes it into the sky before its edge. With fog,
only the last of it is hidden, and the fog does the rest.

The shade on the far side of a mountain is as dark as the light round it leaves it. Where that is
too dark, turn up `mira.AmbientLight`.

## What it costs

Measured on four cores of a server, with `far` at 6000:

| | hills | mountains | mesas | dunes, plains, islands |
|---|---|---|---|---|
| Making a piece, on a background thread | 32 ms | 66 ms | 32 ms | 12 to 14 ms |
| From nothing until all of it is there | 2 s | 4 s | 2 s | 0.7 to 0.8 s |

- **On the main thread** 0.09 ms of a frame at 35 m/s, and at the most 0.6 ms in twenty seconds of
  it. Up to three pieces of 0.3 MB are sent to the card in a frame; at 35 m/s it is two a second.
- **On the card** 76 pieces and 660,000 triangles all round, of which a camera sees about 26 and
  230,000. The nearest 28 pieces cast shadows. All of it is one shader and one set of four pictures of
  1024 texels.
- **Memory** about 110 pieces are kept, 33 MB of them here and as much on the card.
- **To stand on**: a wheel's ray takes 0.3 µs, a ball 0.8 µs, a walker 2 µs, a box 5 µs. A mesh
  collider would take 18 ms to make for each piece, and would have to be there first.
- **The first of it** is seen a few frames after it is put down, coarse, and is fine soon after.
  Nothing waits for it. The same goes for a camera that is moved kilometres in one frame.
- A game with none pays for an empty list looked at each frame.

Where a piece gives way to a finer one the ground moves by less than a point of the picture for half
of it, on hills, and by 1 to 3 for the worst twentieth, on a picture 1080 high; and the one fades into
the other. Mountains move by about 2, and the edges of mesas by more, as a cliff is all in one square.
`detail` halves it for each doubling.

## How far

A number is good to a millimetre 10 km from the middle of the world, and to a centimetre at 100 km.
Up to about 10 km out all of it is steady. Beyond that what moves begins to tremble, first what lies
still on the ground and then the wheels of cars. The ground itself, and its grain, hold to 30 km and
more. Going further needs the world to be moved back under the player, which Mira does not do yet.

## Not yet

- Caves and overhangs: there is one height at each place.
- Digging, and roads laid into it by a setting. A shape of the game's own can have both.
- A script giving it a shape. An Idyll game can set everything else.
- Trees on it, and rivers. [Grass](GRASS.md) and [lakes](WATER.md) there are.
- The debug view of colliders does not draw it, as it is drawn already.
