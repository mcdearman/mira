//! The light inside a room, worked out ahead of time on the processor: for the room of a
//! [`Passage`](super::Passage), on machines whose graphics card traces no rays.
//!
//! A room is lit mostly by what its walls give back. [`RoomBake`] is told the room's
//! surfaces and lamps, follows light round it for a few bounces, and leaves a [`RoomLight`]:
//! light probes on a grid (as `probes.rs` bakes on the card), which every surface in the room
//! is lit by, and a picture of the room all round, which its shiny surfaces reflect. It takes
//! a second or so on every core; do it on a thread of its own, or before the first frame.

use std::sync::atomic::{AtomicU64, Ordering};

use glam::{Mat4, Vec3};
use half::f16;

use super::{gpu::Gpu, probes::ProbeGrid, uv_to_direction, Color, Mesh};

/// A surface of the room as the bake knows it.
#[derive(Clone, Copy, Debug)]
struct Triangle {
    a: Vec3,
    ab: Vec3,
    ac: Vec3,
    normal: Vec3,
    albedo: Vec3,
    emissive: Vec3,
}

/// A lamp: as a [`PointLight`](super::PointLight), or in a cone as a
/// [`SpotLight`](super::SpotLight).
#[derive(Clone, Copy, Debug)]
pub struct BakeLamp {
    pub position: Vec3,
    /// Colour times intensity.
    pub light: Vec3,
    pub range: f32,
    /// The way it faces and the cosines of its cone's inner and outer angles, for a cone.
    pub cone: Option<(Vec3, f32, f32)>,
}

/// A box of the tree: where its children or its triangles are.
#[derive(Clone, Copy, Debug)]
struct Node {
    low: Vec3,
    high: Vec3,
    /// The first child, the second following it; or, in a leaf, the first triangle.
    first: u32,
    /// How many triangles a leaf holds; 0 in a box with children.
    count: u32,
}

/// Triangles in a tree of boxes, for finding what a ray meets.
struct Tree {
    nodes: Vec<Node>,
    triangles: Vec<Triangle>,
}

const LEAF: usize = 4;

impl Tree {
    fn new(triangles: Vec<Triangle>) -> Self {
        let bounds: Vec<(Vec3, Vec3, Vec3)> = triangles
            .iter()
            .map(|t| {
                let (b, c) = (t.a + t.ab, t.a + t.ac);
                let (low, high) = (t.a.min(b).min(c), t.a.max(b).max(c));
                (low, high, (low + high) * 0.5)
            })
            .collect();
        let mut order: Vec<u32> = (0..triangles.len() as u32).collect();
        let mut nodes = vec![Node { low: Vec3::ZERO, high: Vec3::ZERO, first: 0, count: 0 }];
        let mut waiting = vec![(0usize, 0usize, triangles.len())];
        while let Some((at, from, to)) = waiting.pop() {
            let (mut low, mut high) = (Vec3::MAX, Vec3::MIN);
            let (mut near, mut far) = (Vec3::MAX, Vec3::MIN);
            for &i in &order[from..to] {
                let b = &bounds[i as usize];
                (low, high) = (low.min(b.0), high.max(b.1));
                (near, far) = (near.min(b.2), far.max(b.2));
            }
            (nodes[at].low, nodes[at].high) = (low, high);
            let spread = far - near;
            if to - from <= LEAF || spread.max_element() < 1e-6 {
                (nodes[at].first, nodes[at].count) = (from as u32, (to - from) as u32);
                continue;
            }
            // The cheapest of a dozen cuts across the longest way, by how much box each side
            // would have for how many triangles.
            let axis = if spread.x >= spread.y && spread.x >= spread.z { 0 } else if spread.y >= spread.z { 1 } else { 2 };
            const BINS: usize = 12;
            let bin = |i: u32| (((bounds[i as usize].2[axis] - near[axis]) / spread[axis] * BINS as f32) as usize).min(BINS - 1);
            let mut bins = [(Vec3::MAX, Vec3::MIN, 0usize); BINS];
            for &i in &order[from..to] {
                let (b, into) = (&bounds[i as usize], &mut bins[bin(i)]);
                *into = (into.0.min(b.0), into.1.max(b.1), into.2 + 1);
            }
            let area = |low: Vec3, high: Vec3| {
                let d = (high - low).max(Vec3::ZERO);
                d.x * d.y + d.y * d.z + d.z * d.x
            };
            let gathered = |range: std::ops::Range<usize>| bins[range].iter().fold((Vec3::MAX, Vec3::MIN, 0), |a, b| (a.0.min(b.0), a.1.max(b.1), a.2 + b.2));
            let cost = |cut: usize| {
                let (left, right) = (gathered(0..cut), gathered(cut..BINS));
                area(left.0, left.1) * left.2 as f32 + area(right.0, right.1) * right.2 as f32
            };
            let cut = (1..BINS).min_by(|a, b| cost(*a).total_cmp(&cost(*b))).unwrap_or(BINS / 2);
            let part = &mut order[from..to];
            part.sort_unstable_by_key(|&i| bin(i) >= cut);
            let mut middle = from + part.partition_point(|&i| bin(i) < cut);
            if middle == from || middle == to {
                middle = (from + to) / 2;
            }
            let children = nodes.len();
            nodes.extend([nodes[at]; 2]);
            (nodes[at].first, nodes[at].count) = (children as u32, 0);
            waiting.push((children, from, middle));
            waiting.push((children + 1, middle, to));
        }
        let triangles = order.iter().map(|&i| triangles[i as usize]).collect();
        Self { nodes, triangles }
    }

