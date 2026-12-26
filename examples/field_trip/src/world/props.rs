//! What stands on the land: `land::props` says what and where, and this puts it there, a
//! section at a time, from meshes it is given.
//!
//! Only what is near the bus is solid, and only there are bales free to be sent rolling: the
//! rest is there to be looked at.

use std::collections::{HashMap, HashSet, VecDeque};

use mira::{
    glam::{IVec2, Quat, Vec2, Vec3},
    prelude::*,
    render::Vertex,
    tasks::{Mailbox, TaskPool},
    transform::despawn_recursive,
};

use super::{placed, Focus};
use crate::land::{self, Kind, Prop, SECTION};

/// Sections are filled when any of them is as near the bus as this, and emptied further off.
const REACH: f32 = 900.0;
/// Things are solid within this of the bus, and let go of a little further.
const SOLID: f32 = 160.0;
/// Things put up in a frame, at most, once play has begun.
const PUT_A_FRAME: usize = 120;
/// How near a tree is drawn with its near model.
const NEAR_TREE: f32 = 90.0;
/// Half the height of a bale on its side. A bale's entity is at its middle, this far up.
pub const BALE_RADIUS: f32 = 0.75;
const BALE_MASS: f32 = 260.0;

/// A model: a mesh and a material for each piece. All have their origin on the ground, face
/// -Z, and are their full size.
pub type Pieces = Vec<(Handle<Mesh>, Material)>;

/// What everything looks like. The game inserts this as a resource; nothing stands until it
/// has.
#[derive(Clone)]
pub struct PropModels {
    pub pole: Pieces,
    /// Three trees, each as it is near and as it is far off.
    pub trees: [[Pieces; 2]; 3],
    pub bale: Pieces,
    pub barn: Pieces,
    pub silo: Pieces,
    pub house: Pieces,
    pub fence: Pieces,
    pub sign: Pieces,
    /// Where on a pole its two wires are made fast.
    pub wire_at: [Vec3; 2],
}

/// Something that stands on the land, as it was put there.
#[derive(Clone, Copy, Debug, PartialEq, mira::ecs::Component)]
pub struct Standing {
    pub prop: Prop,
}

/// Which thing: its section, and its number in it.
type Key = (IVec2, usize);

struct Known {
    section: IVec2,
    props: Vec<Prop>,
    wires: Mesh,
}

/// A section that is filled, or being filled.
struct Filled {
    props: Vec<Prop>,
    /// The entity for each, where there is one.
    entities: Vec<Option<Entity>>,
    /// Which are solid now.
    solid: Vec<bool>,
    wires: Option<(Entity, Handle<Mesh>)>,
}

/// Everything that stands. A resource.
#[derive(Default)]
pub struct Props {
    sections: HashMap<IVec2, Filled>,
    asked: HashSet<IVec2>,
    known: Mailbox<Known>,
    waiting: VecDeque<Key>,
    whose: HashMap<Entity, Key>,
    down: HashSet<Key>,
    to_fall: Vec<Entity>,
    /// A mesh of nothing, for a level of detail at which a piece is not there.
    nothing: Option<Handle<Mesh>>,
    wire: Option<Material>,
    frame: u32,
    begun: bool,
}

impl Props {
    /// Takes something away for good, or until the run begins again: the game has broken it
    /// and shows the pieces itself.
    pub fn knock_down(&mut self, entity: Entity) {
        self.to_fall.push(entity);
    }

    /// Things standing now.
    pub fn len(&self) -> usize {
        self.whose.len()
    }

    /// Whether everything near has been put up at least once.
    pub fn ready(&self) -> bool {
        self.begun
    }
}

/// As [`Props::knock_down`], at once, for one that has the whole world.
pub fn knock_down(world: &mut World, entity: Entity) {
    world.resource_scope(|world, props: &mut Props| fell(world, props, entity));
}

fn fell(world: &mut World, props: &mut Props, entity: Entity) {
    let Some(key) = props.whose.remove(&entity) else { return };
    props.down.insert(key);
    if let Some(filled) = props.sections.get_mut(&key.0) {
        filled.entities[key.1] = None;
        filled.solid[key.1] = false;
    }
    despawn_recursive(world, entity);
}

