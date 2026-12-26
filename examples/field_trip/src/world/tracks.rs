//! Tyre tracks, which stay. Each wheel lays a ribbon a hair above the ground it rolls on, in
//! straight lengths as long as the ground and the turn allow. Every wheel's go into one mesh,
//! which is put by when it is full and a new one begun; those put by are joined into larger
//! ones, and the oldest let go: so there are never more than a couple of dozen to draw.

use std::collections::{HashMap, VecDeque};

use mira::{
    glam::{Vec2, Vec3},
    prelude::*,
    render::Vertex,
};

use super::{noise, placed};
use crate::land::{self, Ground};

/// Lengths in the mesh being added to, how many such are joined into one, and how many
/// lengths there are at most, all together.
const OPEN: usize = 384;
const JOINED: usize = 8;
const MOST: usize = 40_000;
/// How far above the ground the ribbons lie.
const LIFT: f32 = 0.022;

/// How a track looks: `kind` in `track.wgsl`, and how plainly it shows for a wheel that just
/// rolls and for one that slides or spins.
fn look(ground: Ground, strength: f32) -> Option<(f32, f32)> {
    let s = strength.clamp(0.0, 1.0);
    let (kind, rolling, sliding) = match ground {
        // Rubber comes off only when a tyre slides.
        Ground::Tarmac if s < 0.22 => return None,
        Ground::Tarmac => (1.0, 0.05, 0.92),
        Ground::Soil => (0.0, 0.62, 0.95),
        Ground::Stubble => (6.0, 0.6, 0.85),
        Ground::Wheat | Ground::Corn => (2.0, 0.9, 1.0),
        Ground::Grass => (3.0, 0.42, 0.9),
        Ground::Mud => (4.0, 0.85, 1.0),
        Ground::Gravel => (5.0, 0.25, 0.8),
    };
    Some((kind, rolling + (sliding - rolling) * s))
}

/// Across a ribbon at one place.
#[derive(Clone, Copy, Debug)]
struct Edge {
    middle: Vec3,
    left: Vec3,
    right: Vec3,
    /// How far along the ribbon, and how plain.
    along: f32,
    shows: f32,
}

type Length = [Vertex; 4];

struct Wheel {
    from: Edge,
    /// Where it is now, drawn but not yet settled.
    to: Option<Edge>,
    kind: f32,
    seed: f32,
}

struct Kept {
    mesh: Handle<Mesh>,
    entity: Entity,
    lengths: Vec<Length>,
}

/// Every track in the ground. A resource.
#[derive(Default)]
pub struct Tracks {
    wheels: HashMap<u64, Wheel>,
    open: Vec<Length>,
    /// Put by whole, and joined.
    small: Vec<Kept>,
    large: VecDeque<Kept>,
    drawn: Option<(Handle<Mesh>, Entity)>,
    material: Option<Material>,
    changed: bool,
}

fn length(from: &Edge, to: &Edge, kind: f32, seed: f32) -> Length {
    let up = Vec3::Y;
    let vertex = |at: Vec3, side: f32, edge: &Edge| Vertex::new(at, up, Vec2::new(side, (0.5 + 31.0 * edge.shows) / 32.0)).with_color(Color::rgb(edge.along, kind, seed));
    [vertex(from.left, 0.0, from), vertex(from.right, 1.0, from), vertex(to.right, 1.0, to), vertex(to.left, 0.0, to)]
}

fn mesh_of(lengths: &[Length], tips: &[Length]) -> Mesh {
    let mut mesh = Mesh::default();
    mesh.vertices.reserve((lengths.len() + tips.len()) * 4);
    mesh.indices.reserve((lengths.len() + tips.len()) * 6);
    for length in lengths.iter().chain(tips) {
        let base = mesh.vertices.len() as u32;
        mesh.vertices.extend(length);
        let [a, b, c] = [0, 1, 2].map(|n: usize| Vec3::from(length[n].position));
        // Whichever way across was given, the ribbon faces up.
        let corners = if (b - a).cross(c - a).y > 0.0 { [0, 1, 2, 0, 2, 3] } else { [0, 2, 1, 0, 3, 2] };
        mesh.indices.extend(corners.map(|n| base + n));
    }
    mesh
}

