//! Ray tracing without ray-tracing hardware: bounding volume hierarchies built on the CPU and
//! traversed by an ordinary compute (or fragment) shader, `soft_bvh.wgsl`. Cards without ray
//! queries (Metal on a Mac, DirectX 12, phones) trace rays this way, for live light probes
//! and the rest of what `rt_on.wgsl` does with the hardware's structures.
//!
//! It is shaped as the hardware's is, in two levels. Each mesh gets a bottom-level hierarchy
//! (a BLAS) once, in its own space, built with the surface area heuristic over binned
//! centroids, at most [`LEAF_TRIANGLES`] triangles to a leaf. The scene's instances get a
//! top-level hierarchy (the TLAS) over their boxes in the world, built again whenever they
//! move: it splits at the median, which is quick enough to do every frame for thousands.
//!
//! Everything lives in three storage buffers, which [`SoftScene`] packs:
//!
//! - **nodes** ([`SoftNode`], 32 bytes): node 0 is a header whose `a` is the index of the
//!   TLAS's root (its `b` is unused). Then every BLAS's nodes, one after another, and last the TLAS's nodes. A
//!   node with `b == 0` is interior: its children are nodes `a` and `a + 1`. A node with
//!   `b > 0` is a leaf of `b` things starting at `a`: in a BLAS those are triangles, counted
//!   from the instance's `first_triangle`; in the TLAS a leaf always holds one instance, and
//!   `a` is its index. Child indices are absolute, into the whole buffer.
//! - **triangles**: three `vec4<f32>` each, in the order the leaves want them: the first
//!   vertex (with the triangle's original index, as `u32` bits, in `w`), then the two edges
//!   from it. A hit reports the original index, so it can be looked up in the mesh's own
//!   index buffer, as with the hardware.
//! - **instances** ([`SoftInstance`], 112 bytes): world to object and object to world, each
//!   as three rows of an affine matrix, then the BLAS's root node, its first triangle, the
//!   instance's custom data (what it is in the materials) and the number of its BLAS.
//!
//! The TLAS's nodes come last, so a frame where things moved writes only those (and the
//! instances): see [`SoftScene::tlas_byte_offset`].
//!
//! The CPU traversal here ([`SoftScene::trace`]) follows the shader's step for step, for tests
//! and for anything on the CPU that wants a ray.

// Nothing in the renderer traces through it yet: the probes are to be next.
#![allow(dead_code)]

use glam::{Mat4, Vec3};

/// The most triangles a BLAS's leaf holds, where the heuristic doesn't split further anyway.
pub const LEAF_TRIANGLES: usize = 4;
/// Bins the surface area heuristic sorts centroids into, along each axis.
const BINS: usize = 12;
/// A BLAS goes no deeper than this, so the shader's stack (64 entries, shared by both
/// levels) can't run out: a TLAS of 65536 instances is 16 deep.
pub const MAX_BLAS_DEPTH: u32 = 40;
/// How much a box's far distance is pushed out, so that a ray along a box's face, or a
/// triangle lying flat in one, isn't lost to rounding (after Ize, "Robust BVH Ray Traversal").
const SLAB_SLACK: f32 = 1.0 + 4.0 * f32::EPSILON;
/// Direction components smaller than this are taken as this (with their sign), so inverse
/// directions stay finite.
const TINY: f32 = 1e-30;
/// A distance no hit can have: what the box test says for a miss.
const NO_HIT: f32 = 3.0e38;
/// Where an empty box is put: see [`Aabb::packed`].
const NOWHERE: f32 = 1.0e37;

/// A node of a hierarchy, as the shader reads it. See the module's notes for what `a` and
/// `b` mean.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct SoftNode {
    pub min: [f32; 3],
    pub a: u32,
    pub max: [f32; 3],
    pub b: u32,
}

impl SoftNode {
    fn interior(bounds: Aabb, left: u32) -> Self {
        let (min, max) = bounds.packed();
        Self { min, a: left, max, b: 0 }
    }

    fn leaf(bounds: Aabb, first: u32, count: u32) -> Self {
        let (min, max) = bounds.packed();
        Self { min, a: first, max, b: count }
    }

    pub fn is_leaf(&self) -> bool {
        self.b > 0
    }
}

/// An instance, as the shader reads it.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct SoftInstance {
    /// Rows of the affine matrix taking the world into the instance's own space.
    pub world_to_object: [[f32; 4]; 3],
    /// Rows of the affine matrix taking the instance's own space into the world.
    pub object_to_world: [[f32; 4]; 3],
    /// The BLAS's root, among all nodes.
    pub root: u32,
    /// Where the BLAS's triangles start, counted in triangles (three `vec4`s each).
    pub first_triangle: u32,
    /// The instance's custom data, as the hardware's `instance_custom_data`.
    pub custom: u32,
    /// Which BLAS it is, in the order they were added.
    pub blas: u32,
}

/// What a ray hit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SoftHit {
    pub t: f32,
    /// As the hardware's: `x` weighs the triangle's second vertex, `y` its third.
    pub barycentrics: [f32; 2],
    /// The triangle's index in the mesh as it was given.
    pub primitive_index: u32,
    /// The instance's index in the list given to [`SoftScene::set_instances`].
    pub instance: u32,
    pub custom: u32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Aabb {
    min: Vec3,
    max: Vec3,
}

impl Aabb {
    const EMPTY: Aabb = Aabb { min: Vec3::splat(f32::MAX), max: Vec3::splat(-f32::MAX) };

    fn grow(&mut self, p: Vec3) {
        self.min = self.min.min(p);
        self.max = self.max.max(p);
    }

    fn join(&mut self, other: &Aabb) {
        self.min = self.min.min(other.min);
        self.max = self.max.max(other.max);
    }

    fn is_empty(&self) -> bool {
        self.min.x > self.max.x
    }

    /// The corners as a node holds them. A box turned inside out, as an empty one is, would
    /// let every ray in (each axis's slab is everything), so an empty box is put instead as
    /// a point further off than any ray reaches.
    fn packed(&self) -> ([f32; 3], [f32; 3]) {
        if self.is_empty() {
            ([NOWHERE; 3], [NOWHERE; 3])
        } else {
            (self.min.to_array(), self.max.to_array())
        }
    }

    /// Half the surface area, which is all the heuristic needs.
    fn half_area(&self) -> f32 {
        if self.is_empty() {
            return 0.0;
        }
        let d = self.max - self.min;
        d.x * d.y + d.y * d.z + d.z * d.x
    }

