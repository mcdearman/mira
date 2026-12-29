# Ragdolls: bodies that go limp

`mira.Ragdoll` makes its entity a limp body, as someone is who has fainted: it falls on whatever is
there and lies as it falls. And anyone on foot (a [Person](WALKING.md)) goes limp the same way
when they are knocked down, falls on from the very pose they were in, and gets up again once they
have lain still a while. Both are among the [features](FEATURES.md) that work as they come,
wherever physics is (`PhysicsPlugin`, which `mira-play` and the editor add).

## The body

A ragdoll is fourteen parts, each a body of its own: the hips, the belly, the chest, the head, and
each upper arm, forearm (with its hand), thigh, shin and foot. They weigh what people's parts do
against the whole (Dempster's figures, as Winter gives them): of 75 kg, a thigh is 7.5, the head
6, a forearm and hand 1.65, a foot 1.1. The chest, belly and hips are boxes, as is the head, which
would roll if it were a ball; the limbs are capsules.

They are joined as people's are, and turn there only as far:

| Joint | How it turns |
|---|---|
| Knees | Bend the shin back, up to 2.4 radians (about 140°), and not forward |
| Elbows | Bend the forearm forward, up to 2.5 radians, and not back |
| Hips | In a cone of 1.1 radians about forward and down: a leg goes up in front much further than behind; a little twist |
| Shoulders | In a cone of 1.4 radians about out, forward and down: up to level at the side, a little behind, not into the chest; some twist |
| Ankles | In a small cone about toes a little down: further down than up; a little roll |
| Back, at the waist and the chest | A little each way (0.35 and 0.3 radians), and a little twist |
| Neck | 0.6 radians each way, and the head turns up to 0.9 |

Two parts joined to each other don't collide; the rest do, so legs don't cross through each other.

## Adding one

In the editor, press Place, then Ragdoll, then Play. In a script:

```
let body = M.place sys "Ragdoll" (Vec3 0.0 0.0 0.0)
```

In Rust:

```rust
use mira::physics::ragdoll::Ragdoll;

commands.spawn((Transform::from_xyz(0.0, 0.98, 0.0), Ragdoll::default()));
```

It is put down standing, a moment before it goes: the knees giving, the back and head a little
forward. Its entity is the middle of its hips, facing -Z as a person does, and follows them as
it falls; whatever is put on the entity or under it goes along. The parts are bodies at the top of
the scene and are not saved, so a scene brings a ragdoll back standing where its hips were, to
fall again. Change a setting and it is made again where its hips are.

## Settings

| Setting | What it is | Usually |
|---|---|---|
| `height` | How tall it is standing, in metres | 1.78 |
| `mass` | How heavy, in kilograms, shared out as above | 75 |
| `stiffness` | How stiff its joints are, 0 as loose as can be to 1 as one who is tense | 0.35 |
| `muscle` | How hard it tries to hold itself as one who stands: 0 out cold, 1 with all a person's strength, which slows the fall but can't keep it up | 0 |
| `plain`, `color` | Whether it is drawn as the plain wooden figure a Person is, and what colour | yes |

Settings past reason are taken as far as reason goes (a height that is no number is the usual
one, and so on).

## Knocking someone down

A person goes down by themselves when something that moves hits them hard enough: a car, a crate
thrown at them, someone falling on them. What counts is the speed the hit would give them, from
how fast it came at them and how heavy it is against them: a car at 3 m/s does, a football at
15 m/s does not. What hit them goes on as it would have, having lost only what it gave them. One
who runs into a parked car isn't knocked down by it.

A game or an agent knocks someone down by putting `mira.KnockedDown` on them:

```
M.knockDown sys someone (Vec3 0.0 0.0 (0.0 - 4.0)) 0.7
```

or, in any language, `"mira.KnockedDown": {"push": [0, 0, -4], "at": 0.7}`. The push is which way
and how hard, as the speed it gives them in metres a second, and `at` is how high on them, from 0
at the soles to 1 at the top of the head: the parts there take all of it, those far from there a
third, so a push at the chest topples them and one at the knees takes their legs away. In Rust,
`mira::physics::ragdoll::knock_down(world, someone, push, at)` does it at once, and
`get_up(world, someone)` has them up.

While they are down `mira.KnockedDown` stays on them, its push nought once it has been given (set
it again to push them again), so anything can see who is down. Take it off and they get up. Put
on a ragdoll, it is a push, and goes once given.

How each person falls is their `mira.Falls`, or its defaults:

| Setting | What it is | Usually |
|---|---|---|
| `hit` | How hard a hit must be to knock them down: the speed it would give them, in m/s; 0 for never by a hit | 2 |
| `gets_up` | How long they lie still before they get up, in seconds; 0 to stay down until the game has them up | 3 |
| `mass` | How heavy they are; 0 for as heavy as people of their height (75 kg at 1.78 m) | 0 |
| `stiffness`, `muscle` | As a ragdoll's | 0.35, 0 |

## What happens when they go down

The ragdoll is made of the person's own body: the same measurements (those of their model's
bones, if it has them), each part where that bone was the last step and turned as it was, moving
as it was going over the last two steps. So one who runs into a wall, or is hit while running,
falls on the way they ran.

Their collider is taken off while the parts are what is solid of them, and their entity is kept at
their hips, facing the way their hips do, so a camera that follows them follows them down.
Whatever they look like follows the ragdoll: the plain figure, the parts of a game's own
(`mira.WalkerPart`), or the bones of their model.

Getting up is simple: once they have lain still for `gets_up` seconds they stand again where
their hips lie, on the ground below, facing the way their hips did, and their pose goes over from
how they lay to standing in under half a second. Then they walk on as before.

## Reading what is there

Every part has a `RagdollPart` (in Rust): whose it is and which (0 the hips, 1 the belly, 2 the
chest, 3 the head, 4 and 5 the upper arms, 6 and 7 the forearms, 8 and 9 the thighs, 10 and 11 the
shins, 12 and 13 the feet, the left before the right), for a game to know whose arm a shot hit.

## What it costs

Measured with `cargo test --release -p mira --lib -- --ignored a_step_of_ragdolls_costs
--nocapture`, on the 4-core cloud machine the engine is built on, over the frame of a world with
none: one ragdoll falling and tumbling costs about 90 µs a step, and lying still (asleep) about
30; twenty at once about 1.8 ms a step falling and 0.5 ms lying. A ragdoll that lies still sleeps
after two to seven seconds, all of it together, and costs little more than its colliders being
there.

## Joints and motors, for a game's own

What a ragdoll is made of is there for anything:

- `JointKind::Socket { axis_a, axis_b, swing, twist }`: a shoulder or a hip. The anchors are held
  together, b's axis is kept within `swing` radians of a's, and b turns about it within `twist`
  (least, most) of how it is when the two are turned alike.
- `mira.JointMotor { target, strength, quickness }` beside a joint turns b toward `target` (its
  turn in a's own space) with no more than `strength` newton-metres, closing `quickness` of what
  lies between each second; with no quickness it holds the joint still, as stiffness does. A
  joint with a motor, even one of no strength, is also warm started: it begins each step pushing
  as it ended the last, which keeps what lies on its joints still. (One without starts afresh each
  step, so that a scene saved and loaded goes on exactly as it would have.)
- Two bodies joined to each other don't collide, and sleep and wake together.
- Hinges stop at their `limits` as sockets do at their cones.
- What a step leaves pulled more than two centimetres apart at a joint, as an impact can, is put
  back together where the step ends.
