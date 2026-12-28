//! Physics Yard: every kind of physics Mira has, in one yard, all at once. Flags, a curtain and a
//! sheet in a gusty wind; a crate on a swing, a chain, two crates tied together; a jelly, balls
//! and a cushion; people who are knocked down and get up; glass, crates and a brick wall that
//! break; barrels that go off; a campfire and a chimney smoking; and a car to drive into it all.
//!
//! ```text
//! cargo run --release -p physics_yard
//! cargo run --release -p physics_yard -- --tour
//! cargo run --release -p physics_yard -- --tour --frames clip
//! ```
//!
//! See `docs/PHYSICS_YARD.md`.

// On Windows, no console beside the game.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod hud;
mod look;
mod play;
mod tour;
mod yard;

#[cfg(test)]
mod tests;

use std::time::Duration;

use mira::{
    physics::PhysicsPlugin,
    prelude::*,
    render::{RayTracingSettings, ShadowSettings},
};
use mira_ui::UiPlugin;

/// Whether the yard is being toured, so the tour drops what it drops. A resource.
#[derive(Clone, Copy, Debug)]
pub struct Toured(pub bool);

/// Puts the yard down, and the player in it where there is one.
pub fn set_up(world: &mut World) {
    let toured = world.get_resource::<Toured>().is_some_and(|t| t.0);
    let yard = yard::build(world, !toured);
    world.insert_resource(yard);
    if !toured {
        play::begin(world);
    }
}

/// The physics and the yard's own systems: what the game and the tests both have.
pub fn yard_plugins(app: &mut App) {
    app.insert_resource(FixedTime::from_hz(60.0)).add_plugins(PhysicsPlugin).add_plugins(yard::plugin);
    app.add_systems(Stage::PreUpdate, tour::conduct);
}

fn main() -> anyhow::Result<()> {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).init();
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Some(word) = args.iter().find(|a| a.starts_with("--") && !["--tour", "--frames", "--pictures", "--fps"].contains(&a.as_str())) {
        anyhow::bail!("don't know {word}: try no words at all, or --tour, --tour --frames <folder>, --tour --pictures <folder> (see docs/PHYSICS_YARD.md)");
    }
    let tour = tour::Tour::from_words(&args)?;
    let number = |name: &str, or: u32| std::env::var(name).ok().and_then(|v| v.parse().ok()).unwrap_or(or);
    let mut app = App::new();
    app.insert_resource(WindowSettings { title: "Physics Yard".into(), width: number("WIDE", 1440), height: number("TALL", 810), vsync: tour.is_none(), ..Default::default() })
        .insert_resource(RayTracingSettings { enabled: false, ..Default::default() })
        .insert_resource(Multisampling(false))
        .insert_resource(ShadowSettings { resolution: 2048, max_distance: 90.0, first_split: 8.0, ..Default::default() })
        .insert_resource(Toured(tour.is_some()))
        .insert_resource(hud::Words::default());
    app.add_plugins(DefaultPlugins);
    yard_plugins(&mut app);
    app.add_plugins(UiPlugin::new(hud::Hud::default).sync(hud::read));
    app.add_systems(Stage::Startup, |world: &mut World| {
        let eye = Transform::from_xyz(3.0, 2.4, 34.0).looking_at(Vec3::new(0.0, 1.0, 0.0), Vec3::Y);
        world.spawn((eye, Camera { fov_y: 62f32.to_radians(), near: 0.1, ..Default::default() }, AudioListener, Name::new("Camera")));
        set_up(world);
    });
    match tour {
        Some(tour) => {
            app.world.resource_mut::<Time>().set_fixed_step(Some(Duration::from_micros(1)));
            app.insert_resource(tour);
        }
        None => {
            app.add_plugins(play::plugin);
        }
    }
    app.run()
}
