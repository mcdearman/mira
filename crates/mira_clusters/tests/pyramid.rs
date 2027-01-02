//! The depth pyramid and the occlusion test, run on whatever card there is (a software one
//! will do): the pyramid against one worked out here from the same depth, and spheres in
//! front of, behind and beside something near.

use mira_clusters::gpu::{Depth, DepthPyramid};
use wgpu::util::DeviceExt;

fn card() -> Option<(wgpu::Device, wgpu::Queue)> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&Default::default())).ok()?;
    pollster::block_on(adapter.request_device(&Default::default())).ok()
}

fn depth_texture(device: &wgpu::Device, size: [u32; 2], samples: u32) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("depth"),
        size: wgpu::Extent3d {
            width: size[0],
            height: size[1],
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: samples,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Depth32Float,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    })
}

/// The depth written at a pixel's sample: a number from a hash that a float holds exactly, or,
/// in the top left third, the nearest depth there is.
fn pattern(x: u32, y: u32, sample: u32, size: [u32; 2], depth: Depth) -> f32 {
    if x < size[0] / 3 && y < size[1] / 3 {
        return if depth == Depth::Reversed { 1.0 } else { 0.0 };
    }
    let mut h = x.wrapping_mul(73856093) ^ y.wrapping_mul(19349663) ^ sample.wrapping_mul(83492791);
    h ^= h >> 13;
    h = h.wrapping_mul(0x5bd1e995);
    h ^= h >> 15;
    (h & 0xffff) as f32 / 65536.0
}

const PATTERN: &str = "
struct Params { size: vec2<u32>, reversed: u32, _pad: u32 }
@group(0) @binding(0) var<uniform> params: Params;

@vertex
fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let uv = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4<f32>(uv * 2.0 - 1.0, 0.5, 1.0);
}

fn pattern(x: u32, y: u32, sample: u32) -> f32 {
    if x < params.size.x / 3u && y < params.size.y / 3u {
        return select(0.0, 1.0, params.reversed != 0u);
    }
    var h = (x * 73856093u) ^ (y * 19349663u) ^ (sample * 83492791u);
    h ^= h >> 13u;
    h = h * 0x5bd1e995u;
    h ^= h >> 15u;
    return f32(h & 0xffffu) / 65536.0;
}

@fragment
fn one(@builtin(position) at: vec4<f32>) -> @builtin(frag_depth) f32 {
    return pattern(u32(at.x), u32(at.y), 0u);
}

// Run for each sample, so that each has its own depth.
@fragment
fn each(@builtin(position) at: vec4<f32>, @builtin(sample_index) s: u32) -> @builtin(frag_depth) f32 {
    return pattern(u32(at.x), u32(at.y), s);
}
";

/// Draws `pattern` into a new depth texture.
fn patterned(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    size: [u32; 2],
    samples: u32,
    depth: Depth,
) -> wgpu::Texture {
    let texture = depth_texture(device, size, samples);
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("pattern"),
        source: wgpu::ShaderSource::Wgsl(PATTERN.into()),
    });
    let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("pattern"),
        layout: None,
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vs"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        primitive: Default::default(),
        depth_stencil: Some(wgpu::DepthStencilState {
            format: wgpu::TextureFormat::Depth32Float,
            depth_write_enabled: Some(true),
            depth_compare: Some(wgpu::CompareFunction::Always),
            stencil: Default::default(),
            bias: Default::default(),
        }),
        multisample: wgpu::MultisampleState {
            count: samples,
            ..Default::default()
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some(if samples > 1 { "each" } else { "one" }),
            compilation_options: Default::default(),
            targets: &[],
        }),
        multiview_mask: None,
        cache: None,
    });
    let params: [u32; 4] = [size[0], size[1], (depth == Depth::Reversed) as u32, 0];
    let params = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: None,
        contents: bytemuck::cast_slice(&params),
        usage: wgpu::BufferUsages::UNIFORM,
    });
    let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: params.as_entire_binding(),
        }],
    });
    let view = texture.create_view(&Default::default());
    let mut encoder = device.create_command_encoder(&Default::default());
    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("pattern"),
            color_attachments: &[],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &view,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(0.0),
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &bind, &[]);
        pass.draw(0..3, 0..1);
    }
    queue.submit([encoder.finish()]);
    texture
}

