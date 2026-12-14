//! Scripts: plugins the engine builds itself, from their source.
//!
//! A game can be a folder of scripts and nothing else. [`App::load_scripts`] takes each
//! Meadow file (`.mw`) and each Haskell file (`.hs`) in a folder, builds it into a plugin,
//! and loads it; from then on a script
//! that is saved is built again, behind the game, and the game goes on with the new one as
//! soon as it is ready. One that does not build is told of, with what the compiler said,
//! and the game carries on with the last that did.
//!
//! What is needed to build a Haskell script is GHC, on the path; a Meadow script, MeadowBoot
//! (`MIRA_MEADOWBOOT`, or `meadowboot` on the path, with what it needs set as Meadow says:
//! `MEADOW`, `MEADOWBOOT_STD`, and clang on the path). The bindings a script is built with
//! ([`bindings/meadow`](../../../bindings/meadow), [`Mira.hs`](../../../bindings/haskell/Mira.hs)
//! with its C half and `mira.h`) are carried inside the engine and written out beside what
//! is built, so a game's folder needs none of them, and no shell is asked to do anything.

use std::{
    path::{Path, PathBuf},
    process::Command,
    sync::mpsc,
};

use anyhow::Context;

use super::{library_file_name, stamp, Stamp};
use crate::app::App;

/// The bindings as they were when the engine was built.
const BINDINGS: [(&str, &str); 3] = [
    ("Mira.hs", include_str!("../../bindings/haskell/Mira.hs")),
    ("mira_hs.c", include_str!("../../bindings/haskell/cbits/mira_hs.c")),
    ("mira.h", include_str!("../../include/mira.h")),
];

/// The Meadow bindings, as a package of their own that a script's package depends on.
const MEADOW_BINDINGS: [(&str, &str); 2] = [
    ("Meadow.toml", include_str!("../../bindings/meadow/Meadow.toml")),
    ("src/Lib.mw", include_str!("../../bindings/meadow/src/Lib.mw")),
];

/// Writes a file only if it is not already so, so that what was built from it stays built.
fn written(path: &Path, text: &str) -> Result<(), String> {
    if std::fs::read_to_string(path).is_ok_and(|there| there == text) {
        return Ok(());
    }
    std::fs::write(path, text).map_err(|err| format!("can't write {}: {err}", path.display()))
}

