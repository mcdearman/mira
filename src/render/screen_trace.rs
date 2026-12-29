//! Tracing against the last frame's picture, for cards that trace no rays: occlusion with a
//! bounce of colour, contact shadows and reflections of what is on the screen.
//!
//! The lighting asks the same questions either way (`traced_sun`, `contact_occlusion`,
//! `traced_reflection`); here they are answered by looking points up in the last frame:
//! how far off its surfaces were, kept by the pass `keep depth`, and its colours, which the
//! blend over time keeps anyway. So it needs `PostProcess::taa`, which also smooths the few
//! rays there are a frame. Off unless a game sets [`ScreenTracing`].

use super::{gpu::Gpu, slots, view::ViewBinding, PassContext, RenderFrame};
use crate::ecs::World;

/// How much of each to do, from 0 for none to 1. A resource.
#[derive(Clone, Copy, Debug, Default, PartialEq, crate::reflect::Reflect)]
#[reflect(name = "mira.ScreenTracing", default)]
pub struct ScreenTracing {
    /// Darkening where surfaces are close together.
    pub occlusion: f32,
    /// The light nearby surfaces give one another.
    pub bounce: f32,
    /// Shadows of things too small for the shadow maps.
    pub contact: f32,
    /// Reflections of what is on the screen, on surfaces less rough than about a half.
    pub reflections: f32,
}

impl ScreenTracing {
    pub fn all() -> Self {
        Self { occlusion: 1.0, bounce: 1.0, contact: 1.0, reflections: 1.0 }
    }

    pub fn is_on(&self) -> bool {
        self.occlusion > 0.0 || self.contact > 0.0 || self.reflections > 0.0
    }

    /// For the view uniform.
    pub(crate) fn uniform(&self) -> [f32; 4] {
        [self.occlusion, self.contact, self.reflections, self.bounce].map(|v| if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.0 })
    }
}

const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::R32Float;

/// The last frame's distances, and the pass that keeps them.
pub(crate) struct ScreenTracer {
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    kept: Option<((u32, u32), wgpu::TextureView)>,
    /// Whether what is kept is of the frame before this one.
    pub valid: bool,
}

impl ScreenTracer {
    pub fn new(gpu: &Gpu, view: &ViewBinding) -> Self {
        let device = &gpu.device;
        let module = gpu.shader(crate::shader!("keep_depth.wgsl"));
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("keep depth layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Depth,
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: super::gpu::samples() > 1,
                },
                count: None,
            }],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("keep depth"),
            bind_group_layouts: &[Some(&view.layout), Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("keep depth"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState { module: &module, entry_point: Some("vs_main"), buffers: &[], compilation_options: Default::default() },
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs_main"),
                targets: &[Some(FORMAT.into())],
                compilation_options: Default::default(),
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        Self { pipeline, layout, kept: None, valid: false }
    }

    /// The size of what is kept, if anything is.
    pub fn kept_size(&self) -> Option<(u32, u32)> {
        self.kept.as_ref().filter(|_| self.valid).map(|(size, _)| *size)
    }

    /// The last frame's distances, if the last frame was kept.
    pub fn last(&self) -> Option<&wgpu::TextureView> {
        self.kept.as_ref().filter(|_| self.valid).map(|(_, view)| view)
    }

    fn keep(&mut self, gpu: &Gpu, encoder: &mut wgpu::CommandEncoder, view: &wgpu::BindGroup, depth: &wgpu::TextureView, size: (u32, u32)) {
        if self.kept.as_ref().is_none_or(|(kept, _)| *kept != size) {
            let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("last frame's distances"),
                size: wgpu::Extent3d { width: size.0, height: size.1, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: FORMAT,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            });
            self.kept = Some((size, texture.create_view(&Default::default())));
        }
        let group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("keep depth"),
            layout: &self.layout,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(depth) }],
        });
        let target = &self.kept.as_ref().expect("made above").1;
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("keep depth"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, view, &[]);
        pass.set_bind_group(1, &group, &[]);
        pass.draw(0..3, 0..1);
        drop(pass);
        self.valid = true;
    }
}

/// Whether this frame's distances are kept for the next: to trace against (the settings ask
/// for it, frames are blended over time, the view is the window's own, and no rays are traced
/// on the card), or to place the screen probes on (see `screen_probes.rs`).
pub(crate) fn wanted(world: &World) -> bool {
    let frame = world.resource::<RenderFrame>();
    frame.traces_screen || frame.screen_probes.is_some()
}

/// The pass that keeps this frame's distances for the next.
pub(crate) fn keep_depth(world: &mut World, cx: &mut PassContext) {
    // What is kept is the frame's own: a view drawn beside it neither has nor spoils it.
    if world.resource::<RenderFrame>().through.is_some() {
        return;
    }
    if !wanted(world) {
        world.resource_mut::<ScreenTracer>().valid = false;
        return;
    }
    let size = world.resource::<RenderFrame>().scene_size;
    // What binds the kept texture is bound while the pass that writes it runs, so the view
    // is bound without it there: see `ViewBinding::plain`.
    let depth = cx.get_view(slots::BENEATH).unwrap_or_else(|| cx.view(slots::DEPTH)).clone();
    world.resource_scope(|world, tracer: &mut ScreenTracer| {
        tracer.keep(world.resource::<Gpu>(), &mut cx.encoder, &world.resource::<ViewBinding>().plain, &depth, size);
    });
}
