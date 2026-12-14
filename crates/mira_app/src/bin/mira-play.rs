//! Plays a game that is a folder of scripts: nothing but the game, in a window.
//!
//! ```text
//! cargo run --bin mira-play -- plugins/chase
//! cargo run --bin mira-play -- examples/sacred_sites --headless        # no window at all
//! cargo run --bin mira-play -- examples/sacred_sites --rules my.rules  # its rules kept as text
//! ```
//!
//! Every script in the folder is built and loaded, and built again when it is saved, so the
//! game can be written while it is played. The engine app (`cargo run -- <folder>`) is the
//! same game with the tools around it.
//!
//! `--headless` runs the game with no window and nothing drawn, for a machine with no
//! screen or an agent that only wants its rules: it listens for the debug connection
//! (`MIRA_DEBUG`, or 127.0.0.1:7878) and runs until told to stop (`mira-debug quit`).
//! `--rules <file>` keeps the game's signal rules and that file the same (see
//! `docs/SIGNALS.md`).
//!
//! The game serves MCP itself, so an AI agent can see it and direct it as it runs: at
//! `MIRA_MCP` if that is set, else at 127.0.0.1:7880, else on a free port; the address is
//! printed. `--no-mcp` turns that off. See `docs/MCP.md`.
//!
//! `--package <folder>` makes the game something to give to someone: its scripts built once,
//! and this program, the built scripts and the game's files put in that folder, which plays
//! the game on a machine with no compiler (see `mira::package`). Build this program with
//! `--release` first, as the copy in the package is this one. Run with no folder, a copy of
//! this program plays the packaged game beside it.

use std::time::Duration;

use mira::{audio::SilentAudioPlugin, input::InputPlugin, prelude::*, time::TimePlugin, transform::TransformPlugin};

fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    let (mut folder, mut headless, mut rules, mut mcp, mut package) = (None, false, None, true, None);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--headless" => headless = true,
            "--no-mcp" => mcp = false,
            "--rules" => rules = Some(args.next().ok_or_else(|| anyhow::anyhow!("`--rules` is followed by the file to keep them in"))?),
            "--package" => package = Some(args.next().ok_or_else(|| anyhow::anyhow!("`--package` is followed by the folder to put the game in"))?),
            _ if folder.is_none() => folder = Some(arg),
            other => anyhow::bail!("not understood: `{other}` (a folder of scripts, `--headless`, `--rules <file>`, `--no-mcp`, `--package <folder>`)"),
        }
    }
    let Some(folder) = folder else {
        // A copy of this program in a packaged game plays that game.
        if let Some((place, manifest)) = mira::package::beside_program() {
            return play_package(&place, &manifest?);
        }
        anyhow::bail!("say which game to play: a folder of scripts, as `mira-play plugins/chase`");
    };
    if let Some(out) = package {
        let player = std::env::current_exe()?;
        let packaged = mira::package::package(std::path::Path::new(&folder), std::path::Path::new(&out), &player)?;
        println!(
            "{} is packaged in {out}: {} built script(s), {} other file(s). It plays with {}",
            packaged.manifest.title,
            packaged.manifest.plugins.len(),
            packaged.files,
            packaged.program.display()
        );
        if cfg!(debug_assertions) {
            println!("(this program is a debug build, and so is the copy in the package: for a package to give away, build mira-play with --release)");
        }
        return Ok(());
    }

    let mut game = App::new();
    if headless {
        // What a script may ask of the engine is all there, with no one to see or hear it.
        game.add_plugins(TimePlugin)
            .add_plugins(TransformPlugin)
            .add_plugins(InputPlugin)
            .add_plugins(SilentAudioPlugin)
            .init_resource::<Assets<Mesh>>()
            .init_resource::<Assets<Image>>();
    } else {
        game.insert_resource(WindowSettings { title: folder.clone(), ..Default::default() }).add_plugins(DefaultPlugins);
    }
    game.add_plugins(PhysicsPlugin);
    if mcp && game.mcp_address().is_none() {
        let wanted = std::env::var("MIRA_MCP").unwrap_or_else(|_| "127.0.0.1:7880".to_owned());
        // Another game may have the usual port; any free one will do.
        match game.serve_mcp(&wanted).or_else(|_| game.serve_mcp("127.0.0.1:0")) {
            Ok(address) => println!("agents can direct {folder} at http://{address}/mcp (claude mcp add --transport http mira http://{address}/mcp)"),
            Err(err) => eprintln!("MCP is not served: {err}"),
        }
    }
    if std::path::Path::new(&folder).is_dir() {
        match no_scripts(std::path::Path::new(&folder)) {
            Some(Unplayable::Rust(why)) => anyhow::bail!(why),
            Some(Unplayable::Empty(why)) => eprintln!("{why}"),
            None => {}
        }
        game.load_scripts(&folder)?;
    } else {
        game.load_script(&folder)?;
    }
    if let Some((script, said)) = game.script_problems().next() {
        anyhow::bail!("{} does not build:\n{said}", script.display());
    }
    if let Some(rules) = rules {
        // After a first frame, so that the rules the scripts define as they start are there
        // to be written if the file is not.
        game.update();
        game.signal_rules(rules);
    }
    if !headless {
        return game.run();
    }
    let address = match game.debugger_address() {
        Some(address) => address,
        None => game.listen_for_debugger(&std::env::var("MIRA_DEBUG").unwrap_or_else(|_| "127.0.0.1:7878".to_owned()))?,
    };
    println!("{folder} is running with no window; watch it with:");
    println!("  cargo run --bin mira-debug -- --at {address} watch");
    while !game.should_exit() {
        game.update();
        std::thread::sleep(Duration::from_millis(16));
    }
    Ok(())
}

