//! Parallax on an Android phone.
//!
//! The game is the example's, every line of it: this is only where Android begins it, and what
//! says why it stopped where it did (see `report`) and has the phone hurry (see `haste`).
#![cfg(target_os = "android")]

mod haste;
mod report;

use mira::{prelude::*, window::AndroidApp};
use report::Report;

#[no_mangle]
fn android_main(activity: AndroidApp) {
    let report = Report::begin(&activity);
    mira::window::started_in(activity.clone());
    // It stopped before it had well begun, the last time: less is asked of the phone.
    if report.careful {
        std::env::set_var("PARALLAX_CAREFUL", "1");
    }
    let played = std::panic::catch_unwind(|| {
        parallax::run(vec![], |app| {
            app.insert_resource(Trying { files: report.files.clone(), frames: 0, since: None, on: None }).add_systems(Stage::Update, watch);
            app.init_resource::<haste::Asked>().add_systems(Stage::First, haste::tell);
        })
    });
    match played {
        Ok(Ok(())) => report::settled(&report.files),
        Ok(Err(err)) => {
            log::error!("the game stopped: {err:#}");
            report.tell(&activity);
        }
        // What it said was logged as it was said.
        Err(_) => report.tell(&activity),
    }
}

/// Whether the game is still beginning, when a stop would be told of the next time.
struct Trying {
    files: std::path::PathBuf,
    /// How many frames of the game itself there have been.
    frames: u32,
    /// When the first of them was.
    since: Option<std::time::Instant>,
    on: Option<bool>,
}

/// How many frames have to be drawn for the game to have begun, or for how long it has to have gone
/// on where it draws few: what a card cannot do it is asked by then.
const ENOUGH: (u32, f32) = (90, 30.0);

fn watch(world: &mut World) {
    let plays = parallax::playing(world);
    let gone = world.get_resource::<Signals>().is_some_and(|signals| signals.is_true(mira::window::AWAY));
    let trying = world.resource_mut::<Trying>();
    trying.frames += plays as u32;
    // An app that is away may be ended by the phone at any time, which is no fault.
    if plays && trying.since.is_none() {
        trying.since = Some(std::time::Instant::now());
    }
    let long = trying.since.is_some_and(|since| trying.frames > 9 && since.elapsed().as_secs_f32() > ENOUGH.1);
    let on = trying.frames < ENOUGH.0 && !long && !gone;
    if trying.on.replace(on) != Some(on) {
        if on {
            report::trying(&trying.files);
        } else {
            report::settled(&trying.files);
        }
    }
    // For trying the report itself, on a package made for trying things.
    if trying.frames == 5 && std::fs::remove_file(trying.files.join("fail")).is_ok() {
        log::error!("asked to fail");
        std::process::abort();
    }
}
