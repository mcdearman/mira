use super::{
    environment::GpuEnvironment,
    gpu::Gpu,
    lights::{LightBuffers, LightGrid},
    raytrace::{RayTracing, TEXTURE_SLOTS},
    shadow::ShadowMaps,
    RenderFrame,
};

/// How the scene is drawn, for looking into it: as it is, or with part of the shading left
/// out. A resource; `Lit` unless changed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, crate::reflect::Reflect)]
#[reflect(name = "mira.ViewMode", default)]
pub enum ViewMode {
    /// Everything: the game as it is played.
    #[default]
    Lit,
    /// Each surface in its own colour, with no light or shadow on it.
    Unlit,
    /// The light alone, on surfaces all the same grey.
    LightingOnly,
    /// Which way each surface faces, as a colour.
    Normals,
    /// The edges of every triangle. Needs a graphics card that can draw lines for polygons;
    /// on one that can't, this is `Unlit`.
    Wireframe,
}

impl ViewMode {
    pub const ALL: [Self; 5] = [
        Self::Lit,
        Self::Unlit,
        Self::LightingOnly,
        Self::Normals,
        Self::Wireframe,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Lit => "Lit",
            Self::Unlit => "Unlit",
            Self::LightingOnly => "Lighting only",
            Self::Normals => "Normals",
            Self::Wireframe => "Wireframe",
        }
    }

    /// Whether what is drawn is a reading of the scene, to be shown as it is, and not a
    /// picture to be exposed and toned like a photograph.
    pub fn is_plain(self) -> bool {
        matches!(self, Self::Unlit | Self::Normals | Self::Wireframe)
    }

    /// What the shaders know it as: see `shade` in `pbr.wgsl`.
    fn number(self) -> f32 {
        match self {
            Self::Lit => 0.0,
            Self::Unlit | Self::Wireframe => 1.0,
            Self::LightingOnly => 2.0,
            Self::Normals => 3.0,
        }
    }
}

/// Must match `View` in `pbr.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct ViewUniform {
    view_proj: [[f32; 4]; 4],
    inverse_view_proj: [[f32; 4]; 4],
    camera_position: [f32; 4],
    camera_forward: [f32; 4],
    sun_direction: [f32; 4],
    sun_color: [f32; 4],
    ambient: [f32; 4],
    fog: [f32; 4],
    sh: [[f32; 4]; 9],
    cascades: [[[f32; 4]; 4]; 4],
    cascade_splits: [f32; 4],
    cascade_texels: [f32; 4],
    shadow_params: [f32; 4],
    viewport: [f32; 4],
    probe_origin: [f32; 4],
    probe_dims: [f32; 4],
    temporal: [f32; 4],
    traced: [f32; 4],
    light_shadows: [[[f32; 4]; 4]; super::lights::SHADOWED],
}

/// Camera, sun, sky and shadow data shared by every pipeline in the main pass. Always bound at
/// group 0; the matching WGSL is the module `mira::pbr`.
pub struct ViewBinding {
    /// Which version of the ray-traced scene's bindings the bind group holds.
    pub(crate) rt_generation: u64,
    buffer: wgpu::Buffer,
    /// The lights with a place, and the cells of the view they are sorted into.
    lights: LightBuffers,
    sky_sampler: wgpu::Sampler,
    pub layout: wgpu::BindGroupLayout,
    pub bind_group: wgpu::BindGroup,
}