/// A turn at building a script, held by a file that is there while the build is: whoever
/// makes the file has the turn, and takes the file away when done.
///
/// The holder keeps the file fresh while it builds, however long that takes, so that only a
/// file left by a program stopped in the middle of a build goes stale and is taken over; and
/// the file says whose it is, so a holder never takes away a file that has become another's.
struct Turn {
    file: PathBuf,
    mine: String,
    building: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

/// How often the holder of a turn says it is still building.
const TURN_BEAT: std::time::Duration = std::time::Duration::from_secs(2);
/// How long a turn's file may go unrefreshed before it is taken to be left behind.
const TURN_STALE: std::time::Duration = std::time::Duration::from_secs(60);
/// How long to wait for a turn before giving up: longer than any build takes.
const TURN_PATIENCE: std::time::Duration = std::time::Duration::from_secs(1800);

impl Turn {
    fn take(file: &Path) -> Result<Turn, String> {
        use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
        static TURNS: AtomicU64 = AtomicU64::new(0);
        let began = std::time::Instant::now();
        let mine = format!("{} {}", std::process::id(), TURNS.fetch_add(1, Ordering::Relaxed));
        loop {
            match std::fs::OpenOptions::new().write(true).create_new(true).open(file) {
                Ok(mut made) => {
                    use std::io::Write;
                    made.write_all(mine.as_bytes()).map_err(|err| format!("can't write {}: {err}", file.display()))?;
                    let building = std::sync::Arc::new(AtomicBool::new(true));
                    let (beating, beat_file) = (building.clone(), file.to_owned());
                    // Says it is still building, until it is done.
                    std::thread::spawn(move || {
                        while beating.load(Ordering::SeqCst) {
                            std::thread::sleep(TURN_BEAT);
                            if let Ok(file) = std::fs::File::options().append(true).open(&beat_file) {
                                let _ = file.set_modified(std::time::SystemTime::now());
                            }
                        }
                    });
                    return Ok(Turn { file: file.to_owned(), mine, building });
                }
                Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {
                    // Left by a program that was stopped in the middle of a build: its holder
                    // has stopped keeping it fresh.
                    let left = std::fs::metadata(file).and_then(|file| file.modified()).is_ok_and(|made| made.elapsed().is_ok_and(|age| age > TURN_STALE));
                    if left {
                        let _ = std::fs::remove_file(file);
                    } else if began.elapsed() > TURN_PATIENCE {
                        return Err(format!("{} is being built by another program, and has been for half an hour", file.display()));
                    }
                    std::thread::sleep(std::time::Duration::from_millis(100));
                }
                // On Windows a file another program is still deleting can't be made again
                // until it is gone, which says it is denied: waited out, for a while.
                Err(err) if err.kind() == std::io::ErrorKind::PermissionDenied && began.elapsed() < TURN_DENIED => {
                    std::thread::sleep(std::time::Duration::from_millis(20));
                }
                Err(err) => return Err(format!("can't make {}: {err}", file.display())),
            }
        }
    }
}

/// How long a turn's file that can't be made for being denied is waited for: long enough for
/// one being deleted to go.
const TURN_DENIED: std::time::Duration = std::time::Duration::from_secs(5);

impl Drop for Turn {
    fn drop(&mut self) {
        self.building.store(false, std::sync::atomic::Ordering::SeqCst);
        // Only if it is still this turn's file.
        if std::fs::read_to_string(&self.file).is_ok_and(|said| said == self.mine) {
            let _ = std::fs::remove_file(&self.file);
        }
    }
}

/// Builds a Haskell script into the plugin `name`, in the folder `out`, and says where the
/// library is, or why there is none: what the compiler said, as it said it.
///
/// What is built along the way is kept under `out/haskell/<name>`, so a script built again
/// takes a moment. The library is put in its place in one step, whole.
pub fn build_haskell(name: &str, source: &Path, out: &Path) -> Result<PathBuf, String> {
    let work = out.join("haskell").join(name);
    let bindings = out.join("haskell").join("bindings");
    for folder in [&work, &bindings] {
        std::fs::create_dir_all(folder).map_err(|err| format!("can't make {}: {err}", folder.display()))?;
    }
    // One build of a script at a time, though two programs have the same game open (the
    // engine app and the player, say): the second waits for the first.
    let _turn = Turn::take(&work.join("building"))?;
    for (file, text) in BINDINGS {
        written(&bindings.join(file), text)?;
    }
    // GHC writes a C file's object beside its source, so each script has the glue's source
    // to itself: two building at once would otherwise trip over each other.
    written(&work.join("mira_hs.c"), BINDINGS[1].1)?;
    let library = library_file_name(name);
    let mut ghc = Command::new("ghc");
    ghc.args(["-O1", "-shared", "-threaded", "-flink-rts", "-Wall", "-Wno-missing-signatures"]);
    // One GHC runtime is shared between every Haskell script and every version of one that
    // is loaded again. Not on Windows, where GHC has none to share: each carries its own.
    if !cfg!(windows) {
        ghc.args(["-dynamic", "-fPIC"]);
    }
    let output = ghc
        .arg(format!("-I{}", bindings.display()))
        .arg(format!("-i{}", bindings.display()))
        .arg("-outputdir")
        .arg(&work)
        .arg(work.join("mira_hs.c"))
        .arg(source)
        .arg("-o")
        .arg(work.join(&library))
        .output()
        .map_err(|err| format!("GHC could not be run ({err}); a Haskell script needs `ghc` on the path"))?;
    if !output.status.success() {
        let said = [output.stdout, output.stderr].concat();
        return Err(String::from_utf8_lossy(&said).trim().to_owned());
    }
    let built = out.join(&library);
    std::fs::rename(work.join(&library), &built).map_err(|err| format!("can't put {} in its place: {err}", built.display()))?;
    Ok(built)
}

/// Builds a Meadow script into the plugin `name`, in the folder `out`, as
/// [`build_haskell`] does a Haskell one.
///
/// The script is made a package of its own under `out/meadow/<name>`, with the bindings
/// beside it as the package it depends on, `Mira`, and MeadowBoot builds it.
pub fn build_meadow(name: &str, source: &Path, out: &Path) -> Result<PathBuf, String> {
    let text = std::fs::read_to_string(source).map_err(|err| format!("can't read {}: {err}", source.display()))?;
    let (package, title, _turn) = meadow_package(name, &out.join("meadow"), &text)?;

    let boot = std::env::var_os("MIRA_MEADOWBOOT").map_or_else(|| PathBuf::from("meadowboot"), PathBuf::from);
    let began = std::time::SystemTime::now();
    let output = Command::new(&boot)
        .arg("build")
        .arg(&package)
        .output()
        .map_err(|err| format!("MeadowBoot could not be run ({err}); a Meadow script needs it: `meadowboot` on the path, or MIRA_MEADOWBOOT saying where it is. It comes in Meadow's releases, as a meadowboot-<system> archive to unpack anywhere: https://github.com/meadow-lang/meadow/releases (see docs/PLUGINS.md)"))?;
    if !output.status.success() {
        let said = [output.stdout, output.stderr].concat();
        return Err(with_bindings_told(String::from_utf8_lossy(&said).trim(), &boot));
    }
    // Where MeadowBoot puts the library: named after the package, or as `program` before it
    // learnt to. The one it has just written is the one wanted.
    let silo = |within: &Path| within.join("native").join("silo");
    let candidates = [
        silo(&package.join("target").join("debug")).join(library_file_name(&title)),
        silo(&package.join("target").join("debug").join("link").join("target").join("release")).join(library_file_name("program")),
    ];
    // The newest of them; one written by this build if there is one. A script that hasn't
    // changed since it was last built is found up to date and not linked again, and its
    // library is the one there from before.
    let found: Vec<(std::time::SystemTime, &PathBuf)> = candidates
        .iter()
        .filter_map(|path| Some((std::fs::metadata(path).ok()?.modified().ok()?, path)))
        .collect();
    let newest = |since: Option<std::time::SystemTime>| {
        found
            .iter()
            .filter(|(when, _)| since.is_none_or(|since| *when >= since))
            .max_by_key(|(when, _)| *when)
            .map(|(_, path)| (*path).clone())
    };
    let made = newest(Some(began - std::time::Duration::from_secs(1)))
        .or_else(|| newest(None))
        .ok_or_else(|| format!("MeadowBoot said it built {name} and no library was found where it puts one"))?;
    let built = out.join(library_file_name(name));
    let beside = out.join(format!("{}.writing", library_file_name(name)));
    std::fs::copy(&made, &beside).map_err(|err| format!("can't copy {}: {err}", made.display()))?;
    std::fs::rename(&beside, &built).map_err(|err| format!("can't put {} in its place: {err}", built.display()))?;
    Ok(built)
}

/// What MeadowBoot said of a build that failed, and, when it was the bindings (the package
/// `Mira`) that did not build, why that is likely: they build with the MeadowBoot the engine
/// is made for, so one that can't build them is another release, most often an older one.
pub(crate) fn with_bindings_told(said: &str, boot: &Path) -> String {
    let bindings = said.contains("Mira did not build") || said.contains("Mira/src/Lib.mw:");
    if !bindings {
        return said.to_owned();
    }
    format!(
        "{said}\n\nThe failure is in mira's bindings, not the script: the MeadowBoot used ({}) is likely not the release mira is built for. Use the one docs/PLUGINS.md names, with MIRA_MEADOWBOOT saying where its MeadowBoot is.",
        boot.display()
    )
}

/// Lays out the script `name`, whose text is `text`, as a package of its own under the
/// folder `meadow` (`meadow/script_<name>`, its text as `src/Main.mw`), with the bindings
/// beside it as the package it depends on, `Mira`: what MeadowBoot builds, or studies for
/// types. Gives the package's folder, its name, and the turn at it, held until it is let go.
pub(crate) fn meadow_package(name: &str, meadow: &Path, text: &str) -> Result<(PathBuf, String, impl Drop), String> {
    // A package's name is a module's, so it begins with a capital, and has nothing in it but
    // letters, digits and `_` (a file's name could have a quote or a line break, which would
    // end up in Meadow.toml as more than a name).
    let plain: String = name.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
    // A script called `mira` is not the bindings: Meadow would take it for the package it
    // depends on.
    let own = if plain.eq_ignore_ascii_case("mira") { format!("{plain}_script") } else { plain };
    // Its folder is always `script_` and letters, digits and `_`: never the bindings' (on
    // Windows `mira.` is `Mira`), a folder above (`..`), nor a name Windows keeps (`con`).
    let package = meadow.join(format!("script_{own}"));
    let bindings = meadow.join("Mira");
    for folder in [package.join("src"), bindings.join("src")] {
        std::fs::create_dir_all(&folder).map_err(|err| format!("can't make {}: {err}", folder.display()))?;
    }
    let turn = Turn::take(&package.join("building"))?;
    for (file, text) in MEADOW_BINDINGS {
        written(&bindings.join(file), text)?;
    }
    let title: String = own.chars().take(1).flat_map(char::to_uppercase).chain(own.chars().skip(1)).collect();
    written(&package.join("Meadow.toml"), &format!("[package]\nname = \"{title}\"\nversion = \"0.1.0\"\n\n[dependencies]\nMira = {{ path = \"../Mira\" }}\n"))?;
    written(&package.join("src").join("Main.mw"), text)?;
    Ok((package, title, turn))
}

/// Builds a script by what it is written in, as its file says.
fn build(name: &str, source: &Path, out: &Path) -> Result<PathBuf, String> {
    match source.extension().and_then(|ends| ends.to_str()) {
        Some("mw") => build_meadow(name, source, out),
        _ => build_haskell(name, source, out),
    }
}

/// A script the engine keeps built.
pub(super) struct Script {
    name: String,
    source: PathBuf,
    out: PathBuf,
    /// The source as it was when it was last built, or last began to be.
    built: Option<Stamp>,
    /// A build under way, which says how it went when it is done.
    building: Option<mpsc::Receiver<Result<PathBuf, String>>>,
    /// Why the script as it stands could not be built.
    problem: Option<String>,
}

impl App {
    /// Builds every script in a folder (Meadow, `*.mw`, and Haskell, `*.hs`) and loads each
    /// as a plugin, named after its file. What is built goes in `.mira/build` inside the folder. A script that
    /// is saved afterwards is built again and taken up while the game runs.
    ///
    /// Scripts that do not build are logged with what the compiler said, and are built and
    /// loaded once they do. It is an error only if the folder cannot be read.
    pub fn load_scripts(&mut self, folder: impl AsRef<Path>) -> anyhow::Result<&mut Self> {
        let folder = folder.as_ref();
        let mut sources: Vec<PathBuf> = std::fs::read_dir(folder)
            .with_context(|| format!("reading the scripts in {}", folder.display()))?
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| path.extension().is_some_and(|ends| ends == "hs" || ends == "mw"))
            .collect();
        sources.sort();
        if !self.native.script_folders.iter().any(|known| known == folder) {
            self.native.script_folders.push(folder.to_owned());
        }
        let mut names = std::collections::HashSet::new();
        for source in sources {
            // Two scripts of one name (`Chase.hs` and `chase.mw`) would be built into one
            // plugin: the second is told of, not loaded over the first.
            let name = source.file_stem().and_then(|stem| stem.to_str()).unwrap_or_default().to_lowercase();
            if !names.insert(name.clone()) {
                let said = format!("another script in the folder is also called `{name}`; plugins are named after their scripts, so rename one");
                log::error!("{}: {said}", source.display());
                self.native.scripts.push(Script { name, built: stamp(&source), source, out: folder.join(".mira").join("build"), building: None, problem: Some(said) });
                continue;
            }
            self.load_script(source)?;
        }
        Ok(self)
    }

