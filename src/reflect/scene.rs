use std::collections::{BTreeMap, HashMap};

use super::{
    json,
    registry::TypeRegistry,
    value::{ReflectError, Value},
};
use crate::{
    asset_server::{self, AssetServer},
    ecs::{Component, Entity, World},
    transform::Parent,
};

/// The format of scene files. Raised when a change would make old readers misread new files.
const VERSION: i64 = 1;

/// Entities and their components as plain data: a level, a prefab, a save.
///
/// Only components registered in the [`TypeRegistry`] are captured. References between
/// entities (a `Parent`, say) are kept, and point at the right new entities when the scene
/// is spawned again.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Scene {
    pub entities: Vec<SceneEntity>,
    /// Registered resources by type name: the settings that belong to a level (its fog, its
    /// ambient light). Empty in a prefab.
    pub resources: Vec<(String, Value)>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SceneEntity {
    /// The entity's id when captured. Only meaningful inside the scene, as what references
    /// between its entities point to.
    pub id: u64,
    /// Component values by type name, in the order the types were registered.
    pub components: Vec<(String, Value)>,
}

/// Keeps an entity out of captured scenes: for what is made again when a scene is loaded
/// (the entities a prefab instance spawned), and what should never be saved at all.
#[derive(Clone, Copy, Debug, Default)]
pub struct NotSaved;

impl Component for NotSaved {}

/// What happened when a scene was spawned.
#[derive(Debug, Default)]
pub struct Spawned {
    /// The new entities, in the scene's order.
    pub entities: Vec<Entity>,
    /// Components that were left out, with why: an unknown type, a value that no longer
    /// fits its type, a reference to an entity that isn't in the scene.
    pub skipped: Vec<String>,
}

impl Scene {
    /// Captures every entity that has at least one registered component and isn't marked
    /// [`NotSaved`]. Handles to assets the world's `AssetServer` knows by name are saved as
    /// those names.
    pub fn capture(world: &World, registry: &TypeRegistry) -> Self {
        Self::capture_where(world, registry, |_| true)
    }

    /// Captures one entity and everything below it in the hierarchy: what to save as a
    /// prefab. The entity's own `Parent`, which leads outside the scene, is left out.
    pub fn capture_tree(world: &World, registry: &TypeRegistry, root: Entity) -> Self {
        let mut families: HashMap<Entity, Vec<Entity>> = HashMap::new();
        if let Some(parents) = world.storage::<Parent>() {
            for &child in parents.entities() {
                let parent = parents.get(child).expect("listed, so present").0;
                families.entry(parent).or_default().push(child);
            }
        }
        let mut tree = std::collections::HashSet::new();
        let mut pending = vec![root];
        while let Some(next) = pending.pop() {
            if tree.insert(next) {
                pending.extend(families.remove(&next).unwrap_or_default());
            }
        }
        let mut scene = Self::capture_where(world, registry, |entity| tree.contains(&entity));
        let parent_name = <Parent as super::Reflect>::type_name();
        if let Some(saved) = scene.entities.iter_mut().find(|e| e.id == root.to_bits()) {
            saved.components.retain(|(name, _)| name != parent_name);
        }
        // A prefab is spawned many times into worlds that have their own settings.
        scene.resources.clear();
        scene
    }

    fn capture_where(
        world: &World,
        registry: &TypeRegistry,
        keep: impl Fn(Entity) -> bool,
    ) -> Self {
        let keep = |entity| keep(entity) && !world.has::<NotSaved>(entity);
        match world.get_resource::<AssetServer>() {
            Some(server) => {
                asset_server::with_names(server, || Self::capture_plain(world, registry, &keep))
            }
            None => Self::capture_plain(world, registry, &keep),
        }
    }

    fn capture_plain(
        world: &World,
        registry: &TypeRegistry,
        keep: &dyn Fn(Entity) -> bool,
    ) -> Self {
        // Ordered by entity, so the same world always gives the same file.
        let mut entities: BTreeMap<Entity, Vec<(String, Value)>> = BTreeMap::new();
        for component in registry.saved() {
            for entity in (component.entities)(world) {
                if !keep(entity) {
                    continue;
                }
                if let Some(value) = (component.get)(world, entity) {
                    entities
                        .entry(entity)
                        .or_default()
                        .push((component.name.to_owned(), value));
                }
            }
        }
        Self {
            entities: entities
                .into_iter()
                .map(|(entity, components)| SceneEntity {
                    id: entity.to_bits(),
                    components,
                })
                .collect(),
            resources: registry
                .resources()
                .filter_map(|resource| Some((resource.name.to_owned(), (resource.get)(world)?)))
                .collect(),
        }
    }

