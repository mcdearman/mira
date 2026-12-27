//! The Model Context Protocol face of the engine: what lets an AI agent drive a running game
//! as a developer would, seeing the scene and reading and changing all of its state.
//!
//! The engine serves it itself: a game started with `MIRA_MCP=127.0.0.1:7880` (or
//! [`App::serve_mcp`](crate::app::App::serve_mcp)), and the engine app always, answer MCP
//! clients over HTTP at `/mcp` (see [`crate::mcp_http`]). For clients that only start a program
//! and speak to it over standard input and output, `mira-mcp` does the same as a separate
//! process and reaches the game over its [debug connection](crate::remote); it can also launch
//! the game. Every tool is one command of the debug connection; `screenshot` also reads the
//! saved frame back and returns it as an image.
//!
//! This module is the protocol with the transport left out, so it can be tested without
//! processes or sockets: [`handle_message`] takes a line and a way to ask the game.

use crate::reflect::{json, Value};

/// The protocol revisions this speaks, newest first. What this serves (tools, text and image
/// content) is the same in each, so a client is answered in the one it asks for.
const PROTOCOLS: &[&str] = &["2025-06-18", "2025-03-26", "2024-11-05"];

/// Whether this speaks a revision of the protocol.
pub fn speaks(revision: &str) -> bool {
    PROTOCOLS.contains(&revision)
}

/// A tool: a debug command, what it is for, and its arguments as
/// `name: type: description`, with `?` after the name of an optional one.
struct Tool {
    command: &'static str,
    about: &'static str,
    arguments: &'static [&'static str],
}

