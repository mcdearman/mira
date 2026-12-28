# Smoke and fire

`mira.Smoke` is smoke, and fire if it burns, that rises, curls and drifts as smoke does: a box of
air round its entity, stepped as a fluid, with something in it that lets out smoke and heat and
fuel that burns. It is among the [features](FEATURES.md) that work as they come, wherever physics
is. The flat puffs of [particles](PARTICLES.md) are still there for sparks, dust and spray; this
is what fills a space and moves through it.

| Feature | What it is |
|---|---|
| Campfire | Logs in a ring of stones (`mira.Campfire`, a plain look of its own), flames that flicker over them and light what is round, and a column of smoke that bends with the wind |
| Smoke | A column of grey smoke going up, as from a chimney or a smouldering heap |
| Fire | An area some two metres across on fire: bigger flames, thick dark smoke |

In the editor, press Place, then Campfire, Smoke or Fire, then Play. From code, a script or an
agent:

```rust
commands.spawn((Transform::from_xyz(0.0, 0.0, 0.0), Smoke::campfire(), Campfire::default()));
commands.spawn((Transform::from_xyz(4.0, 6.0, 0.0), Smoke { smoke: 4.0, ..Smoke::chimney() })); // a chimney's top
mira::physics::smoke::puff(world, at, 3.0, 400.0); // three cubic metres of hot smoke, once
```

```
let fire = M.place sys "Fire" (Vec3 0.0 0.0 0.0)
M.setComponentValue sys fire "mira.Smoke" "{\"on\": false}"
```

An agent puts one down with `mira_place` and sets `mira.Smoke`'s settings by name; `on: false`
puts it out, and what is in the air drifts off.

## What it does

