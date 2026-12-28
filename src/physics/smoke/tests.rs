use std::collections::HashMap;

use glam::{UVec3, Vec3};

use super::*;
use crate::physics::{breakable::tests::app, wind::Wind, Iso, Shape};

/// Where the smoke in a box is on average.
fn middle_of_smoke(volume: &Volume) -> Vec3 {
    let mut sum = Vec3::ZERO;
    let mut weight = 0.0;
    for z in 0..volume.size.z {
        for y in 0..volume.size.y {
            for x in 0..volume.size.x {
                let at = UVec3::new(x, y, z);
                let s = volume.smoke[volume.index(at)];
                sum += volume.centre_of(at) * s;
                weight += s;
            }
        }
    }
    if weight > 0.0 { sum / weight } else { Vec3::NAN }
}

/// A box of air 1.6 m across and 3.2 m tall standing on the ground, and a smouldering source
/// 0.3 m up in the middle of it.
fn column() -> (Volume, Source) {
    let volume = Volume::new(UVec3::new(16, 32, 16), 0.1, Vec3::new(-0.8, 0.0, -0.8));
    let source = Source { at: Vec3::new(0.0, 0.3, 0.0), radius: Vec3::splat(0.2), smoke: 3.0, heat: 200.0, fuel: 0.0, jet: Vec3::ZERO };
    (volume, source)
}

/// What is round a box in a test: the ground, what else is solid, the air.
struct Scene {
    shapes: Vec<(Shape, Iso)>,
    air: Air,
    bodies: HashMap<Entity, soft::BodyView>,
}

impl Scene {
    fn on_the_ground(air: Air) -> Self {
        Self { shapes: vec![(Shape::ground(), Iso::IDENTITY)], air, bodies: HashMap::new() }
    }

    fn with(mut self, shape: Shape, at: Vec3) -> Self {
        self.shapes.push((shape, Iso::new(at, glam::Quat::IDENTITY)));
        self
    }

    fn run(&self, volume: &mut Volume, behaviour: &Behaviour, sources: &[Source], seconds: f32) {
        let obstacles: Vec<Obstacle> = self
            .shapes
            .iter()
            .enumerate()
            .map(|(k, (shape, iso))| Obstacle { shape, iso: *iso, aabb: shape.aabb(iso), entity: Entity::from_bits(k as u64 + 1) })
            .collect();
        let steps = (seconds * 60.0).round() as usize;
        for k in 0..steps {
            let around = Around { air: &self.air, time: k as f32 / 60.0, obstacles: &obstacles, bodies: &self.bodies };
            volume.step(1.0 / 60.0, behaviour, sources, &around);
        }
    }
}

fn still() -> Air {
    Air::still()
}

/// A steady wind of this speed toward +X.
fn wind(speed: f32) -> Air {
    Air::from_wind(&Wind { speed, toward: 90.0, gusts: 0.0, turbulence: 0.0, ..Wind::default() }, 0.0)
}

#[test]
fn smoke_rises_from_a_hot_source() {
    let (mut volume, source) = column();
    Scene::on_the_ground(still()).run(&mut volume, &Behaviour::default(), &[source], 3.0);
    let middle = middle_of_smoke(&volume);
    assert!(middle.y > 1.0, "it has risen well above its source: {middle}");
    assert!(middle.x.abs() < 0.15 && middle.z.abs() < 0.15, "and straight up in still air: {middle}");
    // Hot air over the source is going up fast.
    let above = volume.velocity(volume.cell_at(Vec3::new(0.0, 1.0, 0.0)).unwrap());
    assert!(above.y > 0.4, "{above}");
    // Cold smoke, with no heat, stays low.
    let (mut cold, mut source) = column();
    source.heat = 0.0;
    Scene::on_the_ground(still()).run(&mut cold, &Behaviour::default(), &[source], 3.0);
    assert!(middle_of_smoke(&cold).y < 0.6, "{}", middle_of_smoke(&cold));
}

