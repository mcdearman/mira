//! What grows: wheat and corn standing round the camera, and dry grass on the verges.
//!
//! No plant is a thing of its own. A field is laid in patches eight metres square, each one
//! instance of a mesh of a few dozen upright cards that a picture of stalks is cut from, and
//! a patch further off is a mesh of fewer cards, so it thins out before it ends. Beyond, the
//! ground's shader has the crop's colour, and `chunks.rs` a surface at the height of the corn.
//!
//! What has been driven over is kept in squares a metre wide. A patch with any in it is laid
//! again from blocks of two metres, and those from squares of one, which lie flat.

use std::collections::{HashMap, HashSet};

use mira::{
    glam::{IVec2, Mat4, Quat, Vec2, Vec3},
    prelude::*,
    render::Vertex,
};

use super::{noise, placed, Focus};
use crate::land::{self, chance, Ground};

/// A patch's side, in metres, and a block's.
const PATCH: i32 = 8;
const BLOCK: i32 = 2;
const BLOCKS: usize = ((PATCH / BLOCK) * (PATCH / BLOCK)) as usize;
/// Patches are looked for out to here.
const REACH: f32 = 112.0;
/// Patches laid in a frame, at most.
const LAID_A_FRAME: usize = 40;
/// Squares of land that what was trodden is kept by, and forgotten by: a finest piece of land.
const REGION: i32 = super::chunks::SQUARES * land::STEP as i32;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Plant {
    Wheat,
    Corn,
    Grass,
}

impl Plant {
    fn of(ground: Ground) -> Option<Self> {
        match ground {
            Ground::Wheat => Some(Plant::Wheat),
            Ground::Corn => Some(Plant::Corn),
            Ground::Grass => Some(Plant::Grass),
            _ => None,
        }
    }

    /// How far off it is still drawn as plants.
    fn reach(self) -> f32 {
        match self {
            Plant::Wheat => 72.0,
            Plant::Corn => 108.0,
            Plant::Grass => 46.0,
        }
    }
}

/// The meshes of one plant: the whole patch at three densities, a block at two, one square,
/// and one square laid flat.
struct Kit {
    patch: [Handle<Mesh>; 3],
    block: [Handle<Mesh>; 2],
    square: Handle<Mesh>,
    flat: Handle<Mesh>,
    material: Material,
}

struct Patch {
    /// What grows in each block, if anything, and which way its rows run.
    blocks: [Option<(Plant, f32)>; BLOCKS],
    /// The same all over: it can be one mesh.
    even: bool,
    /// The furthest any of it is drawn.
    reach: f32,
    /// What is drawn of it: the whole, or each block by itself.
    whole: Option<Entity>,
    parts: Option<Box<[Vec<Entity>; BLOCKS]>>,
}

/// Everything that grows near, and what has been driven over. A resource.
#[derive(Default)]
pub struct Crops {
    kits: HashMap<Plant, Kit>,
    patches: HashMap<IVec2, Patch>,
    /// Metre squares driven over, by the region they are in.
    trodden: HashMap<IVec2, HashSet<IVec2>>,
    /// The same in squares of two metres, for the surface the corn is far off.
    coarse: HashMap<IVec2, HashSet<IVec2>>,
    /// Blocks to be laid again.
    disturbed: HashSet<IVec2>,
    centre: Option<IVec2>,
}

impl Crops {
    /// Something `half_width` metres either side of `at` passes over: what stands there lies
    /// down, and stays down.
    pub fn trample(&mut self, at: Vec2, half_width: f32) {
        let reach = half_width.clamp(0.2, 6.0);
        let (low, high) = ((at - reach).floor().as_ivec2(), (at + reach).floor().as_ivec2());
        for y in low.y..=high.y {
            for x in low.x..=high.x {
                let square = IVec2::new(x, y);
                let middle = square.as_vec2() + 0.5;
                if middle.distance(at) > reach + 0.2 {
                    continue;
                }
                let region = square.div_euclid(IVec2::splat(REGION));
                if self.trodden.get(&region).is_some_and(|squares| squares.contains(&square)) {
                    continue;
                }
                if Plant::of(land::spot(middle.x, middle.y).ground).is_none() {
                    continue;
                }
                self.trodden.entry(region).or_default().insert(square);
                self.coarse.entry(region).or_default().insert(square.div_euclid(IVec2::splat(2)));
                self.disturbed.insert(square.div_euclid(IVec2::splat(BLOCK)));
            }
        }
    }

