//! The depth pyramid and the occlusion test, run on whatever card there is (a software one
//! will do): the pyramid against one worked out here from the same depth, and spheres in
//! front of, behind and beside something near.

mod ball;

use mira_clusters::{
    gpu::{
        Buffers, ClusterPass, Depth, DepthPyramid, GpuDraw, GpuOcclusion, GpuView, GpuWork,
        OCCLUSION,
    },
    ClusterMesh,
};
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

type Matrix = [[f32; 4]; 4];

/// Looking down -z from the origin, 90 degrees high, with reversed depth to infinity: the main
/// camera's kind (glam's `perspective_infinite_reverse_rh`).
fn reversed(size: [u32; 2], near: f32) -> Matrix {
    let f = 1.0;
    let a = size[0] as f32 / size[1] as f32;
    [
        [f / a, 0.0, 0.0, 0.0],
        [0.0, f, 0.0, 0.0],
        [0.0, 0.0, 0.0, -1.0],
        [0.0, 0.0, near, 0.0],
    ]
}

/// The same with ordinary depth, 0 at `near` and 1 at `far` (glam's `perspective_rh`).
fn ordinary(size: [u32; 2], near: f32, far: f32) -> Matrix {
    let a = size[0] as f32 / size[1] as f32;
    let r = far / (near - far);
    [
        [1.0 / a, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, r, -1.0],
        [0.0, 0.0, r * near, 0.0],
    ]
}

/// A box 40 wide looked into along -z, ordinary depth: a shadow cascade's kind
/// (glam's `orthographic_rh`).
fn box_view(size: [u32; 2], near: f32, far: f32) -> Matrix {
    let (w, h) = (20.0, 20.0 * size[1] as f32 / size[0] as f32);
    [
        [1.0 / w, 0.0, 0.0, 0.0],
        [0.0, 1.0 / h, 0.0, 0.0],
        [0.0, 0.0, 1.0 / (near - far), 0.0],
        [0.0, 0.0, near / (near - far), 1.0],
    ]
}

const QUAD: &str = "
@group(0) @binding(0) var<uniform> view_proj: mat4x4<f32>;

// A wall at z = -2 over everything left of x = 0.
@vertex
fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let corners = array<vec2<f32>, 6>(
        vec2(-100.0, -100.0), vec2(0.0, -100.0), vec2(0.0, 100.0),
        vec2(-100.0, -100.0), vec2(0.0, 100.0), vec2(-100.0, 100.0),
    );
    return view_proj * vec4<f32>(corners[i], -2.0, 1.0);
}
";

/// A depth with a near wall over the left half of the picture and nothing on the right.
fn walled(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    size: [u32; 2],
    depth: Depth,
    view_proj: &Matrix,
) -> wgpu::Texture {
    let texture = depth_texture(device, size, 1);
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("wall"),
        source: wgpu::ShaderSource::Wgsl(QUAD.into()),
    });
    let (compare, clear) = match depth {
        Depth::Reversed => (wgpu::CompareFunction::Greater, 0.0),
        Depth::Ordinary => (wgpu::CompareFunction::Less, 1.0),
    };
    let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("wall"),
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
            depth_compare: Some(compare),
            stencil: Default::default(),
            bias: Default::default(),
        }),
        multisample: Default::default(),
        fragment: None,
        multiview_mask: None,
        cache: None,
    });
    let uniform = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: None,
        contents: bytemuck::cast_slice(view_proj),
        usage: wgpu::BufferUsages::UNIFORM,
    });
    let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: uniform.as_entire_binding(),
        }],
    });
    let view = texture.create_view(&Default::default());
    let mut encoder = device.create_command_encoder(&Default::default());
    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("wall"),
            color_attachments: &[],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &view,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(clear),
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
        pass.draw(0..6, 0..1);
    }
    queue.submit([encoder.finish()]);
    texture
}

const ASK: &str = "
@group(0) @binding(0) var pyramid: texture_2d<f32>;
@group(0) @binding(1) var<uniform> occlusion: Occlusion;
@group(0) @binding(2) var<storage, read> spheres: array<vec4<f32>>;
@group(0) @binding(3) var<storage, read_write> hidden: array<u32>;

@compute @workgroup_size(1)
fn ask(@builtin(global_invocation_id) id: vec3<u32>) {
    let s = spheres[id.x];
    hidden[id.x] = u32(occluded(pyramid, occlusion, s.xyz, s.w));
}
";

