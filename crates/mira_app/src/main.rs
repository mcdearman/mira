//! mira, the engine app: a window, built with Neo, in which a game is shown, looked into and
//! changed while it runs.
//!
//! ```text
//! cargo run                         # the app, on a small scene to start from
//! cargo run -- plugins/chase        # the app, on a game that is a folder of scripts
//! cargo run -- chase scoreboard     # the app, on a game made of plugins built already
//! cargo run -- level.json           # the app, on a scene saved from it (Save writes there)
//! cargo run -- new my_game --2d     # a new 2D game in a folder (or --3d), to open with:
//! cargo run -- my_game              # the app, on a game made with `new`: its scene and scripts
//! ```
//!
//! An argument is a folder of scripts or one script (`Chase.idl`), which the app builds and
//! keeps built: save a script while the app is open and the game goes on with it. Or it is a
//! plugin built into Cargo's output directory (`chase`), or a path to a shared library;
//! rebuild one while the app is open and it is reloaded. The samples are
//! examples: `cargo run -- examples/voxel_world`, `cargo run -- examples/sacred_sites`, and so on.

use std::path::PathBuf;

use mira::{
    plugin::cargo_library_path,
    prelude::*,
};

fn main() -> anyhow::Result<()> {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    if arguments.first().is_some_and(|first| first == "new") {
        return mira_app::new_game::from_arguments(&arguments[1..]);
    }
    // A scene file to open (and to save to) is told from a plugin by how it ends.
    let (scenes, plugins): (Vec<String>, Vec<String>) =
        arguments.into_iter().partition(|argument| argument.ends_with(".json"));
    // A game made with `new` is a folder that says whether it is 2D or 3D, and keeps its scene.
    let made = plugins.iter().find_map(|plugin| mira_app::new_game::Made::read(plugin.as_ref()));
    let scene = match (scenes.first(), &made) {
        (Some(scene), _) => PathBuf::from(scene),
        (None, Some(made)) => made.scene(),
        (None, None) => PathBuf::from("scene.json"),
    };
    // The scene file is opened if there is one, named or not: one saved last time is the
    // level, not something to put the starter scene over.
    let opening = scene.exists();

    let mut game = App::new();
    // The starter scene's walker and gun are there for scenes saved from it too.
    game.add_plugins(DefaultPlugins)
        .add_plugins(PhysicsPlugin)
        .add_plugins(mira_app::starter::StarterPlugin)
        .add_plugins(mira_app::starter_2d::Starter2dPlugin);
    if let Some(made) = &made {
        game.game_mode(made.mode);
    }
    if opening {
        game.insert_resource(Opening(scene.clone()))
            .add_systems(Stage::Startup, open_scene);
    } else if let Some(made) = &made {
        // A new game opened for the first time: its mode's starter level, saved to its folder
        // when Save is pressed.
        match made.mode {
            GameMode::TwoD => game.add_systems(Stage::Startup, mira_app::starter_2d::scene),
            GameMode::ThreeD => game.add_systems(Stage::Startup, mira_app::starter::scene),
        };
    } else if plugins.is_empty() {
        // Nothing asked for: a level to walk about in, and take apart.
        game.add_systems(Stage::Startup, mira_app::starter::scene);
    }
    for plugin in &plugins {
        // Scripts, which are built here: a folder of them, or one.
        if std::path::Path::new(plugin).is_dir() {
            game.load_scripts(plugin)?;
            continue;
        }
        if plugin.ends_with(".idl") {
            game.load_script(plugin)?;
            continue;
        }
        let path = if plugin.contains(['/', '\\', '.']) {
            PathBuf::from(plugin)
        } else {
            cargo_library_path(plugin)
        };
        game.load_native_plugin(&path)?;
    }
    mira_app::editor::app(game)
        .with_scene(scene)
        .run()
        .map_err(|err| anyhow::anyhow!("{err}"))
}

/// The scene file the app was asked to open.
struct Opening(PathBuf);

/// Puts what the scene file holds into the world.
fn open_scene(world: &mut World) {
    let Some(Opening(path)) = world.remove_resource::<Opening>() else {
        return;
    };
    mira_app::editor::open_scene(world, &path);
}
