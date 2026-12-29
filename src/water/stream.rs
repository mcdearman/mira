//! Water that flows, in the world: a [`Lake`](super::Lake) that `flows`, and a [`Spring`] that
//! water comes up out of and runs from wherever the ground lets it. Each has a [`Flow`] of its
//! own over the ground about it, which goes on each step of the physics, before the bodies are
//! moved; whatever is in it takes up room in it, and its sheet is drawn as it stands each frame.

use std::sync::Arc;

use glam::{Vec2, Vec3};

use super::{
    fill::Level,
    flow::{Flow, Source, WET},
    pieces, There, Waters,
};
use crate::{
    assets::{Assets, Handle},
    ecs::{Component, Entity, World},
    ground::Grounds,
    physics::{things::Things, BodyKind, CharacterController, Collider, Iso, RigidBody, Shape},
    reflect::{NotSaved, Reflect},
    render::{Mesh, Vertex, Water},
    tasks::{Mailbox, TaskPool},
    time::FixedTime,
    transform::{place_of, GlobalTransform, Name, Transform},
};

/// At most so many squares along a side: a stretch wider than this has wider squares.
const SQUARES: f32 = 144.0;
/// The finest squares there are, and the coarsest, in metres.
const FINEST: f32 = 0.2;
const COARSEST: f32 = 2.0;

/// How wide the squares are for a stretch so wide.
pub(super) fn square_for(across: f32) -> f32 {
    (across / SQUARES).clamp(FINEST, COARSEST)
}

/// Where water comes up out of the ground, at `rate`, and runs from there wherever the ground lets
/// it: down the hill, along a hollow, into a pond, and on. Within a [`Lake`](super::Lake) that
/// flows, it feeds that lake. With a `rate` under nought it is a drain.
#[derive(Clone, Debug, PartialEq, Reflect)]
#[reflect(name = "mira.Spring", default)]
pub struct Spring {
    /// Cubic metres a second: 0.05 is a brook, 1 a stream, 20 a river. Under nought it drains.
    pub rate: f32,
    /// How far out from its place it comes up, in metres.
    pub wide: f32,
    /// How far from its place the water it gives is followed, in metres across, up to 600. Beyond
    /// that it is gone.
    pub reach: f32,
    /// What the water looks like: `clear`, `lake` or `muddy`.
    pub kind: String,
}

impl Component for Spring {}

impl Default for Spring {
    fn default() -> Self {
        Self { rate: 0.4, wide: 0.8, reach: 70.0, kind: "clear".into() }
    }
}

impl Spring {
    fn sound(&self) -> Self {
        let within = |n: f32, low: f32, high: f32, or: f32| if n.is_finite() { n.clamp(low, high) } else { or };
        Self { rate: within(self.rate, -200.0, 200.0, 0.0), wide: within(self.wide, 0.05, 40.0, 0.8), reach: within(self.reach, 4.0, 600.0, 70.0), kind: self.kind.trim().to_ascii_lowercase() }
    }

    fn water(&self, mesh: Handle<Mesh>) -> Water {
        let water = match self.kind.as_str() {
            "lake" => Water::lake(mesh),
            "muddy" => Water::lake(mesh).colored(crate::render::Color::rgb(0.42, 0.33, 0.2), crate::render::Color::rgb(0.09, 0.07, 0.04), 0.6),
            _ => Water::clear(mesh),
        };
        Water { flowing: true, sounded: true, ..water }
    }
}

/// The flow of a lake or a spring, on its entity. Not saved: it is made again.
pub(crate) struct Stream {
    pub flow: Arc<Flow>,
    /// The sheet it is drawn with, and the look of it.
    pub sheet: Option<(Entity, Handle<Mesh>)>,
    pub look: Option<Water>,
    /// Whether it is a spring's own, and not a lake's.
    pub own: bool,
}

impl Component for Stream {}

/// A spring's work: the stretch of ground it is worked out over, on a thread of its own.
pub(super) struct Springing {
    set: Spring,
    next: Mailbox<Option<Flow>>,
    asked: Option<(Vec3, u64)>,
}

impl Component for Springing {}

pub(super) fn arrive(world: &mut World, entity: Entity) {
    if !world.has::<Transform>(entity) {
        world.insert(entity, Transform::IDENTITY);
    }
    let Some(set) = world.get::<Spring>(entity).map(Spring::sound) else { return };
    world.insert(entity, Springing { set, next: Mailbox::default(), asked: None });
}

