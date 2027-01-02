//! Light probes: the light arriving from all around, measured on a grid through the scene.
//!
//! Tracing the light from every direction at every pixel is too slow and too noisy without a
//! denoiser. Instead each probe traces rays and keeps what it saw as a linear spherical
//! harmonic (a mean colour, and how the light leans along each axis). Surfaces then blend the
//! eight probes around them.
//!
//! Live probes (the default) are traced again all the time, a few slices of the grid a frame
//! within a budget of rays, each time with their rays turned a new way, and blend what they
//! see into what they saw before. So the light keeps up when the sun moves, the sky changes or
//! a wall is moved, without a bake. Rays that hit a surface light it by the probes as they
//! stand, so light bounces once more with every pass over the grid: the glow of a sunlit
//! wall reaches the shaded side of the street, and comes back again. When the light changes a
//! lot (the sun turns, something moves), new rays count for more for a while, so the probes
//! catch up in a second or so rather than drifting.
//!
//! Probes that aren't live are baked once the scene settles, twice over (two bounces), and
//! kept until it changes.
//!
//! Probes inside walls see mostly the backs of surfaces. They move out through the nearest of
//! those backs, a little way (never out of their own cell), and probes too near a wall move
//! away from it; a probe that can't get out marks itself invalid. Surfaces also give less
//! weight to probes behind them, and each probe keeps how far its rays went each way (the
//! mean distance and its square, as DDGI does), so a surface gives next to no weight to a
//! probe whose rays toward it stopped short of it, at a wall between: light doesn't leak
//! through walls thinner than the probes are apart.

use glam::Vec3;

use super::gpu::Gpu;

const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
/// Probe counts along each axis are kept below this.
const MAX_PROBES_PER_AXIS: u32 = 256;
/// Each probe keeps this many texels, across and down, in the mean light's texture: its mean
/// light and validity, the place it was traced for, and how far its rays went toward each of
/// 36 directions, two to a texel (see `probe_tile` in `pbr.wgsl`, which must match). The
/// widest grid is then 1,275 texels across: within the 2,048 that wgpu asks of a card, and
/// that desktop and phone cards give; a card that gives less gets fewer probes (see
/// [`ProbeGrid::dims_within`]).
pub(crate) const TILE: [u32; 2] = [5, 4];
/// How far the rays went is kept no farther than this many spacings; what a room bake leaves
/// there counts as open.
pub(crate) const REACH: f32 = 3.0;
/// Slices of probes (along z) baked each frame, when they aren't live.
const SLICES_PER_FRAME: u32 = 8;
/// How much of what a live probe sees, each pass over the grid, replaces what it saw: while
/// the light holds still, while something in the scene moves, and after the sun, the sky or
/// the scene's makeup has changed. (The first pass replaces all of it.) Light that bounces
/// takes a pass for each bounce to arrive however much is replaced, so after a change nearly
/// all is, for a few passes.
const BLEND_STILL: f32 = 0.25;
const BLEND_MOVING: f32 = 0.5;
const BLEND_CHANGED: f32 = 0.9;
/// Passes over the grid that new rays count for more after a change, easing back to
/// `BLEND_STILL`, and after something last moved.
const CATCH_UP_PASSES: u32 = 12;
const MOVING_PASSES: u32 = 2;

/// Where to place light probes; set as `RayTracingSettings::probes`.
#[derive(Clone, Copy, Debug)]
pub struct ProbeGrid {
    /// The first probe.
    pub min: Vec3,
    /// The grid reaches at least this far.
    pub max: Vec3,
    /// Metres between probes.
    pub spacing: f32,
    /// Rays each probe traces per bounce, or each time a live probe is traced again.
    pub rays: u32,
    /// Whether the probes are traced again all the time, so their light keeps up with the
    /// scene; else they are baked once it settles.
    pub live: bool,
    /// Live probes: the most rays traced a frame, all probes together. Fewer rays a frame
    /// take less time; the light then takes longer to catch up.
    pub rays_per_frame: u32,
    /// Whether the grid goes along with the camera, `min` and `max` then being where it
    /// reaches from the camera: see [`ProbeGrid::around_camera`].
    pub follow: bool,
}

