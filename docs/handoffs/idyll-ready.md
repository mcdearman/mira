# Handoff: Idyll ready for building Mira games

Task u7a98c3ebaba85a8eee2d2529c2bb6bc6 (thread cmsg_01Lb6JsQVKytnphX2UjYrHhf9Y7KB5xt2BbhnuLUnTdh68). Written 2026-12-29 ~23:59 UTC.

## Repo, branches, PRs
- Repo: mcdearman/mira.
- PR 215, branch `claude/idyll-game-api`: the Idyll game API work. Chris approved merging it (Dec 28 23:04, "Yes to both").
- PR 224, branch `claude/merge-train`: master (at 6a8892d) + 215 + 217 (texture nodes) + 218 (2D/3D modes) + 210 (Field Trip fixes), merged in that order with no conflicts, plus one commit running `idyll fmt` on 218's `setSprite`. Chris chose "Combine them" (Dec 29 19:53), so merging 224 is approved and lands all four; 210, 215, 217 and 218 are all approved and NOT merged.
- State of 224 at handoff: every required check passed (check ubuntu, check macos, miri) and the rest are green except Mac/iOS packaging jobs GitHub cancelled for lack of a runner. It is now BEHIND master (PRs 221 and 225 and maybe 216 merged since), and master requires branches to be up to date. Next: merge origin/master into `claude/merge-train`, let the checks run once more, then merge 224 (merge commit, not squash; auto-merge is off in this repo). Not merged, per the handoff stop.
- After 224 lands, tell the threads for 210, 217, 218, Urbs (216 follow-up) and Live Wire (PR 220, which should be based on 215; PR 219 duplicated the font/date and closing it is Chris's call).

## What's done (in 215, so in 224)
- Two new plugin table slots in include/mira.h (+ crates/mira_plugin sys.rs and lib.rs wrappers, src/plugin/api.rs): 90 `wall_clock` (ms since 1970 UTC, writes local UTC offset in minutes; tests set it with the `mira::plugin::WallClock` resource; chrono gives the local offset) and 91 `screen_size` (width, height in px, scale). `lastSlot = 91` in the bindings.
- Idyll bindings (bindings/idyll/src/Lib.idl): `wallClock`, `localTime` (Std.Time DateTime), `dayNumber`, `dateText`, `screenSize`, `screenAspect`; a 5x8 pixel font (capitals 7 rows + descender row), `writeText sys transform look at words` (flat on the XZ plane, `\n` breaks, returns a parent entity for `despawnTree`), `textLook`, `aligned`, `textWidth`, `textHeight`, `wrapText`, `letterImage`, `letterColumns`, `letterRows`. Each letter is a 24x36 smooth picture (4 texels a font pixel, 2 clear all round) covering 6x9 font px. The first commit ran today's `idyll fmt` over all of Lib.idl.
- Engine: a picture made again by name with identical pixels is not re-uploaded (src/plugin/system.rs).
- Engine: a script's package folder is now `Script<Name>` (PascalCase) because Idyll nightly 2026-12-27 refuses non-PascalCase package folders inside a git repo; games run from a mira checkout failed to build before this.
- Boxed In (examples/boxed_in/BoxedIn.idl): a 7x9 puzzle written in Idyll using all of the above (daily puzzle with one try, best score, swipes/keys, tones). android/boxed_in packages it; android-apk.yml has it in the Idyll-game matrix.
- Android emulator: the Idyll-game emulator job uses `-gpu guest` (with `swiftshader_indirect` the emulator died on Retro Dunk's first frame). `android/try-on-emulator.sh <apk> <id> play` taps and swipes, saves tried-played.png and prints it base64 into the log (artifact blobs can't be fetched from the cloud box).
- Tests: `an_idyll_script_writes_words_and_reads_the_clock_on_the_wall_and_the_screen`, `boxed_in_plays_itself_from_its_script` (also checks the camera survives redraws) in src/plugin/tests.rs.
- Pictures: /mnt/project-files/idyll-games/ (Android emulator + three desktop shots).
- Idyll bugs passed to the idyll channel (on Chris's yes): `idyll test` finds no tests with a path dependency; `otherwise` as a parameter shadows the guard keyword; `++` on lists gives a String error with no hint; PascalCase-folder rule. NOT passed yet (Chris not asked): `F.sqrt` not correctly rounded and `F.pow` differs from JavaScript (from the Live Wire thread).

## What's next
- Land 224 as above.
- Gaps still open: networking (Phase 9 in docs/PARITY.md; blocks the shared ball and Border Dispute ideas), no Idyll game run on a real phone yet (Chris has a Pixel 11 Pro XL), a share/clipboard binding for daily results, `textLayout` if a game wants to draw its own letters.
- Sharp edge documented in Lib.idl: a zeroed state block reads as entity 0, a real entity (usually the camera).

## How to test
- Idyll: `scripts/install-idyll.sh <dir>` (nightly), then `MIRA_IDYLL=<dir>/idyll/idyll`. Run `idyll fmt --check bindings/idyll/src/Lib.idl examples/boxed_in/BoxedIn.idl`.
- Linux packages on a fresh cloud box: libasound2-dev, libudev-dev (build), mesa-vulkan-drivers + libxkbcommon-x11-0 + xvfb (window/screenshots). Chris approved these for this thread only.
- `MIRA_IDYLL=... MIRA_REQUIRE_IDYLL=1 cargo test --workspace` (passed locally on 224's head 54697fe), `cargo clippy --workspace --all-targets -- -D warnings`.
- Play: `cargo run --release --bin mira-play -- examples/boxed_in` (Space plays, T today's, arrows/WASD or swipes). Headless screenshots: run under `Xvfb :99`, then the MCP tool `mira_screenshot` at http://127.0.0.1:7880/mcp; set signal `boxed.autoplay` to 1 to have it play itself.
- Android: the android-apk workflow's `boxed-in` job builds the APK and tries it on an emulator.
