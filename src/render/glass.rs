//! Clear glass: panes that show what is behind them, bent, and what is before them, mirrored.
//!
//! An entity with a mesh in its [`Glass`] is drawn by a pass of its own after the rest of the
//! scene, over a copy of the picture so far. Panes are drawn far ones first, each over what
//! the ones before it left, so glass is seen through glass. A pane writes no depth, casts no
//! shadow, and is in no reflection but the ones its own shader makes.

use glam::{Mat4, Vec3};

use super::{
    gpu::{Gpu, DEPTH_COMPARE, DEPTH_FORMAT, HDR_FORMAT},
    mesh::{Mesh, Vertex},
    passage::Within,
    renderer::MeshRenderer,
    slots,
    view::ViewBinding,
    Color, PassContext, RenderFrame,
};
use crate::{
    assets::Handle,
    ecs::{Component, Query, ResMut, World},
    reflect::Reflect,
    transform::GlobalTransform,
};

/// A pane of clear glass, in place of a `Mesh3d` and `Material`.
#[derive(Clone, Copy, Debug, Reflect)]
#[reflect(name = "mira.Glass")]
pub struct Glass {
    pub mesh: Handle<Mesh>,
    /// What a metre of the glass lets through of each colour: 1 for all of it. Common glass is
    /// a little green, which shows at its edges.
    pub tint: Color,
    /// How thick the pane is, in metres: it moves what is seen through it aside.
    pub thickness: f32,
    /// How uneven its faces are, from 0 for float glass to 1 for old drawn glass.
    pub ripple: f32,
    /// Dust and smears, 0 to 1.
    pub dust: f32,
    pub roughness: f32,
}

impl Component for Glass {}

impl Glass {
    /// A clean pane a centimetre or so thick.
    pub fn new(mesh: Handle<Mesh>) -> Self {
        Self { mesh, tint: Color::rgb(0.45, 0.8, 0.68), thickness: 0.012, ripple: 0.15, dust: 0.3, roughness: 0.03 }
    }
}

/// A pane as a frame gathers it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Pane {
    mesh: u32,
    model: Mat4,
    glass: Glass,
    within: Within,
}

/// Must match `Pane` in `glass.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct PaneRaw {
    rows: [[f32; 4]; 3],
    tint: [f32; 4],
    look: [f32; 4],
}

impl PaneRaw {
    fn of(pane: &Pane) -> Self {
        let rows = pane.model.transpose();
        let glass = &pane.glass;
        Self {
            rows: [rows.x_axis.to_array(), rows.y_axis.to_array(), rows.z_axis.to_array()],
            tint: [glass.tint.r, glass.tint.g, glass.tint.b, glass.thickness.max(0.0)],
            look: [glass.ripple, glass.dust, pane.within.number(), glass.roughness.clamp(0.0, 1.0)],
        }
    }
}

/// The most panes drawn in a frame.
const MOST: usize = 256;

pub(crate) fn extract_glass(mut frame: ResMut<RenderFrame>, panes: Query<(&Glass, &GlobalTransform, Option<&Within>)>) {
    frame.panes.clear();
    frame.panes.extend(panes.iter().map(|(glass, at, within)| Pane { mesh: glass.mesh.id(), model: at.0, glass: *glass, within: within.copied().unwrap_or_default() }));
    let eye = frame.camera_position;
    // How far a pane is goes by its middle, which its mesh is taken to be made about.
    let away = |pane: &Pane| pane.model.transform_point3(Vec3::ZERO).distance_squared(eye);
    frame.panes.sort_by(|a, b| away(b).total_cmp(&away(a)));
    frame.panes.truncate(MOST);
}

pub(crate) struct GlassRenderer {
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    panes: wgpu::Buffer,
    /// The picture behind the panes; each view has its own (see `ViewState::swap`).
    pub copy: Option<((u32, u32), wgpu::Texture)>,
}

