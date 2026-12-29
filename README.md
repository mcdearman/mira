# mira

A game engine in Rust, built from scratch on winit and wgpu around a Bevy-style ECS, with
voxel terrain. The engine is an app: a window, built with
[Neo](https://github.com/mcdearman/neo), in which a game is shown, looked into and changed
while it runs, with an AI agent beside it that can do the same.

> **AI use.** Most of the code, tests and documentation in this repository were written by
> AI coding agents (Claude, through Claude Code), working to my direction. I decide what is
> built and how it should behave, but I have not read or reviewed every line. It is checked
> by its tests and by running it, not by line-by-line human review, so expect mistakes, and
> judge it accordingly before relying on it. Commits written this way carry a
> `Co-Authored-By: Claude` line.

```
cargo run                         # the app, on a small scene to start from
cargo run -- chase scoreboard     # the app, on a game made of plugins
```

The game is in one panel; around it are its entities as a tree, an inspector that edits the
chosen one, its signals, and a conversation with an agent. See [docs/EDITOR.md](docs/EDITOR.md).
## Mira Live: play while an agent works

`mira-live` is a simpler window for playing a game while you prompt an agent: the game fills
it, a strip pauses, steps and goes back two seconds, a line at the bottom asks the agent
(Claude Code, run on your machine with the game's tools), and the agent opens **live panes**
beside the game (values, a plot over time, a table, a note, a map that follows you) that the
game itself keeps up to date as you play. See [docs/LIVE_DESKTOP.md](docs/LIVE_DESKTOP.md).
`mira-live --rehearsal` is a room with two actors, each played by an agent, to direct with
notes as on a set and record in takes: see [docs/FILM.md](docs/FILM.md).

### Installing

You need [Claude Code](https://github.com/anthropics/claude-code) installed and signed in
once (run `claude` in a terminal) for the line at the bottom; Mira Live finds it at
`~/.local/bin/claude`, else `claude` on your path, else where `MIRA_AGENT` says. Without it
the game, the strip and the panes still work, and any other agent can connect (the plug
button shows how).

**Download a release.** Each [release](../../releases/latest) has Mira built for every
platform, made once the full suite has passed on that commit (see [Releasing](#releasing)).
`<version>` below is the release's, such as `v0.1.0`.

- **Mac (Apple silicon):** `mira-live-<version>-macos-apple-silicon.zip` is Mira Live as an
  app. It isn't notarized, so the first time take it out of quarantine, in Terminal:

  ```sh
  cd ~/Downloads
  unzip mira-live-*-macos-apple-silicon.zip      # Safari may have unzipped it already
  xattr -dr com.apple.quarantine "Mira Live.app"
  mv "Mira Live.app" /Applications/ && open -a "Mira Live"
  ```

- **Windows:** `mira-<version>-windows-x86_64.zip`: unzip it and run `bin\mira-live.exe`.
  Windows may warn about an unknown publisher: More info, then Run anyway.
- **Linux:** `mira-<version>-linux-x86_64.tar.gz` (or `-linux-aarch64` for ARM): unpack it
  and run `bin/mira-live`. It runs on Ubuntu 22.04, Debian 12 and anything newer, and
  needs Vulkan drivers (Mesa's `mesa-vulkan-drivers` on Debian and Ubuntu) and ALSA.

The `mira-<version>-<platform>` packages (there is one for the Mac too) hold every program:
`mira` (the engine app), `mira-live`, `mira-play`, `mira-mcp`, `mira-debug`,
`mira-plugin-check` and the plugin host `mira-host`, with the rehearsal's actors and what
writing a plugin needs. `SHA256SUMS` lists each file's checksum. Builds of every pull request
and of master between releases are kept on the
[Mira Live desktop](../../actions/workflows/mira-live-desktop.yml) workflow's runs, as
Artifacts (signed in to GitHub).

**Or build it** with [Rust](https://rustup.rs) (stable). On Linux, first
`sudo apt-get install libasound2-dev libudev-dev` (or your system's ALSA and udev headers);
on Windows, the Visual Studio C++ build tools that rustup asks for; on a Mac, Xcode's
command line tools (`xcode-select --install`). Then:

```sh
git clone https://github.com/mcdearman/mira && cd mira
cargo install --locked --path crates/mira_app --bin mira-live
mira-live                         # the starter scene: WASD to walk, the mouse to look
mira-live examples/retro_dunk     # a game written as scripts (needs Idyll, below)
```

`cargo install` puts `mira-live` in `~/.cargo/bin`; to try it without installing, use
`cargo run --release -p mira_app --bin mira-live` from the clone. Ask "show me where I am"
to see the agent open panes, then walk about.

**Reaching it from elsewhere.** Mira Live serves the game's tools on this machine only. A
phone, or an agent in the cloud, will reach it through `mira-relay` running on your
desktop, which comes with the phone work ([docs/LIVE_PHONE.md](docs/LIVE_PHONE.md) once
that lands); panes pass through it as they are.

## Examples

Everything else here is an example. Most are games written as scripts in
[Idyll](https://github.com/meadow-lang/idyll), mira's scripting language, played with the
player, which builds them. It needs Idyll; the Meadow runtimes that Idyll's programs are
built and run on (Glade and Silo: Meadow is here only as that runtime, not as a language a
game is written in); and clang, which Silo links with. Idyll's README installs Idyll and
Meadow together with meadowup, and `scripts/install-idyll.sh` fetches the nightly of each
(see [docs/PLUGINS.md](docs/PLUGINS.md)):

```
cargo run --release --bin mira-play -- examples/voxel_world
```

In the voxel world, click to capture the mouse, then: WASD / Space / Shift to fly (Ctrl to go fast), left click to
break a block, right click to place one (1-4 picks which), F to throw a ball, Esc to release
the mouse and again to quit. The whole game is [`examples/voxel_world/World.idl`](examples/voxel_world/World.idl).

```
cargo run --release --bin mira-play -- examples/retro_dunk
```

RetroDunk is pixel-art basketball, three on three on half a court, in the spirit of Retro
Bowl: you play your possessions and theirs are played out for you; first to 21, with your
record kept. WASD to move, hold Space and let go at the top of the meter to shoot, E to
pass; or hold the left mouse button, aim at the rim or a teammate, and let go. Everything in
it, the court, the players and the sounds, is made in its script,
[`examples/retro_dunk/Dunk.idl`](examples/retro_dunk/Dunk.idl).

```
cargo run --release --bin mira-play -- examples/rome
```

**Urbs** is Rome in the years of Julius Caesar, built a street at a time in pixels: roads,
insulae for the plebs, farms, granaries and markets to feed them, and temples, baths and a
forum to make a street worth living in, each building changing what its neighbours do. Each
real day opens the next year, from 60 BC to 44 BC, with a page of what happened in Rome and a
building that came with it. The city is the economy an army comes from: the castra on the
Campus Martius turns its men, iron, grain and coin into cohorts. The whole game is
[`examples/rome/Rome.idl`](examples/rome/Rome.idl); how it plays: [docs/ROME.md](docs/ROME.md).

```
cargo run --release --bin mira-play -- examples/nine_greens
```

Nine Greens is mini golf for one to four players taking turns at one screen, on four
courses of nine holes (a meadow, dunes, a lagoon, and cliffs of levels the ball drops and
bounces down): banks, bumpers, sand, water, wind and turning bars, and nothing but putting. Press 1 to 4 for how many play, then choose a course.
On your turn, hold the left mouse button (or a finger) on your ball and drag back, away from
where it is to go, and let go: the arrow grows, green to red, the harder the putt. Or turn
with A and D and hold Space.
Dragged anywhere else, or with the right button, the view turns and tilts. The aim sways
while it is held, more the harder the putt, so let go when it is on line.
The lowest total wins, and the best round played alone on each course is kept. The holes, letters and sounds
are all made in [`examples/nine_greens/Greens.idl`](examples/nine_greens/Greens.idl).

## Demos

```sh
cargo run --release --example tail_lights
```

**Tail Lights.** You are a squirrel, and the acorns are across the road. Seen from straight
above, in pixels: hop with WASD or the arrow keys; each road crossed is wider and faster than
the last; a car ends the run, with a splat, and it begins again at the first road. Tab shows
the score, R starts over, `-- quiet` plays without sound, and `-- watch` has it play itself.
The best you have done is kept between runs. Every picture in it is drawn a pixel at a time
in `examples/tail_lights/art.rs`, and every sound, the tune with them, is made there from
nothing. A small game made from the engine's parts: keys bound by name, sounds heard from
where they are, and a folder of the game's own for what it keeps.

The same game is an Idyll script too, every picture and sound in it made in the script:
[`examples/tail_lights_script/TailLights.idl`](examples/tail_lights_script/TailLights.idl),
played with `cargo run --bin mira-play -- examples/tail_lights_script`. It keeps its best in
the same place as the Rust one, and the signal `tail.watch` has it play itself.

```
cargo run --release --example napoleonic
```

France, summer 1813, as photographically as the engine can manage: a foot battery at gun
practice, a line battalion firing volleys, a column marching over the bridge and through the
village, cuirassiers in reserve, the Emperor and his staff on a knoll, and a camp by the river.
Click to capture the mouse; WASD walks, Shift runs, Tab switches to flying.

It uses a photographed sky and photoscanned materials (Poly Haven, CC0), soldiers built from a
scanned figure (Microsoft Rocketbox, MIT) and a CC0 horse, and generated trees (EZ-Tree, MIT);
see `res/napoleonic/CREDITS.md`. The figures, trees and their levels of detail are made by the
Blender scripts in `examples/napoleonic/tools`.

```
cargo run --release --example paris
```

The Place du Châtelet in about 1810, after Étienne Bouhot's painting: the Fontaine du Palmier
and its gilded Victory, a square full of townsfolk who stroll about, stop to talk and carry water,
Guard grenadiers at their post, carts and a coach, animals that walk on their own four (or two) feet, the fountain's jets simulated as water, and across the Pont au Change the clock tower of the Palais and
the towers of the Conciergerie. With hardware ray tracing it has traced sun shadows, true
reflections and light bounced about the square by baked light probes. The same controls as
above. Assets are listed in `res/paris/CREDITS.md`; the people are dressed and posed by the
Blender scripts in `examples/paris/tools`.

```
cargo run --release -p mira_ui --example triplex
```

**Triplex acies.** A legion of 49 BC, ten cohorts in three lines of four, three and three, each
line standing behind the gaps of the one before, against five Gallic war bands: 3,600 Romans
and 4,000 Gauls, every man a sprite, seen from above at a slant. The front line tires as it
fights; relieve it (R) and it falls back through the gaps of the second while the second comes
forward through the gaps of the first. Caesar steadies the cohorts near him, and orders to
centuries beyond his voice go by rider; the centuries within it are marked in gold, his to command at once. Each cohort is six square centuries. Click or drag to choose centuries (Ctrl: a whole cohort), right click to send
them, W A S D and the wheel for the view, Q and E to turn it, Space to pause; `-- watch` has it command itself.
The battle is plain data stepped twenty times a second (`battle.rs`); the men are rendered
from the Rocketbox figure by `tools/romans.py` and drawn from sprite sheets
(`Material::texture_region`, [docs/FLAT.md](docs/FLAT.md#sprite-sheets)).

```
cargo run --release -p field_trip
```

**Field Trip.** A stolen school bus with a very large flag, across endless fields and along the
roads between them, and the whole county's police behind it. The bus is heavy, slow to turn and
glad to fall over; the police ram it, lay spikes on the roads, and in the end send for SWAT.
Every wheel is simulated, and every picture, model and sound is made in the code. Keys, and how
it works: [docs/FIELD_TRIP.md](docs/FIELD_TRIP.md).

## Plugins and hot reload

Gameplay can live in native plugins: shared libraries in any language that can export C
functions, reloaded while the app runs with the world's data intact. The contract is one
header, `include/mira.h`. See [docs/PLUGINS.md](docs/PLUGINS.md).

```
plugins/swirl/build.sh && cargo build -p wave && plugins/pulse/build.sh
cargo run --example plugins
```

Then edit `plugins/swirl/Swirl.idl` (Idyll), `plugins/wave/src/lib.rs`
(Rust) or `plugins/pulse/pulse.c` (C) and rebuild it. Each plugin is optional.

A plugin can be the whole game. `plugins/chase` is a small one in Idyll (WASD to steer,
collect the spheres, push the crates), with its own camera, lighting and physics. A separate
Rust plugin shows the score from an event the game sends. The host only opens a window:

```
plugins/chase/build.sh && cargo build -p scoreboard
cargo run --example host -- chase scoreboard
```

Shaders and textures reload while the app runs too; see [docs/HOT_RELOAD.md](docs/HOT_RELOAD.md).

Components can be saved to and loaded from JSON scene files, and inspected by name; see
[docs/SCENES.md](docs/SCENES.md).

Edits to voxel terrain are kept when their chunk streams out, and can be saved to a file; see
[docs/VOXELS.md](docs/VOXELS.md).

Ordering systems, run conditions and game states: [docs/SCHEDULING.md](docs/SCHEDULING.md).
Relations between entities: [docs/RELATIONS.md](docs/RELATIONS.md).

Failures that pause the game instead of ending it, and stepping time:
[docs/LIVE.md](docs/LIVE.md). Game rules as signals: [docs/SIGNALS.md](docs/SIGNALS.md).

The frame as passes a plugin can add to: [docs/RENDER_GRAPH.md](docs/RENDER_GRAPH.md).
Shaders made of modules that import each other: [docs/SHADERS.md](docs/SHADERS.md).
What a frame costs, and how to measure it: [docs/PERFORMANCE.md](docs/PERFORMANCE.md).
The sun, and lamps by the thousand: [docs/LIGHTS.md](docs/LIGHTS.md). Rooms bigger than what
they stand in, clear glass, and light in them without ray tracing: [docs/ROOMS.md](docs/ROOMS.md).

Smoke, dust, spray and flashes: [docs/PARTICLES.md](docs/PARTICLES.md).

Sound, heard from where it is, and music: [docs/AUDIO.md](docs/AUDIO.md).

Input by what it is for, with keys the player can change: [docs/INPUT.md](docs/INPUT.md).

Saved games: [docs/SAVES.md](docs/SAVES.md).

Finding the way round a level: [docs/NAVIGATION.md](docs/NAVIGATION.md).

Things to put in a game that work as they come: [docs/FEATURES.md](docs/FEATURES.md); cars, vans
and buses: [docs/VEHICLES.md](docs/VEHICLES.md); people on foot:
[docs/WALKING.md](docs/WALKING.md); land without end: [docs/LAND.md](docs/LAND.md); grass on
it: [docs/GRASS.md](docs/GRASS.md); ponds, lakes and seas to wade in, drive through and float things
on: [docs/WATER.md](docs/WATER.md); a sky with the time of day in it: [docs/SKY.md](docs/SKY.md); rock, wood, earth and bronze made from code:
[docs/SURFACES.md](docs/SURFACES.md). What to make a world of your own from:
[docs/NOISE.md](docs/NOISE.md).

Flat games and pixel art: [docs/FLAT.md](docs/FLAT.md).

AI agents driving a running game over MCP: [docs/MCP.md](docs/MCP.md).

Interface inside the game, on Armature: [docs/UI.md](docs/UI.md).

A demo game to walk about in, made wholly by its code (`cargo run --release -p parallax`):
[docs/PARALLAX.md](docs/PARALLAX.md).

Where the engine is headed: [docs/ROADMAP.md](docs/ROADMAP.md).

## Layout

| Module | What it does |
|---|---|
| `ecs` | Sparse-set ECS: function systems, queries and filters, change detection, commands, events, startup access checking |
| `app` | `App`, plugins and the frame's stages, including a fixed-timestep group |
| `transform` | `Transform` / `GlobalTransform`, `Parent` hierarchies, `Interpolate` for smooth fixed-step motion |
| `render` | wgpu setup; HDR rendering with MSAA, AgX tone mapping and bloom; physically based materials with textures; image-based sky lighting and aerial haze, with a clear sky worked out from the sun's place when no picture of one is given, or a whole sky that goes with the hour (`mira.Sky`); cascaded sun shadows; hardware ray tracing (traced shadows, contact shadows, reflections, and light probes for bounced light); temporal anti-aliasing with motion vectors for what moves; light shafts through the shadow maps; decals; colour grading and film grain; more than one view a frame (`ViewTarget`), view modes (unlit, lighting only, normals, wireframe) and debug lines; frustum culling and levels of detail; glTF loading with skeletal animation (clips cross-faded and masked, meshes skinned on the GPU), two-bone inverse kinematics, procedural walking (`Gait`: planted feet and swinging steps for any number of legs, walk, trot and strut patterns, foot locking under clips) and reaching (`Reach`: hands onto moving targets); screenshots. Plugins add pipelines through `DrawFunctions`, `TransparentDrawFunctions` and `ShadowDrawFunctions`, sharing the lighting their shaders import as `mira::pbr` |
| `physics` | Rigid bodies (dynamic, kinematic, and animated ones the game moves) with sphere, box, capsule, plane, triangle-mesh and compound colliders; a sequential-impulse solver with friction, restitution, warm starting and sleeping; ball, hinge (with limits), distance and fixed joints; raycasts, overlap tests and a `CharacterController` that climbs steps and slides along walls. Fluids: `WaterSurface`, a wave-equation height field that floats bodies and ripples where things move or fall in, and `ParticleFluid`, position-based fluid particles with surface tension for jets, pours and spray that join the surfaces they land in. Add `PhysicsPlugin` |
| `voxel` | Chunk storage, background terrain generation and meshing with ambient occlusion, streaming around a `ChunkViewer`, raycasts, frustum culling |
| `plugin` | Loads native plugins over the C interface and hot-reloads them |
| `reflect` | Describes, saves and loads values by name: derive macros, the type registry, JSON scenes |
| `tasks` | Worker thread pool |
| `asset_server`, `assets` | Assets by name: images, model files and shapes, loaded once, reloaded when saved |
| `input`, `window`, `time` | The usual |

## Checks

```
cargo test
cargo +nightly miri test -p mira_ecs        # the ECS's unsafe code
scripts/check.sh --tsan-only                # the ECS's threads, under ThreadSanitizer
MIRA_FRAME_TESTS=1 cargo test --test frames     # draw fixed scenes and compare with stored frames
```

Debug builds carry only the debug information a failure's stack needs (see the profile in
`Cargo.toml`), which keeps the build folder to a few gigabytes; `cargo clean --profile dev`
empties it.

The last needs a graphics card, so it runs only when asked. It starts a scene hidden and
paused (`MIRA_PAUSED=1`), steps it to a set frame, and compares the picture, made small, with
the one in `tests/frames`; a frame that differs leaves `<name>.new.png` and `<name>.diff.png`
there. After a change that was meant to change the picture, store new frames with
`MIRA_UPDATE_FRAMES=1`. The comparison is `mira::render::frame_diff`, for a game's own tests.

## Releasing

A release is cut by raising `version` in the top `Cargo.toml` and merging that to master.
[release.yml](.github/workflows/release.yml) sees a version with no `v<version>` tag, runs
the full suite (`ci.yml`) on that commit, and once it has passed builds Mira for macOS on
Apple silicon, Windows (x86_64) and Linux (x86_64 and aarch64), then makes the GitHub
release, tag and all, with the packages and their `SHA256SUMS` attached. A failure anywhere
publishes nothing; the next push to master tries again. When GitHub has no Mac runner free
and cancels a job, [release-retry.yml](.github/workflows/release-retry.yml) starts it again,
up to three times. Pushing a `v*` tag by hand releases
that commit the same way, and Run workflow on the Release workflow builds the packages
without publishing them.
