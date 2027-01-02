//! A dense scene drawn two ways, with the time each takes and what each draws:
//! `cargo run --release -p mira_clusters --features wgpu --example dense [side] [level] [out]`.
//!
//! A `side` by `side` field of balls of `20 · 4^level` triangles each (10 by 10 of level 8 is
//! 131 million), seen from low over the field at 1920 by 1080. First every triangle of every
//! ball, as a mesh is drawn today; then the clusters the cluster pass keeps, one indirect draw
//! per ball. Each picture is shaded flat by its triangles' own facing, so how fine the
//! triangles are shows, and saved as a PNG in `out`.

#[path = "../tests/ball.rs"]
mod ball;

use std::time::Instant;

use mira_clusters::{
    gpu::{Buffers, ClusterPass, GpuDraw, GpuView, GpuWork},
    ClusterMesh,
};
use wgpu::util::DeviceExt;

const WIDTH: u32 = 1920;
const HEIGHT: u32 = 1080;
const FRAMES: u32 = 5;

const DRAW: &str = r#"
struct Camera { view_proj: mat4x4<f32>, sun: vec4<f32> }
@group(0) @binding(0) var<uniform> camera: Camera;

struct Out { @builtin(position) clip: vec4<f32>, @location(0) world: vec3<f32> }

@vertex
fn vs(@location(0) position: vec3<f32>, @location(1) m0: vec4<f32>, @location(2) m1: vec4<f32>, @location(3) m2: vec4<f32>, @location(4) m3: vec4<f32>) -> Out {
    let world = (mat4x4<f32>(m0, m1, m2, m3) * vec4<f32>(position, 1.0)).xyz;
    return Out(camera.view_proj * vec4<f32>(world, 1.0), world);
}

@fragment
fn fs(in: Out) -> @location(0) vec4<f32> {
    let n = -normalize(cross(dpdx(in.world), dpdy(in.world)));
    let lit = 0.15 + 0.85 * max(dot(n, -camera.sun.xyz), 0.0);
    // Linear colour; the target is sRGB.
    return vec4<f32>(vec3<f32>(0.85, 0.80, 0.72) * lit, 1.0);
}
"#;

