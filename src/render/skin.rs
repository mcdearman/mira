//! Skinning on the GPU: every frame a compute pass poses each skinned mesh by its joint
//! palette, writing the posed vertices straight into the mesh's own vertex buffer. Drawing,
//! the shadow cascades and the ray-traced scene then all see the posed figure. Before it
//! overwrites a vertex it keeps where the vertex was, for the motion pass (see `motion.rs`).

use std::{
    collections::{hash_map::Entry, HashMap, HashSet},
    sync::Arc,
};

use glam::{Mat4, Vec3};
use wgpu::util::DeviceExt;

use super::{animation::SkinWeights, gpu::Gpu, mesh::Mesh, renderer::MeshRenderer};
use crate::assets::Assets;

/// One skinned mesh to pose this frame.
pub(crate) struct SkinJob {
    /// The entity's own copy of the mesh, which the posed vertices overwrite.
    pub mesh: u32,
    /// The shared mesh in its bind pose.
    pub source: u32,
    pub weights: Arc<SkinWeights>,
    pub palette: Vec<Mat4>,
    /// Where the entity is, and which space it is in, for the motion pass.
    pub model: Mat4,
    pub within: super::passage::Within,
}

struct Source {
    rest: wgpu::Buffer,
    influences: wgpu::Buffer,
    vertices: u32,
}

pub(crate) struct Skinner {
    pipeline: wgpu::ComputePipeline,
    layout: wgpu::BindGroupLayout,
    sources: HashMap<u32, Source>,
    /// For each source, what each joint moves of it.
    reaches: HashMap<u32, Vec<Reach>>,
    palette: wgpu::Buffer,
    palette_capacity: usize,
    params: wgpu::Buffer,
    params_capacity: usize,
    /// Bind groups and workgroup counts for this frame's dispatches.
    dispatches: Vec<(wgpu::BindGroup, u32)>,
    /// For each posed mesh, where its vertices were posed the frame before: three floats a
    /// vertex, written by the skinning just before it poses them again.
    previous: HashMap<u32, wgpu::Buffer>,
    /// Meshes posed for the first time this frame, whose last pose is not yet known.
    fresh: HashSet<u32>,
}

/// A ball round all the vertices of a mesh that one joint has a part in moving, as it is bound.
struct Reach {
    joint: u16,
    middle: Vec3,
    radius: f32,
}

/// What each joint moves of a mesh.
fn reaches(mesh: &Mesh, weights: &SkinWeights) -> Vec<Reach> {
    let mut boxes: HashMap<u16, (Vec3, Vec3)> = HashMap::new();
    for (vertex, (joints, shares)) in mesh.vertices.iter().zip(weights.joints.iter().zip(&weights.weights)) {
        let at = Vec3::from(vertex.position);
        for (joint, _) in joints.iter().zip(shares).filter(|(_, share)| **share > 0.0) {
            let (low, high) = boxes.entry(*joint).or_insert((at, at));
            (*low, *high) = (low.min(at), high.max(at));
        }
    }
    boxes.into_iter().map(|(joint, (low, high))| Reach { joint, middle: (low + high) * 0.5, radius: low.distance(high) * 0.5 }).collect()
}

/// A ball that holds the whole of a mesh as its joints pose it. A vertex is moved to a mean of
/// where its joints would each have it, so it is within any ball that holds all of those.
fn posed(reaches: &[Reach], palette: &[Mat4]) -> Option<(Vec3, f32)> {
    let balls: Vec<(Vec3, f32)> = reaches
        .iter()
        .filter_map(|reach| {
            let joint = palette.get(reach.joint as usize)?;
            let scale = [joint.x_axis, joint.y_axis, joint.z_axis].map(|axis| axis.truncate().length()).into_iter().fold(0.0, f32::max);
            Some((joint.transform_point3(reach.middle), reach.radius * scale))
        })
        .collect();
    let low = balls.iter().map(|(at, r)| *at - *r).reduce(Vec3::min)?;
    let high = balls.iter().map(|(at, r)| *at + *r).reduce(Vec3::max)?;
    let middle = (low + high) * 0.5;
    Some((middle, balls.iter().map(|(at, r)| at.distance(middle) + r).fold(0.0, f32::max)))
}

const PARAMS_STRIDE: u64 = 256;

impl Skinner {
    /// Takes the pipeline of a skinner freshly built from the current shader, keeping this
    /// one's buffers.
    pub(crate) fn adopt_pipeline(&mut self, fresh: Self) {
        self.pipeline = fresh.pipeline;
    }