    /// Whether what grew at a place has been driven over.
    #[cfg(test)]
    pub fn is_trodden(&self, at: Vec2) -> bool {
        self.square_trodden(at.floor().as_ivec2())
    }

    fn square_trodden(&self, square: IVec2) -> bool {
        self.trodden.get(&square.div_euclid(IVec2::splat(REGION))).is_some_and(|squares| squares.contains(&square))
    }

    fn regions(corner: Vec2, size: f32) -> impl Iterator<Item = IVec2> {
        let low = (corner / REGION as f32).round().as_ivec2();
        let side = (size / REGION as f32).round().max(1.0) as i32;
        // Coarser land than this does not show what was driven through.
        let side = if side > 2 { 0 } else { side };
        (0..side * side).map(move |n| low + IVec2::new(n % side, n / side))
    }

    /// The two-metre squares driven over in a square of land, for drawing it without them.
    pub(super) fn trodden_in(&self, corner: Vec2, size: f32) -> HashSet<IVec2> {
        Self::regions(corner, size).filter_map(|region| self.coarse.get(&region)).flatten().copied().collect()
    }

    pub(super) fn trodden_count(&self, corner: Vec2, size: f32) -> usize {
        Self::regions(corner, size).filter_map(|region| self.coarse.get(&region)).map(HashSet::len).sum()
    }

    /// Patches and pieces of patches there are now.
    pub fn standing(&self) -> usize {
        self.patches.values().map(|patch| patch.whole.is_some() as usize + patch.parts.as_ref().map_or(0, |parts| parts.iter().map(Vec::len).sum())).sum()
    }
}

/// A card from `a` to `b` along the ground, `tall`, its top leaning by `lean`: both its sides,
/// lit as the top of a crop is rather than as a wall.
fn card(mesh: &mut Mesh, a: Vec3, b: Vec3, tall: f32, lean: Vec3, u: (f32, f32), foot: f32) {
    let up = Vec3::Y * tall + lean;
    let facing = (b - a).cross(Vec3::Y).normalize_or_zero();
    for side in [1.0f32, -1.0] {
        let base = mesh.vertices.len() as u32;
        let normal = (Vec3::Y + facing * side * 0.22).normalize();
        for (at, uv, light) in [(a, Vec2::new(u.0, 1.0), foot), (b, Vec2::new(u.1, 1.0), foot), (b + up, Vec2::new(u.1, 0.0), 1.0), (a + up, Vec2::new(u.0, 0.0), 1.0)] {
            mesh.vertices.push(Vertex::new(at, normal, uv).with_color(Color::rgb(light, light, light)));
        }
        let corners = if side > 0.0 { [0, 1, 2, 0, 2, 3] } else { [0, 2, 1, 0, 3, 2] };
        mesh.indices.extend(corners.map(|n| base + n));
    }
}

/// Rows of cards over a square of ground `size` across, its middle at the origin and the rows
/// along X. `every` is how far apart, `part` how many of the cards to keep.
struct Sowing {
    size: f32,
    every: f32,
    tall: f32,
    /// How wide the picture is on the ground.
    picture: f32,
    /// How far a card's top leans, as a part of its height.
    lean: f32,
    /// Cards across the rows, so many metres apart.
    crossed: f32,
    foot: f32,
    seed: i32,
}

impl Sowing {
    fn mesh(&self) -> Mesh {
        let mut mesh = Mesh::default();
        let half = self.size * 0.5;
        let mut lay = |count: i32, turned: bool, salt: i32| {
            let pieces = (self.size / 2.0).round().max(1.0) as i32;
            for row in 0..count {
                let across = -half + (row as f32 + 0.5) * self.size / count as f32;
                let start = chance(row, self.seed, 81 + salt as u32);
                for piece in 0..pieces {
                    let pick = |k: u32| chance(row * 31 + piece, self.seed + salt, k) - 0.5;
                    let bend = |n: i32| (chance(row * 17 + n, self.seed + salt, 85) - 0.5) * self.every * 0.3;
                    let long = self.size / pieces as f32;
                    let (from, to) = (-half + piece as f32 * long, -half + (piece + 1) as f32 * long);
                    let place = |along: f32, aside: f32| if turned { Vec3::new(across + aside, 0.0, along) } else { Vec3::new(along, 0.0, across + aside) };
                    let tall = self.tall * (1.0 + pick(83) * 0.16);
                    let way = if (row + piece) % 2 == 0 { 1.0 } else { -1.0 };
                    let lean = place(0.0, 0.0) * 0.0 + (place(0.0, 1.0) - place(0.0, 0.0)) * tall * self.lean * (way + pick(84));
                    let u = (start + from / self.picture, start + to / self.picture);
                    card(&mut mesh, place(from, bend(piece)), place(to, bend(piece + 1)), tall, lean, u, self.foot);
                }
            }
        };
        lay((self.size / self.every).round().max(1.0) as i32, false, 0);
        if self.crossed > 0.0 {
            lay((self.size / self.crossed).round().max(1.0) as i32, true, 7);
        }
        mesh
    }
}

