# Surfaces made from code

Rock, wood, earth, cloth and bronze that are worked out from noise and not read from files. Put
`mira.MadeOf` on anything with a mesh and it is made of that:

```rust
commands.spawn((Transform::from_xyz(0.0, 1.0, 0.0), Mesh3d(mesh), MadeOf::new("limestone")));
```

There are no texture coordinates to lay out and nothing to download. The pictures are laid on
from three sides, in metres, so a wall ten metres long and a pebble have grain of the same size,
nothing is stretched, and the grain goes with a thing as it moves.

`examples/surfaces` has a piece of each, and a camera that goes round them.

## What there is

| | |
|---|---|
| Stone | `limestone` (weathered, with lichen), `sandstone` (red, in layers), `rock` (grey, broken along its joints), `basalt`, `travertine`, `slate` (polished slabs), `cut_stone` (sawn and honed) |
| Ground | `soil`, `grass` (the turf between the blades), `sand` (rippled), `salt` (a dried sea's bed), `snow`, `ice` |
| Made things | `wood` (oiled and dark), `bronze` (handled, green in its hollows), `canvas`, `leather`, `panels` (pale fired clay, bolted) |

## Putting one on

| From | How |
|---|---|
| The editor | Place, Block; or add `mira.MadeOf` to anything, and type another name in `what` |
| An Idyll script | `M.setComponentValue sys thing "mira.MadeOf" "{\"what\": \"basalt\"}"` |
| An agent, over MCP | `mira_place` with `Block`, or set `mira.MadeOf` on what is there |
| Rust | `MadeOf::new("wood").tinted(Color::rgb(1.2, 1.1, 0.9))` |
| A scene file | `"mira.MadeOf": {"what": "slate"}` |

With no mesh of its own, a thing is given a block of a metre; but not one that has a
`mira.Model`, a prefab or children, whose parts have the meshes: put it on
those. (A model's parts are made anew when a scene is loaded, so a game does that as they come.)
[Land](LAND.md) is made of them too.

| Setting | What it does | As it comes |
|---|---|---|
| `what` | Which surface | `limestone` |
| `seed` | Another number, another piece of the same | 0 |
| `tint` | Multiplies its colour | White |
| `across` | Metres its pictures cover before they repeat; 0 for the size it is in life | 0 |
| `relief` | How deep its bumps look; 0 is flat | 1 |
| `roughness` | Multiplies how rough it is: less for polished, more for worn | 1 |
| `detail` | Texels along each side of its pictures, a power of two from 16 to 4096 | 1024 |

It takes over the thing's `mira.Material`: its colour, roughness, pictures and `alpha_cutoff`. What it has no
setting for (`weathering`, `emissive`, `subsurface`) is the material's still. A thing with a
[shader of its own](SHADERS.md) keeps it, and has the pictures to draw with. Taken off, or
undone, it gives back the material that was there; where that is not known, since the thing came from
a saved scene, it leaves a plain one.

## A look of your own

A recipe is a function that says what one texel is, given a place from 0 to 1 across the picture
and down it: its colour, how high it stands, how rough and how metal. The bumps, and the shade in
the hollows, come from the heights. Added by name, it can be used anywhere the engine's can:

```rust
use mira::{noise::{cells2, fractal2, smoothstep}, render::surfaces::{Maps, Texel}};

app.add_surface("rust", |size, seed| {
    // One metre across, two millimetres from its lowest to its highest.
    Maps::make(size, 1.0, 0.002, |p| {
        let flakes = fractal2(p * 8.0, 8, 5, 0.6, seed);
        let (near, _, _) = cells2(p * 40.0, 40, seed + 1);
        let pit = 1.0 - smoothstep(0.1, 0.3, near);
        Texel {
            color: Vec3::new(0.3, 0.12, 0.05) * (1.0 + flakes * 0.6) * (1.0 - pit * 0.5),
            height: (0.6 + flakes * 0.3 - pit * 0.3).clamp(0.0, 1.0),
            rough: 0.9,
            metal: 0.0,
        }
    })
});
```

- **It must tile.** Use the noises that repeat, with a whole number for the period and the place
  multiplied by the same number, as `p * 8.0, 8` above ([NOISE.md](NOISE.md)).
- **A name that is taken is replaced**, so a game can have a `limestone` of its own. What is
  made of it already is made again.
- **Colours are linear**, as light adds up, and darker than they look in a picture: white
  limestone is about 0.4.
- **The engine's own** are in `src/render/surfaces/stone.rs` and `stuff.rs`, to start from.

For pictures from files, use the `Material` as it is, without `MadeOf`.

## Made with boxes and wires

A surface can also be drawn as a graph, in the engine app's **Textures** panel (see
[EDITOR.md](EDITOR.md)): boxes that each work something out for every texel, wired into a
**Surface** box that says the colour, height, roughness and metal. Saved, it is
`textures/<name>.texture.json`; the game adds every graph in that folder when it starts, by its
file's name, so `MadeOf::new("<name>")` and `"what": "<name>"` use it as they use `limestone`.
A game can add one itself too:

```rust
use mira::render::surfaces::graph::TextureGraph;

let graph = TextureGraph::from_json(&std::fs::read_to_string("textures/moss.texture.json")?)?;
app.add_texture_graph("moss", graph);
```

| Family | Boxes |
|---|---|
| Input | `Place` (where the texel is, 0 to 1 each way), `Number`, `Colour` |
| Pattern | `Noise` (smooth, ridged or billows), `Cells` (distance, edges, each cell's number and colour), `Waves` (bands or rings), `Bricks`, `Checker`, `Scratches` |
| Change | `Math`, `Mix` (mix, add, multiply, screen, overlay, darken, lighten, difference), `Range`, `Ramp` (a number to a colour by stops), `Invert`, `Split`, `Join`, `Warp` (a place pushed about by noise), `Repeat` (a place repeated, moved, turned by quarters) |
| Output | `Surface` |

- A wire carries a number, a colour or a place, and an input fed another kind takes it as its
  own: a number is a grey, a colour's number is its average, a number's place is that far both
  ways. An input with no wire has a value of its own; a place with no wire is the texel's.
- **Every graph tiles.** Patterns are laid on a whole number of times across, and a place is only
  pushed by noise that tiles, repeated a whole number of times, moved and turned by quarters.
  `Bricks` and `Checker` keep an even count, so the rows meet.
- A wire that would make a loop is refused. A graph with no Surface box is a plain grey.
- The graph's own settings are how many metres the picture covers and how deep its relief is.
- A thing's `seed` goes into every box's own, so two things made of one graph are two pieces of
  it, as with the engine's surfaces.

## Pictures by name

The three pictures of a surface are assets like any others, and can be asked for wherever a
picture can: `made:<what>:<seed>:<detail>:<which>`, where which is `color` (with the height as
alpha), `normal` or `finish` (red the shade in the hollows, green roughness, blue metal).

```rust
let bark = server.made_image(&mut images, "made:wood:3:512:color")?;
```

A scene is saved with these names, and makes them again when it is loaded.

## What it costs

- The pictures are made on background threads, once for all that share them. Until they are
  there the thing is of one colour, close to theirs, and nothing waits.
- Making one of 1024 texels took from 0.2 to 1.2 seconds on four cores of a busy server, a
  quarter of that at 512. Where the card takes compressed pictures they are compressed after, and
  that is kept on disk for the next time.
- On the card a surface of 1024 texels takes 16 MB as plain pixels and 4 MB where the card takes
  compressed ones; `detail` of 512 is a quarter of that. `AssetServer::unload_unused` lets go of
  those nothing is made of any more.
- Drawing one reads pictures thirteen times at each pixel, where a plain material reads them
  three times.
- Settings changed many times in a row, as by dragging a number, have one set of pictures made
  after another and not all of them; those passed over on the way stay until they are unloaded.
- A game with none has an empty list to look at each frame.

## What it doesn't do

- On a figure with a skeleton the grain stays where it is while the skin moves through it.
- A thing with `Lods` is drawn with each level's own material, not with this.
- In a traced reflection its colour is laid on by the mesh's own texture coordinates, and its
  bumps don't show.
- A decal made of something is as clear as it is low, by the mesh's own texture coordinates.