impl Tracks {
    /// A wheel touches the ground at `at`, its axle pointing `across`: called every frame for
    /// each that does. `strength` is how hard it works the ground: 0 rolling free, 1 locked
    /// or spinning. `wheel_id` tells one wheel from every other.
    pub fn press(&mut self, wheel_id: u64, at: Vec3, across: Vec3, width: f32, strength: f32, ground: Ground) {
        let Some((kind, shows)) = look(ground, strength) else { return self.lift(wheel_id) };
        let Some(side) = Vec3::new(across.x, 0.0, across.z).try_normalize() else { return };
        if !at.is_finite() {
            return;
        }
        // Through a crop it is the stalks that show it, and more go down than the tyre meets.
        let width = if matches!(ground, Ground::Wheat | Ground::Corn) { width * 1.9 } else { width };
        let edge = |along: f32| {
            let on = |p: Vec3| Vec3::new(p.x, land::height(p.x, p.z) + LIFT, p.z);
            Edge { middle: at, left: on(at - side * width * 0.5), right: on(at + side * width * 0.5), along, shows }
        };
        let far = match self.wheels.get(&wheel_id) {
            // The same ground, and it has not been put down somewhere else.
            Some(wheel) if wheel.kind == kind && wheel.to.as_ref().unwrap_or(&wheel.from).middle.distance(at) < 6.0 => {
                let far = Vec2::new(at.x - wheel.from.middle.x, at.z - wheel.from.middle.z).length();
                // Standing still, it digs no longer a track.
                if far < 0.04 {
                    return;
                }
                far
            }
            _ => {
                self.lift(wheel_id);
                let seed = land::chance(wheel_id as i32, self.open.len() as i32, 121);
                self.wheels.insert(wheel_id, Wheel { from: edge(0.0), to: None, kind, seed });
                return;
            }
        };
        self.changed = true;
        let wheel = self.wheels.get_mut(&wheel_id).expect("it was there a moment ago");
        let next = edge(wheel.from.along + far);
        // How far it may run straight: until it turns, shows more or less, or the ground
        // under its middle is not where a straight length would lie.
        let settle = match &wheel.to {
            Some(last) => {
                let (a, b) = (last.middle - wheel.from.middle, at - last.middle);
                let turn = (a.x * b.z - a.z * b.x).abs() / (a.length() * b.length()).max(1e-4);
                let half = (wheel.from.left + next.left) * 0.5;
                far > 1.7 || (far > 0.3 && turn > 0.05) || (last.shows - wheel.from.shows).abs() > 0.2 || (far > 0.45 && (land::height(half.x, half.z) + LIFT - half.y).abs() > 0.012)
            }
            None => false,
        };
        if settle {
            if let Some(last) = wheel.to.take() {
                self.open.push(length(&wheel.from, &last, wheel.kind, wheel.seed));
                let along = last.along + last.middle.distance(at);
                wheel.from = last;
                wheel.to = Some(Edge { along, ..next });
                return;
            }
        }
        wheel.to = Some(next);
    }

    /// The wheel has left the ground, or gone: its next track begins afresh.
    pub fn lift(&mut self, wheel_id: u64) {
        if let Some(Wheel { from, to: Some(to), kind, seed }) = self.wheels.remove(&wheel_id) {
            self.open.push(length(&from, &to, kind, seed));
            self.changed = true;
        }
    }

    /// How many lengths of track there are, and in how many meshes.
    pub fn count(&self) -> (usize, usize) {
        let kept = self.small.iter().chain(&self.large);
        (self.open.len() + kept.clone().map(|kept| kept.lengths.len()).sum::<usize>(), kept.count() + self.drawn.is_some() as usize)
    }
}

pub(super) fn setup(world: &mut World) {
    let tread = world.resource_mut::<Assets<Image>>().add(noise::tread());
    let material = Material { base_color_texture: Some(tread), decal: true, roughness: 0.95, ..Default::default() };
    world.resource_mut::<Tracks>().material = Some(material);
}

fn keep(world: &mut World, material: Material, lengths: Vec<Length>) -> Kept {
    let mesh = world.resource_mut::<Assets<Mesh>>().add(mesh_of(&lengths, &[]));
    let entity = world.spawn((placed(Transform::IDENTITY), Mesh3d(mesh), material, Surface::new("field::track"), NotShadowCaster));
    Kept { mesh, entity, lengths }
}

fn drop_kept(world: &mut World, kept: &Kept) {
    world.despawn(kept.entity);
    world.resource_mut::<Assets<Mesh>>().remove(kept.mesh);
}

/// Puts what was laid this frame where it is drawn from.
pub fn draw(world: &mut World) {
    world.resource_scope(|world, tracks: &mut Tracks| {
        let Some(material) = tracks.material else { return };
        if !std::mem::take(&mut tracks.changed) {
            return;
        }
        while tracks.open.len() >= OPEN {
            let full: Vec<Length> = tracks.open.drain(..OPEN).collect();
            let kept = keep(world, material, full);
            tracks.small.push(kept);
        }
        if tracks.small.len() >= JOINED {
            let mut all = Vec::with_capacity(JOINED * OPEN);
            for kept in tracks.small.drain(..) {
                drop_kept(world, &kept);
                all.extend(kept.lengths);
            }
            let kept = keep(world, material, all);
            tracks.large.push_back(kept);
            while tracks.large.iter().map(|kept| kept.lengths.len()).sum::<usize>() > MOST - (JOINED + 1) * OPEN {
                if let Some(oldest) = tracks.large.pop_front() {
                    drop_kept(world, &oldest);
                }
            }
        }
        let tips: Vec<Length> = tracks.wheels.values().filter_map(|wheel| wheel.to.as_ref().map(|to| length(&wheel.from, to, wheel.kind, wheel.seed))).collect();
        let mesh = mesh_of(&tracks.open, &tips);
        let (handle, _) = *tracks.drawn.get_or_insert_with(|| {
            let handle = world.resource_mut::<Assets<Mesh>>().add(Mesh::default());
            (handle, world.spawn((placed(Transform::IDENTITY), Mesh3d(handle), material, Surface::new("field::track"), NotShadowCaster)))
        });
        world.resource_mut::<Assets<Mesh>>().set(handle, mesh);
    });
}

