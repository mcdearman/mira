use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

use glam::{UVec2, Vec2};
use winit::{
    application::ApplicationHandler,
    dpi::LogicalSize,
    event::{DeviceEvent, DeviceId, ElementState, KeyEvent, MouseScrollDelta, WindowEvent},
    event_loop::{ActiveEventLoop, DeviceEvents, EventLoop},
    keyboard::{KeyCode, PhysicalKey},
    window::{CursorGrabMode, WindowId},
};

use crate::{
    app::{App, Plugin},
    ecs::Events,
    input::{ButtonInput, Mouse, MouseButton},
};

#[derive(Clone, Debug)]
pub struct WindowSettings {
    pub title: String,
    /// The window's size in points, on a desktop. On a phone the window is the screen.
    pub width: u32,
    pub height: u32,
    pub vsync: bool,
    /// Whether the window is shown. A hidden window still renders, off screen, so a game can
    /// be run and looked at (in screenshots) without anything appearing: for tests, tools
    /// and agents. `MIRA_HIDDEN=1` hides it whatever this says.
    pub visible: bool,
}

impl Default for WindowSettings {
    fn default() -> Self {
        Self {
            title: "mira".into(),
            width: 1280,
            height: 720,
            vsync: true,
            visible: true,
        }
    }
}

/// Everything the window was told since the last frame, as the windowing library gave it:
/// for code that needs more than the input resources keep, such as a user interface that
/// wants typed text, the pointer's every move, and the order things happened in. Cleared at
/// the end of each frame. A resource.
#[derive(Default)]
pub struct WindowEvents(pub Vec<WindowEvent>);

fn clear_window_events(mut events: crate::ecs::ResMut<WindowEvents>) {
    events.0.clear();
}

/// The primary window. Inserted as a resource once the window has been created.
pub struct Window {
    handle: Arc<winit::window::Window>,
    cursor_grabbed: AtomicBool,
    hidden: bool,
}

impl Window {
    pub fn handle(&self) -> &Arc<winit::window::Window> {
        &self.handle
    }

    /// Whether the window is hidden, with the game rendering off screen. Nobody sits at a
    /// hidden window: it never has the keyboard, and what input it gets is played in.
    pub fn is_hidden(&self) -> bool {
        self.hidden
    }

    pub fn size(&self) -> UVec2 {
        let size = self.handle.inner_size();
        UVec2::new(size.width, size.height)
    }

    pub fn set_title(&self, title: &str) {
        self.handle.set_title(title);
    }

    pub fn cursor_grabbed(&self) -> bool {
        self.cursor_grabbed.load(Ordering::Relaxed)
    }

    /// Locks and hides the cursor (or releases it). Falls back between grab modes because
    /// platforms support different ones.
    pub fn set_cursor_grabbed(&self, grabbed: bool) {
        let result = if grabbed {
            self.handle
                .set_cursor_grab(CursorGrabMode::Locked)
                .or_else(|_| self.handle.set_cursor_grab(CursorGrabMode::Confined))
        } else {
            self.handle.set_cursor_grab(CursorGrabMode::None)
        };
        match result {
            Ok(()) => {
                self.handle.set_cursor_visible(!grabbed);
                self.cursor_grabbed.store(grabbed, Ordering::Relaxed);
            }
            Err(err) => log::warn!("failed to change cursor grab: {err}"),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct WindowResized {
    pub width: u32,
    pub height: u32,
}

#[derive(Clone, Copy, Debug)]
pub struct WindowFocused(pub bool);

/// The app put away (on a phone, another app opened, or the screen locked) or brought back.
///
/// A phone may end an app that is away without another word, so a game saves what it must
/// when it hears `PutAway`: one more frame is run as the app goes, to hear it in. The signal
/// `app.away` says the same, for rules and scripts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lifecycle {
    PutAway,
    BroughtBack,
}

/// The signal that is true while the app is away.
pub const AWAY: &str = "app.away";

pub struct WindowPlugin;

impl Plugin for WindowPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<WindowEvents>()
            .add_systems(crate::app::Stage::Last, clear_window_events);
        app.init_resource::<WindowSettings>()
            .add_event::<WindowResized>()
            .add_event::<WindowFocused>()
            .add_event::<Lifecycle>();
    }
}