- **Rises** by how hot it is: air some hundreds of kelvin hotter than the air round it is as much
  lighter as a gas is (a fire's is half as heavy), and smoke weighs it down a little. It cools
  as it goes, and slows.
- **Curls**: the swirls that stepping the air would smooth away are given back (vorticity
  confinement, as Fedkiw, Stam and Jensen have it), so a column breaks up into eddies as it rises.
- **Drifts** with the [wind](WIND.md): the shared `Air` blows through the box's open sides and
  drags what is in it, so a column leans over downwind and gusts tear at it. A fan's air does the
  same. The box leans downwind with the wind (`lean`), so a column bent over stays in it.
- **Goes round** whatever has a collider and is in the box: the air goes round it and never into
  it, and smoke spreads under a ceiling and comes out round its edges. What moves pushes the air,
  so a car driving through a column of smoke tears it.
- **Burns**: fuel let out where it is hot enough burns into heat and soot. Hot gas glows by how
  hot it is, from a dull red at a thousand kelvin through orange to a yellow-white heart some 1600
  kelvin hot (and it loses its heat as light by the fourth power of how hot it is, which is what
  keeps a flame short). A fire lights what is round it: a light goes where its flames are, as bright
  as they are and the colour of their heat, and it flickers as they do. Above the flames it is smoke.
- **Follows** its entity: the box goes with it, a cell at a time, and what is in the box stays
  where it is in the world, so a torch carried along leaves its smoke behind.
- **Puffs**: `puff` lets out smoke and heat at a place once, into the box it is in, or into a box
  of its own that goes once the smoke has thinned away.

As it comes a campfire's flames are brightest some 0.4 m over the ground, 1400 K on average and
nearly 1600 K at their heart; it gives the light of two lamps, the colour of firelight (some
1900 K, as the hottest of its flames give most of the light); and they die down within a second
of its being put out, while its smoke drifts on.

## Settings

Every one has a default; the three features differ in them. [`Smoke`](../src/physics/smoke/mod.rs)
says what each is in full.

| Setting | What it does | Campfire, Smoke, Fire |
|---|---|---|
| `on` | Whether its source is going | on |
| `across`, `tall` | How many cells the box has across (and deep) and up | 16×32, 16×40, 28×32 |
| `cell` | How big a cell is, in metres: the finest curl is a few of these | 0.075, 0.18, 0.16 |
| `above` | How high over its entity the middle of what smokes or burns is, in metres | 0.12, 0.2, 0.15 |
| `radius`, `height` | How wide (as a radius) and how tall from its middle what smokes or burns is | 0.25 by 0.15, 0.3 by 0.25, 1.2 by 0.2 |
| `smoke` | Smoke let out a second | 0.4, 2, 0.6 |
| `heat` | How hot it makes what it lets out, in kelvin over the air | 700, 140, 700 |
| `fuel` | Fuel let out a second, which burns; 0 for no fire | 8, 0, 2.5 |
| `jet` | How fast what it lets out comes out upward, in m/s | 0.6, 1, 1.2 |
| `lift` | How much heat lifts it: 1 as hot air rises | 1 |
| `curl` | How much its swirls are kept, 0 to 2 | 0.8, 0.5, 1 |
| `fade`, `cooling` | How fast smoke thins and heat is lost, a part a second | |
| `drag` | How fast the wind takes up what is in it, a part a second | 0.6, 0.5, 0.4 |
| `burn`, `soot` | How fast fuel burns where it is hot, and how much smoke burning makes | |
| `colour`, `thickness` | The smoke's colour in the light, and how much a metre of thick smoke hides | grey, grey, near black |
| `glow` | How bright its fire and its light are: 1 as they are | 1 |
| `lean` | How far the box leans downwind, 0 to 1 | 0.6 |
| `rate` | How many times a second its air steps, 10 to 60 | 30 |

Settings that make no sense (not numbers, endless, below nothing, a box of no cells) are taken
within reason, and nothing in the box is ever other than a finite number within bounds.

## How it works

The box ([`grid.rs`](../src/physics/smoke/grid.rs)) holds in each cell how much smoke, heat and
unburnt fuel is there, and on each face between cells how fast the air goes through it (a
staggered grid: a face against something solid goes as fast as that does, so the air goes round
it exactly). Each step, Stam's stable fluids with Fedkiw, Stam and Jensen's smoke:

1. What is solid is marked: each collider's shape tested at each cell's middle, and ground and
   meshes by a line down each column. Their faces move as their bodies do.
2. Everything is carried along by the air (semi-Lagrangian advection). Smoke and heat are carried
   back and forth again and half the difference taken off (MacCormack, clamped as Selle et al.
   have it), so a puff keeps its edges.
3. The source lets out smoke, heat and fuel, with a flicker; fuel burns; smoke thins and heat is
   lost.
4. Heat lifts and smoke weighs; the wind drags; swirls are given back.
5. The pressure that makes the air neither gather nor thin is worked out (ten red-black
   Gauss-Seidel sweeps, over-relaxed, from the last step's), and the faces sped by it. Outside the
   box the pressure is the air's, so the air flows out of its open sides as it should.

It runs on the processor, on the engine's worker threads, a layer of cells to each. It is in the
fixed step after the bodies have moved (`mira::physics::smoke::SMOKE`, after
`mira::physics::STEP`), and steps `rate` times a second; boxes step on alternate steps, half on
one and half on the next. A box with nothing in it and nothing let out costs nothing, and a scene
with no smoke runs none of it.

## How it is drawn

A pass of its own, `smoke`, after the scene, the water and the glass and before the blend over
time and the tonemap ([`render/smoke.rs`](../src/render/smoke.rs)). Each box's smoke and heat go
to the card as a small 3D picture each time it has stepped. A compute pass works out how much of
the sun gets to each cell, through the smoke toward the sun and past what the shadow maps say
shades it, and how much of the sky gets to it from above. Then the box is drawn, and each pixel
it covers marches from where its ray goes in to where it comes out or meets what is there (the
scene's depth), a step of most of a cell at a time from a place that differs each frame (the
blend over time makes that smooth): its smoke takes its colour in that light and hides what is
behind it (Beer and Lambert), the sun's light scattered by it forward and back (two Henyey and
Greenstein lobes, scaled so that on average its sunlit side is as bright as a wall of its colour),
and what burns adds its own light by its heat. Haze is laid over it as over anything that far off.

## What it costs

Measured with `cargo test --release -p mira --lib -- --ignored a_step_takes --nocapture`, on a
cloud machine of four cores shared with other work (so these are on the slow side):

| Box | Cells | One step, the engine's threads | One step, one thread |
|---|---|---|---|
| Campfire | 8,192 | about 3 ms | about 4 ms |
| Smoke | 10,240 | about 3.5 ms | about 5 ms |
| Fire | 25,088 | about 8 ms | about 12 ms |
| 32×64×32 | 65,536 | about 16 to 19 ms | about 30 ms |

At 30 steps a second, a campfire takes some 1.5 ms of a frame's time on average, and boxes share
the frames they step on. That is a handful of fires and chimneys in a scene, not dozens: for many,
give the far ones fewer `rate` and fewer cells, or use [particles](PARTICLES.md) for those.

Drawing it is at most 96 steps through a box for each pixel it covers, at the size the scene is
drawn, each a tap of the smoke and one of the light (the light is worked out once a frame for each
cell, not for each pixel). A step through clean air does no more than its tap, and a ray stops
once what is behind is hidden.

## What it does not do yet

- It is stepped on the processor; on the card it would be some tens of times cheaper.
- A box does not rise with its column: smoke that leaves its top is gone. Make it taller, or its
  cells bigger, for a tall column.
- The ground and meshes are taken by a line down each column, so what is under an overhang is
  taken to be solid.
- What is behind glass or water has smoke in front of it drawn as if they were not there.