    /// Builds one script and loads it as a plugin named after its file, and keeps
    /// it built as [`load_scripts`](Self::load_scripts) does.
    pub fn load_script(&mut self, source: impl AsRef<Path>) -> anyhow::Result<&mut Self> {
        let source = source.as_ref().to_owned();
        let name = source.file_stem().and_then(|stem| stem.to_str()).context("a script's file has no name")?.to_lowercase();
        let out = source.parent().unwrap_or(Path::new(".")).join(".mira").join("build");
        let mut script = Script { name, built: stamp(&source), source, out, building: None, problem: None };
        match build(&script.name, &script.source, &script.out) {
            // One that builds and won't load (it exports nothing to load, say) is a problem
            // with that script, as one that doesn't build is: the game goes on without it.
            Ok(library) => {
                if let Err(err) = self.load_native_plugin(&library) {
                    log::error!("the script {} was built and does not load: {err:#}", script.source.display());
                    script.problem = Some(format!("it was built, and does not load: {err:#}"));
                }
            }
            Err(said) => {
                log::error!("the script {} does not build:\n{said}", script.source.display());
                script.problem = Some(said);
            }
        }
        self.native.scripts.push(script);
        Ok(self)
    }

    /// The scripts that do not build as they stand, each with what the compiler said.
    pub fn script_problems(&self) -> impl Iterator<Item = (&Path, &str)> {
        self.native.scripts.iter().filter_map(|script| Some((script.source.as_path(), script.problem.as_deref()?)))
    }

