# Animation

A model file's skeleton and clips are played by an `Animator`, which the engine gives an
entity with a `Model` that has them. What it plays is said one of two ways, both plain data
that scenes save, the engine app shows, agents set over [MCP](MCP.md) and scripts set as
[data](PLUGINS.md#any-registered-component-as-data).

## One clip: `Playing`

`Playing { clip, time, speed, fade }` beside the model plays one clip, looping. Change
`clip` and the animator cross-fades to it over `fade` seconds; `time` is kept up with how far
into the clip it is, so a saved scene comes back mid-stride.

## States and how to go between them: `AnimationGraph`

An animation graph is the states a model can be in and when it goes from one to another,
the way a state machine with blend trees is in other engines. What drives it is the game's
own [signals](SIGNALS.md).

- **A state** plays one clip (`clip`), or blends several by the number a signal holds
  (`blend` and `points`): an idle at 0, a walk at 1.5 and a run at 4, blended by
  `player.speed`. Blended clips are kept in step, each at the same part of its own cycle, so
  feet come down together; the state's cycle is between theirs. `speed` scales it.
- **A transition** goes from a state (`from`; empty or `*` for any) to another (`to`) when
  the signal `when` is true, once `after` of the state's cycle has played (0 for any time,
  0.9 to finish a swing first), cross-fading over `fade` seconds. The first that may be
  taken is.
- **`state`** is the state it is in, kept up to date. Set it (from a scene file, the engine
  app, an agent) and the graph goes there.

```rust
use mira::render::{AnimationGraph, AnimationState, AnimationTransition};

let graph = AnimationGraph::new("ground")
    .with_state(AnimationState::blend("ground", "player.speed", [(0.0, "Idle"), (1.5, "Walk"), (4.0, "Run")]))
    .with_state(AnimationState::clip("air", "Jump"))
    .with_transition(AnimationTransition::new("ground", "air", "player.airborne").with_fade(0.1))
    .with_transition(AnimationTransition::new("air", "ground", "player.on_ground"));
commands.entity(character).insert(graph);
```

From a Meadow script it is the same as JSON:

```
M.setComponentValue sys character "mira.AnimationGraph" "{\"states\": [{\"name\": \"walk\", \"clip\": \"Walk\"}, {\"name\": \"run\", \"clip\": \"Run\"}], \"transitions\": [{\"from\": \"walk\", \"to\": \"run\", \"when\": \"fast\"}]}"
```

A model with a graph plays what the graph says, and not a `Playing`.

## By hand

`Animator::play(name, fade, offset)` cross-fades from code, and its `pose` can be changed
before it is skinned: `reach` (two-bone inverse kinematics), `turn` and `shift` for
procedural motion, and `gait::walk` for feet that keep to the ground.

## Not yet

Blends in two dimensions, layers and masks in the graph, retargeting a clip from one
skeleton to another, and root motion driving the character are still to come
([ROADMAP.md](ROADMAP.md)).
