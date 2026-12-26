//! The shader's land against Rust's, on whatever card there is.

use std::future::Future;

use mira::{glam::Vec2, ground::GroundKind};

use crate::land::{self, chance, Ground};

/// Waits for what wgpu has ready at once.
fn now<F: Future>(future: F) -> F::Output {
    let mut future = std::pin::pin!(future);
    let mut context = std::task::Context::from_waker(std::task::Waker::noop());
    loop {
        if let std::task::Poll::Ready(done) = future.as_mut().poll(&mut context) {
            return done;
        }
        std::thread::yield_now();
    }
}

/// What `land.wgsl` says of each place: the kind of ground, how far off a road and how its
/// rows run, how far inside a field. None where there is no card, not even one of software.
fn asked_of_the_card(places: &[Vec2]) -> Option<Vec<[f32; 4]>> {
    use wgpu::util::DeviceExt;
    let instance = wgpu::Instance::default();
    let adapter = now(instance.request_adapter(&Default::default())).ok()?;
    let (device, queue) = now(adapter.request_device(&Default::default())).ok()?;
    let source = format!(
        "{}
        @group(0) @binding(0) var<storage, read> places: array<vec2<f32>>;
        @group(0) @binding(1) var<storage, read_write> answers: array<vec4<f32>>;
        @compute @workgroup_size(64)
        fn ask(@builtin(global_invocation_id) id: vec3<u32>) {{
            if id.x < arrayLength(&places) {{
                let s = spot(places[id.x]);
                answers[id.x] = vec4<f32>(f32(s.ground), select(1e9, s.off, s.road), s.rows, s.inside);
            }}
        }}",
        include_str!("land.wgsl")
    );
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: None, source: wgpu::ShaderSource::Wgsl(source.into()) });
    let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor { label: None, layout: None, module: &shader, entry_point: Some("ask"), compilation_options: Default::default(), cache: None });
    let given = device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: None, contents: bytemuck::cast_slice(places), usage: wgpu::BufferUsages::STORAGE });
    let size = (places.len() * 16) as u64;
    let buffer = |usage| device.create_buffer(&wgpu::BufferDescriptor { label: None, size, usage, mapped_at_creation: false });
    let answers = buffer(wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC);
    let back = buffer(wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST);
    let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[wgpu::BindGroupEntry { binding: 0, resource: given.as_entire_binding() }, wgpu::BindGroupEntry { binding: 1, resource: answers.as_entire_binding() }],
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    {
        let mut pass = encoder.begin_compute_pass(&Default::default());
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &group, &[]);
        pass.dispatch_workgroups((places.len() as u32).div_ceil(64), 1, 1);
    }
    encoder.copy_buffer_to_buffer(&answers, 0, &back, 0, size);
    queue.submit([encoder.finish()]);
    back.slice(..).map_async(wgpu::MapMode::Read, |done| done.expect("the answers can be read"));
    device.poll(wgpu::PollType::wait_indefinitely()).expect("the card answers");
    let read = back.slice(..).get_mapped_range().expect("mapped").to_vec();
    Some(bytemuck::pod_collect_to_vec(&read))
}

#[test]
fn the_shader_has_the_same_land() {
    let places: Vec<Vec2> = (0..12_000)
        .map(|n| {
            let far = if n % 3 == 0 { 40_000.0 } else { 4_000.0 };
            Vec2::new(chance(n, 1, 901) - 0.5, chance(n, 2, 901) - 0.5) * far
        })
        // And along the roads, where most of what can be wrong is.
        .chain((0..6_000).map(|n| {
            let line = if n % 2 == 0 { land::north(n % 13 - 6) } else { land::east(n % 11 - 5) };
            let along = (chance(n, 3, 901) - 0.5) * 6_000.0;
            let way = line.toward(along);
            line.at(along) + way.perp() * (chance(n, 4, 901) - 0.5) * 40.0
        }))
        .collect();
    let Some(answers) = asked_of_the_card(&places) else {
        eprintln!("no card to ask: skipped");
        return;
    };
    let mut kinds = std::collections::HashSet::new();
    let mut wrong = 0;
    for (at, answer) in places.iter().zip(&answers) {
        let spot = land::spot(at.x, at.y);
        kinds.insert(spot.ground);
        // At an edge the card may round the other way: the same place a hair to one side.
        let near = |by: f32| [Vec2::X, Vec2::Y, -Vec2::X, -Vec2::Y].iter().any(|way| land::spot(at.x + way.x * by, at.y + way.y * by).ground as u32 as f32 == answer[0]);
        let same = spot.ground as u32 as f32 == answer[0];
        assert!(same || near(0.03), "{at}: {:?} here, {} on the card", spot.ground, answer[0]);
        wrong += !same as u32;
        if !same {
            continue;
        }
        let off = spot.road.map_or(1e9, |near| near.off);
        assert!((off.abs() - answer[1].abs()).abs() < 0.03 || off > 1e8, "{at}: {off} off a road here, {} on the card", answer[1]);
        if matches!(spot.ground, Ground::Soil | Ground::Stubble | Ground::Wheat | Ground::Corn) {
            assert!((spot.rows - answer[2]).abs() < 1e-4, "{at}: rows {} here, {} on the card", spot.rows, answer[2]);
            assert!(answer[3] >= 0.0, "{at} is {} inside its field", answer[3]);
        }
    }
    assert!(wrong < 10, "{wrong} places at an edge fell the other way");
    assert_eq!(kinds.len(), 8, "one kind was never asked about");
}

