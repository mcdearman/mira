//! A game of scripts packaged to give to someone: its scripts built once, and the program that
//! plays them, its files and the built scripts put in one folder that plays the game on a
//! machine with no compiler.
//!
//! ```sh
//! cargo build --release --bin mira-play
//! target/release/mira-play examples/retro_dunk --package retro-dunk     # makes the folder
//! retro-dunk/retro-dunk                                                  # plays it
//! ```
//!
//! The folder holds the program (named after the game), the built scripts in `plugins/`, the
//! game's other files as they were laid out beside its scripts, and `mira-game.json`, which
//! says what the game is called and which plugins to load. The program finds that file beside
//! itself and plays what it says, loading the plugins as they are and never building or
//! reloading them.
//!
//! On a phone a game is packaged by the Android and iOS workflows instead (see
//! `docs/ANDROID.md` and `docs/IOS.md`).

use std::path::{Path, PathBuf};

use anyhow::{bail, Context};

use crate::{
    app::App,
    reflect::{json, Value},
};

/// The file in a packaged game's folder that says what the game is.
pub const MANIFEST: &str = "mira-game.json";

/// What a packaged game is: what it is called, and the plugins (built scripts) that make it, as
/// file names in its `plugins` folder, in the order they are loaded.
#[derive(Clone, Debug, PartialEq)]
pub struct Manifest {
    pub title: String,
    pub plugins: Vec<String>,
}

impl Manifest {
    fn to_value(&self) -> Value {
        Value::Map(vec![
            ("mira_game".to_owned(), Value::Int(1)),
            ("title".to_owned(), Value::Text(self.title.clone())),
            ("plugins".to_owned(), Value::List(self.plugins.iter().cloned().map(Value::Text).collect())),
        ])
    }

    /// Reads a manifest. Plugin names must be plain file names: a manifest can't make the
    /// program open a library outside its own folder.
    pub fn read(text: &str) -> anyhow::Result<Self> {
        let value = json::parse(text).map_err(|err| anyhow::anyhow!("{MANIFEST} is not JSON: {err}"))?;
        if value.field("mira_game") != Some(&Value::Int(1)) {
            bail!("{MANIFEST} is not a mira game's (or is from a newer engine)");
        }
        let title = match value.field("title") {
            Some(Value::Text(title)) => title.clone(),
            _ => bail!("{MANIFEST} doesn't say what the game is called"),
        };
        let plugins = match value.field("plugins") {
            Some(Value::List(plugins)) => plugins
                .iter()
                .map(|plugin| match plugin {
                    Value::Text(name) if plain(name) => Ok(name.clone()),
                    other => bail!("{MANIFEST} names a plugin that is not a plain file name: {other:?}"),
                })
                .collect::<anyhow::Result<Vec<_>>>()?,
            _ => bail!("{MANIFEST} doesn't list the game's plugins"),
        };
        Ok(Self { title, plugins })
    }
}

/// A file name with no folders in it.
fn plain(name: &str) -> bool {
    !name.is_empty() && name != "." && name != ".." && !name.contains(['/', '\\', ':'])
}

/// The packaged game beside this program, if it is one's: the folder it is in, and what its
/// manifest says.
pub fn beside_program() -> Option<(PathBuf, anyhow::Result<Manifest>)> {
    let folder = std::env::current_exe().ok()?.parent()?.to_owned();
    let text = std::fs::read_to_string(folder.join(MANIFEST)).ok()?;
    Some((folder, Manifest::read(&text)))
}

/// What packaging made.
#[derive(Debug)]
pub struct Packaged {
    /// The program that plays the game.
    pub program: PathBuf,
    pub manifest: Manifest,
    /// How many of the game's other files were copied.
    pub files: usize,
}

