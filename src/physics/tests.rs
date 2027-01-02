use glam::{Quat, Vec3};

use super::{
    fluid::{Emitter, ParticleFluid, WaterSurface},
    step, BodyKind, CharacterController, Collider, Joint, JointKind, PhysicsWorld, RigidBody,
};
use crate::{
    ecs::{Entity, Schedule, World},
    time::FixedTime,
    transform::{GlobalTransform, Transform},
};

struct Sim {
    world: World,
    schedule: Schedule,
}

impl Sim {
    fn new() -> Self {
        let mut world = World::new();
        world.insert_resource(FixedTime::default());
        world.insert_resource(PhysicsWorld::default());
        let mut schedule = Schedule::default();
        schedule.add_systems((step, super::query::move_characters, super::fluid::step_water, super::fluid::step_particles));
        schedule.initialize(&mut world);
        Self { world, schedule }
    }

    fn ground(&mut self) -> Entity {
        self.world.spawn((Transform::IDENTITY, GlobalTransform::default(), Collider::ground()))
    }

    fn body(&mut self, at: Vec3, collider: Collider, body: RigidBody) -> Entity {
        self.world.spawn((Transform::from_translation(at), GlobalTransform::default(), collider, body))
    }

    fn run(&mut self, seconds: f32) {
        for _ in 0..(seconds * 60.0) as usize {
            self.schedule.run(&mut self.world);
        }
    }

    fn at(&self, e: Entity) -> Vec3 {
        self.world.get::<Transform>(e).unwrap().translation
    }
}

#[test]
fn a_ball_falls_and_rests_on_the_ground() {
    let mut sim = Sim::new();
    sim.ground();
    let ball = sim.body(Vec3::new(0.0, 5.0, 0.0), Collider::sphere(0.5), RigidBody::dynamic());
    sim.run(0.5);
    let falling = sim.at(ball).y;
    assert!(falling < 4.0 && falling > 0.5, "should be falling freely, at {falling}");
    sim.run(4.0);
    let y = sim.at(ball).y;
    assert!((y - 0.5).abs() < 0.03, "should rest on the ground, at {y}");
}

#[test]
fn a_bouncy_ball_bounces() {
    let mut sim = Sim::new();
    sim.ground();
    let ball = sim.body(Vec3::new(0.0, 3.0, 0.0), Collider::sphere(0.2).with_restitution(0.8), RigidBody::dynamic());
    let mut peak_after = 0.0f32;
    let mut touched = false;
    for _ in 0..240 {
        sim.run(1.0 / 60.0);
        let y = sim.at(ball).y;
        if y < 0.25 {
            touched = true;
        }
        if touched {
            peak_after = peak_after.max(y);
        }
    }
    assert!(touched && peak_after > 1.2, "should bounce well up again, peaked at {peak_after}");
}

#[test]
fn boxes_stack_and_stay_stacked() {
    let mut sim = Sim::new();
    sim.ground();
    let boxes: Vec<Entity> = (0..5)
        .map(|i| sim.body(Vec3::new(0.0, 0.25 + i as f32 * 0.52, 0.0), Collider::cuboid(Vec3::splat(0.25)), RigidBody::dynamic()))
        .collect();
    sim.run(4.0);
    for (i, b) in boxes.iter().enumerate() {
        let p = sim.at(*b);
        assert!((p.y - (0.25 + i as f32 * 0.5)).abs() < 0.06, "box {i} should be in the stack, at {p}");
        assert!(p.x.abs() < 0.05 && p.z.abs() < 0.05, "box {i} should not have slid off, at {p}");
    }
}

#[test]
fn a_box_slides_to_a_stop_with_friction() {
    let mut sim = Sim::new();
    sim.ground();
    let b = sim.body(Vec3::new(0.0, 0.25, 0.0), Collider::cuboid(Vec3::splat(0.25)).with_friction(0.5), RigidBody::dynamic().with_velocity(Vec3::X * 4.0));
    sim.run(3.0);
    let p = sim.at(b);
    // v² / (2 μ g) ≈ 16 / 9.8 ≈ 1.6 m.
    assert!(p.x > 1.0 && p.x < 2.4, "should slide about 1.6 m, went {}", p.x);
    let v = sim.world.get::<RigidBody>(b).unwrap().linear_velocity;
    assert!(v.length() < 0.05, "should have stopped, at {v}");
}

#[test]
fn a_rolling_sphere_meets_a_wall() {
    let mut sim = Sim::new();
    sim.ground();
    sim.world.spawn((Transform::from_xyz(3.0, 1.0, 0.0), GlobalTransform::default(), Collider::cuboid(Vec3::new(0.2, 1.0, 2.0))));
    let ball = sim.body(Vec3::new(0.0, 0.3, 0.0), Collider::sphere(0.3), RigidBody::dynamic().with_velocity(Vec3::X * 6.0));
    sim.run(3.0);
    assert!(sim.at(ball).x < 2.5, "the wall should stop it, at {}", sim.at(ball));
}

#[test]
fn a_pendulum_swings_on_a_rope() {
    let mut sim = Sim::new();
    let bob = sim.body(Vec3::new(2.0, 5.0, 0.0), Collider::sphere(0.1), RigidBody::dynamic());
    sim.world.spawn(Joint { a: bob, b: None, anchor_a: Vec3::ZERO, anchor_b: Vec3::new(0.0, 5.0, 0.0), kind: JointKind::Distance { min: 2.0, max: 2.0 } });
    let mut lowest = f32::MAX;
    for _ in 0..90 {
        sim.run(1.0 / 60.0);
        let p = sim.at(bob);
        lowest = lowest.min(p.y);
        let length = (p - Vec3::new(0.0, 5.0, 0.0)).length();
        assert!((length - 2.0).abs() < 0.1, "the rope should keep its length, is {length}");
    }
    assert!(lowest < 3.2, "it should swing down to the bottom, lowest {lowest}");
}

#[test]
fn a_hinged_door_turns_only_about_its_hinge() {
    let mut sim = Sim::new();
    let door = sim.body(Vec3::new(0.5, 1.0, 0.0), Collider::cuboid(Vec3::new(0.5, 1.0, 0.05)), RigidBody::dynamic());
    sim.world.spawn(Joint {
        a: door,
        b: None,
        anchor_a: Vec3::new(-0.5, 0.0, 0.0),
        anchor_b: Vec3::new(0.0, 1.0, 0.0),
        kind: JointKind::Hinge { axis_a: Vec3::Y, axis_b: Vec3::Y, limits: None },
    });
    // Swinging about the hinge: spinning, with the centre moving round it.
    let body = sim.world.get_mut::<RigidBody>(door).unwrap();
    body.angular_velocity = Vec3::Y * 2.0;
    body.linear_velocity = (Vec3::Y * 2.0).cross(Vec3::new(0.5, 0.0, 0.0));
    sim.run(1.0);
    let t = sim.world.get::<Transform>(door).unwrap();
    let up = t.rotation * Vec3::Y;
    assert!(up.dot(Vec3::Y) > 0.99, "it should stay upright, up is {up}");
    let hinge = t.translation + t.rotation * Vec3::new(-0.5, 0.0, 0.0);
    assert!(hinge.distance(Vec3::new(0.0, 1.0, 0.0)) < 0.05, "it should stay on its hinge, at {hinge}");
    assert!(t.rotation.angle_between(Quat::IDENTITY) > 0.5, "it should have swung");
}

#[test]
fn rays_hit_the_nearest_collider() {
    let mut sim = Sim::new();
    sim.ground();
    let b = sim.body(Vec3::new(0.0, 1.0, 0.0), Collider::cuboid(Vec3::splat(0.5)), RigidBody::kinematic());
    sim.run(1.0 / 60.0);
    let physics = sim.world.resource::<PhysicsWorld>();
    let hit = physics.raycast(Vec3::new(0.0, 5.0, 0.0), Vec3::NEG_Y, 20.0, None).unwrap();
    assert_eq!(hit.entity, b);
    assert!((hit.point.y - 1.5).abs() < 1e-3 && hit.normal.y > 0.99);
    let ground = physics.raycast(Vec3::new(3.0, 5.0, 0.0), Vec3::NEG_Y, 20.0, None).unwrap();
    assert!(ground.point.y.abs() < 1e-3);
}