    /// Every script the engine keeps built: its file, why it doesn't build (or load) as it
    /// stands, if it doesn't, and whether it is being built at this moment.
    pub fn scripts(&self) -> impl Iterator<Item = (&Path, Option<&str>, bool)> {
        self.native.scripts.iter().map(|script| (script.source.as_path(), script.problem.as_deref(), script.building.is_some()))
    }

    /// The text of the script `name`: its file's name (`Greens.mw`) or the plugin's
    /// (`greens`). Only a script the engine keeps built is read, never any other file.
    pub fn script_text(&self, name: &str) -> Result<(PathBuf, String), String> {
        let script = self.script_named(name).ok_or_else(|| self.no_script_called(name))?;
        let text = std::fs::read_to_string(&script.source).map_err(|err| format!("can't read {}: {err}", script.source.display()))?;
        Ok((script.source.clone(), text))
    }

    /// Writes the script `name` (its file's name, as `Greens.mw`, or a script's plugin name)
    /// as `text`, and has it built again (it is taken up while the game runs once it builds;
    /// [`scripts`](Self::scripts) says when). A name that is no script yet makes a new one, in
    /// the folder the game's scripts were loaded from: then it must be a plain file name
    /// ending `.mw` (Meadow) or `.hs` (Haskell). Nothing outside that folder is written.
    /// Returns the file written, and whether it is a new script.
    pub fn write_script(&mut self, name: &str, text: &str) -> Result<(PathBuf, bool), String> {
        if text.len() > MAX_SCRIPT {
            return Err(format!("a script is at most {} MiB", MAX_SCRIPT >> 20));
        }
        if let Some(source) = self.script_named(name).map(|script| script.source.clone()) {
            written_whole(&source, text)?;
            // Built again even if the file's time and length come out as they were.
            if let Some(script) = self.native.scripts.iter_mut().find(|script| script.source == source) {
                script.built = None;
            }
            return Ok((source, false));
        }
        let plain = super::api::plain_file_name(name) && name.split('.').count() == 2;
        // As the engine finds scripts: `.mw` and `.hs`, as they are spelt.
        let kind = name.rsplit_once('.').map(|(_, kind)| kind);
        if !plain || !matches!(kind, Some("mw" | "hs")) {
            return Err(format!("{}; a new script is a plain file name ending `.mw` (Meadow) or `.hs` (Haskell), as `Chase.mw`", self.no_script_called(name)));
        }
        let folder = match self.native.script_folders.as_slice() {
            [folder] => folder.clone(),
            [] => return Err("this game loads no folder of scripts, so there is nowhere to put a new one".to_owned()),
            _ => return Err("this game loads scripts from more than one folder, so where a new one goes isn't known".to_owned()),
        };
        let source = folder.join(name);
        // A file of that name the engine doesn't keep built (made since the game began) is
        // someone's own, and not written over.
        if source.exists() {
            return Err(format!("{} is there and is not one of the game's scripts; it is left as it is", source.display()));
        }
        // Its plugin is named after it: a name another script or plugin has already would be
        // built over that one's library, or never loaded.
        let plugin = name.split('.').next().unwrap_or_default().to_lowercase();
        let taken = self.native.scripts.iter().any(|script| script.name == plugin)
            || self.native_plugins().loaded().any(|(loaded, _)| loaded.eq_ignore_ascii_case(&plugin));
        if taken {
            return Err(format!("the game has a script or plugin called `{plugin}` already; plugins are named after their scripts, so give this one another name"));
        }
        written_whole(&source, text)?;
        // Built on the next frame, as a script saved since it was last built is.
        self.native.scripts.push(Script { name: plugin, source: source.clone(), out: folder.join(".mira").join("build"), built: None, building: None, problem: None });
        Ok((source, true))
    }