impl ProbeGrid {
    pub fn new(min: Vec3, max: Vec3, spacing: f32) -> Self {
        Self {
            min,
            max,
            spacing,
            rays: 96,
            live: true,
            rays_per_frame: 1 << 19,
            follow: false,
        }
    }

    /// Live probes that go along with the camera: `counts` of them along each axis, `spacing`
    /// metres apart, centred on the camera. The grid moves a whole spacing at a time, and the
    /// probes it still holds keep their light; those it takes in start afresh. For a game
    /// that roams, where no one grid would cover where it goes.
    pub fn around_camera(spacing: f32, counts: [u32; 3]) -> Self {
        let spacing = if spacing.is_finite() && spacing > 1e-3 { spacing } else { 1.0 };
        let counts = counts.map(|c| c.clamp(2, MAX_PROBES_PER_AXIS));
        let reach = Vec3::new(counts[0] as f32, counts[1] as f32, counts[2] as f32) - Vec3::ONE;
        let min = -(reach / 2.0).floor() * spacing;
        Self {
            follow: true,
            ..Self::new(min, min + reach * spacing, spacing)
        }
    }

    /// Probes baked once the scene settles, as they were before probes were live.
    pub fn baked(min: Vec3, max: Vec3, spacing: f32) -> Self {
        Self {
            rays: 256,
            live: false,
            ..Self::new(min, max, spacing)
        }
    }

    /// Slices along z traced in one frame.
    #[cfg(test)]
    fn slices_per_frame(&self, dims: [u32; 3]) -> u32 {
        self.slices_within(dims, self.rays_per_frame)
    }

    /// Slices along z traced in one frame, within `budget` rays.
    fn slices_within(&self, dims: [u32; 3], budget: u32) -> u32 {
        if !self.live {
            return SLICES_PER_FRAME;
        }
        let per_slice = (dims[0] * dims[1]).max(1) as u64 * self.rays.max(1) as u64;
        (budget as u64 / per_slice).clamp(1, dims[2] as u64) as u32
    }

    /// Rows along y of one slice traced in one frame, within `budget` rays, from `row` on.
    fn rows_within(&self, dims: [u32; 3], budget: u32, row: u32) -> u32 {
        let per_row = dims[0].max(1) as u64 * self.rays.max(1) as u64;
        (budget as u64 / per_row).clamp(1, dims[1].saturating_sub(row).max(1) as u64) as u32
    }

    /// The probe counts, no more along x and y than a probe's tile leaves room for in a 3D
    /// texture `most` texels a side: the grid then reaches less far.
    pub(crate) fn dims_within(&self, most: u32) -> [u32; 3] {
        let dims = self.dims();
        let fits = [most / TILE[0], most / TILE[1], most].map(|n| n.max(1));
        let within = [0, 1, 2].map(|i| dims[i].min(fits[i]));
        if within != dims {
            log::warn!("light probes: the card's 3D textures hold {most} texels a side, room for {within:?} probes of the {dims:?} asked for");
        }
        within
    }

    pub(crate) fn dims(&self) -> [u32; 3] {
        let n = ((self.max - self.min) / self.spacing).ceil();
        // Spacing of nothing (or not a number) makes no more probes than are allowed.
        let most = (MAX_PROBES_PER_AXIS - 1) as f32;
        [n.x, n.y, n.z].map(|n| if n.is_nan() { 1 } else { n.clamp(0.0, most) as u32 + 1 })
    }
}

/// The light that falls on the scene from outside it: the sun and the sky. When it changes,
/// live probes catch up.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct LightKey {
    /// Toward the sun, and its colour.
    pub sun_direction: Vec3,
    pub sun_color: Vec3,
    /// The sky's light, as spherical harmonics, and the light added everywhere.
    pub sky: [Vec3; 9],
    /// How far the sky is turned about the vertical, and how bright it is.
    pub sky_turn: f32,
    pub sky_strength: f32,
    pub ambient: Vec3,
}