#[test]
fn a_kinematic_body_pushes_a_dynamic_one() {
    let mut sim = Sim::new();
    sim.ground();
    let pusher = sim.body(Vec3::new(-1.0, 0.5, 0.0), Collider::cuboid(Vec3::splat(0.5)), RigidBody::kinematic().with_velocity(Vec3::X * 1.0));
    let crate_ = sim.body(Vec3::new(0.6, 0.25, 0.0), Collider::cuboid(Vec3::splat(0.25)), RigidBody::dynamic());
    sim.run(2.0);
    assert!(sim.at(pusher).x > 0.9);
    assert!(sim.at(crate_).x > sim.at(pusher).x + 0.7, "the crate should be pushed ahead");
    assert_eq!(sim.world.get::<RigidBody>(pusher).unwrap().kind, BodyKind::Kinematic);
}

#[test]
fn a_body_moved_by_the_game_kicks_a_ball() {
    let mut sim = Sim::new();
    sim.ground();
    // A walker the game moves by hand, 3 m/s, into a resting ball.
    let walker = sim.body(Vec3::new(-2.0, 0.9, 0.0), Collider::capsule(1.8, 0.3), RigidBody::animated());
    let ball = sim.body(Vec3::new(0.0, 0.11, 0.0), Collider::sphere(0.11), RigidBody::dynamic().with_density(80.0));
    for _ in 0..60 {
        sim.world.get_mut::<Transform>(walker).unwrap().translation.x += 3.0 / 60.0;
        sim.run(1.0 / 60.0);
    }
    // The walker went where it was put, and the ball flew ahead faster than it walked.
    assert!((sim.at(walker).x - 1.0).abs() < 1e-3, "walker at {}", sim.at(walker));
    let v = sim.world.get::<RigidBody>(ball).unwrap().linear_velocity;
    assert!(sim.at(ball).x > 1.4 && v.x > 2.0, "ball at {} going {v}", sim.at(ball));
}

#[test]
fn a_character_walks_up_a_step_and_stops_at_a_wall() {
    let mut sim = Sim::new();
    sim.ground();
    sim.world.spawn((Transform::from_xyz(2.0, 0.1, 0.0), GlobalTransform::default(), Collider::cuboid(Vec3::new(0.5, 0.1, 2.0))));
    sim.world.spawn((Transform::from_xyz(5.0, 1.5, 0.0), GlobalTransform::default(), Collider::cuboid(Vec3::new(0.2, 1.5, 2.0))));
    sim.run(1.0 / 60.0);
    let mut c = CharacterController::new(1.8, 0.3);
    c.desired_velocity = Vec3::X * 2.0;
    let walker = sim.world.spawn((Transform::from_xyz(0.0, 0.9, 0.0), GlobalTransform::default(), c));
    sim.run(1.0);
    let on_step = sim.at(walker);
    assert!(on_step.x > 1.2 && on_step.x < 2.4 && (on_step.y - 1.1).abs() < 0.08, "should be up on the step, at {on_step}");
    sim.run(3.0);
    let p = sim.at(walker);
    assert!(p.x < 4.52 && p.x > 4.3, "the wall should stop it, at {p}");
}

#[test]
fn wood_floats_and_ripples_spread() {
    let mut sim = Sim::new();
    let mut water = WaterSurface::new(10.0, 10.0, 0.2);
    water.wave_speed = 2.0;
    let pool = sim.world.spawn((Transform::from_xyz(0.0, 0.0, 0.0), water));
    let log = sim.body(Vec3::new(0.0, 1.0, 0.0), Collider::cuboid(Vec3::new(0.4, 0.1, 0.1)), RigidBody::dynamic().with_density(500.0));
    sim.run(6.0);
    let y = sim.at(log).y;
    let level = sim.world.get::<WaterSurface>(pool).unwrap().height_at(sim.at(log));
    assert!((y - level).abs() < 0.08, "a half-dense log should float half under, at {y} with the water at {level}");
    // Something dropped in: the ring moves outward.
    sim.world.get_mut::<WaterSurface>(pool).unwrap().disturb(Vec3::new(2.0, 0.0, 2.0), 0.3, -3.0);
    sim.run(0.5);
    let w = sim.world.get::<WaterSurface>(pool).unwrap();
    let near = w.height_at(Vec3::new(2.0, 0.0, 2.0)).abs() + w.height_at(Vec3::new(2.8, 0.0, 2.0)).abs();
    let far = w.height_at(Vec3::new(-4.0, 0.0, -4.0)).abs();
    assert!(near > far, "the ripple should be near where it fell, not across the pool");
}

#[test]
fn a_jet_falls_in_an_arc_and_pools() {
    let mut sim = Sim::new();
    sim.ground();
    let fluid = ParticleFluid::new(0.05).with_emitter(Emitter {
        origin: Vec3::new(0.0, 1.0, 0.0),
        velocity: Vec3::new(2.0, 1.0, 0.0),
        rate: 400.0,
        spread: 0.05,
        radius: 0.02,
        pulse: 0.0,
    });
    let e = sim.world.spawn(fluid);
    sim.run(1.5);
    let f = sim.world.get::<ParticleFluid>(e).unwrap();
    assert!(f.positions.len() > 200, "the jet should have made particles");
    assert!(f.positions.iter().all(|p| p.y > -0.05), "none should fall through the ground");
    let reach = f.positions.iter().map(|p| p.x).fold(0.0f32, f32::max);
    assert!(reach > 0.8, "the jet should carry out along its arc, reached {reach}");
}


#[test]
fn droplets_are_closed_little_spheres() {
    let mut fluid = ParticleFluid::new(0.02);
    fluid.spawn(Vec3::ZERO, Vec3::ZERO);
    fluid.spawn(Vec3::X, Vec3::X * 4.0);
    let mesh = fluid.droplets(0.012);
    assert_eq!(mesh.indices.len() % 3, 0);
    let per = mesh.indices.len() / 2;
    assert!(per >= 3 * 24, "only {} triangles a droplet", per / 3);
    // Every face points outward, from its droplet's centre.
    for (k, tri) in mesh.indices.chunks(3).enumerate() {
        let center = if k * 3 < per { Vec3::ZERO } else { Vec3::X };
        let p = |i: u32| Vec3::from(mesh.vertices[i as usize].position);
        let (a, b, c) = (p(tri[0]), p(tri[1]), p(tri[2]));
        assert!((b - a).cross(c - a).dot((a + b + c) / 3.0 - center) > 0.0, "face {k} points inward");
    }
    // The moving one is drawn out along its motion.
    let xs = |range: std::ops::Range<usize>| mesh.vertices[range].iter().map(|v| v.position[0]).fold((f32::MAX, f32::MIN), |(lo, hi), x| (lo.min(x), hi.max(x)));
    let n = mesh.vertices.len() / 2;
    let (still, moving) = (xs(0..n), xs(n..2 * n));
    assert!(moving.1 - moving.0 > 2.0 * (still.1 - still.0));
}

#[test]
fn surface_tension_keeps_a_jet_together() {
    // The same sideways jet with and without cohesion: how wide is it half a metre down?
    let spread = |cohesion: f32| {
        let mut fluid = ParticleFluid::new(0.022);
        fluid.cohesion = cohesion;
        let (radius, velocity) = (0.028, Vec3::X * 3.0);
        let rate = std::f32::consts::PI * radius * radius * 3.0 / fluid.spacing.powi(3);
        fluid = fluid.with_emitter(Emitter { origin: Vec3::Y * 2.0, velocity, rate, spread: 0.03, radius, pulse: 0.0 });
        for _ in 0..40 {
            fluid.step(1.0 / 60.0, Vec3::new(0.0, -9.81, 0.0), None, &mut []);
        }
        let band: Vec<f32> = fluid.positions.iter().filter(|p| p.y < 1.6 && p.y > 1.4).map(|p| p.z).collect();
        assert!(band.len() > 10);
        let mean = band.iter().sum::<f32>() / band.len() as f32;
        (band.iter().map(|z| (z - mean) * (z - mean)).sum::<f32>() / band.len() as f32).sqrt()
    };
    let (loose, held) = (spread(0.0), spread(0.35));
    assert!(held < loose * 0.8, "with cohesion {held} m wide, without {loose} m");
}