    /// A script the engine keeps by its whole path (two of one file name in two folders are
    /// two), its file's name, or its plugin's.
    fn script_named(&self, name: &str) -> Option<&Script> {
        let whole = |script: &&Script| script.source.as_path() == Path::new(name);
        let file = |script: &&Script| script.source.file_name().and_then(|file| file.to_str()) == Some(name);
        let scripts = &self.native.scripts;
        scripts.iter().find(whole).or_else(|| scripts.iter().find(file)).or_else(|| scripts.iter().find(|script| script.name == name))
    }

    fn no_script_called(&self, name: &str) -> String {
        let known: Vec<String> = self.native.scripts.iter().filter_map(|script| Some(script.source.file_name()?.to_string_lossy().into_owned())).collect();
        match known.is_empty() {
            true => format!("there is no script called `{name}`, and the game has none"),
            false => format!("there is no script called `{name}`; the game's are {}", known.join(", ")),
        }
    }

    /// Whether any script is being built at this moment.
    pub fn scripts_building(&self) -> bool {
        self.native.scripts.iter().any(|script| script.building.is_some())
    }

    /// Takes in the builds that have finished, and begins one for each script saved since it
    /// was last built. Once a frame.
    pub(super) fn keep_scripts_built(&mut self) {
        let mut scripts = std::mem::take(&mut self.native.scripts);
        for script in &mut scripts {
            if let Some(finished) = script.building.as_ref().and_then(|building| building.try_recv().ok()) {
                script.building = None;
                match finished {
                    Ok(library) => {
                        if script.problem.take().is_some() {
                            log::info!("the script {} builds again", script.source.display());
                        }
                        // One that never built before is not loaded yet; one that was is
                        // seen to have changed and loaded again by the plugins' own watch.
                        let loaded = self.native.plugins.iter().any(|plugin| plugin.source == library);
                        if !loaded {
                            if let Err(err) = self.load_native_plugin(&library) {
                                log::error!("the script {} was built and could not be loaded: {err:#}", script.source.display());
                                // Told of where its problems are, not taken for one that runs.
                                script.problem = Some(format!("it was built, and does not load: {err:#}"));
                            }
                        }
                    }
                    Err(said) => {
                        log::error!("the script {} does not build; the game goes on with the last that did:\n{said}", script.source.display());
                        script.problem = Some(said);
                    }
                }
            }
            let now = stamp(&script.source);
            if script.building.is_none() && now.is_some() && now != script.built {
                script.built = now;
                let (done, building) = mpsc::channel();
                let (name, source, out) = (script.name.clone(), script.source.clone(), script.out.clone());
                let began = std::thread::Builder::new().name(format!("building {name}")).spawn(move || {
                    let _ = done.send(build(&name, &source, &out));
                });
                match began {
                    Ok(_) => script.building = Some(building),
                    Err(err) => log::error!("no thread to build {} on: {err}", script.source.display()),
                }
            }
        }
        // Scripts loaded while these were looked at (there are none today) are kept too.
        scripts.append(&mut self.native.scripts);
        self.native.scripts = scripts;
    }
}