    fn centre(&self) -> Vec3 {
        (self.min + self.max) * 0.5
    }

    /// The box around this one moved by an affine matrix.
    fn transformed(&self, m: &Mat4) -> Aabb {
        let mut out = Aabb::EMPTY;
        if self.is_empty() {
            return out;
        }
        for i in 0..8 {
            let corner = Vec3::new(
                if i & 1 == 0 { self.min.x } else { self.max.x },
                if i & 2 == 0 { self.min.y } else { self.max.y },
                if i & 4 == 0 { self.min.z } else { self.max.z },
            );
            out.grow(m.transform_point3(corner));
        }
        out
    }
}

/// A bottom-level hierarchy over one mesh, in the mesh's own space, with node and triangle
/// indices counted from its own start.
#[derive(Clone, Debug)]
pub struct Blas {
    pub nodes: Vec<SoftNode>,
    /// Three `vec4`s a triangle: see the module's notes.
    pub triangles: Vec<[f32; 4]>,
    bounds: Aabb,
}

impl Blas {
    /// Builds the hierarchy over triangles given as positions and three indices each. An
    /// index past the positions is a bug in the caller, and panics.
    pub fn build(positions: &[[f32; 3]], indices: &[u32]) -> Self {
        let count = indices.len() / 3;
        let corner = |t: usize, k: usize| Vec3::from(positions[indices[t * 3 + k] as usize]);
        let mut boxes = Vec::with_capacity(count);
        let mut centres = Vec::with_capacity(count);
        for t in 0..count {
            let mut b = Aabb::EMPTY;
            for k in 0..3 {
                b.grow(corner(t, k));
            }
            boxes.push(b);
            centres.push(b.centre());
        }
        let mut order: Vec<u32> = (0..count as u32).collect();
        let mut nodes = Vec::with_capacity((count * 2 / LEAF_TRIANGLES).max(1));
        if count == 0 {
            // A root whose two children are nowhere, so no ray goes further.
            nodes.push(SoftNode::interior(Aabb::EMPTY, 1));
            nodes.push(SoftNode::leaf(Aabb::EMPTY, 0, 1));
            nodes.push(SoftNode::leaf(Aabb::EMPTY, 0, 1));
            return Self { nodes, triangles: Vec::new(), bounds: Aabb::EMPTY };
        }
        nodes.push(SoftNode::leaf(Aabb::EMPTY, 0, 0));
        let mut builder = SahBuilder { boxes: &boxes, centres: &centres, nodes: &mut nodes };
        builder.split(0, &mut order, 0, 0);
        let bounds = boxes.iter().fold(Aabb::EMPTY, |mut all, b| {
            all.join(b);
            all
        });

        let mut triangles = Vec::with_capacity(count * 3);
        for &t in &order {
            let t = t as usize;
            let (v0, v1, v2) = (corner(t, 0), corner(t, 1), corner(t, 2));
            let e1 = v1 - v0;
            let e2 = v2 - v0;
            triangles.push([v0.x, v0.y, v0.z, f32::from_bits(t as u32)]);
            triangles.push([e1.x, e1.y, e1.z, 0.0]);
            triangles.push([e2.x, e2.y, e2.z, 0.0]);
        }
        Self { nodes, triangles, bounds }
    }

    pub fn triangle_count(&self) -> usize {
        self.triangles.len() / 3
    }

    /// How deep the hierarchy goes; a lone leaf is 1.
    pub fn depth(&self) -> u32 {
        fn down(nodes: &[SoftNode], i: usize) -> u32 {
            let n = nodes[i];
            if n.is_leaf() {
                1
            } else {
                1 + down(nodes, n.a as usize).max(down(nodes, n.a as usize + 1))
            }
        }
        down(&self.nodes, 0)
    }
}

struct SahBuilder<'a> {
    boxes: &'a [Aabb],
    centres: &'a [Vec3],
    nodes: &'a mut Vec<SoftNode>,
}

impl SahBuilder<'_> {
    /// Fills node `index` with the triangles in `order` (which start at `first` among all),
    /// splitting them where the heuristic says to, and reorders `order` so that every leaf's
    /// triangles are together.
    fn split(&mut self, index: usize, order: &mut [u32], first: u32, depth: u32) {
        let mut bounds = Aabb::EMPTY;
        let mut centres = Aabb::EMPTY;
        for &t in order.iter() {
            bounds.join(&self.boxes[t as usize]);
            centres.grow(self.centres[t as usize]);
        }
        let count = order.len();
        let leaf = SoftNode::leaf(bounds, first, count as u32);
        if count <= 1 || depth + 1 >= MAX_BLAS_DEPTH {
            self.nodes[index] = leaf;
            return;
        }

        let mut mid = 0;
        let extent = centres.max - centres.min;
        if let Some((axis, bin, cost)) = self.best_bin(order, &centres) {
            // Costs: one for stepping into a node, one for each triangle tested; the
            // heuristic's split cost is relative to the parent's area.
            let leaf_cost = count as f32;
            let split_cost = 1.0 + cost / bounds.half_area().max(f32::MIN_POSITIVE);
            if count <= LEAF_TRIANGLES && leaf_cost <= split_cost {
                self.nodes[index] = leaf;
                return;
            }
            let scale = BINS as f32 / extent[axis];
            mid = partition(order, |t| bin_of(self.centres[t as usize][axis], centres.min[axis], scale) <= bin);
        }
        if mid == 0 || mid == count {
            // Every centre in one place (or a heuristic with nothing to say): halve the list.
            if count <= LEAF_TRIANGLES {
                self.nodes[index] = leaf;
                return;
            }
            let axis = extent.max_position();
            let centres_of = self.centres;
            mid = count / 2;
            order.select_nth_unstable_by(mid, |x, y| centres_of[*x as usize][axis].total_cmp(&centres_of[*y as usize][axis]));
        }

        let left = self.nodes.len();
        self.nodes.push(SoftNode::leaf(Aabb::EMPTY, 0, 0));
        self.nodes.push(SoftNode::leaf(Aabb::EMPTY, 0, 0));
        self.nodes[index] = SoftNode::interior(bounds, left as u32);
        let (low, high) = order.split_at_mut(mid);
        self.split(left, low, first, depth + 1);
        self.split(left + 1, high, first + mid as u32, depth + 1);
    }

    /// The cheapest split between bins along any axis: its axis, the last bin on its left,
    /// and its cost (areas times counts, not yet divided by the parent's area).
    fn best_bin(&self, order: &[u32], centres: &Aabb) -> Option<(usize, usize, f32)> {
        let extent = centres.max - centres.min;
        let mut best: Option<(usize, usize, f32)> = None;
        for axis in 0..3 {
            if extent[axis] <= 0.0 {
                continue;
            }
            let scale = BINS as f32 / extent[axis];
            let mut bins = [(Aabb::EMPTY, 0u32); BINS];
            for &t in order {
                let b = bin_of(self.centres[t as usize][axis], centres.min[axis], scale);
                bins[b].0.join(&self.boxes[t as usize]);
                bins[b].1 += 1;
            }
            // Sweep from the right to know each split's right side, then from the left.
            let mut right_area = [0.0f32; BINS];
            let mut right_count = [0u32; BINS];
            let mut sweep = Aabb::EMPTY;
            let mut n = 0;
            for b in (1..BINS).rev() {
                sweep.join(&bins[b].0);
                n += bins[b].1;
                right_area[b] = sweep.half_area();
                right_count[b] = n;
            }
            let mut sweep = Aabb::EMPTY;
            let mut n = 0;
            for b in 0..BINS - 1 {
                sweep.join(&bins[b].0);
                n += bins[b].1;
                if n == 0 || right_count[b + 1] == 0 {
                    continue;
                }
                let cost = sweep.half_area() * n as f32 + right_area[b + 1] * right_count[b + 1] as f32;
                if best.is_none_or(|(_, _, c)| cost < c) {
                    best = Some((axis, b, cost));
                }
            }
        }
        best
    }
}

