# Field Trip

A demo game. You have a school bus with a very large flag on it, and every police car in the
county behind you. The bus weighs ten tonnes, turns when it feels like it, and falls over.

```sh
cargo run --release -p field_trip
```

On a Mac that needs Rust and Xcode's command line tools, and nothing else: there are no files
to fetch. The `Field Trip` workflow also keeps a built app for Apple silicon with each run
(`field-trip-macos-apple-silicon`). Apple has not checked it, so the Mac will refuse it once:
after that, System Settings, Privacy & Security, Open Anyway. `Field Trip for Windows` keeps a
program for 64-bit Windows (`field-trip-windows-x86_64`), which needs nothing installed beside
it. Windows has not seen it before and may say so: More info, Run anyway.

| Keys | Gamepad | |
|---|---|---|
| W, up | right trigger | go |
| S, down | left trigger | brake, then reverse |
| A D, left right | left stick | steer |
| Space | A | handbrake |
| H | X | horn |
| B | RB | look behind |
| C | Y | from behind the bus, or from the helicopter |
| P, Esc | Start | pause |
| R | Back | start again |
| F2, F3 | | a picture, into your Pictures folder; the frame rate |

## How a run goes

Trouble grows with time, and faster for each car you wreck.

| | From | |
|---|---|---|
| Pursuit | 0 s | two cruisers follow, then three, and get round you if you stop; one may try a gentle ram |
| Contact | 40 s | pickups join, and they ram the back corner to turn you round; a horn and high beams come first. On a road, spikes are laid ahead |
| Roadblock | 110 s | more of them, more often |
| SWAT | 190 s | armoured trucks with a gun on the roof. A red line shows where it points for a second before it fires |

It ends when the bus lies down and stays there, when it is boxed in, or when its engine dies.
Points are for time, distance, wrecks, driving on two wheels, and getting past spikes.

Fields are slow and soft, and nobody can lay spikes there. Roads are quick, and grip well
enough to put you on your side. A burst tyre drags the bus toward it; the back has two to a
side, so it can lose one and carry on. Nobody is in the bus but you, and the drivers of
wrecked cars are all fine, if cross. The county, its police and their markings are made up.

## All of it is made by the code

There is not one picture, model or recording in `examples/field_trip`.

- **Driving** (`vehicle.rs`, `specs.rs`): each wheel is a spring and a tyre on whatever ground
  is under it, 120 times a second, pushing on the engine's rigid bodies. Nothing tells the bus
  to fall over. The police have the same wheels, and a hand on the roof that keeps them
  upright until the bus hits them.
- **The land** (`land.rs`, `world/`): one function of place gives the ground, the roads, the
  fields and what grows in them, without end. `world/land.wgsl` is the same function for the
  picture, and a test holds the two together.
- **The police** (`police.rs`, `chase.rs`): each car picks a place about the bus, looks where
  it will be, steers round trees and one another, and takes its turn to ram.
- **Models** (`models/`), **sounds** (`sound/`), **letters and dials** (`overlay.rs`,
  `hud.rs`): all drawn, turned and tuned in code.

## Watching it by itself

```sh
field_trip tour <folder> [scene]    # pictures: field, air, road, spikes, ram, flip, swat
field_trip film <folder> <scene>    # every frame of one, thirty a second
field_trip bench [scene]            # frame rates, with no wait for the screen
```

`WIDE` and `TALL` set the size of the window. When a frame takes too long, the scene is drawn
smaller and made up from the frames before it; F3 shows how much.

GitHub's Macs are a virtual machine's share of an M1. On one, in a window of 1024 x 642 pixels
and with the scene drawn at its full size:

| Scene | Frames a second | |
|---|---|---|
| field | 85 | six vehicles |
| road | 74 | three |
| air | 73 | from the helicopter, seven |
| flip | 69 | five |
| ram | 67 | six |
| swat | 62 | seven, and guns |
| spikes | 62 | eight |