struct Runner {
    app: App,
    window: Option<Arc<winit::window::Window>>,
    /// The window is hidden, so nothing asks for it to be redrawn: frames are run from the
    /// loop itself, at about sixty a second.
    hidden: bool,
    last_frame: Option<std::time::Instant>,
    /// The app is put away, and has no window to draw in until it is brought back.
    away: bool,
    /// The system's game controllers, heard from before each frame.
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    pads: Option<crate::gamepad::Heard>,
}

/// The activity a game on Android was started in, which its window and its files come from.
#[cfg(target_os = "android")]
pub use winit::platform::android::activity::AndroidApp;

#[cfg(target_os = "android")]
static ANDROID: std::sync::OnceLock<AndroidApp> = std::sync::OnceLock::new();

/// Tells the engine which activity the game was started in. An Android game's `android_main`
/// is handed it, and passes it on here before the app is run:
///
/// ```ignore
/// #[no_mangle]
/// fn android_main(activity: mira::window::AndroidApp) {
///     mira::window::started_in(activity);
///     game().run().unwrap();
/// }
/// ```
#[cfg(target_os = "android")]
pub fn started_in(activity: AndroidApp) {
    let _ = ANDROID.set(activity);
}

/// Where Android keeps this app's own files, once the engine knows its activity.
#[cfg(target_os = "android")]
pub(crate) fn android_files() -> Option<std::path::PathBuf> {
    ANDROID.get()?.internal_data_path()
}

#[cfg(target_os = "android")]
fn event_loop() -> anyhow::Result<EventLoop<()>> {
    use winit::platform::android::EventLoopBuilderExtAndroid;
    let activity = ANDROID.get().ok_or_else(|| anyhow::anyhow!("on Android, `mira::window::started_in` must be told the activity before the app is run"))?;
    Ok(EventLoop::builder().with_android_app(activity.clone()).build()?)
}

#[cfg(not(target_os = "android"))]
fn event_loop() -> anyhow::Result<EventLoop<()>> {
    Ok(EventLoop::new()?)
}

/// The app was put away: a phone takes its window, and what is drawn on must be let go of
/// before it goes. The game is not run while it is away.
pub(crate) fn put_away(world: &mut crate::ecs::World) {
    told(world, Lifecycle::PutAway);
    if let Some(gpu) = world.get_resource_mut::<crate::render::Gpu>() {
        gpu.let_go_of_surface();
        log::info!("the window is put away");
    }
    // Nothing is heard from an app that is away.
    if let Some(audio) = world.get_resource::<crate::audio::Audio>() {
        audio.set_held(true);
    }
    // Fingers and keys down when it went are not down when it comes back.
    if let Some(touches) = world.get_resource_mut::<crate::touch::Touches>() {
        touches.cancel_all();
    }
}

/// The app was brought back, with a window again: what is drawn on is taken up anew.
pub(crate) fn brought_back(world: &mut crate::ecs::World) {
    let handle = world.get_resource::<Window>().map(|window| window.handle.clone());
    if let (Some(handle), Some(gpu)) = (handle, world.get_resource_mut::<crate::render::Gpu>()) {
        match gpu.take_up_surface(handle) {
            Ok(()) => log::info!("the window is back"),
            Err(err) => log::error!("no surface for the window that came back: {err:#}"),
        }
    }
    if let Some(audio) = world.get_resource::<crate::audio::Audio>() {
        audio.set_held(false);
    }
    // The time it was away is not a frame.
    if let Some(time) = world.get_resource_mut::<crate::time::Time>() {
        time.resync();
    }
    told(world, Lifecycle::BroughtBack);
}

/// Tells the game the app has gone or come back: by its event, and by the signal `app.away`.
fn told(world: &mut crate::ecs::World, what: Lifecycle) {
    if let Some(events) = world.get_resource_mut::<crate::ecs::Events<Lifecycle>>() {
        events.send(what);
    }
    // A fact, not a rule: it is never kept with the rules, nor written into their file. A
    // game that has a signal of that name of its own keeps it.
    if let Some(signals) = world.get_resource_mut::<crate::signal::Signals>() {
        signals.set_fact_if_free(AWAY, what == Lifecycle::PutAway);
    }
}

