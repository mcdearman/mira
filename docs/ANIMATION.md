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
- **In two dimensions**, a state blends by two signals (`blend` and `across`), each point
  at a value of both (`at` and `across`): walks forward, back and to each side, blended by
  how fast the character goes forward and sideways. Points may be anywhere; each weighs
  more the nearer it is, and plays alone at its own point.
- **A transition** goes from a state (`from`; empty or `*` for any) to another (`to`) when
  the signal `when` is true, once `after` of the state's cycle has played (0 for any time,
  0.9 to finish a swing first), cross-fading over `fade` seconds. The first that may be
  taken is.
- **`state`** is the state it is in, kept up to date. Set it (from a scene file, the engine
  app, an agent) and the graph goes there, fading as a transition does.
- **`root_motion`**: on, how the clips move the root bone over the ground (`root_bone`;
  empty for the skeleton's first root) moves the entity instead, turned and scaled as the
  entity is. A walk carries the character as far as its feet go, with no sliding, and the
  root stays over the entity; its rise and fall stay in the pose. With `root_turn` on as
  well, how the clips turn the root about the up axis turns the entity too, and the root
  keeps facing the way the entity does: a turn on the spot turns the character, and a walk
  around a bend goes around it. It is off by default, since most walks sway their hips a
  little, which would rock the character (and a camera behind it).
- **`layers`** are more state machines played over the graph's, each over all before it,
  with `states`, `transitions` and `state` of their own: an upper body that waves or aims
  while the legs walk. A layer plays on the bones it names in `bones` and every bone below
  each (empty for all of them), and shows by `weight` (0 to 1), or by the number the signal
  `weight_signal` holds. It replaces the pose below on its bones, or, `additive`, adds how
  its clips move from their first frame: a lean, a breath or a flinch on top of whatever
  plays. Layers play in place; only the graph's own states carry the entity.

```rust
use mira::render::{AnimationGraph, AnimationLayer, AnimationState, AnimationTransition};

let graph = AnimationGraph::new("ground")
    .with_state(AnimationState::blend("ground", "player.speed", [(0.0, "Idle"), (1.5, "Walk"), (4.0, "Run")]))
    .with_state(AnimationState::clip("air", "Jump"))
    .with_transition(AnimationTransition::new("ground", "air", "player.airborne").with_fade(0.1))
    .with_transition(AnimationTransition::new("air", "ground", "player.on_ground"));
commands.entity(character).insert(graph);

let strafing = AnimationGraph::new("move")
    .with_state(AnimationState::blend_2d("move", "player.forward", "player.sideways", [
        (0.0, 0.0, "Idle"), (1.0, 0.0, "Walk"), (-1.0, 0.0, "WalkBack"), (0.0, -1.0, "StrafeLeft"), (0.0, 1.0, "StrafeRight"),
    ]))
    .with_root_motion("Hips");

// Turning on the spot, the character turns as the clip does.
let turning = AnimationGraph::new("turn").with_state(AnimationState::clip("turn", "TurnLeft")).with_root_motion("Hips").with_root_turn();

// Waving with the right arm, as much as `player.greeting` says, while walking.
let waving = graph.with_layer(
    AnimationLayer::new("arm", "down")
        .with_state(AnimationState::clip("down", "ArmDown"))
        .with_state(AnimationState::clip("wave", "Wave"))
        .with_transition(AnimationTransition::new("down", "wave", "player.greeting"))
        .on_bones(["RightShoulder"])
        .weighted_by("player.greeting"),
);
```

From an Idyll script it is the same as JSON:

```
M.setComponentValue sys character "mira.AnimationGraph" "{\"states\": [{\"name\": \"walk\", \"clip\": \"Walk\"}, {\"name\": \"run\", \"clip\": \"Run\"}], \"transitions\": [{\"from\": \"walk\", \"to\": \"run\", \"when\": \"fast\"}]}"
```

A model with a graph plays what the graph says, and not a `Playing`.

## Clips from other files: retargeting

A `Model` plays its own file's clips, and those of the files it names in `animations`,
made for its skeleton: a library of walks, runs and jumps made once and played by every
character, however each is built.

```rust
commands.entity(character).insert(Model::new("people/citizen.glb").with_animations("moves/run.glb"));
```

or, from a scene file or a script, `{"name": "people/citizen.glb", "animations": ["moves/run.glb"]}`.

- Bones are matched by name, without case, without anything up to a `:` (`mixamorig:Hips`
  is `Hips`) and without what isn't a letter or a digit (`Left_Arm` is `LeftArm`), in any
  script. A name with no letter or digit matches nothing. A bone with no namesake rests.
- Each bone is turned in the model's space as its namesake is turned from where it rests,
  so rigs whose bones point their own axes different ways, or that stand under a turned and
  scaled armature (as Blender's do), take the same pose. Both should rest in the same pose
  (both in a T, say).
- The hips (the highest bone the clip moves from place to place) go as far as the clip's,
  times how much higher or lower they rest; every other bone keeps its own length.
- The clips are made once for each model file and animation file, and shared by every
  character of that model. Each clip is sampled at its keys, up to 1024 of them; a clip that
  only steps from pose to pose still steps. A model plays from at most 16 files, and one
  file's clips are made within a bound of work (a file of very many long clips for a big
  skeleton has those past it left out, with a warning).
- A clip of the same name as one before it (the model's own first) isn't reached by name.

Rigs whose names differ more than in spelling (Unreal's `pelvis`, `spine_01` and
`upperarm_l` for Mixamo's `Hips`, `Spine` and `LeftArm`) are matched by a map of bones: each
pair says which bone of the clips' skeleton (`from`) a bone of the model (`to`) follows.

```rust
Model::new("people/guard.glb").with_animations("moves/run.glb").with_bone("Hips", "pelvis").with_bone("LeftArm", "upperarm_l")
```

or, in a scene or from a script, `"bones": [{"from": "Hips", "to": "pelvis"}]`. The map is
looked at before names: a bone in it follows the bone it names (one mapped to `""` rests,
even with a namesake), and the rest are matched by name as before. Its names are matched as
names are, whatever their spelling; the first pair for a bone is it, and only the first 1024
pairs are looked at. A map changed makes the clips again.

`AnimationClip::retargeted(from, to)` does the same from code (`retargeted_by(from, to, map)`
with a map), with `GltfScene::nodes` as the skeleton a file's clips were made for.

## Recorded motion

Motion capture (a suit, cameras, a phone app) and the libraries of motion it fills (the CMU
library, say) keep their recordings in BVH files: a skeleton and its motion, frame by frame. A
`.bvh` file is read as a model file is, so a recording is played as any file of clips is:

```rust
// On a character, retargeted to its skeleton: its one clip is named for the file.
Model::new("people/citizen.glb").with_animations("mocap/walk.bvh").with_bone("Hips", "Bip01 Pelvis")
// On its own, as an animated rig: the recording's skeleton, drawn as a figure of bones.
commands.spawn((Transform::from_scale(Vec3::splat(0.01)), Model::new("mocap/walk.bvh"), Playing::new("walk")));
```

- The skeleton rests where the file's offsets put its joints, unturned: for most recordings,
  standing in a T, which is what a model's bones are matched from. Its joints are named as
  the file names them, and the end of a chain (`End Site`) after its joint, `Head_end`.
- Each joint turns as the file lists its channels (`Zrotation Xrotation Yrotation` is about Z,
  then X, then Y), in degrees; a joint with position channels moves there, and one without
  stays at its offset.
- Distances are the file's own, mostly centimetres. Retargeted, that doesn't matter: the hips
  go as far as the recording's, times how much higher the model's rest. On its own, scale
  the entity.
- A recording is read whole, up to 256 MiB, 1024 joints and 64 million numbers of motion.

An agent does it with [`mira_import_animation`](MCP.md): given `onto`, a character, its model
plays the recording too and plays it now, and the answer names the character's bones the
recording moves and those that rest, with the recording's own bones, so that the rest can be
matched with `bones` and the recording imported again; given no character, a new rig plays
it, standing where it is put (`at`) and as tall as asked (`height`; one taller than 3 units,
as recordings in centimetres or inches are, stands as tall as a person unless asked).

### Recording motion

What a character does as the game plays it (its clips and graph, its gait and reaching, and
the entity moving as a whole, as root motion moves it) is recorded to a BVH file by a
`mira.MotionRecording` on it: `file` (a `.bvh` in the asset folder), `seconds` of game time
(5; at most 600), `fps` (30; 1 to 240) and `replace` (to write over a file there). The game
records from the next frame, writes the file when the seconds have played, and keeps the
recording, `done`, with the `frames` it holds, or the `problem` that stopped it. A paused game
records nothing; a slowed one records slowly.

```rust
commands.entity(character).insert(MotionRecording::new("recordings/wave.bvh", 3.0));
```

The recording's joints rest where the model's rest, square to the model, and turn each frame
as the model's bones turned from their rest: read again, it rests as the model does, plays on
it as it played, and is retargeted to others as any recording is. Scale is not kept.

An agent records with [`mira_record_animation`](MCP.md) and reads the entity's
`mira.MotionRecording` until it is `done`.

## Seen from outside

An agent or a script reads a model's `mira.Animator` by name: the clips it can play (each
`name` and `duration`), its skeleton's `bones` by name in their places, what is `playing`,
and its `speed`; `playing` is the clip's own name, which names it and no other. That is what
to name in a `mira.Playing` or a `mira.AnimationGraph`. It is never set: the model makes it.
`mira.Reach` (limbs reaching for targets in the world, each naming its bones by their
places) is saved and set like any component: a limb left out of it is as one is made
(reaching all the way, easing over a quarter of a second), one set again each frame (a
script moving its target) goes on easing from where it was, a limb naming bones the
skeleton hasn't or a target that is no number reaches for nothing, and only the first 32
limbs reach. `mira.Gait` (legs that step for themselves, `mira.Leg` each, moving to
`mira.GaitPattern`s) is the same: a leg's resting place is worked out from the skeleton as it
first steps, a gait set again (each frame by a script, or one value by an agent) walks on from
where its feet were, a gait naming bones the skeleton hasn't, or with no pattern, does nothing,
values that are no number are taken as a gait is made, and only the first 16 legs step.

## Gait and walking

`mira.Gait` beside a model has its legs step for themselves as the entity moves, however many
there are: a planted foot stays where it is, and the clip underneath only has to stand. Its
`patterns` say how: a horse's walk and trot, a crab's scuttle.

Two legs may go as people's do instead, with `person`: down on the heel and off the toes, with a
stride as long as people take at that speed, on stairs too. `patterns` are then not looked at, and
the hips go with the legs while everything above them is the clip's:

```rust
Gait::biped(&skeleton, "Bip01 ", "Toe0", Pattern::default()).as_a_person()
```

For someone who is walked about and not only seen to walk, `mira.Walker` does all of it: what
stops them, what they stand on, their arms and their back, starting, stopping, jumping and
landing. It takes over a `mira.Gait` beside it, by the bones that names. See
[WALKING.md](WALKING.md).

## By hand

`Animator::play(name, fade, offset)` cross-fades from code, and its `pose` can be changed
before it is skinned: `reach` (two-bone inverse kinematics), `turn` and `shift` for
procedural motion, and `gait::walk` for feet that keep to the ground.

