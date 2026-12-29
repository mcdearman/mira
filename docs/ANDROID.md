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

A Pixel 11 Pro XL (December 2026) closed Parallax's first package as it opened. Its graphics are
PowerVR's, and others have had the same of that chip: its compiler ends the app at a compute shader
that looks at a picture, as the water's ripples were one
([Bevy 25788](https://github.com/bevyengine/bevy/issues/25788)), and at a shader that says it was written
in WGSL, as those of a build for debugging do. So on Android the water's pictures are drawn and not
computed (`Gpu::draws_pictures`), and shaders do not say what they were written in, which had closed the
emulator as well. With that it opened on one.

It then drew 6 frames a second there, or 15 at best. On the ringed world the land was 5.1 million
triangles, as many as suit a desk's 1080 lines, and each point of its rock was worked out from dozens of
layers of noise. What a phone is asked for is now in one place (`examples/parallax/src/quality.rs`;
`PARALLAX_PHONE=1` has it at a desk). Measured on a processor that draws, by `parallax bench-phone ansa`:

| | before | now |
|---|---|---|
| Triangles of land | 5,100,000 | 960,000 |
| Main pass | 808 ms | 175 ms |
| Shadows | 104 ms | 51 ms |
| Light shafts | 86 ms | none |

Beside that, `Sparing` has shaders leave out what costs more than it shows (`SPARE`), and has frames made
at a part of the window's size, which Android stretches over it for nothing. The game's own work on the
processor was some 3 ms of a frame. In the corner of the screen it says what the card and the processor
spend a frame on, so that a picture of the screen tells what to look at next.

The first such picture, from a Pixel 11 Pro XL aboard the ship, said 25 frames a second: 17 ms on the card
and some 39 on the processor. By the desk the whole scene was drawn twice a frame, once more for the
monitor's picture. A camera with a `ViewTarget` can now have `OneFrameIn(n)`, and draws one frame in so
many; the words over the picture are written only when they change, and laid over it in the frame's own
work, so that a frame is one submission to the driver and not three. The game tells Android how long its
frames take (`android/parallax/haste.rs`), which has it run the processor fast enough. How much each of
these gives on a phone is not measured yet.

A frame made smaller than the window has its own pixels: what is laid out over it is measured by
`gpu.config`'s width against the window's, or it comes out too large and off the edge.

So on a phone what is seen is decided on the processor (`MIRA_CULL=gpu` asks for the
card's way). The S26's graphics say they can draw indirectly from what a compute pass
listed and then draw nothing; why has not been looked into, nor which of the S26's two
kinds of graphics that phone had. The first package of all closed as it opened on both:
it lacked the C++ library its sound needs, which the package now carries.

An activity names the changes of the phone's settings that it bears (`config_changes` in its
`Cargo.toml`). For any other Android ends the activity and begins it again, and waits as it does for the
game's thread to stop, which it never does: the app stands still for good. Dark mode coming on was enough,
three times in three on an emulator, and a phone just set up does it as the app opens. Parallax names all
of them now, and bore it three times in three. The other games in `android/` name only the turning of the
screen, and are still to be changed.

### Where Parallax stands on a phone, and what is next

As of 29 December 2026 the last that a real phone said is 25 frames a second by the ship's desk (a Pixel
11 Pro XL), before the monitor was drawn less often and the words only when they change. Thirty everywhere
is the aim. What is next, in this order:

1. A picture of the phone's screen by the desk, and one in flight, with this build. The corner tells the
   card's work, and the processor's by waiting, sending, recording and other views.
2. If *sending* is what is long, the driver waits for the card there: fewer passes and points. If it is
   *recording*, fewer draws, which is what the shared mesh buffers on `claude/data-oriented` are for. If it
   is the card, the rock's shader and the water (`quality.rs` holds what a phone is asked for).
3. Every surface's pipeline is made as the game begins, and no frame is drawn meanwhile: about 5 s on an
   emulator, which is when Android asks whether to wait. They could be made on another thread.
4. `config_changes` for the other games in `android/`, as above.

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

`android/parallax` is Parallax in the same way, built by the "Parallax" workflow
(`parallax-android`) and tried on an emulator by `android/parallax/try.sh`. It is played with
thumbs (see [PARALLAX.md](PARALLAX.md)), and starts with the scene drawn at half size. Where it stops as
it is starting, it shows the phone's "share" sheet with a report of why (`report.rs`), at once or the next
time it is opened, and from then on asks less of the phone.

## A game written as a script

On a desktop the engine builds a game's Idyll scripts itself while it runs. A phone cannot:
the script is built ahead of time, on a desktop or a runner, into a library the package
carries, and the app loads it where it is.

```sh
# Idyll, and Silo, which builds its programs, from their releases.
sh scripts/install-idyll.sh "$HOME/idyll"           # says what to set: MIRA_IDYLL
ANDROID_NDK_HOME=... MIRA_IDYLL=.../idyll \
    sh scripts/idyll-for.sh examples/retro_dunk/Dunk.idl aarch64-linux-android android/retro_dunk/libs/arm64-v8a
CARGO_PROFILE_DEV_OPT_LEVEL=3 cargo apk build -p retro_dunk_android
```

`scripts/idyll-for.sh` wraps the script in the package the engine would (mira's bindings
beside it) and has `idyll build --release --target <triple>` build it into the phone's
library, with Silo. A program for a phone is linked with Silo's runtime for that phone, which
Silo's releases do not carry (they have only that of the system they run on), so
`scripts/silo-runtime.sh` builds it the first time, from Silo's sources at the commit of the
`silo` that is there, and puts it in `lib/<triple>/` beside it. That needs Rust, and takes a
minute or two. An Idyll from before December 2026 builds with Meadow, whose releases do carry
the phones' runtimes. `android/retro_dunk` is the app: the engine, with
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

iOS is in [IOS.md](IOS.md).