pub(super) fn restart(world: &mut World) {
    world.resource_scope(|world, tracks: &mut Tracks| {
        for kept in tracks.small.drain(..).chain(tracks.large.drain(..)) {
            drop_kept(world, &kept);
        }
        tracks.wheels.clear();
        tracks.open.clear();
        tracks.changed = true;
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn roll(tracks: &mut Tracks, wheel: u64, from: Vec3, by: Vec3, steps: usize, strength: f32, ground: Ground) {
        for n in 0..steps {
            let at = from + by * n as f32;
            tracks.press(wheel, Vec3::new(at.x, land::height(at.x, at.z), at.z), by.cross(Vec3::Y), 0.3, strength, ground);
        }
    }

    fn world() -> World {
        let mut world = World::new();
        world.insert_resource(Assets::<Mesh>::default());
        world.insert_resource(Tracks { material: Some(Material::default()), ..Default::default() });
        world
    }

    #[test]
    fn a_wheel_that_rolls_leaves_one_unbroken_track_in_soil() {
        let mut tracks = Tracks::default();
        roll(&mut tracks, 1, Vec3::new(40.0, 0.0, 200.0), Vec3::new(0.5, 0.0, 0.1), 100, 0.0, Ground::Soil);
        tracks.lift(1);
        assert!((20..90).contains(&tracks.open.len()), "{} lengths in fifty metres", tracks.open.len());
        for pair in tracks.open.windows(2) {
            assert_eq!(pair[0][3].position, pair[1][0].position, "a gap");
        }
        let mesh = mesh_of(&tracks.open, &[]);
        for vertex in &mesh.vertices {
            let [x, y, z] = vertex.position;
            assert!((y - land::height(x, z) - LIFT).abs() < 1e-3);
        }
        for triangle in mesh.indices.as_chunks::<3>().0 {
            let [a, b, c] = triangle.map(|n| Vec3::from(mesh.vertices[n as usize].position));
            assert!((b - a).cross(c - a).y > 0.0, "it faces down");
        }
    }

    #[test]
    fn rubber_is_left_only_by_a_tyre_that_slides() {
        let mut tracks = Tracks::default();
        let road = Vec3::new(0.0, 0.0, 200.0);
        roll(&mut tracks, 1, road, Vec3::Z * 0.4, 40, 0.0, Ground::Tarmac);
        tracks.lift(1);
        assert!(tracks.open.is_empty());
        roll(&mut tracks, 1, road, Vec3::Z * 0.4, 40, 0.9, Ground::Tarmac);
        tracks.lift(1);
        assert!(!tracks.open.is_empty());
    }

    #[test]
    fn a_wheel_that_leaves_the_ground_leaves_a_gap() {
        let mut tracks = Tracks::default();
        roll(&mut tracks, 1, Vec3::new(40.0, 0.0, 200.0), Vec3::X * 0.5, 20, 0.0, Ground::Soil);
        tracks.lift(1);
        roll(&mut tracks, 1, Vec3::new(56.0, 0.0, 200.0), Vec3::X * 0.5, 20, 0.0, Ground::Soil);
        tracks.lift(1);
        let covered = |tracks: &Tracks, x: f32| tracks.open.iter().any(|length| (length[0].position[0]..length[2].position[0]).contains(&x));
        assert!(covered(&tracks, 45.0) && covered(&tracks, 60.0) && !covered(&tracks, 53.0));
        // Put somewhere else with no word of it (the run began again): no ribbon between.
        roll(&mut tracks, 1, Vec3::new(500.0, 0.0, 200.0), Vec3::X * 0.5, 20, 0.0, Ground::Soil);
        assert!(!covered(&tracks, 300.0));
    }

    #[test]
    fn tracks_do_not_pile_up_and_are_few_to_draw() {
        let mut world = world();
        for n in 0..1200 {
            let tracks = world.resource_mut::<Tracks>();
            for wheel in 0..60u64 {
                let at = Vec3::new(n as f32 * 2.0, 0.0, wheel as f32 * 3.0);
                tracks.press(wheel, at, Vec3::Z, 0.3, 0.0, Ground::Soil);
            }
            draw(&mut world);
        }
        let (lengths, meshes) = world.resource::<Tracks>().count();
        assert!(lengths <= MOST && lengths > MOST / 2, "{lengths}");
        assert!(meshes < 26, "{meshes}");
        assert_eq!(world.entity_count(), meshes);
        restart(&mut world);
        draw(&mut world);
        assert_eq!(world.resource::<Tracks>().count().0, 0);
        assert_eq!(world.entity_count(), 1);
    }
}
