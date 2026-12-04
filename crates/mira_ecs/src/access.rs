use std::{
    any::{type_name, TypeId},
    collections::{HashMap, HashSet},
};

use super::storage::ComponentKey;

/// What a single query touches. `with`/`without` are used to prove two queries can never
/// match the same entity, which lets e.g. `Query<&mut Transform, With<Camera>>` and
/// `Query<&mut Transform, Without<Camera>>` live in the same system.
#[derive(Default, Clone)]
pub struct FilteredAccess {
    reads: HashSet<ComponentKey>,
    writes: HashSet<ComponentKey>,
    filter_reads: HashSet<ComponentKey>,
    with: HashSet<ComponentKey>,
    without: HashSet<ComponentKey>,
    names: HashMap<ComponentKey, String>,
    conflicts: Vec<String>,
}

impl FilteredAccess {
    pub fn read<T: 'static>(&mut self) {
        self.read_key(ComponentKey::of::<T>(), type_name::<T>());
    }

    pub fn write<T: 'static>(&mut self) {
        self.write_key(ComponentKey::of::<T>(), type_name::<T>());
    }

    /// Reads done by filters (e.g. `Changed<T>`). They happen before an item is produced, so they
    /// may overlap with writes in the same query.
    pub fn filter_read<T: 'static>(&mut self) {
        let key = self.name(ComponentKey::of::<T>(), type_name::<T>());
        self.filter_reads.insert(key);
    }

    pub fn with<T: 'static>(&mut self) {
        self.with_key(ComponentKey::of::<T>(), type_name::<T>());
    }

    pub fn without<T: 'static>(&mut self) {
        self.without_key(ComponentKey::of::<T>(), type_name::<T>());
    }

    // The `_key` forms are for components without a Rust type, which name themselves.

    pub fn read_key(&mut self, key: ComponentKey, name: &str) {
        self.name(key, name);
        if self.writes.contains(&key) {
            self.conflicts.push(name.to_owned());
        }
        self.reads.insert(key);
    }

    pub fn write_key(&mut self, key: ComponentKey, name: &str) {
        self.name(key, name);
        if self.reads.contains(&key) || self.writes.contains(&key) {
            self.conflicts.push(name.to_owned());
        }
        self.writes.insert(key);
    }

    /// A filter's read of a component without a Rust type (`filter_read`'s `_key` form).
    pub fn filter_read_key(&mut self, key: ComponentKey, name: &str) {
        let key = self.name(key, name);
        self.filter_reads.insert(key);
    }

    pub fn with_key(&mut self, key: ComponentKey, name: &str) {
        self.name(key, name);
        self.with.insert(key);
    }

    pub fn without_key(&mut self, key: ComponentKey, name: &str) {
        self.name(key, name);
        self.without.insert(key);
    }

    /// The first component this query touches both mutably and in some other way, if any.
    pub fn conflict(&self) -> Option<&str> {
        self.conflicts.first().map(String::as_str)
    }

    /// Merges only the data access of `other`, not its archetype requirements. Used by `Option<D>`.
    /// Its reads and writes are checked against those already here as any other term's are, so
    /// that `(&mut A, Option<&A>)` is refused as `(&mut A, &A)` is.
    pub fn extend_data(&mut self, other: FilteredAccess) {
        let name = |key: &ComponentKey| other.names.get(key).cloned().unwrap_or_default();
        for key in &other.reads {
            self.read_key(*key, &name(key));
        }
        for key in &other.writes {
            self.write_key(*key, &name(key));
        }
        self.filter_reads.extend(other.filter_reads.iter().copied());
        for (key, named) in &other.names {
            self.names.entry(*key).or_insert_with(|| named.clone());
        }
        self.conflicts.extend(other.conflicts);
    }

    fn name(&mut self, key: ComponentKey, name: &str) -> ComponentKey {
        self.names.entry(key).or_insert_with(|| name.to_owned());
        key
    }

    fn is_disjoint(&self, other: &FilteredAccess) -> bool {
        !self.with.is_disjoint(&other.without) || !self.without.is_disjoint(&other.with)
    }

    fn conflict_with(&self, other: &FilteredAccess) -> Option<ComponentKey> {
        let self_reads = || self.reads.iter().chain(&self.filter_reads);
        let other_reads = || other.reads.iter().chain(&other.filter_reads);
        self.writes
            .iter()
            .find(|id| other.writes.contains(*id) || other_reads().any(|r| r == *id))
            .or_else(|| {
                other
                    .writes
                    .iter()
                    .find(|id| self_reads().any(|r| r == *id))
            })
            .copied()
    }
}

/// Everything a system touches. Built once when the system is initialized; conflicting access
/// panics right then instead of causing aliasing bugs at runtime.
pub struct Access {
    system: String,
    queries: Vec<FilteredAccess>,
    resource_reads: HashSet<TypeId>,
    resource_writes: HashSet<TypeId>,
    resource_names: HashMap<TypeId, &'static str>,
    /// Whether the system queues work for after it has run (commands).
    deferred: bool,
}