const TOOLS: &[Tool] = &[
    Tool {
        command: "launch",
        about: "Starts a game for these tools to drive, and waits until it answers. Give the command that runs it, as you would type it in the project's folder (for example `cargo run --bin mira-play -- examples/sacred_sites --headless`). The game is told where to listen; anything it prints goes to a log that `mira_log` reads. One game at a time: launching again stops the one before.",
        arguments: &[
            "command: string: the command line that runs the game",
            "folder?: string: the folder to run it in (default: where this server was started)",
            "hidden?: boolean: run it with its window hidden; it still renders, and screenshots still work (default true, so nothing appears on the person's screen)",
        ],
    },
    Tool {
        command: "log",
        about: "The last lines the launched game printed (its log and anything it wrote to standard output or error). Where to look when a launch fails or the game stops answering.",
        arguments: &["lines?: integer: how many lines from the end (default 40)"],
    },
    Tool {
        command: "quit",
        about: "Asks the game to stop, as closing its window would. A game this server launched is waited for, and stopped for good if it doesn't go.",
        arguments: &[],
    },
    Tool {
        command: "approve",
        about: "Asks the person at the engine app whether something may be done, and waits for their answer. For an agent run from the app, whose requests to change files or run commands are put to them this way.",
        arguments: &[
            "tool_name: string: what is wanted, by the name of the tool that would do it",
            "input?: object: what that tool would be given",
        ],
    },
    Tool {
        command: "status",
        about: "The game at a glance: frame, seconds of game time, time scale, whether it is paused, how many systems have failed, how many entities there are. Start here.",
        arguments: &[],
    },
    Tool {
        command: "screenshot",
        about: "See the scene: returns the game's next rendered frame as an image. Works while paused. Fails for a game with no window.",
        arguments: &[
            "width?: integer: how many pixels wide the image should be (default 1024; the frame is scaled down to it, never up)",
            "from?: array: to see the scene from somewhere else: where from, as [x, y, z] (with `at`); the game's own view is left as it is",
            "at?: array: and the point looked at, as [x, y, z]",
        ],
    },
    Tool {
        command: "describe",
        about: "The scene in words: where the camera is and what there is, things on screen first and nearest first, each with its position, where on the screen it appears, its size (the box it fills in the world, for what is drawn), what hides it if something does, and what it is made of. Cheaper than a screenshot, and works for a game with no window.",
        arguments: &["limit?: integer: how many entities to list (default 40)"],
    },
    Tool {
        command: "entities",
        about: "Lists entities with the names of the components each has. Entities are numbers; pass them to the other tools.",
        arguments: &[
            "with?: string: only entities with this component, e.g. mira.Camera",
            "limit?: integer: how many to list (default 200); `total` in the answer says how many there are",
        ],
    },
    Tool {
        command: "get",
        about: "Reads an entity's components: one by name, or all of them.",
        arguments: &[
            "entity: integer: the entity's number",
            "component?: string: a component name; leave out for every component",
        ],
    },
    Tool {
        command: "set",
        about: "Changes a component on an entity, or adds it. With `path`, sets one field (e.g. translation.1) and leaves the rest; without, `value` is the whole component. Use `schema` to learn a component's shape.",
        arguments: &[
            "entity: integer: the entity's number",
            "component: string: the component's name",
            "value: any: the new value",
            "path?: string: a field inside the component, parts joined by dots",
        ],
    },
    Tool {
        command: "remove",
        about: "Takes a component off an entity.",
        arguments: &["entity: integer: the entity's number", "component: string: the component's name"],
    },
    Tool {
        command: "spawn",
        about: "Makes an entity with the given components. Returns its number.",
        arguments: &["components: object: component values by component name"],
    },
    Tool {
        command: "despawn",
        about: "Removes an entity and everything below it in the hierarchy. Returns how many entities went.",
        arguments: &["entity: integer: the entity's number"],
    },
    Tool {
        command: "resource",
        about: "Reads a registered resource (a game-wide setting such as mira.Fog or mira.PhysicsSettings), or sets it when `value` is given: the whole of it (fields left out take their defaults), or with `path` only that part of it.",
        arguments: &["name: string: the resource's name", "value?: any: a new value for it, or for the part at `path`", "path?: string: the part to set, such as `gravity` or `color.0`; the rest stays as it is"],
    },
    Tool {
        command: "assets",
        about: "Every asset the game knows by name (pictures, model files and their parts, shapes, prefabs): whether each is loading, loaded or failed, what it needs, and whether it and all it needs are ready. Also how many are still loading.",
        arguments: &[],
    },
    Tool {
        command: "types",
        about: "The names of every component and resource that can be read and written by name.",
        arguments: &[],
    },
    Tool {
        command: "unregistered",
        about: "What the game holds that these tools cannot see: components and resources that exist but are not registered by name, with how many entities have each. State listed here is invisible to get/set, scenes and rewind; registering the type fixes that.",
        arguments: &[],
    },
    Tool {
        command: "schema",
        about: "The shape of a component or resource: its fields and their types, as needed to write a value of it.",
        arguments: &["name: string: a component or resource name"],
    },
    Tool {
        command: "systems",
        about: "The game's systems by stage, in the order they run: what each reads and writes, its ordering constraints, how long it takes, whether it is suspended after a failure, and which systems could run in parallel (`batch`).",
        arguments: &["stage?: string: one stage only, e.g. Update"],
    },
    Tool {
        command: "passes",
        about: "The passes that draw a frame, in the order they run: what each reads and writes (targets and other things, by name), how long it last took to record its work, in microseconds of the engine's own time (micros), and how long the graphics card last took to do that work (card_micros, null where the card cannot say). This is the render graph; a pass a plugin added shows where it fell.",
        arguments: &[],
    },
    Tool {
        command: "profile",
        about: "Where the time goes: how long recent frames took (mean and worst), what each stage took in the last frame, and the systems that cost the most. The frame time is the engine's own work, not the wait for the display; card_millis is what the graphics card took to draw a frame, and the slower of the two is what the frame rate can reach.",
        arguments: &["systems?: integer: how many of the costliest systems to list (default 10)"],
    },
    Tool {
        command: "failures",
        about: "Systems that have panicked or thrown, each with its message, source location and stack. A failure pauses the game; fix the code (plugins reload when saved) or call `resume`.",
        arguments: &[],
    },
    Tool {
        command: "pause",
        about: "Stops the simulation. Rendering, input, hot reload and these tools carry on.",
        arguments: &[],
    },
    Tool {
        command: "resume",
        about: "Carries on after a pause, and lets systems that failed run again.",
        arguments: &[],
    },
    Tool {
        command: "step",
        about: "Runs a number of frames of the simulation and pauses again. Waits for them to have run; the answer is the game's status afterwards.",
        arguments: &["frames?: integer: how many frames (default 1)"],
    },
    Tool {
        command: "run_until",
        about: "Runs the simulation until a signal is true, then pauses: the way to get the game to a moment worth looking at. Waits for it; the answer is the game's status, where `reached` says whether the signal came true or the frames ran out.",
        arguments: &[
            "signal: string: the signal to wait for",
            "max_frames?: integer: give up after this many frames (default 600)",
        ],
    },
    Tool {
        command: "input",
        about: "Plays input into the game as if at the keyboard and mouse, a touch screen or a game controller, so the game can be played, not only inspected. It arrives at the start of the next simulated frame, so with a paused game follow it with `step`. Keys are named as winit names them: KeyW, Space, ArrowLeft, Digit1, ShiftLeft, Enter, Escape, F5.",
        arguments: &[
            "key?: string: a key name",
            "mouse_button?: string: left, right or middle",
            "action?: string: tap (the default: down, then up `frames` later), press (down and held) or release",
            "frames?: integer: how long a tap is held (default 1)",
            "mouse_motion?: array: [dx, dy] of raw mouse movement, as mouselook reads it",
            "mouse_position?: array: [x, y] of the cursor in pixels",
            "mouse_scroll?: array: [x, y] lines the wheel turns, where the cursor is; positive y scrolls up",
            "text?: string: text to type into whichever field of the game's interface has the keyboard (click the field first); a line break in it is Enter. It arrives even while the game is paused, and the game's own keys do not see it",
            "touch?: array: [x, y] in pixels where a finger goes down on the screen; lifted there `frames` later, it is a tap",
            "touch_to?: array: [x, y] where the finger is drawn to before it is lifted: a swipe, where that is far enough",
            "touch2?: array: [x, y] where a second finger goes down at the same time, drawn over the same frames: the two pinch (drawn apart or together) and twist (turned about each other), as `PinchOut`, `PinchIn`, `TwistRight` and `TwistLeft` are bound",
            "touch2_to?: array: [x, y] where the second finger is drawn to before it is lifted",
            "pad_button?: string: a button of a game controller, by where it is on it: South, East, West, North, LeftBumper, RightBumper, LeftTrigger, RightTrigger, Select, Start, LeftStick, RightStick, Up, Down, Left, Right. Pressed as a key is, with `action` and `frames`",
            "pad_axis?: string: a stick or trigger of a game controller to put at `value`: LeftX, LeftY, RightX, RightY (-1 to 1; right and up are more), LeftPull, RightPull (0 to 1). It stays there until put elsewhere",
            "value?: number: where `pad_axis` is put",
        ],
    },
    Tool {
        command: "window",
        about: "Takes the game's window from it or gives it back, as a phone does when an app is put away and brought back. Away, the game lets go of what it draws on and draws off screen (screenshots still work); back, it takes up a new surface and shows its frames again. For trying, at a desk, that a game lives through it.",
        arguments: &["to: string: away or back"],
    },
    Tool {
        command: "time_scale",
        about: "Slows the game down or speeds it up: 0.25 is quarter speed, 1 is normal.",
        arguments: &["scale: number: how fast game time runs against the clock"],
    },
    Tool {
        command: "record",
        about: "Turns the recording of snapshots on or off, which is what makes `rewind` possible. Each snapshot is a whole scene, so leave it off when not needed.",
        arguments: &[
            "on?: boolean: whether to record",
            "every?: integer: frames between snapshots (default 30)",
            "keep?: integer: how many snapshots to keep (default 240)",
        ],
    },
    Tool {
        command: "history",
        about: "The moments (frame and seconds) that `rewind` can go back to.",
        arguments: &[],
    },
    Tool {
        command: "rewind",
        about: "Steps the game back to an earlier snapshot and pauses it there. Later snapshots are forgotten. Needs `record` to have been on.",
        arguments: &[
            "frames?: integer: how many frames back (default 60)",
            "to_frame?: integer: or the frame to go back to",
        ],
    },
    Tool {
        command: "signals",
        about: "The signal graph: the game's rules as values derived from the world and from each other. Returns a drawing of it (what is true, what feeds what) and every node with its kind, inputs and value.",
        arguments: &[],
    },
    Tool {
        command: "signal_set",
        about: "Sets a constant signal, defining it if need be: a setting the rules read.",
        arguments: &["name: string: the signal's name", "value: any: true, false or a number"],
    },
    Tool {
        command: "signal_force",
        about: "Holds a signal's output at a value whatever it would work out, to try something; leave `value` out to let it go.",
        arguments: &["name: string: the signal's name", "value?: any: true, false or a number"],
    },
    Tool {
        command: "signal_connect",
        about: "Connects one input of a signal to a different signal.",
        arguments: &[
            "name: string: the signal whose input changes",
            "input: integer: which input, from 0",
            "to: string: the signal it should read",
        ],
    },
    Tool {
        command: "signal_define",
        about: "Defines a rule: a signal worked out from others, or replaces one. Operations: and, or, not, count, sum, select, timer, held_for (needs `seconds`), less, less_or_equal, equal, greater_or_equal, greater, constant (needs `value`).",
        arguments: &[
            "name: string: the signal's name",
            "op: string: the operation",
            "inputs?: array: the names of the signals it reads, in order",
            "seconds?: number: for held_for",
            "value?: any: for constant",
        ],
    },
    Tool {
        command: "signals_save",
        about: "Saves the game's rules (every signal that isn't read from the world in code: its operation, inputs and constants) to a JSON file, to keep what was worked out while the game ran.",
        arguments: &["path: string: where to write the file"],
    },
    Tool {
        command: "signals_load",
        about: "Reads rules from a file written by signals_save and defines them, replacing rules of the same name. Returns how many were defined.",
        arguments: &["path: string: the file to read"],
    },
    Tool {
        command: "signal_rename",
        about: "Gives a rule another name; everything that reads it follows. Sources keep the names the game gave them.",
        arguments: &[
            "name: string: the signal's name now",
            "to: string: its new name, one word",
        ],
    },
    Tool {
        command: "signal_remove",
        about: "Removes a signal.",
        arguments: &["name: string: the signal's name"],
    },
    Tool {
        command: "reload_plugins",
        about: "Reloads every plugin whose file has changed, now. Returns how many reloaded.",
        arguments: &[],
    },
    Tool {
        command: "save_scene",
        about: "Saves every entity's registered components, and the registered resources, to a JSON scene file. Returns how many entities were saved.",
        arguments: &["path: string: where to write the file"],
    },
    Tool {
        command: "save_prefab",
        about: "Saves an entity, with everything under it, as a prefab in the game's asset folder (`prefabs/<name>.json`), to be placed again with `mira_spawn_prefab`. Returns the prefab's name and how many entities it holds.",
        arguments: &[
            "entity: integer: the entity at the top of what to save",
            "name: string: the prefab's name: letters, digits, dashes, underscores and spaces",
            "replace?: boolean: save over a prefab of that name already there (default false)",
        ],
    },
    Tool {
        command: "load_scene",
        about: "Puts a JSON scene file's entities into the world, beside what is there (references among them kept, assets loaded by name). Returns the new entities, and what of the file could not be loaded and why.",
        arguments: &["path: string: the scene file"],
    },
    Tool {
        command: "features",
        about: "What this game can be given by putting one thing down, the engine's features and the game's own (a car, a van, a bus): each one's name, what it is, and the components it is made of. Each works as it comes. Put one down with `mira_place`; tune it with `mira_set` on its components, whose settings `mira_schema` gives.",
        arguments: &[],
    },
    Tool {
        command: "place",
        about: "Puts one of the game's features (`mira_features`) in the scene, standing on the ground at a point, working as it comes. Returns its entity.",
        arguments: &[
            "feature: string: its name, as `Car`",
            "at?: array: the ground it stands on, as [x, y, z] (default the origin)",
            "facing?: number: which way it faces, in degrees clockwise from north, which is -Z (default north)",
        ],
    },
    Tool {
        command: "spawn_prefab",
        about: "Places an instance of a prefab (a scene file in the game's asset folder, or one the game named) at a point: built from the prefab the next frame, and rebuilt when its file changes. Returns the instance's entity.",
        arguments: &[
            "prefab: string: the prefab's name, as `prefabs/crate.json`",
            "at?: array: where, as [x, y, z] (default the origin)",
        ],
    },
    Tool {
        command: "import_animation",
        about: "Plays a recording of motion: a motion-capture file (`.bvh`, as suits, camera rigs and phone apps record, and libraries of recorded motion keep) or the clips of a model file (`.glb`/`.gltf`), from the game's asset folder. With `onto`, on a character: its model plays the recording's clips too, retargeted to its skeleton (bones matched by name, or by `bones`), and plays the first now; the answer says which of the character's bones the recording moves and which rest, to fix with `bones` and ask again. Without `onto`, as an animated rig: a new entity, its skeleton drawn as a figure of bones, playing the recording. Saved with the scene as a model and what it plays. Returns the clips (name, duration) and the entity.",
        arguments: &[
            "file: string: the recording, in the game's asset folder, as `mocap/walk.bvh` (a `.bvh` file's one clip is named for the file: `walk`)",
            "onto?: integer: a character (an entity with a model that has a skeleton) to play it on; without it, a new animated rig is made",
            "bones?: array: with `onto`, which bone of the recording each bone of the character follows where their names differ, as [{\"from\": \"Hips\", \"to\": \"pelvis\"}]; a bone mapped from \"\" rests",
            "play?: boolean: play its first clip now (default true; a character with an animation graph plays what its graph says)",
            "at?: array: without `onto`, where the rig stands, as [x, y, z] (default the origin)",
            "height?: number: without `onto`, how tall the rig stands, in metres (default: a recording taller than 3 units, as most are in centimetres or inches, stands 1.75; a smaller one as the file says)",
        ],
    },
    Tool {
        command: "record_animation",
        about: "Records a character's motion as the game plays it (its clips, animation graph, gait and reaching, and the entity moving as a whole) to a motion-capture file (`.bvh`) in the game's asset folder, to play again with `mira_import_animation`: retargeted to another character, or as an animated rig. It begins now and is written once `seconds` of game time have played (paused, nothing is recorded: run or step the game). The entity's `mira.MotionRecording` says how it goes: `frames` so far, `done`, and the `problem` if one stopped it. Returns the file and how many frames it will hold.",
        arguments: &[
            "entity: integer: the character (an entity whose model has a skeleton)",
            "file?: string: where to write it, as `recordings/wave.bvh` (default `recordings/<the entity's name>.bvh`)",
            "seconds?: number: how long to record, in seconds of game time (default 5, at most 600)",
            "fps?: number: frames a second (default 30, from 1 to 240)",
            "replace?: boolean: write over a file of that name already there (default false)",
        ],
    },
    Tool {
        command: "changes",
        about: "What changed in the game since you last asked, instead of reading the world again. Ask with no `since` first: the answer is a `mark` for how everything is now (and how many entities, components and resources there are). Ask again with that mark as `since`: the answer has the entities `spawned` (with their components) and `despawned`, the components `added`, `removed` and `changed` (each with its entity and what it is now), the `resources` changed, `more` (how many changes past `limit` weren't told), and a new `mark` for next time, in place of the one asked from. The last 8 marks given are kept, each asker holding one.",
        arguments: &[
            "since?: integer: the mark of the last look; without it, the answer is a mark to begin from",
            "limit?: integer: the most changes told (default 200)",
            "values?: boolean: false to leave out what each change is now (default true)",
        ],
    },
    Tool {
        command: "scripts",
        about: "The game's scripts, as the engine keeps them built: each one's file, whether it builds (or what the compiler said), whether it is being built now; and the plugins loaded, with how many times each has been. After changing a script, wait until it is built again here.",
        arguments: &[],
    },
    Tool {
        command: "script_read",
        about: "The text of one of the game's scripts (those `mira_scripts` lists), and where its file is.",
        arguments: &["script: string: the script's file name, as `Greens.idl`, or its plugin's name, as `greens`"],
    },
    Tool {
        command: "script_write",
        about: "Writes one of the game's scripts with new text, or makes a new one beside them (a plain file name ending `.idl`: scripts are Idyll). It is built again on the next frame and taken up while the game runs once it builds; until then the game goes on with what last did. Wait in `mira_scripts` to see it build, or what the compiler said. Returns the file written and whether the script is new.",
        arguments: &[
            "script: string: the script's file name, as `Greens.idl` (or its plugin's name, for one that exists)",
            "text: string: the whole script",
        ],
    },
    Tool {
        command: "script_rename",
        about: "Renames a definition in one of the game's Idyll scripts: where it is declared, and wherever a name in the script means it (as Idyll says), not wherever the same letters are written, so parameters and other modules' names of that name are left alone. The definition is named by its id: `value:area` for a function or value, `type:Shape` for a type, `type:Shape/Circle` for a constructor, `type:Point/x` for a record's field. Idyll checks the script renamed means what it did: a new name that clashes with one already there, or that a parameter would take over, is refused; a definition exported with `@export` (the engine finds it by its name) is not renamed. It is done beside the game: the answer says it has begun, and an event says how it went (`script_renamed`, or `script_rename_refused` with why), after which the script is built again as one saved is.",
        arguments: &[
            "script: string: the script's file name, as `Greens.idl`, or its plugin's name",
            "id: string: the definition's id, as `value:area` or `type:Shape/Circle`",
            "to: string: its new name",
        ],
    },
    Tool {
        command: "pane_open",
        about: "Opens a pane beside the game for the person at it (Mira Live shows panes next to the game as they play and prompt you): a live view of what you want them to see, read again by the game every frame, so it moves as they play with no further calls. Kinds: `watch` (rows of label and value: give `rows`, each with `label` and where it is read from), `plot` (one number over time: give `source`), `table` (the entities `with` a component, a row each: give `columns`, each a `component` and `path` of the row's entity, or `path` \"name\"/\"entity\"), `text` (Markdown you write: give `text`; add to it later with `mira_pane_update` and `append`), `view` (the scene from a camera of the pane's own, drawn live: `from` and `at`, or `follow` an entity with `from`/`at` as offsets from it, `top_down` metres for a map straight down). A value is read from a `component` of an `entity` (number) or `named` entity, a `resource`, a `signal`, or a `stat` (frame, fps, frame_ms, seconds, paused, entities), with an optional `path` into it (`translation.1`). Give an `id` to replace the pane with that id later. Answers with the pane and what it shows now; a value that can't be read says why in its place. Panes are for the person: open one when seeing something as it changes helps them (a speed while they drive, the enemies' health in a fight, a map), and close it when it no longer does.",
        arguments: &[
            "kind: string: watch, plot, table, text or view",
            "title?: string: what the pane is called, in a few words",
            "id?: string: an id of your own; opening with an id that is open replaces that pane (default: a new id, in the answer)",
            "rows?: array: for watch: [{label, entity|named, component, path} | {label, resource, path} | {label, signal} | {label, stat}]",
            "source?: object: for plot: where the number is read from, as a row is",
            "history?: integer: for plot: how many samples are kept (default 300)",
            "with?: string: for table: the component its entities have, e.g. mira.RigidBody",
            "columns?: array: for table: [{label?, component, path?} | {path: \"name\"} | {path: \"entity\"}]",
            "text?: string: for text: the words, as Markdown; under any other kind, a note",
            "from?: array: for view: where the camera stands, [x, y, z] (an offset from the entity followed, if `follow` is given)",
            "at?: array: for view: the point it looks at, [x, y, z] (likewise an offset)",
            "follow?: any: for view: an entity to follow, by number or name",
            "top_down?: number: for view: a map straight down this many metres tall, instead of a perspective view",
            "width?: integer: for view: the picture's width in pixels (default 480)",
            "height?: integer: for view: its height (default 270)",
            "every?: integer: read every this many frames (default 1)",
        ],
    },
    Tool {
        command: "actors",
        about: "The actors and marks of a scene to direct (see docs/FILM.md): each actor's name, who the character is (what the agent playing them is told), what they are doing now in words, their phase (listening, pausing, walking, hesitating, turning, there), the line they are saying, where they stand, their current beat, and the director's notes given since their beat was last written; each mark's name, what it is, where it is and the way an actor arriving there faces; and the takes recorded.",
        arguments: &[],
    },
    Tool {
        command: "actor_beat",
        about: "Gives an actor a new beat: what to do now, which they start on from where they stand. Give only the fields to change; the rest stay as they are (or, with `fresh`, go back to their defaults). Fields: `go_to` (a mark's name; empty to stay), `pace` (1 is their own walk; 0.6 slow and unwilling, 1.4 a hurry), `pause` (seconds before moving), `glance` (what to look at during the pause), `stops` (how many times to stop on the way, unsure), `gaze` (what to look at while walking and once there), `face` (what to turn to once there; empty for the way the mark faces), `line` and `line_when` (arrive, now or after_pause; shown as words, there is no voice yet), `tension` (0 to 1: the head drops and turns slow as it rises). Things to look at or face are actors' or marks' names, `camera` or `floor`. Writing a beat takes the notes waiting for this actor as read. The body is moved by the engine every frame; you only say what to do.",
        arguments: &[
            "actor: string: the actor's name (or entity number)",
            "beat: object: the fields to change, as {\"go_to\": \"window\", \"pace\": 0.6, \"stops\": 1, \"gaze\": \"floor\"}",
            "fresh?: boolean: start from a beat of defaults instead of the current one (default false)",
        ],
    },
    Tool {
        command: "actor_note",
        about: "Gives an actor a direction note in words, as a director would (\"more hesitant, cross to the window\"). Words the engine knows change their beat at once (hesitant, confident, faster, slower, angry, calm, cross to <mark>, look at <name>, stop), and they look up as they hear it; the whole note is kept in their notes for the agent playing them, who answers with `mira_actor_beat`. Returns what changed at once and the beat now.",
        arguments: &[
            "note: string: the direction, in words",
            "actor?: string: whom it is for; without it, the actor the note starts by naming (\"Marcus, slower\")",
        ],
    },
    Tool {
        command: "take",
        about: "Takes of the scene: `start` records a new take (every frame of every actor, and the notes and beats given during it), `stop` ends it and keeps it, `play` plays a kept take back exactly as it was recorded (the actors are driven by the recording until it ends), `list` lists the takes kept.",
        arguments: &[
            "action?: string: start, stop, play or list (default list)",
            "number?: integer: for play, which take (default the last)",
        ],
    },
    Tool {
        command: "pane_update",
        about: "Changes a pane that is open: whatever is given replaces what it was (rows, columns, source, title, text, camera), the rest stays. `append` adds a line to a text pane, for a running note of what you are doing.",
        arguments: &[
            "id: string: the pane's id",
            "title?: string: a new title",
            "text?: string: new words for a text pane (or a note under another)",
            "append?: string: words added at the end of a text pane, on a line of their own",
            "rows?: array: new rows for a watch pane",
            "source?: object: a new source for a plot",
            "columns?: array: new columns for a table",
            "with?: string: a new component for a table's entities",
            "from?: array: a view's new camera position",
            "at?: array: a view's new point looked at",
            "follow?: any: a view's entity to follow, or null to stop following",
            "top_down?: any: metres tall for a map straight down, or false for a perspective view",
            "every?: integer: read every this many frames",
        ],
    },
    Tool {
        command: "pane_close",
        about: "Closes a pane you opened.",
        arguments: &["id: string: the pane's id"],
    },
    Tool {
        command: "panes",
        about: "The panes open beside the game, each with what it shows the person now, and the panes the person closed themselves (so you know they didn't want them).",
        arguments: &[],
    },
];

