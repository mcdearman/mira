//! Pictures of fixed scenes, compared with the frames stored in `tests/frames`.
//!
//! Each scene is run as its own program with the window hidden, started paused and stepped
//! a set number of frames, so it is at the same moment every time; the frame drawn there is
//! compared with the stored one (`mira::render::frame_diff`).
//!
//! These need a graphics card, so they only run when asked:
//!
//! ```sh
//! MIRA_FRAME_TESTS=1 cargo test --test frames
//! MIRA_FRAME_TESTS=1 MIRA_UPDATE_FRAMES=1 cargo test --test frames   # store new frames
//! ```

use std::{
    io::{BufRead, BufReader, Write},
    net::{TcpListener, TcpStream},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

use mira::{
    reflect::{json, Value},
    render::frame_diff::{check_frame, Allowed},
};

/// A scene running as its own program, held still and told what to do over the debug
/// connection.
struct Scene {
    program: Child,
    address: String,
}

impl Scene {
    /// Starts one of the examples, hidden and paused at its first moment.
    fn start(example: &str) -> Scene {
        // Examples are built beside the tests' own programs, but not by asking for this
        // test alone: build the one wanted, so that what is drawn is the code as it is now.
        // This test's own program is in `deps`, beside the folder the examples are built into.
        let here = std::env::current_exe().expect("this program has a path");
        let beside = here.parent().expect("it is in a folder");
        // An example that is a folder of scripts is played by the player, which builds them.
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples").join(example);
        let scripts = !folder.join("main.rs").exists();
        let mut build = Command::new(env!("CARGO"));
        if scripts {
            build.args(["build", "--quiet", "-p", "mira_app", "--bin", "mira-play"]);
        } else {
            build.args(["build", "--quiet", "--example", example]);
        }
        build.current_dir(env!("CARGO_MANIFEST_DIR"));
        if beside
            .components()
            .any(|part| part.as_os_str() == "release")
        {
            build.arg("--release");
        }
        assert!(
            build.status().is_ok_and(|status| status.success()),
            "{example} did not build"
        );
        let program = if scripts { beside.with_file_name("mira-play") } else { beside.with_file_name("examples").join(example) };
        let port = TcpListener::bind("127.0.0.1:0")
            .and_then(|listener| listener.local_addr())
            .expect("a free port")
            .port();
        let address = format!("127.0.0.1:{port}");
        let mut run = Command::new(&program);
        if scripts {
            run.arg(&folder);
        }
        let child = run
            .env("MIRA_DEBUG", &address)
            .env("MIRA_HIDDEN", "1")
            .env("MIRA_PAUSED", "1")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap_or_else(|err| panic!("can't run {}: {err}", program.display()));
        let scene = Scene {
            program: child,
            address,
        };
        let started = Instant::now();
        while scene.ask(r#"{"cmd": "status"}"#).is_err() {
            assert!(
                started.elapsed() < Duration::from_secs(60),
                "{example} did not start"
            );
            std::thread::sleep(Duration::from_millis(100));
        }
        scene
    }

    fn ask(&self, request: &str) -> Result<Value, String> {
        let mut stream = TcpStream::connect(&self.address).map_err(|err| err.to_string())?;
        writeln!(stream, "{request}").map_err(|err| err.to_string())?;
        let mut line = String::new();
        BufReader::new(stream)
            .read_line(&mut line)
            .map_err(|err| err.to_string())?;
        let answer = json::parse(&line).map_err(|err| err.to_string())?;
        match (answer.field("ok"), answer.field("error")) {
            (Some(ok), _) => Ok(ok.clone()),
            (_, Some(Value::Text(error))) => Err(error.clone()),
            _ => Err(format!("an answer that is neither: {line}")),
        }
    }

    /// Steps the scene on by this many frames and returns the frame drawn there.
    fn frame_after(&self, frames: u32, into: &Path) -> image::RgbaImage {
        self.ask(&format!(r#"{{"cmd": "step", "frames": {frames}}}"#))
            .expect("stepping");
        let started = Instant::now();
        loop {
            let status = self.ask(r#"{"cmd": "status"}"#).expect("status");
            if status.field("stepping") == Some(&Value::Int(0)) {
                break;
            }
            assert!(
                started.elapsed() < Duration::from_secs(120),
                "still stepping"
            );
            std::thread::sleep(Duration::from_millis(50));
        }
        // A few more frames drawn of the same moment, for what is built up over frames
        // (anti-aliasing, shadows fading in) to settle.
        std::thread::sleep(Duration::from_millis(500));
        let _ = std::fs::remove_file(into);
        // A request is one line; a path written as Rust writes a string is one JSON reads.
        let request = format!(
            r#"{{"cmd": "screenshot", "path": {:?}}}"#,
            into.to_string_lossy()
        );
        self.ask(&request).expect("a screenshot");
        let started = Instant::now();
        loop {
            // The file appears a frame later, and is whole a moment after that.
            std::thread::sleep(Duration::from_millis(200));
            if let Ok(frame) = image::open(into) {
                return frame.to_rgba8();
            }
            assert!(
                started.elapsed() < Duration::from_secs(30),
                "no frame was saved to {}",
                into.display()
            );
        }
    }
}

impl Drop for Scene {
    fn drop(&mut self) {
        let _ = self.ask(r#"{"cmd": "quit"}"#);
        let _ = self.program.kill();
        let _ = self.program.wait();
    }
}

/// Whether these tests were asked for. Without a graphics card there is nothing to draw
/// with, so they don't run by themselves.
fn asked_for() -> bool {
    let asked = std::env::var("MIRA_FRAME_TESTS").is_ok_and(|asked| asked != "0");
    if !asked {
        eprintln!("skipped: set MIRA_FRAME_TESTS=1 on a machine with a graphics card");
    }
    asked
}

fn stored(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/frames")
        .join(format!("{name}.png"))
}

#[test]
fn the_sacred_sites_look_as_they_did() {
    if !asked_for() {
        return;
    }
    let scene = Scene::start("sacred_sites");
    let scratch = std::env::temp_dir().join(format!("mira-frame-{}.png", std::process::id()));
    // The opening, and five seconds on, when the scouts have walked.
    for (name, frames) in [("sacred_sites_start", 30), ("sacred_sites_later", 300)] {
        let frame = scene.frame_after(frames, &scratch);
        // The scene is a few small things on a wide field, so little may differ: a unit
        // gone, or a site the wrong colour, is a few dozen pixels of the small frame.
        let allowed = Allowed {
            differing: 0.0005,
            ..Allowed::default()
        };
        if let Err(why) = check_frame(&frame, &stored(name), allowed) {
            panic!("{name}: {why}");
        }
    }
    let _ = std::fs::remove_file(scratch);
}

/// A picture from a viewpoint of the agent's choosing is taken with a camera of its own: it
/// is the size asked for, shows something, and is not the window's view, which stays as it
/// was.
#[test]
fn a_picture_is_taken_from_any_viewpoint() {
    if !asked_for() {
        return;
    }
    let scene = Scene::start("sacred_sites");
    let scratch = std::env::temp_dir().join(format!("mira-frame-view-{}.png", std::process::id()));
    let before = scene.frame_after(30, &scratch);
    let from_above = std::env::temp_dir().join(format!("mira-frame-from-{}.png", std::process::id()));
    let _ = std::fs::remove_file(&from_above);
    let request = format!(
        r#"{{"cmd": "screenshot_from", "path": {:?}, "from": [40, 60, 40], "at": [0, 0, 0], "width": 320, "height": 180}}"#,
        from_above.to_string_lossy()
    );
    scene.ask(&request).expect("a picture from above");
    // Drawn a few frames first; the game is paused, and still draws.
    let started = Instant::now();
    let picture = loop {
        std::thread::sleep(Duration::from_millis(200));
        if let Ok(picture) = image::open(&from_above) {
            break picture.to_rgba8();
        }
        assert!(started.elapsed() < Duration::from_secs(30), "no picture was saved to {}", from_above.display());
    };
    assert_eq!(picture.dimensions(), (320, 180));
    let first = picture.get_pixel(0, 0);
    assert!(picture.pixels().any(|pixel| pixel != first), "a picture of something");
    // The window's own view is as it was: its size, not the picture's.
    let after = scene.frame_after(1, &scratch);
    assert_eq!(after.dimensions(), before.dimensions());
    let _ = std::fs::remove_file(&scratch);
    let _ = std::fs::remove_file(&from_above);
}

/// How many instances the card holds, once it has stopped at `wanted` or time is up.
fn instances(scene: &Scene, wanted: i64) -> i64 {
    let started = Instant::now();
    loop {
        let status = scene.ask(r#"{"cmd": "status"}"#).expect("status");
        let Some(Value::Int(now)) = status.field("instances") else {
            panic!("no count of instances: {status:?}");
        };
        if *now == wanted || started.elapsed() > Duration::from_secs(10) {
            return *now;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// What an entity draws is kept on the card from frame to frame, so the card has to hear
/// when an entity goes, or stops having a mesh to draw.
#[test]
fn what_the_card_holds_follows_the_entities() {
    if !asked_for() {
        return;
    }
    let scene = Scene::start("sacred_sites");
    let listed = scene.ask(r#"{"cmd": "entities", "with": "mira.Mesh3d"}"#).expect("the entities");
    let Some(Value::List(meshed)) = listed.field("entities") else {
        panic!("entities: {listed:?}");
    };
    let ids: Vec<i64> = meshed.iter().filter_map(|entity| entity.field("entity").and_then(Value::as_f64)).map(|id| id as i64).collect();
    let all = ids.len() as i64;
    assert!(all >= 3, "the scene has things to draw");
    // One instance for each entity with a mesh.
    assert_eq!(instances(&scene, all), all);

    // One despawned, and one that keeps living without its mesh.
    scene.ask(&format!(r#"{{"cmd": "despawn", "entity": {}}}"#, ids[0])).expect("despawning");
    assert_eq!(instances(&scene, all - 1), all - 1);
    scene.ask(&format!(r#"{{"cmd": "remove", "entity": {}, "component": "mira.Mesh3d"}}"#, ids[1])).expect("removing");
    assert_eq!(instances(&scene, all - 2), all - 2);
    // What is left is still drawn: the frame can still be taken.
    let scratch = std::env::temp_dir().join(format!("mira-frame-{}-left.png", std::process::id()));
    let frame = scene.frame_after(2, &scratch);
    assert!(frame.width() > 0);
    let _ = std::fs::remove_file(scratch);
}