/// The app is going away: told so, and given one more frame to hear it in (to save what it
/// must, since a phone may end an app that is away), drawn on nothing.
///
/// The frame steps the fixed stages once (however little time it takes), so that a game that
/// saves there hears it too, and runs the game even if it is paused (by a debugger, an
/// agent), and then leaves it paused.
pub(crate) fn going_away(app: &mut App) {
    put_away(&mut app.world);
    if let Some(fixed) = app.world.get_resource_mut::<crate::time::FixedTime>() {
        fixed.owe_a_step();
    }
    let paused = app.world.get_resource_mut::<crate::live::Live>().is_some_and(|live| std::mem::replace(&mut live.paused, false));
    app.update();
    if paused {
        if let Some(live) = app.world.get_resource_mut::<crate::live::Live>() {
            live.paused = true;
        }
    }
}

pub(crate) fn run(app: App) -> anyhow::Result<()> {
    let event_loop = event_loop()?;
    let mut runner = Runner {
        app,
        window: None,
        hidden: false,
        last_frame: None,
        away: false,
        #[cfg(not(any(target_os = "android", target_os = "ios")))]
        pads: None,
    };
    event_loop.run_app(&mut runner)?;
    Ok(())
}

impl Runner {
    fn send<E: 'static>(&mut self, event: E) {
        if let Some(events) = self.app.world.get_resource_mut::<Events<E>>() {
            events.send(event);
        }
    }

    fn resource<R: 'static>(&mut self) -> Option<&mut R> {
        self.app.world.get_resource_mut::<R>()
    }

    /// Runs a frame, with what the game controllers have done since the last.
    fn frame(&mut self) {
        #[cfg(not(any(target_os = "android", target_os = "ios")))]
        if let Some(pads) = self.app.world.get_resource_mut::<crate::gamepad::Gamepads>() {
            self.pads.get_or_insert_with(crate::gamepad::Heard::new).pass_on(pads);
        }
        self.app.update();
    }
}