/// Each level of the pyramid, texel by texel, as the card made it.
fn levels(device: &wgpu::Device, queue: &wgpu::Queue, pyramid: &DepthPyramid) -> Vec<Vec<f32>> {
    (0..pyramid.levels())
        .map(|level| {
            let w = (pyramid.size()[0] >> level).max(1);
            let h = (pyramid.size()[1] >> level).max(1);
            let row = (w * 4).div_ceil(256) * 256;
            let staging = device.create_buffer(&wgpu::BufferDescriptor {
                label: None,
                size: (row * h) as u64,
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            });
            let mut encoder = device.create_command_encoder(&Default::default());
            encoder.copy_texture_to_buffer(
                wgpu::TexelCopyTextureInfo {
                    texture: pyramid.texture(),
                    mip_level: level,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                wgpu::TexelCopyBufferInfo {
                    buffer: &staging,
                    layout: wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(row),
                        rows_per_image: Some(h),
                    },
                },
                wgpu::Extent3d {
                    width: w,
                    height: h,
                    depth_or_array_layers: 1,
                },
            );
            queue.submit([encoder.finish()]);
            staging.slice(..).map_async(wgpu::MapMode::Read, |_| {});
            device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
            let bytes = staging.slice(..).get_mapped_range().unwrap().to_vec();
            (0..h)
                .flat_map(|y| {
                    let at = (y * row) as usize;
                    bytemuck::cast_slice::<u8, f32>(&bytes[at..at + w as usize * 4]).to_vec()
                })
                .collect()
        })
        .collect()
}

/// The pyramid worked out here, the plain way: each pixel's samples go to the texel of each
/// level that covers it, min(pixel >> (level + 1), the level's size - 1).
fn expected(size: [u32; 2], samples: u32, depth: Depth) -> Vec<Vec<f32>> {
    let farther = |a: f32, b: f32| {
        if depth == Depth::Reversed {
            a.min(b)
        } else {
            a.max(b)
        }
    };
    let mut out = Vec::new();
    let (mut w, mut h) = ((size[0] >> 1).max(1), (size[1] >> 1).max(1));
    let mut level = 0;
    loop {
        let mut texels = vec![None::<f32>; (w * h) as usize];
        for y in 0..size[1] {
            for x in 0..size[0] {
                let t = (y >> (level + 1)).min(h - 1) * w + (x >> (level + 1)).min(w - 1);
                for s in 0..samples {
                    let d = pattern(x, y, s, size, depth);
                    let t = &mut texels[t as usize];
                    *t = Some(t.map_or(d, |v| farther(v, d)));
                }
            }
        }
        out.push(texels.into_iter().map(|t| t.unwrap()).collect());
        if w == 1 && h == 1 {
            return out;
        }
        (w, h) = ((w >> 1).max(1), (h >> 1).max(1));
        level += 1;
    }
}

fn the_pyramid_keeps_the_farthest(size: [u32; 2], samples: u32, depth: Depth) {
    let Some((device, queue)) = card() else {
        eprintln!("no card here, not even a software one: skipped");
        return;
    };
    let texture = patterned(&device, &queue, size, samples, depth);
    let mut pyramid = DepthPyramid::new(&device, size, samples, depth);
    let want = expected(size, samples, depth);
    assert_eq!(pyramid.levels() as usize, want.len(), "levels");
    let mut encoder = device.create_command_encoder(&Default::default());
    pyramid.record(&mut encoder, &texture.create_view(&Default::default()));
    queue.submit([encoder.finish()]);
    let got = levels(&device, &queue, &pyramid);
    for (level, (got, want)) in got.iter().zip(&want).enumerate() {
        assert_eq!(
            got, want,
            "level {level} of {size:?}, {samples} samples, {depth:?}"
        );
    }
}

#[test]
fn a_pyramid_of_reversed_depth_keeps_the_smallest_even_at_odd_edges() {
    the_pyramid_keeps_the_farthest([37, 23], 1, Depth::Reversed);
}

#[test]
fn a_pyramid_of_ordinary_depth_keeps_the_largest_even_at_odd_edges() {
    the_pyramid_keeps_the_farthest([37, 23], 1, Depth::Ordinary);
}

#[test]
fn a_pyramid_of_a_power_of_two_a_thin_strip_and_one_pixel_is_right() {
    the_pyramid_keeps_the_farthest([64, 32], 1, Depth::Reversed);
    the_pyramid_keeps_the_farthest([45, 1], 1, Depth::Ordinary);
    the_pyramid_keeps_the_farthest([1, 1], 1, Depth::Reversed);
}

#[test]
fn a_pyramid_of_a_depth_with_several_samples_counts_every_sample() {
    the_pyramid_keeps_the_farthest([37, 23], 4, Depth::Reversed);
    the_pyramid_keeps_the_farthest([37, 23], 4, Depth::Ordinary);
}
