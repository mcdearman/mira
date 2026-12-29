//! Meshes kept together on the card.
//!
//! A mesh with buffers of its own makes every draw of it set them first: a draw for each mesh
//! is then four commands, and a phone's driver pays for each. Here meshes that are drawn as
//! they are (not posed by skinning each frame) share a few large buffers, pages, each a
//! vertex buffer and an index buffer. A pass binds a page once, and each draw of a mesh in it
//! is one command: its run of indices, with where its vertices begin.
//!
//! A mesh's indices are kept as they are, counted from its own first vertex, and the draw adds
//! where that vertex sits in the page.

use std::ops::Range;

use wgpu::util::DeviceExt;

use super::{gpu::Gpu, mesh::Vertex};

/// Where free room is in one of a page's buffers, in elements: runs kept in order and joined
/// where they meet, taken from the first that is long enough.
#[derive(Debug)]
pub(crate) struct Room {
    free: Vec<Range<u32>>,
    size: u32,
}

impl Room {
    pub fn new(size: u32) -> Self {
        let mut free = Vec::new();
        if size > 0 {
            free.push(0..size);
        }
        Self { free, size }
    }

    /// Takes `len` elements, if a free run has them.
    pub fn take(&mut self, len: u32) -> Option<u32> {
        if len == 0 {
            return Some(0);
        }
        let at = self.free.iter().position(|run| run.end - run.start >= len)?;
        let start = self.free[at].start;
        self.free[at].start += len;
        if self.free[at].is_empty() {
            self.free.remove(at);
        }
        Some(start)
    }

    /// Gives back what was taken at `start`.
    pub fn give(&mut self, start: u32, len: u32) {
        if len == 0 {
            return;
        }
        let run = start..start + len;
        debug_assert!(run.end <= self.size);
        let at = self.free.partition_point(|free| free.start < run.start);
        debug_assert!(at == 0 || self.free[at - 1].end <= run.start, "given back twice");
        debug_assert!(at == self.free.len() || run.end <= self.free[at].start, "given back twice");
        let joins_before = at > 0 && self.free[at - 1].end == run.start;
        let joins_after = at < self.free.len() && self.free[at].start == run.end;
        match (joins_before, joins_after) {
            (true, true) => {
                self.free[at - 1].end = self.free[at].end;
                self.free.remove(at);
            }
            (true, false) => self.free[at - 1].end = run.end,
            (false, true) => self.free[at].start = run.start,
            (false, false) => self.free.insert(at, run),
        }
    }

    /// Whether nothing is taken.
    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        self.free.len() == 1 && self.free[0] == (0..self.size) || self.size == 0
    }
}

/// One page: a vertex buffer and an index buffer, and the room left in each.
pub(crate) struct Page {
    pub vertices: wgpu::Buffer,
    pub indices: wgpu::Buffer,
    vertex_room: Room,
    index_room: Room,
}

/// Where a mesh is in the pool.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Place {
    pub page: u32,
    pub first_vertex: u32,
    pub vertex_count: u32,
    pub first_index: u32,
    /// The indices drawn, and the room taken for them, which a mesh written again in place
    /// with fewer keeps.
    pub index_count: u32,
    pub indices_taken: u32,
}

/// The pages, and how large the largest is made.
pub(crate) struct MeshPool {
    pages: Vec<Page>,
    /// The most bytes a page's buffer has.
    largest: u64,
}

/// The bytes of the first page's buffers. Each page after it is twice the one before, up to
/// the largest, so that a small scene keeps little on the card and a large one few pages.
const FIRST: u64 = 4 << 20;

impl MeshPool {
    /// Pages are made as large as the card allows up to a limit, so that a phone's card,
    /// which may cap a buffer low, still takes them.
    pub fn new(gpu: &Gpu) -> Self {
        const MOST: u64 = 64 << 20;
        Self { pages: Vec::new(), largest: gpu.device.limits().max_buffer_size.min(MOST) }
    }

    /// How many vertices and indices the page made after `pages` others holds.
    fn page_size(&self, pages: usize) -> (u32, u32) {
        let bytes = (FIRST << pages.min(16)).min(self.largest);
        ((bytes / std::mem::size_of::<Vertex>() as u64) as u32, (bytes / 4) as u32)
    }

    pub fn page(&self, page: u32) -> &Page {
        &self.pages[page as usize]
    }

    /// Puts a mesh in, or answers none where it is larger than a page.
    pub fn put(&mut self, gpu: &Gpu, vertices: &[Vertex], indices: &[u32]) -> Option<Place> {
        let (vertex_count, index_count) = (u32::try_from(vertices.len()).ok()?, u32::try_from(indices.len()).ok()?);
        let (most_vertices, most_indices) = self.page_size(usize::MAX);
        if vertex_count > most_vertices || index_count > most_indices || vertex_count == 0 || index_count == 0 {
            return None;
        }
        let (page, first_vertex, first_index) = self.room_for(gpu, vertex_count, index_count);
        let place = Place { page, first_vertex, vertex_count, first_index, index_count, indices_taken: index_count };
        self.write(gpu, place, vertices, indices);
        Some(place)
    }