/// Every triangle of a mesh is met, however many there are: by a ray at each, and by a box
/// round all of them.
#[test]
fn no_triangle_of_a_large_mesh_is_lost() {
    let ball = crate::render::Mesh::uv_sphere(2.0, 40, 24);
    let mesh = super::TriMesh::from_mesh(&ball);
    let mut found = vec![];
    mesh.overlapping(&super::Aabb { min: Vec3::splat(-3.0), max: Vec3::splat(3.0) }, &mut found);
    found.sort_unstable();
    found.dedup();
    assert_eq!(found.len(), ball.indices.len() / 3);
    let shape = super::Shape::TriMesh(std::sync::Arc::new(mesh));
    let still = super::Iso::new(Vec3::ZERO, Quat::IDENTITY);
    for i in 0..500 {
        let (y, turn) = (1.0 - (i as f32 + 0.5) / 250.0, 0.1 + i as f32 * 2.4);
        let d = Vec3::new(turn.sin() * (1.0 - y * y).sqrt(), y, turn.cos() * (1.0 - y * y).sqrt());
        let (away, _) = shape.ray(&still, Vec3::ZERO, d, 10.0).unwrap_or_else(|| panic!("nothing toward {d}"));
        assert!((away - 2.0).abs() < 0.03, "{away} toward {d}");
    }
}

#[test]
fn a_saved_scene_simulates_the_same_after_loading() {
    use crate::reflect::{Scene, TypeRegistry};

    let mut registry = TypeRegistry::default();
    registry.register::<Transform>();
    registry.register::<RigidBody>();
    registry.register::<Collider>();
    registry.register::<Joint>();
    registry.register::<CharacterController>();

    let mut sim = Sim::new();
    // A floor of two triangles, a pendulum, a lopsided compound body and a walker: every
    // kind of shape, a joint that names another entity, and a body already moving.
    let floor = super::TriMesh::new(
        vec![
            Vec3::new(-20.0, 0.0, -20.0),
            Vec3::new(20.0, 0.0, -20.0),
            Vec3::new(20.0, 0.0, 20.0),
            Vec3::new(-20.0, 0.0, 20.0),
        ],
        vec![[0, 2, 1], [0, 3, 2]],
    );
    sim.world.spawn((
        Transform::IDENTITY,
        GlobalTransform::default(),
        Collider::trimesh(floor).with_friction(0.7),
    ));
    let bob = sim.body(
        Vec3::new(2.0, 5.0, 0.0),
        Collider::sphere(0.1),
        RigidBody::dynamic().with_mass(3.0),
    );
    sim.world.spawn(Joint {
        a: bob,
        b: None,
        anchor_a: Vec3::ZERO,
        anchor_b: Vec3::new(0.0, 5.0, 0.0),
        kind: JointKind::Distance { min: 2.0, max: 2.0 },
    });
    let lump = sim.body(
        Vec3::new(-3.0, 2.0, 1.0),
        Collider::compound(vec![
            (super::Iso::IDENTITY, super::Shape::cuboid(Vec3::splat(0.3))),
            (
                super::Iso::new(Vec3::new(0.5, 0.2, 0.0), Quat::from_rotation_z(0.4)),
                super::Shape::Capsule {
                    half_height: 0.3,
                    radius: 0.1,
                },
            ),
        ])
        .with_restitution(0.4),
        RigidBody::dynamic().with_velocity(Vec3::new(1.0, 0.0, -0.5)),
    );
    let door = sim.body(
        Vec3::new(6.0, 1.2, 0.0),
        Collider::cuboid(Vec3::new(0.5, 1.0, 0.05)),
        RigidBody::dynamic(),
    );
    sim.world.spawn(Joint {
        a: door,
        b: Some(lump),
        anchor_a: Vec3::new(-0.5, 0.0, 0.0),
        anchor_b: Vec3::new(0.0, 1.0, 0.0),
        kind: JointKind::Hinge {
            axis_a: Vec3::Y,
            axis_b: Vec3::Y,
            limits: Some((-1.0, 1.0)),
        },
    });
    let mut walker = CharacterController::new(1.8, 0.3);
    walker.desired_velocity = Vec3::new(0.0, 0.0, 1.5);
    let walker = sim.world.spawn((
        Transform::from_xyz(8.0, 1.0, 0.0),
        GlobalTransform::default(),
        walker,
    ));
    sim.run(0.25);

    let scene = Scene::from_json(&Scene::capture(&sim.world, &registry).to_json()).unwrap();
    let mut loaded = Sim::new();
    loaded.world.spawn_empty(); // so the ids differ, and the joints must be pointed at the new ones
    let spawned = scene.spawn(&mut loaded.world, &registry);
    assert!(spawned.skipped.is_empty(), "{:?}", spawned.skipped);
    for &entity in &spawned.entities {
        loaded.world.insert(entity, GlobalTransform::default());
    }

    // The scene lists entities in the order they were made, so pair them up by position.
    let saved = [bob, lump, door, walker];
    let ids: Vec<u64> = scene.entities.iter().map(|e| e.id).collect();
    let new =
        saved.map(|e| spawned.entities[ids.iter().position(|&id| id == e.to_bits()).unwrap()]);
    sim.run(2.0);
    loaded.run(2.0);
    for (old, new) in saved.into_iter().zip(new) {
        let (a, b) = (sim.at(old), loaded.at(new));
        assert!(
            a.distance(b) < 1e-3,
            "{old:?} ended at {a}, its copy at {b}"
        );
    }
    assert!(
        sim.at(walker).z > 2.0,
        "the walker should have walked, is at {}",
        sim.at(walker)
    );
}

#[test]
fn a_character_jumps_and_comes_down_again() {
    let mut sim = Sim::new();
    sim.ground();
    let walker = sim.world.spawn((
        Transform::from_xyz(0.0, 0.9, 0.0),
        GlobalTransform::default(),
        CharacterController::new(1.8, 0.35),
    ));
    sim.run(0.3);
    let height = |sim: &Sim| sim.world.get::<Transform>(walker).unwrap().translation.y;
    let standing = height(&sim);
    assert!(sim.world.get::<CharacterController>(walker).unwrap().grounded);

    sim.world.get_mut::<CharacterController>(walker).unwrap().jump = true;
    // At 4.5 m/s it is at the top, about a metre up, after some 0.46 s.
    sim.run(0.45);
    let top = height(&sim);
    assert!(top > standing + 0.8 && top < standing + 1.3, "the top of the jump was {top}");
    assert!(!sim.world.get::<CharacterController>(walker).unwrap().grounded);
    sim.run(1.0);
    assert!((height(&sim) - standing).abs() < 0.02);
    assert!(sim.world.get::<CharacterController>(walker).unwrap().grounded);

    // Under a low roof it rises only as far as the roof.
    sim.world.spawn((
        Transform::from_xyz(0.0, 2.4, 0.0),
        GlobalTransform(glam::Mat4::from_translation(Vec3::new(0.0, 2.4, 0.0))),
        Collider::cuboid(Vec3::new(2.0, 0.2, 2.0)),
    ));
    sim.run(0.1);
    sim.world.get_mut::<CharacterController>(walker).unwrap().jump = true;
    let mut highest = standing;
    for _ in 0..40 {
        sim.run(1.0 / 60.0);
        highest = highest.max(height(&sim));
    }
    assert!(highest < standing + 0.45, "it went through the roof, to {highest}");
}

