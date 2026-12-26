# Field Trip: design

A police chase in Mira. You drive a school bus with a very large flag on the back, through
fields and along county roads, for as long as you can.

What was asked for: a school bus that is hard to control because it is big and can flip;
fields and roads; police who lay spike strips when you use the roads, who ram you, and in the
end SWAT vehicles that shoot at you. The mood is a police helicopter's camera over a pale field.

## What it is made of

- **All original, all made in code.** An invented county (Harrow County), an invented police
  force with invented markings, no real badges, makers or people. No picture, model or sound is
  loaded. Nobody rides in the bus but the driver, who is not seen.
- **The bus** is a rigid body on six sprung wheels (the rear ones doubled): 10.4 tonnes, 10.6 m
  long, with its weight 1.3 m up over a 2 m track. It leans, wallows and turns late. On tarmac
  it tips before it slides; on soil it slides before it tips, until a wheel finds a ditch.
- **The trade.** Roads are fast and grip well, and that is where spike strips are laid. Fields
  are slow, rough, loose and dusty, but nobody can lay a strip in one. Tyres burst one at a time
  and each one changes how the bus drives.
- **The chase** comes in stages, each with something to notice first:
  1. *Pursuit*: two cars that follow and nudge.
  2. *Contact*: up to five, which take turns to ram the rear quarter, and box in a slow bus.
     A car about to ram sounds its horn and flashes its high beams.
  3. *Spikes*: teams wait ahead on roads you use, with blue lights and flares seen from far off.
  4. *SWAT*: armoured trucks with a gunner on the roof. A red aiming line shows for a second
     before each burst. They shoot tyres and the engine.
- **It ends** when the bus lies on its side or roof and has stopped, when its engine is dead, or
  when it is boxed in and still for five seconds. Score is distance, time, wrecked cars and
  time on two wheels; the best is kept. R starts again at once.
- **Two cameras** (C changes): behind the bus, and the helicopter's, with its own readout.
- **Dust** hangs, drifts and hides things from the driver. Tracks stay in the ground.

## Frame rate

Sixty a second on an Apple silicon Mac at 1440 by 900 is the aim. One draw call a material for a
vehicle, land in chunks with levels of detail, no ray tracing, one sample a pixel with blending
over time, and the scene drawn smaller when a frame takes too long.
