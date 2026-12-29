# Data-oriented Mira, under the same API

Games keep writing systems, queries, components and signals as they do now. What changes is
how the engine keeps that data and walks it each frame: in dense arrays indexed by number,
touched only where something changed, and sent to the card in fewer, smaller bytes.

## Where a frame goes today (29 Dec 2026)

Measured on a 4-core cloud machine with software drawing (lavapipe), so the card's figures are
slow in absolute terms; what matters is the split.

**Parallax** (branch `claude/parallax-android`, `parallax bench-phone`, 1440x810):

| | Phone quality, drawn at 50% | Desk quality, 100% |
|---|---|---|
| The card | main 194, shadows 60, blend over time 38, post 35 ms | main 1071, light shafts 148, shadows 96 ms |
| The engine's own work | update 3.6, last 1.7, preupdate 1.5, extract 0.2 ms | about the same |
| Land | 1.0 M triangles, 442 pieces | 5.1 M triangles |
| Things | about 520 | about 590 |

- The engine's own work is about 5 ms of a frame; the card is over 95 % of it.
- The main pass at phone quality, by scale: 101 ms at 25 %, 194 at 50 %, 414 at 100 %. About 80
  ms of it does not shrink with the picture (the land's triangles), and neither do the shadows,
  the blend over time or post, which run at the window's size. At 50 %, two thirds of the card's
  time is not pixels.

**Many things** (`examples/instances`, 100,000 things, a tenth moving, rays and shadows off):

| Stage | Moving | At rest |
|---|---|---|
| Update | 1.7 ms | 0.0 |
| PostUpdate (transforms) | 2.0 ms | 0.8 |
| Extract (instances brought up to date) | 5.1 ms | 1.1 |
| Prepare | 2.4 ms | 0.2 |
| All the engine's work | **11.2 ms** | 2.1 ms |

A phone's processor is two to three times slower, so 25 to 35 ms: a whole frame's budget at 30
a second. Sampled (samply) over those frames, the time is in:

- `sync_instances`, 40 %: a `HashMap<Entity, Vec<u32>>` hashed with SipHash for every moved
  entity (`instances.rs`), seven `Changed` scans that walk every entity whether it changed or
  not, sorting the touched entities, and `contains_entity` taking a lock each call.
- `propagate_transforms`, 10 %.
- Allocation and copying, 15 % between them: lists made and grown every frame.

At rest the 2.1 ms is nearly all `Changed` scans: change detection costs as much for 100,000
still things as it would to look at each one.

**Not measured yet:** a real phone. No emulator runs here (no virtualisation), and GitHub's
emulator draws in software too. Parallax's next phone build writes the card's and processor's
times in the corner of the screen; a screenshot of it settles the phone's own split.

## The plan, biggest gain first

Two tracks. The engine's track is what games with many things need; the card's track is what
Parallax on a phone needs.

### The engine (processor)

1. **Instances in dense tables.** Each entity's instances found by the entity's index in a
   `Vec`, not by hashing it; the card's copy written from a list of what changed. Expected:
   Extract 5.1 ms to about 1.5 at 100,000 things with a tenth moving.
2. **Change lists, not change scans.** Each component's storage keeps the dense indices written
   since a reader last asked, so `Changed<T>` costs what changed, not what exists. `Mut` marks a
   change only when written to. Expected: the 2.1 ms at rest to near nothing; every system that
   filters on `Changed` gains.
3. **Transforms by depth.** Roots and children kept in an order where a parent comes before its
   children, so propagation is one pass over an array with no stack, sort or lookups, and only
   over what moved.
4. **Lookups without hashing or locks.** Components get dense numbers once, and storages are
   found by that number; a query works out its access once, not on every `world.query()`;
   `Query::get` and `contains_entity` stop taking the entity lock.
5. **Then, if the measurements still ask for it,** keep an entity's commonly read components
   together (tables by archetype). This is the large rewrite, and 1 to 4 may make it
   unnecessary. Decided only after they are measured.

Signals (`signal.rs`) are already small; their names are turned into numbers once instead of
looked up each frame, as part of 4.

### The card (compact data on the graphics side)

1. **Smaller vertices.** 44 bytes to 20: positions as they are, normals and tangents packed into
   32 bits each, texture coordinates in half floats. On a phone's tiled graphics every vertex is
   read twice (once to sort it into tiles), so the land and its shadows are read in less than
   half the bytes.
2. **One land mesh, many pieces.** Every ground piece is the same 65 by 65 grid: one shared index
   buffer, heights in a texture, each piece an instance. Draw calls for land go from one per
   piece per pass (five passes) to one per pass.
3. **Shadows on a phone:** two cascades, not four, and the land drawn coarser into them.
4. **The blend over time and post at lower precision** (11-11-10 bit colour, not 16-bit floats)
   and in fewer passes, since a phone pays for every full-screen read and write.
5. **The card decides what is seen on phones** that draw it right, tried device by device,
   instead of off on every phone.

Parallax's own phone settings (lower shadows, no screen tracing, less grass, coarser land, the
scene down to 36 %) are on `claude/parallax-android` and stay with that game.

## What stays the same

`Query`, `Res`, `Commands`, `Changed`, `Added`, systems, plugins and signals keep their names
and meaning. Where the engine's tests or a game's behaviour would change, that change is named
in the pull request that makes it.