impl ViewBinding {
    /// `scene` is the ray-traced scene, bound at 5 when the GPU traces rays.
    pub(crate) fn new(
        gpu: &Gpu,
        shadows: &ShadowMaps,
        sky: &GpuEnvironment,
        scene: Option<&RayTracing>,
    ) -> Self {
        let device = &gpu.device;
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("view uniform"),
            size: std::mem::size_of::<ViewUniform>() as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        // Compute too, for the light probe bake.
        let visible = wgpu::ShaderStages::VERTEX_FRAGMENT | wgpu::ShaderStages::COMPUTE;
        let entry = |binding, ty| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: visible,
            ty,
            count: None,
        };
        let mut entries = vec![
            entry(
                0,
                wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Storage { read_only: true },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
            ),
            entry(
                1,
                wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Depth,
                    view_dimension: wgpu::TextureViewDimension::D2Array,
                    multisampled: false,
                },
            ),
            entry(
                2,
                wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison),
            ),
            entry(
                3,
                wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
            ),
            entry(
                4,
                wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
            ),
        ];
        if scene.is_some() {
            let fragment = |binding, ty, count| wgpu::BindGroupLayoutEntry {
                binding,
                visibility: wgpu::ShaderStages::FRAGMENT | wgpu::ShaderStages::COMPUTE,
                ty,
                count,
            };
            let probe_texture = || wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D3,
                multisampled: false,
            };
            let read_only = || wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Storage { read_only: true },
                has_dynamic_offset: false,
                min_binding_size: None,
            };
            entries.extend([
                fragment(
                    5,
                    wgpu::BindingType::AccelerationStructure {
                        vertex_return: false,
                    },
                    None,
                ),
                fragment(6, read_only(), None),
                fragment(7, read_only(), None),
                fragment(8, read_only(), None),
                fragment(9, read_only(), None),
                fragment(
                    10,
                    wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    std::num::NonZeroU32::new(TEXTURE_SLOTS),
                ),
                fragment(
                    11,
                    wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    None,
                ),
                fragment(12, probe_texture(), None),
                fragment(13, probe_texture(), None),
                fragment(14, probe_texture(), None),
                fragment(15, probe_texture(), None),
                // What moves, in a structure of its own beside the one of what stands still.
                fragment(
                    18,
                    wgpu::BindingType::AccelerationStructure {
                        vertex_return: false,
                    },
                    None,
                ),
            ]);
        }
        // The lights with a place, read where surfaces are shaded.
        for binding in [16, 17] {
            entries.push(wgpu::BindGroupLayoutEntry {
                binding,
                visibility: wgpu::ShaderStages::FRAGMENT | wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Storage { read_only: true },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            });
        }
        // The shadow maps of the lights with a place that cast shadows.
        entries.push(wgpu::BindGroupLayoutEntry {
            binding: 19,
            visibility: wgpu::ShaderStages::FRAGMENT | wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Depth,
                view_dimension: wgpu::TextureViewDimension::D2Array,
                multisampled: false,
            },
            count: None,
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("view layout"),
            entries: &entries,
        });
        let sky_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("sky sampler"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        let lights = LightBuffers::new(device);
        let bind_group = Self::bind(
            device,
            &layout,
            &buffer,
            &lights,
            shadows,
            sky,
            &sky_sampler,
            scene,
        );
        Self {
            rt_generation: scene.map_or(0, |rt| rt.generation),
            buffer,
            lights,
            sky_sampler,
            layout,
            bind_group,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn bind(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        buffer: &wgpu::Buffer,
        lights: &LightBuffers,
        shadows: &ShadowMaps,
        sky: &GpuEnvironment,
        sky_sampler: &wgpu::Sampler,
        scene: Option<&RayTracing>,
    ) -> wgpu::BindGroup {
        let mut entries = vec![
            wgpu::BindGroupEntry {
                binding: 0,
                resource: buffer.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(&shadows.array_view),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::Sampler(&shadows.sampler),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: wgpu::BindingResource::TextureView(&sky.view),
            },
            wgpu::BindGroupEntry {
                binding: 4,
                resource: wgpu::BindingResource::Sampler(sky_sampler),
            },
        ];
        entries.extend([
            wgpu::BindGroupEntry {
                binding: 16,
                resource: lights.lights.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 17,
                resource: lights.grid.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 19,
                resource: wgpu::BindingResource::TextureView(&shadows.light_array_view),
            },
        ]);
        let views = scene.map(|rt| rt.texture_views()).unwrap_or_default();
        if let Some(rt) = scene {
            entries.extend([
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: rt.still.tlas.as_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 18,
                    resource: rt.moving.tlas.as_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 6,
                    resource: rt.vertex_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 7,
                    resource: rt.index_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 8,
                    resource: rt.range_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 9,
                    resource: rt.instance_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 10,
                    resource: wgpu::BindingResource::TextureViewArray(&views),
                },
                wgpu::BindGroupEntry {
                    binding: 11,
                    resource: wgpu::BindingResource::Sampler(&rt.sampler),
                },
            ]);
            for (i, probes) in rt.probes.views().iter().enumerate() {
                entries.push(wgpu::BindGroupEntry {
                    binding: 12 + i as u32,
                    resource: wgpu::BindingResource::TextureView(probes),
                });
            }
        }
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("view bind group"),
            layout,
            entries: &entries,
        })
    }

    /// Points the bind group at a new sky texture.
    pub(crate) fn rebind(
        &mut self,
        gpu: &Gpu,
        shadows: &ShadowMaps,
        sky: &GpuEnvironment,
        scene: Option<&RayTracing>,
    ) {
        self.bind_group = Self::bind(
            &gpu.device,
            &self.layout,
            &self.buffer,
            &self.lights,
            shadows,
            sky,
            &self.sky_sampler,
            scene,
        );
    }

    /// Sends a frame's lights, sorted into the view's cells. Answers whether there is a new
    /// buffer for them, in which case [`rebind`](Self::rebind) is to be called.
    pub(crate) fn write_lights(&mut self, gpu: &Gpu, grid: &LightGrid) -> bool {
        self.lights.write(&gpu.device, &gpu.queue, grid)
    }

    /// Says whether anything is in the traced structure of the things that move, so that a
    /// ray is not traced against it while it is empty. After `write`, which is before the
    /// traced scene has been brought up to date.
    pub(crate) fn say_traced(&self, gpu: &Gpu, any_moving: bool) {
        let said = [if any_moving { 1.0f32 } else { 0.0 }, 0.0, 0.0, 0.0];
        let at = std::mem::offset_of!(ViewUniform, traced) as u64;
        gpu.queue
            .write_buffer(&self.buffer, at, bytemuck::bytes_of(&said));
    }

    pub(crate) fn write(
        &self,
        gpu: &Gpu,
        frame: &RenderFrame,
        mode: ViewMode,
        sky_mips: u32,
        shadows: &ShadowMaps,
        probes: [[f32; 4]; 2],
    ) {
        let v4 = |v: glam::Vec3, w: f32| [v.x, v.y, v.z, w];
        let mut sh = [[0.0; 4]; 9];
        for (dst, src) in sh.iter_mut().zip(frame.sh) {
            *dst = v4(src, 0.0);
        }
        let cascades = &frame.cascades;
        // The size the scene is drawn at: what a fragment's place in the picture is counted in.
        let (w, h) = (
            frame.scene_size.0.max(1) as f32,
            frame.scene_size.1.max(1) as f32,
        );
        let view = ViewUniform {
            view_proj: frame.view_proj.to_cols_array_2d(),
            inverse_view_proj: frame.view_proj.inverse().to_cols_array_2d(),
            camera_position: v4(frame.camera_position, frame.time),
            camera_forward: v4(frame.camera_forward, frame.exposure),
            sun_direction: v4(frame.sun_direction, frame.sky_rotation),
            sun_color: v4(frame.sun_color, frame.sky_intensity),
            ambient: v4(frame.ambient_color, frame.fog.start),
            fog: [
                frame.fog.density,
                frame.fog.height_falloff,
                frame.fog.base_height,
                sky_mips as f32,
            ],
            sh,
            cascades: cascades.matrices.map(|m| m.to_cols_array_2d()),
            cascade_splits: cascades.splits,
            cascade_texels: cascades.texel_sizes,
            shadow_params: [
                1.0 / shadows.resolution as f32,
                if frame.shadows { 1.0 } else { 0.0 },
                mode.number(),
                cascades.splits[3] * 0.8,
            ],
            viewport: [w, h, 1.0 / w, 1.0 / h],
            probe_origin: probes[0],
            probe_dims: probes[1],
            temporal: [
                (frame.frame_index % 1024) as f32,
                if frame.temporal { 1.0 } else { 0.0 },
                frame.jitter.x,
                frame.jitter.y,
            ],
            // Said once the traced scene is up to date: see `say_traced`.
            traced: [0.0; 4],
            light_shadows: std::array::from_fn(|map| {
                frame
                    .light_shadows
                    .get(map)
                    .copied()
                    .unwrap_or_default()
                    .to_cols_array_2d()
            }),
        };
        gpu.queue
            .write_buffer(&self.buffer, 0, bytemuck::bytes_of(&view));
    }
}

#[cfg(test)]
mod tests {
    use super::ViewMode;

    #[test]
    fn the_shaders_tell_the_view_modes_apart() {
        // Wireframe is unlit drawn as lines, so those two share a number; no others do.
        let numbers: Vec<f32> = ViewMode::ALL.iter().map(|mode| mode.number()).collect();
        assert_eq!(numbers, [0.0, 1.0, 2.0, 3.0, 1.0]);
        assert!(!ViewMode::Lit.is_plain() && !ViewMode::LightingOnly.is_plain());
        assert_eq!(ViewMode::default(), ViewMode::Lit);
    }
}