pub(super) fn leave(world: &mut World, entity: Entity) {
    world.remove::<Springing>(entity);
    if world.get::<Stream>(entity).is_some_and(|stream| stream.own) {
        if let Some(stream) = world.remove::<Stream>(entity) {
            let_go(world, entity, stream);
        }
    }
}

/// What a stream leaves when it is gone: its sheet, and its water.
pub(super) fn let_go(world: &mut World, entity: Entity, stream: Stream) {
    if let Some((sheet, mesh)) = stream.sheet {
        world.despawn(sheet);
        if let Some(meshes) = world.get_resource_mut::<Assets<Mesh>>() {
            meshes.remove(mesh);
        }
    }
    if let Some(waters) = world.get_resource_mut::<Waters>() {
        waters.0.retain(|(had, _)| *had != entity);
    }
}

/// Every frame: springs that have a stretch of their own have it worked out, and as they move,
/// again.
pub(super) fn follow_springs(world: &mut World, things: &Things) {
    let all: Vec<Entity> = world.storage::<Springing>().map_or(Vec::new(), |all| all.entities().to_vec());
    for entity in all {
        let Some(mut works) = world.remove::<Springing>(entity) else { continue };
        if let Some(set) = world.get::<Spring>(entity).map(Spring::sound) {
            works.set = set;
        }
        let at = place_of(world, entity).map(|place| place.w_axis.truncate()).filter(|at| at.is_finite()).unwrap_or(Vec3::ZERO);
        // Fed into the flow of a lake round it, it needs none of its own.
        let fed = fed_by_other(world, entity, at);
        if fed {
            if world.get::<Stream>(entity).is_some_and(|stream| stream.own) {
                let stream = world.remove::<Stream>(entity).expect("it has one");
                let_go(world, entity, stream);
            }
            works.asked = None;
            world.insert(entity, works);
            continue;
        }
        while let Ok(made) = works.next.try_recv() {
            let Some(made) = made else { continue };
            let mut made = made;
            // What water there was stays where it is, if the stretch is the same.
            if let Some(had) = world.get::<Stream>(entity) {
                let had = &had.flow;
                if had.origin == made.origin && had.nx == made.nx && had.nz == made.nz {
                    let bed = std::mem::take(&mut made.bed);
                    made = (**had).clone();
                    made.bed = bed;
                }
            }
            match world.get_mut::<Stream>(entity) {
                Some(stream) => stream.flow = Arc::new(made),
                None => {
                    world.insert(entity, Stream { flow: Arc::new(made), sheet: None, look: None, own: true });
                }
            }
            super::wake(world);
        }
        let moved = works.asked.is_none_or(|(was, number)| was.distance(at) > works.set.reach * 0.25 || number != things.number && near(things, number, at, works.set.reach));
        if moved {
            let half = works.set.reach * 0.5;
            let cell = square_for(works.set.reach);
            let n = (works.set.reach / cell).ceil() as usize;
            let grounds = world.get_resource::<Grounds>().map(Grounds::bare).unwrap_or_default();
            let level = Level { grounds, things: things.settled.iter().filter(|thing| !matches!(thing.shape, Shape::Field(_)) && thing.bounds.min.x < at.x + half && thing.bounds.max.x > at.x - half && thing.bounds.min.z < at.z + half && thing.bounds.max.z > at.z - half).cloned().collect() };
            // A stretch that keeps to the same squares as it moves, so the water on it may stay.
            let origin = ((Vec2::new(at.x, at.z) - half) / cell).floor() * cell;
            let top = at.y + 40.0;
            works.asked = Some((at, things.number));
            TaskPool.spawn(&works.next.sender, move || {
                let made = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| Flow::new(origin, n, n, cell, |p| level.under(p, top).unwrap_or(-1e4))));
                made.map_err(|_| log::error!("a spring at {at} found no ground to run over")).ok()
            });
        }
        world.insert(entity, works);
    }
}

/// Whether anything was built or taken away near a place since then.
fn near(things: &Things, since: u64, at: Vec3, reach: f32) -> bool {
    let half = Vec2::splat(reach * 0.5);
    let middle = Vec2::new(at.x, at.z);
    things.since(since).is_none_or(|places| places.iter().any(|(low, high)| low.cmple(middle + half).all() && high.cmpge(middle - half).all()))
}

