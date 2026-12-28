# Native plugins and hot reload

A mira plugin is a shared library that adds components and systems to a running app. It can
be written in any language that can build a shared library exporting C functions, because the
whole contract is one C header: [`include/mira.h`](../include/mira.h).

The engine watches each plugin's file. Rebuild a plugin while the app is running and the new
code takes over within a fraction of a second, with the world exactly as it was.

## Try it

```
plugins/swirl/build.sh && cargo build -p wave && plugins/pulse/build.sh
cargo run --example plugins
```

A grid of cubes appears. The host program only draws them. Three plugins in three languages
move them: `plugins/swirl` (Idyll) turns the grid, `plugins/wave` (Rust) moves the cubes up
and down, and `plugins/pulse` (C) changes their size. Now edit a constant at the top of any of
them and rebuild just that plugin in another terminal:

```
plugins/swirl/build.sh       # after editing plugins/swirl/Swirl.idl  (needs Idyll)
cargo build -p wave          # after editing plugins/wave/src/lib.rs
plugins/pulse/build.sh       # after editing plugins/pulse/pulse.c
```

A plugin that isn't built is skipped, so the example runs with whichever toolchains you have.

A plugin can also be the whole game. `plugins/chase` is one, in Idyll: steer a cube with
WASD or the arrow keys, collect the spheres and shove the crates about. It sets up its own
camera, lighting and physics; the host program only opens a window. A second plugin,
`plugins/scoreboard` in Rust, shows the score: it knows nothing about the game except the name
of the event the game sends.

```
plugins/chase/build.sh && cargo build -p scoreboard
cargo run --example host -- chase scoreboard
```

## Another language

[BINDINGS.md](BINDINGS.md) is the way in for a language mira does not speak yet: the
smallest plugin to write first, a header cut down to it, and `mira-plugin-check`, which
loads a library and says whether it did what it should.

## What a plugin is

Three exported functions:

| Function | When it is called |
|---|---|
| `mira_plugin_abi_version()` | First. Must return `MIRA_ABI_VERSION`, or the plugin is refused. |
| `mira_plugin_load(api, app)` | On first load and after every reload. Register everything here. Return 0 for success. |
| `mira_plugin_unload()` | Optional. Before the library is closed. |
| `mira_plugin_flags()` | Optional. `MIRA_PLUGIN_KEEP_LOADED` asks the engine never to unmap the library, for languages whose runtime can't be unloaded (Go, say). |

`api` is a table of the engine's functions. In `mira_plugin_load` a plugin can:

- **Define a component** with `component_register`: a name, a size and an alignment. Values
  are plain bytes.
- **Find a component** someone else defined with `component_lookup`, such as the engine's
  `mira.Transform`. It reports the size and alignment so the plugin can check its own
  definition matches. The engine also gives `mira.NotShadowCaster`, a marker of no bytes
  (insert it with any value) that keeps a mesh out of the sun's shadows: words and panels
  hung in front of the camera, say. It is there only when the app draws.
- **Get persistent state** with `state`: a zeroed block of memory that survives reloads.
- **Add a system** with `system_add`: a function, the stage it runs in, and its *terms*.

