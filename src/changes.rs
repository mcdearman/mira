//! What changed since last asked: for an agent (or anyone outside the game) that wants to
//! know what is different now without reading the whole world again.
//!
//! Asked with no mark, the game notes how everything it can tell of is (every reflected
//! component of every entity, and every reflected resource) and answers with a mark for it.
//! Asked again with that mark (`since`), it answers what has changed since: the entities
//! spawned and despawned, the components added, removed and changed, the resources changed,
//! each with what it is now; and a new mark, for next time, in place of the one asked from.
//! A few marks are kept at once, so more than one asker can follow the game, each from its own
//! last look.

use std::collections::{BTreeMap, VecDeque};

use crate::{
    app::App,
    reflect::{TypeRegistry, Value},
};

/// How many marks are kept: past this, the oldest is let go.
pub const MOST_MARKS: usize = 8;
/// The most changes told at once unless fewer are asked for: past it, how many more there are.
const MOST_TOLD: usize = 200;
/// The most changes that may be asked for at once.
const MOST_ASKED: usize = 5_000;

/// How everything was at a mark: every entity alive, each one's reflected components and
/// each resource, by a hash of its value.
#[derive(Default)]
struct Snapshot {
    alive: std::collections::BTreeSet<u64>,
    entities: BTreeMap<u64, BTreeMap<&'static str, u64>>,
    resources: BTreeMap<&'static str, u64>,
}

/// The marks kept, newest last. A resource the debug connection keeps.
#[derive(Default)]
pub(crate) struct ChangeMarks {
    next: u64,
    marks: VecDeque<(u64, Snapshot)>,
}

/// A hash of a value: the same for equal values (floats by their bits), without writing it
/// out first.
fn hash(value: &Value) -> u64 {
    use std::hash::{Hash, Hasher};
    fn feed(value: &Value, hasher: &mut std::collections::hash_map::DefaultHasher) {
        std::mem::discriminant(value).hash(hasher);
        match value {
            Value::Null => {}
            Value::Bool(b) => b.hash(hasher),
            Value::Int(n) => n.hash(hasher),
            Value::Float(f) => f.to_bits().hash(hasher),
            Value::Text(text) => text.hash(hasher),
            Value::Entity(bits) => bits.hash(hasher),
            Value::Asset { kind, name } => (kind, name).hash(hasher),
            Value::List(items) => {
                items.len().hash(hasher);
                items.iter().for_each(|item| feed(item, hasher));
            }
            Value::Map(fields) => {
                fields.len().hash(hasher);
                for (name, item) in fields {
                    name.hash(hasher);
                    feed(item, hasher);
                }
            }
        }
    }
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    feed(value, &mut hasher);
    hasher.finish()
}

fn snapshot(app: &App) -> Snapshot {
    let mut taken = Snapshot { alive: app.world.entities().iter().map(|entity| entity.to_bits()).collect(), ..Snapshot::default() };
    let Some(registry) = app.world.get_resource::<TypeRegistry>() else { return taken };
    for component in registry.iter() {
        for entity in (component.entities)(&app.world) {
            if let Some(value) = (component.get)(&app.world, entity) {
                taken.entities.entry(entity.to_bits()).or_default().insert(component.name, hash(&value));
            }
        }
    }
    for resource in registry.resources() {
        if let Some(value) = (resource.get)(&app.world) {
            taken.resources.insert(resource.name, hash(&value));
        }
    }
    taken
}

/// Answers `changes`: with no `since`, a mark for how things are; with one, what has changed
/// since that mark (at most `limit` changes, with how many more), and a new mark. `values`
/// false leaves out what each is now.
pub(crate) fn changes(app: &mut App, since: Option<u64>, limit: Option<usize>, values: bool) -> Result<Value, String> {
    let now = snapshot(app);
    let mut marks = app.world.remove_resource::<ChangeMarks>().unwrap_or_default();
    let answer = match since {
        None => Ok(None),
        // The mark asked from gives way to the new one: each asker holds one.
        Some(since) => match marks.marks.iter().position(|(mark, _)| *mark == since) {
            Some(at) => {
                let (_, was) = marks.marks.remove(at).expect("found");
                Ok(Some(told(app, &was, &now, limit.unwrap_or(MOST_TOLD).min(MOST_ASKED), values)))
            }
            None => Err(format!("there is no mark {since} (the last {MOST_MARKS} given are kept); ask without `since` to begin again")),
        },
    };
    let answer = answer.map(|told| {
        marks.next += 1;
        let mark = marks.next;
        let counts = [("entities", now.entities.len()), ("components", now.entities.values().map(BTreeMap::len).sum()), ("resources", now.resources.len())];
        marks.marks.push_back((mark, now));
        while marks.marks.len() > MOST_MARKS {
            marks.marks.pop_front();
        }
        let mut fields: Vec<(String, Value)> = vec![("mark".to_owned(), Value::Int(mark as i64))];
        match told {
            Some(told) => fields.extend(told),
            None => fields.extend(counts.map(|(name, count)| (name.to_owned(), Value::Int(count as i64)))),
        }
        Value::Map(fields)
    });
    app.world.insert_resource(marks);
    answer
}