/// Whether another stream, not this one's own, covers a place.
fn fed_by_other(world: &World, entity: Entity, at: Vec3) -> bool {
    let Some(streams) = world.storage::<Stream>() else { return false };
    streams.entities().iter().any(|other| *other != entity && streams.get(*other).is_some_and(|stream| !stream.own && stream.flow.covers(Vec2::new(at.x, at.z))))
}

/// Every step of the physics, before the bodies are borne up: what is in each stream takes up
/// room in it, each spring gives what it gives, and on it goes.
pub(super) fn flow(world: &mut World) {
    let Some(streams) = world.storage::<Stream>() else { return };
    let all: Vec<Entity> = streams.entities().to_vec();
    if all.is_empty() {
        return;
    }
    let Some(dt) = world.get_resource::<FixedTime>().map(FixedTime::timestep_secs).filter(|dt| *dt > 0.0) else { return };
    let springs: Vec<(Vec3, Spring)> = world.storage::<Spring>().map_or(Vec::new(), |all| {
        all.entities().iter().filter_map(|entity| Some((place_of(world, *entity)?.w_axis.truncate(), all.get(*entity)?.sound()))).filter(|(at, _)| at.is_finite()).collect()
    });
    let bodies = in_water(world);
    let mut waters = world.remove_resource::<Waters>().unwrap_or_default();
    let mut done: Vec<(Entity, Stream)> = Vec::with_capacity(all.len());
    for entity in all {
        let Some(mut stream) = world.remove::<Stream>(entity) else { continue };
        // Its own water is let go of while it goes on, so that it is not copied.
        waters.0.retain(|(had, _)| *had != entity);
        let flow = Arc::make_mut(&mut stream.flow);
        flow.sources = springs.iter().filter(|(at, _)| flow.covers(Vec2::new(at.x, at.z))).map(|(at, spring)| Source { at: Vec2::new(at.x, at.z), wide: spring.wide, rate: spring.rate }).collect();
        // A spring with a stretch of its own feeds only that.
        if stream.own {
            let at = place_of(world, entity).map(|place| place.w_axis.truncate()).unwrap_or(Vec3::ZERO);
            flow.sources.retain(|source| source.at.distance(Vec2::new(at.x, at.z)) < 1e-3);
            if flow.sources.is_empty() {
                if let Some(spring) = world.get::<Spring>(entity).map(Spring::sound) {
                    flow.sources.push(Source { at: Vec2::new(at.x, at.z), wide: spring.wide, rate: spring.rate });
                }
            }
        }
        take_up(flow, &bodies);
        flow.step(dt);
        done.push((entity, stream));
    }
    // What runs out of one stretch onto another goes on there: a brook into a lake.
    for from in 0..done.len() {
        let out = std::mem::take(&mut Arc::make_mut(&mut done[from].1.flow).out);
        for (at, much) in out {
            if let Some(to) = (0..done.len()).find(|to| *to != from && done[*to].1.flow.covers(at)) {
                Arc::make_mut(&mut done[to].1.flow).pour(at, much);
            }
        }
    }
    for (entity, stream) in done {
        waters.0.push((entity, There::Flow(stream.flow.clone())));
        world.insert(entity, stream);
    }
    world.insert_resource(waters);
    wake_where_it_moves(world);
}

/// Something that may be in the water: its pieces as boxes, each its middle, its volume, how
/// far it goes up and down from that, and how wide it is.
struct InIt {
    pieces: Vec<(Vec3, f32, f32)>,
}