#[test]
fn a_level_of_colliders_is_made_into_somewhere_to_walk() {
    use crate::nav::{NavGrid, Walker};
    let mut sim = Sim::new();
    sim.ground();
    // A wall across the middle with a gap at one end, a beam at chest height, a block
    // low enough to step onto, and a crate that can be pushed about.
    sim.world.spawn((Transform::from_xyz(5.0, 1.5, -1.0), GlobalTransform::default(), Collider::cuboid(Vec3::new(0.5, 1.5, 3.0))));
    sim.world.spawn((Transform::from_xyz(2.5, 1.2, 0.5), GlobalTransform::default(), Collider::cuboid(Vec3::new(0.5, 0.2, 0.5))));
    sim.world.spawn((Transform::from_xyz(8.5, 0.15, 0.5), GlobalTransform::default(), Collider::cuboid(Vec3::new(0.5, 0.15, 0.5))));
    sim.body(Vec3::new(7.5, 0.5, -2.5), Collider::cuboid(Vec3::splat(0.5)), RigidBody::dynamic());
    sim.run(0.5);
    let physics = sim.world.resource::<PhysicsWorld>();
    let grid = NavGrid::from_physics(physics, Vec3::new(0.0, -1.0, -4.0), Vec3::new(10.0, 6.0, 4.0), 1.0, Walker::default());
    assert_eq!(grid.size(), (10, 8));
    let ground = |x: f32, z: f32| grid.cell_at(Vec3::new(x, 0.0, z)).and_then(|cell| grid.height(cell));
    assert!(ground(0.5, 0.5).is_some_and(|height| height.abs() < 1e-3), "open ground");
    assert!(ground(5.0, -1.5).is_some_and(|height| (height - 3.0).abs() < 1e-3), "the top of the wall is ground of its own");
    assert!(ground(2.5, 0.5).is_some_and(|height| (height - 1.4).abs() < 1e-3), "the beam's top is the ground there, too high to step onto: there is no walking under it");
    assert!(ground(8.5, 0.5).is_some_and(|height| (height - 0.3).abs() < 1e-3), "onto the low block");
    assert!(ground(7.5, -2.5).is_some_and(|height| height.abs() < 1e-3), "a crate that moves is not ground, nor in the way");
    // From one side of the wall to the other is by the gap, since its top is too high to
    // step onto.
    let way = grid.path(Vec3::new(1.5, 0.0, -2.5), Vec3::new(8.5, 0.0, -2.5)).unwrap();
    assert!(way.iter().any(|point| point.z > 2.0), "{way:?}");
    assert!(way.iter().all(|point| point.y < 0.5), "{way:?}");
}

/// A weld keeps the orientation it was made with: a tilt neither grows nor is snapped away.
#[test]
fn a_welded_body_holds_its_orientation() {
    let mut sim = Sim::new();
    let tilted = Quat::from_rotation_z(0.1);
    let b = sim.world.spawn((
        Transform { translation: Vec3::new(0.0, 2.0, 0.0), rotation: tilted, scale: Vec3::ONE },
        GlobalTransform::default(),
        Collider::cuboid(Vec3::splat(0.25)),
        RigidBody::dynamic(),
    ));
    sim.world.spawn(Joint { a: b, b: None, anchor_a: Vec3::ZERO, anchor_b: Vec3::new(0.0, 2.0, 0.0), kind: JointKind::Fixed });
    for _ in 0..90 {
        sim.run(1.0 / 60.0);
        let turned = sim.world.get::<Transform>(b).unwrap().rotation.angle_between(tilted);
        assert!(turned <= 0.02, "the weld let it turn by {turned}");
    }
}

/// A sleeping body wakes when the game gives it a velocity or moves it, and when what it
/// rests on goes.
#[test]
fn a_sleeping_body_wakes_when_the_game_moves_it_or_its_floor_goes() {
    let mut sim = Sim::new();
    let floor = sim.ground();
    let ball = sim.body(Vec3::new(0.0, 0.5, 0.0), Collider::sphere(0.5), RigidBody::dynamic());
    sim.run(2.0);
    assert!(sim.world.get::<RigidBody>(ball).unwrap().is_sleeping());
    sim.world.get_mut::<RigidBody>(ball).unwrap().linear_velocity = Vec3::Y * 5.0;
    sim.run(0.2);
    assert!(sim.at(ball).y > 1.0, "thrown up, at {}", sim.at(ball));
    sim.run(3.0);
    assert!(sim.world.get::<RigidBody>(ball).unwrap().is_sleeping());
    sim.world.get_mut::<Transform>(ball).unwrap().translation.y = 3.0;
    sim.run(0.5);
    assert!(sim.at(ball).y < 2.5, "put up high, it should fall, at {}", sim.at(ball));
    sim.run(3.0);
    assert!(sim.world.get::<RigidBody>(ball).unwrap().is_sleeping());
    sim.world.despawn(floor);
    sim.run(0.5);
    assert!(sim.at(ball).y < 0.0, "with its floor gone, it should fall, at {}", sim.at(ball));
}

/// A hinge whose axis is no direction holds nothing, and does no harm.
#[test]
fn a_hinge_with_a_zero_axis_does_not_poison_its_body() {
    let mut sim = Sim::new();
    let door = sim.body(Vec3::new(0.5, 1.0, 0.0), Collider::cuboid(Vec3::new(0.5, 1.0, 0.05)), RigidBody::dynamic());
    sim.world.spawn(Joint {
        a: door,
        b: None,
        anchor_a: Vec3::new(-0.5, 0.0, 0.0),
        anchor_b: Vec3::new(0.0, 1.0, 0.0),
        kind: JointKind::Hinge { axis_a: Vec3::ZERO, axis_b: Vec3::Y, limits: None },
    });
    sim.run(0.5);
    assert!(sim.at(door).is_finite());
}

/// A body whose rotation is not one (all zeros, say, from scene data) is given one.
#[test]
fn a_body_with_a_rotation_of_zeros_is_not_poisoned() {
    let mut sim = Sim::new();
    sim.ground();
    let ball = sim.world.spawn((
        Transform { translation: Vec3::new(0.0, 2.0, 0.0), rotation: Quat::from_xyzw(0.0, 0.0, 0.0, 0.0), scale: Vec3::ONE },
        GlobalTransform::default(),
        Collider::sphere(0.5),
        RigidBody::dynamic(),
    ));
    sim.world.get_mut::<RigidBody>(ball).unwrap().angular_velocity = Vec3::Y;
    sim.run(0.5);
    let at = sim.world.get::<Transform>(ball).unwrap();
    assert!(at.translation.is_finite() && at.rotation.is_finite());
    assert!((at.rotation.length() - 1.0).abs() < 1e-3);
}

/// Water of no width, or of cells of no size, is still water to read.
#[test]
fn a_surface_of_no_size_reads_its_level() {
    assert_eq!(WaterSurface::new(0.0, 4.0, 0.5).height_at(Vec3::ZERO), 0.0);
    assert_eq!(WaterSurface::new(4.0, 4.0, 0.0).height_at(Vec3::ZERO), 0.0);
    assert_eq!(WaterSurface::new(f32::INFINITY, -1.0, 0.5).height_at(Vec3::ZERO), 0.0);
}

/// An emitter with a rate without end fills the fluid and stops, rather than hang the step.
#[test]
fn an_endless_emitter_rate_does_not_hang() {
    for rate in [f32::INFINITY, 1e12, f32::NAN] {
        let mut fluid = ParticleFluid::new(0.1).with_emitter(Emitter {
            origin: Vec3::ZERO,
            velocity: Vec3::Y,
            rate,
            spread: 0.0,
            radius: 0.0,
            pulse: 0.0,
        });
        fluid.max_particles = 10;
        fluid.step(1.0 / 60.0, Vec3::NEG_Y * 9.81, None, &mut []);
        assert!(fluid.positions.len() <= 10, "{rate}");
    }
}

/// A character that falls a long way lands, rather than going through the ground at the speed
/// it has reached: falling has a speed it doesn't pass, and the move is cut into pieces small
/// enough at any speed.
#[test]
fn a_character_falling_a_long_way_lands() {
    let mut sim = Sim::new();
    sim.ground();
    let faller = sim.world.spawn((Transform::from_xyz(0.0, 2000.0, 0.0), GlobalTransform::default(), CharacterController::new(1.8, 0.3)));
    let far_up = sim.world.spawn((Transform::from_xyz(50.0, 1.0e6, 0.0), GlobalTransform::default(), CharacterController::new(1.8, 0.3)));
    sim.run(45.0);
    let at = sim.at(faller);
    assert!(at.y > 0.0 && at.y < 1.5, "landed at {at}");
    let speed = sim.world.get::<CharacterController>(faller).unwrap().vertical_velocity;
    assert!(speed.abs() < 1.0, "standing, not falling at {speed}");
    let falling = sim.world.get::<super::CharacterController>(far_up).unwrap().vertical_velocity;
    assert!((falling + super::query::MAX_FALL_SPEED).abs() < 1e-3, "falls no faster than it can: {falling}");
}