impl LightKey {
    /// Whether the light has changed enough to see: the sun turned by more than about a
    /// third of a degree, or any light grown or faded by more than a fiftieth.
    pub(crate) fn differs(&self, other: &LightKey) -> bool {
        let turned = self.sun_direction.normalize_or_zero().dot(other.sun_direction.normalize_or_zero()) < 0.99998;
        let changed = |a: Vec3, b: Vec3| (a - b).abs().max_element() > 0.02 * a.abs().max(b.abs()).max_element().max(1e-3);
        turned
            || changed(self.sun_color, other.sun_color)
            || changed(self.ambient, other.ambient)
            || (self.sky_turn - other.sky_turn).abs() > 0.006
            || changed(Vec3::splat(self.sky_strength), Vec3::splat(other.sky_strength))
            || self.sky.iter().zip(&other.sky).any(|(a, b)| changed(*a, *b))
    }
}

/// Four 3D textures: a tile for each probe holding its mean light (w: its validity) and how far
/// its rays went (see [`TILE`]), and the light's lean along x, y and z (w: how far the probe
/// was moved along each, in spacings).
struct ProbeTextures {
    textures: [wgpu::Texture; 4],
    views: [wgpu::TextureView; 4],
}

impl ProbeTextures {
    fn new(device: &wgpu::Device, dims: [u32; 3], usage: wgpu::TextureUsages, label: &str) -> Self {
        let textures = [0, 1, 2, 3].map(|i| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: extent(i, dims, dims[2]),
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D3,
                format: FORMAT,
                usage,
                view_formats: &[],
            })
        });
        let views = [0, 1, 2, 3].map(|i| textures[i].create_view(&Default::default()));
        Self { textures, views }
    }
}

/// The size of the probes' texture `i` (0 holding a tile for each probe), `slices` deep.
pub(crate) fn extent(i: usize, dims: [u32; 3], slices: u32) -> wgpu::Extent3d {
    let tile = if i == 0 { TILE } else { [1, 1] };
    wgpu::Extent3d {
        width: dims[0] * tile[0],
        height: dims[1] * tile[1],
        depth_or_array_layers: slices,
    }
}

/// The probes shaders read, and the scratch copy a bake writes.
pub(crate) struct ProbeVolume {
    grid: Option<ProbeGrid>,
    dims: [u32; 3],
    read: ProbeTextures,
    write: ProbeTextures,
    baked: bool,
    /// The scene as it was last frame, and as it was at the last bake.
    seen: Option<(u64, usize)>,
    baked_scene: Option<(u64, usize)>,
    /// A bake under way: the scene, the bounce, and the next slice of probes along z.
    progress: Option<((u64, usize), u32, u32)>,
    /// Live probes: the light they were last traced by, the next slice along z, passes over
    /// the grid still to make with new rays counting for more, and passes made in all.
    light: Option<LightKey>,
    cursor: u32,
    catch_up: u32,
    /// How much new rays count for while catching up.
    catch_up_blend: f32,
    passes: u32,
    /// Turns each pass's rays a new way.
    frame: u32,
    /// Where the grid's first probe is now: `min`, or for a grid that follows the camera,
    /// where the camera has taken it.
    origin: Vec3,
    /// Live probes: the rays they may trace this frame, where a governor says (else the
    /// grid's `rays_per_frame`), and whether it has stopped them, keeping the light they hold.
    budget: Option<u32>,
    stopped: bool,
    /// Whether a budget too small for a slice traces part of one, a few rows at a time (on a
    /// phone), rather than the whole slice; and the next row of the slice at `cursor`.
    bands: bool,
    row: u32,
    /// Which volume this is, of all made: the bind group over its textures is kept by it.
    serial: u64,
}