#[test]
fn it_drifts_downwind_in_a_wind() {
    let (mut volume, source) = column();
    Scene::on_the_ground(wind(2.0)).run(&mut volume, &Behaviour::default(), &[source], 3.0);
    let middle = middle_of_smoke(&volume);
    assert!(middle.x > 0.25, "carried toward +X: {middle}");
    assert!(middle.z.abs() < 0.15, "and not across: {middle}");
    // There is more of it downwind of the source than upwind.
    let side = |x: f32| (0..32).map(|y| volume.smoke[volume.index(volume.cell_at(Vec3::new(x, 0.05 + y as f32 * 0.1, 0.0)).unwrap())]).sum::<f32>();
    assert!(side(0.6) > side(-0.6) * 3.0, "{} {}", side(0.6), side(-0.6));
}

#[test]
fn it_goes_round_a_box_in_its_way_and_not_through() {
    let (mut volume, source) = column();
    // A slab 0.8 m square and 0.2 m thick, held a metre up over the source.
    let half = Vec3::new(0.4, 0.1, 0.4);
    let slab = Vec3::new(0.0, 1.2, 0.0);
    Scene::on_the_ground(still()).with(Shape::cuboid(half), slab).run(&mut volume, &Behaviour::default(), &[source], 4.0);
    let mut inside = 0.0;
    let mut beside = 0.0;
    let mut above_middle = 0.0;
    let mut below_middle = 0.0;
    for z in 0..16 {
        for y in 0..32 {
            for x in 0..16 {
                let at = UVec3::new(x, y, z);
                let p = volume.centre_of(at);
                let s = volume.smoke[volume.index(at)];
                let over = (p - slab).abs();
                if over.cmplt(half).all() {
                    inside += s;
                    assert!(volume.is_solid(at));
                } else if (p.y - slab.y).abs() < half.y && (over.x > half.x || over.z > half.z) {
                    beside += s;
                }
                if over.x < 0.15 && over.z < 0.15 && p.y > 1.4 && p.y < 1.8 {
                    above_middle += s;
                }
                if over.x < 0.15 && over.z < 0.15 && p.y > 0.6 && p.y < 1.0 {
                    below_middle += s;
                }
            }
        }
    }
    assert_eq!(inside, 0.0, "nothing goes into it");
    assert!(beside > 0.5, "it goes out round its edges: {beside}");
    assert!(above_middle < below_middle * 0.5, "and leaves a shadow over it: {above_middle} {below_middle}");
    // The air under it slows as it comes to it, where without it it would rise on.
    let (mut open, _) = column();
    Scene::on_the_ground(still()).run(&mut open, &Behaviour::default(), &[source], 4.0);
    let at = open.cell_at(slab - Vec3::Y * 0.15).unwrap();
    let (under, free) = (volume.velocity(at), open.velocity(at));
    assert!(under.y < free.y * 0.6, "{under} {free}");
}

#[test]
fn nothing_comes_from_nothing() {
    for air in [still(), wind(8.0), Air::from_wind(&Wind::gale(), 0.0)] {
        let (mut volume, _) = column();
        Scene::on_the_ground(air).run(&mut volume, &Behaviour::default(), &[], 2.0);
        assert_eq!(volume.total_smoke(), 0.0);
        assert_eq!(volume.total_heat(), 0.0);
        assert!(volume.empty);
        assert_eq!(volume.glow, Glow::default());
    }
    // A source that lets out nothing is none.
    let (mut volume, mut source) = column();
    (source.smoke, source.heat, source.fuel) = (0.0, 0.0, 0.0);
    Scene::on_the_ground(wind(3.0)).run(&mut volume, &Behaviour::default(), &[source], 1.0);
    assert!(volume.empty && volume.total_smoke() == 0.0);
}

fn all_finite_and_bounded(volume: &Volume) {
    for i in 0..volume.len() {
        let (s, h, f) = (volume.smoke[i], volume.heat[i], volume.fuel[i]);
        assert!(s.is_finite() && (0.0..=grid::MOST_SMOKE).contains(&s), "{s}");
        assert!(h.is_finite() && (0.0..=grid::HOTTEST).contains(&h), "{h}");
        assert!(f.is_finite() && (0.0..=1.0).contains(&f), "{f}");
    }
    for flow in &volume.flow {
        assert!(flow.iter().all(|v| v.is_finite() && v.abs() <= grid::FASTEST), "the air's speed");
    }
    assert!(volume.glow.power.is_finite() && volume.glow.centre.is_finite() && volume.glow.kelvin.is_finite());
}