/// A hinge's limits are about the way it was made, whatever ways its axes were given: a door
/// hung from a level hinge, its axis given in the door's own terms and the world's, swings no
/// further than its limits from where it started.
#[test]
fn a_hinges_limits_are_from_where_it_was_made() {
    let mut sim = Sim::new();
    // The door's own x is the world's z.
    let turned = Quat::from_rotation_y(-std::f32::consts::FRAC_PI_2);
    let door = sim.world.spawn((
        Transform { translation: Vec3::new(0.0, 1.0, 0.0), rotation: turned, scale: Vec3::ONE },
        GlobalTransform::default(),
        Collider::cuboid(Vec3::new(0.05, 0.5, 0.5)),
        RigidBody::dynamic(),
    ));
    sim.world.spawn(Joint {
        a: door,
        b: None,
        anchor_a: Vec3::new(0.0, 0.5, 0.0),
        anchor_b: Vec3::new(0.0, 1.5, 0.0),
        kind: JointKind::Hinge { axis_a: Vec3::X, axis_b: Vec3::Z, limits: Some((-0.1, 0.1)) },
    });
    // Pushed to swing, it is held within its limits.
    sim.world.get_mut::<RigidBody>(door).unwrap().angular_velocity = Vec3::Z * 3.0;
    for _ in 0..60 {
        sim.run(1.0 / 60.0);
        let swung = sim.world.get::<Transform>(door).unwrap().rotation.angle_between(turned);
        assert!(swung < 0.2, "swung {swung} past limits of 0.1");
    }
}

/// A ball dropped on a floor, with physics as a game has it.
fn dropped_ball() -> (crate::app::App, crate::ecs::Entity) {
    use crate::{app::App, physics::PhysicsPlugin};
    let mut app = App::new();
    app.add_plugins(crate::time::TimePlugin).add_plugins(crate::transform::TransformPlugin).add_plugins(PhysicsPlugin);
    app.world.resource_mut::<crate::time::Time>().set_fixed_step(Some(std::time::Duration::from_millis(16)));
    app.world.spawn((Transform::IDENTITY, Collider::cuboid(Vec3::new(10.0, 0.5, 10.0))));
    let ball = app.world.spawn((Transform::from_xyz(0.0, 5.0, 0.0), RigidBody::dynamic(), Collider::sphere(0.5)));
    (app, ball)
}

/// Gravity and the solver's passes are the settings' (`mira.PhysicsSettings`), the one place
/// they are kept: set before the first frame (a scene opened at startup), by an agent, or by
/// the game's code, the next step falls by them; and a scene captured after holds them as set.
#[test]
fn physics_falls_by_the_settings_however_they_are_set() {
    use crate::{
        physics::PhysicsSettings,
        reflect::{Scene, TypeRegistry},
    };
    let (mut app, ball) = dropped_ball();
    // Before the first frame, as a scene opened at startup sets them.
    app.world.insert_resource(PhysicsSettings { gravity: Vec3::new(0.0, -1.62, 0.0), iterations: 20 });
    for _ in 0..10 {
        app.update();
    }
    let speed = app.world.get::<RigidBody>(ball).unwrap().linear_velocity.y;
    assert!(speed > -1.0 && speed < -0.1, "falling as on the moon: {speed}");
    // The game's code sets them in a frame: captured after that frame, a scene holds them.
    app.world.resource_mut::<PhysicsSettings>().gravity = Vec3::new(0.0, -3.0, 0.0);
    app.update();
    let scene = Scene::capture(&app.world, app.world.resource::<TypeRegistry>());
    let saved = scene.resources.iter().find(|(name, _)| name == "mira.PhysicsSettings").expect("saved").1.clone();
    assert_eq!(saved.get_path("gravity.1"), Some(&crate::reflect::Value::Float(-3.0)));
}

