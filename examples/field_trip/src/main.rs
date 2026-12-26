//! Field Trip: a school bus, a very large flag, and every police car in the county.
//!
//! ```text
//! cargo run --release -p field_trip
//! ```
//!
//! Everything here is made by the code when it starts. See `docs/FIELD_TRIP.md`.

mod land;
mod models;
mod specs;

fn main() {
    let mut args = std::env::args().skip(1);
    if args.next().as_deref() == Some("models") {
        models::view::run(args);
    }
}
