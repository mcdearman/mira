use std::collections::HashMap;

use crate::{
    ecs::{event_update_system, Component, Events, IntoSystems, Schedule, World},
    input::InputPlugin,
    live::{Frame, Live},
    plugin::{NativePlugins, PluginEvents},
    reflect::{Reflect, TypeRegistry},
    render::RenderPlugin,
    sim::{SimClock, SimRng},
    time::{FixedTime, Time, TimePlugin},
    transform::TransformPlugin,
    window::WindowPlugin,
};

/// The phases of a frame, in the order they run. `Startup` stages run once before the first frame.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Stage {
    /// Engine setup that must happen before user startup systems (e.g. creating the GPU device).
    PreStartup,
    Startup,
    First,
    PreUpdate,
    /// The three fixed stages run together, zero or more times per frame, at the rate set by
    /// `FixedTime`. Simulation goes in `FixedUpdate`; the other two are for engine bookkeeping.
    FixedFirst,
    FixedUpdate,
    FixedLast,
    Update,
    PostUpdate,
    Last,
    /// Copies what the renderer needs out of the ECS.
    Extract,
    /// Uploads buffers and builds draw lists.
    Prepare,
    /// Records and submits the frame.
    Render,
    /// Works out where everything is in the world (`GlobalTransform`) for the simulation when
    /// no frame has: once at the end of [`App::startup`], for the first frame's ticks, and
    /// before every tick of [`App::run_to_tick`]. Not a stage of a frame; `PostUpdate` does
    /// this there.
    Settle,
}

impl Stage {
    /// Every stage of a frame, in the order they run (the fixed three zero or more times).
    pub fn of_a_frame() -> Vec<Stage> {
        EARLY_STAGES
            .into_iter()
            .chain(FIXED_STAGES)
            .chain(LATE_STAGES)
            .collect()
    }
}

const EARLY_STAGES: [Stage; 2] = [Stage::First, Stage::PreUpdate];
const FIXED_STAGES: [Stage; 3] = [Stage::FixedFirst, Stage::FixedUpdate, Stage::FixedLast];
const LATE_STAGES: [Stage; 6] = [
    Stage::Update,
    Stage::PostUpdate,
    Stage::Last,
    Stage::Extract,
    Stage::Prepare,
    Stage::Render,
];

pub trait Plugin {
    fn build(&self, app: &mut App);
}

impl<F: Fn(&mut App)> Plugin for F {
    fn build(&self, app: &mut App) {
        self(app)
    }
}

/// Whether the event buffers move on this frame; see `App::settle_events_due`.
pub struct EventsDue(pub bool);

impl Default for EventsDue {
    fn default() -> Self {
        Self(true)
    }
}

/// The most frames events are kept waiting for a fixed step.
const MAX_FRAMES_HOLDING_EVENTS: u32 = 600;

/// Send this event to shut the app down at the end of the frame.
#[derive(Clone, Copy, Debug)]
pub struct AppExit;

pub struct App {
    pub world: World,
    schedules: HashMap<Stage, Schedule>,
    started: bool,
    /// Whether a fixed step has run since the event buffers last moved on.
    fixed_ran: bool,
    frames_without_fixed: u32,
    /// What a reset of the simulation clears or puts back, besides the scene: each event
    /// buffer, and the resources plugins asked for with [`App::reset_on_restart`].
    resets: Vec<fn(&mut World)>,
    /// The world as [`App::keep_start`] found it.
    start: Option<crate::sim::Start>,
    pub(crate) debug: Option<crate::remote::DebugServer>,
    pub(crate) mcp: Option<crate::mcp_http::McpEndpoint>,
    // Last, so it is dropped last: the world's values may have destructors in plugin code.
    pub(crate) native: NativePlugins,
}

impl Default for App {
    fn default() -> Self {
        Self::new()
    }
}

impl App {
    pub fn new() -> Self {
        let mut app = Self {
            world: World::new(),
            schedules: HashMap::new(),
            started: false,
            fixed_ran: false,
            frames_without_fixed: 0,
            resets: Vec::new(),
            start: None,
            debug: None,
            mcp: None,
            native: NativePlugins::default(),
        };
        app.add_event::<AppExit>();
        app.init_resource::<PluginEvents>();
        app.init_resource::<crate::plugin::ImageNames>();
        app.init_resource::<TypeRegistry>();
        app.init_resource::<Live>();
        app.init_resource::<crate::live::FrameStats>();
        app.init_resource::<crate::live::History>();
        app.init_resource::<crate::panes::Panes>();
        app.add_systems(Stage::Last, crate::live::record_history);
        app.add_plugins(crate::signal::SignalPlugin);
        app.add_systems(Stage::First, |world: &mut World| {
            world.resource_mut::<PluginEvents>().update();
        });
        app
    }