    /// What a ray meets first within `reach`: how far off, and which triangle. With `any`,
    /// whatever it finds first.
    fn meet(&self, from: Vec3, toward: Vec3, reach: f32, any: bool) -> Option<(f32, &Triangle)> {
        if self.triangles.is_empty() {
            return None;
        }
        let inverse = toward.recip();
        let enters = |node: &Node, reach: f32| {
            let (a, b) = ((node.low - from) * inverse, (node.high - from) * inverse);
            let (near, far) = (a.min(b).max_element().max(0.0), a.max(b).min_element().min(reach));
            (near <= far).then_some(near)
        };
        let mut best = reach;
        let mut found = None;
        let mut stack = [0u32; 64];
        let mut depth = 1;
        while depth > 0 {
            depth -= 1;
            let node = &self.nodes[stack[depth] as usize];
            if node.count > 0 {
                for triangle in &self.triangles[node.first as usize..(node.first + node.count) as usize] {
                    // Möller and Trumbore's test.
                    let p = toward.cross(triangle.ac);
                    let det = triangle.ab.dot(p);
                    if det.abs() < 1e-12 {
                        continue;
                    }
                    let to = from - triangle.a;
                    let u = to.dot(p) / det;
                    let q = to.cross(triangle.ab);
                    let v = toward.dot(q) / det;
                    let t = triangle.ac.dot(q) / det;
                    if u >= 0.0 && v >= 0.0 && u + v <= 1.0 && t > 1e-4 && t < best {
                        (best, found) = (t, Some(triangle));
                        if any {
                            return found.map(|triangle| (best, triangle));
                        }
                    }
                }
                continue;
            }
            let (left, right) = (node.first, node.first + 1);
            let ways = (enters(&self.nodes[left as usize], best), enters(&self.nodes[right as usize], best));
            // The nearer child is looked in first, so goes on the stack last.
            let mut push = |n: u32| {
                if depth < stack.len() {
                    stack[depth] = n;
                    depth += 1;
                }
            };
            match ways {
                (Some(l), Some(r)) if l < r => {
                    push(right);
                    push(left);
                }
                (Some(_), Some(_)) => {
                    push(left);
                    push(right);
                }
                (Some(_), None) => push(left),
                (None, Some(_)) => push(right),
                (None, None) => {}
            }
        }
        found.map(|triangle| (best, triangle))
    }
}

/// What to work a room's light out from.
pub struct RoomBake {
    triangles: Vec<Triangle>,
    pub lamps: Vec<BakeLamp>,
    /// Where the probes are.
    pub grid: ProbeGrid,
    /// Where the picture of the room is made from, and how far its walls are from there,
    /// level and up.
    pub middle: Vec3,
    pub walls: (f32, f32),
    /// How many times light is followed from wall to wall.
    pub bounces: u32,
    /// How wide the picture is; it is half as high.
    pub picture: u32,
}

