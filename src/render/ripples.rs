//! Ripples that answer what is done to the water: a square of it about the player, moved on by
//! its own waves many times a second on the card. Anything may push it, press on it, or fall in.
//!
//! What is in the water is not simulated. It takes up room: where it is deeper in than a moment
//! ago the water rises, and where it has gone from it sinks, and all else (the heap before a
//! wader, the wake behind, the rings) the water does itself. Waves of different lengths go at
//! different speeds, as they do on water (see `water_ripples.wgsl`), and are thrown back where the
//! water ends.

use glam::{DVec2, Vec2, Vec3};

use super::{gpu::Gpu, waves::Lie, Particle, Particles};
use crate::{ecs::ResMut, reflect::Reflect};

/// Where to say what touches the water. A resource: [`push`](Self::push) it each frame for each
/// thing that is in it, and [`splash`](Self::splash) when one falls in. Said of a place with no
/// [`Water`](super::Water), it does nothing.
#[derive(Debug, Reflect)]
#[reflect(name = "mira.Ripples", default)]
pub struct Ripples {
    /// How many squares the grid has along a side, and how wide one is, in metres. Ripples
    /// shorter than five squares are not seen.
    pub cells: u32,
    pub cell: f32,
    /// The middle of the grid: whom it goes along with. The camera, if nobody is named.
    #[reflect(skip)]
    pub about: Option<Vec3>,
    #[reflect(skip)]
    pushes: Vec<Push>,
    #[reflect(skip)]
    splashes: Vec<Splash>,
    #[reflect(skip)]
    drips: u32,
}

impl Default for Ripples {
    fn default() -> Self {
        Self { cells: 384, cell: 0.04, about: None, pushes: vec![], splashes: vec![], drips: 0 }
    }
}

/// Something that touches the water, for a frame.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Push {
    at: Vec3,
    radius: f32,
    /// How far down into the water it reaches, in metres.
    deep: f32,
    velocity: Vec3,
    /// How hard it blows down on it, in metres a second every second.
    press: f32,
    foam: f32,
    /// How deep a hollow it has struck, in metres.
    hollow: f32,
}

#[derive(Clone, Copy, Debug)]
struct Splash {
    at: Vec3,
    radius: f32,
    strength: f32,
}

/// The most that may touch it in a frame: the rest are lost.
pub(crate) const MOST: usize = 48;
/// How long the grid goes on after the last thing has touched it, in seconds.
const CALMS: f32 = 14.0;
/// How long a step of it is; and how many are made in a frame at most.
pub(crate) const STEP: f32 = 1.0 / 60.0;
const MOST_STEPS: u32 = 5;

impl Ripples {
    /// Something stands or goes in the water this frame: about where its middle meets the
    /// surface, how wide it is there, how far down it reaches (its `strength`, in metres), and how
    /// it moves, up and down too. Say it every frame for as long as it is there.
    pub fn push(&mut self, at: Vec3, radius: f32, strength: f32, velocity: Vec3) {
        self.take(Push { at, radius, deep: strength, velocity, ..Default::default() });
    }

    /// Air or water is blown down on the surface, as under a jet: how wide, and how hard, in
    /// metres a second every second.
    pub fn press(&mut self, at: Vec3, radius: f32, strength: f32) {
        self.take(Push { at, radius, press: strength, foam: (strength / 110.0).clamp(0.0, 0.8), ..Default::default() });
    }

    /// Froth is left on the water, 0 to 1.
    pub fn froth(&mut self, at: Vec3, radius: f32, amount: f32) {
        self.take(Push { at, radius, foam: amount, ..Default::default() });
    }

    /// Something has struck the water: how wide it is, and how fast it was, in metres a second.
    /// A hollow with a rim, froth, and drops that are thrown up and fall back. The drops come wherever
    /// it is called: whether there is water there is for the caller to know.
    pub fn splash(&mut self, at: Vec3, radius: f32, strength: f32) {
        let strength = strength.clamp(0.0, 20.0);
        let hollow = (radius * 0.5 * strength / (1.0 + 0.2 * strength)).min(0.45);
        self.take(Push { at, radius: radius * 1.25, hollow, foam: (strength * 0.24 - 0.1).clamp(0.0, 1.0), ..Default::default() });
        if self.splashes.len() < MOST && at.is_finite() {
            self.splashes.push(Splash { at, radius, strength });
        }
    }