/// A definition being renamed in a script, beside the game: MeadowBoot reads the script,
/// says what each name means, and checks the script renamed (some seconds).
pub(super) struct Renaming {
    source: PathBuf,
    /// The script's text as it was when the rename began: one saved since is not written over.
    was: String,
    id: String,
    to: String,
    done: mpsc::Receiver<Result<String, String>>,
}

/// A rename that has finished: made, or why not.
#[derive(Clone, Debug, PartialEq)]
pub struct ScriptRenamed {
    /// Counted from 1 since the game began: what has been told of, and what not.
    pub number: u64,
    pub script: PathBuf,
    /// The declaration's id as it was (`value:area`), and the name asked for.
    pub id: String,
    pub to: String,
    /// Why it wasn't made, if it wasn't.
    pub problem: Option<String>,
}

/// The most renames kept to be told of.
const MOST_RENAMES_KEPT: usize = 32;

impl App {
    /// Renames the definition `id` (as the script's tree has it: `value:area`, `type:Shape`,
    /// `type:Shape/Circle`) in the Meadow script `script` (its file's name, as `Greens.mw`, or
    /// its plugin's) to `to`: where it is declared, and wherever a name in the script means
    /// it, by what MeadowBoot says of it. Done beside the game, as MeadowBoot takes some
    /// seconds: the script is written once the rename is checked to change what nothing else
    /// means (a new name a parameter would take over is refused), and built again as any
    /// script saved is. [`script_renames`](Self::script_renames) says how it went. Returns
    /// the script's file.
    pub fn rename_in_script(&mut self, script: &str, id: &str, to: &str) -> Result<PathBuf, String> {
        let (source, text) = self.script_text(script)?;
        if source.extension().is_none_or(|kind| kind != "mw") {
            return Err(format!("{} is not a Meadow script: only Meadow scripts are renamed in", source.display()));
        }
        if self.native.renaming.iter().any(|renaming| renaming.source == source) {
            return Err(format!("{} is being renamed in already; wait until that is done", source.display()));
        }
        if id.len() > 1024 || to.len() > 1024 {
            return Err("that is no name".to_owned());
        }
        let (done, heard) = mpsc::channel();
        let (path, was, wanted, name) = (source.clone(), text.clone(), id.to_owned(), to.to_owned());
        std::thread::Builder::new()
            .name(format!("renaming in {}", source.display()))
            .spawn(move || {
                let _ = done.send(super::edit::rename_in(&path, &was, &wanted, &name));
            })
            .map_err(|err| format!("no thread to rename on: {err}"))?;
        self.native.renaming.push(Renaming { source: source.clone(), was: text, id: id.to_owned(), to: to.to_owned(), done: heard });
        Ok(source)
    }

