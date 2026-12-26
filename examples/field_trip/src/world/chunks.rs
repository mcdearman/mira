//! The land's surface, in square pieces round the bus: fine ones near, in the very triangles
//! `land::ground` stands things on, and coarser the further off, each twice the size of the
//! last with the same number of squares. A piece too coarse for where it is, is swapped for
//! its four quarters once all four are made, and not before, so there is never a hole. They
//! are made on the engine's background threads.
//!
//! Pieces of different fineness do not meet exactly: each has a skirt hanging from its edge
//! that hides the crack.

use std::collections::{HashMap, HashSet};

use mira::{
    glam::{IVec2, Vec2, Vec3},
    prelude::*,
    render::Vertex,
    tasks::{Mailbox, TaskPool},
};

use super::{crops::Crops, placed, Focus, Paints};
use crate::land::{self, Ground, STEP};

/// Squares along each side of a piece, however large it is.
pub const SQUARES: i32 = 64;
/// How many sizes there are: 128 m a side with 2 m squares, up to 2048 m with 32 m squares.
pub const LEVELS: u32 = 5;
/// How near a place must be to be drawn finer than each size draws it.
const NEARER_THAN: [f32; LEVELS as usize] = [0.0, 120.0, 270.0, 560.0, 1200.0];
/// Land is made out to here. The haze has it long before.
const REACH: f32 = 2600.0;
/// Pieces being made at once, and taken in each frame.
const MAKING: usize = 10;
const TAKEN_A_FRAME: usize = 3;
/// How high the tops of the corn stand, as a surface.
pub const CANOPY: f32 = 2.25;

/// One piece: its size, and where it is, counted in its own size.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Piece {
    pub level: u32,
    pub at: IVec2,
}

impl Piece {
    pub fn step(self) -> f32 {
        STEP * (1 << self.level) as f32
    }

    pub fn size(self) -> f32 {
        self.step() * SQUARES as f32
    }

    pub fn corner(self) -> Vec2 {
        self.at.as_vec2() * self.size()
    }

    fn quarters(self) -> [Piece; 4] {
        [(0, 0), (1, 0), (0, 1), (1, 1)].map(|(x, y)| Piece { level: self.level - 1, at: self.at * 2 + IVec2::new(x, y) })
    }

    /// How far a place is from the nearest of it.
    fn away(self, from: Vec2) -> f32 {
        let (low, high) = (self.corner(), self.corner() + self.size());
        (from - from.clamp(low, high)).length()
    }
}

/// How high the land is for a coarse piece: without the ditches, which are narrower than its
/// squares and would come and go along a road as broken teeth.
fn far_shape(x: f32, z: f32) -> f32 {
    let at = Vec2::new(x, z);
    match land::nearest_road(at) {
        // Across a road and its ditches the land runs straight from side to side.
        Some(near) if near.off.abs() < land::DITCH.1 => {
            let way = near.line.toward(near.line.along(at));
            let across = if near.line.north { Vec2::new(way.y, -way.x) } else { Vec2::new(-way.y, way.x) };
            let middle = at - across * near.off;
            let (a, b) = (middle - across * land::DITCH.1, middle + across * land::DITCH.1);
            let t = near.off / land::DITCH.1 * 0.5 + 0.5;
            let (low, high) = (land::shape(a.x, a.y), land::shape(b.x, b.y));
            low + (high - low) * t
        }
        _ => land::shape(x, z),
    }
}

