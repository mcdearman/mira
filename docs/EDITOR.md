# The engine app

The editor and engine app (roadmap Phase 5) is built on [Neo](https://github.com/mcdearman/neo),
with the game shown inside a Neo window. This page records what has been agreed with the Neo
project and what exists on each side.

## What there is

`cargo run` opens it. It is a package of its own on top of the engine, `crates/mira_app` (the program is its
`src/main.rs`, the app itself `mira_app::editor`), and the one the workspace runs by default:
a Neo window with the game in a viewport, under a bar to pause, resume
and step it. Beside it: the game's entities as a tree (children under their `Parent`; drag
one onto another to make it its child, or beside one to share its parent), an inspector
in which the chosen entity's parts are fields to change (numbers and vectors drag or take a
typed value, true-or-false is a switch, a colour opens a picker, and a field that names an
entity takes one dragged onto it from the tree (a click on it goes to the entity it names);
text is typed; a field that names an asset (a mesh, a picture) shows its name, as a scene
saves it, and takes another typed and given with Enter, of the same kind, Escape letting it
go; one that names none yet can't be given one there), each change written straight to the
running game,
and the game's signals with their values. All are read from the game a few times a second.
They are panels of a dock:
drag a tab to move a panel, onto another to stack them or to an edge to split; drag the bar
between two to resize. The arrangement is kept in `.mira/editor.layout` in the folder the app
is run from. The game is any mira `App`, built as it would be to run alone:

```rust
mira_app::editor::run(my_game::build()?)?;
```

```sh
cargo run                                  # a small scene to start from
cargo run -- chase scoreboard              # a game made of plugins (built into target/, or paths)
cargo run -- examples/sacred_sites         # a game that is a folder of scripts, opened in the app
```

What is done in the viewport is the game's: pointer, wheel and keys, in the game's own
terms. See "Working in the picture" below for what the pointer does there. The bar follows the game, so a game paused from outside, by an agent say, shows as
paused. Everything else on this page is still to come.

### How it looks

The app is a Neo app and looks like one: it follows the appearance set for the Neo desktop
(light or dark, the accent, corners), and its window is glass, translucent with what is
behind it blurred. Glass is the app's default; **Settings** (the gear at the right of the
tool bar, or Cmd/Ctrl+comma) has the switch to make the window solid, and the choice is
kept. The tool bar is the one part that is mira's own and not Neo's standard buttons: flat
icons set side by side with no room between them, a little in from the window's edge, a
thin line between one group
and the next (run or pause, step; undo, redo, save; what the pointer does; the scene camera
and the 2D button), the frame count and the
settings gear at the right, and one line under the bar to part it from the panels. The window opens at 1440 by 900.

### The panels