#[test]
fn with_settings_that_make_no_sense_it_stays_finite_and_bounded() {
    let nan = f32::NAN;
    let wrong = Smoke {
        across: 0,
        tall: u32::MAX,
        cell: nan,
        above: f32::INFINITY,
        radius: nan,
        height: -1.0,
        smoke: f32::INFINITY,
        heat: nan,
        fuel: f32::INFINITY,
        jet: nan,
        lift: f32::INFINITY,
        curl: nan,
        fade: -5.0,
        cooling: nan,
        drag: nan,
        burn: f32::INFINITY,
        soot: nan,
        colour: Color { r: nan, g: -1.0, b: 9.0, a: nan },
        thickness: nan,
        glow: nan,
        lean: nan,
        rate: nan,
        on: true,
    };
    let sound = wrong.sound();
    assert!(sound.cells().cmpge(UVec3::splat(8)).all() && sound.cells().cmple(UVec3::new(96, 160, 96)).all());
    let numbers = [sound.cell, sound.above, sound.radius, sound.height, sound.smoke, sound.heat, sound.fuel, sound.jet, sound.lift, sound.curl, sound.fade, sound.cooling, sound.drag, sound.burn, sound.soot, sound.thickness, sound.glow, sound.lean, sound.rate];
    assert!(numbers.iter().all(|n| n.is_finite()), "{numbers:?}");
    assert!([sound.colour.r, sound.colour.g, sound.colour.b].iter().all(|c| (0.0..=1.0).contains(c)));
    let mut volume = Volume::new(UVec3::new(12, 16, 12), 0.1, Vec3::new(-0.6, 0.0, -0.6));
    Scene::on_the_ground(wind(5.0)).run(&mut volume, &wrong.behaviour(), &[wrong.source(Vec3::new(0.0, 0.2, 0.0))], 2.0);
    all_finite_and_bounded(&volume);
    // Even what it is given straight, not through its settings.
    let behaviour = Behaviour { lift: nan, weight: f32::INFINITY, curl: nan, fade: nan, cooling: f32::NEG_INFINITY, drag: nan, burn: nan, flame: f32::INFINITY, soot: nan, swell: nan, ignite: nan, radiate: nan, iterations: u32::MAX };
    let source = Source { at: Vec3::new(0.0, 0.3, 0.0), radius: Vec3::NAN, smoke: nan, heat: f32::INFINITY, fuel: nan, jet: Vec3::splat(f32::INFINITY) };
    let mut volume = Volume::new(UVec3::new(12, 16, 12), 0.1, Vec3::new(-0.6, 0.0, -0.6));
    let (_, good) = column();
    Scene::on_the_ground(wind(5.0)).run(&mut volume, &behaviour, &[source, good], 1.0);
    all_finite_and_bounded(&volume);
    volume.step(f32::NAN, &Behaviour::default(), &[good], &Around { air: &still(), time: f32::NAN, obstacles: &[], bodies: &HashMap::new() });
    volume.puff(Vec3::NAN, 1.0, 1.0);
    volume.puff(Vec3::ZERO, f32::INFINITY, f32::NAN);
    all_finite_and_bounded(&volume);
}

