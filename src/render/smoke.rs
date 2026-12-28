//! Drawing smoke and fire: each box of air ([`Plume`]) on the card as a 3D picture of its smoke and
//! heat, sent again each time it has stepped, and marched through along each pixel's ray after
//! the scene is drawn, before the blend over time and the tonemap.
//!
//! First a compute pass works out, for each cell, how much of the sun gets to it through the
//! smoke toward the sun and past what the shadow maps say shades it, and how much of the sky gets
//! to it from above. Then the box is drawn, and each pixel it covers marches from where its ray
//! goes in to where it comes out or meets what is drawn there, a step of most of a cell at a time
//! with a starting place that differs each frame (the blend over time makes it smooth): the
//! smoke takes its colour in that light and hides what is behind it as Beer and Lambert have
//! it, the sun's light scattering forward through it as Henyey and Greenstein have it, and what
//! burns adds its own light by how hot it is.
//!
//! What it costs is in `docs/SMOKE.md`: a box a pixel's ray crosses in some fifty steps, two taps
//! of a small 3D picture each, at whatever size the scene is drawn.

use std::collections::HashMap;

use glam::{UVec3, Vec3};

use super::{
    gpu::{self, Gpu, HDR_FORMAT},
    shaders::ShaderReload,
    slots,
    view::ViewBinding,
    PassContext, RenderFrame,
};
use crate::{
    ecs::{Entity, World},
    physics::smoke::{Plume, Smoke, AIR_KELVIN},
};

/// The most steps a ray takes through one box.
const MOST_STEPS: f32 = 96.0;

/// Must match `Plume` in `smoke.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct PlumeUniform {
    origin: [f32; 4],
    size: [f32; 4],
    smoke: [f32; 4],
    more: [f32; 4],
}

/// A box of air on the card.
struct OnCard {
    size: UVec3,
    field: wgpu::Texture,
    field_view: wgpu::TextureView,
    lit_view: wgpu::TextureView,
    uniform: wgpu::Buffer,
    light_group: wgpu::BindGroup,
    /// Which step of it the card has: none, until it is first sent.
    steps: Option<u64>,
}

/// Everything smoke has on the card. Made the first time there is some to draw.
pub(crate) struct SmokeRenderer {
    draw: wgpu::RenderPipeline,
    light: wgpu::ComputePipeline,
    draw_layout: wgpu::BindGroupLayout,
    light_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    boxes: HashMap<Entity, OnCard>,
}

fn texture_entry(binding: u32, visibility: wgpu::ShaderStages) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty: wgpu::BindingType::Texture { multisampled: false, view_dimension: wgpu::TextureViewDimension::D3, sample_type: wgpu::TextureSampleType::Float { filterable: true } },
        count: None,
    }
}

fn uniform_entry(visibility: wgpu::ShaderStages) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry { binding: 0, visibility, ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None }, count: None }
}

fn sampler_entry(visibility: wgpu::ShaderStages) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry { binding: 2, visibility, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering), count: None }
}

impl SmokeRenderer {
    fn new(gpu: &Gpu, view: &ViewBinding) -> Self {
        let device = &gpu.device;
        let module = gpu.shader(crate::shader!("smoke.wgsl"));
        let (fragment, compute) = (wgpu::ShaderStages::VERTEX_FRAGMENT, wgpu::ShaderStages::COMPUTE);
        let draw_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("smoke layout"),
            entries: &[
                uniform_entry(fragment),
                texture_entry(1, fragment),
                sampler_entry(fragment),
                texture_entry(3, fragment),
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture { multisampled: gpu::samples() > 1, view_dimension: wgpu::TextureViewDimension::D2, sample_type: wgpu::TextureSampleType::Depth },
                    count: None,
                },
            ],
        });
        let light_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("smoke light layout"),
            entries: &[
                uniform_entry(compute),
                texture_entry(1, compute),
                sampler_entry(compute),
                wgpu::BindGroupLayoutEntry {
                    binding: 5,
                    visibility: compute,
                    ty: wgpu::BindingType::StorageTexture { access: wgpu::StorageTextureAccess::WriteOnly, format: wgpu::TextureFormat::Rgba16Float, view_dimension: wgpu::TextureViewDimension::D3 },
                    count: None,
                },
            ],
        });
        let draw_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("smoke"), bind_group_layouts: &[Some(&view.layout), Some(&draw_layout)], immediate_size: 0 });
        let light_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("smoke light"), bind_group_layouts: &[Some(&view.layout), Some(&light_layout)], immediate_size: 0 });
        // What it covers is taken from what is behind it, and what it gives is added.
        let over = wgpu::BlendComponent { src_factor: wgpu::BlendFactor::One, dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha, operation: wgpu::BlendOperation::Add };
        let draw = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("smoke"),
            layout: Some(&draw_pipeline_layout),
            vertex: wgpu::VertexState { module: &module, entry_point: Some("vs_box"), buffers: &[], compilation_options: Default::default() },
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs_box"),
                targets: &[Some(wgpu::ColorTargetState { format: HDR_FORMAT, blend: Some(wgpu::BlendState { color: over, alpha: over }), write_mask: wgpu::ColorWrites::COLOR })],
                compilation_options: Default::default(),
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        let light = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("smoke light"),
            layout: Some(&light_pipeline_layout),
            module: &module,
            entry_point: Some("light_cells"),
            compilation_options: Default::default(),
            cache: None,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("smoke"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        Self { draw, light, draw_layout, light_layout, sampler, boxes: HashMap::new() }
    }

    /// A box's pictures on the card, for one of this size.
    fn card_for(&self, gpu: &Gpu, size: UVec3) -> OnCard {
        let device = &gpu.device;
        let extent = wgpu::Extent3d { width: size.x, height: size.y, depth_or_array_layers: size.z };
        let picture = |label, format, usage| device.create_texture(&wgpu::TextureDescriptor { label: Some(label), size: extent, mip_level_count: 1, sample_count: 1, dimension: wgpu::TextureDimension::D3, format, usage, view_formats: &[] });
        let field = picture("smoke field", wgpu::TextureFormat::Rg16Float, wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST);
        let lit = picture("smoke light", wgpu::TextureFormat::Rgba16Float, wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::STORAGE_BINDING);
        let (field_view, lit_view) = (field.create_view(&Default::default()), lit.create_view(&Default::default()));
        let uniform = device.create_buffer(&wgpu::BufferDescriptor { label: Some("smoke uniform"), size: std::mem::size_of::<PlumeUniform>() as u64, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let light_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("smoke light"),
            layout: &self.light_layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: uniform.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&field_view) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&self.sampler) },
                wgpu::BindGroupEntry { binding: 5, resource: wgpu::BindingResource::TextureView(&lit_view) },
            ],
        });
        OnCard { size, field, field_view, lit_view, uniform, light_group, steps: None }
    }
}