    /// Whether a rename is under way in any script.
    pub fn script_renaming(&self) -> bool {
        !self.native.renaming.is_empty()
    }

    /// The renames that have finished lately, oldest first: each made, or why not.
    pub fn script_renames(&self) -> impl Iterator<Item = &ScriptRenamed> {
        self.native.renamed.iter()
    }

    /// Keeps a rename that has finished, to be told of: the last few are kept.
    pub(crate) fn tell_renamed(&mut self, script: &Path, id: &str, to: &str, problem: Option<String>) {
        self.native.renames_told += 1;
        let number = self.native.renames_told;
        self.native.renamed.push(ScriptRenamed { number, script: script.to_owned(), id: id.to_owned(), to: to.to_owned(), problem });
        if self.native.renamed.len() > MOST_RENAMES_KEPT {
            self.native.renamed.remove(0);
        }
    }

    /// Takes in the renames that have finished, writing each that holds. Once a frame.
    pub(super) fn keep_renames(&mut self) {
        let mut renaming = std::mem::take(&mut self.native.renaming);
        renaming.retain(|renaming| {
            let finished = match renaming.done.try_recv() {
                Ok(finished) => finished,
                Err(mpsc::TryRecvError::Empty) => return true,
                Err(mpsc::TryRecvError::Disconnected) => Err("the rename stopped before it was done".to_owned()),
            };
            let made = finished.and_then(|text| {
                // Saved since the rename began: what was saved is kept.
                let now = std::fs::read_to_string(&renaming.source).map_err(|err| format!("can't read {}: {err}", renaming.source.display()))?;
                if now != renaming.was {
                    return Err(format!("{} was changed while it was being renamed in, and is left as it was saved", renaming.source.display()));
                }
                // By its whole path: another script of its file's name is not it.
                self.write_script(&renaming.source.display().to_string(), &text).map(|_| ())
            });
            match &made {
                Ok(()) => log::info!("{} renamed `{}` in {}", renaming.id, renaming.to, renaming.source.display()),
                Err(problem) => log::warn!("{} was not renamed `{}` in {}: {problem}", renaming.id, renaming.to, renaming.source.display()),
            }
            self.tell_renamed(&renaming.source, &renaming.id, &renaming.to, made.err());
            false
        });
        // Begun while these were looked at (there are none today): kept too.
        renaming.append(&mut self.native.renaming);
        self.native.renaming = renaming;
    }
}

/// The longest script that may be written through [`App::write_script`].
const MAX_SCRIPT: usize = 4 << 20;