/// Tufts here and there over a square: three cards crossed at each.
fn tufts(size: f32, count: i32, seed: i32) -> Mesh {
    let mut mesh = Mesh::default();
    for n in 0..count {
        let pick = |k| chance(n, seed, k);
        let at = Vec3::new(pick(91) - 0.5, 0.0, pick(92) - 0.5) * size;
        let (wide, tall) = (0.13 + 0.17 * pick(93), 0.2 + 0.34 * pick(94) * pick(97));
        for side in 0..3 {
            let turn = pick(95) * 3.0 + side as f32 * 1.05;
            let way = Vec3::new(turn.cos(), 0.0, turn.sin()) * wide;
            let u = pick(96) + side as f32 * 0.37;
            card(&mut mesh, at - way, at + way, tall, way.cross(Vec3::Y) * 0.25, (u, u + wide * 2.6), 0.8);
        }
    }
    mesh
}

/// A metre square of stalks lying down: a few cards nearly level, one on another.
fn laid(picture: f32, long: f32, seed: i32) -> Mesh {
    let mut mesh = Mesh::default();
    for n in 0..3 {
        let pick = |k| chance(n, seed, k) - 0.5;
        let turn = Quat::from_rotation_y(pick(98) * 1.1);
        let foot = Vec3::new(-long * 0.5 + pick(99) * 0.3, 0.03 + 0.035 * n as f32, 0.0);
        let along = Vec3::new(long, 0.05 + 0.07 * (pick(100) + 0.5), 0.0);
        let half = Vec3::Z * 0.62;
        let base = mesh.vertices.len() as u32;
        let u = pick(101) + 0.5;
        for (at, uv) in [(foot - half, Vec2::new(u, 1.0)), (foot + half, Vec2::new(u + 1.24 / picture, 1.0)), (foot + half + along, Vec2::new(u + 1.24 / picture, 0.0)), (foot - half + along, Vec2::new(u, 0.0))] {
            mesh.vertices.push(Vertex::new(turn * at, Vec3::Y, uv).with_color(Color::rgb(0.92, 0.92, 0.92)));
        }
        mesh.indices.extend([0, 1, 2, 0, 2, 3].map(|n| base + n));
    }
    mesh
}

