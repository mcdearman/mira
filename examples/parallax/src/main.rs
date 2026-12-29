//! Parallax at a desk: see the library beside this, and `docs/PARALLAX.md`.

// On Windows, no console beside the game.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

fn main() -> anyhow::Result<()> {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).init();
    parallax::run(std::env::args().skip(1).collect(), |_| {})
}
