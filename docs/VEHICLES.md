# Vehicles

`mira.Vehicle` makes its entity something that drives: a body on sprung wheels whose tyres hold,
slide and spin, from a small car to a bus. It is among the [features](FEATURES.md) that work as
they come, wherever physics is (`PhysicsPlugin`, which `mira-play` and the editor add).

```sh
cargo run --bin mira-play -- examples/drive
```

[`examples/drive/Drive.idl`](../examples/drive/Drive.idl) is a whole small game to copy: a car to
drive with W A S D, the arrows or a controller, a van that drives itself, a camera that follows,
a road, a ramp and crates.

## Adding one

In the editor, press Place, then Car, then Play. In a script:

```
let car = M.place sys "Car" (Vec3 0.0 0.0 0.0)
```

In Rust, with a player at the wheel:

```rust
commands.spawn((Transform::from_xyz(0.0, 0.6, 0.0), Vehicle::car(), PlayerDriver::default()));
```

It is given a collider, a body and a plain look, unless the entity has its own. The first car put
down from the list also has a `mira.PlayerDriver`; the ones after it wait to be told.

What it was given follows its settings: change `size` and the collider is made again, change
`mass` and it weighs that. A collider or a mass of the entity's own is never changed, and its
springs are fitted to what it does weigh.

A vehicle faces -Z, and its entity's place is the middle of its weight. It has to be at the top of
the scene and not under another entity, as every body that forces move does. So a vehicle saved as a prefab
will not drive where the prefab is placed, since what is in a prefab is put under the entity it
is placed as; the log says so. List it as a [feature of the game's own](FEATURES.md#your-own)
instead.

## Driving it

`mira.PlayerDriver` listens to three actions, `drive`, `steer` and `handbrake`, and binds the
usual keys to any of them that nothing is bound to, so a game that binds its own
([INPUT.md](INPUT.md)) keeps them.

A script or an AI drives by saying what it wants, which holds until it says otherwise:

```
M.drive sys van 0.3 0.6 0.0 0.0
```

Those are the throttle (1 is all it has; below nought slows it, and backs it up once it has
stopped), the wheel (-1 full left, 1 full right), the brake and the handbrake. In Rust they are
the `VehicleControls` on the entity, and `mira.VehicleControls` is four floats for a plugin to
write. `mira.VehicleState` is what it is doing: its speed along the way it faces, how far its
front wheels are turned, and for each wheel whether it is on the ground and where, how hard it
is pressed, how much it slides and how fast it turns.

## Settings

Every one has a default. [`Vehicle`](../src/physics/vehicle/mod.rs) says what each is in full.

| To have it | Change |
|---|---|
| Quicker, or faster | `power`, `pull` (how hard it sets off), `top_speed` |
| Roll on, or slow by itself | `engine_brake`: how hard its engine holds it back once the throttle is let go |
| Turn tighter, or sooner | `lock`, `steering` |
| Hold the road, or slide | `grip`; which axles are `drives`; `mira.Footing` on the ground |
| Tip over | `steadiness` down (0 leaves it to the driver), `weight_height` up |
| Harder to tip over | `steadiness` up to 1 |
| Soft and floating, or hard | `bounce`, `damping`, `travel`, `anti_roll` |
| Another size | `size`, `clearance`, `mass`, and `axles`, each with its place, its width and whether it steers, drives and is held by the handbrake |

`Vehicle::car()`, `van()` and `bus()` are three to start from. The bus has no steadiness at all,
and rolls over if it is swerved at speed. Settings may be changed while it drives.

## What it drives on

Wheels stand on whatever has a collider, moving things included, and push back on them. What a
surface is like is `mira.Footing` on the thing that is driven on; without one it is a good road.
`Footing` has `road`, `gravel`, `grass`, `sand`, `mud` and `ice`. [Land](LAND.md) holds as what it is
at each place, be that grass, soil, sand, rock, snow or ice, unless it has a `mira.Footing` of its own.

Voxel ground has no colliders of its own, so vehicles do not stand on it yet.

## Ground of your own reckoning

A game whose ground is no collider, or whose tyres are each their own, can find for itself what
each wheel stands on and have the rest worked out as it is here. `Vehicle::forces` takes a `Stand`
for each wheel that touches (how far it is pressed up from hanging free, where it touches, which way
the ground faces and how fast it moves there, and its footing), the controls and a `VehicleState` to keep, and gives the force on the body
in that step and how it turns it. The entity has a body and a collider and no `mira.Vehicle`, or it
would be driven twice.

```rust
let foot = place.rotation * (settings.hub(n) - Vec3::Y * (settings.wheel_radius + settings.hang()));
```

is where a wheel's lowest point hangs, from the middle of the weight.
[`examples/field_trip`](../examples/field_trip/src/vehicle.rs) does this: its fields are bumpier
than they are drawn, and its tyres burst one at a time.

The springs are then made for 9.81 m/s² down, whatever `PhysicsSettings` says, where those of a
`mira.Vehicle` are made for the scene's own gravity.

## A model of your own

Put the model on the vehicle's entity, or on one just below it, and the plain look is not drawn.
Set `plain` to false to have none at all. For wheels that turn, give each wheel's entity, just
below the vehicle, a `mira.VehicleWheel` with its number: the front left is 0, the front right 1,
the next axle's 2 and 3. It is then put where the wheel is, and steers, rolls and rides up and
down with it. A wheel is modelled with its axle along X.

## Not yet

Gears and the sound of an engine, damage, tyres that burst, trailers, two wheels, and tracks.
