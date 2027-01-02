//! Dense meshes drawn as clusters: Mira's virtual geometry in the renderer.
//!
//! A mesh of many triangles (at least [`DENSE`]) that is drawn as it is, not posed by skinning,
//! is cut into clusters with a tree of simpler versions (`mira_clusters`), on a thread of its
//! own so that loading does not wait for it, and kept on disk so it is cut once. Until its
//! clusters are ready it is drawn whole, as any mesh is.
//!
//! Once they are, each frame the card picks, for every instance of it and for each view (the
//! picture and each of the sun's cascades), the clusters fine enough for that view and no
//! finer, in the view and facing it, and packs their triangles into one index buffer. The
//! instance is then drawn from that buffer with one indirect draw, with the same pipelines and
//! materials as any mesh: what a cluster mesh looks like is what the mesh looks like.
//!
//! So what a frame costs grows with what is on the screen, not with how many triangles the
//! meshes were made with. `MIRA_CLUSTERS=0` draws every mesh whole.

use std::{
    collections::HashMap,
    ops::Range,
    path::PathBuf,
    sync::{mpsc, Mutex},
};

use glam::Mat4;
use mira_clusters::{
    gpu::{Depth, DepthPyramid, EARLY, KEPT_HEADER, LATE, ONCE, Buffers, ClusterPass, GpuCluster, GpuDraw, GpuGroup, GpuView, GpuWork, CASTS_SHADOW},
    ClusterMesh,
};

use super::{
    gpu::Gpu,
    instances::{unit_planes, Instances, Viewpoint},
    mesh::Mesh,
    renderer::BatchKey,
};

/// The fewest triangles a mesh has to be drawn as clusters. Below it, drawing it whole costs
/// about what picking its clusters would.
pub(crate) const DENSE: usize = 32_768;

/// How long a mesh must stay as it is before it is cut: one remade every frame (water, say)
/// never is. Counted in time rather than frames, as the first frames can each take seconds
/// while shaders are made.
const SETTLED: std::time::Duration = std::time::Duration::from_millis(500);

/// The largest error, in pixels, the picture may show, and a shadow's: the same, so that what
/// casts a shadow is the very surface that receives it, and none of it shades itself.
const PIXELS: f32 = 1.0;
const SHADOW_PIXELS: f32 = 1.0;

/// The most indices each view may pack in a frame, and the most clusters it may keep: past
/// them what is left over is not drawn that frame. On a phone, less.
/// A shadow's view has a quarter of the picture's.
const ROOM: u32 = if cfg!(any(target_os = "android", target_os = "ios")) {
    3 << 20
} else {
    12 << 20
};
const MOST_KEPT: u32 = 1 << 20;

/// The bytes of an indexed indirect draw.
const DRAW: u64 = 20;

/// Whether dense meshes are drawn as clusters at all. Each instance's draw begins at an
/// instance of its own, which an indirect draw can only where the card allows it.
pub(crate) fn enabled(gpu: &Gpu) -> bool {
    gpu.device
        .features()
        .contains(wgpu::Features::INDIRECT_FIRST_INSTANCE)
        && std::env::var("MIRA_CLUSTERS").as_deref() != Ok("0")
}

/// Where a mesh's clusters, groups and indices begin among everyone's on the card.
#[derive(Clone, Copy)]
struct Placed {
    first_cluster: u32,
    clusters: u32,
    first_group: u32,
    first_source: u32,
}

/// A mesh waiting to be cut: its positions and triangles as they were when it last changed,
/// and when that was.
struct Waiting {
    since: std::time::Instant,
    positions: Vec<[f32; 3]>,
    indices: Vec<u32>,
}

/// What one view picks with and into.
struct ViewSet {
    buffers: Buffers,
    /// Bound with the pyramid that is last frame's when `last` is 0, and when it is 1.
    bind: [wgpu::BindGroup; 2],
    /// For the picture's view where it picks in two phases: the late phase's view over the
    /// same buffers, bound with the pyramid that is this frame's when `now` is 0, and 1.
    late: Option<(Buffers, [wgpu::BindGroup; 2])>,
    /// How many draws the buffers have room for.
    draws: usize,
    /// The early phase's draws, copied before the late phase picks into the same buffer:
    /// for telling what was drawn.
    early: wgpu::Buffer,
}