/// A piece's surface, its corner at the origin, and of how many triangles the skirt is.
pub fn mesh(piece: Piece) -> Mesh {
    let step = piece.step();
    let high = |x: f32, z: f32| if piece.level == 0 { land::shape(x, z) } else { far_shape(x, z) };
    // One row more all round, for which way the surface faces at the edge.
    let side = SQUARES + 3;
    let mut heights = Vec::with_capacity((side * side) as usize);
    for j in -1..=SQUARES + 1 {
        for i in -1..=SQUARES + 1 {
            // Counted from the world's middle, not this piece's corner, so that every piece
            // has the same number for the same place.
            let place = piece.at * SQUARES + IVec2::new(i, j);
            heights.push(high(place.x as f32 * step, place.y as f32 * step));
        }
    }
    let at = |i: i32, j: i32| heights[((j + 1) * side + i + 1) as usize];
    let mut mesh = Mesh::default();
    let count = (SQUARES + 1) as u32;
    mesh.vertices.reserve((count * count + count * 4) as usize);
    mesh.indices.reserve((SQUARES * SQUARES * 6 + SQUARES * 24) as usize);
    for j in 0..=SQUARES {
        for i in 0..=SQUARES {
            let up = Vec3::new(at(i - 1, j) - at(i + 1, j), 2.0 * step, at(i, j - 1) - at(i, j + 1)).normalize();
            mesh.vertices.push(Vertex::new(Vec3::new(i as f32 * step, at(i, j), j as f32 * step), up, Vec2::ZERO));
        }
    }
    for j in 0..SQUARES as u32 {
        for i in 0..SQUARES as u32 {
            let a = j * count + i;
            let (b, c, d) = (a + 1, a + count, a + count + 1);
            // Cut from the far X corner to the far Z corner, as `land::ground` has it.
            mesh.indices.extend([a, c, b, b, c, d]);
        }
    }
    // The skirt, on each side in turn, going round so that it faces outward.
    let last = SQUARES as u32;
    let deep = 0.5 + step * 0.35;
    for side in 0..4 {
        let place = |n: u32| match side {
            0 => (last - n, 0),
            1 => (n, last),
            2 => (0, n),
            _ => (last, last - n),
        };
        let base = mesh.vertices.len() as u32;
        for n in 0..=last {
            let (i, j) = place(n);
            let mut hem = mesh.vertices[(j * count + i) as usize];
            hem.position[1] -= deep;
            mesh.vertices.push(hem);
        }
        for n in 0..last {
            let top = |n| {
                let (i, j) = place(n);
                j * count + i
            };
            let (a, b) = (top(n), top(n + 1));
            mesh.indices.extend([a, base + n, b, b, base + n, base + n + 1]);
        }
    }
    mesh
}

