//! The land's surface, and the top of the corn on it, in square pieces round the bus: fine ones
//! near, in the very triangles `land::ground` stands things on, and coarser the further off.
//! Which pieces there should be, and how ground is cut into one, is the engine's
//! (`mira::land::pieces`); what the county is, and what grows on it, is here. They are made on
//! the engine's background threads.

use std::collections::HashSet;

use mira::{
    glam::{IVec2, Vec2, Vec3},
    land::pieces::{self, Cut, Eye, Paint, Piece, Pieces},
    prelude::*,
    render::Vertex,
    tasks::{Mailbox, TaskPool},
};

use super::{crops::Crops, placed, Focus, Paints};
use crate::land::{self, Ground, STEP};

/// Squares along each side of a piece, however large it is.
pub const SQUARES: i32 = 64;

/// Pieces from 128 m a side with 2 m squares to 2048 m with 32 m squares, out to where the haze
/// has long had the land. The finest have ditches that the next have not, so their edges hang
/// lower than most land needs.
fn cut() -> Cut {
    Cut { step: STEP, squares: SQUARES, skirt: (0.5, 0.35), ..Cut::default() }
}

/// How high the tops of the corn stand, as a surface.
pub const CANOPY: f32 = 2.25;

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

/// A piece's surface, its corner at the origin.
pub fn mesh(piece: Piece, cut: &Cut) -> Mesh {
    let high = |at: Vec2| if piece.level == 0 { land::shape(at.x, at.y) } else { far_shape(at.x, at.y) };
    pieces::mesh(piece, cut, &high, &|_, up| Paint { up, color: [1.0; 3], uv: [0.0; 2] })
}

/// The top of the corn over a piece, where it has any, with the squares left out that have
/// been driven through; its corner at the origin. Its sides stand wherever it stops.
fn canopy(piece: Piece, rules: &Cut, trodden: &HashSet<IVec2>) -> Mesh {
    let step = piece.step(rules);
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
        let own = piece.corner(rules);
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
}

/// Every piece of land there is. A resource.
pub struct Chunks {
    pieces: Pieces<Kept>,
    /// Those whose corn is being cut again.
    mowing: HashSet<Piece>,
    made: Mailbox<Made>,
    /// How long pieces took to make, in milliseconds: how many, all together, the longest.
    pub took: (u32, f32, f32),
}

impl Default for Chunks {
    fn default() -> Self {
        Self { pieces: Pieces::new(cut()), mowing: HashSet::new(), made: Mailbox::default(), took: (0, 0.0, 0.0) }
    }
}

impl Chunks {
    /// Whether everything wanted has been made at least once: play may begin.
    pub fn ready(&self) -> bool {
        self.pieces.ready()
    }

    /// Pieces drawn, and their triangles.
    pub fn drawn(&self) -> (usize, usize) {
        self.pieces.iter().filter(|(_, kept)| !kept.entities.is_empty()).fold((0, 0), |(n, sum), (_, kept)| (n + kept.entities.len(), sum + kept.triangles))
    }
}

/// The bus may be put down far from here: the land there is to be made before play.
pub(super) fn restart(world: &mut World) {
    world.resource_mut::<Chunks>().pieces.begin_again();
}

fn make(piece: Piece, land: bool, trodden: HashSet<IVec2>, sender: &std::sync::mpsc::Sender<Made>) {
    TaskPool.spawn(sender, move || {
        let (started, cut) = (std::time::Instant::now(), cut());
        let land = land.then(|| mesh(piece, &cut));
        let canopy = canopy(piece, &cut, &trodden);
        Made { piece, land, canopy, trodden: trodden.len(), millis: started.elapsed().as_secs_f32() * 1000.0 }
    });
}

/// Keeps the land made round the focus. Runs on the main thread, and leaves the work to others.
pub fn follow(world: &mut World) {
    let Some(focus) = world.get_resource::<Focus>().copied() else { return };
    world.resource_scope(|world, chunks: &mut Chunks| {
        take_in(world, chunks);
        // Fine under the bus, and as fine before the eye, which may be a helicopter's.
        let flat = |at: Vec3| Vec2::new(at.x, at.z);
        let round = chunks.pieces.round(&[Eye { at: flat(focus.at), up: 0.0 }, Eye { at: flat(focus.eye), up: (focus.eye.y - focus.at.y).abs() }]);
        let cut = chunks.pieces.cut();
        let crops = world.resource::<Crops>();
        for piece in round.make {
            make(piece, true, crops.trodden_in(piece.corner(cut), piece.size(cut)), &chunks.made.sender);
        }
        // Corn that has been driven through since its top was drawn.
        for piece in &round.draw {
            let kept = chunks.pieces.get(*piece).expect("what is to be drawn is made");
            if piece.level <= 1 && kept.canopy.is_some() && chunks.pieces.making() + chunks.mowing.len() < cut.making && !chunks.mowing.contains(piece) {
                let now = crops.trodden_count(piece.corner(cut), piece.size(cut));
                if now != kept.trodden {
                    chunks.mowing.insert(*piece);
                    make(*piece, false, crops.trodden_in(piece.corner(cut), piece.size(cut)), &chunks.made.sender);
                }
            }
        }
        show(world, chunks, &round.draw);
        let meshes = world.resource_mut::<Assets<Mesh>>();
        for (_, kept) in round.gone {
            meshes.remove(kept.land);
            kept.canopy.map(|canopy| meshes.remove(canopy));
        }
    });
}

