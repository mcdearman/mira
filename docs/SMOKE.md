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
- **Drifts** with the [wind](WIND.md): the shared `Air` comes in at the sides of the box it blows
  in at and is carried through it, so a column leans over downwind and gusts tear at it, and still
  rises as it goes, as hot smoke does in a breeze. A fan's air does the same. The box leans
  downwind with the wind (`lean`), so a column bent over stays in it.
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

In a wind smoke bends over and still rises, as much as the heat and speed it comes out with lift
it: Briggs's plume rise ("Plume rise", 1969) has a column of hot smoke some 1.6 (F/U)^1/3 x^2/3
up at x metres downwind, where F is how much it is lifted and U the wind. In a steady breeze of
3 m/s a chimney's smoke as it comes is some 0.6 m up at 1.5 m downwind and 1.3 m up at 4.5 m,
three quarters of what Briggs has; a campfire's flames lean well over, as small fires' do in a
breeze (Thomas has them some 60° from upright at 3 m/s), and its smoke is 0.6 m up 2.3 m on. A
gusty wind bends it more and less from moment to moment. Smoke let out slower than half as fast
again as the wind is pulled down behind a chimney the box knows of (its collider), as real smoke
is: give a chimney in a strong wind a stronger `jet`.

## Settings

Every one has a default; the three features differ in them. [`Smoke`](../src/physics/smoke/mod.rs)
says what each is in full.

| Setting | What it does | Campfire, Smoke, Fire |
|---|---|---|
| `on` | Whether its source is going | on |
| `across`, `tall` | How many cells the box has across (and deep) and up | 28×34, 28×32, 28×32 |
| `cell` | How big a cell is, in metres: the finest curl is a few of these | 0.13, 0.25, 0.16 |
| `above` | How high over its entity the middle of what smokes or burns is, in metres | 0.12, 0.2, 0.15 |
| `radius`, `height` | How wide (as a radius) and how tall from its middle what smokes or burns is | 0.25 by 0.15, 0.4 by 0.3, 1.2 by 0.2 |
| `smoke` | Smoke let out a second | 3, 5, 0.6 |
| `heat` | How hot it makes what it lets out, in kelvin over the air | 700, 250, 700 |
| `fuel` | Fuel let out a second, which burns; 0 for no fire | 8, 0, 2.5 |
| `jet` | How fast what it lets out comes out upward, in m/s | 1, 3.5, 1.2 |
| `lift` | How much heat lifts it: 1 as hot air rises | 1 |
| `curl` | How much its swirls are kept, 0 to 2 | 0.8, 0.5, 1 |
| `fade`, `cooling` | How fast smoke thins and heat is lost, a part a second | 0.08, 0.05, 0.1 and 0.8, 0.15, 1.1 |
| `drag` | How fast the air coming in at the box's windward sides is made the wind's, a part a second at the side | 8 |
| `burn`, `soot` | How fast fuel burns where it is hot, and how much smoke burning makes | |
| `colour`, `thickness` | The smoke's colour in the light, and how much a metre of thick smoke hides | grey, light grey, near black; 10, 8, 7 |
| `glow` | How bright its fire and its light are: 1 as they are | 1 |
| `lean` | How far the box leans downwind, 0 to 1 | 1 |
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
   have it), so a puff keeps its edges; where it would be carried out of the box it is carried
   once, so nothing piles up along the side it goes out at.
3. The source lets out smoke, heat and fuel, with a flicker, as much at the cell nearest its
   middle as it says (a ball a few cells across has no cell's middle at its own); its jet brings
   the air in it to that speed along the jet only, so the wind goes through it rather than round
   it. Fuel burns; smoke thins and heat is lost.
4. Heat lifts and smoke weighs; swirls are given back; and in a band three cells deep along the
   sides the wind blows in at, the air is brought to the wind's (`drag`). Only there: pulled toward
   the wind everywhere, the air a rising column draws in under it and pushes aside over it would
   be taken from it as fast as it came, and smoke in a breeze would hardly rise.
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

| Box | Cells | One step, the engine's threads |
|---|---|---|
| Campfire | 26,656 | about 7 ms |
| Smoke | 25,088 | about 6.5 ms |
| Fire | 25,088 | about 7 ms |
| 32×64×32 | 65,536 | about 14.5 ms |

(The same machine, at the same time, gave 5.6 ms for the campfire's old box of 18,432 cells and
4.1 ms for the chimney's old 12,800: the cost of a cell is as it was, and the boxes are bigger so
that a column bent over by the wind stays in them. On a quieter machine all are some half this.)

At 30 steps a second, a campfire takes some 2 ms of a frame's time on average, and boxes share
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