/// The top of the corn over a piece, where it has any, with the squares left out that have
/// been driven through; its corner at the origin. Its sides stand wherever it stops.
fn canopy(piece: Piece, trodden: &HashSet<IVec2>) -> Mesh {
    let step = piece.step();
    let grows = |at: Vec2| land::spot(at.x, at.y).ground == Ground::Corn;
    let cut = |i: i32, j: i32| {
        // Only the finest pieces are fine enough to show a way driven through.
        piece.level <= 1 && {
            let cells = (step as i32) / 2;
            let low = (piece.at * SQUARES + IVec2::new(i, j)) * step as i32;
            (0..cells * cells).any(|n| trodden.contains(&((low + IVec2::new(n % cells, n / cells) * 2).div_euclid(IVec2::splat(2)))))
        }
    };
    let side = SQUARES + 2;
    let place = |i: f32, j: f32| ((piece.at * SQUARES).as_vec2() + Vec2::new(i, j)) * step;
    let grown: Vec<bool> = (0..side * side).map(|n| grows(place((n % side) as f32 - 0.5, (n / side) as f32 - 0.5))).collect();
    let corn = |i: i32, j: i32| grown[((j + 1) * side + i + 1) as usize];
    let is = |i: i32, j: i32| corn(i, j) && !cut(i, j);
    let mut mesh = Mesh::default();
    if !grown.iter().any(|grown| *grown) {
        return mesh;
    }
    let corner = |i: i32, j: i32, up: f32| {
        let mut at = place(i as f32, j as f32);
        // Where the field ends the corner is moved to its very edge, or the edge would be
        // a flight of steps.
        let toward: Vec2 = [(-1, -1), (0, -1), (-1, 0), (0, 0)].into_iter().map(|(x, y)| Vec2::new(x as f32 + 0.5, y as f32 + 0.5) * if corn(i + x, j + y) { 1.0 } else { -1.0 }).sum();
        if let Some(way) = toward.try_normalize() {
            let (mut out, mut within) = (-0.8 * step, 0.8 * step);
            if grows(at + way * within) && !grows(at + way * out) {
                for _ in 0..7 {
                    let middle = (out + within) * 0.5;
                    if grows(at + way * middle) {
                        within = middle;
                    } else {
                        out = middle;
                    }
                }
                at += way * within;
            }
        }
        let own = piece.corner();
        Vec3::new(at.x - own.x, land::shape(at.x, at.y) + up, at.y - own.y)
    };
    let mut quad = |corners: [Vec3; 4], normal: Vec3| {
        let base = mesh.vertices.len() as u32;
        mesh.vertices.extend(corners.map(|at| Vertex::new(at, normal, Vec2::ZERO)));
        mesh.indices.extend([base, base + 1, base + 2, base, base + 2, base + 3]);
    };
    for j in 0..SQUARES {
        for i in 0..SQUARES {
            if !is(i, j) {
                continue;
            }
            quad([corner(i, j, CANOPY), corner(i, j + 1, CANOPY), corner(i + 1, j + 1, CANOPY), corner(i + 1, j, CANOPY)], Vec3::Y);
            for (di, dj, (ai, aj), (bi, bj)) in [(-1, 0, (0, 0), (0, 1)), (1, 0, (1, 1), (1, 0)), (0, -1, (1, 0), (0, 0)), (0, 1, (0, 1), (1, 1))] {
                if !is(i + di, j + dj) {
                    let out = Vec3::new(di as f32, 0.0, dj as f32);
                    quad([corner(i + ai, j + aj, 0.0), corner(i + bi, j + bj, 0.0), corner(i + bi, j + bj, CANOPY), corner(i + ai, j + aj, CANOPY)], out);
                }
            }
        }
    }
    mesh
}

struct Made {
    piece: Piece,
    land: Option<Mesh>,
    canopy: Mesh,
    /// How much had been trodden down in it when its canopy was made.
    trodden: usize,
    millis: f32,
}

/// A piece that is made: what is drawn of it, and the entities while it is.
struct Kept {
    land: Handle<Mesh>,
    canopy: Option<Handle<Mesh>>,
    entities: Vec<Entity>,
    triangles: usize,
    trodden: usize,
    /// The frame it was last wanted on.
    wanted: u64,
}

/// Every piece of land there is. A resource.
#[derive(Default)]
pub struct Chunks {
    kept: HashMap<Piece, Kept>,
    making: HashSet<Piece>,
    made: Mailbox<Made>,
    /// Whether everything wanted has been made at least once: play may begin.
    ready: bool,
    frame: u64,
    /// How long pieces took to make, in milliseconds: how many, all together, the longest.
    pub took: (u32, f32, f32),
}

impl Chunks {
    pub fn ready(&self) -> bool {
        self.ready
    }

    /// Pieces drawn, and their triangles.
    pub fn drawn(&self) -> (usize, usize) {
        self.kept.values().filter(|kept| !kept.entities.is_empty()).fold((0, 0), |(n, sum), kept| (n + kept.entities.len(), sum + kept.triangles))
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.kept.len()
    }