/// What a box's settings say of how it is drawn, as the shader has them.
fn uniform_of(plume: &Plume, smoke: &Smoke) -> PlumeUniform {
    let volume = &plume.volume;
    let smoke = smoke.sound();
    PlumeUniform {
        origin: volume.origin.extend(volume.cell).to_array(),
        size: volume.size.as_vec3().extend(MOST_STEPS).to_array(),
        smoke: [smoke.colour.r, smoke.colour.g, smoke.colour.b, smoke.thickness],
        more: [smoke.glow, 0.55, AIR_KELVIN, 0.0],
    }
}

/// A box's smoke and heat, two numbers of half the size of a float to a cell.
pub(crate) fn field_of(plume: &Plume) -> Vec<[half::f16; 2]> {
    let volume = &plume.volume;
    volume.smoke.iter().zip(&volume.heat).map(|(s, h)| [half::f16::from_f32(*s), half::f16::from_f32(*h)]).collect()
}

/// Has the renderer made again the next time smoke is drawn, when a shader is changed.
fn rebuild(_: &World) -> Option<super::shaders::Install> {
    Some(Box::new(|world: &mut World| {
        world.remove_resource::<SmokeRenderer>();
    }))
}

/// Every box of air there is that has something in it, farthest first.
fn seen(world: &World) -> Vec<(f32, Entity)> {
    let Some(all) = world.storage::<Plume>() else { return Vec::new() };
    let camera = world.get_resource::<RenderFrame>().map_or(Vec3::ZERO, |frame| frame.camera_position);
    let mut boxes: Vec<(f32, Entity)> = all
        .entities()
        .iter()
        .filter_map(|e| {
            let plume = all.get(*e)?;
            let volume = &plume.volume;
            (!volume.is_empty() && !volume.empty && world.has::<Smoke>(*e)).then(|| ((volume.origin + volume.extent() * 0.5).distance_squared(camera), *e))
        })
        .collect();
    boxes.sort_by(|a, b| b.0.total_cmp(&a.0));
    boxes
}