fn bin_of(x: f32, min: f32, scale: f32) -> usize {
    (((x - min) * scale) as usize).min(BINS - 1)
}

/// Moves the entries `left` says yes to before the rest, and says how many there are.
fn partition(order: &mut [u32], left: impl Fn(u32) -> bool) -> usize {
    let mut mid = 0;
    for i in 0..order.len() {
        if left(order[i]) {
            order.swap(i, mid);
            mid += 1;
        }
    }
    mid
}

/// Where a mesh's hierarchy lives in the packed buffers.
#[derive(Clone, Copy, Debug)]
struct BlasPlace {
    root: u32,
    first_triangle: u32,
    bounds: Aabb,
}

/// Every BLAS packed into one node buffer and one triangle buffer, and the scene's instances
/// with a TLAS over them. Add meshes with [`add_blas`](Self::add_blas), place instances with
/// [`set_instances`](Self::set_instances) (every frame things move), and upload the byte
/// arrays.
#[derive(Clone, Debug)]
pub struct SoftScene {
    /// The header, then every BLAS.
    blas_nodes: Vec<SoftNode>,
    tlas_nodes: Vec<SoftNode>,
    triangles: Vec<[f32; 4]>,
    instances: Vec<SoftInstance>,
    blases: Vec<BlasPlace>,
    /// Scratch for building the TLAS, kept to save allocating it every frame.
    scratch: Vec<(Aabb, Vec3, u32)>,
}

impl Default for SoftScene {
    fn default() -> Self {
        Self::new()
    }
}

/// Which mesh an instance is of: what [`SoftScene::add_blas`] returned.
pub type BlasId = u32;

impl SoftScene {
    pub fn new() -> Self {
        let mut scene = Self {
            blas_nodes: vec![SoftNode::interior(Aabb::EMPTY, 1)],
            tlas_nodes: Vec::new(),
            triangles: Vec::new(),
            instances: Vec::new(),
            blases: Vec::new(),
            scratch: Vec::new(),
        };
        scene.set_instances(&[]);
        scene
    }

    /// Builds a mesh's hierarchy and adds it. Adding one moves the TLAS along, so its nodes'
    /// indices change: place the instances again afterwards (until then, none are placed).
    pub fn add_blas(&mut self, positions: &[[f32; 3]], indices: &[u32]) -> BlasId {
        self.add_built(&Blas::build(positions, indices))
    }

    /// Adds a hierarchy already built (on another thread, say).
    pub fn add_built(&mut self, blas: &Blas) -> BlasId {
        let base = self.blas_nodes.len() as u32;
        let first_triangle = (self.triangles.len() / 3) as u32;
        self.blas_nodes.extend(blas.nodes.iter().map(|n| {
            let mut n = *n;
            if !n.is_leaf() {
                n.a += base;
            }
            n
        }));
        self.triangles.extend_from_slice(&blas.triangles);
        self.blases.push(BlasPlace { root: base, first_triangle, bounds: blas.bounds });
        self.set_instances(&[]);
        (self.blases.len() - 1) as BlasId
    }

    /// Places the scene's instances, each a mesh, where it is (object to world, an affine
    /// matrix) and its custom data, and builds the TLAS over them. A hit's `instance` is the
    /// index in this list.
    pub fn set_instances(&mut self, instances: &[(BlasId, Mat4, u32)]) {
        self.instances.clear();
        self.scratch.clear();
        for (i, (blas, to_world, custom)) in instances.iter().enumerate() {
            let place = self.blases[*blas as usize];
            let to_object = to_world.inverse();
            self.instances.push(SoftInstance {
                world_to_object: rows(&to_object),
                object_to_world: rows(to_world),
                root: place.root,
                first_triangle: place.first_triangle,
                custom: *custom,
                blas: *blas,
            });
            let bounds = place.bounds.transformed(to_world);
            if !bounds.is_empty() {
                self.scratch.push((bounds, bounds.centre(), i as u32));
            }
        }
        let base = self.blas_nodes.len() as u32;
        self.blas_nodes[0].a = base;
        self.tlas_nodes.clear();
        if self.scratch.is_empty() {
            // A root whose two children are nowhere, so no ray goes further.
            self.tlas_nodes.push(SoftNode::interior(Aabb::EMPTY, base + 1));
            self.tlas_nodes.push(SoftNode::leaf(Aabb::EMPTY, 0, 1));
            self.tlas_nodes.push(SoftNode::leaf(Aabb::EMPTY, 0, 1));
            return;
        }
        self.tlas_nodes.reserve(self.scratch.len() * 2);
        self.tlas_nodes.push(SoftNode::leaf(Aabb::EMPTY, 0, 0));
        let mut items = std::mem::take(&mut self.scratch);
        median_split(&mut self.tlas_nodes, base, 0, &mut items);
        self.scratch = items;
    }