    pub fn add_plugins(&mut self, plugin: impl Plugin) -> &mut Self {
        plugin.build(self);
        self
    }

    pub fn add_systems<M>(&mut self, stage: Stage, systems: impl IntoSystems<M>) -> &mut Self {
        self.schedules
            .entry(stage)
            .or_default()
            .add_systems(systems);
        self
    }

    pub fn insert_resource<R: 'static>(&mut self, resource: R) -> &mut Self {
        self.world.insert_resource(resource);
        self
    }

    pub fn init_resource<R: Default + 'static>(&mut self) -> &mut Self {
        self.world.init_resource::<R>();
        self
    }

    /// Makes a component type reachable by name, so scenes can save and load it and tools
    /// can inspect it.
    /// Runs `hook` whenever a `C` arrives on an entity. See [`World::on_add`].
    pub fn on_add<C: Component>(
        &mut self,
        hook: impl Fn(&mut World, crate::ecs::Entity) + Send + Sync + 'static,
    ) -> &mut Self {
        self.world.on_add::<C>(hook);
        self
    }

    /// Runs `hook` just before a `C` leaves an entity. See [`World::on_remove`].
    pub fn on_remove<C: Component>(
        &mut self,
        hook: impl Fn(&mut World, crate::ecs::Entity) + Send + Sync + 'static,
    ) -> &mut Self {
        self.world.on_remove::<C>(hook);
        self
    }

    /// Runs `hook` for each entity whose `C` was written, once the stage that wrote it has
    /// run. See [`World::on_change`].
    pub fn on_change<C: Component>(
        &mut self,
        hook: impl Fn(&mut World, crate::ecs::Entity) + Send + Sync + 'static,
    ) -> &mut Self {
        self.world.on_change::<C>(hook);
        self
    }

    /// Runs `observer` whenever an `E` is aimed at an entity with `trigger`. See
    /// [`World::observe`].
    pub fn observe<E: Send + Sync + 'static>(
        &mut self,
        observer: impl Fn(&mut World, crate::ecs::Entity, &E) + Send + Sync + 'static,
    ) -> &mut Self {
        self.world.observe::<E>(observer);
        self
    }

    /// Makes a resource reachable by name, and saved with scenes.
    pub fn register_resource_type<R: Reflect>(&mut self) -> &mut Self {
        self.world.init_resource::<TypeRegistry>();
        self.world
            .resource_mut::<TypeRegistry>()
            .register_resource::<R>();
        self
    }

    pub fn register_type<C: Component + Reflect>(&mut self) -> &mut Self {
        self.world.init_resource::<TypeRegistry>();
        self.world.resource_mut::<TypeRegistry>().register::<C>();
        self
    }

    /// Makes a component reachable by name without scenes keeping it: see
    /// [`TypeRegistry::register_unsaved`].
    pub fn register_unsaved_type<C: Component + Reflect>(&mut self) -> &mut Self {
        self.world.init_resource::<TypeRegistry>();
        self.world.resource_mut::<TypeRegistry>().register_unsaved::<C>();
        self
    }

    pub fn add_event<E: 'static>(&mut self) -> &mut Self {
        if !self.world.contains_resource::<Events<E>>() {
            self.world.init_resource::<Events<E>>();
            self.world.init_resource::<EventsDue>();
            self.add_systems(
                Stage::First,
                event_update_system::<E>.run_if(|due: crate::ecs::Res<EventsDue>| due.0),
            );
            self.resets.push(|world| world.resource_mut::<Events<E>>().clear());
        }
        self
    }

    /// Runs the startup stages once and validates every system's access up front, so conflicts
    /// panic at launch instead of the first time a system happens to run.
    pub fn startup(&mut self) {
        if self.started {
            return;
        }
        self.started = true;
        for schedule in self.schedules.values_mut() {
            schedule.initialize(&mut self.world);
        }
        for stage in [Stage::PreStartup, Stage::Startup] {
            self.run_stage(stage);
        }
        // Where everything is, before the first frame's ticks: a floor put down before the run,
        // or by a startup system, holds up what rests on it from the first tick.
        self.run_stage(Stage::Settle);
    }

    /// Runs one frame.
    pub fn update(&mut self) {
        self.startup();
        self.check_native_plugins();
        self.serve_debuggers();
        self.answer_mcp();
        let started = std::time::Instant::now();
        self.world
            .resource_mut::<crate::live::FrameStats>()
            .begin_frame();
        self.run_frame();
        self.world
            .resource_mut::<crate::live::FrameStats>()
            .end_frame(started.elapsed());
    }

    fn run_frame(&mut self) {
        let frame = self.begin_live_frame();
        self.settle_events_due(frame);
        let mut fixed_steps = 0;
        let one_tick = self.world.get_resource::<FixedTime>().map(|fixed| fixed.timestep);
        if let Some(time) = self.world.get_resource_mut::<Time>() {
            match frame {
                Frame::Run => time.tick(),
                Frame::Step(step) => time.advance_by(step),
                Frame::Tick => time.advance_by(one_tick.unwrap_or_default()),
                Frame::Hold => time.hold(),
            }
            let delta = time.delta();
            if let Some(fixed) = self.world.get_resource_mut::<FixedTime>() {
                match frame {
                    Frame::Hold => {}
                    // One tick, and the time owed left as it was.
                    Frame::Tick => fixed_steps = 1,
                    _ => fixed_steps = fixed.accumulate(delta),
                }
            }
        }
        crate::input::play_injected(&mut self.world, frame != Frame::Hold);
        for stage in EARLY_STAGES {
            self.run_stage(stage);
        }
        for _ in 0..fixed_steps {
            self.run_tick();
        }
        for stage in LATE_STAGES {
            // A paused game doesn't simulate, and does everything else.
            if stage == Stage::Update && frame == Frame::Hold {
                continue;
            }
            self.run_stage(stage);
        }
        // What agents' panes show, read again now that the frame has run (paused or not), and
        // their cameras put in place before the extra views are drawn.
        crate::panes::refresh(self);
        // Cameras that draw into pictures of their own, now that the frame is drawn; and the
        // pictures asked for from a viewpoint, once theirs have settled.
        crate::render::draw_extra_views(self);
        crate::render::take_view_shots(self);
    }

    /// Settles whether events sent before this frame are let go of now. An event is kept for
    /// two updates of its buffers, so that every reader sees it; a reader in the fixed stages
    /// runs only on frames with a fixed step, so while there are any, the buffers move on
    /// only once a fixed step has run since they last did. A paused game, or one that has
    /// waited many frames for a step, lets them go anyway, so they don't pile up.
    fn settle_events_due(&mut self, frame: Frame) {
        let fixed_readers = FIXED_STAGES
            .iter()
            .any(|stage| self.schedules.get(stage).is_some_and(|schedule| !schedule.is_empty()));
        let due = !fixed_readers
            || self.fixed_ran
            || frame == Frame::Hold
            || self.frames_without_fixed >= MAX_FRAMES_HOLDING_EVENTS;
        if due {
            self.fixed_ran = false;
            self.frames_without_fixed = 0;
        } else {
            self.frames_without_fixed += 1;
        }
        if let Some(events_due) = self.world.get_resource_mut::<EventsDue>() {
            events_due.0 = due;
        }
    }

    /// Settles what this frame does about the simulation: runs, steps or holds.
    fn begin_live_frame(&mut self) -> Frame {
        let Some(live) = self.world.get_resource_mut::<Live>() else {
            return Frame::Run;
        };
        let (resumed, paused_by_failure) = (live.take_resume(), live.is_paused_by_failure());
        if resumed {
            for schedule in self.schedules.values_mut() {
                schedule.resume();
            }
            // The wall time that passed while paused is not owed to the simulation.
            if let Some(time) = self.world.get_resource_mut::<Time>() {
                time.resync();
            }
        } else if paused_by_failure
            && self.schedules.values().all(|schedule| schedule.suspended() == 0)
        {
            // Every system that failed has been replaced by new code.
            self.world.resource_mut::<Live>().failures_repaired();
        }
        // Signals are as of the last frame run, which is the one a step just finished.
        let waited_for = self.world.resource::<Live>().until().map(str::to_owned);
        let came_true = waited_for.is_some_and(|name| {
            self.world
                .get_resource::<crate::signal::Signals>()
                .is_some_and(|signals| signals.is_true(&name))
        });
        let live = self.world.resource_mut::<Live>();
        live.check_until(came_true);
        live.begin_frame()
    }

    /// Sets how many ticks make a second of simulation: the fixed stages' step, and the
    /// simulation clock's seconds. The tick count stays as it is.
    pub fn set_tick_rate(&mut self, hz: u32) -> &mut Self {
        self.world.init_resource::<SimClock>();
        self.world.init_resource::<FixedTime>();
        let clock = self.world.resource_mut::<SimClock>();
        clock.set_hz(hz);
        let timestep = clock.timestep();
        self.world.resource_mut::<FixedTime>().timestep = timestep;
        self
    }

    /// Steps the simulation one tick: the fixed stages once, then the clock on by one. What
    /// a game's frames do as many times as the wall clock says, and what
    /// [`App::run_to_tick`] does with no frames at all. See [`crate::sim`].
    pub fn step_tick(&mut self) {
        self.startup();
        self.run_tick();
    }

    fn run_tick(&mut self) {
        self.world.init_resource::<SimClock>();
        let timestep = self.world.get_resource::<FixedTime>().map(|fixed| fixed.timestep);
        let clock = self.world.resource_mut::<SimClock>();
        if let Some(timestep) = timestep {
            clock.follow(timestep);
        }
        for stage in FIXED_STAGES {
            self.run_stage(stage);
        }
        self.world.resource_mut::<SimClock>().advance();
        self.fixed_ran = true;
    }

    /// Steps the simulation tick by tick until it reaches `tick`, as fast as it goes: no
    /// frames, no window, nothing drawn, and no tick skipped. Returns how many ticks ran: none
    /// if the simulation is already there or past it.
    pub fn run_to_tick(&mut self, tick: u64) -> u64 {
        self.startup();
        self.world.init_resource::<SimClock>();
        let mut ran = 0;
        while self.world.resource::<SimClock>().tick() < tick {
            // No frame works out where things are in the world, so each tick does: a floor
            // put down, or a collider made by the last tick, is where the step will look.
            self.run_stage(Stage::Settle);
            self.run_tick();
            ran += 1;
        }
        ran
    }

    /// Keeps the world as it is now, to go back to with [`App::reset`]: its scene (what is
    /// registered, as [`crate::reflect::Scene`] keeps it), its clock and its random numbers.
    /// Call it at tick 0, once the scene is built.
    pub fn keep_start(&mut self) {
        self.startup();
        let scene = self.world.contains_resource::<TypeRegistry>().then(|| {
            self.world
                .resource_scope(|world, registry: &mut TypeRegistry| crate::reflect::Scene::capture(world, registry))
        });
        self.start = Some(crate::sim::Start {
            scene,
            clock: self.world.get_resource::<SimClock>().copied().unwrap_or_default(),
            random: self.world.get_resource::<SimRng>().cloned(),
        });
    }

    /// Puts the simulation back as [`App::keep_start`] kept it: the scene, the clock, the
    /// random numbers; with no time owed, no event waiting, and what plugins asked for with
    /// [`App::reset_on_restart`] made afresh. Run again from there, the same build makes
    /// the same run. Does nothing if nothing was kept.
    pub fn reset(&mut self) {
        let Some(start) = &self.start else {
            log::warn!("reset: no start was kept (`App::keep_start`)");
            return;
        };
        if let Some(scene) = &start.scene {
            let restored = self
                .world
                .resource_scope(|world, registry: &mut TypeRegistry| scene.restore(world, registry));
            for problem in &restored.skipped {
                log::warn!("reset: {problem}");
            }
        }
        self.world.insert_resource(start.clock);
        if let Some(random) = start.random.clone() {
            self.world.insert_resource(random);
        }
        if let Some(fixed) = self.world.get_resource_mut::<FixedTime>() {
            fixed.clear();
        }
        if let Some(time) = self.world.get_resource_mut::<Time>() {
            time.rewind_to(std::time::Duration::ZERO, 0);
        }
        for reset in self.resets.clone() {
            reset(&mut self.world);
        }
    }

    /// Makes a reset of the simulation ([`App::reset`]) put in a fresh `R`: for what a
    /// plugin keeps from tick to tick outside the scene, as a solver its warm starts.
    pub fn reset_on_restart<R: Default + 'static>(&mut self) -> &mut Self {
        self.resets.push(|world| world.insert_resource(R::default()));
        self
    }

    /// Every system in a stage, in the order they run, with how long each last took.
    pub fn systems(&self, stage: Stage) -> Vec<crate::ecs::SystemInfo> {
        self.schedules
            .get(&stage)
            .map_or(Vec::new(), |schedule| schedule.systems())
    }

    pub fn is_started(&self) -> bool {
        self.started
    }

    pub(crate) fn schedule_mut(&mut self, stage: Stage) -> &mut Schedule {
        self.schedules.entry(stage).or_default()
    }

    pub fn should_exit(&self) -> bool {
        self.world
            .get_resource::<Events<AppExit>>()
            .is_some_and(|events| !events.is_empty())
    }

    pub(crate) fn run_stage(&mut self, stage: Stage) {
        let Some(schedule) = self.schedules.get_mut(&stage) else {
            return;
        };
        let guarded = self
            .world
            .get_resource::<Live>()
            .is_some_and(|live| live.catch_failures);
        schedule.set_guarded(guarded);
        let started = std::time::Instant::now();
        schedule.run(&mut self.world);
        if let Some(stats) = self.world.get_resource_mut::<crate::live::FrameStats>() {
            stats.stage(stage, started.elapsed());
        }
        let failures = schedule.take_failures();
        if !failures.is_empty() {
            let frame = self
                .world
                .get_resource::<Time>()
                .map_or(0, Time::frame_count);
            self.world.resource_mut::<Live>().record(stage, frame, failures);
        }
    }

    /// Opens a window and runs until the window closes or `AppExit` is sent.
    pub fn run(&mut self) -> anyhow::Result<()> {
        crate::window::run(std::mem::take(self))
    }

    pub fn describe(&self) -> String {
        let mut out = String::new();
        for stage in [Stage::PreStartup, Stage::Startup]
            .into_iter()
            .chain(EARLY_STAGES)
            .chain(FIXED_STAGES)
            .chain(LATE_STAGES)
        {
            if let Some(schedule) = self.schedules.get(&stage) {
                out += &format!("{stage:?}\n");
                for name in schedule.system_names() {
                    out += &format!("  {name}\n");
                }
            }
        }
        out
    }
}

