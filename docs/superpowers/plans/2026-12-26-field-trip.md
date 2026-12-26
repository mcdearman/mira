# Field Trip implementation plan

> For agentic workers: use superpowers:subagent-driven-development or superpowers:executing-plans, task by task.

**Goal:** a playable school bus police chase in Mira, everything in it made by code.
**Architecture:** one crate, `examples/field_trip`, a file for each subject. What the land is, is a pure function of place (`land.rs`), used alike by wheels, meshes, police and (copied) the ground's shader. Vehicles are engine rigid bodies with our own wheels.
**Tech stack:** Rust, mira, wgpu 30, WGSL; no new dependencies.
**Spec:** ../specs/2026-12-26-field-trip-design.md

## Global constraints
- No engine file is changed (PR 200 is changing the renderer); only the workspace's member list.
- Metres, seconds, kilograms. Up is +Y; a vehicle faces -Z, its right is +X.
- No files loaded, no real departments, badges, makers or people.
- Comments in the repository's voice; `cargo clippy --workspace --all-targets -- -D warnings` is clean.
- Must run on Metal without ray tracing.

## Review focus
- Restarting in the middle of anything (rolled, spiked, SWAT firing) leaves nothing of the last run behind.
- Driving for many kilometres: chunks, cars, tracks and dust do not pile up.
- A bus that stops against a tree or lies in a ditch: the game ends or can go on, never hangs.
- Losing window focus or pausing in a chase: no jump, no stuck key, no stuck siren.
- A very slow frame (100 ms): the physics holds together.

## Tasks
1. **Land** (`land.rs`): `Land::height(x, z) -> f32`, `normal`, `spot(x, z) -> Spot { ground, road, .. }`, roads, fields, farmsteads. Tests: road centres are road; ditches lie beside roads and not across crossings; the slope is never more than a bus can climb; the same place is always the same.
2. **Vehicles** (`specs.rs`, `vehicle.rs`): `Spec`, `Vehicle`, wheels, tyres, engine, hull against the ground. Tests: the bus stands still at rest; reaches 24 m/s on tarmac and less in a field; a full turn at 20 m/s on tarmac rolls it and one at 9 m/s does not; the same turn on soil slides; a burst front tyre pulls to its side.
3. **Models** (`models.rs`): bus, cruiser, pickup, SWAT truck, wheels, spike strip, officer, barn, silo, house, tree, pole, bale. Tests: sizes agree with `specs.rs`; no empty mesh.
4. **Sound** (`sound.rs`). Tests: loops join without a click; nothing clips; nothing is silent.
5. **Overlay and readouts** (`overlay.rs`, `hud.rs`). Tests: text is measured as it is drawn; every character used has a shape.
6. **World** (`world.rs`, `ground.wgsl`): chunks round the bus with levels of detail, the ground's look, crops, props with colliders, tracks, dust. Tests: the shader's roads are Rust's roads; chunks behind are let go.
7. **Police** (`police.rs`): pursuit, ram, box, spikes, SWAT, wrecks. Tests, with no window: a parked bus is boxed in; a car rams and is told first; no strip is laid for a bus in a field; SWAT hits a tyre.
8. **Game** (`game.rs`, `camera.rs`, `main.rs`): stages, score, ending, restart, cameras, controls.
9. **Playing itself** (`tour.rs`): pictures, film, bench; a driver of its own that survives a while.
10. **Package and measure**: workflow with a Mac app and frame rates, `docs/FIELD_TRIP.md`, PR.