    /// Where the water has been touched so far in this frame, how wide and how deep, and where
    /// something has struck it.
    #[cfg(test)]
    #[allow(clippy::type_complexity)]
    pub(crate) fn told(&self) -> (Vec<(Vec3, f32, f32, Vec3)>, Vec<Vec3>) {
        (self.pushes.iter().filter(|push| push.deep > 0.0).map(|push| (push.at, push.radius, push.deep, push.velocity)).collect(), self.splashes.iter().map(|splash| splash.at).collect())
    }

    /// As drawing them does.
    #[cfg(test)]
    pub(crate) fn forget(&mut self) {
        self.pushes.clear();
        self.splashes.clear();
    }

    fn take(&mut self, push: Push) {
        let sound = push.at.is_finite() && push.velocity.is_finite() && [push.radius, push.deep, push.press, push.foam, push.hollow].iter().all(|v| v.is_finite());
        if sound && push.radius > 0.0 && self.pushes.len() < MOST {
            self.pushes.push(push);
        }
    }
}

/// Throws up the drops of what has fallen in since the last frame.
pub(crate) fn throw_spray(mut ripples: ResMut<Ripples>, mut particles: ResMut<Particles>) {
    let ripples = &mut *ripples;
    for Splash { at, radius, strength } in ripples.splashes.drain(..) {
        let drops = (strength * 95.0 * (radius / 0.25).clamp(0.15, 3.0)).min(800.0) as u32;
        for k in 0..drops {
            ripples.drips = ripples.drips.wrapping_add(1);
            let turn = k as f32 * 2.399_963 + particles.random();
            let (a, b, c) = (particles.random(), particles.random(), particles.random());
            let way = Vec3::new(turn.cos(), 0.0, turn.sin());
            // A crown of drops, thrown up and out from the rim, the most of them low.
            let up = strength * (0.18 + 0.5 * a * a);
            let out = strength * (0.1 + 0.26 * b);
            let from = at + way * radius * (0.7 + 0.5 * c);
            let fine = k % 5 == 0;
            let puff = particles.puff(from, way * out + Vec3::Y * up);
            particles.emit(if fine {
                // A veil of fine ones.
                Particle { life: 0.35 + 0.05 * strength + 0.3 * b, size: (0.05 + 0.07 * c) * (0.4 + 0.1 * strength).min(1.3), spread: 3.2, color: Vec3::splat(0.9), opacity: 0.32, rise: -0.3, drag: 3.2, ..puff }
            } else {
                Particle { life: 0.12 + up * 0.21, size: 0.007 + 0.022 * c * c * c, spread: 1.0, color: Vec3::splat(1.0), opacity: 0.9, rise: 0.0, drag: 0.25, fall: 9.81, ..puff }
            });
        }
    }
}

/// Must match `Push` in `water_ripples.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct PushRaw {
    /// Where, in squares from the grid's corner; how wide, in squares; and froth.
    place: [f32; 4],
    /// How far it has come in this frame, in squares, how deep it reaches, and how it presses.
    came: [f32; 4],
    /// The hollow it strikes, and how far down it goes in this frame, in metres.
    more: [f32; 4],
}

/// Must match `Step` in `water_ripples.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct StepRaw {
    scroll: [i32; 2],
    cells: u32,
    count: u32,
    /// How long the step is, how wide a square, and which part of the frame it is, from and to.
    time: [f32; 4],
}

/// What the grid does in a frame.
#[derive(Default)]
pub(crate) struct Moves {
    pub steps: Vec<StepRaw>,
    pub pushes: Vec<PushRaw>,
    /// Nothing is known of what it held before.
    pub afresh: bool,
}

