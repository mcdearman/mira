//! Parallax: a museum's glass case on a hillside, a gold mask in it, and the ship behind its door.
//!
//! ```text
//! cargo run --release -p parallax
//! ```
//!
//! Everything here is made by the code when it starts: hills, stones, skies, cloth, brass, the
//! traveller and every sound. See `docs/PARALLAX.md`.

// Meshes, bones and sounds are worked out by index, two or three lists at once.
#![allow(clippy::needless_range_loop, clippy::type_complexity, clippy::too_many_arguments)]

mod camera;
mod case;
mod cost;
mod country;
mod crag;
mod door;
mod fingers;
mod flight;
mod game;
mod globe;
mod grass;
mod hall;
mod hud;
mod land;
mod mask;
mod motion;
mod pieces;
mod quality;
mod shapes;
mod sound;
mod study;
mod strew;
mod stuff;
mod swim;
mod textures;
mod tour;
mod traveller;
mod wading;
mod worlds;

use std::time::Duration;

use mira::{
    noise,
    prelude::*,
    render::{Gpu, Multisampling, RayTracingSettings, ScreenTracing, Screenshot, Sparing},
};

use quality::Quality;

/// Whether this is a phone, whose graphics have less to give, and which has fingers and no keys.
const PHONE: bool = cfg!(any(target_os = "android", target_os = "ios"));

/// Whether all has been made, and the game is being played.
pub fn playing(world: &World) -> bool {
    world.contains_resource::<game::Game>()
}

/// How long the processor worked at the last frame, in seconds, what it waited for left out.
pub fn work(world: &World) -> f32 {
    cost::work(world)
}

/// Plays the game, or does what the words ask of it: see `docs/PARALLAX.md`. `also` has the app
/// before it is run, for what the system it runs on wants of it.
pub fn run(args: Vec<String>, also: impl FnOnce(&mut App)) -> anyhow::Result<()> {
    // Nothing is shown until what is being made is there.
    noise::leave_cores(0);
    let word = |i: usize| args.get(i).map(String::as_str);
    let mut choice = worlds::Choice { world: 0, late: false, seed: 7 };
    let tour = match word(0) {
        Some("tour") => {
            let (folder, part) = (word(1).unwrap_or("pictures"), word(2).unwrap_or("case"));
            std::fs::create_dir_all(folder)?;
            choice = tour::first(part);
            Some(tour::Tour::pictures(folder.into(), part))
        }
        Some("film") => {
            let folder = word(1).unwrap_or("film");
            std::fs::create_dir_all(folder)?;
            Some(tour::Tour::film(folder.into()))
        }
        Some("act") => {
            let folder = word(1).unwrap_or("act");
            std::fs::create_dir_all(folder)?;
            choice = tour::first(word(2).unwrap_or("walk"));
            Some(tour::Tour::acts(folder.into(), word(2).unwrap_or("walk")))
        }
        Some("watch") => {
            let folder = word(1).unwrap_or("watch");
            std::fs::create_dir_all(folder)?;
            Some(tour::Tour::watch(folder.into(), word(2).unwrap_or("hall")))
        }
        Some("gait") => return Ok(study::write(word(1).unwrap_or("gait.txt").as_ref())?),
        Some("shores") => {
            study::shores(tour::first(word(1).unwrap_or("kharis")), word(2).and_then(|w| w.parse().ok()).unwrap_or(1.0));
            return Ok(());
        }
        Some("bench") if word(1) == Some("water") => {
            choice = tour::first("kharis");
            Some(tour::Tour::bench_water())
        }
        Some("bench") => Some(tour::Tour::bench()),
        Some("bench-phone") => {
            choice = tour::first(word(1).unwrap_or("ansa"));
            Some(tour::Tour::bench_phone())
        }
        Some("at") => {
            // Any world, by its name or by a number for one on no chart.
            choice = match word(1).unwrap_or("downs") {
                name if name.parse::<u32>().is_ok() => worlds::Choice { world: 3, late: word(2) == Some("late"), seed: name.parse()? },
                name => {
                    let named = tour::first(name);
                    worlds::Choice { late: named.late || word(2) == Some("late"), ..named }
                }
            };
            None
        }
        Some(other) => anyhow::bail!("don't know {other}: try no words at all, or `at kharis`, `tour <folder> <part>`, `film <folder>`, `bench`"),
        None => None,
    };
    let number = |name: &str, or: u32| std::env::var(name).ok().and_then(|v| v.parse().ok()).unwrap_or(or);
    let size = (number("PARALLAX_WIDTH", 1440), number("PARALLAX_HEIGHT", 810));
    let quality = Quality::here();
    quality.settle();
    let mut time = Time::default();
    let plays = tour.is_none();
    if let Some(step) = tour.as_ref().and_then(|t| t.even()) {
        time.set_fixed_step(Some(Duration::from_secs_f32(step)));
    }
    let mut app = App::new();
    app.insert_resource(WindowSettings { title: "Parallax".into(), width: size.0, height: size.1, vsync: plays, ..Default::default() })
        .insert_resource(Environment::clear_sky(Vec3::Y))
        .insert_resource(if quality.tracing { ScreenTracing::all() } else { ScreenTracing::default() })
        // Its rays know only one of the two spaces.
        .insert_resource(RayTracingSettings { enabled: false, ..Default::default() })
        .insert_resource(Multisampling(false))
        .insert_resource(Sparing { shaders: quality.spare, window: quality.window })
        .insert_resource(quality)
        .insert_resource(ShadowSettings { resolution: quality.shadows.0, max_distance: quality.shadows.1, first_split: 7.0, far_frames: 4, ..Default::default() })
        .insert_resource(case::passage())
        .insert_resource(hud::Words { waiting: Some("Making the hills, the ship and the sounds".into()), ..Default::default() })
        .insert_resource(game::Making::begin(choice, quality.detail, tour))
        .add_plugins(DefaultPlugins)
        .add_plugins(grass::plugin)
        .add_plugins(hud::plugin)
        .insert_resource(time)
        .insert_resource(PostProcess { exposure: 0.0, render_scale: quality.scale, ..Default::default() })
        .add_systems(Stage::Startup, shaders)
        .add_systems(Stage::Update, window)
        .add_systems(Stage::Update, game::make)
        .init_resource::<cost::Cost>()
        .add_systems(Stage::Prepare, cost::note)
        .add_systems(Stage::Update, game::play);
    // Fingers can be tried at a desk, with the mouse for one.
    if PHONE || std::env::var_os("PARALLAX_FINGERS").is_some() {
        app.insert_resource(fingers::Fingers::default());
        app.world.resource_mut::<Touches>().mouse_too = !PHONE;
    }
    also(&mut app);
    app.run()
}

