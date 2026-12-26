# Worlds one can walk round, and see from space

What was asked for: ground that goes on for ever, on foot or by jet-pack; for each planet a
choice of its surface or the space outside it; and a monitor in the ship to fly it down from one
to the other.

## What it has to be

- One world. What is seen from orbit is what one lands on: no backdrop is swapped for another.
- No edge, in any direction, and nothing seen to pop up, tear or fall short.
- Ground far from the ship as good as the ground by it, and different enough to be worth going to.
- No slower than before, on the Mac it is tried on; nothing made on the thread that draws.

It need not be a real atlas of the Earth, and the physics of orbits is left out: the ship goes
where it is steered and hangs where it is let go.

## Ways it could be done

1. **A flat land without end, and a globe for space.** The least work: the height functions
   work on a plane already. But a plane is not a globe. Somewhere on the way down one would be
   changed for the other, and where one aims would not be where one lands.
2. **A small toy planet.** Walk round it in an hour. The horizon would be near and plainly bent,
   and none of the country made so far would fit on it.
3. **A planet of true size, made at every scale.** (Chosen.) Its surface is six squares, each cut
   in four again and again: large pieces far off and small ones close by. From space it is a few
   hundred large pieces, on the ground a few hundred that get smaller toward the feet. The cost
   is the same wherever one is, and nothing is ever swapped.

## How it goes together

**Charts.** Six, one to a side of a cube round the planet, each measured in metres along the
ground from its middle, in 64-bit numbers. All that shapes the land is a function of a place on a
chart, so it is the same whoever asks and at any scale. Near an edge between two charts the land
is a blend of both, so the edge cannot be found. The country made so far lies about the middle of
one chart, to the centimetre as it was.

**The land.** Large shapes come from noise in space round the globe: how high a region is, and how
much of each kind of country it has. On the Downs: chalk hill, vale, moor, mountains, lakes and
sea. On Kharis: mesas, open pools, dune seas, plains. On Ansa: ice plain, broken ridges, ranges.
Within some kilometres of the first landing place, they are what that place had.

**Pieces.** A piece is a square of 64 by 64 with its heights, the light its hollows and hills
shut out, its water and its loose stones, made by worker threads and handed over. A piece is cut
in four when the eye is nearer than some times its side, or its shape is too coarse to be seen
from there. New pieces come in over a third of a second, dot by dot, which the smoothing over
frames hides. The old ones stay until all of the new ones are there, so there is never a hole.

**Where nought is.** 32-bit numbers are fine to a millimetre only for some kilometres. The scene
is measured from a frame: a place on the globe, with up as up. By the ship it is the ship. Past
four kilometres on foot the frame goes along, and everything outside moves by the same amount at
once; the engine is told, so that nothing smears. Textures are laid on by the chart, not by the
scene, and do not slide.

**The ship when far off.** A mark on the screen says which way and how far. A key calls it: it
comes to level ground beside its traveller, as it would land.

**In space.** The ship is the frame, and the planet turns and nears beneath it. The door and the
lookout look out on the same planet as the ground is made of. The air is worked out along each
line of sight, so that it is a thin blue rim from orbit and a sky from below, with one set of
numbers for both. Stepping out, one floats, on a line to the door, and the pack pushes.

**The monitor.** On a stand by the chart desk: the view ahead, height, speed, and the ground
rushing up. Taking hold of it, the keys steer the ship, live: whoever stands at the lookout sees
it happen. Speed goes by height, so that from orbit to the ground is about a minute at the
fastest. It slows as it nears the ground, and sets itself down upright on the nearest place that
is level and dry.

## In what order

1. Ground without end, on the globe, seen from the ground. Its own builds.
2. Space, the choice of it at the desk, the air from above and below, the monitor. Its own builds.

## Settled without asking

- True sizes: Earth's for the Downs, a little less for Kharis, a moon's for Ansa. Walking round
  one takes days; nobody will, and the horizon is right.
- The Earth's coasts are not the real ones.
- Flying high and fast, the smallest pieces are left out: they would be gone before they were seen.