#[test]
fn fire_burns_and_glows_and_turns_into_smoke_as_it_cools() {
    let fire = Smoke::campfire();
    let mut volume = Volume::new(fire.cells(), fire.cell, fire.home(Vec3::ZERO, Vec3::ZERO));
    let source = fire.source(Vec3::ZERO);
    let scene = Scene::on_the_ground(still());
    scene.run(&mut volume, &fire.behaviour(), &[source], 2.0);
    let burning = volume.glow;
    let smoke_then = volume.total_smoke();
    assert!(burning.power > 0.0, "it glows while it burns");
    assert!(burning.kelvin > 1100.0, "hot as a flame: {}", burning.kelvin);
    assert!(burning.centre.y > 0.05 && burning.centre.y < 0.8, "its flames over the source: {}", burning.centre);
    assert!(smoke_then > 0.0);
    // Put out, it stops glowing long before its smoke is gone.
    let out = Source { smoke: 0.0, heat: 0.0, fuel: 0.0, ..source };
    let mut waited = 0.0;
    while volume.glow.power >= burning.power * 0.01 && waited < 3.0 {
        scene.run(&mut volume, &fire.behaviour(), &[out], 0.1);
        waited += 0.1;
    }
    assert!(waited <= 1.5, "its flames die down within a second or so: {waited}");
    assert!(volume.total_smoke() > smoke_then * 0.3, "while most of its smoke is still there: {} {}", volume.total_smoke(), smoke_then);
    // Without fuel the same source warms but does not burn: no glow.
    let mut unfuelled = Volume::new(fire.cells(), fire.cell, fire.home(Vec3::ZERO, Vec3::ZERO));
    scene.run(&mut unfuelled, &fire.behaviour(), &[Source { fuel: 0.0, heat: 300.0, ..source }], 1.0);
    assert_eq!(unfuelled.glow.power, 0.0);
}

#[test]
fn hot_gas_glows_redder_then_yellower_and_brighter_as_it_heats() {
    let (red, orange, white) = (blackbody(1000.0), blackbody(1500.0), blackbody(2400.0));
    for c in [red, orange, white] {
        assert!(c.is_finite() && c.max_element() <= 1.0 + 1e-4 && c.min_element() >= 0.0, "{c}");
        assert!((c.x - 1.0).abs() < 1e-4, "red is the most of each: {c}");
    }
    // In linear light: a camera, or an eye, sees the bright heart of a flame as yellow-white
    // because it is so much brighter than its edges, as `glow_of` has it.
    assert!(red.y < 0.03 && red.z == 0.0, "{red}");
    assert!(orange.y > red.y * 5.0, "{orange}");
    assert!(white.y > 0.3 && white.z > 0.03, "{white}");
    assert_eq!(glow_of(600.0), 0.0);
    assert!(glow_of(1200.0) > 0.0 && glow_of(1800.0) > glow_of(1200.0) * 3.0);
    assert!(blackbody(f32::NAN).is_finite() && glow_of(f32::NAN) == 0.0 && glow_of(f32::INFINITY) == 0.0);
}

#[test]
fn what_moves_through_it_pushes_the_air() {
    let (mut volume, source) = column();
    Scene::on_the_ground(still()).run(&mut volume, &Behaviour::default(), &[source], 0.5);
    // A ball going +X at 3 m/s, through the middle of the box.
    let mut scene = Scene::on_the_ground(still()).with(Shape::sphere(0.25), Vec3::new(-0.3, 1.5, 0.0));
    scene.bodies.insert(Entity::from_bits(2), soft::BodyView { position: Vec3::new(-0.3, 1.5, 0.0), rotation: glam::Quat::IDENTITY, linear_velocity: Vec3::X * 3.0, angular_velocity: Vec3::ZERO, inverse_mass: 1.0, inverse_inertia: glam::Mat3::IDENTITY });
    scene.run(&mut volume, &Behaviour::default(), &[source], 1.0 / 60.0);
    let ahead = volume.velocity(volume.cell_at(Vec3::new(0.0, 1.5, 0.0)).unwrap());
    assert!(ahead.x > 0.5, "the air ahead of it is pushed on: {ahead}");
}

#[test]
fn a_box_moved_keeps_what_is_in_it_where_it_was() {
    let (mut volume, source) = column();
    Scene::on_the_ground(still()).run(&mut volume, &Behaviour::default(), &[source], 1.0);
    let (before, total) = (middle_of_smoke(&volume), volume.total_smoke());
    volume.shift(glam::IVec3::new(2, 0, 0), Vec3::ZERO);
    let after = middle_of_smoke(&volume);
    assert!((before - after).length() < 0.06, "{before} {after}");
    assert!(volume.total_smoke() > total * 0.8 && volume.total_smoke() <= total + 1e-4);
    assert!((volume.origin.x - (-0.6)).abs() < 1e-5);
}

