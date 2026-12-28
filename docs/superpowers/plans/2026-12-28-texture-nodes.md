# Texture node editor Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A node editor in the engine app where a surface ("what things are made of") is built from boxes and wires, previewed live, saved as a file, and used by anything in the scene.

**Architecture:** A texture graph is data in the engine (`mira::render::surfaces::graph`): nodes, wires, and an evaluator that turns it into a surface `Recipe`, so a graph is a surface like `limestone` and every `MadeOf` can name it. `mira_ui::texture_graph` draws and edits a graph as an Armature app (boxes with sockets and a small picture of each box's result, typed wires). The engine app gets a **Textures** panel that holds the board, the chosen box's settings, a lit preview, files, and "use on the chosen entity"; each edit registers the graph again, so things made of it change in the picture as you work.

**Tech Stack:** Rust, glam, mira's noise (`src/noise.rs`), reflect JSON (`mira::reflect::json`), Armature, Neo.

**Spec:** Chris's ask (2026-12-28): "Can we also add a texture node editor similar to blender's?" Brief: build on the editor and shared surfaces; original look, not Blender's; live preview; outputs pictures and builds.

## Global Constraints

- Every graph tiles: pattern nodes take whole-number periods (`p * n, n` in `NOISE.md` terms), and place nodes only move, turn by quarter turns, or repeat a whole number of times.
- Colours are linear.
- A graph file is `textures/<name>.texture.json` under the project folder; its surface is named `<name>`.
- No new dependencies.
- The look is mira's own: dark boxes, a coloured strip by family, round sockets coloured by kind. Not Blender's layout or colours.

## Review Focus

- A wire that would make a loop: refused, the graph is unchanged.
- An input fed a different kind (a number into a colour): converted (grey; average; place from number), never a panic.
- A graph with no Surface box, or a file that does not parse: the surface is plain grey and the panel says why.
- A box deleted that wires lead to: its wires go too, the inputs fall back to their own values.
- A recipe panicking from bad settings (zero period, NaN): settings are made sound before evaluation (periods at least 1, numbers finite).

---

### Task 1: The graph and its evaluator (engine)

**Files:**
- Create: `src/render/surfaces/graph.rs`, `src/render/surfaces/graph_tests.rs`
- Modify: `src/render/surfaces/mod.rs` (`pub mod graph;`, `App::add_texture_graph`)

**Interfaces:**
- Produces: `Kind` (`Number`, `Colour`, `Place`); `Op` enum of box kinds with their settings; `Node { id: u32, op: Op, at: [f32; 2], inputs: Vec<Input> }` where an input holds its own value; `Wire { from: u32, output: usize, to: u32, input: usize }`; `TextureGraph { nodes, wires, across: f32, relief: f32 }` with `connect(&mut self, Wire) -> Result<(), String>` (refuses loops, replaces what fed that input), `remove(&mut self, id)`, `add(&mut self, op, at) -> u32`, `texel(&self, p: Vec2, seed: u32) -> Texel`, `previews(&self, size: u32, seed: u32) -> HashMap<u32, Vec<[u8; 4]>>` (each box's first output as a small picture), `maps(&self, size, seed) -> Maps`, `to_json(&self) -> String`, `from_json(&str) -> Result<Self, String>`, `starter() -> Self`.
- Box families: Input (Place, Number, Colour), Pattern (Noise, Cells, Waves, Bricks, Checker, Gradient, Scratches), Change (Math, Mix, Range, Ramp, Invert, Warp, Repeat), Output (Surface: colour, height, roughness, metal).

- [ ] Tests: `a_surface_box_alone_gives_its_own_values`, `a_wire_carries_a_value`, `a_loop_is_refused`, `kinds_are_converted`, `every_graph_tiles` (texel at p equals texel at p+1 for each pattern box, through Warp and Repeat), `it_reads_back_what_it_wrote`, `removing_a_box_takes_its_wires`, `bad_settings_do_not_panic`, `a_graph_is_a_surface` (`App::add_texture_graph` then the asset server has the recipe).
- [ ] Run `cargo test -p mira surfaces::graph` and see them fail, implement, see them pass, commit.

### Task 2: Graph files at startup

**Files:** Modify `src/render/surfaces/mod.rs` (startup system reading `textures/*.texture.json` from the asset server's root and adding each); test in `graph_tests.rs` (`files_in_textures_become_surfaces`). Docs: `docs/SURFACES.md` section "Made with boxes and wires".

### Task 3: The board (mira_ui)

**Files:** Create `crates/mira_ui/src/texture_graph.rs`; Modify `crates/mira_ui/src/lib.rs`.

**Interfaces:**
- Produces: `TextureBoard` (Armature `App`) with `graph(&self) -> &TextureGraph`, `set_graph(&mut self, TextureGraph)`, `chosen(&self) -> Option<u32>`, `take_changed(&mut self) -> bool`, `add(&mut self, Op)`, `delete_chosen(&mut self)`, `set_input(&mut self, node, input, value)`, `set_op(&mut self, node, op)`; `Message` (`Pointer`, `Hold(HeldAt)`, `Release`, `Pan`); `HeldAt::{Node, Output, Input, Board}`.
- Behaviour: drag a box to move it; drag from an output dot to an input dot to wire them; drag a wired input away to unwire it; click a box to choose it; drag the empty board to pan. Previews redrawn at 48 texels after each change.
- [ ] Tests (driving messages, as `script_graph` tests do): `dragging_from_an_output_to_an_input_wires_them`, `dragging_a_wired_input_off_unwires_it`, `a_click_chooses_a_box`, `a_loop_is_not_drawn`.

### Task 4: The Textures panel (engine app)

**Files:** Modify `crates/mira_app/src/editor/mod.rs` (panel name `TEXTURES`, messages, state), `crates/mira_app/src/editor/panels.rs` (`textures_panel`). Docs: `docs/EDITOR.md` row.

- Bar: each graph file to choose, **New**, a name field, **Save**; buttons to add each box by family; **Delete**.
- Right column: lit preview (colour picture shaded with its heights), the chosen box's settings (sliders and choices), **Use on chosen** (sets the chosen entity's `mira.MadeOf` `what`, undoable) and **Put on a ball**.
- Each change registers the graph again under its name (`AssetServer::add_surface`), so what is made of it is made again.
- [ ] Test: `editing_a_graph_changes_what_is_made_of_it` (editor test driving messages: new graph, use on chosen, change a colour, the recipe differs).

### Task 5: Pictures, clip, builds, PR

- Screenshots and a clip of the panel on a headless screen (Xvfb, lavapipe); Windows `.exe` cross-built from Linux; Mac app from GitHub Actions; PR with pictures.