impl ProbeVolume {
    pub(crate) fn new(gpu: &Gpu, grid: Option<ProbeGrid>) -> Self {
        let dims = grid.map_or([1; 3], |g| g.dims_within(gpu.device.limits().max_texture_dimension_3d));
        let device = &gpu.device;
        let read = ProbeTextures::new(
            device,
            dims,
            wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            "light probes",
        );
        let write = ProbeTextures::new(
            device,
            dims,
            wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::COPY_SRC,
            "light probe bake",
        );
        if let Some(g) = grid {
            log::info!(
                "light probes: {}×{}×{} at {} m",
                dims[0],
                dims[1],
                dims[2],
                g.spacing
            );
        }
        Self {
            grid,
            dims,
            read,
            write,
            baked: false,
            seen: None,
            baked_scene: None,
            progress: None,
            light: None,
            cursor: 0,
            catch_up: 0,
            catch_up_blend: BLEND_STILL,
            passes: 0,
            frame: 0,
            origin: grid.map_or(Vec3::ZERO, |g| g.min),
            budget: None,
            stopped: false,
            bands: false,
            row: 0,
            serial: {
                static MADE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
                MADE.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
            },
        }
    }

    /// Lets a budget too small for a whole slice trace part of one, a few rows at a time.
    pub(crate) fn trace_in_bands(&mut self) {
        self.bands = true;
    }

    /// What a governor says this frame's live probes may trace: a budget of rays, or none,
    /// to stop tracing them and keep the light they hold.
    pub(crate) fn govern(&mut self, budget: Option<u32>) {
        self.stopped = budget.is_none();
        self.budget = budget;
    }

    /// Takes a grid that follows the camera to where it now is, a whole spacing at a time.
    pub(crate) fn follow(&mut self, camera: Vec3) {
        let Some(grid) = self.grid.filter(|g| g.follow) else {
            return;
        };
        if !camera.is_finite() {
            return;
        }
        self.origin = (camera / grid.spacing).floor() * grid.spacing + grid.min;
    }

    pub(crate) fn views(&self) -> &[wgpu::TextureView; 4] {
        &self.read.views
    }

    /// For the view uniform: the first probe and spacing, then the counts and whether the
    /// probes hold a finished bake.
    /// The flag is 0 before the probes hold light, 1 after, and 2 for probes that follow the
    /// camera, kept wrapped round their textures.
    pub(crate) fn uniform(&self) -> [[f32; 4]; 2] {
        let spacing = self.grid.map_or(1.0, |g| g.spacing);
        let min = self.origin;
        let [x, y, z] = self.dims.map(|d| d as f32);
        let follows = self.grid.is_some_and(|g| g.follow);
        [
            [min.x, min.y, min.z, spacing],
            [x, y, z, match (self.baked, follows) {
                (false, _) => 0.0,
                (true, false) => 1.0,
                (true, true) => 2.0,
            }],
        ]
    }

    /// Whether to bake this frame: once the scene has held still for a frame, and differs
    /// from the one last baked. A bake runs a few slices of probes a frame, so no one frame
    /// stalls (or trips the operating system's GPU watchdog).
    ///
    /// Live probes are traced every frame; this notes whether the scene or its light changed
    /// (or something in it moves), so new rays count for more until they catch up.
    pub(crate) fn wants_bake(&mut self, scene: (u64, usize), light: LightKey, moving: bool) -> bool {
        let Some(grid) = self.grid else {
            return false;
        };
        if grid.live {
            let changed = self.seen != Some(scene) || self.light.is_some_and(|l| l.differs(&light));
            self.seen = Some(scene);
            if self.light.is_none() || changed {
                self.light = Some(light);
            }
            if changed {
                self.catch_up = CATCH_UP_PASSES;
                self.catch_up_blend = BLEND_CHANGED;
            } else if moving && self.catch_up <= MOVING_PASSES {
                self.catch_up = MOVING_PASSES;
                self.catch_up_blend = BLEND_MOVING;
            }
            return true;
        }
        let settled = self.seen == Some(scene);
        self.seen = Some(scene);
        if !settled {
            return false;
        }
        match self.progress {
            Some((s, ..)) if s == scene => true,
            _ if self.baked_scene == Some(scene) => false,
            _ => {
                self.progress = Some((scene, 0, 0));
                true
            }
        }
    }
}

