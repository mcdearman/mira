# Water

Pools, lakes, rivers and seas for any game: a surface that moves by the wind, that one sees
through to what is really beneath it, that mirrors the sky and the shore, and that answers what
wades, falls or blows on it. The demo game [Parallax](PARALLAX.md) uses it, and
`examples/pool` is the least there is to it:

```sh
cargo run --release --example pool
```

## A sheet of water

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

The ripples live on a square about `Ripples::about` (the camera, unless a game names a place),
`cells` squares along a side, `cell` metres each: 384 of 4 cm, about 15 m, unless told. Water
beyond has only the wind's waves. Fourteen seconds after the last touch they are put to sleep,
and cost nothing until the next.

A splash throws drops up as [particles](PARTICLES.md) with a `fall`, which is there for sparks
and gravel as well.

This is for the eye alone. What the water does to a walker, how deep it is and where it can be
swum is the game's to say; Parallax does it in `motion.rs`, `swim.rs` and `wading.rs`. Physics
has a body of water of its own that floats things, `WaterSurface`; it knows nothing of this one.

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
