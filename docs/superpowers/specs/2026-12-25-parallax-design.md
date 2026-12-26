# Parallax: a time ship demo

**What Chris asked for.** A demo as close to photoreal as Mira gets: a WASD character walks
into a time ship that is bigger inside, then travels to different planets and times. The
planets, the sound and the textures are all made by code. From outside the ship is clear
glass on every side, so you look straight through it at the scenery; open the door and there
is a spaceship.

**What it is not.** It is an original. The ship, its rooms, its sound, the traveller and the
names are ours and are not modelled on, tuned toward, or hinted at any film's or series' ship.

## The design

**The ship, outside.** A museum display case, taller than it is wide: 1.7 m by 1.5 m and
2.6 m tall, whole sheets of clear glass, thin brass edges, a low stone plinth and a small brass
label. In it, on a slim stand, is Tutankhamun's gold mask, and you see the scenery through the
glass as you walk round. One whole wall is the door. Only `case.rs` knows its
shape, so it is easy to swap for another.

**The ship, inside.** Through the open doorway, and only there, is the hall of a spaceship:
an egg-shaped hull 34 m across, bronze ribs over pale ceramic plating, terraced decks going
down to a basin of still black water, and over the water the orrery, brass rings and worlds
turning, which is what drives the ship. A lens in the crown shows stars. On a promontory
stands the star-chart table where a place and a time are chosen. Seen through the closed
glass door from inside is the world outside, so sunlight falls in across the deck.

**The traveller.** The Surveyor: a field suit of waxed canvas, leather and brass, a hood and
a dark glass visor, a pack with a small lamp. A covered face avoids a poor human one.
Seen from behind, or through their eyes (V).

**Where it goes.** Three charted worlds, each at two times, and uncharted ones from a seed:

| World | Early | Late |
|---|---|---|
| The Downs, Earth | 2400 BC: dew, deep grass, mist, a stone ring at sunrise | Five billion years on: the same hills and the same stones, worn to stumps, salt, a red giant filling the sky |
| Kharis | The age of water: terraced mineral pools among red cliffs | The age of dust: dunes over the same cliffs, low sun, blowing sand |
| Ansa, moon of a ringed giant | First winter: blue ice, snow, the rings overhead | The thaw: black basalt, steam, meltwater |

The same place at two times uses the same terrain seed, so you recognise where you stood.

**Travelling.** At the table: A and D choose the world, W and S the time, E goes. The door
swings shut, the orrery spins up, the glass door shows streaming light, and the hall shakes.
The new world is made on worker threads during those seconds. Then a heavy stone set down softly, and daylight of
another colour comes in at the door.

**The sound.** Bowed glass partials that enter one above another, rushing air,
and a landing like a heavy stone set down softly. One long swell with no pulsing or grinding rhythm. Also made by code:
footsteps by ground, wind, water, the hall's hum, the door.

## Approaches considered for "bigger inside"

1. **Draw the inside to a picture and hang it in the door.** Common, but costs a second view
   of the scene, and the picture has no depth: blending over time, haze and shadows break at
   its edge, and crossing it needs a jump.
2. **Move the traveller to another place at the threshold.** A cut, hidden or not.
3. **Let the two spaces lie in the same coordinates and decide for every fragment which one
   the eye sees (chosen).** A surface belongs to the outside or the room. It is seen if the
   straight line from the eye to it crosses the doorway exactly when it has to. There is one
   view, one depth buffer, right parallax by construction, and nothing happens at the
   threshold except that the traveller is now in the other space. The same test says whether
   sunlight reaches a point on the deck, or lamplight a point on the grass.

The room may only lie behind the doorway's plane. A door leaf hides the room from outside,
so through the glass of the door you still see the hills.

## Engine work, reusable

- **`Passage` and `Within`** (`src/render/passage.rs`): approach 3, for any game.
- **Glass** (`GlassPane`, a pass after the main one): refracts what is behind it, reflects the
  sky and the scene, tints with thickness.
- **Screen-space tracing** where the card can't trace rays, as on a Mac: contact shadows,
  occlusion with a bounce of colour, and reflections, from the last frame. Off by default.
- **Light probes baked on the processor**, for rooms on machines without ray tracing, with a
  picture of the room for reflections.
- **Skies made for any sun and air**, with clouds, a planet and rings.

## Language

Rust, as Mira's other renderer-heavy demos are: it makes meshes, textures and shaders, which
scripts can't reach yet. Idyll stays the scripting language for games.

## Not in it

Other people, fighting, saving, a phone build, hardware ray tracing for this scene.

## How we know it works

- Tests: the crossing rule, terrain continuity, the baked light, the sound's spectrum and level.
- `parallax -- tour` walks the whole route by itself and saves pictures; run on a virtual
  screen in the cloud, and on GitHub's Apple silicon Mac for a frame rate.
- An account of where it falls short of a photograph.
