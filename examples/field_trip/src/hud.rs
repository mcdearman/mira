//! What is written over the picture: the driver's readouts, the helicopter camera's, and the
//! title, pause and ending.
//!
//! The game fills in a [`Readout`] each frame; [`draw`] turns it into lines and letters on a
//! [`Canvas`], and knows nothing else of the game. There are two sets of looks. Behind the bus
//! it is the bus's own: school-bus yellow and warm white in the corners, the road left clear.
//! From the air it is an instrument's: white strokes with black edges, everything in capitals.

use crate::heave::Use;
use crate::powers::Power;
use crate::overlay::{blend, compass, faint, fitted, measure, paint, Canvas, Corner, Ink, Style};
use mira::{
    glam::Vec2,
    prelude::*,
    render::{Gpu, Overlays},
};
use std::f32::consts::{PI, TAU};

/// What the keys and the pad do, as the title and the pause show it.
pub const CONTROLS: &[(&str, &[&str], &[&str])] = &[
    ("GO", &["W", "↑"], &["RT"]),
    ("BRAKE, REVERSE", &["S", "↓"], &["LT"]),
    ("STEER", &["A", "D", "←", "→"], &["STICK"]),
    ("HANDBRAKE", &["SPACE"], &["A"]),
    ("NITRO", &["SHIFT"], &["B"]),
    ("GET UNSTUCK", &["E"], &["LB"]),
    ("HORN", &["H"], &["X"]),
    ("LOOK BEHIND", &["B"], &["RB"]),
    ("CAMERA", &["C"], &["Y"]),
    ("PAUSE", &["P"], &["START"]),
    ("START AGAIN", &["R"], &["BACK"]),
];

const UNIT: &str = "HARROW AIR 1";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Ending {
    Rolled,
    BoxedIn,
    EngineOut,
}

