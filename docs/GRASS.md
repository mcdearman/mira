# Grass

`mira.Grass` is grass, blade by blade, wherever the ground would have it. Put it down on
[land](LAND.md) and the land is a meadow as far as one can go; put it down on a plain level and
there is a patch of it round where it was put. It moves with the wind, lies down where people walk
and wheels go, and goes into the colour of the ground far off. It is among the
[features](FEATURES.md) that work as they come, wherever physics is (`PhysicsPlugin`, which
`mira-play` and the editor add).

```sh
cargo run --bin mira-play -- examples/meadow
```

[`examples/meadow/Meadow.idl`](../examples/meadow/Meadow.idl) is a whole small game to copy: hills,
a sky, grass over all of it and someone to walk through it.

## Adding one

In the editor, press Place, then Grass. In a script:

```
let grass = M.place sys "Grass" (Vec3 0.0 0.0 0.0)
```

In Rust, or in a scene file as `"mira.Grass": {}`:

```rust
commands.spawn((Transform::IDENTITY, Grass::default()));
```

`Grass::lawn()` is mown short, and `Grass::steppe()` is tall dry tussocks.

## Settings

| Setting | What it does | As it comes |
|---|---|---|
| `style` | How it grows from place to place: `meadow`, in drifts of longer and shorter; `lawn`, mown; `tussocks`, with bare ground between; or one of the game's own | `meadow` |
| `tall` | How tall the tallest of it stands, in metres. A lawn is a sixth of this | 0.62 |
| `thick` | How thick it grows: 2 for twice the blades | 1 |
| `green`, `straw` | Its colour where it is fresh, and where it is dry | A summer green, and pale straw |
| `dry` | How dry it is, from 0, all fresh, to 1, all straw | 0.2 |
| `thatch` | How much of what it grows on is hidden near by under old grass and moss, 0 to 1 | 1 |
| `ground` | The colour of the ground it grows from, which it goes into far off. At an alpha of 0 it keeps its own | That of land's `meadow` |
| `far` | How far off it is seen, in metres, up to 250 | 90 |
| `across` | How far across the patch is, in metres. At 0 it is everywhere the ground says grass grows, or a patch 40 m across where the ground says nothing of it | 0 |
| `sway` | How much the wind moves it: 0 not at all | 1 |
| `wind`, `wind_toward` | How fast the wind blows, in metres a second, and which way, in degrees clockwise from -Z. At a speed of 0 it is the wind of the scene's [sky](SKY.md), or a light one where there is none | 0, 70 |
| `rises` | How long it takes to stand again where it was trodden on, in seconds. At 0 nothing presses it down | 25 |
| `quality` | How many blades are drawn for how it looks: 0.5 is half as many, each wider | 1 |
| `shader` | A shader of the game's own for its blades, by name | None |

Colours, height, wind and quality change at once, also while the game is paused. The style, the
size of the patch and where it is put take the moment that it takes to make the map of the ground
again, and what is there stays until then. Seen further off, more of that map is made, and what
there is of it is kept.

A scene keeps the settings and nothing else.

## Where it grows