fn look_at(eye: [f32; 3], at: [f32; 3], fovy: f32) -> ([[f32; 4]; 4], [[f32; 4]; 5]) {
    let sub = |a: [f32; 3], b: [f32; 3]| [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let cross = |a: [f32; 3], b: [f32; 3]| {
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    };
    let norm = |a: [f32; 3]| {
        let l = dot(a, a).sqrt();
        [a[0] / l, a[1] / l, a[2] / l]
    };
    let f = norm(sub(at, eye));
    let r = norm(cross(f, [0.0, 1.0, 0.0]));
    let u = cross(r, f);
    let view = [
        [r[0], u[0], -f[0], 0.0],
        [r[1], u[1], -f[1], 0.0],
        [r[2], u[2], -f[2], 0.0],
        [-dot(r, eye), -dot(u, eye), dot(f, eye), 1.0],
    ];
    let aspect = WIDTH as f32 / HEIGHT as f32;
    let (near, far) = (0.05, 1000.0);
    let t = 1.0 / (fovy / 2.0).tan();
    let proj = [
        [t / aspect, 0.0, 0.0, 0.0],
        [0.0, t, 0.0, 0.0],
        [0.0, 0.0, far / (near - far), -1.0],
        [0.0, 0.0, near * far / (near - far), 0.0],
    ];
    let mut vp = [[0.0f32; 4]; 4];
    for c in 0..4 {
        for row in 0..4 {
            vp[c][row] = (0..4).map(|k| proj[k][row] * view[c][k]).sum();
        }
    }
    let row = |i: usize| [vp[0][i], vp[1][i], vp[2][i], vp[3][i]];
    let (x, y, z, w) = (row(0), row(1), row(2), row(3));
    let add = |a: [f32; 4], b: [f32; 4], s: f32| {
        [
            a[0] + s * b[0],
            a[1] + s * b[1],
            a[2] + s * b[2],
            a[3] + s * b[3],
        ]
    };
    let unit = |p: [f32; 4]| {
        let l = (p[0] * p[0] + p[1] * p[1] + p[2] * p[2]).sqrt();
        [p[0] / l, p[1] / l, p[2] / l, p[3] / l]
    };
    // Left, right, bottom, top, near (depth 0 to 1).
    (
        vp,
        [
            unit(add(w, x, 1.0)),
            unit(add(w, x, -1.0)),
            unit(add(w, y, 1.0)),
            unit(add(w, y, -1.0)),
            unit(z),
        ],
    )
}

fn main() {
    let mut args = std::env::args().skip(1);
    let side: u32 = args.next().and_then(|a| a.parse().ok()).unwrap_or(10);
    let level: u32 = args.next().and_then(|a| a.parse().ok()).unwrap_or(8);
    let out = std::path::PathBuf::from(args.next().unwrap_or_else(|| ".".into()));
    std::fs::create_dir_all(&out).unwrap();

    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&Default::default()))
        .expect("a card, if only a software one");
    let info = adapter.get_info();
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        required_features: wgpu::Features::INDIRECT_FIRST_INSTANCE,
        required_limits: wgpu::Limits {
            max_buffer_size: adapter.limits().max_buffer_size,
            max_storage_buffer_binding_size: adapter.limits().max_storage_buffer_binding_size,
            ..Default::default()
        },
        ..Default::default()
    }))
    .expect("a device that can begin indirect draws at an instance");

    let started = Instant::now();
    let (positions, indices) = ball::ball(level);
    let mesh = ClusterMesh::build(&positions, &indices);
    let per_ball = indices.len() as u64 / 3;
    println!("card: {} ({:?})", info.name, info.backend);
    println!(
        "{side} x {side} balls of {per_ball} triangles: {} triangles in all",
        per_ball * (side * side) as u64
    );
    println!(
        "clusters built in {:.1} s: {} clusters, {} groups",
        started.elapsed().as_secs_f32(),
        mesh.clusters.len(),
        mesh.groups.len()
    );

    // Balls 3 apart in x and z, on the ground at y = 0; seen from just above the first row.
    let spacing = 3.0;
    let models: Vec<[[f32; 4]; 4]> = (0..side * side)
        .map(|i| {
            let (x, z) = ((i % side) as f32 * spacing, -((i / side) as f32) * spacing);
            [
                [1.0, 0.0, 0.0, 0.0],
                [0.0, 1.0, 0.0, 0.0],
                [0.0, 0.0, 1.0, 0.0],
                [x, 0.0, z, 1.0],
            ]
        })
        .collect();
    let middle = (side - 1) as f32 * spacing / 2.0;
    let eye = [middle - 0.6, 1.6, 2.2];
    let fovy = 60f32.to_radians();
    let (view_proj, planes) = look_at(eye, [middle, 0.0, -middle * 2.0], fovy);
    let sun = [-0.4f32, -0.8, -0.45];
    let camera: Vec<f32> = view_proj
        .iter()
        .flatten()
        .copied()
        .chain([sun[0], sun[1], sun[2], 0.0])
        .collect();

    let usage = wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::STORAGE;
    let vertices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("vertices"),
        contents: bytemuck::cast_slice(&positions),
        usage,
    });
    let index_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("indices"),
        contents: bytemuck::cast_slice(&indices),
        usage: wgpu::BufferUsages::INDEX,
    });
    let instances = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("instances"),
        contents: bytemuck::cast_slice(&models),
        usage: wgpu::BufferUsages::VERTEX,
    });
    let camera = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("camera"),
        contents: bytemuck::cast_slice(&camera),
        usage: wgpu::BufferUsages::UNIFORM,
    });

    let format = wgpu::TextureFormat::Rgba8UnormSrgb;
    let target = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("picture"),
        size: wgpu::Extent3d {
            width: WIDTH,
            height: HEIGHT,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let depth = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("depth"),
        size: wgpu::Extent3d {
            width: WIDTH,
            height: HEIGHT,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Depth32Float,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    let (target_view, depth_view) = (
        target.create_view(&Default::default()),
        depth.create_view(&Default::default()),
    );

    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("draw"),
        source: wgpu::ShaderSource::Wgsl(DRAW.into()),
    });
    let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: None,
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
    let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &layout,
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: camera.as_entire_binding(),
        }],
    });
    let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: None,
        bind_group_layouts: &[Some(&layout)],
        immediate_size: 0,
    });
    let instance_attributes =
        wgpu::vertex_attr_array![1 => Float32x4, 2 => Float32x4, 3 => Float32x4, 4 => Float32x4];
    let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("draw"),
        layout: Some(&pipeline_layout),
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vs"),
            compilation_options: Default::default(),
            buffers: &[
                Some(wgpu::VertexBufferLayout {
                    array_stride: 12,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &wgpu::vertex_attr_array![0 => Float32x3],
                }),
                Some(wgpu::VertexBufferLayout {
                    array_stride: 64,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &instance_attributes,
                }),
            ],
        },
        primitive: wgpu::PrimitiveState {
            cull_mode: Some(wgpu::Face::Back),
            ..Default::default()
        },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: wgpu::TextureFormat::Depth32Float,
            depth_write_enabled: Some(true),
            depth_compare: Some(wgpu::CompareFunction::Less),
            stencil: Default::default(),
            bias: Default::default(),
        }),
        multisample: Default::default(),
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("fs"),
            compilation_options: Default::default(),
            targets: &[Some(format.into())],
        }),
        multiview_mask: None,
        cache: None,
    });

    // The cluster pass: one work item and one draw per ball, all of one mesh.
    let clusters = mesh.gpu_clusters();
    let groups = mesh.gpu_groups();
    let works: Vec<GpuWork> = models
        .iter()
        .enumerate()
        .map(|(i, &model)| GpuWork {
            model,
            scale: 1.0,
            first_cluster: 0,
            clusters: clusters.len() as u32,
            first_group: 0,
            first_source: 0,
            draw: i as u32,
            flags: 0,
            _pad: 0,
        })
        .collect();
    let draws: Vec<GpuDraw> = (0..works.len() as u32)
        .map(|i| GpuDraw {
            first_instance: i,
            ..Default::default()
        })
        .collect();
    let room = 24_000_000;
    let gpu_view = GpuView {
        planes,
        eye,
        pixels_per_unit: 1.0 / (fovy / 2.0).tan() * 0.5 * HEIGHT as f32,
        near: 0.05,
        pixels: 1.0,
        works: works.len() as u32,
        room,
        // No occlusion: nothing is hidden.
        ..bytemuck::Zeroable::zeroed()
    };
    let pass = ClusterPass::new(&device);
    let buffers = Buffers::new(
        &device,
        &gpu_view,
        &clusters,
        &groups,
        &mesh.indices,
        &works,
        &draws,
        4_000_000,
        room,
    );
    let cluster_bind = pass.bind(&device, &buffers);

    let draw = |clustered: bool, name: &str| {
        let mut times = Vec::new();
        for _ in 0..FRAMES {
            let began = Instant::now();
            let mut encoder = device.create_command_encoder(&Default::default());
            if clustered {
                pass.record(
                    &mut encoder,
                    &cluster_bind,
                    &buffers,
                    works.len() as u32,
                    clusters.len() as u32,
                );
            }
            {
                let mut rp = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some(name),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &target_view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color {
                                r: 0.35,
                                g: 0.45,
                                b: 0.6,
                                a: 1.0,
                            }),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                        view: &depth_view,
                        depth_ops: Some(wgpu::Operations {
                            load: wgpu::LoadOp::Clear(1.0),
                            store: wgpu::StoreOp::Discard,
                        }),
                        stencil_ops: None,
                    }),
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
                rp.set_pipeline(&pipeline);
                rp.set_bind_group(0, &bind, &[]);
                rp.set_vertex_buffer(0, vertices.slice(..));
                rp.set_vertex_buffer(1, instances.slice(..));
                if clustered {
                    rp.set_index_buffer(buffers.packed.slice(..), wgpu::IndexFormat::Uint32);
                    rp.multi_draw_indexed_indirect(&buffers.draws, 0, works.len() as u32);
                } else {
                    rp.set_index_buffer(index_buffer.slice(..), wgpu::IndexFormat::Uint32);
                    rp.draw_indexed(0..indices.len() as u32, 0, 0..models.len() as u32);
                }
            }
            queue.submit([encoder.finish()]);
            device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
            times.push(began.elapsed().as_secs_f64() * 1e3);
        }
        times.sort_by(f64::total_cmp);
        let median = times[times.len() / 2];

        // The picture, saved.
        let bytes_per_row = WIDTH * 4;
        let staging = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: (bytes_per_row * HEIGHT) as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(
            target.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &staging,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(bytes_per_row),
                    rows_per_image: None,
                },
            },
            wgpu::Extent3d {
                width: WIDTH,
                height: HEIGHT,
                depth_or_array_layers: 1,
            },
        );
        queue.submit([encoder.finish()]);
        staging.slice(..).map_async(wgpu::MapMode::Read, |_| {});
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let pixels = staging.slice(..).get_mapped_range().unwrap().to_vec();
        image::save_buffer(
            out.join(format!("{name}.png")),
            &pixels,
            WIDTH,
            HEIGHT,
            image::ColorType::Rgba8,
        )
        .unwrap();
        median
    };

    let whole = draw(false, "1-every-triangle");
    println!(
        "every triangle: {} triangles, {whole:.1} ms a frame (median of {FRAMES})",
        per_ball * models.len() as u64
    );

    let clustered = draw(true, "2-clusters");
    let read = |buffer: &wgpu::Buffer| -> Vec<u32> {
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
        let v = bytemuck::cast_slice(&staging.slice(..).get_mapped_range().unwrap()).to_vec();
        v
    };
    let kept = read(&buffers.kept)[0];
    let drawn: Vec<GpuDraw> = bytemuck::cast_slice(&read(&buffers.draws)).to_vec();
    let triangles: u64 = drawn.iter().map(|d| d.index_count as u64 / 3).sum();
    let balls = drawn.iter().filter(|d| d.index_count > 0).count();
    println!("clusters: {kept} clusters kept, {triangles} triangles drawn, {balls} of {} balls in view, {clustered:.1} ms a frame (median of {FRAMES})", models.len());
}
