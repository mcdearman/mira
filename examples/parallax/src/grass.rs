//! Grass grown on the card about the eye: a blade is placed by the vertex shader from a hash
//! of its patch and number, the heights of the land, and a map of how it grows there.

use mira::{
    glam::{Mat4, Vec2, Vec3, Vec3Swizzles, Vec4},
    prelude::*,
    render::{main_depth_state, main_multisample, DrawFunctions, Gpu, Passage, Porthole, RenderFrame, Space, ViewBinding, HDR_FORMAT},
};
use wgpu::util::DeviceExt;

use crate::{
    case,
    globe::{Frame, Spot},
    land::{Land, Stand, HOME, RING},
    noise::{lerp, rolling, smoothstep},
    quality::Quality,
};

const PATCH: f32 = 4.0;
const BLADES: u32 = 6000;
/// Patches nearer than this have every blade; beyond it there are fewer, and wider, and `Quality`
/// says how far they go on and what part of them all there is.
const FULL: f32 = 8.0;
const MOST: usize = 1024;
/// The maps' side, in samples, and metres between them.
const SIDE: u32 = 256;
const STEP: f32 = 0.9;

/// How the grass of a place looks.
#[derive(Clone, Copy, Debug)]
pub struct MeadowSpec {
    pub tall: f32,
    pub green: Vec3,
    pub dry: Vec3,
    pub wind: Vec2,
}

impl MeadowSpec {
    pub fn downs() -> Self {
        Self { tall: 0.62, green: Vec3::new(0.085, 0.135, 0.028), dry: Vec3::new(0.36, 0.29, 0.14), wind: Vec2::new(0.32, 0.12) }
    }
}

/// The grass about a place, before it is on the card.
#[derive(Clone)]
pub struct Meadow {
    spec: MeadowSpec,
    /// The middle of it, in the scene.
    middle: Vec2,
    /// How far the scene's nought has gone along with the traveller: the blades are numbered
    /// from where it was at first, and so are the same ones after.
    gone: Vec2,
    heights: Vec<f32>,
    cover: Vec<u8>,
}

impl Meadow {
    /// What grows about a place in a frame.
    pub fn about(land: &Land, frame: &Frame, middle: Vec2, gone: Vec2) -> Self {
        let count = (SIDE * SIDE) as usize;
        let first = middle - (SIDE - 1) as f32 * STEP * 0.5;
        let (mut heights, mut cover) = (vec![0.0; count], vec![[0u8; 4]; count]);
        // In four parts at once: it is some seconds of work for one.
        let part = count.div_ceil(4);
        std::thread::scope(|scope| {
            for (n, (heights, cover)) in heights.chunks_mut(part).zip(cover.chunks_mut(part)).enumerate() {
                scope.spawn(move || {
                    for (k, (height, cover)) in heights.iter_mut().zip(cover).enumerate() {
                        let i = (n * part + k) as u32;
                        let p = first + Vec2::new((i % SIDE) as f32, (i / SIDE) as f32) * STEP;
                        let (spot, level) = frame.over(&land.globe, p);
                        let stand = land.stand(spot, STEP * 0.4);
                        *height = (stand.high as f64 - level) as f32;
                        *cover = grows(land, spot, &stand).map(|c| (c.clamp(0.0, 1.0) * 255.0 + 0.5) as u8);
                    }
                });
            }
        });
        let cover = cover.into_flattened();
        Self { spec: MeadowSpec::downs(), middle, gone, heights, cover }
    }
}