pub(super) fn setup(world: &mut World) {
    let pictures = std::thread::scope(|scope| {
        let made = [scope.spawn(noise::wheat), scope.spawn(noise::corn), scope.spawn(noise::grass)];
        made.map(|thread| thread.join().expect("a picture of plants"))
    });
    let images = world.resource_mut::<Assets<Image>>();
    let pictures = pictures.map(|picture| images.add(picture));
    let material = |n: usize, cutoff: f32| Material { base_color_texture: Some(pictures[n]), alpha_cutoff: Some(cutoff), roughness: 0.85, translucency: 0.35, ..Default::default() };
    let meshes = world.resource_mut::<Assets<Mesh>>();
    let mut kits = HashMap::new();
    let wheat = Sowing { size: PATCH as f32, every: 0.42, tall: 0.98, picture: 2.0, lean: 0.26, crossed: 1.0, foot: 0.3, seed: 1 };
    kits.insert(Plant::Wheat, Kit {
        patch: [wheat.mesh(), Sowing { every: 0.62, crossed: 1.6, seed: 2, ..wheat }.mesh(), Sowing { every: 1.0, crossed: 0.0, lean: 0.4, seed: 3, ..wheat }.mesh()].map(|mesh| meshes.add(mesh)),
        block: [Sowing { size: 2.0, seed: 4, ..wheat }.mesh(), Sowing { size: 2.0, every: 1.0, crossed: 0.0, seed: 5, ..wheat }.mesh()].map(|mesh| meshes.add(mesh)),
        square: meshes.add(Sowing { size: 1.0, crossed: 1.0, seed: 6, ..wheat }.mesh()),
        flat: meshes.add(laid(2.0, 1.15, 7)),
        material: material(0, 0.38),
    });
    let corn = Sowing { size: PATCH as f32, every: 0.8, tall: 2.45, picture: 2.5, lean: 0.1, crossed: 1.0, foot: 0.32, seed: 11 };
    kits.insert(Plant::Corn, Kit {
        patch: [corn.mesh(), Sowing { every: 1.0, crossed: 2.0, seed: 12, ..corn }.mesh(), Sowing { every: 1.6, crossed: 4.0, seed: 13, ..corn }.mesh()].map(|mesh| meshes.add(mesh)),
        block: [Sowing { size: 2.0, seed: 14, ..corn }.mesh(), Sowing { size: 2.0, every: 2.0, crossed: 2.0, seed: 15, ..corn }.mesh()].map(|mesh| meshes.add(mesh)),
        square: meshes.add(Sowing { size: 1.0, crossed: 1.0, seed: 16, ..corn }.mesh()),
        flat: meshes.add(laid(2.5, 1.5, 17)),
        material: material(1, 0.4),
    });
    kits.insert(Plant::Grass, Kit {
        patch: [tufts(8.0, 190, 21), tufts(8.0, 90, 22), tufts(8.0, 34, 23)].map(|mesh| meshes.add(mesh)),
        block: [tufts(2.0, 13, 24), tufts(2.0, 6, 25)].map(|mesh| meshes.add(mesh)),
        square: meshes.add(tufts(1.0, 3, 26)),
        flat: meshes.add(Mesh::default()),
        material: material(2, 0.36),
    });
    world.resource_mut::<Crops>().kits = kits;
}

/// How a thing of the ground lies at a place: on it, and tilted with it.
fn lying(at: Vec2, turn: f32) -> (Transform, GlobalTransform) {
    let high = land::height(at.x, at.y);
    // Tilted with the lie of the land, not with the side of a ditch: plants stand up.
    let reach = 5.0;
    let slope = |way: Vec2| land::shape(at.x - way.x, at.y - way.y) - land::shape(at.x + way.x, at.y + way.y);
    let up = Vec3::new(slope(Vec2::X * reach), 2.0 * reach, slope(Vec2::Y * reach)).normalize();
    placed(Transform::from_xyz(at.x, high, at.y).with_rotation(Quat::from_rotation_arc(Vec3::Y, up) * Quat::from_rotation_y(turn)))
}

impl Patch {
    fn look(cell: IVec2) -> Self {
        let corner = (cell * PATCH).as_vec2();
        let side = (PATCH / BLOCK) as usize;
        let at = |n: usize| corner + (Vec2::new((n % side) as f32, (n / side) as f32) + 0.5) * BLOCK as f32;
        let see = |at: Vec2| {
            let spot = land::spot(at.x, at.y);
            // Grass keeps off the shoulder of a road.
            let bare = spot.road.is_some_and(|near| near.off.abs() < near.line.half() + 1.4);
            Plant::of(spot.ground).filter(|_| !bare).map(|plant| (plant, spot.rows))
        };
        // The corners and the middle the same: the rest is, for nothing on the land is as
        // small as that but a corner cut across, which nobody would miss.
        let (low, high) = (corner + 0.2, corner + PATCH as f32 - 0.2);
        let middle = see(corner + PATCH as f32 * 0.5);
        let even = [low, high, Vec2::new(low.x, high.y), Vec2::new(high.x, low.y)].into_iter().all(|at| see(at) == middle);
        let blocks: [_; BLOCKS] = if even { [middle; BLOCKS] } else { std::array::from_fn(|n| see(at(n))) };
        let reach = blocks.iter().flatten().map(|(plant, _)| plant.reach()).fold(0.0, f32::max);
        Self { blocks, even, reach, whole: None, parts: None }
    }

    fn clear(&mut self, world: &mut World) {
        self.whole.take().map(|entity| world.despawn(entity));
        for entity in self.parts.take().into_iter().flat_map(|parts| parts.into_iter().flatten()) {
            world.despawn(entity);
        }
    }
}

