use super::{
    access::Access,
    bundle::Bundle,
    entity::Entity,
    storage::Component,
    system::{SystemMeta, SystemParam},
    world::World,
};

type Command = Box<dyn FnOnce(&mut World) + Send>;

#[derive(Default)]
pub struct CommandQueue {
    commands: Vec<Command>,
    /// Entities spawned by the commands queued since the queue was last applied: their ids
    /// are taken at once, so a run that fails must give them back.
    spawned: Vec<Entity>,
}

impl CommandQueue {
    pub fn push(&mut self, command: impl FnOnce(&mut World) + Send + 'static) {
        self.commands.push(Box::new(command));
    }

    pub fn apply(&mut self, world: &mut World) {
        self.spawned.clear();
        for command in self.commands.drain(..) {
            command(world);
        }
    }

    /// Throws away what a run that failed had queued, and the entities it had spawned, so
    /// that none of its work is done later, when the system runs again.
    pub fn discard(&mut self, world: &mut World) {
        self.commands.clear();
        for entity in self.spawned.drain(..) {
            world.despawn(entity);
        }
    }
}

/// Deferred structural changes. They are applied right after the system that queued them.
pub struct Commands<'w, 's> {
    queue: &'s mut CommandQueue,
    world: &'w World,
}

impl World {
    /// Runs what is written for a system's [`Commands`] from code that has the whole world,
    /// and applies them when it is done.
    pub fn with_commands<R>(&mut self, f: impl FnOnce(&mut Commands) -> R) -> R {
        let mut queue = CommandQueue::default();
        let out = f(&mut Commands { queue: &mut queue, world: self });
        queue.apply(self);
        out
    }
}

impl Commands<'_, '_> {
    /// Spawns an entity. Its id is valid immediately; its components arrive when commands apply.
    pub fn spawn<B: Bundle>(&mut self, bundle: B) -> EntityCommands<'_> {
        let entity = self.world.entities().alloc();
        self.queue.spawned.push(entity);
        self.queue.push(move |world| {
            world.insert(entity, bundle);
        });
        EntityCommands {
            entity,
            queue: self.queue,
        }
    }

    pub fn entity(&mut self, entity: Entity) -> EntityCommands<'_> {
        EntityCommands {
            entity,
            queue: self.queue,
        }
    }

    pub fn despawn(&mut self, entity: Entity) {
        self.queue.push(move |world| {
            world.despawn(entity);
        });
    }

    pub fn insert_resource<R: Send + 'static>(&mut self, resource: R) {
        self.queue
            .push(move |world| world.insert_resource(resource));
    }

    pub fn remove_resource<R: 'static>(&mut self) {
        self.queue.push(|world| {
            world.remove_resource::<R>();
        });
    }

    /// Queues arbitrary work that needs `&mut World`.
    pub fn add(&mut self, command: impl FnOnce(&mut World) + Send + 'static) {
        self.queue.push(command);
    }
}

pub struct EntityCommands<'a> {
    entity: Entity,
    queue: &'a mut CommandQueue,
}

impl EntityCommands<'_> {
    pub fn id(&self) -> Entity {
        self.entity
    }

    pub fn insert<B: Bundle>(&mut self, bundle: B) -> &mut Self {
        let entity = self.entity;
        self.queue.push(move |world| {
            world.insert(entity, bundle);
        });
        self
    }

    pub fn remove<C: Component>(&mut self) -> &mut Self {
        let entity = self.entity;
        self.queue.push(move |world| {
            world.remove::<C>(entity);
        });
        self
    }

    /// Aims an event at this entity when the commands are applied. See [`World::trigger`].
    pub fn trigger<E: Send + Sync + 'static>(&mut self, event: E) -> &mut Self {
        let entity = self.entity;
        self.queue.push(move |world| {
            world.trigger(entity, event);
        });
        self
    }

    /// Queues arbitrary work on this entity that needs `&mut World`.
    pub fn add(&mut self, command: impl FnOnce(&mut World, Entity) + Send + 'static) -> &mut Self {
        let entity = self.entity;
        self.queue.push(move |world| command(world, entity));
        self
    }

    pub fn despawn(&mut self) {
        let entity = self.entity;
        self.queue.push(move |world| {
            world.despawn(entity);
        });
    }
}

impl SystemParam for Commands<'_, '_> {
    type State = CommandQueue;
    type Item<'w, 's> = Commands<'w, 's>;

    fn init_state(_world: &mut World, access: &mut Access) -> CommandQueue {
        access.defer();
        CommandQueue::default()
    }

    unsafe fn fetch<'w, 's>(
        state: &'s mut CommandQueue,
        world: &'w World,
        _meta: &SystemMeta,
    ) -> Commands<'w, 's> {
        Commands {
            queue: state,
            world,
        }
    }

    fn apply(state: &mut CommandQueue, world: &mut World) {
        state.apply(world);
    }

    fn discard(state: &mut CommandQueue, world: &mut World) {
        state.discard(world);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_given_by_whoever_has_the_world_are_applied_at_once() {
        struct Name(&'static str);
        impl Component for Name {}
        let mut world = World::new();
        let entity = world.with_commands(|commands| commands.spawn((Name("first"),)).id());
        assert_eq!(world.get::<Name>(entity).map(|n| n.0), Some("first"));
        world.with_commands(|commands| commands.entity(entity).insert((Name("second"),)).id());
        assert_eq!(world.get::<Name>(entity).map(|n| n.0), Some("second"));
    }
}
