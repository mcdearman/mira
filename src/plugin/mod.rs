//! Native plugins: shared libraries, in any language that can export C functions, that add
//! components and systems to a running app and are reloaded when they are rebuilt.
//!
//! The contract is `include/mira.h`. A plugin exports `mira_plugin_abi_version`,
//! `mira_plugin_load` and (optionally) `mira_plugin_unload`; the engine hands it a table of
//! functions for defining components, adding systems and, inside a system, walking a query
//! and queueing changes. Rust plugins use the `mira_plugin` crate over the same interface.
//!
//! # Hot reload
//!
//! Each plugin's file is checked a few times a second. Once a changed file has stopped
//! changing, the new library is loaded, the old one is told to unload, and the plugin's load
//! function runs again. Its new systems take the places of the old ones of the same name, so
//! the order systems run in is unchanged. Component values and state blocks live in the
//! engine and are untouched, so the world carries on from where it was with new code. If the
//! new library can't be opened, the old one keeps running.
//!
//! Each version is loaded from a private copy of the file, since a library that is in use
//! can't be reliably overwritten or re-opened under the same path.
//!
//! # Trust
//!
//! A plugin is native code in the engine's process: it can crash it or corrupt memory, and
//! nothing here can prevent that. Load only plugins you would be willing to link statically.

mod api;
mod events;
mod hooks;
pub mod scripts;
pub mod edit;
pub mod names;
pub mod syntax;
mod system;

pub use api::WallClock;
pub use events::PluginEvents;
pub use mira_plugin::sys::{MiraApi, MiraApp};
pub(crate) use system::ImageNames;

#[cfg(test)]
mod tests;

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU64, Ordering},
        Mutex,
    },
    time::{Duration, Instant, SystemTime},
};

use anyhow::{bail, Context as _};
use libloading::Library;
use mira_plugin::sys;

use self::api::{Registrar, StateBlock};
use crate::{
    app::{App, Stage},
    ecs::{BoxedSystem, SystemOwner},
};

/// The stages a plugin can add systems to.
const STAGES: [Stage; 7] = [
    Stage::Startup,
    Stage::First,
    Stage::PreUpdate,
    Stage::FixedUpdate,
    Stage::Update,
    Stage::PostUpdate,
    Stage::Last,
];

type LoadFn = unsafe extern "C" fn(*const MiraApi, *mut MiraApp) -> i32;

/// One plugin loads at a time, in the whole process. A plugin's load may start a language
/// runtime that every plugin in that language shares, and such a runtime
/// can't be started from two threads at once: the second caller is told it is already
/// running while the first is still starting it. Apps load their plugins one after another
/// anyway; this is for several apps in one process, as in the tests.
static LOADING: Mutex<()> = Mutex::new(());

/// The entry points of a plugin linked into the program (`App::load_linked_plugin`), as the
/// plugin names them: `mira_plugin_abi_version`, `mira_plugin_load` and, if it has it,
/// `mira_plugin_flags`.
#[derive(Clone, Copy)]
pub struct LinkedPlugin {
    pub abi_version: unsafe extern "C" fn() -> u32,
    pub load: unsafe extern "C" fn(*const MiraApi, *mut MiraApp) -> i32,
    pub flags: Option<unsafe extern "C" fn() -> u32>,
}

/// A file's modification time and size: enough to tell that it was rebuilt.
type Stamp = (SystemTime, u64);

fn stamp(path: &Path) -> Option<Stamp> {
    let meta = std::fs::metadata(path).ok()?;
    Some((meta.modified().ok()?, meta.len()))
}

/// The file name a shared library called `name` has on this platform: `libname.dylib`,
/// `libname.so` or `name.dll`.
pub fn library_file_name(name: &str) -> String {
    format!(
        "{}{name}{}",
        std::env::consts::DLL_PREFIX,
        std::env::consts::DLL_SUFFIX
    )
}

/// Where Cargo puts the workspace's `cdylib` crates for the running build profile: the
/// directory of the current executable, or its parent for examples and tests.
pub fn cargo_library_path(name: &str) -> PathBuf {
    let exe = std::env::current_exe().unwrap_or_default();
    let mut dir = exe.parent().unwrap_or(Path::new(".")).to_owned();
    if dir.ends_with("examples") || dir.ends_with("deps") {
        dir.pop();
    }
    dir.join(library_file_name(name))
}

/// Deletes a private library copy when dropped, unless it is kept.
struct TempCopy(Option<PathBuf>);

impl TempCopy {
    fn keep(mut self) -> PathBuf {
        self.0.take().unwrap()
    }
}

