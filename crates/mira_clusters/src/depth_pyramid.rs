//! The depth pyramid made on the card (`depth_pyramid.wgsl`).

use super::{pyramid_levels, pyramid_size, Depth, GpuOcclusion, DEPTH_PYRAMID};

/// A depth made smaller level by level, each texel keeping the farthest depth it covers: for
/// testing whether something is hidden (`occluded` in [`super::OCCLUSION`]) and for tracing
/// rays along the screen.
///
/// Level 0 is half the depth's size, rounded down, and each level half the one before, down
/// to one texel. Odd edges are folded into the last texel, so the texel of level n that covers
/// the depth's pixel p is `min(p >> (n + 1), size of level n - 1)` and holds the farthest of
/// every sample of every pixel it covers.
///
/// Made for one size of depth, a number of samples and a kind of depth; make another when the
/// picture changes size.
pub struct DepthPyramid {
    device: wgpu::Device,
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    screen: [u32; 2],
    depth: Depth,
    first: wgpu::ComputePipeline,
    first_layout: wgpu::BindGroupLayout,
    samples: u32,
    down: wgpu::ComputePipeline,
    /// Level n to level n + 1, for each level after the first.
    downs: Vec<wgpu::BindGroup>,
    /// The bind group for the last depth given, kept while the same one is.
    first_bind: Option<(wgpu::TextureView, wgpu::BindGroup)>,
}

impl DepthPyramid {
    /// The format of every level.
    pub const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::R32Float;