fn take_in(world: &mut World, chunks: &mut Chunks) {
    // Before play there is nobody to notice a slow frame.
    let most = if chunks.ready() { chunks.pieces.cut().taken_a_frame } else { usize::MAX };
    for _ in 0..most {
        let Ok(made) = chunks.made.try_recv() else { break };
        if made.land.is_some() {
            chunks.took = (chunks.took.0 + 1, chunks.took.1 + made.millis, chunks.took.2.max(made.millis));
        }
        let meshes = world.resource_mut::<Assets<Mesh>>();
        let tops = made.canopy.indices.len() / 3;
        let canopy = (tops > 0).then_some(made.canopy);
        match made.land {
            Some(land) => {
                let triangles = land.indices.len() / 3 + tops;
                let kept = Kept { triangles, land: meshes.add(land), canopy: canopy.map(|canopy| meshes.add(canopy)), entities: Vec::new(), trodden: made.trodden };
                chunks.pieces.came(made.piece, kept);
            }
            None => {
                chunks.mowing.remove(&made.piece);
                if let Some(kept) = chunks.pieces.get_mut(made.piece) {
                    kept.trodden = made.trodden;
                    if let Some(handle) = kept.canopy {
                        meshes.set(handle, canopy.unwrap_or_default());
                    }
                }
            }
        }
    }
}

/// Draws these pieces and no others.
fn show(world: &mut World, chunks: &mut Chunks, draw: &[Piece]) {
    let Some(ground) = world.get_resource::<Paints>().map(|paints| paints.ground) else { return };
    let drawn: HashSet<Piece> = draw.iter().copied().collect();
    let cut = chunks.pieces.cut().clone();
    for (piece, kept) in chunks.pieces.iter_mut() {
        if !drawn.contains(&piece) {
            for entity in kept.entities.drain(..) {
                world.despawn(entity);
            }
            continue;
        }
        if kept.entities.is_empty() {
            let corner = piece.corner(&cut);
            let at = placed(Transform::from_xyz(corner.x, 0.0, corner.y));
            // The land's own shadows are ones nobody would miss, and it is most of the triangles.
            kept.entities.push(world.spawn((at, Mesh3d(kept.land), ground, Surface::new("field::ground"), NotShadowCaster)));
            if let Some(canopy) = kept.canopy {
                kept.entities.push(world.spawn((at, Mesh3d(canopy), ground, Surface::new("field::canopy"), NotShadowCaster)));
            }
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
            let (mesh, corner) = (mesh(piece, &cut()), piece.corner(&cut()));
            for n in 0..400 {
                let (x, z) = (land::chance(n, 1, 77) * piece.size(&cut()), land::chance(n, 2, 77) * piece.size(&cut()));
                let (high, up) = over(&mesh, x, z).expect("no hole in a piece");
                let (want, faces) = land::ground(corner.x + x, corner.y + z);
                assert!((high - want).abs() < 0.004, "{high} drawn and {want} stood on, at {x} {z} in {at}");
                assert!(up.dot(faces) > 0.999);
            }
        }
    }

    #[test]
    fn a_skirt_covers_the_crack_beside_a_coarser_piece() {
        let cut = cut();
        for level in 1..cut.levels() {
            let coarse = Piece { level, at: IVec2::new(1, -2) };
            let fine = Piece { level: level - 1, at: IVec2::new(1, -4) };
            let (step, corner) = (coarse.step(&cut), coarse.corner(&cut));
            let deep = cut.skirt.0 + fine.step(&cut) * cut.skirt.1;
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
    fn driving_flat_out_never_shows_a_hole() {
        let mut world = World::new();
        world.insert_resource(Assets::<Mesh>::default());
        world.insert_resource(Paints { ground: Material::default() });
        world.insert_resource(Crops::default());
        world.insert_resource(Chunks::default());
        let from = Vec3::new(10.0, 0.0, 200.0);
        let mut most = 0;
        for frame in 0..2400 {
            let started = world.resource::<Chunks>().ready();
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
                chunks.pieces.iter().any(|(piece, kept)| piece.level > 0 && !kept.entities.is_empty() && piece.away(&cut(), Vec2::new(at.x, at.z)) == 0.0)
            };
            let places: Vec<Vec2> = (0..40).map(|n| Vec2::new(at.x, at.z) + Vec2::new(land::chance(n, frame, 5) - 0.5, land::chance(n, frame, 6) - 0.5) * 3000.0).collect();
            let bare = |world: &World| {
                let chunks = world.resource::<Chunks>();
                places.iter().any(|place| !chunks.pieces.iter().any(|(piece, kept)| !kept.entities.is_empty() && piece.away(&cut(), *place) == 0.0))
            };
            let mut waited = 0;
            while cfg!(debug_assertions) && (coarse(&world) || bare(&world)) && waited < 2000 {
                std::thread::sleep(std::time::Duration::from_millis(2));
                follow(&mut world);
                waited += 2;
            }
            let chunks = world.resource::<Chunks>();
            let drawn: Vec<Piece> = chunks.pieces.iter().filter(|(_, kept)| !kept.entities.is_empty()).map(|(piece, _)| piece).collect();
            for &place in &places {
                let over = drawn.iter().filter(|piece| piece.away(&cut(), place) == 0.0).count();
                assert_eq!(over, 1, "{over} pieces over {place} on frame {frame}");
            }
            let under = drawn.iter().find(|piece| piece.away(&cut(), Vec2::new(at.x, at.z)) == 0.0).unwrap();
            assert_eq!(under.level, 0, "coarse land under the bus on frame {frame}");
            for entity in chunks.pieces.iter().flat_map(|(_, kept)| &kept.entities) {
                assert_eq!(world.get::<GlobalTransform>(*entity).unwrap().0, world.get::<Transform>(*entity).unwrap().matrix());
            }
            most = most.max(chunks.pieces.len());
        }
        assert!(most < 260, "{most} pieces kept");
    }
}