impl ApplicationHandler for Runner {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            // Brought back after being put away, as happens on a phone.
            if std::mem::take(&mut self.away) {
                brought_back(&mut self.app.world);
            }
            return;
        }
        let settings = self
            .app
            .world
            .get_resource::<WindowSettings>()
            .cloned()
            .unwrap_or_default();
        let hidden =
            !settings.visible || std::env::var("MIRA_HIDDEN").is_ok_and(|hidden| hidden != "0");
        let mut attributes = winit::window::Window::default_attributes().with_title(&settings.title).with_visible(!hidden);
        // On a phone the window is the screen. iOS takes a size asked for at its word, and a
        // window bigger than the screen shows only its corner.
        if !cfg!(any(target_os = "android", target_os = "ios")) {
            attributes = attributes.with_inner_size(LogicalSize::new(settings.width, settings.height));
        }
        self.hidden = hidden;
        if hidden {
            log::info!("the window is hidden; rendering off screen");
        }
        let handle = match event_loop.create_window(attributes) {
            Ok(handle) => Arc::new(handle),
            Err(err) => {
                log::error!("failed to create window: {err}");
                event_loop.exit();
                return;
            }
        };
        let size = handle.inner_size();
        log::info!("the window is up, {}x{}", size.width, size.height);
        event_loop.listen_device_events(DeviceEvents::WhenFocused);
        self.app.world.insert_resource(Window {
            handle: handle.clone(),
            cursor_grabbed: AtomicBool::new(false),
            hidden,
        });
        // The operating system wants its windows handled from the thread that made them.
        self.app.world.pin_to_main_thread::<Window>();
        self.window = Some(handle);
        self.app.startup();
    }

    fn suspended(&mut self, _: &ActiveEventLoop) {
        self.away = true;
        going_away(&mut self.app);
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        if let Some(events) = self.resource::<WindowEvents>() {
            events.0.push(event.clone());
        }
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(size) => self.send(WindowResized {
                width: size.width,
                height: size.height,
            }),
            WindowEvent::Focused(focused) => {
                if !focused {
                    // Key-up events are lost while unfocused, so don't leave keys stuck down.
                    if let Some(keys) = self.resource::<ButtonInput<KeyCode>>() {
                        keys.release_all();
                    }
                    if let Some(buttons) = self.resource::<ButtonInput<MouseButton>>() {
                        buttons.release_all();
                    }
                    // A finger (or the mouse standing for one) down as the window went did
                    // nothing: no tap when the button it held is let go above.
                    if let Some(touches) = self.resource::<crate::touch::Touches>() {
                        touches.cancel_all();
                    }
                }
                self.send(WindowFocused(focused));
            }
            WindowEvent::KeyboardInput {
                event:
                    KeyEvent {
                        physical_key: PhysicalKey::Code(code),
                        state,
                        ..
                    },
                ..
            } => {
                if let Some(keys) = self.resource::<ButtonInput<KeyCode>>() {
                    match state {
                        ElementState::Pressed => keys.press(code),
                        ElementState::Released => keys.release(code),
                    }
                }
            }
            WindowEvent::MouseInput { state, button, .. } => {
                if let Some(buttons) = self.resource::<ButtonInput<MouseButton>>() {
                    match state {
                        ElementState::Pressed => buttons.press(button),
                        ElementState::Released => buttons.release(button),
                    }
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                if let Some(mouse) = self.resource::<Mouse>() {
                    mouse.position = Some(Vec2::new(position.x as f32, position.y as f32));
                }
            }
            WindowEvent::CursorLeft { .. } => {
                if let Some(mouse) = self.resource::<Mouse>() {
                    mouse.position = None;
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                if let Some(mouse) = self.resource::<Mouse>() {
                    mouse.scroll += match delta {
                        MouseScrollDelta::LineDelta(x, y) => Vec2::new(x, y),
                        MouseScrollDelta::PixelDelta(p) => Vec2::new(p.x as f32, p.y as f32) / 40.0,
                    };
                }
            }
            WindowEvent::Touch(touch) => {
                let at = Vec2::new(touch.location.x as f32, touch.location.y as f32);
                let width = self.window.as_ref().map_or(0.0, |window| window.inner_size().width as f32);
                if let Some(touches) = self.resource::<crate::touch::Touches>() {
                    touches.screen_width = width;
                    match touch.phase {
                        winit::event::TouchPhase::Started => touches.began(touch.id, at),
                        winit::event::TouchPhase::Moved => touches.moved(touch.id, at),
                        winit::event::TouchPhase::Ended => touches.ended(touch.id, at),
                        winit::event::TouchPhase::Cancelled => touches.cancelled(touch.id),
                    }
                }
            }
            WindowEvent::RedrawRequested => {
                self.frame();
                if self.app.should_exit() {
                    event_loop.exit();
                }
            }
            _ => {}
        }
    }

    fn device_event(&mut self, _: &ActiveEventLoop, _: DeviceId, event: DeviceEvent) {
        if let DeviceEvent::MouseMotion { delta: (dx, dy) } = event {
            if let Some(mouse) = self.resource::<Mouse>() {
                mouse.delta += Vec2::new(dx as f32, dy as f32);
            }
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let Some(window) = &self.window else {
            return;
        };
        if self.away {
            return;
        }
        if !self.hidden {
            window.request_redraw();
            return;
        }
        // Nobody redraws a window that isn't shown, so the frame is run here, paced by
        // sleeping since there is no display to wait for.
        let frame = std::time::Duration::from_micros(16_667);
        if let Some(spent) = self.last_frame.map(|last| last.elapsed()) {
            if spent < frame {
                std::thread::sleep(frame - spent);
            }
        }
        self.last_frame = Some(std::time::Instant::now());
        self.frame();
        if self.app.should_exit() {
            event_loop.exit();
        }
        event_loop.set_control_flow(winit::event_loop::ControlFlow::Poll);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ecs::{EventReader, ResMut};

    /// What a game did when it heard the app go and come back.
    #[derive(Default)]
    struct Heard(Vec<Lifecycle>);

    fn hear(mut heard: ResMut<Heard>, mut told: EventReader<Lifecycle>) {
        heard.0.extend(told.read().copied());
    }

    /// A game hears the app go in the frame run as it goes (in time to save), and come back;
    /// the signal `app.away` says the same, for rules.
    #[test]
    fn a_game_hears_the_app_go_in_time_and_come_back() {
        let mut app = App::new();
        app.add_plugins(crate::time::TimePlugin).add_plugins(WindowPlugin);
        app.init_resource::<crate::signal::Signals>().init_resource::<Heard>().add_systems(crate::app::Stage::Update, hear);
        app.update();
        going_away(&mut app);
        assert_eq!(app.world.resource::<Heard>().0, [Lifecycle::PutAway], "heard in the frame it went");
        assert!(app.world.resource::<crate::signal::Signals>().is_true(AWAY));
        brought_back(&mut app.world);
        app.update();
        assert_eq!(app.world.resource::<Heard>().0, [Lifecycle::PutAway, Lifecycle::BroughtBack]);
        assert!(!app.world.resource::<crate::signal::Signals>().is_true(AWAY));
    }

    /// `app.away` is a fact the engine tells, not a rule: never kept with the rules nor
    /// written into their file, and a game's own signal of that name is left as it is.
    #[test]
    fn app_away_is_a_fact_and_never_a_rule() {
        use crate::signal::Signals;
        let folder = std::env::temp_dir().join(format!("mira-away-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let file = folder.join("game.rules");
        std::fs::write(&file, "win_after = 600
").unwrap();
        let mut app = App::new();
        app.add_plugins(crate::time::TimePlugin).add_plugins(WindowPlugin);
        app.init_resource::<Signals>();
        app.signal_rules(&file);
        app.update();
        going_away(&mut app);
        assert!(app.world.resource::<Signals>().is_true(AWAY));
        brought_back(&mut app.world);
        app.update();
        app.update();
        let signals = app.world.resource::<Signals>();
        assert!(!crate::reflect::json::to_line(&signals.rules()).contains(AWAY), "{:?}", signals.rules());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "win_after = 600
", "the game's rules are as they were");
        let _ = std::fs::remove_dir_all(&folder);
        // A game's own rule of that name is its own.
        let mut app = App::new();
        app.add_plugins(crate::time::TimePlugin).add_plugins(WindowPlugin);
        app.init_resource::<Signals>();
        app.world.resource_mut::<Signals>().set(AWAY, 7.0);
        going_away(&mut app);
        assert_eq!(app.world.resource::<Signals>().number(AWAY), 7.0);
    }

    /// A game that saves in its fixed steps, or that is paused, hears the app go in the
    /// frame run as it goes, all the same; a paused game is paused again after.
    #[test]
    fn a_game_hears_the_app_go_in_its_fixed_steps_and_when_paused() {
        fn hear_fixed(mut heard: ResMut<Heard>, mut told: EventReader<Lifecycle>) {
            heard.0.extend(told.read().copied());
        }
        let mut app = App::new();
        app.add_plugins(crate::time::TimePlugin).add_plugins(WindowPlugin);
        app.world.insert_resource(crate::time::FixedTime::from_hz(10.0));
        app.init_resource::<Heard>().add_systems(crate::app::Stage::FixedUpdate, hear_fixed);
        app.update();
        going_away(&mut app);
        assert_eq!(app.world.resource::<Heard>().0, [Lifecycle::PutAway], "heard in a fixed step");

        let mut app = App::new();
        app.add_plugins(crate::time::TimePlugin).add_plugins(WindowPlugin);
        app.init_resource::<Heard>().add_systems(crate::app::Stage::Update, hear);
        app.update();
        app.world.resource_mut::<crate::live::Live>().pause();
        going_away(&mut app);
        assert_eq!(app.world.resource::<Heard>().0, [Lifecycle::PutAway], "heard while paused");
        assert!(app.world.resource::<crate::live::Live>().is_paused(), "and paused again");
    }
}