/// One probe: the mean light arriving, and how it leans along each axis. `open` is 0 for one
/// inside a wall.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Probe {
    mean: Vec3,
    lean: [Vec3; 3],
    open: f32,
}

impl RoomBake {
    pub fn new(grid: ProbeGrid, middle: Vec3, walls: (f32, f32)) -> Self {
        Self { triangles: Vec::new(), lamps: Vec::new(), grid, middle, walls, bounces: 3, picture: 256 }
    }

    /// Adds a mesh of the room, all of one colour (times its vertices' own) and giving off
    /// `emissive`.
    pub fn add(&mut self, mesh: &Mesh, at: Mat4, color: Color, emissive: Color) {
        self.triangles.extend(mesh.indices.as_chunks::<3>().0.iter().filter_map(|corners| {
            let [a, b, c] = corners.map(|i| at.transform_point3(mesh.vertices[i as usize].position.into()));
            let normal = (b - a).cross(c - a).try_normalize()?;
            let tint = corners.iter().map(|&i| Vec3::from(mesh.vertices[i as usize].color)).sum::<Vec3>() / 3.0;
            Some(Triangle { a, ab: b - a, ac: c - a, normal, albedo: (color.to_vec3() * tint).clamp(Vec3::ZERO, Vec3::splat(0.95)), emissive: emissive.to_vec3() })
        }));
    }

    /// Follows the light. Takes every core.
    pub fn bake(self) -> RoomLight {
        let dims = self.grid.dims();
        let tree = Tree::new(self.triangles);
        let count = (dims[0] * dims[1] * dims[2]) as usize;
        let place = |i: usize| {
            let i = i as u32;
            self.grid.min + Vec3::new((i % dims[0]) as f32, (i / dims[0] % dims[1]) as f32, (i / (dims[0] * dims[1])) as f32) * self.grid.spacing
        };
        let mut probes: Vec<Probe> = Vec::new();
        for _ in 0..self.bounces.max(1) {
            let light = Lit { tree: &tree, lamps: &self.lamps, probes: &probes, grid: &self.grid, dims };
            probes = on_every_core(count, |i| light.probe(place(i), i as u32));
        }
        let light = Lit { tree: &tree, lamps: &self.lamps, probes: &probes, grid: &self.grid, dims };
        let (width, height) = (self.picture.next_power_of_two().max(16), self.picture.next_power_of_two().max(16) / 2);
        let pixels = on_every_core((width * height) as usize, |i| {
            let (x, y) = (i as u32 % width, i as u32 / width);
            (0..4)
                .map(|s| {
                    let nudge = glam::Vec2::new((s % 2) as f32 * 0.5 + 0.25, (s / 2) as f32 * 0.5 + 0.25);
                    light.along(self.middle, uv_to_direction((glam::Vec2::new(x as f32, y as f32) + nudge) / glam::Vec2::new(width as f32, height as f32))).0
                })
                .sum::<Vec3>()
                / 4.0
        });
        RoomLight {
            grid: self.grid,
            dims,
            probes,
            picture: super::environment::build_mips(width, height, &pixels),
            middle: self.middle,
            walls: self.walls,
            generation: NEXT.fetch_add(1, Ordering::Relaxed),
        }
    }
}

/// Works something out for each number up to `count`, on every core at once, in order.
fn on_every_core<T: Send + Default + Clone>(count: usize, work: impl Fn(usize) -> T + Sync) -> Vec<T> {
    let mut done = vec![T::default(); count];
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
    // Small pieces taken in turn, since some places cost more than others.
    let next = std::sync::atomic::AtomicUsize::new(0);
    let piece = (count / (threads * 16)).max(1);
    let pieces: Vec<std::sync::Mutex<&mut [T]>> = done.chunks_mut(piece).map(std::sync::Mutex::new).collect();
    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| loop {
                let at = next.fetch_add(1, Ordering::Relaxed);
                let Some(mine) = pieces.get(at) else { return };
                let mut mine = mine.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
                for (i, slot) in mine.iter_mut().enumerate() {
                    *slot = work(at * piece + i);
                }
            });
        }
    });
    drop(pieces);
    done
}