    /// The node buffer, whole: header, BLASes, TLAS.
    pub fn node_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity((self.blas_nodes.len() + self.tlas_nodes.len()) * 32);
        bytes.extend_from_slice(bytemuck::cast_slice(&self.blas_nodes));
        bytes.extend_from_slice(bytemuck::cast_slice(&self.tlas_nodes));
        bytes
    }

    /// How long the node buffer is, in bytes.
    pub fn node_byte_len(&self) -> usize {
        self.node_count() * std::mem::size_of::<SoftNode>()
    }

    /// The node buffer's header, its first node: what it says of where the TLAS begins is
    /// all that changes in it when instances move.
    pub fn header_bytes(&self) -> &[u8] {
        bytemuck::bytes_of(&self.blas_nodes[0])
    }

    /// Where the TLAS's nodes start in the node buffer, in bytes: after moving instances
    /// (but adding no meshes), only [`tlas_bytes`](Self::tlas_bytes) need be written there.
    pub fn tlas_byte_offset(&self) -> u64 {
        (self.blas_nodes.len() * std::mem::size_of::<SoftNode>()) as u64
    }

    pub fn tlas_bytes(&self) -> &[u8] {
        bytemuck::cast_slice(&self.tlas_nodes)
    }

    pub fn triangle_bytes(&self) -> &[u8] {
        bytemuck::cast_slice(&self.triangles)
    }

    pub fn instance_bytes(&self) -> &[u8] {
        bytemuck::cast_slice(&self.instances)
    }

    pub fn node_count(&self) -> usize {
        self.blas_nodes.len() + self.tlas_nodes.len()
    }

    pub fn instances(&self) -> &[SoftInstance] {
        &self.instances
    }

    fn node(&self, i: u32) -> SoftNode {
        let i = i as usize;
        if i < self.blas_nodes.len() { self.blas_nodes[i] } else { self.tlas_nodes[i - self.blas_nodes.len()] }
    }

    fn tri(&self, i: u32) -> [Vec3; 3] {
        let i = i as usize * 3;
        [Vec3::from_slice(&self.triangles[i]), Vec3::from_slice(&self.triangles[i + 1]), Vec3::from_slice(&self.triangles[i + 2])]
    }

    fn original_index(&self, i: u32) -> u32 {
        self.triangles[i as usize * 3][3].to_bits()
    }

    /// Traces a ray as the shader does: the nearest hit with `tmin <= t < tmax`, or with
    /// `any_hit`, the first found. Triangles are hit from either side.
    pub fn trace(&self, origin: Vec3, dir: Vec3, tmin: f32, tmax: f32, any_hit: bool) -> Option<SoftHit> {
        let mut stack = [0u32; STACK];
        let mut sp = 0usize;
        let mut node = self.blas_nodes[0].a;
        let world_dir = dir;
        let world_inv = inverse_dir(dir);
        let (mut o, mut d, mut inv) = (origin, world_dir, world_inv);
        let mut in_blas = false;
        let mut floor = 0usize;
        let mut inst = 0u32;
        let mut best = tmax;
        let mut found: Option<SoftHit> = None;
        loop {
            let n = self.node(node);
            let mut next = None;
            if !n.is_leaf() {
                let l = self.node(n.a);
                let r = self.node(n.a + 1);
                let tl = slab(&l, o, inv, tmin, best);
                let tr = slab(&r, o, inv, tmin, best);
                if tl < NO_HIT && tr < NO_HIT {
                    let (near, far) = if tl <= tr { (n.a, n.a + 1) } else { (n.a + 1, n.a) };
                    if sp < STACK {
                        stack[sp] = far;
                        sp += 1;
                    }
                    next = Some(near);
                } else if tl < NO_HIT {
                    next = Some(n.a);
                } else if tr < NO_HIT {
                    next = Some(n.a + 1);
                }
            } else if in_blas {
                let first = self.instances[inst as usize].first_triangle + n.a;
                for k in first..first + n.b {
                    let [v0, e1, e2] = self.tri(k);
                    if let Some((t, u, v)) = triangle(o, d, v0, e1, e2, tmin, best) {
                        best = t;
                        let instance = &self.instances[inst as usize];
                        found = Some(SoftHit { t, barycentrics: [u, v], primitive_index: self.original_index(k), instance: inst, custom: instance.custom });
                        if any_hit {
                            return found;
                        }
                    }
                }
            } else {
                // A TLAS leaf: one instance. Carry the ray into its space and go down its BLAS.
                inst = n.a;
                let m = &self.instances[inst as usize].world_to_object;
                o = Vec3::new(affine(m[0], origin, 1.0), affine(m[1], origin, 1.0), affine(m[2], origin, 1.0));
                d = Vec3::new(affine(m[0], world_dir, 0.0), affine(m[1], world_dir, 0.0), affine(m[2], world_dir, 0.0));
                inv = inverse_dir(d);
                in_blas = true;
                floor = sp;
                next = Some(self.instances[inst as usize].root);
            }
            if let Some(next) = next {
                node = next;
                continue;
            }
            if in_blas && sp == floor {
                in_blas = false;
                (o, d, inv) = (origin, world_dir, world_inv);
            }
            if sp == 0 {
                break;
            }
            sp -= 1;
            node = stack[sp];
        }
        found
    }
}

/// The traversal stack's size, shared by both levels; the shader's is the same.
const STACK: usize = 64;

fn rows(m: &Mat4) -> [[f32; 4]; 3] {
    let r = m.transpose();
    [r.x_axis.to_array(), r.y_axis.to_array(), r.z_axis.to_array()]
}

fn affine(row: [f32; 4], p: Vec3, w: f32) -> f32 {
    row[0] * p.x + row[1] * p.y + row[2] * p.z + row[3] * w
}

fn inverse_dir(d: Vec3) -> Vec3 {
    let safe = |x: f32| if x.abs() < TINY { if x < 0.0 { -TINY } else { TINY } } else { x };
    Vec3::new(1.0 / safe(d.x), 1.0 / safe(d.y), 1.0 / safe(d.z))
}

/// Where a ray enters a node's box within `[tmin, tmax]`, or [`NO_HIT`].
fn slab(n: &SoftNode, o: Vec3, inv: Vec3, tmin: f32, tmax: f32) -> f32 {
    let t0 = (Vec3::from(n.min) - o) * inv;
    let t1 = (Vec3::from(n.max) - o) * inv;
    let lo = t0.min(t1);
    let hi = t0.max(t1);
    let near = lo.x.max(lo.y).max(lo.z.max(tmin));
    let far = hi.x.min(hi.y).min(hi.z) * SLAB_SLACK;
    let far = far.min(tmax);
    if near <= far { near } else { NO_HIT }
}

