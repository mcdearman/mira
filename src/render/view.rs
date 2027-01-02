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
    pub const ALL: [Self; 5] =
        [Self::Lit, Self::Unlit, Self::LightingOnly, Self::Normals, Self::Wireframe];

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
    // The first's w is how large the sun looks.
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
    passage: [[f32; 4]; super::passage::UNIFORM],
    room: [f32; 4],
    room_size: [f32; 4],
    previous: [[f32; 4]; 4],
    screen: [f32; 4],
    heavens: super::sky::Heavens,
    game: [[f32; 4]; 8],
}

/// Textures the lighting reads that some games have and others don't, each a single empty
/// texel where there is none.
#[derive(Clone)]
pub(crate) struct Beside {
    /// The light probes of a room (see `room_light.rs`), where no rays are traced.
    pub probes: [wgpu::TextureView; 4],
    pub room_picture: wgpu::TextureView,
    /// The last frame's distances and colours (see `screen_trace.rs`).
    pub last_depth: wgpu::TextureView,
    pub last_color: wgpu::TextureView,
    /// The screen probes' light and places (see `screen_probes.rs`).
    pub screen_probes: wgpu::TextureView,
}

impl Beside {
    fn nothing(device: &wgpu::Device) -> Self {
        let empty = |dimension, format| {
            device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some("nothing"),
                    size: wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension,
                    format,
                    usage: wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                })
                .create_view(&Default::default())
        };
        let picture = empty(wgpu::TextureDimension::D2, wgpu::TextureFormat::Rgba16Float);
        let probe = empty(wgpu::TextureDimension::D3, wgpu::TextureFormat::Rgba16Float);
        Self {
            probes: [0; 4].map(|_| probe.clone()),
            room_picture: picture.clone(),
            last_depth: empty(wgpu::TextureDimension::D2, wgpu::TextureFormat::R32Float),
            screen_probes: device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some("nothing"),
                    size: wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: super::screen_probes::LAYERS },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: super::screen_probes::FORMAT,
                    usage: wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                })
                .create_view(&wgpu::TextureViewDescriptor { dimension: Some(wgpu::TextureViewDimension::D2Array), ..Default::default() }),
            last_color: picture,
        }
    }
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
    /// The same without the last frame's picture, for the pass that writes the next one.
    pub(crate) plain: wgpu::BindGroup,
    pub(crate) beside: Beside,
    nothing: Beside,
    /// Which [`RoomLight`](super::RoomLight) is on the card.
    pub(crate) room_generation: u64,
    pub(crate) room: Option<[[f32; 4]; 4]>,
    /// Whether something in `beside` has changed since the groups were bound.
    pub(crate) stale: bool,
}