#[cfg(test)]
impl ProbeVolume {
    /// Whether a bake has finished and none is under way.
    /// Live probes: how many times they have been traced over, all of them.
    #[cfg(test)]
    pub(crate) fn passes(&self) -> u32 {
        self.passes
    }

    pub(crate) fn settled(&self) -> bool {
        self.baked && self.progress.is_none()
    }

    /// Forgets which scene was baked, so the next settled frame bakes it again, starting
    /// from the light the last bake left in the probes.
    pub(crate) fn bake_again(&mut self) {
        self.baked_scene = None;
    }

    /// Each probe's mean light and validity, as the last bounce of the last bake wrote them.
    pub(crate) fn means(&self, gpu: &Gpu) -> Vec<[f32; 4]> {
        let [x, y, z] = self.dims;
        let tiles = self.texels(gpu, 0);
        let (width, height) = (x * TILE[0], y * TILE[1]);
        let mut means = Vec::new();
        for k in 0..z {
            for j in 0..y {
                for i in 0..x {
                    means.push(tiles[((k * height + j * TILE[1]) * width + i * TILE[0]) as usize]);
                }
            }
        }
        means
    }

    /// How far each probe has been moved from its place in the grid, in metres.
    pub(crate) fn offsets(&self, gpu: &Gpu) -> Vec<Vec3> {
        let spacing = self.grid.map_or(1.0, |g| g.spacing);
        let [x, y, z] = [1, 2, 3].map(|i| self.texels(gpu, i));
        x.iter().zip(&y).zip(&z).map(|((x, y), z)| Vec3::new(x[3], y[3], z[3]) * spacing).collect()
    }

    /// Every texel of the scratch copy's texture `i`, row by row and slice by slice.
    fn texels(&self, gpu: &Gpu, i: usize) -> Vec<[f32; 4]> {
        let size = extent(i, self.dims, self.dims[2]);
        let (x, y, z) = (size.width, size.height, size.depth_or_array_layers);
        let row = (x * 8).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("probes read back"),
            size: (row * y * z) as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(
            self.write.textures[i].as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: Some(y) },
            },
            size,
        );
        gpu.queue.submit([encoder.finish()]);
        buffer.slice(..).map_async(wgpu::MapMode::Read, |_| {});
        gpu.device.poll(wgpu::PollType::wait_indefinitely()).expect("the card answers");
        let bytes = buffer.slice(..).get_mapped_range().expect("mapped");
        let half = |at: usize| f16_to_f32(u16::from_le_bytes([bytes[at], bytes[at + 1]]));
        let mut texels = Vec::new();
        for k in 0..z {
            for j in 0..y {
                for i in 0..x {
                    let at = ((k * y + j) * row + i * 8) as usize;
                    texels.push([half(at), half(at + 2), half(at + 4), half(at + 6)]);
                }
            }
        }
        texels
    }
}

#[cfg(test)]
fn f16_to_f32(h: u16) -> f32 {
    let sign = if h & 0x8000 != 0 { -1.0 } else { 1.0 };
    let exponent = ((h >> 10) & 0x1f) as i32;
    let fraction = (h & 0x3ff) as f32;
    sign * match exponent {
        0 => fraction * 2f32.powi(-24),
        31 => f32::INFINITY,
        e => (1.0 + fraction / 1024.0) * 2f32.powi(e - 15),
    }
}

/// Must match `Bake` in `probes.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct BakeUniform {
    origin: [f32; 4],
    dims: [u32; 4],
    bounce: [u32; 4],
    blend: [f32; 4],
    rows: [u32; 4],
}

pub(crate) struct ProbeBaker {
    pipeline: wgpu::ComputePipeline,
    layout: wgpu::BindGroupLayout,
    params: wgpu::Buffer,
    /// The bind group over the parameters and a volume's textures, made the first time that
    /// volume is traced and kept (with the volume's serial) rather than made every frame.
    group: std::sync::Mutex<Option<(u64, wgpu::BindGroup)>>,
    /// Bind groups made, for a test to count.
    made: std::sync::atomic::AtomicU32,
}

