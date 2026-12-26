//! Field Trip: a school bus, a very large flag, and every police car in the county.
//!
//! ```text
//! cargo run --release -p field_trip
//! ```
//!
//! Everything here is made by the code when it starts. See `docs/FIELD_TRIP.md`.

mod land;
mod specs;
mod world;

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        // For looking at the land by itself.
        Some("land") => world::view::still(&args[1..]),
        Some("land-run") => world::view::run(&args[1..]),
        _ => Ok(()),
    }
}