/// Writes `text` to `path` whole: to a file beside it first, then put in its place, so a
/// build that begins meanwhile never reads half of it.
///
/// The file beside it is a new one of this call's own (never one already there, nor a link
/// someone put there to have the text written elsewhere), and a script that is a link is not
/// written through.
fn written_whole(path: &Path, text: &str) -> Result<(), String> {
    use std::io::Write;
    use std::sync::atomic::{AtomicU64, Ordering};
    static WRITES: AtomicU64 = AtomicU64::new(0);
    if std::fs::symlink_metadata(path).is_ok_and(|found| found.file_type().is_symlink()) {
        return Err(format!("{} is a link to somewhere else, and is not written through", path.display()));
    }
    let mut beside = path.as_os_str().to_owned();
    beside.push(format!(".{}-{}.writing", std::process::id(), WRITES.fetch_add(1, Ordering::Relaxed)));
    let beside = PathBuf::from(beside);
    let written = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&beside)
        .and_then(|mut file| file.write_all(text.as_bytes()).and_then(|()| file.sync_all()));
    if let Err(err) = written {
        if !matches!(err.kind(), std::io::ErrorKind::AlreadyExists) {
            let _ = std::fs::remove_file(&beside);
        }
        return Err(format!("can't write {}: {err}", beside.display()));
    }
    std::fs::rename(&beside, path).map_err(|err| {
        let _ = std::fs::remove_file(&beside);
        format!("can't write {}: {err}", path.display())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An older MeadowBoot fails in the bindings, which reads like a fault in mira or the
    /// script; it is told for what it is, and a script's own mistake is left as it was said.
    #[test]
    fn bindings_that_do_not_build_point_at_the_meadowboot() {
        let boot = Path::new("C:/old/MeadowBoot.exe");
        let old = "C:/game/.mira/build/meadow/Mira: Mira/src/Lib.mw:512:1: `Float` does not implement `Div`\n   Blocked script_world: Mira did not build";
        let told = with_bindings_told(old, boot);
        assert!(told.starts_with(old), "{told}");
        assert!(told.contains("C:/old/MeadowBoot.exe") && told.contains("docs/PLUGINS.md") && told.contains("MIRA_MEADOWBOOT"), "{told}");
        let mine = "script_world/src/Main.mw:3:5: unknown name `speed`";
        assert_eq!(with_bindings_told(mine, boot), mine);
    }

    /// A turn's file that for a moment can't be made for being denied (on Windows, one another
    /// program is still deleting, or a virus scanner has open) is waited for, not taken for one
    /// that can never be made. Something in its place that goes away stands in for that here:
    /// Windows denies making a file where a folder is.
    #[test]
    fn a_turn_denied_for_a_moment_is_waited_for() {
        let dir = std::env::temp_dir().join(format!("mira-turn-denied-{}", std::process::id()));
        let file = dir.join("building");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&file).unwrap();
        let going = file.clone();
        let clearing = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(300));
            std::fs::remove_dir(&going).unwrap();
        });
        let turn = Turn::take(&file);
        assert!(turn.is_ok(), "{:?}", turn.err());
        drop(turn);
        clearing.join().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A turn held by a build still under way is not taken from it, however long the build
    /// takes; and one that has become another's is not taken away by the first.
    #[test]
    fn a_turn_is_not_taken_from_a_build_still_under_way() {
        let dir = std::env::temp_dir().join(format!("mira-turn-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("building");
        let _ = std::fs::remove_file(&file);
        let held = Turn::take(&file).unwrap();
        // As if it had been building for ten minutes: its next beat says it still is.
        std::fs::File::options()
            .append(true)
            .open(&file)
            .unwrap()
            .set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(600))
            .unwrap();
        // Waits for that beat, however late a busy machine makes it.
        let waited = std::time::Instant::now();
        while std::fs::metadata(&file).unwrap().modified().unwrap().elapsed().is_ok_and(|age| age > TURN_STALE) {
            assert!(waited.elapsed() < std::time::Duration::from_secs(60), "the holder never said it was still building");
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        let (taken, heard) = std::sync::mpsc::channel();
        let other = file.clone();
        std::thread::spawn(move || {
            let turn = Turn::take(&other);
            let had = turn.is_ok();
            drop(turn);
            let _ = taken.send(had);
        });
        assert!(heard.recv_timeout(std::time::Duration::from_secs(1)).is_err(), "taken from a build under way");
        drop(held);
        assert_eq!(heard.recv_timeout(std::time::Duration::from_secs(60)), Ok(true), "had when it was done");

        // A turn whose file has become another's leaves that file be.
        let first = Turn::take(&file).unwrap();
        std::fs::write(&file, "someone else").unwrap();
        drop(first);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "someone else");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Two scripts of one file name, in two folders, are two: each is reached by its whole
    /// path, and a rename asked for by one's path is made in that one alone.
    #[test]
    fn two_scripts_of_one_file_name_are_told_apart_by_their_paths() {
        let root = std::env::temp_dir().join(format!("mira-two-scripts-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let text = "fun area (r : Float) : Float = r * r

fun main () : Float = area 2.0
";
        let mut app = App::new();
        let mut files = Vec::new();
        for folder in ["a", "b"] {
            let file = root.join(folder).join("Shapes.mw");
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(&file, text).unwrap();
            app.native.scripts.push(Script { name: "shapes".into(), built: stamp(&file), out: root.join(folder).join(".mira").join("build"), source: file.clone(), building: None, problem: None });
            files.push(file);
        }
        assert_eq!(app.script_text(&files[1].display().to_string()).unwrap().0, files[1]);
        assert_eq!(app.script_text("Shapes.mw").unwrap().0, files[0], "by its file's name: the first");
        if std::process::Command::new(super::super::syntax::meadowboot()).arg("--version").output().is_err() {
            eprintln!("skipped the rename: no MeadowBoot here");
            let _ = std::fs::remove_dir_all(&root);
            return;
        }
        app.native.hot_reload = false;
        app.rename_in_script(&files[1].display().to_string(), "value:area", "square").unwrap();
        let began = std::time::Instant::now();
        while app.script_renaming() {
            assert!(began.elapsed() < std::time::Duration::from_secs(120), "never renamed");
            app.keep_renames();
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert_eq!(app.script_renames().last().and_then(|renamed| renamed.problem.clone()), None);
        assert_eq!(std::fs::read_to_string(&files[1]).unwrap(), text.replace("area", "square"));
        assert_eq!(std::fs::read_to_string(&files[0]).unwrap(), text, "the other of its name is left");
        let _ = std::fs::remove_dir_all(&root);
    }
}
