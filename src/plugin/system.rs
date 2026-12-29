use std::ffi::c_void;

use mira_plugin::sys::{self, MiraSystemFn};

use super::events::PluginEvents;

use crate::{
    asset_server::AssetServer,
    assets::Assets,
    audio::{Audio, Sound, SoundNames},
    ecs::{
        Access, CommandQueue, ComponentKey, Entity, ErasedStorage, FilteredAccess, System, Tick,
        World,
    },
    input::{ButtonInput, KeyCode, Mouse, MouseButton},
    render::{Image, Mesh},
    time::{FixedTime, Time},
};

pub(crate) struct Term {
    pub key: ComponentKey,
    pub access: u32,
    pub name: String,
}

impl Term {
    fn yields_pointer(&self) -> bool {
        matches!(self.access, sys::MIRA_READ | sys::MIRA_WRITE | sys::MIRA_MAYBE_READ | sys::MIRA_MAYBE_WRITE)
    }

    /// Whether an entity must have the component to be visited.
    fn needs(&self) -> bool {
        matches!(self.access, sys::MIRA_READ | sys::MIRA_WRITE | sys::MIRA_WITH | sys::MIRA_CHANGED | sys::MIRA_ADDED)
    }

    fn writes(&self) -> bool {
        matches!(self.access, sys::MIRA_WRITE | sys::MIRA_MAYBE_WRITE)
    }
}

/// Describes `terms` to the access checker, exactly as a typed query would describe itself.
pub(crate) fn access_of(terms: &[Term]) -> FilteredAccess {
    let mut access = FilteredAccess::default();
    for term in terms {
        match term.access {
            sys::MIRA_READ => {
                access.read_key(term.key, &term.name);
                access.with_key(term.key, &term.name);
            }
            sys::MIRA_WRITE => {
                access.write_key(term.key, &term.name);
                access.with_key(term.key, &term.name);
            }
            sys::MIRA_WITH => access.with_key(term.key, &term.name),
            // As `Option<&T>` and `Option<&mut T>`: reaching it, but keeping nothing out.
            sys::MIRA_MAYBE_READ => access.read_key(term.key, &term.name),
            sys::MIRA_MAYBE_WRITE => access.write_key(term.key, &term.name),
            // As `Changed<T>` and `Added<T>`: read before anything is given, and needed there.
            sys::MIRA_CHANGED | sys::MIRA_ADDED => {
                access.filter_read_key(term.key, &term.name);
                access.with_key(term.key, &term.name);
            }
            _ => access.without_key(term.key, &term.name),
        }
    }
    access
}

/// Checks that a system's queries can coexist, by the rules typed systems follow.
pub(crate) fn check_queries(system: &str, queries: &[Vec<Term>]) -> Result<(), String> {
    let mut access = Access::new(system);
    for (index, terms) in queries.iter().enumerate() {
        access.try_add_query(access_of(terms), &format!("query {index}"))?;
    }
    Ok(())
}

/// A system whose body is a function in a native plugin. It has one or more queries, each
/// described by its terms, and deferred commands.
pub(crate) struct DynamicSystem {
    name: String,
    /// In a fixed stage, where "delta" is the fixed timestep.
    fixed: bool,
    run: MiraSystemFn,
    user: *mut c_void,
    /// Query 0 is the one the system was added with.
    queries: Vec<Vec<Term>>,
    queue: CommandQueue,
    /// The entities each query will consider this run; kept to reuse the allocations.
    entities: Vec<Vec<Entity>>,
    /// This system's reader in `PluginEvents`, found by name on its first run.
    reader: Option<u32>,
    access: Option<Access>,
    /// The change tick of its last run: what was added or changed since is new to it.
    last_run: Tick,
}