impl Drop for TempCopy {
    fn drop(&mut self) {
        if let Some(path) = &self.0 {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// Removes copies left behind by apps that were killed before they could clean up.
fn sweep_stale_copies(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let day = Duration::from_secs(24 * 60 * 60);
    for entry in entries.flatten() {
        let old = entry
            .metadata()
            .and_then(|m| m.modified())
            .is_ok_and(|t| t.elapsed().is_ok_and(|age| age > day));
        if old {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

struct Loaded {
    name: String,
    source: PathBuf,
    owner: SystemOwner,
    library: Option<Library>,
    /// The private copy `library` was opened from.
    copy: Option<PathBuf>,
    /// The version of the file that is loaded.
    current: Option<Stamp>,
    /// A newer version seen on the last check, waiting to see whether it is still changing.
    settling: Option<Stamp>,
    /// A version that failed to load, so it isn't retried until the file changes again.
    rejected: Option<Stamp>,
    /// Runtime-defined components whose destructors live in `library`.
    components: Vec<u32>,
    /// The components its systems read or write, whose layout other plugins may not change.
    uses: Vec<crate::ecs::ComponentKey>,
    generation: u32,
    /// The plugin asked never to be unmapped (`MIRA_PLUGIN_KEEP_LOADED`).
    keep_loaded: bool,
    /// Its entry points are linked into the program: there is no library, and nothing to reload.
    linked: bool,
}

impl Loaded {
    /// Lets go of a library version: closes it, or for a plugin whose runtime can't be
    /// unloaded, leaves it mapped and merely stops using it.
    fn close(&mut self) {
        if let Some(library) = self.library.take() {
            if self.keep_loaded {
                std::mem::forget(library);
            }
        }
        if let Some(copy) = self.copy.take() {
            let _ = std::fs::remove_file(copy);
        }
    }
}

/// The app's native plugins. Reach it through `App::native_plugins`.
pub struct NativePlugins {
    plugins: Vec<Loaded>,
    /// The scripts the engine builds itself, and keeps built.
    scripts: Vec<scripts::Script>,
    /// The folders scripts were loaded from, where a new one is written.
    script_folders: Vec<PathBuf>,
    /// Renames under way in scripts, and the last of those finished, by number.
    renaming: Vec<scripts::Renaming>,
    renamed: Vec<scripts::ScriptRenamed>,
    renames_told: u64,
    /// Each plugin's state blocks, by its name and theirs.
    states: HashMap<(String, String), StateBlock>,
    last_check: Option<Instant>,
    /// How often plugin files are checked for changes.
    pub check_interval: Duration,
    /// Set to false to stop reloading changed plugins.
    pub hot_reload: bool,
}

impl Drop for Loaded {
    fn drop(&mut self) {
        // The app is ending (its world went first): the plugin is told, as on a reload, so
        // that it can finish what it was doing (write a file, stop its runtime).
        if let Some(library) = &self.library {
            // SAFETY: calling into the plugin, as trusted as when it was loaded.
            unsafe {
                if let Ok(unload) = library.get::<unsafe extern "C" fn()>(b"mira_plugin_unload\0") {
                    unload();
                }
            }
        }
        self.close();
    }
}

impl Default for NativePlugins {
    fn default() -> Self {
        Self {
            plugins: Vec::new(),
            scripts: Vec::new(),
            script_folders: Vec::new(),
            renaming: Vec::new(),
            renamed: Vec::new(),
            renames_told: 0,
            states: HashMap::new(),
            last_check: None,
            check_interval: Duration::from_millis(200),
            hot_reload: true,
        }
    }
}

impl NativePlugins {
    /// The names of the loaded plugins, with how many times each has been loaded.
    pub fn loaded(&self) -> impl Iterator<Item = (&str, u32)> {
        self.plugins
            .iter()
            .filter(|p| p.library.is_some() || p.linked)
            .map(|p| (p.name.as_str(), p.generation))
    }
}

impl App {
    /// Loads a native plugin from a shared library and keeps it up to date as the file
    /// changes. Call it after adding the engine plugins whose components it uses.
    pub fn load_native_plugin(&mut self, path: impl AsRef<Path>) -> anyhow::Result<&mut Self> {
        let source = path.as_ref().to_owned();
        let name = source
            .file_stem()
            .and_then(|s| s.to_str())
            .map(|s| s.strip_prefix(std::env::consts::DLL_PREFIX).unwrap_or(s))
            .context("plugin path has no file name")?
            .to_owned();
        if self.native.plugins.iter().any(|p| p.name == name) {
            bail!("a plugin named `{name}` is already loaded");
        }
        let mut plugin = Loaded {
            owner: self.native.plugins.len() as SystemOwner + 1,
            name,
            source,
            library: None,
            copy: None,
            current: None,
            settling: None,
            rejected: None,
            components: Vec::new(),
            uses: Vec::new(),
            generation: 0,
            keep_loaded: false,
            linked: false,
        };
        install(self, &mut plugin)?;
        self.native.plugins.push(plugin);
        Ok(self)
    }

    /// Loads a plugin that comes with the app, opened where it is and never reloaded: a
    /// phone's way, where the library is part of the app. On Android its file name alone,
    /// `lib<name>.so`, finds it among the app's own libraries.
    pub fn load_bundled_plugin(&mut self, path: impl AsRef<Path>) -> anyhow::Result<&mut Self> {
        let path = path.as_ref();
        let file = path.display().to_string();
        let name = path
            .file_stem()
            .and_then(|s| s.to_str())
            .map(|s| s.strip_prefix(std::env::consts::DLL_PREFIX).unwrap_or(s))
            .context("plugin path has no file name")?
            .to_owned();
        // SAFETY: as for any plugin: opening it runs its initializers, and calling it its code.
        let (library, load, flags) = unsafe {
            let library = Library::new(path).with_context(|| format!("can't open the plugin {file}"))?;
            let abi = (*library.get::<unsafe extern "C" fn() -> u32>(b"mira_plugin_abi_version\0").context("it doesn't export `mira_plugin_abi_version`")?)();
            let load = *library.get::<LoadFn>(b"mira_plugin_load\0").context("it doesn't export `mira_plugin_load`")?;
            let flags = library.get::<unsafe extern "C" fn() -> u32>(b"mira_plugin_flags\0").map_or(0, |flags| flags());
            if abi != sys::MIRA_ABI_VERSION {
                bail!("{file} was built for plugin interface version {abi}, and this engine speaks version {}", sys::MIRA_ABI_VERSION);
            }
            (library, load, flags)
        };
        self.start_fixed_plugin(&name, Some(library), load, flags)
    }

    /// Loads a plugin whose entry points are linked into the program, as a static library is:
    /// how a plugin goes into an iOS app, where no library may be opened. It is not reloaded.
    pub fn load_linked_plugin(&mut self, name: &str, entry: LinkedPlugin) -> anyhow::Result<&mut Self> {
        // SAFETY: the entry points are the plugin's own, linked in; calling them is as safe
        // as the plugin is.
        let (abi, flags) = unsafe { ((entry.abi_version)(), entry.flags.map_or(0, |flags| flags())) };
        if abi != sys::MIRA_ABI_VERSION {
            bail!("the plugin `{name}` was built for plugin interface version {abi}, and this engine speaks version {}", sys::MIRA_ABI_VERSION);
        }
        self.start_fixed_plugin(name, None, entry.load, flags)
    }

    /// Starts a plugin that is never reloaded: one bundled with the app, or linked into it.
    fn start_fixed_plugin(&mut self, name: &str, library: Option<Library>, load: LoadFn, flags: u32) -> anyhow::Result<&mut Self> {
        if self.native.plugins.iter().any(|p| p.name == name) {
            bail!("a plugin named `{name}` is already loaded");
        }
        let mut plugin = Loaded {
            owner: self.native.plugins.len() as SystemOwner + 1,
            name: name.to_owned(),
            // No file to watch: nothing to reload it from.
            source: PathBuf::new(),
            library: None,
            copy: None,
            current: None,
            settling: None,
            rejected: None,
            components: Vec::new(),
            uses: Vec::new(),
            generation: 0,
            keep_loaded: false,
            linked: false,
        };
        let _loading = LOADING.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        start(self, &mut plugin, library, load, flags, None)?;
        self.native.plugins.push(plugin);
        Ok(self)
    }

    pub fn native_plugins(&mut self) -> &mut NativePlugins {
        &mut self.native
    }

    /// Each plugin loaded, by name, and how many times it has been loaded (1 at first, more
    /// for each reload).
    pub fn plugins_loaded(&self) -> impl Iterator<Item = (&str, u32)> {
        self.native.loaded()
    }

    /// Reloads every plugin whose file has changed, right now, without waiting for the file
    /// to settle. Returns how many were reloaded. The frame loop does this by itself (with
    /// the wait); call it when you know a build has just finished.
    pub fn reload_native_plugins(&mut self) -> usize {
        let mut plugins = std::mem::take(&mut self.native.plugins);
        let mut reloaded = 0;
        for plugin in &mut plugins {
            let now = stamp(&plugin.source);
            if now.is_some() && now != plugin.current && try_reload(self, plugin, now) {
                reloaded += 1;
            }
        }
        self.native.plugins = plugins;
        reloaded
    }

    /// Called once a frame.
    pub(crate) fn check_native_plugins(&mut self) {
        // Arrivals that came while the registry of types was lent out, told of now.
        hooks::tell_pending(&mut self.world);
        if !self.native.renaming.is_empty() {
            self.keep_renames();
        }
        if self.native.hot_reload && !self.native.scripts.is_empty() {
            self.keep_scripts_built();
        }
        let host = &mut self.native;
        if !host.hot_reload || host.plugins.is_empty() {
            return;
        }
        if host
            .last_check
            .is_some_and(|t| t.elapsed() < host.check_interval)
        {
            return;
        }
        host.last_check = Some(Instant::now());

        let mut plugins = std::mem::take(&mut host.plugins);
        for plugin in &mut plugins {
            let now = stamp(&plugin.source);
            if now.is_none() || now == plugin.current || now == plugin.rejected {
                plugin.settling = None;
            } else if now == plugin.settling {
                // Unchanged since the last check: the compiler has finished writing it.
                plugin.settling = None;
                try_reload(self, plugin, now);
            } else {
                plugin.settling = now;
            }
        }
        self.native.plugins = plugins;
    }
}

fn try_reload(app: &mut App, plugin: &mut Loaded, version: Option<Stamp>) -> bool {
    match install(app, plugin) {
        Ok(()) => {
            log::info!(
                "reloaded plugin `{}` (load {})",
                plugin.name,
                plugin.generation
            );
            true
        }
        Err(err) => {
            log::error!("could not reload plugin `{}`: {err:#}", plugin.name);
            plugin.rejected = version;
            false
        }
    }
}

/// Loads the current version of the plugin's file, replacing whatever version was loaded.
/// On an error before the new library has been opened and checked, the old version is left
/// running untouched.
fn install(app: &mut App, plugin: &mut Loaded) -> anyhow::Result<()> {
    let version =
        stamp(&plugin.source).with_context(|| format!("can't read {}", plugin.source.display()))?;

    // This user's alone: a library put where this is about to open one would run as the game.
    let dir = crate::private_temp::private_temp("mira-plugins")?;
    static SWEEP: std::sync::Once = std::sync::Once::new();
    SWEEP.call_once(|| sweep_stale_copies(&dir));
    // Never reuse a name: overwriting a library that is loaded (even by another app in this
    // process) changes code that is running, and macOS kills the process for it.
    static SERIAL: AtomicU64 = AtomicU64::new(0);
    let copy = dir.join(format!(
        "{}-{}-{}{}",
        std::process::id(),
        SERIAL.fetch_add(1, Ordering::Relaxed),
        plugin.name,
        std::env::consts::DLL_SUFFIX
    ));
    std::fs::copy(&plugin.source, &copy)?;
    let copy = TempCopy(Some(copy));

    let _loading = LOADING
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());

    // SAFETY: loading a library runs its initializers, and calling into it runs its code;
    // both are as safe as the plugin is. That is the trust a native plugin is given.
    let (library, load, flags) = unsafe {
        let library = Library::new(copy.0.as_ref().unwrap())
            .with_context(|| format!("can't open {}", plugin.source.display()))?;
        let abi = *library
            .get::<unsafe extern "C" fn() -> u32>(b"mira_plugin_abi_version\0")
            .context("it doesn't export `mira_plugin_abi_version`")?;
        let abi = abi();
        if abi != sys::MIRA_ABI_VERSION {
            bail!(
                "it was built for plugin interface version {abi}, and this engine speaks \
                 version {}",
                sys::MIRA_ABI_VERSION
            );
        }
        let load = *library
            .get::<LoadFn>(b"mira_plugin_load\0")
            .context("it doesn't export `mira_plugin_load`")?;
        let flags = library
            .get::<unsafe extern "C" fn() -> u32>(b"mira_plugin_flags\0")
            .map_or(0, |flags| flags());
        (library, load, flags)
    };
    start(app, plugin, Some(library), load, flags, Some(version))?;
    plugin.copy = Some(copy.keep());
    Ok(())
}

/// Starts a plugin from its load function, replacing whatever version of it was running:
/// from `library`, or from the program itself where its entry points are linked in. On an
/// error the plugin's systems are gone and nothing calls into it again.
fn start(app: &mut App, plugin: &mut Loaded, library: Option<Library>, load: LoadFn, flags: u32, version: Option<Stamp>) -> anyhow::Result<()> {
    // From here on the old version is being replaced.
    let first_load = plugin.generation == 0;
    retire(app, plugin);
    plugin.keep_loaded = flags & sys::MIRA_PLUGIN_KEEP_LOADED != 0;
    plugin.generation += 1;
    plugin.current = version;
    plugin.rejected = None;

    let used_elsewhere = app
        .native
        .plugins
        .iter()
        .filter(|other| other.name != plugin.name)
        .flat_map(|other| other.uses.iter().copied())
        .collect();
    let mut registrar = Registrar {
        world: &mut app.world,
        states: &mut app.native.states,
        plugin: &plugin.name,
        used_elsewhere,
        systems: Vec::new(),
        components: Vec::new(),
        orders: Vec::new(),
        required: Vec::new(),
        hooks: Vec::new(),
    };
    // SAFETY: as above. The registrar outlives the call, and the plugin may not keep it.
    let at: *mut std::ffi::c_void = (&raw mut registrar).cast();
    let status = api::while_loading(at, || unsafe { load(&api::API, at.cast()) });
    let Registrar {
        systems,
        components,
        orders,
        required,
        hooks,
        ..
    } = registrar;

    if status != 0 {
        // Its systems are dropped unrun; make sure nothing calls into the library again.
        for component in components {
            app.world.forget_blob_drop(component);
        }
        for stage in STAGES {
            app.schedule_mut(stage)
                .replace_owned(plugin.owner, Vec::new());
        }
        if let Some(library) = library.filter(|_| plugin.keep_loaded) {
            std::mem::forget(library);
        }
        bail!("its load function failed (returned {status})");
    }

    plugin.uses = systems.iter().flat_map(|(_, system)| system.component_keys()).collect();
    let mut by_stage: HashMap<Stage, Vec<BoxedSystem>> = HashMap::new();
    // Each system's order as this load of the plugin gave it; a system it said nothing
    // about is given none, so that a constraint taken out of the code goes away on reload.
    let mut order: Vec<(Stage, String, Vec<String>, Vec<String>)> = Vec::new();
    for (stage, system) in systems {
        let name = crate::ecs::System::name(&system).to_owned();
        let named = |after: bool| {
            orders
                .iter()
                .filter(|(system, is_after, _)| *system == name && *is_after == after)
                .map(|(_, _, other)| other.clone())
                .collect::<Vec<_>>()
        };
        order.push((stage, name.clone(), named(false), named(true)));
        by_stage.entry(stage).or_default().push(Box::new(system));
    }
    // Its hooks, in place of any a version before had: before a late startup runs, so that
    // what that adds is told of too.
    hooks::keep(&mut app.world, plugin.owner, &plugin.name, hooks);
    for stage in STAGES {
        let mut systems = by_stage.remove(&stage).unwrap_or_default();
        if stage == Stage::Startup && app.is_started() {
            // The app's startup has been and gone. A plugin arriving late gets its own, once;
            // a reload doesn't get another.
            if first_load {
                for system in &mut systems {
                    system.initialize(&mut app.world);
                    system.run(&mut app.world);
                }
            }
            systems.clear();
        }
        app.schedule_mut(stage).replace_owned(plugin.owner, systems);
    }
    for (stage, name, before, after) in order {
        app.schedule_mut(stage).set_order(&name, before, after);
    }

    // The parts of the engine the game said it needs, added if they are not there.
    for part in required {
        if part == "voxels" && !app.world.contains_resource::<crate::voxel::VoxelWorld>() {
            if app.is_started() {
                log::warn!("plugin `{}` asked for voxels after the game began: they are made, and are not drawn", plugin.name);
            }
            app.add_plugins(crate::voxel::VoxelPlugin::default());
        }
    }
    plugin.components = components;
    plugin.linked = library.is_none();
    plugin.library = library;
    Ok(())
}

/// Tells the loaded version it is going away and closes it. Its systems stay in the
/// schedules until the caller replaces them, so nothing may run in between.
fn retire(app: &mut App, plugin: &mut Loaded) {
    let Some(library) = &plugin.library else {
        return;
    };
    // Its hooks are let go first: nothing may call into it once it is gone.
    hooks::forget(&mut app.world, plugin.owner);
    // The destructors of its components are about to disappear with it. Until the next
    // version registers new ones, values are leaked rather than destroyed.
    for &component in &plugin.components {
        app.world.forget_blob_drop(component);
    }
    // SAFETY: calling into the plugin, as trusted as when it was loaded.
    unsafe {
        if let Ok(unload) = library.get::<unsafe extern "C" fn()>(b"mira_plugin_unload\0") {
            unload();
        }
    }
    plugin.close();
}