    pub(crate) fn new(gpu: &Gpu) -> Self {
        let device = &gpu.device;
        let module = crate::shader!("skin.wgsl").module(device);
        let storage = |binding, read_only| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Storage { read_only },
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("skinning layout"),
            entries: &[
                storage(0, true),
                storage(1, true),
                storage(2, true),
                storage(3, false),
                storage(5, false),
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("skinning"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("skinning"),
            layout: Some(&pipeline_layout),
            module: &module,
            entry_point: Some("skin"),
            compilation_options: Default::default(),
            cache: None,
        });
        Self {
            pipeline,
            layout,
            sources: HashMap::new(),
            reaches: HashMap::new(),
            palette: Self::buffer(device, "skin palette", 64 * 64, wgpu::BufferUsages::STORAGE),
            palette_capacity: 64,
            params: Self::buffer(device, "skin params", PARAMS_STRIDE * 64, wgpu::BufferUsages::UNIFORM),
            params_capacity: 64,
            dispatches: Vec::new(),
            previous: HashMap::new(),
            fresh: HashSet::new(),
        }
    }

    fn buffer(device: &wgpu::Device, label: &str, size: u64, usage: wgpu::BufferUsages) -> wgpu::Buffer {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size,
            usage: usage | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    }

    /// Sees to it that what decides whether a posed mesh is in view goes by where the pose has
    /// it, not by where it was bound: a figure that leans or flies is a long way from that. The
    /// ball it goes by only ever grows, to take each new pose in, so it soon stays as it is.
    pub(crate) fn bound(&mut self, renderer: &mut MeshRenderer, meshes: &Assets<Mesh>, jobs: &[SkinJob]) {
        for job in jobs {
            let reaches = match self.reaches.entry(job.source) {
                Entry::Occupied(known) => known.into_mut(),
                Entry::Vacant(new) => match meshes.get_by_id(job.source) {
                    Some(mesh) => new.insert(reaches(mesh, &job.weights)),
                    None => continue,
                },
            };
            if let Some((middle, radius)) = posed(reaches, &job.palette).filter(|(at, r)| at.is_finite() && r.is_finite()) {
                renderer.hold(job.mesh, middle, radius);
            }
        }
    }