/// The way a thing faces, on the ground.
fn facing(turn: f32) -> Vec2 {
    Vec2::new(-turn.sin(), -turn.cos())
}

/// The next pole along the road from this one, if there is one a wire's length on.
fn next_pole<'a>(from: &Prop, poles: impl Iterator<Item = &'a Prop>) -> Option<&'a Prop> {
    let way = facing(from.turn);
    poles.filter(|pole| pole.kind == Kind::Pole).find(|pole| {
        let to = pole.at - from.at;
        (40.0..56.0).contains(&to.dot(way)) && to.perp_dot(way).abs() < 6.0 && facing(pole.turn).dot(way) > 0.9
    })
}

/// Every wire that begins in a section, as one mesh about the section's corner: thin strips,
/// two to a wire and crossed, so that one always faces the eye.
fn wires(section: IVec2, props: &[Prop], wire_at: [Vec3; 2]) -> Mesh {
    let mut mesh = Mesh::default();
    let poles: Vec<&Prop> = props.iter().filter(|prop| prop.kind == Kind::Pole).collect();
    if poles.is_empty() {
        return mesh;
    }
    let beyond = [(0, 1), (1, 0)].map(|(x, y)| land::props(section.x + x, section.y + y));
    let corner = Vec3::new(section.x as f32 * SECTION, 0.0, section.y as f32 * SECTION);
    let fast = |pole: &Prop, at: Vec3| Vec3::new(pole.at.x, land::height(pole.at.x, pole.at.y), pole.at.y) + Quat::from_rotation_y(pole.turn) * at * pole.scale - corner;
    for pole in &poles {
        let Some(next) = next_pole(pole, props.iter().chain(beyond.iter().flatten())) else { continue };
        for at in wire_at {
            let (a, b) = (fast(pole, at), fast(next, at));
            const PIECES: u32 = 10;
            let place = |n: u32| {
                let t = n as f32 / PIECES as f32;
                a.lerp(b, t) - Vec3::Y * 4.0 * 0.85 * t * (1.0 - t)
            };
            let aside = (b - a).cross(Vec3::Y).normalize_or_zero();
            for half in [Vec3::Y * 0.014, aside * 0.014] {
                let base = mesh.vertices.len() as u32;
                for n in 0..=PIECES {
                    for side in [-1.0, 1.0] {
                        mesh.vertices.push(Vertex::new(place(n) + half * side, Vec3::Y, Vec2::ZERO));
                    }
                }
                for n in 0..PIECES {
                    let k = base + n * 2;
                    mesh.indices.extend([k, k + 2, k + 1, k + 1, k + 2, k + 3]);
                }
            }
        }
    }
    mesh
}

/// What a thing is to run into, if it is anything.
fn collider(prop: &Prop) -> Option<Collider> {
    let s = prop.scale;
    let boxed = |half: Vec3| Collider::cuboid(half * s).at(Vec3::Y * half.y * s);
    // Upright and round: begun below the ground, so that its rounded foot is out of the way.
    let round = |radius: f32, tall: f32| Collider::capsule(tall + 2.0 * radius, radius).at(Vec3::Y * (tall * 0.5 - radius));
    Some(match prop.kind {
        Kind::Tree(_) => round(0.28 * s, 4.5 * s),
        Kind::Pole => round(0.17, 8.0),
        Kind::Barn => boxed(Vec3::new(4.5, 3.5, 7.5)),
        Kind::Silo => round(3.0 * s, 11.0 * s),
        Kind::House => boxed(Vec3::new(4.0, 3.0, 5.5)),
        Kind::Bale => Collider::sphere(BALE_RADIUS * s).with_friction(0.8).with_restitution(0.15),
        Kind::Fence | Kind::Sign => return None,
    })
}

fn at_rest(prop: &Prop) -> Transform {
    let up = if prop.kind == Kind::Bale { BALE_RADIUS * prop.scale - 0.04 } else { 0.0 };
    Transform::from_xyz(prop.at.x, land::height(prop.at.x, prop.at.y) + up, prop.at.y).with_rotation(Quat::from_rotation_y(prop.turn)).with_scale(Vec3::splat(prop.scale))
}