/// What a folder with no scripts in it is, said for whoever ran the player.
#[derive(Debug, PartialEq)]
enum Unplayable {
    /// A game written in Rust (it has a `main.rs`), played with cargo: not played here, as
    /// the window would be empty.
    Rust(String),
    /// Nothing yet: played all the same, as an agent may write the first script into it
    /// while it runs (`mira_script_write` over MCP), but told of.
    Empty(String),
}

/// What is the matter with a folder that has no scripts in it, if it has none. A folder
/// beside it called `<name>_script` may be the same game as scripts, and is pointed to.
fn no_scripts(folder: &std::path::Path) -> Option<Unplayable> {
    let entries = std::fs::read_dir(folder).ok()?;
    let mut rust = false;
    for path in entries.flatten().map(|entry| entry.path()) {
        match path.extension().and_then(|ends| ends.to_str()) {
            Some("mw" | "hs") => return None,
            _ if path.file_name().is_some_and(|name| name == "main.rs") => rust = true,
            _ => {}
        }
    }
    let shown = folder.display();
    let name = folder.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    let mut why = if rust {
        format!("{shown} is a game written in Rust, not a folder of scripts: play it with `cargo run --release --example {name}`")
    } else {
        format!("there are no scripts (*.mw or *.hs) in {shown} yet, so the window will be empty until one is written there")
    };
    let scripts = folder.with_file_name(format!("{name}_script"));
    if !name.is_empty() && scripts.is_dir() {
        why += &format!("; {} is the same game as scripts, played with `mira-play {}`", scripts.display(), scripts.display());
    }
    Some(if rust { Unplayable::Rust(why) } else { Unplayable::Empty(why) })
}

/// Plays the packaged game in `place`: its plugins as they were built, its files read from
/// its folder. Nothing is built, reloaded or listened for, as befits a game given away;
/// `MIRA_DEBUG` and `MIRA_MCP` still open it to a debugger or an agent.
fn play_package(place: &std::path::Path, manifest: &mira::package::Manifest) -> anyhow::Result<()> {
    std::env::set_current_dir(place)?;
    let mut game = App::new();
    game.insert_resource(WindowSettings { title: manifest.title.clone(), ..Default::default() })
        .add_plugins(DefaultPlugins)
        .add_plugins(PhysicsPlugin);
    game.native_plugins().hot_reload = false;
    game.load_package(place, manifest)?;
    game.run()
}

#[cfg(test)]
mod tests {
    use super::{no_scripts, Unplayable};

    fn folder(name: &str, files: &[&str]) -> std::path::PathBuf {
        let place = std::env::temp_dir().join(format!("mira-play-{}-{name}", std::process::id())).join(name);
        let _ = std::fs::remove_dir_all(&place);
        std::fs::create_dir_all(&place).unwrap();
        for file in files {
            std::fs::write(place.join(file), "").unwrap();
        }
        place
    }

    #[test]
    fn a_folder_of_scripts_is_played() {
        assert_eq!(no_scripts(&folder("meadow", &["Game.mw", "notes.txt"])), None);
        assert_eq!(no_scripts(&folder("haskell", &["Game.hs"])), None);
    }

    #[test]
    fn a_rust_example_is_sent_to_cargo_and_to_its_scripts() {
        let rust = folder("racer", &["main.rs", "art.rs"]);
        std::fs::create_dir_all(rust.with_file_name("racer_script")).unwrap();
        let Some(Unplayable::Rust(why)) = no_scripts(&rust) else { panic!("a Rust example is not played") };
        assert!(why.contains("cargo run --release --example racer"), "{why}");
        assert!(why.contains("racer_script"), "{why}");
    }

    #[test]
    fn a_folder_with_nothing_yet_is_played_and_told_of() {
        let Some(Unplayable::Empty(why)) = no_scripts(&folder("empty", &["readme.md"])) else { panic!("an empty folder is played, with a word") };
        assert!(why.contains("no scripts"), "{why}");
        assert!(!why.contains("cargo"), "{why}");
    }
}