impl ProbeBaker {
    pub(crate) fn new(gpu: &Gpu, view_layout: &wgpu::BindGroupLayout) -> Self {
        let device = &gpu.device;
        let module = gpu.shader(crate::shader!("probes.wgsl"));
        let storage = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::StorageTexture {
                access: wgpu::StorageTextureAccess::WriteOnly,
                format: FORMAT,
                view_dimension: wgpu::TextureViewDimension::D3,
            },
            count: None,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("probe bake layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                storage(1),
                storage(2),
                storage(3),
                storage(4),
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("probe bake"),
            bind_group_layouts: &[Some(view_layout), Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("probe bake"),
            layout: Some(&pipeline_layout),
            module: &module,
            entry_point: Some("bake_probes"),
            compilation_options: Default::default(),
            cache: None,
        });
        let params = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("probe bake params"),
            size: std::mem::size_of::<BakeUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self {
            pipeline,
            layout,
            params,
            group: Default::default(),
            made: Default::default(),
        }
    }

    /// The bind groups made for tracing so far.
    #[cfg(test)]
    pub(crate) fn groups_made(&self) -> u32 {
        self.made.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Records the next few slices of a bake; at the end of each bounce, copies the result
    /// to where shaders read it.
    pub(crate) fn bake(&self, gpu: &Gpu, encoder: &mut wgpu::CommandEncoder, view: &wgpu::BindGroup, volume: &mut ProbeVolume) {
        let Some(grid) = volume.grid else {
            return;
        };
        if grid.live {
            self.trace_live(gpu, encoder, view, volume, grid);
            return;
        }
        let Some((scene, bounce, first)) = volume.progress else {
            return;
        };
        let [x, y, z] = volume.dims;
        let last = (first + SLICES_PER_FRAME).min(z);
        {
            let o = volume.origin;
            let uniform = BakeUniform {
                origin: [o.x, o.y, o.z, grid.spacing],
                dims: [x, y, z, grid.rays],
                bounce: [bounce, first, 0, u32::from(grid.follow)],
                blend: [1.0, 0.0, 0.0, 0.0],
                rows: [0, y, 0, 0],
            };
            self.dispatch(gpu, encoder, view, volume, &uniform, last - first);
        }
        if last < z {
            volume.progress = Some((scene, bounce, last));
            return;
        }
        // The next bounce, and then the frame, read what this one wrote.
        for (i, (from, to)) in volume.write.textures.iter().zip(&volume.read.textures).enumerate() {
            encoder.copy_texture_to_texture(from.as_image_copy(), to.as_image_copy(), extent(i, volume.dims, z));
        }
        if bounce == 0 {
            volume.progress = Some((scene, 1, 0));
        } else {
            volume.progress = None;
            volume.baked = true;
            volume.baked_scene = Some(scene);
            log::info!("baked {} light probes", x * y * z);
        }
    }

    /// Traces the slices from `uniform.bounce.y` on, `slices` of them, into the scratch copy.
    fn dispatch(&self, gpu: &Gpu, encoder: &mut wgpu::CommandEncoder, view: &wgpu::BindGroup, volume: &ProbeVolume, uniform: &BakeUniform, slices: u32) {
        let params = &self.params;
        gpu.queue.write_buffer(params, 0, bytemuck::bytes_of(uniform));
        let mut group = self.group.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if group.as_ref().is_none_or(|(serial, _)| *serial != volume.serial) {
            let mut entries = vec![wgpu::BindGroupEntry {
                binding: 0,
                resource: params.as_entire_binding(),
            }];
            for (i, view) in volume.write.views.iter().enumerate() {
                entries.push(wgpu::BindGroupEntry {
                    binding: i as u32 + 1,
                    resource: wgpu::BindingResource::TextureView(view),
                });
            }
            self.made.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let bind_group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("probe bake"),
                layout: &self.layout,
                entries: &entries,
            });
            *group = Some((volume.serial, bind_group));
        }
        let bind_group = &group.as_ref().expect("made above").1;
        let x = volume.dims[0];
        let rows = uniform.rows[1] - uniform.rows[0];
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("probe bake"),
            timestamp_writes: None,
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, view, &[]);
        pass.set_bind_group(1, bind_group, &[]);
        pass.dispatch_workgroups(x.div_ceil(4), rows.div_ceil(4), slices.div_ceil(4));
    }

    /// Live probes: traces the next few slices again, blending into what they saw, and
    /// copies them to where shaders read them. Where the budget is too small for a slice and
    /// the probes are traced in bands, the next few rows of a slice instead.
    fn trace_live(&self, gpu: &Gpu, encoder: &mut wgpu::CommandEncoder, view: &wgpu::BindGroup, volume: &mut ProbeVolume, grid: ProbeGrid) {
        if volume.stopped {
            return;
        }
        let [x, y, z] = volume.dims;
        let budget = volume.budget.unwrap_or(grid.rays_per_frame);
        let first = volume.cursor.min(z.saturating_sub(1));
        let per_slice = x as u64 * y as u64 * grid.rays.max(1) as u64;
        let banded = volume.bands && (volume.row > 0 || (budget as u64) < per_slice);
        let (top, bottom) = if banded {
            let top = volume.row.min(y.saturating_sub(1));
            (top, top + grid.rows_within(volume.dims, budget, top))
        } else {
            (0, y)
        };
        let last = if banded { first + 1 } else { (first + grid.slices_within(volume.dims, budget)).min(z) };
        // The first pass replaces the nothing the probes start with; later ones blend.
        let blend = if volume.passes == 0 {
            1.0
        } else if volume.catch_up > 0 {
            let left = volume.catch_up as f32 / CATCH_UP_PASSES.max(volume.catch_up) as f32;
            BLEND_STILL + (volume.catch_up_blend - BLEND_STILL) * left.sqrt()
        } else {
            BLEND_STILL
        };
        let o = volume.origin;
        let uniform = BakeUniform {
            origin: [o.x, o.y, o.z, grid.spacing],
            dims: [x, y, z, grid.rays],
            bounce: [u32::from(volume.baked), first, volume.frame, u32::from(grid.follow)],
            blend: [blend, 0.0, 0.0, 0.0],
            rows: [top, bottom, 0, 0],
        };
        self.dispatch(gpu, encoder, view, volume, &uniform, last - first);
        volume.frame = volume.frame.wrapping_add(1);
        for (i, (from, to)) in volume.write.textures.iter().zip(&volume.read.textures).enumerate() {
            let tile = if i == 0 { TILE[1] } else { 1 };
            let origin = wgpu::Origin3d { x: 0, y: top * tile, z: first };
            let size = wgpu::Extent3d { height: (bottom - top) * tile, ..extent(i, volume.dims, last - first) };
            encoder.copy_texture_to_texture(
                wgpu::TexelCopyTextureInfo { origin, ..from.as_image_copy() },
                wgpu::TexelCopyTextureInfo { origin, ..to.as_image_copy() },
                size,
            );
        }
        if bottom < y {
            // Part of a slice: the rest of it comes next.
            volume.row = bottom;
            return;
        }
        volume.row = 0;
        volume.cursor = if last >= z { 0 } else { last };
        if last >= z {
            volume.passes += 1;
            volume.catch_up = volume.catch_up.saturating_sub(1);
            if !volume.baked {
                volume.baked = true;
                log::info!("{} live light probes traced once over", x * y * z);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn light() -> LightKey {
        LightKey {
            sun_direction: Vec3::new(0.3, 0.8, 0.2).normalize(),
            sun_color: Vec3::splat(10.0),
            sky: [Vec3::splat(0.5); 9],
            sky_turn: 0.0,
            sky_strength: 1.0,
            ambient: Vec3::ZERO,
        }
    }

    #[test]
    fn live_probes_notice_the_sun_turning_but_not_a_flicker() {
        let still = light();
        assert!(!still.differs(&still));
        let mut nudged = still;
        nudged.sun_color *= 1.001;
        assert!(!still.differs(&nudged), "a thousandth brighter is not a change");
        let mut turned = still;
        turned.sun_direction = glam::Quat::from_rotation_y(1f32.to_radians()) * still.sun_direction;
        assert!(still.differs(&turned), "the sun turned a degree");
        let mut dimmer = still;
        dimmer.sky[0] *= 0.9;
        assert!(still.differs(&dimmer), "the sky a tenth dimmer");
        let mut spun = still;
        spun.sky_turn = 0.05;
        assert!(still.differs(&spun), "the sky turned");
    }

    #[test]
    fn live_probes_trace_within_their_budget() {
        let grid = ProbeGrid::new(Vec3::ZERO, Vec3::new(40.0, 10.0, 80.0), 1.0);
        let dims = grid.dims();
        let slices = grid.slices_per_frame(dims);
        let rays = slices as u64 * (dims[0] * dims[1]) as u64 * grid.rays as u64;
        assert!(slices >= 1 && slices <= dims[2]);
        assert!(rays <= grid.rays_per_frame as u64 || slices == 1, "{rays} rays a frame");
        // A budget too small for one slice still traces one, and a huge one no more than all.
        let tiny = ProbeGrid { rays_per_frame: 1, ..grid };
        assert_eq!(tiny.slices_per_frame(dims), 1);
        let huge = ProbeGrid { rays_per_frame: u32::MAX, ..grid };
        assert_eq!(huge.slices_per_frame(dims), dims[2]);
        // Baked probes keep their fixed pace.
        assert_eq!(ProbeGrid::baked(Vec3::ZERO, Vec3::splat(10.0), 1.0).slices_per_frame(dims), SLICES_PER_FRAME);
    }

    #[test]
    fn a_budget_too_small_for_a_slice_traces_rows_of_one() {
        let grid = ProbeGrid { rays: 32, ..ProbeGrid::new(Vec3::ZERO, Vec3::new(26.0, 9.0, 40.0), 1.0) };
        let dims = grid.dims();
        assert_eq!(dims[..2], [27, 10]);
        // A row is 27 probes of 32 rays, 864 rays.
        assert_eq!(grid.rows_within(dims, 4096, 0), 4);
        // Never none, and never past the slice's last row.
        assert_eq!(grid.rows_within(dims, 1, 0), 1);
        assert_eq!(grid.rows_within(dims, 4096, 8), 2);
        assert_eq!(grid.rows_within(dims, u32::MAX, 0), 10);
    }

    #[test]
    fn the_widest_grid_fits_in_a_cards_textures() {
        let grid = ProbeGrid::new(Vec3::ZERO, Vec3::splat(1000.0), 1.0);
        // The limit wgpu asks of a card, which the widest grid fits; and the least a card
        // may give, where it is cut down to fit.
        for most in [wgpu::Limits::default().max_texture_dimension_3d, wgpu::Limits::downlevel_defaults().max_texture_dimension_3d] {
            let dims = grid.dims_within(most);
            assert!(dims.iter().all(|n| *n >= 1));
            for i in 0..4 {
                let size = extent(i, dims, dims[2]);
                assert!(size.width <= most && size.height <= most && size.depth_or_array_layers <= most, "{size:?} within {most}");
            }
        }
        assert_eq!(grid.dims_within(2048), grid.dims());
        // A probe's tile holds its light, its place and its 36 directions, two to a texel.
        assert!(TILE[0] * TILE[1] >= 2 + 36 / 2);
    }

    #[test]
    fn a_grid_with_no_spacing_still_has_probes() {
        for spacing in [0.0, 1e-12, -1.0, f32::NAN, f32::INFINITY, 2.0] {
            let dims = ProbeGrid::new(Vec3::ZERO, Vec3::splat(10.0), spacing).dims();
            assert!(dims.iter().all(|n| (1..=MAX_PROBES_PER_AXIS).contains(n)), "{spacing}: {dims:?}");
        }
    }
}