The app opens arranged like the engine editors people know. The game is in the middle,
under the tool bar. Down the right side are the entities (with Place and Signals behind
them as tabs) over the inspector (with the world's settings behind it). Along the bottom is
a strip with a label for each **drawer**: Assets, Agent, Log and MCP. A drawer is shut
until its label is clicked; it then opens across the window over the strip, one at a time,
and the same click shuts it. The strip's other end says what frame the game is on and what
the app last did.

Every other panel is opened and shut from the **Window** menu; one that is opened joins
the inspector's group, and can be dragged anywhere in the dock from there. Tabs are plain
rectangles parted by lines, the one in front marked by a line of the accent colour along
its top; panels meet each other at single lines, which can be dragged to resize.

| Panel | What it shows |
|---|---|
| Place | Things to put in the scene: a cube, a ball, a floor, a sun, a camera, an empty entity to hang others on; under "Ready to play with", every [feature](FEATURES.md) the engine and the game offer, a car to drive among them; and under "2D", the features made for a 2D game (a sprite, a circle), which come first of all in a 2D game and last in a 3D one. Each goes on the ground in the middle of the picture, named and chosen; in a 2D game, or with the scene camera flat, in the middle of the picture on the plane at z = 0, where a floor stands upright facing the camera and a camera is a 2D one. Also Duplicate and Delete for the chosen entity (Cmd/Ctrl+D; Delete or Backspace), which take everything under it along, and **Save as prefab**, which writes the chosen entity and what is under it to `prefabs/<its name>.json` to be placed again from Assets. All of it can be taken back |
| Assets | The project's models, pictures, and saved scenes and prefabs, by folder, with a box to narrow them. **Place** puts a model in the scene (an entity named for the file, a `Model`: the file is read in the background, its parts appear under the entity when it has been, and again when the file is saved) or adds a saved scene or prefab to it, on the ground in the middle of the picture. Found when "Look again" is pressed |
| Log | The output log, as in Unreal: what the engine and the game have logged, newest at the bottom, with the commands run from it among the lines in the order things happened. Over it, a switch for each level (errors, warnings, info, debug, each with how many there are), a box to show only lines with some text in them, and Clear. Under it, the **command line**, which speaks two ways: **Cmd**, anything the debug connection understands (`pause`, `entities with=mira.Camera`, `signal_set name=open value=true`), answered at once; and **MCP**, one of the game's MCP tools (`screenshot width=640`; the `mira_` may be left off), called through the game's own server as an agent calls it, its answer (a picture too) coming when the game has given it. Up and Down go back and forward through what was run; the names that fit what is typed are offered under the line, a click puts one in it |
| MCP | What agents are doing to the game through the MCP server it serves: where it is served and whether it wants a token, **Connect an agent…** for the `claude mcp add` command to give Claude Code (the token in it, to select and copy), how many calls each client has made, and every call as it is made (the last 300): when, which tool, what it was given, who, how long it took and whether it failed. Click a call for all of what it was given and what came back. Calls from the Log's MCP line are among them |
| Profiler | The last frames as a graph, the usual and the worst frame, the time each stage took, and the slowest systems |
| Signal graph | The game's rules as a circuit, the one `mira_ui` draws inside a game: wires lit while true, rewired by dragging, lamps clicked to force a signal, lines clicked to type over them |
| Script | An Idyll script of the game's as boxes and wires, the first step of the node editor: a box for each function, value and type at the top of the script, a wire from each to every one it uses, laid out from what is used on the left to what uses it on the right. Click a box to read its text and light its wires; drag boxes to arrange them. A button for each of the game's scripts chooses which; a script is read again when its file is saved. Idyll reads the script into a tree that keeps every character of it (`idyll tree`), and mira works out from that where each declaration is and gives it an id from its name, so a box keeps its place as the rest of the file changes. Its outline comes at once, wired by the names written; a moment later (some seconds the first time, while mira's bindings are compiled), once Idyll has read it with its package and mira's bindings (`idyll names --json`, in `.mira/names` beside the script), each wire is what a name in it means, as Idyll's checker resolves it (a constructor or a field is its type's, an operation its effect's, a method its trait's; a parameter or a `let` of the same name is no use), and each value's box says its type as the checker worked it out. A script that does not parse is wired by its names. Choose a box and type a new name to rename its definition in the script, where it is declared and wherever it is meant, as Idyll renames it (`idyll rename`): Idyll checks the rename changes nothing else (a name that clashes, or that a parameter would take over, is refused, and said why), the script is written and built again, and the box keeps its place. A definition exported with `@export` keeps its name, as the engine finds it by that |
| Textures | A surface made of boxes and wires, as other engines' material and texture editors do: patterns (noise, cells, waves, bricks, checks, scratches), changes (math, mixes, ranges, colour ramps, warps, repeats) and inputs, wired into a Surface box that says the colour, height, roughness and metal of each texel ([SURFACES.md](SURFACES.md#made-with-boxes-and-wires)). Each box shows a small picture of what it works out, and the wires are coloured by what they carry (grey a number, gold a colour, violet a place). Drag from an output's dot to an input's to wire them, a wired input's dot away to take its wire off, a box to move it, the board to move them all; click a box for its settings beside the board. Beside them, the whole surface lit. **Use on chosen** makes the chosen entity of it (`mira.MadeOf`, undone like any change), **Put on a ball** puts a ball of it in the scene, and every change after that is made again in the scene as you go. **Save** writes `textures/<name>.texture.json`, which the game finds when it starts; the buttons along the top open the project's others |
| Systems | Every system by stage, in the order and the batch it runs in, with how much it reads and writes; one that has failed is red |
| Player view | The game through its own camera, in a picture of its own, while the scene is looked at through the app's camera: what the player sees beside what you are doing to it |
| Physics | Switches that draw physics over the scene as lines (colliders coloured by what moves them, contacts, velocities, joints), and what the last step found: bodies, how many are asleep, colliders, contacts, gravity |
| World | The world's settings (ambient light, fog, post-processing, shadows, voxels: every registered resource), each field a control like the inspector's, with undo |
| History | Every change made from the app, to click back and forward through |
| Time | How fast game time runs; keeping moments to go back to, and going back |
| Failures | Systems that panicked: what they said, where, the stack; a button to forget them and go on |
| Plugins | The plugins the game is made of, and a button to reload what has changed |
| Statistics | How many entities, signals, systems and frames; how many entities have each component |
| References | Every model part, picture and shape the scene uses, by the name the asset server knows it by, with the entities that use it (click one to choose it) |
| Changes | What git says of the project: what has changed, by how much, and the last commits. It only looks; nothing is committed from here |
| Tests | Runs the project's tests in its folder (unit tests, the pictures of scenes, or everything) and shows what they say as they say it, failures in red |
| Build | Checks or builds the project with cargo, for trying or for shipping, the same way |

### Working in the picture

Three buttons in the tool bar say what the pointer does in the picture of the game:

- **Move** (the arrow, the one it starts with): a press chooses the entity under the
  pointer, the same as choosing it in the tree, and frames it. Dragging slides it over
  level ground at the height it was taken hold of, keeping its own height; a child goes
  where the pointer is whatever its parent is doing. In a 2D game, or with the scene camera
  flat, it slides across the upright plane instead, X across and Y up, keeping its own z.
  One drag is one change to take back. The game hears none of this.
- **Play** (the gamepad): the picture is the game's, as in a window of its own: clicks and
  keys go to it.
- **Look** (the mouse): the game's, with the pointer held in the picture and hidden, for
  games that turn with the mouse. Escape lets it go.

**The scene camera.** The camera button at the end of those tools looks at the scene
through a camera of the app's own instead of the game's: it starts where the game's camera
is, in perspective whatever the game's view is, and the game's camera is left where it was
and can now be chosen and moved like anything else. Hold the right button in the picture
and move the pointer to turn; with it held, W A S D fly and E and Q rise and sink; the wheel
moves in and out. The button again gives the view back to the game. The app's camera is
never saved with the scene and is not in the tree.

**The 2D view.** In a 2D game (see [MODES.md](MODES.md)) the scene camera is flat: it looks
straight at the game's plane down -Z, orthographic, from in front of it where the game's
camera is across and up, and as tall as the game's view (10 m if the game's camera is not
flat). Hold the right or the middle button and move the pointer to pan; the scene stays
under the pointer. The wheel zooms, about the place under the pointer, from half a metre
of the plane tall to 500 m. It neither turns nor flies, so W A S D Q E do nothing there.
The **2D** button beside the camera button, as in Unity's scene view, flips the scene camera
between the flat view and the view in depth, looking at the same place either way; it
starts as the game is, 2D or 3D, and keeps how it was left until a new scene is made. It can
be pressed with the scene camera off, and counts when it is next turned on.

