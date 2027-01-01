//! A scene run with no window, no graphics card and no assets, on the simulation clock: a
//! ball slides at 2 m/s for ten seconds at 240 ticks a second, and its position is read out
//! for each frame of a 24 fps shot, without anything being drawn.
//!
//! ```sh
//! cargo run --example headless_clock
//! ```
//!
//! See `docs/SIMULATION_CLOCK.md`.

use mira::{
    app::App,
    glam::Vec3,
    physics::{Collider, PhysicsPlugin, PhysicsSettings, RigidBody},
    sim::{sampled_transform, FrameRate, SimClock},
    time::TimePlugin,
    transform::{Interpolate, Transform, TransformPlugin},
};

fn main() {
    let mut app = App::new();
    app.add_plugins(TimePlugin).add_plugins(TransformPlugin).add_plugins(PhysicsPlugin);
    app.set_tick_rate(240);
    app.insert_resource(PhysicsSettings { gravity: Vec3::ZERO, ..Default::default() });
    let mut body = RigidBody::dynamic().with_velocity(Vec3::new(2.0, 0.0, 0.0));
    body.linear_damping = 0.0;
    let ball = app.world.spawn((Transform::IDENTITY, body, Collider::sphere(0.25), Interpolate::default()));

    let shot = FrameRate::new(24, 1);
    println!("frame,tick,seconds,x");
    for frame in 0..240 {
        let sample = app.world.resource::<SimClock>().sample_frame(frame, shot);
        app.run_to_tick(sample.tick);
        let x = sampled_transform(&app.world, ball, sample).map_or(f32::NAN, |t| t.translation.x);
        if frame % 24 == 0 {
            let seconds = app.world.resource::<SimClock>().seconds_at(sample.tick);
            println!("{frame},{},{seconds},{x}", sample.tick);
        }
    }
    app.run_to_tick(2400);
    let clock = app.world.resource::<SimClock>();
    let x = app.world.get::<Transform>(ball).unwrap().translation.x;
    println!("end: tick {} at {} s, x = {x} m (expected 20)", clock.tick(), clock.seconds());
}