    /// The pieces to draw, largest cut into quarters wherever it is near and the quarters
    /// are made. Adds to `wants` what should be made and is not.
    fn choose(&self, piece: Piece, focus: &Focus, draw: &mut Vec<Piece>, wants: &mut Vec<(f32, Piece)>, touched: &mut Vec<Piece>) -> bool {
        let away = distance(piece, focus);
        let made = self.kept.contains_key(&piece);
        touched.push(piece);
        if piece.level > 0 && away < NEARER_THAN[piece.level as usize] {
            let from = draw.len();
            let mut whole = true;
            for quarter in piece.quarters() {
                whole &= self.choose(quarter, focus, draw, wants, touched);
            }
            if whole {
                // Made too, when there is nothing else to do: it is what will be drawn once
                // this is left behind.
                if !made {
                    wants.push((away + 5000.0, piece));
                }
                return true;
            }
            // Some of it is still being made: this stands in for all four until it is.
            draw.truncate(from);
            if made {
                draw.push(piece);
                return true;
            }
            // Not made either, so its own sort is wanted first: it is there sooner.
            wants.push((away - 5000.0, piece));
            return false;
        }
        if made {
            draw.push(piece);
            return true;
        }
        wants.push((away, piece));
        // Four quarters left from when it was near will do until it is made.
        if piece.level > 0 && piece.quarters().iter().all(|quarter| self.kept.contains_key(quarter)) {
            draw.extend(piece.quarters());
            touched.extend(piece.quarters());
            return true;
        }
        false
    }
}

/// The bus may be put down far from here: the land there is to be made before play.
pub(super) fn restart(world: &mut World) {
    world.resource_mut::<Chunks>().ready = false;
}

/// How far a piece is from the bus along the ground, or from the eye, whichever is less.
fn distance(piece: Piece, focus: &Focus) -> f32 {
    let from_eye = piece.away(Vec2::new(focus.eye.x, focus.eye.z)).hypot((focus.eye.y - focus.at.y).abs().max(0.0) * 0.8);
    piece.away(Vec2::new(focus.at.x, focus.at.z)).min(from_eye)
}

fn make(piece: Piece, land: bool, trodden: HashSet<IVec2>, sender: &std::sync::mpsc::Sender<Made>) {
    TaskPool.spawn(sender, move || {
        let started = std::time::Instant::now();
        let land = land.then(|| mesh(piece));
        let canopy = canopy(piece, &trodden);
        Made { piece, land, canopy, trodden: trodden.len(), millis: started.elapsed().as_secs_f32() * 1000.0 }
    });
}

/// Keeps the land made round the focus. Runs on the main thread, and leaves the work to others.
pub fn follow(world: &mut World) {
    let Some(focus) = world.get_resource::<Focus>().copied() else { return };
    world.resource_scope(|world, chunks: &mut Chunks| {
        chunks.frame += 1;
        take_in(world, chunks);

        let top = Piece { level: LEVELS - 1, at: IVec2::ZERO };
        let low = ((Vec2::new(focus.at.x, focus.at.z) - REACH) / top.size()).floor().as_ivec2();
        let high = ((Vec2::new(focus.at.x, focus.at.z) + REACH) / top.size()).floor().as_ivec2();
        let (mut draw, mut wants, mut touched) = (Vec::new(), Vec::new(), Vec::new());
        for y in low.y..=high.y {
            for x in low.x..=high.x {
                let piece = Piece { at: IVec2::new(x, y), ..top };
                if piece.away(Vec2::new(focus.at.x, focus.at.z)) < REACH {
                    chunks.choose(piece, &focus, &mut draw, &mut wants, &mut touched);
                }
            }
        }
        for piece in &touched {
            if let Some(kept) = chunks.kept.get_mut(piece) {
                kept.wanted = chunks.frame;
            }
        }
        if wants.is_empty() {
            chunks.ready = true;
        }

        // The nearest first, and no more at once than leaves the threads free for a frame.
        wants.sort_by(|a, b| a.0.total_cmp(&b.0));
        let crops = world.resource::<Crops>();
        for (_, piece) in wants {
            if chunks.making.len() >= MAKING {
                break;
            }
            if chunks.making.insert(piece) {
                make(piece, true, crops.trodden_in(piece.corner(), piece.size()), &chunks.made.sender);
            }
        }
        // Corn that has been driven through since its top was drawn.
        for piece in &draw {
            let kept = &chunks.kept[piece];
            if piece.level <= 1 && kept.canopy.is_some() && chunks.making.len() < MAKING && !chunks.making.contains(piece) {
                let now = crops.trodden_count(piece.corner(), piece.size());
                if now != kept.trodden {
                    chunks.making.insert(*piece);
                    make(*piece, false, crops.trodden_in(piece.corner(), piece.size()), &chunks.made.sender);
                }
            }
        }
        show(world, chunks, &draw);
    });
}

