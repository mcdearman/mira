# Directing actors

The first piece of a filmmaking mode: actors that a person directs as on a set, each played
by an agent. A language model never moves a bone. The agent playing an actor chooses a
**beat** (where to go, how fast, what to look at, what to say and when) and the engine
performs it every tick of the simulation, so the body keeps breathing, looking and walking
while the agent thinks.

```sh
cargo run --release -p mira_app --bin mira-live -- --rehearsal
```

That opens Mira Live on a rehearsal: a small room with a door, a table and a window, marks
taped on the floor by each, and two actors from the Paris square, Marcus (by the door) and
Lucia (at the table), with a short scene of four lines. A pane for each actor says what they
are doing, what they are saying and the notes their agent hasn't answered yet.

## Directing

Type in the line at the bottom as you would speak on a set:

| You type | What happens |
| --- | --- |
| `Marcus, more hesitant, cross to the window` | A note for Marcus. The engine reads the words it knows at once (Marcus looks up as he hears it, and goes on slower, with a pause first, a stop on the way and his eyes down), then the agent playing Marcus reads the whole note and writes a beat of its own, which takes over from the engine's first guess |
| `action` | Records a take: every frame of every actor, and every note and beat given during it |
| `cut` | Ends the take and keeps it |
| `playback`, `play take 2` | Plays a take back exactly as it was recorded |
| anything else | Goes to the assistant (the usual Mira Live agent), told it is directing: a note for several actors, or for none, comes to it, and it passes each on |

A note goes to an actor when it starts with their name and names no other actor. Notes to
actors don't wait for the assistant, and a second note to an actor whose agent is still on
the first stops that and starts on the new one.

The words the engine knows by itself: hesitant (unsure, reluctant, nervous), confident
(sure, bold), faster (hurry), slower, angry (tense), calm (relaxed), *cross to* / *go to* /
*walk to* a mark, *look at* / *glance at* an actor or mark or the camera, and stop (stay).
Anything else ("like he's remembering his father") changes nothing at once and is left to
the actor's agent.

## The parts

All are reflected, so they save in scenes and an agent or a script can read and set them.

- **`mira.Mark`**: a named place on the floor (its `mira.Name`); the way its transform faces
  is the way an actor arriving there turns. `note` says what it is ("at the window").
- **`mira.Actor`**: a character with a model (`mira.Model` with a skeleton, and `mira.Playing`,
  which the actor sets). `character` is what the agent playing them is told; `walk_clip`,
  `idle_clip` and `talk_clip` name its clips; `walk_speed` is metres a second at pace 1 (0
  to measure it from the walk clip). It keeps `intent` (what it is doing, in words),
  `saying` (the line being said) and `notes` (direction notes its agent hasn't answered).
- **`mira.Beat`**: what to do now. `go_to` (a mark), `pace` (1 is their own walk), `pause`
  (seconds before moving), `glance` (what to look at in the pause), `stops` (times to stop
  on the way, unsure), `gaze` (what to look at walking and once there), `face` (what to turn
  to once there; empty for the way the mark faces), `line` and `line_when` (`arrive`, `now`
  or `after_pause`), `tension` (0 to 1: the head drops and turns come slower). Things to look
  at are actors' or marks' names, `camera` or `floor`. Changing a beat restarts the actor on
  it from where they stand.

`mira::actor::perform` walks each actor through its beat: a pause, a walk to the mark (round
what a `NavGrid` says is in the way, and round the other actors), the stops, a turn to face,
the line. Walk clips are made to walk on the spot, and the actor is moved over the ground at
its pace. `mira::actor::look` turns the neck and head toward what the actor looks at, after
the clips have posed the body.

## Takes

`mira::actor::Takes` records a take frame by frame: each actor's place, the clip it plays and
how far in, its head and its line. Played back, the actors are driven by the recording, not
by their beats, so a take comes back exactly as it was however long the agents took over
it, and can later be rendered again at film quality from the same frames.

## For agents

| Tool | For |
| --- | --- |
| `mira_actors` | the actors (who each is, what they are doing, their beat, the notes waiting), the marks, and the takes |
| `mira_actor_beat` | an actor's new beat: only the fields to change; it takes the notes waiting as read |
| `mira_actor_note` | a direction note in words, read by the engine at once and kept for the actor's agent |
| `mira_take` | `start`, `stop`, `play` or `list` takes |

The agent playing an actor is Claude Code, as Mira Live's own agent is, given only
`mira_actors`, `mira_actor_beat` and `mira_describe`, and told who the character is and to
give beats for no one else. `MIRA_ACTOR_MODEL` runs actors on another model (a smaller one
answers sooner). Where Claude Code isn't installed or signed in,
`MIRA_ACTOR_AGENT=scripts/rehearsal-stand-in-actor.py` plays each actor's agent by a few
rules (it is no actor, but it calls the tools as one would), and
`MIRA_AGENT=scripts/live-stand-in-agent.py` stands in for the assistant.

## What isn't here yet

- Voices: a line is shown as words while it is said. Faces: the Paris models have no blend
  shapes, so nothing moves the lips.
- The camera is a camera of the game's own, with a field of view worked out from a 35 mm lens;
  there is no physical camera (focus, aperture, shutter), timeline or rendering of a take to
  files yet.
- The motion is the models' own clips (idle, walk, stroll, talk) with the walk speed, pauses,
  stops and head turns laid over them. No gestures beyond the talk clips, no sitting, no
  motion matching.
- Nothing yet stops one actor's agent from giving beats to another but what it is told; its
  tools are limited, not its reach.
- How long a real agent takes to answer a note hasn't been measured. The engine's own
  reading shows on the actor in the next frame.