/// The room as it is lit so far.
struct Lit<'a> {
    tree: &'a Tree,
    lamps: &'a [BakeLamp],
    probes: &'a [Probe],
    grid: &'a ProbeGrid,
    dims: [u32; 3],
}

impl Lit<'_> {
    /// The light coming back along a ray, and whether it met the back of a surface.
    fn along(&self, from: Vec3, toward: Vec3) -> (Vec3, bool) {
        let Some((away, met)) = self.tree.meet(from, toward, 1e4, false) else {
            return (Vec3::ZERO, false);
        };
        let behind = met.normal.dot(toward) > 0.0;
        let normal = if behind { -met.normal } else { met.normal };
        let at = from + toward * away + normal * 0.004;
        let mut arriving = self.gathered(at, normal);
        for lamp in self.lamps {
            let to = lamp.position - at;
            let square = to.length_squared();
            if square >= lamp.range * lamp.range {
                continue;
            }
            let distance = square.sqrt().max(1e-4);
            let way = to / distance;
            let facing = normal.dot(way);
            let cone = lamp.cone.map_or(1.0, |(axis, inner, outer)| {
                let t = ((axis.dot(-way) - outer) / (inner - outer).max(1e-4)).clamp(0.0, 1.0);
                t * t * (3.0 - 2.0 * t)
            });
            // A lamp's own housing is round it: what is within a hand's breadth of it does not
            // shade it.
            if facing <= 0.0 || cone <= 0.0 || self.tree.meet(at, way, distance - 0.22, true).is_some() {
                continue;
            }
            // As `local_lights` in `pbr.wgsl` has it.
            let edge = (1.0 - (square / (lamp.range * lamp.range)).powi(2)).max(0.0);
            arriving += lamp.light * (edge * edge / square.max(0.01) * facing * cone / std::f32::consts::PI);
        }
        (met.emissive + met.albedo * arriving, behind)
    }

    /// What the probes so far say arrives at a surface, over π. The same sum as
    /// `probe_irradiance` in `pbr.wgsl`.
    fn gathered(&self, at: Vec3, normal: Vec3) -> Vec3 {
        if self.probes.is_empty() {
            return Vec3::ZERO;
        }
        let spacing = self.grid.spacing;
        let g = (at + normal * 0.3 * spacing - self.grid.min) / spacing;
        let base = g.floor();
        let f = g - base;
        let (mut sum, mut weight) = (Vec3::ZERO, 0.0);
        for corner in 0..8 {
            let o = Vec3::new((corner & 1) as f32, (corner >> 1 & 1) as f32, (corner >> 2 & 1) as f32);
            let cell = (base + o).max(Vec3::ZERO);
            let index = [cell.x, cell.y, cell.z].iter().zip(self.dims).map(|(c, n)| (*c as u32).min(n - 1)).collect::<Vec<_>>();
            let probe = &self.probes[((index[2] * self.dims[1] + index[1]) * self.dims[0] + index[0]) as usize];
            let t = Vec3::select(o.cmpeq(Vec3::ONE), f, 1.0 - f);
            let mut w = (t.x * t.y * t.z).max(1e-4);
            let to = self.grid.min + Vec3::new(index[0] as f32, index[1] as f32, index[2] as f32) * spacing - at;
            let facing = (to.normalize_or_zero().dot(normal) + 1.0) * 0.5;
            w *= (facing * facing + 0.02) * probe.open;
            let lean = probe.lean[0] * normal.x + probe.lean[1] * normal.y + probe.lean[2] * normal.z;
            sum += (probe.mean + lean * (2.0 / 3.0)).max(Vec3::ZERO) * w;
            weight += w;
        }
        if weight < 1e-5 { Vec3::ZERO } else { sum / weight }
    }

    fn probe(&self, at: Vec3, number: u32) -> Probe {
        let rays = self.grid.rays.max(16);
        // Each probe turns the same even spread of rays its own way, so neighbours' don't
        // line up into streaks.
        let spin = (number.wrapping_mul(2_654_435_769) >> 8) as f32 / (1u32 << 24) as f32;
        let mut probe = Probe::default();
        let mut backs = 0;
        for i in 0..rays {
            let y = 1.0 - 2.0 * (i as f32 + 0.5) / rays as f32;
            let turn = (i as f32 * 0.618_034 + spin) * std::f32::consts::TAU;
            let out = (1.0 - y * y).sqrt();
            let toward = Vec3::new(turn.cos() * out, y, turn.sin() * out);
            let (light, behind) = self.along(at, toward);
            backs += behind as u32;
            // One ray that finds a lamp's glowing glass stands for a wide cone of them.
            let light = light.min(Vec3::splat(40.0));
            probe.mean += light;
            for (lean, along) in probe.lean.iter_mut().zip([toward.x, toward.y, toward.z]) {
                *lean += light * along * 3.0;
            }
        }
        let share = 1.0 / rays as f32;
        Probe { mean: probe.mean * share, lean: probe.lean.map(|l| l * share), open: if backs * 4 > rays { 0.0 } else { 1.0 } }
    }
}

