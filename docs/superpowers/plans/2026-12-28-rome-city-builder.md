# Urbs: a pixel-art Rome city builder — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A playable top-down pixel-art city builder of Rome from 60 BC to 44 BC, written in Idyll, whose city is the economy that a later RTS raises legions from.

**Architecture:** One Idyll script, `examples/rome/Rome.idl`, on Mira's flat path (unlit, orthographic camera straight down, a plane per sprite, `createImage` pictures made from code). The whole city lives in engine-kept `M.state` blocks (tiles, people, stocks), so the economy is plain arrays that a second screen (the RTS) can read on the same save. The script is laid out in sections: map, buildings table, economy tick, chapters (history), drawing, input.

**Tech Stack:** Idyll (nightly), Mira's Idyll bindings (`bindings/idyll`), `mira-play`.

**Spec:** Chris's ask (2026-12-28): "a pixel art rome city builder that could later morph into an rts", "Include real history in it. Aim for Caesar's time", plus the plan he said to start: the city is the economy from day one (grain, iron, men); each building changes what its neighbours do; one new building or event a day; later raiders, fought with units the city made.

## Global Constraints

- Idyll only (Mira's only scripting language); follow idyll-org/idyll `docs/STYLE.md`; `idyll fmt` clean.
- Art and sound made from code, original (no copied sprites).
- History must be right: every year, name and event in the chapters is checked against the sources below.
- Works with mouse and touch (`MouseLeft` and `Touch` bound to the same action).
- Outputs (pictures, clips, builds) go to `/mnt/project-files/rome/`.

## Design

### The map

20 by 14 tiles, a tile one metre, drawn 16 by 16 pixels. Rows of letters set the ground: `.` grass,
`~` the Tiber, `h` a hill (the Palatine, Capitoline, Aventine and their neighbours), `c` the Campus
Martius, outside the pomerium. Camera height 17 m, so the map leaves a column each side for the build
menu (left) and what is under the pointer (right), and a bar on top for the stocks.

### Stocks (the economy an army is raised from)

`denarii`, `grain`, `iron`, and `men` (a fifth of the plebs, the men who could be levied since
Marius took the landless). `cohorts` are trained at the castra: 480 men, 20 iron, 40 grain and 100
denarii each, the men leaving the city. Ten cohorts make a legion. This block is what the RTS reads.

### Buildings and their neighbours

| Kind | Cost | Rule |
|---|---|---|
| Via (road) | 2 | Every other building works only touching a road (4 sides) |
| Insula | 20 | Houses plebs: 100, 200, 350 by level. Level 2 needs a market within 2; level 3 also water within 2 and appeal 3 |
| Domus | 60 | Houses 20 nobles who pay 10 denarii a month; filled only at appeal 4 and fed |
| Ager (farm) | 15 | 8 grain a month, +4 beside the river, +2 beside a granary |
| Horreum (granary) | 40 | +300 storage |
| Macellum (market) | 40 | Feeds houses within 2 |
| Aedes (temple) | 60 | Appeal +2 within 2, +3 on a hill |
| Forum | 120 | Appeal +3 within 2, doubles the rent of houses within 2 |
| Aquaeductus | 10 | Carries water from the Tiber, tile to tile |
| Balneae (baths) | 80 | Appeal +3 within 2; needs water |
| Fullonica | 30 | 4 denarii a month; appeal −2 within 1; needs water |
| Fabrica | 40 | 1 iron a month; appeal −2 within 1 |
| Castra | 100 | Only on the Campus Martius; trains cohorts |
| Theatrum | 300 | Appeal +4 within 3 |

Appeal is the sum of the effects reaching a house. Workers: each workplace wants hands (40 a farm,
20 most others); output is scaled by how many of the jobs the plebs fill (two in five plebs work).
A month is two seconds. Plebs eat one grain a month each hundred; without grain, houses empty a tenth
a month. Rent: one denarius a month each hundred plebs.

### A day, a chapter

Each real day opens the next chapter, a year from 60 BC to 44 BC: a page of history, a building
unlocked or a rule changed. The day comes from the clock of the engine's saved games
(`savedGames`'s `saved_at`) until Mira's Idyll date binding lands; `today` is one function to swap.

| Day | Year | Chapter | Effect |
|---|---|---|---|
| 1 | 60 BC | Three men | Start: via, insula, ager, horreum, macellum, aedes |
| 2 | 59 BC | Caesar is consul | Lex Julia gives land: farms +25%; domus |
| 3 | 58 BC | Free grain | Lex Clodia: appeal +1 everywhere, grain eaten +25%; castra (Caesar raises legions for Gaul) |
| 4 | 57 BC | Grain runs short | Pompey given the grain supply: +300 grain; fabrica |
| 5 | 56 BC | Luca | Aquaeductus, balneae, fullonica |
| 6 | 55 BC | A theatre of stone | Theatrum |
| 7 | 54 BC | Julia dies | Forum (Caesar buys land for his own) |
| 8 | 53 BC | Carrhae | Crassus killed; a cohort lost if any |
| 9 | 52 BC | The Curia burns | One building in the middle burns; Alesia |
| 10 | 50 BC | Gaul is won | Veterans come home: +men |
| 11 | 49 BC | The Rubicon | Civil war: the legions are counted (the RTS's door) |
| 12 | 48 BC | Pharsalus | Pompey killed in Egypt |
| 13 | 47 BC | Veni, vidi, vici | Zela |
| 14 | 46 BC | Four triumphs | Forum of Caesar; dole roll cut from 320,000 to 150,000: grain eaten −25% |
| 15 | 45 BC | A new calendar | The Julian year begins 1 January |
| 16 | 44 BC | The Ides of March | The last page; the city plays on |

Sources: Suetonius, *Divus Julius* 20, 26, 39–41, 80–82; Plutarch, *Caesar*, *Pompey*, *Crassus*;
Cicero, *Ad Atticum* 4.16 (land for the Forum); Caesar, *De Bello Gallico* 1.10, 4.17–20, 7.89.

### The RTS's door

The castra turns the city's men, iron, grain and coin into cohorts kept in the state block. Chapter 11
counts them; a later screen fights with exactly those, and what it loses comes out of the city.

## Review Focus

- Placing on water or off the map: refused, nothing spent.
- Not enough denarii: refused, the price shown red.
- A save from an older version or a broken file: start a new city.
- A tap on the menu must not also place on the map.
- A phone in portrait: the map still fits (the camera is fitted to the width too).

## Tasks

### Task 1: Rules, as pure functions with tests
**Files:** Create `examples/rome/Rome.idl`; Test: `@test` blocks run with `idyll test`.
- [ ] Map rows, building table (`cost`, `reach`, `effect`, `needsWater`, `jobs`), `appealAt`, `levelFor`, `chapter`.
- [ ] Tests: appeal from a temple on a hill is 3 within 2 and 0 beyond; an insula with a market and no water is level 2; a castra off the Campus is refused; day 3 is chapter 3.

### Task 2: The city on screen
- [ ] Setup: pictures, ground, a sprite per tile, the menu, the stock bar; camera fitted to the window.
- [ ] Input: choose from the menu, place, bulldoze, the reach of the chosen building shown on the tiles.

### Task 3: The economy tick and saving
- [ ] A month every two seconds: water, roads, appeal, levels, people, grain, rent, iron, cohorts.
- [ ] Save to `city.txt` with `writeGameText`; read back at start.

### Task 4: Chapters
- [ ] The day from `savedGames`, the page shown when a chapter opens, its effect applied once.

### Task 5: Pictures, builds, PR
- [ ] Mac app workflow (artifact), Windows .exe cross-built, Android package entry; pictures on a virtual screen.