impl ViewBinding {
    /// `scene` is the ray-traced scene, bound at 5 when the GPU traces rays.
    pub(crate) fn new(gpu: &Gpu, shadows: &ShadowMaps, sky: &GpuEnvironment, scene: Option<&RayTracing>) -> Self {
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
            entry(2, wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison)),
            entry(
                3,
                wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2Array,
                    multisampled: false,
                },
            ),
            entry(4, wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering)),
        ];
        if scene.is_some_and(|rt| rt.is_soft()) {
            // Traced in software, by the light probes alone: the scene's hierarchies, its
            // triangles and instances, and the materials of what a ray hits.
            let compute = |binding| wgpu::BindGroupLayoutEntry {
                binding,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Storage { read_only: true },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            };
            entries.extend([compute(5), compute(18), compute(23), compute(9)]);
        } else if scene.is_some() {
            let fragment = |binding, ty, count| wgpu::BindGroupLayoutEntry {
                binding,
                visibility: wgpu::ShaderStages::FRAGMENT | wgpu::ShaderStages::COMPUTE,
                ty,
                count,
            };
            let read_only = || wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Storage { read_only: true },
                has_dynamic_offset: false,
                min_binding_size: None,
            };
            entries.extend([
                fragment(5, wgpu::BindingType::AccelerationStructure { vertex_return: false }, None),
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
                fragment(11, wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering), None),
                // What moves, in a structure of its own beside the one of what stands still.
                fragment(18, wgpu::BindingType::AccelerationStructure { vertex_return: false }, None),
            ]);
        }
        // The light probes, the last frame's distances and colours, and the picture of a room.
        let picture = |binding, view_dimension, filterable| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT | wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable }, view_dimension, multisampled: false },
            count: None,
        };
        entries.extend((12..16).map(|probes| picture(probes, wgpu::TextureViewDimension::D3, true)));
        entries.extend([picture(20, wgpu::TextureViewDimension::D2, false), picture(21, wgpu::TextureViewDimension::D2, true), picture(22, wgpu::TextureViewDimension::D2, true)]);
        // The screen probes' light and places, read texel by texel.
        entries.push(picture(24, wgpu::TextureViewDimension::D2Array, false));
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
            ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Depth, view_dimension: wgpu::TextureViewDimension::D2Array, multisampled: false },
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
        let nothing = Beside::nothing(device);
        let bind_group = Self::bind(device, &layout, &buffer, &lights, shadows, sky, &sky_sampler, scene, &nothing);
        Self {
            plain: bind_group.clone(),
            beside: nothing.clone(),
            nothing,
            room_generation: 0,
            room: None,
            stale: false,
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
        beside: &Beside,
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
        let views = scene.filter(|rt| !rt.is_soft()).map(|rt| rt.texture_views()).unwrap_or_default();
        if let Some(soft) = scene.and_then(|rt| rt.soft.as_ref()) {
            let rt = scene.unwrap();
            entries.extend([
                wgpu::BindGroupEntry { binding: 5, resource: soft.nodes.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 18, resource: soft.triangles.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 23, resource: soft.instances.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 9, resource: rt.instance_buffer.as_entire_binding() },
            ]);
        } else if let Some(rt) = scene {
            let (Some(still), Some(moving)) = (&rt.still.tlas, &rt.moving.tlas) else {
                unreachable!("a scene traced by the card has its structures");
            };
            entries.extend([
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: still.as_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 18,
                    resource: moving.as_binding(),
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
        }
        let pictures = scene.map_or(&beside.probes, |rt| rt.probes.views()).iter().chain([&beside.last_depth, &beside.last_color, &beside.room_picture, &beside.screen_probes]);
        entries.extend((12..16).chain(20..23).chain(24..25).zip(pictures).map(|(binding, view)| wgpu::BindGroupEntry { binding, resource: wgpu::BindingResource::TextureView(view) }));
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("view bind group"),
            layout,
            entries: &entries,
        })
    }

    /// Points the bind group at a new sky texture.
    pub(crate) fn rebind(&mut self, gpu: &Gpu, shadows: &ShadowMaps, sky: &GpuEnvironment, scene: Option<&RayTracing>) {
        let bind = |beside: &Beside| Self::bind(&gpu.device, &self.layout, &self.buffer, &self.lights, shadows, sky, &self.sky_sampler, scene, beside);
        self.plain = bind(&Beside { last_depth: self.nothing.last_depth.clone(), last_color: self.nothing.last_color.clone(), ..self.beside.clone() });
        self.bind_group = bind(&self.beside);
    }

    /// Puts the last frame's distances and colours where the lighting looks for them, or
    /// takes them away.
    pub(crate) fn look_back(&mut self, last: Option<(wgpu::TextureView, wgpu::TextureView)>) {
        let (depth, color) = last.unwrap_or_else(|| (self.nothing.last_depth.clone(), self.nothing.last_color.clone()));
        self.stale |= self.beside.last_depth != depth || self.beside.last_color != color;
        (self.beside.last_depth, self.beside.last_color) = (depth, color);
    }

    /// Puts the screen probes' light and places where the lighting looks for them, or takes
    /// them away.
    pub(crate) fn gather_at(&mut self, probes: Option<wgpu::TextureView>) {
        let probes = probes.unwrap_or_else(|| self.nothing.screen_probes.clone());
        self.stale |= self.beside.screen_probes != probes;
        self.beside.screen_probes = probes;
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
        // Only the first of the four: the rest say what the screen probes hold, written with
        // the rest of the view.
        let said = if any_moving { 1.0f32 } else { 0.0 };
        let at = std::mem::offset_of!(ViewUniform, traced) as u64;
        gpu.queue.write_buffer(&self.buffer, at, bytemuck::bytes_of(&said));
    }

    pub(crate) fn write(&self, gpu: &Gpu, frame: &RenderFrame, mode: ViewMode, sky_mips: u32, shadows: &ShadowMaps, probes: [[f32; 4]; 4]) {
        let v4 = |v: glam::Vec3, w: f32| [v.x, v.y, v.z, w];
        let mut sh = [[0.0; 4]; 9];
        for (dst, src) in sh.iter_mut().zip(frame.sh) {
            *dst = v4(src, 0.0);
        }
        sh[0][3] = frame.sun_radius;
        sh[1][3] = if frame.planet_radius > 0.0 { 0.5 / frame.planet_radius } else { 0.0 };
        let cascades = &frame.cascades;
        // The size the scene is drawn at: what a fragment's place in the picture is counted in.
        let (w, h) = (frame.scene_size.0.max(1) as f32, frame.scene_size.1.max(1) as f32);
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
            // x is said once the traced scene is up to date: see `say_traced`. Then whether the
            // screen probes hold light this frame, and the side of their tiles.
            traced: [0.0, if frame.screen_probes_now { 1.0 } else { 0.0 }, frame.screen_probes.map_or(16.0, |s| s.tile as f32), 0.0],
            light_shadows: std::array::from_fn(|map| frame.light_shadows.get(map).copied().unwrap_or_default().to_cols_array_2d()),
            passage: frame.passage.map_or([[0.0; 4]; super::passage::UNIFORM], |passage| passage.uniform()),
            room: probes[2],
            room_size: probes[3],
            previous: frame.previous_view_proj.to_cols_array_2d(),
            screen: if frame.traces_now { frame.screen } else { [0.0; 4] },
            heavens: frame.heavens,
            game: frame.game.map(|v| v.to_array()),
        };
        gpu.queue
            .write_buffer(&self.buffer, 0, bytemuck::bytes_of(&view));
    }
}

