//! Motion vectors for what moves. Temporal anti-aliasing finds last frame's colour for a
//! pixel from the depth there and how the camera moved, which is right for everything that
//! stands still. A thing that moved was somewhere else; this pass draws those things again,
//! writing how far each has come across the picture, and the resolve looks back along that.
//!
//! Only meshes whose place changed since the last frame are drawn, so a still scene pays
//! nothing. Meshes bent by a skeleton are drawn every frame they are posed: the skinning
//! keeps where each vertex was a frame ago, and those are drawn by their own pipeline.

use glam::Mat4;

use super::{
    gpu::{Gpu, DEPTH_COMPARE, DEPTH_FORMAT, MOTION_CLEAR, MOTION_FORMAT},
    mesh::Vertex,
    passage::Within,
    renderer::MeshRenderer,
    skin::Skinner,
    RenderFrame,
};

/// A mesh that is not where it was a frame ago.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Moved {
    pub mesh: u32,
    pub model: Mat4,
    pub was: Mat4,
    pub within: Within,
}

/// Whether a thing has moved enough to be worth the drawing.
pub(crate) fn has_moved(model: &Mat4, was: &Mat4) -> bool {
    !model.abs_diff_eq(*was, 1e-5)
}

/// Must match the instance inputs of `motion.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Instance {
    model: [[f32; 4]; 4],
    was: [[f32; 4]; 4],
    within: f32,
}

/// Must match `Motion` in `motion.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct MotionUniform {
    view_proj: [[f32; 4]; 4],
    now: [[f32; 4]; 4],
    before: [[f32; 4]; 4],
    eye: [f32; 4],
    passage: [[f32; 4]; super::passage::UNIFORM],
}

pub(crate) struct MotionRenderer {
    pipeline: wgpu::RenderPipeline,
    /// For a mesh a skeleton bends, with where each vertex was a frame ago beside it.
    skinned: wgpu::RenderPipeline,
    bind_group: wgpu::BindGroup,
    uniform: wgpu::Buffer,
    instances: wgpu::Buffer,
    room: usize,
}

impl MotionRenderer {
    pub(crate) fn new(gpu: &Gpu) -> Self {
        let device = &gpu.device;
        let shader = gpu.shader(crate::shader!("motion.wgsl"));
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("motion layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("motion"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let instance = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<Instance>() as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &wgpu::vertex_attr_array![
                3 => Float32x4, 4 => Float32x4, 5 => Float32x4, 6 => Float32x4,
                7 => Float32x4, 8 => Float32x4, 9 => Float32x4, 10 => Float32x4,
                12 => Float32,
            ],
        };
        // Where the skinning had each vertex a frame ago: three floats.
        let previous = wgpu::VertexBufferLayout {
            array_stride: 12,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &wgpu::vertex_attr_array![13 => Float32x3],
        };
        let make = |entry_point: &str, buffers: &[Option<wgpu::VertexBufferLayout>]| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("motion"),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some(entry_point),
                    buffers,
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some("fs_main"),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: MOTION_FORMAT,
                        blend: None,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                    compilation_options: Default::default(),
                }),
                primitive: wgpu::PrimitiveState { cull_mode: None, ..Default::default() },
                // Against the depth the main pass left, without changing it; pulled a little
                // toward the eye (depth is reversed) so a surface passes against itself.
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: DEPTH_FORMAT,
                    depth_write_enabled: Some(false),
                    depth_compare: Some(DEPTH_COMPARE),
                    stencil: Default::default(),
                    bias: wgpu::DepthBiasState { constant: 8, slope_scale: 1.5, clamp: 0.0 },
                }),
                multisample: wgpu::MultisampleState { count: super::gpu::samples(), mask: !0, alpha_to_coverage_enabled: false },
                multiview_mask: None,
                cache: None,
            })
        };
        let pipeline = make("vs_main", &[Some(Vertex::layout()), Some(instance.clone())]);
        let skinned = make("vs_skinned", &[Some(Vertex::layout()), Some(instance), Some(previous)]);
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("motion view"),
            size: std::mem::size_of::<MotionUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("motion"),
            layout: &layout,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: uniform.as_entire_binding() }],
        });
        let room = 256;
        Self { pipeline, skinned, bind_group, uniform, instances: Self::buffer(device, room), room }
    }

    fn buffer(device: &wgpu::Device, room: usize) -> wgpu::Buffer {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("motion instances"),
            size: (room * std::mem::size_of::<Instance>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    }

    /// Draws how far each moved mesh has come, and then what `others` draws. Returns whether
    /// anything was drawn: if not, the target was left alone and holds nothing to read.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn render(&mut self, gpu: &Gpu, encoder: &mut wgpu::CommandEncoder, target: &wgpu::TextureView, depth: &wgpu::TextureView, meshes: &MeshRenderer, skinner: Option<&Skinner>, frame: &RenderFrame, others: Option<&dyn Fn(&mut wgpu::RenderPass<'_>)>) -> bool {
        if frame.moved.is_empty() && others.is_none() {
            return false;
        }
        if frame.moved.len() > self.room {
            self.room = frame.moved.len().next_power_of_two();
            self.instances = Self::buffer(&gpu.device, self.room);
        }
        let instances: Vec<Instance> = frame
            .moved
            .iter()
            .map(|moved| Instance { model: moved.model.to_cols_array_2d(), was: moved.was.to_cols_array_2d(), within: moved.within.number() })
            .collect();
        gpu.queue.write_buffer(&self.instances, 0, bytemuck::cast_slice(&instances));
        gpu.queue.write_buffer(
            &self.uniform,
            0,
            bytemuck::bytes_of(&MotionUniform {
                view_proj: frame.view_proj.to_cols_array_2d(),
                now: frame.unjittered_view_proj.to_cols_array_2d(),
                before: frame.previous_view_proj.to_cols_array_2d(),
                eye: frame.camera_position.extend(1.0).to_array(),
                passage: frame.passage.map_or([[0.0; 4]; super::passage::UNIFORM], |passage| passage.uniform()),
            }),
        );
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("motion"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(MOTION_CLEAR), store: wgpu::StoreOp::Store },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: depth,
                depth_ops: None,
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_bind_group(0, &self.bind_group, &[]);
        pass.set_vertex_buffer(1, self.instances.slice(..));
        let mut bound = None;
        for (at, moved) in frame.moved.iter().enumerate() {
            let Some(mesh) = meshes.mesh_draw(moved.mesh) else {
                continue;
            };
            // A skinned mesh has buffers of its own, counted from its first vertex, which its
            // pose of the frame before is read beside.
            match skinner.and_then(|skinner| skinner.previous(moved.mesh)) {
                Some(previous) => {
                    pass.set_pipeline(&self.skinned);
                    pass.set_vertex_buffer(2, previous.slice(..));
                }
                None => pass.set_pipeline(&self.pipeline),
            }
            mesh.bind(&mut pass, &mut bound);
            mesh.draw(&mut pass, at as u32..at as u32 + 1);
        }
        if let Some(others) = others {
            others(&mut pass);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Vec3;

    #[test]
    fn a_thing_has_moved_when_its_place_or_turn_has_changed() {
        let here = Mat4::from_translation(Vec3::new(1.0, 2.0, 3.0));
        assert!(!has_moved(&here, &here));
        assert!(has_moved(&Mat4::from_translation(Vec3::new(1.0, 2.001, 3.0)), &here));
        assert!(has_moved(&(here * Mat4::from_rotation_y(0.01)), &here));
    }
}