impl DynamicSystem {
    /// Every component its queries name.
    pub(crate) fn component_keys(&self) -> impl Iterator<Item = ComponentKey> + '_ {
        self.queries.iter().flatten().map(|term| term.key)
    }

    pub(crate) fn new(
        name: String,
        fixed: bool,
        run: MiraSystemFn,
        user: *mut c_void,
        terms: Vec<Term>,
    ) -> Self {
        Self {
            name,
            fixed,
            run,
            user,
            queries: vec![terms],
            queue: CommandQueue::default(),
            entities: Vec::new(),
            reader: None,
            access: None,
            last_run: 0,
        }
    }

    /// Adds a query, returning its number, if it can coexist with the ones already there.
    pub(crate) fn add_query(&mut self, terms: Vec<Term>) -> Result<usize, String> {
        self.queries.push(terms);
        if let Err(conflict) = check_queries(&self.name, &self.queries) {
            self.queries.pop();
            return Err(conflict);
        }
        Ok(self.queries.len() - 1)
    }
}

impl System for DynamicSystem {
    fn name(&self) -> &str {
        &self.name
    }

    fn initialize(&mut self, _world: &mut World) {
        // The queries were checked against each other when the plugin registered them; this
        // records the same access a typed system would, so a conflict can never slip through.
        let mut access = Access::new(self.name.clone());
        for (index, terms) in self.queries.iter().enumerate() {
            access.add_query(access_of(terms), &format!("query {index}"));
        }
        access.read_resource::<Time>();
        access.read_resource::<FixedTime>();
        access.read_resource::<ButtonInput<KeyCode>>();
        access.read_resource::<ButtonInput<MouseButton>>();
        access.read_resource::<Mouse>();
        access.write_resource::<Assets<Mesh>>();
        access.write_resource::<AssetServer>();
        access.read_resource::<crate::signal::Signals>();
        access.write_resource::<Assets<Image>>();
        access.read_resource::<PluginEvents>();
        access.read_resource::<Audio>();
        access.write_resource::<Assets<Sound>>();
        access.write_resource::<SoundNames>();
        access.read_resource::<crate::voxel::VoxelWorld>();
        access.read_resource::<crate::voxel::BlockRegistry>();
        access.read_resource::<crate::actions::Actions>();
        access.read_resource::<crate::render::PointerSight>();
        access.write_resource::<ImageNames>();
        self.access = Some(access);
    }

    fn access(&self) -> Option<&Access> {
        self.access.as_ref()
    }

    fn main_thread_only(&self) -> bool {
        true
    }

    fn run(&mut self, world: &mut World) {
        let tick = world.increment_change_tick();
        let world_ref: &World = world;
        self.entities.resize_with(self.queries.len(), Vec::new);
        let mut cursors = Vec::with_capacity(self.queries.len());
        for (terms, entities) in self.queries.iter().zip(&mut self.entities) {
            // A component nothing has had yet has no storage: none has it. A term that needs it
            // matches nothing, so the system has nothing to do; one that may be without it
            // (or must be) matches as if every entity were without it.
            let Some(storages) = terms
                .iter()
                .map(|term| match world_ref.erased_storage(term.key) {
                    Some(storage) => Some(Some(storage)),
                    None if !term.needs() => Some(None),
                    None => None,
                })
                .collect::<Option<Vec<_>>>()
            else {
                return;
            };
            // Visit the smallest set of entities that could match, as typed queries do.
            entities.clear();
            let driver = terms
                .iter()
                .zip(&storages)
                .filter(|(term, _)| term.needs())
                .filter_map(|(_, storage)| storage.map(|storage| storage.entities()))
                .min_by_key(|entities| entities.len());
            match driver {
                Some(driver) => entities.extend_from_slice(driver),
                None => *entities = world_ref.entities_snapshot(),
            }
            cursors.push(Cursor {
                terms,
                storages,
                entities,
                position: 0,
                last_run: self.last_run,
            });
        }

        let events = world_ref.get_resource::<PluginEvents>();
        if self.reader.is_none() {
            self.reader = events.map(|events| events.reader(&self.name));
        }

        let time = world_ref.get_resource::<Time>();
        let delta = match world_ref.get_resource::<FixedTime>() {
            Some(fixed) if self.fixed => fixed.timestep_secs(),
            _ => time.map_or(0.0, Time::delta_secs),
        };
        let mut context = Context {
            world: world_ref,
            queries: cursors,
            queue: &mut self.queue,
            reader: self.reader,
            tick,
            delta,
            elapsed: time.map_or(0.0, |t| t.elapsed().as_secs_f64()),
            failure: None,
            spawned: Vec::new(),
        };
        // SAFETY: we hold `&mut World`, so nothing else can touch the components the callback
        // reaches through the context, and the context outlives the call.
        let at: *mut c_void = (&raw mut context).cast();
        super::api::while_running(at, || unsafe { (self.run)(at.cast(), self.user) });
        // What it has seen is what was there as it ran, failed or not.
        self.last_run = tick;
        if let Some((message, trace)) = context.failure.take() {
            // As when a typed system panics: what it had queued is lost, and so are the
            // entities it had made to put things on.
            let spawned = std::mem::take(&mut context.spawned);
            self.queue = CommandQueue::default();
            for entity in spawned {
                world.despawn(entity);
            }
            if crate::ecs::guard::active() {
                crate::ecs::guard::raise(message, trace);
            }
            log::error!(target: "plugin", "`{}` failed: {message}\n{trace}", self.name);
            return;
        }
        self.queue.apply(world);
    }
}

