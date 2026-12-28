//! What each soft body is made of: its points, and what holds them.
//!
//! Stiffness is given in pascals and turned into each constraint's compliance by the size of
//! what it holds, so that a block of finer points is as stiff as one of coarser: a link of
//! length `l` in a body of modulus `E` is a spring of about `E l` newtons a metre, and a
//! tetrahedron of volume `V` keeps it as a body of bulk modulus `K` would, with a compliance of
//! `36 V / K` (its constraint is six times its volume).

use std::collections::{HashMap, HashSet};

use glam::{IVec3, Quat, Vec3};

use super::{Set, MOST_POINTS};
use crate::{
    physics::soft::{Soft, SoftSettings},
    render::Mesh,
    transform::Transform,
};

/// How thick a ball's skin is taken to be, in metres: its stiffness is that of a sheet this
/// thick.
const SKIN: f32 = 0.002;
/// How stiffly a ball's skin bends of itself, against how stiffly it stretches.
const BENDS: f32 = 1e-3;
/// How much harder a ball's air keeps its volume than its pressure alone would: a ball resting on
/// a few of its points would otherwise lose much of its air to hold itself up on them, where a
/// real one holds itself up on a patch of skin as wide as its weight over its pressure.
const AIR: f32 = 10.0;
/// The least pressure a ball's air keeps its volume by, in pascals: a ball blown up not at all
/// still has air in it.
const LEAST_AIR: f32 = 500.0;
/// How much harder a block is to squash all round than along one way, against its stiffness,
/// for one as dense as water (jelly, which keeps its volume), and for one that is mostly air
/// (foam, which doesn't); those between are between.
const BULK: (f32, f32) = (5.0, 0.3);
/// How much a soft body holds against being squashed fast, in seconds for each of its
/// `damping`: what keeps a crate dropped on a cushion from bouncing off it as off a spring.
const VISCOUS: f32 = 0.0005;
/// How many cubes of points a block is made of, about, and twice as many for a flat one.
const CUBES: f32 = 64.0;
/// How strongly a block is drawn back into its shape as a whole, against its links: enough to
/// undo what is turned inside out, not so much that it is stiff.
const SHAPE: f32 = 0.3;

/// Where a point in an entity's own space is in the world.
pub(super) fn world_of(place: &Transform, local: Vec3) -> Vec3 {
    place.translation + place.rotation * (place.scale * local)
}

fn settings(set: &Set, substeps: u32) -> SoftSettings {
    SoftSettings { substeps, damping: 0.02, friction: set.friction, viscous: set.damping * VISCOUS, ..SoftSettings::default() }
}

/// Faces turned to face out from `middle`.
fn outward(soft: &Soft, faces: &mut [[u32; 3]], middle: Vec3) {
    for face in faces {
        let [a, b, c] = face.map(|i| soft.positions[i as usize]);
        if (b - a).cross(c - a).dot((a + b + c) / 3.0 - middle) < 0.0 {
            face.swap(1, 2);
        }
    }
}

/// A sphere of unit radius, its points and its faces: an icosahedron with each face cut in four,
/// `cuts` times over.
fn sphere(cuts: u32) -> (Vec<Vec3>, Vec<[u32; 3]>) {
    let t = (1.0 + 5.0f32.sqrt()) / 2.0;
    let up = Quat::from_rotation_arc(Vec3::new(-1.0, t, 0.0).normalize(), Vec3::Y);
    let mut points: Vec<Vec3> = [(-1.0, t, 0.0), (1.0, t, 0.0), (-1.0, -t, 0.0), (1.0, -t, 0.0), (0.0, -1.0, t), (0.0, 1.0, t), (0.0, -1.0, -t), (0.0, 1.0, -t), (t, 0.0, -1.0), (t, 0.0, 1.0), (-t, 0.0, -1.0), (-t, 0.0, 1.0)]
        .into_iter()
        // Turned to have a point at the top and the bottom.
        .map(|(x, y, z)| up * Vec3::new(x, y, z).normalize())
        .collect();
    let mut faces: Vec<[u32; 3]> = vec![
        [0, 11, 5], [0, 5, 1], [0, 1, 7], [0, 7, 10], [0, 10, 11], [1, 5, 9], [5, 11, 4], [11, 10, 2], [10, 7, 6], [7, 1, 8],
        [3, 9, 4], [3, 4, 2], [3, 2, 6], [3, 6, 8], [3, 8, 9], [4, 9, 5], [2, 4, 11], [6, 2, 10], [8, 6, 7], [9, 8, 1],
    ];
    for _ in 0..cuts {
        let mut middles: HashMap<(u32, u32), u32> = HashMap::new();
        let mut finer = Vec::with_capacity(faces.len() * 4);
        for [a, b, c] in faces {
            let mut middle = |i: u32, j: u32| {
                *middles.entry((i.min(j), i.max(j))).or_insert_with(|| {
                    points.push(((points[i as usize] + points[j as usize]) * 0.5).normalize());
                    (points.len() - 1) as u32
                })
            };
            let (ab, bc, ca) = (middle(a, b), middle(b, c), middle(c, a));
            finer.extend([[a, ab, ca], [ab, b, bc], [ca, bc, c], [ab, bc, ca]]);
        }
        faces = finer;
    }
    (points, faces)
}

