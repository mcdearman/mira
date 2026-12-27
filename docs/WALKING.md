# Walking like a person

`mira.Walker` makes its entity someone on foot, who walks, runs, stops, turns, jumps and takes
stairs as people do. Nothing is played back: each foot is set down heel first, stays where it is
while it bears weight, and leaves by its toes, on whatever ground is there. It is among the
[features](FEATURES.md) that work as they come, wherever physics is (`PhysicsPlugin`, which
`mira-play` and the editor add).

```sh
cargo run --bin mira-play -- examples/walk
```

[`examples/walk/Walk.idl`](../examples/walk/Walk.idl) is a whole small game to copy: someone to
walk about with W A S D, a stair, a slope, a ledge and a wall, and someone else who goes round by
themselves.

## Adding one

In the editor, press Place, then Person, then Play. In a script:

```
let someone = M.place sys "Person" (Vec3 0.0 0.0 0.0)
```

In Rust, with a player to walk them:

```rust
use mira::physics::walker::Walker;

commands.spawn((Transform::from_xyz(0.0, 0.89, 0.0), Walker::default(), PlayerWalker::default()));
```

(`Walker` isn't in the prelude, where the navigation grid has one of its own.) They are given a
`CharacterController`, a collider and a plain figure, unless the entity has its own. The first
person put down from the list also has a `mira.PlayerWalker`; the ones after wait to be told.

What was given follows the settings: change `height` and the controller, the collider and the
figure are as tall, the feet staying where they are, with the game running or paused. A controller
or a collider of the entity's own is never changed.

Someone on foot faces -Z, and their entity's place is the middle of their height, as a character
controller's is. They walk about the world wherever they are kept in the scene, so one saved as a
prefab walks where the prefab is placed. How tall they are is `height`, and not the entity's scale,
nor that of anything it is under.

## Having them walk

`mira.PlayerWalker` listens to named actions and binds the usual keys to any that nothing is
bound to, so a game that binds its own ([INPUT.md](INPUT.md)) keeps them:

| Action | Usual keys | Controller |
|---|---|---|
| `walk_along`, `walk_across` | W and S, A and D | Left stick |
| `run` | Shift | Left bumper |
| `jump` | Space | Lower button |
| `look_along`, `look_across` | Arrow keys, or the mouse | Right stick |

Ahead is away from the camera. The scene's camera follows them, if it is nobody else's: one that
hangs from another entity, or that anything else moves, is left alone, and `camera: false` leaves
it alone always. The mouse turns it while the game has taken the cursor or a mouse button is held.

A script or an AI says where to go, and it holds until it says otherwise: the direction in the
world, how fast in metres a second, and whether to jump.

```
M.walk sys someone (Vec3 0.0 0.0 (0.0 - 1.0)) 1.4 False
```

In Rust that is the `WalkerControls` on the entity, which also has `look`, the way to look; for a
plugin it is eight floats, `mira.WalkerControls`. They jump once each time `jump` is asked for
after it was not.

Whatever steers a `CharacterController` steers a walker too, by the controller's
`desired_velocity`: give one a [`mira.Navigator`](NAVIGATION.md) and they walk where it sends them.
`WalkerControls` that say to go somewhere come first.

## What they are doing

`mira.WalkerState` is worked out each step, for a game to read: whether they are `afoot`, their
`speed`, how long they have been `airborne`, how far through a `stride` they are, and for the
`left` foot and the `right` whether it is `down`, how many times it has come down (`falls`), and
where (`at`), how hard (`strength`) and on what (`on`) it last did. A foot whose `falls` has grown
is a step to be heard, a print or a splash. Its strength is about a third at a walk, 1 at a run,
and up to 1.6 for a hard landing.

```rust
fn steps(walkers: Query<&WalkerState, With<PlayerWalker>>, mut heard: Local<u32>) {
    for state in &walkers {
        if state.left.falls != *heard {
            *heard = state.left.falls;
            // A sound at state.left.at, as loud as state.left.strength.
        }
    }
}
```

## Settings

Every one has a default. [`Walker`](../src/physics/walker/mod.rs) says what each is in full.

| To have them | Change |
|---|---|
| Taller, or smaller | `height`, `radius` (how far walls are kept off). Short legs go quicker, as a child's do |
| Quicker, or slower | `walk_speed` and `run_speed`, for the player; nobody goes faster than they run |
| Set off, stop or turn at once | `starting`, `stopping`, `turning` |
| Jump higher | `jump_height`, in metres, whatever gravity is; 0 for not at all |
| Take higher steps | `step_height` |
| Land lightly, or heavily | `landing` |
| Stroll, or march | `arm_swing`, `lean` |

They may be changed while someone walks.

## What they walk on

Whatever the physics says is solid: colliders of any shape, moving things, and a voxel world's
blocks. On a stair each foot goes to a tread, two at a time at a run; before a kerb it stops short
and on an edge it holds on. Feet lie along a slope. What moves takes them along: a lift, a cart or
a turntable, by however it is moved, and they go on with it through a jump. Walking off an edge
they fall, and land on their feet.

A `CharacterController` of the game's own now walks up any step no higher than its `step_height`
too, however slowly it goes; it used to stop at one that met it below its round foot. In the air it
goes as it did. It too walks about the world, whatever it is under.

## A look of your own

**A model with bones.** Put it on the walker's entity or on one below it. Its bones are found by
their names, whichever tool they come from (Mixamo, 3ds Max's biped, Unreal, Blender, a motion
recording), and it walks by them, at its own proportions, whichever way it was made to face, in
whatever units and wherever it hangs. Its clips go on playing on every bone that isn't the
walk's: fingers, a face, a tail. If a bone goes by another name, say which in `bones`; one given
no name is left to the clips, so that an arm can carry something:

```json
"mira.Walker": {"bones": [{"part": "Hips", "bone": "body_lower"}, {"part": "LeftForearm", "bone": ""}]}
```

A `mira.Reach` beside the model still has the last word: a hand reaches for a rail as they walk by.

**Parts of your own.** Give each entity just below the walker a `mira.WalkerPart` saying which it
is, and it is put there: `Hips`, `Waist`, `Chest`, `Head`, and `LeftUpperArm`, `LeftForearm`,
`LeftHand`, `LeftThigh`, `LeftShin`, `LeftFoot`, `LeftToes` and the same of the `Right`. A part is
modelled about the joint it begins at, as it is on someone who stands straight and faces -Z with
their arms hanging. The joints of someone 1.78 metres tall, in metres above the ground:

| Joint | Height | Out from the middle |
|---|---|---|
| Hips, waist, chest, head | 0.97, 1.10, 1.27, 1.52 | 0 |
| Shoulder, elbow, wrist | 1.425, 1.135, 0.87 | 0.185 |
| Hip, knee, ankle | 0.925, 0.49, 0.095 | 0.092 |

For another height they are in proportion. The plain figure is not drawn once any of these is
there, or a mesh or a model is. Set `plain` to false to have none at all, and `color` for what
colour it is.

**A model that something else moves**, an actor or a figure in a film, can have the legs without the
rest (a `mira.Actor` moves its own entity, which a `mira.Walker` on it would hold where it is):
`person` on its [`mira.Gait`](ANIMATION.md#gait-and-walking) has two legs go by the same curves,
wherever the entity is taken, and leaves the clip everything above the hips.

**A way of walking of your own.** The curves by which hips, knees and ankles bend, for any speed and
up or down a stair, are `mira::render::gait::people::Going`. [Parallax](PARALLAX.md)'s traveller, who also
climbs, swims and flies, is made from them.

## What one costs

Nothing in a game without one. Measured on one core of a shared server, a step and a frame at 60
a second, on a floor with 200 other things on it, and leaving out the drawing:

| | A frame |
|---|---|
| One person | About 0.02 milliseconds |
| A hundred, all walking or running | About 2.3 milliseconds |

That goes in about equal parts on their feet and bodies, on their character controllers, and on
putting the plain figures' 1,800 parts in their places. All plain figures share their meshes, so
they are drawn together.

## Not yet

Going backward and sideways without turning, crouching, crawling, climbing and swimming; being
knocked over; pushing what they walk into; hands on rails by themselves. A camera that hangs from a
walker turns as they do, so it is of use for looking on, but not for steering them any way but ahead.