impl GlassRenderer {
    pub fn new(gpu: &Gpu, view: &ViewBinding) -> Self {
        let device = &gpu.device;
        let shader = gpu.shader(crate::shader!("glass.wgsl"));
        let entry = |binding, visibility, ty| wgpu::BindGroupLayoutEntry { binding, visibility, ty, count: None };
        let picture = |sample_type, multisampled| wgpu::BindingType::Texture { sample_type, view_dimension: wgpu::TextureViewDimension::D2, multisampled };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("glass layout"),
            entries: &[
                entry(0, wgpu::ShaderStages::FRAGMENT, picture(wgpu::TextureSampleType::Float { filterable: true }, false)),
                entry(1, wgpu::ShaderStages::FRAGMENT, picture(wgpu::TextureSampleType::Depth, super::gpu::samples() > 1)),
                entry(
                    2,
                    wgpu::ShaderStages::VERTEX_FRAGMENT,
                    wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Storage { read_only: true }, has_dynamic_offset: false, min_binding_size: None },
                ),
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("glass"),
            bind_group_layouts: &[Some(&view.layout), Some(&layout)],
            immediate_size: 0,
        });
        // Drawn into the resolved picture, against a depth of one sample: with several, the
        // depth can't be attached, and the pane's own test in the shader would be needed. The
        // scene is drawn with one sample where there is glass (see `draw_glass`).
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("glass"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState { module: &shader, entry_point: Some("vs_main"), buffers: &[Some(Vertex::layout())], compilation_options: Default::default() },
            fragment: Some(wgpu::FragmentState { module: &shader, entry_point: Some("fs_main"), targets: &[Some(HDR_FORMAT.into())], compilation_options: Default::default() }),
            primitive: wgpu::PrimitiveState { cull_mode: None, ..Default::default() },
            depth_stencil: Some(wgpu::DepthStencilState { format: DEPTH_FORMAT, depth_write_enabled: Some(false), depth_compare: Some(DEPTH_COMPARE), stencil: Default::default(), bias: Default::default() }),
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        let panes = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("panes of glass"),
            size: (MOST * std::mem::size_of::<PaneRaw>()) as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self { pipeline, layout, panes, copy: None }
    }
}

/// The pass: each pane over a copy of the picture as the panes before it left it.
pub(crate) fn draw_glass(world: &mut World, cx: &mut PassContext) {
    let frame = world.resource::<RenderFrame>();
    if frame.panes.is_empty() {
        return;
    }
    // Against a depth of several samples it can't be drawn into the resolved picture.
    if super::gpu::samples() > 1 {
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| log::warn!("glass is not drawn in a multisampled scene: insert `Multisampling(false)`"));
        return;
    }
    let size = frame.scene_size;
    let (hdr, depth) = (cx.view(slots::HDR).clone(), cx.view(slots::DEPTH).clone());
    world.resource_scope(|world, glass: &mut GlassRenderer| {
        let gpu = world.resource::<Gpu>();
        let (frame, meshes) = (world.resource::<RenderFrame>(), world.resource::<MeshRenderer>());
        let raw: Vec<PaneRaw> = frame.panes.iter().map(PaneRaw::of).collect();
        gpu.queue.write_buffer(&glass.panes, 0, bytemuck::cast_slice(&raw));
        if glass.copy.as_ref().is_none_or(|(made, _)| *made != size) {
            let copy = gpu.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("behind the glass"),
                size: wgpu::Extent3d { width: size.0, height: size.1, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: HDR_FORMAT,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            });
            glass.copy = Some((size, copy));
        }
        let copy = &glass.copy.as_ref().expect("made above").1;
        let group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("glass"),
            layout: &glass.layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&copy.create_view(&Default::default())) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&depth) },
                wgpu::BindGroupEntry { binding: 2, resource: glass.panes.as_entire_binding() },
            ],
        });
        for (at, pane) in frame.panes.iter().enumerate() {
            let Some((vertices, indices, count)) = meshes.buffers(pane.mesh) else { continue };
            cx.encoder.copy_texture_to_texture(hdr.texture().as_image_copy(), copy.as_image_copy(), copy.size());
            let mut pass = cx.encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("glass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &hdr,
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment { view: &depth, depth_ops: None, stencil_ops: None }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&glass.pipeline);
            pass.set_bind_group(0, &world.resource::<ViewBinding>().bind_group, &[]);
            pass.set_bind_group(1, &group, &[]);
            pass.set_vertex_buffer(0, vertices.slice(..));
            pass.set_index_buffer(indices.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..count, 0, at as u32..at as u32 + 1);
        }
    });
}