/// Where the grid lies, on the plane of the water ([`Lie`]), and whether anything stirs in it.
#[derive(Default)]
pub(crate) struct Grid {
    pub cells: u32,
    pub cell: f32,
    /// Its corner, in squares.
    corner: Option<[i64; 2]>,
    /// The height that levels are measured from.
    pub level: f32,
    awake: f32,
    owed: f32,
}

impl Grid {
    pub fn stirs(&self) -> bool {
        self.awake > 0.0 && self.corner.is_some()
    }

    /// Its corner on the plane, in metres.
    pub fn corner(&self) -> DVec2 {
        let corner = self.corner.unwrap_or_default();
        DVec2::new(corner[0] as f64, corner[1] as f64) * self.cell as f64
    }

    pub fn wide(&self) -> f32 {
        self.cells as f32 * self.cell
    }

    /// Takes in what has touched the water this frame, and says what there is to do.
    pub fn take(&mut self, ripples: &mut Ripples, lie: &Lie, camera: Vec3, dt: f32) -> Moves {
        let mut moves = Moves::default();
        let pushes: Vec<Push> = std::mem::take(&mut ripples.pushes);
        self.awake = if pushes.is_empty() { (self.awake - dt).max(0.0) } else { CALMS };
        let (cells, cell) = (ripples.cells.clamp(32, 1024) / 8 * 8, if ripples.cell.is_finite() { ripples.cell.clamp(0.005, 2.0) } else { 0.05 });
        if (cells, cell) != (self.cells, self.cell) {
            (self.cells, self.cell, self.corner) = (cells, cell, None);
        }
        if self.awake <= 0.0 {
            // Next time it begins as calm as it has become.
            self.corner = None;
            return moves;
        }
        let about = ripples.about.unwrap_or(camera);
        self.level = about.y;
        let middle = lie.place(Vec2::new(about.x, about.z)) / cell as f64;
        let half = cells as f64 * 0.5;
        // It goes along eight squares at a time.
        let to = |x: f64| ((x - half) / 8.0).round() as i64 * 8;
        let corner = [to(middle.x), to(middle.y)];
        let was = self.corner.replace(corner);
        moves.afresh = was.is_none();
        let was = was.unwrap_or(corner);
        let mut scroll = [corner[0] - was[0], corner[1] - was[1]];
        if scroll.iter().any(|by| by.abs() >= cells as i64) {
            (scroll, moves.afresh) = ([0, 0], true);
        }
        self.owed = (self.owed + dt.clamp(0.0, 1.0)).min(STEP * MOST_STEPS as f32);
        let steps = (self.owed / STEP).floor() as u32;
        self.owed -= steps as f32 * STEP;
        moves.pushes = pushes
            .iter()
            .map(|push| {
                let at = lie.place(Vec2::new(push.at.x, push.at.z)) / cell as f64 - DVec2::new(corner[0] as f64, corner[1] as f64);
                let came = lie.way(Vec2::new(push.velocity.x, push.velocity.z)) * dt.min(0.2) / cell;
                PushRaw {
                    place: [at.x as f32, at.y as f32, (push.radius / cell).max(1.2), push.foam.clamp(0.0, 1.0)],
                    came: [came.x, came.y, push.deep.clamp(0.0, 1.2), push.press.clamp(-200.0, 200.0)],
                    more: [push.hollow, if push.deep > 0.0 { (-push.velocity.y * dt.min(0.2)).clamp(-0.2, 0.2) } else { 0.0 }, 0.0, 0.0],
                }
            })
            .collect();
        // In a frame too short for a step, a grid that has gone along is still moved, and what
        // touches it still felt.
        let made = if scroll != [0, 0] || moves.afresh || !moves.pushes.is_empty() { steps.max(1) } else { steps };
        moves.steps = (0..made)
            .map(|k| StepRaw {
                scroll: if k == 0 { [scroll[0] as i32, scroll[1] as i32] } else { [0, 0] },
                cells,
                count: moves.pushes.len() as u32,
                time: [if steps == 0 { 0.0 } else { STEP }, cell, k as f32 / made as f32, (k + 1) as f32 / made as f32],
            })
            .collect();
        moves
    }
}