**View modes.** The **View** menu changes how the scene is drawn, the mode it is in marked:
*Lit* (the game as it is), *Unlit* (each surface in its own colour), *Lighting only* (the
light on plain grey), *Normals* (which way surfaces face) and *Wireframe* (the edges of
every triangle). It is the `ViewMode` resource, so a game or an agent can set it too.

What is under the pointer is found from each entity's mesh, as a box round it; an entity
with no mesh (a light) is a small box where it stands. The camera the game is seen through
can't be picked.

The chosen entity also has three handles, drawn from its middle: red runs east, green up,
blue south. Dragging one by its outer part moves the entity that way and no other, which is
how a thing is lifted or lowered. They stay the same length in the picture however far off
the entity is. Turning and sizing in the picture are not there yet: use the inspector's
fields.

### The File menu

**File** has **New 2D scene** and **New 3D scene**, as Unity asks for at the start. Each takes
away everything in the scene (all but what is the app's own), puts in that mode's starting
scene (the 2D one a side-on level with a player that runs and jumps; the 3D one the room
`cargo run` opens on) and makes the game that mode, with its look. Nothing is chosen
afterwards, the 2D button follows the new mode, and the scene camera, if it was on, starts
again at the new scene's camera. It is one change: Undo has the old scene back whole, its
entities, its settings and its mode, and Redo makes the new one again. A new scene can't be
made while the game is played from the editor, and a new 3D scene needs a game that keeps
shapes (an asset server and meshes).

### Changing things, and keeping them

- Every change made from the app (a field, a parent, a name) can be taken back and made
  again: the Undo and Redo buttons, or Cmd/Ctrl+Z and Shift+Cmd/Ctrl+Z. One drag on a
  field is one change, however far it went, and so is one run of typing.
- **Save** (or Cmd/Ctrl+S) writes the scene: every entity with its registered components,
  and the registered settings. It goes to the file the app was opened on, or `scene.json`.
  `cargo run -- level.json` opens the app on a saved scene; if the file isn't there yet, it
  is where Save will write.
- Double-click a row of the tree (or Enter, or F2) to name the entity. A name is a
  component, `Name`, like any other; an empty one takes it away.

What is not taken back by Undo: what the game itself did meanwhile, and what an agent
changed through its own tools.

### The agent

The Agent panel is a conversation with an AI agent that is working on the game in the
window: write to it, Enter sends, and its answer appears as it is written, as Markdown.
Each use of a tool is a row of its own that opens to show what the tool was given and what
came back, with the picture if it was a screenshot. Stop stops it.

The agent is a program of its own that the window runs, behind a small interface
(`mira_app::editor::agent::Agent`: ask, stop), so another can be put there with
`Editor::with_agent`. The one the app starts with is Claude Code (`agent::ClaudeCode`), run
once for each thing asked and resuming the same conversation. It is found at `MIRA_AGENT`,
else `~/.local/bin/claude`, else `claude` on the path. It is given mira's own tools
(`mira_*`), which the game in the window serves itself over MCP, on a port and with a token of
its own, so it sees the frame, reads every entity and signal, and can pause, step and change
the game, the same as an agent outside ([MCP.md](MCP.md)). It may also read the project's
files. The tools that write or read files the game names, load code or end the game ask you
first, as below.

When it wants to do something that needs a yes from you, such as changing a file or running
a command, the question appears in the conversation with **Allow** and **Refuse**; it waits
up to ten minutes for the answer and takes no answer as a no. (Behind this: Claude Code is
told to put such questions to mira's `mira_approve` tool, which leaves the question in the
game for the app to show.) Each thing you ask also carries, unseen, which entity is chosen
in the app and what it is made of, so that "it" and "this" mean something.

The reading of Claude Code's output was written from its documentation and tested against
a stand-in program that prints the same lines; it has not yet been run against Claude Code
itself.

The app is tested as a person works it: `crates/mira_app/tests/editor.rs` opens it in
Neo's test window, which is drawn but never shown, and clicks its buttons and tree rows.
It needs a graphics card, so it runs when asked:

```sh
MIRA_FRAME_TESTS=1 cargo test -p mira_app --test editor
MIRA_FRAME_TESTS=1 MIRA_EDITOR_SHOT=window.png cargo test -p mira_app --test editor   # and a picture
```

## Playing from the scene as edited

The round Play button in the bar plays the game from the scene as it was edited, as in
Unity or Unreal; pressed again, it stops it and has the scene back as it was. Whatever the
game made while it played is gone, whatever it changed is as it was, and whatever it took
away is back, with the entities it was edited as. What was changed by hand while the game
played goes with the rest, and is not left to undo: playing is for trying things, and
editing is done with the game stopped. What there was to undo and redo when play began is
there again, whatever was undone while playing. Saving while playing saves the scene as it
was edited, not as the game has made it. The pause and step buttons work within a play as
outside one. What the scene holds is what [scenes](SCENES.md) save: every registered
component and setting. The [signals](SIGNALS.md) go back too: each one's value and timer,
and the facts and values the game told them, those told first while playing taken away.
What a plugin keeps to itself (its own state blocks) stays as the play left it.

## The game inside another program

A game normally opens its own window and runs its own loop (`App::run`). Inside an editor
neither is its own: the host opens the graphics device, owns the loop, and shows the game's
frames in a part of its interface. That much exists in mira now:

```rust
app.host(device, queue, wgpu::TextureFormat::Rgba8UnormSrgb, width, height);  // once
// then, each frame the host wants:
app.update();
let frame = mira::render::frame_texture(&app.world);   // to show
// and when the space given to the game changes:
app.host_resized(width, height);
```

- The frame is tone-mapped and opaque, and can be sampled. It is a new texture after a
  resize, so ask for it each frame.
- It is drawn in the sRGB format asked for. A host whose canvas holds sRGB-encoded bytes,
  as Armature's does, makes its view with `format.remove_srgb_suffix()` to get the bytes as
  stored; the texture allows that view.
- Input is the host's to pass on, through the input resources or `InjectedInput`.
- Ray tracing is off under a host: it depends on features the device was opened with.
- `examples/hosted_game` is a host with no window at all: it opens a device, runs the
  sacred-site game on it, changes its size and saves a frame.

## Pictures of the app

The game goes on while the app's window is covered or minimised, ten times a second in
place of every frame, so its debug connection still answers. A picture of the window, in
front or not, is taken with NeoCap by the app's process:

```sh
neo-recorder --pid <pid> --screenshot --out shot.png
```

## Panels to come

What other engines' editors have (Unreal, Unity, Godot), sorted by how near mira is to
having each. "Ready" means the engine already holds the data and only the panel is missing.

**Ready: the engine has the data** (all built: see "The panels" above)

| Panel | In other engines | What it would show here |
|---|---|---|
| Log | Output Log, Console | The game's log lines, filtered by level and by text; plugin reloads and failures as they happen |
| Console | Cmd, Console | A line to type any debug command (`pause`, `entities with=…`, `signal_force …`) with its answer |
| Profiler | Unreal Insights, Unity Profiler | Frame time as a graph; time per stage and per system (`FrameStats`), sorted |
| Systems | (Unity's Systems window) | Every system by stage, in the order and batches it runs, with what it reads and writes |
| Signal graph | Blueprint-like graphs | mira's circuit of rules, already built for in-game use, as a dock panel: rewire, force, rename |
| World settings | World Settings, Lighting, Project Settings | The registered resources (post-processing, shadows, fog, ambient light, voxel settings) as an inspector |
| History | Godot's History dock, Undo History | The list of changes made, to step back and forward through |
| Time | (Rewind in some debuggers) | Record, a scrubber over the kept moments, rewind; time scale; run until a signal |
| Failures | Message Log | Systems that panicked: message, where, stack; resume |
| Plugins | Plugins browser | Loaded plugins, their systems and components, reload now |
| Statistics | Stat overlays, Statistics | Entity and component counts, draw counts, memory |

**Needs some engine work first**

| Panel | In other engines | What is missing |
|---|---|---|
| Assets (built, as a list) | Content Browser, Project, FileSystem | Thumbnails; dragging into the scene; pictures put to use from there |
| Place (built, but for prefabs and dragging in) | Place Actors, Create menu | Prefabs in the palette; dragging a thing to where it is wanted |
| Prefab editor (saving and placing are built) | Blueprint/Prefab mode | Opening a prefab by itself; placed copies that follow the file, their overrides shown apart |
| More view modes (five are built) | View modes | Overdraw, shader cost, light and collision views |
| Material editor | Material Editor, Shader Graph | A material system with graphs (Phase 3) |
| Voxel tools | Landscape, Foliage, Modeling modes; Tile Palette | Brushes for sculpting and painting blocks; a block palette |
| Agent tasks | (none) | What the agent is doing as a list of steps with approvals; several agents at once |

**Further off: whole systems to build**

| Panel | In other engines | Depends on |
|---|---|---|
| Sequencer / Timeline | Sequencer, Timeline | Animation of any property over time; cinematics |
| Animation | Persona, Animator, AnimationTree | Skeletal animation loaded from files, an animation graph (Phase 4) |
| Curve editor | Curve Editor | Keyed curves |
| Particles | Niagara, VFX Graph | GPU particles (Phase 3) |
| Audio mixer | Audio Mixer, Audio buses | Audio (Phase 4) |
| Navigation | Navigation, NavMesh | Navmesh and pathfinding (Phase 4) |
| Behaviour tree | Behavior Tree editor | AI (Phase 4) |
| Game UI designer | UMG, UI Builder | A visual layout for `mira_ui` interfaces |
| Lighting | Lightmass, Light Mixer | Baked or dynamic global illumination (Phase 6) |
| Size map (references are built) | Size Map | How much each asset weighs, and what depends on what |
| Packaging (building is built) | Project Launcher, Build Settings | Packaging a game for a platform |
| Source control (looking is built) | Revision Control | Diffs of scenes read as changes to entities; committing from the app |
| Test results as a list (running them is built) | Session Frontend, Test Runner | Each test as a row to run alone; frame differences shown side by side |

## What Neo is to provide

Agreed in outline with the Neo session (October 2026); built there, not here.

1. **The viewport** (done, Neo `caaacc0`, Armature `9cd6e9d`). The shell hands the app its device and queue (`App::graphics`), and
   asks beforehand which optional features the app wants; an image made from a texture
   (`Image::from_texture`); a `viewport` widget that reports its bounds and scale, takes
   focus, forwards pointer and key input, captures the pointer for mouselook, and asks for
   a redraw every frame while playing; and a call once per presented frame, before drawing,
   in which mira steps and renders, so the picture shown is never a frame behind.
2. **Docking** (done, Neo `25c92b0`): a split tree, tabbed groups, the layout saved and restored.
3. **A tree** and **fields** (done, Neo `4548bd4`; expand, select, rename, drag to reparent) and **fields** for a property
   view: numbers that drag, vectors, entity references, a colour picker. The view itself is
   generated on mira's side from reflection.
4. **Dragging between panels** (done, Neo `a0db824`).
5. **A transcript** for the agent window (done, Neo `a0db824`): streamed Markdown, rows that fold for what the
   agent did, pictures inline, an input that grows and sends on Enter.

mira's signal graph stays the Armature widget it is; such a widget goes into a Neo app
unchanged. Undo is the app's own to keep.

## Limits to expect at first

One window. Frames paced by the display. No HDR output. The device opened with defaults
unless the app asks for more, so buffers are limited to 256 MB until mira asks for the
adapter's limit as it does in its own window.