#[cfg(test)]
mod tests {
    use glam::{Mat4, Vec2, Vec3, Vec4, Vec4Swizzles};

    use super::ViewMode;
    use crate::render::Camera;

    /// Which way a point of the picture looks, as `sky.wgsl` finds it.
    fn toward(back: Mat4, ndc: Vec2) -> Vec3 {
        let ahead = back * Vec4::new(ndc.x, ndc.y, 0.0, 1.0);
        let nearer = back.z_axis;
        (if nearer.w.abs() > 1e-6 { ahead.xyz() * nearer.w.signum() } else { -nearer.xyz() * ahead.w.signum() }).normalize()
    }

    #[test]
    fn a_point_of_the_picture_looks_the_same_way_however_far_from_the_middle_the_camera_is() {
        for camera in [Camera::default(), Camera::orthographic(30.0), Camera { near: 5.0, fov_y: 0.3, ..Default::default() }] {
            let (projection, looks) = (camera.projection(16.0 / 9.0), Vec3::new(-0.6, -0.2, -0.75));
            let from = |at: Vec3| (projection * Mat4::look_to_rh(at, looks, Vec3::Y)).inverse();
            let near = from(Vec3::ZERO);
            for far in [from(Vec3::new(8_000.0, 50.0, 4_000.0)), from(Vec3::new(-30_000.0, 11.0, 20_000.0))] {
                for ndc in [Vec2::ZERO, Vec2::new(0.9, -0.8), Vec2::new(-0.3, 0.7)] {
                    // As the one point is unprojected at two depths.
                    let at = |z: f32| near.project_point3(ndc.extend(z));
                    let want = (at(0.5) - at(1.0)).normalize();
                    assert!(toward(near, ndc).distance(want) < 1e-5, "{} {want}", toward(near, ndc));
                    assert!(toward(far, ndc).distance(want) < 2e-5, "off by {} at {ndc}", toward(far, ndc).distance(want));
                }
            }
        }
    }

    #[test]
    fn the_shaders_tell_the_view_modes_apart() {
        // Wireframe is unlit drawn as lines, so those two share a number; no others do.
        let numbers: Vec<f32> = ViewMode::ALL.iter().map(|mode| mode.number()).collect();
        assert_eq!(numbers, [0.0, 1.0, 2.0, 3.0, 1.0]);
        assert!(!ViewMode::Lit.is_plain() && !ViewMode::LightingOnly.is_plain());
        assert_eq!(ViewMode::default(), ViewMode::Lit);
    }
}
