# 2D and 3D games

A Mira game is 2D or 3D, as a Unity project is. The choice is one setting, `mira.GameMode`, and
the camera, the look, the physics, the sprites and the editor all follow it.

```sh
mira new my_game --2d        # or --3d
mira my_game                 # the editor, on it
```

## What each mode is

| | 3D | 2D |
|---|---|---|
| The plane | the world in depth, Y up | X across, Y up, seen down -Z; what is nearer the camera (higher z) is in front |
| Camera | perspective | orthographic: `mira::mode::camera_2d(height)`, at z = 10 looking at -Z, `height` metres of the plane tall |
| Look | the engine's own: lit, shadowed, traced, TAA, bloom | each surface in its own colours (`ViewMode::Unlit`), no tracing, TAA, bloom, vignette, grain or sharpening |
| Physics | as it is | bodies stay at their z and turn only about z; gravity is -Y as ever, so a side-on game falls and a top-down one sets gravity to zero |
| Drawn with | meshes and materials | [`Sprite`](#sprites)s, or meshes as in 3D |
| The editor | the scene camera flies | the scene camera is flat: drag with the right or middle button to pan, the wheel to zoom; things are dragged in their own plane; Place offers Sprite and Circle first ([EDITOR.md](EDITOR.md)) |

A mode's look is put in place when the mode is set, once. Whatever a game changes after that
(bloom back on in a 2D game, say) it keeps. Ray tracing is settled when the graphics card is
first taken, so it is turned off for a 2D game that is still loading; switched to 2D while
running, the game draws unlit, which shows nothing traced.

## Choosing

| From | How |
|---|---|
| A new game | `mira new <folder> --2d` or `--3d` |
| The editor | File, then New 2D scene or New 3D scene: the scene is that mode's starter level, and Undo takes it back |
| Rust | `app.game_mode(GameMode::TwoD)`, or `mira::mode::set(world, GameMode::TwoD)` |
| An Idyll script, as it loads | `M.setting p "game_mode" M.game2d` (or `M.game3d`) |
| C | `api->setting(app, MIRA_STR("game_mode"), 2)` (3 for 3D) |
| A scene file | `"mira.GameMode": "TwoD"` among its resources; the World panel shows it too |

## A new game

`mira new my_game --2d` makes a folder:

- `game.toml`, which says it is a 2D game (`mode = "2d"`);
- `Game.idl`, the game's own rules in Idyll: a gold gem that bobs in the air (in 3D, a block
  that turns), to change and save while the game runs;
- `README.md` and `.gitignore`.

`mira my_game` opens it in the editor. The first time, the level is the mode's starter: in 2D a
side-on level with ground, ledges, crates, a ball and a player (A and D run, Space jumps); in 3D
the yard to walk about in. Save writes it to `my_game/scene.json`, which opens from then on.

## Sprites

A sprite is a picture facing the 2D camera. Put a `mira.Sprite` on an entity:

```rust
let picture = images.add(Image::from_rgba(16, 16, pixels, true).pixelated());
commands.spawn((Transform::from_xyz(0.0, 1.0, 0.0), Sprite::new(picture, Vec2::new(1.0, 1.0))));
commands.spawn((Transform::from_xyz(0.0, -4.0, 0.0), Sprite::rectangle(Color::rgb(0.3, 0.6, 0.3), Vec2::new(20.0, 1.0)), Collider::rect(20.0, 1.0)));
```

| Field | What it is |
|---|---|
| `image` | the picture, or none for a plain rectangle |
| `size` | how wide and tall, in metres; the entity's scale is left for the game |
| `color` | multiplies the picture: a tint, or the colour of a rectangle |
| `region` | the part of a sprite sheet shown, as in [FLAT.md](FLAT.md#sprite-sheets) |
| `flip_x`, `flip_y` | mirrored across or upside down |

The sprite is given a quad of its size and a material, and both again when the sprite changes.
Sprites of one size share one quad, and sprites of one picture are drawn together however many
there are. Pixels with less than half their alpha are cut away. From Idyll:
`M.setSprite sys entity image width height color` (`M.noImage` for a rectangle); from anywhere
else, the component by name, as JSON.

`Collider::rect(width, height)` and `Collider::circle(radius)` are a 2D game's colliders: a box a
metre deep and a ball, which in the plane are a rectangle and a circle.

## The flat path

[FLAT.md](FLAT.md) is the older way to make a flat game: pictures lying on the ground, seen from
straight above, set up by hand. It goes on working, and the games written that way
(`tail_lights`, RetroDunk) are left as they are.

## Not yet

Tile maps drawn as one mesh, text, lights and shadows in 2D, and animating sprites in the editor.
