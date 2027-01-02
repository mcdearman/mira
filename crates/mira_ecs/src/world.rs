use std::{
    alloc::Layout,
    any::{type_name, Any, TypeId},
    cell::UnsafeCell,
    collections::{hash_map::Entry, HashMap, HashSet},
    sync::{
        atomic::{AtomicU64, Ordering},
        Mutex, MutexGuard,
    },
};

use super::{
    access::FilteredAccess,
    bundle::Bundle,
    entity::{Allocation, Entities, Entity},
    query::{Query, QueryData, QueryFilter, SystemTicks},
    storage::{
        BlobSet, Component, ComponentKey, ComponentSet, ComponentTicks, DropFn, ErasedStorage, Tick,
    },
};

pub struct ResourceCell {
    type_name: &'static str,
    value: UnsafeCell<Box<dyn Any>>,
    ticks: UnsafeCell<ComponentTicks>,
}

impl ResourceCell {
    /// # Safety
    /// No mutable reference to this resource may be alive.
    pub unsafe fn get<'a, T: 'static>(&self) -> (&'a T, ComponentTicks) {
        let value = (*self.value.get()).downcast_ref::<T>().unwrap();
        (value, *self.ticks.get())
    }

    /// # Safety
    /// No other reference to this resource may be alive.
    pub unsafe fn get_mut<'a, T: 'static>(&self) -> (&'a mut T, &'a mut ComponentTicks) {
        let value = (*self.value.get()).downcast_mut::<T>().unwrap();
        (value, &mut *self.ticks.get())
    }
}

/// A component that code without access to its Rust type (a native plugin) can find by name.
#[derive(Clone, Debug)]
pub struct NamedComponent {
    pub name: String,
    pub key: ComponentKey,
    pub layout: Layout,
}

/// Holds all entities, components and resources.
///
/// Shared (`&self`) methods only hand out shared references, and mutation needs `&mut self`.
/// The one exception is system execution: a system borrows the whole world mutably, then its
/// parameters reach into it through `&World` under the access rules checked at initialization.
pub struct World {
    /// Behind a lock, not for `&mut` users (who go straight in) but because systems running
    /// at the same moment may each be making entities through `Commands`.
    entities: Mutex<Entities>,
    storages: HashMap<ComponentKey, Box<dyn ErasedStorage>>,
    /// Components that can be found by name, in the order they were named.
    named: Vec<NamedComponent>,
    names: HashMap<String, u32>,
    next_dynamic: u32,
    resources: HashMap<TypeId, ResourceCell>,
    /// Resources that must only be used from the main thread, though their types could be
    /// shared: a window, say.
    main_thread: HashSet<TypeId>,
    /// Code to run when a kind of component arrives on an entity or is about to leave one.
    hooks: HashMap<ComponentKey, Hooks>,
    /// Components that have just arrived and have hooks waiting to hear of it.
    arrived: Vec<(ComponentKey, Entity)>,
    /// Departures whose hooks are running, so that a hook which removes the very thing it
    /// was told about isn't told again, and again.
    departing: Vec<(ComponentKey, Entity)>,
    /// Code to run when an event is aimed at an entity, by the event's type.
    observers: HashMap<TypeId, Box<dyn AnyObservers>>,
    change_tick: AtomicU64,
}

/// Run with the world and the entity concerned.
type Hook = std::sync::Arc<dyn Fn(&mut World, Entity) + Send + Sync>;

#[derive(Default)]
struct Hooks {
    on_add: Vec<Hook>,
    on_remove: Vec<Hook>,
    on_change: Vec<Hook>,
    /// Finds the entities whose component was written after a tick.
    written: Option<Written>,
    /// The tick up to which `on_change` hooks have been told.
    told: Tick,
}

type Written = std::sync::Arc<dyn Fn(&World, Tick) -> Vec<Entity> + Send + Sync>;

/// Run with the world, the entity an event was aimed at, and the event.
type Observer<E> = std::sync::Arc<dyn Fn(&mut World, Entity, &E) + Send + Sync>;

/// Why [`World::set_entity_allocation`] refused an allocation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AllocationError {
    /// Its slots and generations don't agree, or a free slot is alive or free twice.
    NotSound,
    /// This entity is alive here and not in the allocation.
    AliveHere(Entity),
}