/// Asks the card whether each sphere (center, radius) is hidden behind `pyramid`.
fn ask(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    pyramid: &DepthPyramid,
    occlusion: &GpuOcclusion,
    spheres: &[[f32; 4]],
) -> Vec<bool> {
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("ask"),
        source: wgpu::ShaderSource::Wgsl(format!("{OCCLUSION}{ASK}").into()),
    });
    let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some("ask"),
        layout: None,
        module: &shader,
        entry_point: Some("ask"),
        compilation_options: Default::default(),
        cache: None,
    });
    let init = |contents: &[u8], usage| {
        device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: None,
            contents,
            usage,
        })
    };
    use wgpu::BufferUsages as U;
    let uniform = init(bytemuck::bytes_of(occlusion), U::UNIFORM);
    let spheres_buffer = init(bytemuck::cast_slice(spheres), U::STORAGE);
    let hidden = init(&vec![0xffu8; spheres.len() * 4], U::STORAGE | U::COPY_SRC);
    let staging = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: hidden.size(),
        usage: U::COPY_DST | U::MAP_READ,
        mapped_at_creation: false,
    });
    let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(pyramid.view()),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: uniform.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: spheres_buffer.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: hidden.as_entire_binding(),
            },
        ],
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    {
        let mut pass = encoder.begin_compute_pass(&Default::default());
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &bind, &[]);
        pass.dispatch_workgroups(spheres.len() as u32, 1, 1);
    }
    encoder.copy_buffer_to_buffer(&hidden, 0, &staging, 0, hidden.size());
    queue.submit([encoder.finish()]);
    staging.slice(..).map_async(wgpu::MapMode::Read, |_| {});
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    let got: Vec<u32> =
        bytemuck::cast_slice(&staging.slice(..).get_mapped_range().unwrap()).to_vec();
    got.into_iter()
        .map(|h| {
            assert!(h <= 1, "the test wrote nothing");
            h == 1
        })
        .collect()
}

/// Spheres around a wall at z = -2 over the left half, and whether each is hidden by it.
const SPHERES: [(&str, [f32; 4], bool); 9] = [
    ("behind the wall", [-6.0, 0.0, -10.0, 1.0], true),
    ("far behind the wall", [-10.0, 0.0, -60.0, 3.0], true),
    (
        "behind the wall and partly off the picture",
        [-16.0, 0.0, -10.0, 2.0],
        true,
    ),
    ("beside the wall", [6.0, 0.0, -10.0, 1.0], false),
    ("across the wall's edge", [0.0, 0.0, -10.0, 1.0], false),
    ("in front of the wall", [-1.5, 0.0, -1.2, 0.2], false),
    ("across the near plane", [-0.3, 0.0, -0.12, 0.05], false),
    ("around the eye", [-1.0, 0.0, 0.0, 1.5], false),
    // Which, divided by a w below zero, would land on the wall.
    (
        "behind the eye, across from the wall",
        [6.0, 0.0, 10.0, 1.0],
        false,
    ),
];

fn spheres_behind_a_wall(size: [u32; 2], depth: Depth, view_proj: Matrix, what: &str) {
    let Some((device, queue)) = card() else {
        eprintln!("no card here, not even a software one: skipped");
        return;
    };
    let texture = walled(&device, &queue, size, depth, &view_proj);
    let mut pyramid = DepthPyramid::new(&device, size, 1, depth);
    let mut encoder = device.create_command_encoder(&Default::default());
    pyramid.record(&mut encoder, &texture.create_view(&Default::default()));
    queue.submit([encoder.finish()]);
    let spheres: Vec<[f32; 4]> = SPHERES.iter().map(|s| s.1).collect();
    let got = ask(
        &device,
        &queue,
        &pyramid,
        &pyramid.occlusion(view_proj),
        &spheres,
    );
    for ((name, _, want), got) in SPHERES.iter().zip(got) {
        assert_eq!(
            got, *want,
            "a sphere {name}, {what} at {size:?}: hidden {got}, should be {want}"
        );
    }
}

#[test]
fn a_sphere_behind_something_near_is_hidden_with_reversed_depth_and_others_are_not() {
    for size in [[160, 97], [37, 23]] {
        spheres_behind_a_wall(size, Depth::Reversed, reversed(size, 0.1), "reversed depth");
    }
}

#[test]
fn a_sphere_behind_something_near_is_hidden_with_ordinary_depth_and_others_are_not() {
    for size in [[160, 97], [37, 23]] {
        spheres_behind_a_wall(
            size,
            Depth::Ordinary,
            ordinary(size, 0.1, 1000.0),
            "ordinary depth",
        );
        spheres_behind_a_wall(
            size,
            Depth::Ordinary,
            box_view(size, 0.1, 100.0),
            "a shadow's box",
        );
    }
}