fn take_in(world: &mut World, chunks: &mut Chunks) {
    // Before play there is nobody to notice a slow frame.
    let most = if chunks.ready { TAKEN_A_FRAME } else { usize::MAX };
    for _ in 0..most {
        let Ok(made) = chunks.made.try_recv() else { break };
        chunks.making.remove(&made.piece);
        if made.land.is_some() {
            chunks.took = (chunks.took.0 + 1, chunks.took.1 + made.millis, chunks.took.2.max(made.millis));
        }
        let meshes = world.resource_mut::<Assets<Mesh>>();
        let tops = made.canopy.indices.len() / 3;
        let canopy = (tops > 0).then_some(made.canopy);
        match made.land {
            Some(land) => {
                let triangles = land.indices.len() / 3 + tops;
                let kept = Kept { triangles, land: meshes.add(land), canopy: canopy.map(|canopy| meshes.add(canopy)), entities: Vec::new(), trodden: made.trodden, wanted: chunks.frame };
                chunks.kept.insert(made.piece, kept);
            }
            None => {
                if let Some(kept) = chunks.kept.get_mut(&made.piece) {
                    kept.trodden = made.trodden;
                    if let Some(handle) = kept.canopy {
                        meshes.set(handle, canopy.unwrap_or_default());
                    }
                }
            }
        }
    }
}