/// The `smoke` pass: each box of air, over the scene. Nothing is done, nor made, while there is
/// none.
pub(crate) fn draw_smoke(world: &mut World, cx: &mut PassContext) {
    let boxes = seen(world);
    if !world.contains_resource::<SmokeRenderer>() {
        if boxes.is_empty() || !world.contains_resource::<Gpu>() || !world.contains_resource::<ViewBinding>() {
            return;
        }
        let renderer = SmokeRenderer::new(world.resource::<Gpu>(), world.resource::<ViewBinding>());
        world.insert_resource(renderer);
        if let Some(reload) = world.get_resource_mut::<ShaderReload>() {
            if !reload.0.iter().any(|had| std::ptr::fn_addr_eq(*had, rebuild as super::shaders::Rebuild)) {
                reload.0.push(rebuild);
            }
        }
    }
    let (hdr, depth) = (cx.view(slots::HDR).clone(), cx.view(slots::DEPTH).clone());
    world.resource_scope(|world, renderer: &mut SmokeRenderer| {
        renderer.boxes.retain(|e, _| boxes.iter().any(|(_, seen)| seen == e));
        if boxes.is_empty() {
            return;
        }
        let gpu = world.resource::<Gpu>();
        for (_, entity) in &boxes {
            let (Some(plume), Some(smoke)) = (world.get::<Plume>(*entity), world.get::<Smoke>(*entity)) else { continue };
            let size = plume.volume.size;
            if renderer.boxes.get(entity).is_none_or(|card| card.size != size) {
                let card = renderer.card_for(gpu, size);
                renderer.boxes.insert(*entity, card);
            }
            let Some(card) = renderer.boxes.get_mut(entity) else { continue };
            gpu.queue.write_buffer(&card.uniform, 0, bytemuck::bytes_of(&uniform_of(plume, smoke)));
            if card.steps != Some(plume.volume.steps) {
                card.steps = Some(plume.volume.steps);
                gpu.queue.write_texture(
                    card.field.as_image_copy(),
                    bytemuck::cast_slice(&field_of(plume)),
                    wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(size.x * 4), rows_per_image: Some(size.y) },
                    wgpu::Extent3d { width: size.x, height: size.y, depth_or_array_layers: size.z },
                );
            }
        }
        let view = &world.resource::<ViewBinding>().bind_group;
        {
            let mut pass = cx.encoder.begin_compute_pass(&wgpu::ComputePassDescriptor { label: Some("smoke light"), timestamp_writes: None });
            pass.set_pipeline(&renderer.light);
            pass.set_bind_group(0, view, &[]);
            for (_, entity) in &boxes {
                let Some(card) = renderer.boxes.get(entity) else { continue };
                pass.set_bind_group(1, &card.light_group, &[]);
                pass.dispatch_workgroups(card.size.x.div_ceil(4), card.size.y.div_ceil(4), card.size.z.div_ceil(4));
            }
        }
        let groups: Vec<wgpu::BindGroup> = boxes
            .iter()
            .filter_map(|(_, entity)| renderer.boxes.get(entity))
            .map(|card| {
                gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("smoke"),
                    layout: &renderer.draw_layout,
                    entries: &[
                        wgpu::BindGroupEntry { binding: 0, resource: card.uniform.as_entire_binding() },
                        wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&card.field_view) },
                        wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&renderer.sampler) },
                        wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(&card.lit_view) },
                        wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::TextureView(&depth) },
                    ],
                })
            })
            .collect();
        let mut pass = cx.encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("smoke"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: &hdr, resolve_target: None, depth_slice: None, ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store } })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&renderer.draw);
        pass.set_bind_group(0, view, &[]);
        for group in &groups {
            pass.set_bind_group(1, group, &[]);
            pass.draw(0..36, 0..1);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::compose::{ShaderLibrary, MSAA, RAY_TRACING};

    /// No one machine builds it every way: with rays traced or not, with several samples a pixel
    /// or one. Each is read and checked here as a device would.
    #[test]
    fn the_smoke_shader_reads_and_checks_as_wgsl_every_way() {
        use wgpu::naga::valid::{Capabilities, ValidationFlags, Validator};
        let library = ShaderLibrary::engine();
        for defines in [&[][..], &[MSAA][..], &[RAY_TRACING][..], &[RAY_TRACING, MSAA][..]] {
            let whole = library.compose(crate::shader!("smoke.wgsl").embedded, defines).unwrap();
            let module = wgpu::naga::front::wgsl::parse_str(&whole).unwrap_or_else(|wrong| panic!("{defines:?}:\n{}", wrong.emit_to_string(&whole)));
            let info = Validator::new(ValidationFlags::all(), Capabilities::all()).validate(&module).unwrap_or_else(|wrong| panic!("{defines:?}:\n{}", wrong.emit_to_string(&whole)));
            let entries: Vec<&str> = module.entry_points.iter().map(|e| e.name.as_str()).collect();
            assert_eq!(entries, ["light_cells", "vs_box", "fs_box"]);
            drop(info);
        }
    }

    /// What the card is sent matches what the shader reads: one uniform of four rows, and a cell
    /// to every two numbers of the field, in the order the cells are kept.
    #[test]
    fn a_box_is_sent_as_the_shader_reads_it() {
        assert_eq!(std::mem::size_of::<PlumeUniform>(), 64);
        let mut plume = Plume { volume: crate::physics::smoke::Volume::new(UVec3::new(8, 10, 12), 0.1, Vec3::new(1.0, 2.0, 3.0)), ..Plume::default() };
        let at = UVec3::new(3, 4, 5);
        let i = plume.volume.index(at);
        plume.volume.smoke[i] = 2.5;
        plume.volume.heat[i] = 800.0;
        let field = field_of(&plume);
        assert_eq!(field.len(), 8 * 10 * 12);
        assert_eq!(i, 3 + 8 * (4 + 10 * 5), "x fastest, then y, then z, as a 3D picture's texels are");
        assert_eq!(field[i].map(f32::from), [2.5, 800.0]);
        let uniform = uniform_of(&plume, &Smoke::campfire());
        assert_eq!(uniform.origin, [1.0, 2.0, 3.0, 0.1]);
        assert_eq!(uniform.size[..3], [8.0, 10.0, 12.0]);
        assert!(uniform.smoke[3] > 0.0 && uniform.more[0] > 0.0);
    }
}
