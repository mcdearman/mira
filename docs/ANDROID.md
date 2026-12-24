# Android

The engine is built for Android (`aarch64-linux-android`) on every change, so nothing gets
written that a phone cannot have, and Tail Lights is packaged for one. What is here is what
it takes to build, the places where Android is not like a desktop, and what has been seen
on real phones.

## On real phones

| Phone | What was seen (October 2026) |
|---|---|
| Pixel 8 | Tail Lights plays. |
| Galaxy S26 | Tail Lights plays, with what is seen decided on the processor. With it decided on the graphics card, as on a desktop, only the background was drawn. |

So on a phone what is seen is decided on the processor (`MIRA_CULL=gpu` asks for the
card's way). The S26's graphics say they can draw indirectly from what a compute pass
listed and then draw nothing; why has not been looked into, nor which of the S26's two
kinds of graphics that phone had. The first package of all closed as it opened on both:
it lacked the C++ library its sound needs, which the package now carries.

## Starting a game

On Android a game is a library the system loads into an activity, and it begins at
`android_main`, which is handed that activity. The engine must be told of it before the app
is run: the window and the app's files come from it.

```rust
#[cfg(target_os = "android")]
#[no_mangle]
fn android_main(activity: mira::window::AndroidApp) {
    mira::window::started_in(activity);
    game().run().unwrap();
}
```

The game's crate is built as a `cdylib`, with the Android NDK's compilers for what is
written in C among the engine's dependencies (CI sets `CC_aarch64_linux_android`,
`CXX_aarch64_linux_android` and `AR_aarch64_linux_android` to the NDK's own; `cargo ndk`
and `cargo apk` do the same and make the package).

## A package to put on a phone

`android/tail_lights` is Tail Lights as an app: a small crate that takes the example's code
in and begins it from `android_main`. With the Android SDK and NDK and `cargo install
cargo-apk`:

```sh
CARGO_PROFILE_DEV_OPT_LEVEL=3 cargo apk build -p tail_lights_android
# target/debug/apk/tail-lights.apk; `cargo apk run` puts it on a phone that is plugged in
```

It is signed with the key for trying things, and built fast all the same, since a phone
crawls through the engine unoptimized. Without the tools, the "Android package" workflow
builds it on a runner and keeps the package (Actions, the run, `tail-lights-apk`). What the
game logs, and what a panic says, is in the phone's log: `adb logcat -s mira`.

## A game written as a script

On a desktop the engine builds a game's Idyll scripts itself while it runs. A phone cannot:
the script is built ahead of time, on a desktop or a runner, into a library the package
carries, and the app loads it where it is.

```sh
# Idyll, and the Meadow runtimes it builds on, from their releases: Meadow's carries the phones' runtimes.
sh scripts/install-idyll.sh "$HOME/idyll"           # says what to set: MIRA_IDYLL, MIRA_MEADOW
ANDROID_NDK_HOME=... MIRA_IDYLL=.../idyll MIRA_MEADOW=.../meadow \
    sh scripts/idyll-for.sh examples/retro_dunk/Dunk.idl aarch64-linux-android android/retro_dunk/libs/arm64-v8a
CARGO_PROFILE_DEV_OPT_LEVEL=3 cargo apk build -p retro_dunk_android
```

`scripts/idyll-for.sh` wraps the script in the package the engine would (mira's bindings
beside it) and builds it for the target in two steps. Idyll has no way yet to build for
another system, so it builds the script into Cut, the form Meadow's runtimes take a program
in, and `meadow cut --runtime silo --no-run --target <triple>` builds that Cut into the
phone's library with Silo, Meadow's native runtime. Meadow is here only as the runtime that
Idyll's programs run on; the script is Idyll. `android/retro_dunk` is the app: the engine, with
`app.load_bundled_plugin("libDunk.so")`, and cargo-apk's `runtime_libs` carries the
library for each processor. The Android workflow builds RetroDunk this way, and keeps the
package (`retro-dunk-apk`). Nine Greens (`android/nine_greens`, `libGreens.so`) is built the
same way, into `nine-greens-apk`: a putt is a finger held on the ball, dragged back and let go,
and a drag anywhere else turns the view.

## What is not as on a desktop

| | |
|---|---|
| Input | Fingers: see [INPUT.md](INPUT.md). Bind swipes and taps beside keys and the game is the same game. |
| Saved games | `SaveGames::for_game` keeps them among the app's own files, which the system keeps apart for each app. |
| Sound | Goes out through the system's own (AAudio, by way of Oboe), as it does through ALSA or WASAPI elsewhere. |
| Ray tracing | Used where the phone's graphics have it and gone without where they have not, as on any machine. |
| What is seen | Decided on the processor, not the graphics card: see above. |

## Put away and brought back

When an app is put away Android takes its window, and gives it another when it is brought
back. The engine lets go of the surface it draws on as the window goes, does not run the
game while it is away, and takes up a new surface when it is back; the device and all that
is on it stay as they were. This can be tried at a desk, on a running game:

```text
mira-debug window to=away
mira-debug window to=back
```

Away, frames are drawn off screen (a screenshot still works); back, they are shown again.

A phone may end an app that is away without another word, so a game is told as it goes,
in time to save what it must: one more frame is run as the app is put away, in which the
event `Lifecycle::PutAway` is heard and the signal `app.away` comes true (for rules, and
for scripts, which read it as any signal). That frame steps the fixed stages once, so a
game that saves there hears it too, and runs even a game that is paused (by a debugger or
an agent), which is paused again after. `Lifecycle::BroughtBack` is heard, and `app.away`
is false again, when it is back. `app.away` is a fact the engine tells, never one of the
game's rules, and a game that names a signal `app.away` itself keeps its own.

```rust
fn save_when_put_away(mut told: EventReader<Lifecycle>, saves: Res<SaveGames>, ...) {
    if told.read().any(|what| *what == Lifecycle::PutAway) {
        // write the save now: there may be no later
    }
}
```
Tried so on Windows, with Vulkan. Sound is held where it is while the app is away, and goes on when it is back.

## What there is not yet

- Why deciding what is seen on the graphics card draws nothing on a Galaxy S26.
- More phones tried than two, and anything but Tail Lights tried on one.
- Assets: a desktop game reads `res/` beside the program; in a package they are inside it.
- The editor and the interface crate, which need a clipboard a phone does not give.

A game on a phone linked out to a relay, for an agent elsewhere to work on while it is
played, is [LIVE_PHONE.md](LIVE_PHONE.md).

iOS is in [IOS.md](IOS.md).