# Worlds and simulation as features of Mira: design

Chris, 26 December 2026: "It might be cool to include some of the core procedural and
simulation aspects of this into mira as easily addable features for any game."

"This" is what two games built in a day apart from each other: Parallax (a time ship, with
made-up planets, rock, skies, grass and a traveller who walks) and Field Trip (a school bus
chased across endless fields). This says what of theirs becomes Mira's, what one of these
features is like to use, and in which order they are built.

The test for each: in an empty project it takes a few lines or a few clicks, and what comes up
is worth looking at before anything is set.

## What a feature is

Mira has a way already, and these follow it: a component is data, a plugin adds the systems,
and anything reflected can be reached by a scene, the inspector, an Idyll script and an agent
alike. Actors (`mira.Actor`) and walking (`mira.Gait`) are made so. What Mira has not had is
the promise that one component is enough. So a feature is:

1. **One component** (`mira.Vehicle`), or one resource where there can be only one of a thing
   (`mira.Sky`). Every setting has a default, so `{}` is a good one.
2. **It brings what it needs.** Put on an entity with nothing but a place, it adds the body, the
   collider and a plain look of its own. Whatever the entity has already, it leaves alone: a
   game's own model replaces the plain one.
3. **Settings are kept, workings are not.** What is worked out lives in a second component
   (`mira.VehicleState`), read by name and never saved. What the player or a driver asks for is
   a third, small one (`mira.VehicleControls`), so that steering never rewrites settings.
4. **It is there and costs nothing.** Its plugin comes with the part of the engine it is made of
   (vehicles with `PhysicsPlugin`); its systems find nothing to do until there is one. `require` stays for parts that change how the whole game
   is drawn or stored, as voxels do.
5. **It is listed.** The plugin says once what the feature is called, what it is and what is
   put down (`App::add_feature`). The editor's Place panel and the agents' `mira_features` tool
   both read that list, so a feature is in every one of them from the day it is written, and so
   is a game's own.

| From | Adding a car |
|---|---|
| Rust | `commands.spawn((Transform::from_xyz(0.0, 1.0, 0.0), Vehicle::default(), PlayerDriver::default()))` |
| The editor | Place, Car; Play |
| Idyll | `M.place sys "Car" ground`, then `M.drive sys car throttle steer brake handbrake` |
| An agent | `mira_features`, then `mira_place` with `Car` |
| A scene file | `"mira.Vehicle": {}` |

## What is lifted, and what stays

| Feature | From | State there |
|---|---|---|
| **Vehicles**: sprung wheels, tyres that grip and slide, any size from a car to a bus | Field Trip | Finished, merged |
| **Noise and surfaces**: the noises both games wrote for themselves, and pictures, relief and roughness made from them | Both | Parallax's is finished, in PR 200 |
| **Terrain** without end: fine near, coarse far, made on background threads; hills, mesas and mountains as styles | Both | Being built in Parallax |
| **Water**: lakes and coasts, waves, foam and shore; what wades, floats and falls in moves it | Parallax | Being built. Mira has a first one (`WaterSurface`), reached only from Rust |
| **Sky**: air, sun, clouds and stars from a time of day | Parallax | Finished, in PR 200 |
| **Grass and ground cover** | Both | Finished in Parallax |
| **Walking like a person**: heel and toe, stairs, lean, landing | Parallax | Finished. Goes into `mira.Gait` and not beside it |
| **Marks and dust**: tracks, footprints, what wheels and feet throw up | Field Trip | Finished, merged |
| **Sound from code**: filters, struck things, loops that join | Both | Finished |

Stays in the games, because it is what makes them those games: the ship and its hall, the mask,
the traveller's coat and pack, each planet's own recipe; the county's roads and farms, the
police and their tactics, powerups, the flag, the readouts, every model. Flying down from space
stays until it has been played: it may become a feature, and it is too young to say.

A doorway into a bigger room, clear glass and light in a room are in the engine in PR 200
already ([ROOMS.md](../../ROOMS.md) there). They want steps 1 and 5 to be features by the rule above.

## One question they all ask

Terrain, water, grass, wheels, feet and marks all ask what the ground is at a place. Each
feature asks the physics first, which is there today and right for any level. When terrain
lands it answers the same question for land that is worked out and not stored, by one trait
(height, normal, water's level) that a game's own land may implement too. Field Trip's county
is such a one. The trait's shape is Parallax's to settle, since endless ground is being built there.

What a surface is like to stand on is asked apart from that: `mira.Footing` on whatever is
stood on (grip, drag, roughness, dust), with a good road for whatever doesn't say.

## Order

1. **Vehicles**, with the list of features and the Place panel's part of it. First because it is
   finished, neither game is changing it, and it needs nothing else here.
2. **Noise and surfaces**, once PR 200 is in: the next four are made of them.
3. **Terrain**, then **water**, taken from Parallax as they are finished there.
4. **Sky**, then **grass**.
5. **Walking like a person.**
6. **Marks and dust**, then **sound from code**.
7. **The games onto the shared ones**, agreed with each game's thread, one feature at a time. A
   move is made only when pictures of the game before and after are the same and its driving or
   walking tests pass unchanged.

Each is a pull request of its own, with tests, a page in `docs/` and a sample to copy.

## Where it meets the roadmap

- Phase 8 asks for "foliage, water, weather and time of day as engine features (lifted from the
  demos)" and streaming of what is not voxels: features 2 to 4 are that, all but weather.
- Phase 16's rivers and ocean grow from the same water. Its particles on the card are not here.
- Phase 13's physical sky with aerial perspective goes further than the painted sky; the
  painted one's settings (sun, air, clouds) are made so that it can take over beneath them.
- Phase 4's animation gains the walk. Vehicles were in no phase: they are added to phase 4.

## Vehicles, in particular

- Settings: size, mass, how high the weight is, axles (each with its place, width and whether it
  steers, drives or is held by the handbrake), wheel size, power, pull, steering, springs, grip.
  Ready ones to start from: car, van, bus. The bus is Field Trip's.
- **Steadiness** is one setting, 0 to 1: how much a hand on the roof keeps it upright. The
  default car has some, so that a first try at driving doesn't end on its roof; the bus has none.
- Wheels stand on whatever is solid, moving things included, and push back on them.
- A wheel's look follows its spring, its turn and its roll: the plain ones by themselves, a
  game's own by `mira.VehicleWheel` on the child that is the wheel.
- `mira.PlayerDriver` drives it by the player's keys or controller, by named actions a game can
  bind anew.
- Not yet: gears and engine sound, tyres that burst, damage, trailers, two wheels, tracks. Bursting
  comes with the move of Field Trip.