impl std::fmt::Display for AllocationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotSound => write!(f, "the entity allocation is not sound"),
            Self::AliveHere(entity) => write!(f, "entity {entity:?} is alive here and not in the allocation"),
        }
    }
}

impl std::error::Error for AllocationError {}

/// Who is to hear of one kind of event: everyone listening for it anywhere, and those
/// listening for it on one entity.
struct Observers<E> {
    anywhere: Vec<Observer<E>>,
    on: HashMap<Entity, Vec<Observer<E>>>,
}

/// What the world needs of a kind's observers without knowing the kind.
trait AnyObservers: Send + Sync {
    fn forget(&mut self, entity: Entity);
    fn as_any(&self) -> &dyn std::any::Any;
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any;
}

impl<E: 'static> AnyObservers for Observers<E> {
    fn forget(&mut self, entity: Entity) {
        self.on.remove(&entity);
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

impl Default for World {
    fn default() -> Self {
        Self::new()
    }
}

impl World {
    pub fn new() -> Self {
        Self {
            entities: Mutex::default(),
            storages: HashMap::new(),
            named: Vec::new(),
            names: HashMap::new(),
            next_dynamic: 0,
            resources: HashMap::new(),
            main_thread: HashSet::new(),
            hooks: HashMap::new(),
            observers: HashMap::new(),
            arrived: Vec::new(),
            departing: Vec::new(),
            change_tick: AtomicU64::new(1),
        }
    }

    // --- ticks ---

    pub fn change_tick(&self) -> Tick {
        self.change_tick.load(Ordering::Relaxed)
    }

    /// Returns the current tick and advances the counter. Called once per system run.
    pub fn increment_change_tick(&self) -> Tick {
        self.change_tick.fetch_add(1, Ordering::Relaxed)
    }

    // --- entities ---

    pub fn spawn<B: Bundle>(&mut self, bundle: B) -> Entity {
        let entity = self.entities_mut().alloc();
        bundle.insert_into(self, entity);
        self.run_arrivals();
        entity
    }

    // --- hooks ---

    /// As [`on_add`](Self::on_add), for a component known by its key (one with no Rust type:
    /// a plugin's).
    pub fn on_add_key(&mut self, key: ComponentKey, hook: impl Fn(&mut World, Entity) + Send + Sync + 'static) {
        self.hooks.entry(key).or_default().on_add.push(std::sync::Arc::new(hook));
    }

    /// As [`on_remove`](Self::on_remove), for a component known by its key.
    pub fn on_remove_key(&mut self, key: ComponentKey, hook: impl Fn(&mut World, Entity) + Send + Sync + 'static) {
        self.hooks.entry(key).or_default().on_remove.push(std::sync::Arc::new(hook));
    }

    /// Runs `hook` whenever a `C` is put on an entity that didn't have one (not when one is
    /// replaced), once everything inserted with it is in place: the way to keep something
    /// else in step with a component without a system that polls for it.
    pub fn on_add<C: Component>(
        &mut self,
        hook: impl Fn(&mut World, Entity) + Send + Sync + 'static,
    ) {
        let hooks = self.hooks.entry(ComponentKey::of::<C>()).or_default();
        hooks.on_add.push(std::sync::Arc::new(hook));
    }

    /// Runs `hook` just before a `C` leaves an entity, by removal or because the entity is
    /// despawned. The component is still there to be read.
    pub fn on_remove<C: Component>(
        &mut self,
        hook: impl Fn(&mut World, Entity) + Send + Sync + 'static,
    ) {
        let hooks = self.hooks.entry(ComponentKey::of::<C>()).or_default();
        hooks.on_remove.push(std::sync::Arc::new(hook));
    }

    /// Runs `hook` for each entity whose `C` has been written (or has arrived) since the
    /// hooks were last told: when a stage's systems have run, or when
    /// [`tell_of_changes`](Self::tell_of_changes) is called. Not at the moment of the write,
    /// which is only a borrow, but before anything of the next stage runs. An entity is told
    /// of once however often it was written, and what the hooks themselves write to a `C`
    /// is not told again.
    pub fn on_change<C: Component>(
        &mut self,
        hook: impl Fn(&mut World, Entity) + Send + Sync + 'static,
    ) {
        // Past this moment, so that the next system to run writes after it: a system's writes
        // carry the tick it was given, which would otherwise be this one, and not be told.
        let now = self.increment_change_tick();
        let hooks = self.hooks.entry(ComponentKey::of::<C>()).or_default();
        hooks.on_change.push(std::sync::Arc::new(hook));
        if hooks.written.is_none() {
            hooks.told = now;
            hooks.written = Some(std::sync::Arc::new(|world: &World, since: Tick| {
                let Some(storage) = world.storage::<C>() else {
                    return Vec::new();
                };
                let written = |entity: &&Entity| {
                    storage.ticks(**entity).is_some_and(|ticks| ticks.is_changed(since))
                };
                storage.entities().iter().filter(written).copied().collect()
            }));
        }
    }

    /// Tells the `on_change` hooks of every component written since they were last told.
    /// A schedule does this when its systems have run.
    pub fn tell_of_changes(&mut self) {
        let watched: Vec<(ComponentKey, Written, Tick)> = self
            .hooks
            .iter()
            .filter(|(_, hooks)| !hooks.on_change.is_empty())
            .filter_map(|(key, hooks)| Some((*key, hooks.written.clone()?, hooks.told)))
            .collect();
        for (key, written, told) in watched {
            let entities = written(self, told);
            let hooks = self.hooks.get(&key).map_or(Vec::new(), |hooks| hooks.on_change.clone());
            let telling = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                for entity in entities {
                    for hook in &hooks {
                        // A hook before this one may have removed it, or the entity.
                        if self.storages.get(&key).is_some_and(|s| s.contains(entity)) {
                            hook(self, entity);
                        }
                    }
                }
            }));
            // Past whatever the hooks wrote, so they are not told of their own writing; and
            // past a hook that failed, so the same writes are not told (and fail) again.
            let now = self.increment_change_tick();
            if let Some(hooks) = self.hooks.get_mut(&key) {
                hooks.told = now;
            }
            if let Err(failure) = telling {
                std::panic::resume_unwind(failure);
            }
        }
    }

    // --- observers ---

    /// Runs `observer` whenever an event of type `E` is aimed at any entity with
    /// [`trigger`](Self::trigger): with the world, the entity, and the event.
    pub fn observe<E: Send + Sync + 'static>(
        &mut self,
        observer: impl Fn(&mut World, Entity, &E) + Send + Sync + 'static,
    ) {
        self.observers_of::<E>().anywhere.push(std::sync::Arc::new(observer));
    }

    /// Runs `observer` whenever an `E` is aimed at this entity, after those that listen for
    /// it anywhere. Forgotten when the entity is despawned.
    pub fn observe_entity<E: Send + Sync + 'static>(
        &mut self,
        entity: Entity,
        observer: impl Fn(&mut World, Entity, &E) + Send + Sync + 'static,
    ) {
        if self.contains_entity(entity) {
            let observers = self.observers_of::<E>().on.entry(entity).or_default();
            observers.push(std::sync::Arc::new(observer));
        }
    }

    fn observers_of<E: Send + Sync + 'static>(&mut self) -> &mut Observers<E> {
        self.observers
            .entry(TypeId::of::<E>())
            .or_insert_with(|| Box::new(Observers::<E> { anywhere: Vec::new(), on: HashMap::new() }))
            .as_any_mut()
            .downcast_mut()
            .expect("observers are kept by their event's type")
    }

    /// Aims an event at an entity: everything observing that kind of event, anywhere or on
    /// that entity, runs now, in the order it was added. Returns how many observers ran;
    /// none for an entity that is gone. An observer may trigger further events.
    pub fn trigger<E: Send + Sync + 'static>(&mut self, entity: Entity, event: E) -> usize {
        if !self.contains_entity(entity) {
            return 0;
        }
        let Some(observers) = self
            .observers
            .get(&TypeId::of::<E>())
            .and_then(|observers| observers.as_any().downcast_ref::<Observers<E>>())
        else {
            return 0;
        };
        let aimed = observers.on.get(&entity).into_iter().flatten();
        let listening: Vec<Observer<E>> = observers.anywhere.iter().chain(aimed).cloned().collect();
        let mut ran = 0;
        for observer in &listening {
            // One before this may have despawned what the event was aimed at.
            if !self.contains_entity(entity) {
                break;
            }
            observer(self, entity, &event);
            ran += 1;
        }
        ran
    }

    /// Notes that a component has just arrived, if anything wants to know.
    pub(crate) fn arrived(&mut self, key: ComponentKey, entity: Entity) {
        if self
            .hooks
            .get(&key)
            .is_some_and(|hooks| !hooks.on_add.is_empty())
        {
            self.arrived.push((key, entity));
        }
    }

    /// Tells the hooks about what has arrived since this last ran.
    fn run_arrivals(&mut self) {
        while !self.arrived.is_empty() {
            let mut waiting = std::mem::take(&mut self.arrived).into_iter();
            let telling = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                for (key, entity) in waiting.by_ref() {
                    let hooks = self
                        .hooks
                        .get(&key)
                        .map_or(Vec::new(), |h| h.on_add.clone());
                    for hook in hooks {
                        // A hook before this one may have removed it again, or the entity.
                        if self.storages.get(&key).is_some_and(|s| s.contains(entity)) {
                            hook(self, entity);
                        }
                    }
                }
            }));
            if let Err(failure) = telling {
                // The rest of what arrived with it are still told of, when this next runs.
                let rest: Vec<_> = waiting.collect();
                self.arrived.splice(0..0, rest);
                std::panic::resume_unwind(failure);
            }
        }
    }

    /// Tells the hooks that a component is about to leave an entity.
    fn run_departure(&mut self, key: ComponentKey, entity: Entity) {
        let Some(hooks) = self
            .hooks
            .get(&key)
            .filter(|hooks| !hooks.on_remove.is_empty())
        else {
            return;
        };
        if !self.storages.get(&key).is_some_and(|s| s.contains(entity))
            || self.departing.contains(&(key, entity))
        {
            return;
        }
        let hooks = hooks.on_remove.clone();
        self.departing.push((key, entity));
        let telling = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            for hook in hooks {
                // An earlier hook may have taken it away already.
                if self.storages.get(&key).is_some_and(|s| s.contains(entity)) {
                    hook(self, entity);
                }
            }
        }));
        // Whether or not a hook failed: it is no longer leaving, so a later removal is told.
        self.departing.retain(|leaving| *leaving != (key, entity));
        if let Err(failure) = telling {
            std::panic::resume_unwind(failure);
        }
    }

    pub fn spawn_empty(&mut self) -> Entity {
        self.entities_mut().alloc()
    }

    pub fn despawn(&mut self, entity: Entity) -> bool {
        if !self.contains_entity(entity) {
            return false;
        }
        if !self.hooks.is_empty() {
            let leaving: Vec<ComponentKey> = self.hooks.keys().copied().collect();
            for key in leaving {
                self.run_departure(key, entity);
            }
        }
        // A hook may have despawned it already.
        if !self.entities_mut().free(entity) {
            return false;
        }
        for observers in self.observers.values_mut() {
            observers.forget(entity);
        }
        for storage in self.storages.values_mut() {
            storage.remove_entity(entity);
        }
        true
    }

    pub fn contains_entity(&self, entity: Entity) -> bool {
        self.entities().contains(entity)
    }

    pub fn entity_count(&self) -> usize {
        self.entities().len()
    }

    /// The entity allocator, locked: for making entities with only shared access.
    pub fn entities(&self) -> MutexGuard<'_, Entities> {
        self.entities
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn entities_mut(&mut self) -> &mut Entities {
        self.entities
            .get_mut()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn entities_snapshot(&self) -> Vec<Entity> {
        self.entities().iter().collect()
    }

    /// Which entity ids are in use and which are to be handed out next, to give another world
    /// the same ids (a restart checkpoint does).
    pub fn entity_allocation(&self) -> Allocation {
        self.entities().allocation()
    }

    /// Takes on `allocation`: from now on this world has the ids it says are alive and hands
    /// out the ids it would have. Those alive in it and not here come alive with no components.
    /// Refuses, changing nothing, an allocation that is not sound, or one in which an entity
    /// alive here is not alive: despawn that first.
    pub fn set_entity_allocation(&mut self, allocation: Allocation) -> Result<(), AllocationError> {
        if !allocation.is_sound() {
            return Err(AllocationError::NotSound);
        }
        if let Some(entity) = self.entities().iter().find(|&entity| !allocation.contains(entity)) {
            return Err(AllocationError::AliveHere(entity));
        }
        self.entities_mut().set_allocation(allocation);
        Ok(())
    }

    /// Puts the entities with a `C` in the order a query walks them: `order`'s last, in that
    /// order, the rest first. Runs no hooks and changes no values or ticks.
    pub fn reorder<C: Component>(&mut self, order: &[Entity]) {
        if let Some(set) = self.storage_mut::<C>() {
            set.reorder(order);
        }
    }

    // --- components ---

    pub fn register_component<C: Component>(&mut self) {
        self.storage_or_insert::<C>();
    }

    /// Inserts `bundle` into `entity`. Returns false if the entity is dead.
    pub fn insert<B: Bundle>(&mut self, entity: Entity, bundle: B) -> bool {
        if !self.contains_entity(entity) {
            log::warn!(
                "tried to insert `{}` into dead entity {entity:?}",
                type_name::<B>()
            );
            return false;
        }
        bundle.insert_into(self, entity);
        self.run_arrivals();
        true
    }

    pub fn remove<C: Component>(&mut self, entity: Entity) -> Option<C> {
        self.run_departure(ComponentKey::of::<C>(), entity);
        self.storage_mut::<C>()?.remove(entity)
    }

    pub fn get<C: Component>(&self, entity: Entity) -> Option<&C> {
        self.storage::<C>()?.get(entity)
    }

    pub fn get_mut<C: Component>(&mut self, entity: Entity) -> Option<&mut C> {
        let tick = self.change_tick();
        self.storage_mut::<C>()?.get_mut(entity, tick)
    }

    pub fn has<C: Component>(&self, entity: Entity) -> bool {
        self.storage::<C>().is_some_and(|s| s.contains(entity))
    }

    pub fn storage<C: Component>(&self) -> Option<&ComponentSet<C>> {
        self.storages
            .get(&ComponentKey::of::<C>())
            .map(|s| s.as_any().downcast_ref().unwrap())
    }

    pub(crate) fn storage_mut<C: Component>(&mut self) -> Option<&mut ComponentSet<C>> {
        self.storages
            .get_mut(&ComponentKey::of::<C>())
            .map(|s| s.as_any_mut().downcast_mut().unwrap())
    }

    pub(crate) fn storage_or_insert<C: Component>(&mut self) -> &mut ComponentSet<C> {
        self.storages
            .entry(ComponentKey::of::<C>())
            .or_insert_with(|| Box::new(ComponentSet::<C>::default()))
            .as_any_mut()
            .downcast_mut()
            .unwrap()
    }

    // --- components by name ---

    /// Makes a Rust component reachable by name, with its bytes as its interface. Only do this
    /// for `#[repr(C)]` types whose layout is part of a published contract.
    pub fn export_component<C: Component + Copy>(&mut self, name: &str) -> u32 {
        self.storage_or_insert::<C>();
        if let Some(&id) = self.names.get(name) {
            return id;
        }
        self.name_component(name, ComponentKey::of::<C>(), Layout::new::<C>())
    }

    /// Defines a component by size and alignment alone, or finds the one already defined under
    /// `name`. A component redefined with the same layout keeps its values (this is what lets
    /// data outlive a plugin reload); with a different layout the old values are destroyed.
    pub fn register_blob_component(
        &mut self,
        name: &str,
        layout: Layout,
        drop: Option<DropFn>,
    ) -> Result<u32, String> {
        let Some(&id) = self.names.get(name) else {
            let key = ComponentKey::Dynamic(self.next_dynamic);
            self.next_dynamic += 1;
            self.storages
                .insert(key, Box::new(BlobSet::new(layout, drop)));
            return Ok(self.name_component(name, key, layout));
        };
        let entry = &mut self.named[id as usize];
        if matches!(entry.key, ComponentKey::Type(_)) {
            return Err(format!("`{name}` is a built-in component"));
        }
        if entry.layout == layout {
            self.blob_mut(id).unwrap().set_drop(drop);
        } else {
            log::warn!(
                "component `{name}` changed layout ({:?} to {layout:?}); its values were discarded",
                entry.layout
            );
            entry.layout = layout;
            let key = entry.key;
            self.storages
                .insert(key, Box::new(BlobSet::new(layout, drop)));
        }
        Ok(id)
    }

    fn name_component(&mut self, name: &str, key: ComponentKey, layout: Layout) -> u32 {
        let id = self.named.len() as u32;
        self.named.push(NamedComponent {
            name: name.to_owned(),
            key,
            layout,
        });
        self.names.insert(name.to_owned(), id);
        id
    }

    pub fn named_component_id(&self, name: &str) -> Option<u32> {
        self.names.get(name).copied()
    }

    pub fn named_component(&self, id: u32) -> Option<&NamedComponent> {
        self.named.get(id as usize)
    }

    fn blob_mut(&mut self, id: u32) -> Option<&mut BlobSet> {
        let key = self.named.get(id as usize)?.key;
        self.storages.get_mut(&key)?.as_any_mut().downcast_mut()
    }

    /// Stops destroying a runtime-defined component's values (they leak instead). Used while
    /// the code holding its destructor is unloaded.
    pub fn forget_blob_drop(&mut self, id: u32) {
        if let Some(blob) = self.blob_mut(id) {
            blob.set_drop(None);
        }
    }

    pub fn erased_storage(&self, key: ComponentKey) -> Option<&dyn ErasedStorage> {
        self.storages.get(&key).map(|s| &**s)
    }

    /// Inserts a component from raw bytes. Returns false if the entity is dead or the component
    /// unknown.
    ///
    /// # Safety
    /// `src` must point to a valid value of the component, which the caller gives up.
    pub unsafe fn insert_raw(
        &mut self,
        entity: Entity,
        key: ComponentKey,
        src: *const u8,
    ) -> bool {
        let tick = self.change_tick();
        if !self.contains_entity(entity) {
            return false;
        }
        let Some(storage) = self.storages.get_mut(&key) else {
            return false;
        };
        let new = !storage.contains(entity);
        storage.insert_raw(entity, src, tick);
        // An arrival, as a typed insert's is: told to the component's `on_add` hooks.
        if new {
            self.arrived(key, entity);
            self.run_arrivals();
        }
        true
    }

    pub fn remove_by_key(&mut self, entity: Entity, key: ComponentKey) {
        self.run_departure(key, entity);
        if let Some(storage) = self.storages.get_mut(&key) {
            storage.remove_entity(entity);
        }
    }

    /// Runs a one-off query outside of a system. Change filters treat everything as new.
    pub fn query<D: QueryData>(&mut self) -> Query<'_, D> {
        self.query_filtered::<D, ()>()
    }

    pub fn query_filtered<D: QueryData, F: QueryFilter>(&mut self) -> Query<'_, D, F> {
        D::init(self);
        F::init(self);
        let mut access = FilteredAccess::default();
        D::access(&mut access);
        F::access(&mut access);
        // As a system's query is checked when it starts: one that would hand out a component
        // mutably beside another reference to it is refused, not run.
        if let Some(name) = access.conflict() {
            panic!(
                "`{}` accesses `{name}` both mutably and immutably",
                std::any::type_name::<D>()
            );
        }
        let ticks = SystemTicks {
            last_run: 0,
            this_run: self.increment_change_tick(),
        };
        let mut checked = super::access::Access::new("World::query");
        checked.add_query(access, type_name::<D>());
        // SAFETY: `&mut self` gives exclusive access, and the query's own access was validated.
        unsafe { Query::new(self, ticks) }
    }

    // --- resources ---

    /// Every kind of component the world holds: its key, its name (the Rust type, or the
    /// name a runtime-defined component was given) and how many entities have it.
    pub fn component_kinds(&self) -> Vec<(ComponentKey, String, usize)> {
        let mut kinds: Vec<_> = self
            .storages
            .iter()
            .map(|(key, storage)| {
                let name = match storage.type_name() {
                    "" => self
                        .named
                        .iter()
                        .find(|named| named.key == *key)
                        .map_or("(unnamed)".to_owned(), |named| named.name.clone()),
                    name => name.to_owned(),
                };
                (*key, name, storage.entities().len())
            })
            .collect();
        kinds.sort_by(|a, b| a.1.cmp(&b.1));
        kinds
    }

    /// Every resource the world holds, by type.
    pub fn resource_kinds(&self) -> Vec<(TypeId, &'static str)> {
        let mut kinds: Vec<_> = self
            .resources
            .iter()
            .map(|(id, cell)| (*id, cell.type_name))
            .collect();
        kinds.sort_by_key(|kind| kind.1);
        kinds
    }

    /// Says that systems using this resource must run on the main thread: for things the
    /// operating system ties to the thread that made them. Other systems are unaffected.
    pub fn pin_to_main_thread<R: 'static>(&mut self) {
        self.main_thread.insert(TypeId::of::<R>());
    }

    /// Whether a resource type was pinned with [`World::pin_to_main_thread`].
    pub fn is_pinned_to_main_thread(&self, resource: TypeId) -> bool {
        self.main_thread.contains(&resource)
    }

    pub fn insert_resource<R: 'static>(&mut self, value: R) {
        let tick = self.change_tick();
        match self.resources.entry(TypeId::of::<R>()) {
            Entry::Occupied(mut entry) => {
                let cell = entry.get_mut();
                *cell.value.get_mut() = Box::new(value);
                cell.ticks.get_mut().changed = tick;
            }
            Entry::Vacant(entry) => {
                entry.insert(ResourceCell {
                    type_name: type_name::<R>(),
                    value: UnsafeCell::new(Box::new(value)),
                    ticks: UnsafeCell::new(ComponentTicks::new(tick)),
                });
            }
        }
    }

    pub fn init_resource<R: Default + 'static>(&mut self) {
        if !self.contains_resource::<R>() {
            self.insert_resource(R::default());
        }
    }

    pub fn remove_resource<R: 'static>(&mut self) -> Option<R> {
        let cell = self.resources.remove(&TypeId::of::<R>())?;
        cell.value.into_inner().downcast().ok().map(|b| *b)
    }

    pub fn contains_resource<R: 'static>(&self) -> bool {
        self.resources.contains_key(&TypeId::of::<R>())
    }

    pub fn get_resource<R: 'static>(&self) -> Option<&R> {
        let cell = self.resource_cell::<R>()?;
        // SAFETY: `&self` can't coexist with the `&mut self` needed for mutable access.
        Some(unsafe { cell.get::<R>().0 })
    }

    pub fn get_resource_mut<R: 'static>(&mut self) -> Option<&mut R> {
        let tick = self.change_tick();
        let cell = self.resources.get_mut(&TypeId::of::<R>())?;
        cell.ticks.get_mut().changed = tick;
        cell.value.get_mut().downcast_mut()
    }

    pub fn resource<R: 'static>(&self) -> &R {
        self.get_resource()
            .unwrap_or_else(|| panic!("resource `{}` does not exist", type_name::<R>()))
    }

    pub fn resource_mut<R: 'static>(&mut self) -> &mut R {
        self.get_resource_mut()
            .unwrap_or_else(|| panic!("resource `{}` does not exist", type_name::<R>()))
    }

    /// Temporarily removes a resource so it can be used alongside `&mut World`.
    /// The resource is put back afterwards even if `f` panics, so one failure doesn't take
    /// it away from everything after.
    pub fn resource_scope<R: 'static, T>(&mut self, f: impl FnOnce(&mut World, &mut R) -> T) -> T {
        let cell = self
            .resources
            .remove(&TypeId::of::<R>())
            .unwrap_or_else(|| panic!("resource `{}` does not exist", type_name::<R>()));
        let added = cell.ticks.into_inner().added;
        let mut resource = *cell
            .value
            .into_inner()
            .downcast::<R>()
            .unwrap_or_else(|_| panic!("resource `{}` is of another type", type_name::<R>()));
        let out = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f(self, &mut resource)));
        self.insert_resource(resource);
        // It was here all along: added when it first was, changed now (it was lent mutably).
        if let Some(cell) = self.resources.get_mut(&TypeId::of::<R>()) {
            cell.ticks.get_mut().added = added;
        }
        match out {
            Ok(out) => out,
            Err(failure) => std::panic::resume_unwind(failure),
        }
    }

    pub fn resource_cell<R: 'static>(&self) -> Option<&ResourceCell> {
        self.resources.get(&TypeId::of::<R>())
    }
}