/// One query's progress through a run.
struct Cursor<'a> {
    terms: &'a [Term],
    storages: Vec<Option<&'a dyn ErasedStorage>>,
    entities: &'a [Entity],
    position: usize,
    /// The system's last run, for `MIRA_CHANGED` and `MIRA_ADDED`.
    last_run: Tick,
}

impl Cursor<'_> {
    /// Tests `entity` against the terms, and if it matches writes a pointer for each
    /// read/write term to `out`.
    ///
    /// # Safety
    /// `out` must have room for one pointer per read/write term.
    unsafe fn fetch(&self, entity: Entity, tick: Tick, out: *mut *mut c_void) -> bool {
        let last_run = self.last_run;
        let matches = self.terms.iter().zip(&self.storages).all(|(term, storage)| match (term.access, storage) {
            (sys::MIRA_WITHOUT, storage) => !storage.is_some_and(|storage| storage.contains(entity)),
            (sys::MIRA_MAYBE_READ | sys::MIRA_MAYBE_WRITE, _) => true,
            (_, None) => false,
            // SAFETY: the system was given a filter's read of it.
            (sys::MIRA_CHANGED, Some(storage)) => storage.change_ticks(entity).is_some_and(|ticks| ticks.is_changed(last_run)),
            (sys::MIRA_ADDED, Some(storage)) => storage.change_ticks(entity).is_some_and(|ticks| ticks.is_added(last_run)),
            (_, Some(storage)) => storage.contains(entity),
        });
        if !matches {
            return false;
        }
        let mut slot = 0;
        for (term, storage) in self.terms.iter().zip(&self.storages) {
            if !term.yields_pointer() {
                continue;
            }
            // SAFETY: the system has exclusive use of the world while it runs, and its
            // queries were checked not to reach the same component of the same entity twice.
            let value = match (storage.and_then(|storage| storage.value_ptr(entity)), term.needs()) {
                (Some(value), _) => {
                    if let (true, Some(storage)) = (term.writes(), storage) {
                        storage.mark_changed(entity, tick);
                    }
                    value.cast()
                }
                // One it may be without: none.
                (None, false) => std::ptr::null_mut(),
                (None, true) => return false,
            };
            out.add(slot).write(value);
            slot += 1;
        }
        true
    }
}

/// What a `MiraSystem*` points to while a plugin system runs.
pub(crate) struct Context<'a> {
    world: &'a World,
    queries: Vec<Cursor<'a>>,
    pub queue: &'a mut CommandQueue,
    reader: Option<u32>,
    tick: Tick,
    pub delta: f32,
    pub elapsed: f64,
    /// Set when the plugin says this run failed: its message and whatever trace it has.
    pub failure: Option<(String, String)>,
    /// The entities this run has made, in case it fails.
    spawned: Vec<Entity>,
}