/// Set by name with `path`, only that part changes: passes set leave gravity as it is.
#[test]
fn one_setting_is_set_by_its_path() {
    use crate::physics::PhysicsSettings;
    let (mut app, _) = dropped_ball();
    app.world.insert_resource(PhysicsSettings { gravity: Vec3::new(0.0, -1.62, 0.0), iterations: 12 });
    let answer = crate::remote::respond(&mut app, r#"{"cmd": "resource", "name": "mira.PhysicsSettings", "path": "iterations", "value": 20}"#);
    assert!(answer.contains("true"), "{answer}");
    let settings = *app.world.resource::<PhysicsSettings>();
    assert_eq!((settings.gravity.y, settings.iterations), (-1.62, 20));
    let answer = crate::remote::respond(&mut app, r#"{"cmd": "resource", "name": "mira.PhysicsSettings", "path": "nothing", "value": 1}"#);
    assert!(answer.contains("has no"), "{answer}");
}

/// Gravity past reason, passes past reason, gravity that is no number: taken as far as
/// reason goes, and nothing comes to no number.
#[test]
fn settings_past_reason_are_taken_within_it() {
    use crate::physics::{PhysicsSettings, MOST_GRAVITY, MOST_ITERATIONS};
    let taken = PhysicsSettings { gravity: Vec3::new(0.0, -1e30, 0.0), iterations: 100_000 }.within_reason();
    assert_eq!((taken.gravity.length(), taken.iterations), (MOST_GRAVITY, MOST_ITERATIONS));
    assert_eq!(PhysicsSettings { gravity: Vec3::NAN, iterations: 0 }.within_reason(), PhysicsSettings { iterations: 1, ..PhysicsSettings::default() });
    for gravity in [-1e30_f32, -f32::MAX, 1e30] {
        let (mut app, ball) = dropped_ball();
        let tumbler = app.world.spawn((Transform::from_xyz(2.0, 3.0, 0.0), RigidBody::dynamic(), Collider::cuboid(Vec3::splat(0.4))));
        app.world.insert_resource(PhysicsSettings { gravity: Vec3::new(0.0, gravity, 0.0), iterations: 64 });
        for _ in 0..5 {
            app.update();
        }
        for body in [ball, tumbler] {
            let at = app.world.get::<Transform>(body).unwrap();
            assert!(at.translation.is_finite() && at.rotation.is_finite(), "gravity {gravity}: {at:?}");
        }
    }
}

/// A voxel world's blocks, from `VoxelWorld`: a floor of blocks one high across the chunk at
/// the origin, and a wall three high at x 8 to 9.
fn blocky(sim: &mut Sim) {
    use crate::voxel::{Block, BlockRegistry, ChunkData, VoxelSettings, VoxelWorld};
    let mut registry = BlockRegistry::default();
    let stone = registry.register(Block::uniform("stone", 0));
    let mut chunk = ChunkData::default();
    for z in 0..32 {
        for x in 0..32 {
            chunk.set(glam::IVec3::new(x, 0, z), stone);
            if x == 8 {
                for y in 1..=3 {
                    chunk.set(glam::IVec3::new(x, y, z), stone);
                }
            }
        }
    }
    let mut world = VoxelWorld::default();
    world.insert_chunk(glam::IVec3::ZERO, chunk);
    sim.world.insert_resource(world);
    sim.world.insert_resource(registry);
    // Only the chunks at height 0 exist: above them is air, never loaded.
    sim.world.insert_resource(VoxelSettings { min_chunk_y: 0, max_chunk_y: 0, ..VoxelSettings::default() });
}

/// A character stands on a voxel world's blocks and is stopped by them, as by colliders,
/// without shaking against a wall of them; it falls through the air above the world's chunks,
/// and waits where the ground its viewer is bringing hasn't come yet.
#[test]
fn a_character_walks_on_blocks_and_stops_at_a_wall_of_them() {
    let mut sim = Sim::new();
    blocky(&mut sim);
    // The viewer the world streams around, at the origin: the chunk at x 32 to 64 is coming.
    sim.world.spawn((GlobalTransform::default(), crate::voxel::ChunkViewer));
    // Dropped from above the world's chunks (y 32 on is air), onto the floor (its top at 1).
    let walker = sim.world.spawn((Transform::from_xyz(2.5, 40.0, 5.0), GlobalTransform::default(), CharacterController::new(1.8, 0.3)));
    let waiting = sim.world.spawn((Transform::from_xyz(40.5, 10.0, 4.5), GlobalTransform::default(), CharacterController::new(1.8, 0.3)));
    sim.run(4.0);
    let p = sim.at(walker);
    assert!((p.y - 1.9).abs() < 0.05 && (p.x - 2.5).abs() < 1e-3, "standing on the floor of blocks, at {p}");
    assert!(sim.world.get::<CharacterController>(walker).unwrap().grounded);
    // Walking along the floor (on the seam between two rows of blocks), to the wall.
    sim.world.get_mut::<CharacterController>(walker).unwrap().desired_velocity = Vec3::X * 2.0;
    sim.run(3.0);
    let p = sim.at(walker);
    assert!(p.x < 7.72 && p.x > 7.6 && (p.y - 1.9).abs() < 0.05, "the wall of blocks stops it, at {p}");
    // Held there, not pushed back by each block of the wall it touches and walking in again.
    let mut seen = Vec::new();
    for _ in 0..30 {
        sim.run(1.0 / 60.0);
        seen.push(sim.at(walker).x);
    }
    let (least, most) = seen.iter().fold((f32::MAX, f32::MIN), |(a, b), x| (a.min(*x), b.max(*x)));
    assert!(most - least < 0.005, "still against the wall, from {least} to {most}");
    // Over a chunk being brought: held where it was, not falling through the world.
    assert!((sim.at(waiting).y - 10.0).abs() < 0.05, "waiting for the ground, at {}", sim.at(waiting));
}

/// Where no viewer brings any blocks, a character walks on colliders as if there were no voxel
/// world at all: it isn't held waiting for chunks that will never come.
#[test]
fn a_character_far_from_the_blocks_walks_on_colliders() {
    let mut sim = Sim::new();
    sim.ground();
    sim.world.insert_resource(crate::voxel::VoxelWorld::default());
    sim.world.insert_resource(crate::voxel::BlockRegistry::default());
    sim.world.insert_resource(crate::voxel::VoxelSettings::default());
    let walker = sim.world.spawn((Transform::from_xyz(3.0, 5.0, 3.0), GlobalTransform::default(), CharacterController::new(1.8, 0.3)));
    sim.run(2.0);
    assert!((sim.at(walker).y - 0.9).abs() < 0.05, "on the ground, at {}", sim.at(walker));
}

/// A character the ground came in around (buried in blocks) climbs straight out, and stands
/// on top.
#[test]
fn a_character_buried_in_blocks_climbs_out() {
    use crate::voxel::{Block, BlockRegistry, ChunkData, VoxelSettings, VoxelWorld};
    let mut sim = Sim::new();
    let mut registry = BlockRegistry::default();
    let stone = registry.register(Block::uniform("stone", 0));
    let mut chunk = ChunkData::default();
    for z in 0..32 {
        for y in 0..32 {
            for x in 0..32 {
                chunk.set(glam::IVec3::new(x, y, z), stone);
            }
        }
    }
    let mut world = VoxelWorld::default();
    world.insert_chunk(glam::IVec3::ZERO, chunk);
    sim.world.insert_resource(world);
    sim.world.insert_resource(registry);
    sim.world.insert_resource(VoxelSettings { min_chunk_y: 0, max_chunk_y: 0, ..VoxelSettings::default() });
    let buried = sim.world.spawn((Transform::from_xyz(16.5, 10.0, 16.5), GlobalTransform::default(), CharacterController::new(1.8, 0.3)));
    sim.run(2.0);
    let p = sim.at(buried);
    assert!((p.y - 32.9).abs() < 0.05 && (p.x - 16.5).abs() < 1e-3 && (p.z - 16.5).abs() < 1e-3, "on top of the blocks, at {p}");
}

/// Sliding among solid cells: a shape pushed into a block is pushed back out, onto its face
/// (and not off the edges between blocks, sideways); one too big to look at every cell it
/// covers meets none.
#[test]
fn a_shape_slides_among_solid_cells() {
    let world = PhysicsWorld::default();
    let floor = |cell: glam::IVec3| cell.y < 0;
    let ball = super::shape::Shape::sphere(0.5);
    let start = super::shape::Iso::new(Vec3::new(0.3, 2.0, 0.3), glam::Quat::IDENTITY);
    let (at, ground) = world.slide_among(&ball, start, Vec3::NEG_Y * 3.0, None, |_| false, &floor);
    assert!((at.y - 0.5).abs() < 0.02 && ground.is_some_and(|up| up.y > 0.99), "resting on the cells' top, at {at}, {ground:?}");
    assert!((at.x - 0.3).abs() < 0.01 && (at.z - 0.3).abs() < 0.01, "not pushed sideways by the edges between cells, at {at}");
    // No cells: falls the whole way.
    let (free, _) = world.slide_among(&ball, start, Vec3::NEG_Y * 3.0, None, |_| false, &|_| false);
    assert!((free.y + 1.0).abs() < 1e-4);
    // Too big to look at each cell: met as if there were none, rather than stalling.
    let huge = super::shape::Shape::sphere(20.0);
    let (through, _) = world.slide_among(&huge, start, Vec3::NEG_Y, None, |_| false, &floor);
    assert!((through.y - 1.0).abs() < 1e-4, "{through}");
}

/// A character walks up any step no higher than its own, however slowly it goes and however
/// round it is, and up none that is higher, nor up what is too steep to stand on.
#[test]
fn a_character_walks_up_a_step_at_any_pace() {
    let climbs = |step: f32, speed: f32, steep: Option<f32>| {
        let mut sim = Sim::new();
        sim.ground();
        let place = match steep {
            Some(angle) => Transform::from_xyz(0.0, 0.0, 3.0).with_rotation(Quat::from_rotation_x(-angle)),
            None => Transform::from_xyz(0.0, step - 2.0, 3.0),
        };
        sim.world.spawn((place, GlobalTransform(place.matrix()), Collider::cuboid(Vec3::new(4.0, 2.0, 2.0))));
        let walker = sim.world.spawn((Transform::from_xyz(0.0, 0.9, 0.0), GlobalTransform::default(), CharacterController { desired_velocity: Vec3::Z * speed, ..CharacterController::new(1.8, 0.35) }));
        sim.run(0.8 / speed + 0.6 / speed);
        sim.at(walker)
    };
    for speed in [0.4, 1.5, 5.0] {
        for step in [0.08, 0.2, 0.28] {
            let on = climbs(step, speed, None);
            assert!((on.y - 0.9 - step).abs() < 0.02 && on.z > 1.3, "a step of {step} at {speed}: {on}");
        }
        let on = climbs(0.5, speed, None);
        assert!(on.y < 1.0 && on.z < 0.7, "a step higher than its own, at {speed}: {on}");
        let on = climbs(0.0, speed, Some(0.35));
        assert!(on.y < 1.0, "up a wall that leans, at {speed}: {on}");
    }
}

/// Only one that walks is put up onto a step. One that falls close by an edge, on its way toward
/// it, falls past as it would if it were not a step's height below.
#[test]
fn a_character_falling_past_an_edge_is_not_taken_up_onto_it() {
    let mut sim = Sim::new();
    sim.ground();
    let place = Transform::from_xyz(0.0, 3.0, -10.0);
    sim.world.spawn((place, GlobalTransform(place.matrix()), Collider::cuboid(Vec3::new(3.0, 3.0, 10.0))));
    for (above, out) in [(0.1, 0.36), (1.0, 0.44), (3.0, 0.52)] {
        let faller = sim.world.spawn((Transform::from_xyz(0.0, 6.9 + above, out), GlobalTransform::default(), CharacterController { desired_velocity: Vec3::Z * -0.3, ..CharacterController::new(1.8, 0.35) }));
        sim.run(3.0);
        assert!((sim.at(faller).y - 0.9).abs() < 0.02, "from {above} above it: {}", sim.at(faller));
    }
}

/// Two in the very same place, as when one is copied there, have no way between them to be
/// pushed. They go apart over the ground, and not into it.
#[test]
fn characters_in_one_place_come_apart_on_the_ground() {
    let mut sim = Sim::new();
    sim.ground();
    let one = |sim: &mut Sim, x: f32| sim.world.spawn((Transform::from_xyz(x, 0.9, 0.0), GlobalTransform::default(), Collider::capsule(1.8, 0.3), RigidBody::animated(), CharacterController::new(1.8, 0.3)));
    let all = [one(&mut sim, 0.0), one(&mut sim, 0.0), one(&mut sim, 0.0)];
    for _ in 0..120 {
        sim.run(1.0 / 60.0);
        for each in all {
            assert!((sim.at(each).y - 0.9).abs() < 0.02, "{}", sim.at(each));
        }
    }
    for (a, b) in [(0, 1), (1, 2), (0, 2)] {
        let apart = sim.at(all[a]).distance(sim.at(all[b]));
        assert!(apart > 0.58 && apart < 3.0, "{apart}");
    }
}

/// One under another entity, as what is in a prefab is, walks in the world and not in that one's
/// own space; and one the game moves is where it is seen to be, to what it meets.
#[test]
fn characters_and_what_the_game_moves_are_in_the_world_wherever_they_hang() {
    use crate::{app::App, time::{Time, TimePlugin}, transform::{Parent, TransformPlugin}};
    let mut app = App::new();
    app.add_plugins(TimePlugin).add_plugins(TransformPlugin).add_plugins(super::PhysicsPlugin);
    app.world.resource_mut::<Time>().set_fixed_step(Some(std::time::Duration::from_secs_f64(1.0 / 60.0)));
    app.world.spawn((Transform::IDENTITY, Collider::ground()));
    app.world.spawn((Transform::from_xyz(10.0, 1.0, -3.0), Collider::cuboid(Vec3::new(4.0, 1.0, 0.5))));
    let group = app.world.spawn(Transform::from_xyz(10.0, 0.0, 0.0).with_rotation(Quat::from_rotation_y(2.0)));
    let walker = app.world.spawn((Transform::from_xyz(0.0, 0.9, 0.0), Parent(group), CharacterController { desired_velocity: Vec3::Z * -1.5, ..CharacterController::new(1.8, 0.3) }));
    // One with nothing to say where it is is as good as none.
    let nowhere = app.world.spawn(());
    let other = app.world.spawn((Transform::from_xyz(-5.0, 0.9, 0.0), Parent(nowhere), CharacterController { desired_velocity: Vec3::X, ..CharacterController::new(1.8, 0.3) }));
    let group = app.world.spawn(Transform::from_xyz(0.0, 0.0, 20.0).with_rotation(Quat::from_rotation_y(2.0)));
    let pusher = app.world.spawn((Transform::from_xyz(0.0, 0.5, 0.0), Parent(group), Collider::cuboid(Vec3::splat(0.5)), RigidBody::animated()));
    let turned = Quat::from_rotation_y(2.0);
    let crate_at = Vec3::new(0.0, 0.0, 20.0) + turned * Vec3::X * 2.0 + Vec3::Y * 0.5;
    let pushed = app.world.spawn((Transform::from_translation(crate_at).with_rotation(turned), Collider::cuboid(Vec3::splat(0.5)), RigidBody::dynamic()));
    for _ in 0..180 {
        app.world.get_mut::<Transform>(pusher).unwrap().translation.x += 0.01;
        app.update();
    }
    let at = |entity| app.world.get::<GlobalTransform>(entity).unwrap().translation();
    assert!(at(walker).distance(Vec3::new(10.0, 0.9, -2.2)) < 0.02, "by the wall: {}", at(walker));
    assert!((at(other).x - -2.0).abs() < 0.05, "{}", at(other));
    let gone = turned.inverse() * (at(pushed) - crate_at);
    assert!((gone.x - 0.8).abs() < 0.1 && gone.z.abs() < 0.05, "the crate was pushed by {gone}");
}

/// Two things that touch in more ways than one, as a box does in the corner of a level that is one
/// mesh, each remember what held them there, and not what held them another way.
#[test]
fn a_box_in_the_corner_of_a_mesh_lies_still() {
    let mut sim = Sim::new();
    let v = Vec3::new;
    let corners = vec![v(0.0, 0.0, -9.0), v(0.0, 0.0, 9.0), v(9.0, 0.0, 9.0), v(9.0, 0.0, -9.0), v(0.0, 9.0, -9.0), v(0.0, 9.0, 9.0)];
    let mesh = super::TriMesh::new(corners, vec![[0, 1, 2], [0, 2, 3], [0, 4, 5], [0, 5, 1]]);
    sim.world.spawn((Transform::IDENTITY, GlobalTransform::default(), Collider::new(super::Shape::TriMesh(std::sync::Arc::new(mesh)))));
    let there = sim.world.spawn((Transform::from_xyz(0.5, 0.5, 0.0), GlobalTransform::default(), RigidBody::dynamic(), Collider::cuboid(Vec3::splat(0.5))));
    let (mut most, mut quickest) = (0.0f32, 0.0f32);
    for _ in 0..300 {
        sim.run(1.0 / 60.0);
        most = most.max(sim.world.get::<Transform>(there).unwrap().translation.distance(v(0.5, 0.5, 0.0)));
        quickest = quickest.max(sim.world.get::<RigidBody>(there).unwrap().linear_velocity.length());
    }
    println!("it went {most} m, {quickest} m/s");
    assert!(most < 0.01 && quickest < 0.02, "it went {most} m, {quickest} m/s");
}

// ---- Sockets, motors, and what is joined.

/// An arm in a shoulder: a rod hung from a body that is held still, by a socket whose cone is
/// `swing` about straight down, and whose twist is within `twist`.
fn shoulder(sim: &mut Sim, swing: f32, twist: (f32, f32)) -> (Entity, Entity) {
    let chest = sim.body(Vec3::new(0.0, 3.0, 0.0), Collider::cuboid(Vec3::splat(0.2)), RigidBody::dynamic().with_mass(0.0));
    sim.world.get_mut::<RigidBody>(chest).unwrap().kind = BodyKind::Kinematic;
    let arm = sim.body(Vec3::new(0.0, 2.5, 0.0), Collider::capsule(0.6, 0.05), RigidBody::dynamic().with_mass(2.0));
    sim.world.spawn(Joint {
        a: chest,
        b: Some(arm),
        anchor_a: Vec3::new(0.0, -0.2, 0.0),
        anchor_b: Vec3::new(0.0, 0.3, 0.0),
        kind: JointKind::Socket { axis_a: Vec3::NEG_Y, axis_b: Vec3::NEG_Y, swing, twist },
    });
    (chest, arm)
}

#[test]
fn a_socket_keeps_what_hangs_from_it_within_its_cone() {
    let mut sim = Sim::new();
    let (_, arm) = shoulder(&mut sim, 0.5, (-0.3, 0.3));
    // Flung out sideways, it swings up no further than its cone.
    let flung = &mut *sim.world.get_mut::<RigidBody>(arm).unwrap();
    (flung.angular_velocity, flung.linear_velocity) = (Vec3::Z * 8.0, Vec3::X * 2.4);
    let mut most = 0.0f32;
    for _ in 0..180 {
        sim.run(1.0 / 60.0);
        let t = sim.world.get::<Transform>(arm).unwrap();
        most = most.max((t.rotation * Vec3::NEG_Y).angle_between(Vec3::NEG_Y));
        let top = t.translation + t.rotation * Vec3::new(0.0, 0.3, 0.0);
        assert!(top.distance(Vec3::new(0.0, 2.8, 0.0)) < 0.02, "it stays in its socket, at {top}");
    }
    assert!(most > 0.4 && most < 0.56, "it swung {most} of a cone of 0.5");
}

#[test]
fn a_socket_keeps_a_twist_within_its_range() {
    let mut sim = Sim::new();
    let (_, arm) = shoulder(&mut sim, 0.5, (-0.3, 0.3));
    sim.world.get_mut::<RigidBody>(arm).unwrap().angular_velocity = Vec3::Y * 10.0;
    let mut most = 0.0f32;
    for _ in 0..120 {
        sim.run(1.0 / 60.0);
        let turn = sim.world.get::<Transform>(arm).unwrap().rotation;
        let (axis, angle) = turn.to_axis_angle();
        let twist = axis.dot(Vec3::Y) * angle;
        most = most.max(twist.abs());
    }
    assert!(most > 0.25 && most < 0.36, "it twisted {most} of a range of 0.3");
}

#[test]
fn a_socket_lets_what_it_holds_swing_freely_inside_its_cone() {
    let mut sim = Sim::new();
    let (_, arm) = shoulder(&mut sim, 1.2, (-0.3, 0.3));
    // Let go from out to one side, it swings to the other as a pendulum does.
    let out = Quat::from_rotation_z(0.6);
    let t = &mut *sim.world.get_mut::<Transform>(arm).unwrap();
    t.rotation = out;
    t.translation = Vec3::new(0.0, 2.8, 0.0) + out * Vec3::new(0.0, -0.3, 0.0);
    let mut other = 0.0f32;
    for _ in 0..60 {
        sim.run(1.0 / 60.0);
        let down = sim.world.get::<Transform>(arm).unwrap().rotation * Vec3::NEG_Y;
        other = other.max(-down.x);
    }
    assert!(other > 0.4, "it swung over to the other side, as far as {other}");
}

#[test]
fn two_bodies_joined_to_each_other_pass_through_each_other() {
    let mut sim = Sim::new();
    sim.ground();
    // Two boxes, one in the other, joined: they are left as they are and fall together.
    let a = sim.body(Vec3::new(0.0, 2.0, 0.0), Collider::cuboid(Vec3::splat(0.3)), RigidBody::dynamic());
    let b = sim.body(Vec3::new(0.2, 2.0, 0.0), Collider::cuboid(Vec3::splat(0.3)), RigidBody::dynamic());
    sim.world.spawn(Joint { a, b: Some(b), anchor_a: Vec3::ZERO, anchor_b: Vec3::new(-0.2, 0.0, 0.0), kind: JointKind::Fixed });
    sim.run(0.2);
    let apart = sim.at(b) - sim.at(a);
    assert!((apart - Vec3::new(0.2, 0.0, 0.0)).length() < 0.02, "they stayed as they were joined: {apart}");
    let up = sim.world.get::<RigidBody>(a).unwrap().angular_velocity;
    assert!(up.length() < 0.05, "and nothing turned them: {up}");
}

#[test]
fn a_motor_turns_a_joint_toward_where_it_is_told_and_no_harder_than_it_can() {
    let mut sim = Sim::new();
    let (chest, arm) = shoulder(&mut sim, 3.0, (-3.0, 3.0));
    let target = Quat::from_rotation_z(1.0);
    let joint = sim.world.storage::<Joint>().unwrap().entities()[0];
    // Strong enough to hold a two kilo arm, 0.3 m from its socket, out to one side.
    sim.world.insert(joint, super::JointMotor { target, strength: 20.0, quickness: 8.0 });
    sim.run(2.0);
    let turn = sim.world.get::<Transform>(arm).unwrap().rotation;
    let held = sim.world.get::<Transform>(chest).unwrap().rotation.inverse() * turn;
    assert!(held.angle_between(target) < 0.08, "it held the arm out, {} from where it was told", held.angle_between(target));
    // Too weak to, it can't.
    sim.world.insert(joint, super::JointMotor { target, strength: 1.0, quickness: 8.0 });
    sim.run(3.0);
    let turn = sim.world.get::<Transform>(arm).unwrap().rotation;
    assert!((turn * Vec3::NEG_Y).angle_between(Vec3::NEG_Y) < 0.35, "a weak one let it hang: {}", (turn * Vec3::NEG_Y).angle_between(Vec3::NEG_Y));
}

#[test]
fn bodies_joined_to_each_other_sleep_together_once_they_are_still() {
    let mut sim = Sim::new();
    sim.ground();
    let a = sim.body(Vec3::new(0.0, 0.25, 0.0), Collider::cuboid(Vec3::splat(0.25)), RigidBody::dynamic());
    let b = sim.body(Vec3::new(0.7, 0.25, 0.0), Collider::cuboid(Vec3::splat(0.25)), RigidBody::dynamic());
    sim.world.spawn(Joint { a, b: Some(b), anchor_a: Vec3::new(0.35, 0.0, 0.0), anchor_b: Vec3::new(-0.35, 0.0, 0.0), kind: JointKind::Ball });
    sim.run(3.0);
    let asleep = |e| sim.world.get::<RigidBody>(e).unwrap().is_sleeping();
    assert!(asleep(a) && asleep(b), "both lie asleep");
    // One pushed, both wake, as they are one thing.
    sim.world.get_mut::<RigidBody>(b).unwrap().apply_impulse(Vec3::Y * 3.0);
    sim.run(1.0 / 60.0);
    assert!(!sim.world.get::<RigidBody>(a).unwrap().is_sleeping(), "the other woke with it");
}

/// What lies asleep on the ground and is woken by a weight coming down on it keeps the ground
/// under it: it is not pushed down into it that step, unheld, to sleep again lower down. (It
/// was: a sleeper woken by a touch was given no contact with what it lay on that step, and the
/// board went 2.4 cm down, through its thickness.)
#[test]
fn what_is_woken_by_a_weight_landing_on_it_is_held_by_the_ground() {
    let mut sim = Sim::new();
    sim.ground();
    let board = sim.body(Vec3::new(0.0, 0.0125, 0.0), Collider::cuboid(Vec3::new(0.4, 0.0125, 0.4)), RigidBody::dynamic());
    sim.run(2.0);
    assert!(sim.world.get::<RigidBody>(board).unwrap().is_sleeping(), "the board lies still and sleeps");
    let rest = sim.at(board).y;
    let weight = sim.body(Vec3::new(0.0, 0.25 + 0.025 + 0.02, 0.0), Collider::cuboid(Vec3::splat(0.25)), RigidBody::dynamic().with_mass(50.0));
    let mut lowest = rest;
    for _ in 0..120 {
        sim.run(1.0 / 60.0);
        lowest = lowest.min(sim.at(board).y);
    }
    // Pressed into the ground a little, as anything the weight lands on is: no more than the
    // 5 mm overlap that contacts leave be.
    assert!(lowest > rest - 0.005, "the board was pushed from {rest} down to {lowest}");
    assert!(sim.at(weight).y > 0.25 + 0.025 - 0.01, "the weight rests on the board: {}", sim.at(weight).y);
}

/// A crate dropped on a sleeping stack wakes the stack together: no crate in it is pushed down
/// into the one below (to 5 mm), and a stack beside it that nothing touched sleeps on.
#[test]
fn a_weight_on_a_sleeping_stack_wakes_the_stack_together() {
    let mut sim = Sim::new();
    sim.ground();
    let half = 0.25;
    let stack = |sim: &mut Sim, x: f32| -> Vec<Entity> {
        (0..3).map(|i| sim.body(Vec3::new(x, half + i as f32 * (2.0 * half + 0.002) + 0.002, 0.0), Collider::cuboid(Vec3::splat(half)), RigidBody::dynamic())).collect()
    };
    let hit = stack(&mut sim, 0.0);
    let apart = stack(&mut sim, 5.0);
    sim.run(3.0);
    for &c in hit.iter().chain(&apart) {
        assert!(sim.world.get::<RigidBody>(c).unwrap().is_sleeping(), "the stacks settle and sleep");
    }
    let rest: Vec<f32> = hit.iter().map(|&c| sim.at(c).y).collect();
    let beside: Vec<Vec3> = apart.iter().map(|&c| sim.at(c)).collect();
    let top = rest[2] + half;
    sim.body(Vec3::new(0.0, top + 0.2 + 0.05, 0.0), Collider::cuboid(Vec3::splat(0.2)), RigidBody::dynamic().with_mass(40.0));
    let mut lowest = rest.clone();
    for _ in 0..120 {
        sim.run(1.0 / 60.0);
        for (low, &c) in lowest.iter_mut().zip(&hit) {
            *low = low.min(sim.at(c).y);
        }
    }
    for (i, (low, rest)) in lowest.iter().zip(&rest).enumerate() {
        assert!(*low > rest - 0.005, "crate {i} was pushed from {rest} down to {low}");
    }
    for (c, was) in apart.iter().zip(&beside) {
        assert!(sim.world.get::<RigidBody>(*c).unwrap().is_sleeping(), "the stack nothing touched woke");
        assert_eq!(sim.at(*c), *was, "the stack nothing touched moved");
    }
}

