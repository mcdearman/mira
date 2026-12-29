# Handoff: Urbs, the pixel-art Rome city builder (Mira)

- **Repo:** mcdearman/mira
- **Branch / PR:** `claude/rome-city-builder`, PR #216 (open, not merged).
- **Approved but not merged:** PR #216. Chris said "Merge it" on 2026-12-29 19:54 UTC. Master was merged into the branch (664b3aa); every check is green except two Mac jobs (`build (macos-latest, urbs-macos-apple-silicon)` and `check (macos-latest)`), which were cancelled waiting for a GitHub Mac runner. Re-run those, then merge. The merge was stopped for this handoff.
- **Task:** u7020a0c62eae0fd9c6ab1a412b044d21.

## What's done
- `examples/rome/Rome.idl`: the whole game in Idyll (style guide followed, `idyll fmt` and `idyll lint` clean). A 20 by 14 map of Rome (Tiber, hills, Campus Martius) and 14 buildings with neighbour effects (appeal, markets, water, roads). Economy of grain, denarii, iron and men; the castra (Campus Martius only) trains cohorts of 480 men, kept in the save for a later RTS screen. Sixteen chapters of real history, 60 BC to 44 BC, one per real day. Pixel art and sound are made in code, with its own 3x5 font.
- `examples/rome_app`: crate `urbs`, binary `Urbs`. `build.rs` embeds the built script given in `ROME_PLUGIN`, so it ships as one file.
- `android/rome`: the Android package (the `urbs` entry in `android-apk.yml`, green).
- `.github/workflows/rome.yml`: builds the Windows .exe and the Mac app, and plays the game on Linux under Xvfb for pictures (`scripts/rome-pictures.py`). It builds the script from a copy outside the checkout, to avoid Idyll's PascalCase folder rule.
- Rust test `rome_grows_a_city_from_its_script` (src/plugin/tests.rs); the rules' 7 `@test`s pass.
- Docs: `docs/ROME.md`, the plan in `docs/superpowers/plans/2026-12-28-rome-city-builder.md`, and a README entry.
- Pictures and a clip: /mnt/project-files/rome/.

## What's next
1. Merge #216 once the Mac jobs pass.
2. After combined PR #224 (which includes #215) lands, move Urbs onto #215's helpers: `M.dayNumber` instead of the saved-games clock hack (`clock`/`clockFrom` in Rome.idl), and optionally `M.writeText` and `M.screenSize`, to fit narrow windows.
3. Ideas: the RTS battle screen fed by the city's cohorts (Rank and File's line relief), fires, walkers.
4. Idyll bug found and passed on: `idyll test` runs no tests in a package with a path dependency. Test the rules by stripping the Mira half into a dependency-free package.

## How to test
- `cargo run --release --bin mira-play -- examples/rome` (needs Idyll, MIRA_IDYLL), or build Urbs: package with `mira-play <copy of examples/rome> --package DIR`, then `ROME_PLUGIN=DIR/plugins/librome.so cargo build --release -p urbs`.
- Signals: `rome.demo` true lays out a grown city (55 BC); `rome.days` N moves the calendar on.
- `cargo test -p mira rome_grows_a_city_from_its_script` (needs Idyll).
- A Windows .exe can't be cross-built on Linux: Silo only targets x86_64-pc-windows-msvc. Use the `urbs-windows` artifact.