impl Context<'_> {
    /// # Safety
    /// `out` must have room for one pointer per read/write term of the query.
    pub(crate) unsafe fn next(&mut self, query: usize, out: *mut *mut c_void) -> Option<Entity> {
        let tick = self.tick;
        let cursor = self.queries.get_mut(query)?;
        while let Some(&entity) = cursor.entities.get(cursor.position) {
            cursor.position += 1;
            if cursor.fetch(entity, tick, out) {
                return Some(entity);
            }
        }
        None
    }

    /// # Safety
    /// As `next`.
    pub(crate) unsafe fn get(&self, query: usize, entity: Entity, out: *mut *mut c_void) -> bool {
        self.queries.get(query).is_some_and(|cursor| {
            self.world.contains_entity(entity) && cursor.fetch(entity, self.tick, out)
        })
    }

    pub(crate) fn rewind(&mut self, query: usize) {
        if let Some(cursor) = self.queries.get_mut(query) {
            cursor.position = 0;
        }
    }

    /// The next event on a channel that this system hasn't read, if any.
    pub(crate) fn next_event(&mut self, event: u32) -> Option<&[u8]> {
        self.world
            .get_resource::<PluginEvents>()?
            .next(self.reader?, event)
    }

    pub(crate) fn spawn(&mut self) -> Entity {
        let entity = self.world.entities().alloc();
        self.spawned.push(entity);
        entity
    }

    pub(crate) fn world(&self) -> &World {
        self.world
    }

    /// A named shape (`shape:cube:1`) from the asset server, made once however often it is
    /// asked for, so a reloaded plugin gets the mesh it had and scenes can save it by name.
    pub(crate) fn shape_mesh(&mut self, name: &str) -> Option<u32> {
        let meshes = self.world.resource_cell::<Assets<Mesh>>()?;
        let server = self.world.resource_cell::<AssetServer>()?;
        // SAFETY: the running system has exclusive use of the world, declared write access to
        // both resources, and holds no other reference to them.
        let ((meshes, ticks), (server, _)) = unsafe {
            (
                meshes.get_mut::<Assets<Mesh>>(),
                server.get_mut::<AssetServer>(),
            )
        };
        ticks.changed = self.tick;
        match server.shape(meshes, name) {
            Ok(handle) => Some(handle.id()),
            Err(err) => {
                log::error!(target: "plugin", "{err:#}");
                None
            }
        }
    }

    /// An image by name from the asset server, loading it if this is the first time.
    pub(crate) fn load_image(&mut self, name: &str) -> Option<u32> {
        let images = self.world.resource_cell::<Assets<Image>>()?;
        let server = self.world.resource_cell::<AssetServer>()?;
        // SAFETY: as in `shape_mesh`.
        let ((images, ticks), (server, _)) = unsafe {
            (
                images.get_mut::<Assets<Image>>(),
                server.get_mut::<AssetServer>(),
            )
        };
        ticks.changed = self.tick;
        Some(server.load_image(images, name).id())
    }

    /// The image a plugin made under a name: the one made before under that name, its pixels
    /// made anew, or a new one. Named in the asset server too, where there is one, so that
    /// scenes can save it. None in an app without images.
    pub(crate) fn made_image(&mut self, name: &str, image: Image) -> Option<u32> {
        let images = self.world.resource_cell::<Assets<Image>>()?;
        let names = self.world.resource_cell::<ImageNames>()?;
        // SAFETY: as in `shape_mesh`: the running system declared write access to both.
        let ((images, ticks), (names, _)) = unsafe { (images.get_mut::<Assets<Image>>(), names.get_mut::<ImageNames>()) };
        ticks.changed = self.tick;
        if let Some(known) = names.0.get(name) {
            // The same pixels again (a script that makes its pictures each time it draws, as
            // words in the bindings' font are) leave the picture as it is, not sent to the
            // graphics card again.
            let same = images.get(*known).is_some_and(|had| had.width == image.width && had.height == image.height && had.srgb == image.srgb && had.pixelated == image.pixelated && had.processed.is_none() && had.data == image.data);
            if !same {
                images.set(*known, image);
            }
            return Some(known.id());
        }
        let handle = images.add(image);
        names.0.insert(name.to_owned(), handle);
        if let Some(server) = self.world.resource_cell::<AssetServer>() {
            // SAFETY: as above; the asset server is written too, and nothing else holds it.
            let (server, _) = unsafe { server.get_mut::<AssetServer>() };
            server.name("image", handle, format!("made:{name}"));
        }
        Some(handle.id())
    }

    /// Adds a mesh to the app's assets.
    /// The sound with a name, made the first time the name is asked for and the same one
    /// every time after. None in an app without sound, or if it could not be made.
    ///
    /// The asset server knows it by name too, so that a scene saves a source of it by name:
    /// one read from a file (`file`) by the file's name, which loads it again in a later run
    /// (and is the same sound a scene loaded by that name); one made by `made:` and its name.
    pub(crate) fn sound(&mut self, name: &str, file: bool, make: impl FnOnce() -> anyhow::Result<Sound>) -> Option<u32> {
        let sounds = self.world.resource_cell::<Assets<Sound>>()?;
        let names = self.world.resource_cell::<SoundNames>()?;
        // SAFETY: as in `shape_mesh`: the running system declared write access to both.
        let ((sounds, ticks), (names, _)) = unsafe { (sounds.get_mut::<Assets<Sound>>(), names.get_mut::<SoundNames>()) };
        if let Some(known) = names.0.get(name) {
            return Some(known.id());
        }
        // SAFETY: as above; the asset server is written too (the system declared it), and
        // nothing else holds it.
        let mut server = self.world.resource_cell::<AssetServer>().map(|server| unsafe { server.get_mut::<AssetServer>().0 });
        let asset_name = if file { crate::asset_server::file_name(name) } else { format!("made:{name}") };
        if let Some(known) = server.as_ref().and_then(|server| server.find::<Sound>(&asset_name)).filter(|known| sounds.get(*known).is_some()) {
            names.0.insert(name.to_owned(), known);
            return Some(known.id());
        }
        match make() {
            Ok(sound) => {
                ticks.changed = self.tick;
                let handle = sounds.add(sound);
                names.0.insert(name.to_owned(), handle);
                if let Some(server) = server.as_mut() {
                    server.name("sound", handle, asset_name);
                }
                Some(handle.id())
            }
            Err(err) => {
                log::error!(target: "plugin", "the sound `{name}`: {err:#}");
                None
            }
        }
    }

    pub(crate) fn add_mesh(&mut self, mesh: Mesh) -> Option<u32> {
        let cell = self.world.resource_cell::<Assets<Mesh>>()?;
        // SAFETY: the running system has exclusive use of the world, declared write access to
        // the mesh assets, and holds no other reference to them.
        let (meshes, ticks) = unsafe { cell.get_mut::<Assets<Mesh>>() };
        ticks.changed = self.tick;
        Some(meshes.add(mesh).id())
    }
}