    /// Creates the scene's entities in a world, and replaces the resources it holds.
    /// Components and resources that can't be restored are skipped and reported, so one bad
    /// value doesn't lose the rest of a level.
    pub fn spawn(&self, world: &mut World, registry: &TypeRegistry) -> Spawned {
        let entities: Vec<Entity> = self.entities.iter().map(|_| world.spawn_empty()).collect();
        self.fill(world, registry, entities)
    }

    /// Makes the world this scene and nothing else: everything a scene would have captured
    /// is despawned, with what is below it, and the scene's entities are made in its place.
    /// For a scene from another run of the program, as a saved game is, where
    /// [`restore`](Self::restore) cannot be used because the entities' ids mean nothing any
    /// more. Entities marked [`NotSaved`], and those with no registered component, are left.
    pub fn replace(&self, world: &mut World, registry: &TypeRegistry) -> Spawned {
        let mut there = Vec::new();
        for component in registry.saved() {
            for entity in (component.entities)(world) {
                if !world.has::<NotSaved>(entity) {
                    there.push(entity);
                }
            }
        }
        for entity in there {
            crate::transform::despawn_recursive(world, entity);
        }
        self.spawn(world, registry)
    }

    /// Puts the world back the way it was when this scene was captured from it: a step back
    /// in time, not a new copy. Entities that are still alive keep their ids and get their
    /// saved components back (and lose registered components they didn't have); entities
    /// made since are despawned, with everything below them; entities despawned since come
    /// back under new ids, with references to them following. Components that aren't
    /// registered, and entities marked [`NotSaved`], are left as they are.
    pub fn restore(&self, world: &mut World, registry: &TypeRegistry) -> Spawned {
        let saved: std::collections::HashSet<u64> = self.entities.iter().map(|e| e.id).collect();
        let mut made_since = Vec::new();
        for component in registry.saved() {
            for entity in (component.entities)(world) {
                if !saved.contains(&entity.to_bits()) && !world.has::<NotSaved>(entity) {
                    made_since.push(entity);
                }
            }
        }
        // Each one by itself: what was saved and has since been put under one of them stays,
        // to be put back where it was saved.
        for entity in made_since {
            world.despawn(entity);
        }
        let entities: Vec<Entity> = self
            .entities
            .iter()
            .map(|saved| {
                let entity = Entity::from_bits(saved.id);
                if world.contains_entity(entity) {
                    for component in registry.saved() {
                        let kept = saved
                            .components
                            .iter()
                            .any(|(name, _)| name == component.name);
                        if !kept && (component.get)(world, entity).is_some() {
                            (component.remove)(world, entity);
                        }
                    }
                    entity
                } else {
                    world.spawn_empty()
                }
            })
            .collect();
        self.fill(world, registry, entities)
    }

    /// Gives `entities`, one for each entity of the scene, the scene's components, and the
    /// world its resources.
    fn fill(&self, world: &mut World, registry: &TypeRegistry, entities: Vec<Entity>) -> Spawned {
        let new_ids: HashMap<u64, u64> = self
            .entities
            .iter()
            .zip(&entities)
            .map(|(saved, new)| (saved.id, new.to_bits()))
            .collect();

        let mut skipped = Vec::new();
        for (saved, &entity) in self.entities.iter().zip(&entities) {
            for (name, value) in &saved.components {
                let Some(component) = registry.get(name) else {
                    skipped.push(format!("entity {}: unknown component `{name}`", saved.id));
                    continue;
                };
                // Point references at the new entities. One that leads outside the scene
                // can't be honoured, and must not land on whatever now has that id.
                let mut value = value.clone();
                let mut dangling = false;
                value.for_each_entity(&mut |id| match new_ids.get(id) {
                    Some(new) => *id = *new,
                    None => dangling = true,
                });
                if dangling {
                    skipped.push(format!(
                        "entity {}: `{name}` refers to an entity outside the scene",
                        saved.id
                    ));
                    continue;
                }
                // Load the assets it names, and put their handles in place of the names. A
                // prefab instance keeps the names in its overrides, to be saved by them again;
                // they are loaded when the overrides are applied.
                let mut unloaded = None;
                let keeps_names = name == "mira.PrefabInstance";
                value.for_each_asset(&mut |asset| {
                    if keeps_names {
                        return;
                    }
                    let Value::Asset { kind, name } = &*asset else {
                        return;
                    };
                    match AssetServer::resolve(world, kind, name) {
                        Ok(id) => *asset = Value::Int(id as i64),
                        Err(err) => unloaded = Some(format!("{name}: {err:#}")),
                    }
                });
                if let Some(why) = unloaded {
                    skipped.push(format!(
                        "entity {}: `{name}` needs an asset: {why}",
                        saved.id
                    ));
                    continue;
                }
                if let Err(err) = (component.insert)(world, entity, &value) {
                    skipped.push(format!("entity {}: `{name}`: {err}", saved.id));
                }
            }
        }
        for (name, value) in &self.resources {
            let Some(resource) = registry.resource(name) else {
                skipped.push(format!("unknown resource `{name}`"));
                continue;
            };
            let mut value = value.clone();
            let mut dangling = false;
            value.for_each_entity(&mut |id| match new_ids.get(id) {
                Some(new) => *id = *new,
                None => dangling = true,
            });
            if dangling {
                skipped.push(format!(
                    "resource `{name}` refers to an entity outside the scene"
                ));
            } else if let Err(err) = (resource.insert)(world, &value) {
                skipped.push(format!("resource `{name}`: {err}"));
            }
        }
        Spawned { entities, skipped }
    }

