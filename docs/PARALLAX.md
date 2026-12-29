# Parallax

A demo game. A museum's glass display case stands on a hillside with a gold mask in it. You
see the hills through it from every side, until its door swings open on the hall of a ship.
From the ship's desk you choose a place and a time, and go.

```sh
cargo run --release -p parallax
```

On a Mac that needs Rust and Xcode's command line tools, and nothing else: there are no files
to fetch. The `Parallax` workflow also keeps a built app for Apple silicon with each run
(`parallax-macos-apple-silicon`), and one for 64-bit Windows (`parallax-windows-x86_64`), which
needs nothing installed beside it. Neither is signed by a known maker. The first time, macOS will
not open it: press Done, then Open Anyway under System Settings, Privacy & Security. Windows
says it protected the PC: press More info, then Run anyway.

| Key | |
|---|---|
| W A S D | walk |
| Shift | run |
| Space | jump; held in the air, light the pack |
| Space, C | in flight: up, and down to land |
| Shift | in flight: fast, and faster the longer it is held and the higher you are |
| R | far from the ship: it comes to you |
| Mouse | look |
| E | at the desk: choose where to go; again: go |
| A D, W S | at the desk: which world, and when |
| F | at the desk: its ground, or the space over it |
| E | at the monitor, right of the desk: fly the ship |
| W A S D, Space, C, Shift | at the monitor: over the planet, up, down, and faster |
| Q | leave the desk or the monitor |
| V | through the traveller's own eyes, and back |
| F2, F3 | a picture of the screen; the frame rate |
| F4 | how it is drawn: as it sees fit, always sharp, always quick |
| Esc | let go of the mouse; again: quit |

The door opens as you come near, sooner and faster the faster you come. In the hall a stair climbs from the deck, on the right as you
come in, to the balcony; further round is a lookout, a bubble of glass that shows where the ship
stands from two floors up, and on a voyage what goes by.
There is no edge to the land. Each world is a globe of true size, and you can go on over it, on
foot or on the pack, in any direction and for as long as you like. A small mark shows where the
ship is once you are away from it, and R has it come and stand by you.

Every world can be come to on its ground or in the space over it, 1000 km up or so. A monitor beside the desk
shows what is before the ship, and flies it: from space down to any place on the planet and up
again, faster the higher it is, so that the whole way down takes about a minute. Hold C near the
ground and it finds the nearest level place and stands there. The door and the lookout show the
planet all the while. Step out of the door in space and you float, on a line seventy metres long.

On a phone (`android/parallax`; the workflow keeps a package, `parallax-android`) the left thumb walks,
and runs when pushed past the ring; the right thumb looks; and round buttons do the rest, whichever
there is to do: JUMP, held to fly, and DOWN; DESK and FLY at the desk and the monitor; CALL for the ship;
VIEW. A tap in the top left corner shows or hides the frame rate. `PARALLAX_FINGERS=1` tries it at a
desk, with the mouse for a finger.

| World | Early | Late |
|---|---|---|
| The Downs, Earth | 2400 BC, a ring of stones at sunrise | five billion years on, under a swollen sun |
| Kharis | the age of water | the age of dust |
| Ansa, a moon | first winter | the thaw |
| Uncharted | made up from a number, early or late | |

## All of it is made by the code

There is not one picture, model or recording in `examples/parallax`.

- **Materials**: stone, brass, wood, cloth, sand, snow and the rest are worked out texel by texel, with
  their heights, normals, roughness and shade. They are the engine's ([SURFACES.md](SURFACES.md)), in the
  colours that `worlds.rs` and `stuff.rs` ask for; the ship's own plating is in `textures.rs`.
- **Shapes** (`shapes.rs`, `case.rs`, `hall.rs`): turned, swept and cut in code. The case is
  only in `case.rs`, for whoever wants the ship to look like something else.
- **The mask** (`mask.rs`, `burnished.wgsl`): Tutankhamun's, at its true size. The face is a
  skin over a solid sculpted from measurements; cloth, collar and beard are strips of inlay
  between gold edges. No scan, model or picture of the real one is in it.
- **Land** (`land.rs`, `globe.rs`, `crag.rs`, `ground.wgsl`): what a place is like is worked out
  from where it is on the globe and nothing else, the same early and late, so you know where you
  stand. Whole lands and seas, moors, mountains, mesas, dunes, springs and ice each have their
  regions. Cliffs are split at joints over
  slopes of rubble, and peaks are cut by gullies: see
  [how the rock is made](superpowers/specs/2026-12-26-parallax-rock.md).
- **Country** (`pieces.rs`, `country.rs`, `strew.rs`, `grass.rs`): the globe is cut into squares, small
  under your feet and large far off, which other threads make as you go. New ones come in dot by
  dot over a third of a second. Loose stones come with them, and grass is made on the graphics
  card. See [worlds one can walk round](superpowers/specs/2026-12-26-parallax-globes.md).
