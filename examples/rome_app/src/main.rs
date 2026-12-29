//! Urbs: Rome in the years of Julius Caesar, built a street at a time. The game is the Idyll
//! script `examples/rome/Rome.idl`; this program is how it is given to someone, as one file.
//!
//! ```text
//! ROME_PLUGIN=path/to/rome.dll cargo build --release -p urbs   # the script carried inside
//! cargo run --release -p urbs                                  # or built as it starts (needs Idyll)
//! ```
//!
//! A program built with `ROME_PLUGIN` carries the built script and writes it beside the
//! system's other temporary files the first time it runs, then opens it from there, never
//! reloading it. One built without builds the script from the repository as `mira-play` does.

use mira::prelude::*;

/// The built script, or nothing when the program was built without one.
static CARRIED: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/rome-plugin.bin"));

fn main() -> anyhow::Result<()> {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).init();
    let mut game = App::new();
    game.insert_resource(WindowSettings { title: "Urbs".to_owned(), ..Default::default() })
        .add_plugins(DefaultPlugins)
        .add_plugins(PhysicsPlugin);
    if CARRIED.is_empty() {
        let script = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../rome/Rome.idl");
        game.load_script(&script)?;
        if let Some((script, said)) = game.script_problems().next() {
            anyhow::bail!("{} does not build:\n{said}", script.display());
        }
    } else {
        game.native_plugins().hot_reload = false;
        game.load_bundled_plugin(unpacked()?)?;
    }
    game.run()
}

/// Where the carried script is opened from: a file named for its length and a hash of its
/// bytes, so that a newer build of the game never opens an older one's.
fn unpacked() -> anyhow::Result<std::path::PathBuf> {
    let hash = CARRIED.iter().fold(0xcbf29ce484222325_u64, |h, b| (h ^ u64::from(*b)).wrapping_mul(0x100000001b3));
    let name = format!("{}urbs-{}-{hash:016x}{}", std::env::consts::DLL_PREFIX, CARRIED.len(), std::env::consts::DLL_SUFFIX);
    let path = std::env::temp_dir().join(name);
    if std::fs::metadata(&path).map(|m| m.len() as usize).ok() != Some(CARRIED.len()) {
        // Written beside where it goes and put in place whole, so two copies of the game
        // starting at once never open half a file.
        let part = path.with_extension(format!("part{}", std::process::id()));
        std::fs::write(&part, CARRIED)?;
        std::fs::rename(&part, &path)?;
    }
    Ok(path)
}