fn map(fields: Vec<(&str, Value)>) -> Value {
    Value::Map(
        fields
            .into_iter()
            .map(|(key, value)| (key.to_owned(), value))
            .collect(),
    )
}

fn text(text: impl Into<String>) -> Value {
    Value::Text(text.into())
}

/// A tool's arguments as a JSON Schema object.
fn input_schema(tool: &Tool) -> Value {
    let mut properties = Vec::new();
    let mut required = Vec::new();
    for argument in tool.arguments {
        let mut parts = argument.splitn(3, ": ");
        let (name, kind, about) = (
            parts.next().unwrap_or_default(),
            parts.next().unwrap_or("any"),
            parts.next().unwrap_or_default(),
        );
        let (name, optional) = match name.strip_suffix('?') {
            Some(name) => (name, true),
            None => (name, false),
        };
        let mut property = vec![("description", text(about))];
        // "any" is said by giving no type at all.
        if kind != "any" {
            property.insert(0, ("type", text(kind)));
        }
        properties.push((name.to_owned(), map(property)));
        if !optional {
            required.push(text(name));
        }
    }
    map(vec![
        ("type", text("object")),
        ("properties", Value::Map(properties)),
        ("required", Value::List(required)),
    ])
}

/// The tools for a game reached this way: `launch` and `log` only where games can be launched.
fn tool_list(launches: bool) -> Value {
    Value::List(
        TOOLS
            .iter()
            .filter(|tool| launches || !LAUNCHING.contains(&tool.command))
            .map(|tool| {
                map(vec![
                    ("name", text(format!("mira_{}", tool.command))),
                    ("description", text(tool.about)),
                    ("inputSchema", input_schema(tool)),
                ])
            })
            .collect(),
    )
}