/// A ball: a skin of linked points round a sphere of its size, kept full by its air. Returns it
/// and how far out from its points its surface is drawn.
pub(super) fn ball(set: &Set, place: &Transform) -> (Soft, f32) {
    let radius = (set.size.min_element() * 0.02).clamp(0.002, 0.01);
    let (directions, mut faces) = sphere(if set.size.max_element() > 1.5 { 3 } else { 2 });
    let mut soft = Soft { radius, settings: SoftSettings { lift: 0.5, ..settings(set, 16) }, ..Default::default() };
    let each = set.mass / directions.len() as f32;
    let half = (set.size * 0.5 - Vec3::splat(radius)).max(Vec3::splat(radius));
    for d in &directions {
        soft.add_point(world_of(place, *d * half), each);
    }
    outward(&soft, &mut faces, place.translation);
    // Each edge of the skin is a strip of it about as wide as the edge is long. A skin blown
    // tight is hard to dent as well as to stretch: it bends as stiffly as it is pulled taut by
    // its air (its pressure times half its radius, newtons a metre), and a little besides.
    let sheet = set.stiffness * SKIN;
    let taut = set.pressure.max(LEAST_AIR) * half.max_element() * 0.5 + sheet * BENDS;
    soft.add_faces(&faces, 1.0 / sheet, 1.0 / taut);
    // The air in it: squashed by a part of its volume, it pushes out by that part of its pressure
    // (as many times over as [`AIR`] says), which is what makes a ball blown up hard hard.
    let volume = soft.volume_of(&faces).abs();
    soft.add_pressure(faces, 1.0, volume / (set.pressure.max(LEAST_AIR) * AIR));
    (soft, radius)
}

/// The five tetrahedra a cube is cut into, by its corners (1 is +X, 2 +Y, 4 +Z), one way for the
/// cubes whose place adds up to even and the mirror of it for the rest, so that neighbours'
/// faces are cut alike.
const TETS: [[[usize; 4]; 5]; 2] = [
    [[0, 1, 2, 4], [3, 1, 2, 7], [5, 1, 4, 7], [6, 2, 4, 7], [1, 2, 4, 7]],
    [[1, 0, 3, 5], [2, 0, 3, 6], [4, 0, 5, 6], [7, 3, 5, 6], [0, 3, 5, 6]],
];

/// A block: a grid of points as big as it is, each cube of them five tetrahedra, every edge of
/// them a link, all of it kept in shape as a whole a little, and its outside drawn.
pub(super) fn block(set: &Set, place: &Transform) -> (Soft, f32) {
    let radius = (set.size.min_element() * 0.05).clamp(0.002, 0.02);
    // About as many cubes as [`CUBES`] says, as near cubes as they can be: close enough that
    // the corner of a box put on it doesn't go in between them.
    // A flat one more, so that it has enough across.
    let flat = (set.size.max_element() / set.size.min_element() * 0.5).clamp(1.0, 2.0);
    let spacing = (set.size.x * set.size.y * set.size.z / (CUBES * flat)).cbrt();
    let cells: [u32; 3] = std::array::from_fn(|a| ((set.size[a] / spacing).round() as u32).clamp(2, 16));
    let inner = (set.size - Vec3::splat(radius * 2.0)).max(Vec3::splat(radius));
    let count = (cells[0] + 1) * (cells[1] + 1) * (cells[2] + 1);
    let mut soft = Soft { radius, settings: settings(set, 12), ..Default::default() };
    let at = |i: u32, j: u32, k: u32| i + (cells[0] + 1) * (j + (cells[1] + 1) * k);
    for k in 0..=cells[2] {
        for j in 0..=cells[1] {
            for i in 0..=cells[0] {
                let local = (Vec3::new(i as f32 / cells[0] as f32, j as f32 / cells[1] as f32, k as f32 / cells[2] as f32) - Vec3::splat(0.5)) * inner;
                soft.add_point(world_of(place, local), set.mass / count as f32);
            }
        }
    }
    let dense = (set.mass / (set.size.x * set.size.y * set.size.z) / 1000.0).clamp(0.0, 1.0);
    let bulk = BULK.1 + (BULK.0 - BULK.1) * dense;
    let mut edges = HashSet::new();
    for k in 0..cells[2] {
        for j in 0..cells[1] {
            for i in 0..cells[0] {
                let corner = |c: usize| at(i + (c & 1) as u32, j + ((c >> 1) & 1) as u32, k + ((c >> 2) & 1) as u32);
                for tet in TETS[((i + j + k) % 2) as usize] {
                    let points = tet.map(corner);
                    soft.add_tet(points, 0.0);
                    if let Some(added) = soft.tets.last_mut() {
                        added.compliance = 36.0 * added.rest.abs() / (bulk * set.stiffness);
                    }
                    for (x, y) in [(0, 1), (0, 2), (0, 3), (1, 2), (1, 3), (2, 3)] {
                        edges.insert((points[x].min(points[y]), points[x].max(points[y])));
                    }
                }
            }
        }
    }
    let mut edges: Vec<(u32, u32)> = edges.into_iter().collect();
    edges.sort_unstable();
    for (a, b) in edges {
        let length = soft.positions[a as usize].distance(soft.positions[b as usize]).max(1e-4);
        soft.link(a, b, 1.0 / (set.stiffness * length));
    }
    let mut faces = Vec::new();
    for axis in 0..3 {
        let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
        for side in [0, cells[axis]] {
            for b in 0..cells[v] {
                for a in 0..cells[u] {
                    let point = |du: u32, dv: u32| {
                        let mut ijk = [0; 3];
                        (ijk[axis], ijk[u], ijk[v]) = (side, a + du, b + dv);
                        at(ijk[0], ijk[1], ijk[2])
                    };
                    faces.push([point(0, 0), point(1, 0), point(1, 1)]);
                    faces.push([point(0, 0), point(1, 1), point(0, 1)]);
                }
            }
        }
    }
    outward(&soft, &mut faces, place.translation);
    soft.faces = faces;
    let each = (set.size.x * set.size.y * set.size.z / (cells[0] * cells[1] * cells[2]) as f32).cbrt();
    soft.add_shape((0..count).collect(), 1.0 / (SHAPE * set.stiffness * each));
    (soft, radius)
}

