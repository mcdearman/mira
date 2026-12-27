//! Grass on the card: the map of the ground, which patches the eye sees and how many blades of
//! each are drawn. Where a blade is and how it bends is in `grass.wgsl`.

use std::collections::HashMap;

use glam::{IVec2, Vec2, Vec3, Vec4};

use super::{
    blade::{coming, corners, part, seed, wider, within, BLADES, PATCH},
    maps::{Ring, SAMPLES},
    soil::STEP,
    trodden::{self, Trodden},
    GrassState, Works,
};
use crate::{
    ecs::{Entity, World},
    render::{
        main_depth_state, main_multisample, samples, Camera, DrawFunctions, Gpu, Install, MotionDraw, MotionDrawFunctions, Passage, RenderFrame, ShaderReload, Sky, ViewBinding, ViewTarget, DEPTH_COMPARE, DEPTH_FORMAT, HDR_FORMAT,
        MOTION_FORMAT,
    },
};

/// The most patches that are drawn in one picture of one grass.
const MOST: usize = 4096;
/// Blades nearer than this say how far they have moved since the last frame. Further off a gust
/// moves them by less than a point of the picture.
const MOVES: f32 = 9.0;
/// What lies under the blades is drawn this far off, as a part of how far they are.
const THATCH: f32 = 0.7;
/// Corners of the thatch of one patch: 8 squares by 8.
const THATCHED: u32 = 8 * 8 * 6;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Params {
    now: [[f32; 4]; 4],
    before: [[f32; 4]; 4],
    // Metres between samples, samples along a side, blades to a patch, how much drier than usual.
    map: [f32; 4],
    // Where the grass begins to end, where it ends, the time now, and at the last frame.
    reach: [f32; 4],
    // The wind, how tall the tallest is, and whether feet press it.
    wind: [f32; 4],
    green: [f32; 4],
    straw: [f32; 4],
    ground: [f32; 4],
    // The middle of the map of what is trodden, how far it goes from there, and how wide it is.
    trodden: [f32; 4],
    // How much thatch there is, and how far off it is drawn.
    thatch: [f32; 4],
}

/// Must match `Patch` in `grass.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub(super) struct Patch {
    pub corner: [f32; 2],
    part: f32,
    wide: f32,
    seed: u32,
    // How far it has come up, and past which blade they are shorter, and after which there are none.
    risen: f32,
    last: [f32; 2],
}

/// How the shaders are put together: a pipeline for the blades, one for what lies under them, and
/// one that says how far each blade has moved.
struct Pipelines {
    main: wgpu::RenderPipeline,
    thatch: wgpu::RenderPipeline,
    motion: wgpu::RenderPipeline,
}

/// What the card has of one ring.
struct OnCard {
    side: i32,
    heights: wgpu::Texture,
    cover: wgpu::Texture,
    params: wgpu::Buffer,
    patches: wgpu::Buffer,
    bound: wgpu::BindGroup,
    /// The time and wind of the last picture.
    before: Option<(f32, Vec2)>,
}

/// How many blades of a patch are drawn, of how many corners each, and whether they are near.
#[derive(Clone, Copy, Debug)]
pub(super) struct Count {
    pub blades: u32,
    pub corners: u32,
    near: bool,
}

impl Count {
    pub fn triangles(&self) -> u32 {
        self.blades * (self.corners - 2)
    }
}

struct Draw {
    ring: (Entity, Entity),
    shader: String,
    /// For each patch.
    patches: Vec<Count>,
    /// The first of them have thatch.
    thatched: u32,
    blades: u32,
}

/// Everything grass has on the card. Made when there is first some to draw.
struct Drawn {
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    trodden: wgpu::Texture,
    shown: trodden::Shown,
    /// By the game's own shader, or the empty name for none.
    pipelines: HashMap<String, Option<Pipelines>>,
    rings: HashMap<(Entity, Entity), OnCard>,
    draws: Vec<Draw>,
}

/// Before the game starts: grass is among what is drawn.
pub(super) fn begin(world: &mut World) {
    if !world.contains_resource::<Gpu>() {
        return;
    }
    if let Some(draws) = world.get_resource_mut::<DrawFunctions>() {
        draws.0.push(draw);
    }
    world.init_resource::<MotionDrawFunctions>();
    world.resource_mut::<MotionDrawFunctions>().0.push(MotionDraw { wanted: moves, draw: draw_motion });
    if let Some(reload) = world.get_resource_mut::<ShaderReload>() {
        reload.0.push(rebuild);
    }
}