/// A shade of its own for each patch, so that the field is not one colour.
fn shaded(mut material: Material, cell: IVec2) -> Material {
    let shade = 0.95 + 0.1 * chance(cell.x, cell.y, 111);
    let warm = 0.98 + 0.04 * chance(cell.x, cell.y, 112);
    material.color = Color::rgb(shade * warm, shade, shade / warm);
    material
}

fn levels(meshes: &[Handle<Mesh>], reach: f32, material: Material) -> Lods {
    let last = meshes.len() - 1;
    let parts: &[f32] = if last == 2 { &[0.34, 0.66, 1.0] } else { &[0.55, 1.0] };
    Lods(meshes.iter().zip(parts).map(|(mesh, part)| LodLevel { max_distance: reach * part, mesh: *mesh, material }).collect())
}

/// Which way round a patch is laid: with the rows, either way along them; or any way at all.
fn turned(plant: Plant, rows: f32, at: IVec2) -> f32 {
    let pick = chance(at.x, at.y, 113);
    match plant {
        Plant::Grass => pick * std::f32::consts::TAU,
        _ => -rows + if pick < 0.5 { 0.0 } else { std::f32::consts::PI },
    }
}

/// Lays one block of a patch: whole, or a square at a time where it has been driven over.
fn lay_block(world: &mut World, crops: &Crops, block: IVec2, plant: Plant, rows: f32) -> Vec<Entity> {
    let kit = &crops.kits[&plant];
    let corner = block * BLOCK;
    let squares = (0..BLOCK * BLOCK).map(|n| corner + IVec2::new(n % BLOCK, n / BLOCK));
    let turned = turned(plant, rows, block);
    // The further blocks go before the nearer, each at a distance of its own.
    let reach = plant.reach() * (0.8 + 0.2 * chance(block.x, block.y, 114));
    if !squares.clone().any(|square| crops.square_trodden(square)) {
        let at = lying(corner.as_vec2() + BLOCK as f32 * 0.5, turned);
        return vec![world.spawn((at, levels(&kit.block, reach, shaded(kit.material, block.div_euclid(IVec2::splat(PATCH / BLOCK)))), NotShadowCaster))];
    }
    squares
        .filter_map(|square| {
            let down = crops.square_trodden(square);
            if down && plant == Plant::Grass {
                return None;
            }
            let turn = if down { chance(square.x, square.y, 115) * std::f32::consts::TAU } else { turned };
            let mesh = if down { kit.flat } else { kit.square };
            let level = LodLevel { max_distance: reach, mesh, material: shaded(kit.material, square) };
            Some(world.spawn((lying(square.as_vec2() + 0.5, turn), Lods(vec![level]), NotShadowCaster)))
        })
        .collect()
}

fn lay(world: &mut World, crops: &Crops, cell: IVec2, patch: &mut Patch) {
    let first = cell * (PATCH / BLOCK);
    let side = PATCH / BLOCK;
    let corner = cell * PATCH;
    let trodden = !crops.trodden.is_empty() && (0..PATCH * PATCH).any(|n| crops.square_trodden(corner + IVec2::new(n % PATCH, n / PATCH)));
    if let (true, false, Some((plant, rows))) = (patch.even, trodden, patch.blocks[0]) {
        let kit = &crops.kits[&plant];
        let turned = turned(plant, rows, cell);
        let reach = plant.reach() * (0.84 + 0.16 * chance(cell.x, cell.y, 117));
        patch.whole = Some(world.spawn((lying(corner.as_vec2() + PATCH as f32 * 0.5, turned), levels(&kit.patch, reach, shaded(kit.material, cell)), NotShadowCaster)));
        return;
    }
    let parts = std::array::from_fn(|n| {
        let Some((plant, rows)) = patch.blocks[n] else { return Vec::new() };
        lay_block(world, crops, first + IVec2::new(n as i32 % side, n as i32 / side), plant, rows)
    });
    patch.parts = Some(Box::new(parts));
}