pub(crate) struct Dense {
    pass: ClusterPass,
    on: bool,
    /// Where built clusters are kept on disk, if anywhere.
    pub cache: Option<PathBuf>,
    waiting: HashMap<u32, Waiting>,
    /// Meshes being cut, each on a thread of its own, and where its clusters come back. In a
    /// lock only so that the renderer can be shared between threads.
    building: HashMap<u32, Mutex<mpsc::Receiver<ClusterMesh>>>,
    /// Every mesh that has its clusters, with them.
    built: HashMap<u32, ClusterMesh>,
    placed: HashMap<u32, Placed>,
    /// Everyone's clusters on the card, made again when a mesh is added or goes: clusters,
    /// groups and indices.
    shared: Option<[wgpu::Buffer; 3]>,
    most_clusters: u32,
    /// This frame's instances of cluster meshes: what the card is told of each, the number of
    /// the instance the mesh shaders read, and the runs of them that share a batch.
    works: Vec<GpuWork>,
    numbers: Vec<u32>,
    bases: Vec<i32>,
    runs: Vec<(BatchKey, Range<u32>)>,
    work_buffer: Option<wgpu::Buffer>,
    numbers_buffer: Option<wgpu::Buffer>,
    /// The picture's view, then each cascade's.
    views: Vec<ViewSet>,
    /// How many of `views` are in use this frame.
    used: usize,
    /// What the mesh shaders read instances through, for these draws: the instances and
    /// their looks as for every mesh, and `numbers` as the list of those seen.
    instances: Option<((u64, u64), wgpu::BindGroup)>,
    buffers_made: u64,
    /// Two depth pyramids of the picture, where occlusion is on: each frame one is last
    /// frame's, which the early phase tests against, and the other is made from this frame's
    /// depth for the late phase and the next frame. `now` says which is this frame's.
    pyramids: Option<[DepthPyramid; 2]>,
    now: usize,
    /// The view last frame's pyramid was drawn from, where there is one.
    last: Option<Mat4>,
    /// This frame's view, which is the next frame's last once its pyramid is made.
    this: Mat4,
    /// Whether this frame picks in two phases, and whether the late phase has picked.
    two_phase: bool,
    late_picked: bool,
}

impl Dense {
    pub fn new(gpu: &Gpu) -> Self {
        Self {
            pass: ClusterPass::new(&gpu.device),
            on: {
                let on = enabled(gpu);
                if !on {
                    log::info!(
                        "dense meshes are drawn whole: {}",
                        if std::env::var("MIRA_CLUSTERS").as_deref() == Ok("0") {
                            "MIRA_CLUSTERS=0"
                        } else {
                            "this card cannot begin an indirect draw at an instance"
                        }
                    );
                }
                on
            },
            cache: None,
            waiting: HashMap::new(),
            building: HashMap::new(),
            built: HashMap::new(),
            placed: HashMap::new(),
            shared: None,
            most_clusters: 0,
            works: Vec::new(),
            numbers: Vec::new(),
            bases: Vec::new(),
            runs: Vec::new(),
            work_buffer: None,
            numbers_buffer: None,
            views: Vec::new(),
            used: 0,
            instances: None,
            buffers_made: 0,
            pyramids: None,
            now: 0,
            last: None,
            this: Mat4::IDENTITY,
            two_phase: false,
            late_picked: false,
        }
    }

