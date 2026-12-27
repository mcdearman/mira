//! Field Trip: a school bus, a very large flag, and every police car in the county.
//!
//! ```text
//! cargo run --release -p field_trip
//! ```
//!
//! Everything here is made by the code when it starts. See `docs/FIELD_TRIP.md`.

mod camera;
mod chase;
mod flag;
mod game;
mod hud;
mod land;
mod models;
mod overlay;
mod pilot;
mod police;
mod heave;
mod powers;
mod show;
mod sound;
mod specs;
mod tour;
mod vehicle;
mod world;

use mira::{
    physics::PhysicsPlugin,
    prelude::*,
    render::{Multisampling, RayTracingSettings, Screenshot},
};

fn main() -> anyhow::Result<()> {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).init();
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        // For looking at a part by itself.
        Some("models") => {
            models::view::run(args.into_iter().skip(1));
            return Ok(());
        }
        Some("hud") => return hud::view(&args[1..]),
        Some("land") => return world::view::still(&args[1..]),
        Some("land-run") => return world::view::run(&args[1..]),
        Some("sounds") => return sound::measure::write_all(args.get(1).map_or("sounds", String::as_str).as_ref()),
        None | Some("tour" | "film" | "bench") => {}
        Some(other) => anyhow::bail!("don't know {other}: try no words at all, or see docs/FIELD_TRIP.md"),
    }
    let tour = tour::Tour::from_words(&args)?;
    let number = |name: &str, or: u32| std::env::var(name).ok().and_then(|v| v.parse().ok()).unwrap_or(or);
    let mut app = App::new();
    app.insert_resource(WindowSettings { title: "Field Trip".into(), width: number("WIDE", 1440), height: number("TALL", 810), vsync: tour.is_none(), ..Default::default() })
        .insert_resource(RayTracingSettings { enabled: false, ..Default::default() })
        .insert_resource(Multisampling(false))
        .insert_resource(game::Game::new(tour.is_some()));
    app.add_plugins(DefaultPlugins).insert_resource(FixedTime::from_hz(vehicle::STEPS));
    app.world.resource_mut::<FixedTime>().max_steps = 12;
    world::light(&mut app);
    app.add_plugins(chase::before).add_plugins(PhysicsPlugin).add_plugins(chase::after);
    // The camera says where the world is wanted, so it comes before the world is put there.
    app.insert_resource(chase::Chase::new(1, 0)).add_plugins(game::plugin).add_plugins(show::plugin).add_plugins(game::last).add_plugins(world::plugin).add_plugins(sound::plugin).add_plugins(hud::plugin);
    app.add_systems(Stage::Startup, |mut commands: Commands| {
        commands.spawn((Transform::from_xyz(0.0, 60.0, 0.0), Camera { fov_y: 1.0, near: 0.2, ..Default::default() }, AudioListener));
    });
    app.add_systems(Stage::Update, |keys: Res<ButtonInput<KeyCode>>, time: Res<Time>, mut shot: ResMut<Screenshot>| {
        if keys.just_pressed(KeyCode::F2) {
            // An app that was opened by its icon runs in the root of the disk, where it may not write.
            let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(std::path::PathBuf::from);
            let folder = home.map(|home| home.join("Pictures")).filter(|folder| folder.is_dir()).unwrap_or_default();
            let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |since| since.as_secs());
            shot.request(folder.join(format!("Field Trip {now}-{}.png", time.frame_count())));
        }
    });
    if let Some(tour) = tour {
        app.insert_resource(tour).add_systems(Stage::First, tour::conduct);
    }
    app.run()
}
