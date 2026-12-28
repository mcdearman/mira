# Urbs

Rome in the years of Julius Caesar, built a street at a time, in pixels, seen from above. A
city builder whose city is the economy an army comes from, so that a battle screen can be
added later that fights with what the city made.

```sh
cargo run --release --bin mira-play -- examples/rome     # the script, built as it starts (needs Idyll)
cargo run --release -p urbs                               # the same, as the program given away
```

The whole game is one Idyll script, [`examples/rome/Rome.idl`](../examples/rome/Rome.idl):
the rules, the sixteen years of history, every picture (worked out pixel by pixel) and every
sound. `examples/rome_app` is the program that carries it, built ahead of time, inside it
(`ROME_PLUGIN`), as one file for Windows and the Mac; `android/rome` is the same for a phone.

## Playing

Tap a building on the left, then a tile; hold and drag to lay a line of roads or of an
aqueduct. Right click or Escape puts the building down. The panel on the right says what the
tile pointed at is and does, why a building can't go there, and what the city's army is.
While a building is in hand, the tiles it would reach are marked: green where it helps, red
where it harms.

## The rules

Every building but a road or an aqueduct works only touching a road. A month is two seconds.

| Building | Cost | What it does |
|---|---|---|
| Via | 2 | A road |
| Insula | 20 | Flats for the plebs: 100 people, 200 when a market is within 2, 350 with water and appeal 3 too |
| Domus | 60 | 20 nobles, who pay 10 denarii a month, once fed and at appeal 4; 40 with water and appeal 6 |
| Ager | 15 | 8 grain a month, +4 beside the Tiber, +2 beside a granary |
| Horreum | 40 | Keeps 300 more grain |
| Macellum | 40 | Feeds the houses within 2 |
| Aedes | 60 | Appeal +2 within 2, +3 on a hill |
| Forum | 120 | Appeal +3 within 2, and the rents there doubled |
| Aquaeductus | 10 | Carries the Tiber, tile to tile; water reaches 2 tiles from it |
| Balneae | 80 | Appeal +3 within 2; needs water |
| Fullonica | 30 | 4 denarii a month; appeal -2 beside it; needs water |
| Fabrica | 40 | 1 iron a month; appeal -2 beside it |
| Castra | 100 | Trains cohorts; only on the Campus Martius |
| Theatrum | 300 | Appeal +4 within 3 |

A house's appeal is the sum of what the working buildings that reach it give and take. People
move in toward the room a house has, and a tenth leave in a month without grain. The city eats
a grain a month for each fifty people, and pays a denarius for each fifty plebs. Two in five of
the plebs work: with fewer hands than jobs, farms, laundries and forges make less.

## The army

The men who could be levied are a fifth of the plebs (since Marius took the landless into the
legions), less those already under arms. The castra trains one cohort at a time, over six
months, from 480 men, 20 iron, 40 grain and 100 denarii; ten cohorts are a legion. The cohorts
are kept with the city, in the same state block and the same save, so a battle screen reads
them as they are and what it loses comes out of the city.

## A year a day

Each real day opens the next year, its page of history, and what came with it. The day is
read from the clock of the engine's own saved games: the game saves a slot called `clock`
as it starts and reads back when it was made (`savedGames`'s `saved_at`), until Mira's Idyll
API has a date of its own; `clock` in the script is the one place to change then.

| Day | Year | | What comes with it |
|---|---|---|---|
| 1 | 60 BC | Three men | Pompey, Crassus and Caesar's pact. Roads, insulae, farms, granaries, markets, temples |
| 2 | 59 BC | Caesar is consul | The Lex Julia gives land: farms grow a quarter more. The forum and the domus |
| 3 | 58 BC | Free grain | Clodius makes the dole free: +1 appeal everywhere, a quarter more grain eaten. Caesar raises legions for Gaul: the castra |
| 4 | 57 BC | Grain runs short | Pompey is given the grain supply: +300 grain. The fabrica |
| 5 | 56 BC | The meeting at Luca | Aqueducts, baths and the fullonica |
| 6 | 55 BC | A theatre of stone | Pompey's theatre on the Campus Martius; the Rhine bridged, Britain reached. The theatrum |
| 7 | 54 BC | Julia dies | Caesar buys land for his forum with Gallic gold: +300 denarii |
| 8 | 53 BC | Carrhae | Crassus killed by the Parthians: a cohort lost |
| 9 | 52 BC | The senate house burns | Clodius killed; the Curia burned as his pyre; Alesia. A building near the middle burns |
| 10 | 50 BC | Gaul is won | |
| 11 | 49 BC | The Rubicon | Civil war |
| 12 | 48 BC | Pharsalus | Pompey killed in Egypt |
| 13 | 47 BC | Veni, vidi, vici | Zela |
| 14 | 46 BC | Four triumphs | The Forum of Caesar; the grain roll cut from 320,000 to 150,000: back to plain eating |
| 15 | 45 BC | A new calendar | The Julian year |
| 16 | 44 BC | The Ides of March | The last page; the city plays on |

Sources: Suetonius, *Divus Julius* 20, 26, 39–41, 44, 80–82; Plutarch's *Caesar*, *Pompey*,
*Crassus* and *Cicero*; Caesar, *De Bello Gallico* 1.10, 4.17–36, 7.89; Cicero, *Ad Atticum*
4.16. The art is the game's own.

## Signals

`rome.days` (a number) moves the calendar on so many days; `rome.demo` true lays out a city
already grown, in 55 BC. What the city has come to is told as it changes: `rome.plebs`,
`rome.denarii`, `rome.grain`, `rome.cohorts`, `rome.chapter`, `rome.page` (the page open, 0
none), `rome.months` and `rome.today` (days since 1970).

## Builds

The `Urbs` workflow builds the program for Windows (`urbs-windows`, `Urbs.exe`) and for the
Mac on Apple silicon (`urbs-macos-apple-silicon`, an app signed ad hoc, not by Apple: the Mac
refuses it once; then System Settings, Privacy & Security, Open Anyway, or
`xattr -dr com.apple.quarantine Urbs.app`). On Linux it plays the game on a virtual display
for pictures and a clip (`urbs-linux`). The Android package is the `Android package`
workflow's `urbs`.

## What there is not yet

- The battle screen: the cohorts are counted and kept, and wait for it.
- A window that is narrower than 16 by 9 cuts off the panels' edges: the camera is fitted to
  the window's height.
- Fires, disease and crime; walkers in the streets.
