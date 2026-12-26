# Field Trip: powers behind guards

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:executing-plans to implement this plan task-by-task.

**Goal:** things to drive through that help the bus get away, each guarded by police, and harder to reach as the chase goes on.

**Asked for:** "powerups you can drive through that are guarded by cops and get harder to get as you go on but give you abilities if you hit them to help escape", such as a nitro boost, wheels that resist a few spike strips, or a ram that hits the cops out of the way.

**Architecture:** `powers.rs` holds what the bus has (`Powers`, in `Chase`), what stands on the land (`Prize`, a component) and the fixed steps that place, guard, give and spend them. The police's own modules learn three things: a parked guard and a guard's strip stay until the prize is gone, a shod tyre holds, and a bus with its blade on throws what its front meets.

**Tech stack:** as the rest of `examples/field_trip`. No engine changes.

## What each does

| | Look | Does | Worth, by guard level 1 to 4 |
|---|---|---|---|
| Nitro | cyan | Held down (Shift, pad B): 7 m/s² from the back of the bus, whatever the wheels are on. It also makes every turn a likelier roll | 4.5, 5.25, 6, 6.75 s; 9 at most |
| Tyres | green | Mends burst tyres; then a strip crossed costs one of the set and no tyre. Rounds do a third of the harm to tyres | 2, 3, 3, 4 strips; 5 at most |
| Blade | magenta | The front half of the bus throws any police it meets aside, loses no speed and takes no harm; trees cost less | 10, 12, 14, 16 s; 20 at most |

One prize stands at a time, 230 to 270 m ahead, on the road if the bus keeps to one. First nitro, then tyres, then the blade, and after that any but the last.

## Guards

Level is the greater of the chase's stage and one more for every two prizes taken. Every ring has a lane right through it, clear of cars and spikes, and what grows harder is where the lane is and how wide:

1. One parked car beside a lane straight ahead, 3.4 m either side.
2. Two cars, a strip across the straight way in; the lane is 45 degrees round.
3. A car across the straight way too, two strips; the lane is 72 degrees round and 2.9 m either side.
4. An armoured truck there instead, with its gun, three strips; the lane is square to the way in and 2.6 m either side.

From level 2, guards join the chase once theirs is taken, unless there are enough already.

## Review focus

- A prize must never stand where it can't be reached: in a barn, a wood, corn, a crossing or a ditch.
- Restarting, or the run behind the title, leaves nothing of the last one.
- Taking one while rolling, or after the end, gives nothing.
- A bus stopped on a prize's guards must still be able to be boxed in.
- With all three at once the numbers stay sane, and a chase still ends.

## Tasks

- [x] 1. `Powers`, `Prize`, the ring (`ring(level, side)`) and placing; tests that every lane is clear and that a prize stands on open ground ahead.
- [x] 2. Nitro (`Input::boost`, `Vehicle::jet`), tyres (`police::spikes`, `wound`) and the blade (`chase::bump`, `break_through`), each with a test of its effect.
- [x] 3. `Way::Prizes` for the pilot; chases with and without, side by side, to see that the late chase is no easier than it should be.
- [x] 4. Models, beacon, flames, blade and bands on the bus; sounds; readouts, map and keys.
- [x] 5. Tour scenes, pictures, a chase with real keys, docs, builds.
