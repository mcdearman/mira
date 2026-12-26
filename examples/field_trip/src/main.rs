//! Field Trip: a school bus, a very large flag, and every police car in the county.
//!
//! ```text
//! cargo run --release -p field_trip
//! ```
//!
//! Everything here is made by the code when it starts. See `docs/FIELD_TRIP.md`.

mod hud;
mod land;
mod overlay;
mod specs;

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|word| word == "hud") {
        return hud::view(&args[1..]);
    }
    Ok(())
}
