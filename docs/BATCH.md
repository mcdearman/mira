# Pictures in batches

A program that draws a model again and again, from the same few cameras, wants nothing of
a game: no window, no loop of its own, no scripts. A learner that edits models and scores
each edit by how it looks is one: every attempt is drawn from four cameras, many times a
second, for hours. `mira::render::batch` is the renderer for that, and the
`render_batch` example puts it behind a pipe.

## The renderer

A `BatchRenderer` opens a graphics device of its own, with nothing to show on, so it starts
on a machine with no screen. It takes whatever device there is: a graphics card, or where a
machine has none (or a container is not given its driver), a software one, such as Mesa's
lavapipe on Linux (`apt-get install mesa-vulkan-drivers`). `adapter()` says which it got.

```rust
use mira::render::batch::{orbit, BatchRenderer, BatchSettings};

let mut renderer = BatchRenderer::new(BatchSettings::default())?; // 256 by 256
let (min, max) = renderer.load_gltf("chair.glb")?;
renderer.set_cameras(&orbit(min, max, 4, 25f32.to_radians()));
let pictures = renderer.render()?; // four, each 256 × 256 × 4 bytes of RGBA, rows from the top
```

It is the engine's own renderer, hosted as an editor hosts a game (`App::host`): the same
materials, sun, sky and shadows. The first camera draws the frame, and each other camera a
view of its own (`ViewTarget`); one `render` draws them all and reads every picture back at
once. What builds up over frames is left out (the blend over time, bloom, darkened corners,
grain), so a picture depends only on the model and the cameras, and the same request draws
the same pixels.

`load_gltf` puts a model in place of the last one, and lets go of the last one's meshes
and pictures on the card. `set_mesh` does the same for a mesh made in memory. `app()` is the
engine underneath, for lights, a sky or anything else to be put in the world.

## Over a pipe

```sh
cargo run --release --example render_batch                     # requests on standard input
cargo run --release --example render_batch -- bench=chair.glb  # how many a second, and stop
```

It says which device it got and how long it took to start, as a line of JSON, then answers
each line of JSON it is given with one: `{"load": "chair.glb"}`, `{"orbit": 4, "elevation":
25}` or `{"cameras": [[from, at], …]}`, `{"render": "/dev/shm/out.rgb"}` (one file of
cameras × height × width × 3 bytes, or with `"format": "png"` a file a camera), `{"check":
true}` and `{"chamfer": "target.glb"}`. A request may ask several at once.

## Checking and measuring a mesh

`mira::render::mesh_check` says what is wrong with a mesh (`check`: bad indices, numbers
that are not numbers, triangles with no area, holes, edges shared by more than two
triangles, neighbours wound against each other, normals pointing in) and how far apart two
are (`chamfer`, over points spread on each surface by `surface_points`). Vertices at the same
place are one corner, so a mesh split at its seams is still closed; parts of a model that
touch are not one surface, and are best checked one at a time.

## How fast

256 by 256, four cameras, on lavapipe in a container with four processors shared with
other work, so these move with what else runs:

| Model | Shadows | Renders a second |
| --- | --- | --- |
| A chair of six boxes, 72 triangles | on (1024) | 20 to 28 |
| The same | off | 21 to 48 |
| A textured figure, 22,700 triangles | on | 4.1 to 4.7 |
| The same | off | 8 to 14 |

The software device's time goes with the pixels shaded: at 64 by 64 the chair is 225 renders
a second. Starting takes about a second, and a model's first picture some hundreds of
milliseconds more (its meshes and pictures sent to the device).

A picture asked for over MCP (`mira_screenshot` with `from` and `at`) takes a camera made
for it, eight frames to settle and a file written and read: about 0.9 s each, or four at
once in about 1.4 s, here.