    /// Told of a mesh that was added or changed, and whether it keeps buffers of its own
    /// (posed by skinning), which is never drawn as clusters.
    pub fn changed(&mut self, id: u32, mesh: &Mesh, own: bool) {
        self.forget(id);
        if own || mesh.indices.len() / 3 < DENSE || !self.on {
            return;
        }
        log::debug!(
            "mesh {id} of {} triangles is to be cut into clusters",
            mesh.indices.len() / 3
        );
        let positions = mesh.vertices.iter().map(|v| v.position).collect();
        self.waiting.insert(
            id,
            Waiting {
                since: std::time::Instant::now(),
                positions,
                indices: mesh.indices.clone(),
            },
        );
    }

    /// Told of a mesh that is gone, or that is to be drawn whole from now on.
    pub fn forget(&mut self, id: u32) {
        self.waiting.remove(&id);
        self.building.remove(&id);
        if self.built.remove(&id).is_some() {
            self.shared = None;
        }
    }

    /// Whether the mesh is drawn as clusters in the view `view` (0 the picture, then the
    /// cascades), so that it is left out of the ordinary draws there.
    pub fn draws(&self, mesh: u32, view: usize) -> bool {
        view < self.used && self.placed.contains_key(&mesh)
    }

    /// Starts cutting the meshes that have settled, and takes in those that are cut.
    fn build(&mut self) {
        let settled: Vec<u32> = self
            .waiting
            .iter()
            .filter(|(_, w)| w.since.elapsed() >= SETTLED)
            .map(|(&id, _)| id)
            .collect();
        for id in settled {
            let Waiting {
                positions, indices, ..
            } = self.waiting.remove(&id).expect("listed above");
            let (send, receive) = mpsc::channel();
            let cache = self.cache.clone();
            let started = std::thread::Builder::new()
                .name("mira clusters".into())
                .spawn(move || {
                    let _ = send.send(ClusterMesh::build_cached(
                        &positions,
                        &indices,
                        cache.as_deref(),
                    ));
                });
            if started.is_ok() {
                self.building.insert(id, Mutex::new(receive));
            }
        }
        let mut done = Vec::new();
        for (&id, receive) in &self.building {
            match receive
                .lock()
                .map_or(Err(mpsc::TryRecvError::Disconnected), |r| r.try_recv())
            {
                Ok(mesh) => done.push((id, Some(mesh))),
                Err(mpsc::TryRecvError::Disconnected) => done.push((id, None)),
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        for (id, mesh) in done {
            self.building.remove(&id);
            if let Some(mesh) = mesh.filter(|m| !m.clusters.is_empty()) {
                log::info!(
                    "mesh {id} is drawn as {} clusters from now on",
                    mesh.clusters.len()
                );
                self.built.insert(id, mesh);
                self.shared = None;
            }
        }
    }

    /// Puts everyone's clusters on the card again, after a mesh came or went.
    fn share(&mut self, gpu: &Gpu) {
        if self.shared.is_some() {
            return;
        }
        let (mut clusters, mut groups, mut source): (Vec<GpuCluster>, Vec<GpuGroup>, Vec<u32>) =
            Default::default();
        self.placed.clear();
        self.most_clusters = 0;
        for (&id, mesh) in &self.built {
            self.placed.insert(
                id,
                Placed {
                    first_cluster: clusters.len() as u32,
                    clusters: mesh.clusters.len() as u32,
                    first_group: groups.len() as u32,
                    first_source: source.len() as u32,
                },
            );
            self.most_clusters = self.most_clusters.max(mesh.clusters.len() as u32);
            clusters.extend(mesh.gpu_clusters());
            groups.extend(mesh.gpu_groups());
            source.extend_from_slice(&mesh.indices);
        }
        use wgpu::util::DeviceExt;
        let make = |label: &str, bytes: &[u8]| {
            let bytes = if bytes.is_empty() {
                &[0u8; 32][..]
            } else {
                bytes
            };
            gpu.device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some(label),
                    contents: bytes,
                    usage: wgpu::BufferUsages::STORAGE,
                })
        };
        self.shared = Some([
            make("clusters", bytemuck::cast_slice(&clusters)),
            make("cluster groups", bytemuck::cast_slice(&groups)),
            make("cluster indices", bytemuck::cast_slice(&source)),
        ]);
        // Every view's bindings name the old buffers.
        self.views.clear();
    }