/// Puts a thing up: an entity for its first piece, which is the thing, and one for each of
/// the rest, which go with it.
fn put(world: &mut World, models: &PropModels, nothing: Handle<Mesh>, prop: Prop) -> Entity {
    let seen = |pieces: &Pieces, to: f32| -> Vec<Lods> { pieces.iter().map(|(mesh, material)| Lods(vec![LodLevel { max_distance: to, mesh: *mesh, material: *material }])).collect() };
    let mut pieces = match prop.kind {
        Kind::Pole => seen(&models.pole, 650.0),
        Kind::Bale => seen(&models.bale, 520.0),
        Kind::Barn => seen(&models.barn, 1400.0),
        Kind::Silo => seen(&models.silo, 1400.0),
        Kind::House => seen(&models.house, 1400.0),
        Kind::Fence => seen(&models.fence, 260.0),
        Kind::Sign => seen(&models.sign, 260.0),
        Kind::Tree(shape) => {
            let [near, far] = &models.trees[shape as usize % 3];
            let to = NEAR_TREE * prop.scale;
            let mut all = seen(near, to);
            all.extend(far.iter().map(|(mesh, material)| Lods(vec![LodLevel { max_distance: to, mesh: nothing, material: *material }, LodLevel { max_distance: 1400.0, mesh: *mesh, material: *material }])));
            all
        }
    }
    .into_iter();
    let standing = Standing { prop };
    // A bale's entity is at its middle, about which it rolls, and its model's is on the ground.
    if prop.kind == Kind::Bale {
        let root = world.spawn((placed(at_rest(&prop)), standing));
        for piece in pieces {
            world.spawn((Transform::from_xyz(0.0, -BALE_RADIUS, 0.0), piece, Parent(root)));
        }
        return root;
    }
    let root = match pieces.next() {
        Some(first) => world.spawn((placed(at_rest(&prop)), standing, first)),
        None => world.spawn((placed(at_rest(&prop)), standing)),
    };
    for piece in pieces {
        world.spawn((Transform::IDENTITY, piece, Parent(root)));
    }
    root
}

fn away(section: IVec2, from: Vec2) -> f32 {
    let low = section.as_vec2() * SECTION;
    (from - from.clamp(low, low + SECTION)).length()
}

