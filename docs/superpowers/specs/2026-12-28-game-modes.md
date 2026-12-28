# 2D and 3D games

Chris asked for "2d and 3d game options like unity". Unity asks at the start whether a project
is 2D or 3D, and the answer sets the camera, the scene view, what is offered to place, the
physics and the look. Mira draws everything in three dimensions already and has a flat path
(docs/FLAT.md) that a game sets up by hand. This makes the choice one thing.

## The choice

`mira.GameMode` is a resource: `ThreeD` (the default) or `TwoD`. It is saved with the scene,
shown in the World panel, and read by the editor, the physics and the sprites.

`App::game_mode(mode)`, a scene's `"mira.GameMode"`, the editor's File menu, `mira new` and the
Idyll call `M.setGameMode` all set it. Setting it applies the mode's defaults once; a game may
change any of them after.

| | 3D | 2D |
|---|---|---|
| Plane | the world | X right, Y up, the camera looking down -Z (Unity's) |
| Camera | perspective | orthographic, `Camera::flat(height)` at z = 10 looking at -Z |
| Look | the engine's: lit, traced, TAA, bloom | `ViewMode::Unlit`, no tracing, no TAA, bloom, vignette, grain or sharpening |
| Physics | as it is | bodies keep their z and turn only about z; gravity is -Y as before |
| Editor view | the scene camera flies | orthographic, the right button or middle button pans, the wheel zooms, drags move things in their own plane |
| Place panel | Cube, Ball, Floor, Sun... | Sprite, Square and Circle first, then the rest |

Why XY and not the flat path's XZ: a side-on game (a platformer) falls along -Y with the gravity
the engine already has, and a 2D game's numbers read as the screen does. The flat path stays as
it is and keeps working; its page points here.

## Sprite

`mira.Sprite`: `image` (a picture, or none for a plain rectangle of `color`), `size` in metres,
`region` (a sprite sheet's part), `flip_x`, `flip_y`, `color` (tint), `pixelated`. A system gives
each sprite a quad facing +Z of its size (shared between sprites of one size and flip) and a
material (alpha cut at 0.5, rough, double sided), and keeps them in step when the sprite
changes. What is over what is z, as in Unity's 3D-backed 2D. The entity's Transform is the
game's own: the sprite's size is in the mesh, not the scale.

## New games

`mira new <folder> --2d` (or `--3d`) writes a folder that opens as a game: a starting
`scene.json` (camera, the mode, a few things placed) and an Idyll script (`Game.idl`) that moves
something with the keys, so the first run already plays. `mira <folder>` opens a folder's own
`scene.json` and saves there.

The editor's File menu has New 2D scene and New 3D scene: the scene's entities are replaced by
the mode's starting ones and the mode is set. It is one change in History, taken back with Undo.

## Idyll

Two slots at the end of the plugin table (`mira.h`, `api.rs`, `Lib.idl`): `set_game_mode` and
`set_sprite` (picture, width, height). Older plugins keep working, as the table only grows.

## Not now

Tile maps, text, 2D lights and shadows, a 2D animation editor: each is its own piece of work
after this one.