A system's terms say which entities it visits and what it does with each component:
`MIRA_READ` and `MIRA_WRITE` give a pointer to the value, `MIRA_WITH` and `MIRA_WITHOUT` only
filter. `MIRA_MAYBE_READ` and `MIRA_MAYBE_WRITE` keep no entity out and give a pointer to the
value, or `NULL` on an entity without it (as `Option<&T>` in a Rust query). `MIRA_CHANGED` lets
through only entities whose value was added or changed since the system last ran, and
`MIRA_ADDED` only those whose value was added (as `Changed<T>` and `Added<T>`): a system's
first run finds everything new, and a value is changed when anything reaches it to write
(`MIRA_WRITE`, `MIRA_MAYBE_WRITE`, or Rust's `&mut`). Inside the system, `query_next` steps
through the matching entities. `spawn`,
`despawn`, `insert` and `remove` queue changes that apply when the system returns.

A plugin can also be told the moment one of a component arrives on an entity, or is about to
leave one (removed, or the entity despawned), whoever did it: `hook_add(app, component,
MIRA_HOOK_ADDED or MIRA_HOOK_REMOVED, run, user)` during load. A hook is called as a system
with no query is: it may queue work, which is applied when it returns, set signals, read and
set components by name, and fail. A plugin built again gives its hooks again, and the old
version's are never called once it is gone. A component that arrives while the engine is
spawning a scene or a prefab, or setting a component by name, is heard once that is done (at
the latest when the next frame begins), so the hook can read it by name; and hooks that call
hooks (one adding what it hears of) go no deeper than 64.

In the bindings, a hook is a function given the system and the entity:

```rust
app.on_add(tag, |system, entity| { /* ... */ })?;     // Rust: fn(&mut System, Entity)
app.on_remove(tag, |system, entity| { /* ... */ })?;
```

```text
M.onAdd p tag "arrived"           -- Idyll: an exported function's name, the function
M.onRemove p tag "leaving"        -- (s : Int) -> (entity : Int) -> (user : Int) -> () ! Process
```

In Idyll, `M.system s user` inside the hook gives what the calls take, as in a system.
`M.onAdd` answers 0, or -1 for a function the plugin doesn't export (or a component that
doesn't exist). A hook that panics (Rust), or an Idyll hook that fails, is told of as a
failing system is, and the work it queued is undone.

A system can have more queries (`system_add_query`), for rules that relate two kinds of
entity: the player and the things it can collect, say. Two queries of one system may reach the
same component only if neither writes it, or if `WITH`/`WITHOUT` terms guarantee they never
match the same entity. The engine checks this when the plugin loads and refuses the query
otherwise.

Inside a system a plugin can also:

- **Read input:** `key_down`, `key_pressed`, `key_released`, `mouse_down`, `mouse_pressed`,
  `mouse_motion`. Keys are named by position, so WASD is the same four keys on any layout.
- **Create meshes:** `mesh_shape` for a cube, sphere or plane, and `mesh_create` from
  vertices and triangles. Make each mesh once, in a `STARTUP` system, and keep the handle in
  a `state` block.
- **Make an entity visible:** `set_mesh` and `set_material`, together with a
  `mira.Transform`.
- **Read time:** `delta_seconds` and `elapsed_seconds`.
- **Set up the scene:** `set_camera` and `set_light` on an entity with a transform,
  `set_ambient`, and `set_window_title`.
- **Use physics:** `set_collider` makes an entity solid and `set_body` makes it move;
  `apply_impulse`, `set_velocity`, `velocity` and `raycast` do what they say. These do nothing
  in an app that doesn't have the engine's physics turned on.

## Describing components

A component a plugin registers is just bytes to the engine, until the plugin says what is in
them with `component_describe`: a list of fields, each a name, a type, a count (more than one
for a vector or an array) and an offset. From then on the engine treats it like one of its own
components:

- a [scene](SCENES.md) saves it and loads it back, by field name;
- an inspector can show and edit it;
- a field holding an entity keeps pointing at the right entity when a scene is loaded.

```c
MiraField fields[] = {
    {MIRA_STR("weight"), MIRA_FIELD_F32, 1, offsetof(Item, weight)},
    {MIRA_STR("owner"), MIRA_FIELD_ENTITY, 1, offsetof(Item, owner)},
    {MIRA_STR("tint"), MIRA_FIELD_F32, 3, offsetof(Item, tint)},
};
api->component_describe(app, item, fields, 3);
```

Bytes that no field covers are not saved, and load as zero. Describing is optional: an
undescribed component works as before and is simply invisible to scenes and tools.

## Files

- `image_load` loads a PNG or JPEG by [name](ASSETS.md), and `set_textures` puts images on an
  entity's material.
- `spawn_model` spawns a glTF model: one entity where you asked, with a child for each part.
- `spawn_prefab` spawns an instance of a [prefab](SCENES.md#prefabs): one entity where you
  asked, with the prefab's entities below it from the next frame on. Save the prefab's file
  again and the instance is rebuilt.

Names are relative to the app's asset folder. The same name always gives the same asset.

## Made from code

A game whose pictures and sounds are worked out rather than drawn and recorded (pixel art
from code, a tune from notes) makes them itself:

- `image_create` makes an image from RGBA pixels, `MIRA_IMAGE_PIXELATED` for pixel art kept
  crisp however far it is enlarged; `set_alpha_cutoff` then draws an entity only where its
  picture is solid, as a sprite cut out of its background.
- `sound_create` makes a sound from samples, one channel or two, at any rate.

Each is kept under a name the plugin gives it, as files are: asking again for a name gives
the same image or sound, so a reloaded plugin has what it had. An image's pixels are made
anew each time it is asked for; a sound is made the first time only.

## Settings

`setting` sets the engine's settings by name as the plugin loads, before the game runs:
how it looks (`view_mode` with `MIRA_VIEW_UNLIT` for a flat game, `ray_tracing`,
`multisampling`, and the post-processing: `taa`, `bloom`, `vignette`, `grain`, `sharpen`,
`exposure`, `contrast`, `saturation`, `render_scale`) and how it is played
(`mouse_as_finger`, so that a game made for a phone can be tried with a mouse;
`swipe_distance`). A name it does not know is refused, and the plugin is told.

## Input actions

A game is better played by what each input is for than by which key it is: see
`src/actions.rs`. `action_bind` binds an action, as the plugin loads, to anything by its
name: a key (`KeyW`, `Space`, `ArrowUp`), a mouse button (`MouseLeft`), a finger (`SwipeUp`,
`SwipeDown`, `SwipeLeft`, `SwipeRight`, `Tap`) or a controller's button (`PadSouth`).
`action_bind_axis` binds an axis to a pair. In a system, `action_state` says whether an
action is held, was pressed this frame or was let go, and `action_value` where an axis is.
So one game is played with keys at a desk and with swipes on a phone, and does not know which.

`pointer_on_ground` says where the pointer, the mouse over the window or else the first
finger down, points on a level plane, as the camera sees it: what a game aimed or steered by
pointing at the floor asks. It is worked out at the start of each frame, through the first
active camera drawing to the window.

## Any registered component, as data

Every component the engine registers (and every one a plugin describes) can be set and read
by its name as JSON, the way a scene file writes it: `component_set_value(system, entity,
"mira.AnimationGraph", json)` and `component_get_value(...)` in C, `set_value`/`value` in
Rust, `setComponentValue`/`componentValue` in Idyll. So a script reaches what
has no function of its own: an [animation graph](ANIMATION.md), a light's settings, a
clip `Playing`. An asset is named in it as in a scene, `{"$asset": "image", "name":
"brick.png"}`, and loaded when the value is set. `mira_types` and `mira_schema` over
[MCP](MCP.md) say what there is and its shape.

## The game's own files

`file_write` and `file_read` keep small files, a best score or the player's choices, in
the folder the system keeps a program's own files in for the person playing: the game's
saved games' folder, which on a phone is among the app's own files. A file is named
plainly, with no folders in it, and written whole, so it is never found half written.

## Saved games

`save_game(system, game, slot, note)` saves the whole world, as [SAVES.md](SAVES.md) says,
under a slot among the game's saved games (in that same folder), with a few words a list of
saves shows; `load_game(system, game, slot)` makes the world what was saved; both are done
when the system's work is applied, and say how it went in the log. `saved_games(system,
game, out, capacity)` gives the saves as JSON, the latest first: `slot`, `note`, `saved_at`
(seconds since 1970), `played` and `entities` of each. In Idyll, `saveGame`, `loadGame` and
`savedGames`; in Rust `save_game`, `load_game` and `saved_games`.

## Finding the way

`nav_path(system, from, to, out, capacity)` is the way over the game's
[navigation grid](NAVIGATION.md) between two places, round what is in the way: the points to
walk through in turn, the last at the goal, or -1 with no grid or no way. For walking an
entity along it, set its `mira.Navigator` as data. `navPath` in Idyll,
`nav_path` in Rust.

## Features

`feature_place(system, name, len, ground)` puts down one of the things the game has that work as
they come ("Car"), standing on the ground at `ground`, and gives its entity at once; what it is
made of is on it when the system's work is applied. `place`, `placeTurned`,
`drive` for a vehicle and `walk` for a person in Idyll; `place` in Rust. See [FEATURES.md](FEATURES.md),
[VEHICLES.md](VEHICLES.md) and [WALKING.md](WALKING.md).

## Hierarchy

`set_parent` makes one entity a child of another, so its transform is relative to the
parent's, and `despawn_tree` despawns an entity with everything below it. A model spawned with
`spawn_model` is such a tree: despawn its root with `despawn_tree` to remove its parts too.

## Order

Systems run in the order a plugin adds them, among the others of their stage. A plugin that
needs more says so during load with `system_order(app, name, MIRA_BEFORE or MIRA_AFTER,
other)`, where `other` is another of its systems by the name it was added under, or any system
or set by its full name (`"otherplugin::system"`, `"signals"`). Naming something that isn't
there does nothing, so a plugin can ask to run after another plugin's system whether or not
that plugin is loaded. What a plugin says about order is taken afresh each time it loads. In
Rust it is `app.run_before` and `run_after`; in Idyll `M.runBefore` and `M.runAfter`.

## Failures

A system that goes wrong says so with `system_fail(system, message, trace)` and returns. In a
debug build the engine then [pauses the game](LIVE.md) with the message and trace on show and
leaves that system out; save a fixed plugin and it reloads, the system comes back, and the
game carries on from the frame it stopped on. In a release build the failure is logged.
Whatever the failed run had spawned or queued is dropped.

The bindings call it for you: an Idyll system that fails (a division by nought, say) and a
panic in a Rust one (with where it happened and its stack) both arrive this way. From C, call it where you
would have asserted.

## Events

Events are how plugins talk to each other, and how the engine tells plugins that something
happened. An event type is a name and a size; `event_register` defines it or finds it. Inside a
system, `event_send` sends one and `event_next` reads the next one this system hasn't seen.

Any plugin that knows the name can send or read, whatever language it is written in. The
example game sends `chase.Collected` (one 32-bit integer) from Idyll, and the scoreboard
plugin reads it from Rust. Asking for a name that exists with a different size fails, so two
plugins can't silently disagree about what an event contains.

- Every reader sees each event exactly once, whichever order the systems run in.
- An event can be read for two frames; a reader that doesn't look for longer misses it.
- A system's place is kept by the engine under the system's name, so a hot-reloaded system
  carries on exactly where the old version stopped.

The engine publishes `mira.Contact` (`MiraContact` in the header) for every pair of colliders
touching during a physics step.

## What survives a reload

| Survives | Does not |
|---|---|
| Every component value, including those of components the plugin defined | The plugin's global and static variables |
| Blocks from `state` | Memory the plugin allocated that only its globals pointed to |
| The order systems run in (a system replaces its namesake) | `Startup` systems do not run again |

So: keep anything that must persist in components or in a `state` block, and fetch component
handles again in every `mira_plugin_load`.

If a component is registered again with a different size or alignment, its old values are
discarded (with a warning), since they can no longer be interpreted. A plugin that changes a
component's meaning without changing its size must migrate the values itself.

If a rebuilt library can't be opened, or was built against a different interface version, the
old version keeps running and the failure is logged. The file is tried again when it next
changes.

## Rules

- Call functions that take a `MiraApp*` only inside `mira_plugin_load`, and functions that
  take a `MiraSystem*` only inside that system. Don't keep either pointer.
- Everything happens on the thread that called you.
- Component pointers from a query are valid until the system returns.
- Strings are UTF-8 with an explicit length.
- Build the library somewhere else and move it into place (as Cargo and `build.sh` do), so the
  engine never loads a half-written file.

A plugin is native code inside the engine's process. It can crash the app or corrupt memory,
and the engine cannot prevent that. Only load plugins you trust.

## In Idyll

[Idyll](https://github.com/meadow-lang/idyll) is mira's scripting language, and its only
one: the examples, the example plugins and this documentation are written in it. An Idyll
script is a `.idl` file in a game's folder, built by the engine (see "A game that is a
folder of scripts" below) with mira's bindings: [`bindings/idyll`](../bindings/idyll), a
package named `Mira`.

```
use Mira as M
use Mira (Stage, Term, Vec3)

@export
mira_plugin_load : (api : Int) -> (app : Int) -> Int32 ! Process
mira_plugin_load api app = M.load api app (\p ->
  let transform = M.lookupComponent p "mira.Transform" in
  let _ = M.keep p #[M.componentId transform] in
  M.addSystem p "drift" Stage.Update "drift" #[Term.Writes transform])

@export
drift : (s : Int) -> (user : Int) -> () ! Process
drift s user =
  let sys = M.system s user in
  let dt = M.deltaSeconds sys in
  M.forEach1 sys (\entity t -> case M.translation t of
    Vec3.Vec3 x y z -> M.setTranslation t (Vec3.Vec3 (x + dt) y z))
```

The bindings export the rest of what the engine looks for: the interface's version, and the
runners the engine calls each system and each hook through (`mira_idyll_run` and
`mira_idyll_hook`), so that a system that fails (a division by nought, say) is told of as
any failing system is, and the game goes on. Each system is an exported function of its own,
`(s : Int) -> (user : Int) -> () ! Process`, named when it is added; `M.system s user` gives
what the calls take. A system's terms are a list of `Term`s (`Term.Reads`, `Term.Writes`,
`Term.Having`, `Term.Lacking`, `Term.MayRead`, `Term.MayWrite`, `Term.ChangedSince`,
`Term.AddedSince`), and `M.forEach1`, `M.forEach2` and `M.forEach3` go through its entities
with a pointer for each component it reads or writes (`M.forEach0` with none, `M.forEach`
with a list). What a plugin's systems need from its setting up (the components it
registered, the events, a state block) it keeps with `M.keep` and reads back by place with
`M.kept`, `M.keptComponent` and `M.keptEvent`.

The handles are typed: a `Component`, an `Entity`, a `Mesh`, an `Image`, a `Sound` and the
`Voice` playing it, an `Event` and a `Block` are told apart by their types, where the header
has plain numbers; a position, a direction or a scale is a `Vec3`, a rotation a `Quat`, a
colour a `Color` and a block's place a `Cell`. `M.componentId`, `M.entityId` and the like
give the number inside, for `M.keep`.

A system with more than one query adds it with `M.addSystemWith` and goes through each with
`M.forEachIn` or `M.foldIn`, by number; a fold is how a system works something out from
its entities, as the sacred sites' facts are. [`plugins/chase`](../plugins/chase/Chase.idl)
is a complete small game written this way; its collecting is two queries, one inside the
other:

```
M.addSystemWith p "collect" Stage.Update "chase_collect" #[#[Term.Reads transform, Term.Having player], #[Term.Reads transform, Term.Having pickup]]
```

```
@export
chase_collect : (s : Int) -> (user : Int) -> () ! Process
chase_collect s user =
  let sys = M.system s user in
  M.forEachIn1 sys 0 (\p player ->
    let at = M.translation player in
    M.forEachIn1 sys 1 (\entity pickup ->
      if flatDistance at (M.translation pickup) < reach then collect sys entity else ()))
```

The examples are Idyll scripts: [`examples/sound`](../examples/sound),
[`examples/sacred_sites`](../examples/sacred_sites), [`examples/voxel_world`](../examples/voxel_world),
[`examples/retro_dunk`](../examples/retro_dunk), [`examples/nine_greens`](../examples/nine_greens)
and [`examples/tail_lights_script`](../examples/tail_lights_script).

The bindings cover the whole of `mira.h`: components (and describing them), state, systems
with any number of queries and their order, hooks, events (the engine's contacts among them),
transforms and the vectors and rotations to work them out, input, actions and the cursor,
meshes (shapes, or from vertices), materials and textures, images and sounds made from code,
cameras, lights, parents, models and prefabs, physics, signals and their rules, sound,
voxels, the game's own files, saved games, components as data and finding the way. Each is
a call or two over the table, named as the header names it. The tests run the C scene
plugin's checks (physics, contacts, events between plugins) against an Idyll port of it,
and Idyll scripts load an image, a model and a prefab, find one entity by itself, play and
stop sounds, make pictures and sounds, hear a component arrive and leave, and fail without
ending the game.

### Getting Idyll

To build Idyll scripts the engine needs Idyll: `MIRA_IDYLL` saying where it is, or `idyll`
on the path. Idyll has no runtime of its own; its programs are built and run on Meadow's
runtimes, Glade and Silo, so the `meadow` they come in is needed too, found as Idyll's own
docs say (`IDYLL_MEADOW`, beside Idyll, or `meadow` on the path). That is the only part
Meadow has here: it is the runtime Idyll's programs run on, not a language a game is
written in. Silo links with clang, which must be on the path. There are two ways to have
them:

- **meadowup**, as [Idyll's README](https://github.com/meadow-lang/idyll#getting-started)
  says: `meadowup install idyll nightly` installs Idyll, and Meadow beside it.
- **[`scripts/install-idyll.sh`](../scripts/install-idyll.sh)** `<folder>` fetches Idyll's
  and Meadow's nightly releases (Windows on x86-64, Linux and macOS on x86-64 and ARM) into
  the folder and says what to set (`MIRA_IDYLL`, `IDYLL_MEADOW`, `MIRA_MEADOW`). CI has them
  this way.

mira is built against Idyll's nightly. A script that fails inside mira's bindings, rather
than in the script, most likely means an Idyll of another release; the engine says so. CI
builds and runs the Idyll scripts on Linux, macOS and Windows, with `MIRA_REQUIRE_IDYLL=1`
so that a missing Idyll fails the tests rather than skipping them. The editor's tests, the
hosted game and the signal graph example play the Idyll sacred sites too.

### A game that is a folder of scripts

A game need be nothing but scripts. Put its scripts in a folder, Idyll's `.idl` files, and
play it:

```
cargo run --bin mira-play -- plugins/chase     # the game, in a window
cargo run --bin mira-play -- examples/sacred_sites --headless   # a game with no window at all
cargo run -- plugins/chase                     # the game, in the engine app with its tools
```

The engine builds each script itself, with `idyll build --release` (it needs Idyll and the
Meadow runtimes, as above, and nothing else: the bindings are carried inside the engine, and
no shell is run), keeps what it builds in `.mira/build` inside the folder, and loads each as
a plugin named after its file. Save a script while the game runs and it is built again behind the game, which goes on with the
new one as soon as it is ready, keeping its data. A script saved with a mistake in it
changes nothing: what the compiler said is logged, and the game carries on with the last
that built.

From Rust it is `app.load_scripts("folder")`, or `app.load_script("One.idl")`;
`app.script_problems()` gives the scripts that do not build as they stand.

### Giving the game to someone

A game of scripts is packaged into a folder that plays it on a machine with no compiler:

```
cargo build --release --bin mira-play
target/release/mira-play examples/retro_dunk --package retro-dunk
retro-dunk/retro-dunk          # retro-dunk.exe on Windows: the game
```

Each script is built once, and the folder gets the built scripts (`plugins/`), the game's
other files as they were laid out beside its scripts, a copy of `mira-play` named after the
game, and `mira-game.json`, which says what the game is called and which plugins to load.
That copy, run with no folder, plays the game beside it: it loads the plugins as they are,
reads the game's files from its own folder, and builds, reloads and listens for nothing
(`MIRA_DEBUG` and `MIRA_MCP` still open it to a debugger or an agent). The package is made
for the system it is made on. Packaging into a folder that has other things in it is
refused, not overwritten; one made before is replaced.
From Rust it is `mira::package::package(folder, out, player)` and `app.load_package(...)`.

Phones are packaged by the Android and iOS workflows, which build the scripts ahead of time
for them ([ANDROID.md](ANDROID.md), [IOS.md](IOS.md)).

### Built by hand

A script can also be built into a plugin with the shell script, which does what the engine
does: it makes a package of the script, with the bindings beside it as the package `Mira`,
and builds it with `idyll build --release`. The example plugins are built this way
(`plugins/swirl/build.sh`, `plugins/chase/build.sh`).

```
bindings/idyll/build-plugin.sh <name> <Source.idl> <output directory>
```

It needs Idyll and the Meadow runtimes, as above, and puts `lib<name>.so` (`.dylib` on
macOS, `<name>.dll` on Windows) in the output directory; on Windows run it from Git's shell
(`sh bindings/idyll/build-plugin.sh …`). What is built along the way is kept under
`<output directory>/idyll/<name>`, so a plugin built again takes a moment.

## In Rust

Depend on the `mira_plugin` crate (not on the engine, so a rebuild takes a second or two) and
set `crate-type = ["cdylib"]`. See [`plugins/wave`](../plugins/wave/src/lib.rs).

```rust
use mira_plugin::{App, Error, Stage, System, Transform};

fn load(app: &mut App) -> Result<(), Error> {
    let transform = app.lookup::<Transform>("mira.Transform")?;
    app.add_system("rise", Stage::Update, &[transform.write()], rise)
}

fn rise(system: &mut System) {
    let dt = system.delta();
    while let Some((_entity, [transform])) = system.next() {
        let transform = unsafe { &mut *transform.cast::<Transform>() };
        transform.translation[1] += dt;
    }
}

mira_plugin::export_plugin!(load);
```

## In C or C++

Include `mira.h` and build a shared library. See [`plugins/pulse`](../plugins/pulse/pulse.c).

```
cc -shared -fPIC -I include -o libmine.dylib mine.c
```

## In other languages

Anything that can produce a shared library with C-callable exports works directly against the
header: Zig (`@cImport`), C++, Odin, Nim, D, Swift, Pascal, Go and so on. (A Go plugin must
return `MIRA_PLUGIN_KEEP_LOADED` from `mira_plugin_flags`.) Bindings are a
translation of `mira.h`, which is about 150 lines.

Languages that run in a virtual machine or interpreter (Python, Lua, C#, Java, JavaScript)
can't be loaded as a shared library by themselves. They need a small native plugin that
embeds the runtime and forwards the three functions and the system callbacks to it. Nothing in
the engine needs to change for that, but no such shim has been written yet.

Idyll, Rust and C plugins are tested today, including hot reload for each.

## Loading plugins from a host

```rust
let mut app = App::new();
app.add_plugins(DefaultPlugins);
app.world.export_component::<Cell>("demo.Cell");   // make a #[repr(C)] component findable
app.load_native_plugin("path/to/libmine.dylib")?;
app.run()
```

`App::reload_native_plugins()` reloads changed plugins immediately, and
`app.native_plugins().hot_reload = false` turns the file watching off for a shipped game.

A plugin that is part of the app, as on a phone, is loaded where it is and never reloaded:

- `app.load_bundled_plugin(path)` opens a library in place, without the copy that reloading
  needs. On Android a library's file name alone (`libgame.so`) finds it among the app's
  own, in its package.
- `app.load_linked_plugin(name, LinkedPlugin { abi_version, load, flags })` starts a plugin
  whose entry points are linked into the program: a static library, which is how a plugin
  goes into an iOS app, where no library may be opened. The host declares the plugin's
  `mira_plugin_abi_version` and `mira_plugin_load` (`extern "C"`) and hands them over.

## Parts of the engine a game asks for

Some of the engine is not in every game. A plugin asks for such a part while it loads, and
the engine adds it: `M.require p "voxels"` in Idyll, `api->require(app, MIRA_STR("voxels"))`
in C, `app.require("voxels")` in Rust (see [VOXELS.md](VOXELS.md#from-a-script)). Voxels are the
only such part so far. Ask the first time the plugin loads: a part added after the game has
begun is made and not drawn.

The window and the game: `setCursorGrabbed` holds the pointer for looking about with the
mouse, `cursorGrabbed` says whether it is held, and `quit` ends the game after the frame.

## What the interface does not cover yet

Plugins reach the engine's own components as data (`component_set_value`): a model's
animations (`mira.Playing`, `mira.AnimationGraph`, `mira.Reach`, `mira.Gait`), recording them
(`mira.MotionRecording`), lights, particle emitters, navigators and character controllers.
They cannot yet draw text or UI, or use joints. Queries have no optional terms or change
filters. A plugin cannot be removed while the app runs. The table of functions is
versioned and carries its own size, so these can be added without breaking existing plugins.

## The clock on the wall, the screen, and words

`wall_clock(system, &utc_offset_minutes)` is the time by the machine's clock, in milliseconds
since 1970 UTC, and writes how many minutes the place it is set to is ahead of UTC: added, they
give the date and time a person there reads, for a puzzle a day. A test sets it with the
`WallClock` resource. `screen_size(system, out)` writes the width and height in pixels of what
the game is drawn into, and pixels a point, or returns 0 with no window: the camera's picture
is fitted to its height, so a game laid out for any screen reads its width from this. In Idyll,
`wallClock`, `localTime` (a `Std.Time` `DateTime`), `dayNumber`, `dateText`, `screenSize` and
`screenAspect`; in Rust, `wall_clock` and `screen_size`.

The Idyll bindings also carry a pixel font of the printable ASCII letters, 5 pixels by 8 (a capital 7), for
words in a game seen from above: `writeText sys transform look at words` lays them on the
level plane, a line to each `\n`, and gives the entity they are under (`despawnTree` takes
them away); `textLook height colour`, `aligned Align.Centre look`, `textWidth` and
`textHeight` set and measure them. Each letter is a picture made by name, so writing the same
words again sends nothing new to the graphics card.