#[test]
fn the_engine_can_ask_what_the_county_is() {
    let mut app = mira::prelude::App::new();
    super::county(&mut app);
    let farm = (0..40).find_map(|n| land::farm(n, 0)).unwrap().at;
    let road = land::north(0).at(0.5 * land::SECTION);
    for (at, kind) in [(farm, GroundKind::Soil), (road, GroundKind::Floor)] {
        let here = mira::ground::at(&app.world, at).unwrap();
        assert_eq!((here.height, here.normal), land::ground(at.x, at.y));
        assert_eq!((here.kind, here.water, here.grass), (kind, None, 0.0));
    }
    let verge = road + Vec2::X * land::DITCH.1;
    assert_eq!(mira::ground::at(&app.world, verge).map(|here| (here.kind, here.grass)), Some((GroundKind::Grass, 1.0)));
}

/// Not a test: says where to look for each kind of ground, with room about it.
#[test]
#[ignore]
fn where_things_are() {
    for ground in [Ground::Wheat, Ground::Corn, Ground::Stubble, Ground::Gravel, Ground::Mud, Ground::Grass] {
        let found: Vec<(f32, f32)> = (0..200_000)
            .map(|n| ((chance(n, 1, 77) - 0.5) * 4000.0, (chance(n, 2, 77) - 0.5) * 4000.0))
            .filter(|(x, z)| (-3..=3).all(|n| land::spot(x + n as f32 * 3.0, *z).ground == ground || ground == Ground::Gravel && n != 0) && land::spot(*x, *z).ground == ground)
            .take(5)
            .collect();
        println!("{ground:?}: {found:.0?}");
    }
}

/// Not a test: what the wheels of fourteen vehicles in a wheat field cost, a frame.
#[test]
#[ignore]
fn what_a_chase_costs() {
    use mira::{glam::Vec3, prelude::*};
    let mut world = World::new();
    world.insert_resource(Assets::<Mesh>::default());
    world.insert_resource(Assets::<Image>::default());
    world.insert_resource(super::tracks::Tracks::default());
    super::tracks::setup(&mut world);
    let (mut crops, mut dust, mut particles) = (super::crops::Crops::default(), super::dust::Dust::default(), Particles::default());
    let mut took = [std::time::Duration::ZERO; 4];
    const FRAMES: u32 = 900;
    for frame in 0..FRAMES {
        for vehicle in 0..14u64 {
            let at = Vec3::new(-1441.0 + frame as f32 * 0.45, 0.0, 900.0 + vehicle as f32 * 7.0);
            for wheel in 0..6u64 {
                let at = at + Vec3::new((wheel / 2) as f32 * 2.0, 0.0, (wheel % 2) as f32 * 1.6);
                let started = std::time::Instant::now();
                world.resource_mut::<super::tracks::Tracks>().press(vehicle * 6 + wheel, at, Vec3::Z, 0.25, 0.1, Ground::Wheat);
                took[0] += started.elapsed();
                let started = std::time::Instant::now();
                dust.wheel(&mut particles, at, Vec3::X * 27.0, Ground::Wheat, 0.1, 1.0 / 60.0);
                took[1] += started.elapsed();
            }
            let started = std::time::Instant::now();
            crops.trample(Vec2::new(at.x, at.z), 1.1);
            took[2] += started.elapsed();
        }
        let started = std::time::Instant::now();
        super::tracks::draw(&mut world);
        took[3] += started.elapsed();
    }
    let started = std::time::Instant::now();
    super::noise::mottle();
    super::noise::clods();
    println!("the ground's pictures: {:.0} ms", started.elapsed().as_secs_f32() * 1000.0);
    let started = std::time::Instant::now();
    super::crops::setup(&mut {
        let mut world = World::new();
        world.insert_resource(Assets::<Mesh>::default());
        world.insert_resource(Assets::<Image>::default());
        world.insert_resource(super::crops::Crops::default());
        world
    });
    println!("the crops' pictures and meshes: {:.0} ms", started.elapsed().as_secs_f32() * 1000.0);
    for (what, took) in ["tracks", "dust", "crops", "ribbons to meshes"].into_iter().zip(took) {
        println!("{what}: {:.3} ms a frame", took.as_secs_f32() * 1000.0 / FRAMES as f32);
    }
}