/// The images plugins made, by the names they gave them: asking again for a name gives the
/// same image, so a plugin loaded anew has the images it had.
#[derive(Default)]
pub(crate) struct ImageNames(pub(crate) std::collections::HashMap<String, crate::assets::Handle<Image>>);

/// Calls a plugin's hook `run` on `entity`, as a system with no queries is run: it may queue
/// work (applied when it returns), send signals and read the world; one that says it failed
/// has its work dropped, as a system's is.
pub(crate) fn run_hook(world: &mut World, plugin: &str, run: sys::MiraHookFn, user: *mut c_void, entity: Entity) {
    let tick = world.increment_change_tick();
    let mut queue = CommandQueue::default();
    let world_ref: &World = world;
    let time = world_ref.get_resource::<Time>();
    let mut context = Context {
        world: world_ref,
        queries: Vec::new(),
        queue: &mut queue,
        reader: None,
        tick,
        delta: time.map_or(0.0, Time::delta_secs),
        elapsed: time.map_or(0.0, |t| t.elapsed().as_secs_f64()),
        failure: None,
        spawned: Vec::new(),
    };
    // SAFETY: as for a system's run: the context outlives the call, and the plugin is loaded
    // (its hooks are let go before it is closed).
    let at: *mut c_void = (&raw mut context).cast();
    super::api::while_running(at, || unsafe { run(at.cast(), entity.to_bits(), user) });
    if let Some((message, trace)) = context.failure.take() {
        let spawned = std::mem::take(&mut context.spawned);
        drop(context);
        for made in spawned {
            world.despawn(made);
        }
        // As a system's failure: raised where failures are kept (the editor, a playtest).
        if crate::ecs::guard::active() {
            crate::ecs::guard::raise(format!("a hook of `{plugin}`: {message}"), trace);
        }
        log::error!(target: "plugin", "a hook of `{plugin}` failed: {message}\n{trace}");
        return;
    }
    drop(context);
    queue.apply(world);
}