It asks [what the ground is](LAND.md#asking-what-the-ground-is), and there are three answers:

- **The ground says how thick grass would grow** (`mira.Land`, or a game's own `Ground`). Then it
  grows as thick as that: all of it on turf, shorter and thinner toward rock and worn earth, none on
  rock, sand, snow or under [water](WATER.md). On land made of `sand` there is none.
- **The ground says nothing of it.** On a level of floors, boxes and meshes it finds what is solid
  under its entity, and everything that goes on from there without a step or a wall, and grows on
  that, within its patch. So it covers ground made of many pieces, and not the top of a crate. A patch
  found so is 256 m across at the most.
- **It is put down on a ground that says that place is a floor.** Then it is taken at your word, and
  grows on floors too, within its patch.

It never grows inside something solid that stands there, or on a slope too steep to hold earth.
Build something on it, move it or take it away, and in less than a second the grass there is right
again. What moves (anything with a `RigidBody`, and characters) is no wall to it. A thing drawn with
no collider is not known to be there, and grass will grow through its floor.

The map this needs is made on background threads in squares of 16 m round every camera, further out
than grass is seen, so it is there before one comes to it.

`mira.GrassState` says how far that has got (`ready` once it is there as far as one sees), and how
many blades and triangles the last picture drew.

## What goes over it

People on foot (`mira.Walker`) press it down with their feet and part it with their legs, and
vehicles leave two tracks; so does anything with a `CharacterController`. It lies the way they went
and rises little by little. For something else of the game's own, press it by hand:

```rust
world.resource_mut::<Trodden>().press(Vec2::new(x, z), 0.8, Vec2::ZERO, 1.0);
```

which is a place, how wide, which way it lies (none for outward) and how flat. `press_along` does it
all the way from one place to another. The resource is there while there is grass that can be pressed.
Where two that can be pressed grow in one place, it is as long flat as the slower has it.

What is trodden is kept everywhere, and seen within 32 m of the camera.

## A look of your own

**Its colours** are `green`, `straw` and `ground`. Red grass is `green` made red. On ground of
another colour than land's meadow, set `ground` to what that looks like from afar, and there is no
line where the grass ends.

**Its shape** is `tall`, `thick`, `dry` and `style`. A style of your own is a function that says how it
grows at a place in the world, given what the ground is there:

```rust
use mira::ground::Here;

app.add_grass("furrows", |place: Vec2, here: &Here| Growth {
    thick: if (place.x / 3.0).rem_euclid(1.0) < 0.6 { here.grass } else { 0.0 },
    dry: 0.8,
    ..Default::default()
});
```

and then `style: "furrows"`. `Growth` is how thick it is, how dry, how tall against `tall`, and how
lush (half is as the colours are set), each 0 to 1. `here.grass` is how thick the ground would have
it, with the edge of the patch and the slope taken into it. It is asked from many threads at once
and must say the same of the same place each time. This is also the way to keep a path clear, or to
have it short round a house.

**Where it grows** is for the ground to say. A shape of land of your own says by its `cover` where rock
and worn earth show ([LAND.md](LAND.md#a-look-of-your-own)); a `Ground` of your own says by its `kind`
how thick grass would grow:

```rust
impl Ground for County {
    fn height(&self, place: Vec2) -> Option<f32> { Some(self.level(place)) }
    fn kind(&self, place: Vec2) -> (GroundKind, f32) {
        if self.on_road(place) { (GroundKind::Floor, 0.0) } else { (GroundKind::Grass, 1.0) }
    }
}
world.resource_mut::<Grounds>().put("county", Arc::new(County::new()));
```

**How a blade is lit and coloured** is for a [shader](SHADERS.md) of your own to have the last word on.
It is a module that says `grass`, and is named in `shader`:

```rust
let gpu = world.resource_mut::<Gpu>();
gpu.shaders.add_text("game::frost", "
    fn grass(s: Surface, in: Blade) -> Surface {
        var out = s;
        out.albedo = mix(s.albedo, vec3<f32>(0.8, 0.85, 0.9), in.info.x * 0.7);
        return out;
    }
");
```

`in.info` is how far up the blade the point is (0 to 1), how far across it (-1 to 1), whether it has
dew, and how far it has gone into the colour of the ground. The module is looked for when grass that
names it is first drawn, so add it before that. One that is not there or will not compile is said in
the log once, and the grass is drawn as it comes.

**Blades of your own.** `mira::grass::blade::blade` gives where a blade is rooted and how tall it is
from its patch and its number, as the card works it out, for a game that puts something at them. A
mesh of your own in place of a blade is not a setting: make its instances from that, or from
`mira::ground::at`.

## What it costs

Measured on four cores of a server, as it comes, on hills:

| | |
|---|---|
| Making a square of the map, on a background thread | 1.8 ms on hills, under 0.1 ms on a plain level |
| From nothing until all of it is there | 0.17 s, 164 squares |
| On the main thread, standing still | 0.18 ms a frame, two thirds of it choosing what to draw |
| At 35 m/s | 0.2 ms a frame, and 1.1 ms at the most in ten seconds of it |
| In a scene with 2000 solid things standing about | The same: that is what the above was measured in |
| Each kilometre of tracks still flat | 0.15 ms a frame |
| Memory | 1.6 MB here and as much on the card, for each camera |

What the card draws, seen from eye height on open ground: 310,000 blades and a million triangles, in
480 draws. Two thirds of the triangles are within 12 m of the eye, so how far it is seen counts for
little and `quality` for much: at 0.5 there are half the blades, wider and with fewer corners, and
300,000 triangles. From a height there are far fewer. Those within 9 m are drawn twice where frames
are blended over time, so that the blend can follow them as they sway. It has been drawn with rays
traced and without and with multisampling and without, but only by a card of software: no real one
has been timed yet. `mira_passes` says what the passes `main` and `motion` take on yours.

It takes shadows and casts none, and it is not in reflections or in the scene that rays are traced
against. A game with none pays for an empty list looked at each frame.

## Not yet

- Other plants: reeds, bracken, crops, bushes and trees.
- Shadows cast by the grass. The shade at its foot is worked into its colour.
- Grass on the blocks of a [voxel world](VOXELS.md): a game that has one can say where by a `Ground`
  of its own.
- Marks that stay: what is trodden rises, and is not saved.
- Beyond `far` there is the ground's own colour, and no blades. From more than about 30 m up there
  is little to see but that.