fn in_water(world: &World) -> Vec<InIt> {
    let mut all = Vec::new();
    if let Some(bodies) = world.storage::<RigidBody>() {
        for entity in bodies.entities() {
            let Some(body) = bodies.get(*entity).filter(|body| body.kind == BodyKind::Dynamic) else { continue };
            let _ = body;
            let (Some(at), Some(collider)) = (world.get::<Transform>(*entity), world.get::<Collider>(*entity)) else { continue };
            if collider.sensor || world.has::<CharacterController>(*entity) {
                continue;
            }
            let base = Iso::new(at.translation, at.rotation);
            if !base.position.is_finite() || !base.rotation.is_normalized() {
                continue;
            }
            let pieces = pieces(collider, &base).into_iter().map(|piece| (piece.at, piece.volume, piece.high)).collect();
            all.push(InIt { pieces });
        }
    }
    if let Some(walkers) = world.storage::<CharacterController>() {
        for entity in walkers.entities() {
            let (Some(c), Some(at)) = (walkers.get(*entity), world.get::<GlobalTransform>(*entity).map(GlobalTransform::translation)) else { continue };
            if !at.is_finite() || !(c.height > 0.0 && c.radius > 0.0) {
                continue;
            }
            // A body is not as round as the capsule it is moved by: half as much.
            let volume = std::f32::consts::PI * c.radius * c.radius * c.height * 0.5;
            all.push(InIt { pieces: vec![(at, volume, c.height * 0.5)] });
        }
    }
    all
}

/// How much room all that is in the water takes up in it, square by square.
fn take_up(flow: &mut Flow, all: &[InIt]) {
    let mut taken: Vec<(usize, f32)> = Vec::new();
    let area = flow.cell * flow.cell;
    for thing in all {
        for (at, volume, high) in &thing.pieces {
            if !(*volume > 0.0 && *high > 0.0) {
                continue;
            }
            let place = Vec2::new(at.x, at.z);
            let Some(here) = flow.here(place) else { continue };
            let thick = 2.0 * high;
            let under = (here.level - (at.y - high)).clamp(0.0, thick);
            if under <= 0.0 {
                continue;
            }
            // Its footing, as a square of so much ground.
            let side = (volume / thick).sqrt();
            let (low, top) = (place - side * 0.5, place + side * 0.5);
            let from = ((low - flow.origin) / flow.cell).floor().max(Vec2::ZERO);
            let to = ((top - flow.origin) / flow.cell).ceil().min(Vec2::new(flow.nx as f32, flow.nz as f32));
            for z in from.y as usize..to.y as usize {
                for x in from.x as usize..to.x as usize {
                    let corner = flow.origin + Vec2::new(x as f32, z as f32) * flow.cell;
                    let over = (top.min(corner + flow.cell) - low.max(corner)).max(Vec2::ZERO);
                    let part = over.x * over.y / area;
                    if part > 0.0 {
                        taken.push((flow.at(x, z), under * part));
                    }
                }
            }
        }
    }
    // Nowhere does it take up more than all the height there is: a hull on a wet bed is not a
    // tower of water. And the water is pushed aside by half of it: all of it, with what floats
    // being borne up by the same water, rings back and forth between the two longer than water does.
    for (n, much) in &mut taken {
        *much = much.min(flow.depth[*n] + 0.6) * 0.5;
    }
    flow.take_up(taken);
}

/// What lies still in water that now moves, or that has come to it, wakes.
fn wake_where_it_moves(world: &mut World) {
    let Some(waters) = world.get_resource::<Waters>() else { return };
    let bodies: Vec<Entity> = world.storage::<RigidBody>().map_or(Vec::new(), |all| all.entities().iter().copied().filter(|entity| all.get(*entity).is_some_and(RigidBody::is_sleeping)).collect());
    let mut wake = Vec::new();
    for entity in bodies {
        let Some(at) = world.get::<Transform>(entity).map(|at| at.translation) else { continue };
        let lowest = world.get::<Collider>(entity).map_or(at.y, |collider| {
            let base = Iso::new(at, world.get::<Transform>(entity).map_or(Default::default(), |at| at.rotation));
            collider.shapes.iter().map(|(offset, shape)| shape.aabb(&base.mul(offset)).min.y).fold(at.y, f32::min)
        });
        for (_, there) in &waters.0 {
            let There::Flow(flow) = there else { continue };
            if let Some(here) = flow.here(Vec2::new(at.x, at.z)) {
                if here.depth > WET * 4.0 && (here.moving.length() > 0.08 || here.level > lowest + 0.01 && !world.has::<super::InWater>(entity)) {
                    wake.push(entity);
                    break;
                }
            }
        }
    }
    for entity in wake {
        if let Some(body) = world.get_mut::<RigidBody>(entity) {
            body.wake();
        }
    }
}