/// An entity's own mesh: points where its vertices are, and on its bigger faces between them,
/// no more than [`MOST_POINTS`] of them, all kept in shape as a whole.
pub(super) fn mesh(set: &Set, place: &Transform, mesh: &Mesh) -> (Soft, f32) {
    let vertices: Vec<Vec3> = mesh.vertices.iter().map(|v| world_of(place, Vec3::from(v.position))).collect();
    let (mut low, mut high) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
    for v in &vertices {
        (low, high) = (low.min(*v), high.max(*v));
    }
    let across = (high - low).length().max(0.02);
    let mut spacing = (across / 10.0).max(0.01);
    // Where points may go: its vertices, and across each face as far apart as they are to be.
    let mut places = vertices.clone();
    for t in mesh.indices.as_chunks::<3>().0 {
        let [a, b, c] = t.map(|i| vertices.get(i as usize).copied().unwrap_or(low));
        let longest = a.distance(b).max(b.distance(c)).max(c.distance(a));
        let cuts = ((longest / spacing).ceil() as u32).min(64);
        for i in 0..=cuts {
            for j in 0..=cuts - i {
                if cuts > 1 && !(i == 0 && j == 0 || i == cuts || j == cuts) {
                    places.push(a + (b - a) * (i as f32 / cuts as f32) + (c - a) * (j as f32 / cuts as f32));
                }
            }
        }
    }
    // One point in each cube of that size that has any of them: the one nearest the middle of
    // those in it. Too many, and the cubes are made bigger.
    let points = loop {
        let mut cubes: HashMap<IVec3, (Vec3, f32)> = HashMap::new();
        for p in &places {
            let cube = cubes.entry((*p / spacing).floor().as_ivec3()).or_insert((Vec3::ZERO, 0.0));
            (cube.0, cube.1) = (cube.0 + *p, cube.1 + 1.0);
        }
        if cubes.len() <= MOST_POINTS {
            let mut nearest: HashMap<IVec3, (Vec3, f32)> = HashMap::new();
            for p in &places {
                let key = (*p / spacing).floor().as_ivec3();
                let (sum, count) = cubes[&key];
                let off = p.distance_squared(sum / count);
                let best = nearest.entry(key).or_insert((*p, f32::MAX));
                if off < best.1 {
                    *best = (*p, off);
                }
            }
            let mut points: Vec<(IVec3, Vec3)> = nearest.into_iter().map(|(key, (p, _))| (key, p)).collect();
            points.sort_unstable_by_key(|(key, _)| (key.x, key.y, key.z));
            break points.into_iter().map(|(_, p)| p).collect::<Vec<Vec3>>();
        }
        spacing *= 1.25;
    };
    let radius = (spacing * 0.1).clamp(0.002, 0.01);
    let mut soft = Soft { radius, settings: settings(set, 12), ..Default::default() };
    for p in &points {
        soft.add_point(*p, set.mass / points.len() as f32);
    }
    soft.add_shape((0..points.len() as u32).collect(), 1.0 / (set.stiffness * spacing));
    (soft, 0.0)
}