/// How thick the grass grows at a spot, how dry it is, how tall, and how lush: how bright its
/// green; each from 0 to 1.
fn grows(land: &Land, spot: Spot, stand: &Stand) -> [f32; 4] {
    let at = spot.at;
    let n = |size: f32, octaves: u32, seed: u32| rolling(at, size, octaves, 0.5, 0.0, seed);
    let drift = n(14.0, 3, 5) * 0.5 + 0.5;
    // Not on rock, nor by the sea, and shorter where the wind is.
    let ground = smoothstep(0.45, 0.2, stand.rock) * stand.water.map_or(1.0, |water| smoothstep(0.6, 2.5, stand.high - water)) * smoothstep(900.0, 500.0, stand.high);
    let [dry, cold] = land.climate(spot);
    let ground = ground * (1.0 - smoothstep(0.35, 0.8, dry)) * (1.0 - smoothstep(0.1, 0.5, cold));
    let mut out = [0.97 * ground, 0.1 + drift * 0.25, (0.35 + drift * 0.65) * lerp(1.0, 0.45, smoothstep(120.0, 500.0, stand.high)), 0.5 + 0.5 * (n(9.0, 2, 6) * 0.9 + n(2.0, 2, 8) * 0.5)];
    if spot.side == HOME.side && at.length_squared() < 10_000.0 {
        let p = at.as_vec2();
        let r = (p - RING).length();
        // Trodden short between the ship and the stones, and round the ring.
        let path = smoothstep(2.6, 0.7, (p.x - (p.y * 0.21).sin() * 0.7).abs()) * smoothstep(24.0, 18.0, p.y) * smoothstep(-0.5, 1.0, p.y);
        let within = smoothstep(17.5, 14.5, r) * 0.6;
        let short = path.max(within);
        out[0] -= path * 0.25;
        out[1] += short * 0.25;
        out[2] = lerp(out[2], 0.1, short);
    }
    // None grows under the ship.
    let (ship, heading) = land.pad.map_or((HOME, 0.0), |pad| (pad.spot, pad.heading));
    if land.globe.apart(ship, spot) < 6.0 {
        let q = land.globe.way(spot) - land.globe.way(ship);
        let (x, y) = Frame::standing(&land.globe, ship, 0.0, heading as f64).turn.transpose().mul_vec3(q * land.globe.radius).xz().as_vec2().into();
        let edge = (Vec2::new(x, y) - Vec2::new(0.0, -case::DEPTH * 0.5)).abs() - Vec2::new(case::WIDTH, case::DEPTH) * 0.5 - Vec2::splat(0.25);
        out[0] *= smoothstep(0.0, 0.35, edge.x.max(edge.y));
    }
    out
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Params {
    // Patch size, blades to a patch, metres between samples, samples along a side.
    grid: [f32; 4],
    // The first sample's place, and where the grass begins to end and ends.
    extent: [f32; 4],
    wind: [f32; 4],
    green: [f32; 4],
    dry: [f32; 4],
}

struct Grass {
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    patches: wgpu::Buffer,
    params: wgpu::Buffer,
    sampler: wgpu::Sampler,
    reach: f32,
    grown: Option<wgpu::BindGroup>,
    /// What is grown.
    meadow: Option<Meadow>,
    /// For each patch: which it is, how many blades, and how many corners each has.
    draws: Vec<(u32, u32, u32)>,
}

/// How many corners a blade is drawn with: fewer where fewer blades, and so farther ones,
/// are drawn. The shader works it out the same way.
fn corners(part: f32) -> u32 {
    if part > 0.5 {
        9
    } else if part > 0.14 {
        5
    } else {
        3
    }
}

pub fn plugin(app: &mut App) {
    app.add_systems(Stage::Prepare, prepare);
    app.world.resource_mut::<DrawFunctions>().0.push(draw);
}

/// Moves what is grown with a scene that is moved by whole steps of the grass and hardly turned. If
/// it is turned, nothing grows until something new does.
pub fn carry(world: &mut World, by: Mat4, gone: Vec2) {
    let Some(meadow) = world.get_resource_mut::<Grass>().and_then(|grass| grass.meadow.take()) else { return };
    let ahead = by.transform_vector3(Vec3::Z);
    let moved = (ahead.x.abs() < 0.01 && ahead.z > 0.0).then(|| {
        let first = meadow.middle - (SIDE - 1) as f32 * STEP * 0.5;
        let heights = meadow.heights.iter().enumerate().map(|(i, high)| by.transform_point3(Vec3::new(first.x + (i as u32 % SIDE) as f32 * STEP, *high, first.y + (i as u32 / SIDE) as f32 * STEP)).y).collect();
        let middle = by.transform_point3(Vec3::new(meadow.middle.x, 0.0, meadow.middle.y));
        Meadow { middle: (Vec2::new(middle.x, middle.z) / PATCH).round() * PATCH, gone, heights, ..meadow }
    });
    grow(world, moved);
}

/// Grows a meadow in place of the last, or none.
pub fn grow(world: &mut World, meadow: Option<Meadow>) {
    if !world.contains_resource::<Grass>() {
        if meadow.is_none() {
            return;
        }
        let made = build(world);
        world.insert_resource(made);
    }
    let gpu = world.resource::<Gpu>();
    let grass = world.resource::<Grass>();
    let grown = meadow.as_ref().map(|meadow| {
        let device = &gpu.device;
        let picture = |label, format, data: &[u8]| {
            let size = wgpu::Extent3d { width: SIDE, height: SIDE, depth_or_array_layers: 1 };
            let texture = device.create_texture_with_data(
                &gpu.queue,
                &wgpu::TextureDescriptor { label: Some(label), size, mip_level_count: 1, sample_count: 1, dimension: wgpu::TextureDimension::D2, format, usage: wgpu::TextureUsages::TEXTURE_BINDING, view_formats: &[] },
                Default::default(),
                data,
            );
            texture.create_view(&Default::default())
        };
        let heights = picture("grass heights", wgpu::TextureFormat::R32Float, bytemuck::cast_slice(&meadow.heights));
        let cover = picture("grass cover", wgpu::TextureFormat::Rgba8Unorm, &meadow.cover);
        let first = meadow.middle - (SIDE - 1) as f32 * STEP * 0.5;
        let s = meadow.spec;
        let params = Params { grid: [PATCH, BLADES as f32, STEP, SIDE as f32], extent: [first.x, first.y, grass.reach * 0.72, grass.reach], wind: [s.wind.x, s.wind.y, s.tall, 0.0], green: s.green.extend(meadow.gone.x).to_array(), dry: s.dry.extend(meadow.gone.y).to_array() };
        gpu.queue.write_buffer(&grass.params, 0, bytemuck::bytes_of(&params));
        fn entry(binding: u32, resource: wgpu::BindingResource<'_>) -> wgpu::BindGroupEntry<'_> {
            wgpu::BindGroupEntry { binding, resource }
        }
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("grass"),
            layout: &grass.layout,
            entries: &[
                entry(0, wgpu::BindingResource::TextureView(&heights)),
                entry(1, wgpu::BindingResource::TextureView(&cover)),
                entry(2, wgpu::BindingResource::Sampler(&grass.sampler)),
                entry(3, grass.patches.as_entire_binding()),
                entry(4, grass.params.as_entire_binding()),
            ],
        })
    });
    let grass = world.resource_mut::<Grass>();
    grass.grown = grown;
    grass.meadow = meadow;
    grass.draws.clear();
}

