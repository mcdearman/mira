# Agents at the controls (MCP)

The engine is a [Model Context Protocol](https://modelcontextprotocol.io) server. A running
game serves MCP itself, so an AI agent can do what a developer at the game can, with nothing
else started: look at the scene, read and change any registered state, stop and step time,
go back, read failures with their stacks, watch and rewire the game's rules, and reload
plugins.

## Setting it up

A game played with `mira-play` serves MCP at `http://127.0.0.1:7880/mcp` (or on a free port if
that one is taken; it prints where). Tell the agent's host about it:

```sh
cargo run --bin mira-play -- examples/sacred_sites
claude mcp add --transport http mira http://127.0.0.1:7880/mcp
```

Any game made with `DefaultPlugins` does the same when `MIRA_MCP` is set
(`MIRA_MCP=127.0.0.1:7880`), and any app can call `App::serve_mcp(address)`. The engine app
serves its game's tools to its own agent this way, with a token of its own. `mira-play
--no-mcp` turns it off.

The server speaks the protocol's HTTP transport ("Streamable HTTP", revisions 2024-11-05 to
2025-06-18): one JSON-RPC message, or a batch, POSTed to `/mcp`, and the answer in the
response. It doesn't open a stream of its own, so a GET is answered 405, as the protocol
allows.

### For clients that only start a program

`mira-mcp` is the same server as a separate program, for MCP clients that start a server and
speak to it over standard input and output. It reaches the game over its
[debug connection](LIVE.md#the-debug-connection):

```sh
MIRA_DEBUG=127.0.0.1:7878 cargo run --example host -- chase
claude mcp add mira -- cargo run --quiet --manifest-path /path/to/mira/Cargo.toml --bin mira-mcp
```

`mira-mcp` finds the game at `--at address`, else at `MIRA_DEBUG`, else at 127.0.0.1:7878.
The game need not be running when the server starts; each tool call connects afresh and says
so plainly if nothing answers. It is also the server that can start a game itself
(`mira_launch`, below).

### Told as it happens

A client that opens a stream (a GET to `/mcp` asking for `text/event-stream`, as the
protocol's HTTP transport has clients do) is told what happens in the game as it happens,
without asking: a system failing (with where and its stack), a signal changing, the game
paused or going on, a warning or an error logged, a plugin loaded or reloaded, a script that
won't build and one that builds again. Each comes as a log message
(`notifications/message`, logger `mira`), at the level of error for a failure, a script's
problem or an error logged, of warning for a warning logged, and of information for the
rest, with the event as its data, the same as the debug connection's `watch` gives (see
[LIVE.md](LIVE.md)). `mira-mcp`, over standard input and output, tells the same on its
output once the client has begun, keeping a connection to the game that watches it beside
the calls, and making it again when the game is started again or another is launched.
A client that asks (`logging/setLevel`) for a level is told only what is at that level and
worse. A stream whose client falls 4096 messages behind is let go. An agent that has stepped the game,
or is waiting for a rule to come true, hears of it rather than asking again and again.

## Keeping it to this machine

Anyone who can reach the server can change the game, so:

- It listens on a loopback address only (127.0.0.1 or ::1); any other is refused, and so is
  any other for the debug connection.
- A request must name this machine as its `Host`, so a web page whose name has been pointed
  here (DNS rebinding) is turned away; a request from a web page elsewhere (its `Origin`) is
  turned away; a body must be `application/json`, which a page can't send without asking
  first, and nothing here answers its asking.
- The debug connection ends a connection at its first line that isn't a JSON object, so an
  HTTP request a page sends to that port can't have its body run as a command.
- With `MIRA_MCP_TOKEN` set, a request must carry `Authorization: Bearer <that token>`. The
  engine app always gives its game a token, and tells it only to its agent.
- The engine app's agent may use the tools that look at and play the game without asking;
  those that write or read files the game names, load code or end the game (`mira_save_scene`,
  `mira_signals_save`, `mira_signals_load`, `mira_load_scene`, `mira_save_prefab`, `mira_script_write`,
  `mira_script_rename`, `mira_reload_plugins`, `mira_quit`) are put to the
  person at the app first, like any change to a file.

## The tools

Each tool is one command of the [debug connection](LIVE.md#the-debug-connection), named
`mira_` and the command.

| Tools | For |
| --- | --- |
| `mira_launch`, `mira_log`, `mira_quit` | starting a game for the other tools to drive, reading what it prints, stopping it (`mira_launch` and `mira_log` only from `mira-mcp`) |
| `mira_status` | where the game is: frame, time, paused, failures, entity count |
| `mira_screenshot` | **seeing the scene**: the next rendered frame as an image, scaled to `width` (1024); or, given `from` and `at`, the scene from anywhere, with a camera of the game's own made for it (drawn a few frames to settle, then let go), so what the game shows is left as it is |
| `mira_describe` | the scene in words: the camera, and what there is, things on screen first and nearest first, with where on the screen each appears |
| `mira_entities`, `mira_get`, `mira_set`, `mira_remove`, `mira_spawn`, `mira_despawn` | entities and their components, by name |
| `mira_changes` | what changed since you last asked: ask once for a `mark`, then with it as `since` for the entities spawned and despawned, the components added, removed and changed (with what each is now), and the resources changed or taken away, and a new mark in place of the one asked from; the last 8 marks given are kept, each asker holding one |
| `mira_resource` | game-wide settings, read or set |
| `mira_types`, `mira_schema`, `mira_unregistered` | what can be read and written, the shape of each type, and what can't be seen at all |
| `mira_systems`, `mira_failures`, `mira_profile` | what runs, what it touches, what broke and where, and where the time goes |
| `mira_passes` | the passes that draw a frame, in order, with what each reads and writes, how long it took to record and how long the graphics card took over it |
| `mira_pause`, `mira_resume`, `mira_step`, `mira_time_scale` | time; `mira_step` waits for its frames and answers with the status after them |
| `mira_run_until` | runs until a [signal](SIGNALS.md) is true, then pauses: getting the game to a moment worth looking at |
| `mira_approve` | asks the person at the engine app whether something may be done, and waits for the answer: what an agent run from the app is told to use for its permission questions |
| `mira_input` | **playing the game**: keys, mouse buttons, mouse motion, position and wheel, a game controller's buttons and sticks (`pad_button`, `pad_axis`), and text typed into the interface, as if at the keyboard |
| `mira_record`, `mira_history`, `mira_rewind` | going back |
| `mira_signals`, `mira_signal_set`, `mira_signal_force`, `mira_signal_connect`, `mira_signal_define`, `mira_signal_rename`, `mira_signal_remove` | the [signal graph](SIGNALS.md): the game's rules, drawn and listed, and changed live |
| `mira_reload_plugins`, `mira_save_scene`, `mira_load_scene` | code and data: a scene file saved, or put into the world beside what is there |
| `mira_features`, `mira_place` | what the game has that works as it comes (a car, say), and one of them put down on the ground at a point: see [FEATURES.md](FEATURES.md) |
| `mira_spawn_prefab`, `mira_save_prefab` | a prefab placed at a point, built from its file and rebuilt when it changes; and an entity with what is under it saved as a prefab (`prefabs/<name>.json` in the asset folder, never over one there unless asked), to be placed again |
| `mira_import_animation` | **recorded motion**: a motion-capture file (`.bvh`) or a model file's clips played on a character, retargeted to its skeleton, with which of its bones the recording moves and which rest (to match the rest with `bones` and ask again); or, with no character, as an animated rig of its own, standing where and as tall as asked. See [ANIMATION.md](ANIMATION.md#recorded-motion) |
| `mira_record_animation` | a character's motion as the game plays it (clips, graph, gait, reaching, root motion) recorded to a `.bvh` file in the asset folder, to import again; its `mira.MotionRecording` says how it goes. See [ANIMATION.md](ANIMATION.md#recording-motion) |
| `mira_scripts` | the game's scripts as the engine keeps them built: which build, what the compiler said of those that don't, which are being built now; and the plugins loaded. An agent that has changed a script waits here for it to be built again |
| `mira_script_read`, `mira_script_write` | **changing the game itself**: a script's text, by its file's name or its plugin's; and a script written, or a new one made beside the others, built while the game runs and taken up once it builds. Only the game's own scripts are read or written, and a new one only in their folder |
| `mira_script_rename` | **changing the game itself**: a definition renamed in an Idyll script, by its id (`value:area`, `type:Shape`, `type:Shape/Circle`, `type:Point/x`), where it is declared and wherever a name in the script means it, not wherever the same letters are. Idyll renames it (`idyll rename`), a record's field with its projection and a trait's method with its record's field, and checks that every name in the renamed script means what it did: a new name that clashes with one already there, that a parameter or a `let` would take over, or that would capture another's use, is refused. Not renamed: a definition exported with `@export` (the engine finds it by its name). It is done beside the game; the event `script_renamed` (or `script_rename_refused`, with why) says how it went, and the script is then built again as one saved is |
| `mira_pane_open`, `mira_pane_update`, `mira_pane_close`, `mira_panes` | **showing the person**: live panes beside the game in Mira Live (watched values, a plot over time, a table of entities, a note, a camera view of its own), read again by the game every frame. See [LIVE_DESKTOP.md](LIVE_DESKTOP.md#panes) |
| `mira_actors`, `mira_actor_beat`, `mira_actor_note`, `mira_take` | **directing actors**: the actors and marks of a scene, a beat for an actor (where to go, how fast, what to look at, what to say), a direction note in words, and takes recorded and played back. See [FILM.md](FILM.md) |

A command the game refuses comes back as a tool result marked as an error, with the reason in
words, so the agent can read it and try something else.

## Watching what agents do

The server keeps each tool called through it, and each client that began, with who it was
(the name it gave in `initialize`, else its `User-Agent`), what it was given, what came back
(a picture said as one), how long it took and whether it failed: the last 300, as
`App::mcp_calls`. The engine app's **MCP** panel shows them as they are made
([EDITOR.md](EDITOR.md)). `mira::mcp_http::call_tool` calls a tool of a server on this
machine as an agent would, with its token; the app's Log calls tools that way from its MCP
line, so a person can try what an agent would, and the call shows with the agents'.

## Owning a game

An agent doesn't need a person to start the game for it. Through `mira-mcp`, `mira_launch` runs a command line in
the project's folder, tells the game where to listen, and waits until it answers, however long
the build takes; `mira_log` reads the last lines the game printed, which is where a failed
launch explains itself; `mira_quit` asks it to stop and makes sure it has. A game the server
launched is stopped when the agent's connection closes.

A launched game runs with its window hidden unless asked otherwise (`"hidden": false`): it
renders as usual, off screen, and `mira_screenshot` shows what would have been on it, so an
agent can work on a game without windows opening on the person's screen. Any game can be run
that way with `MIRA_HIDDEN=1`, or `WindowSettings { visible: false, .. }`.

```text
mira_launch  {"command": "cargo run --bin mira-play -- examples/sacred_sites --headless"}
mira_signals
mira_quit
```

## Playing to a moment

An agent that has changed something wants to see what happens, and what happens usually takes
input and time. `mira_input` plays keys and the mouse into the game (a tap, or a press held
until released); keys arrive at the start of the next simulated frame, so a key played into a
paused game is there, pressed that very frame, when the game is stepped; the pointer arrives
at once, paused or not, as a real mouse does, so an agent can work a paused game's interface, and so does `text`, which is typed into whichever field was clicked (a line break in it is Enter). `mira_run_until`
then runs the simulation until a signal is true, or a number of frames have passed, and
pauses:

```text
mira_pause
mira_input      {"key": "KeyD", "action": "press"}
mira_run_until  {"signal": "player.at_door", "max_frames": 600}   → {"reached": true, "frame": 412, …}
mira_screenshot
```

Any condition worth waiting for can be made a signal first, with `mira_signal_define` or in
the game's code.

## What an agent can know

Everything registered with the [type registry](SCENES.md): `mira_types` lists it and
`mira_schema` describes it. State that is not registered is invisible here, as it is to
scenes and to stepping back; that is the reason to register a game's components and
resources. `mira_unregistered` lists what a running game holds that isn't: each component
type with how many entities have it, and each resource. It names the engine's own gaps as
well as the game's. A plugin's components appear once the plugin
[describes](PLUGINS.md#describing-components) them.

## What isn't here yet

- Overlays on a screenshot (entity ids, colliders, the signal graph) are to come.
- `mira_describe` gives what is drawn its size (the box it fills in the world, not its exact
  shape) and says what hides what by those boxes, from the camera to the middle of each: a
  thing seen through a gap in a box, or around its edge, may be told as hidden.
- What is told as it happens is told over HTTP only: `mira-mcp` (standard input and output)
  doesn't pass it on yet.
- A hidden game still needs a display to make its (unseen) window on, so it can't yet run
  on a machine with none. Stepped frames are each `Live::step` long (1/60 s), so a stepped
  run is repeatable as far as the game itself is.
- Without a token, any program on the machine can reach the server; see above.
