//! How a soft body looks: a plain one of its own made for it while it has no mesh, and its own
//! mesh, if it has one, bent on a copy that is drawn in its place.

use glam::Vec3;

use super::{SoftBody, SoftBodyState};
use crate::{
    asset_server::AssetServer,
    assets::{Assets, Handle},
    ecs::{Component, Entity, World},
    reflect::NotSaved,
    render::{Material, Mesh, Mesh3d},
    transform::{Name, Parent, Transform},
};

/// What a soft body is drawn with.
#[derive(Default)]
pub(super) struct Look {
    /// The plain look made for it: the entity it is on, and its mesh.
    plain: Option<(Entity, Handle<Mesh>)>,
    /// Its own mesh, and the copy of it that is bent and drawn instead.
    own: Option<(Handle<Mesh>, Handle<Mesh>)>,
    /// How the plain look was painted.
    paint: Option<[u32; 6]>,
}

impl Component for Look {}

/// Its own mesh as it was made, if it has one and it is there to be had.
pub(super) fn own_mesh(world: &World, entity: Entity) -> Option<Mesh> {
    let mesh = match world.get::<Look>(entity).and_then(|look| look.own) {
        Some((original, _)) => original,
        None => world.get::<Mesh3d>(entity)?.0,
    };
    world.get_resource::<Assets<Mesh>>()?.get(mesh).cloned()
}

fn painting(body: &SoftBody) -> Material {
    let through = if body.see_through.is_nan() { 0.0 } else { body.see_through.clamp(0.0, 1.0) };
    let roughness = if body.roughness.is_nan() { 0.5 } else { body.roughness.clamp(0.02, 1.0) };
    Material { color: body.color, roughness, translucency: through * 0.8, subsurface: through, ..Default::default() }
}

fn bits(body: &SoftBody) -> [u32; 6] {
    [body.color.r, body.color.g, body.color.b, body.color.a, body.roughness, body.see_through].map(f32::to_bits)
}

/// Normals worked out again from the faces each vertex is in, after the vertices have moved.
pub(super) fn smooth(mesh: &mut Mesh) {
    let mut normals = vec![Vec3::ZERO; mesh.vertices.len()];
    for t in mesh.indices.chunks_exact(3) {
        let [a, b, c] = [t[0], t[1], t[2]].map(|i| i as usize);
        let (Some(pa), Some(pb), Some(pc)) = (mesh.vertices.get(a), mesh.vertices.get(b), mesh.vertices.get(c)) else { continue };
        let [pa, pb, pc] = [pa, pb, pc].map(|v| Vec3::from(v.position));
        let normal = (pb - pa).cross(pc - pa);
        for i in [a, b, c] {
            normals[i] += normal;
        }
    }
    for (vertex, normal) in mesh.vertices.iter_mut().zip(normals) {
        vertex.normal = normal.normalize_or(Vec3::from(vertex.normal)).into();
    }
}

/// Every frame: each soft body drawn as it now is.
pub(super) fn draw(world: &mut World) {
    let all: Vec<Entity> = world.storage::<SoftBody>().map_or(Vec::new(), |all| all.entities().to_vec());
    if all.is_empty() || !world.contains_resource::<Assets<Mesh>>() {
        return;
    }
    for entity in all {
        let Some(mut state) = world.get_mut::<SoftBodyState>(entity).map(std::mem::take) else { continue };
        let Some(mut look) = world.get_mut::<Look>(entity).map(std::mem::take) else {
            world.insert(entity, state);
            continue;
        };
        dress(world, entity, &mut state, &mut look);
        world.insert(entity, (state, look));
    }
}

fn dress(world: &mut World, entity: Entity, state: &mut SoftBodyState, look: &mut Look) {
    let Some(built) = state.built.as_ref() else { return };
    let (Some(place), Some(body)) = (world.get::<Transform>(entity).copied(), world.get::<SoftBody>(entity).cloned()) else { return };
    let showing = world.get::<Mesh3d>(entity).map(|mesh| mesh.0);
    if built.skin.is_none() {
        // A mesh of its own has come since it was made: it is made again, to bend that.
        if showing.is_some() {
            undo_plain(world, look);
            state.built = None;
            return;
        }
        let Some(meshes) = world.get_resource_mut::<Assets<Mesh>>() else { return };
        let (child, mesh) = match look.plain {
            Some(plain) => plain,
            None => {
                let mesh = meshes.add(Mesh::default());
                let child = world.spawn((Transform::IDENTITY, Parent(entity), Name::new("Soft body"), NotSaved, Mesh3d(mesh), painting(&body)));
                look.paint = Some(bits(&body));
                look.plain = Some((child, mesh));
                (child, mesh)
            }
        };
        if look.paint != Some(bits(&body)) {
            world.insert(child, painting(&body));
            look.paint = Some(bits(&body));
        }
        if let Some(drawn) = world.get_resource_mut::<Assets<Mesh>>().and_then(|meshes| meshes.get_mut(mesh)) {
            built.draw(&place, drawn);
        }
        return;
    }
    let copy = match (look.own, showing) {
        // The game has given it another mesh: it is made again from that.
        (Some((_, copy)), Some(now)) if now != copy => {
            forget(world, copy);
            look.own = None;
            state.built = None;
            return;
        }
        (Some((_, copy)), Some(_)) => copy,
        (None, Some(original)) => {
            let Some(meshes) = world.get_resource_mut::<Assets<Mesh>>() else { return };
            let Some(mesh) = meshes.get(original).cloned() else { return };
            let copy = meshes.add(mesh);
            if let Some(server) = world.get_resource_mut::<AssetServer>() {
                server.name_copy(copy, original);
            }
            if let Some(shown) = world.get_mut::<Mesh3d>(entity) {
                shown.0 = copy;
            }
            look.own = Some((original, copy));
            copy
        }
        (_, None) => return,
    };
    if let Some(drawn) = world.get_resource_mut::<Assets<Mesh>>().and_then(|meshes| meshes.get_mut(copy)) {
        built.draw(&place, drawn);
    }
}

fn forget(world: &mut World, copy: Handle<Mesh>) {
    if let Some(meshes) = world.get_resource_mut::<Assets<Mesh>>() {
        meshes.remove(copy);
    }
    if let Some(server) = world.get_resource_mut::<AssetServer>() {
        server.forget_copy(copy);
    }
}

fn undo_plain(world: &mut World, look: &mut Look) {
    if let Some((child, mesh)) = look.plain.take() {
        world.despawn(child);
        if let Some(meshes) = world.get_resource_mut::<Assets<Mesh>>() {
            meshes.remove(mesh);
        }
    }
    look.paint = None;
}

/// Before a soft body is no longer one: its plain look taken away, and its own mesh shown again.
pub(super) fn take_off(world: &mut World, entity: Entity) {
    let Some(mut look) = world.remove::<Look>(entity) else { return };
    undo_plain(world, &mut look);
    if let Some((original, copy)) = look.own.take() {
        if let Some(shown) = world.get_mut::<Mesh3d>(entity).filter(|shown| shown.0 == copy) {
            shown.0 = original;
        }
        forget(world, copy);
    }
}
