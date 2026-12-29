//! What a breakable looks like: a plain one of its stuff while it has nothing of its own, its
//! pieces each a mesh with the outside as the whole was and the broken faces paler, and the dust
//! that comes off as it breaks.

use std::collections::HashMap;

use glam::{Vec2, Vec3};

use super::{made_collider, Breakable, Breaking, Kind, Set, Stuff};
use crate::{
    asset_server::Model,
    assets::{Assets, Handle},
    ecs::{Entity, World},
    physics::{convex::ConvexHull, Collider, Shape},
    prefab::PrefabInstance,
    reflect::{NotSaved, Reflect},
    render::{Color, MadeOf, Material, Mesh, Mesh3d, Particles, Vertex},
    transform::{Children, Name, Parent, Transform},
};

/// The plain look a breakable was given, if it was.
#[derive(Clone, Debug, Default)]
pub(crate) struct Look {
    /// It was looked at once already: what was spawned with it is known by now.
    seen: bool,
    /// The settings its collider was made from, if it was made.
    fitted: Option<Set>,
    made: Option<Made>,
}

#[derive(Clone, Debug)]
struct Made {
    from: Set,
    part: Entity,
}

/// Plain boxes' meshes, one for each size there is, shared by all of that size. A resource.
#[derive(Default)]
struct Boxes(HashMap<[u32; 3], Handle<Mesh>>);

/// A hull's mesh: each face flat, its broken ones coloured as `inside`.
pub(crate) fn mesh_of(hull: &ConvexHull, cut: &[bool], inside: Color) -> Mesh {
    let mut mesh = Mesh::default();
    for (f, face) in hull.faces().iter().enumerate() {
        let ring: Vec<Vec3> = hull.ring(f).collect();
        let color = if cut.get(f).copied().unwrap_or(false) { inside } else { Color::WHITE };
        let base = mesh.vertices.len() as u32;
        let u = face.normal.any_orthonormal_vector();
        let v = face.normal.cross(u);
        mesh.vertices.extend(ring.iter().map(|p| Vertex::new(*p, face.normal, Vec2::new(p.dot(u), p.dot(v))).with_color(color)));
        for k in 1..ring.len() as u32 - 1 {
            mesh.indices.extend([base, base + k, base + k + 1]);
        }
    }
    mesh
}

/// A piece's mesh, where the game draws.
pub(crate) fn piece_mesh(world: &mut World, hull: &ConvexHull, cut: &[bool], kind: &Kind) -> Option<Handle<Mesh>> {
    let mesh = mesh_of(hull, cut, kind.inside);
    world.get_resource_mut::<Assets<Mesh>>().map(|meshes| meshes.add(mesh))
}

/// What a stuff's outside is.
fn material(kind: &Kind) -> Material {
    match kind.surface {
        // Glass: dark, and as smooth as anything is; its broken edges catch the light pale green.
        None => Material { color: Color::rgb(0.03, 0.045, 0.045), roughness: 0.04, ..Default::default() },
        Some(_) => Material { roughness: 0.8, ..Default::default() },
    }
}

fn surface(kind: &Kind) -> Option<MadeOf> {
    // The pieces share pictures: the same surface, seed and detail for all.
    kind.surface.map(|what| MadeOf { detail: 512, ..MadeOf::new(what).tinted(kind.tint) })
}

/// Gives a new piece its look.
pub(crate) fn dress_piece(world: &mut World, entity: Entity, mesh: Handle<Mesh>, kind: &Kind) {
    world.insert(entity, (Mesh3d(mesh), material(kind)));
    if let Some(surface) = surface(kind) {
        world.insert(entity, surface);
    }
}

/// Whether it has a look of its own.
fn has_own(world: &World, entity: Entity, made: Option<Entity>) -> bool {
    let shows = |entity: Entity| world.has::<Mesh3d>(entity) || world.has::<Model>(entity) || world.has::<PrefabInstance>(entity);
    shows(entity) || world.get::<Children>(entity).is_some_and(|below| below.iter().any(|child| Some(child) != made && shows(child)))
}

/// Takes a plain look away.
pub(crate) fn undo(world: &mut World, look: Look) {
    if let Some(made) = look.made {
        world.despawn(made.part);
    }
}