fn read<T: bytemuck::Pod>(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    buffer: &wgpu::Buffer,
) -> Vec<T> {
    let staging = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: buffer.size(),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    encoder.copy_buffer_to_buffer(buffer, 0, &staging, 0, buffer.size());
    queue.submit([encoder.finish()]);
    staging.slice(..).map_async(wgpu::MapMode::Read, |_| {});
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    let out = bytemuck::cast_slice(&staging.slice(..).get_mapped_range().unwrap()).to_vec();
    out
}

/// The frustum's planes, pointing inward and of unit length, from a matrix with reversed
/// depth to infinity: near, left, right, bottom, top (as `frustum_planes` in Mira's
/// instances.rs).
fn planes(m: &Matrix) -> [[f32; 4]; 5] {
    let row = |i: usize| [m[0][i], m[1][i], m[2][i], m[3][i]];
    let (x, y, z, w) = (row(0), row(1), row(2), row(3));
    let sum = |a: [f32; 4], b: [f32; 4], s: f32| {
        let p = [
            a[0] + s * b[0],
            a[1] + s * b[1],
            a[2] + s * b[2],
            a[3] + s * b[3],
        ];
        let l = (p[0] * p[0] + p[1] * p[1] + p[2] * p[2]).sqrt();
        p.map(|v| v / l)
    };
    [
        sum(w, z, -1.0),
        sum(w, x, 1.0),
        sum(w, x, -1.0),
        sum(w, y, 1.0),
        sum(w, y, -1.0),
    ]
}

/// Kept clusters counted by instance, with the pass told to leave out what the pyramid hides
/// or not.
fn kept_with_occlusion(occlude: bool) -> Option<Vec<usize>> {
    let (device, queue) = card()?;
    let size = [160, 97];
    let view_proj = reversed(size, 0.1);
    let texture = walled(&device, &queue, size, Depth::Reversed, &view_proj);
    let mut pyramid = DepthPyramid::new(&device, size, 1, Depth::Reversed);

    let (positions, indices) = ball::ball(4);
    let mesh = ClusterMesh::build(&positions, &indices);
    let clusters = mesh.gpu_clusters();
    let groups = mesh.gpu_groups();
    let at = |x: f32, draw: u32| GpuWork {
        model: [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [x, 0.0, -10.0, 1.0],
        ],
        scale: 1.0,
        first_cluster: 0,
        clusters: clusters.len() as u32,
        first_group: 0,
        first_source: 0,
        draw,
        flags: 0,
        _pad: 0,
    };
    // One ball behind the wall, one beside it.
    let works = [at(-6.0, 0), at(6.0, 1)];
    let room = indices.len() as u32 * 2;
    let view = GpuView {
        planes: planes(&view_proj),
        eye: [0.0; 3],
        pixels_per_unit: 0.5 * size[1] as f32,
        near: 0.1,
        // Far finer than the picture needs, so that many clusters are kept and tested.
        pixels: 0.02,
        works: works.len() as u32,
        room,
        occlusion: pyramid.occlusion(view_proj),
        occlude: occlude as u32,
        ..bytemuck::Zeroable::zeroed()
    };
    let draws = [GpuDraw::default(); 2];
    let pass = ClusterPass::new(&device);
    let buffers = Buffers::new(
        &device,
        &view,
        &clusters,
        &groups,
        &mesh.indices,
        &works,
        &draws,
        clusters.len() as u32 * 2,
        room,
    );
    let bind = pass.bind_with_pyramid(&device, &buffers, pyramid.view());
    let mut encoder = device.create_command_encoder(&Default::default());
    pyramid.record(&mut encoder, &texture.create_view(&Default::default()));
    pass.record(
        &mut encoder,
        &bind,
        &buffers,
        works.len() as u32,
        clusters.len() as u32,
    );
    queue.submit([encoder.finish()]);
    let raw: Vec<u32> = read(&device, &queue, &buffers.kept);
    let mut by_work = vec![0; works.len()];
    for k in raw[8..].chunks(2).take(raw[0] as usize) {
        by_work[k[0] as usize] += 1;
    }
    Some(by_work)
}

