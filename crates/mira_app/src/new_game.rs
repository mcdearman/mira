//! `mira new <folder> --2d` (or `--3d`): a new game, as Unity makes a project from its 2D or 3D
//! template. The folder says which it is (`game.toml`), holds a script of the game's own rules
//! (`Game.idl`), and keeps its scene (`scene.json`) once the editor saves it. Opened for the
//! first time, the game is that mode's starter level. See `docs/MODES.md`.

use std::path::{Path, PathBuf};

use anyhow::{bail, Context};
use mira::mode::GameMode;

/// What says that a folder is a game made with `new`, and which kind.
pub const MARK: &str = "game.toml";

/// A game made with `new`: where it is and whether it is 2D or 3D.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Made {
    pub folder: PathBuf,
    pub mode: GameMode,
}

impl Made {
    /// The game in a folder, if the folder is one made with `new`.
    pub fn read(folder: &Path) -> Option<Self> {
        let said = std::fs::read_to_string(folder.join(MARK)).ok()?;
        let mode = said
            .lines()
            .filter_map(|line| line.split_once('='))
            .find(|(key, _)| key.trim() == "mode")
            .and_then(|(_, value)| GameMode::named(value.trim().trim_matches('"')))
            .unwrap_or_default();
        Some(Self { folder: folder.to_owned(), mode })
    }

    /// Where its scene is kept.
    pub fn scene(&self) -> PathBuf {
        self.folder.join("scene.json")
    }
}

/// Makes a new game of a mode in a folder that is not there yet, or is empty.
pub fn make(folder: &Path, mode: GameMode) -> anyhow::Result<Made> {
    if folder.exists() && std::fs::read_dir(folder).map_or(true, |mut inside| inside.next().is_some()) {
        bail!("{} is there already and has things in it; a new game goes in a folder of its own", folder.display());
    }
    std::fs::create_dir_all(folder).with_context(|| format!("making {}", folder.display()))?;
    let (script, mark) = match mode {
        GameMode::TwoD => (include_str!("../templates/2d/Game.idl"), "2d"),
        GameMode::ThreeD => (include_str!("../templates/3d/Game.idl"), "3d"),
    };
    let name = folder.file_name().and_then(|name| name.to_str()).unwrap_or("game");
    let files = [
        (MARK, format!("# A game made with `mira new`. It is a {} game; see docs/MODES.md.\nmode = \"{mark}\"\n", mode.name())),
        ("Game.idl", script.to_owned()),
        (".gitignore", ".mira/\n".to_owned()),
        ("README.md", readme(name, mode)),
    ];
    for (file, text) in files {
        std::fs::write(folder.join(file), text).with_context(|| format!("writing {file} in {}", folder.display()))?;
    }
    Ok(Made { folder: folder.to_owned(), mode })
}

fn readme(name: &str, mode: GameMode) -> String {
    let (what, keys) = match mode {
        GameMode::TwoD => (
            "a 2D game: x across, y up, seen flat by an orthographic camera, its sprites in their own colours and its bodies kept in their plane",
            "A or D (or the arrows) run, Space jumps",
        ),
        GameMode::ThreeD => ("a 3D game: a world in depth, lit, with shadows", "W A S D walk, the mouse looks about, Space jumps, the left button fires"),
    };
    format!(
        "# {name}\n\nA Mira game made with `mira new`: {what}.\n\n```sh\nmira {name}\n```\n\n{keys}. The level is `scene.json`, which the editor writes when you press Save; until then the game starts from Mira's {} starter level. `Game.idl` is the game's own rules, in Idyll: save it while the game is open and the game goes on with the change.\n",
        mode.name(),
    )
}

/// `mira new <folder> [--2d | --3d]`.
pub fn from_arguments(arguments: &[String]) -> anyhow::Result<()> {
    let mut folder = None;
    let mut mode = None;
    for argument in arguments {
        match argument.trim_start_matches('-') {
            flag if argument.starts_with('-') => match GameMode::named(flag) {
                Some(asked) => mode = Some(asked),
                None => bail!("`{argument}`: a new game is --2d or --3d"),
            },
            _ if folder.is_none() => folder = Some(PathBuf::from(argument)),
            _ => bail!("`{argument}`: a new game is made in one folder: mira new <folder> --2d"),
        }
    }
    let Some(folder) = folder else {
        bail!("say where: mira new <folder> --2d (or --3d)");
    };
    let made = make(&folder, mode.unwrap_or_default())?;
    println!(
        "A new {} game is in {}. Open it with:\n\n    mira {}\n",
        made.mode.name(),
        made.folder.display(),
        made.folder.display()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn somewhere(name: &str) -> PathBuf {
        let at = std::env::temp_dir().join(format!("mira-new-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&at);
        at
    }

    #[test]
    fn a_new_game_says_its_mode_and_is_read_back() {
        for (mode, flag) in [(GameMode::TwoD, "--2d"), (GameMode::ThreeD, "--3d")] {
            let folder = somewhere(flag);
            from_arguments(&[folder.display().to_string(), flag.to_owned()]).unwrap();
            let made = Made::read(&folder).expect("a game");
            assert_eq!(made.mode, mode);
            assert_eq!(made.scene(), folder.join("scene.json"));
            let script = std::fs::read_to_string(folder.join("Game.idl")).unwrap();
            let asked = if mode.is_2d() { "M.game2d" } else { "M.game3d" };
            assert!(script.contains(asked), "the script sets the mode");
            assert!(folder.join("README.md").exists());
            std::fs::remove_dir_all(&folder).unwrap();
        }
    }

    #[test]
    fn a_new_game_wants_a_folder_of_its_own() {
        let folder = somewhere("full");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("mine.txt"), "keep").unwrap();
        assert!(make(&folder, GameMode::TwoD).is_err());
        assert_eq!(std::fs::read_to_string(folder.join("mine.txt")).unwrap(), "keep");
        assert!(from_arguments(&[]).is_err());
        assert!(from_arguments(&["x".into(), "--4d".into()]).is_err());
        assert!(Made::read(&folder).is_none());
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