impl Ending {
    fn words(self) -> (&'static str, &'static str) {
        match self {
            Ending::Rolled => ("ROLLED", "THE BUS LAY DOWN, AND STAYED DOWN."),
            Ending::BoxedIn => ("BOXED IN", "NO WAY ON, NO WAY BACK."),
            Ending::EngineOut => ("ENGINE OUT", "IT WENT AS FAR AS IT COULD."),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Screen {
    #[default]
    Title,
    /// The county is being made: how far along, up to one.
    Making(f32),
    Playing,
    Paused,
    Over(Ending),
}

/// What is after the bus, as the small map shows it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Car,
    Truck,
    Armour,
}

/// Everything shown. Whatever isn't filled in is not there, or is at nought. Places beside the
/// bus are in metres, turned so that the way it faces is up: across is to its right, and what is
/// ahead has a `y` below nought.
#[derive(Clone, Debug, Default)]
pub struct Readout {
    pub screen: Screen,
    /// The helicopter's readouts, not the driver's.
    pub helicopter: bool,
    /// Seconds since the game was opened, going on through a pause: what blinks goes by it.
    pub now: f32,

    pub time_s: f32,
    pub distance_m: f32,
    pub score: u32,
    pub best: u32,
    pub wrecked: u32,
    /// The longest time on two wheels, in seconds.
    pub longest_tilt_s: f32,

    /// Metres a second.
    pub speed: f32,
    /// 1 is all of it, and below nought is braking.
    pub throttle: f32,
    /// -1 is full left and 1 full right.
    pub steer: f32,
    /// 1 to 4, and what it is called.
    pub stage: u8,
    pub stage_name: String,
    /// How far on to the next stage, up to one.
    pub heat: f32,

    /// 1 is whole and nought is burst: front left, front right, then across the back, left
    /// outer, left inner, right inner, right outer.
    pub tyres: [f32; 6],
    pub engine: f32,
    pub body: f32,
    /// How far the bus leans, in radians: above nought to its right.
    pub tilt: f32,
    /// The lean it can't come back from. About 34 degrees if left at nought.
    pub tips_at: f32,
    /// How close to the end it is from being boxed in, and from lying on its side, up to one.
    pub boxed: f32,
    pub rolled: f32,
    /// What the heave would do now, if anything, and how many seconds until it can.
    pub heave: Option<(Use, f32)>,

    /// What the radio says, and how many seconds ago it began to.
    pub messages: Vec<(String, f32)>,
    /// A new stage's name, a line about it, and how many seconds it has been up.
    pub banner: Option<(String, String, f32)>,
    /// Metres to a spike strip ahead.
    pub spikes_ahead: Option<f32>,
    /// Which way a car about to ram comes from, in radians clockwise from straight ahead.
    pub ram: Option<f32>,
    pub laser: bool,
    /// 1 as the bus is hit, fading to nought.
    pub hurt: f32,
    /// What was just scored for, and how many seconds ago.
    pub pops: Vec<(String, f32)>,

    /// Seconds of nitro left and how many there were, and whether it burns.
    pub nitro: [f32; 2],
    pub burning: bool,
    /// Strips the tyres will still stand, and how many they would.
    pub bands: [u8; 2],
    /// Seconds the blade has left, and how many it had.
    pub blade: [f32; 2],
    /// What there is to drive through: beside the bus, what it is, and where it is in the
    /// picture, from the top left at nought to one.
    pub prize: Option<(Vec2, Power, Option<Vec2>)>,

    pub police: Vec<(Vec2, Kind)>,
    pub roads: Vec<[Vec2; 2]>,
    pub spikes: Vec<Vec2>,
    /// Which way the bus faces, in radians clockwise from north (-Z).
    pub heading: f32,

    /// The helicopter camera: which way it looks, how far below level, and how high it is.
    pub camera_heading: f32,
    pub camera_down: f32,
    pub camera_height: f32,
    /// Metres from the camera to the bus.
    pub range: f32,
    /// Where the bus is in the world, in metres east and south.
    pub target: Vec2,
    /// Where the bus is in the picture, from the top left at nought to one.
    pub target_at: Option<Vec2>,
    /// The time of day, as the camera writes it.
    pub clock: String,

    pub fps: Option<String>,
    /// How strongly the reminder of the keys shows, up to one.
    pub hint: f32,
}

// ---------------------------------------------------------------------------------------------
// Inks.

const YELLOW: Ink = [1.0, 0.75, 0.06, 1.0];
const CREAM: Ink = [1.0, 0.975, 0.92, 1.0];
const COAL: Ink = [0.055, 0.05, 0.045, 1.0];
const AMBER: Ink = [1.0, 0.5, 0.08, 1.0];
const RED: Ink = [0.95, 0.16, 0.1, 1.0];
const BLUE: Ink = [0.36, 0.62, 1.0, 1.0];
/// Laid under writing over the picture. Blending is done in light, where black covers less
/// than its strength says, so these are strong.
const DARK: Ink = [0.035, 0.03, 0.025, 0.86];
const EDGE: Ink = [0.03, 0.025, 0.02, 0.92];
/// The helicopter's: one white, one black.
const WHITE: Ink = [0.97, 1.0, 0.98, 1.0];
const BLACK: Ink = [0.0, 0.0, 0.0, 0.95];

// ---------------------------------------------------------------------------------------------
// Numbers as they are written. What is no number is nought.

fn real(value: f32, most: f32) -> f32 {
    if value.is_nan() {
        0.0
    } else {
        value.clamp(-most, most)
    }
}

/// From nought to one.
fn part(value: f32) -> f32 {
    real(value, 1.0).max(0.0)
}

fn clock(seconds: f32) -> String {
    let all = real(seconds, 359_999.0).max(0.0) as u32;
    let (hours, minutes, seconds) = (all / 3600, all / 60 % 60, all % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

fn thousands(value: u32) -> String {
    let figures = value.to_string();
    let mut out = String::new();
    for (i, c) in figures.chars().enumerate() {
        if i > 0 && (figures.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

fn miles(metres: f32) -> String {
    format!("{:.1} MI", real(metres, 1.6e6).max(0.0) / 1609.344)
}

fn mph(speed: f32) -> u32 {
    (real(speed, 440.0).abs() * 2.236_936).round() as u32
}

fn kmh(speed: f32) -> u32 {
    (real(speed, 440.0).abs() * 3.6).round() as u32
}

/// A bearing, as three figures.
fn degrees(radians: f32) -> String {
    format!("{:03}°", (real(radians, 1.0e4).to_degrees().round() as i32).rem_euclid(360))
}

/// Where in the county a place is, on the county's own grid: two letters for the kilometre,
/// then tens of metres east and north within it. It is no real map's.
fn square(place: Vec2) -> String {
    let (east, north) = ((real(place.x, 9.0e6) / 10.0).floor() as i32, (real(-place.y, 9.0e6) / 10.0).floor() as i32);
    let letter = |tens: i32, middle: i32| (b'A' + (tens.div_euclid(100) + middle).rem_euclid(26) as u8) as char;
    format!("{}{} {:02} {:02}", letter(east, 7), letter(north, 10), east.rem_euclid(100), north.rem_euclid(100))
}

/// On and off, `rate` times a second.
fn blink(now: f32, rate: f32) -> bool {
    (real(now, 1.0e6).max(0.0) * rate).fract() < 0.5
}

/// Rising and falling between nought and one, `rate` times a second.
fn swell(now: f32, rate: f32) -> f32 {
    0.5 - 0.5 * ((real(now, 1.0e6) * rate).fract() * TAU).cos()
}

/// How the lean stands against the one it won't come back from: nought upright, one there.
fn danger(readout: &Readout) -> f32 {
    let tips_at = real(readout.tips_at, 1.4);
    let tips_at = if tips_at > 0.05 { tips_at } else { 0.6 };
    (real(readout.tilt, PI).abs() / tips_at).min(4.0)
}

fn tips_at(readout: &Readout) -> f32 {
    let given = real(readout.tips_at, 1.4);
    if given > 0.05 { given } else { 0.6 }
}

// ---------------------------------------------------------------------------------------------
// The bus, small.

/// How far out from the middle the wheels it tips over are, in metres.
const WHEELS_OUT: f32 = 1.15;

/// Turns places on the back of the bus (metres, right and up from the ground under its middle)
/// into places on the sheet, the bus leaning by `roll` on the wheels of its low side, which
/// stand on `ground`.
fn leaning(ground: Vec2, scale: f32, roll: f32) -> impl Fn(Vec2) -> Vec2 {
    let foot = Vec2::new(WHEELS_OUT * if roll < 0.0 { -1.0 } else { 1.0 }, 0.0);
    // Past a right angle it is lying on its side: on that, and not in the ground.
    let turn = Vec2::from_angle(-roll.clamp(-PI * 0.5, PI * 0.5));
    move |place| {
        let at = foot + turn.rotate(place - foot);
        ground + Vec2::new(at.x, -at.y) * scale
    }
}

/// The bus from behind, leaning. `solid` fills it with its colour; without, it is an outline.
fn bus_behind(canvas: &mut Canvas, ground: Vec2, scale: f32, roll: f32, ink: Ink, solid: bool) {
    let at = leaning(ground, scale, roll);
    let plate = |x0: f32, x1: f32, y0: f32, y1: f32| [at(Vec2::new(x0, y0)), at(Vec2::new(x1, y0)), at(Vec2::new(x1, y1)), at(Vec2::new(x0, y1))];
    let body = [(-1.22, 0.55), (1.22, 0.55), (1.22, 2.7), (1.05, 3.0), (0.6, 3.15), (-0.6, 3.15), (-1.05, 3.0), (-1.22, 2.7)].map(|(x, y)| at(Vec2::new(x, y)));
    let wheels = [plate(-1.15, -0.55, 0.0, 0.7), plate(0.55, 1.15, 0.0, 0.7)];
    if !solid {
        for (points, width) in wheels.iter().map(|w| (&w[..], 2.4)).chain([(&body[..], 2.8)]) {
            canvas.path(points, true, width + 3.0, BLACK);
            canvas.path(points, true, width, ink);
        }
        canvas.path(&plate(-0.38, 0.38, 0.9, 2.55), true, 2.0, ink);
        return;
    }
    for wheel in &wheels {
        canvas.shape(wheel, COAL);
    }
    canvas.path(&body, true, 5.0, COAL);
    canvas.shape(&body, ink);
    canvas.shape(&plate(-1.22, 1.22, 0.55, 0.8), COAL);
    for (x0, x1, y0, y1) in [(-0.4, 0.4, 1.55, 2.4), (-1.02, -0.55, 1.75, 2.4), (0.55, 1.02, 1.75, 2.4)] {
        canvas.shape(&plate(x0, x1, y0, y1), COAL);
    }
    canvas.path(&plate(-0.48, 0.48, 0.85, 2.52), true, 1.6, faint(COAL, 0.8));
    for x in [-0.8f32, 0.8] {
        canvas.shape(&plate(x - 0.17, x + 0.17, 1.02, 1.32), RED);
        canvas.shape(&plate(x - 0.14, x + 0.14, 2.64, 2.86), RED);
    }
}

/// The bus from the side, `long` from bumper to bumper, its wheels on `ground` and going right.
fn bus_beside(canvas: &mut Canvas, ground: Vec2, long: f32) {
    let k = long / 10.6;
    let at = |x: f32, y: f32| ground + Vec2::new(x, -y) * k;
    let body = [at(0.0, 0.7), at(10.6, 0.7), at(10.6, 1.75), at(8.9, 1.95), at(8.6, 3.0), at(8.2, 3.15), at(0.2, 3.15), at(0.0, 2.9)];
    canvas.path(&body, true, 4.0, COAL);
    // In two pieces, since the nose makes a hollow.
    canvas.shape(&[body[0], at(8.9, 0.7), body[3], body[4], body[5], body[6], body[7]], YELLOW);
    canvas.shape(&[at(8.85, 0.7), body[1], body[2], at(8.85, 1.95)], YELLOW);
    for i in 0..8 {
        let x = 0.45 + i as f32 * 0.98;
        canvas.fill(at(x, 2.75), Vec2::new(0.74, 0.75) * k, 0.0, COAL);
    }
    canvas.line(at(0.1, 1.5), at(8.6, 1.5), 0.16 * k, COAL);
    canvas.line(at(0.1, 1.1), at(8.6, 1.1), 0.1 * k, COAL);
    for x in [2.6, 9.0] {
        canvas.disc(at(x, 0.5), 0.62 * k, COAL);
        canvas.disc(at(x, 0.5), 0.26 * k, CREAM);
    }
}

/// How whole a thing is, as a colour.
fn health(whole: f32) -> Ink {
    let whole = part(whole);
    if whole > 0.5 {
        blend(AMBER, CREAM, (whole - 0.5) * 2.5)
    } else {
        blend(RED, AMBER, whole * 2.0)
    }
}

/// The bus from above with its six tyres, its engine and how sound the body is. `at` is its
/// middle.
fn bus_above(canvas: &mut Canvas, readout: &Readout, at: Vec2, k: f32, air: bool) {
    let steer = real(readout.steer, 1.0) * 0.5;
    let line = if air { WHITE } else { CREAM };
    let place = |x: f32, y: f32| at + Vec2::new(x, y) * k;
    // Drawn clear of the body, the pairs at the back side by side, so that each can be seen.
    let tyres = [(-20.0, -46.0, steer), (20.0, -46.0, steer), (-31.0, 32.0, 0.0), (-20.5, 32.0, 0.0), (20.5, 32.0, 0.0), (31.0, 32.0, 0.0)];
    let (wide, long) = (4.0, 11.0);
    for (i, (x, y, turn)) in tyres.into_iter().enumerate() {
        let whole = part(readout.tyres[i]);
        let turned = Vec2::from_angle(turn);
        let corner = |a: f32, b: f32| place(x, y) + turned.rotate(Vec2::new(a, b)) * k;
        let plate = [corner(-wide, -long), corner(wide, -long), corner(wide, long), corner(-wide, long)];
        if whole <= 0.0 {
            // Burst: a hole with a cross through it.
            let ink = if air { WHITE } else { RED };
            canvas.path(&plate, true, 4.6 * k, if air { BLACK } else { EDGE });
            canvas.path(&plate, true, 1.7 * k, ink);
            canvas.line(plate[0], plate[2], 1.7 * k, ink);
            canvas.line(plate[1], plate[3], 1.7 * k, ink);
        } else {
            canvas.path(&plate, true, 3.0 * k, if air { BLACK } else { EDGE });
            canvas.shape(&plate, if air { faint(WHITE, 0.35 + 0.65 * whole) } else { health(whole) });
        }
    }
    let body = [(-9.0, -66.0), (9.0, -66.0), (11.5, -62.0), (12.5, -41.0), (15.0, -38.0), (15.0, 63.0), (12.0, 66.0), (-12.0, 66.0), (-15.0, 63.0), (-15.0, -38.0), (-12.5, -41.0), (-11.5, -62.0)].map(|(x, y)| place(x, y));
    canvas.path(&body, true, if air { 5.5 } else { 7.0 } * k, if air { BLACK } else { EDGE });
    if !air {
        canvas.fill(place(-15.0, -38.0), Vec2::new(30.0, 104.0) * k, 3.0 * k, COAL);
        canvas.fill(place(-12.0, -65.0), Vec2::new(24.0, 27.0) * k, 3.0 * k, COAL);
    }
    canvas.path(&body, true, 2.4 * k, line);
    // The engine under its hood, and the body as a level that goes down.
    let (engine, whole) = (part(readout.engine), part(readout.body));
    let hood = (place(-7.5, -61.0), Vec2::new(15.0, 18.0) * k);
    if air {
        canvas.outline(hood.0, hood.1, 0.0, 1.6 * k, WHITE);
        canvas.fill(hood.0 + Vec2::new(0.0, hood.1.y * (1.0 - engine)), Vec2::new(hood.1.x, hood.1.y * engine), 0.0, WHITE);
    } else {
        canvas.fill(hood.0, hood.1, 2.0 * k, if engine > 0.0 && (engine > 0.25 || blink(readout.now, 3.0)) { health(engine) } else { faint(RED, 0.45) });
    }
    let bay = (place(-10.0, -33.0), Vec2::new(20.0, 94.0) * k);
    let full = bay.1.y * whole;
    let ink = if air { faint(WHITE, 0.55) } else if whole > 0.5 { faint(YELLOW, 0.95) } else { health(whole) };
    canvas.fill(bay.0 + Vec2::new(0.0, bay.1.y - full), Vec2::new(bay.1.x, full), 1.5 * k, ink);
}

/// The lean, against marks for the lean it won't come back from. `ground` is under its middle.
fn tilt_gauge(canvas: &mut Canvas, readout: &Readout, ground: Vec2, radius: f32, air: bool) {
    const SWEEP: f32 = 1.12;
    let roll = real(readout.tilt, PI);
    let (tips, danger) = (tips_at(readout).min(SWEEP - 0.08), danger(readout));
    let line = if air { WHITE } else { CREAM };
    let edge = if air { BLACK } else { EDGE };
    let ink = if danger < 0.45 { YELLOW } else if danger < 0.8 { blend(YELLOW, AMBER, (danger - 0.45) / 0.35) } else { blend(AMBER, RED, (danger - 0.8) / 0.2) };

    // The dial over it.
    canvas.arc(ground, radius, -SWEEP, SWEEP, if air { 5.5 } else { 11.0 }, edge);
    if air {
        canvas.arc(ground, radius, -SWEEP, SWEEP, 2.4, line);
    } else {
        canvas.arc(ground, radius, -tips * 0.6, tips * 0.6, 4.0, faint(line, 0.85));
    }
    for side in [-1.0f32, 1.0] {
        if air {
            // Hatched where it is lost.
            canvas.arc(ground, radius + 6.0, side * tips, side * SWEEP, 9.0, line);
        } else {
            canvas.arc(ground, radius, side * tips * 0.62, side * tips * 0.98, 5.0, AMBER);
            canvas.arc(ground, radius, side * tips, side * SWEEP, 8.0, RED);
        }
        let way = compass(side * tips);
        canvas.line(ground + way * (radius - 12.0), ground + way * (radius + 13.0), 7.0, edge);
        canvas.line(ground + way * (radius - 11.0), ground + way * (radius + 12.0), 3.4, if air { WHITE } else { RED });
    }
    for step in 1..=2 {
        for side in [-1.0, 1.0] {
            let way = compass(side * tips * step as f32 / 3.0);
            canvas.line(ground + way * (radius - 8.0), ground + way * (radius + 1.0), 2.0, line);
        }
    }

    // The pointer goes no further than the dial does.
    let way = compass(roll.clamp(-SWEEP, SWEEP));
    let across = Vec2::new(-way.y, way.x);
    let tip = ground + way * (radius + 5.0);
    let pointer = [tip, tip + way * 21.0 + across * 10.0, tip + way * 21.0 - across * 10.0];
    canvas.path(&pointer, true, 5.0, edge);
    canvas.shape(&pointer, if air { WHITE } else { ink });

    // The ground it stands on, and the bus.
    let wide = radius * 0.86;
    canvas.line(ground - Vec2::new(wide, -2.0), ground + Vec2::new(wide, 2.0), if air { 5.5 } else { 7.0 }, edge);
    canvas.line(ground - Vec2::new(wide - 1.5, -2.0), ground + Vec2::new(wide - 1.5, 2.0), 2.6, line);
    let scale = radius / 3.95;
    bus_behind(canvas, ground, scale, roll, if air { WHITE } else { ink }, !air);
}

// ---------------------------------------------------------------------------------------------
// The driver's.

fn broad(size: f32, ink: Ink) -> Style {
    let style = Style::broad(size, ink);
    style.weight(size * 0.17).edge((size * 0.075).clamp(2.0, 6.0), EDGE)
}

/// A line of text in `long` at most: smaller first, and then cut short.
fn snug(canvas: &mut Canvas, at: Vec2, text: &str, long: f32, style: Style) -> f32 {
    let over = measure(text, &style).x / long.max(1.0);
    let by = if over > 1.0 { (1.0 / over).max(0.6) } else { 1.0 };
    let style = Style { size: style.size * by, weight: style.weight * by, spacing: style.spacing * by, ..style };
    canvas.text(at, &fitted(text, long, &style), &style)
}

fn drive(readout: &Readout, canvas: &mut Canvas) {
    const IN: f32 = 44.0;
    let (wide, high) = (canvas.width, canvas.height);

    // Hit: red at the sides, for as long as it hurts.
    let hurt = part(readout.hurt);
    if hurt > 0.0 {
        let (on, off) = (faint(RED, 0.75 * hurt), faint(RED, 0.0));
        let (x, y) = (wide * 0.16, high * 0.16);
        canvas.wash(Vec2::ZERO, Vec2::new(x, high), [on, off, off, on]);
        canvas.wash(Vec2::new(wide - x, 0.0), Vec2::new(x, high), [off, on, on, off]);
        canvas.wash(Vec2::ZERO, Vec2::new(wide, y), [on, on, off, off]);
        canvas.wash(Vec2::new(0.0, high - y), Vec2::new(wide, y), [off, off, on, on]);
    }

    // Dark gathered in the corners, so what is written there stands out over a pale field.
    canvas.shade(Vec2::new(0.0, high), Corner::BottomLeft, Vec2::new(430.0, 420.0), DARK);
    canvas.shade(Vec2::new(wide, high), Corner::BottomRight, Vec2::new(980.0, 400.0), DARK);
    canvas.shade(Vec2::new(wide, 0.0), Corner::TopRight, Vec2::new(560.0, 290.0), DARK);
    if readout.messages.iter().any(|m| heard(m).is_some()) {
        canvas.shade(Vec2::ZERO, Corner::TopLeft, Vec2::new(880.0, 330.0), DARK);
    }

    if let Some(from) = readout.ram {
        ram(canvas, Vec2::new(wide * 0.5, high * 0.6), from, readout.now);
    }

    // Speed.
    let right = wide - IN;
    let floor = high - IN;
    let figures = mph(readout.speed).to_string();
    canvas.text(Vec2::new(right + 4.0, floor - 172.0), &figures, &broad(118.0, CREAM).right());
    canvas.text(Vec2::new(right, floor - 38.0), "MPH", &broad(22.0, YELLOW).right());
    canvas.text(Vec2::new(right - 92.0, floor - 36.0), &format!("{} KM/H", kmh(readout.speed)), &broad(17.0, faint(CREAM, 0.8)).right());
    // The pedals: to the right of nought is the throttle, and red is the brake.
    let throttle = real(readout.throttle, 1.0);
    let bar = Vec2::new(214.0, 7.0);
    let from = Vec2::new(right - bar.x, floor - bar.y);
    canvas.fill(from - Vec2::splat(2.0), bar + Vec2::splat(4.0), 5.0, EDGE);
    canvas.fill(from, bar, 3.5, faint(CREAM, 0.28));
    if throttle.abs() > 0.02 {
        let long = bar.x * throttle.abs();
        let left = if throttle > 0.0 { 0.0 } else { bar.x - long };
        canvas.fill(from + Vec2::new(left, 0.0), Vec2::new(long, bar.y), 3.5, if throttle > 0.0 { YELLOW } else { RED });
    }

    // The lean, and the bus from above.
    let gauge = Vec2::new(right - 398.0, floor - 38.0);
    tilt_gauge(canvas, readout, gauge, 128.0, false);
    let lean = format!("{:.0}°", real(readout.tilt, PI).to_degrees().abs());
    let ink = if danger(readout) > 0.8 { RED } else { CREAM };
    canvas.text(gauge + Vec2::new(4.0, 18.0), &lean, &broad(20.0, ink).middle());
    bus_above(canvas, readout, Vec2::new(right - 606.0, floor - 84.0), 1.24, false);

    staked(readout, canvas, false);
    map(readout, canvas, Vec2::new(IN + 116.0, floor - 116.0), 116.0);
    having(readout, canvas, Vec2::new(IN, floor - 246.0));

    // The score, top right.
    canvas.text(Vec2::new(right, IN - 4.0), &thousands(readout.score), &broad(50.0, CREAM).right());
    let under = IN + 64.0;
    let gone = canvas.text(Vec2::new(right, under), &miles(readout.distance_m), &broad(21.0, CREAM).right());
    canvas.text(Vec2::new(right - gone - 30.0, under), &clock(readout.time_s), &broad(21.0, CREAM).right());
    let best = if readout.score > readout.best && readout.best > 0 { "BEST YET".into() } else { format!("BEST {}", thousands(readout.best)) };
    // Nothing to beat, the first time out.
    let best = if readout.best > 0 { best } else { String::new() };
    canvas.text(Vec2::new(right, under + 38.0), &best, &broad(16.0, if best == "BEST YET" { YELLOW } else { faint(CREAM, 0.75) }).right());
    if let Some(fps) = &readout.fps {
        let style = Style::plain(14.0, faint(CREAM, 0.7)).edge(2.0, EDGE).right();
        canvas.text(Vec2::new(right, under + 72.0), &fitted(fps, 320.0, &style), &style);
    }

    // The stage, top middle.
    let middle = wide * 0.5;
    let stage = readout.stage.clamp(0, 4);
    if stage > 0 {
        let name = readout.stage_name.to_uppercase();
        canvas.shade(Vec2::new(middle, 0.0), Corner::TopLeft, Vec2::new(300.0, 130.0), faint(DARK, 0.75));
        canvas.shade(Vec2::new(middle, 0.0), Corner::TopRight, Vec2::new(300.0, 130.0), faint(DARK, 0.75));
        snug(canvas, Vec2::new(middle, 34.0), &name, 330.0, broad(23.0, CREAM).middle());
        let each = Vec2::new(62.0, 8.0);
        for i in 0..4 {
            let at = Vec2::new(middle + (i as f32 - 2.0) * (each.x + 8.0) + 4.0, 74.0);
            let full = match (i + 1).cmp(&stage) {
                std::cmp::Ordering::Less => 1.0,
                std::cmp::Ordering::Equal => part(readout.heat),
                std::cmp::Ordering::Greater => 0.0,
            };
            canvas.fill(at - Vec2::splat(2.0), each + Vec2::splat(4.0), 4.0, EDGE);
            canvas.fill(at, each, 3.0, faint(CREAM, 0.3));
            canvas.fill(at, Vec2::new(each.x * full, each.y), 3.0, if stage == 4 { RED } else { YELLOW });
        }
    }

    // As wide as it can be beside what is in the middle.
    dispatch(readout, canvas, Vec2::new(IN, IN - 4.0), (middle - 316.0 - IN - 24.0).min(560.0), false);

    // The new stage, across the sky.
    let mut down = 142.0;
    if let Some((name, line, age)) = &readout.banner {
        let shown = banner_strength(*age);
        if shown > 0.0 {
            let slide = (1.0 - part(real(*age, 100.0) / 0.35)).powi(3) * 46.0;
            let ink = |ink: Ink| faint(ink, shown);
            let style = Style { ink: ink(YELLOW), edge_ink: ink(EDGE), ..broad(82.0, YELLOW).middle() };
            snug(canvas, Vec2::new(middle - slide, 176.0), &name.to_uppercase(), 1000.0, style);
            let style = Style { ink: ink(CREAM), edge_ink: ink(EDGE), ..broad(23.0, CREAM).middle() };
            snug(canvas, Vec2::new(middle + slide, 280.0), &line.to_uppercase(), 1000.0, style);
            down = 334.0;
        }
    }

    // What is about to go wrong.
    for (value, word) in [(readout.rolled, "ON ITS SIDE"), (readout.boxed, "BOXED IN")] {
        let full = part(value);
        if full <= 0.0 {
            continue;
        }
        let at = Vec2::new(middle, down + 56.0);
        canvas.disc(at, 54.0, DARK);
        canvas.ring(at, 45.0, 9.0, faint(CREAM, 0.25));
        canvas.arc(at, 45.0, 0.0, TAU * full, 11.0, if full > 0.6 && !blink(readout.now, 4.0) { AMBER } else { RED });
        let sign = [(0.0, -20.0), (20.0, 15.0), (-20.0, 15.0)].map(|(x, y)| at + Vec2::new(x, y));
        canvas.path(&sign, true, 5.0, CREAM);
        canvas.fill(at + Vec2::new(-2.6, -7.0), Vec2::new(5.2, 11.0), 0.0, CREAM);
        canvas.fill(at + Vec2::new(-2.6, 7.0), Vec2::splat(5.0), 0.0, CREAM);
        canvas.text(Vec2::new(middle, down + 124.0), word, &broad(30.0, CREAM).middle());
        down += 176.0;
    }
    if let Some((of, rest)) = readout.heave {
        let rest = real(rest, 99.0).max(0.0);
        let style = broad(30.0, if rest > 0.0 { faint(CREAM, 0.8) } else { YELLOW });
        let words = if rest > 0.0 { format!("READY IN {:.0}", rest.ceil()) } else { does(of).into() };
        // The key goes down and up while there is something to press it for.
        let sunk = if rest <= 0.0 && blink(readout.now, 3.0) { 4.0 } else { 0.0 };
        let long = measure(&words, &style).x;
        let at = Vec2::new(middle - (long + 74.0) * 0.5, down);
        cap(canvas, at + Vec2::new(0.0, sunk), "E", 54.0, if rest > 0.0 { 0.45 } else { 1.0 });
        canvas.text(at + Vec2::new(74.0, 14.0), &words, &style);
        down += 72.0;
    }
    // Side by side, or they would come down over the bus.
    let mut signs = Vec::new();
    if let Some(ahead) = readout.spikes_ahead {
        signs.push((spikes(ahead), if blink(readout.now, 2.5) { AMBER } else { YELLOW }, true));
    }
    if readout.laser {
        signs.push(("LASER ON YOU".into(), if blink(readout.now, 5.0) { RED } else { [0.72, 0.08, 0.05, 1.0] }, false));
    }
    let all: f32 = signs.iter().map(|(words, ..)| warning_long(words) + 22.0).sum::<f32>() - 22.0;
    let mut from = middle - all * 0.5;
    for (words, ink, teeth) in signs {
        warning(canvas, Vec2::new(from, down), &words, ink, teeth);
        from += warning_long(&words) + 22.0;
    }

    // What was just scored for.
    let mut line = 0.0;
    for (what, age) in readout.pops.iter().rev() {
        let age = real(*age, 100.0).max(0.0);
        if age > 2.2 || line > 4.0 {
            continue;
        }
        let shown = part((2.2 - age) / 0.5);
        let grown = 1.0 + 0.35 * (1.0 - part(age / 0.16));
        let style = broad(27.0 * grown, YELLOW).edge(4.6, EDGE);
        let style = Style { ink: faint(YELLOW, shown), edge_ink: faint(EDGE, shown), ..style };
        snug(canvas, Vec2::new(middle + 250.0, high * 0.47 - line * 46.0 - age * 14.0), &what.to_uppercase(), 330.0, style);
        line += 1.0;
    }

    let hint = part(readout.hint);
    if hint > 0.0 {
        let style = broad(16.0, CREAM);
        let style = Style { ink: faint(CREAM, hint), edge_ink: faint(EDGE, hint), ..style };
        let mut at = Vec2::new(middle - 430.0, 108.0);
        for (keys, does) in [(&["W", "A", "S", "D"][..], "DRIVE"), (&["SPACE"], "HANDBRAKE"), (&["SHIFT"], "NITRO"), (&["E"], "GET UNSTUCK")] {
            for key in keys {
                at.x += cap(canvas, at, key, 26.0, hint) + 5.0;
            }
            at.x += canvas.text(at + Vec2::new(5.0, 5.0), does, &style) + 32.0;
        }
    }
}

/// How strongly a banner shows after so long: in quickly, out slowly.
fn banner_strength(age: f32) -> f32 {
    let age = real(age, 100.0).max(0.0);
    part(age / 0.2 + 0.05).min(part((4.0 - age) / 0.7))
}

fn spikes(ahead: f32) -> String {
    format!("SPIKES {} M", (real(ahead, 9_999.0).max(0.0) / 10.0).round() as u32 * 10)
}

const WARNING: f32 = 25.0;

fn warning_long(words: &str) -> f32 {
    measure(words, &Style::broad(WARNING, COAL).weight(4.6)).x + 92.0
}

/// A plate with a sign and a few words. The sign is a strip's teeth, or a gun's sight.
fn warning(canvas: &mut Canvas, at: Vec2, words: &str, ink: Ink, teeth: bool) {
    let style = Style::broad(WARNING, COAL).weight(4.6);
    let size = Vec2::new(warning_long(words), 48.0);
    canvas.fill(at - Vec2::splat(4.0), size + Vec2::splat(8.0), 12.0, COAL);
    canvas.fill(at, size, 8.0, ink);
    let ink = if ink[1] < 0.3 { CREAM } else { COAL };
    let sign = at + Vec2::new(35.0, 24.0);
    if teeth {
        for i in -1..=1 {
            let x = i as f32 * 12.5;
            canvas.triangle(sign + Vec2::new(x - 6.0, 11.0), sign + Vec2::new(x, -13.0), sign + Vec2::new(x + 6.0, 11.0), ink);
        }
    } else {
        canvas.ring(sign, 10.0, 3.0, ink);
        canvas.disc(sign, 3.6, ink);
        for i in 0..4 {
            let way = compass(TAU * 0.25 * i as f32);
            canvas.line(sign + way * 8.0, sign + way * 16.0, 3.0, ink);
        }
    }
    canvas.text(at + Vec2::new(66.0, 11.5), words, &Style { ink, ..style });
}

/// Which side a car is coming from: chevrons on a ring about the bus, pointing at it.
fn ram(canvas: &mut Canvas, middle: Vec2, from: f32, now: f32) {
    let way = compass(real(from, 1.0e4));
    let across = Vec2::new(-way.y, way.x);
    let at = middle + way * Vec2::new(245.0, 250.0);
    let near = (real(now, 1.0e6) * 3.0).fract();
    for i in 0..3 {
        let step = (2 - i) as f32;
        let shown = 1.0 - ((near * 3.0 - step).rem_euclid(3.0) / 3.0) * 0.7;
        let tip = at - way * (30.0 - step * 26.0);
        let points = [tip + way * 24.0 + across * 45.0, tip, tip + way * 24.0 - across * 45.0];
        canvas.path(&points, false, 19.0, faint(EDGE, shown));
        canvas.path(&points, false, 12.0, faint(RED, shown));
    }
}

/// The colour a power goes by, as an ink.
fn ink_of(kind: Power) -> Ink {
    // Paler than its light, to be read.
    let [r, g, b] = kind.colour();
    blend([r, g, b, 1.0], CREAM, 0.12)
}

fn metres(far: f32) -> String {
    format!("{} M", (real(far, 9_999.0).max(0.0) / 10.0).round() as u32 * 10)
}

/// A power's sign, about `size` across.
fn sign_of(canvas: &mut Canvas, kind: Power, at: Vec2, size: f32, ink: Ink) {
    let k = size / 20.0;
    let p = |x: f32, y: f32| at + Vec2::new(x, y) * k;
    match kind {
        Power::Nitro => {
            // A flame.
            canvas.shape(&[p(0.0, -10.0), p(5.0, -2.0), p(6.5, 4.0), p(3.5, 9.0), p(-3.5, 9.0), p(-6.5, 4.0), p(-5.0, -2.0)], ink);
            canvas.shape(&[p(0.0, 0.0), p(2.6, 5.0), p(0.0, 8.0), p(-2.6, 5.0)], COAL);
        }
        Power::Tyres => {
            canvas.ring(at, 6.6 * k, 4.2 * k, ink);
            for i in 0..8 {
                let way = compass(TAU * i as f32 / 8.0);
                canvas.line(at + way * 8.0 * k, at + way * 11.0 * k, 2.8 * k, ink);
            }
        }
        Power::Blade => {
            for (x, wide) in [(-3.0, 3.6), (4.5, 3.6)] {
                canvas.path(&[p(x - 3.0, -8.5), p(x + 4.0, 0.0), p(x - 3.0, 8.5)], false, wide * k, ink);
            }
        }
    }
}

/// What the bus has, a row for each, going up from `foot`.
fn having(readout: &Readout, canvas: &mut Canvas, foot: Vec2) {
    let mut down = foot.y;
    let full = |[left, most]: [f32; 2]| part(real(left, 999.0) / real(most, 999.0).max(0.1));
    let rows = [(Power::Nitro, full(readout.nitro)), (Power::Tyres, readout.bands[0].min(9) as f32), (Power::Blade, full(readout.blade))];
    for (kind, left) in rows {
        if left <= 0.0 {
            continue;
        }
        down -= 50.0;
        let ink = ink_of(kind);
        let at = Vec2::new(foot.x, down);
        // Nearly gone, or being used.
        let busy = kind == Power::Nitro && readout.burning;
        let going = kind != Power::Tyres && left < 0.25 && !blink(readout.now, 5.0);
        canvas.fill(at, Vec2::new(232.0, 42.0), 9.0, faint(COAL, 0.86));
        if busy {
            canvas.outline(at, Vec2::new(232.0, 42.0), 9.0, 2.6, ink);
        }
        sign_of(canvas, kind, at + Vec2::new(24.0, 21.0), 25.0, ink);
        let long = canvas.text(at + Vec2::new(48.0, 7.0), kind.name(), &Style::broad(14.0, CREAM).weight(2.5));
        let bar = at + Vec2::new(48.0, 28.0);
        if kind == Power::Tyres {
            for i in 0..readout.bands[1].clamp(1, 9) {
                let pip = bar + Vec2::new(i as f32 * 26.0, 0.0);
                canvas.fill(pip, Vec2::new(21.0, 7.0), 3.0, if i < readout.bands[0] { ink } else { faint(CREAM, 0.25) });
            }
        } else {
            canvas.fill(bar, Vec2::new(170.0, 7.0), 3.5, faint(CREAM, 0.25));
            canvas.fill(bar, Vec2::new((170.0 * left).max(7.0), 7.0), 3.5, if going { CREAM } else { ink });
        }
        if kind == Power::Nitro {
            cap(canvas, at + Vec2::new(58.0 + long, 4.0), "SHIFT", 18.0, 1.0);
        }
    }
}

/// Over what there is to drive through, where it is seen, what it is and how far.
fn staked(readout: &Readout, canvas: &mut Canvas, plain: bool) {
    let Some((place, kind, Some(at))) = readout.prize else { return };
    let far = real(place.length(), 9_999.0);
    // Close to, there is no mistaking it, and it would only be in the way.
    if far < 28.0 {
        return;
    }
    let sheet = Vec2::new(canvas.width, canvas.height);
    let at = (Vec2::new(real(at.x, 50.0), real(at.y, 50.0)) * sheet).clamp(Vec2::new(150.0, 150.0), sheet - Vec2::new(150.0, 300.0));
    let ink = if plain { WHITE } else { ink_of(kind) };
    canvas.disc(at, 21.0, if plain { BLACK } else { faint(COAL, 0.9) });
    canvas.ring(at, 20.0, 2.6, ink);
    sign_of(canvas, kind, at, 22.0, ink);
    let style = if plain { read(17.0) } else { broad(17.0, ink) };
    canvas.text(at + Vec2::new(0.0, 29.0), &metres(far), &style.middle());
}

/// The small round map: the bus in the middle, going up.
fn map(readout: &Readout, canvas: &mut Canvas, middle: Vec2, radius: f32) {
    /// How many metres from the middle to the rim.
    const REACH: f32 = 170.0;
    let k = radius / REACH;
    canvas.disc(middle, radius + 5.0, COAL);
    canvas.disc(middle, radius, [0.15, 0.14, 0.115, 1.0]);
    canvas.ring(middle, radius * 0.5, 1.4, faint(CREAM, 0.16));
    for road in readout.roads.iter().take(600) {
        if let Some([a, b]) = inside(road[0], road[1], REACH) {
            canvas.line(middle + a * k, middle + b * k, 5.0, faint(CREAM, 0.55));
        }
    }
    for &spike in readout.spikes.iter().take(32) {
        if spike.is_finite() && spike.length() < REACH * 0.94 {
            let at = middle + spike * k;
            let sign = [at + Vec2::new(0.0, -9.0), at + Vec2::new(8.5, 6.5), at + Vec2::new(-8.5, 6.5)];
            canvas.path(&sign, true, 4.0, COAL);
            canvas.shape(&sign, AMBER);
        }
    }
    for &(place, kind) in readout.police.iter().take(64) {
        if !place.is_finite() {
            continue;
        }
        let far = place.length();
        let ink = if blink(readout.now + far * 0.01, 2.0) { BLUE } else { RED };
        if far > REACH * 0.95 {
            // Off the map: a tooth on the rim says which way.
            let way = place / far.max(1.0);
            let across = Vec2::new(-way.y, way.x);
            let tip = middle + way * (radius - 1.0);
            canvas.triangle(tip, tip - way * 12.0 + across * 6.0, tip - way * 12.0 - across * 6.0, ink);
            continue;
        }
        let at = middle + place * k;
        match kind {
            Kind::Armour => {
                canvas.fill(at - Vec2::splat(9.0), Vec2::splat(18.0), 2.0, COAL);
                canvas.fill(at - Vec2::splat(6.5), Vec2::splat(13.0), 1.0, ink);
            }
            Kind::Car | Kind::Truck => {
                let size = if kind == Kind::Car { 5.4 } else { 6.4 };
                canvas.disc(at, size + 2.4, COAL);
                canvas.disc(at, size, ink);
            }
        }
    }
    if let Some((place, kind, _)) = readout.prize.filter(|(place, ..)| place.is_finite()) {
        // Always on it: at the rim if it is further off.
        let far = place.length().max(1.0);
        let at = middle + place * (far.min(REACH * 0.93) / far) * k;
        let size = 15.0 + 4.0 * swell(readout.now, 1.4);
        canvas.disc(at, size * 0.86, COAL);
        canvas.ring(at, size * 0.8, 2.0, ink_of(kind));
        sign_of(canvas, kind, at, size, ink_of(kind));
    }
    let bus = [(0.0, -13.0), (8.5, 10.0), (0.0, 5.5), (-8.5, 10.0)].map(|(x, y)| middle + Vec2::new(x, y));
    canvas.path(&bus, true, 5.0, COAL);
    canvas.triangle(bus[0], bus[1], bus[2], YELLOW);
    canvas.triangle(bus[0], bus[2], bus[3], YELLOW);
    canvas.ring(middle, radius, 3.4, CREAM);
    let north = middle + compass(-real(readout.heading, 1.0e4)) * radius;
    canvas.disc(north, 14.0, COAL);
    canvas.text(north - Vec2::new(0.0, 7.0), "N", &Style::broad(14.0, YELLOW).middle());
}

/// The piece of a line that lies within `reach` of nought, if any does.
fn inside(a: Vec2, b: Vec2, reach: f32) -> Option<[Vec2; 2]> {
    if !(a.is_finite() && b.is_finite() && a.abs().max_element() < 1.0e5 && b.abs().max_element() < 1.0e5) {
        return None;
    }
    let along = b - a;
    let squared = along.length_squared();
    if squared < 1e-6 {
        return None;
    }
    // Where along it the circle is crossed.
    let half = a.dot(along) / squared;
    let under = half * half - (a.length_squared() - reach * reach) / squared;
    if under <= 0.0 {
        return None;
    }
    let (from, to) = ((-half - under.sqrt()).max(0.0), (-half + under.sqrt()).min(1.0));
    (from < to).then(|| [a + along * from, a + along * to])
}

const LETTERS_A_SECOND: f32 = 38.0;
const HEARD_FOR: f32 = 9.0;

/// How old a message is, while it is up.
fn heard(message: &(String, f32)) -> Option<f32> {
    let age = real(message.1, 1.0e4).max(0.0);
    (age < HEARD_FOR && !message.0.is_empty()).then_some(age)
}

/// The radio, a letter at a time. The newest is lowest.
fn dispatch(readout: &Readout, canvas: &mut Canvas, at: Vec2, long: f32, air: bool) {
    let mut said: Vec<(&str, f32)> = readout.messages.iter().filter_map(|m| Some((m.0.as_str(), heard(m)?))).collect();
    if said.is_empty() {
        return;
    }
    said.sort_by(|a, b| b.1.total_cmp(&a.1));
    let (ink, edge) = if air { (WHITE, BLACK) } else { (CREAM, EDGE) };
    let mut down = at.y;
    if !air {
        canvas.text(Vec2::new(at.x + 20.0, down), "DISPATCH", &broad(16.0, YELLOW));
        let talking = said.last().is_some_and(|(text, age)| age * LETTERS_A_SECOND < text.chars().count() as f32);
        canvas.disc(Vec2::new(at.x + 6.0, down + 8.0), 5.0, if talking && blink(readout.now, 3.0) { RED } else { faint(YELLOW, 0.5) });
        down += 34.0;
    }
    let style = Style::plain(17.0, ink).edge(2.4, edge);
    let across = ((long + style.spacing) / (measure("M", &style).x + style.spacing)).max(8.0) as usize;
    // The newest that there is room for, each whole.
    let mut set: Vec<(Vec<String>, f32)> = Vec::new();
    let mut room = 8;
    for &(text, age) in said.iter().rev().take(4) {
        let lines = wrapped(&text.to_uppercase(), across, 6);
        if lines.len() > room {
            break;
        }
        room -= lines.len();
        set.push((lines, age));
    }
    for (lines, age) in set.into_iter().rev() {
        let shown = part((HEARD_FOR - age) / 1.2);
        let style = Style { ink: faint(ink, shown), edge_ink: faint(edge, shown), ..style };
        let typed = (age * LETTERS_A_SECOND) as usize;
        let whole = lines.iter().map(|line| line.chars().count() + 1).sum::<usize>() - 1;
        let mut gone = 0;
        for line in lines {
            let letters: String = line.chars().take(typed.saturating_sub(gone)).collect();
            let end = canvas.text(Vec2::new(at.x, down), &letters, &style);
            let count = line.chars().count();
            if typed < whole && (gone..=gone + count).contains(&typed) {
                canvas.fill(Vec2::new(at.x + end + if letters.is_empty() { 0.0 } else { 6.0 }, down), Vec2::new(10.0, 17.0), 0.0, style.ink);
            }
            gone += count + 1;
            down += 27.0;
        }
        down += 5.0;
    }
}

/// Words set in lines of so many letters, and no more lines than `most`.
fn wrapped(text: &str, across: usize, most: usize) -> Vec<String> {
    let mut lines: Vec<String> = vec![String::new()];
    for word in text.split_whitespace() {
        let word: String = word.chars().take(across).collect();
        let last = lines.last_mut().expect("there is always a line");
        if last.is_empty() {
            *last = word;
        } else if last.chars().count() + 1 + word.chars().count() <= across {
            last.push(' ');
            last.push_str(&word);
        } else if lines.len() < most {
            lines.push(word);
        } else {
            break;
        }
    }
    lines
}

// ---------------------------------------------------------------------------------------------
// The helicopter's.

fn read(size: f32) -> Style {
    Style::plain(size, WHITE).edge((size * 0.13).clamp(2.2, 4.0), BLACK)
}

/// A white line with a black edge.
fn trace(canvas: &mut Canvas, points: &[Vec2], closed: bool, width: f32) {
    canvas.path(points, closed, width + 3.4, BLACK);
    canvas.path(points, closed, width, WHITE);
}

fn stamp_long(words: &str) -> f32 {
    measure(words, &Style::plain(22.0, WHITE).weight(3.4)).x + 36.0
}

/// Words cut out of a white plate, or the plate's outline round white words. Says where its
/// right side is.
fn stamped(canvas: &mut Canvas, top: Vec2, words: &str, on: bool) -> f32 {
    // Black on white looks thinner than white on black.
    let style = Style::plain(22.0, if on { BLACK } else { WHITE }).weight(if on { 3.7 } else { 2.9 }).middle();
    let size = Vec2::new(stamp_long(words), 42.0);
    let at = top - Vec2::new(size.x * 0.5, 0.0);
    canvas.fill(at - Vec2::splat(3.0), size + Vec2::splat(6.0), 0.0, BLACK);
    if on {
        canvas.fill(at, size, 0.0, WHITE);
    } else {
        canvas.outline(at, size, 0.0, 2.6, WHITE);
    }
    canvas.text(at + Vec2::new(size.x * 0.5, 10.0), words, &style);
    at.x + size.x
}

fn air(readout: &Readout, canvas: &mut Canvas) {
    const IN: f32 = 54.0;
    let (wide, high) = (canvas.width, canvas.height);
    let middle = canvas.middle();
    let (left, right, floor) = (IN, wide - IN, high - IN);

    // The tube: dark toward the sides, and drawn in lines.
    let (on, off) = (faint(BLACK, 0.62), faint(BLACK, 0.0));
    canvas.wash(Vec2::ZERO, Vec2::new(wide, high * 0.2), [on, on, off, off]);
    canvas.wash(Vec2::new(0.0, high * 0.74), Vec2::new(wide, high * 0.26), [off, off, on, on]);
    canvas.wash(Vec2::ZERO, Vec2::new(wide * 0.14, high), [on, off, off, on]);
    canvas.wash(Vec2::new(wide * 0.86, 0.0), Vec2::new(wide * 0.14, high), [off, on, on, off]);
    // Whole pixels apart, or they would beat against the screen's own.
    let every = canvas.pixel * (4.0 / canvas.pixel).round().max(3.0);
    let lines = (high / every) as usize;
    for i in 0..lines {
        let ink = faint(BLACK, 0.13);
        canvas.wash(Vec2::new(0.0, i as f32 * every), Vec2::new(wide, canvas.pixel), [ink; 4]);
    }

    // Corners round it all.
    for (corner, x, y) in [(Corner::TopLeft, 1.0, 1.0), (Corner::TopRight, -1.0, 1.0), (Corner::BottomLeft, 1.0, -1.0), (Corner::BottomRight, -1.0, -1.0)] {
        let at = canvas.corner(corner, 26.0, 26.0);
        trace(canvas, &[at + Vec2::new(0.0, 46.0 * y), at, at + Vec2::new(46.0 * x, 0.0)], false, 3.0);
    }

    // Who is looking, and when.
    canvas.text(Vec2::new(left, IN), UNIT, &read(25.0));
    let style = read(19.0);
    canvas.text(Vec2::new(left, IN + 42.0), &fitted(&readout.clock.to_uppercase(), 300.0, &style), &style);
    dispatch(readout, canvas, Vec2::new(left, IN + 92.0), (middle.x - 410.0 - left).clamp(270.0, 500.0), true);

    // What is looked at.
    let rows = [
        ("GRID", square(readout.target)),
        ("SPEED", format!("{} MPH", mph(readout.speed))),
        ("COURSE", degrees(readout.heading)),
        ("RANGE", format!("{} M", real(readout.range, 99_999.0).max(0.0).round())),
        ("HEIGHT", format!("{} M", real(readout.camera_height, 99_999.0).round())),
    ];
    for (i, (name, value)) in rows.iter().enumerate() {
        let down = IN + i as f32 * 33.0;
        canvas.text(Vec2::new(right - 196.0, down + 2.0), name, &read(16.0).right());
        canvas.text(Vec2::new(right, down), value, &read(20.0).right());
    }
    if let Some(fps) = &readout.fps {
        let style = read(14.0).right();
        canvas.text(Vec2::new(right, IN + 180.0), &fitted(fps, 320.0, &style), &style);
    }

    tape(canvas, Vec2::new(middle.x, IN), real(readout.camera_heading, 1.0e4));

    // The middle of the picture.
    for i in 0..4 {
        let way = compass(TAU * 0.25 * i as f32);
        trace(canvas, &[middle + way * 13.0, middle + way * 44.0], false, 2.4);
        let across = Vec2::new(-way.y, way.x);
        trace(canvas, &[middle + way * 44.0 - across * 7.0, middle + way * 44.0 + across * 7.0], false, 2.4);
    }

    staked(readout, canvas, true);
    if let Some(at) = readout.target_at {
        follow(readout, canvas, at);
    }
    // What it has been seen to take.
    let mut down = IN + 220.0;
    let time = |[left, _]: [f32; 2]| format!("{:.1} S", real(left, 999.0).max(0.0));
    for (name, has, much, lit) in [("NITRO", readout.nitro[0] > 0.0, time(readout.nitro), readout.burning), ("TYRES", readout.bands[0] > 0, format!("{} LEFT", readout.bands[0]), false), ("RAM", readout.blade[0] > 0.0, time(readout.blade), true)] {
        if has {
            canvas.text(Vec2::new(right - 196.0, down + 2.0), name, &read(16.0).right());
            if !lit || blink(readout.now, 4.0) {
                canvas.text(Vec2::new(right, down), &much, &read(20.0).right());
            }
            down += 33.0;
        }
    }

    // The camera's two dials.
    let dial = Vec2::new(left + 74.0, floor - 108.0);
    canvas.ring(dial, 62.0, 5.8, BLACK);
    canvas.ring(dial, 62.0, 2.4, WHITE);
    for i in 0..12 {
        let way = compass(TAU * i as f32 / 12.0);
        trace(canvas, &[dial + way * if i % 3 == 0 { 48.0 } else { 54.0 }, dial + way * 60.0], false, 2.0);
    }
    let way = compass(real(readout.camera_heading, 1.0e4));
    let across = Vec2::new(-way.y, way.x);
    // The cone it sees, from the middle.
    canvas.shape(&[dial, dial + way * 57.0 + across * 17.0, dial + way * 60.0, dial + way * 57.0 - across * 17.0], WHITE);
    canvas.fill(dial - Vec2::splat(6.0), Vec2::splat(12.0), 0.0, BLACK);
    canvas.fill(dial - Vec2::splat(3.4), Vec2::splat(6.8), 0.0, WHITE);
    canvas.text(Vec2::new(dial.x, floor - 18.0), &format!("AZ {}", degrees(readout.camera_heading)), &read(18.0).middle());

    let pivot = Vec2::new(dial.x + 116.0, dial.y - 46.0);
    let down = real(readout.camera_down, PI * 0.5);
    canvas.arc(pivot, 100.0, PI * 0.5, PI, 5.8, BLACK);
    canvas.arc(pivot, 100.0, PI * 0.5, PI, 2.4, WHITE);
    for i in 0..=6 {
        let way = compass(PI * 0.5 + PI * 0.5 * i as f32 / 6.0);
        trace(canvas, &[pivot + way * if i % 3 == 0 { 84.0 } else { 92.0 }, pivot + way * 100.0], false, 2.0);
    }
    let way = compass(PI * 0.5 + down.max(0.0));
    let across = Vec2::new(-way.y, way.x);
    trace(canvas, &[pivot, pivot + way * 74.0], false, 3.0);
    let tip = pivot + way * 82.0;
    canvas.path(&[tip, tip - way * 18.0 + across * 7.0, tip - way * 18.0 - across * 7.0], true, 3.4, BLACK);
    canvas.triangle(tip, tip - way * 18.0 + across * 7.0, tip - way * 18.0 - across * 7.0, WHITE);
    canvas.fill(pivot - Vec2::splat(6.0), Vec2::splat(12.0), 0.0, BLACK);
    canvas.fill(pivot - Vec2::splat(3.4), Vec2::splat(6.8), 0.0, WHITE);
    canvas.text(Vec2::new(pivot.x + 50.0, floor - 18.0), &format!("EL {:+03.0}°", -down.to_degrees() + 0.0), &read(18.0).middle());

    // How the bus is.
    let gauge = Vec2::new(right - 122.0, floor - 48.0);
    tilt_gauge(canvas, readout, gauge, 108.0, true);
    canvas.text(Vec2::new(gauge.x, floor - 18.0), &format!("LEAN {:02.0}°", real(readout.tilt, PI).to_degrees().abs()), &read(18.0).middle());
    bus_above(canvas, readout, Vec2::new(right - 292.0, floor - 92.0), 0.95, true);
    canvas.text(Vec2::new(right - 292.0, floor - 18.0), "TYRES", &read(18.0).middle());

    // How the chase is.
    let stage = readout.stage.clamp(0, 4);
    if stage > 0 {
        let style = read(20.0).middle();
        let name = fitted(&format!("STAGE {stage}  {}", readout.stage_name.to_uppercase()), 460.0, &style);
        canvas.text(Vec2::new(middle.x, floor - 98.0), &name, &style);
        let each = Vec2::new(17.0, 13.0);
        let lit = (part(readout.heat) * 16.0).round() as usize;
        for i in 0..16 {
            let at = Vec2::new(middle.x + (i as f32 - 8.0) * 23.0 + 3.0, floor - 64.0);
            canvas.fill(at - Vec2::splat(2.0), each + Vec2::splat(4.0), 0.0, BLACK);
            if i < lit {
                canvas.fill(at, each, 0.0, WHITE);
            } else {
                canvas.outline(at, each, 0.0, 1.8, faint(WHITE, 0.8));
            }
        }
    }
    let line = format!("{}   {}   SCORE {}", clock(readout.time_s), miles(readout.distance_m), thousands(readout.score));
    snug(canvas, Vec2::new(middle.x, floor - 18.0), &line, 640.0, read(18.0).middle());

    // Warnings, under the tape.
    let mut down = 186.0;
    if let Some((name, line, age)) = &readout.banner {
        if banner_strength(*age) > 0.0 {
            // Flickers as it comes, then holds.
            let style = read(34.0).middle();
            if real(*age, 100.0) > 0.7 || blink(*age, 8.0) {
                snug(canvas, Vec2::new(middle.x, down), &name.to_uppercase(), 700.0, style);
            }
            snug(canvas, Vec2::new(middle.x, down + 54.0), &line.to_uppercase(), 760.0, read(18.0).middle());
            down += 98.0;
        }
    }
    let on = blink(readout.now, 2.5);
    for (value, word) in [(readout.rolled, "ON ITS SIDE"), (readout.boxed, "BOXED IN")] {
        let full = part(value);
        if full > 0.0 {
            // How full, in blocks in the room left after the words.
            let on = on || full < 0.5;
            let right = stamped(canvas, Vec2::new(middle.x, down), &format!("{word}         "), on);
            let ink = if on { BLACK } else { WHITE };
            for i in 0..6 {
                let at = Vec2::new(right - 152.0 + i as f32 * 23.0, down + 11.0);
                if (i as f32) < full * 6.0 {
                    canvas.fill(at, Vec2::new(16.0, 20.0), 0.0, ink);
                } else {
                    canvas.outline(at, Vec2::new(16.0, 20.0), 0.0, 2.2, ink);
                }
            }
            down += 58.0;
        }
    }
    if let Some((of, rest)) = readout.heave {
        let rest = real(rest, 99.0).max(0.0);
        let words = if rest > 0.0 { format!("READY IN {:.0}", rest.ceil()) } else { format!("PRESS E: {}", does(of)) };
        stamped(canvas, Vec2::new(middle.x, down), &words, on && rest <= 0.0);
        down += 58.0;
    }
    // The rest in a row, clear of the bus.
    let mut signs = Vec::new();
    if let Some(ahead) = readout.spikes_ahead {
        signs.push((spikes(ahead), on));
    }
    if readout.laser {
        signs.push(("GUNNER AIMING".into(), !on));
    }
    if readout.ram.is_some() {
        signs.push(("RAM COMING".into(), on));
    }
    let all: f32 = signs.iter().map(|(words, _)| stamp_long(words) + 18.0).sum::<f32>() - 18.0;
    let mut from = middle.x - all * 0.5;
    for (words, on) in signs {
        let long = stamp_long(&words);
        stamped(canvas, Vec2::new(from + long * 0.5, down), &words, on);
        from += long + 18.0;
    }

    let hurt = part(readout.hurt);
    if hurt > 0.0 {
        // A hit breaks up the picture.
        for i in 0..7 {
            let at = ((i * 37 % 97) as f32 / 97.0 + real(readout.now, 1.0e4) * 1.7).fract().abs() * (high - 20.0);
            let ink = faint(WHITE, 0.3 * hurt);
            canvas.wash(Vec2::new(0.0, at), Vec2::new(wide, 3.0 + (i % 3) as f32 * 5.0), [ink; 4]);
        }
    }
}

/// The band of bearings along the top: what the camera looks along is over the mark.
fn tape(canvas: &mut Canvas, top: Vec2, heading: f32) {
    const HALF: f32 = 250.0;
    const EACH: f32 = 6.2;
    let facing = heading.to_degrees().rem_euclid(360.0);
    let rail = top.y + 44.0;
    trace(canvas, &[Vec2::new(top.x - HALF, rail), Vec2::new(top.x + HALF, rail)], false, 2.4);
    let reach = (HALF / EACH) as i32;
    for mark in (facing as i32 - reach)..=(facing as i32 + reach + 1) {
        if mark.rem_euclid(5) != 0 {
            continue;
        }
        let off = (mark as f32 - facing) * EACH;
        if off.abs() > HALF - 2.0 {
            continue;
        }
        let long = if mark.rem_euclid(10) == 0 { 15.0 } else { 8.0 };
        trace(canvas, &[Vec2::new(top.x + off, rail - long), Vec2::new(top.x + off, rail)], false, 2.2);
        if mark.rem_euclid(30) == 0 && off.abs() < HALF - 26.0 {
            let mark = mark.rem_euclid(360);
            let name = match mark {
                0 => "N".into(),
                90 => "E".into(),
                180 => "S".into(),
                270 => "W".into(),
                other => format!("{other:03}"),
            };
            canvas.text(Vec2::new(top.x + off, top.y), &name, &read(18.0).middle());
        }
    }
    let at = Vec2::new(top.x, rail + 5.0);
    let mark = [at, at + Vec2::new(9.0, 14.0), at + Vec2::new(-9.0, 14.0)];
    canvas.path(&mark, true, 4.0, BLACK);
    canvas.shape(&mark, WHITE);
    let style = Style::plain(20.0, WHITE).middle();
    let size = Vec2::new(86.0, 36.0);
    canvas.fill(at + Vec2::new(-size.x * 0.5, 17.0), size, 0.0, BLACK);
    canvas.outline(at + Vec2::new(-size.x * 0.5, 17.0), size, 0.0, 2.4, WHITE);
    canvas.text(at + Vec2::new(4.0, 25.0), &degrees(heading), &style);
}

/// Brackets that stay on the bus, or a mark at the side of the picture it went out by.
fn follow(readout: &Readout, canvas: &mut Canvas, at: Vec2) {
    let sheet = Vec2::new(canvas.width, canvas.height);
    let at = Vec2::new(real(at.x, 50.0), real(at.y, 50.0)) * sheet;
    let (low, high) = (Vec2::new(120.0, 240.0), sheet - Vec2::new(120.0, 260.0));
    let kept = at.clamp(low, high);
    let middle = canvas.middle();
    if kept != at && (at - middle).length() > 1.0 {
        let way = (at - middle).normalize();
        let across = Vec2::new(-way.y, way.x);
        for back in [0.0, 24.0] {
            let tip = kept - way * back;
            trace(canvas, &[tip - way * 22.0 + across * 24.0, tip, tip - way * 22.0 - across * 24.0], false, 5.0);
        }
        return;
    }
    let half = Vec2::new(82.0, 56.0);
    for (x, y) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
        let corner = at + half * Vec2::new(x, y);
        trace(canvas, &[corner - Vec2::new(0.0, 24.0 * y), corner, corner - Vec2::new(24.0 * x, 0.0)], false, 3.4);
    }
    canvas.text(at + Vec2::new(half.x + 14.0, -half.y), "BUS", &read(18.0));
    let mut down = -half.y + 28.0;
    for (what, age) in readout.pops.iter().rev().take(3) {
        if (0.0..2.2).contains(age) {
            let style = read(17.0);
            canvas.text(at + Vec2::new(half.x + 14.0, down), &fitted(&what.to_uppercase(), 260.0, &style), &style);
            down += 28.0;
        }
    }
    // Which way a car is coming at it from. The camera looks along its own heading, so what is
    // ahead of the bus is turned by how the two differ.
    if let Some(from) = readout.ram.filter(|_| blink(readout.now, 5.0)) {
        let turn = real(from, 1.0e4) + real(readout.heading, 1.0e4) - real(readout.camera_heading, 1.0e4);
        let way = compass(turn);
        let across = Vec2::new(-way.y, way.x);
        for out in [118.0, 138.0] {
            let tip = at + way * out;
            trace(canvas, &[tip + way * 15.0 + across * 22.0, tip, tip + way * 15.0 - across * 22.0], false, 4.5);
        }
    }
}

// ---------------------------------------------------------------------------------------------
// The title and the rest: lettering down the side of a school bus.

/// A band of the bus's side across the whole picture: yellow, with a black rail along the top
/// and another along the foot. The lettering goes between.
fn side(canvas: &mut Canvas, top: f32, foot: f32) {
    let wide = canvas.width;
    let (light, deep) = ([1.0, 0.79, 0.12, 1.0], [0.97, 0.67, 0.02, 1.0]);
    let rail = |canvas: &mut Canvas, at: f32, high: f32| canvas.wash(Vec2::new(0.0, at), Vec2::new(wide, high), [COAL; 4]);
    // What it shades under it.
    let (on, off) = (faint(COAL, 0.8), faint(COAL, 0.0));
    canvas.wash(Vec2::new(0.0, foot), Vec2::new(wide, 34.0), [on, on, off, off]);
    canvas.wash(Vec2::new(0.0, top), Vec2::new(wide, foot - top), [light, light, deep, deep]);
    rail(canvas, top, 5.0);
    rail(canvas, top + 22.0, 13.0);
    rail(canvas, foot - 35.0, 13.0);
    rail(canvas, foot - 5.0, 5.0);
}

/// A school bus's two warning lights, one lit and then the other.
fn lamps(canvas: &mut Canvas, at: Vec2, radius: f32, now: f32) {
    let on = blink(now, 1.1);
    for (i, ink) in [(0, AMBER), (1, RED)] {
        let middle = at + Vec2::new(i as f32 * radius * 2.7, 0.0);
        let lit = on == (i == 0);
        canvas.disc(middle, radius * 1.22, COAL);
        canvas.disc(middle, radius, if lit { ink } else { blend(ink, COAL, 0.62) });
        if lit {
            canvas.disc(middle, radius * 0.62, blend(ink, CREAM, 0.35));
            canvas.disc(middle, radius * 0.34, blend(ink, CREAM, 0.8));
        }
    }
}

/// Lettering in black on the yellow, as large as it may be, its middle at `down`.
fn lettering(canvas: &mut Canvas, left: f32, down: f32, words: &str, size: f32, long: f32) -> f32 {
    let style = Style::broad(size, COAL).weight(size * 0.215);
    let by = (long / measure(words, &style).x.max(1.0)).min(1.0);
    let style = Style { size: size * by, weight: style.weight * by, spacing: style.spacing * by, ..style };
    canvas.text(Vec2::new(left, down - style.size * 0.5), words, &style)
}

/// What pressing the key does.
fn does(of: Use) -> &'static str {
    match of {
        Use::Up => "ROLL BACK UP",
        Use::Out => "BREAK OUT",
    }
}

/// A key, or a button of the pad. Says how wide it was.
fn cap(canvas: &mut Canvas, at: Vec2, name: &str, high: f32, shown: f32) -> f32 {
    let size = high * 0.5;
    let style = Style::broad(size, faint(COAL, shown)).weight(size * 0.17);
    let wide = (measure(name, &style).x + high * 0.62).max(high);
    canvas.fill(at - Vec2::splat(2.0), Vec2::new(wide, high) + Vec2::new(4.0, 7.0), high * 0.26, faint(COAL, 0.9 * shown));
    canvas.fill(at, Vec2::new(wide, high), high * 0.2, faint(CREAM, shown));
    canvas.text(at + Vec2::new(wide * 0.5, (high - size) * 0.5), name, &style.middle());
    wide
}

/// What each key does, on a dark plate: the keyboard's column and the pad's.
fn controls(canvas: &mut Canvas, at: Vec2) -> Vec2 {
    let each = 36.0;
    let size = Vec2::new(780.0, 78.0 + each * CONTROLS.len() as f32);
    canvas.fill(at, size, 14.0, [0.04, 0.035, 0.03, 0.9]);
    let head = Style::broad(16.0, YELLOW).weight(2.7);
    let (keys, pad) = (at.x + 320.0, at.x + 620.0);
    canvas.text(Vec2::new(keys, at.y + 24.0), "KEYBOARD", &head);
    canvas.text(Vec2::new(pad, at.y + 24.0), "GAMEPAD", &head);
    canvas.line(at + Vec2::new(30.0, 54.0), at + Vec2::new(size.x - 30.0, 54.0), 2.0, faint(CREAM, 0.25));
    for (i, (does, board, buttons)) in CONTROLS.iter().enumerate() {
        let down = at.y + 67.0 + each * i as f32;
        canvas.text(Vec2::new(at.x + 30.0, down + 8.0), does, &Style::broad(17.0, CREAM).weight(2.9));
        for (names, from) in [(board, keys), (buttons, pad)] {
            let mut across = from;
            for name in names.iter() {
                across += cap(canvas, Vec2::new(across, down), name, 32.0, 1.0) + 9.0;
            }
        }
    }
    size
}

/// The picture behind, put into shadow.
fn dim(canvas: &mut Canvas, by: f32) {
    let size = Vec2::new(canvas.width, canvas.height);
    canvas.wash(Vec2::ZERO, size, [faint(COAL, by * 0.86), faint(COAL, by * 0.86), faint(COAL, by), faint(COAL, by)]);
}

const LEFT: f32 = 92.0;

fn title(readout: &Readout, canvas: &mut Canvas) {
    dim(canvas, 0.45);
    let (wide, high) = (canvas.width, canvas.height);
    let top = high * 0.5 - 380.0;
    side(canvas, top, top + 290.0);
    lettering(canvas, LEFT, top + 145.0, "FIELD TRIP", 160.0, wide - LEFT * 2.0 - 235.0);
    lamps(canvas, Vec2::new(wide - LEFT - 128.0, top + 145.0), 34.0, readout.now);
    let line = "ONE SCHOOL BUS, ONE VERY LARGE FLAG, AND EVERY POLICE CAR IN THE COUNTY.";
    snug(canvas, Vec2::new(LEFT, top + 330.0), line, wide - LEFT * 2.0, broad(24.0, CREAM));

    let from = Vec2::new(LEFT, top + 396.0);
    match readout.screen {
        Screen::Making(done) => {
            let done = part(done);
            let road = Vec2::new(LEFT, from.y + 220.0);
            let long = wide - LEFT * 2.0;
            canvas.fill(road - Vec2::new(20.0, 10.0), Vec2::new(long + 40.0, 54.0), 10.0, COAL);
            let dashes = 24;
            for i in 0..dashes {
                let each = long / dashes as f32;
                let at = Vec2::new(road.x + each * (i as f32 + 0.2), road.y + 21.0);
                // Yellow where the bus has been.
                let been = (i as f32 + 0.5) / dashes as f32 <= done;
                canvas.fill(at, Vec2::new(each * 0.6, 6.0), 0.0, if been { YELLOW } else { faint(CREAM, 0.35) });
            }
            bus_beside(canvas, road + Vec2::new((long - 200.0) * done, -4.0), 200.0);
            canvas.text(Vec2::new(LEFT, road.y + 76.0), "MAKING THE COUNTY", &broad(24.0, CREAM));
            canvas.text(Vec2::new(wide - LEFT, road.y + 76.0), &format!("{:.0}%", done * 100.0), &broad(24.0, YELLOW).right());
        }
        _ => {
            let size = controls(canvas, from);
            let right = wide - LEFT;
            let room = right - from.x - size.x - 40.0;
            // To start, and what there is to beat.
            let plate = Vec2::new(room.min(400.0), 88.0);
            let at = Vec2::new(right - plate.x, from.y + size.y - plate.y);
            canvas.fill(at - Vec2::splat(5.0), plate + Vec2::splat(10.0), 17.0, COAL);
            canvas.fill(at, plate, 13.0, blend(YELLOW, CREAM, 0.65 * swell(readout.now, 0.8)));
            let style = Style::broad(30.0, COAL).weight(5.6).middle();
            snug(canvas, at + Vec2::new(plate.x * 0.5, 29.0), "PRESS ENTER", plate.x - 44.0, style);
            if readout.best > 0 {
                canvas.text(Vec2::new(right, from.y + 14.0), "BEST", &broad(20.0, YELLOW).right());
                snug(canvas, Vec2::new(right, from.y + 50.0), &thousands(readout.best), room, broad(58.0, CREAM).right());
            }
        }
    }
}

fn paused(readout: &Readout, canvas: &mut Canvas) {
    dim(canvas, 0.9);
    let (wide, high) = (canvas.width, canvas.height);
    let top = high * 0.5 - 350.0;
    side(canvas, top, top + 210.0);
    lettering(canvas, LEFT, top + 105.0, "PAUSED", 96.0, wide - LEFT * 2.0 - 235.0);
    lamps(canvas, Vec2::new(wide - LEFT - 112.0, top + 105.0), 29.0, readout.now);
    let from = Vec2::new(LEFT, top + 262.0);
    let size = controls(canvas, from);
    let at = Vec2::new(LEFT + size.x + 56.0, from.y + 8.0);
    for (i, (key, does)) in [("P", "GO ON"), ("R", "START AGAIN")].into_iter().enumerate() {
        let at = at + Vec2::new(0.0, i as f32 * 82.0);
        let along = cap(canvas, at, key, 54.0, 1.0);
        canvas.text(at + Vec2::new(along + 24.0, 14.0), does, &broad(26.0, CREAM));
    }
    let below = from.y + size.y;
    canvas.text(Vec2::new(at.x, below - 84.0), "SO FAR", &broad(17.0, YELLOW));
    snug(canvas, Vec2::new(at.x, below - 48.0), &thousands(readout.score), wide - LEFT - at.x, broad(48.0, CREAM));
}

fn over(readout: &Readout, canvas: &mut Canvas, ending: Ending) {
    dim(canvas, 0.86);
    let (wide, high) = (canvas.width, canvas.height);
    let (name, line) = ending.words();
    let top = high * 0.5 - 380.0;
    side(canvas, top, top + 270.0);
    lettering(canvas, LEFT, top + 135.0, name, 146.0, wide - LEFT * 2.0 - 235.0);
    lamps(canvas, Vec2::new(wide - LEFT - 128.0, top + 135.0), 34.0, readout.now);
    canvas.text(Vec2::new(LEFT, top + 306.0), line, &broad(24.0, CREAM));

    // The score on the left, and how it was come by on the right.
    let from = top + 396.0;
    let beaten = readout.score > 0 && readout.score >= readout.best;
    canvas.text(Vec2::new(LEFT, from), "SCORE", &broad(20.0, YELLOW));
    snug(canvas, Vec2::new(LEFT, from + 38.0), &thousands(readout.score), 600.0, broad(112.0, CREAM));
    if beaten {
        let style = Style::broad(20.0, COAL).weight(3.8);
        let size = Vec2::new(measure("BEST YET", &style).x + 36.0, 44.0);
        canvas.fill(Vec2::new(LEFT, from + 180.0), size, 8.0, YELLOW);
        canvas.text(Vec2::new(LEFT + 18.0, from + 192.0), "BEST YET", &style);
    } else {
        canvas.text(Vec2::new(LEFT, from + 184.0), &format!("BEST {}", thousands(readout.best)), &broad(24.0, faint(CREAM, 0.85)));
    }
    let left = (LEFT + 660.0).max(wide * 0.52);
    let right = wide - LEFT;
    let rows = [
        ("TIME", clock(readout.time_s)),
        ("DISTANCE", miles(readout.distance_m)),
        ("CARS WRECKED", thousands(readout.wrecked)),
        ("LONGEST ON TWO WHEELS", format!("{:.1} S", real(readout.longest_tilt_s, 9_999.0).max(0.0))),
    ];
    for (i, (name, value)) in rows.iter().enumerate() {
        let down = from + i as f32 * 58.0;
        let long = measure(value, &broad(28.0, CREAM)).x.min(300.0);
        snug(canvas, Vec2::new(left, down + 6.0), name, right - left - long - 24.0, broad(19.0, faint(CREAM, 0.85)));
        snug(canvas, Vec2::new(right, down), value, 300.0, broad(28.0, CREAM).right());
        canvas.line(Vec2::new(left, down + 43.0), Vec2::new(right, down + 43.0), 2.0, faint(CREAM, 0.25));
    }

    // The arm that swings out from a stopped bus, with the key to press on it.
    let at = Vec2::new(LEFT + 60.0, from + 336.0);
    let eight = |radius: f32| -> Vec<Vec2> { (0..8).map(|i| at + compass(TAU * (i as f32 + 0.5) / 8.0) * radius).collect() };
    canvas.shape(&eight(62.0), CREAM);
    canvas.shape(&eight(56.0), blend(RED, AMBER, 0.25 * swell(readout.now, 0.8)));
    canvas.text(at - Vec2::new(0.0, 25.0), "R", &Style::broad(50.0, CREAM).weight(10.5).middle());
    canvas.text(at + Vec2::new(92.0, -20.0), "AGAIN", &broad(40.0, CREAM));
}

// ---------------------------------------------------------------------------------------------

/// Draws what the readout says to, on a clear canvas.
pub fn draw(readout: &Readout, canvas: &mut Canvas) {
    // Room for the longest row of the widest layout; in a narrower window it is all smaller.
    canvas.at_least_wide(1450.0);
    match readout.screen {
        Screen::Title | Screen::Making(_) => title(readout, canvas),
        Screen::Playing if readout.helicopter => air(readout, canvas),
        Screen::Playing => drive(readout, canvas),
        Screen::Paused => paused(readout, canvas),
        Screen::Over(ending) => over(readout, canvas, ending),
    }
}

/// The sheet, kept from frame to frame for the room it has taken.
struct Sheet(Canvas);

fn show(world: &mut World, target: &wgpu::TextureView) {
    let (width, height) = {
        let gpu = world.resource::<Gpu>();
        (gpu.config.width, gpu.config.height)
    };
    world.resource_scope(|world, sheet: &mut Sheet| {
        sheet.0.begin(width, height);
        draw(world.resource::<Readout>(), &mut sheet.0);
        paint(world, target, &sheet.0);
    });
}

/// Shows the [`Readout`] resource over every frame.
pub fn plugin(app: &mut App) {
    app.world.init_resource::<Readout>();
    app.insert_resource(Sheet(Canvas::new(1, 1)));
    app.world.init_resource::<Overlays>();
    app.world.resource_mut::<Overlays>().0.push(show);
}

// ---------------------------------------------------------------------------------------------
// To be looked at.

/// Made-up values. `busy` is how much is going on: nought is a quiet field, 1 everything.
fn example(busy: f32) -> Readout {
    let hot = busy > 0.5;
    let mut police = vec![(Vec2::new(14.0, 26.0), Kind::Car), (Vec2::new(-9.0, 41.0), Kind::Car), (Vec2::new(-60.0, 95.0), Kind::Truck)];
    if hot {
        police.extend([(Vec2::new(70.0, -30.0), Kind::Armour), (Vec2::new(300.0, -120.0), Kind::Car), (Vec2::new(-20.0, 400.0), Kind::Car)]);
    }
    let mut readout = Readout {
        now: 12.3 + busy,
        time_s: 222.0,
        distance_m: 4_184.0,
        score: 12_480,
        best: 18_250,
        wrecked: 7,
        longest_tilt_s: 3.4,
        speed: 21.4,
        throttle: 0.72,
        steer: -0.5,
        stage: 2,
        stage_name: "Contact".into(),
        heat: 0.45,
        tyres: [1.0, 1.0, 0.9, 1.0, 0.7, 1.0],
        engine: 0.9,
        body: 0.82,
        tilt: 0.14,
        messages: vec![
            ("All units, school bus westbound off Mill Road, into the barley.".into(), 7.0),
            ("Three-one, I have it. It has a flag on it. A big one.".into(), 3.6),
            ("Say again, three-one?".into(), 0.4),
        ],
        police,
        roads: vec![[Vec2::new(-400.0, 60.0), Vec2::new(-20.0, 20.0)], [Vec2::new(-20.0, 20.0), Vec2::new(20.0, -60.0)], [Vec2::new(20.0, -60.0), Vec2::new(40.0, -400.0)], [Vec2::new(20.0, -60.0), Vec2::new(300.0, -20.0)]],
        heading: 5.1,
        camera_heading: 0.4,
        camera_down: 0.72,
        camera_height: 118.0,
        range: 184.0,
        target: Vec2::new(1_273.0, -644.0),
        target_at: Some(Vec2::new(0.47, 0.54)),
        clock: "16:42:07".into(),
        fps: Some("60 FPS 14.1 MS".into()),
        nitro: [3.1, 4.5],
        prize: Some((Vec2::new(-60.0, -210.0), Power::Tyres, Some(Vec2::new(0.34, 0.4)))),
        ..Readout::default()
    };
    if hot {
        readout.stage = 4;
        readout.stage_name = "SWAT".into();
        readout.tyres = [0.0, 1.0, 0.4, 0.0, 1.0, 0.6];
        readout.engine = 0.35;
        readout.body = 0.4;
        readout.tilt = 0.49;
        readout.spikes_ahead = Some(118.0);
        readout.spikes = vec![Vec2::new(26.0, -118.0)];
        readout.ram = Some(2.5);
        readout.laser = true;
        readout.burning = true;
        readout.bands = [2, 4];
        readout.blade = [2.2, 14.0];
        readout.prize = Some((Vec2::new(70.0, -90.0), Power::Blade, Some(Vec2::new(0.7, 0.42))));
        readout.boxed = 0.65;
        readout.heave = Some((Use::Out, 3.4));
        readout.hurt = 0.35;
        readout.pops = vec![("Near miss +50".into(), 1.1), ("Two wheels 2.1s".into(), 0.4)];
    }
    if busy > 2.0 {
        readout.banner = Some(("Spikes".into(), "Keep off the roads, if you can.".into(), 1.5));
        readout.boxed = 0.0;
        readout.rolled = 0.4;
        readout.heave = Some((Use::Up, 0.0));
        readout.tilt = -1.6;
        readout.hint = 1.0;
        readout.speed = 0.0;
        readout.throttle = -0.6;
    }
    readout
}

/// `field_trip hud out.png [title|making|drive|air|over|paused] [quiet|busy|new]`: one screen, with made-up values,
/// over something like a field.
pub fn view(args: &[String]) -> anyhow::Result<()> {
    let word = |i: usize, other: &str| args.get(i).cloned().unwrap_or(other.into());
    let (out, screen, busy) = (word(0, "hud.png"), word(1, "drive"), word(2, "quiet"));
    let mut readout = example(match busy.as_str() {
        "busy" => 1.0,
        "new" => 3.0,
        _ => 0.0,
    });
    readout.helicopter = screen == "air";
    readout.screen = match screen.as_str() {
        "title" => Screen::Title,
        "making" => Screen::Making(0.43),
        "over" => Screen::Over(match busy.as_str() {
            "busy" => Ending::BoxedIn,
            "new" => Ending::EngineOut,
            _ => Ending::Rolled,
        }),
        "paused" => Screen::Paused,
        "drive" | "air" => Screen::Playing,
        other => anyhow::bail!("no screen called {other}"),
    };
    if busy == "new" {
        readout.best = 12_480;
    }
    let size = std::env::var("HUD_SIZE").ok().and_then(|s| s.split_once('x').and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?))));
    let (width, height) = size.unwrap_or((1280, 720));
    let environment = Environment::clear_sky(Vec3::new(0.4, 0.7, 0.3).normalize());
    let sun = environment.sun_light();
    let mut app = App::new();
    app.insert_resource(WindowSettings { title: "Field Trip: readouts".into(), width, height, ..Default::default() })
        .insert_resource(RayTracingSettings { enabled: false, ..Default::default() })
        .insert_resource(Multisampling(false))
        .insert_resource(environment)
        .insert_resource(readout)
        .add_plugins(DefaultPlugins)
        .add_plugins(plugin);
    app.world.spawn(sun);
    let above = screen == "air";
    let eye = if above { Vec3::new(0.0, 60.0, 40.0) } else { Vec3::new(0.0, 6.0, 16.0) };
    app.world.spawn((Transform::from_translation(eye).looking_at(if above { Vec3::ZERO } else { Vec3::new(0.0, 2.0, -10.0) }, Vec3::Y), Camera::default()));
    let block = app.world.resource_mut::<Assets<Mesh>>().add(Mesh::cube(1.0));
    let mut lay = |at: Vec3, size: Vec3, color: Color| {
        app.world.spawn((Transform::from_translation(at).with_scale(size), Mesh3d(block), Material { color, roughness: 1.0, ..Default::default() }));
    };
    lay(Vec3::new(0.0, -0.5, 0.0), Vec3::new(4000.0, 1.0, 4000.0), Color::rgb(0.75, 0.62, 0.42));
    for i in 0..9 {
        let i = i as f32;
        lay(Vec3::new((i * 23.7) % 80.0 - 40.0, 0.0, -(i * 17.3) % 90.0 + 12.0), Vec3::new(15.0, 0.1, 9.0), Color::rgb(0.09, 0.075, 0.06));
    }
    lay(Vec3::new(0.0, 1.5, 0.0), Vec3::new(2.4, 3.0, 10.0), Color::rgb(0.9, 0.55, 0.02));
    let mut frame = 0;
    app.add_systems(Stage::Update, move |mut shot: ResMut<mira::render::Screenshot>, mut exit: EventWriter<AppExit>| {
        frame += 1;
        if frame == 8 {
            shot.request(&out);
        } else if frame > 8 && shot.path.is_none() {
            exit.send(AppExit);
        }
    });
    app.run()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREENS: [Screen; 7] = [
        Screen::Title,
        Screen::Making(0.4),
        Screen::Playing,
        Screen::Paused,
        Screen::Over(Ending::Rolled),
        Screen::Over(Ending::BoxedIn),
        Screen::Over(Ending::EngineOut),
    ];

    /// Draws every screen from both cameras, in a window of each shape, and hands each to `look`.
    fn each(readout: &Readout, look: impl Fn(&Canvas, &str)) {
        for screen in SCREENS {
            for helicopter in [false, true] {
                for (width, height) in [(1280, 720), (2560, 1600), (800, 1000), (2560, 720)] {
                    let mut canvas = Canvas::new(width, height);
                    draw(&Readout { screen, helicopter, ..readout.clone() }, &mut canvas);
                    look(&canvas, &format!("{screen:?}, helicopter {helicopter}, {width}x{height}"));
                }
            }
        }
    }

    fn within(canvas: &Canvas, what: &str) {
        assert!(!canvas.vertices.is_empty(), "nothing drawn: {what}");
        let over = canvas.pixel;
        for vertex in &canvas.vertices {
            let [x, y] = vertex.at;
            assert!(x.is_finite() && y.is_finite(), "{what}");
            assert!(x >= -over && x <= canvas.width + over && y >= -over && y <= canvas.height + over, "({x}, {y}) is outside {}x{}: {what}", canvas.width, canvas.height);
        }
        assert!(canvas.indices.iter().all(|&i| (i as usize) < canvas.vertices.len()));
    }

    #[test]
    fn everything_drawn_is_in_the_picture() {
        for busy in [0.0, 1.0, 3.3] {
            each(&example(busy), within);
        }
    }

    #[test]
    fn a_bus_out_of_the_picture_is_pointed_to_from_inside_it() {
        for at in [Vec2::new(-3.0, 0.5), Vec2::new(4.0, 9.0), Vec2::new(0.99, 0.01)] {
            each(&Readout { target_at: Some(at), ..example(1.0) }, within);
        }
    }

    #[test]
    fn nothing_filled_in_is_still_drawn() {
        each(&Readout::default(), within);
    }

    #[test]
    fn sums_gone_wrong_draw_nothing_outside() {
        for wrong in [f32::NAN, f32::INFINITY, -1.0e30, 1.0e30] {
            let at = Vec2::new(wrong, wrong);
            let readout = Readout {
                now: wrong,
                time_s: wrong,
                distance_m: wrong,
                score: u32::MAX,
                best: u32::MAX,
                wrecked: u32::MAX,
                longest_tilt_s: wrong,
                speed: wrong,
                throttle: wrong,
                steer: wrong,
                stage: 255,
                stage_name: "A STAGE WITH A NAME THAT GOES ON FOR FAR LONGER THAN IT OUGHT TO".into(),
                heat: wrong,
                tyres: [wrong; 6],
                engine: wrong,
                body: wrong,
                tilt: wrong,
                tips_at: wrong,
                boxed: wrong,
                rolled: wrong,
                heave: Some((Use::Up, wrong)),
                messages: vec![("WORDS ".repeat(200), wrong), ("X".repeat(900), 50.0), ("X".repeat(900), 5.0)],
                banner: Some(("LONG ".repeat(50), "LONGER ".repeat(80), 1.0)),
                spikes_ahead: Some(wrong),
                ram: Some(wrong),
                laser: true,
                hurt: wrong,
                pops: vec![("POP ".repeat(100), 0.5), ("POP".into(), wrong)],
                police: vec![(at, Kind::Car); 5000],
                roads: vec![[at, Vec2::ZERO]; 5000],
                spikes: vec![at; 5000],
                heading: wrong,
                camera_heading: wrong,
                camera_down: wrong,
                camera_height: wrong,
                range: wrong,
                target: at,
                target_at: Some(at),
                clock: "1".repeat(300),
                fps: Some("60 ".repeat(100)),
                nitro: [wrong; 2],
                burning: true,
                bands: [255, 255],
                blade: [1.0, wrong],
                prize: Some((at, Power::Nitro, Some(at))),
                hint: wrong,
                ..Readout::default()
            };
            each(&readout, within);
        }
    }

    #[test]
    fn every_character_shown_has_a_shape() {
        each(&example(1.0), |canvas, what| assert!(canvas.unknown.is_empty(), "{:?}: {what}", canvas.unknown));
        // Figures of every sort, as the numbers go by.
        for i in 0..200 {
            let by = i as f32 * 37.7;
            let readout = Readout { screen: Screen::Playing, helicopter: i % 2 == 0, speed: by * 0.01, time_s: by, distance_m: by * 9.0, score: i * 977, tilt: by, heading: by, camera_heading: -by, target: Vec2::new(by * 40.0, -by * 31.0), ..example(1.0) };
            let mut canvas = Canvas::new(1280, 720);
            draw(&readout, &mut canvas);
            assert!(canvas.unknown.is_empty(), "{:?}", canvas.unknown);
        }
    }

    #[test]
    fn times_scores_and_places_are_written_as_people_write_them() {
        assert_eq!(clock(0.0), "0:00");
        assert_eq!(clock(222.9), "3:42");
        assert_eq!(clock(3725.0), "1:02:05");
        assert_eq!(clock(f32::NAN), "0:00");
        assert_eq!(thousands(0), "0");
        assert_eq!(thousands(999), "999");
        assert_eq!(thousands(12_480), "12,480");
        assert_eq!(thousands(1_002_003), "1,002,003");
        assert_eq!(miles(4_184.3), "2.6 MI");
        assert_eq!(degrees(0.0), "000°");
        assert_eq!(degrees(-PI / 2.0), "270°");
        assert_eq!(degrees(TAU - 0.0001), "000°");
        // Letters for the square, then tens of metres east and north within it.
        assert_eq!(square(Vec2::ZERO), square(Vec2::new(4.0, -4.0)));
        assert_ne!(square(Vec2::ZERO), square(Vec2::new(14.0, 0.0)));
        assert_ne!(square(Vec2::ZERO), square(Vec2::new(-14.0, 0.0)));
        assert!(square(Vec2::new(-90_000.0, 1.0e7)).chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == ' '));
    }

    #[test]
    fn the_leaning_bus_stands_on_its_low_wheels() {
        for roll in [-0.6f32, -0.2, 0.0, 0.3, 0.9] {
            let place = leaning(Vec2::ZERO, 10.0, roll);
            let feet = [place(Vec2::new(-WHEELS_OUT, 0.0)), place(Vec2::new(WHEELS_OUT, 0.0))];
            // Down the sheet is down: neither is under the ground, and one is on it.
            let lowest = feet[0].y.max(feet[1].y);
            assert!(lowest.abs() < 1e-3, "{roll}: {feet:?}");
            // Leaning right, the roof goes to the right.
            let roof = place(Vec2::new(0.0, 3.0)).x - place(Vec2::ZERO).x;
            assert!(roof * roll >= 0.0 && (roll == 0.0 || roof.abs() > 1.0), "{roll}: {roof}");
        }
    }
}