static NEXT: AtomicU64 = AtomicU64::new(1);

/// The light in a room: insert it as a resource, beside its [`Passage`](super::Passage).
pub struct RoomLight {
    grid: ProbeGrid,
    dims: [u32; 3],
    probes: Vec<Probe>,
    picture: Vec<(u32, u32, Vec<[f16; 4]>)>,
    middle: Vec3,
    walls: (f32, f32),
    pub(crate) generation: u64,
}

impl RoomLight {
    /// The mean light arriving at the probe nearest a place, and none for one in a wall.
    pub fn at(&self, place: Vec3) -> Option<Vec3> {
        let g = ((place - self.grid.min) / self.grid.spacing).round().max(Vec3::ZERO);
        let [x, y, z] = [(g.x, 0), (g.y, 1), (g.z, 2)].map(|(g, axis)| (g as u32).min(self.dims[axis] - 1));
        let probe = self.probes[((z * self.dims[1] + y) * self.dims[0] + x) as usize];
        (probe.open > 0.5).then_some(probe.mean)
    }

    /// For the view uniform: the probes' first and spacing, their counts and that they hold
    /// something; where the picture was made and its mips; how far the walls are.
    pub(crate) fn uniform(&self) -> [[f32; 4]; 4] {
        let [x, y, z] = self.dims.map(|d| d as f32);
        [
            self.grid.min.extend(self.grid.spacing).to_array(),
            [x, y, z, 1.0],
            self.middle.extend(self.picture.len() as f32).to_array(),
            [self.walls.0.max(0.1), self.walls.1.max(0.1), 0.0, 0.0],
        ]
    }

    /// The probes' four textures and the picture, on the card.
    pub(crate) fn upload(&self, gpu: &Gpu) -> ([wgpu::TextureView; 4], wgpu::TextureView) {
        let half = |c: Vec3, w: f32| [c.x, c.y, c.z, w].map(f16::from_f32);
        let probes = [0, 1, 2, 3].map(|part| {
            let size = super::probes::extent(part, self.dims, self.dims[2]);
            let texels: Vec<[f16; 4]> = if part == 0 { self.tiles() } else { self.probes.iter().map(|p| half(p.lean[part - 1], 0.0)).collect() };
            texture(gpu, "room light probes", wgpu::TextureDimension::D3, size, &[(size.width, size.height, &texels)])
        });
        let levels: Vec<(u32, u32, &[[f16; 4]])> = self.picture.iter().map(|(w, h, texels)| (*w, *h, texels.as_slice())).collect();
        let size = wgpu::Extent3d { width: levels[0].0, height: levels[0].1, depth_or_array_layers: 1 };
        (probes, texture(gpu, "picture of the room", wgpu::TextureDimension::D2, size, &levels))
    }
}

impl RoomLight {
    /// The probes' tiles, as the probe bake lays them out: the mean light, and then the
    /// place (none, the probes staying where they are) and how far each probe's rays went
    /// (as far as is kept, every way, so that every surface sees every probe).
    fn tiles(&self) -> Vec<[f16; 4]> {
        use super::probes::{REACH, TILE};
        let [x, y, z] = self.dims;
        let (width, height) = (x * TILE[0], y * TILE[1]);
        let open = [REACH, REACH * REACH, REACH, REACH * REACH].map(f16::from_f32);
        let mut texels = vec![open; (width * height * z) as usize];
        for (index, probe) in self.probes.iter().enumerate() {
            let index = index as u32;
            let (i, j, k) = (index % x, index / x % y, index / (x * y));
            let first = (k * height + j * TILE[1]) * width + i * TILE[0];
            let p = probe.mean;
            texels[first as usize] = [p.x, p.y, p.z, probe.open].map(f16::from_f32);
            texels[first as usize + 1] = [f16::ZERO; 4];
        }
        texels
    }
}