/// Keeps what grows growing round the camera.
pub fn follow(world: &mut World) {
    let Some(focus) = world.get_resource::<Focus>().copied() else { return };
    world.resource_scope(|world, crops: &mut Crops| {
        if crops.kits.is_empty() {
            return;
        }
        let eye = Vec2::new(focus.eye.x, focus.eye.z);
        let above = focus.eye.y - land::height(eye.x, eye.y);
        let away = |cell: IVec2| ((cell.as_vec2() + 0.5) * PATCH as f32).distance(eye).hypot(above);
        let centre = (eye / PATCH as f32).floor().as_ivec2();
        let mut patches = std::mem::take(&mut crops.patches);
        if crops.centre != Some(centre) {
            crops.centre = Some(centre);
            patches.retain(|cell, patch| {
                let keep = away(*cell) < REACH + 16.0;
                if !keep {
                    patch.clear(world);
                }
                keep
            });
            let cells = (REACH / PATCH as f32).ceil() as i32;
            for y in -cells..=cells {
                for x in -cells..=cells {
                    let cell = centre + IVec2::new(x, y);
                    if away(cell) < REACH && !patches.contains_key(&cell) {
                        patches.insert(cell, Patch::look(cell));
                    }
                }
            }
            // What was driven over long ago and far away has grown again, for all anyone knows.
            let far = |region: &IVec2| ((region.as_vec2() + 0.5) * REGION as f32).distance(Vec2::new(focus.at.x, focus.at.z)) < 2500.0;
            crops.trodden.retain(|region, _| far(region));
            crops.coarse.retain(|region, _| far(region));
        }
        // Laid nearest first, and so many a frame.
        let mut wanted: Vec<(f32, IVec2)> = Vec::new();
        for (cell, patch) in &mut patches {
            let away = away(*cell);
            let grown = patch.whole.is_some() || patch.parts.is_some();
            if grown && away > patch.reach + 12.0 {
                patch.clear(world);
            } else if !grown && patch.reach > 0.0 && away < patch.reach + 5.0 {
                wanted.push((away, *cell));
            }
        }
        wanted.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (_, cell) in wanted.into_iter().take(LAID_A_FRAME) {
            if let Some(patch) = patches.get_mut(&cell) {
                lay(world, crops, cell, patch);
            }
        }
        // What has been driven over since the last frame.
        let side = PATCH / BLOCK;
        for block in std::mem::take(&mut crops.disturbed) {
            let cell = block.div_euclid(IVec2::splat(side));
            let Some(patch) = patches.get_mut(&cell) else { continue };
            if patch.whole.is_some() {
                patch.clear(world);
                lay(world, crops, cell, patch);
            } else if let Some(parts) = &mut patch.parts {
                let within = block - cell * side;
                let n = (within.y * side + within.x) as usize;
                for entity in parts[n].drain(..) {
                    world.despawn(entity);
                }
                if let Some((plant, rows)) = patch.blocks[n] {
                    parts[n] = lay_block(world, crops, block, plant, rows);
                }
            }
        }
        crops.patches = patches;
    });
}

/// Stands everything up again.
pub(super) fn restart(world: &mut World) {
    world.resource_scope(|world, crops: &mut Crops| {
        for patch in crops.patches.values_mut() {
            patch.clear(world);
        }
        crops.patches.clear();
        crops.trodden.clear();
        crops.coarse.clear();
        crops.disturbed.clear();
        crops.centre = None;
    });
}

