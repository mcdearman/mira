# Explosions

`mira.Blast` is an explosion where its entity is. It goes off once, and then its entity is gone:
when its `fuse` has burnt, when it is knocked hard enough, when another blast reaches it, or when
code sets one off. It is among the [features](FEATURES.md) that work as they come, wherever
physics is.

| Feature | What it is |
|---|---|
| Explosion | One that goes off a second after the game starts (or after it is put down) |
| Barrel | A red barrel of 60 kg that goes off when it is knocked hard or another blast reaches it, so that barrels go off one after another |

In the editor, press Place, then Explosion or Barrel, then Play. From code, a script or an agent:

```rust
mira::physics::blast::explode(world, Vec3::new(0.0, 0.5, 0.0), 2500.0, 8.0); // at once
commands.spawn((Transform::from_xyz(4.0, 0.3, 0.0), Blast { fuse: 3.0, ..Default::default() }));
```

```
let bang = M.place sys "Explosion" (Vec3 0.0 0.0 0.0)
M.setComponentValue sys bang "mira.Blast" "{\"fuse\": 0}"
```

An agent puts one down with `mira_place` (`Explosion`, or `Barrel`) and sets `mira.Blast`'s
`fuse` to go off when it should: 0 for now.

## What it does

- **Pushes** every body within its `radius` straight away from it and up by its `lift`: as hard
  as its `strength` (newton-seconds on each square metre of what is a metre from it), over as
  much of it as faces the blast, less the further it is (by the distance, and to nothing at its
  edge), and less again for each of five lines from the blast to it that something else stands
  in the way of. What hides behind a wall is sheltered. The push is a little off each thing's
  middle, toward the blast, so that it tumbles as it goes. Nothing is sped up past 40 m/s.
- **Breaks** what is [breakable](BREAKING.md) and pushed harder than its strength; the pieces
  are given the push, and fly.
- **Sets off** other blasts it reaches (those whose `chains` is on), a moment later the further
  they are, so barrels go off one after another.
- **Wakes** everything within its reach.
- **Blows** cloth, ropes and smoke away: a ball of air thrown out from it (a `mira.WindZone`,
  `Out`), at its strength over sixty metres a second, that dies away in under half a second.
- **Lets out** a flash (a light, and particles that are light of their own), fire, dark smoke that
  climbs and drifts, and dust thrown out along the ground, if its `show` is on.

As it comes, a box of 50 kg and 80 cm is thrown at 13 m/s from two metres off, 7 m/s from three
and 1 m/s from five. A wooden crate a metre and a half off bursts, and one seven metres off does
not; a pane of glass six metres off shatters.

## Settings

Every one has a default. [`Blast`](../src/physics/blast/mod.rs) says what each is in full.

| Setting | What it does | As it comes |
|---|---|---|
| `strength` | How hard it pushes, in N·s on each square metre a metre away | 2500 |
| `radius` | How far it reaches, in metres | 8 |
| `lift` | How much of its push goes up as well as out, 0 to 2 | 0.4 |
| `fuse` | Seconds from the start, or from when it is put down, till it goes off; below nought for never by itself | 1 |
| `knock` | A knock this hard (N·s) sets it off; 0 for none | 0 |
| `chains` | Whether another blast that reaches it sets it off | true |
| `show` | Whether it lets out a flash, smoke and dust | true |

`Blast::barrel()` is a barrel's: 3000 strong, 7 m, no fuse, set off by a knock of 600 N·s (dropped
from high, or hit hard, but not set down or bumped).

`mira.Barrel` is the barrel itself: a drum of `radius` 0.29 m and `height` 0.88 m, of `mass` 60 kg,
its `paint` dark red. It brings a twelve-sided convex collider, a body and a plain look, where the
entity has none of its own. With no `Blast` beside it, it is only a barrel.

`mira.Fuse` (not saved) is how long its fuse has burnt, and whether another blast has lit it.

## What it costs

A blast costs only when it goes off: a look at each collider within its reach, five ray casts for
each body or breakable in it, and the pieces of what it breaks (see [BREAKING.md](BREAKING.md)).
Before then, it is a fuse counting down.

## Not yet

A shock that travels out at the speed of sound, craters, fire that stays and spreads, scorch marks,
and its sound.
