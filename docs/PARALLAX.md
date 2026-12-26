# Parallax

A demo game. A museum's glass display case stands on a hillside with a gold mask in it. You
see the hills through it from every side, until its door swings open on the hall of a ship.
From the ship's desk you choose a place and a time, and go.

```sh
cargo run --release -p parallax
```

On a Mac that needs Rust and Xcode's command line tools, and nothing else: there are no files
to fetch. The `Parallax` workflow also keeps a built app for Apple silicon with each run
(`parallax-macos-apple-silicon`). It is not notarised, so the first time macOS will
not open it: press Done, then Open Anyway under System Settings, Privacy & Security.

| Key | |
|---|---|
| W A S D | walk |
| Shift | run |
| Mouse | look |
| E | at the desk: choose where to go; again: go |
| A D, W S | at the desk: which world, and when |
| Q | leave the desk |
| V | through the traveller's own eyes, and back |
| F2, F3 | a picture of the screen; the frame rate |
| Esc | let go of the mouse; again: quit |

The door opens as you come near.

| World | Early | Late |
|---|---|---|
| The Downs, Earth | 2400 BC, a ring of stones at sunrise | five billion years on, under a swollen sun |
| Kharis | the age of water | the age of dust |
| Ansa, a moon | first winter | the thaw |
| Uncharted | made up from a number, early or late | |

## All of it is made by the code

There is not one picture, model or recording in `examples/parallax`.

- **Materials** (`textures.rs`, `lith.rs`): stone, brass, wood, cloth, sand, snow and the rest are worked
  out texel by texel, with their heights, normals, roughness and shade.
- **Shapes** (`shapes.rs`, `case.rs`, `hall.rs`): turned, swept and cut in code. The case is
  only in `case.rs`, for whoever wants the ship to look like something else.
- **The mask** (`mask.rs`, `burnished.wgsl`): Tutankhamun's, at its true size. The face is a
  skin over a solid sculpted from measurements; cloth, collar and beard are strips of inlay
  between gold edges. No scan, model or picture of the real one is in it.
- **Land** (`worlds.rs`, `crag.rs`, `ground.wgsl`, `grass.rs`): one height function for each
  world, the same early and late, so you know where you stand. Cliffs are split at joints over
  slopes of rubble, and peaks are cut by gullies: see
  [how the rock is made](superpowers/specs/2026-12-26-parallax-rock.md). Grass is made on the
  graphics card.
- **Skies** (`sky.rs`): light scattered in air and dust, clouds lit by their sun, stars, a
  ringed neighbour. The land and the glass are lit by the same picture.
- **The traveller** (`traveller.rs`): one skin drawn over a solid, with 20 bones. Nothing is
  played back: feet are put down where the ground is and stay there, and the hips, back, arms
  and coat follow from them.
- **Sound** (`sound.rs`): the ship under way is bowed glass, note entering above note in one
  long swell; footsteps go by what is underfoot.

The doorway, the glass and the light in the hall are the engine's: see [ROOMS.md](ROOMS.md).

## Where it falls short of a photograph

- **People.** The traveller is covered from head to foot, since a face made this way would
  not pass. The cloth is a skin with a weave on it: it swings, but it does not fold.
- **Rock.** The land is one sheet: nothing overhangs, and within a few metres of a cliff its
  pieces, about half a metre wide, show. Small stones are drawn on the ground, not standing on it.
- **Light outside** comes from the sky and the sun, with a bounce only from what is on the
  screen. Light does not find its way under things as it does in the hall.
- **Glass** bends and reflects the sky, but one pane does not show in another.
- **Water** is a still sheet with ripples, not a liquid.
- **Fine things in motion** (grass, wires, rails) lean on blending over time, and blur or
  shimmer a little as the camera swings, more so where the picture is drawn small.

## How fast it is

`parallax bench` walks the traveller about and prints frame rates, with no wait for the screen.

FRAMES

When a frame takes too long, the scene is drawn at down to half the size and made up from
the frames before it; F3 shows how much.

## For pictures and films

`parallax tour <folder> <part>` takes pictures of a part (`case`, `mask`, `door`, `hall`, `voyage`,
`traveller`, `downs`, `downs-late`, `kharis`, `kharis-late`, `ansa`, `ansa-late`,
`uncharted`), and `parallax film <folder>` saves each frame of a walk into the ship.
`parallax at kharis late` begins there. `PARALLAX_WIDTH`, `PARALLAX_HEIGHT` and
`PARALLAX_DETAIL` (the textures' size, 1024 unless told) set the size.
