# Wind

One wind blows through a scene, and everything that is blown reads it: grass, flags and
cloth, ropes, smoke and dust. Gusts are carried along by the wind itself, so a gust that
lifts a flag reaches the grass behind it a moment later.

| Feature | What it is |
|---|---|
| Wind | The day's wind: `mira.Wind` with `speed` (m/s), `toward` (degrees clockwise from -Z seen from above), `gusts` and `turbulence` (0 to 1) and `gust_size` (metres) |
| Fan | `mira.WindZone`: air blown along its forward inside a box, over and above the day's wind |

With no `Wind` in the scene, the [sky](SKY.md)'s wind blows; with neither, a light breeze of
4 m/s. A `WindZone` can blow `Along` its forward (a fan, a draught), `Out` from its middle,
or `Round` its up axis and a little up (a whirlwind, an updraft over a fire). Its `outside`
says how much of the day's wind still blows inside it: `WindZone::shelter` is still air, for
a room or a lee.

```rust
commands.spawn(Wind { speed: 9.0, toward: 120.0, ..Wind::default() });
commands.spawn((Transform::from_xyz(0.0, 1.5, 0.0), WindZone::fan()));
```

What is blown asks `Air`, the air worked out each step from both:
`air.velocity(at, time)`, or `air.now(at)`. Particles drift with the day's average where a
`Wind` is set.