#[test]
fn the_cluster_pass_leaves_out_what_the_pyramid_hides_only_when_told_to() {
    let (Some(without), Some(with)) = (kept_with_occlusion(false), kept_with_occlusion(true))
    else {
        eprintln!("no card here, not even a software one: skipped");
        return;
    };
    assert!(
        without[0] > 0 && without[1] > 0,
        "kept {without:?} with no occlusion"
    );
    assert_eq!(with[0], 0, "a ball behind the wall kept clusters");
    assert_eq!(with[1], without[1], "a ball beside the wall lost clusters");
}

/// A reversed depth cleared to 0: nothing drawn, everything infinitely far.
fn cleared(device: &wgpu::Device, queue: &wgpu::Queue, size: [u32; 2]) -> wgpu::Texture {
    let texture = depth_texture(device, size, 1);
    let view = texture.create_view(&Default::default());
    let mut encoder = device.create_command_encoder(&Default::default());
    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: None,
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
    queue.submit([encoder.finish()]);
    texture
}

#[test]
fn what_last_frame_hid_is_tested_again_against_this_frames_depth_and_drawn_if_seen() {
    let Some((device, queue)) = card() else {
        eprintln!("no card here, not even a software one: skipped");
        return;
    };
    let size = [160, 97];
    let view_proj = reversed(size, 0.1);
    // Last frame a wall stood in front of the first ball; this frame nothing does.
    let last = walled(&device, &queue, size, Depth::Reversed, &view_proj);
    let now = cleared(&device, &queue, size);
    let mut last_pyramid = DepthPyramid::new(&device, size, 1, Depth::Reversed);
    let mut pyramid = DepthPyramid::new(&device, size, 1, Depth::Reversed);

    let (positions, indices) = ball::ball(4);
    let mesh = ClusterMesh::build(&positions, &indices);
    let clusters = mesh.gpu_clusters();
    let groups = mesh.gpu_groups();
    let at = |x: f32, draw: u32| GpuWork {
        model: [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [x, 0.0, -10.0, 1.0],
        ],
        scale: 1.0,
        first_cluster: 0,
        clusters: clusters.len() as u32,
        first_group: 0,
        first_source: 0,
        draw,
        flags: 0,
        _pad: 0,
    };
    let works = [at(-6.0, 0), at(6.0, 1)];
    let room = indices.len() as u32 * 2;
    let view = |occlusion, phase| GpuView {
        planes: planes(&view_proj),
        eye: [0.0; 3],
        pixels_per_unit: 0.5 * size[1] as f32,
        near: 0.1,
        pixels: 0.02,
        works: works.len() as u32,
        room,
        occlusion,
        occlude: 1,
        phase,
        ..bytemuck::Zeroable::zeroed()
    };
    let early = view(last_pyramid.occlusion(view_proj), mira_clusters::gpu::EARLY);
    let late = view(pyramid.occlusion(view_proj), mira_clusters::gpu::LATE);
    let draws = [GpuDraw::default(); 2];
    let pass = ClusterPass::new(&device);
    let buffers = Buffers::new(
        &device,
        &early,
        &clusters,
        &groups,
        &mesh.indices,
        &works,
        &draws,
        clusters.len() as u32 * 2,
        room,
    );
    let late_buffers = buffers.with_view(&device, &late);
    let early_bind = pass.bind_with_pyramid(&device, &buffers, last_pyramid.view());
    let late_bind = pass.bind_with_pyramid(&device, &late_buffers, pyramid.view());

    let mut encoder = device.create_command_encoder(&Default::default());
    last_pyramid.record(&mut encoder, &last.create_view(&Default::default()));
    pass.record(
        &mut encoder,
        &early_bind,
        &buffers,
        works.len() as u32,
        clusters.len() as u32,
    );
    queue.submit([encoder.finish()]);
    let early_draws: Vec<GpuDraw> = read(&device, &queue, &buffers.draws);
    assert_eq!(
        early_draws[0].index_count, 0,
        "the ball behind last frame's wall was drawn early"
    );
    assert!(
        early_draws[1].index_count > 0,
        "the ball beside the wall was not drawn early"
    );

    let mut encoder = device.create_command_encoder(&Default::default());
    pyramid.record(&mut encoder, &now.create_view(&Default::default()));
    pass.record_late(
        &mut encoder,
        &late_bind,
        &late_buffers,
        clusters.len() as u32 * 2,
    );
    queue.submit([encoder.finish()]);
    let late_draws: Vec<GpuDraw> = read(&device, &queue, &late_buffers.draws);
    assert!(
        late_draws[0].index_count > 0,
        "the ball the wall no longer hides was not drawn late"
    );
    assert_eq!(
        late_draws[1].index_count, 0,
        "the ball drawn early was drawn again late"
    );
}
