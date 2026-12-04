//! Hooks from plugins: a plugin's function called the moment one of a component arrives on
//! an entity, or is about to leave it (by removal, or the entity's despawning), as the
//! engine's own `World::on_add` and `on_remove` are.
//!
//! The world is given one hook of its own for each component and moment a plugin asked for;
//! it calls whatever plugins' functions are kept here for them at that moment. A plugin's
//! functions are taken out of here before its library goes (retired, or reloaded), so a hook
//! never calls into a library that isn't there.

use std::{collections::HashSet, ffi::c_void};

use mira_plugin::sys::{self, MiraHookFn};

use crate::ecs::{ComponentKey, Entity, World};

/// A function a plugin gave to be called at a moment of a component's.
#[derive(Clone, Copy)]
pub(crate) struct Asked {
    pub key: ComponentKey,
    /// `MIRA_HOOK_ADDED` or `MIRA_HOOK_REMOVED`.
    pub when: u32,
    pub run: MiraHookFn,
    pub user: *mut c_void,
}

struct Kept {
    owner: crate::ecs::SystemOwner,
    plugin: String,
    asked: Asked,
}

/// The plugins' hooks, and the components and moments the world has been given a hook of its
/// own for. A resource.
#[derive(Default)]
pub(crate) struct PluginHooks {
    kept: Vec<Kept>,
    installed: HashSet<(ComponentKey, u32)>,
}

// SAFETY: the user pointers are the plugin's own, handed back to it on the main thread, which
// is the only thread plugin code is called on; the engine never reads through them.
unsafe impl Send for PluginHooks {}
unsafe impl Sync for PluginHooks {}

/// Keeps a plugin's hooks, in place of any it had (from a version before), and gives the world
/// a hook of its own for each component and moment it hasn't one for yet.
pub(crate) fn keep(world: &mut World, owner: crate::ecs::SystemOwner, plugin: &str, asked: Vec<Asked>) {
    let mut hooks = world.remove_resource::<PluginHooks>().unwrap_or_default();
    hooks.kept.retain(|kept| kept.owner != owner);
    for asked in asked {
        if hooks.installed.insert((asked.key, asked.when)) {
            let (key, when) = (asked.key, asked.when);
            let call = move |world: &mut World, entity: Entity| call_hooks(world, key, when, entity);
            match when {
                sys::MIRA_HOOK_ADDED => world.on_add_key(key, call),
                _ => world.on_remove_key(key, call),
            }
        }
        hooks.kept.push(Kept { owner, plugin: plugin.to_owned(), asked });
    }
    world.insert_resource(hooks);
}

/// Lets go of a plugin's hooks: before its library is closed.
pub(crate) fn forget(world: &mut World, owner: crate::ecs::SystemOwner) {
    if let Some(hooks) = world.get_resource_mut::<PluginHooks>() {
        hooks.kept.retain(|kept| kept.owner != owner);
    }
}

/// Calls each plugin's function for a component's moment, on `entity`.
fn call_hooks(world: &mut World, key: ComponentKey, when: u32, entity: Entity) {
    let calls: Vec<(String, Asked)> = match world.get_resource::<PluginHooks>() {
        Some(hooks) => hooks.kept.iter().filter(|kept| kept.asked.key == key && kept.asked.when == when).map(|kept| (kept.plugin.clone(), kept.asked)).collect(),
        None => return,
    };
    for (plugin, asked) in calls {
        super::system::run_hook(world, &plugin, asked.run, asked.user, entity);
    }
}