/// What a tool call gives back: text, and for a screenshot an image.
fn content(parts: Vec<Value>, failed: bool) -> Value {
    map(vec![
        ("content", Value::List(parts)),
        ("isError", Value::Bool(failed)),
    ])
}

fn words(words: impl Into<String>) -> Value {
    map(vec![("type", text("text")), ("text", text(words))])
}

/// Takes a screenshot as the debug connection does, by asking the game to save its next frame
/// to a file of this server's choosing, then waiting for the whole file and reading it back
/// as a PNG no more than `width` pixels wide.
pub fn screenshot_through_file(game: &mut dyn Game, width: u32) -> Result<Vec<u8>, String> {
    picture_through_file(game, width, |path| map(vec![("cmd", text("screenshot")), ("path", text(path))]))
}

/// Asks the game for a picture saved to a file of this server's choosing (`request` says
/// how, given the file's path), waits for the whole file, and reads it back as a PNG no more
/// than `width` pixels wide.
fn picture_through_file(game: &mut dyn Game, width: u32, request: impl Fn(String) -> Value) -> Result<Vec<u8>, String> {
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{Duration, Instant};
    static SHOTS: AtomicU64 = AtomicU64::new(0);
    let folder = crate::private_temp::private_temp("mira-mcp").map_err(|err| format!("no folder for the screenshot: {err}"))?;
    let path = folder.join(format!(
        "mira-mcp-{}-{}.png",
        std::process::id(),
        SHOTS.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_file(&path);
    game.ask(&request(path.display().to_string()))?;
    // The game saves the frame after the one it is on; wait for the whole file.
    let started = Instant::now();
    let mut last = None;
    while started.elapsed() < Duration::from_secs(10) {
        std::thread::sleep(Duration::from_millis(50));
        let size = std::fs::metadata(&path).ok().map(|meta| meta.len());
        if size.is_some_and(|size| size > 0) && size == last {
            let frame = image::open(&path).map_err(|err| format!("can't read the frame: {err}"));
            let _ = std::fs::remove_file(&path);
            return shrink(frame?, width);
        }
        last = size;
    }
    Err("the game didn't draw a frame in ten seconds (is its window hidden or minimised?)".to_owned())
}

/// As [`screenshot_through_file`], from a viewpoint: the game takes the picture with a camera of
/// its own at `from` looking at `at` (each [x, y, z]), so its own view stays as it is.
pub fn screenshot_from_through_file(game: &mut dyn Game, width: u32, from: &Value, at: &Value) -> Result<Vec<u8>, String> {
    let height = (width * 9 / 16).max(16);
    picture_through_file(game, width, |path| {
        map(vec![
            ("cmd", text("screenshot_from")),
            ("path", text(path)),
            ("from", from.clone()),
            ("at", at.clone()),
            ("width", Value::Int(i64::from(width))),
            ("height", Value::Int(i64::from(height))),
        ])
    })
}

/// A full-size frame is megabytes, most of it more detail than whoever asked can use.
fn shrink(frame: image::DynamicImage, width: u32) -> Result<Vec<u8>, String> {
    let frame = if frame.width() > width {
        let height = (frame.height() as u64 * width as u64 / frame.width() as u64).max(1) as u32;
        frame.resize_exact(width, height, image::imageops::FilterType::Triangle)
    } else {
        frame
    };
    let mut png = std::io::Cursor::new(Vec::new());
    frame
        .to_rgb8()
        .write_to(&mut png, image::ImageFormat::Png)
        .map_err(|err| format!("can't encode the frame: {err}"))?;
    Ok(png.into_inner())
}

/// What happened in the game (an event as the debug connection's `watch` tells it: a failure,
/// a signal changing, a pause) as an MCP notification: a log message, at the level of error
/// for a failure and of information for the rest.
pub fn notification(event: &Value) -> String {
    let level = level_of(event);
    json::to_line(&map(vec![
        ("jsonrpc", text("2.0")),
        ("method", text("notifications/message")),
        ("params", map(vec![("level", text(level)), ("logger", text("mira")), ("data", event.clone())])),
    ]))
}

#[cfg(test)]
mod notification_tests {
    use super::*;

    /// Each event is told at the level it deserves: failures, script problems and errors
    /// logged as errors, warnings logged as warnings, the rest as information.
    #[test]
    fn events_are_told_at_their_levels() {
        let level = |fields: Vec<(&str, &str)>| {
            let event = map(fields.into_iter().map(|(key, value)| (key, text(value))).collect());
            let told = json::parse(&notification(&event)).unwrap();
            match told.get_path("params.level") {
                Some(Value::Text(level)) => level.clone(),
                other => panic!("{other:?}"),
            }
        };
        assert_eq!(level(vec![("event", "failure")]), "error");
        assert_eq!(level(vec![("event", "script_problem")]), "error");
        assert_eq!(level(vec![("event", "log"), ("level", "error")]), "error");
        assert_eq!(level(vec![("event", "log"), ("level", "warn")]), "warning");
        assert_eq!(level(vec![("event", "log_skipped")]), "warning");
        assert_eq!(level(vec![("event", "plugin_reloaded")]), "info");
        assert_eq!(level(vec![("event", "signal")]), "info");
    }
}

/// The level an event is told at.
pub fn level_of(event: &Value) -> &'static str {
    match (event.field("event"), event.field("level")) {
        (Some(Value::Text(kind)), _) if kind == "failure" || kind == "script_problem" => "error",
        (Some(Value::Text(kind)), Some(Value::Text(level))) if kind == "log" && level == "error" => "error",
        (Some(Value::Text(kind)), _) if kind == "log" || kind == "log_skipped" || kind == "script_rename_refused" => "warning",
        _ => "info",
    }
}

/// The log levels MCP knows, least first (those of syslog).
const LEVELS: [&str; 8] = ["debug", "info", "notice", "warning", "error", "critical", "alert", "emergency"];

/// How severe a level is, 0 for `debug` up: None for one MCP doesn't know.
pub fn severity(level: &str) -> Option<u8> {
    LEVELS.iter().position(|known| *known == level).map(|at| at as u8)
}

/// Whether an event is to be told to a client that asked (`logging/setLevel`) for `least`
/// and worse.
pub fn wanted(event: &Value, least: u8) -> bool {
    severity(level_of(event)).is_some_and(|severity| severity >= least)
}

/// Standard base64, for sending an image as text.
pub fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let group = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let bits = u32::from_be_bytes([0, group[0], group[1], group[2]]);
        for place in 0..4 {
            if place <= chunk.len() {
                out.push(ALPHABET[(bits >> (18 - 6 * place)) as usize & 63] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// The tools that are about a game this server started.
const LAUNCHING: &[&str] = &["launch", "log"];

/// The tools that write or read files the game names, run programs, load code or end the game:
/// an agent working for a person should have their yes before each use of one.
pub const ASKS_FIRST: &[&str] = &[
    "launch",
    "quit",
    "save_scene",
    "load_scene",
    "save_prefab",
    "signals_save",
    "signals_load",
    "reload_plugins",
    "script_write",
    "script_rename",
    "approve",
];

/// The names of the tools (`mira_status` and so on) an agent may use without asking, for a
/// server that can (`launches`) or can't start games.
pub fn tools_used_unasked(launches: bool) -> Vec<String> {
    TOOLS
        .iter()
        .filter(|tool| launches || !LAUNCHING.contains(&tool.command))
        .filter(|tool| !ASKS_FIRST.contains(&tool.command))
        .map(|tool| format!("mira_{}", tool.command))
        .collect()
}

/// The names of every tool (`mira_status` and so on) a server that can (`launches`) or can't
/// start games offers.
pub fn tool_names(launches: bool) -> Vec<String> {
    TOOLS
        .iter()
        .filter(|tool| launches || !LAUNCHING.contains(&tool.command))
        .map(|tool| format!("mira_{}", tool.command))
        .collect()
}

/// How the server reaches the game and the files it writes.
pub trait Game {
    /// Sends one debug command (an object with `cmd` and its arguments) and returns what the
    /// game answered under `ok`, or why it refused.
    fn ask(&mut self, request: &Value) -> Result<Value, String>;

    /// Asks the game to save its next frame, waits for the file, and returns it as a PNG no
    /// more than `width` pixels wide.
    fn screenshot(&mut self, width: u32) -> Result<Vec<u8>, String>;

    /// Starts a game with this command line, in this folder if one is given, and waits for
    /// it to answer. Returns something to tell whoever asked (where it is listening).
    fn launch(
        &mut self,
        _command: &str,
        _folder: Option<&str>,
        _hidden: bool,
    ) -> Result<String, String> {
        Err("this server can't launch games".to_owned())
    }

    /// Whether this can start games, and so has `mira_launch` and `mira_log` to offer.
    fn launches(&self) -> bool {
        false
    }
    /// The last `lines` lines the launched game printed.
    fn log(&mut self, _lines: usize) -> Result<String, String> {
        Err("no game was launched from here, so there is no log".to_owned())
    }

    /// Called after the game has been asked to quit: waits for a launched game to go.
    fn stopped(&mut self) {}

    /// The client asked to be told only of what is at least this severe (see [`severity`]).
    fn set_log_level(&mut self, _least: u8) {}
}

fn call(game: &mut dyn Game, name: &str, arguments: Option<&Value>) -> Value {
    let Some(tool) = name
        .strip_prefix("mira_")
        .and_then(|command| TOOLS.iter().find(|tool| tool.command == command))
        .filter(|tool| game.launches() || !LAUNCHING.contains(&tool.command))
    else {
        return content(vec![words(format!("there is no tool `{name}`"))], true);
    };
    if tool.command == "screenshot" {
        let width = arguments
            .and_then(|arguments| arguments.field("width"))
            .and_then(Value::as_f64)
            .map_or(1024, |width| width.clamp(16.0, 8192.0) as u32);
        // From a viewpoint of the agent's choosing, or as the game shows it.
        let viewpoint = (
            arguments.and_then(|arguments| arguments.field("from")),
            arguments.and_then(|arguments| arguments.field("at")),
        );
        let taken = match viewpoint {
            (Some(from), Some(at)) => screenshot_from_through_file(game, width, from, at),
            (None, None) => game.screenshot(width),
            _ => Err("a viewpoint is `from` and `at`, both".to_owned()),
        };
        return match taken {
            Ok(png) => content(
                vec![map(vec![
                    ("type", text("image")),
                    ("data", text(base64(&png))),
                    ("mimeType", text("image/png")),
                ])],
                false,
            ),
            Err(why) => content(vec![words(why)], true),
        };
    }
    let argument = |name: &str| match arguments.and_then(|arguments| arguments.field(name)) {
        Some(Value::Text(value)) => Some(value.as_str()),
        _ => None,
    };
    if tool.command == "launch" {
        let Some(command) = argument("command") else {
            return content(vec![words("this tool needs `command`")], true);
        };
        let hidden = !matches!(
            arguments.and_then(|arguments| arguments.field("hidden")),
            Some(Value::Bool(false))
        );
        return match game.launch(command, argument("folder"), hidden) {
            Ok(said) => content(vec![words(said)], false),
            Err(why) => content(vec![words(why)], true),
        };
    }
    if tool.command == "approve" {
        let Some(wanted) = argument("tool_name") else {
            return content(vec![words("this tool needs `tool_name`")], true);
        };
        let input = arguments
            .and_then(|arguments| arguments.field("input"))
            .cloned()
            .unwrap_or(Value::Map(Vec::new()));
        let answer = approve(game, wanted, &input, std::time::Duration::from_secs(600));
        return content(vec![words(json::to_line(&answer))], false);
    }
    if tool.command == "log" {
        let lines = arguments
            .and_then(|arguments| arguments.field("lines"))
            .and_then(Value::as_f64)
            .map_or(40, |lines| lines.clamp(1.0, 2000.0) as usize);
        return match game.log(lines) {
            Ok(log) => content(vec![words(log)], false),
            Err(why) => content(vec![words(why)], true),
        };
    }
    let mut request = vec![("cmd".to_owned(), text(tool.command))];
    if let Some(Value::Map(arguments)) = arguments {
        request.extend(arguments.iter().filter(|(key, _)| key != "cmd").cloned());
    }
    let waits = matches!(tool.command, "step" | "run_until");
    let asked = game.ask(&Value::Map(request)).and_then(|answer| {
        if waits {
            wait_for_steps(game)
        } else {
            Ok(answer)
        }
    });
    if tool.command == "quit" && asked.is_ok() {
        game.stopped();
    }
    match asked {
        Ok(answer) => {
            let mut parts = Vec::new();
            // A graph is easier to take in drawn than listed.
            if tool.command == "signals" {
                parts.push(words(crate::remote::signals_text(&answer)));
            }
            parts.push(words(json::to_string(&answer)));
            content(parts, false)
        }
        Err(why) => content(vec![words(why)], true),
    }
}

/// Waits until the game has run the frames it was asked to step, and returns its status.
/// Gives up after a while and returns the status as it is, with `stepping` still above zero.
/// Puts a request to the person at the app and waits, for no longer than `patience`, for
/// their yes or no. The answer is in the shape an agent's permission prompt expects:
/// `{"behavior": "allow", "updatedInput": …}` or `{"behavior": "deny", "message": …}`.
/// Anything that goes wrong is a no.
fn approve(
    game: &mut dyn Game,
    wanted: &str,
    input: &Value,
    patience: std::time::Duration,
) -> Value {
    let deny = |why: String| map(vec![("behavior", text("deny")), ("message", text(why))]);
    let asked = game.ask(&map(vec![
        ("cmd", text("approval_ask")),
        ("what", text(wanted)),
        ("detail", text(json::to_string(input))),
    ]));
    let id = match asked.as_ref().map(|asked| asked.field("id").cloned()) {
        Ok(Some(id)) => id,
        Ok(None) => return deny("the game did not take the question".to_owned()),
        Err(why) => return deny(format!("the question could not be put: {why}")),
    };
    let after = map(vec![("cmd", text("approval_answer")), ("id", id)]);
    let started = std::time::Instant::now();
    loop {
        match game.ask(&after) {
            Ok(answer) if answer.field("answered") == Some(&Value::Bool(true)) => {
                return if answer.field("allowed") == Some(&Value::Bool(true)) {
                    map(vec![
                        ("behavior", text("allow")),
                        ("updatedInput", input.clone()),
                    ])
                } else {
                    deny("refused by the person at the mira app".to_owned())
                };
            }
            Ok(_) if started.elapsed() < patience => {
                std::thread::sleep(std::time::Duration::from_millis(150));
            }
            Ok(_) => return deny("nobody at the mira app answered in time".to_owned()),
            Err(why) => return deny(format!("the answer could not be had: {why}")),
        }
    }
}

fn wait_for_steps(game: &mut dyn Game) -> Result<Value, String> {
    let status = map(vec![("cmd", text("status"))]);
    let started = std::time::Instant::now();
    loop {
        let answer = game.ask(&status)?;
        let left = answer
            .field("stepping")
            .and_then(Value::as_f64)
            .unwrap_or(0.0);
        if left <= 0.0 || started.elapsed() > std::time::Duration::from_secs(60) {
            return Ok(answer);
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

/// Answers one JSON-RPC message from an MCP client. Returns the line to send back, or `None`
/// for a notification, which is not answered.
pub fn handle_message(line: &str, game: &mut dyn Game) -> Option<String> {
    let error = |id: Value, code: i64, message: String| {
        json::to_line(&map(vec![
            ("jsonrpc", text("2.0")),
            ("id", id),
            (
                "error",
                map(vec![("code", Value::Int(code)), ("message", text(message))]),
            ),
        ]))
    };
    let message = match json::parse(line) {
        Ok(message) => message,
        Err(err) => return Some(error(Value::Null, -32700, format!("not JSON: {err}"))),
    };
    let method = match message.field("method") {
        Some(Value::Text(method)) => method.as_str(),
        _ => {
            return Some(error(
                Value::Null,
                -32600,
                "a message needs a `method`".to_owned(),
            ))
        }
    };
    // No id: a notification. Nothing is sent back, whatever it was.
    let id = message.field("id")?.clone();
    let params = message.field("params");
    let result = match method {
        "initialize" => map(vec![
            (
                "protocolVersion",
                // The client's own revision if this speaks it; otherwise the newest, and the
                // client decides whether it can go on.
                text(match params.and_then(|params| params.field("protocolVersion")) {
                    Some(Value::Text(asked)) if speaks(asked) => asked.as_str(),
                    _ => PROTOCOLS[0],
                }),
            ),
            // Logging: what happens in the game (a failure, a signal changing, a pause) is
            // sent as log messages on the stream a client opens with a GET.
            ("capabilities", map(vec![("tools", Value::Map(Vec::new())), ("logging", Value::Map(Vec::new()))])),
            (
                "serverInfo",
                map(vec![("name", text("mira")), ("version", text(env!("CARGO_PKG_VERSION")))]),
            ),
            (
                "instructions",
                text("Tools to inspect and change a running mira game. Start with mira_status; mira_screenshot shows the scene; mira_types and mira_schema say what can be read and written; mira_signals shows the game's rules."),
            ),
        ]),
        "ping" => Value::Map(Vec::new()),
        // What is told from then on is of that level and worse.
        "logging/setLevel" => match params.and_then(|params| params.field("level")) {
            Some(Value::Text(level)) => match severity(level) {
                Some(least) => {
                    game.set_log_level(least);
                    Value::Map(Vec::new())
                }
                None => return Some(error(id, -32602, format!("there is no log level `{level}`; there are {}", LEVELS.join(", ")))),
            },
            _ => return Some(error(id, -32602, "logging/setLevel needs a `level`".to_owned())),
        },
        "tools/list" => map(vec![("tools", tool_list(game.launches()))]),
        "tools/call" => {
            let name = match params.and_then(|params| params.field("name")) {
                Some(Value::Text(name)) => name.as_str(),
                _ => return Some(error(id, -32602, "tools/call needs a tool `name`".to_owned())),
            };
            call(game, name, params.and_then(|params| params.field("arguments")))
        }
        other => return Some(error(id, -32601, format!("there is no method `{other}`"))),
    };
    Some(json::to_line(&map(vec![
        ("jsonrpc", text("2.0")),
        ("id", id),
        ("result", result),
    ])))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        app::App,
        remote::respond,
        signal::{Op, Signals},
        time::TimePlugin,
        transform::{Transform, TransformPlugin},
    };

    /// A game in this process, asked through the same function the socket uses.
    struct Local(App);

    impl Game for Local {
        fn ask(&mut self, request: &Value) -> Result<Value, String> {
            let answer = json::parse(&respond(&mut self.0, &json::to_line(request))).unwrap();
            // The game's loop comes round between requests.
            self.0.update();
            match (answer.field("ok"), answer.field("error")) {
                (Some(value), _) => Ok(value.clone()),
                (None, Some(Value::Text(why))) => Err(why.clone()),
                _ => Err("no answer".to_owned()),
            }
        }

        fn screenshot(&mut self, width: u32) -> Result<Vec<u8>, String> {
            // No renderer here; stand in for the file the game would have written.
            self.ask(&map(vec![("cmd", text("status"))]))?;
            Ok(format!("\u{89}PNG fake {width}").into_bytes())
        }
    }

    fn game() -> Local {
        let mut app = App::new();
        app.add_plugins(TimePlugin).add_plugins(TransformPlugin);
        let signals = app.world.resource_mut::<Signals>();
        signals.set("door.open", true);
        signals.define("door.shut", Op::Not, ["door.open"]);
        app.world.spawn(Transform::from_xyz(1.0, 2.0, 3.0));
        app.update();
        Local(app)
    }

    /// Sends a request and returns its `result`.
    fn rpc(game: &mut Local, method: &str, params: &str) -> Value {
        let line =
            format!(r#"{{"jsonrpc": "2.0", "id": 7, "method": "{method}", "params": {params}}}"#);
        let answer = json::parse(&handle_message(&line, game).expect("an answer")).unwrap();
        assert_eq!(answer.field("id"), Some(&Value::Int(7)));
        answer
            .field("result")
            .unwrap_or_else(|| panic!("{method} failed: {answer:?}"))
            .clone()
    }

    /// Calls a tool and returns its text parts and whether it failed.
    fn tool(game: &mut Local, name: &str, arguments: &str) -> (Vec<String>, bool) {
        let result = rpc(
            game,
            "tools/call",
            &format!(r#"{{"name": "{name}", "arguments": {arguments}}}"#),
        );
        let Some(Value::List(parts)) = result.field("content") else {
            panic!("content: {result:?}");
        };
        let texts = parts
            .iter()
            .filter_map(|part| match part.field("text") {
                Some(Value::Text(text)) => Some(text.clone()),
                _ => None,
            })
            .collect();
        (texts, result.field("isError") == Some(&Value::Bool(true)))
    }

    #[test]
    fn a_client_is_greeted_and_told_the_tools() {
        let mut game = game();
        let hello = rpc(
            &mut game,
            "initialize",
            r#"{"protocolVersion": "2024-11-05", "capabilities": {}}"#,
        );
        assert_eq!(hello.field("protocolVersion"), Some(&text("2024-11-05")));
        let newer = rpc(&mut game, "initialize", r#"{"protocolVersion": "2025-06-18"}"#);
        assert_eq!(newer.field("protocolVersion"), Some(&text("2025-06-18")));
        let unknown = rpc(&mut game, "initialize", r#"{"protocolVersion": "1999-01-01"}"#);
        assert_eq!(unknown.field("protocolVersion"), Some(&text(PROTOCOLS[0])));
        assert!(hello.get_path("capabilities.tools").is_some());
        assert_eq!(hello.get_path("serverInfo.name"), Some(&text("mira")));
        // A notification gets no answer; nor does one this doesn't know.
        assert!(handle_message(
            r#"{"jsonrpc": "2.0", "method": "notifications/initialized"}"#,
            &mut game
        )
        .is_none());
        assert!(handle_message(
            r#"{"jsonrpc": "2.0", "method": "notifications/whatever"}"#,
            &mut game
        )
        .is_none());
        assert_eq!(rpc(&mut game, "ping", "{}"), Value::Map(Vec::new()));

        let Some(Value::List(tools)) = rpc(&mut game, "tools/list", "{}").field("tools").cloned()
        else {
            panic!("a list of tools");
        };
        // This game can't be launched from here, so the tools for that are not offered.
        assert_eq!(tools.len(), TOOLS.len() - LAUNCHING.len());
        assert!(!tools.iter().any(|tool| tool.field("name") == Some(&text("mira_launch"))));
        let set = tools
            .iter()
            .find(|tool| tool.field("name") == Some(&text("mira_set")))
            .unwrap();
        assert_eq!(set.get_path("inputSchema.type"), Some(&text("object")));
        assert_eq!(
            set.get_path("inputSchema.properties.entity.type"),
            Some(&text("integer"))
        );
        assert!(
            set.get_path("inputSchema.properties.value.type").is_none(),
            "any value"
        );
        assert_eq!(
            set.get_path("inputSchema.required"),
            Some(&Value::List(vec![
                text("entity"),
                text("component"),
                text("value")
            ]))
        );
        // Every tool is a command the game knows: none is refused as unknown.
        for tool in TOOLS {
            let (texts, _) = self::tool(&mut game, &format!("mira_{}", tool.command), "{}");
            assert!(
                !texts.concat().contains("there is no command"),
                "{}",
                tool.command
            );
        }
    }

    #[test]
    fn tools_read_and_change_the_game() {
        let mut game = game();
        let (status, failed) = tool(&mut game, "mira_status", "{}");
        assert!(
            !failed && status[0].contains("\"entities\": 1"),
            "{status:?}"
        );

        let (listed, _) = tool(&mut game, "mira_entities", r#"{"with": "mira.Transform"}"#);
        let listed = json::parse(&listed[0]).unwrap();
        let Some(Value::Int(entity)) = listed.get_path("entities.0.entity").cloned() else {
            panic!("an entity: {listed:?}");
        };
        let arguments = format!(
            r#"{{"entity": {entity}, "component": "mira.Transform", "path": "translation.0", "value": 8.5, "cmd": "despawn"}}"#
        );
        let (_, failed) = tool(&mut game, "mira_set", &arguments);
        assert!(
            !failed,
            "and an argument called `cmd` can't turn one tool into another"
        );
        let moved = game
            .0
            .world
            .query::<&Transform>()
            .iter()
            .next()
            .unwrap()
            .translation
            .x;
        assert_eq!(moved, 8.5);

        // Signals come drawn as well as listed, and can be changed.
        let (signals, _) = tool(&mut game, "mira_signals", "{}");
        assert!(signals[0].contains("● door.open = true"), "{}", signals[0]);
        assert!(signals[1].contains("\"name\": \"door.shut\""));
        tool(
            &mut game,
            "mira_signal_set",
            r#"{"name": "door.open", "value": false}"#,
        );
        game.0.update();
        assert!(game.0.world.resource::<Signals>().is_true("door.shut"));

        // Refusals are results marked as errors, not protocol errors, so the agent reads why.
        let (why, failed) = tool(&mut game, "mira_get", r#"{"entity": 999}"#);
        assert!(failed && why[0].contains("there is no entity 999"));
        let (why, failed) = tool(&mut game, "mira_explode", "{}");
        assert!(failed && why[0].contains("no tool"));

        // The scene, as an image.
        let shot = rpc(
            &mut game,
            "tools/call",
            r#"{"name": "mira_screenshot", "arguments": {"width": 640}}"#,
        );
        assert_eq!(shot.get_path("content.0.type"), Some(&text("image")));
        assert_eq!(
            shot.get_path("content.0.mimeType"),
            Some(&text("image/png"))
        );
        assert_eq!(
            shot.get_path("content.0.data"),
            Some(&text(base64("\u{89}PNG fake 640".as_bytes())))
        );
    }

    #[test]
    fn an_agent_asks_the_person_at_the_app_and_takes_their_answer() {
        use crate::remote::Approvals;
        let mut game = Local(App::new());
        let input = json::parse(r#"{"file_path": "src/main.rs"}"#).unwrap();
        // Nobody answers: it is a no, and says why.
        let unanswered = approve(&mut game, "Edit", &input, std::time::Duration::ZERO);
        assert_eq!(unanswered.field("behavior"), Some(&text("deny")));
        // Answered beforehand for the test's sake: the question just asked is the newest.
        let answer_next = |game: &mut Local, allowed: bool| {
            let approvals = game.0.world.resource_mut::<Approvals>();
            let id = approvals.ask("Bash", "ls");
            approvals.answer(id, allowed);
            id
        };
        let id = answer_next(&mut game, true);
        let after = map(vec![
            ("cmd", text("approval_answer")),
            ("id", Value::Int(id as i64)),
        ]);
        assert_eq!(
            game.ask(&after).unwrap().field("allowed"),
            Some(&Value::Bool(true))
        );
        // Through the tool: the question waits in the game, where the app finds it.
        let (said, failed) = tool(&mut game, "mira_approve", "{}");
        assert!(failed && said[0].contains("tool_name"));
        let waiting = game.0.world.resource::<Approvals>().waiting().count();
        assert_eq!(waiting, 1, "the unanswered one from before is still there");
    }

    #[test]
    fn an_agent_can_type_into_an_interface() {
        use crate::{
            input::{ButtonInput, InputPlugin, KeyCode},
            window::WindowEvents,
        };
        use winit::event::{Ime, MouseScrollDelta, WindowEvent};

        let mut app = App::new();
        app.add_plugins(TimePlugin)
            .add_plugins(InputPlugin)
            .init_resource::<WindowEvents>();
        let mut game = Local(app);

        // Typing reaches an interface even while the game is held still, as finished text
        // among the window's events, and is no key press as far as the game can tell.
        tool(&mut game, "mira_pause", "{}");
        let (_, failed) = tool(&mut game, "mira_input", r#"{"text": "45\n"}"#);
        assert!(!failed);
        tool(&mut game, "mira_input", r#"{"mouse_scroll": [0, -3]}"#);
        game.0.update();
        let heard = &game.0.world.resource::<WindowEvents>().0;
        assert!(
            matches!(
                &heard[..],
                [
                    WindowEvent::Ime(Ime::Commit(text)),
                    WindowEvent::MouseWheel {
                        delta: MouseScrollDelta::LineDelta(_, lines),
                        ..
                    }
                ] if text == "45\n" && *lines == -3.0
            ),
            "{heard:?}"
        );
        assert_eq!(
            game.0
                .world
                .resource::<ButtonInput<KeyCode>>()
                .get_pressed()
                .count(),
            0
        );

        // Nothing to play is still a refusal that says what can be played.
        let (why, failed) = tool(&mut game, "mira_input", "{}");
        assert!(failed && why[0].contains("or a `pad_axis`"), "{why:?}");
    }

    #[test]
    fn an_agent_can_play_the_game_to_a_moment() {
        use crate::{
            app::Stage,
            ecs::{Query, Res, ResMut},
            input::{ButtonInput, InputPlugin, KeyCode},
        };

        #[derive(Default)]
        struct Jumps(u32);

        let mut app = App::new();
        app.add_plugins(TimePlugin)
            .add_plugins(TransformPlugin)
            .add_plugins(InputPlugin)
            .init_resource::<Jumps>();
        let walker = app.world.spawn(Transform::IDENTITY);
        app.add_systems(
            Stage::Update,
            |keys: Res<ButtonInput<KeyCode>>,
             mut jumps: ResMut<Jumps>,
             mut walkers: Query<&mut Transform>| {
                for mut at in &mut walkers {
                    if keys.pressed(KeyCode::KeyD) {
                        at.translation.x += 1.0;
                    }
                }
                if keys.just_pressed(KeyCode::Space) {
                    jumps.0 += 1;
                }
            },
        );
        app.add_signal("arrived", |walkers: Query<&Transform>| {
            walkers.iter().any(|at| at.translation.x >= 5.0)
        });
        let mut game = Local(app);
        let x = |game: &Local| game.0.world.get::<Transform>(walker).unwrap().translation.x;

        // Hold a key down and run until the walker has arrived. Played into a paused game,
        // the key is down from the first frame stepped.
        tool(&mut game, "mira_pause", "{}");
        let (_, failed) = tool(
            &mut game,
            "mira_input",
            r#"{"key": "KeyD", "action": "press"}"#,
        );
        assert!(!failed);
        assert_eq!(x(&game), 0.0, "nothing moves while paused");
        let (status, failed) = tool(&mut game, "mira_run_until", r#"{"signal": "arrived"}"#);
        assert!(!failed, "{status:?}");
        let status = json::parse(&status[0]).unwrap();
        assert_eq!(status.field("reached"), Some(&Value::Bool(true)));
        assert_eq!(status.field("stepping"), Some(&Value::Int(0)));
        assert_eq!(status.field("paused"), Some(&Value::Bool(true)));
        // The signal is as of the frame before, so the walker is a step past the line.
        assert_eq!(x(&game), 6.0);

        // Let go, tap another key for two frames, and step: it is "just pressed" once.
        tool(
            &mut game,
            "mira_input",
            r#"{"key": "keyd", "action": "release"}"#,
        );
        tool(&mut game, "mira_input", r#"{"key": "Space", "frames": 2}"#);
        let (status, _) = tool(&mut game, "mira_step", r#"{"frames": 4}"#);
        assert_eq!(
            json::parse(&status[0]).unwrap().field("stepping"),
            Some(&Value::Int(0))
        );
        assert_eq!(x(&game), 6.0);
        assert_eq!(game.0.world.resource::<Jumps>().0, 1);
        assert!(!game
            .0
            .world
            .resource::<ButtonInput<KeyCode>>()
            .pressed(KeyCode::Space));

        // A signal that never comes true: the frames run out, and it says so.
        game.0.world.resource_mut::<Signals>().set("never", false);
        let (status, _) = tool(
            &mut game,
            "mira_run_until",
            r#"{"signal": "never", "max_frames": 3}"#,
        );
        assert_eq!(
            json::parse(&status[0]).unwrap().field("reached"),
            Some(&Value::Bool(false))
        );
        // Mouse, and what is refused.
        let (_, failed) = tool(
            &mut game,
            "mira_input",
            r#"{"mouse_button": "left", "mouse_motion": [3, -2]}"#,
        );
        assert!(!failed);
        for (arguments, why) in [
            (r#"{"key": "Hyper"}"#, "no key"),
            (r#"{}"#, "give a"),
            (r#"{"key": "KeyD", "action": "mash"}"#, "no action"),
            (r#"{"mouse_motion": [1]}"#, "two numbers"),
        ] {
            let (said, failed) = tool(&mut game, "mira_input", arguments);
            assert!(failed && said[0].contains(why), "{arguments}: {said:?}");
        }
        let (said, failed) = tool(&mut game, "mira_run_until", r#"{"signal": "nothing"}"#);
        assert!(failed && said[0].contains("no signal"));
    }

    #[test]
    fn bad_messages_are_answered_as_errors() {
        let mut game = game();
        let code = |line: &str, game: &mut Local| {
            let answer = json::parse(&handle_message(line, game).unwrap()).unwrap();
            answer.get_path("error.code").cloned()
        };
        assert_eq!(code("not json", &mut game), Some(Value::Int(-32700)));
        assert_eq!(code(r#"{"id": 1}"#, &mut game), Some(Value::Int(-32600)));
        assert_eq!(
            code(r#"{"id": 1, "method": "resources/list"}"#, &mut game),
            Some(Value::Int(-32601))
        );
        assert_eq!(
            code(
                r#"{"id": 1, "method": "tools/call", "params": {}}"#,
                &mut game
            ),
            Some(Value::Int(-32602))
        );
    }

    #[test]
    fn base64_matches_the_standard() {
        for (plain, encoded) in [
            ("", ""),
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foo", "Zm9v"),
            ("foob", "Zm9vYg=="),
            ("fooba", "Zm9vYmE="),
            ("foobar", "Zm9vYmFy"),
        ] {
            assert_eq!(base64(plain.as_bytes()), encoded);
        }
        assert_eq!(base64(&[0xfb, 0xff, 0xfe]), "+//+");
    }
}
