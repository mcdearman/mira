# Mira Live on the desktop

Mira Live is a game to play while an agent works on it. `mira-live` is the desktop window:
the game fills it, a strip along the top pauses it, steps it a frame and goes back two
seconds, and a line along the bottom asks the agent. Down the right are the **panes** the
agent opens: live views of what it wants you to see, which the game itself reads again every
frame, so they move as you play.

```sh
cargo run --release -p mira_app --bin mira-live                        # the starter scene
cargo run --release -p mira_app --bin mira-live -- examples/retro_dunk # a game of scripts
```

It takes what the engine app takes: a folder of scripts, one script (`Chase.idl`), a scene
saved from the engine app (`level.json`), or a plugin.

## The agent

The line at the bottom asks Claude Code, run on this machine as the engine app runs it
([EDITOR.md](EDITOR.md#the-agent)): found at `MIRA_AGENT`, else `~/.local/bin/claude`, else
`claude` on the path, and given the game's own tools (`mira_*`, see [MCP.md](MCP.md)) and
told about panes. What it says is shut down to its last line over the line you type in;
the arrow beside Stop opens all of it, with each tool it used. When it wants to do
something that needs your yes, the question opens there with Allow and Refuse.

Any other agent can work on the same game, panes too: the plug button on the strip puts the
`claude mcp add` command for this game (its address and token) in the conversation, and
`mira-live` prints it as it starts. A phone, or an agent elsewhere, reaches a game through
a relay ([LIVE_PHONE.md](LIVE_PHONE.md)); panes are tools like any other, so they pass
through it as they are.

## Panes

An agent opens a pane with `mira_pane_open`, changes it with `mira_pane_update`, closes it
with `mira_pane_close`, and reads what each shows now with `mira_panes`. A pane says *where*
its values come from, never the values: the game reads them after every frame, paused or
not (`src/panes.rs`).

| Kind | Shows | Given |
| --- | --- | --- |
| `watch` | rows of a label and a value | `rows`: each a `label` and where it is read from |
| `plot` | one number over time, its latest value large | `source`, `history` (samples kept, 300) |
| `table` | the entities with a component, a row each | `with`, `columns` (`component` and `path`, or `path` `"name"` / `"entity"`) |
| `text` | Markdown the agent writes | `text`; `append` adds a line |
| `view` | the scene from a camera of the pane's own | `from` and `at`; or `follow` an entity, `from`/`at` then offsets from it; `top_down` metres for a map straight down; `width`, `height` |

A value is read from a `component` of an `entity` (its number) or a `named` one (its
`mira.Name`), a `resource`, a `signal`, or a `stat` (`frame`, `fps`, `frame_ms`, `seconds`,
`paused`, `entities`), with a `path` into it (`translation.1`). One that can't be read says
why in its place. Give a pane an `id` and opening it again replaces it. Twelve panes at
most; forty rows.

```json
{"kind": "watch", "id": "player", "title": "Player", "rows": [
  {"label": "position", "named": "Player", "component": "mira.Transform", "path": "translation"},
  {"label": "frame rate", "stat": "fps"}]}
{"kind": "view", "id": "map", "title": "Map", "follow": "Player", "from": [0, 30, 0.01], "at": [0, 0, 0], "top_down": 28}
```

The × on a pane closes it; `mira_panes` tells the agent which you closed. The arrow folds
it down to its title.

Where Claude Code isn't installed or signed in, `MIRA_AGENT=scripts/live-stand-in-agent.py`
answers the line at the bottom instead: asked about the player, it opens panes on them.
`scripts/live-desktop-demo.py` plays an agent's part (it opens the panes above and walks
the player about), for trying the window without one, and for the "Mira Live desktop"
workflow.

## A rehearsal

`mira-live --rehearsal` opens a room with two actors to direct: notes typed to an actor by
name ("Marcus, more hesitant, cross to the window") go to that actor, at once to the engine
and then to an agent playing them, and `action`, `cut` and `playback` record and replay takes.
See [FILM.md](FILM.md).

## Getting it on a Mac

The "Mira Live desktop" workflow builds `mira-live` for macOS on Apple silicon (as `Mira
Live.app`, signed ad hoc), Windows and Linux on every pull request that touches the engine,
and keeps each to download from the run's page (`mira-live-macos-apple-silicon` and so on).
It then plays it on a virtual display with the demo above and keeps pictures of the window
(`mira-live-desktop-pictures`).

A downloaded app is quarantined by macOS, and this one isn't notarized, so the first time:

```sh
unzip mira-live-macos-apple-silicon.zip
xattr -dr com.apple.quarantine "Mira Live.app"
open "Mira Live.app"
```

Or build it there: `cargo run --release -p mira_app --bin mira-live`. Opened from the
Finder it starts in your home folder, which is where the agent works.

## What isn't here yet

- Panes are placed by the window, one column; an agent can't yet say where, or how big.
- A pane can't yet be dragged out, or kept after the window closes.
- The link to a relay ([LIVE_PHONE.md](LIVE_PHONE.md)) is in the phone work, not here yet.
