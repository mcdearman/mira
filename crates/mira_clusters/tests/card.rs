//! The card's pass, run on whatever card there is (a software one will do), checked against
//! the processor's choice.

mod ball;

use std::collections::BTreeMap;

use mira_clusters::{
    gpu::{Buffers, ClusterPass, GpuDraw, GpuView, GpuWork},
    ClusterMesh, View,
};

fn card() -> Option<(wgpu::Device, wgpu::Queue)> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&Default::default())).ok()?;
    pollster::block_on(adapter.request_device(&Default::default())).ok()
}

fn identity(at: [f32; 3]) -> [[f32; 4]; 4] {
    [
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [at[0], at[1], at[2], 1.0],
    ]
}

/// Planes (inward) of a view along -z from `eye` with half-angle `half` (radians), both ways.
fn planes(eye: [f32; 3], half: f32) -> [[f32; 4]; 5] {
    let (s, c) = half.sin_cos();
    let plane = |n: [f32; 3]| {
        [
            n[0],
            n[1],
            n[2],
            -(n[0] * eye[0] + n[1] * eye[1] + n[2] * eye[2]),
        ]
    };
    [
        plane([c, 0.0, -s]),
        plane([-c, 0.0, -s]),
        plane([0.0, c, -s]),
        plane([0.0, -c, -s]),
        plane([0.0, 0.0, -1.0]),
    ]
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

#[test]
fn the_card_keeps_the_clusters_the_processor_would_and_packs_their_triangles() {
    let Some((device, queue)) = card() else {
        eprintln!("no card here, not even a software one: skipped");
        return;
    };
    let (positions, indices) = ball::ball(6);
    let mesh = ClusterMesh::build(&positions, &indices);

    // Seen from close by, wide, so the whole near half is in view and levels mix; and a
    // second ball off to the side, outside the view, which must keep nothing.
    let eye = [0.0, 0.0, 1.6];
    let half = 65f32.to_radians();
    let lod = View {
        eye,
        projection: 1.0 / half.tan(),
        height: 1080.0,
        near: 0.01,
        pixels: 1.0,
    };
    let expected = mesh.select(&lod);

    let clusters = mesh.gpu_clusters();
    let groups = mesh.gpu_groups();
    let base = GpuWork {
        model: identity([0.0; 3]),
        scale: 1.0,
        first_cluster: 0,
        clusters: clusters.len() as u32,
        first_group: 0,
        first_source: 0,
        draw: 0,
        flags: 0,
        _pad: 0,
    };
    let works = [
        base,
        GpuWork {
            model: identity([50.0, 0.0, 0.0]),
            draw: 1,
            ..base
        },
    ];
    let room = indices.len() as u32 * 2;
    let view = GpuView {
        planes: planes(eye, half),
        eye,
        pixels_per_unit: lod.projection * 0.5 * lod.height,
        near: lod.near,
        pixels: lod.pixels,
        works: works.len() as u32,
        room,
        // No occlusion: nothing is hidden.
        ..bytemuck::Zeroable::zeroed()
    };
    let draws = [
        GpuDraw {
            base_vertex: 0,
            first_instance: 7,
            ..Default::default()
        },
        GpuDraw {
            base_vertex: 0,
            first_instance: 8,
            ..Default::default()
        },
    ];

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
    let bind = pass.bind(&device, &buffers);
    let mut encoder = device.create_command_encoder(&Default::default());
    pass.record(
        &mut encoder,
        &bind,
        &buffers,
        works.len() as u32,
        clusters.len() as u32,
    );
    queue.submit([encoder.finish()]);

    let raw: Vec<u32> = read(&device, &queue, &buffers.kept);
    let mut kept: Vec<[u32; 2]> = bytemuck::cast_slice(&raw[8..]).to_vec();
    kept.truncate(raw[0] as usize);
    assert!(
        kept.iter().all(|k| k[0] == 0),
        "the ball out of view kept clusters"
    );
    let mut chosen: Vec<u32> = kept.iter().map(|k| k[1]).collect();
    chosen.sort();

    // The processor knows no frustum: what it chose and the card left out must be outside it.
    let behind: Vec<u32> = expected
        .iter()
        .copied()
        .filter(|c| chosen.binary_search(c).is_err())
        .collect();
    assert!(
        chosen.iter().all(|c| expected.contains(c)),
        "the card kept clusters the processor would not"
    );
    for &c in &behind {
        let cl = mesh.clusters[c as usize];
        let p = planes(eye, half);
        assert!(
            p.iter().any(|p| p[0] * cl.center[0]
                + p[1] * cl.center[1]
                + p[2] * cl.center[2]
                + p[3]
                < -cl.radius),
            "cluster {c} is in view and was dropped"
        );
    }
    assert!(
        chosen.len() * 2 > expected.len(),
        "kept {} of {}",
        chosen.len(),
        expected.len()
    );

    let got: Vec<GpuDraw> = read(&device, &queue, &buffers.draws);
    let triangles: u32 = chosen
        .iter()
        .map(|&c| mesh.clusters[c as usize].triangles)
        .sum();
    assert_eq!(
        got[0],
        GpuDraw {
            index_count: triangles * 3,
            instance_count: 1,
            first_index: 0,
            base_vertex: 0,
            first_instance: 7
        }
    );
    assert_eq!(got[1].index_count, 0);
    assert_eq!(got[1].instance_count, 0);

    // The packed run holds exactly the kept clusters' triangles, in some order.
    let packed: Vec<u32> = read(&device, &queue, &buffers.packed);
    let tri = |t: &[u32]| {
        let r = t.iter().position(|v| v == t.iter().min().unwrap()).unwrap();
        [t[r], t[(r + 1) % 3], t[(r + 2) % 3]]
    };
    let mut want = BTreeMap::new();
    for &c in &chosen {
        let cl = mesh.clusters[c as usize];
        for t in mesh.indices[cl.first_index as usize..(cl.first_index + cl.triangles * 3) as usize]
            .chunks(3)
        {
            *want.entry(tri(t)).or_insert(0) += 1;
        }
    }
    let mut have = BTreeMap::new();
    for t in packed[..triangles as usize * 3].chunks(3) {
        *have.entry(tri(t)).or_insert(0) += 1;
    }
    assert_eq!(have, want);
}

#[test]
fn a_shadows_view_keeps_nothing_of_a_thing_that_casts_none() {
    let Some((device, queue)) = card() else {
        eprintln!("no card here, not even a software one: skipped");
        return;
    };
    let (positions, indices) = ball::ball(4);
    let mesh = ClusterMesh::build(&positions, &indices);
    let clusters = mesh.gpu_clusters();
    let groups = mesh.gpu_groups();
    let eye = [0.0, 0.0, 6.0];
    let half = 40f32.to_radians();
    let base = GpuWork {
        model: identity([-1.5, 0.0, 0.0]),
        scale: 1.0,
        first_cluster: 0,
        clusters: clusters.len() as u32,
        first_group: 0,
        first_source: 0,
        draw: 0,
        flags: mira_clusters::gpu::CASTS_SHADOW,
        _pad: 0,
    };
    // The same ball twice, side by side: the first casts a shadow, the second does not.
    let works = [
        base,
        GpuWork {
            model: identity([1.5, 0.0, 0.0]),
            draw: 1,
            flags: 0,
            ..base
        },
    ];
    let room = indices.len() as u32 * 4;
    let kept_by = |shadow: u32| {
        let view = GpuView {
            planes: planes(eye, half),
            eye,
            pixels_per_unit: 1.0 / half.tan() * 0.5 * 1080.0,
            near: 0.01,
            pixels: 1.0,
            works: 2,
            room,
            shadow,
            ..bytemuck::Zeroable::zeroed()
        };
        let draws = [
            GpuDraw::default(),
            GpuDraw {
                first_instance: 1,
                ..Default::default()
            },
        ];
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
        let bind = pass.bind(&device, &buffers);
        let mut encoder = device.create_command_encoder(&Default::default());
        pass.record(&mut encoder, &bind, &buffers, 2, clusters.len() as u32);
        queue.submit([encoder.finish()]);
        let got: Vec<GpuDraw> = read(&device, &queue, &buffers.draws);
        (got[0].index_count, got[1].index_count)
    };
    let (first, second) = kept_by(0);
    assert!(
        first > 0 && second > 0,
        "the picture's view keeps both: {first}, {second}"
    );
    let (first, second) = kept_by(1);
    assert!(
        first > 0,
        "the ball that casts a shadow keeps its clusters in a shadow's view"
    );
    assert_eq!(
        second, 0,
        "the ball that casts none keeps nothing in a shadow's view"
    );
}
