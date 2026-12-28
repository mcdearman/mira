# Field Trip

A demo game. You have a school bus with a very large flag on it, and every police car in the
county behind you. The bus weighs ten tonnes, turns when it feels like it, and falls over if it is given cause.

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
| Shift | B | nitro, once you have some |
| E | left bumper | get unstuck: back on its wheels when it is down, out from among the police when it is stopped |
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

E is the way out of the first two. A bus on its side or its roof rolls back up, and one that has
been stopped, by police or by a barn, throws the cars round it aside and leaves: ahead, or
backwards while you brake or when something solid is in front. Breaking out takes seven seconds
to be ready again, and two more each time, up to seventeen. Rolling back up is ready five seconds
after the last use, whatever that was, so a bus that is down can always be saved: six seconds on
its side is the end. So is being held for seven to fourteen, by how many are holding.

Points are for time, distance, wrecks, driving on two wheels, getting past spikes, and what you
take from under their noses.

## What there is to drive through

The police have seized three things that would help, and are keeping them out in the open with
a ring of guards round each. One stands at a time, a good way ahead: a shaft of coloured light
and smoke marks it from far off, and so does its sign on the small map.

| | Light | What it does |
|---|---|---|
| Nitro | blue-green | Hold Shift for a push from behind, on the road or off it, five seconds' worth or so. It does nothing for how the bus corners, so mind which way it points |
| Spike-proof tyres | green | Mends every burst tyre at once, and stands two to four strips of spikes after that. Bullets do them less harm too |
| Ram blade | pink | For ten seconds or more, whatever of the police's the front of the bus meets is thrown out of the way, and the bus feels nothing. Trees and poles cost it little |

Every ring has a clear lane right through it, with no car and no spikes. How well one is
guarded goes by the stage of the chase, and by how many you have had:

1. One parked car, and the lane is straight ahead.
2. Two cars, and spikes across the straight way in: the lane is round to one side.
3. A car across the straight way too, more spikes, and the lane narrower and further round.
4. An armoured truck there instead, and its gun.

So go round and lose time to whoever is behind, go slowly, or go straight in and pay in tyres,
unless you have the last thing that would help. The better the guard, the more it is worth.
From the second on, the guards join the chase once theirs is gone.

## Roads and fields

Fields are slow and soft, and nobody lays spikes there but round what they are guarding. Roads
are quick, and grip well enough to put you on your side. A burst tyre drags the bus toward it;
the back has two to a side, so it can lose one and carry on. Nobody is in the bus but you, and
the drivers of wrecked cars are all fine, if cross. The county, its police and their markings
are made up.

## All of it is made by the code

There is not one picture, model or recording in `examples/field_trip`.

- **Driving** (`vehicle.rs`, `specs.rs`): each wheel is a spring and a tyre of the engine's
  [vehicles](VEHICLES.md) on whatever ground is under it, 120 times a second, pushing on the
  engine's rigid bodies. The bumps in the fields, the tyres that burst and the hull that scrapes
  are the game's. Nothing tells the bus to fall over. The police have the same wheels, and a hand on the roof that keeps them
  upright until the bus hits them.
- **The land** (`land.rs`, `world/`): one function of place gives the ground, the roads, the
  fields and what grows in them, without end. `world/land.wgsl` is the same function for the
  picture, and a test holds the two together. It is cut into pieces by the engine
  ([LAND.md](LAND.md)), and anything of the engine's that asks what the ground is can ask it.
- **The police** (`police.rs`, `chase.rs`): each car picks a place about the bus, looks where
  it will be, steers round trees and one another, and takes its turn to ram.
- **Getting unstuck** (`heave.rs`): what E does, and a steady hand that takes out a little of
  every lean. A turn of the wheel alone no longer puts the bus over; a good ram at speed, or two
  hard turns one after the other, still may. A test drives as someone at the keys would, with the
  wheel hard over or straight and everything seen a fifth of a second late.
- **What they guard** (`powers.rs`): the rings, the lanes through them, and what each thing
  does to the bus. A test drives whole chases that go for every one, and most must still be
  caught.
- **Models** (`models/`), **sounds** (`sound/`), **letters and dials** (`overlay.rs`,
  `hud.rs`): all drawn, turned and tuned in code.

## Watching it by itself

```sh
field_trip tour <folder> [scene]    # pictures: field, air, road, spikes, ram, flip, swat,
                                    # boxed, nitro, tyres, blade, guarded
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