    /// Writes a mesh's new contents where it is, if they fit there.
    pub fn rewrite(&self, gpu: &Gpu, place: Place, vertices: &[Vertex], indices: &[u32]) -> Option<Place> {
        if vertices.len() as u64 > place.vertex_count as u64 || indices.len() as u64 > place.indices_taken as u64 || indices.is_empty() {
            return None;
        }
        let place = Place { vertex_count: place.vertex_count, index_count: indices.len() as u32, ..place };
        self.write(gpu, place, vertices, indices);
        Some(place)
    }

    /// Gives back what a mesh held.
    pub fn give(&mut self, place: Place) {
        let page = &mut self.pages[place.page as usize];
        page.vertex_room.give(place.first_vertex, place.vertex_count);
        page.index_room.give(place.first_index, place.indices_taken);
    }

    fn write(&self, gpu: &Gpu, place: Place, vertices: &[Vertex], indices: &[u32]) {
        let page = &self.pages[place.page as usize];
        let vertex_size = std::mem::size_of::<Vertex>() as u64;
        gpu.queue.write_buffer(&page.vertices, place.first_vertex as u64 * vertex_size, bytemuck::cast_slice(vertices));
        // Writes are a multiple of four bytes, as indices are.
        gpu.queue.write_buffer(&page.indices, place.first_index as u64 * 4, bytemuck::cast_slice(indices));
    }

    fn room_for(&mut self, gpu: &Gpu, vertices: u32, indices: u32) -> (u32, u32, u32) {
        for (at, page) in self.pages.iter_mut().enumerate() {
            if let Some(first_vertex) = page.vertex_room.take(vertices) {
                match page.index_room.take(indices) {
                    Some(first_index) => return (at as u32, first_vertex, first_index),
                    None => page.vertex_room.give(first_vertex, vertices),
                }
            }
        }
        let vertex_size = std::mem::size_of::<Vertex>() as u64;
        // As large as the next page is made, or as the mesh needs where that is more.
        let (next_vertices, next_indices) = self.page_size(self.pages.len());
        let (page_vertices, page_indices) = (next_vertices.max(vertices), next_indices.max(indices));
        let make = |label, size: u64, usage| gpu.device.create_buffer(&wgpu::BufferDescriptor { label: Some(label), size, usage: usage | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let mut page = Page {
            vertices: make("mesh pool vertices", page_vertices as u64 * vertex_size, wgpu::BufferUsages::VERTEX),
            indices: make("mesh pool indices", page_indices as u64 * 4, wgpu::BufferUsages::INDEX),
            vertex_room: Room::new(page_vertices),
            index_room: Room::new(page_indices),
        };
        let first_vertex = page.vertex_room.take(vertices).expect("a new page holds a mesh no larger than a page");
        let first_index = page.index_room.take(indices).expect("a new page holds a mesh no larger than a page");
        self.pages.push(page);
        (self.pages.len() as u32 - 1, first_vertex, first_index)
    }
}

/// A mesh's own buffers, for a mesh that is written on the card each frame.
pub(crate) fn own_buffers(gpu: &Gpu, vertices: &[Vertex], indices: &[u32]) -> (wgpu::Buffer, wgpu::Buffer) {
    // Skinning writes posed vertices into the buffer, and the ray-traced scene can build from
    // it directly.
    let traced = if gpu.ray_tracing { wgpu::BufferUsages::BLAS_INPUT } else { wgpu::BufferUsages::empty() };
    let vertices = gpu.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("mesh vertices"),
        contents: bytemuck::cast_slice(vertices),
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::STORAGE | traced,
    });
    let indices = gpu.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("mesh indices"),
        contents: bytemuck::cast_slice(indices),
        usage: wgpu::BufferUsages::INDEX | traced,
    });
    (vertices, indices)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn room_is_taken_first_fit_and_joined_when_given_back() {
        let mut room = Room::new(100);
        let a = room.take(30).unwrap();
        let b = room.take(30).unwrap();
        let c = room.take(30).unwrap();
        assert_eq!((a, b, c), (0, 30, 60));
        assert_eq!(room.take(11), None, "only ten are left");
        room.give(b, 30);
        // The hole is used before the end.
        assert_eq!(room.take(20), Some(30));
        room.give(30, 20);
        room.give(a, 30);
        room.give(c, 30);
        assert!(room.is_empty(), "all of it joined again: {room:?}");
        assert_eq!(room.take(100), Some(0));
    }

    #[test]
    fn room_given_back_out_of_order_joins_both_ways() {
        let mut room = Room::new(40);
        let runs: Vec<u32> = (0..4).map(|_| room.take(10).unwrap()).collect();
        for at in [2, 0, 3, 1] {
            room.give(runs[at], 10);
        }
        assert!(room.is_empty(), "{room:?}");
    }

    #[test]
    fn nothing_taken_needs_no_room() {
        let mut room = Room::new(0);
        assert_eq!(room.take(0), Some(0));
        assert_eq!(room.take(1), None);
    }
}