pub(super) fn let_go(world: &mut World, grass: Entity) {
    if let Some(drawn) = world.get_resource_mut::<Drawn>() {
        drawn.rings.retain(|(own, _), _| *own != grass);
        drawn.draws.retain(|draw| draw.ring.0 != grass);
    }
}

fn whole(gpu: &Gpu, shader: &str) -> Result<String, String> {
    let mut source = crate::shader!("grass.wgsl").source();
    let mut also = Vec::new();
    if !shader.is_empty() {
        source.push_str(&format!("\n#import {shader}\n"));
        also.push("OWN_LOOK");
    }
    gpu.compose_with(&source, &also).map_err(|mistake| mistake.to_string())
}

/// The pipelines for a look of the game's own, or for none.
fn pipelines(gpu: &Gpu, view: &wgpu::BindGroupLayout, own: &wgpu::BindGroupLayout, shader: &str) -> Result<Pipelines, String> {
    let device = &gpu.device;
    let whole = whole(gpu, shader)?;
    // What is wrong with a game's shader is said, and the engine's own is let fail as it will.
    let guard = (!shader.is_empty()).then(|| device.push_error_scope(wgpu::ErrorFilter::Validation));
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("grass shader"), source: wgpu::ShaderSource::Wgsl(whole.into()) });
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("grass pipeline layout"), bind_group_layouts: &[Some(view), Some(own)], immediate_size: 0 });
    use wgpu::PrimitiveTopology::{TriangleList, TriangleStrip};
    let make = |vertex: &str, fragment: &str, topology, format, depth, multisample| {
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("grass pipeline"),
            layout: Some(&layout),
            vertex: wgpu::VertexState { module: &module, entry_point: Some(vertex), buffers: &[], compilation_options: Default::default() },
            fragment: Some(wgpu::FragmentState { module: &module, entry_point: Some(fragment), targets: &[Some(wgpu::ColorTargetState { format, blend: None, write_mask: wgpu::ColorWrites::ALL })], compilation_options: Default::default() }),
            primitive: wgpu::PrimitiveState { topology, cull_mode: None, ..Default::default() },
            depth_stencil: Some(depth),
            multisample,
            multiview_mask: None,
            cache: None,
        })
    };
    // Against the depth the picture left, a little nearer, so that a blade passes against itself.
    let against = wgpu::DepthStencilState {
        format: DEPTH_FORMAT,
        depth_write_enabled: Some(false),
        depth_compare: Some(DEPTH_COMPARE),
        stencil: Default::default(),
        bias: wgpu::DepthBiasState { constant: 8, slope_scale: 1.5, clamp: 0.0 },
    };
    let made = Pipelines {
        main: make("vs_main", "fs_main", TriangleStrip, HDR_FORMAT, main_depth_state(true), main_multisample(false)),
        thatch: make("vs_thatch", "fs_thatch", TriangleList, HDR_FORMAT, main_depth_state(true), main_multisample(false)),
        motion: make("vs_motion", "fs_motion", TriangleStrip, MOTION_FORMAT, against, wgpu::MultisampleState { count: samples(), ..Default::default() }),
    };
    match guard.and_then(|guard| pollster::block_on(guard.pop())) {
        Some(mistake) => Err(mistake.to_string()),
        None => Ok(made),
    }
}