fn all_shaders() -> impl Iterator<Item = (&'static str, &'static str)> {
    hall::SHADERS.into_iter().chain(worlds::SHADERS).chain(traveller::SHADERS).chain(mask::SHADERS)
}

fn shaders(mut gpu: ResMut<Gpu>) {
    for (name, text) in all_shaders() {
        gpu.shaders.add_text(name, text);
    }
}

/// The mouse is taken when the game is ready, or by a click, and let go with Escape, which leaves when pressed again.
fn window(window: Res<Window>, keys: Res<ButtonInput<KeyCode>>, buttons: Res<ButtonInput<MouseButton>>, mut focus: EventReader<WindowFocused>, mut exit: EventWriter<AppExit>, mut shot: ResMut<Screenshot>, time: Res<Time>, words: Res<hud::Words>, fingers: Option<Res<fingers::Fingers>>, mut ready: Local<bool>) {
    if fingers.is_some() {
        return;
    }
    if !*ready && words.waiting.is_none() {
        *ready = true;
        window.set_cursor_grabbed(true);
    }
    if keys.just_pressed(KeyCode::Escape) {
        if window.cursor_grabbed() {
            window.set_cursor_grabbed(false);
        } else {
            exit.send(AppExit);
        }
    }
    if buttons.just_pressed(MouseButton::Left) && !window.cursor_grabbed() {
        window.set_cursor_grabbed(true);
    }
    if focus.read().any(|f| !f.0) && window.cursor_grabbed() {
        window.set_cursor_grabbed(false);
    }
    if keys.just_pressed(KeyCode::F2) {
        shot.request(format!("parallax-{}.png", time.frame_count()));
    }
}

#[cfg(test)]
mod tests {
    use mira::render::ShaderLibrary;
    use wgpu::naga::{front::wgsl::parse_str, valid::{Capabilities, ValidationFlags, Validator}};

    /// One that isn't is drawn as something plain, with no more than a line in the log. A name that
    /// the engine comes to use for a function of its own is enough.
    #[test]
    fn every_shader_goes_together_with_the_engines() {
        let mut library = ShaderLibrary::engine();
        for (name, text) in super::all_shaders() {
            library.add_text(name, text);
        }
        for (name, _) in super::all_shaders() {
            let source = format!("{}\n#import {name}\n", include_str!("../../../src/render/mesh.wgsl"));
            for also in [&["SURFACE"][..], &["SURFACE", "SPARE"]] {
                let whole = library.compose(&source, also).unwrap_or_else(|mistake| panic!("{name}: {mistake}"));
                let module = parse_str(&whole).unwrap_or_else(|wrong| panic!("{name}:\n{}", wrong.emit_to_string(&whole)));
                if let Err(wrong) = Validator::new(ValidationFlags::all(), Capabilities::all()).validate(&module) {
                    panic!("{name}:\n{}", wrong.emit_to_string(&whole));
                }
            }
        }
    }
}