/// Packages the game of scripts in `folder` into `out`: builds every script, and puts the
/// built scripts, the game's other files, `player` (the program that plays a packaged game:
/// `mira-play`) and a manifest there.
///
/// `out` must not exist, be empty, or be a package made before, which is replaced; anything
/// else is refused rather than overwritten.
pub fn package(folder: &Path, out: &Path, player: &Path) -> anyhow::Result<Packaged> {
    if !folder.is_dir() {
        bail!("there is no game at {}", folder.display());
    }
    let folder = std::path::absolute(folder)?;
    let title = folder
        .file_name()
        .and_then(|name| name.to_str())
        .map(|name| name.replace('_', "-"))
        .context("the game's folder has no name")?;
    let mut scripts: Vec<PathBuf> = std::fs::read_dir(&folder)
        .with_context(|| format!("reading {}", folder.display()))?
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| is_script(path))
        .collect();
    scripts.sort();
    if scripts.is_empty() {
        bail!("{} has no scripts (.mw or .hs) to package", folder.display());
    }
    // Compared as the disk has them, not as spelt: a different case (on Windows) or a link
    // would otherwise let the package be made inside the game, copying itself into itself.
    let (game, there) = (resolved(&folder)?, resolved(out)?);
    if there.starts_with(&game) {
        bail!("the package can't go inside the game's own folder");
    }
    if game.starts_with(&there) {
        bail!("the package can't go in a folder the game is inside");
    }
    if out.exists() {
        let mut inside = std::fs::read_dir(out).with_context(|| format!("reading {}", out.display()))?;
        let empty = inside.next().is_none();
        if !empty && !out.join(MANIFEST).exists() {
            bail!("{} has other things in it; give a new folder to package into", out.display());
        }
        if !empty {
            std::fs::remove_dir_all(out).with_context(|| format!("clearing the package made before at {}", out.display()))?;
        }
    }

    // Built apart from the folder the game is played from, so packaging never disturbs that.
    let build = folder.join(".mira").join("package");
    let plugins = out.join("plugins");
    std::fs::create_dir_all(&plugins).with_context(|| format!("making {}", plugins.display()))?;
    let mut names = Vec::new();
    for script in &scripts {
        let name = script
            .file_stem()
            .and_then(|stem| stem.to_str())
            .context("a script's file has no name")?
            .to_lowercase();
        if !cfg!(windows) && script.extension().is_some_and(|ends| ends == "hs") {
            bail!(
                "{} is Haskell, whose plugins need GHC's runtime beside them on this system; only Windows packages Haskell so far (Meadow scripts package everywhere)",
                script.display()
            );
        }
        let built = match script.extension().and_then(|ends| ends.to_str()) {
            Some("mw") => crate::plugin::scripts::build_meadow(&name, script, &build),
            _ => crate::plugin::scripts::build_haskell(&name, script, &build),
        }
        .map_err(|said| anyhow::anyhow!("{} does not build:\n{said}", script.display()))?;
        let file = built.file_name().and_then(|name| name.to_str()).context("a built script has no name")?.to_owned();
        std::fs::copy(&built, plugins.join(&file)).with_context(|| format!("copying {}", built.display()))?;
        names.push(file);
    }

    let files = copy_game_files(&folder, &folder, out)?;
    let program = out.join(format!("{title}{}", std::env::consts::EXE_SUFFIX));
    std::fs::copy(player, &program).with_context(|| format!("copying {}", player.display()))?;
    let manifest = Manifest { title, plugins: names };
    std::fs::write(out.join(MANIFEST), json::to_string(&manifest.to_value())).context("writing the manifest")?;
    Ok(Packaged { program, manifest, files })
}

/// Where `path` is on the disk: its deepest part that is there, with links followed and
/// names as the disk spells them, and the rest (which isn't there yet) after it.
fn resolved(path: &Path) -> anyhow::Result<PathBuf> {
    let path = std::path::absolute(path)?;
    let mut there = path.as_path();
    let mut rest = Vec::new();
    loop {
        match there.canonicalize() {
            Ok(found) => {
                // What isn't there yet must go down, not up or nowhere.
                if rest.iter().any(|part: &&std::ffi::OsStr| *part == ".." || *part == ".") {
                    bail!("{} goes up through a folder that isn't there", path.display());
                }
                return Ok(rest.iter().rev().fold(found, |path, part| path.join(part)));
            }
            Err(_) => {
                rest.push(there.file_name().unwrap_or(std::ffi::OsStr::new("..")));
                there = there.parent().with_context(|| format!("no part of {} is there", path.display()))?;
            }
        }
    }
}

fn is_script(path: &Path) -> bool {
    path.is_file() && path.extension().is_some_and(|ends| ends == "mw" || ends == "hs")
}

/// Copies what the game reads beside its scripts: everything but the scripts themselves and
/// hidden things (`.mira`'s builds, `.git`). Returns how many files.
fn copy_game_files(root: &Path, from: &Path, to: &Path) -> anyhow::Result<usize> {
    let mut copied = 0;
    for entry in std::fs::read_dir(from).with_context(|| format!("reading {}", from.display()))?.flatten() {
        let path = entry.path();
        let name = entry.file_name();
        if name.to_string_lossy().starts_with('.') || (from == root && is_script(&path)) {
            continue;
        }
        let kind = entry.file_type()?;
        // Links are left behind: a game's folder shouldn't reach elsewhere on the disk.
        if kind.is_symlink() {
            continue;
        }
        let target = to.join(&name);
        if kind.is_dir() {
            std::fs::create_dir_all(&target)?;
            copied += copy_game_files(root, &path, &target)?;
        } else if kind.is_file() {
            std::fs::copy(&path, &target).with_context(|| format!("copying {}", path.display()))?;
            copied += 1;
        }
    }
    Ok(copied)
}

