# Live Wire

A small tower defense, written as one script: [`examples/live_wire/LiveWire.idl`](../examples/live_wire/LiveWire.idl).

```sh
cargo run --release --bin mira-play -- examples/live_wire
```

You run wires from a light bulb to power turrets, and the bugs crawl back in along those same
wires, from every dead end. More firepower means more ways in.

- **Wiring:** drag from the bulb, or from a powered turret at a dead end, to a turret. A wire
  costs its length, can't cross another or pass through a turret, and a line from the bulb holds
  four turrets at most, which share its power.
- **Waves:** each brings three and three more for each wave, and more again for each dead end.
  Space (or the button) starts one; S changes the speed, N makes a new map, R tries the same one
  again.
- **Cutting:** between waves a wire tapped is taken back for all it cost. In a wave it is cut:
  the bugs on it and past it fall, but it is lost, with everything it powered.
- Ten waves win; after them it goes on, harder. The furthest wave reached is kept.

## Ported, not rewritten

The rules are a web demo's, ported step for step: the map from its seed with the same random
numbers (mulberry32), the same order of every step, and the arithmetic as JavaScript does it:
`Math.hypot` as V8 works it out, `Math.round` rounding halves up, `1.12 ** k` from V8's own
answers (Std's `pow` differs in the last bit), and stable sorts. `examples/live_wire/golden.json`
is one game the demo recorded: seed 42, a sixtieth of a second a step, five waves of the
cheapest wires and one cut. The engine's test `live_wire_plays_the_recorded_game` has the script
play it again (`livewire.check`) and holds every wire, bug, kill and coin to it; the port also
matched the demo exactly on thirty other seeds, played twelve waves each.

The rules run in steps of exactly a sixtieth of a second however long a frame is, so a game
plays the same on any machine.

## How it is drawn

Everything seen and heard is made in the script: the pictures from code (white, for a sprite's
colour to tint), the letters from the bindings' font ([PLUGINS.md](PLUGINS.md#text-in-idyll)),
and the sounds sample by sample. The board is a pool of sprites lying flat under a camera
looking straight down ([FLAT.md](FLAT.md)); each frame the script works out every sprite it
wants and moves or recolours only those that changed, so a frame of the script costs a few
milliseconds. What the game keeps between frames is in blocks the engine holds, so it carries on
after the script is built again.

## Signals

`livewire.autoplay` plays it with the cheapest wires, a wave as soon as one may start, and a new
map at the end. The game says `livewire.phase` (0 building, 1 a wave, 2 lost, 3 won), `wave`,
`hp`, `wire`, `kills`, `wires`, `games`, `best` and `seed`.

## To play elsewhere

The Live Wire workflow packages it for Windows and for Macs with Apple's chips: mira-play, the
built script and what to load, in a folder (a `.app` on a Mac), kept to download.