    pub fn to_value(&self) -> Value {
        let entities = self
            .entities
            .iter()
            .map(|entity| {
                Value::Map(vec![
                    ("id".to_owned(), Value::Int(entity.id as i64)),
                    (
                        "components".to_owned(),
                        Value::Map(entity.components.clone()),
                    ),
                ])
            })
            .collect();
        let mut scene = vec![
            ("version".to_owned(), Value::Int(VERSION)),
            ("entities".to_owned(), Value::List(entities)),
        ];
        if !self.resources.is_empty() {
            scene.push(("resources".to_owned(), Value::Map(self.resources.clone())));
        }
        Value::Map(scene)
    }

    pub fn from_value(value: &Value) -> Result<Self, ReflectError> {
        match value.field("version") {
            Some(Value::Int(VERSION)) => {}
            Some(Value::Int(other)) => {
                return Err(ReflectError::new(format!(
                    "this is a version {other} scene, and this engine reads version {VERSION}"
                )))
            }
            _ => return Err(ReflectError::new("not a scene: it has no `version`")),
        }
        let Some(Value::List(items)) = value.field("entities") else {
            return Err(ReflectError::new("the scene has no `entities` list"));
        };
        let entities = items
            .iter()
            .enumerate()
            .map(|(index, item)| {
                let bad = |what: &str| {
                    ReflectError::new(what)
                        .inside_index(index)
                        .inside("entities")
                };
                let Some(Value::Int(id)) = item.field("id") else {
                    return Err(bad("an entity needs a whole-number `id`"));
                };
                let Some(Value::Map(components)) = item.field("components") else {
                    return Err(bad("an entity needs a `components` map"));
                };
                Ok(SceneEntity {
                    id: *id as u64,
                    components: components.clone(),
                })
            })
            .collect::<Result<_, _>>()?;
        let resources = match value.field("resources") {
            Some(Value::Map(resources)) => resources.clone(),
            None => Vec::new(),
            Some(_) => return Err(ReflectError::new("the scene's `resources` must be a map")),
        };
        Ok(Self {
            entities,
            resources,
        })
    }

    /// Writes the scene to a file as JSON.
    /// Writes the scene to a JSON file: beside it first, then put in its place whole, so a save
    /// cut short (a full disk, a crash) leaves the file there as it was.
    pub fn save(&self, path: impl AsRef<std::path::Path>) -> anyhow::Result<()> {
        use std::io::Write;
        let path = path.as_ref();
        let mut beside = path.as_os_str().to_owned();
        beside.push(".writing");
        let beside = std::path::PathBuf::from(beside);
        let written = (|| {
            let mut file = std::fs::File::create(&beside)?;
            file.write_all(self.to_json().as_bytes())?;
            file.sync_all()?;
            drop(file);
            std::fs::rename(&beside, path)
        })();
        written.map_err(|err| {
            let _ = std::fs::remove_file(&beside);
            anyhow::anyhow!("can't write {}: {err}", path.display())
        })
    }

    /// Reads a scene from a JSON file.
    pub fn load(path: impl AsRef<std::path::Path>) -> anyhow::Result<Self> {
        let path = path.as_ref();
        let text = std::fs::read_to_string(path)
            .map_err(|err| anyhow::anyhow!("can't read {}: {err}", path.display()))?;
        Self::from_json(&text).map_err(|err| anyhow::anyhow!("{}: {err}", path.display()))
    }

    pub fn to_json(&self) -> String {
        json::to_string(&self.to_value())
    }

    pub fn from_json(text: &str) -> anyhow::Result<Self> {
        Ok(Self::from_value(&json::parse(text)?)?)
    }
}
