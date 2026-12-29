# Physics Yard

A yard with every kind of physics Mira has in it at once, to walk about in, drive a car into, and
film. Nothing in it is a model or a picture from a file: each thing is one of the engine's
[features](FEATURES.md), put down as a game would put it down, or a box of wood, stone or brick.

```sh
cargo run --release -p physics_yard
```

The `Physics Yard` workflow keeps a built app for Apple silicon with each run
(`physics-yard-macos-apple-silicon`). Apple has not checked it, so the Mac refuses it once: after
that, System Settings, Privacy & Security, Open Anyway (or `xattr -dr com.apple.quarantine
"Physics Yard.app"`).

## What is in it

North is away from where one comes in. The wind blows at 3.5 m/s in gusts, from the west-south-west
toward the east, and everything that is blown goes that way.

| Where | What | More |
|---|---|---|
| Everywhere | A sky in the late afternoon, its wind (`mira.Sky`), and the day's wind with gusts (`mira.Wind`); a lawn on the west side that bends in it | [SKY.md](SKY.md), [WIND.md](WIND.md), [GRASS.md](GRASS.md) |
| West | Three flags on poles; a curtain in a doorway that faces the wind, so that it bellies through it; a sheet that falls on a table and drapes over it | [CLOTH.md](CLOTH.md) |
| North | A crate on a three-metre rope from a beam, let go from forty degrees out so it swings; a chain beside it; two crates tied together by a rope | [ROPES.md](ROPES.md) |
| North | A jelly on a stone plinth, two footballs, a beach ball, and a cushion that a crate is dropped on | [SOFT_BODIES.md](SOFT_BODIES.md) |
| Middle | Four people who walk about by themselves, and are knocked down when they are hit and get up again; a ragdoll dropped on a stack of crates | [WALKING.md](WALKING.md), [RAGDOLLS.md](RAGDOLLS.md) |
| East | The car's lane: someone who crosses it, a pane of glass across it and a brick wall | [BREAKING.md](BREAKING.md), [VEHICLES.md](VEHICLES.md) |
| North-west | Four barrels that go off, one after another, by a stack of crates that break | [BLASTS.md](BLASTS.md) |
| Middle and north-east | A campfire, and a chimney smoking, both bending in the wind | [SMOKE.md](SMOKE.md) |

## Keys

They are on the screen for the first quarter of a minute.

| Key | |
|---|---|
| W A S D | Walk; Shift to run, Space to jump |
| Mouse | Look; click to have the game take it |
| E | Get into the car, near it, or out of it |
| W S, A D, Space | In the car: drive and brake, steer, handbrake |
| B | Set the barrels off |
| K | Knock down whoever on foot is nearest |
| F2 | A picture, into your Pictures folder |
| Esc | Let go of the mouse; again, to leave |

A car at a jog knocks people down, glass breaks at a knock, and a car going hard, as the one in
the tour goes at some 50 km/h, knocks blocks out of the wall. The barrels go off when B is pressed, when the car hits them
hard, or when anything else blows up near them. There is one of everything that breaks: to have
it all again, start the game again.

## The tour

```sh
cargo run --release -p physics_yard -- --tour
```

flies the camera through the yard, a thing at a time, for 62 seconds of the game's own clock,
and does what a player would: the sheet falls on the table, a crate on the cushion, a ball on the
jelly and the ragdoll on the crates when the camera is there to see them; the one in the lane
stops in it, and the car is driven at them, through the glass and into the wall; then the barrels
go off. The clock goes on by a sixtieth of a second each frame however long a frame takes, so it is
the same every time, and the frame rates of each part and of the whole are printed at the end:

```text
FRAMES yard     <frames> a second, <ms> ms on average, <ms> ms at the slowest 1 in 100
  ... one line for each part: cloth, soft, ropes, ragdoll, car, barrels, smoke ...
FRAMES all      <frames> a second, ..., at <width>x<height>, <count> frames
FRAMES the engine's own work: <ms> ms a frame
```

| Also | What it does |
|---|---|
| `--pictures <folder>` | Saves a picture of each thing, ten in all, named for what it shows (`yard-07-car.png`) |
| `--frames <folder>` | Saves every frame, numbered from `00001.png`, thirty to a second of the game's clock, for a clip |
| `--fps <n>` | With `--frames`, so many to a second instead |

`WIDE` and `TALL` in the environment make the window another size (1440 by 810 as it comes).

## Making the clip

```sh
WIDE=1920 TALL=1080 cargo run --release -p physics_yard -- --tour --frames clip
ffmpeg -framerate 30 -i clip/%05d.png -c:v libx264 -pix_fmt yuv420p -crf 18 physics-yard.mp4
```

Each frame waits for the one before it to be saved, so a slow disk or graphics card makes it take
longer and not look any different: some 1860 pictures, a minute of film.

## The tests

`cargo test -p physics_yard` builds the yard with no window and steps it: every feature is there
once it is built; five seconds on, nothing is anywhere that is not a number or under the ground,
the flags fly downwind, the swing swings, the crate is held up by the cushion, the ragdoll lies on
the crates and the sheet on the table, and the people walk about; and the tour's own actions,
done as the tour does them, knock the one in the lane down, break the pane and knock blocks out of
the wall, and set every barrel off, which bursts the crates beside them. In a debug build they
take a few minutes, as everything is stepped unoptimised.

## What it costs

The physics of the whole yard, with nothing drawn, measured on one of the 4-core cloud machines
the engine is built on (`cargo test --release -p physics_yard -- --ignored
what_a_frame_of_the_yard_costs --nocapture`, which goes through the tour frame by frame): about
8 ms a frame at the start, rising to 12 or 13 ms once the wall, the crates and the barrels are
rubble and everyone has been dropped or knocked down; 10.5 ms on average over the tour. Of that,
the cloth is some 4.5 ms (flags at 10 cm, the curtain and the sheet at 9 cm, a little coarser than
they come, which halves their cost), the two boxes of smoke some 3 ms (the chimney's steps twenty
times a second), and the soft bodies under 2 ms. The frame rates the tour prints are of all of it,
drawing included, on the machine it runs on.

## How it is made

| File | What it is |
|---|---|
| [`yard.rs`](../examples/physics_yard/src/yard.rs) | Where everything stands, and the people who walk about by themselves |
| [`play.rs`](../examples/physics_yard/src/play.rs) | The keys, getting in and out of the car, and the camera behind it |
| [`tour.rs`](../examples/physics_yard/src/tour.rs) | The camera's way through the yard, what the tour does and when, the pictures and the frame rates |
| [`hud.rs`](../examples/physics_yard/src/hud.rs) | The words on the screen |
| [`look.rs`](../examples/physics_yard/src/look.rs) | Boxes of wood, stone and brick, solid or not |

Each feature is put down with `mira::feature::place`, as the editor and an agent put them down,
and then given what is the yard's own (a flag's colour, a rope's ends). To try one more, put it
down in `yard::build`.
