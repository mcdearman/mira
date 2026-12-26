# A sky

`mira.Sky` gives a scene air, a sun that goes round, clouds, stars and a moon, all from the hour
of the day, and the light that comes of them. It is among the [features](FEATURES.md) that work
as they come.

```sh
cargo run --bin mira-play -- examples/day
```

[`examples/day/Day.idl`](../examples/day/Day.idl) is a whole small scene to copy: a green with a
sundial, a car that goes round it, and a day and a night that go by in two minutes, with lamps
that come on as it gets dark.

## Adding one

In the editor, press Place, then Sky. In a script:

```
let sky = M.place sys "Sky" (Vec3 0.0 0.0 0.0)
```

In Rust, any entity will do, and it needs no place:

```rust
commands.spawn(Sky { hour: 17.5, day_minutes: 24.0, ..Sky::default() });
```

In a scene file it is `"mira.Sky": {}`, which is a fine day with some clouds in the middle of the
morning. `Sky::clear()`, `evening()`, `overcast()`, `night()` and `red()`, thin air full of dust as
on Mars, are others to start from.

There is one sky. The first there is counts; the log says so of a second, which takes its place
if the first goes.

## The light in the scene

The sky brings its own sun, and its own moon by night, with their shadows. While it is there:

- **The scene's own `DirectionalLight` waits.** So does its sky picture (`Environment`). Neither
  is changed: they are not used, and are as they were once the sky is taken away or undone. A
  scene needs neither to begin with.
- **The light goes with the hour in every frame**: white and high at noon, long and orange as the
  sun sets, then nothing for a moment, then the moon's, weak and blue. Behind a cloud the sun is
  weaker.
- **Mirrors, shadows and haze follow.** What shines mirrors the sky as it then is, shaded sides
  take its colour, and the `Fog` of a scene is lit by it. A scene whose `Fog` has no density gets a
  little haze from the sky itself, more of it the hazier the air: about a third of what is ten
  kilometres off as it comes, and all of what is three off at `haze` 1.
- **The eye gets used to the dark.** The picture is made brighter as the light goes, up to
  fourteen times, over whatever exposure `PostProcess` has. Lamps are brighter by the same, so
  give them what looks right at night; some half to a tenth of what they need by day. Set
  `night_sight` to 0 for a night as dark as it is.
- `AmbientLight`, `VolumetricLight` and lamps are the scene's own and are left alone.

## Settings

Each has a default, may be changed as the game runs, and is saved with the scene.
[`Sky`](../src/render/sky/mod.rs) says what each is in full.

| To have it | Change |
|---|---|
| Another time | `hour`, 0 to 24: the sun rises at 6 and sets at 18 |
| Time go by | `day_minutes`, how long a day and a night take together; 0 stands still |
| Another latitude, or a winter | `noon_height`, in degrees |
| The sun come up elsewhere | `north`, in degrees clockwise from -Z |
| Clear, hazy or dusty air | `haze`, 0 to 1, and `haze_color` |
| Another world's air | `air`, how much there is, and `air_color`; `sunlight`, `sun_size` |
| Clouds | `clouds`, how much of the sky they cover; `cloud_size`, `cloud_thickness`, `cloud_streaks`; `high_clouds`, a thin layer over them; `seed` for others |
| Clouds that drift | `wind`, in metres a second, and `wind_toward`, in degrees clockwise from north |
| Another night | `stars`, `moon_size`, `moon_phase` (0 new, 0.5 full), `moonlight`, `night_sight` |
| A great world in the sky | `neighbour`: where it stands, how large, its colours, bands and rings |
| All of it brighter | `brightness` |

`hour` goes on by itself while a day goes by, so what is saved is the time it then was.

`mira.SkyState`, on the same entity, says what the sky is doing: the ways to the sun and the
moon, how high the sun is, and `daylight`, which is 1 by day, 0 by night and in between at dawn
and dusk. It is what to turn lamps on by, as the sample does. It is worked out each frame and not
saved.

## A look of your own

- **The settings** go a long way: every colour in the sky comes of `sunlight`, `air_color` and
  `haze_color`. Green light through thin brown dust is `sunlight` and `haze_color`; a black sky
  with stars at noon is `air: 0.0` and `haze: 0.0`.
- **A picture of your own.** A game that wants one sky and no hour paints it once with
  `SkySpec`, the painter that [Parallax](PARALLAX.md) was made with, and gives it to the renderer:
  `world.insert_resource(SkySpec { .. }.paint(4096))`. It takes every core for a second or two, so do it on
  a thread of its own. The same settings always give the same pixels. A photograph is
  `Environment::from_hdr`. Both are for a scene with no `mira.Sky`, which would be shown in
  their place; and the sun to go with them is `Environment::sun_light`.
- **What the clouds are made of** is in [`src/noise.rs`](NOISE.md).

## How it is shown, and what it costs

The air is worked out: light scattered by its gas and by its haze, once and more than once, on a
round world, with the ozone that makes dusk blue. The clouds are painted over it, lit through by
the sun. The whole is painted as a picture 2,048 pixels across, on the threads that work in the
background, a row at a time, and then copied to the graphics card in one go. No frame waits for one.

Two pictures are on the card at a time. The second is of a time to come, and the sky goes from the
one to the other until then, so it is never seen to change: at dusk, when the light halves in half
an hour of its day, no frame of a two-minute day is a tenth brighter or darker than the last. The
clouds of both are looked up where the wind has carried them. The sun, the moon and the stars are
not in the pictures: they are drawn each frame, where they are.

TABLE

A slow machine or a very short day gets coarser pictures, and not a slower game. When a setting is
changed, a small picture is painted first, and a fine one after it.

## Not yet

Rain and snow, clouds that change their shape or cast shadows on the land, light shafts of the
sky's own, and the air between here and far hills coloured as it should be from every side. The
last two are to come with a sky worked out on the graphics card ([ROADMAP.md](ROADMAP.md), phase 13),
under these same settings. Light probes baked for ray tracing keep the light of the hour they were baked at.