fn run(app: &mut App, seconds: f32) {
    crate::physics::breakable::tests::run(app, seconds);
}

fn plume(app: &App, entity: Entity) -> &Plume {
    app.world.get::<Plume>(entity).unwrap()
}

#[test]
fn the_column_follows_its_entity() {
    let mut app = app();
    app.world.spawn(Wind::still());
    let chimney = app.world.spawn((Transform::from_xyz(0.0, 0.0, 0.0), Smoke::chimney()));
    run(&mut app, 1.5);
    let first = middle_of_smoke(&plume(&app, chimney).volume);
    assert!(first.x.abs() < 0.3, "{first}");
    app.world.get_mut::<Transform>(chimney).unwrap().translation = Vec3::new(1.5, 0.0, 0.0);
    run(&mut app, 0.1);
    let smoke = Smoke::chimney();
    let volume = &plume(&app, chimney).volume;
    assert!(off_home(volume, &smoke, Vec3::new(1.5, 0.0, 0.0), Vec3::ZERO).abs().max_element() <= 1, "the box went with it");
    // What it let out before is still where it was, in the box that came along.
    let kept = middle_of_smoke(volume);
    assert!(kept.x < 0.6, "{kept}");
    run(&mut app, 3.0);
    let later = middle_of_smoke(&plume(&app, chimney).volume);
    assert!(later.x > 1.0, "and now it rises from where it is: {later}");
}

#[test]
fn the_box_leans_downwind_so_the_column_stays_in_it() {
    let smoke = Smoke::chimney();
    let level = smoke.home(Vec3::ZERO, Vec3::ZERO);
    let windy = smoke.home(Vec3::ZERO, Vec3::new(6.0, 0.0, 0.0));
    let extent = smoke.cells().as_vec3() * smoke.cell;
    assert!((level.x + extent.x * 0.5).abs() < 1e-4 && (level.z + extent.z * 0.5).abs() < 1e-4);
    assert!(windy.x > level.x + extent.x * 0.1, "{windy} {level}");
    assert!(windy.x < 0.0 && windy.x + extent.x > 0.0, "with its source still in it");
    assert!(level.y < 0.0, "and some air below its source");
}

#[test]
fn the_features_can_be_put_down_and_campfires_burn_and_light_what_is_round() {
    let mut app = app();
    app.world.init_resource::<Assets<Mesh>>();
    let mut made = Vec::new();
    for (k, name) in ["Campfire", "Smoke", "Fire"].into_iter().enumerate() {
        made.push(crate::feature::place(&mut app.world, name, Vec3::new(k as f32 * 8.0, 0.0, 0.0)).unwrap());
    }
    run(&mut app, 2.0);
    for (entity, burns) in made.iter().zip([true, false, true]) {
        assert!(app.world.has::<Smoke>(*entity) && app.world.has::<Plume>(*entity));
        let plume = plume(&app, *entity);
        assert!(plume.smoke > 0.0, "it smokes");
        assert_eq!(plume.glowing > 0.0, burns, "{}", plume.glowing);
        assert_eq!(plume.light.is_some(), burns);
    }
    let light = plume(&app, made[0]).light.unwrap();
    let lamp = app.world.get::<PointLight>(light).unwrap();
    assert!(lamp.intensity > 1.0 && lamp.intensity < 200.0 && lamp.color.r >= lamp.color.b, "{lamp:?}");
    assert!(app.world.get::<Transform>(light).unwrap().translation.y > 0.05);
    let parts = app.world.get::<Children>(made[0]).map_or(0, |c| c.iter().count());
    assert_eq!(parts, 3, "logs, stones and embers");
    // Taken away, it leaves nothing behind.
    crate::transform::despawn_recursive(&mut app.world, made[0]);
    assert!(!app.world.contains_entity(light));
}