    /// Readies this frame's picking: the instances of cluster meshes, and each view's
    /// numbers. `base` says where a mesh's vertices begin in its page of the pool, and
    /// `drawable` whether a batch's mesh and material are on the card.
    pub fn prepare(
        &mut self,
        gpu: &Gpu,
        scene: &Instances,
        from: &Viewpoint,
        scene_size: (u32, u32),
        base: impl Fn(u32) -> Option<i32>,
        drawable: impl Fn(&BatchKey) -> bool,
    ) {
        self.build();
        self.share(gpu);
        self.works.clear();
        self.numbers.clear();
        self.bases.clear();
        self.runs.clear();
        self.used = 0;
        if self.built.is_empty() {
            return;
        }
        // The instances of each batch of a cluster mesh, seen from where they are seen.
        let keys: Vec<BatchKey> = scene
            .batches()
            .map(|(key, _, _)| key)
            .filter(|key| self.placed.contains_key(&key.mesh()) && drawable(key))
            .collect();
        for key in keys {
            let (Some(placed), Some(base)) =
                (self.placed.get(&key.mesh()).copied(), base(key.mesh()))
            else {
                continue;
            };
            let start = self.works.len() as u32;
            for member in scene.members(&key) {
                let distance = member.origin.distance(from.camera);
                if distance < member.seen.0 || distance >= member.seen.1 {
                    continue;
                }
                let scale = member
                    .model
                    .x_axis
                    .truncate()
                    .length()
                    .max(member.model.y_axis.truncate().length())
                    .max(member.model.z_axis.truncate().length());
                self.works.push(GpuWork {
                    model: member.model.to_cols_array_2d(),
                    scale,
                    first_cluster: placed.first_cluster,
                    clusters: placed.clusters,
                    first_group: placed.first_group,
                    first_source: placed.first_source,
                    draw: self.works.len() as u32,
                    flags: if member.casts_shadow { CASTS_SHADOW } else { 0 },
                    _pad: 0,
                });
                self.numbers.push(member.number);
                self.bases.push(base);
            }
            let end = self.works.len() as u32;
            if end > start {
                self.runs.push((key, start..end));
            }
        }
        if self.works.is_empty() {
            return;
        }
        self.upload_works(gpu);
        self.ready_pyramids(gpu, scene_size);

        // The picture's view and then each cascade's. What is fine enough is judged from the
        // camera in each, so a shadow is as fine as what casts it looks.
        let pixels_per_unit = projection_scale(from.view_proj) * 0.5 * scene_size.1.max(1) as f32;
        let views: Vec<(Mat4, f32, u32)> = std::iter::once((from.view_proj, PIXELS, 0))
            .chain(from.cascades.iter().map(|&m| (m, SHADOW_PIXELS, 1)))
            .collect();
        self.this = from.view_proj;
        self.two_phase = false;
        self.late_picked = false;
        for (at, (view_proj, pixels, shadow)) in views.into_iter().enumerate() {
            let planes = unit_planes(view_proj).map(|(n, d)| [n.x, n.y, n.z, d]);
            let mut view = GpuView {
                planes,
                eye: from.camera.to_array(),
                pixels_per_unit,
                near: 0.01,
                pixels,
                works: self.works.len() as u32,
                room: room(at),
                shadow,
                phase: ONCE,
                ..bytemuck::Zeroable::zeroed()
            };
            // The picture's view, where there is a pyramid of last frame's depth: what that
            // hides is set aside early and tested again against this frame's, late.
            let mut late = None;
            if let (0, Some(pyramids)) = (at, &self.pyramids) {
                late = Some(GpuView { phase: LATE, occlude: 1, occlusion: pyramids[self.now].occlusion(view_proj.to_cols_array_2d()), ..view });
                if let Some(last) = self.last {
                    view.phase = EARLY;
                    view.occlude = 1;
                    view.occlusion = pyramids[1 - self.now].occlusion(last.to_cols_array_2d());
                    self.two_phase = true;
                }
            }
            self.ready_view(gpu, at, &view);
            if let (Some(late), Some((buffers, _))) = (late, self.views.get(at).and_then(|set| set.late.as_ref())) {
                gpu.queue.write_buffer(&buffers.view, 0, bytemuck::bytes_of(&late));
            }
        }
        self.used = 1 + from.cascades.len();
    }