/// Every frame: the sheet of each stream is drawn as the water now stands.
pub(super) fn draw(world: &mut World) {
    let all: Vec<Entity> = world.storage::<Stream>().map_or(Vec::new(), |all| all.entities().to_vec());
    if all.is_empty() || !world.contains_resource::<Assets<Mesh>>() {
        return;
    }
    for entity in all {
        let Some(mut stream) = world.remove::<Stream>(entity) else { continue };
        let mesh = sheet(&stream.flow);
        let look = if stream.own { world.get::<Spring>(entity).map(Spring::sound).map(|set| move |mesh| set.water(mesh)) } else { None };
        let place = Transform::IDENTITY;
        match stream.sheet {
            Some((sheet, handle)) if world.contains_entity(sheet) => {
                world.resource_mut::<Assets<Mesh>>().set(handle, mesh);
                if let Some(look) = &look {
                    let water = look(handle);
                    if world.get::<Water>(sheet) != Some(&water) {
                        world.insert(sheet, water);
                    }
                } else if let Some(water) = stream.look.map(|water| Water { mesh: handle, ..water }).filter(|water| world.get::<Water>(sheet) != Some(water)) {
                    world.insert(sheet, water);
                }
            }
            _ => {
                let handle = world.resource_mut::<Assets<Mesh>>().add(mesh);
                let sheet = world.spawn((place, GlobalTransform(place.matrix()), Name::new("Flowing water"), NotSaved));
                let water = look.as_ref().map(|look| look(handle)).or(stream.look.map(|water| Water { mesh: handle, ..water }));
                if let Some(water) = water {
                    world.insert(sheet, water);
                }
                stream.sheet = Some((sheet, handle));
            }
        }
        world.insert(entity, stream);
    }
}

/// The sheet of a flow as it stands: a corner on each corner of its squares, as high as the water
/// there, whose colour says how deep it is, how fast it goes, and whose second texture place how
/// white it is. Where no water is near there is no sheet.
pub(crate) fn sheet(flow: &Flow) -> Mesh {
    let (nx, nz) = (flow.nx, flow.nz);
    let mut mesh = Mesh::default();
    let mut index = vec![u32::MAX; (nx + 1) * (nz + 1)];
    let mut corners = vec![super::flow::Corner::default(); (nx + 1) * (nz + 1)];
    let [x0, x1, z0, z1] = flow.wet_about(1);
    flow.corners([x0, x1, z0, z1], |x, z, corner| corners[z * (nx + 1) + x] = corner);
    let wet = |x: usize, z: usize| flow.depth[flow.at(x, z)] > WET;
    let level = |x: usize, z: usize| corners[z.min(nz) * (nx + 1) + x.min(nx)].level;
    for z in z0..z1 {
        for x in x0..x1 {
            if !wet(x, z) {
                continue;
            }
            let quad = [(x, z), (x + 1, z), (x + 1, z + 1), (x, z + 1)];
            let mut ids = [0u32; 4];
            for (k, (cx, cz)) in quad.iter().enumerate() {
                let n = cz * (nx + 1) + cx;
                if index[n] == u32::MAX {
                    let corner = corners[n];
                    let at = flow.place(*cx as f32, *cz as f32).with_y(corner.level);
                    // Which way it faces, from the corners beside it.
                    let (l, r) = (level(cx.saturating_sub(1), *cz), level(cx + 1, *cz));
                    let (b, f) = (level(*cx, cz.saturating_sub(1)), level(*cx, cz + 1));
                    let span_x = (cx + 1).min(nx) - cx.saturating_sub(1);
                    let span_z = (cz + 1).min(nz) - cz.saturating_sub(1);
                    let normal = Vec3::new(-(r - l) / (span_x.max(1) as f32 * flow.cell), 1.0, -(f - b) / (span_z.max(1) as f32 * flow.cell)).normalize_or(Vec3::Y);
                    let mut vertex = Vertex::new(at, normal, Vec2::new(corner.froth, 1.0));
                    vertex.color = [if corner.wet { corner.depth } else { -0.05 }, corner.moving.x, corner.moving.y];
                    index[n] = mesh.vertices.len() as u32;
                    mesh.vertices.push(vertex);
                }
                ids[k] = index[n];
            }
            mesh.indices.extend_from_slice(&[ids[0], ids[2], ids[1], ids[0], ids[3], ids[2]]);
        }
    }
    mesh
}
