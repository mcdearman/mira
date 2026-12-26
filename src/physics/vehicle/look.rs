//! What a vehicle looks like: a plain one made for it while it has nothing of its own, and its
//! wheels, whoever made them, put where they are.

use glam::{Quat, Vec3};

use super::{shape, Axle, Set, Vehicle, VehicleBody, VehicleState, VehicleWheel, MOST_AXLES};
use crate::{
    asset_server::Model,
    assets::{Assets, Handle},
    ecs::{Component, Entity, World},
    prefab::PrefabInstance,
    reflect::NotSaved,
    render::{Material, Mesh, Mesh3d},
    transform::{Children, Name, Parent, Transform},
};

/// The plain look a vehicle was given, if it was.
#[derive(Default)]
pub(super) struct Look {
    /// It was looked at once already: what was spawned with it is known by now.
    seen: bool,
    made: Option<Made>,
}

impl Component for Look {}

struct Made {
    /// What it was made from, and how it was painted.
    from: Shape,
    paint: [u32; 3],
    painted: Entity,
    parts: Vec<Entity>,
    meshes: Vec<Handle<Mesh>>,
}

/// Whether it has a look of its own.
fn has_own(world: &World, vehicle: Entity, made: &[Entity]) -> bool {
    let shows = |entity: Entity| world.has::<Mesh3d>(entity) || world.has::<Model>(entity) || world.has::<PrefabInstance>(entity);
    shows(vehicle) || world.get::<Children>(vehicle).is_some_and(|below| below.iter().any(|entity| !made.contains(&entity) && (shows(entity) || world.has::<VehicleWheel>(entity))))
}

/// All of a vehicle that its plain look is made from but its paint: numbers, all of them, so
/// that one is always the same as itself.
#[derive(Clone, Copy, PartialEq)]
struct Shape {
    body: VehicleBody,
    axles: [(Axle, f32); MOST_AXLES],
    count: usize,
    wheel: (f32, f32),
}

impl Shape {
    fn of(vehicle: &Vehicle) -> Self {
        let set = Set::of(vehicle, 9.81);
        let width = if vehicle.wheel_width.is_nan() { 0.2 } else { vehicle.wheel_width.clamp(0.02, 10.0) };
        // How heavy it is doesn't show.
        let body = VehicleBody { mass: 0.0, ..VehicleBody::of(&set) };
        Self { body, axles: set.axles, count: set.count, wheel: (set.radius, width) }
    }
}

fn undo(world: &mut World, made: Made) {
    for part in made.parts {
        world.despawn(part);
    }
    if let Some(meshes) = world.get_resource_mut::<Assets<Mesh>>() {
        for mesh in made.meshes {
            meshes.remove(mesh);
        }
    }
}

/// Before a vehicle is no longer one.
pub(super) fn take_off(world: &mut World, entity: Entity) {
    if let Some(made) = world.remove::<Look>(entity).and_then(|look| look.made) {
        undo(world, made);
    }
}

fn make(world: &mut World, entity: Entity, vehicle: &Vehicle) -> Option<Made> {
    let set = Set::of(vehicle, 9.81);
    let body = shape::body(&set);
    let from = Shape::of(vehicle);
    let tyre = shape::wheel(from.wheel.0, from.wheel.1);
    let meshes = world.get_resource_mut::<Assets<Mesh>>()?;
    let [paint, glass, trim, tyre] = [body.paint, body.glass, body.trim, tyre].map(|mesh| meshes.add(mesh));
    let mut part = |name: &str, mesh: Handle<Mesh>, material: Material| world.spawn((Transform::IDENTITY, Parent(entity), Name::new(name), NotSaved, Mesh3d(mesh), material));
    let painted = part("Body", paint, painting(vehicle));
    let mut parts = vec![
        painted,
        part("Windows", glass, Material { color: crate::render::Color::rgb(0.012, 0.016, 0.02), roughness: 0.06, ..Default::default() }),
        part("Trim", trim, Material { roughness: 0.55, ..Default::default() }),
    ];
    let wheels: Vec<Entity> = (0..set.count * 2).map(|_| part("Wheel", tyre, Material { roughness: 0.7, ..Default::default() })).collect();
    for (n, wheel) in wheels.iter().enumerate() {
        world.insert(*wheel, VehicleWheel { wheel: n as u32 });
    }
    parts.extend(wheels);
    Some(Made { from, paint: bits(vehicle), painted, parts, meshes: vec![paint, glass, trim, tyre] })
}

fn bits(vehicle: &Vehicle) -> [u32; 3] {
    [vehicle.paint.r, vehicle.paint.g, vehicle.paint.b].map(f32::to_bits)
}

fn painting(vehicle: &Vehicle) -> Material {
    Material { color: vehicle.paint, roughness: 0.28, ..Default::default() }
}

/// Every frame, before it is worked out where things are: the plain look made, made again and
/// taken off as it should be, and every wheel put in its place.
pub(super) fn follow(world: &mut World) {
    let vehicles: Vec<Entity> = world.storage::<Vehicle>().map_or(Vec::new(), |all| all.entities().to_vec());
    for entity in vehicles {
        dress(world, entity);
    }
    let wheels: Vec<Entity> = world.storage::<VehicleWheel>().map_or(Vec::new(), |all| all.entities().to_vec());
    for entity in wheels {
        let place = (|| {
            let wheel = world.get::<VehicleWheel>(entity)?.wheel as usize;
            let vehicle = world.get::<Parent>(entity)?.0;
            let set = Set::of(world.get::<Vehicle>(vehicle)?, 9.81);
            if wheel >= set.count * 2 {
                return None;
            }
            let state = world.get::<VehicleState>(vehicle)?;
            let (axle, hub) = set.hub(wheel);
            let now = state.wheels.get(wheel).copied().unwrap_or_default();
            let steer = if axle.steers { state.steer } else { 0.0 };
            // Right is clockwise from above; rolling forward, its top goes toward -Z.
            Some((hub + Vec3::Y * now.up, Quat::from_rotation_y(-steer) * Quat::from_rotation_x(-now.turned)))
        })();
        if let (Some((at, turn)), Some(transform)) = (place, world.get_mut::<Transform>(entity)) {
            (transform.translation, transform.rotation) = (at, turn);
        }
    }
}

fn dress(world: &mut World, entity: Entity) {
    let Some(mut look) = world.get_mut::<Look>(entity).map(std::mem::take) else { return };
    let vehicle = world.get::<Vehicle>(entity).cloned().unwrap_or_default();
    if std::mem::replace(&mut look.seen, true) {
        let wanted = vehicle.plain && !has_own(world, entity, look.made.as_ref().map_or(&[], |made| &made.parts));
        if let Some(made) = look.made.take_if(|made| !wanted || made.from != Shape::of(&vehicle)) {
            undo(world, made);
        }
        match &mut look.made {
            Some(made) if made.paint != bits(&vehicle) => {
                world.insert(made.painted, painting(&vehicle));
                made.paint = bits(&vehicle);
            }
            // A game that draws nothing keeps no meshes.
            None if wanted && world.contains_resource::<Assets<Mesh>>() => look.made = make(world, entity, &vehicle),
            _ => {}
        }
    }
    if let Some(kept) = world.get_mut::<Look>(entity) {
        *kept = look;
    }
}