    /// Makes the two pyramids at the picture's size and samples, unless `MIRA_OCCLUSION=0`
    /// turns occlusion off; a new size forgets last frame's. Each frame the other one is this
    /// frame's.
    fn ready_pyramids(&mut self, gpu: &Gpu, size: (u32, u32)) {
        let wanted = std::env::var("MIRA_OCCLUSION").as_deref() != Ok("0");
        let samples = super::gpu::samples();
        let size = [size.0.max(1), size.1.max(1)];
        if !wanted {
            if self.pyramids.take().is_some() {
                self.views.clear();
            }
            self.last = None;
            return;
        }
        if self.pyramids.as_ref().is_none_or(|p| p[0].screen() != size || p[0].samples() != samples) {
            self.pyramids = Some([0, 1].map(|_| DepthPyramid::new(&gpu.device, size, samples, Depth::Reversed)));
            self.last = None;
            self.views.clear();
        }
        self.now = 1 - self.now;
    }

    fn upload_works(&mut self, gpu: &Gpu) {
        let fits = |buffer: &Option<wgpu::Buffer>, bytes: usize| {
            buffer.as_ref().is_some_and(|b| b.size() >= bytes as u64)
        };
        let works: &[u8] = bytemuck::cast_slice(&self.works);
        let numbers: &[u8] = bytemuck::cast_slice(&self.numbers);
        if !fits(&self.work_buffer, works.len()) || !fits(&self.numbers_buffer, numbers.len()) {
            let room = (self.works.len().next_power_of_two()).max(64);
            let make = |label: &str, size: usize| {
                gpu.device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some(label),
                    size: size as u64,
                    usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                })
            };
            self.work_buffer = Some(make("cluster work", room * std::mem::size_of::<GpuWork>()));
            self.numbers_buffer = Some(make("cluster instances", room * 4));
            self.buffers_made += 1;
            self.views.clear();
        }
        gpu.queue
            .write_buffer(self.work_buffer.as_ref().expect("made above"), 0, works);
        gpu.queue.write_buffer(
            self.numbers_buffer.as_ref().expect("made above"),
            0,
            numbers,
        );
    }

    /// Makes the view's buffers where it has none or too few, and writes its numbers and its
    /// draws: where each instance's vertices begin and which instance it is.
    fn ready_view(&mut self, gpu: &Gpu, at: usize, view: &GpuView) {
        let [clusters, groups, source] = self.shared.as_ref().expect("shared before").clone();
        let count = self.works.len();
        if self.views.get(at).is_none_or(|v| v.draws < count) {
            let draws = count.next_power_of_two().max(64);
            let empty = |label: &str, size: u64, usage: wgpu::BufferUsages| {
                gpu.device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some(label),
                    size: size.max(16),
                    usage: usage | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                })
            };
            use wgpu::BufferUsages as U;
            let buffers = Buffers {
                view: empty(
                    "cluster view",
                    std::mem::size_of::<GpuView>() as u64,
                    U::UNIFORM,
                ),
                clusters,
                groups,
                source,
                work: self.work_buffer.clone().expect("uploaded before"),
                kept: empty(
                    "clusters kept",
                    KEPT_HEADER + 2 * (MOST_KEPT >> if at == 0 { 0 } else { 2 }) as u64 * 8,
                    U::STORAGE | U::COPY_SRC,
                ),
                counts: empty("cluster triangle counts", draws as u64 * 4, U::STORAGE),
                pack_size: empty("cluster pack size", 12, U::INDIRECT),
                draws: empty(
                    "cluster draws",
                    draws as u64 * DRAW,
                    U::STORAGE | U::INDIRECT | U::COPY_SRC,
                ),
                packed: empty(
                    "clusters packed",
                    room(at) as u64 * 4,
                    U::STORAGE | U::INDEX,
                ),
            };
            // The picture's view picks in two phases against the pyramids, which take turns
            // being last frame's and this frame's: bound both ways round.
            let (bind, late) = match (&self.pyramids, at) {
                (Some(pyramids), 0) => {
                    let late = buffers.with_view(&gpu.device, view);
                    let early = [0, 1].map(|last| self.pass.bind_with_pyramid(&gpu.device, &buffers, pyramids[last].view()));
                    let binds = [0, 1].map(|now| self.pass.bind_with_pyramid(&gpu.device, &late, pyramids[now].view()));
                    (early, Some((late, binds)))
                }
                _ => {
                    let bind = self.pass.bind(&gpu.device, &buffers);
                    ([bind.clone(), bind], None)
                }
            };
            let early = empty("cluster draws early", draws as u64 * DRAW, U::COPY_SRC);
            let set = ViewSet {
                buffers,
                bind,
                late,
                draws,
                early,
            };
            if at < self.views.len() {
                self.views[at] = set;
            } else {
                self.views.push(set);
            }
        }
        let set = &self.views[at];
        gpu.queue
            .write_buffer(&set.buffers.view, 0, bytemuck::bytes_of(view));
        let draws: Vec<GpuDraw> = self
            .bases
            .iter()
            .enumerate()
            .map(|(i, &base_vertex)| GpuDraw {
                base_vertex,
                first_instance: i as u32,
                ..Default::default()
            })
            .collect();
        gpu.queue
            .write_buffer(&set.buffers.draws, 0, bytemuck::cast_slice(&draws));
        // A draw past this frame's last draws nothing; the card lays out only as many as there
        // are room for, so those left from a frame with more are emptied.
        let rest = set.draws - count;
        if rest > 0 {
            gpu.queue.write_buffer(
                &set.buffers.draws,
                (count as u64) * DRAW,
                &vec![0u8; rest * DRAW as usize],
            );
        }
    }

    /// Records each view's picking.
    pub fn record(&self, encoder: &mut wgpu::CommandEncoder) {
        for set in self.views.iter().take(self.used) {
            self.pass.record(
                encoder,
                &set.bind[1 - self.now],
                &set.buffers,
                self.works.len() as u32,
                self.most_clusters,
            );
        }
    }

    /// Whether the late phase may draw this frame, so that the main pass keeps its samples
    /// for it to draw over.
    pub fn may_draw_late(&self) -> bool {
        self.two_phase && self.used > 0
    }

    /// After the picture is drawn: makes this frame's pyramid from its depth, and where this
    /// frame picks in two phases, tests again what last frame's hid. Says whether the late
    /// phase picked anything to draw, with [`Dense::drawn`] for the picture's view.
    pub fn late(&mut self, encoder: &mut wgpu::CommandEncoder, depth: &wgpu::TextureView) -> bool {
        let Some(pyramids) = &mut self.pyramids else { return false };
        if self.used == 0 {
            return false;
        }
        pyramids[self.now].record(encoder, depth);
        self.last = Some(self.this);
        let Some((buffers, binds)) = self.views.first().and_then(|set| set.late.as_ref()) else { return false };
        if self.two_phase {
            let early = &self.views[0].early;
            encoder.copy_buffer_to_buffer(&buffers.draws, 0, early, 0, early.size());
            self.pass.record_late(encoder, &binds[self.now], buffers, MOST_KEPT);
            self.late_picked = true;
        }
        self.late_picked
    }

    /// The bindings the mesh shaders read instances through for these draws, made again
    /// whenever the instances' buffers or the list of them is another.
    pub fn bind_instances(&mut self, gpu: &Gpu, layout: &wgpu::BindGroupLayout, scene: &Instances) {
        let Some(numbers) = &self.numbers_buffer else {
            return;
        };
        let key = (scene.generation, self.buffers_made);
        if self
            .instances
            .as_ref()
            .is_some_and(|(made, _)| *made == key)
        {
            return;
        }
        let group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("cluster instances"),
            layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: scene.buffer().as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: numbers.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: scene.looks().as_entire_binding(),
                },
            ],
        });
        self.instances = Some((key, group));
    }

    /// What the view `view` draws: the bindings for instances, the packed indices, the draws,
    /// and each batch's run of them.
    pub fn drawn(&self, view: usize) -> Option<Drawn<'_>> {
        let set = self
            .views
            .get(view)
            .filter(|_| view < self.used && !self.runs.is_empty())?;
        let (_, instances) = self.instances.as_ref()?;
        Some(Drawn {
            instances,
            packed: &set.buffers.packed,
            draws: &set.buffers.draws,
            runs: &self.runs,
        })
    }

    /// How many instances of cluster meshes there are this frame, and of how many meshes.
    pub fn counts(&self) -> (usize, usize) {
        (self.works.len(), self.placed.len())
    }

    /// The view's draws as the card filled them in, read back: for a test or a tool, which
    /// waits for the card.
    pub fn read_draws(&self, gpu: &Gpu, view: usize) -> Vec<GpuDraw> {
        let Some(set) = self.views.get(view) else {
            return Vec::new();
        };
        self.read(gpu, &set.buffers.draws)
    }

    /// The picture's early phase's draws in the frame just drawn, where it picked in two
    /// phases; [`read_draws`](Self::read_draws) then tells the late phase's.
    pub fn read_early_draws(&self, gpu: &Gpu) -> Option<Vec<GpuDraw>> {
        self.late_picked.then(|| self.read(gpu, &self.views[0].early))
    }

    fn read(&self, gpu: &Gpu, buffer: &wgpu::Buffer) -> Vec<GpuDraw> {
        let size = (self.works.len() as u64 * DRAW).max(DRAW);
        let staging = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("cluster draws read"),
            size,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        encoder.copy_buffer_to_buffer(buffer, 0, &staging, 0, size);
        gpu.queue.submit([encoder.finish()]);
        staging.slice(..).map_async(wgpu::MapMode::Read, |_| {});
        let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
        let Ok(range) = staging.slice(..).get_mapped_range() else {
            return Vec::new();
        };
        let mut draws: Vec<GpuDraw> = bytemuck::cast_slice(&range).to_vec();
        draws.truncate(self.works.len());
        draws
    }
}