impl Drawn {
    fn new(gpu: &Gpu) -> Self {
        let device = &gpu.device;
        let entry = |binding, ty| wgpu::BindGroupLayoutEntry { binding, visibility: wgpu::ShaderStages::VERTEX_FRAGMENT, ty, count: None };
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
                entry(5, texture(true)),
            ],
        });
        // The maps go round on themselves, and so does what reads them.
        let round = wgpu::AddressMode::Repeat;
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor { label: Some("grass sampler"), address_mode_u: round, address_mode_v: round, mag_filter: wgpu::FilterMode::Linear, min_filter: wgpu::FilterMode::Linear, ..Default::default() });
        let trodden = map(device, "trodden grass", trodden::SQUARES * trodden::CELLS, wgpu::TextureFormat::Rg8Snorm);
        Self { layout, sampler, trodden, shown: Default::default(), pipelines: HashMap::new(), rings: HashMap::new(), draws: Vec::new() }
    }

    fn ring(&self, gpu: &Gpu, side: i32) -> OnCard {
        let device = &gpu.device;
        let heights = map(device, "grass heights", side * SAMPLES, wgpu::TextureFormat::R32Float);
        let cover = map(device, "grass cover", side * SAMPLES, wgpu::TextureFormat::Rgba8Unorm);
        let buffer = |label, size, usage| device.create_buffer(&wgpu::BufferDescriptor { label: Some(label), size, usage: usage | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let patches = buffer("grass patches", (MOST * std::mem::size_of::<Patch>()) as u64, wgpu::BufferUsages::STORAGE);
        let params = buffer("grass params", std::mem::size_of::<Params>() as u64, wgpu::BufferUsages::UNIFORM);
        let [high, grows, trodden] = [&heights, &cover, &self.trodden].map(|texture| texture.create_view(&Default::default()));
        fn entry(binding: u32, resource: wgpu::BindingResource<'_>) -> wgpu::BindGroupEntry<'_> {
            wgpu::BindGroupEntry { binding, resource }
        }
        let bound = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("grass"),
            layout: &self.layout,
            entries: &[
                entry(0, wgpu::BindingResource::TextureView(&high)),
                entry(1, wgpu::BindingResource::TextureView(&grows)),
                entry(2, wgpu::BindingResource::Sampler(&self.sampler)),
                entry(3, patches.as_entire_binding()),
                entry(4, params.as_entire_binding()),
                entry(5, wgpu::BindingResource::TextureView(&trodden)),
            ],
        });
        OnCard { side, heights, cover, params, patches, bound, before: None }
    }

    /// The pipelines for a shader of the game's own, made if they are not there; the engine's
    /// where that one is wrong, which is said once.
    fn dress(&mut self, gpu: &Gpu, view: &wgpu::BindGroupLayout, shader: &str) {
        for name in ["", shader] {
            if self.pipelines.contains_key(name) {
                continue;
            }
            let made = pipelines(gpu, view, &self.layout, name).map_err(|mistake| log::error!("the grass shader `{name}` is not used: {mistake}")).ok();
            self.pipelines.insert(name.to_owned(), made);
        }
    }

    fn pipelines(&self, shader: &str) -> Option<&Pipelines> {
        self.pipelines.get(shader).and_then(Option::as_ref).or_else(|| self.pipelines.get("")?.as_ref())
    }
}

fn map(device: &wgpu::Device, label: &str, side: i32, format: wgpu::TextureFormat) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d { width: side as u32, height: side as u32, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    })
}

/// Writes a square of a map, given where in it that begins.
fn write(gpu: &Gpu, to: &wgpu::Texture, at: IVec2, side: i32, texel: u32, data: &[u8]) {
    gpu.queue.write_texture(
        wgpu::TexelCopyTextureInfo { texture: to, mip_level: 0, origin: wgpu::Origin3d { x: at.x as u32, y: at.y as u32, z: 0 }, aspect: wgpu::TextureAspect::All },
        data,
        wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(side as u32 * texel), rows_per_image: None },
        wgpu::Extent3d { width: side as u32, height: side as u32, depth_or_array_layers: 1 },
    );
}

/// After a shader has changed on the disk.
fn rebuild(world: &World) -> Option<Install> {
    let drawn = world.get_resource::<Drawn>()?;
    let (gpu, view) = (world.resource::<Gpu>(), world.resource::<ViewBinding>());
    let made: HashMap<_, _> = drawn.pipelines.keys().map(|name| (name.clone(), pipelines(gpu, &view.layout, &drawn.layout, name).ok())).collect();
    Some(Box::new(move |world| world.resource_mut::<Drawn>().pipelines = made))
}

/// Chooses the patches of a ring that are seen: what the card is told of each, and what is drawn
/// of it. Also how many of them have thatch, which are the first.
pub(super) fn choose(ring: &Ring, eye: Vec3, planes: &[Vec4], set: &super::Grass) -> (Vec<(Patch, Count)>, u32) {
    let level = Vec2::new(eye.x, eye.z);
    let full = (BLADES as f32 * set.thick).max(1.0);
    let mut patches = Vec::new();
    for tile in ring.tiles() {
        let risen = tile.risen();
        for (corner, span) in tile.grown() {
            // Counted from the nearest of it, or thereabouts.
            let away = ((corner + PATCH * 0.5).distance(level) - PATCH * 0.7).max(0.0);
            // Blades lean out of their patch, and the ground goes on between samples.
            let out = set.tall * 1.3 + 0.2;
            let (low, high) = (Vec3::new(corner.x - out, span.low - 0.5, corner.y - out), Vec3::new(corner.x + PATCH + out, span.high + set.tall * 1.5 + 0.5, corner.y + PATCH + out));
            // From high up it is that much further.
            let away = away.hypot((eye.y - high.y).max(0.0));
            if away > set.far || !within(planes, low, high) || !ring.holds(corner) {
                continue;
            }
            let part = part(away, set.quality);
            let count = (part * full).ceil();
            let patch = Patch { corner: corner.to_array(), part, wide: wider(part), seed: seed(corner), risen, last: [part * full * (1.0 - coming(away)), part * full] };
            patches.push((away, patch, Count { blades: count as u32, corners: corners(part), near: away < MOVES }));
        }
    }
    patches.sort_by(|a, b| a.0.total_cmp(&b.0));
    patches.truncate(MOST);
    let thatched = if set.thatch > 0.0 { patches.partition_point(|(away, ..)| *away < set.far * THATCH) } else { 0 };
    (patches.into_iter().map(|(_, patch, draw)| (patch, draw)).collect(), thatched as u32)
}