fn texture<T: AsRef<[[f16; 4]]>>(gpu: &Gpu, label: &str, dimension: wgpu::TextureDimension, size: wgpu::Extent3d, levels: &[(u32, u32, T)]) -> wgpu::TextureView {
    let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size,
        mip_level_count: levels.len() as u32,
        sample_count: 1,
        dimension,
        format: wgpu::TextureFormat::Rgba16Float,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    for (level, (width, height, texels)) in levels.iter().enumerate() {
        gpu.queue.write_texture(
            wgpu::TexelCopyTextureInfo { texture: &texture, mip_level: level as u32, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            bytemuck::cast_slice(texels.as_ref()),
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(width * 8), rows_per_image: Some(*height) },
            wgpu::Extent3d { width: *width, height: *height, depth_or_array_layers: size.depth_or_array_layers },
        );
    }
    texture.create_view(&Default::default())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A box of a room 8 m a side with its faces inward, lit by one lamp near one end.
    fn room(wall: Color) -> RoomBake {
        let mut bake = RoomBake::new(ProbeGrid { rays: 128, ..ProbeGrid::new(Vec3::splat(-5.0), Vec3::splat(5.0), 1.0) }, Vec3::ZERO, (4.0, 4.0));
        bake.picture = 32;
        let mut inward = Mesh::cube(8.0);
        for corners in inward.indices.chunks_mut(3) {
            corners.swap(1, 2);
        }
        bake.add(&inward, Mat4::IDENTITY, wall, Color::BLACK);
        bake.lamps.push(BakeLamp { position: Vec3::new(-2.0, 0.0, 0.0), light: Vec3::splat(20.0), range: 20.0, cone: None });
        bake
    }

    #[test]
    fn a_ray_among_nothing_meets_nothing() {
        assert!(Tree::new(Vec::new()).meet(Vec3::ZERO, Vec3::X, 100.0, false).is_none());
    }

    #[test]
    fn a_rays_nearest_meeting_is_found() {
        let mut bake = room(Color::WHITE);
        bake.add(&Mesh::uv_sphere(1.0, 24, 12), Mat4::from_translation(Vec3::X * 2.0), Color::WHITE, Color::BLACK);
        let tree = Tree::new(bake.triangles);
        let (away, _) = tree.meet(Vec3::ZERO, Vec3::X, 100.0, false).unwrap();
        assert!((away - 1.0).abs() < 0.02, "{away}");
        let (away, _) = tree.meet(Vec3::ZERO, Vec3::NEG_X, 100.0, false).unwrap();
        assert!((away - 4.0).abs() < 1e-3, "{away}");
        assert!(tree.meet(Vec3::ZERO, Vec3::NEG_X, 3.0, true).is_none());
    }

    #[test]
    fn walls_give_their_light_and_colour_back_and_let_none_through() {
        let light = room(Color::rgb(0.8, 0.8, 0.8)).bake();
        let (near, far) = (light.at(Vec3::new(-3.0, 0.0, 0.0)).unwrap(), light.at(Vec3::new(3.0, 0.0, 0.0)).unwrap());
        assert!(near.y > far.y && far.y > 0.0, "{near} by the lamp, {far} away from it");
        assert!((near.x - near.z).abs() < 1e-3);
        // Outside the box it is dark, or a probe is marked as in a wall.
        assert!(light.at(Vec3::new(5.0, 5.0, 5.0)).is_none_or(|l| l.max_element() < 1e-3));
        // A second bounce adds light, and red walls make it red.
        let once = RoomBake { bounces: 1, ..room(Color::rgb(0.8, 0.8, 0.8)) }.bake();
        assert!(once.at(Vec3::ZERO).unwrap().y < light.at(Vec3::ZERO).unwrap().y);
        let red = room(Color::rgb(0.8, 0.1, 0.1)).bake().at(Vec3::ZERO).unwrap();
        assert!(red.x > red.y * 5.0, "{red}");
    }
}