/// What a system touches, by name: for a debugger or a profiler to show.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AccessSummary {
    /// Components read (filters such as `Changed` included), sorted.
    pub reads: Vec<String>,
    pub writes: Vec<String>,
    pub resource_reads: Vec<String>,
    pub resource_writes: Vec<String>,
}

impl Access {
    pub fn new(system: impl Into<String>) -> Self {
        Self {
            system: system.into(),
            queries: Vec::new(),
            resource_reads: HashSet::new(),
            resource_writes: HashSet::new(),
            resource_names: HashMap::new(),
            deferred: false,
        }
    }

    pub fn system(&self) -> &str {
        &self.system
    }

    pub fn add_query(&mut self, query: FilteredAccess, query_name: &str) {
        if let Err(conflict) = self.try_add_query(query, query_name) {
            panic!("{conflict}");
        }
    }

    /// Like `add_query`, but reports a conflict instead of panicking. For systems described at
    /// runtime, where a conflict is the caller's mistake to be told about, not a bug here.
    pub fn try_add_query(&mut self, query: FilteredAccess, query_name: &str) -> Result<(), String> {
        if let Some(name) = query.conflict() {
            return Err(format!(
                "system `{}`: `{query_name}` accesses `{name}` both mutably and immutably",
                self.system
            ));
        }
        for existing in &self.queries {
            if existing.is_disjoint(&query) {
                continue;
            }
            if let Some(id) = existing.conflict_with(&query) {
                let name = query.names.get(&id).or(existing.names.get(&id)).unwrap();
                return Err(format!(
                    "system `{}`: `{query_name}` conflicts with another query over `{name}`. \
                     Merge the queries, or make them disjoint with `With`/`Without` filters.",
                    self.system
                ));
            }
        }
        self.queries.push(query);
        Ok(())
    }

    pub fn read_resource<T: 'static>(&mut self) {
        if self.resource_writes.contains(&TypeId::of::<T>()) {
            self.resource_conflict::<T>();
        }
        self.resource_names
            .insert(TypeId::of::<T>(), type_name::<T>());
        self.resource_reads.insert(TypeId::of::<T>());
    }

    pub fn write_resource<T: 'static>(&mut self) {
        let id = TypeId::of::<T>();
        if self.resource_reads.contains(&id) || self.resource_writes.contains(&id) {
            self.resource_conflict::<T>();
        }
        self.resource_names.insert(id, type_name::<T>());
        self.resource_writes.insert(id);
    }

    /// Whether a system with this access and one with `other` could be handed the same data
    /// in a way that isn't allowed at the same moment: one writes a resource the other uses,
    /// or their queries could reach the same component of the same entity with a write
    /// among them. Two systems that don't conflict could run at the same time.
    pub fn conflicts_with(&self, other: &Access) -> bool {
        let resources = |a: &Access, b: &Access| {
            a.resource_writes
                .iter()
                .any(|id| b.resource_writes.contains(id) || b.resource_reads.contains(id))
        };
        resources(self, other)
            || resources(other, self)
            || self.queries.iter().any(|mine| {
                other
                    .queries
                    .iter()
                    .any(|theirs| !mine.is_disjoint(theirs) && mine.conflict_with(theirs).is_some())
            })
    }

    /// Records that the system queues changes to the world for after it has run.
    pub fn defer(&mut self) {
        self.deferred = true;
    }

    /// Whether the system queues changes to the world for after it has run. Systems after
    /// it are meant to see those changes, so it can't share a moment with them.
    pub fn defers(&self) -> bool {
        self.deferred
    }

    /// The resources this system reads or writes.
    pub fn resources(&self) -> impl Iterator<Item = TypeId> + '_ {
        self.resource_reads
            .iter()
            .chain(&self.resource_writes)
            .copied()
    }

    /// Everything this system touches, by name.
    pub fn summary(&self) -> AccessSummary {
        let sorted = |mut names: Vec<String>| {
            names.sort();
            names.dedup();
            names
        };
        let components = |pick: fn(&FilteredAccess) -> Vec<&ComponentKey>| {
            sorted(
                self.queries
                    .iter()
                    .flat_map(|query| {
                        pick(query)
                            .into_iter()
                            .filter_map(|key| query.names.get(key).cloned())
                    })
                    .collect(),
            )
        };
        let resources = |ids: &HashSet<TypeId>| {
            sorted(
                ids.iter()
                    .map(|id| self.resource_names[id].to_owned())
                    .collect(),
            )
        };
        let writes = components(|query| query.writes.iter().collect());
        let mut reads = components(|query| query.reads.iter().chain(&query.filter_reads).collect());
        reads.retain(|name| !writes.contains(name));
        AccessSummary {
            reads,
            writes,
            resource_reads: resources(&self.resource_reads),
            resource_writes: resources(&self.resource_writes),
        }
    }

    fn resource_conflict<T: 'static>(&self) -> ! {
        panic!(
            "system `{}`: resource `{}` is accessed mutably alongside another access to it",
            self.system,
            type_name::<T>()
        );
    }
}