/// The planes that shut in what a camera sees, each looking inward.
pub(super) fn seen(view_proj: glam::Mat4) -> [Vec4; 5] {
    let [x, y, z, w] = [0, 1, 2, 3].map(|row| view_proj.row(row));
    [w + x, w - x, w + y, w - y, w - z]
}

pub(super) fn prepare(world: &mut World) {
    let some = world.storage::<Works>().is_some_and(|all| !all.entities().is_empty());
    if !some || !world.contains_resource::<Gpu>() {
        if let Some(drawn) = world.get_resource_mut::<Drawn>().filter(|drawn| !drawn.draws.is_empty()) {
            drawn.draws.clear();
        }
        return;
    }
    let mut drawn = world.remove_resource::<Drawn>().unwrap_or_else(|| Drawn::new(world.resource::<Gpu>()));
    drawn.draws.clear();
    let frame = world.resource::<RenderFrame>();
    // From inside a room with the outside out of sight there is none to be seen.
    let outside = world.get_resource::<Passage>().is_none_or(|passage| {
        let planes = seen(frame.view_proj).map(|plane| {
            let long = plane.truncate().length().max(1e-6);
            (plane.truncate() / long, plane.w / long)
        });
        passage.seen(&planes) & 1 != 0
    });
    let camera = frame.through.or_else(|| {
        let cameras = world.storage::<Camera>()?;
        cameras.entities().iter().copied().find(|entity| cameras.get(*entity).is_some_and(|camera| camera.active) && !world.has::<ViewTarget>(*entity))
    });
    match camera.filter(|_| frame.has_camera && outside) {
        Some(camera) => gather(world, &mut drawn, camera),
        None => {
            let all: Vec<Entity> = world.storage::<Works>().map_or(Vec::new(), |all| all.entities().to_vec());
            all.into_iter().for_each(|entity| tell(world, entity, (0, 0, 0)));
        }
    }
    world.insert_resource(drawn);
}

/// What a picture has of one grass: patches, blades and triangles.
fn tell(world: &mut World, entity: Entity, counts: (u32, u32, u32)) {
    if let Some(state) = world.get_mut::<GrassState>(entity).filter(|state| (state.patches, state.blades, state.triangles) != counts) {
        (state.patches, state.blades, state.triangles) = counts;
    }
}