/// Keeps the land about the bus filled, and what is near it solid.
pub fn follow(world: &mut World) {
    let Some(focus) = world.get_resource::<Focus>().copied() else { return };
    let Some(models) = world.remove_resource::<PropModels>() else { return };
    world.resource_scope(|world, props: &mut Props| {
        let nothing = *props.nothing.get_or_insert_with(|| world.resource_mut::<Assets<Mesh>>().add(Mesh::default()));
        for entity in std::mem::take(&mut props.to_fall) {
            fell(world, props, entity);
        }
        let bus = Vec2::new(focus.at.x, focus.at.z);

        let middle = (bus / SECTION).floor().as_ivec2();
        for y in -2..=2 {
            for x in -2..=2 {
                let section = middle + IVec2::new(x, y);
                if away(section, bus) < REACH && !props.sections.contains_key(&section) && props.asked.insert(section) {
                    let wire_at = models.wire_at;
                    TaskPool.spawn(&props.known.sender, move || {
                        let props = land::props(section.x, section.y);
                        let wires = wires(section, &props, wire_at);
                        Known { section, props, wires }
                    });
                }
            }
        }
        while let Ok(Known { section, props: all, wires }) = props.known.try_recv() {
            if !props.asked.remove(&section) {
                continue;
            }
            let strung = (!wires.indices.is_empty()).then(|| {
                let mesh = world.resource_mut::<Assets<Mesh>>().add(wires);
                let material = *props.wire.get_or_insert(Material { color: Color::rgb(0.05, 0.05, 0.055), roughness: 0.7, double_sided: true, ..Default::default() });
                let at = Transform::from_xyz(section.x as f32 * SECTION, 0.0, section.y as f32 * SECTION);
                (world.spawn((placed(at), Mesh3d(mesh), material, NotShadowCaster)), mesh)
            });
            props.waiting.extend((0..all.len()).map(|n| (section, n)));
            props.sections.insert(section, Filled { entities: vec![None; all.len()], solid: vec![false; all.len()], props: all, wires: strung });
        }

        // What is too far off goes, whole sections at a time.
        let gone: Vec<IVec2> = props.sections.keys().copied().filter(|section| away(*section, bus) > REACH + 200.0).collect();
        for section in gone {
            let Some(filled) = props.sections.remove(&section) else { continue };
            for entity in filled.entities.into_iter().flatten() {
                props.whose.remove(&entity);
                despawn_recursive(world, entity);
            }
            if let Some((entity, mesh)) = filled.wires {
                world.despawn(entity);
                world.resource_mut::<Assets<Mesh>>().remove(mesh);
            }
        }

        let most = if props.begun { PUT_A_FRAME } else { usize::MAX };
        for _ in 0..most {
            let Some((section, n)) = props.waiting.pop_front() else { break };
            let Some(filled) = props.sections.get_mut(&section) else { continue };
            if filled.entities[n].is_none() && !props.down.contains(&(section, n)) {
                let entity = put(world, &models, nothing, filled.props[n]);
                filled.entities[n] = Some(entity);
                props.whose.insert(entity, (section, n));
            }
        }
        if props.asked.is_empty() && props.waiting.is_empty() {
            props.begun = true;
        }

        // Solid near the bus, a few looks a second. What is put up since is looked at too.
        props.frame = props.frame.wrapping_add(1);
        if props.frame % 6 == 1 {
            for (section, filled) in &mut props.sections {
                if away(*section, bus) > SOLID + 60.0 && !filled.solid.contains(&true) {
                    continue;
                }
                for (n, entity) in filled.entities.iter().enumerate() {
                    let Some(entity) = *entity else { continue };
                    let prop = &filled.props[n];
                    let at = match (prop.kind, world.get::<Transform>(entity)) {
                        // It may have been knocked a long way.
                        (Kind::Bale, Some(at)) => Vec2::new(at.translation.x, at.translation.z),
                        _ => prop.at,
                    };
                    let away = at.distance(bus);
                    if !filled.solid[n] && away < SOLID {
                        let Some(collider) = collider(prop) else { continue };
                        filled.solid[n] = true;
                        world.insert(entity, collider);
                        if prop.kind == Kind::Bale {
                            let mut body = RigidBody::dynamic().with_mass(BALE_MASS);
                            (body.angular_damping, body.linear_damping) = (0.6, 0.15);
                            world.insert(entity, (body, Interpolate::default()));
                        }
                    } else if filled.solid[n] && away > SOLID + 30.0 {
                        filled.solid[n] = false;
                        world.remove::<Collider>(entity);
                        world.remove::<RigidBody>(entity);
                        world.remove::<Interpolate>(entity);
                    }
                }
            }
        }
    });
    world.insert_resource(models);
}

