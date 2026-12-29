# Features: things that work as they come

A feature is something you put down once and it works: a car that drives, someone who walks, land
without end, a sky with the time of day in it. This is what there is, how each is put in a
game, and how to write one of your own. Which come next, and why, is in
[the design](superpowers/specs/2026-12-26-features-design.md).

| Feature | What it is | More |
|---|---|---|
| Car, Van, Bus | A vehicle on sprung wheels, for the player or a script to drive | [VEHICLES.md](VEHICLES.md) |
| Block | A metre of rock, wood, earth, bronze or cloth, worked out and not photographed; the same can be put on any mesh | [SURFACES.md](SURFACES.md) |
| Sky | Air, a sun that goes round, clouds, stars and a moon by the time of day, and the light that comes of them | [SKY.md](SKY.md) |
| Person | Someone on foot, who walks, runs, jumps and takes stairs as people do | [WALKING.md](WALKING.md) |
| Land | Ground without end, solid and made as one goes: hills, mountains, mesas, dunes, plains, islands or a shape of the game's own | [LAND.md](LAND.md) |
| Grass | A meadow, a lawn or dry tussocks wherever the ground would have grass, blown by the wind and trodden down | [GRASS.md](GRASS.md) |
| Wind, Fan | The day's wind, which flags, ropes, smoke and dust go with, and air blown where it is put | [WIND.md](WIND.md) |
| Rope, Chain | Rope, chain or cable that hangs, swings, drapes and streams in the wind; tie either end to the world or to anything, and what is dynamic swings on it and pulls it | [ROPES.md](ROPES.md) |
| Flag, Curtain, Sheet | Cloth that flies from a pole in the wind, hangs from a rail and is pushed aside, or falls and drapes over what is under it; held to the world or to anything, which it follows | [CLOTH.md](CLOTH.md) |
| Water | A pond, a lake or a sea that fills what is lower than it: things float in it, people wade, cars drive through, and all of them stir it | [WATER.md](WATER.md) |
| Jelly, Ball, Beach ball, Cushion | What squashes, wobbles and springs back: a jelly that wobbles when knocked, balls that bounce and roll, a cushion a crate sinks into; the same on any mesh | [SOFT_BODIES.md](SOFT_BODIES.md) |
| Ragdoll | A limp body, as a person's is, that falls on whatever is there; anyone on foot goes limp so when they are knocked down, and gets up again | [RAGDOLLS.md](RAGDOLLS.md) |
| Glass pane, Crate, Wall | Glass that shatters, a crate that bursts into boards, a brick wall a car goes through: things that break into pieces when hit hard | [BREAKING.md](BREAKING.md) |
| Explosion, Barrel | A blast that throws what is near it about, breaks what breaks and blows cloth away; barrels that go off when knocked, one after another | [BLASTS.md](BLASTS.md) |
| Campfire, Smoke, Fire | Smoke and fire that rise, curl, drift with the wind and go round what is in their way: a campfire of logs whose flames light what is round, a column from a chimney or a smouldering heap, an area burning | [SMOKE.md](SMOKE.md) |

[Physics Yard](PHYSICS_YARD.md) has the wind, ropes, cloth, soft bodies, ragdolls, breaking, blasts and smoke all in one yard, with a car to drive into them.

## Putting one down

| From | How |
|---|---|
| The editor | Place, under "Ready to play with". It goes on the ground in the middle of the picture, and Undo takes it back |
| An Idyll script | `M.place sys "Car" (Vec3 0.0 0.0 0.0)`, which gives its entity, or `M.noEntity` if the game has none of that name |
| An agent, over MCP | `mira_features` says what there is; `mira_place` puts one down |
| Rust | `mira::feature::place(world, "Car", ground)`, or its component on an entity: `Vehicle::car()` |
| C | `api->feature_place(system, MIRA_STR("Car"), &ground)` |
| A scene file | Its component, by name: `"mira.Vehicle": {}` |

A place is where on the ground it stands; the feature knows how far above that its entity is. Where
[land](LAND.md) is higher than the place that is given, it stands on the land. A
sky is everywhere, wherever it is put.

## What they have in common

- One component is enough, and `{}` is a good one: every setting has a default.
- It brings what it needs (a body, a collider, a plain look) and leaves alone what the entity
  has already.
- The settings are saved with the scene, and so is what it was given (its body, say), which goes
  on following them. What it is doing as the game runs is in other components and is not.
- It costs nothing in a game that has none.

## Your own

Whatever a game puts down more than once can be listed beside the engine's:

```rust
app.add_feature(
    Feature::new("Hearse", "Long, black and in no hurry.")
        .with(Vehicle { top_speed: 12.0, paint: Color::rgb(0.01, 0.01, 0.012), ..Vehicle::van() })
        .lifted(0.9)
        .leaning(),
);
```

`with` gives a component to each one that is put down, and `with_first` to the first only, as a
player's controls are. `lifted` is how far above the ground its entity is (`standing` for
at its height), and `leaning` has it lie along a hillside, as what has wheels must. The components have to
be registered (`App::register_type`). One of the same name as another takes its place in the
list, so a game can have a "Car" of its own.
