//! Field Trip: a school bus, a very large flag, and every police car in the county.
//!
//! ```text
//! cargo run --release -p field_trip
//! ```
//!
//! Everything here is made by the code when it starts. See `docs/FIELD_TRIP.md`.

mod chase;
mod hud;
mod land;
mod models;
mod overlay;
mod pilot;
mod police;
mod sound;
mod specs;
mod vehicle;
mod world;

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        // For looking at a part by itself.
        Some("models") => models::view::run(args.into_iter().skip(1)),
        Some("hud") => return hud::view(&args[1..]),
        Some("land") => return world::view::still(&args[1..]),
        Some("land-run") => return world::view::run(&args[1..]),
        Some("sounds") => return sound::measure::write_all(args.get(1).map_or("sounds", String::as_str).as_ref()),
        _ => {}
    }
    Ok(())
}