fn make(world: &mut World, entity: Entity, set: &Set, collider: Option<&Collider>) -> Option<Made> {
    let kind = set.stuff.kind();
    // The shape it collides as, where it is one that can be drawn plainly.
    let (offset, shape) = collider.and_then(|c| c.shapes.iter().find(|(_, s)| matches!(s, Shape::Cuboid { .. } | Shape::Convex(_)))).cloned()?;
    world.init_resource::<Boxes>();
    let mesh = match &shape {
        Shape::Cuboid { half } => {
            let key = half.to_array().map(f32::to_bits);
            let had = world.resource::<Boxes>().0.get(&key).copied();
            match had {
                Some(mesh) => mesh,
                None => {
                    let mesh = world.get_resource_mut::<Assets<Mesh>>()?.add(mesh_of(&ConvexHull::cuboid(*half), &[], Color::WHITE));
                    world.resource_mut::<Boxes>().0.insert(key, mesh);
                    mesh
                }
            }
        }
        Shape::Convex(hull) => world.get_resource_mut::<Assets<Mesh>>()?.add(mesh_of(hull, &[], Color::WHITE)),
        _ => return None,
    };
    let at = Transform { translation: offset.position, rotation: offset.rotation, ..Transform::IDENTITY };
    let part = world.spawn((at, Parent(entity), Name::new("Look"), NotSaved, Mesh3d(mesh), material(&kind)));
    if let Some(surface) = surface(&kind) {
        world.insert(part, surface);
    }
    Some(Made { from: *set, part })
}

/// Every frame, before it is worked out where things are: each breakable's collider kept as its
/// settings have it, where it is the one it was given, and its plain look made, made again and
/// taken off as it should be.
pub(crate) fn follow(world: &mut World) {
    let Some(all) = world.storage::<Breakable>().map(|all| all.entities().to_vec()) else { return };
    for entity in all {
        let Some((set, plain)) = world.get::<Breakable>(entity).map(|b| (Set::of(b), b.plain)) else { continue };
        let Some(breaking) = world.get_mut::<Breaking>(entity) else { continue };
        let mut look = std::mem::take(&mut breaking.look);
        // A collider that is the one it was made, made again as the settings now are.
        let fitted = look.fitted.get_or_insert(set);
        if *fitted != set {
            if world.get::<Collider>(entity).is_some_and(|own| own.to_value() == made_collider(fitted).to_value()) {
                world.insert(entity, made_collider(&set));
            }
            *fitted = set;
        }
        if std::mem::replace(&mut look.seen, true) {
            let made_part = look.made.as_ref().map(|made| made.part);
            let wanted = plain && !has_own(world, entity, made_part);
            if let Some(made) = look.made.take_if(|made| !wanted || made.from != set) {
                world.despawn(made.part);
            }
            if wanted && look.made.is_none() && world.contains_resource::<Assets<Mesh>>() {
                let collider = world.get::<Collider>(entity).cloned();
                look.made = make(world, entity, &set, collider.as_ref());
            }
        }
        if let Some(breaking) = world.get_mut::<Breaking>(entity) {
            breaking.look = look;
        }
    }
}

/// Dust and grit thrown up where a thing broke.
pub(crate) fn dust(world: &mut World, at: Vec3, stuff: Stuff, size: f32) {
    let Some(particles) = world.get_resource_mut::<Particles>() else { return };
    let (count, color, opacity) = match stuff {
        Stuff::Glass => return,
        Stuff::Wood => (4, Vec3::new(0.32, 0.27, 0.2), 0.35),
        Stuff::Stone => (9, Vec3::new(0.38, 0.36, 0.33), 0.55),
        Stuff::Brick => (7, Vec3::new(0.4, 0.26, 0.2), 0.5),
    };
    for _ in 0..count {
        let dir = Vec3::new(particles.random() - 0.5, particles.random() * 0.6, particles.random() - 0.5).normalize_or(Vec3::Y);
        let speed = 0.6 + particles.random() * 1.6;
        let mut puff = particles.puff(at + dir * size * 0.2, dir * speed);
        puff.color = color * (0.85 + particles.random() * 0.3);
        puff.size = (size * 0.2).clamp(0.08, 0.6);
        puff.spread = 4.0;
        puff.life = 2.5 + particles.random() * 2.0;
        puff.opacity = opacity;
        puff.rise = 0.05;
        puff.drag = 2.5;
        particles.emit(puff);
    }
}