/// The standard set of engine plugins.
pub struct DefaultPlugins;

impl Plugin for DefaultPlugins {
    fn build(&self, app: &mut App) {
        crate::logging::start();
        app.add_plugins(TimePlugin)
            .add_plugins(WindowPlugin)
            .add_plugins(InputPlugin)
            .add_plugins(TransformPlugin)
            .add_plugins(crate::prefab::PrefabPlugin)
            .add_plugins(RenderPlugin)
            .add_plugins(crate::audio::AudioPlugin)
            .add_plugins(crate::nav::NavPlugin)
            .add_plugins(crate::actor::ActorPlugin);
        app.listen_for_debugger_from_env();
        app.serve_mcp_from_env();
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::ecs::{EventReader, EventWriter, ResMut};

    #[derive(Default)]
    struct Got(u32);
    struct Ping;

    /// Events sent in `Update` reach readers in the fixed stages, however few frames have a
    /// fixed step.
    #[test]
    fn fixed_readers_see_every_event() {
        let mut app = App::new();
        app.add_plugins(TimePlugin).add_event::<Ping>().init_resource::<Got>();
        // Frames of 20 ms, and a fixed step every 100 ms: one frame in five has one.
        app.world.resource_mut::<Time>().set_fixed_step(Some(Duration::from_millis(20)));
        app.world.insert_resource(FixedTime::from_hz(10.0));
        app.add_systems(Stage::Update, |mut ping: EventWriter<Ping>| ping.send(Ping))
            .add_systems(Stage::FixedUpdate, |mut pings: EventReader<Ping>, mut got: ResMut<Got>| {
                got.0 += pings.read().count() as u32;
            });
        for _ in 0..51 {
            app.update();
        }
        // 50 sent before the last fixed step could have run; all but the last few are read.
        assert!(app.world.resource::<Got>().0 >= 45, "{}", app.world.resource::<Got>().0);
    }

    /// With no readers in the fixed stages, events go after two frames as before.
    #[test]
    fn without_fixed_readers_events_are_let_go() {
        let mut app = App::new();
        app.add_plugins(TimePlugin).add_event::<Ping>();
        app.add_systems(Stage::Update, |mut ping: EventWriter<Ping>| ping.send(Ping));
        for _ in 0..20 {
            app.update();
        }
        assert!(app.world.resource::<Events<Ping>>().len() <= 2);
    }
}