#[test]
fn a_puff_lets_out_smoke_that_rises_thins_and_goes() {
    let mut app = app();
    app.world.spawn(Wind::still());
    puff(&mut app.world, Vec3::new(0.0, 1.0, 0.0), 2.0, 300.0);
    let entity = app.world.storage::<SmokePuff>().unwrap().entities()[0];
    let total = plume(&app, entity).volume.total_smoke();
    assert!((total - 2.0).abs() < 0.05, "as much as was asked for: {total}");
    run(&mut app, 1.0);
    let rising = middle_of_smoke(&plume(&app, entity).volume);
    assert!(rising.y > 1.2, "{rising}");
    // Another puff where that one is goes into it.
    puff(&mut app.world, rising, 0.5, 0.0);
    run(&mut app, 0.1);
    assert_eq!(app.world.storage::<SmokePuff>().unwrap().entities().len(), 1);
    // Made to thin fast, so as not to wait for it.
    app.world.get_mut::<Smoke>(entity).unwrap().fade = 6.0;
    run(&mut app, 4.0);
    assert!(!app.world.contains_entity(entity), "gone once it has thinned away");
    // Nothing is let out for nothing.
    puff(&mut app.world, Vec3::ZERO, 0.0, 100.0);
    puff(&mut app.world, Vec3::NAN, 1.0, 100.0);
    assert!(app.world.storage::<SmokePuff>().is_none_or(|all| all.entities().is_empty()));
}

/// How long a step takes at each feature's grid, on this machine's workers. Run in release:
/// `cargo test --release -p mira --lib -- --ignored a_step_takes --nocapture`.
#[test]
#[ignore]
fn a_step_takes() {
    for (name, smoke) in [("campfire", Smoke::campfire()), ("smoke", Smoke::chimney()), ("fire", Smoke::fire()), ("32x64x32", Smoke { across: 32, tall: 64, cell: 0.1, ..Smoke::chimney() })] {
        let mut volume = Volume::new(smoke.cells(), smoke.cell, smoke.home(Vec3::ZERO, Vec3::ZERO));
        let scene = Scene::on_the_ground(wind(3.0));
        let source = smoke.source(Vec3::ZERO);
        scene.run(&mut volume, &smoke.behaviour(), &[source], 1.0);
        let steps = 120;
        let began = std::time::Instant::now();
        scene.run(&mut volume, &smoke.behaviour(), &[source], steps as f32 / 60.0);
        let each = began.elapsed().as_secs_f64() * 1e3 / steps as f64;
        println!("{name}: {} cells, {each:.2} ms a step on {} workers and this thread", volume.len(), crate::ecs::Pool::global().workers());
    }
}

#[test]
#[ignore]
fn where_the_smoke_is_in_a_wind() {
    for (name, smoke) in [("campfire", Smoke::campfire()), ("chimney", Smoke::chimney())] {
        let mut app = app();
        let speed: f32 = std::env::var("WIND").ok().and_then(|w| w.parse().ok()).unwrap_or(6.0);
        app.world.spawn(Wind { speed, toward: 70.0, ..Wind::default() });
        let entity = app.world.spawn((Transform::from_xyz(0.0, 0.0, 0.0), smoke));
        run(&mut app, 6.0);
        let v = &plume(&app, entity).volume;
        let size = v.size;
        let mut layers = vec![0.0f32; size.y as usize];
        let mut columns = vec![0.0f32; size.x as usize];
        let mut edge = 0.0f32;
        for z in 0..size.z {
            for y in 0..size.y {
                for x in 0..size.x {
                    let s = v.smoke[v.index(UVec3::new(x, y, z))];
                    layers[y as usize] += s;
                    columns[x as usize] += s;
                    if x < 2 || z < 2 || x + 2 >= size.x || z + 2 >= size.z || y + 2 >= size.y {
                        edge += s;
                    }
                }
            }
        }
        println!("{name}: origin {} cell {} total {:.2} on the edges {:.2}", v.origin, v.cell, v.total_smoke(), edge);
        println!("  by height: {:?}", layers.iter().map(|s| (s * 100.0).round() / 100.0).collect::<Vec<_>>());
        println!("  by x: {:?}", columns.iter().map(|s| (s * 100.0).round() / 100.0).collect::<Vec<_>>());
    }
}