impl App {
    /// Loads a packaged game from its folder: each plugin its manifest names, as it is, never
    /// built or reloaded. The game's files are read relative to the folder, so the program
    /// should be run from it (or `std::env::set_current_dir` to it first).
    pub fn load_package(&mut self, folder: &Path, manifest: &Manifest) -> anyhow::Result<&mut Self> {
        for plugin in &manifest.plugins {
            if !plain(plugin) {
                bail!("the plugin `{plugin}` is not a plain file name");
            }
            self.load_bundled_plugin(folder.join("plugins").join(plugin))?;
        }
        Ok(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_manifest_reads_back_and_keeps_to_its_folder() {
        let manifest = Manifest { title: "dunk".to_owned(), plugins: vec!["dunk.dll".to_owned()] };
        let text = json::to_string(&manifest.to_value());
        assert_eq!(Manifest::read(&text).unwrap(), manifest);
        for bad in [
            r#"{"mira_game": 1, "title": "x", "plugins": ["../evil.dll"]}"#,
            r#"{"mira_game": 1, "title": "x", "plugins": ["C:\\evil.dll"]}"#,
            r#"{"mira_game": 1, "title": "x", "plugins": ["/lib/evil.so"]}"#,
            r#"{"mira_game": 2, "title": "x", "plugins": []}"#,
            r#"{"title": "x", "plugins": []}"#,
            "not json",
        ] {
            assert!(Manifest::read(bad).is_err(), "{bad}");
        }
    }

    /// The package can't be put inside the game however the folder is named (in another case,
    /// through a link), nor around the game, where clearing it would take the game with it;
    /// and nothing is made when it is refused.
    #[test]
    fn packaging_keeps_out_of_the_game_however_it_is_named() {
        let root = std::env::temp_dir().join(format!("mira-package-within-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let game = root.join("game");
        std::fs::create_dir_all(&game).unwrap();
        std::fs::write(game.join("Game.mw"), "").unwrap();
        let refused = |out: &Path| package(&game, out, Path::new("player")).unwrap_err().to_string();
        assert!(refused(&game.join("pkg")).contains("inside the game"));
        // (Windows reads the `..` away first; elsewhere it is refused as it stands.)
        let up = refused(&game.join("pkg").join("..").join("pkg2"));
        assert!(up.contains("inside the game") || up.contains("goes up"), "{up}");
        #[cfg(windows)]
        assert!(refused(&root.join("GAME").join("pkg")).contains("inside the game"));
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&game, root.join("link")).unwrap();
            assert!(refused(&root.join("link").join("pkg")).contains("inside the game"));
        }
        // Around the game, with a manifest in it as if made before.
        std::fs::write(root.join(MANIFEST), "{}").unwrap();
        assert!(refused(&root).contains("the game is inside"));
        assert!(game.join("Game.mw").exists());
        let names: Vec<_> = std::fs::read_dir(&game).unwrap().flatten().map(|entry| entry.file_name()).collect();
        assert_eq!(names, ["Game.mw"], "nothing was made in the game");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn packaging_refuses_a_folder_with_other_things_in_it() {
        let root = std::env::temp_dir().join(format!("mira-package-refuse-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let game = root.join("game");
        std::fs::create_dir_all(&game).unwrap();
        std::fs::write(game.join("Game.mw"), "").unwrap();
        let out = root.join("somewhere");
        std::fs::create_dir_all(&out).unwrap();
        std::fs::write(out.join("precious.txt"), "keep me").unwrap();
        let refused = package(&game, &out, Path::new("player")).unwrap_err();
        assert!(refused.to_string().contains("other things"), "{refused:#}");
        assert_eq!(std::fs::read_to_string(out.join("precious.txt")).unwrap(), "keep me");
        // Nor inside the game's own folder.
        let inside = package(&game, &game.join("out"), Path::new("player")).unwrap_err();
        assert!(inside.to_string().contains("inside"), "{inside:#}");
        // Nor a folder with no scripts.
        let empty = root.join("empty");
        std::fs::create_dir_all(&empty).unwrap();
        assert!(package(&empty, &root.join("out2"), Path::new("player")).is_err());
        let _ = std::fs::remove_dir_all(&root);
    }
}
