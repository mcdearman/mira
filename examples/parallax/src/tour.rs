//! The tour: the demo playing itself, for pictures, films and frame rates. It asks for the
//! same things the keys do, walks where they would, and stops to take photographs.
//!
//! `parallax tour <folder>` takes the pictures, `parallax film <folder>` saves every frame of
//! one walk, and `parallax bench` says how long frames take in each place.

use std::path::PathBuf;

use mira::{
    glam::{Vec2, Vec3},
    prelude::*,
    render::{Screenshot, Space},
};

use crate::{
    game::{Asked, Game},
    quality::Quality,
    worlds::Choice,
};

/// One thing after another.
#[derive(Clone, Debug)]
pub enum Do {
    /// Go on foot to a place, straight there.
    Walk(f32, f32),
    Run(f32, f32),
    /// Turn the camera: which way, in degrees from +z toward +x, and up.
    Look(f32, f32),
    Wait(f32),
    /// To the desk, choose, and go; it is done when the ship has set down.
    Travel(Choice),
    /// The same, and stop part of the way.
    Depart(Choice),
    Arrive,
    /// A photograph from a place, toward another; how wide in degrees.
    Photo(&'static str, Vec3, Vec3, Space, f32),
    /// One from where the game's own camera is.
    Snap(&'static str),
    /// One of rock, from so many metres before the face of it, so many degrees wide.
    Rock(&'static str, f32, f32),
    /// The camera carried from one view to another, each from a place toward one, in so many
    /// frames: to look for what moves that should not.
    Pan([Vec3; 2], [Vec3; 2], Space, u32),
    /// Goes a way over the ground, in degrees from +z toward +x or nowhere, for so many seconds;
    /// running or not, jumping at the start or not, and rising or sinking on the pack.
    Go(Option<f32>, bool, bool, f32, f32),
    /// Is stood out of doors at a place, by metres from where the ship first came down, however far
    /// off, facing a way in degrees; it is done when the country there has been made.
    Stand(f32, f32, f32),
    /// The same anywhere on the planet: the side of it, how far over that in kilometres, and which
    /// way in degrees.
    Spot(u8, f64, f64, f32),
    /// A photograph from beside the traveller, toward something else beside them: both by how far
    /// off, and how high over the ground or the water there.
    Near(&'static str, Vec3, Vec3, f32),
    /// Lets the pack go out in the air.
    Drop,
    /// Calls the ship.
    Call,
    /// Has the desk choose the space over the next place, or its ground.
    Aloft(bool),
    /// Hangs the ship over a spot: the side of the planet, how far over that and how high in kilometres, and which
    /// way it is turned in degrees; it is done when all that is seen from there has been made.
    Hang(u8, f64, f64, f64, f32),
    /// Flies the ship for so many seconds: right, up and ahead, and in a hurry or not; the camera looks where
    /// it did.
    Fly(Vec3, bool, f32),
    /// The view of whoever flies the ship: which way they look in degrees, round and up.
    Helm(&'static str, f32, f32),
    /// To the monitor, or away from it, looking so many degrees round and up.
    ToHelm(bool, f32, f32),
    /// Writes down where the traveller is.
    Tell(&'static str),
    /// Is put down in the hall, at a place and facing a way in degrees.
    Put(Vec3, f32),
    /// From now on the camera stands off from the traveller by so much, however they turn.
    Beside(Vec3),
    /// Measures frames for some seconds.
    Measure(&'static str, f32),
    /// Draws the scene at a part of the window's size, as the game does where it is slow.
    Scale(f32),
}

pub struct Tour {
    steps: std::collections::VecDeque<Do>,
    kind: Kind,
    /// Seconds into the step, or frames into a photograph.
    t: f32,
    frames: u32,
    shot: u32,
    started: Option<std::time::Instant>,
    /// How long each frame being measured took, in seconds.
    took: Vec<f32>,
    since: std::time::Instant,
    /// How many frames a picture is given to settle.
    settle: u32,
    watching: bool,
    beside: Option<Vec3>,
    /// Nothing is filmed before the camera is put beside the traveller.
    acting: bool,
}

enum Kind {
    Pictures(PathBuf),
    Film(PathBuf),
    Bench,
}

const DOWNS: Choice = Choice { world: 0, late: false, seed: 7 };
const DOWNS_LATE: Choice = Choice { late: true, ..DOWNS };
const KHARIS: Choice = Choice { world: 1, ..DOWNS };
const KHARIS_LATE: Choice = Choice { late: true, ..KHARIS };
const ANSA: Choice = Choice { world: 2, ..DOWNS };
const ANSA_LATE: Choice = Choice { late: true, ..ANSA };
const SOMEWHERE: Choice = Choice { world: 3, late: false, seed: 2718 };

/// Where to begin for a set of steps.
pub fn first(name: &str) -> Choice {
    match name.trim_start_matches("rock-").trim_start_matches("window-").trim_start_matches("far-").trim_start_matches("space-").trim_start_matches("down-").trim_start_matches("at-").trim_start_matches("land-").trim_start_matches("dash-").trim_end_matches("-stand").trim_end_matches("-wade").trim_end_matches("-swim").trim_end_matches("-plunge").trim_end_matches("-hover").trim_end_matches("-pools").trim_end_matches("-lake").trim_end_matches("-coast").trim_end_matches("-pond") {
        "downs-late" => DOWNS_LATE,
        "kharis" => KHARIS,
        "kharis-late" => KHARIS_LATE,
        "ansa" => ANSA,
        "ansa-late" => ANSA_LATE,
        "uncharted" => SOMEWHERE,
        _ => DOWNS,
    }
}

/// Hung so many kilometres over a spot, turned by so many degrees. `PARALLAX_OVER=side,x,y` picks another.
fn over(high: f64, way: f32) -> Do {
    let at: Vec<f64> = std::env::var("PARALLAX_OVER").map(|at| at.split(',').filter_map(|x| x.parse().ok()).collect()).unwrap_or_default();
    match at[..] {
        [side, x, y] => Do::Hang(side as u8, x, y, high, way),
        _ => Do::Hang(0, 60.0, 40.0, high, way),
    }
}

fn v(x: f32, y: f32, z: f32) -> Vec3 {
    Vec3::new(x, y, z)
}

impl Tour {
    fn new(kind: Kind, steps: Vec<Do>) -> Self {
        Self { steps: steps.into(), kind, t: 0.0, frames: 0, shot: 0, started: None, took: vec![], since: std::time::Instant::now(), settle: std::env::var("PARALLAX_SETTLE").ok().and_then(|v| v.parse().ok()).unwrap_or(26), watching: false, beside: None, acting: false }
    }

    /// The pictures of one part of the tour.
    pub fn pictures(folder: PathBuf, part: &str) -> Self {
        use Do::*;
        use Space::*;
        let world = |name: &'static str, near: &'static str| vec![Walk(1.0, 5.2), Walk(1.2, 6.0), Wait(1.0), Photo(name, v(3.5, 1.75, -7.2), v(0.3, 1.35, 3.0), Outside, 52.0), Look(8.0, 1.0), Wait(1.0), Snap(near)];
        let rock = |far: &'static str, near: &'static str, close: &'static str| vec![Wait(0.3), Rock(far, 120.0, 50.0), Rock(near, 38.0, 60.0), Rock(close, 5.0, 60.0)];
        let steps = match part {
            "case" => vec![
                Wait(0.3),
                Photo("case", v(3.1, 1.6, -6.2), v(-0.4, 1.2, 1.0), Outside, 50.0),
                Photo("case-front", v(-3.4, 1.5, 4.8), v(0.2, 1.1, -1.4), Outside, 46.0),
            ],
            "mask" => {
                // Its middle, and pictures from outside the glass and from within it.
                let m = v(0.0, 1.55, -0.62);
                vec![
                    Wait(0.3),
                    Photo("mask-front", v(0.0, 1.62, 1.75), m, Outside, 17.0),
                    Photo("mask-face", v(0.05, 1.63, 0.0), v(0.0, 1.655, -0.56), Outside, 30.0),
                    Photo("mask-face-aside", v(-0.42, 1.66, -0.10), v(0.0, 1.64, -0.6), Outside, 30.0),
                    Photo("mask-three-quarter", v(-1.25, 1.66, 1.15), m, Outside, 18.0),
                    Photo("mask-side", v(-2.5, 1.62, -0.6), m, Outside, 18.0),
                    Photo("mask-back", v(0.35, 1.68, -2.95), m, Outside, 18.0),
                    Photo("mask-case", v(1.5, 1.62, 3.3), v(0.0, 1.2, -0.7), Outside, 44.0),
                ]
            }
            "door" => vec![
                Walk(0.7, 2.4),
                Wait(2.2),
                Photo("door", v(2.5, 1.62, 5.6), v(-0.25, 1.15, -1.0), Outside, 50.0),
                Photo("door-aside", v(4.6, 1.5, 1.7), v(-0.3, 1.15, -0.9), Outside, 48.0),
                Walk(0.0, 0.4),
                Walk(0.0, -1.4),
                Look(180.0, -2.0),
                Wait(0.6),
                Snap("threshold"),
                Photo("from-within", v(0.2, 1.62, -3.3), v(0.0, 1.35, 1.0), Room, 66.0),
            ],
            "hall" => vec![
                Walk(0.7, 2.4),
                Wait(1.6),
                Walk(0.0, 0.4),
                Walk(0.0, -5.2),
                Look(180.0, 3.0),
                Wait(1.0),
                Photo("hall", v(1.35, 2.05, -3.6), v(-0.6, 3.1, -19.5), Room, 70.0),
                Walk(0.0, -12.9),
                Wait(1.2),
                Photo("desk", v(1.75, 1.95, -10.9), v(-0.35, 1.5, -15.4), Room, 58.0),
                Photo("gallery", v(-9.0, 7.0, -30.2), v(2.5, 2.4, -13.0), Room, 66.0),
                Photo("shelves", v(-10.4, 1.7, -14.2), v(-15.0, 1.9, -20.4), Room, 60.0),
            ],
            "voyage" => vec![Walk(0.7, 2.4), Wait(1.6), Walk(0.0, 0.4), Walk(0.0, -12.9), Depart(KHARIS), Wait(8.3), Photo("under-way", v(1.6, 1.75, -9.7), v(-0.2, 2.3, -17.0), Room, 64.0), Photo("under-way-door", v(-0.5, 1.7, -6.0), v(0.0, 1.35, 1.0), Room, 52.0), Arrive, Walk(0.0, -6.0), Walk(0.0, -2.0), Wait(1.5), Look(0.0, 0.0), Wait(0.8), Snap("arrived")],
            "traveller" => vec![Walk(1.9, 5.4), Wait(1.0), Photo("standing", v(2.9, 1.5, 3.0), v(1.85, 1.05, 5.5), Outside, 42.0), Walk(-1.0, 4.9), Photo("walking", v(-0.7, 1.35, 2.2), v(-1.0, 0.95, 4.9), Outside, 46.0), Run(-7.0, 5.0), Photo("running", v(-6.9, 1.2, 1.4), v(-7.0, 0.95, 5.0), Outside, 46.0)],
            "downs" => world("downs", "downs-near"),
            "downs-late" => world("downs-late", "downs-late-near"),
            "kharis" => world("kharis", "kharis-near"),
            "kharis-late" => world("kharis-late", "kharis-late-near"),
            "ansa" => world("ansa", "ansa-near"),
            "ansa-late" => world("ansa-late", "ansa-late-near"),
            "rock-downs-late" => rock("rock-downs-late-far", "rock-downs-late", "rock-downs-late-close"),
            "rock-kharis" => rock("rock-kharis-far", "rock-kharis", "rock-kharis-close"),
            "rock-kharis-late" => rock("rock-kharis-late-far", "rock-kharis-late", "rock-kharis-late-close"),
            "rock-ansa" => rock("rock-ansa-far", "rock-ansa", "rock-ansa-close"),
            "rock-ansa-late" => rock("rock-ansa-late-far", "rock-ansa-late", "rock-ansa-late-close"),
            "rock-uncharted" => rock("rock-uncharted-far", "rock-uncharted", "rock-uncharted-close"),
            "uncharted" => world("uncharted", "uncharted-near"),
            "stair" => vec![
                Walk(0.7, 2.4),
                Wait(1.6),
                Walk(0.0, 0.4),
                Walk(0.0, -5.2),
                Photo("stair", v(3.2, 1.9, -8.6), v(11.2, 2.7, -14.6), Room, 62.0),
                Photo("stair-under", v(9.2, 1.75, -9.7), v(13.6, 3.1, -19.5), Room, 62.0),
                Photo("lookout-from-below", v(3.5, 1.9, -12.5), v(11.2, 5.6, -30.0), Room, 50.0),
                Photo("lookout", v(8.0, 6.45, -27.6), v(11.5, 5.9, -31.0), Room, 72.0),
                Photo("lookout-view", v(10.3, 6.4, -29.9), v(13.8, 5.7, -33.3), Room, 70.0),
                Photo("lookout-back", v(11.9, 6.3, -31.5), v(0.0, 4.2, -18.0), Room, 72.0),
            ],
            // From the lookout as the ship goes, on the way, and as it comes in.
            "voyage-window" => {
                let from = |name| Photo(name, v(10.2, 6.5, -29.7), v(13.6, 6.2, -33.1), Room, 84.0);
                vec![Put(v(11.2, 4.75, -30.9), 150.0), Wait(0.6), Depart(KHARIS), Wait(2.6), from("leaving"), Wait(3.0), from("on-the-way"), Arrive, Wait(0.5), from("come-in")]
            }
            // From the lookout, whichever world it is: out, up, down, back over the hall, and as it
            // looks from the deck and from the air. The traveller stands in it.
            name if name.starts_with("window") => {
                let eye = v(10.3, 6.4, -29.9);
                let far = |to: Vec3| eye + to * 5.0;
                vec![
                    Put(v(11.2, 4.75, -30.9), 150.0),
                    Wait(0.6),
                    Photo("window-out", eye, far(v(0.7, -0.12, -0.7)), Room, 72.0),
                    Photo("window-up", v(10.9, 5.6, -30.2), v(11.6, 9.0, -30.9), Room, 84.0),
                    Photo("window-down", v(11.6, 6.6, -31.1), v(13.6, 4.4, -33.1), Room, 78.0),
                    Photo("window-left", v(10.9, 6.3, -30.4), v(16.0, 6.6, -27.4), Room, 78.0),
                    Photo("window-back", v(11.9, 6.0, -31.5), v(6.0, 8.6, -25.6), Room, 84.0),
                    Photo("window-hall", v(8.0, 6.45, -27.6), v(11.5, 5.9, -31.0), Room, 72.0),
                    Photo("window-deck", v(3.5, 1.9, -12.5), v(11.2, 5.6, -30.0), Room, 50.0),
                    Photo("window-coat", v(10.5, 5.1, -29.6), v(11.2, 6.1, -30.9), Room, 70.0),
                ]
            }
            // The traveller's coat and gear, from close by.
            "coat" => vec![
                Walk(1.9, 5.4),
                Wait(1.0),
                Photo("coat-back", v(1.5, 1.2, 4.1), v(1.9, 1.02, 5.4), Outside, 44.0),
                Photo("coat-low", v(2.5, 0.35, 4.5), v(1.9, 1.05, 5.4), Outside, 60.0),
                Photo("coat-side", v(3.2, 1.2, 5.3), v(1.9, 1.02, 5.4), Outside, 44.0),
                Photo("coat-front", v(2.1, 1.3, 6.8), v(1.9, 1.05, 5.4), Outside, 44.0),
                Run(-7.0, 5.0),
                Photo("coat-run", v(-5.6, 0.8, 3.7), v(-7.0, 1.0, 5.0), Outside, 50.0),
            ],
            // Water: pools and a lake on Kharis, a coast on the Downs, a cold pond on Ansa.
            "kharis-pools" => vec![
                Stand(1.2, 8.2, 20.0),
                Near("pools", v(-1.6, 1.6, -1.5), v(3.0, 0.0, 6.5), 55.0),
                Near("pools-low", v(1.4, 0.55, 1.4), v(4.4, 0.0, 6.0), 50.0),
                Near("pools-edge", v(0.8, 1.3, 1.2), v(1.8, 0.0, 2.9), 50.0),
            ],
            "kharis-stand" => vec![
                Stand(2.3, 10.4, 20.0),
                Go(Some(10.0), false, false, 0.0, 1.0),
                Wait(1.5),
                Near("stand", v(1.1, 0.75, -1.2), v(0.0, 0.1, 0.0), 45.0),
                Near("stand-low", v(-1.2, 0.35, 0.9), v(0.0, 0.12, 0.0), 45.0),
            ],
            "kharis-lake" => vec![
                Stand(18.0, 63.0, 10.0),
                Near("lake", v(-1.5, 1.6, -2.0), v(2.0, 0.6, 14.0), 55.0),
                Near("lake-down", v(0.6, 1.6, 6.0), v(1.8, 0.0, 8.0), 55.0),
                Near("lake-shore", v(-1.0, 1.4, 2.4), v(-3.0, 0.0, 6.5), 50.0),
            ],
            "downs-coast" => vec![
                Stand(-898.7, 6333.0, -8.0),
                Near("coast", v(4.0, 2.2, -9.0), v(-6.0, 1.0, 25.0), 55.0),
                Near("coast-along", v(2.0, 1.6, -1.0), v(-14.0, 0.0, 7.0), 55.0),
                Near("coast-out", v(0.0, 1.7, 3.0), v(4.0, 0.6, 30.0), 60.0),
            ],
            "ansa-late-pond" => vec![
                Stand(6612.5, -9567.8, 145.0),
                Near("pond", v(-2.0, 1.7, 2.6), v(3.0, 0.0, -7.0), 55.0),
                Near("pond-near", v(1.0, 1.4, -1.0), v(2.2, 0.0, -3.4), 50.0),
            ],
            // Far off, on other sides of the planet: from where one stands, and from the air.
            name if name.starts_with("far") => {
                let look = |names: [&'static str; 3]| [Near(names[0], v(0.0, 1.7, -4.0), v(3.0, 1.6, 20.0), 60.0), Near(names[1], v(0.0, 1.7, 4.0), v(-6.0, 1.0, -20.0), 60.0), Near(names[2], v(0.0, 260.0, 0.0), v(300.0, 120.0, 900.0), 60.0)];
                let mut steps = vec![];
                for (spot, names) in [(Spot(4, 812.0, -433.0, 40.0), ["far-a", "far-a-back", "far-a-high"]), (Spot(1, -1405.0, 220.0, 200.0), ["far-b", "far-b-back", "far-b-high"]), (Spot(5, 95.0, 1710.0, 120.0), ["far-c", "far-c-back", "far-c-high"])] {
                    steps.push(spot);
                    steps.extend(look(names));
                }
                steps
            }
            // From space, and on the way down.
            name if name.starts_with("space") => vec![
                over( 1100.0, 0.0),
                Helm("space", 0.0, -24.0),
                Helm("space-aside", 70.0, -14.0),
                Photo("space-lookout", v(10.3, 6.4, -29.9), v(13.8, 5.7, -33.3), Room, 72.0),
                Hang(0, 60.0, 40.0, 420.0, 30.0),
                Photo("space-monitor", crate::hall::monitor() + v(-1.5, 0.35, 0.9), crate::hall::monitor() - Vec3::Y * 0.12, Room, 50.0),
            ],
            name if name.starts_with("down") => vec![
                over( 240.0, 0.0),
                Helm("down-240km", 0.0, -30.0),
                over( 45.0, 0.0),
                Helm("down-45km", 0.0, -24.0),
                over( 11.0, 0.0),
                Helm("down-11km", 0.0, -18.0),
                over( 4.0, 0.0),
                Helm("down-4km", 0.0, -14.0),
                over( 1.9, 0.0),
                Helm("down-1900m", 0.0, -13.0),
                over( 0.9, 0.0),
                Helm("down-900m", 0.0, -12.0),
            ],
            name if name.starts_with("at-") => std::env::var("PARALLAX_HIGH").unwrap_or("2".into()).split(',').zip(["at-a", "at-b", "at-c", "at-d"]).flat_map(|(high, name)| [over(high.parse().unwrap(), 0.0), Helm(name, 0.0, -18.0)]).collect(),
            // By the desk to the space over a world, out of the door there, and in again.
            "out-in-space" => vec![
                Aloft(true),
                Travel(KHARIS),
                Snap("orbit-hall"),
                Photo("orbit-door", v(0.0, 1.9, -6.0), v(0.0, 1.5, 4.0), Room, 60.0),
                Put(v(0.0, crate::case::SILL, -5.0), 0.0),
                Wait(0.1),
                Go(Some(0.0), false, false, 0.0, 6.0),
                Tell("walked out"),
                Snap("orbit-out"),
                Go(Some(0.0), true, false, 0.5, 9.0),
                Tell("flew off"),
                Snap("orbit-off"),
                Go(Some(0.0), true, false, 0.0, 12.0),
                Tell("at the end of the line"),
                Go(Some(180.0), true, false, 0.0, 10.0),
                Tell("back"),
                Snap("orbit-back"),
            ],
            // What was got wrong once: far off from a ship left hanging, called from too high up, and
            // stones and water high over the round of the planet.
            "mended" => vec![
                over(0.3, 0.0),
                Put(v(0.0, crate::case::SILL, -5.0), 0.0),
                Go(Some(0.0), false, false, 0.0, 6.0),
                Tell("out of the ship as it hangs"),
                Go(Some(0.0), true, false, 0.6, 60.0),
                Tell("a minute off from it"),
                Call,
                Wait(1.0),
                Tell("called too high up"),
                Snap("mended-off"),
            ],
            // Down from high up to the ground, by the keys, and off again.
            name if name.starts_with("land-") => vec![
                over(3.0, 0.0),
                Fly(v(0.0, -1.0, 0.25), true, 14.0),
                Helm("land-going", 0.0, -13.0),
                Fly(v(0.0, -1.0, 0.0), true, 30.0),
                Helm("land-down", 0.0, -9.0),
                Photo("land-lookout", v(10.3, 6.4, -29.9), v(13.8, 5.7, -33.3), Room, 72.0),
                Photo("land-hall", v(1.2, 1.9, -9.0), v(0.0, 1.5, 4.0), Room, 60.0),
                Fly(v(0.0, 1.0, 0.0), false, 4.0),
                Helm("land-off", 0.0, -12.0),
            ],
            // The ship called to where one is, and the ground beyond where the frame has hopped.
            "called" => vec![
                Stand(1210.0, -940.0, 70.0),
                Snap("alone"),
                Call,
                Wait(0.5),
                Snap("called"),
                Near("called-from", v(4.5, 1.7, 3.5), v(0.0, 1.0, 0.0), 55.0),
                Near("called-sun", v(-5.0, 1.7, -4.0), v(4.0, 1.0, 4.0), 60.0),
            ],
            // In at the door and out again, at a walk, at a run and flying, straight and aslant.
            "in-and-out" => {
                let mut steps = vec![];
                for (name, x, z, run, fly) in [("walked in", 0.0f32, 7.0f32, false, false), ("walked in from the left", -5.0, 4.0, false, false), ("walked in from the right", 5.0, 4.0, false, false), ("ran in", 1.0, 14.0, true, false), ("ran in from the left", -10.0, 6.0, true, false), ("ran in from the right", 10.0, 7.0, true, false), ("flew in", 0.0, 40.0, true, true), ("flew in from the left", -24.0, 26.0, true, true), ("flew in from the right", 24.0, 24.0, true, true)] {
                    let way = (-x).atan2(-z).to_degrees();
                    let far = Vec2::new(x, z).length();
                    steps.push(Stand(x, z, way));
                    if fly {
                        steps.extend([Go(None, false, true, 1.0, 0.8), Go(Some(way), true, false, 0.0, far / 13.0 + 1.3)]);
                    } else {
                        steps.push(Go(Some(way), run, false, 0.0, far / if run { 4.2 } else { 1.5 } + 1.2));
                    }
                    steps.push(Tell(name));
                }
                for (name, z, run, fly) in [("walked out", -4.0, false, false), ("ran out", -6.8, true, false), ("flew out", -6.8, true, true)] {
                    steps.push(Put(v(0.0, crate::case::SILL, z), 0.0));
                    steps.push(Wait(0.1));
                    if fly {
                        steps.push(Go(None, false, true, 1.0, 0.5));
                    }
                    steps.extend([Go(Some(0.0), run, false, 0.0, if run { 3.0 } else { 5.0 }), Tell(name)]);
                }
                steps
            }
            // At full speed over the country, and in at the door.
            name if name.starts_with("dash") => vec![
                Walk(1.9, 5.4),
                Go(None, false, true, 1.0, 2.0),
                Go(Some(30.0), true, false, 0.3, 14.0),
                Snap("dash-away"),
                Go(Some(30.0), true, false, 0.0, 45.0),
                Snap("dash-far"),
                Go(Some(30.0), false, false, -1.0, 40.0),
                Snap("dash-down"),
            ],
            "flight" => vec![
                Walk(1.9, 5.4),
                Beside(v(3.4, 0.4, 2.6)),
                Go(None, false, true, 1.0, 1.4),
                Snap("hover"),
                Go(Some(60.0), true, false, 0.0, 1.6),
                Snap("dash"),
                Beside(v(-2.2, 0.3, -2.6)),
                Snap("dash-behind"),
            ],
            other => {
                eprintln!("no part of the tour is called {other}");
                vec![]
            }
        };
        Self::new(Kind::Pictures(folder), steps)
    }

    /// One walk, every frame of it: round the case, in at the door, to the desk.
    pub fn film(folder: PathBuf) -> Self {
        use Do::*;
        Self::new(Kind::Film(folder), vec![Wait(0.4), Walk(1.4, 4.6), Look(188.0, 0.0), Walk(0.1, 2.0), Look(180.0, 2.0), Walk(0.0, 0.2), Walk(0.0, -6.0), Look(172.0, 9.0), Walk(0.0, -11.4), Wait(1.5)])
    }

    /// The traveller from the side, doing one thing after another.
    pub fn acts(folder: PathBuf, part: &str) -> Self {
        use Do::*;
        let steps = match part {
            "walk" => vec![Walk(-3.0, 5.0), Beside(v(0.0, 0.0, 4.2)), Go(None, false, false, 0.0, 0.5), Go(Some(90.0), false, false, 0.0, 2.6), Go(None, false, false, 0.0, 1.0), Go(Some(-90.0), false, false, 0.0, 1.6)],
            "run" => vec![Walk(-3.0, 5.0), Beside(v(0.0, 0.0, 4.6)), Go(Some(90.0), true, false, 0.0, 2.2), Go(Some(90.0), true, true, 0.0, 1.2), Go(None, false, false, 0.0, 1.2)],
            "fly" => vec![Walk(-3.0, 5.0), Beside(v(1.6, 0.4, 5.2)), Go(None, false, true, 1.0, 1.6), Go(Some(90.0), true, false, 0.0, 1.8), Go(None, false, false, 0.0, 1.2), Go(None, false, false, -1.0, 2.6)],
            // The ship flown down from high up, as whoever is at the monitor sees it.
            name if name.starts_with("land-") => vec![
                over(34.0, 0.0),
                ToHelm(true, 0.0, -20.0),
                Fly(v(0.0, -1.0, 0.8), true, 17.0),
                Fly(v(0.0, -1.0, 0.2), false, 7.0),
            ],
            // Through the pools, and out into the lake.
            "kharis-wade" => vec![Stand(2.0, 9.7, 20.0), Beside(v(2.4, 0.9, -2.6)), Go(Some(20.0), false, false, 0.0, 2.6), Go(Some(20.0), true, false, 0.0, 1.2), Go(None, false, false, 0.0, 1.0)],
            "kharis-lake-wade" => vec![Stand(18.0, 71.0, 10.0), Beside(v(-2.8, 1.1, 1.2)), Go(Some(10.0), false, false, 0.0, 3.2), Go(None, false, false, 0.0, 1.0)],
            "kharis-hover" => vec![Stand(18.0, 76.0, 10.0), Go(None, false, true, 1.0, 0.9), Beside(v(-3.4, 1.7, -3.0)), Go(None, false, false, 0.0, 1.4), Go(Some(100.0), false, false, -0.4, 1.6)],
            // In from the beach, and swimming; still; and down into the sea from above.
            "downs-coast-swim" => vec![Stand(-898.7, 6351.0, -8.0), Go(Some(-8.0), false, false, 0.0, 5.0), Beside(v(-3.0, 0.6, 1.8)), Go(Some(-8.0), false, false, 0.0, 4.0), Go(None, false, false, 0.0, 2.4)],
            "downs-coast-plunge" => vec![Stand(-898.7, 6362.0, -8.0), Go(None, false, true, 1.0, 1.2), Beside(v(-4.2, 0.2, 1.8)), Go(None, false, false, 0.0, 0.2), Do::Drop, Go(None, false, false, 0.0, 3.4)],
            _ => vec![Walk(0.7, 2.4), Wait(1.6), Walk(0.0, 0.4), Walk(0.0, -5.2), Walk(3.6, -7.6), Walk(9.0, -10.6), Walk(10.35, -12.35), Beside(v(-3.4, 0.9, 1.2)), Walk(11.45, -14.1), Walk(12.2, -16.1)],
        };
        Self { acting: !part.starts_with("land-"), ..Self::new(Kind::Film(folder), steps) }
    }

    /// Films a slow move of the camera, or none, past one part of a place.
    pub fn watch(folder: PathBuf, part: &str) -> Self {
        use Do::*;
        use Space::*;
        let (at, to) = match part {
            "floor" => (v(1.2, 1.7, -6.4), v(0.4, 0.0, -10.5)),
            "stairs" => (v(9.0, 1.7, -8.0), v(13.5, 2.0, -14.0)),
            "outside" => (v(3.5, 1.75, 7.2), v(0.3, 1.0, -3.0)),
            _ => (v(-3.0, 1.7, -7.5), v(-12.0, 2.6, -13.0)),
        };
        let space = if part == "outside" { Outside } else { Room };
        let by = v(0.28, 0.0, 0.1);
        // Settling, still, and then moving.
        let within = if part == "outside" { vec![] } else { vec![Walk(0.7, 2.4), Wait(1.2), Walk(0.0, 0.4), Walk(0.0, -5.2)] };
        let film = Self::new(Kind::Film(folder), within.into_iter().chain([Pan([at, at], [to, to], space, 40), Pan([at, at + by], [to, to + by], space, 28)]).collect());
        Self { watching: true, ..film }
    }

    /// How long frames take with water before one, and with one's back to it.
    pub fn bench_water() -> Self {
        use Do::*;
        let steps = vec![Stand(18.0, 63.0, 190.0), Look(190.0, -4.0), Wait(1.0), Measure("Kharis, back to the lake", 6.0), Look(10.0, -8.0), Measure("Kharis, the lake", 6.0), Look(10.0, -35.0), Measure("Kharis, down into the water", 6.0), Walk(18.4, 66.0), Look(10.0, -20.0), Measure("Kharis, just stirred", 6.0)];
        Self::new(Kind::Bench, steps)
    }

    /// The dear places, for what a phone can draw: by the case, in the air, and the hall.
    pub fn bench_phone() -> Self {
        use Do::*;
        let steps = vec![
            Wait(0.5),
            Look(30.0, 0.0),
            Measure("by the case", 5.0),
            Go(None, false, true, 1.0, 2.0),
            Go(Some(30.0), true, false, 0.3, 14.0),
            Measure("in the air", 5.0),
            Put(Vec3::new(0.0, 0.17, -5.2), 180.0),
            Wait(0.3),
            Measure("the hall", 5.0),
            Put(crate::hall::PLATFORM, 128.0),
            Wait(2.0),
            Measure("by the monitor", 5.0),
        ];
        Self::new(Kind::Bench, steps)
    }

    pub fn bench() -> Self {
        use Do::*;
        Self::new(
            Kind::Bench,
            vec![
                Wait(3.0),
                Measure("the Downs, outside", 6.0),
                Scale(0.5),
                Measure("the Downs, outside", 4.0),
                Scale(1.0),
                Walk(0.7, 2.4),
                Wait(1.6),
                Measure("before the open door", 5.0),
                Scale(0.5),
                Measure("before the open door", 4.0),
                Scale(1.0),
                Walk(0.0, 0.4),
                Walk(0.0, -5.2),
                Look(180.0, 3.0),
                Measure("the hall", 6.0),
                Scale(0.5),
                Measure("the hall", 4.0),
                Scale(1.0),
                Put(v(9.9, 4.75, -29.4), 135.0),
                Wait(0.6),
                Measure("the lookout", 5.0),
                Put(v(0.0, 0.17, -5.2), 180.0),
                Wait(0.3),
                Walk(0.0, -12.9),
                Travel(KHARIS),
                Walk(0.0, -5.0),
                Walk(0.0, 0.5),
                Walk(0.6, 5.0),
                Look(10.0, 0.0),
                Measure("Kharis, outside", 6.0),
                Scale(0.5),
                Measure("Kharis, outside", 4.0),
                Scale(1.0),
                Measure("Kharis, outside", 4.0),
                Stand(18.0, 63.0, 190.0),
                Look(190.0, -4.0),
                Wait(1.0),
                Measure("Kharis, back to the lake", 5.0),
                Look(10.0, -8.0),
                Measure("Kharis, the lake", 5.0),
                Walk(18.4, 66.0),
                Look(10.0, -20.0),
                Measure("Kharis, the lake just stirred", 5.0),
                over(1100.0, 0.0),
                ToHelm(true, 0.0, -24.0),
                Wait(1.0),
                Measure("over Kharis, 1100 km up", 5.0),
                over(20.0, 0.0),
                ToHelm(true, 0.0, -20.0),
                Wait(1.0),
                Measure("over Kharis, 20 km up", 5.0),
                Fly(v(0.0, -1.0, 0.6), true, 12.0),
                Measure("over Kharis, coming down", 5.0),
                ToHelm(false, 95.0, -4.0),
                Wait(1.0),
                Measure("the hall, by the monitor", 5.0),
            ],
        )
    }

    /// Whether every frame is to last the same, whatever the clock says.
    pub fn even(&self) -> Option<f32> {
        match self.kind {
            Kind::Pictures(_) => Some(1.0 / 30.0),
            Kind::Film(_) => Some(1.0 / 24.0),
            Kind::Bench => None,
        }
    }

    fn done(&mut self) {
        log::info!("{:?} took {} frames and {:.1?}", self.steps.front(), self.frames, self.since.elapsed());
        self.since = std::time::Instant::now();
        self.steps.pop_front();
        (self.t, self.frames) = (0.0, 0);
    }

    /// Takes a frame. Gives false when there is nothing more to do.
    pub fn lead(&mut self, world: &mut World, game: &mut Game, dt: f32) -> bool {
        // Between photographs there is no need to see every moment.
        let moments = match self.kind {
            Kind::Film(_) if !self.watching && (self.beside.is_some() || !self.acting) => 1,
            _ if game.away() => 8,
            _ => 2000,
        };
        let mut asked = Asked::default();
        let mut photo = None;
        for moment in 0..moments {
            let Some(step) = self.steps.front().cloned() else { break };
            if let Do::Pan(at, to, space, frames) = step {
                if moment == 0 {
                    let t = self.frames as f32 / frames as f32;
                    photo = Some((Transform::from_translation(at[0].lerp(at[1], t)).looking_at(to[0].lerp(to[1], t), Vec3::Y), space, 55.0));
                    self.frames += 1;
                    if self.frames >= frames {
                        self.done();
                    }
                }
                break;
            }
            // What is measured goes at its own pace, and all else gets there at once.
            let dt = if matches!(self.kind, Kind::Bench) && !matches!(step, Do::Measure(..)) { 1.0 / 30.0 } else { dt };
            asked = Asked::default();
            self.t += dt;
            let turn_to = |yaw: f32, pitch: f32, game: &Game| {
                let by = (yaw - game.orbit.yaw + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI;
                let most = 2.4 * dt;
                (Vec2::new(-(by * 3.0 * dt).clamp(-most, most), -((pitch - game.orbit.pitch) * 3.0 * dt).clamp(-most, most)), by.abs() + (pitch - game.orbit.pitch).abs())
            };
            match step {
                Do::Walk(x, z) | Do::Run(x, z) => {
                    let to = Vec2::new(x, z) - Vec2::new(game.who.at.x, game.who.at.z);
                    if to.length() < 0.16 || self.t > 24.0 {
                        if self.t > 24.0 {
                            log::error!("the tour was stopped on its way to {x}, {z}, at {}", game.who.at);
                        }
                        self.done();
                        continue;
                    }
                    // The camera comes round behind; the way is the way whatever it does.
                    let way = to.x.atan2(to.y);
                    let slow = matches!(self.kind, Kind::Film(_));
                    if !slow || to.length() > 1.0 {
                        asked.turn = turn_to(way, -0.05, game).0 * if slow { 0.6 } else { 1.0 };
                    }
                    let yaw = game.orbit.yaw - asked.turn.x;
                    let (ahead, right) = (Vec2::new(yaw.sin(), yaw.cos()), Vec2::new(-yaw.cos(), yaw.sin()));
                    let d = to.normalize();
                    asked.go = Vec2::new(d.dot(right), d.dot(ahead));
                    asked.run = matches!(step, Do::Run(..));
                }
                Do::Go(way, run, leap, rise, long) => {
                    if self.t >= long {
                        self.done();
                        continue;
                    }
                    let yaw = game.orbit.yaw;
                    let (ahead, right) = (Vec2::new(yaw.sin(), yaw.cos()), Vec2::new(-yaw.cos(), yaw.sin()));
                    if let Some(way) = way {
                        let d = Vec2::new(way.to_radians().sin(), way.to_radians().cos());
                        asked.go = Vec2::new(d.dot(right), d.dot(ahead));
                    }
                    (asked.run, asked.rise) = (run, rise);
                    asked.leap = leap && self.t <= dt * 1.5;
                }
                Do::Put(at, way) => {
                    game.who = crate::motion::Traveller::new(at, way.to_radians());
                    game.space = Space::Room;
                    game.orbit = crate::camera::Orbit::new(way.to_radians());
                    game.orbit.space = Space::Room;
                    self.done();
                    continue;
                }
                Do::Stand(..) | Do::Spot(..) => {
                    if self.frames == 0 {
                        let (x, z, way) = match step {
                            Do::Stand(x, z, way) => (x, z, way),
                            Do::Spot(side, x, y, way) => {
                                game.look_from(world, crate::globe::Spot::new(side, mira::glam::DVec2::new(x, y) * 1000.0));
                                (0.0, 0.0, way)
                            }
                            _ => unreachable!(),
                        };
                        let p = Vec2::new(x, z);
                        let here = game.here.country.here();
                        let high = here.height(p).max(here.water(p).map_or(f32::MIN, |water| water - crate::motion::FLOATS));
                        game.who = crate::motion::Traveller::new(Vec3::new(x, high, z), way.to_radians());
                        game.space = Space::Outside;
                        game.orbit = crate::camera::Orbit::new(way.to_radians());
                    }
                    self.frames += 1;
                    // Other threads make it: they are given their time.
                    std::thread::sleep(std::time::Duration::from_millis(3));
                    if self.frames > 60 && game.here.country.wanted == 0 {
                        self.done();
                        continue;
                    }
                    if moment > 30 {
                        break;
                    }
                }
                Do::Hang(side, x, y, high, way) => {
                    game.helm = false;
                    if self.frames == 0 {
                        game.space = Space::Room;
                        game.who = crate::motion::Traveller::new(crate::hall::PLATFORM + Vec3::X * 0.8, 1.6);
                        game.orbit = crate::camera::Orbit::new(0.0);
                        game.orbit.space = Space::Room;
                        game.hang(world, crate::globe::Spot::new(side, mira::glam::DVec2::new(x, y) * 1000.0), high * 1000.0, way.to_radians() as f64);
                    }
                    self.frames += 1;
                    std::thread::sleep(std::time::Duration::from_millis(3));
                    if self.frames > 60 && game.here.country.wanted == 0 && !game.paints() {
                        self.done();
                        continue;
                    }
                    if moment > 30 {
                        break;
                    }
                }
                Do::Fly(go, fast, long) => {
                    if self.t >= long {
                        game.helm = false;
                        self.done();
                        continue;
                    }
                    game.helm = true;
                    asked.go = Vec2::new(go.x, go.z);
                    (asked.rise, asked.run) = (go.y, fast);
                }
                Do::ToHelm(at_it, yaw, pitch) => {
                    game.helm = at_it;
                    (game.orbit.yaw, game.orbit.pitch) = (yaw.to_radians(), pitch.to_radians());
                    self.done();
                    continue;
                }
                Do::Aloft(aloft) => {
                    game.aloft = aloft;
                    self.done();
                    continue;
                }
                Do::Call => {
                    asked.call = self.frames == 0;
                    self.frames += 1;
                    if self.t > crate::sound::COMES + 2.0 {
                        self.done();
                        continue;
                    }
                }
                Do::Tell(name) => {
                    println!("{name}: {:?}, door at {:.2}, {}", game.space, game.open(), game.who.tell());
                    self.done();
                    continue;
                }
                Do::Drop => {
                    game.who.way = crate::motion::Way::Aloft(-9.0);
                    self.done();
                    continue;
                }
                Do::Beside(by) => {
                    self.beside = Some(by);
                    self.done();
                    if matches!(self.kind, Kind::Film(_)) {
                        break;
                    }
                    continue;
                }
                Do::Look(yaw, pitch) => {
                    let (turn, left) = turn_to(yaw.to_radians(), pitch.to_radians(), game);
                    asked.turn = turn;
                    if left < 0.02 || self.t > 4.0 {
                        self.done();
                    }
                }
                Do::Wait(s) => {
                    if self.t >= s {
                        self.done();
                    }
                }
                Do::Travel(choice) | Do::Depart(choice) => {
                    if self.frames == 0 {
                        self.frames = 1;
                        game.charting = true;
                        game.choice = choice;
                        game.go(world);
                        if matches!(step, Do::Travel(_)) {
                            break;
                        }
                    }
                    if matches!(step, Do::Depart(_)) || !game.away() {
                        self.done();
                    }
                }
                Do::Arrive => {
                    // Something else is making the world: give it its time.
                    std::thread::sleep(std::time::Duration::from_millis(2));
                    if !game.away() {
                        self.done();
                        break;
                    }
                }
                Do::Photo(..) | Do::Near(..) | Do::Rock(..) | Do::Helm(..) | Do::Snap(_) | Do::Pan(..) => {
                    if moment > 0 {
                        break;
                    }
                }
                Do::Measure(..) => {
                    if moment > 0 {
                        break;
                    }
                }
                Do::Scale(scale) => {
                    world.resource_mut::<PostProcess>().render_scale = scale;
                    self.done();
                }
            }
            if !matches!(step, Do::Photo(..) | Do::Near(..) | Do::Rock(..) | Do::Helm(..) | Do::Snap(_) | Do::Pan(..)) {
                game.tick(world, dt, asked);
                game.who.pose(dt);
            }
        }
        let _ = asked;
        // What is asked of the drawing itself.
        match self.steps.front().cloned() {
            Some(step @ (Do::Photo(..) | Do::Near(..) | Do::Rock(..) | Do::Helm(..) | Do::Snap(_))) => {
                let name = match step {
                    Do::Photo(name, at, to, space, wide) => {
                        photo = Some((Transform::from_translation(at).looking_at(to, Vec3::Y), space, wide));
                        name
                    }
                    Do::Near(name, from, to, wide) => {
                        let here = game.here.country.here();
                        let place = |by: Vec3| {
                            let p = Vec2::new(game.who.at.x + by.x, game.who.at.z + by.z);
                            Vec3::new(p.x, here.height(p).max(here.water(p).unwrap_or(f32::MIN)) + by.y, p.y)
                        };
                        photo = Some((Transform::from_translation(place(from)).looking_at(place(to), Vec3::Y), Space::Outside, wide));
                        name
                    }
                    Do::Rock(name, away, wide) => {
                        let (at, to) = game.here.country.here().before_a_face(away, crate::worlds::Look::of(game.here.choice).sky.sun);
                        photo = Some((Transform::from_translation(at).looking_at(to, Vec3::Y), Space::Outside, wide));
                        name
                    }
                    Do::Snap(name) => name,
                    Do::Helm(name, yaw, pitch) => {
                        game.helm = true;
                        game.orbit.yaw = yaw.to_radians();
                        game.orbit.pitch = pitch.to_radians();
                        name
                    }
                    _ => unreachable!(),
                };
                self.frames += 1;
                if self.frames == 3 {
                    log::info!("{name}: {}", game.who.tell());
                }
                // Held still while the frames settle.
                if let Kind::Pictures(folder) = &self.kind {
                    if self.frames == self.settle {
                        let path = folder.join(format!("{name}.png"));
                        log::warn!("{}", path.display());
                        world.resource_mut::<Screenshot>().request(path);
                    }
                }
                if self.frames > self.settle + 1 && world.resource::<Screenshot>().path.is_none() || !matches!(self.kind, Kind::Pictures(_)) {
                    self.done();
                }
            }
            Some(Do::Measure(name, long)) => {
                self.frames += 1;
                if self.frames == 20 {
                    self.started = Some(std::time::Instant::now());
                    self.took.clear();
                } else if self.frames > 20 {
                    self.took.push(world.resource::<Time>().delta_secs());
                }
                if let Some(from) = self.started.filter(|s| s.elapsed().as_secs_f32() > long) {
                    let each = from.elapsed().as_secs_f32() / (self.frames - 20) as f32;
                    let window = world.get_resource::<Window>().map_or(Default::default(), |w| w.size());
                    let line = format!("BENCH {name}: {:.1} frames a second, {:.2} ms, at {}x{}, drawn at {:.0}%", 1.0 / each, each * 1000.0, window.x, window.y, world.resource::<PostProcess>().render_scale * 100.0);
                    // A few long frames and many even ones are different troubles.
                    self.took.sort_by(f32::total_cmp);
                    let at = |part: f32| self.took.get((self.took.len() as f32 * part) as usize).map_or(0.0, |took| took * 1000.0);
                    let line = format!("{line}; half take under {:.1} ms, nine in ten under {:.1} ms", at(0.5), at(0.9));
                    println!("{line}");
                    // What the card spent it on, where the card says.
                    let mut passes: Vec<_> = world.resource_mut::<mira::render::RenderGraph>().describe().unwrap_or_default().into_iter().filter_map(|pass| pass.on_card.map(|took| (took, pass.name))).collect();
                    passes.sort_by(|a, b| b.cmp(a));
                    let costly: Vec<_> = passes.iter().take(9).map(|(took, name)| format!("{name} {:.2} ms", took.as_secs_f32() * 1000.0)).collect();
                    println!("BENCH   on the card: {}", if costly.is_empty() { "it does not say".into() } else { costly.join(", ") });
                    for line in &world.resource::<crate::cost::Cost>().lines()[1..] {
                        println!("BENCH   {line}");
                    }
                    let things = world.query::<&Mesh3d>().iter().count();
                    println!("BENCH   {things} things, {}", game.here.country.tally(world));
                    self.started = None;
                    self.done();
                }
            }
            _ => {}
        }
        if let Some(by) = self.beside.filter(|_| photo.is_none()) {
            let to = game.who.at + Vec3::Y * 0.95;
            // Never from under the water.
            let p = to + by;
            let from = p.with_y(p.y.max(game.here.country.here().water(Vec2::new(p.x, p.z)).filter(|_| game.space == Space::Outside).map_or(f32::MIN, |water| water + 0.35)));
            photo = Some((Transform::from_translation(from).looking_at(to, Vec3::Y), game.space, 40.0));
        }
        if let (Kind::Film(folder), true) = (&self.kind, if self.watching { photo.is_some() } else if self.acting { self.beside.is_some() && !self.steps.is_empty() } else { !self.steps.is_empty() }) {
            self.shot += 1;
            world.resource_mut::<Screenshot>().request(folder.join(format!("{:05}.png", self.shot)));
        }
        // On the way to a photograph the drawing may be coarse: nobody sees it.
        if matches!(self.kind, Kind::Pictures(_)) {
            let scale = if self.frames > 0 { world.resource::<Quality>().scale } else { 0.25 };
            world.resource_mut::<PostProcess>().render_scale = scale;
        }
        if self.watching {
            let post = world.resource_mut::<PostProcess>();
            post.render_scale = std::env::var("PARALLAX_SCALE").ok().and_then(|s| s.parse().ok()).unwrap_or(1.0);
        }
        game.show(world, if photo.is_some() && self.beside.is_none() || self.frames > 0 && self.even().is_some() { 0.0 } else { dt }, photo);
        if self.steps.is_empty() && world.resource::<Screenshot>().path.is_none() {
            world.resource_mut::<Events<AppExit>>().send(AppExit);
            return false;
        }
        true
    }
}
