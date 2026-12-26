# Parallax: how the traveller moves

Chris, 26 December: the walk is clunky; mimic real movement; add a jump, a jet-pack and stairs
that can be climbed in the ship.

## What people do

| | Walking, 1.35 m/s | Running, 3.5 m/s | Source |
|---|---|---|---|
| Stride (two steps) | about 1.45 m | 2.46 m; 1.86 at 2.5 m/s, 2.96 at 4.5 | Fukuchi et al. 2017 (PeerJ 3298), runners |
| Hip, forward and back | 33° and -11° | 53° and -8° | same; walking: usual adult curves (Winter, Perry) |
| Knee, on the ground and in the air | 18° and 62 to 67° | 42° and 104 to 109° | same; PMC6447628 for the knee at each speed |
| Ankle, up and down | 10° and -17° | 26° and -20° | same |
| Knee on landing | 0 to 8° | 14 to 19° | PMC6447628 |
| Share of the cycle on the ground | 0.61 | 0.35 | usual values |
| Stairs, going up | knee 72 to 98° at its most, hip 60 to 67° | | Levangie and Norkin, by way of Physiopedia |

The rest is known widely enough to be in any textbook of gait: the body is lowest with both feet
down at a walk and with one foot down at a run; the hips sway over the foot that bears, turn with
the leg that swings and drop on its side; the chest turns against them; arms swing with the other
leg and lag behind the shoulder; the head stays level. One who speeds up leans so that weight and
push line up, by the arctangent of the push over gravity. In a turn the eyes and the head go
first, then the chest, then the hips and the feet.

## Ways to make it without recordings

| Way | For | Against |
|---|---|---|
| Hips from cosines, feet on arcs, knees from what is left (what the game had) | Simple, feet never slide | Knees and ankles do whatever closes the triangle: the stiff, floating look |
| Joint curves played back by phase | The right shape at every joint | Feet slide, and nothing answers to the ground |
| Bodies with muscles and balance (SIMBICON and those after it) | Real weight | Falls over, slow to answer the keys, hard to make handsome |
| **Curves for the foot in the air and the heel and toe on the ground, feet locked while they bear, springs for all that hangs** | Shape from people, contact from the ground, weight from springs | More parts to tune |

The last is built here. Changes of state (taking off, landing, the pack lighting) are smoothed the
way of Bollo's inertialization (GDC 2018): the pose jumps at once to the new motion, and the
difference is carried over and dies away, so nothing waits for a blend.

## How it is judged

`parallax gait <file>` writes every joint, frame by frame, for set pieces: start, walk, run, stop,
turn about, jump, fly, land, stairs. From it come the joint curves, laid over people's, and films
of the figure from the side. The tests hold the curves within limits and the feet still.