- **Space** (`flight.rs`, `heavens.wgsl`, `air.wgsl`): the planet seen from above is the same land as the
  one walked on, in larger pieces. Its seas, weather and air are worked out for each point of the picture
  once one is a kilometre or more up, where they take over from the haze and the painted sky.
- **Skies** (`worlds.rs`, painted by the engine's `SkySpec`, [SKY.md](SKY.md)): light scattered in air and dust, clouds lit by their sun, stars, a
  ringed neighbour. The land and the glass are lit by the same picture.
- **The traveller** (`traveller.rs`): one skin drawn over a solid, with 28 bones, the pack's
  among them.
- **Water** (`worlds.rs`, `wading.rs`, `swim.rs`): the engine's own ([WATER.md](WATER.md)), with a
  colour and a wind for each world. It slows a wader by how deep they stand, and carries them
  where they cannot stand; feet, arms and the pack's jets stir it, and clothes stay dark for a
  minute or two after.
- **How they move** (`motion.rs`): nothing is played back. A leg in the air goes by the engine's
  curves ([WALKING.md](WALKING.md)) of how people's hips, knees and ankles bend at a walk, at a run and on a stair; a foot
  that is down stays where it is and rolls from heel to toe; the body leans as its push and its
  weight need, and arms, coat and head follow on springs. See
  [how people move, and how this does](superpowers/specs/2026-12-26-parallax-movement.md).
- **Sound** (`sound.rs`): the ship under way is bowed glass, note entering above note in one
  long swell; footsteps go by what is underfoot, and the jets by how hard they burn.

The doorway, the glass and the light in the hall are the engine's: see [ROOMS.md](ROOMS.md).

## Where it falls short of a photograph

- **People.** The traveller is covered from head to foot, since a face made this way would
  not pass. The cloth is a skin with a weave on it: it swings, but it does not fold.
- **Movement** knows walking, running, stairs, jumping, falling and flying. It does not know
  stumbling, climbing, or putting a hand out to a wall.
- **Rock.** The land is one sheet: nothing overhangs, and within a few metres of a cliff its
  pieces, about half a metre wide, show. Small stones are drawn on the ground, not standing on it.
- **Light outside** comes from the sky and the sun, with a bounce only from what is on the
  screen. Light does not find its way under things as it does in the hall.
- **From space** the clouds are flat, and are other clouds than those seen from the ground, into which
  they change on the way. A moon or a ring in the sky shows from the ground only.
- **Glass** bends and reflects the sky, but one pane does not show in another.
- **Water** ([WATER.md](WATER.md)) is level in its shape: it leans, ripples and splashes, but no surf rolls
  over on a shore, and there is no view from under it.
- **Fine things in motion** (grass, wires, rails) lean on blending over time, and blur or
  shimmer a little as the camera swings, more so where the picture is drawn small.

## How fast it is

`parallax bench` walks the traveller about and prints frame rates, with no wait for the screen;
`parallax bench-phone` does so in the dear places, for what a phone draws (with `PARALLAX_PHONE=1`).

On GitHub's virtual M1 Macs, in a window 1024 by 643, in frames a second:

| | Drawn at full size | At half size |
|---|---|---|
| The Downs, outside | 20.3 | 18.3 |
| Before the open door | 16.8 | 23.6 |
| The hall | 17.4 | 23.2 |
| The hall, by the monitor | 16.1 | |
| The lookout | 20.6 | |
| Kharis, outside | 17.9 | 31.5 |
| Kharis, by the lake | 14.9 | |
| The lake just stirred | 13.3 | |
| Over Kharis, 1100 km up | 32.3 | |
| Over Kharis, 20 km up | 31.7 | |
| Over Kharis, coming down | 18.0 | |

Before the worlds were whole planets, the Downs ran at 25.6, the hall at 21.6 and the lookout
at 33.2. One run differs from another by a fifth or so, more at half size, and a virtual Mac's
graphics are slower than a real one's. It has not been timed on a real Mac, nor on Windows.

When a frame takes too long, the scene is drawn at down to half the size and made up from
the frames before it; F3 shows how much.

## For pictures and films

`parallax tour <folder> <part>` takes pictures of a part (`case`, `mask`, `door`, `hall`, `voyage`,
`stair`, `flight`, `traveller`, `downs`, `downs-late`, `kharis`, `kharis-late`, `ansa`, `ansa-late`,
`uncharted`, and with `space-`, `down-` or `land-` before a world, from orbit and on the way to the ground;
`PARALLAX_OVER=side,x,y` says over where, in kilometres), and `parallax film <folder>` saves each frame of a walk into the ship.
`parallax act <folder> <part>` films the traveller from the side (`walk`, `run`, `fly`, `stairs`),
`parallax watch <folder> <part>` films a part of the hall with the camera still and then moving,
to look for what flickers, and `parallax gait <file>` writes down every joint, frame by frame.
`parallax at kharis late` begins there. `PARALLAX_WIDTH`, `PARALLAX_HEIGHT` and
`PARALLAX_DETAIL` (the textures' size, 1024 unless told) set the size.
