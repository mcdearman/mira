//! Field Trip: a school bus, a very large flag, and every police car in the county.
//!
//! ```text
//! cargo run --release -p field_trip
//! ```
//!
//! Everything here is made by the code when it starts. See `docs/FIELD_TRIP.md`.

mod land;
mod sound;
mod specs;

fn main() -> anyhow::Result<()> {
    let words: Vec<String> = std::env::args().skip(1).collect();
    if let [word, folder] = words.as_slice() {
        if word == "sounds" {
            return sound::measure::write_all(folder.as_ref());
        }
    }
    Ok(())
}
