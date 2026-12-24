//! Mira Live on the desktop: the game to play, a line to ask the agent, and the panes the
//! agent opens beside the game. See `docs/LIVE_DESKTOP.md`.
//!
//! ```text
//! mira-live                       # the starter scene: a level to walk about in
//! mira-live examples/retro_dunk   # a game that is a folder of scripts
//! mira-live Chase.idl             # one script
//! mira-live level.json            # a scene saved from the engine app
//! mira-live --rehearsal           # a room with two actors to direct (docs/FILM.md)
//! ```

use std::path::{Path, PathBuf};

use mira::{plugin::cargo_library_path, prelude::*};

fn main() -> anyhow::Result<()> {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    if arguments.iter().any(|argument| argument == "--help" || argument == "-h") {
        println!("mira-live [--rehearsal] [scripts folder | Script.idl | scene.json | plugin]...");
        println!("Plays a Mira game beside an agent (Claude Code) that can open live panes. See docs/LIVE_DESKTOP.md.");
        return Ok(());
    }
    // Opened from the Finder, a Mac app starts in `/`, where the agent should not be at work:
    // it starts in the person's home folder instead. Paths given are taken as they were.
    let arguments: Vec<String> = arguments
        .into_iter()
        .map(|argument| match std::fs::canonicalize(&argument) {
            Ok(full) if !argument.starts_with('-') => full.to_string_lossy().into_owned(),
            _ => argument,
        })
        .collect();
    if std::env::current_dir().is_ok_and(|dir| dir == Path::new("/")) {
        if let Some(home) = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")) {
            let _ = std::env::set_current_dir(home);
        }
    }
    let rehearsing = arguments.iter().any(|argument| argument == "--rehearsal");
    let arguments: Vec<String> = arguments.into_iter().filter(|argument| argument != "--rehearsal").collect();
    let (scenes, plugins): (Vec<String>, Vec<String>) =
        arguments.into_iter().partition(|argument| argument.ends_with(".json"));
    let mut game = App::new();
    game.add_plugins(DefaultPlugins)
        .add_plugins(PhysicsPlugin)
        .add_plugins(mira_app::starter::StarterPlugin);
    if rehearsing {
        // The rehearsal room's actors are models from the engine's own folder of pictures.
        game.insert_resource(mira::asset_server::AssetServer::new(mira_app::rehearsal::assets_root()));
        game.add_systems(Stage::Startup, mira_app::rehearsal::scene);
    } else if let Some(scene) = scenes.first() {
        let scene = PathBuf::from(scene);
        game.add_systems(Stage::Startup, move |world: &mut World| {
            mira_app::editor::open_scene(world, &scene);
        });
    } else if plugins.is_empty() {
        game.add_systems(Stage::Startup, mira_app::starter::scene);
    }
    for plugin in &plugins {
        if Path::new(plugin).is_dir() {
            game.load_scripts(plugin)?;
        } else if plugin.ends_with(".idl") {
            game.load_script(plugin)?;
        } else {
            let path = if plugin.contains(['/', '\\', '.']) {
                PathBuf::from(plugin)
            } else {
                cargo_library_path(plugin)
            };
            game.load_native_plugin(&path)?;
        }
    }
    let live = if rehearsing { mira_app::live::rehearsal(game) } else { mira_app::live::app(game) };
    live.run()
        .map_err(|err| anyhow::anyhow!("{err}"))
}
