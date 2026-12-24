//! Mira Live: a game on an Android phone, linked out to a relay, so that an agent working
//! elsewhere sees the game and changes it while it is played. The game fills the screen; a
//! strip along the top pauses, steps and rewinds it, and says whether the relay is reached.
//!
//! Where the relay is comes from `link.conf` in the app's own files: lines of `url=`,
//! `token=` and `device=`. With adb, on a debug package:
//!
//! ```sh
//! printf 'url=wss://relay.example/phone\ntoken=<the phone token>\ndevice=Pixel\n' >link.conf
//! adb push link.conf /data/local/tmp/link.conf && adb shell chmod 644 /data/local/tmp/link.conf
//! adb shell run-as dev.mira.live mkdir -p files
//! adb shell run-as dev.mira.live cp /data/local/tmp/link.conf files/link.conf
//! ```
//!
//! See docs/LIVE_PHONE.md.

pub mod controls;
pub mod link_conf;

#[cfg(target_os = "android")]
#[path = "../../crates/mira_app/src/starter.rs"]
#[allow(dead_code)]
mod starter;

#[cfg(target_os = "android")]
#[no_mangle]
fn android_main(activity: mira::window::AndroidApp) {
    use mira::prelude::*;

    android_logger::init_once(android_logger::Config::default().with_max_level(log::LevelFilter::Info).with_tag("mira"));
    std::panic::set_hook(Box::new(|panic| log::error!("{panic}")));
    log::info!("Mira Live starting");
    let files = activity.internal_data_path();
    mira::window::started_in(activity);
    let run = || -> anyhow::Result<()> {
        let mut game = App::new();
        game.add_plugins(DefaultPlugins)
            .add_plugins(PhysicsPlugin)
            .add_plugins(starter::StarterPlugin)
            .add_systems(Stage::Startup, starter::scene)
            .add_plugins(controls::plugin());
        log::info!("the game is built");
        match files.as_deref().map(link_conf::read) {
            Some(Ok(Some(conf))) => {
                log::info!("linking to the relay at {}", conf.url);
                if let Err(err) = game.link_mcp(&conf.url, &conf.token, &conf.device) {
                    log::error!("can't link to the relay: {err}");
                }
            }
            Some(Ok(None)) => log::warn!("no link.conf in the app's files: the game is not linked to a relay"),
            Some(Err(err)) => log::error!("link.conf can't be read: {err}"),
            None => log::error!("the app has no folder of its own for link.conf"),
        }
        game.run()
    };
    if let Err(err) = run() {
        log::error!("the game stopped: {err:#}");
    }
    // Android may start this library again in the same process for a new activity.
    std::process::exit(0);
}