/// How many indices the view `at` may pack: the picture's view all of [`ROOM`], a shadow's a
/// quarter.
fn room(at: usize) -> u32 {
    if at == 0 {
        ROOM
    } else {
        ROOM / 4
    }
}

/// What a view draws of cluster meshes.
pub(crate) struct Drawn<'a> {
    pub instances: &'a wgpu::BindGroup,
    pub packed: &'a wgpu::Buffer,
    pub draws: &'a wgpu::Buffer,
    pub runs: &'a [(BatchKey, Range<u32>)],
}

/// How much the projection scales the height of what is in front of it: for a perspective
/// view, 1 / tan(half its vertical field of view). The view is rigid, so the length of the
/// second row of the view-projection's turning part is the projection's own.
fn projection_scale(view_proj: Mat4) -> f32 {
    view_proj.row(1).truncate().length()
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Vec3;

    #[test]
    fn the_projections_scale_is_read_back_from_a_view_projection() {
        let proj = Mat4::perspective_infinite_reverse_rh(60f32.to_radians(), 16.0 / 9.0, 0.1);
        let view = Mat4::look_at_rh(Vec3::new(3.0, 2.0, 5.0), Vec3::new(-1.0, 0.5, 0.0), Vec3::Y);
        let expected = 1.0 / 30f32.to_radians().tan();
        assert!((projection_scale(proj * view) - expected).abs() < 1e-4);
    }
}
