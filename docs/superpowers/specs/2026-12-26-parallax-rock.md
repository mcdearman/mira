# Parallax: how its rock and ground are made

Chris asked for far more realistic mountains, by trying different kinds of noise and by
looking hard at photographs of real materials. This says what the photographs showed, what
was tried side by side, and what is in the game.

The photographs were looked at and measured by eye. None is in the repository or the game,
and none was traced or sampled. They are public pages of the US Geological Survey (Canyon de
Chelly's varnish, talus slopes, a cliff and talus at Chaco, Early Winter Spires, Alaska's
interior ranges, salt polygons, travertine at Yellowstone, basalt flows on the Columbia) and
Wikipedia's (Monument Valley, Entrada sandstone in Cathedral Valley).

## What makes each look real

| | What it is made of | Sizes, by eye | Colour (linear) |
|---|---|---|---|
| Red sandstone wall | Sheer, split by upright joints into blocks with rounded edges, under a flat nibbled cap. Dark streaks of varnish run down from every ledge and outweigh the beds, which are fine and faint. | joints every 0.3 to 0.7 of its height; ribs 3 to 8 m apart; streaks 0.3 to 3 m wide | sunlit 0.50 0.25 0.13; cap 0.60 0.52 0.40; varnish 0.12 0.10 0.10 |
| Its foot | A hollow apron of broken stone of the wall's own colour, the largest furthest down | 32 to 35 degrees; two fifths to half of the whole height; boulders 1 to 6 m | as the wall, dustier |
| High mountains | Ribs and gullies down the way the rock falls, coming to a saw's edge at the top. Snow lies wherever it is less steep than about 50 degrees. | ribs 20 to 60 m apart | rock 0.06 to 0.12, snow 0.8 |
| Salt flat | Plates with crusts heaved up round their edges, broken and uneven | plates 1 to 2 m; crusts 5 to 10 cm | crust 0.75, dust 0.35 0.24 0.17 |
| Travertine | Pools within pools, each behind a thin rim; white where new, ochre where wet | rims from metres to centimetres | 0.62 0.57 0.49 |
| Basalt | Blocks full of bubbles, rust in patches, gravel in the gaps | blocks 0.2 to 0.7 m | 0.06 |

The first version had stripes on every slope, no joints, no streaks and no rubble. That, more
than any want of detail, is why it did not look like rock.

## What was tried

**Shapes**, as plain clay under one light from one place:

| | Verdict |
|---|---|
| Ridged noise bent by noise (what there was) | Cones with smooth sides. Nothing says water ever ran down them. |
| Ridged mass, then seven octaves of gullies laid along the way the ground falls, each steered by the slope the last one left | Ribs, spurs and fans that belong together. Kept for the peaks. |
| The same, with blocks from Voronoi cells raised, sunk and tipped where it is steep | Broken faces and ledges. Kept, on steep sides only. |
| Mesas from a noise's level line | Rounded, like a melted cake. |
| Mesas whose edge goes by the middle of the Voronoi cell a place is in, at three sizes | Flat faces, square corners, buttresses and slots. Kept. |

**Surfaces**, as a square of each, lit from one side:

| | Verdict |
|---|---|
| Octaves of noise as height and colour | Reads as clay or cloud, whatever the colours |
| Cells for cracks, all the way round every block | Paving. Real joints open and close, so a second noise shuts most of them. |
| Tilted planes, one to a cell, cells within cells | Broken faces that catch the light: the mountain rock |
| Sets of slanting layers between uneven partings, flakes with one sharp edge, pits in rows | The sandstone |
| Rubble as cells that meet | Lizard skin |
| Rubble as six-sided stones, there or not, at four sizes one under another, each cut from its own place in the wall | Broken stone |

## In the game

- `crag.rs` makes the mesas and the peaks. `worlds.rs` puts them on each world. Rings of the
  land's mesh are drawn in where the land is steep, so that walls have as many as they need.
- `src/render/surfaces/`, in the engine, makes the pictures of each rock and ground, once, when the game starts.
- `ground.wgsl` lays them on from three sides and leaves out sides that hardly show. By place,
  slope and height it then adds the beds, the streaks, the rubble, and the sand or snow on ledges.
  Far off, it goes over to the same picture at five times the size, so that no repeat shows.
- How much sky a place sees, and whether a mountain stands between it and the sun, is worked
  out at the start and kept in the mesh.

## What still gives it away

- The land is one sheet, so nothing overhangs, and there are no caves or arches.
- Seen from near, a wall is made of pieces about half a metre wide. Joints edge on to the eye
  can look pleated, and the smallest breaks are drawn on, not cut in.
- Loose stones up to a boot's size are drawn on, not there: they do not stand up from the
  ground when seen from low down.
- All the red rock is one rock. A real canyon shows several, one over another.