fn build(world: &World) -> Grass {
    let gpu = world.resource::<Gpu>();
    let device = &gpu.device;
    let entry = |binding, ty| wgpu::BindGroupLayoutEntry { binding, visibility: wgpu::ShaderStages::VERTEX, ty, count: None };
    let texture = |filterable| wgpu::BindingType::Texture { multisampled: false, view_dimension: wgpu::TextureViewDimension::D2, sample_type: wgpu::TextureSampleType::Float { filterable } };
    let buffer = |ty| wgpu::BindingType::Buffer { ty, has_dynamic_offset: false, min_binding_size: None };
    let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("grass layout"),
        entries: &[
            entry(0, texture(false)),
            entry(1, texture(true)),
            entry(2, wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering)),
            entry(3, buffer(wgpu::BufferBindingType::Storage { read_only: true })),
            entry(4, buffer(wgpu::BufferBindingType::Uniform)),
        ],
    });
    let view = world.resource::<ViewBinding>();
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("grass shader"), source: wgpu::ShaderSource::Wgsl(format!("{}\n{}", gpu.pbr_wgsl(), include_str!("grass.wgsl")).into()) });
    let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("grass pipeline layout"), bind_group_layouts: &[Some(&view.layout), Some(&layout)], immediate_size: 0 });
    let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("grass pipeline"),
        layout: Some(&pipeline_layout),
        vertex: wgpu::VertexState { module: &shader, entry_point: Some("vs_main"), buffers: &[], compilation_options: Default::default() },
        fragment: Some(wgpu::FragmentState { module: &shader, entry_point: Some("fs_main"), targets: &[Some(wgpu::ColorTargetState { format: HDR_FORMAT, blend: None, write_mask: wgpu::ColorWrites::ALL })], compilation_options: Default::default() }),
        primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::TriangleStrip, cull_mode: None, ..Default::default() },
        depth_stencil: Some(main_depth_state(true)),
        multisample: main_multisample(false),
        multiview_mask: None,
        cache: None,
    });
    let buffer = |label, size, usage| device.create_buffer(&wgpu::BufferDescriptor { label: Some(label), size, usage: usage | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
    Grass {
        patches: buffer("grass patches", (MOST * 16) as u64, wgpu::BufferUsages::STORAGE),
        params: buffer("grass params", std::mem::size_of::<Params>() as u64, wgpu::BufferUsages::UNIFORM),
        sampler: device.create_sampler(&wgpu::SamplerDescriptor { label: Some("grass sampler"), mag_filter: wgpu::FilterMode::Linear, min_filter: wgpu::FilterMode::Linear, ..Default::default() }),
        pipeline,
        layout,
        reach: world.resource::<Quality>().grass.1,
        grown: None,
        meadow: None,
        draws: vec![],
    }
}

/// The planes of what the doorway shows of the outside from a place in the room.
fn through_the_door(passage: &Passage, eye: Vec3) -> [Vec4; 4] {
    let (across, up) = (passage.across() * passage.width * 0.5, Vec3::Y * passage.height);
    let corners = [passage.sill - across, passage.sill + across, passage.sill + across + up, passage.sill - across + up];
    let middle = corners.iter().sum::<Vec3>() * 0.25;
    std::array::from_fn(|i| {
        let n = (corners[i] - eye).cross(corners[(i + 1) % 4] - eye).normalize_or_zero();
        let n = if n.dot(middle - eye) < 0.0 { -n } else { n };
        n.extend(-n.dot(eye))
    })
}

/// The same of what the lookout shows: what is beyond the hull there, and from within the hall
/// what is no further aside than the ball of its glass.
fn through_the_window(window: &Porthole, eye: Vec3) -> Vec<Vec4> {
    let mut planes = vec![window.way.extend(-window.way.dot(window.middle) - window.wall)];
    let to = window.middle - eye;
    let away = to.length();
    if away > window.radius * 1.05 {
        // Eight planes that touch the ball, all through the eye.
        let ahead = to / away;
        let x = ahead.any_orthonormal_vector();
        let y = ahead.cross(x);
        let sin = window.radius / away;
        planes.extend((0..8).map(|k| {
            let (s, c) = (std::f32::consts::TAU * k as f32 / 8.0).sin_cos();
            let n = ahead * sin + (x * c + y * s) * (1.0 - sin * sin).sqrt();
            n.extend(-n.dot(eye))
        }));
    }
    planes
}

fn prepare(gpu: Res<Gpu>, quality: Res<Quality>, frame: Res<RenderFrame>, grass: Option<ResMut<Grass>>, passage: Option<Res<Passage>>) {
    let Some(mut grass) = grass else { return };
    grass.draws.clear();
    let grass = &mut *grass;
    let Some(meadow) = grass.meadow.as_ref().filter(|_| grass.grown.is_some()) else { return };
    let eye = frame.camera_position;
    let m: Mat4 = frame.view_proj;
    let (x, y, z, w) = (m.row(0), m.row(1), m.row(2), m.row(3));
    let level_off = |planes: Vec<Vec4>| planes.into_iter().map(|p| p / p.truncate().length().max(1e-6)).collect::<Vec<_>>();
    let planes = level_off(vec![w + x, w - x, w + y, w - y, w - z]);
    // From the room there are two ways out to be seen by.
    let ways: Vec<Vec<Vec4>> = match passage.filter(|p| p.eye == Space::Room) {
        Some(passage) => vec![level_off(through_the_door(&passage, eye).to_vec()), through_the_window(&passage.window, eye)],
        None => vec![vec![]],
    };
    let level = Vec2::new(eye.x, eye.z);
    let (thin, far) = quality.grass;
    let reach = (far / PATCH).ceil() as i32 + 1;
    let origin = (level / PATCH).floor();
    let edge = (SIDE - 1) as f32 * STEP * 0.5 - PATCH;
    let mut patches = vec![];
    for j in -reach..=reach {
        for i in -reach..=reach {
            let corner = (origin + Vec2::new(i as f32, j as f32)) * PATCH;
            let middle = corner + PATCH * 0.5;
            let away = (middle.distance(level) - PATCH * 0.7).max(0.0);
            if away > far || (corner - meadow.middle).abs().max_element() > edge {
                continue;
            }
            let cell = ((middle - meadow.middle) / STEP + (SIDE - 1) as f32 * 0.5).as_uvec2();
            let high = meadow.heights[(cell.y * SIDE + cell.x) as usize];
            let away = away.hypot(eye.y - high);
            if away > far {
                continue;
            }
            let within = |planes: &[Vec4]| planes.iter().all(|p| p.truncate().dot(Vec3::new(middle.x, high, middle.y)) + p.w > -(PATCH * 0.75 + 2.0));
            if !within(&planes) || !ways.iter().any(|way| within(way)) {
                continue;
            }
            let part = (FULL / away.max(FULL)).powf(1.6).max(0.045) * thin;
            patches.push((away, [corner.x, corner.y, part, 1.22 * (1.0 / part.powf(0.62)).min(5.0)]));
        }
    }
    patches.sort_by(|a, b| a.0.total_cmp(&b.0));
    patches.truncate(MOST);
    let data: Vec<[f32; 4]> = patches.iter().map(|p| p.1).collect();
    if !data.is_empty() {
        gpu.queue.write_buffer(&grass.patches, 0, bytemuck::cast_slice(&data));
    }
    grass.draws = data.iter().enumerate().map(|(i, p)| (i as u32, (p[2] * BLADES as f32).ceil() as u32, corners(p[2]))).collect();
}

fn draw(world: &World, pass: &mut wgpu::RenderPass<'_>) {
    let Some(grass) = world.get_resource::<Grass>() else { return };
    let Some(grown) = &grass.grown else { return };
    pass.set_pipeline(&grass.pipeline);
    pass.set_bind_group(1, grown, &[]);
    for (patch, blades, corners) in &grass.draws {
        let first = patch * BLADES;
        pass.draw(0..*corners, first..first + blades);
    }
}