/// The two pictures of the water's height, and what moves it on from the one to the other.
pub(crate) struct Simulation {
    pipeline: Moving,
    layout: wgpu::BindGroupLayout,
    steps: wgpu::Buffer,
    pushes: wgpu::Buffer,
    held: Option<Held>,
}

/// Worked out by a compute shader, or drawn: see [`Gpu::draws_pictures`].
enum Moving {
    Computed(wgpu::ComputePipeline),
    Drawn(wgpu::RenderPipeline),
}

pub(crate) struct Held {
    cells: u32,
    heights: [wgpu::TextureView; 2],
    /// How deep the water is in each square, and how high it stands.
    pub bed: wgpu::TextureView,
    now: usize,
}

pub(crate) const HEIGHTS: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
pub(crate) const BED: wgpu::TextureFormat = wgpu::TextureFormat::Rg16Float;
/// How far apart the steps of a frame lie in their buffer.
const APART: u64 = 256;

impl Simulation {
    pub fn new(gpu: &Gpu) -> Self {
        Self::on(&gpu.device, &gpu.picture_shader(crate::shader!("water_ripples.wgsl")), gpu.draws_pictures())
    }

    fn on(device: &wgpu::Device, module: &wgpu::ShaderModule, drawn: bool) -> Self {
        let visibility = if drawn { wgpu::ShaderStages::FRAGMENT } else { wgpu::ShaderStages::COMPUTE };
        let entry = |binding, ty| wgpu::BindGroupLayoutEntry { binding, visibility, ty, count: None };
        let picture = wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: false }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("ripples"),
            entries: &[
                entry(0, wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: true, min_binding_size: wgpu::BufferSize::new(std::mem::size_of::<StepRaw>() as u64) }),
                entry(1, wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Storage { read_only: true }, has_dynamic_offset: false, min_binding_size: None }),
                entry(2, picture),
                entry(3, picture),
                entry(4, wgpu::BindingType::StorageTexture { access: wgpu::StorageTextureAccess::WriteOnly, format: HEIGHTS, view_dimension: wgpu::TextureViewDimension::D2 }),
            ][..if drawn { 4 } else { 5 }],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("ripples"), bind_group_layouts: &[Some(&layout)], immediate_size: 0 });
        let pipeline = if drawn {
            Moving::Drawn(super::water::whole_picture(device, "ripples", &pipeline_layout, module, "move_on", HEIGHTS))
        } else {
            Moving::Computed(device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some("ripples"),
                layout: Some(&pipeline_layout),
                module,
                entry_point: Some("move_on"),
                compilation_options: Default::default(),
                cache: None,
            }))
        };
        let buffer = |label, size, usage| device.create_buffer(&wgpu::BufferDescriptor { label: Some(label), size, usage: usage | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        Self {
            pipeline,
            layout,
            steps: buffer("steps of the ripples", APART * (MOST_STEPS as u64 + 1), wgpu::BufferUsages::UNIFORM),
            pushes: buffer("what touches the water", (MOST * std::mem::size_of::<PushRaw>()) as u64, wgpu::BufferUsages::STORAGE),
            held: None,
        }
    }

    /// The pictures for a grid of so many squares.
    pub fn hold(&mut self, device: &wgpu::Device, cells: u32) -> &Held {
        if self.held.as_ref().is_none_or(|held| held.cells != cells) {
            let make = |label, format, usage| {
                let size = wgpu::Extent3d { width: cells, height: cells, depth_or_array_layers: 1 };
                let texture = device.create_texture(&wgpu::TextureDescriptor { label: Some(label), size, mip_level_count: 1, sample_count: 1, dimension: wgpu::TextureDimension::D2, format, usage: usage | wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::COPY_DST, view_formats: &[] });
                texture.create_view(&Default::default())
            };
            let written = if matches!(self.pipeline, Moving::Drawn(_)) { wgpu::TextureUsages::RENDER_ATTACHMENT } else { wgpu::TextureUsages::STORAGE_BINDING };
            let heights = [(); 2].map(|_| make("height of the ripples", HEIGHTS, written));
            self.held = Some(Held { cells, heights, bed: make("bed of the ripples", BED, wgpu::TextureUsages::RENDER_ATTACHMENT), now: 0 });
        }
        self.held.as_ref().expect("made above")
    }

    /// The water as it stands: height, speed, froth.
    pub fn now(&self) -> Option<&wgpu::TextureView> {
        self.held.as_ref().map(|held| &held.heights[held.now])
    }

    /// Moves the water on. The bed must have been drawn.
    pub fn go(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, encoder: &mut wgpu::CommandEncoder, moves: &Moves) {
        let Some(held) = &mut self.held else { return };
        if moves.steps.is_empty() {
            return;
        }
        for (k, step) in moves.steps.iter().enumerate() {
            // What it held before is of no use: it is looked for where there is nothing.
            let scroll = if k == 0 && moves.afresh { [1 << 20; 2] } else { step.scroll };
            queue.write_buffer(&self.steps, k as u64 * APART, bytemuck::bytes_of(&StepRaw { scroll, ..*step }));
        }
        queue.write_buffer(&self.pushes, 0, bytemuck::cast_slice(&moves.pushes));
        let groups = [0, 1].map(|from: usize| {
            let whole = |binding, resource| wgpu::BindGroupEntry { binding, resource };
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("ripples"),
                layout: &self.layout,
                entries: &[
                    whole(0, wgpu::BindingResource::Buffer(wgpu::BufferBinding { buffer: &self.steps, offset: 0, size: wgpu::BufferSize::new(std::mem::size_of::<StepRaw>() as u64) })),
                    whole(1, self.pushes.as_entire_binding()),
                    whole(2, wgpu::BindingResource::TextureView(&held.heights[from])),
                    whole(3, wgpu::BindingResource::TextureView(&held.bed)),
                    whole(4, wgpu::BindingResource::TextureView(&held.heights[1 - from])),
                ][..if matches!(self.pipeline, Moving::Drawn(_)) { 4 } else { 5 }],
            })
        });
        match &self.pipeline {
            Moving::Computed(pipeline) => {
                let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor { label: Some("ripples"), timestamp_writes: None });
                pass.set_pipeline(pipeline);
                for k in 0..moves.steps.len() {
                    pass.set_bind_group(0, &groups[held.now], &[(k as u64 * APART) as u32]);
                    pass.dispatch_workgroups(held.cells.div_ceil(8), held.cells.div_ceil(8), 1);
                    held.now = 1 - held.now;
                }
            }
            Moving::Drawn(pipeline) => {
                for k in 0..moves.steps.len() {
                    let mut pass = super::water::onto(encoder, "ripples", &held.heights[1 - held.now]);
                    pass.set_pipeline(pipeline);
                    pass.set_bind_group(0, &groups[held.now], &[(k as u64 * APART) as u32]);
                    pass.draw(0..3, 0..1);
                    held.now = 1 - held.now;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Mat4;

    /// What is asked of the grid, without a card.
    #[test]
    fn the_grid_goes_along_and_wakes_and_sleeps() {
        let (mut grid, mut ripples, mut lie) = (Grid::default(), Ripples::default(), Lie::default());
        let still = grid.take(&mut ripples, &lie, Vec3::ZERO, 0.02);
        assert!(still.steps.is_empty() && !grid.stirs(), "nothing has touched it");
        ripples.about = Some(Vec3::new(100.0, 3.0, 50.0));
        ripples.push(Vec3::new(101.0, 3.0, 50.0), 0.2, 0.5, Vec3::X);
        let first = grid.take(&mut ripples, &lie, Vec3::ZERO, 0.02);
        assert!(first.afresh && first.steps.len() == 1 && first.pushes.len() == 1 && grid.stirs());
        let at = first.pushes[0].place;
        assert!((at[0] - 217.0).abs() < 5.0 && (at[1] - 192.0).abs() < 5.0, "a metre from the middle: {at:?}");
        // Two metres on, the grid has gone two metres, and says so once.
        ripples.about = Some(Vec3::new(102.0, 3.0, 50.0));
        ripples.push(Vec3::new(101.0, 3.0, 50.0), 0.2, 0.5, Vec3::X);
        let next = grid.take(&mut ripples, &lie, Vec3::ZERO, 0.05);
        assert!((next.steps[0].scroll[0] - 50).abs() < 8 && next.steps[0].scroll[1] == 0);
        assert!(next.steps.len() == 3 && next.steps[1].scroll == [0, 0] && !next.afresh, "{:?}", next.steps);
        // All of it moved at once, it is where it was over the ground.
        let by = Mat4::from_rotation_y(1.0) * Mat4::from_translation(Vec3::new(-96.0, 0.0, -32.0));
        let about = ripples.about.unwrap();
        lie.shift(by, about);
        ripples.about = Some(by.transform_point3(about));
        ripples.push(by.transform_point3(Vec3::new(101.0, 3.0, 50.0)), 0.2, 0.5, by.transform_vector3(Vec3::X));
        let moved = grid.take(&mut ripples, &lie, Vec3::ZERO, 0.05);
        assert_eq!(moved.steps[0].scroll, [0, 0]);
        for k in 0..3 {
            assert!((moved.pushes[0].place[k] - next.pushes[0].place[k]).abs() < 0.01 && (moved.pushes[0].came[k] - next.pushes[0].came[k]).abs() < 0.01);
        }
        // Left alone it goes on for a while, and then sleeps.
        assert!(!grid.take(&mut ripples, &lie, Vec3::ZERO, 0.05).steps.is_empty());
        for _ in 0..400 {
            grid.take(&mut ripples, &lie, Vec3::ZERO, 0.05);
        }
        assert!(!grid.stirs());
    }

    #[test]
    fn what_is_no_number_does_not_reach_the_water() {
        let mut ripples = Ripples::default();
        ripples.push(Vec3::NAN, 0.2, 0.5, Vec3::X);
        ripples.push(Vec3::ZERO, f32::INFINITY, 0.5, Vec3::X);
        ripples.push(Vec3::ZERO, 0.2, 0.5, Vec3::NAN);
        ripples.press(Vec3::ZERO, -1.0, 3.0);
        assert!(ripples.pushes.is_empty());
        (0..200).for_each(|_| ripples.push(Vec3::ZERO, 0.2, 0.5, Vec3::X));
        assert_eq!(ripples.pushes.len(), MOST);
    }

    /// A card with no window, or none where there is no card at all to be had.
    struct Card {
        device: wgpu::Device,
        queue: wgpu::Queue,
        simulation: Simulation,
        cells: u32,
    }

    impl Card {
        fn open(cells: u32, drawn: bool) -> Option<Self> {
            let (device, queue) = crate::render::card()?;
            let text = crate::render::ShaderLibrary::engine().compose(crate::shader!("water_ripples.wgsl").embedded, if drawn { &["DRAWN"] } else { &[] }).unwrap();
            let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: None, source: wgpu::ShaderSource::Wgsl(text.into()) });
            let mut simulation = Simulation::on(&device, &module, drawn);
            simulation.hold(&device, cells);
            Some(Self { device, queue, simulation, cells })
        }

        /// How deep the water is, square by square, and how high it stands.
        fn dig(&self, bed: impl Fn(u32, u32) -> (f32, f32)) {
            let all: Vec<[half::f16; 2]> = (0..self.cells * self.cells).map(|i| bed(i % self.cells, i / self.cells)).map(|(a, b)| [half::f16::from_f32(a), half::f16::from_f32(b)]).collect();
            let bed = &self.simulation.held.as_ref().unwrap().bed;
            self.queue.write_texture(
                bed.texture().as_image_copy(),
                bytemuck::cast_slice(&all),
                wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(self.cells * 4), rows_per_image: None },
                bed.texture().size(),
            );
        }

        fn go(&mut self, steps: usize, pushes: &[PushRaw], afresh: bool) {
            let cells = self.cells;
            let step = StepRaw { scroll: [0, 0], cells, count: pushes.len() as u32, time: [STEP, 0.05, 0.0, 1.0] };
            let mut encoder = self.device.create_command_encoder(&Default::default());
            if afresh {
                self.simulation.go(&self.device, &self.queue, &mut encoder, &Moves { steps: vec![step], pushes: pushes.to_vec(), afresh });
            }
            self.queue.submit([encoder.finish()]);
            for _ in 0..steps {
                let mut encoder = self.device.create_command_encoder(&Default::default());
                self.simulation.go(&self.device, &self.queue, &mut encoder, &Moves { steps: vec![step], pushes: if afresh { vec![] } else { pushes.to_vec() }, afresh: false });
                self.queue.submit([encoder.finish()]);
            }
        }

        fn read(&self) -> Vec<[f32; 4]> {
            let row = (self.cells * 8).next_multiple_of(256);
            let buffer = self.device.create_buffer(&wgpu::BufferDescriptor { label: None, size: (row * self.cells) as u64, usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
            let mut encoder = self.device.create_command_encoder(&Default::default());
            let texture = self.simulation.now().unwrap().texture();
            encoder.copy_texture_to_buffer(texture.as_image_copy(), wgpu::TexelCopyBufferInfo { buffer: &buffer, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: None } }, texture.size());
            self.queue.submit([encoder.finish()]);
            buffer.slice(..).map_async(wgpu::MapMode::Read, |done| done.unwrap());
            self.device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
            let data = buffer.slice(..).get_mapped_range().unwrap();
            (0..self.cells).flat_map(|y| bytemuck::cast_slice::<u8, [half::f16; 4]>(&data[(y * row) as usize..(y * row + self.cells * 8) as usize]).to_vec()).map(|v| v.map(half::f16::to_f32)).collect()
        }

        fn push(&self, x: f32, y: f32, wide: f32) -> PushRaw {
            PushRaw { place: [x, y, wide, 0.0], ..Default::default() }
        }
    }

    /// On the card itself: calm water stays so; what is dropped in it makes rings that go as fast as
    /// waves of their length do, get no larger, and die; and they do not go through a wall.
    #[test]
    fn rings_go_out_at_their_own_speed_and_stop_at_walls() {
        for drawn in [false, true] {
            rings_go_out(drawn);
        }
    }

    /// Whether a card works it out or draws it, the water is the same.
    #[test]
    fn drawn_or_computed_it_is_the_same_water() {
        let both = [false, true].map(|drawn| {
            let mut card = Card::open(256, drawn)?;
            card.dig(|x, y| if (x / 40 + y / 60) % 5 == 4 { (-1.0, 0.0) } else { (0.2 + x as f32 / 200.0, 0.0) });
            let push = PushRaw { came: [2.0, 1.0, 0.6, 0.4], more: [0.08, 0.1, 0.0, 0.0], place: [90.0, 110.0, 6.0, 0.5] };
            card.go(0, &[push], true);
            card.go(60, &[push], false);
            Some(card.read())
        });
        let [Some(computed), Some(drawn)] = both else {
            return eprintln!("no card here to try the ripples on");
        };
        let far = computed.iter().zip(&drawn).flat_map(|(a, b)| (0..4).map(move |k| (a[k] - b[k]).abs())).fold(0.0, f32::max);
        assert!(computed.iter().any(|v| v[0].abs() > 0.01), "there is something to tell apart");
        assert!(far < 0.004, "they differ by {far}");
    }

    fn rings_go_out(drawn: bool) {
        let Some(mut card) = Card::open(256, drawn) else {
            return eprintln!("no card here to try the ripples on");
        };
        // Two pools a metre deep, and a wall four squares thick between them.
        let pool = |x: u32| if (200..204).contains(&x) { (-1.0, 0.0) } else { (1.0, 0.0) };
        card.dig(|x, _| pool(x));
        card.go(20, &[], true);
        assert!(card.read().iter().all(|v| v[0] == 0.0), "calm water stays calm");
        let drop = PushRaw { more: [0.1, 0.0, 0.0, 0.0], ..card.push(165.0, 128.0, 4.0) };
        card.go(0, &[drop], true);
        // Where the first high ring is, on the line away from the wall, at two moments.
        let crest = |all: &[[f32; 4]]| (0..100usize).map(|r| (all[128 * 256 + 165 - r][0] * (r as f32).sqrt(), r)).max_by(|a, b| a.0.total_cmp(&b.0)).unwrap();
        let energy = |all: &[[f32; 4]]| all.iter().map(|v| v[0] * v[0]).sum::<f32>();
        card.go(45, &[], false);
        let early = card.read();
        card.go(30, &[], false);
        let late = card.read();
        let (a, b) = (crest(&early).1, crest(&late).1);
        let speed = (b as f32 - a as f32) * 0.05 / 0.5;
        println!("rings go {speed} m/s, {} high at last", crest(&late).0);
        // Rings half a metre or so from crest to crest: groups of them go at half a wave's pace, and
        // the crests at most at that of the longest there are.
        assert!((0.35..2.6).contains(&speed), "{speed} m/s, from {a} to {b} squares off");
        assert!(energy(&late) > 0.0 && energy(&late) < energy(&early) * 1.2);
        card.go(120, &[], false);
        let last = card.read();
        assert!(last.iter().enumerate().all(|(i, v)| i % 256 < 204 || v[0].abs() < 1e-5), "nothing has gone through the wall");
        assert!(last.iter().enumerate().any(|(i, v)| (190..200).contains(&(i % 256)) && v[0].abs() > 1e-4), "though it has got there");
        card.go(1200, &[], false);
        let end = card.read();
        assert!(end.iter().all(|v| v[0].is_finite() && v[0].abs() < 0.002), "and in the end it is calm: {}", end.iter().fold(0.0f32, |m, v| m.max(v[0].abs())));
    }

    /// Whoever wades has water heaped up before them and a hollow behind, and leaves a wake.
    #[test]
    fn a_wader_has_a_heap_before_and_a_hollow_behind() {
        let Some(mut card) = Card::open(256, false) else {
            return eprintln!("no card here to try the ripples on");
        };
        card.dig(|_, _| (0.8, 0.0));
        card.go(0, &[], true);
        // A metre and a tenth a second, along x.
        let each = 1.1 * STEP / 0.05;
        for k in 0..150 {
            let push = PushRaw { came: [each, 0.0, 0.8, 0.0], ..card.push(90.0 + k as f32 * each, 128.0, 4.5) };
            card.go(1, &[push], false);
        }
        let all = card.read();
        let at = 90.0 + 149.0 * each;
        let of = |by: f32, aside: usize| all[(128 + aside) * 256 + (at + by) as usize][0];
        let (before, behind) = (of(4.0, 0), (1..9).map(|k| of(-(k as f32), 0)).fold(1.0, f32::min));
        println!("{before} m before, {behind} m behind");
        println!("{:?}", (-30..30).map(|k| (of(k as f32, 0) * 1000.0).round()).collect::<Vec<_>>());
        println!("{:?}", (0..40).map(|k| (of(-12.0, k) * 1000.0).round()).collect::<Vec<_>>());
        assert!((0.008..0.12).contains(&before), "a heap of some centimetres: {before}");
        assert!((-0.14..-0.008).contains(&behind), "and a hollow: {behind}");
        let wake = (10..70).flat_map(|back| (0..40).map(move |aside| (back, aside))).map(|(back, aside)| of(-(back as f32), aside).abs()).fold(0.0, f32::max);
        assert!(wake > 0.004, "a wake behind: {wake}");
        let ahead = (30..90).map(|on| of(on as f32, 0).abs()).fold(0.0, f32::max);
        assert!(ahead < wake * 0.6, "and little ahead: {ahead}");
    }
}