/// Puts back what was knocked down, and bales where they lay.
pub(super) fn restart(world: &mut World) {
    world.resource_scope(|world, props: &mut Props| {
        props.to_fall.clear();
        props.begun = false;
        for key in std::mem::take(&mut props.down) {
            props.waiting.push_front(key);
        }
        for filled in props.sections.values_mut() {
            for (n, entity) in filled.entities.iter().enumerate() {
                let (Some(entity), prop) = (*entity, &filled.props[n]) else { continue };
                if prop.kind == Kind::Bale {
                    world.remove::<RigidBody>(entity);
                    world.remove::<Interpolate>(entity);
                    world.remove::<Collider>(entity);
                    world.insert(entity, at_rest(prop));
                    filled.solid[n] = false;
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn world() -> World {
        let mut world = World::new();
        let mut meshes = Assets::<Mesh>::default();
        let mut one = || vec![(meshes.add(Mesh::cube(1.0)), Material::default())];
        let models = PropModels {
            pole: one(),
            trees: std::array::from_fn(|_| [one(), one()]),
            bale: one(),
            barn: one(),
            silo: one(),
            house: one(),
            fence: one(),
            sign: one(),
            wire_at: [Vec3::new(-0.9, 8.0, 0.0), Vec3::new(0.9, 8.0, 0.0)],
        };
        world.insert_resource(meshes);
        world.insert_resource(models);
        world.insert_resource(Focus::default());
        world.insert_resource(Props::default());
        world
    }

    fn settle(world: &mut World) {
        let mut still = 0;
        for _ in 0..2000 {
            follow(world);
            let props = world.resource::<Props>();
            // What is near is only looked over every few frames, so a while after the last is put.
            still = if props.begun && props.asked.is_empty() && props.waiting.is_empty() { still + 1 } else { 0 };
            if still > 12 {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        panic!("the land was never filled");
    }

    #[test]
    fn what_the_land_lists_stands_and_what_is_near_is_solid() {
        let mut world = world();
        let bus = Vec3::new(200.0, 0.0, 240.0);
        world.insert_resource(Focus { at: bus, eye: bus });
        settle(&mut world);
        let standing: Vec<(Vec2, Kind, bool, bool)> =
            world.query::<(Entity, &Standing)>().iter().map(|(entity, standing)| (entity, standing.prop)).collect::<Vec<_>>().into_iter().map(|(entity, prop)| (prop.at, prop.kind, world.has::<Collider>(entity), world.has::<RigidBody>(entity))).collect();
        let listed = land::props(0, 0).len();
        assert_eq!(standing.iter().filter(|(at, ..)| land::section(*at) == (0, 0)).count(), listed);
        for (at, kind, solid, body) in standing {
            let near = at.distance(Vec2::new(bus.x, bus.z)) < SOLID;
            assert_eq!(solid, near && !matches!(kind, Kind::Fence | Kind::Sign), "{kind:?} at {at}");
            assert_eq!(body, near && kind == Kind::Bale);
        }
    }

    #[test]
    fn what_is_knocked_down_stays_down_until_the_run_begins_again() {
        let mut world = world();
        settle(&mut world);
        let before = world.resource::<Props>().len();
        let entity = world.query::<(Entity, &Standing)>().iter().map(|(entity, _)| entity).next().unwrap();
        world.resource_mut::<Props>().knock_down(entity);
        settle(&mut world);
        assert!(!world.contains_entity(entity));
        assert_eq!(world.resource::<Props>().len(), before - 1);
        // Away, and back: still down.
        for at in [Vec3::new(5000.0, 0.0, 0.0), Vec3::ZERO] {
            world.insert_resource(Focus { at, eye: at });
            settle(&mut world);
        }
        assert_eq!(world.resource::<Props>().len(), before - 1);
        restart(&mut world);
        settle(&mut world);
        assert_eq!(world.resource::<Props>().len(), before);
    }

    #[test]
    fn nothing_piles_up_on_a_long_drive() {
        let mut world = world();
        let mut most = 0;
        for n in 0..12 {
            let at = Vec3::new(n as f32 * 700.0, 0.0, n as f32 * 300.0);
            world.insert_resource(Focus { at, eye: at });
            settle(&mut world);
            most = most.max(world.entity_count());
        }
        assert!(most < 12_000, "{most} entities");
        assert!(world.resource::<Assets<Mesh>>().len() < 60);
        assert!(world.resource::<Props>().sections.len() <= 30);
    }

    #[test]
    fn a_wire_runs_from_each_pole_to_the_next_even_into_the_next_section() {
        let (mut joined, mut poles, mut across) = (0, 0, 0);
        for i in -3..3 {
            for j in -3..3 {
                let own = land::props(i, j);
                let beyond = [land::props(i, j + 1), land::props(i + 1, j)];
                for pole in own.iter().filter(|prop| prop.kind == Kind::Pole) {
                    poles += 1;
                    if let Some(next) = next_pole(pole, own.iter().chain(beyond.iter().flatten())) {
                        joined += 1;
                        across += (land::section(next.at) != (i, j)) as i32;
                    }
                }
            }
        }
        assert!(joined * 10 > poles * 7 && across > 5, "{joined} of {poles} joined, {across} across");
    }
}