    /// For a depth `screen` pixels in size with `samples` samples (1 for one).
    pub fn new(device: &wgpu::Device, screen: [u32; 2], samples: u32, depth: Depth) -> Self {
        assert!(screen[0] > 0 && screen[1] > 0, "a depth of no pixels");
        let size = pyramid_size(screen);
        let levels = pyramid_levels(screen);
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("depth pyramid"),
            size: wgpu::Extent3d {
                width: size[0],
                height: size[1],
                depth_or_array_layers: 1,
            },
            mip_level_count: levels,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: Self::FORMAT,
            // Copied from, for tests and tools that look at it.
            usage: wgpu::TextureUsages::STORAGE_BINDING
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let level = |n: u32| {
            texture.create_view(&wgpu::TextureViewDescriptor {
                label: Some("depth pyramid level"),
                base_mip_level: n,
                mip_level_count: Some(1),
                ..Default::default()
            })
        };

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("depth pyramid"),
            source: wgpu::ShaderSource::Wgsl(DEPTH_PYRAMID.into()),
        });
        let texture_entry = |binding: u32, sample_type, multisampled| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Texture {
                sample_type,
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled,
            },
            count: None,
        };
        let next = wgpu::BindGroupLayoutEntry {
            binding: 3,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::StorageTexture {
                access: wgpu::StorageTextureAccess::WriteOnly,
                format: Self::FORMAT,
                view_dimension: wgpu::TextureViewDimension::D2,
            },
            count: None,
        };
        let layout = |label: &str, source: wgpu::BindGroupLayoutEntry| {
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some(label),
                entries: &[source, next],
            })
        };
        let first_layout = if samples > 1 {
            layout(
                "depth pyramid from depth",
                texture_entry(1, wgpu::TextureSampleType::Depth, true),
            )
        } else {
            layout(
                "depth pyramid from depth",
                texture_entry(0, wgpu::TextureSampleType::Depth, false),
            )
        };
        let down_layout = layout(
            "depth pyramid level to level",
            texture_entry(
                2,
                wgpu::TextureSampleType::Float { filterable: false },
                false,
            ),
        );
        let pipeline = |layout: &wgpu::BindGroupLayout, entry: &str| {
            let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some(entry),
                bind_group_layouts: &[Some(layout)],
                immediate_size: 0,
            });
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(entry),
                layout: Some(&pipeline_layout),
                module: &shader,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                cache: None,
            })
        };
        let kind = match depth {
            Depth::Reversed => "reversed",
            Depth::Ordinary => "ordinary",
        };
        let first = if samples > 1 {
            pipeline(&first_layout, &format!("first_{kind}_samples"))
        } else {
            pipeline(&first_layout, &format!("first_{kind}"))
        };
        let down = pipeline(&down_layout, &format!("down_{kind}"));
        let downs = (1..levels)
            .map(|n| {
                device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("depth pyramid level to level"),
                    layout: &down_layout,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 2,
                            resource: wgpu::BindingResource::TextureView(&level(n - 1)),
                        },
                        wgpu::BindGroupEntry {
                            binding: 3,
                            resource: wgpu::BindingResource::TextureView(&level(n)),
                        },
                    ],
                })
            })
            .collect();
        DepthPyramid {
            device: device.clone(),
            view: texture.create_view(&Default::default()),
            texture,
            screen,
            depth,
            first,
            first_layout,
            samples,
            down,
            downs,
            first_bind: None,
        }
    }

    /// Makes every level from `depth`, a view of a depth texture of the size and samples the
    /// pyramid was made for, bound for sampling (its texture made with TEXTURE_BINDING).
    pub fn record(&mut self, encoder: &mut wgpu::CommandEncoder, depth: &wgpu::TextureView) {
        if self.first_bind.as_ref().is_none_or(|(v, _)| v != depth) {
            let level0 = self.texture.create_view(&wgpu::TextureViewDescriptor {
                label: Some("depth pyramid level"),
                base_mip_level: 0,
                mip_level_count: Some(1),
                ..Default::default()
            });
            let bind = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("depth pyramid from depth"),
                layout: &self.first_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: if self.samples > 1 { 1 } else { 0 },
                        resource: wgpu::BindingResource::TextureView(depth),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: wgpu::BindingResource::TextureView(&level0),
                    },
                ],
            });
            self.first_bind = Some((depth.clone(), bind));
        }
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("depth pyramid"),
            timestamp_writes: None,
        });
        let groups = |n: u32| {
            let [w, h] = self.size();
            ((w >> n).max(1).div_ceil(8), (h >> n).max(1).div_ceil(8))
        };
        pass.set_pipeline(&self.first);
        pass.set_bind_group(0, &self.first_bind.as_ref().unwrap().1, &[]);
        let (x, y) = groups(0);
        pass.dispatch_workgroups(x, y, 1);
        pass.set_pipeline(&self.down);
        for (i, bind) in self.downs.iter().enumerate() {
            pass.set_bind_group(0, bind, &[]);
            let (x, y) = groups(i as u32 + 1);
            pass.dispatch_workgroups(x, y, 1);
        }
    }

    /// Every level, for binding as a `texture_2d<f32>` (unfilterable float) and reading with
    /// `textureLoad`.
    pub fn view(&self) -> &wgpu::TextureView {
        &self.view
    }

    pub fn texture(&self) -> &wgpu::Texture {
        &self.texture
    }

    /// The size of level 0.
    pub fn size(&self) -> [u32; 2] {
        pyramid_size(self.screen)
    }

    /// The size of the depth it is made from.
    pub fn screen(&self) -> [u32; 2] {
        self.screen
    }

    /// How many samples a pixel the depth it is made from has.
    pub fn samples(&self) -> u32 {
        self.samples
    }

    pub fn levels(&self) -> u32 {
        self.texture.mip_level_count()
    }

    pub fn depth(&self) -> Depth {
        self.depth
    }

    /// What `occluded` needs to test against this pyramid, whose depth was drawn with
    /// `view_proj` (world to clip space, columns first).
    pub fn occlusion(&self, view_proj: [[f32; 4]; 4]) -> GpuOcclusion {
        GpuOcclusion {
            view_proj,
            screen: [self.screen[0] as f32, self.screen[1] as f32],
            reversed: (self.depth == Depth::Reversed) as u32,
            _pad: 0,
        }
    }
}