fn gather(world: &mut World, drawn: &mut Drawn, camera: Entity) {
    let frame = world.resource::<RenderFrame>();
    let (eye, planes, time) = (frame.camera_position, seen(frame.view_proj), frame.time);
    let (now, before) = (frame.unjittered_view_proj, frame.previous_view_proj);
    let level = Vec2::new(eye.x, eye.z);
    let sky = world.storage::<Sky>().and_then(|all| all.get(*all.entities().first()?)).cloned();

    let (middle, goes) = Trodden::covers(level);
    let pressed = world.contains_resource::<Trodden>();
    if pressed {
        world.resource_scope(|world, trodden: &mut Trodden| {
            let gpu = world.resource::<Gpu>();
            trodden.show(level, &mut drawn.shown, |at, cells| write(gpu, &drawn.trodden, at, trodden::CELLS, 2, bytemuck::cast_slice(cells)));
        });
    }

    let all: Vec<Entity> = world.storage::<Works>().map_or(Vec::new(), |all| all.entities().to_vec());
    for entity in all {
        // Out of the world while the card is told of it.
        let Some(mut works) = world.remove::<Works>(entity) else { continue };
        let gpu = world.resource::<Gpu>();
        let chosen = works.ring(camera, level).map(|(ring, _)| ring);
        let mut counts = (0, 0, 0);
        if let Some(ring) = chosen.and_then(|chosen| works.rings.get_mut(&chosen)).filter(|_| works.set.tall > 0.0 && works.set.thick > 0.0) {
            let key = (entity, chosen.unwrap_or(camera));
            if drawn.rings.get(&key).is_none_or(|had| had.side != ring.side) {
                let made = drawn.ring(gpu, ring.side);
                drawn.rings.insert(key, made);
                ring.tiles_mut().for_each(|tile| tile.sent = false);
            }
            drawn.dress(gpu, &world.resource::<ViewBinding>().layout, &works.set.shader);
            let card = drawn.rings.get_mut(&key).expect("made just now");
            let side = ring.side;
            for tile in ring.tiles_mut().filter(|tile| !tile.sent) {
                let at = tile.at.rem_euclid(IVec2::splat(side)) * SAMPLES;
                write(gpu, &card.heights, at, SAMPLES, 4, bytemuck::cast_slice(&tile.heights));
                write(gpu, &card.cover, at, SAMPLES, 4, bytemuck::cast_slice(&tile.cover));
                tile.sent = true;
            }
            let (patches, thatched) = choose(ring, eye, &planes, &works.set);
            let set = &works.set;
            let wind = set.leans(sky.as_ref());
            // The first picture is its own past: nothing has moved.
            let (last, _) = card.before.unwrap_or((time, wind));
            card.before = Some((time, wind));
            let drier = if set.dry > 0.2 { (set.dry - 0.2) * 1.25 } else { set.dry - 0.2 };
            let blades = (BLADES as f32 * set.thick * set.quality.max(1.0)).ceil() as u32 + 1;
            let params = Params {
                now: now.to_cols_array_2d(),
                before: before.to_cols_array_2d(),
                map: [STEP, (side * SAMPLES) as f32, blades as f32, drier],
                reach: [set.far * 0.72, set.far, time, last],
                wind: [wind.x, wind.y, set.tall, if pressed && set.rises > 0.0 { 1.0 } else { 0.0 }],
                green: set.green.to_array(),
                straw: set.straw.to_array(),
                ground: set.ground.to_array(),
                trodden: [middle.x, middle.y, goes, goes * 2.0],
                thatch: [set.thatch, set.far * THATCH, 0.0, 0.0],
            };
            gpu.queue.write_buffer(&card.params, 0, bytemuck::bytes_of(&params));
            let (data, draws): (Vec<Patch>, Vec<Count>) = patches.into_iter().unzip();
            if !data.is_empty() {
                gpu.queue.write_buffer(&card.patches, 0, bytemuck::cast_slice(&data));
            }
            counts = draws.iter().fold((0, 0, 0), |(patches, blades, triangles), count| (patches + 1, blades + count.blades, triangles + count.triangles()));
            counts.2 += thatched * THATCHED / 3;
            drawn.draws.push(Draw { ring: key, shader: set.shader.clone(), patches: draws, thatched, blades });
        }
        // Rings of cameras that are gone.
        drawn.rings.retain(|(own, camera), _| *own != entity || works.rings.contains_key(camera));
        world.insert(entity, works);
        tell(world, entity, counts);
    }
}

fn each(world: &World, pass: &mut wgpu::RenderPass<'_>, motion: bool) {
    let Some(drawn) = world.get_resource::<Drawn>() else { return };
    for draw in &drawn.draws {
        let (Some(card), Some(pipelines)) = (drawn.rings.get(&draw.ring), drawn.pipelines(&draw.shader)) else { continue };
        pass.set_bind_group(1, &card.bound, &[]);
        pass.set_pipeline(if motion { &pipelines.motion } else { &pipelines.main });
        for (n, count) in draw.patches.iter().enumerate().filter(|(_, count)| count.near || !motion) {
            let first = n as u32 * draw.blades;
            pass.draw(0..count.corners, first..first + count.blades);
        }
        if !motion && draw.thatched > 0 {
            pass.set_pipeline(&pipelines.thatch);
            pass.draw(0..THATCHED, 0..draw.thatched);
        }
    }
}

fn draw(world: &World, pass: &mut wgpu::RenderPass<'_>) {
    each(world, pass, false);
}

/// Whether any of it moves near enough to be followed.
fn moves(world: &World) -> bool {
    world.get_resource::<Drawn>().is_some_and(|drawn| drawn.draws.iter().any(|draw| draw.patches.first().is_some_and(|count| count.near)))
}

fn draw_motion(world: &World, pass: &mut wgpu::RenderPass<'_>) {
    pass.set_bind_group(0, &world.resource::<ViewBinding>().bind_group, &[]);
    each(world, pass, true);
}
