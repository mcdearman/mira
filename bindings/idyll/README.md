# mira's Idyll bindings

These are mira's plugin interface for [Idyll](https://github.com/meadow-lang/idyll), mira's
scripting language: a package named `Mira` ([`Idyll.toml`](Idyll.toml),
[`src/Lib.idl`](src/Lib.idl)) written over Idyll's `Std.Ffi`. Each call is one slot of the
table of the engine's functions in [`include/mira.h`](../../include/mira.h), and the handles
it gives (a `Component`, an `Entity`, a `Mesh`, a `Sound` and the rest) have types of their
own where the header has numbers. They are the reference binding: the whole of `mira.h`, in
the language mira's games are written in. [docs/PLUGINS.md](../../docs/PLUGINS.md#in-idyll)
says how to write with them.

A script uses them as `use Mira as M`, exports `mira_plugin_load`, and exports one function
for each of its systems:

```
use Mira as M
use Mira (Stage, Term, Vec3)

@export
mira_plugin_load : (api : Int) -> (app : Int) -> Int32 ! Process
mira_plugin_load api app = M.load api app (\p ->
  let transform = M.lookupComponent p "mira.Transform" in
  M.addSystem p "drift" Stage.Update "drift" #[Term.Writes transform])

@export
drift : (s : Int) -> (user : Int) -> () ! Process
drift s user =
  let sys = M.system s user in
  let dt = M.deltaSeconds sys in
  M.forEach1 sys (\entity t -> case M.translation t of
    Vec3.Vec3 x y z -> M.setTranslation t (Vec3.Vec3 (x + dt) y z))
```

The bindings export the rest of what the engine looks for: `mira_plugin_abi_version`, and
`mira_idyll_run` and `mira_idyll_hook`, which the engine calls each system and each hook
through, so that one that fails is told of and the game goes on.

## How a script is built

A script is a `.idl` file in a game's folder. The engine builds it itself
([`src/plugin/scripts.rs`](../../src/plugin/scripts.rs)): it makes the script a package of its
own, with these bindings beside it as the package it depends on (they are carried inside the
engine, so a game's folder needs none of them), and runs `idyll build --release` on it, which
builds it into native code with Silo. Building needs Idyll (`MIRA_IDYLL`, or `idyll` on the
path), the Meadow runtimes that Idyll's programs are built and run on (Glade and Silo; Meadow
is needed only as that runtime), and clang on the path for Silo to link with. Idyll's README
installs Idyll and Meadow with meadowup, and
[`scripts/install-idyll.sh`](../../scripts/install-idyll.sh) fetches the nightly of each;
see [docs/PLUGINS.md](../../docs/PLUGINS.md#getting-idyll).

## How a plugin is built

[`build-plugin.sh`](build-plugin.sh) does the same as the engine, for a plugin kept as a
library rather than built from its source while the game runs:

```
bindings/idyll/build-plugin.sh <name> <Source.idl> <output directory>
```

It puts `lib<name>.so` (`.dylib` on macOS, `<name>.dll` on Windows) in the output directory.
The example plugins are built with it: [`plugins/swirl/build.sh`](../../plugins/swirl/build.sh)
and [`plugins/chase/build.sh`](../../plugins/chase/build.sh).

For a phone, [`scripts/idyll-for.sh`](../../scripts/idyll-for.sh) builds a script with these
bindings into a library for another system. Idyll cannot build for another system itself
yet, so it builds the script into Cut, and Meadow's Silo builds that for the phone
(`meadow cut --runtime silo --no-run --target <triple>`); see
[docs/ANDROID.md](../../docs/ANDROID.md) and [docs/IOS.md](../../docs/IOS.md).

## The counter

The counter, the smallest plugin that exercises what a binding needs
([docs/BINDINGS.md](../../docs/BINDINGS.md)), is written with these bindings as
`IDYLL_COUNTER` in [`src/plugin/tests.rs`](../../src/plugin/tests.rs), and steps, counts and
reloads as the C one does. The tests there also check that the furthest slot of the table
these bindings call is the one they ask the engine to have.