/// A mesh moved, for stand-ins made of several.
pub(super) fn moved(mesh: Mesh, at: Vec3) -> Mesh {
    let mut out = Mesh::default();
    out.append(&mesh, Mat4::from_translation(at));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A place with this ground for some way round it.
    fn amid(ground: Ground) -> Vec2 {
        (0..20_000)
            .map(|n| Vec2::new(chance(n, 1, 41) - 0.5, chance(n, 2, 41) - 0.5) * 8000.0)
            .find(|at| (0..64).all(|n| land::spot(at.x + (n % 8) as f32 * 4.0 - 16.0, at.y + (n / 8) as f32 * 4.0 - 16.0).ground == ground))
            .expect("somewhere there is a field of it")
    }

    #[test]
    fn what_is_driven_over_lies_down_as_wide_as_what_drove_over_it() {
        let mut crops = Crops::default();
        let at = amid(Ground::Wheat);
        crops.trample(at, 1.25);
        assert!(crops.is_trodden(at));
        assert!(!crops.is_trodden(at + Vec2::new(3.0, 0.0)) && !crops.is_trodden(at - Vec2::new(0.0, 3.0)));
        let count = crops.trodden.values().map(HashSet::len).sum::<usize>();
        assert!((4..=12).contains(&count), "{count} squares under a bus");
        // Over it again changes nothing, and nothing grows on ploughed soil to be laid flat.
        crops.trample(at, 1.25);
        assert_eq!(count, crops.trodden.values().map(HashSet::len).sum::<usize>());
        let mut bare = Crops::default();
        bare.trample(amid(Ground::Soil), 1.25);
        assert!(bare.trodden.is_empty());
    }

    #[test]
    fn the_land_is_told_which_of_it_was_driven_over() {
        let mut crops = Crops::default();
        let at = amid(Ground::Corn);
        for n in 0..10 {
            crops.trample(at + Vec2::new(n as f32, 0.0), 1.25);
        }
        let corner = (at / REGION as f32).floor() * REGION as f32;
        let squares = crops.trodden_in(corner, REGION as f32);
        assert_eq!(squares.len(), crops.trodden_count(corner, REGION as f32));
        assert!(!squares.is_empty());
        assert!(squares.iter().all(|square| (square.as_vec2() * 2.0).distance(at) < 16.0));
        assert_eq!(crops.trodden_count(corner + 2.0 * REGION as f32, REGION as f32), 0);
    }

    #[test]
    fn a_patch_is_even_only_where_one_crop_is_all_over_it() {
        let mut even = 0;
        for n in 0..3000 {
            let cell = IVec2::new((chance(n, 1, 42) * 900.0) as i32 - 450, (chance(n, 2, 42) * 900.0) as i32 - 450);
            let patch = Patch::look(cell);
            if !patch.even {
                continue;
            }
            even += 1;
            for k in 0..16 {
                let at = (cell.as_vec2() + Vec2::new((k % 4) as f32 + 0.5, (k / 4) as f32 + 0.5) / 4.0) * PATCH as f32;
                let plant = Plant::of(land::spot(at.x, at.y).ground);
                if let (Some(plant), Some((want, _))) = (plant, patch.blocks[0]) {
                    assert_eq!(plant, want, "{at}");
                }
            }
        }
        assert!(even > 1500, "{even}");
    }

    #[test]
    fn crops_follow_the_camera_lie_down_where_driven_and_stand_up_again() {
        let mut world = World::new();
        world.insert_resource(Assets::<Mesh>::default());
        world.insert_resource(Assets::<Image>::default());
        world.insert_resource(Crops::default());
        setup(&mut world);
        let at = amid(Ground::Wheat);
        let settle = |world: &mut World, at: Vec2| {
            let eye = Vec3::new(at.x, land::height(at.x, at.y) + 3.0, at.y);
            world.insert_resource(Focus { at: eye, eye });
            for _ in 0..40 {
                follow(world);
            }
            (world.resource::<Crops>().standing(), world.entity_count())
        };
        let (standing, entities) = settle(&mut world, at);
        assert!(standing > 60 && standing == entities, "{standing} standing, {entities} entities");
        world.resource_mut::<Crops>().trample(at, 1.25);
        let flat = {
            let crops = world.resource::<Crops>();
            let flats: Vec<Handle<Mesh>> = crops.kits.values().map(|kit| kit.flat).collect();
            move |world: &mut World| world.query::<&Lods>().iter().filter(|lods| flats.contains(&lods.0[0].mesh)).count()
        };
        assert_eq!(flat(&mut world), 0);
        settle(&mut world, at);
        assert!((4..=12).contains(&flat(&mut world)), "{}", flat(&mut world));
        // A long way and back: nothing piles up, and it is still flat.
        for n in 1..30 {
            let (standing, entities) = settle(&mut world, at + Vec2::new(n as f32 * 40.0, n as f32 * 11.0));
            assert_eq!(standing, entities);
            assert!(entities < 4000, "{entities}");
        }
        settle(&mut world, at);
        assert!(flat(&mut world) >= 4);
        super::restart(&mut world);
        assert_eq!(world.entity_count(), 0);
        settle(&mut world, at);
        assert_eq!(flat(&mut world), 0);
    }

    #[test]
    fn patches_fill_their_square_and_thin_with_distance() {
        let wheat = Sowing { size: 8.0, every: 0.42, tall: 1.0, picture: 2.0, lean: 0.2, crossed: 1.0, foot: 0.3, seed: 1 };
        let mesh = wheat.mesh();
        let reach = mesh.vertices.iter().map(|v| v.position[0].abs().max(v.position[2].abs())).fold(0.0, f32::max);
        assert!((3.9..4.7).contains(&reach), "{reach}");
        assert!(mesh.indices.len() / 3 < 1200, "{}", mesh.indices.len() / 3);
    }
}