/// What is different in `now` from `was`, at most `limit` of it.
fn told(app: &App, was: &Snapshot, now: &Snapshot, limit: usize, values: bool) -> Vec<(String, Value)> {
    let registry = app.world.get_resource::<TypeRegistry>();
    let mut left = limit;
    let mut more = 0usize;
    let mut room = || match left {
        0 => {
            more += 1;
            false
        }
        _ => {
            left -= 1;
            true
        }
    };
    let entity_value = |bits: u64| Value::Int(bits as i64);
    let value_of = |bits: u64, name: &str| -> Option<Value> {
        let entity = crate::ecs::Entity::from_bits(bits);
        registry.and_then(|registry| registry.get(name)).and_then(|component| (component.get)(&app.world, entity))
    };
    let (mut spawned, mut despawned, mut added, mut removed, mut changed) = (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let nothing = BTreeMap::new();
    // Alive now and not then: spawned (if anything of it can be told of).
    for (&bits, components) in now.entities.iter().filter(|(bits, _)| !was.alive.contains(*bits)) {
        if room() {
            let names: Vec<Value> = components.keys().map(|name| Value::Text((*name).to_owned())).collect();
            spawned.push(Value::Map(vec![("entity".to_owned(), entity_value(bits)), ("components".to_owned(), Value::List(names))]));
        }
    }
    // Alive then and now: what of it was added, removed or changed (an entity that had nothing
    // to tell of then, or has nothing now, among them).
    let both: std::collections::BTreeSet<u64> = now.entities.keys().chain(was.entities.keys()).copied().filter(|bits| was.alive.contains(bits) && now.alive.contains(bits)).collect();
    for bits in both {
        let (before, components) = (was.entities.get(&bits).unwrap_or(&nothing), now.entities.get(&bits).unwrap_or(&nothing));
        for (&name, &now_hash) in components {
            let kind = match before.get(name) {
                None => &mut added,
                Some(&was_hash) if was_hash != now_hash => &mut changed,
                Some(_) => continue,
            };
            if room() {
                let mut fields = vec![("entity".to_owned(), entity_value(bits)), ("component".to_owned(), Value::Text(name.to_owned()))];
                if values {
                    fields.push(("value".to_owned(), value_of(bits, name).unwrap_or(Value::Null)));
                }
                kind.push(Value::Map(fields));
            }
        }
        for &name in before.keys().filter(|name| !components.contains_key(*name)) {
            if room() {
                removed.push(Value::Map(vec![("entity".to_owned(), entity_value(bits)), ("component".to_owned(), Value::Text(name.to_owned()))]));
            }
        }
    }
    // Alive then and not now: despawned (if anything of it could be told of then).
    for &bits in was.entities.keys().filter(|bits| !now.alive.contains(*bits)) {
        if room() {
            despawned.push(entity_value(bits));
        }
    }
    let mut resources = Vec::new();
    for (&name, &now_hash) in &now.resources {
        if was.resources.get(name) != Some(&now_hash) && room() {
            let mut fields = vec![("name".to_owned(), Value::Text(name.to_owned()))];
            if values {
                let value = registry.and_then(|registry| registry.resource(name)).and_then(|resource| (resource.get)(&app.world));
                fields.push(("value".to_owned(), value.unwrap_or(Value::Null)));
            }
            resources.push(Value::Map(fields));
        }
    }
    // Those taken away.
    for &name in was.resources.keys().filter(|name| !now.resources.contains_key(*name)) {
        if room() {
            resources.push(Value::Map(vec![("name".to_owned(), Value::Text(name.to_owned())), ("removed".to_owned(), Value::Bool(true))]));
        }
    }
    vec![
        ("spawned".to_owned(), Value::List(spawned)),
        ("despawned".to_owned(), Value::List(despawned)),
        ("added".to_owned(), Value::List(added)),
        ("removed".to_owned(), Value::List(removed)),
        ("changed".to_owned(), Value::List(changed)),
        ("resources".to_owned(), Value::List(resources)),
        ("more".to_owned(), Value::Int(more as i64)),
    ]
}