/// Draws these pieces and no others, and lets go of those not wanted for a while.
fn show(world: &mut World, chunks: &mut Chunks, draw: &[Piece]) {
    let Some(ground) = world.get_resource::<Paints>().map(|paints| paints.ground) else { return };
    let drawn: HashSet<Piece> = draw.iter().copied().collect();
    let mut gone = Vec::new();
    for (piece, kept) in &mut chunks.kept {
        if !drawn.contains(piece) {
            for entity in kept.entities.drain(..) {
                world.despawn(entity);
            }
            if kept.wanted + 240 < chunks.frame {
                gone.push(*piece);
            }
            continue;
        }
        if kept.entities.is_empty() {
            let corner = piece.corner();
            let at = placed(Transform::from_xyz(corner.x, 0.0, corner.y));
            // The land's own shadows are ones nobody would miss, and it is most of the triangles.
            kept.entities.push(world.spawn((at, Mesh3d(kept.land), ground, Surface::new("field::ground"), NotShadowCaster)));
            if let Some(canopy) = kept.canopy {
                kept.entities.push(world.spawn((at, Mesh3d(canopy), ground, Surface::new("field::canopy"), NotShadowCaster)));
            }
        }
    }
    let meshes = world.resource_mut::<Assets<Mesh>>();
    for piece in gone {
        if let Some(kept) = chunks.kept.remove(&piece) {
            meshes.remove(kept.land);
            kept.canopy.map(|canopy| meshes.remove(canopy));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How high a mesh is over a place, and which way that triangle faces.
    fn over(mesh: &Mesh, x: f32, z: f32) -> Option<(f32, Vec3)> {
        mesh.indices.as_chunks::<3>().0.iter().find_map(|triangle| {
            let [a, b, c] = triangle.map(|n| Vec3::from(mesh.vertices[n as usize].position));
            let normal = (b - a).cross(c - a);
            if normal.y <= 1e-3 {
                return None;
            }
            let side = |p: Vec3, q: Vec3| (q.z - p.z) * (x - p.x) - (q.x - p.x) * (z - p.z);
            let inside = side(a, b) >= -1e-3 && side(b, c) >= -1e-3 && side(c, a) >= -1e-3;
            inside.then(|| (a.y - (normal.x * (x - a.x) + normal.z * (z - a.z)) / normal.y, normal.normalize()))
        })
    }

    #[test]
    fn the_finest_pieces_are_the_ground_that_is_stood_on() {
        for at in [IVec2::ZERO, IVec2::new(-3, 2), IVec2::new(91, -40)] {
            let piece = Piece { level: 0, at };
            let (mesh, corner) = (mesh(piece), piece.corner());
            for n in 0..400 {
                let (x, z) = (land::chance(n, 1, 77) * piece.size(), land::chance(n, 2, 77) * piece.size());
                let (high, up) = over(&mesh, x, z).expect("no hole in a piece");
                let (want, faces) = land::ground(corner.x + x, corner.y + z);
                assert!((high - want).abs() < 0.004, "{high} drawn and {want} stood on, at {x} {z} in {at}");
                assert!(up.dot(faces) > 0.999);
            }
        }
    }

    #[test]
    fn pieces_that_meet_agree_along_the_edge() {
        let a = Piece { level: 0, at: IVec2::new(4, -7) };
        let b = Piece { level: 0, at: IVec2::new(5, -7) };
        let (one, two) = (mesh(a), mesh(b));
        let side = (SQUARES + 1) as usize;
        for j in 0..side {
            let (p, q) = (one.vertices[j * side + side - 1], two.vertices[j * side]);
            assert_eq!(p.position[1], q.position[1]);
            assert_eq!(p.normal, q.normal);
        }
    }

    #[test]
    fn a_skirt_covers_the_crack_beside_a_coarser_piece() {
        for level in 1..LEVELS {
            let coarse = Piece { level, at: IVec2::new(1, -2) };
            let fine = Piece { level: level - 1, at: IVec2::new(1, -4) };
            let (step, corner) = (coarse.step(), coarse.corner());
            let deep = 0.5 + fine.step() * 0.35;
            let shape = |level: u32, x: f32, z: f32| if level == 0 { land::shape(x, z) } else { far_shape(x, z) };
            for n in 0..SQUARES {
                let ends = [n, n + 1].map(|n| shape(level, corner.x, corner.y + n as f32 * step));
                let gap = shape(level - 1, corner.x, corner.y + (n as f32 + 0.5) * step) - (ends[0] + ends[1]) * 0.5;
                // A gap where the finer one is higher is hidden by its skirt; where the
                // coarser one is, by the coarser one's, which hangs lower still.
                assert!(gap.abs() < deep + 0.2, "a crack of {gap} at level {level}");
            }
        }
    }

    #[test]
    fn every_triangle_faces_up_or_out() {
        let piece = Piece { level: 2, at: IVec2::new(-1, 1) };
        let mesh = mesh(piece);
        let middle = Vec3::new(piece.size() * 0.5, 0.0, piece.size() * 0.5);
        for triangle in mesh.indices.as_chunks::<3>().0 {
            let [a, b, c] = triangle.map(|n| Vec3::from(mesh.vertices[n as usize].position));
            let faces = (b - a).cross(c - a);
            let out = ((a + b + c) / 3.0 - middle) * Vec3::new(1.0, 0.0, 1.0);
            assert!(faces.y > 0.5 || faces.dot(out) > 0.0, "{a} {b} {c}");
        }
    }

    #[test]
    fn driving_flat_out_never_shows_a_hole() {
        let mut world = World::new();
        world.insert_resource(Assets::<Mesh>::default());
        world.insert_resource(Paints { ground: Material::default() });
        world.insert_resource(Crops::default());
        world.insert_resource(Chunks::default());
        let from = Vec3::new(10.0, 0.0, 200.0);
        let mut most = 0;
        for frame in 0..2400 {
            let started = world.resource::<Chunks>().ready;
            if !started {
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            let at = from + Vec3::new(0.6, 0.0, 0.8) * if started { frame as f32 * 42.0 / 60.0 } else { 0.0 };
            world.insert_resource(Focus { at, eye: at + Vec3::Y * 5.0 });
            follow(&mut world);
            if !started {
                continue;
            }
            // A quarter of the time there really is between frames. Unoptimized, as the whole
            // suite is run, making land takes many times as long, and it is given that.
            std::thread::sleep(std::time::Duration::from_millis(4));
            let coarse = |world: &World| {
                let chunks = world.resource::<Chunks>();
                chunks.kept.iter().any(|(piece, kept)| piece.level > 0 && !kept.entities.is_empty() && piece.away(Vec2::new(at.x, at.z)) == 0.0)
            };
            let places: Vec<Vec2> = (0..40).map(|n| Vec2::new(at.x, at.z) + Vec2::new(land::chance(n, frame, 5) - 0.5, land::chance(n, frame, 6) - 0.5) * 3000.0).collect();
            let bare = |world: &World| {
                let chunks = world.resource::<Chunks>();
                places.iter().any(|place| !chunks.kept.iter().any(|(piece, kept)| !kept.entities.is_empty() && piece.away(*place) == 0.0))
            };
            let mut waited = 0;
            while cfg!(debug_assertions) && (coarse(&world) || bare(&world)) && waited < 2000 {
                std::thread::sleep(std::time::Duration::from_millis(2));
                follow(&mut world);
                waited += 2;
            }
            let chunks = world.resource::<Chunks>();
            let drawn: Vec<Piece> = chunks.kept.iter().filter(|(_, kept)| !kept.entities.is_empty()).map(|(piece, _)| *piece).collect();
            for &place in &places {
                let over = drawn.iter().filter(|piece| piece.away(place) == 0.0).count();
                assert_eq!(over, 1, "{over} pieces over {place} on frame {frame}");
            }
            let under = drawn.iter().find(|piece| piece.away(Vec2::new(at.x, at.z)) == 0.0).unwrap();
            assert_eq!(under.level, 0, "coarse land under the bus on frame {frame}");
            for entity in chunks.kept.values().flat_map(|kept| &kept.entities) {
                assert_eq!(world.get::<GlobalTransform>(*entity).unwrap().0, world.get::<Transform>(*entity).unwrap().matrix());
            }
            most = most.max(chunks.len());
        }
        assert!(most < 260, "{most} pieces kept");
    }

    /// Drives the choosing by hand, as `follow` does, with everything made at once or not.
    #[test]
    fn there_is_land_everywhere_near_from_the_first_piece_made() {
        let mut chunks = Chunks::default();
        let focus = Focus { at: Vec3::new(130.0, 0.0, -900.0), eye: Vec3::new(130.0, 6.0, -880.0) };
        let top = Piece { level: LEVELS - 1, at: IVec2::new(0, -1) };
        let mut rounds = 0;
        loop {
            let (mut draw, mut wants, mut touched) = (Vec::new(), Vec::new(), Vec::new());
            let whole = chunks.choose(top, &focus, &mut draw, &mut wants, &mut touched);
            if whole {
                // Drawn over once and once only, whatever is still being made.
                let area: f32 = draw.iter().map(|piece| piece.size() * piece.size()).sum();
                assert!((area / (top.size() * top.size()) - 1.0).abs() < 1e-3, "{area}");
            }
            if wants.is_empty() {
                assert!(whole);
                let under = draw.iter().find(|piece| piece.away(Vec2::new(focus.at.x, focus.at.z)) == 0.0).unwrap();
                assert_eq!(under.level, 0, "the bus is on the finest land");
                assert!(draw.iter().all(|piece| piece.level == 0 || piece.away(Vec2::new(focus.at.x, focus.at.z)) > 119.0));
                break;
            }
            wants.sort_by(|a, b| a.0.total_cmp(&b.0));
            for (_, piece) in wants.into_iter().take(3) {
                chunks.kept.insert(piece, Kept { land: Assets::<Mesh>::default().add(Mesh::default()), canopy: None, entities: Vec::new(), triangles: 0, trodden: 0, wanted: 0 });
            }
            rounds += 1;
            assert!(rounds < 200, "never done");
        }
    }
}