/// Möller–Trumbore, from either side: the distance and the second and third vertices'
/// weights, for a hit with `tmin <= t < tmax`.
fn triangle(o: Vec3, d: Vec3, v0: Vec3, e1: Vec3, e2: Vec3, tmin: f32, tmax: f32) -> Option<(f32, f32, f32)> {
    let p = d.cross(e2);
    let det = e1.dot(p);
    if det.abs() < 1e-25 {
        return None;
    }
    let inv_det = 1.0 / det;
    let s = o - v0;
    let u = s.dot(p) * inv_det;
    if !(0.0..=1.0).contains(&u) {
        return None;
    }
    let q = s.cross(e1);
    let v = d.dot(q) * inv_det;
    if v < 0.0 || u + v > 1.0 {
        return None;
    }
    let t = e2.dot(q) * inv_det;
    (t >= tmin && t < tmax).then_some((t, u, v))
}

/// Builds the TLAS below node `index` (counted among the TLAS's own nodes, which start at
/// `base` in the whole buffer), one instance a leaf, halving at the median centre along the
/// longest side.
fn median_split(nodes: &mut Vec<SoftNode>, base: u32, index: usize, items: &mut [(Aabb, Vec3, u32)]) {
    let mut bounds = Aabb::EMPTY;
    let mut centres = Aabb::EMPTY;
    for (b, c, _) in items.iter() {
        bounds.join(b);
        centres.grow(*c);
    }
    if items.len() == 1 {
        nodes[index] = SoftNode::leaf(bounds, items[0].2, 1);
        return;
    }
    let axis = (centres.max - centres.min).max_position();
    let mid = items.len() / 2;
    items.select_nth_unstable_by(mid, |x, y| x.1[axis].total_cmp(&y.1[axis]));
    let left = nodes.len();
    nodes.push(SoftNode::leaf(Aabb::EMPTY, 0, 0));
    nodes.push(SoftNode::leaf(Aabb::EMPTY, 0, 0));
    nodes[index] = SoftNode::interior(bounds, base + left as u32);
    let (low, high) = items.split_at_mut(mid);
    median_split(nodes, base, left, low);
    median_split(nodes, base, left + 1, high);
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Quat;

    /// A small, steady source of numbers (PCG), so failures repeat.
    struct Dice(u64);

    impl Dice {
        fn next(&mut self) -> u32 {
            self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            let x = (((self.0 >> 18) ^ self.0) >> 27) as u32;
            x.rotate_right((self.0 >> 59) as u32)
        }

        fn unit(&mut self) -> f32 {
            (self.next() >> 8) as f32 / (1u32 << 24) as f32
        }

        fn range(&mut self, lo: f32, hi: f32) -> f32 {
            lo + (hi - lo) * self.unit()
        }

        fn vec(&mut self, lo: f32, hi: f32) -> Vec3 {
            Vec3::new(self.range(lo, hi), self.range(lo, hi), self.range(lo, hi))
        }

        fn dir(&mut self) -> Vec3 {
            loop {
                let v = self.vec(-1.0, 1.0);
                if v.length_squared() > 0.01 && v.length_squared() <= 1.0 {
                    return v.normalize();
                }
            }
        }
    }

    /// Small triangles scattered through a box.
    fn soup(dice: &mut Dice, count: usize, size: f32) -> (Vec<[f32; 3]>, Vec<u32>) {
        let mut positions = Vec::new();
        for _ in 0..count {
            let c = dice.vec(-size, size);
            for _ in 0..3 {
                positions.push((c + dice.vec(-0.6, 0.6)).to_array());
            }
        }
        let indices = (0..positions.len() as u32).collect();
        (positions, indices)
    }

    /// A sphere of latitude and longitude, shared vertices.
    fn sphere(rings: u32, segments: u32) -> (Vec<[f32; 3]>, Vec<u32>) {
        let mut positions = Vec::new();
        for i in 0..=rings {
            let theta = std::f32::consts::PI * i as f32 / rings as f32;
            for j in 0..segments {
                let phi = std::f32::consts::TAU * j as f32 / segments as f32;
                positions.push([theta.sin() * phi.cos(), theta.cos(), theta.sin() * phi.sin()]);
            }
        }
        let mut indices = Vec::new();
        for i in 0..rings {
            for j in 0..segments {
                let a = i * segments + j;
                let b = i * segments + (j + 1) % segments;
                let c = a + segments;
                let d = b + segments;
                indices.extend_from_slice(&[a, c, b, b, c, d]);
            }
        }
        (positions, indices)
    }

    /// A flat grid in y = 0, two triangles a square.
    fn grid(n: u32, size: f32) -> (Vec<[f32; 3]>, Vec<u32>) {
        let mut positions = Vec::new();
        for i in 0..=n {
            for j in 0..=n {
                positions.push([size * (i as f32 / n as f32 - 0.5), 0.0, size * (j as f32 / n as f32 - 0.5)]);
            }
        }
        let mut indices = Vec::new();
        for i in 0..n {
            for j in 0..n {
                let a = i * (n + 1) + j;
                indices.extend_from_slice(&[a, a + 1, a + n + 1, a + 1, a + n + 2, a + n + 1]);
            }
        }
        (positions, indices)
    }

    /// Tests every triangle of every instance, carrying the ray into each instance's space
    /// exactly as the traversal does.
    fn brute(scene: &SoftScene, origin: Vec3, dir: Vec3, tmin: f32, tmax: f32) -> Option<SoftHit> {
        let mut best = tmax;
        let mut found = None;
        for (i, inst) in scene.instances.iter().enumerate() {
            let m = &inst.world_to_object;
            let o = Vec3::new(affine(m[0], origin, 1.0), affine(m[1], origin, 1.0), affine(m[2], origin, 1.0));
            let d = Vec3::new(affine(m[0], dir, 0.0), affine(m[1], dir, 0.0), affine(m[2], dir, 0.0));
            let end = scene.blases.get(inst.blas as usize + 1).map_or(scene.triangles.len() as u32 / 3, |b| b.first_triangle);
            for k in inst.first_triangle..end {
                let [v0, e1, e2] = scene.tri(k);
                if let Some((t, u, v)) = triangle(o, d, v0, e1, e2, tmin, best) {
                    best = t;
                    found = Some(SoftHit { t, barycentrics: [u, v], primitive_index: scene.original_index(k), instance: i as u32, custom: inst.custom });
                }
            }
        }
        found
    }

    /// The distance at which a ray hits one triangle of one instance, if it does.
    fn hit_at(scene: &SoftScene, hit: &SoftHit, origin: Vec3, dir: Vec3) -> Option<f32> {
        let inst = &scene.instances[hit.instance as usize];
        let m = &inst.world_to_object;
        let o = Vec3::new(affine(m[0], origin, 1.0), affine(m[1], origin, 1.0), affine(m[2], origin, 1.0));
        let d = Vec3::new(affine(m[0], dir, 0.0), affine(m[1], dir, 0.0), affine(m[2], dir, 0.0));
        let end = scene.blases.get(inst.blas as usize + 1).map_or(scene.triangles.len() as u32 / 3, |b| b.first_triangle);
        (inst.first_triangle..end)
            .find(|k| scene.original_index(*k) == hit.primitive_index)
            .and_then(|k| {
                let [v0, e1, e2] = scene.tri(k);
                triangle(o, d, v0, e1, e2, 0.0, f32::MAX).map(|h| h.0)
            })
    }

    /// Checks that a found hit is the brute force's, or one just as near (a tie, where rays
    /// meet an edge two triangles share).
    fn same_nearest(scene: &SoftScene, got: Option<SoftHit>, want: Option<SoftHit>, origin: Vec3, dir: Vec3, tolerance: f32) -> bool {
        match (got, want) {
            (None, None) => true,
            (Some(g), Some(w)) => {
                if (g.t - w.t).abs() > tolerance * (1.0 + w.t) {
                    return false;
                }
                if (g.instance, g.primitive_index) == (w.instance, w.primitive_index) {
                    return (g.barycentrics[0] - w.barycentrics[0]).abs() < 1e-3 && (g.barycentrics[1] - w.barycentrics[1]).abs() < 1e-3 && g.custom == w.custom;
                }
                hit_at(scene, &g, origin, dir).is_some_and(|t| (t - w.t).abs() <= tolerance * (1.0 + w.t))
            }
            _ => false,
        }
    }

    /// Rays from all over the scene's box, in all directions, some starting a little along.
    fn rays(dice: &mut Dice, count: usize, size: f32) -> Vec<(Vec3, Vec3, f32, f32)> {
        (0..count)
            .map(|i| {
                let tmin = if i % 3 == 0 { dice.range(0.0, 2.0) } else { 0.0 };
                let tmax = if i % 5 == 0 { dice.range(1.0, size) } else { 1.0e6 };
                (dice.vec(-size * 1.2, size * 1.2), dice.dir(), tmin, tmax)
            })
            .collect()
    }

    fn mixed_scene(dice: &mut Dice) -> SoftScene {
        let mut scene = SoftScene::new();
        let (p, i) = soup(dice, 400, 3.0);
        let soup_id = scene.add_blas(&p, &i);
        let (p, i) = sphere(16, 24);
        let ball = scene.add_blas(&p, &i);
        let (p, i) = grid(8, 2.0);
        let floor = scene.add_blas(&p, &i);
        let mut instances = vec![(floor, Mat4::from_scale(Vec3::new(20.0, 1.0, 20.0)) * Mat4::from_translation(Vec3::new(0.0, -8.0, 0.0)), 7)];
        for k in 0..60u32 {
            let rotation = Quat::from_axis_angle(dice.dir(), dice.range(0.0, std::f32::consts::TAU));
            let scale = Vec3::new(dice.range(0.3, 2.0), dice.range(0.3, 2.0), dice.range(0.3, 2.0));
            let at = dice.vec(-15.0, 15.0);
            let blas = [soup_id, ball, floor][k as usize % 3];
            instances.push((blas, Mat4::from_scale_rotation_translation(scale, rotation, at), 100 + k));
        }
        scene.set_instances(&instances);
        scene
    }

    #[test]
    fn soft_bvh_leaves_hold_every_triangle_once_inside_boxes_that_hold_them() {
        let mut dice = Dice(1);
        let (p, i) = soup(&mut dice, 3000, 10.0);
        let blas = Blas::build(&p, &i);
        let mut seen = vec![0u32; 3000];
        let mut covered = vec![false; 3000];
        for n in &blas.nodes {
            if n.is_leaf() {
                assert!(n.b as usize <= LEAF_TRIANGLES, "a leaf of {}", n.b);
                for k in n.a..n.a + n.b {
                    covered[k as usize] = true;
                    let original = blas.triangles[k as usize * 3][3].to_bits() as usize;
                    seen[original] += 1;
                    let v0 = Vec3::from_slice(&blas.triangles[k as usize * 3]);
                    for v in [v0, v0 + Vec3::from_slice(&blas.triangles[k as usize * 3 + 1]), v0 + Vec3::from_slice(&blas.triangles[k as usize * 3 + 2])] {
                        for axis in 0..3 {
                            assert!(v[axis] >= n.min[axis] - 1e-4 && v[axis] <= n.max[axis] + 1e-4);
                        }
                    }
                }
            } else {
                for child in [blas.nodes[n.a as usize], blas.nodes[n.a as usize + 1]] {
                    for axis in 0..3 {
                        assert!(child.min[axis] >= n.min[axis] && child.max[axis] <= n.max[axis]);
                    }
                }
            }
        }
        assert!(seen.iter().all(|s| *s == 1));
        assert!(covered.iter().all(|c| *c));
        assert!(blas.depth() <= MAX_BLAS_DEPTH);
        println!("3000 triangles: {} nodes, {} deep", blas.nodes.len(), blas.depth());
    }

    #[test]
    fn soft_bvh_nearest_hits_in_a_triangle_soup_are_the_brute_forces() {
        let mut dice = Dice(2);
        let mut scene = SoftScene::new();
        let (p, i) = soup(&mut dice, 2000, 10.0);
        let id = scene.add_blas(&p, &i);
        scene.set_instances(&[(id, Mat4::IDENTITY, 5)]);
        let mut hits = 0;
        for (o, d, tmin, tmax) in rays(&mut dice, 3000, 10.0) {
            let got = scene.trace(o, d, tmin, tmax, false);
            let want = brute(&scene, o, d, tmin, tmax);
            assert!(same_nearest(&scene, got, want, o, d, 0.0), "{o} {d}: {got:?} vs {want:?}");
            assert_eq!(scene.trace(o, d, tmin, tmax, true).is_some(), want.is_some());
            hits += want.is_some() as u32;
        }
        assert!(hits > 300, "only {hits} rays hit");
    }

    #[test]
    fn soft_bvh_nearest_hits_among_turned_and_stretched_instances_are_the_brute_forces() {
        let mut dice = Dice(3);
        let scene = mixed_scene(&mut dice);
        let mut hits = 0;
        for (o, d, tmin, tmax) in rays(&mut dice, 3000, 15.0) {
            let got = scene.trace(o, d, tmin, tmax, false);
            let want = brute(&scene, o, d, tmin, tmax);
            assert!(same_nearest(&scene, got, want, o, d, 0.0), "{o} {d}: {got:?} vs {want:?}");
            let any = scene.trace(o, d, tmin, tmax, true);
            assert_eq!(any.is_some(), want.is_some());
            if let Some(any) = any {
                assert!(any.t >= tmin && any.t < tmax);
                assert!(hit_at(&scene, &any, o, d).is_some());
            }
            hits += want.is_some() as u32;
        }
        assert!(hits > 1000, "only {hits} rays hit");
    }

    #[test]
    fn soft_bvh_hits_report_the_original_triangle_and_hardware_barycentrics() {
        // One triangle, given second among two, the first far off.
        let positions = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [50.0, 50.0, 50.0], [51.0, 50.0, 50.0], [50.0, 51.0, 50.0]];
        let mut scene = SoftScene::new();
        let id = scene.add_blas(&positions, &[3, 4, 5, 0, 1, 2]);
        scene.set_instances(&[(id, Mat4::from_translation(Vec3::new(0.0, 0.0, 2.0)), 9)]);
        // Towards the point a + 0.25 (b - a) + 0.5 (c - a), from both sides.
        for (z, dz, t) in [(5.0, -1.0, 3.0), (-5.0, 1.0, 7.0)] {
            let hit = scene.trace(Vec3::new(0.25, 0.5, z), Vec3::new(0.0, 0.0, dz), 0.0, 100.0, false).expect("a hit");
            assert_eq!(hit.primitive_index, 1);
            assert_eq!(hit.custom, 9);
            assert!((hit.t - t).abs() < 1e-5 && (hit.barycentrics[0] - 0.25).abs() < 1e-6 && (hit.barycentrics[1] - 0.5).abs() < 1e-6, "{hit:?}");
        }
        // Not beyond tmax, nor before tmin.
        assert!(scene.trace(Vec3::new(0.25, 0.5, 5.0), Vec3::NEG_Z, 0.0, 2.9, false).is_none());
        assert!(scene.trace(Vec3::new(0.25, 0.5, 5.0), Vec3::NEG_Z, 3.1, 100.0, false).is_none());
    }

    #[test]
    fn soft_bvh_an_empty_scene_and_a_scene_of_one_are_traced() {
        let mut scene = SoftScene::new();
        assert!(scene.trace(Vec3::ZERO, Vec3::X, 0.0, 1e6, false).is_none());
        let (p, i) = sphere(4, 6);
        let id = scene.add_blas(&p, &i);
        assert!(scene.trace(Vec3::new(-5.0, 0.0, 0.0), Vec3::X, 0.0, 1e6, false).is_none());
        scene.set_instances(&[(id, Mat4::IDENTITY, 0)]);
        let hit = scene.trace(Vec3::new(-5.0, 0.01, 0.02), Vec3::X, 0.0, 1e6, false).expect("the ball");
        assert!((hit.t - 4.0).abs() < 0.1);
        let empty = scene.add_blas(&[], &[]);
        scene.set_instances(&[(empty, Mat4::IDENTITY, 0), (id, Mat4::IDENTITY, 1)]);
        assert_eq!(scene.trace(Vec3::new(-5.0, 0.01, 0.02), Vec3::X, 0.0, 1e6, false).map(|h| h.instance), Some(1));
    }

    #[test]
    fn soft_bvh_rebuilding_the_top_level_for_thousands_of_instances_is_quick() {
        let mut dice = Dice(4);
        let mut scene = SoftScene::new();
        let (p, i) = sphere(8, 12);
        let id = scene.add_blas(&p, &i);
        let instances: Vec<_> = (0..4000u32).map(|k| (id, Mat4::from_translation(dice.vec(-200.0, 200.0)), k)).collect();
        scene.set_instances(&instances);
        let start = std::time::Instant::now();
        for _ in 0..10 {
            scene.set_instances(&instances);
        }
        let each = start.elapsed() / 10;
        let build = if cfg!(debug_assertions) { "debug" } else { "release" };
        println!("TLAS over 4000 instances: {each:?} a build ({} nodes, {build} build)", scene.tlas_nodes.len());
        assert_eq!(scene.tlas_nodes.len(), 4000 * 2 - 1);
        for (o, d, tmin, tmax) in rays(&mut dice, 300, 200.0) {
            assert!(same_nearest(&scene, scene.trace(o, d, tmin, tmax, false), brute(&scene, o, d, tmin, tmax), o, d, 0.0));
        }
    }

    // ---- On the card ---------------------------------------------------------------------

    #[repr(C)]
    #[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
    struct GpuRay {
        origin: [f32; 3],
        tmin: f32,
        dir: [f32; 3],
        tmax: f32,
    }

    #[repr(C)]
    #[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
    struct GpuHit {
        t: f32,
        u: f32,
        v: f32,
        primitive: u32,
        instance: u32,
        custom: u32,
        hit: u32,
        any: u32,
    }

    const WRAPPER: &str = r#"