    /// Uploads this frame's palettes and prepares a dispatch for every job whose meshes are on
    /// the GPU.
    pub(crate) fn prepare(&mut self, gpu: &Gpu, renderer: &MeshRenderer, meshes: &Assets<Mesh>, jobs: &[SkinJob]) {
        self.dispatches.clear();
        self.fresh.clear();
        // A mesh not posed this frame starts afresh when it is next.
        self.previous.retain(|mesh, _| jobs.iter().any(|job| job.mesh == *mesh));
        if jobs.is_empty() {
            return;
        }
        let device = &gpu.device;
        for job in jobs {
            if self.sources.contains_key(&job.source) {
                continue;
            }
            let Some(mesh) = meshes.get_by_id(job.source) else { continue };
            if mesh.vertices.len() != job.weights.joints.len() {
                log::warn!("skin weights don't match the mesh ({} vertices, {} weights)", mesh.vertices.len(), job.weights.joints.len());
                continue;
            }
            // Per vertex: four joint indices, then four weights (as bits).
            let influences: Vec<u32> = job
                .weights
                .joints
                .iter()
                .zip(&job.weights.weights)
                .flat_map(|(j, w)| [j[0] as u32, j[1] as u32, j[2] as u32, j[3] as u32, w[0].to_bits(), w[1].to_bits(), w[2].to_bits(), w[3].to_bits()])
                .collect();
            let make = |label, contents: &[u8]| {
                device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some(label),
                    contents,
                    usage: wgpu::BufferUsages::STORAGE,
                })
            };
            self.sources.insert(
                job.source,
                Source {
                    rest: make("skin rest pose", bytemuck::cast_slice(&mesh.vertices)),
                    influences: make("skin influences", bytemuck::cast_slice(&influences)),
                    vertices: mesh.vertices.len() as u32,
                },
            );
        }

        let joints: usize = jobs.iter().map(|j| j.palette.len()).sum();
        if joints > self.palette_capacity {
            self.palette_capacity = joints.next_power_of_two();
            self.palette = Self::buffer(device, "skin palette", self.palette_capacity as u64 * 64, wgpu::BufferUsages::STORAGE);
        }
        if jobs.len() > self.params_capacity {
            self.params_capacity = jobs.len().next_power_of_two();
            self.params = Self::buffer(device, "skin params", PARAMS_STRIDE * self.params_capacity as u64, wgpu::BufferUsages::UNIFORM);
        }
        let mut palette: Vec<Mat4> = Vec::with_capacity(joints);
        let mut params = vec![0u8; PARAMS_STRIDE as usize * jobs.len()];
        for (i, job) in jobs.iter().enumerate() {
            let (Some(source), Some(target)) = (self.sources.get(&job.source), renderer.vertex_buffer(job.mesh)) else {
                palette.extend_from_slice(&job.palette);
                continue;
            };
            let offset = palette.len() as u32;
            palette.extend_from_slice(&job.palette);
            let previous = match self.previous.entry(job.mesh) {
                Entry::Occupied(known) => known.into_mut(),
                Entry::Vacant(new) => {
                    self.fresh.insert(job.mesh);
                    new.insert(device.create_buffer(&wgpu::BufferDescriptor {
                        label: Some("skin previous pose"),
                        size: source.vertices as u64 * 12,
                        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::VERTEX,
                        mapped_at_creation: false,
                    }))
                }
            };
            let p = [source.vertices, offset, 0, 0];
            params[i * PARAMS_STRIDE as usize..][..16].copy_from_slice(bytemuck::bytes_of(&p));
            let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("skinning"),
                layout: &self.layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: source.rest.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: source.influences.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: self.palette.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: target.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 5,
                        resource: previous.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 4,
                        resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                            buffer: &self.params,
                            offset: i as u64 * PARAMS_STRIDE,
                            size: wgpu::BufferSize::new(16),
                        }),
                    },
                ],
            });
            self.dispatches.push((bind_group, source.vertices.div_ceil(64)));
        }
        gpu.queue.write_buffer(&self.palette, 0, bytemuck::cast_slice(&palette));
        gpu.queue.write_buffer(&self.params, 0, &params);
    }

    /// Where a posed mesh's vertices were the frame before, three floats each, if it was posed
    /// then too.
    pub(crate) fn previous(&self, mesh: u32) -> Option<&wgpu::Buffer> {
        self.previous.get(&mesh).filter(|_| !self.fresh.contains(&mesh))
    }

    /// Records the posing, before anything reads the vertices.
    pub(crate) fn dispatch(&self, encoder: &mut wgpu::CommandEncoder) {
        if self.dispatches.is_empty() {
            return;
        }
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("skinning"),
            timestamp_writes: None,
        });
        pass.set_pipeline(&self.pipeline);
        for (bind_group, groups) in &self.dispatches {
            pass.set_bind_group(0, bind_group, &[]);
            pass.dispatch_workgroups(*groups, 1, 1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// However its joints are turned, no vertex is outside the ball a posed mesh is said to be in.
    #[test]
    fn a_posed_mesh_is_within_the_ball_it_goes_by() {
        let mesh = Mesh::uv_sphere(0.5, 16, 10);
        // The upper half goes with one joint, the lower with another, blended between.
        let share = |y: f32| (y * 2.0 + 0.5).clamp(0.0, 1.0);
        let weights = SkinWeights {
            joints: vec![[0, 1, 0, 0]; mesh.vertices.len()],
            weights: mesh.vertices.iter().map(|v| [share(v.position[1]), 1.0 - share(v.position[1]), 0.0, 0.0]).collect(),
        };
        let parts = reaches(&mesh, &weights);
        assert_eq!(parts.len(), 2);
        for i in 0..40 {
            let turn = i as f32 * 0.37;
            let palette = [Mat4::from_translation(Vec3::new(2.0 * turn.sin(), 1.0, 0.3)) * Mat4::from_rotation_x(turn), Mat4::from_rotation_z(turn * 1.7) * Mat4::from_translation(Vec3::Y * 0.8)];
            let (middle, radius) = posed(&parts, &palette).unwrap();
            for (v, w) in mesh.vertices.iter().zip(&weights.weights) {
                let at = Vec3::from(v.position);
                let now = palette[0].transform_point3(at) * w[0] + palette[1].transform_point3(at) * w[1];
                assert!(now.distance(middle) <= radius + 1e-4, "{now} is outside {radius} round {middle}");
            }
        }
        assert!(posed(&parts, &[]).is_none());
    }
}