struct Ray { origin: vec3<f32>, tmin: f32, dir: vec3<f32>, tmax: f32 };
struct Out { t: f32, u: f32, v: f32, primitive: u32, instance: u32, custom: u32, hit: u32, any: u32 };
@group(0) @binding(0) var<storage, read> rays: array<Ray>;
@group(0) @binding(1) var<storage, read_write> out: array<Out>;

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x;
    if i >= arrayLength(&rays) {
        return;
    }
    let ray = rays[i];
    let h = soft_trace(ray.origin, ray.dir, ray.tmin, ray.tmax, false);
    let a = soft_trace(ray.origin, ray.dir, ray.tmin, ray.tmax, true);
    out[i] = Out(h.t, h.barycentrics.x, h.barycentrics.y, h.primitive_index, h.instance, h.custom, select(0u, 1u, h.hit), select(0u, 1u, a.hit));
}
"#;

    /// Traces rays on the card through `soft_bvh.wgsl`; also says how long the dispatch took.
    fn trace_on_card(device: &wgpu::Device, queue: &wgpu::Queue, scene: &SoftScene, rays: &[GpuRay]) -> (Vec<GpuHit>, std::time::Duration) {
        use wgpu::util::DeviceExt;
        let source = format!("{}\n{}", crate::shader!("soft_bvh.wgsl").embedded, WRAPPER);
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("soft bvh test"), source: wgpu::ShaderSource::Wgsl(source.into()) });
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("soft bvh test"),
            layout: None,
            module: &module,
            entry_point: Some("main"),
            compilation_options: Default::default(),
            cache: None,
        });
        let storage = |label: &str, bytes: &[u8]| {
            // A buffer can't be empty: a scene with no triangles still gets one.
            let bytes = if bytes.is_empty() { &[0u8; 48][..] } else { bytes };
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some(label), contents: bytes, usage: wgpu::BufferUsages::STORAGE })
        };
        let nodes = storage("soft nodes", &scene.node_bytes());
        let triangles = storage("soft triangles", scene.triangle_bytes());
        let instances = storage("soft instances", scene.instance_bytes());
        let ray_buffer = storage("rays", bytemuck::cast_slice(rays));
        let size = (rays.len() * std::mem::size_of::<GpuHit>()) as u64;
        let out = device.create_buffer(&wgpu::BufferDescriptor { label: Some("hits"), size, usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC, mapped_at_creation: false });
        let read = device.create_buffer(&wgpu::BufferDescriptor { label: Some("hits read"), size, usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ, mapped_at_creation: false });
        let layout = pipeline.get_bind_group_layout(0);
        fn entry(binding: u32, buffer: &wgpu::Buffer) -> wgpu::BindGroupEntry<'_> {
            wgpu::BindGroupEntry { binding, resource: buffer.as_entire_binding() }
        }
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("soft bvh test"),
            layout: &layout,
            entries: &[entry(0, &ray_buffer), entry(1, &out), entry(5, &nodes), entry(18, &triangles), entry(23, &instances)],
        });
        let dispatch = |copy: bool| {
            let mut encoder = device.create_command_encoder(&Default::default());
            {
                let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor { label: None, timestamp_writes: None });
                pass.set_pipeline(&pipeline);
                pass.set_bind_group(0, &bind, &[]);
                pass.dispatch_workgroups((rays.len() as u32).div_ceil(64), 1, 1);
            }
            if copy {
                encoder.copy_buffer_to_buffer(&out, 0, &read, 0, size);
            }
            queue.submit([encoder.finish()]);
            device.poll(wgpu::PollType::wait_indefinitely()).expect("the card answers");
        };
        // Once to warm up (compiling the pipeline), once timed.
        dispatch(false);
        let start = std::time::Instant::now();
        dispatch(true);
        let took = start.elapsed();
        read.slice(..).map_async(wgpu::MapMode::Read, |_| {});
        device.poll(wgpu::PollType::wait_indefinitely()).expect("the card answers");
        let hits = bytemuck::cast_slice(&read.slice(..).get_mapped_range().expect("mapped")).to_vec();
        (hits, took)
    }

    fn to_gpu(rays: &[(Vec3, Vec3, f32, f32)]) -> Vec<GpuRay> {
        rays.iter().map(|(o, d, tmin, tmax)| GpuRay { origin: o.to_array(), tmin: *tmin, dir: d.to_array(), tmax: *tmax }).collect()
    }

    #[test]
    fn soft_bvh_the_shader_finds_what_the_cpu_traversal_finds() {
        let Some((device, queue)) = super::super::gpu::card() else {
            return;
        };
        let mut dice = Dice(5);
        let scene = mixed_scene(&mut dice);
        let rays = rays(&mut dice, 4096, 15.0);
        let (hits, _) = trace_on_card(&device, &queue, &scene, &to_gpu(&rays));
        let mut differ = 0;
        let mut hit_count = 0;
        for ((o, d, tmin, tmax), g) in rays.iter().zip(&hits) {
            let want = scene.trace(*o, *d, *tmin, *tmax, false);
            let got = (g.hit != 0).then_some(SoftHit { t: g.t, barycentrics: [g.u, g.v], primitive_index: g.primitive, instance: g.instance, custom: g.custom });
            if !same_nearest(&scene, got, want, *o, *d, 1e-4) {
                differ += 1;
                if differ <= 5 {
                    println!("differs: {o} {d} [{tmin}, {tmax}]: card {got:?}, cpu {want:?}");
                }
            }
            if (g.any != 0) != want.is_some() {
                differ += 1;
            }
            hit_count += want.is_some() as u32;
        }
        println!("{hit_count} of {} rays hit; {differ} differ", rays.len());
        assert!(hit_count > 1000);
        // The card may round a grazing ray at a shared edge the other way: allow a very few.
        assert!(differ <= rays.len() / 1000, "{differ} of {} rays differ", rays.len());
    }

    #[test]
    fn soft_bvh_throughput_on_the_card() {
        let Some((device, queue)) = super::super::gpu::card() else {
            return;
        };
        let mut dice = Dice(6);
        let mut scene = SoftScene::new();
        let (p, i) = sphere(48, 64);
        let ball = scene.add_blas(&p, &i);
        let (p, i) = grid(64, 2.0);
        let floor = scene.add_blas(&p, &i);
        let mut instances = vec![(floor, Mat4::from_scale(Vec3::new(100.0, 1.0, 100.0)), 0)];
        for k in 0..300u32 {
            let at = Vec3::new(dice.range(-45.0, 45.0), dice.range(0.5, 6.0), dice.range(-45.0, 45.0));
            instances.push((ball, Mat4::from_scale_rotation_translation(Vec3::splat(dice.range(0.3, 2.0)), Quat::IDENTITY, at), k + 1));
        }
        scene.set_instances(&instances);
        let triangles = scene.triangle_bytes().len() / 48;
        // Rays from just above the floor in all directions of the upper half, as probes'
        // and occlusion's are.
        let rays: Vec<_> = (0..1u32 << 16)
            .map(|_| {
                let mut d = dice.dir();
                d.y = d.y.abs();
                (Vec3::new(dice.range(-50.0, 50.0), 0.05, dice.range(-50.0, 50.0)), d, 0.0, 1.0e4)
            })
            .collect();
        let (hits, took) = trace_on_card(&device, &queue, &scene, &to_gpu(&rays));
        let hit = hits.iter().filter(|h| h.hit != 0).count();
        // Each thread traces twice: the nearest hit and any hit.
        println!(
            "soft BVH on the card: {} rays (nearest + any) through {} instances of {} distinct triangles ({} nodes) in {:?}: {:.2} M rays/s; {hit} hit",
            rays.len() * 2,
            instances.len(),
            triangles,
            scene.node_count(),
            took,
            (rays.len() * 2) as f64 / took.as_secs_f64() / 1e6
        );
    }
}
