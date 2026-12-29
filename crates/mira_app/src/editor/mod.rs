//! The engine app: a game shown and worked on inside a [Neo](https://github.com/mcdearman/neo)
//! window. Bare `cargo run` opens it (`src/main.rs`).
//!
//! ```ignore
//! fn main() -> anyhow::Result<()> {
//!     let game = my_game::build()?;      // a mira `App`, as it would be run
//!     mira_app::editor::run(game)?;
//!     Ok(())
//! }
//! ```
//!
//! The window is Neo's, and so are the loop and the graphics device. The game is hosted
//! (`App::host`): it draws each frame into a texture, which the window shows in a viewport
//! among its own controls.
//!
//! The window is a dock of panels that can be dragged about, split and stacked as tabs:
//! the game, its entities as a tree, what the chosen entity is made of, its signals, and a
//! conversation with an agent that is working on the game. How they are arranged is kept in
//! `.mira/editor.layout` in the folder the app is run from. See `docs/EDITOR.md`.

pub mod agent;
mod output;
mod panels;
mod textures;
pub mod scene;

use std::{
    sync::mpsc::{channel, Receiver, Sender},
    time::{Duration, Instant},
};

use agent::{Agent, Heard, NoAgent};

use glam::{Mat4, Vec3};

use mira::{
    asset_server::AssetServer,
    assets::Assets,
    ecs::Entity,
    input::{ButtonInput, KeyCode, Mouse, MouseButton},
    live::Live,
    mode::{self, GameMode},
    physics::PhysicsDebug,
    prelude::Vec2,
    reflect::{NotSaved, Scene, TypeRegistry, Value},
    render::{frame_texture, view_texture},
    render::{Camera, DirectionalLight, Material, Mesh, Mesh3d, ViewMode, ViewTarget},
    signal::{Signal, Signals},
    time::Time,
    transform::Parent,
    transform::{GlobalTransform, Name, Transform},
};
use neo::prelude::*;
use neo::{wgpu, Color, Graphics, Image, Key, KeyEvent, Point, PointerButton, Rect};
use neo_desktop::{AppPrefs, Desktop, DesktopMsg};

/// A field that names an asset: of a component of the chosen entity, or (`setting`) of one
/// of the world's settings, and where in it.
#[derive(Clone, Debug, PartialEq)]
pub struct AssetField {
    pub setting: bool,
    pub component: String,
    pub path: Vec<String>,
}

/// What happens in the window.
#[derive(Clone, Debug)]
pub enum Message {
    /// The viewport has this much room, at this many pixels to the point.
    Resized(Rect, f32),
    /// The Player view has this much room.
    PlayerResized(Rect, f32),
    /// Something done in the viewport: the game's to hear.
    Input(ViewportEvent),
    /// Pause the game, or let it run again.
    Pause,
    /// Play the game from the scene as edited; or stop it, and have the scene back as it was
    /// edited, whatever the game did to it.
    PlayInEditor,
    /// Run a paused game one frame on.
    Step,
    /// What the pointer does in the picture of the game from now on.
    Tool(Tool),
    /// The panels were rearranged.
    Arranged(Dock),
    /// An entity was chosen in the tree.
    Chosen(Entity),
    /// An entity's children were shown or hidden.
    Opened(Entity, bool),
    /// An entity was dragged onto, before or after another in the tree.
    Moved(Entity, Entity, Place),
    /// A field of the chosen entity was given a new value in the inspector: the component
    /// by its full name, the way down to the field, and the value.
    Edited(String, Vec<String>, Value),
    /// A name typed in a field that names an asset, not yet given.
    AssetTyped(AssetField, String),
    /// The name typed in a field that names an asset given (Enter): the field names that
    /// asset, of the kind it named before.
    AssetNamed(AssetField, String),
    /// What was typed in a field that names an asset let go (Escape).
    AssetLetGo,
    /// Something was typed in what is being written to the agent.
    Writing(Action),
    /// What was written is sent to the agent.
    Ask,
    /// The agent is told to stop.
    Stop,
    /// Something the agent asked leave for is allowed, or refused.
    Approve(u64, bool),
    /// A use of a tool in the conversation was opened, or shut.
    Unfolded(String, bool),
    /// A drag on a field began, or ended: what is changed in between is one change.
    Scrub(bool),
    /// The last change is taken back; or the last one taken back is made again.
    Undo,
    Redo,
    /// The scene is written to its file.
    Save,
    /// An entity's name is being typed over in the tree.
    Naming(TreeEdit<Entity>),
    /// A field of one of the world's settings was given a new value: the setting by its
    /// full name, the way down to the field, and the value.
    Setting(String, Vec<String>, Value),
    /// Something done in the signal graph: a wire pulled, a lamp clicked, a box moved.
    Graph(mira_ui::signal_graph::Message),
    /// Something done in the picture of a script: a box moved or chosen.
    Script(mira_ui::script_graph::Message),
    /// Something asked of the Textures panel.
    Textures(textures::Asked),
    /// Another of the game's scripts is shown in the Script panel.
    ShowScript(std::path::PathBuf),
    /// A new name is being typed for the box chosen in the Script panel.
    ScriptNewName(String),
    /// The box chosen in the Script panel is renamed as typed, in its script.
    RenameInScript,
    /// The scene is looked at through the app's own camera, to fly about with, or through
    /// the game's again.
    SceneView(bool),
    /// The app's camera looks straight at the 2D plane, orthographic, or over the scene in
    /// depth: the 2D button.
    Flat(bool),
    /// The scene is made a new one of this kind, the mode's starting scene in place of all
    /// that was in it.
    NewScene(GameMode),
    /// Something new is put in the scene.
    Place(Placed),
    /// One of the game's features is put in the scene, by its name: a car, say.
    PlaceFeature(String),
    /// A model file is put in the scene, by the name the asset server knows it by.
    PlaceModel(String),
    /// A program is run for a panel (the panel's name, and which of its programs), its
    /// output shown there as it comes; or the one running for that panel is stopped.
    RunFor(String, usize),
    StopFor(String),
    /// A saved scene or prefab is put in the scene, added to what is there.
    PlaceScene(String),
    /// The chosen entity and everything under it is saved as a prefab, in the project's
    /// `prefabs` folder, under its name.
    SavePrefab,
    /// The project's files are looked through again; only those with this in their names
    /// are listed.
    Rescan,
    AssetFilter(String),
    /// The chosen entity, and everything under it, is taken out of the scene; or a copy of
    /// it is made beside it.
    Delete,
    Duplicate,
    /// A drawer is opened over the bottom strip, or shut if it is the one open.
    Drawer(&'static str),
    /// A panel is opened, or shut if it is open.
    Panel(String),
    /// Something done in the Output Log or the MCP panel.
    Output(output::Said),
    /// The changes are taken back, or made again, until this many stand.
    Jump(usize),
    /// Moments of the game are kept to go back to, or no longer.
    Record(bool),
    /// The scene is drawn this way from now on.
    ViewMode(ViewMode),
    /// A part of physics is drawn over the scene, or no longer.
    PhysicsDrawn(Drawn, bool),
    /// The game goes back this many frames.
    Rewind(u64),
    /// Game time runs this fast against the clock.
    Speed(f32),
    /// The failed systems are forgotten, and the game goes on.
    Forgive,
    /// Plugins whose files have changed are loaded again now.
    Reload,
    /// The settings every Neo app has: the panel opened or shut, the window's glass turned
    /// on or off, the desktop's appearance looked at again.
    Desktop(DesktopMsg),
}

/// A thing that can be put in the scene from the Place panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Placed {
    Cube,
    Ball,
    Floor,
    Sun,
    Camera,
    /// An entity with a place and a name and nothing else: something to hang others on.
    Empty,
}

/// The app's own camera on the scene, while it is the one being looked through.
#[derive(Clone, Debug)]
struct SceneView {
    /// The camera's entity: in the game's world, kept out of saved scenes and off the tree.
    entity: Entity,
    /// Which way it looks: round to the left, and up, in radians.
    turn: f32,
    tilt: f32,
    /// The game's cameras that were being looked through, to give the view back to.
    games: Vec<Entity>,
    /// Where the pointer was, while it is turning the camera.
    turning: Option<Point>,
    /// The keys held to fly: forward, back, left, right, up, down.
    flying: [bool; 6],
    /// Whether it looks straight at the 2D plane, orthographic, down -Z: then the right or
    /// middle button pans it and the wheel zooms, and it neither turns nor flies.
    flat: bool,
    /// Where the pointer was, while it is panning the flat view.
    panning: Option<Point>,
}

/// How tall the flat view may be, in metres: zoomed in, and out.
const FLAT_HEIGHTS: (f32, f32) = (0.5, 500.0);

/// How tall the flat view is when there is nothing to go by.
const FLAT_HEIGHT: f32 = 10.0;

/// The name a change goes by when it is to the whole scene: a new scene made in place of it.
const SCENE: &str = "*scene";

/// The name a change goes by when it is to a whole entity and not one component of it:
/// the entity made, or taken away, with everything under it.
const WHOLE: &str = "*";

/// The field of a kept entity that says which entity it was.
const WAS: &str = "$entity";

/// What the pointer does in the picture of the game.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tool {
    /// Chooses the entity under it, and moves it over the ground when dragged. The game
    /// hears nothing of it.
    #[default]
    Move,
    /// Is the game's: clicks and keys go to it, as when it is played in a window of its own.
    Play,
    /// Is the game's and held in the picture, hidden, for games that turn with the mouse.
    /// Escape lets it go.
    Look,
}

/// An entity being moved over the ground in the picture.
#[derive(Clone, Copy, Debug)]
struct Held {
    entity: Entity,
    /// How high the ground it slides over is: where it was taken hold of.
    height: f32,
    /// In 2D, how far forward the upright plane it slides in is (where it was taken hold
    /// of), in place of the ground.
    depth: Option<f32>,
    /// From where it was taken hold of to its own place.
    reach: Vec3,
    /// Taken by one of its handles: which way that handle runs, where the entity was, and
    /// how far along the handle the pointer was. It then moves only that way.
    handle: Option<(Vec3, Vec3, f32)>,
}

/// The handles drawn on the chosen entity: where it is in the picture, and where the end
/// of each of the three (east, up, south) is. All counted 0 to 1 across and down.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Handles {
    middle: Vec2,
    ends: [Vec2; 3],
    /// How long a handle is in the world, so that it is the same length in the picture
    /// however far off the entity is.
    length: f32,
}

/// The ways the handles run, and what they are drawn in: red east, green up, blue south.
const WAYS: [(Vec3, [f32; 3]); 3] = [
    (Vec3::X, [0.94, 0.33, 0.31]),
    (Vec3::Y, [0.45, 0.82, 0.35]),
    (Vec3::Z, [0.33, 0.55, 0.96]),
];

/// One thing changed in the game from the app: a component of an entity as it was and as
/// it became. Either may be nothing, for a component that was added or taken away.
#[derive(Clone, Debug, PartialEq)]
struct Change {
    /// The entity whose component it is; nothing for one of the world's settings.
    entity: Option<Entity>,
    component: String,
    /// The way to the field that was changed, to tell one drag's changes from another's.
    path: Vec<String>,
    before: Option<Value>,
    after: Option<Value>,
}

/// What the editor keeps while the game is played from it, to have back when it stops: the
/// scene as it was edited, what there was to undo and redo then, and where the signals
/// stood (they are the game's state as much as its components are).
struct Played {
    scene: Scene,
    done: Vec<Change>,
    undone: Vec<Change>,
    signals: Option<mira::signal::SignalsAt>,
}

/// A frame of the game, and the picture of it the window draws.
fn pictured(texture: wgpu::Texture) -> (wgpu::Texture, Image) {
    // The window's canvas holds colours as they are stored, so it is given the frame's
    // bytes and not what an sRGB view would make of them.
    let view = texture.create_view(&wgpu::TextureViewDescriptor {
        format: Some(texture.format().remove_srgb_suffix()),
        ..Default::default()
    });
    let image = Image::from_texture(view, texture.width(), texture.height());
    (texture, image)
}

/// A part of physics that can be drawn over the scene.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Drawn {
    Colliders,
    Contacts,
    Velocities,
    Joints,
}

/// The panels, by the names the layout knows them by.
const GAME: &str = "Game";
const ENTITIES: &str = "Entities";
const SIGNALS: &str = "Signals";
const INSPECTOR: &str = "Inspector";
const AGENT: &str = "Agent";
const LOG: &str = "Log";
const MCP: &str = "MCP";
const PROFILER: &str = "Profiler";
const SYSTEMS: &str = "Systems";
const WORLD: &str = "World";
const HISTORY: &str = "History";
const TIME: &str = "Time";
const FAILURES: &str = "Failures";
const PLUGINS: &str = "Plugins";
const STATISTICS: &str = "Statistics";
const GRAPH: &str = "Signal graph";
const SCRIPT: &str = "Script";
const TEXTURES: &str = "Textures";
const PLACE: &str = "Place";
const ASSETS: &str = "Assets";
const CHANGES: &str = "Changes";
const TESTS: &str = "Tests";
const BUILD: &str = "Build";
const REFERENCES: &str = "References";
const PHYSICS: &str = "Physics";
const PLAYER: &str = "Player view";

/// Every panel there is, in the order the Window menu lists them.
const PANELS: [&str; 26] = [
    GAME, PLAYER, ENTITIES, PLACE, ASSETS, INSPECTOR, WORLD, SIGNALS, GRAPH, SCRIPT, TEXTURES, AGENT, LOG, MCP, PROFILER,
    SYSTEMS, PHYSICS, HISTORY, TIME, FAILURES, PLUGINS, STATISTICS, REFERENCES, CHANGES, TESTS,
    BUILD,
];

/// A panel there was once, kept in arrangements from then: the Log's command line now.
const OLD_CONSOLE: &str = "Console";

/// Where the arrangement of the panels is kept, in the folder the app is run from.
const LAYOUT_FILE: &str = ".mira/editor.layout";

/// The panels that are drawers: shut down to a button on the strip along the bottom of the
/// window, and opened from there over the strip, one at a time.
const DRAWERS: [&str; 4] = [ASSETS, AGENT, LOG, MCP];

/// How tall an open drawer is, in points.
const DRAWER_HEIGHT: f32 = 270.0;

/// The arrangement to start from, after the engine editors people know: the game in the
/// middle with the tool bar over it; down the right side the entities (with the things to
/// place and the signals behind them) over what the chosen one is made of (with the world's
/// settings behind it); and along the bottom the drawers, shut.
fn first_layout() -> Dock {
    Dock::beside(
        Dock::tabs([GAME]),
        0.7,
        Dock::above(
            Dock::tabs([ENTITIES, PLACE, SIGNALS]),
            0.46,
            Dock::tabs([INSPECTOR, WORLD]),
        ),
    )
}

/// The arrangement kept from last time, if every panel in it is one there still is and the
/// game is among them. Panels may be missing from it: those are shut.
fn kept_layout(kept: &str) -> Option<Dock> {
    let mut layout = Dock::parse(kept.trim())?;
    // The Console was a panel of its own before it was the Log's command line.
    if layout.contains(OLD_CONSOLE) {
        layout = layout.without(OLD_CONSOLE)?;
    }
    let known = layout.panels().iter().all(|panel| PANELS.contains(panel));
    if !known || !layout.contains(GAME) {
        return None;
    }
    // What is a drawer now is not also a panel of the dock, whatever was kept before.
    DRAWERS.iter().try_fold(layout, |layout, drawer| {
        if layout.contains(drawer) {
            layout.without(drawer)
        } else {
            Some(layout)
        }
    })
}

/// What the lists show of the game, read from it now and then.
#[derive(Clone, Default, PartialEq)]
struct Lists {
    /// Every entity with a component the game has registered, those components, and the
    /// entity it is a child of.
    entities: Vec<(Entity, Vec<String>, Option<Entity>)>,
    /// What the named ones are called.
    names: Vec<(Entity, String)>,
    /// The components of the chosen entity, by their full names, as plain data.
    chosen: Vec<(String, Value)>,
    /// Every signal and its value.
    signals: Vec<(String, Signal)>,
}

impl Lists {
    fn of(game: &mira::app::App, chosen: Option<Entity>) -> Self {
        let world = &game.world;
        let mut made_of = Vec::new();
        let mut entities: std::collections::BTreeMap<Entity, Vec<String>> = Default::default();
        if let Some(registry) = world.get_resource::<TypeRegistry>() {
            for component in registry.iter() {
                let name = short(component.name);
                // What an entity is made of, in the tree: not what is worked out from that
                // each frame (where it is in the world), which every entity placed has.
                if component.saved {
                    for entity in (component.entities)(world) {
                        entities.entry(entity).or_default().push(name.to_owned());
                    }
                }
                if let Some(value) = chosen.and_then(|chosen| named(world, || (component.get)(world, chosen))) {
                    made_of.push((component.name.to_owned(), value));
                }
            }
        }
        let signals = world
            .get_resource::<Signals>()
            .map_or(Vec::new(), |signals| {
                signals
                    .graph()
                    .into_iter()
                    .map(|node| (node.name, node.value))
                    .collect()
            });
        Self {
            entities: entities
                .into_iter()
                // What is never saved is the app's own, not part of the scene.
                .filter(|(entity, _)| world.get::<NotSaved>(*entity).is_none())
                .map(|(entity, components)| {
                    // A parent that is gone is no parent: the entity stands at the top.
                    let parent = world
                        .get::<Parent>(entity)
                        .map(|parent| parent.0)
                        .filter(|parent| world.contains_entity(*parent));
                    (entity, components, parent)
                })
                .collect(),
            chosen: made_of,
            names: world
                .get_resource::<TypeRegistry>()
                .and_then(|registry| registry.get("mira.Name"))
                .map_or(Vec::new(), |kind| {
                    (kind.entities)(world)
                        .into_iter()
                        .filter_map(|entity| match (kind.get)(world, entity) {
                            Some(Value::Text(name)) => Some((entity, name)),
                            _ => None,
                        })
                        .collect()
                }),
            signals,
        }
    }
}

/// The app: a game, and the window's view of it.
pub struct Editor {
    game: mira::app::App,
    graphics: Option<Graphics>,
    hosted: bool,
    /// The viewport's room, in pixels, and how many of them make a point.
    size: (u32, u32),
    scale: f32,
    /// The game's frame, and the picture of it the window draws. Kept while the game keeps
    /// drawing into the same texture.
    shown: Option<(wgpu::Texture, Image)>,
    /// The game through its own camera, while the scene is looked at through the app's:
    /// the camera drawing it, its frame, and the picture of that.
    player: Option<(Entity, Option<(wgpu::Texture, Image)>)>,
    /// The room the Player view has, in pixels.
    player_size: (u32, u32),
    tool: Tool,
    /// The entity being dragged in the picture, and the part of the picture the chosen one
    /// covers (left, top, right, bottom, each from 0 to 1).
    held: Option<Held>,
    outline: Option<[f32; 4]>,
    handles: Option<Handles>,
    /// The app's own camera, while the scene is looked at through it.
    view: Option<SceneView>,
    /// Whether the app's camera is to look flat at the 2D plane, as the 2D button was last
    /// left; nothing to follow the game's mode.
    flat: Option<bool>,
    stepped: Option<Instant>,
    /// What the bar says of the game, as last looked at.
    status: Status,
    layout: Dock,
    /// The drawer that is open over the strip along the bottom, if one is.
    drawer: Option<&'static str>,
    /// Whether the arrangement is kept in its file as it is changed.
    keeps_layout: bool,
    lists: Lists,
    /// The entity chosen in the tree, and the ones whose children are hidden.
    chosen: Option<Entity>,
    shut: Vec<Entity>,
    /// The agent, what has been said with it, what is being written to it, and whether it
    /// is at work on something.
    /// What has been changed from the app, newest last, and what has been taken back.
    done: Vec<Change>,
    undone: Vec<Change>,
    /// While the game is played from the editor: what to have back when it stops.
    played_from: Option<Played>,
    /// Whether a drag on a field is under way, and whether the next change belongs with
    /// the last one (the same drag, or the same run of typing).
    scrubbing: bool,
    joins: bool,
    changed_at: Option<Instant>,
    /// Where the scene is kept, and what the bar last had to say about it.
    scene: std::path::PathBuf,
    /// Whether this app has saved to `scene` itself: a file there it neither opened whole nor
    /// made is not saved over.
    saved_scene: bool,
    /// The prefab file each entity was saved as here: saving it again updates that file, and
    /// another entity of the same name gets a file of its own.
    prefab_files: std::collections::HashMap<Entity, std::path::PathBuf>,
    told: String,
    /// The entity whose name is being typed in the tree, and what has been typed.
    naming: Option<(Entity, String)>,
    /// The asset a field names, being typed: the field, and what has been typed so far. Set
    /// when the name is given (Enter), so a name half typed loads nothing.
    asset_typed: Option<(AssetField, String)>,
    /// The game's rules as a circuit, as `mira_ui` draws them inside a game.
    graph: mira_ui::signal_graph::SignalGraph,
    /// A script of the game's as boxes and wires, and how it is read.
    script: mira_ui::script_graph::ScriptGraph,
    textures: textures::Textures,
    script_read: ScriptRead,
    script_rename: ScriptRename,
    /// Programs run for panels (git, cargo), by panel, and where what they say comes in.
    runs: Vec<(String, panels::Run)>,
    said_by_runs: (Sender<panels::Ran>, Receiver<panels::Ran>),
    /// The project's files that the engine can use, found by looking through its folder;
    /// nothing until they are first asked for. And what their names must have in them to be
    /// listed.
    files: Option<Vec<panels::AssetFile>>,
    asset_filter: String,
    /// The Output Log's command line and what was run there, and what the Log and the MCP
    /// panel show.
    output: output::Output,
    /// The last log line and MCP call seen, so that an open Log or MCP panel is drawn again
    /// when there are more, even with the game paused.
    heard_up_to: (Option<u64>, Option<u64>),
    /// How the app looks: Neo's appearance as the person has set it for their desktop, and
    /// this app's own say in whether its window is glass.
    desktop: Desktop,
    agent: Box<dyn Agent>,
    said: Vec<Entry<String, Message>>,
    /// The questions from the agent that are shown in the conversation and not yet
    /// answered: each by its number, and where in the conversation it is.
    asks: Vec<(u64, usize)>,
    writing: Document,
    working: bool,
    heard: (Sender<Heard>, Receiver<Heard>),
}

/// How the Script panel's script is read: which it is, when its file was last read, and the
/// reading under way (Idyll takes a moment, so it is read beside the app).
#[derive(Default)]
struct ScriptRead {
    shown: Option<std::path::PathBuf>,
    /// When its file had last changed as it was read (nothing, for a file that wasn't found);
    /// nothing while it hasn't been read.
    read: Option<Option<std::time::SystemTime>>,
    /// The reading under way, and when it is given up.
    reading: Option<(std::sync::mpsc::Receiver<ScriptReading>, std::time::Instant)>,
}

/// A rename asked for in the Script panel: the new name typed, what was last said of it, and
/// the number of the last of the game's renames looked at.
#[derive(Default)]
struct ScriptRename {
    name: String,
    said: Option<String>,
    seen: u64,
}

/// A script read: its parts and any mistake found, or why it couldn't be read; and whether
/// that is all (its outline comes first, and then again wired by what its names mean).
type ScriptReading = (std::path::PathBuf, Result<(Vec<mira_ui::script_graph::Part>, Option<String>), String>, bool);

#[derive(Clone, Copy, Default, PartialEq)]
struct Status {
    paused: bool,
    frame: u64,
}

impl Editor {
    pub fn new(game: mira::app::App) -> Self {
        Self {
            game,
            graphics: None,
            hosted: false,
            size: (0, 0),
            scale: 1.0,
            shown: None,
            player: None,
            player_size: (0, 0),
            tool: Tool::default(),
            held: None,
            outline: None,
            handles: None,
            view: None,
            flat: None,
            stepped: None,
            status: Status::default(),
            layout: std::fs::read_to_string(LAYOUT_FILE)
                .ok()
                .and_then(|kept| kept_layout(&kept))
                .unwrap_or_else(first_layout),
            drawer: None,
            keeps_layout: true,
            lists: Lists::default(),
            chosen: None,
            shut: Vec::new(),
            done: Vec::new(),
            undone: Vec::new(),
            played_from: None,
            scrubbing: false,
            joins: false,
            changed_at: None,
            scene: "scene.json".into(),
            saved_scene: false,
            prefab_files: std::collections::HashMap::new(),
            told: String::new(),
            naming: None,
            asset_typed: None,
            graph: Default::default(),
            script: Default::default(),
            textures: textures::Textures::default(),
            script_read: ScriptRead::default(),
            script_rename: ScriptRename::default(),
            runs: Vec::new(),
            said_by_runs: channel(),
            files: None,
            asset_filter: String::new(),
            output: output::Output::default(),
            heard_up_to: (None, None),
            // By the app's name, not the program's, so that an example of it is the same app.
            desktop: Desktop::with_prefs_file(AppPrefs::path_for("mira")),
            agent: Box::new(NoAgent),
            asks: Vec::new(),
            said: Vec::new(),
            writing: Document::new(""),
            working: false,
            heard: channel(),
        }
    }

    /// Starts from the arrangement the app first has, whatever was kept, and keeps nothing:
    /// for tests, and for showing the app as it comes.
    pub fn with_first_layout(mut self) -> Self {
        self.layout = first_layout();
        self.keeps_layout = false;
        self
    }

    /// Says where the scene is kept: what Save writes.
    pub fn with_scene(mut self, scene: impl Into<std::path::PathBuf>) -> Self {
        self.scene = scene.into();
        self.saved_scene = false;
        self
    }

    /// Why the scene file must not be saved over, if it mustn't.
    fn why_not_save_over(&self) -> Option<String> {
        if self.saved_scene || !self.scene.exists() {
            return None;
        }
        match self.game.world.get_resource::<OpenedScene>() {
            Some(opened) if opened.path == self.scene => opened.problem.clone(),
            _ => Some("it was not opened here".to_owned()),
        }
    }

    /// A component of an entity as plain data, if it has it.
    fn component(&self, entity: Entity, component: &str) -> Option<Value> {
        self.part(Some(entity), component)
    }

    /// A component of an entity, or (with no entity) one of the world's settings, as plain
    /// data.
    fn part(&self, of: Option<Entity>, name: &str) -> Option<Value> {
        let world = &self.game.world;
        if let (Some(entity), WHOLE) = (of, name) {
            return world.contains_entity(entity).then(|| self.whole(entity));
        }
        let registry = world.get_resource::<TypeRegistry>()?;
        match of {
            Some(entity) => named(world, || (registry.get(name)?.get)(world, entity)),
            None => named(world, || (registry.resource(name)?.get)(world)),
        }
    }

    /// Makes a component of an entity, or a setting, what `to` says (nothing takes a
    /// component away), without remembering that it was done. Says whether the game took it.
    fn put_part(&mut self, of: Option<Entity>, name: &str, to: Option<&Value>) -> bool {
        if let (None, SCENE, Some(scene)) = (of, name, to) {
            self.put_scene(scene);
            return true;
        }
        if let (Some(entity), WHOLE) = (of, name) {
            match to {
                // Back again, it is the one chosen, as it was when it went.
                Some(kept) => self.chosen = self.remake(kept, true).or(self.chosen),
                None => {
                    mira::transform::despawn_recursive(&mut self.game.world, entity);
                    if self.chosen == Some(entity) {
                        self.chosen = None;
                    }
                }
            }
            self.lists = Lists::of(&self.game, self.chosen);
            return true;
        }
        // The assets it names by name, loaded and given by their handles.
        let resolved = match to {
            Some(value) => {
                let mut value = value.clone();
                if let Err(err) = mira::asset_server::AssetServer::resolve_names(&mut self.game.world, &mut value) {
                    log::warn!("`{name}` was not changed: {err:#}");
                    return false;
                }
                Some(value)
            }
            None => None,
        };
        let to = resolved.as_ref();
        let taken = self
            .game
            .world
            .resource_scope(|world, registry: &mut TypeRegistry| match (of, to) {
                (Some(entity), to) => {
                    let Some(kind) = registry.get(name) else {
                        return false;
                    };
                    match to {
                        Some(value) => (kind.insert)(world, entity, value).is_ok(),
                        None => {
                            (kind.remove)(world, entity);
                            true
                        }
                    }
                }
                (None, Some(value)) => registry
                    .resource(name)
                    .is_some_and(|kind| (kind.insert)(world, value).is_ok()),
                // A setting is changed, never taken away.
                (None, None) => false,
            });
        self.lists = Lists::of(&self.game, self.chosen);
        taken
    }

    /// An entity and everything under it, as plain data: each with which entity it was
    /// and every registered component it has. What taking it away keeps, to put it back.
    fn whole(&self, entity: Entity) -> Value {
        let world = &self.game.world;
        let mut kept = Vec::new();
        let mut next = vec![entity];
        // Each once, should the hierarchy have a circle in it.
        let mut been = std::collections::HashSet::new();
        while let Some(entity) = next.pop() {
            if !been.insert(entity) {
                continue;
            }
            let mut parts = vec![(WAS.to_owned(), Value::Entity(entity.to_bits()))];
            if let Some(registry) = world.get_resource::<TypeRegistry>() {
                // What scenes keep: what is worked out from that is worked out again.
                for kind in registry.saved() {
                    if let Some(value) = named(world, || (kind.get)(world, entity)) {
                        parts.push((kind.name.to_owned(), value));
                    }
                }
            }
            kept.push(Value::Map(parts));
            // What the engine makes again by itself (the parts of a model) is not kept.
            next.extend(
                mira::relation::related::<Parent>(world, entity)
                    .iter()
                    .rev()
                    .filter(|under| world.get::<NotSaved>(**under).is_none()),
            );
        }
        Value::List(kept)
    }

    /// Makes entities again from what [`whole`](Self::whole) kept, and returns the first of
    /// them. They are new entities; with `in_place_of`, everything the app remembers about
    /// the old ones (changes made to them, which is chosen) now means the new ones.
    fn remake(&mut self, kept: &Value, in_place_of: bool) -> Option<Entity> {
        let Value::List(kept) = kept else { return None };
        // New entities first, so that what points at another of them can be pointed right.
        let became: Vec<(u64, Entity)> = kept
            .iter()
            .filter_map(|parts| match parts.field(WAS) {
                Some(Value::Entity(was)) => Some((*was, self.game.world.spawn(()))),
                _ => None,
            })
            .collect();
        for (parts, (_, entity)) in kept.iter().zip(&became) {
            let Value::Map(parts) = parts else { continue };
            for (name, value) in parts.iter().filter(|(name, _)| name != WAS) {
                let mut value = value.clone();
                for (was, now) in &became {
                    repoint(&mut value, *was, now.to_bits());
                }
                if mira::asset_server::AssetServer::resolve_names(&mut self.game.world, &mut value).is_err() {
                    continue;
                }
                self.game
                    .world
                    .resource_scope(|world, registry: &mut TypeRegistry| {
                        if let Some(kind) = registry.get(name) {
                            let _ = (kind.insert)(world, *entity, &value);
                        }
                    });
            }
        }
        if in_place_of {
            for (was, now) in &became {
                self.now_means(Entity::from_bits(*was), *now);
            }
        }
        became.first().map(|(_, entity)| *entity)
    }

    /// From now on, what the app remembers of one entity is of another: after an entity
    /// that was taken away has been made again, as a new one.
    fn now_means(&mut self, was: Entity, now: Entity) {
        for change in self.done.iter_mut().chain(&mut self.undone) {
            if change.entity == Some(was) {
                change.entity = Some(now);
            }
            for value in change.before.iter_mut().chain(&mut change.after) {
                repoint(value, was.to_bits(), now.to_bits());
            }
        }
        if self.chosen == Some(was) {
            self.chosen = Some(now);
        }
        for shut in &mut self.shut {
            if *shut == was {
                *shut = now;
            }
        }
    }

    /// Remembers something already done to the game, so that it can be taken back.
    fn remember(&mut self, entity: Entity, before: Option<Value>, after: Option<Value>) {
        self.done.push(Change {
            entity: Some(entity),
            component: WHOLE.to_owned(),
            path: Vec::new(),
            before,
            after,
        });
        self.joins = false;
        self.undone.clear();
        self.lists = Lists::of(&self.game, self.chosen);
    }

    /// Whether the scene is worked on flat, in the 2D plane: the game is 2D, or the app's
    /// camera looks straight at the plane. Things are then put and slid in the plane, not
    /// on the ground.
    fn works_flat(&self) -> bool {
        mode::is_2d(&self.game.world) || self.view.as_ref().is_some_and(|view| view.flat)
    }

    /// Whether the app's camera looks flat at the 2D plane, or will when it is looked
    /// through: as the 2D button was left, or else as the game is.
    pub fn flat_view(&self) -> bool {
        self.flat.unwrap_or_else(|| mode::is_2d(&self.game.world))
    }

    /// Where on the ground the middle of the picture is: where a new thing goes. In 2D,
    /// where the middle of the picture is on the plane at z = 0.
    fn before_the_eye(&mut self) -> Vec3 {
        let Some((camera, eye)) = self.eye() else {
            return Vec3::ZERO;
        };
        let aspect = self.place(Point::new(0.0, 0.0)).0;
        let ray = scene::sight(&camera, eye, Vec2::new(0.5, 0.5), aspect);
        if self.works_flat() {
            return scene::on_plane(ray, 0.0).unwrap_or(Vec3::new(ray.from.x, ray.from.y, 0.0));
        }
        // Not somewhere off at the horizon.
        const FAR: f32 = 200.0;
        let level = scene::on_ground(ray, 0.0).filter(|at| (*at - ray.from).length() < FAR);
        // Land, or other ground that is worked out, may be higher than nought there, or lower.
        let Some(grounds) = self.game.world.get_resource::<mira::ground::Grounds>() else {
            return level.unwrap_or(Vec3::ZERO);
        };
        let at = grounds
            .seen(ray.from, ray.along, FAR)
            .or(level)
            .unwrap_or(Vec3::ZERO);
        let high = grounds.height(Vec2::new(at.x, at.z));
        Vec3::new(at.x, high.unwrap_or(at.y), at.z)
    }

    /// Puts a new thing in the scene, on the ground in the middle of the picture, and
    /// chooses it. In 2D it goes in the plane, in the middle of the picture: a floor faces
    /// the camera, and a camera is a 2D one.
    fn put_in(&mut self, what: Placed) {
        let at = self.before_the_eye();
        let (flat, two_d) = (self.works_flat(), mode::is_2d(&self.game.world));
        let world = &mut self.game.world;
        let shape = |world: &mut mira::ecs::World, what: Placed| {
            world.resource_scope(|world, server: &mut AssetServer| {
                let meshes = world.resource_mut::<Assets<Mesh>>();
                match what {
                    Placed::Cube => server.cube(meshes, 1.0),
                    Placed::Ball => server.sphere(meshes, 0.5),
                    _ => server.plane(meshes, 10.0),
                }
            })
        };
        let has_shapes =
            world.contains_resource::<AssetServer>() && world.contains_resource::<Assets<Mesh>>();
        let above = |height: f32| Transform::from_translation(if flat { at } else { at + Vec3::Y * height });
        let entity = match what {
            Placed::Cube | Placed::Ball | Placed::Floor if !has_shapes => return,
            Placed::Cube => {
                let mesh = shape(world, what);
                world.spawn((
                    above(0.5),
                    Mesh3d(mesh),
                    Material::default(),
                    Name::new("Cube"),
                ))
            }
            Placed::Ball => {
                let mesh = shape(world, what);
                world.spawn((
                    above(0.5),
                    Mesh3d(mesh),
                    Material::default(),
                    Name::new("Ball"),
                ))
            }
            Placed::Floor => {
                let mesh = shape(world, what);
                let facing = match flat {
                    true => glam::Quat::from_rotation_x(std::f32::consts::FRAC_PI_2),
                    false => glam::Quat::IDENTITY,
                };
                world.spawn((
                    above(0.0).with_rotation(facing),
                    Mesh3d(mesh),
                    Material::default(),
                    Name::new("Floor"),
                ))
            }
            Placed::Sun => world.spawn((
                Transform::IDENTITY.looking_at(Vec3::new(-0.5, -1.0, -0.35), Vec3::Y),
                DirectionalLight::default(),
                Name::new("Sun"),
            )),
            // Not looked through until it is made the active one: the game keeps its view.
            Placed::Camera if two_d => {
                let (mut place, camera) = mode::camera_2d(FLAT_HEIGHT);
                place.translation += at.with_z(0.0);
                world.spawn((place, Camera { active: false, ..camera }, Name::new("Camera")))
            }
            Placed::Camera => world.spawn((
                above(2.0),
                Camera {
                    active: false,
                    ..Camera::default()
                },
                Name::new("Camera"),
            )),
            Placed::Empty => world.spawn((above(0.0), Name::new("Empty"))),
        };
        self.chosen = Some(entity);
        let made = self.whole(entity);
        self.remember(entity, None, Some(made));
    }

    /// Puts one of the game's features in the scene, standing on the ground in the middle of
    /// the picture, and chooses it.
    fn put_in_feature(&mut self, name: &str) {
        let at = self.before_the_eye();
        match mira::feature::place(&mut self.game.world, name, at) {
            Ok(entity) => {
                self.chosen = Some(entity);
                let made = self.whole(entity);
                self.remember(entity, None, Some(made));
            }
            Err(why) => self.told = why,
        }
    }

    /// The folder asset names are counted from: the asset server's, or where the app runs.
    fn assets_root(&self) -> std::path::PathBuf {
        self.game
            .world
            .get_resource::<AssetServer>()
            .map_or_else(|| ".".into(), |server| server.root().to_owned())
    }

    /// Puts a model file in the scene, on the ground in the middle of the picture: an
    /// entity named for the file, which the engine fills with the model's parts once the
    /// file has been read. The window is not held up while it is.
    fn put_in_model(&mut self, name: &str) {
        let at = self.before_the_eye();
        let world = &mut self.game.world;
        let ready = world.contains_resource::<AssetServer>()
            && world.contains_resource::<Assets<Mesh>>()
            && world.contains_resource::<Assets<mira::render::Image>>();
        if !ready {
            self.told = "this game has nowhere to keep models".to_owned();
            return;
        }
        let called = std::path::Path::new(name)
            .file_stem()
            .map_or(name.to_owned(), |stem| stem.to_string_lossy().into_owned());
        let root = world.spawn((
            Transform::from_translation(at),
            Name::new(called),
            mira::asset_server::Model::new(name),
        ));
        self.told = format!("reading {name}");
        self.chosen = Some(root);
        let made = self.whole(root);
        self.remember(root, None, Some(made));
    }

    /// Adds what a saved scene or prefab holds to the scene, its top entities moved so that
    /// the first stands on the ground in the middle of the picture. Each top entity is one
    /// thing to take back.
    fn put_in_scene(&mut self, name: &str) {
        let at = self.before_the_eye();
        let file = self.assets_root().join(name);
        let scene = match Scene::load(&file) {
            Ok(scene) => scene,
            Err(why) => {
                self.told = format!("{name} could not be read: {why:#}");
                return;
            }
        };
        let world = &mut self.game.world;
        let spawned =
            world.resource_scope(|world, registry: &mut TypeRegistry| scene.spawn(world, registry));
        mira::relation::sync::<Parent>(world);
        // Its top entities: the ones under nothing that came with them.
        let tops: Vec<Entity> = spawned
            .entities
            .iter()
            .copied()
            .filter(|entity| {
                world
                    .get::<Parent>(*entity)
                    .is_none_or(|parent| !spawned.entities.contains(&parent.0))
            })
            .collect();
        let first = tops
            .iter()
            .find_map(|top| world.get::<Transform>(*top).map(|place| place.translation));
        if let Some(first) = first {
            let by = Vec3::new(at.x - first.x, 0.0, at.z - first.z);
            for top in &tops {
                if let Some(place) = world.get_mut::<Transform>(*top) {
                    place.translation += by;
                }
            }
        }
        if !spawned.skipped.is_empty() {
            self.told = format!("{name}: {} parts left out", spawned.skipped.len());
        }
        self.chosen = tops.first().copied().or(self.chosen);
        for top in tops {
            let made = self.whole(top);
            self.remember(top, None, Some(made));
        }
    }

    /// The entities a scene is made of: each with a component that scenes keep and that is not
    /// the app's own, at the top of what it is in (what is under one comes with it).
    fn scene_tops(&mut self) -> Vec<Entity> {
        let world = &mut self.game.world;
        mira::relation::sync::<Parent>(world);
        let Some(registry) = world.get_resource::<TypeRegistry>() else {
            return Vec::new();
        };
        let mut kept = std::collections::BTreeSet::new();
        for kind in registry.saved() {
            kept.extend((kind.entities)(world).into_iter().filter(|entity| !world.has::<NotSaved>(*entity)));
        }
        let top = |entity: &Entity| world.get::<Parent>(*entity).is_none_or(|parent| !kept.contains(&parent.0));
        kept.iter().copied().filter(top).collect()
    }

    /// The whole scene as plain data, to have back: its entities as [`whole`](Self::whole)
    /// keeps them, the world's settings, and whether it is 2D or 3D.
    fn scene_kept(&mut self) -> Value {
        let mut entities = Vec::new();
        for top in self.scene_tops() {
            if let Value::List(kept) = self.whole(top) {
                entities.extend(kept);
            }
        }
        let world = &self.game.world;
        let settings = world.get_resource::<TypeRegistry>().map_or_else(Vec::new, |registry| {
            registry
                .resources()
                .filter_map(|kind| Some((kind.name.to_owned(), named(world, || (kind.get)(world))?)))
                .collect()
        });
        let mode = world.get_resource::<GameMode>().copied().unwrap_or_default();
        Value::Map(vec![
            ("entities".to_owned(), Value::List(entities)),
            ("settings".to_owned(), Value::Map(settings)),
            ("mode".to_owned(), Value::Text(mode.name().to_owned())),
        ])
    }

    /// Takes away the whole scene: everything that is not the app's own.
    fn clear_scene(&mut self) {
        for top in self.scene_tops() {
            mira::transform::despawn_recursive(&mut self.game.world, top);
        }
    }

    /// Makes the scene what [`scene_kept`](Self::scene_kept) kept, in place of what is there:
    /// its mode, then its settings as they were, then its entities, as new ones that what the
    /// app remembers of the old ones now means.
    fn put_scene(&mut self, kept: &Value) {
        let viewing = self.view.is_some();
        self.look_through(false);
        self.clear_scene();
        let mode = match kept.field("mode") {
            Some(Value::Text(name)) => GameMode::named(name),
            _ => None,
        };
        if let Some(mode) = mode {
            mode::set(&mut self.game.world, mode);
        }
        if let Some(Value::Map(settings)) = kept.field("settings") {
            for (name, value) in settings {
                let mut value = value.clone();
                if AssetServer::resolve_names(&mut self.game.world, &mut value).is_err() {
                    continue;
                }
                self.game.world.resource_scope(|world, registry: &mut TypeRegistry| {
                    if let Some(kind) = registry.resource(name) {
                        let _ = (kind.insert)(world, &value);
                    }
                });
            }
        }
        if let Some(entities) = kept.field("entities") {
            self.remake(entities, true);
        }
        mira::relation::sync::<Parent>(&mut self.game.world);
        self.after_new_scene(viewing);
    }

    /// Makes a new scene of a kind: that mode's starting scene, in place of everything in the
    /// scene now, and the game that mode. One change, which Undo takes back whole.
    fn new_scene(&mut self, mode: GameMode) {
        if self.played_from.is_some() {
            self.told = "stop playing first: a new scene is made in the scene as edited".to_owned();
            return;
        }
        let world = &self.game.world;
        let can = match mode {
            GameMode::TwoD => world.contains_resource::<TypeRegistry>(),
            GameMode::ThreeD => {
                world.contains_resource::<TypeRegistry>()
                    && world.contains_resource::<AssetServer>()
                    && world.contains_resource::<Assets<Mesh>>()
            }
        };
        if !can {
            self.told = format!("no new {} scene: this game has nowhere to keep its shapes", mode.name());
            return;
        }
        // The game's cameras looked through again, so that the scene is kept as the game has
        // it and not as the app has it while its own camera is looked through.
        let viewing = self.view.is_some();
        self.look_through(false);
        let before = self.scene_kept();
        self.clear_scene();
        let world = &mut self.game.world;
        match mode {
            GameMode::TwoD => crate::starter_2d::scene(world),
            GameMode::ThreeD => {
                mode::set(world, GameMode::ThreeD);
                let mut once = mira::ecs::Schedule::default();
                once.add_systems(crate::starter::scene);
                once.run(world);
            }
        }
        let after = self.scene_kept();
        self.done.push(Change {
            entity: None,
            component: SCENE.to_owned(),
            path: Vec::new(),
            before: Some(before),
            after: Some(after),
        });
        self.joins = false;
        self.undone.clear();
        self.after_new_scene(viewing);
        self.told = format!("a new {} scene", mode.name());
    }

    /// What the app knows of the scene, made to fit one that has been put in place of it:
    /// nothing chosen or held, the 2D button following the game's mode again, and the app's
    /// camera, if it was being looked through (`viewing`), made again at the new scene's
    /// camera.
    fn after_new_scene(&mut self, viewing: bool) {
        self.chosen = None;
        self.held = None;
        self.naming = None;
        self.flat = None;
        self.player = None;
        if viewing {
            self.look_through(true);
        }
        self.lists = Lists::of(&self.game, self.chosen);
    }

    /// Whether the game is being played from the scene as edited (and will be had back).
    pub fn is_playing_in_editor(&self) -> bool {
        self.played_from.is_some()
    }

    /// Plays the game from the scene as edited, or stops it and has the scene back.
    ///
    /// Play keeps the scene (every registered component and setting) and lets the game run.
    /// Stop pauses it and puts the scene back as it was: what the game made is gone, what it
    /// changed is as it was, what it took away is back, and the signals stand where they
    /// did. What was changed by hand while it played goes too, and the history is as it was
    /// when play began: playing is trying, and editing is done with the game stopped.
    fn play_in_editor(&mut self) {
        match self.played_from.take() {
            None => {
                let world = &self.game.world;
                let Some(registry) = world.get_resource::<TypeRegistry>() else {
                    self.told = "the game has nothing registered, so nothing could be had back: not played".to_owned();
                    return;
                };
                let scene = Scene::capture(world, registry);
                let signals = world.get_resource::<mira::signal::Signals>().map(mira::signal::Signals::now);
                self.played_from = Some(Played { scene, done: self.done.clone(), undone: self.undone.clone(), signals });
                if let Some(live) = self.resource::<Live>() {
                    live.resume();
                }
                self.tool = Tool::Play;
                self.told = "playing: stop to have the scene back as it was edited".to_owned();
            }
            Some(Played { scene, done, undone, signals }) => {
                if let Some(live) = self.resource::<Live>() {
                    live.pause();
                }
                let world = &mut self.game.world;
                let restored = world.resource_scope(|world, registry: &mut TypeRegistry| scene.restore(world, registry));
                if let (Some(signals), Some(at)) = (world.get_resource_mut::<mira::signal::Signals>(), &signals) {
                    signals.go_back_to(at);
                }
                let left_out = restored.skipped.len();
                // The history as it was when play began, whatever was undone or done since.
                self.done = done;
                self.undone = undone;
                // What the game took away is back, under new ids: what the editor knows of it
                // follows it there.
                let moved: std::collections::HashMap<Entity, Entity> = scene
                    .entities
                    .iter()
                    .zip(&restored.entities)
                    .map(|(saved, &now)| (Entity::from_bits(saved.id), now))
                    .filter(|(was, now)| was != now)
                    .collect();
                if !moved.is_empty() {
                    let follow = |entity: &mut Entity| *entity = moved.get(entity).copied().unwrap_or(*entity);
                    for change in self.done.iter_mut().chain(self.undone.iter_mut()) {
                        if let Some(entity) = &mut change.entity {
                            follow(entity);
                        }
                    }
                    if let Some(chosen) = &mut self.chosen {
                        follow(chosen);
                    }
                    self.shut.iter_mut().for_each(follow);
                    self.prefab_files = std::mem::take(&mut self.prefab_files)
                        .into_iter()
                        .map(|(mut entity, path)| {
                            follow(&mut entity);
                            (entity, path)
                        })
                        .collect();
                }
                self.chosen = self.chosen.filter(|entity| self.game.world.contains_entity(*entity));
                self.tool = Tool::Move;
                self.told = match left_out {
                    0 => "stopped: the scene is as it was edited".to_owned(),
                    left => format!("stopped: the scene is as it was edited, but for {left} part(s) that could not be put back"),
                };
            }
        }
    }

    /// Saves the chosen entity, with everything under it, as a prefab: a scene file in the
    /// project's `prefabs` folder, called after the entity.
    fn save_prefab(&mut self) {
        let Some(entity) = self.chosen else { return };
        let world = &self.game.world;
        let Some(registry) = world.get_resource::<TypeRegistry>() else {
            return;
        };
        let called = world
            .get::<Name>(entity)
            .map_or(format!("entity-{}", entity.index()), |name| name.0.clone());
        // A name that is safe as a file's: letters, digits, dashes.
        let file: String = called
            .chars()
            .map(|letter| {
                if letter.is_alphanumeric() {
                    letter.to_ascii_lowercase()
                } else {
                    '-'
                }
            })
            .collect();
        let file = if file.trim_matches('-').is_empty() { format!("entity-{}", entity.index()) } else { file };
        let folder = self.assets_root().join("prefabs");
        // The file it was saved as before; else the first of its name not taken already, so
        // that another prefab is never saved over.
        let path = match self.prefab_files.get(&entity) {
            Some(path) => path.clone(),
            None => (1..)
                .map(|n| folder.join(if n == 1 { format!("{file}.json") } else { format!("{file}-{n}.json") }))
                .find(|path| !path.exists())
                .expect("a free name"),
        };
        let saved = std::fs::create_dir_all(&folder)
            .map_err(anyhow::Error::from)
            .and_then(|()| Scene::capture_tree(world, registry, entity).save(&path));
        let shown = path.file_name().map_or_else(String::new, |name| name.to_string_lossy().into_owned());
        self.told = match saved {
            Ok(()) => {
                self.prefab_files.insert(entity, path.clone());
                format!("saved prefabs/{shown}")
            }
            Err(why) => format!("not saved: {why}"),
        };
        if self.files.is_some() {
            self.files = Some(panels::project_files(&self.assets_root()));
        }
    }

    /// Changes a component of an entity, and remembers it so that it can be taken back.
    fn change(&mut self, entity: Entity, component: &str, path: Vec<String>, to: Option<Value>) {
        // An entity is never put inside itself, or inside what is inside it: the hierarchy
        // would be a circle, which nothing could walk to its end.
        if let (true, Some(Value::Entity(bits))) = (component == "mira.Parent", &to) {
            if self.is_within(Entity::from_bits(*bits), entity) {
                self.told = "an entity can't be put inside itself, or inside what is inside it".to_owned();
                return;
            }
        }
        self.change_of(Some(entity), component, path, to);
    }

    /// Whether `place` is `entity` or somewhere inside it.
    fn is_within(&self, place: Entity, entity: Entity) -> bool {
        let world = &self.game.world;
        let mut at = place;
        // Bounded, in case the hierarchy already has a circle in it.
        for _ in 0..4096 {
            if at == entity {
                return true;
            }
            match world.get::<Parent>(at) {
                Some(parent) => at = parent.0,
                None => return false,
            }
        }
        true
    }

    /// Changes a component of an entity, or a setting, and remembers it so that it can be
    /// taken back. What is changed in one drag, or typed in one run, is remembered as one
    /// change.
    fn change_of(&mut self, of: Option<Entity>, name: &str, path: Vec<String>, to: Option<Value>) {
        let before = self.part(of, name);
        if before == to || !self.put_part(of, name, to.as_ref()) {
            return;
        }
        let now = Instant::now();
        let soon = self
            .changed_at
            .is_some_and(|last| now.duration_since(last) < Duration::from_millis(800));
        self.changed_at = Some(now);
        let same = self.done.last().is_some_and(|last| {
            (last.entity, last.component.as_str(), &last.path) == (of, name, &path)
        });
        // A drag joins up to its end; typing joins while it keeps coming.
        if same && (self.joins || !self.scrubbing && soon && !path.is_empty()) {
            self.done.last_mut().expect("there is a last").after = to;
        } else {
            self.done.push(Change {
                entity: of,
                component: name.to_owned(),
                path,
                before,
                after: to,
            });
        }
        self.joins = self.scrubbing;
        self.undone.clear();
    }

    /// Whether the settings panel is showing.
    pub fn settings_open(&self) -> bool {
        self.desktop.settings_open
    }

    /// Whether there is a change to take back, and one to make again.
    pub fn can_undo(&self) -> (bool, bool) {
        (!self.done.is_empty(), !self.undone.is_empty())
    }

    /// Gives the app the agent its conversation panel talks to.
    pub fn with_agent(mut self, agent: impl Agent + 'static) -> Self {
        self.agent = Box::new(agent);
        self
    }

    /// What has been said between the person and the agent, a use of a tool as a note of
    /// the tool's name.
    pub fn said(&self) -> Vec<Said> {
        self.said
            .iter()
            .filter_map(|entry| match entry {
                Entry::Said(said) => Some(said.clone()),
                Entry::Tool(tool) => Some(Said::new(Speaker::Note, tool.name.clone())),
                Entry::Ask(_) => None,
            })
            .collect()
    }

    /// The row for one use of a tool.
    fn tool(&mut self, id: &str) -> Option<&mut ToolRow<String>> {
        self.said.iter_mut().rev().find_map(|entry| match entry {
            Entry::Tool(tool) if tool.id == id => Some(tool),
            _ => None,
        })
    }

    fn note(&mut self, who: Speaker, text: impl Into<String>) {
        self.said.push(Entry::Said(Said::new(who, text.into())));
    }

    /// What the agent is told with each thing asked, without its being typed: what is
    /// chosen in the app, so that "this" and "it" mean something.
    fn context(&self) -> String {
        let Some(entity) = self.chosen else {
            return String::new();
        };
        let named = self.lists.names.iter().find(|(named, _)| *named == entity);
        let parts: Vec<&str> = self
            .lists
            .chosen
            .iter()
            .map(|(name, _)| name.as_str())
            .collect();
        format!(
            "(In the mira app, the entity chosen is {} (entity id {}), which has: {}.)\n\n",
            named.map_or("unnamed".to_owned(), |(_, name)| format!("\"{name}\"")),
            entity.to_bits(),
            parts.join(", "),
        )
    }

    /// Shows in the conversation what the agent has asked leave for and is still waiting
    /// on, each with the buttons to allow or refuse it. Says whether anything was added.
    fn hear_asks(&mut self) -> bool {
        let waiting: Vec<mira::remote::Approval> = self
            .game
            .world
            .get_resource::<mira::remote::Approvals>()
            .map_or(Vec::new(), |approvals| {
                approvals.waiting().cloned().collect()
            });
        let mut any = false;
        for asked in waiting {
            if self.asks.iter().any(|(id, _)| *id == asked.id) {
                continue;
            }
            any = true;
            self.asks.push((asked.id, self.said.len()));
            self.said.push(Entry::Ask(Asking {
                what: format!("The agent wants to use {}", asked.what),
                detail: asked.detail,
                choices: vec![
                    ("Allow".to_owned(), Message::Approve(asked.id, true)),
                    ("Refuse".to_owned(), Message::Approve(asked.id, false)),
                ],
            }));
        }
        any
    }

    /// Takes in what the agent has said since last looked. Says whether there was anything.
    fn listen(&mut self) -> bool {
        let mut any = self.hear_asks();
        while let Ok(heard) = self.heard.1.try_recv() {
            any = true;
            match heard {
                // Its answer grows where it stands, until something else is said.
                Heard::Text(more) => match self.said.last_mut() {
                    Some(Entry::Said(last)) if last.who == Speaker::Them => last.text += &more,
                    _ => self.note(Speaker::Them, more),
                },
                // A use of a tool is a row of its own, filled in as more is known of it.
                Heard::Tool { id, name } => {
                    self.said.push(Entry::Tool(ToolRow::new(id, name, "")));
                }
                Heard::Given { id, more } => {
                    if let Some(tool) = self.tool(&id) {
                        tool.input += &more;
                        // Shut, the row says what the tool was given, as far as fits.
                        tool.summary = tool.input.chars().take(60).collect();
                    }
                }
                Heard::Back {
                    id,
                    text,
                    failed,
                    picture,
                } => {
                    if let Some(tool) = self.tool(&id) {
                        tool.result = text;
                        tool.state = if failed {
                            ToolState::Failed
                        } else {
                            ToolState::Done
                        };
                        tool.image = picture
                            .map(|(width, height, pixels)| Image::new(width, height, pixels));
                    }
                }
                Heard::Done => self.working = false,
                Heard::Failed(why) => {
                    self.working = false;
                    self.note(Speaker::Note, why);
                }
            }
        }
        any
    }

    /// The game being shown.
    pub fn game(&self) -> &mira::app::App {
        &self.game
    }

    pub fn game_mut(&mut self) -> &mut mira::app::App {
        &mut self.game
    }

    /// The entity chosen in the tree, whose parts the inspector shows.
    pub fn chosen(&self) -> Option<Entity> {
        self.chosen
    }

    fn resource<R: 'static>(&mut self) -> Option<&mut R> {
        self.game.world.get_resource_mut::<R>()
    }

    /// Has the game's own camera draw a picture for the Player view while that panel is in
    /// front and the scene is looked at through the app's camera, and not otherwise.
    fn aim_player(&mut self) {
        let (width, height) = self.player_size;
        let wanted = self
            .view
            .as_ref()
            .and_then(|view| view.games.first().copied())
            .filter(|_| self.layout.shown().contains(&PLAYER) && width > 0 && height > 0);
        let world = &mut self.game.world;
        let drawing = self.player.as_ref().map(|(camera, _)| *camera);
        if drawing != wanted {
            if let Some(camera) = drawing {
                world.remove::<ViewTarget>(camera);
            }
            self.player = wanted.map(|camera| (camera, None));
        }
        if let Some(camera) = wanted {
            let target = ViewTarget::new(width, height);
            if world.get::<ViewTarget>(camera).copied() != Some(target) {
                world.insert(camera, (target,));
            }
        }
    }

    /// How big the picture in the Player view is, when there is one.
    pub fn player_picture(&self) -> Option<(u32, u32)> {
        let (_, shown) = self.player.as_ref()?;
        shown.as_ref().map(|(texture, _)| (texture.width(), texture.height()))
    }

    /// The game through its own camera, beside the scene.
    fn player_view(&self) -> Element<Message> {
        if self.view.is_none() {
            return container(
                text("The game's own camera is in the Game panel. Look at the scene through the app's camera, and the player's view is kept here.")
                    .size(13.0)
                    .tone(Tone::Muted),
            )
            .padding(14.0)
            .into();
        }
        let picture = self
            .player
            .as_ref()
            .and_then(|(_, shown)| shown.as_ref().map(|(_, image)| image));
        viewport(picture)
            .on_resize(Message::PlayerResized)
            .playing(true)
            .into()
    }

    /// The camera the game is seen through, and where it is. One that has only just been
    /// made, and has not been placed in the world by a frame yet, is where its place and
    /// those of what it is under put it.
    fn eye(&mut self) -> Option<(Camera, Mat4)> {
        let world = &mut self.game.world;
        let seen = world.query::<(Entity, &Camera, Option<&GlobalTransform>)>();
        let (entity, camera, placed) = seen
            .iter()
            .find(|(_, camera, _)| camera.active)
            .map(|(entity, camera, placed)| (entity, *camera, placed.map(|placed| placed.0)))?;
        Some((camera, placed.unwrap_or_else(|| unplaced(world, entity))))
    }

    /// How wide the picture is for how tall, and a place in it (in points) counted from 0
    /// to 1 across and down.
    fn place(&self, at: Point) -> (f32, Vec2) {
        let (wide, tall) = (self.size.0.max(1) as f32, self.size.1.max(1) as f32);
        let at = Vec2::new(at.x * self.scale / wide, at.y * self.scale / tall);
        (wide / tall, at)
    }

    /// The box an entity fills, in its own space: its mesh's, or a small one for what has
    /// none (a light, a camera).
    fn extent(&self, entity: Entity) -> (Vec3, Vec3) {
        let world = &self.game.world;
        let mesh = world
            .get::<Mesh3d>(entity)
            .zip(world.get_resource::<Assets<Mesh>>())
            .and_then(|(mesh, meshes)| meshes.get(mesh.0));
        let Some(mesh) = mesh.filter(|mesh| !mesh.vertices.is_empty()) else {
            return (Vec3::splat(-0.25), Vec3::splat(0.25));
        };
        mesh.vertices.iter().fold(
            (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY)),
            |(least, most), vertex| {
                let at = Vec3::from(vertex.position);
                (least.min(at), most.max(at))
            },
        )
    }

    /// The entity nearest the eye along a line of sight, and where the line enters it.
    fn under(&mut self, ray: scene::Ray) -> Option<(Entity, Vec3)> {
        let placed: Vec<(Entity, Mat4)> = self
            .game
            .world
            .query::<(Entity, &GlobalTransform)>()
            .iter()
            .map(|(entity, placed)| (entity, placed.0))
            .collect();
        placed
            .into_iter()
            // The eye is not something seen.
            // The eye is not something seen; nor is anything else that is the app's own.
            .filter(|(entity, _)| {
                let world = &self.game.world;
                world.get::<NotSaved>(*entity).is_none()
                    && world
                        .get::<Camera>(*entity)
                        .is_none_or(|camera| !camera.active)
            })
            .filter_map(|(entity, placed)| {
                let (least, most) = self.extent(entity);
                Some((entity, scene::enters(ray, placed, least, most)?))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(entity, along)| (entity, ray.from + ray.along * along))
    }

    /// Looks at the scene through the app's own camera (made where the game's is, the first
    /// time), or gives the view back to the game's. It looks flat at the 2D plane, or in depth,
    /// as [`flat_view`](Self::flat_view) says.
    fn look_through(&mut self, own: bool) {
        let flat = self.flat_view();
        let world = &mut self.game.world;
        match (own, self.view.take()) {
            (true, None) => {
                let Some((camera, eye)) = self.eye() else {
                    return;
                };
                let world = &mut self.game.world;
                let games: Vec<Entity> = world
                    .query::<(Entity, &Camera)>()
                    .iter()
                    .filter(|(_, camera)| camera.active)
                    .map(|(entity, _)| entity)
                    .collect();
                for game in &games {
                    if let Some(camera) = world.get_mut::<Camera>(*game) {
                        camera.active = false;
                    }
                }
                // Where the game's camera is, looking the same way.
                let (_, rotation, translation) = eye.to_scale_rotation_translation();
                let ahead = rotation * Vec3::NEG_Z;
                let (turn, tilt) = ((-ahead.x).atan2(-ahead.z), ahead.y.clamp(-1.0, 1.0).asin());
                let (place, seeing, turn, tilt) = match flat {
                    // Flat, in front of the plane where the game's camera is across and up, as
                    // tall as its view if it is flat too.
                    true => {
                        let height = camera.orthographic_height.unwrap_or(FLAT_HEIGHT);
                        let (place, flat) = flat_camera(camera, translation.truncate(), height);
                        (place, flat, 0.0, 0.0)
                    }
                    // A scene is looked over in perspective, whatever the game's own view is.
                    false => (
                        Transform::from_translation(translation).with_rotation(rotation),
                        Camera { orthographic_height: None, ..camera },
                        turn,
                        tilt,
                    ),
                };
                let entity = world.spawn((place, seeing, NotSaved));
                self.view = Some(SceneView {
                    entity,
                    turn,
                    tilt,
                    games,
                    turning: None,
                    flying: [false; 6],
                    flat,
                    panning: None,
                });
            }
            (false, Some(view)) => {
                world.despawn(view.entity);
                for game in view.games {
                    if let Some(camera) = world.get_mut::<Camera>(game) {
                        camera.active = true;
                    }
                }
            }
            (_, view) => self.view = view,
        }
        self.held = None;
    }

    /// The 2D button: the app's camera made to look flat at the 2D plane, or over the scene
    /// in depth, looking at the same place. Kept for when the scene is next looked at
    /// through it, if it isn't now.
    fn make_flat(&mut self, flat: bool) {
        self.flat = Some(flat);
        self.told = format!("the scene view is {}", if flat { "2D" } else { "3D" });
        let Some(view) = &self.view else { return };
        if view.flat == flat {
            return;
        }
        let entity = view.entity;
        let aspect = self.place(Point::new(0.0, 0.0)).0;
        let world = &mut self.game.world;
        let (Some(place), Some(camera)) = (world.get::<Transform>(entity).copied(), world.get::<Camera>(entity).copied()) else {
            return;
        };
        let (widening, _) = Camera { orthographic_height: None, ..camera }.spread();
        let (place, seeing) = match flat {
            // What it looks at, if it looks at the plane, is the middle of the flat view, which
            // is as tall as the view of it was there.
            true => {
                let ray = scene::sight(&camera, place.matrix(), Vec2::new(0.5, 0.5), aspect);
                let seen = scene::on_plane(ray, 0.0).filter(|at| (*at - ray.from).length() < FLAT_HEIGHTS.1 * 2.0);
                let (middle, height) = match seen {
                    Some(at) => (at.truncate(), 2.0 * (at - ray.from).length() * widening),
                    None => (place.translation.truncate(), FLAT_HEIGHT),
                };
                flat_camera(camera, middle, height)
            }
            // Square on to the plane, as far off as sees it as tall.
            false => {
                let height = camera.orthographic_height.unwrap_or(FLAT_HEIGHT);
                let off = height * 0.5 / widening.max(1e-3);
                let engine = Camera::default();
                (
                    Transform::from_translation(place.translation.truncate().extend(off)),
                    Camera { orthographic_height: None, near: engine.near, far: engine.far, ..camera },
                )
            }
        };
        world.insert(entity, (place, seeing));
        let view = self.view.as_mut().expect("looked through");
        (view.flat, view.turn, view.tilt, view.turning, view.panning) = (flat, 0.0, 0.0, None, None);
        view.flying = [false; 6];
        self.held = None;
    }

    /// Flies the app's camera with what was done in the picture, if that is what it was:
    /// the right button held turns it, the wheel moves it in and out, and with the right
    /// button held W A S D Q E fly it. Flat, the right or middle button held pans it and the
    /// wheel zooms it. Says whether the event was for the camera.
    fn fly(&mut self, event: &ViewportEvent) -> bool {
        if self.view.as_ref().is_some_and(|view| view.flat) {
            return self.pan(event);
        }
        let Some(view) = &mut self.view else {
            return false;
        };
        match event {
            ViewportEvent::Pressed(at, PointerButton::Secondary) => view.turning = Some(*at),
            ViewportEvent::Released(_, PointerButton::Secondary) | ViewportEvent::AllReleased => {
                view.turning = None;
                view.flying = [false; 6];
                // Letting go of everything is also the scene's to hear.
                return !matches!(event, ViewportEvent::AllReleased);
            }
            ViewportEvent::Moved(at) if view.turning.is_some() => {
                let from = view.turning.replace(*at).expect("it is turning");
                view.turn -= (at.x - from.x) * 0.005;
                view.tilt = (view.tilt - (at.y - from.y) * 0.005).clamp(-1.54, 1.54);
            }
            ViewportEvent::Key(key) if view.turning.is_some() => {
                let Key::Character(letter) = &key.key else {
                    return false;
                };
                let which = match letter.to_lowercase().as_str() {
                    "w" => 0,
                    "s" => 1,
                    "a" => 2,
                    "d" => 3,
                    "e" => 4,
                    "q" => 5,
                    _ => return false,
                };
                view.flying[which] = key.pressed;
            }
            ViewportEvent::Wheel(_, delta) => {
                let (entity, by) = (view.entity, -delta.y * 0.02);
                if let Some(place) = self.game.world.get_mut::<Transform>(entity) {
                    let ahead = place.forward();
                    place.translation += ahead * by;
                }
                return true;
            }
            _ => return false,
        }
        true
    }

    /// Moves the app's camera on by a frame: turned as it has been, flown as the keys say.
    fn fly_on(&mut self, seconds: f32) {
        let Some(view) = self.view.as_ref().filter(|view| !view.flat) else { return };
        let (entity, flying) = (view.entity, view.flying);
        let rotation =
            glam::Quat::from_rotation_y(view.turn) * glam::Quat::from_rotation_x(view.tilt);
        let Some(place) = self.game.world.get_mut::<Transform>(entity) else {
            return;
        };
        place.rotation = rotation;
        let held = |which: usize| flying[which] as u8 as f32;
        let way = place.forward() * (held(0) - held(1))
            + place.right() * (held(3) - held(2))
            + Vec3::Y * (held(4) - held(5));
        place.translation += way * 8.0 * seconds;
    }


    /// Pans and zooms the flat view: the right or middle button held and dragged moves it so
    /// that the scene stays under the pointer, and the wheel makes it taller or shorter about
    /// the place under the pointer. Says whether the event was for the camera.
    fn pan(&mut self, event: &ViewportEvent) -> bool {
        let (aspect, _) = self.place(Point::new(0.0, 0.0));
        let tall = (self.size.1.max(1) as f32 / self.scale).max(1.0);
        let wheel_at = match event {
            ViewportEvent::Wheel(at, _) => Some(self.place(*at).1),
            _ => None,
        };
        let Some(view) = &mut self.view else {
            return false;
        };
        let entity = view.entity;
        let (mut moved, mut zoomed) = (Vec2::ZERO, None);
        match event {
            ViewportEvent::Pressed(at, PointerButton::Secondary | PointerButton::Middle) => view.panning = Some(*at),
            ViewportEvent::Released(_, PointerButton::Secondary | PointerButton::Middle) | ViewportEvent::AllReleased => {
                view.panning = None;
                return !matches!(event, ViewportEvent::AllReleased);
            }
            ViewportEvent::Moved(at) if view.panning.is_some() => {
                let from = view.panning.replace(*at).expect("it is panning");
                moved = Vec2::new(at.x - from.x, at.y - from.y);
            }
            ViewportEvent::Wheel(_, delta) => zoomed = Some(delta.y),
            _ => return false,
        }
        let world = &mut self.game.world;
        let Some(height) = world.get::<Camera>(entity).and_then(|camera| camera.orthographic_height) else {
            return true;
        };
        let mut middle = world.get::<Transform>(entity).map_or(Vec3::ZERO, |place| place.translation);
        let mut now = height;
        // A point is a picture's height of metres for every point of its height.
        middle += Vec3::new(-moved.x, moved.y, 0.0) * height / tall;
        if let (Some(by), Some(at)) = (zoomed, wheel_at) {
            now = (height * (by * 0.002).exp()).clamp(FLAT_HEIGHTS.0, FLAT_HEIGHTS.1);
            // From the middle to the pointer, in heights of the view: that far, it stays.
            let off = Vec2::new((at.x * 2.0 - 1.0) * 0.5 * aspect, (1.0 - at.y * 2.0) * 0.5);
            middle += (off * (height - now)).extend(0.0);
        }
        if let Some(place) = world.get_mut::<Transform>(entity) {
            place.translation = middle;
        }
        if let Some(camera) = world.get_mut::<Camera>(entity) {
            camera.orthographic_height = Some(now);
        }
        true
    }
    /// Does in the scene what was done in the picture of it: a press chooses what is under
    /// the pointer and takes hold of it, a drag slides it over the ground (in 2D, across the
    /// plane at its own z), letting go leaves it there. The whole drag is one change to take back.
    fn work(&mut self, event: ViewportEvent) {
        if self.fly(&event) {
            return;
        }
        match event {
            ViewportEvent::Pressed(at, PointerButton::Primary) => {
                let Some((camera, eye)) = self.eye() else {
                    return;
                };
                let (aspect, at) = self.place(at);
                let ray = scene::sight(&camera, eye, at, aspect);
                self.held = None;
                // A handle of the chosen entity comes before whatever is behind it.
                if let Some(held) = self.handle_at(at, ray) {
                    self.held = Some(held);
                    self.update(Message::Scrub(true));
                    return;
                }
                let Some((entity, taken)) = self.under(ray) else {
                    return;
                };
                self.update(Message::Chosen(entity));
                let Some(placed) = self.game.world.get::<GlobalTransform>(entity) else {
                    return;
                };
                let own = placed.0.transform_point3(Vec3::ZERO);
                self.held = Some(Held {
                    entity,
                    height: taken.y,
                    depth: self.works_flat().then_some(taken.z),
                    reach: own - taken,
                    handle: None,
                });
                self.update(Message::Scrub(true));
            }
            ViewportEvent::Moved(at) => {
                let (Some(held), Some((camera, eye))) = (self.held, self.eye()) else {
                    return;
                };
                let (aspect, at) = self.place(at);
                let ray = scene::sight(&camera, eye, at, aspect);
                let to = match held.handle {
                    // By a handle: as far that way as the pointer has gone along it.
                    Some((way, from, taken)) => {
                        scene::along(ray, from, way).map(|now| from + way * (now - taken))
                    }
                    // In 2D, across the upright plane it was taken in, keeping its z.
                    None => match held.depth {
                        Some(depth) => scene::on_plane(ray, depth).map(|plane| plane + held.reach),
                        None => scene::on_ground(ray, held.height).map(|ground| ground + held.reach),
                    },
                };
                let Some(mut to) = to else {
                    return;
                };
                // Where it is to be in the world, and so where under its parent.
                let world = &self.game.world;
                let parent = world
                    .get::<Parent>(held.entity)
                    .and_then(|parent| world.get::<GlobalTransform>(parent.0));
                if let Some(parent) = parent {
                    to = parent.0.inverse().transform_point3(to);
                }
                let Some(mut whole) = self.component(held.entity, "mira.Transform") else {
                    return;
                };
                let translation = Value::List(
                    to.to_array()
                        .into_iter()
                        .map(|part| Value::Float(part as f64))
                        .collect(),
                );
                let path = vec!["translation".to_owned()];
                if put(&mut whole, &path, translation) {
                    self.change(held.entity, "mira.Transform", path, Some(whole));
                }
            }
            ViewportEvent::Released(_, PointerButton::Primary) | ViewportEvent::AllReleased
                if self.held.take().is_some() =>
            {
                self.update(Message::Scrub(false));
            }
            _ => {}
        }
    }

    /// The handles of the chosen entity, as they are in the picture now.
    fn handled(&mut self) -> Option<Handles> {
        let entity = self.chosen?;
        let (camera, eye) = self.eye()?;
        let own = self
            .game
            .world
            .get::<GlobalTransform>(entity)?
            .0
            .transform_point3(Vec3::ZERO);
        let aspect = self.place(Point::new(0.0, 0.0)).0;
        // A seventh of the picture's height long, wherever the entity is.
        let ahead = -eye.inverse().transform_point3(own).z;
        let (widening, half_height) = camera.spread();
        let length = (widening * ahead + half_height) * 2.0 / 7.0;
        let seen = |point| scene::in_picture(&camera, eye, point, aspect);
        Some(Handles {
            middle: seen(own)?,
            ends: [
                seen(own + WAYS[0].0 * length)?,
                seen(own + WAYS[1].0 * length)?,
                seen(own + WAYS[2].0 * length)?,
            ],
            length,
        })
    }

    /// The handle of the chosen entity that a place in the picture is on, taken hold of.
    fn handle_at(&mut self, at: Vec2, ray: scene::Ray) -> Option<Held> {
        let (entity, handles) = (self.chosen?, self.handled()?);
        // In points, so that near means the same across and down.
        let (wide, tall) = (
            self.size.0 as f32 / self.scale,
            self.size.1 as f32 / self.scale,
        );
        let points = |place: Vec2| Vec2::new(place.x * wide, place.y * tall);
        let pointer = points(at);
        let middle = points(handles.middle);
        // How far the pointer is from each handle's line in the picture; the nearest
        // within reach is the one, its outer two thirds only, to leave the middle for
        // taking hold of the entity itself.
        let nearest = (0..3)
            .filter_map(|which| {
                let end = points(handles.ends[which]);
                let line = end - middle;
                let far = ((pointer - middle).dot(line) / line.length_squared().max(1e-6))
                    .clamp(0.33, 1.0);
                let off = (pointer - (middle + line * far)).length();
                (off < 9.0).then_some((which, off))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))?
            .0;
        let way = WAYS[nearest].0;
        let from = self
            .game
            .world
            .get::<GlobalTransform>(entity)?
            .0
            .transform_point3(Vec3::ZERO);
        Some(Held {
            entity,
            height: from.y,
            depth: None,
            reach: Vec3::ZERO,
            handle: Some((way, from, scene::along(ray, from, way)?)),
        })
    }

    /// The part of the picture the chosen entity covers, as it is now.
    fn outlined(&mut self) -> Option<[f32; 4]> {
        let entity = self.chosen?;
        let (camera, eye) = self.eye()?;
        let placed = self.game.world.get::<GlobalTransform>(entity)?.0;
        let (least, most) = self.extent(entity);
        let aspect = self.place(Point::new(0.0, 0.0)).0;
        scene::covers(&camera, eye, aspect, placed, least, most)
    }

    /// Passes on to the game what was done in the viewport.
    fn hear(&mut self, event: ViewportEvent) {
        if self.tool == Tool::Move {
            return self.work(event);
        }
        play_input(&mut self.game, self.scale, event);
    }

    /// What a panel shows.
    fn panel(&self, panel: &str) -> Element<Message> {
        match panel {
            GAME => {
                let picture = viewport(self.shown.as_ref().map(|(_, image)| image))
                    .on_resize(Message::Resized)
                    .on_input(Message::Input)
                    // The game is always being drawn, running or held still.
                    .playing(true)
                    .capture(self.tool == Tool::Look);
                // Over the picture, a frame round the chosen entity while things are being
                // moved; the game's own picture is left alone.
                let frame = (self.tool == Tool::Move).then_some(self.outline).flatten();
                stack()
                    .push(picture)
                    .push(Element::new(Outline(
                        frame,
                        (self.tool == Tool::Move).then_some(self.handles).flatten(),
                    )))
                    .into()
            }
            PLAYER => self.player_view(),
            ENTITIES => scrollable(
                container(
                    tree(&self.entity_tree(None), self.chosen.as_ref())
                        .on_select(Message::Chosen)
                        .on_toggle(Message::Opened)
                        .on_move(Message::Moved)
                        .on_edit(Message::Naming)
                        .editing(
                            self.naming.as_ref().map(|(entity, _)| entity),
                            self.naming.as_ref().map_or("", |(_, typed)| typed),
                        )
                        // A row can also be carried out of the tree, to a field that names
                        // an entity.
                        .draggable(true),
                )
                .padding(6.0),
            )
            .into(),
            INSPECTOR => self.inspector(),
            AGENT => {
                let asking = prompt(&self.writing, Message::Writing)
                    .on_submit(Message::Ask)
                    .placeholder(if self.working {
                        "The agent is working…"
                    } else {
                        "Ask the agent about the game, or to change it"
                    });
                let stop = button("Stop").on_press_maybe(self.working.then_some(Message::Stop));
                column()
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .push(if self.said.is_empty() {
                        // Before anything is said: what this is for.
                        container(
                            column()
                                .spacing(6.0)
                                .align(Align::Center)
                                .push(icon(icons::BOT).size(26.0).tone(Tone::Faint))
                                .push(
                                    text("An agent that can see this game, read everything in it, and change it.")
                                        .tone(Tone::Muted),
                                )
                                .push(
                                    text("Ask why something is happening, or for a change to be made.")
                                        .size(12.0)
                                        .tone(Tone::Faint),
                                ),
                        )
                        .width(Length::Fill)
                        .height(Length::Fill)
                        .align_x(Align::Center)
                        .align_y(Align::Center)
                    } else {
                        container(conversation(&self.said, Message::Unfolded)).height(Length::Fill)
                    })
                    .push(
                        container(row().spacing(8.0).align(Align::End).push(asking).push(stop))
                            .padding(8.0),
                    )
                    .into()
            }
            SIGNALS => {
                // A lamp for each, lit while it is true; its value at the right.
                let mut rows = column().spacing(2.0).width(Length::Fill);
                for (name, value) in &self.lists.signals {
                    let shown = match value {
                        Signal::Bool(value) => value.to_string(),
                        Signal::Number(value) => format!("{value:.2}"),
                    };
                    let lit = value.is_true();
                    let lamp = if lit { Tone::Good } else { Tone::Faint };
                    let name = text(name.clone()).mono().size(12.5).no_wrap();
                    rows = rows.push(
                        container(
                            row()
                                .spacing(8.0)
                                .align(Align::Center)
                                .push(icon(icons::CIRCLE_DOT).size(11.0).tone(lamp))
                                .push(if lit { name } else { name.tone(Tone::Muted) })
                                .push(Space::fill_x())
                                .push(text(shown).mono().size(12.5).tone(Tone::Muted)),
                        )
                        .padding([4.0, 3.0]),
                    );
                }
                if self.lists.signals.is_empty() {
                    rows = rows.push(text("This game has no signals.").tone(Tone::Muted));
                }
                scrollable(container(rows).padding(8.0)).into()
            }
            GRAPH => {
                use mira_ui::armature::App as _;
                self.graph.view().map(Message::Graph)
            }
            SCRIPT => self.script_panel(),
            TEXTURES => self.textures_panel(),
            PLACE => self.place_panel(),
            ASSETS => self.assets_panel(),
            CHANGES => self.run_panel(CHANGES),
            TESTS => self.run_panel(TESTS),
            BUILD => self.run_panel(BUILD),
            REFERENCES => self.references_panel(),
            LOG => self.log_panel(),
            MCP => self.mcp_panel(),
            PROFILER => self.profiler_panel(),
            SYSTEMS => self.systems_panel(),
            WORLD => self.world_panel(),
            HISTORY => self.history_panel(),
            TIME => self.time_panel(),
            FAILURES => self.failures_panel(),
            PLUGINS => self.plugins_panel(),
            STATISTICS => self.statistics_panel(),
            PHYSICS => self.physics_panel(),
            _ => text("").into(),
        }
    }

    /// What the chosen entity is made of, each field in a control that changes it.
    fn inspector(&self) -> Element<Message> {
        let Some(entity) = self.chosen else {
            return container(
                column()
                    .spacing(6.0)
                    .align(Align::Center)
                    .push(icon(icons::SLIDERS_HORIZONTAL).size(24.0).tone(Tone::Faint))
                    .push(
                        text("Choose an entity in the tree to see what it is made of.")
                            .tone(Tone::Muted),
                    ),
            )
            .width(Length::Fill)
            .height(Length::Fill)
            .align_x(Align::Center)
            .align_y(Align::Center)
            .into();
        };
        let mut rows = column().spacing(6.0).width(Length::Fill);
        // What it is called, large, and which entity it is, small.
        let named = self.lists.names.iter().find(|(named, _)| *named == entity);
        rows = rows.push(
            row()
                .spacing(8.0)
                .align(Align::Center)
                .push(
                    text(named.map_or("Unnamed", |(_, name)| name.as_str()))
                        .size(16.0)
                        .weight(Weight::SEMIBOLD),
                )
                .push(
                    text(format!("entity {}", entity.index()))
                        .size(12.0)
                        .tone(Tone::Faint),
                ),
        );
        for (component, value) in &self.lists.chosen {
            // Each component under a rule and its name.
            rows = rows.push(container(Divider::horizontal()).padding([6.0, 0.0, 2.0, 0.0]));
            rows = rows.push(
                text(short(component))
                    .size(12.0)
                    .weight(Weight::SEMIBOLD)
                    .tone(Tone::Accent),
            );
            rows = fields(rows, component, &mut Vec::new(), value, self.asset_typed.as_ref());
        }
        scrollable(container(rows).padding(10.0)).into()
    }

    /// The entities under `parent` (or at the top), each with its own below it.
    fn entity_tree(&self, parent: Option<Entity>) -> Vec<TreeNode<Entity>> {
        self.lists
            .entities
            .iter()
            .filter(|(_, _, of)| *of == parent)
            .map(|(entity, components, _)| {
                let open = !self.shut.contains(entity);
                // Named by what tells it apart: the components besides where it is.
                let what: Vec<&str> = components
                    .iter()
                    .map(String::as_str)
                    .filter(|name| !matches!(*name, "Transform" | "Parent" | "Name"))
                    .collect();
                let named = self.lists.names.iter().find(|(named, _)| named == entity);
                let label = match named {
                    // By its name if it has one; else by what it is made of.
                    Some((_, name)) => name.clone(),
                    None if what.is_empty() => format!("{}", entity.index()),
                    None => format!("{}  {}", entity.index(), what.join(", ")),
                };
                // A shut entity's children are still built, so it shows that it has some.
                // A picture of what it mostly is.
                let has = |name: &str| components.iter().any(|component| component == name);
                let glyph = if has("Camera") {
                    icons::VIDEO
                } else if has("DirectionalLight") {
                    icons::SUN
                } else if has("Mesh3d") {
                    icons::BOX
                } else {
                    icons::CIRCLE_DOT
                };
                TreeNode::new(*entity, label)
                    .icon(glyph)
                    .with(open, self.entity_tree(Some(*entity)))
            })
            .collect()
    }

    fn look(&self) -> Status {
        Status {
            paused: self
                .game
                .world
                .get_resource::<Live>()
                .is_some_and(Live::is_paused),
            frame: self
                .game
                .world
                .get_resource::<Time>()
                .map_or(0, Time::frame_count),
        }
    }
}

/// A frame drawn over the picture round what is chosen. It takes up the picture's whole
/// space and nothing that is done there: the picture underneath hears it all.
/// The app's camera looking flat at the 2D plane: in front of it at `middle`, across and up,
/// `height` metres of it tall (as far as zooming goes), with the rest of `like`'s settings.
fn flat_camera(like: Camera, middle: Vec2, height: f32) -> (Transform, Camera) {
    let (place, flat) = mode::camera_2d(height.clamp(FLAT_HEIGHTS.0, FLAT_HEIGHTS.1));
    let place = Transform::from_translation(middle.extend(place.translation.z));
    (place, Camera { fov_y: like.fov_y, active: like.active, ..flat })
}

/// Where an entity is in the world by its place and those of what it is under, for one the
/// engine has not placed yet.
fn unplaced(world: &mira::ecs::World, entity: Entity) -> Mat4 {
    let mut placed = Mat4::IDENTITY;
    let mut at = Some(entity);
    // Bounded, in case the hierarchy has a circle in it.
    for _ in 0..256 {
        let Some(this) = at else { break };
        if let Some(place) = world.get::<Transform>(this) {
            placed = place.matrix() * placed;
        }
        at = world.get::<Parent>(this).map(|parent| parent.0);
    }
    placed
}

struct Outline(Option<[f32; 4]>, Option<Handles>);

impl neo::Widget<Message> for Outline {
    fn width(&self) -> Length {
        Length::Fill
    }

    fn height(&self) -> Length {
        Length::Fill
    }

    fn layout(&mut self, _: &mut neo::Cx, limits: neo::Limits) -> neo::Size {
        limits.max
    }

    fn draw(&self, cx: &mut neo::DrawCx) {
        let within = cx.bounds();
        // The handles: a line each way from the middle, with a knob to take hold of.
        if let Some(handles) = self.1 {
            let at = |place: Vec2| {
                Point::new(within.x + place.x * within.w, within.y + place.y * within.h)
            };
            cx.scene.push_clip(within);
            for (end, (_, [r, g, b])) in handles.ends.iter().zip(WAYS) {
                let (from, to, colour) = (at(handles.middle), at(*end), Color::rgb(r, g, b));
                cx.scene.line(from, to, 2.0, colour);
                cx.scene.fill(
                    Rect::new(to.x - 4.5, to.y - 4.5, 9.0, 9.0),
                    4.5,
                    colour,
                    None,
                );
            }
            cx.scene.pop_clip();
        }
        let Some([left, top, right, bottom]) = self.0 else {
            return;
        };
        let frame = Rect::new(
            within.x + left * within.w - 3.0,
            within.y + top * within.h - 3.0,
            (right - left) * within.w + 6.0,
            (bottom - top) * within.h + 6.0,
        );
        cx.scene.push_clip(within);
        let edge = Some((1.5, Color::rgb(1.0, 0.72, 0.2)));
        cx.scene.fill(frame, 4.0, Color::TRANSPARENT, edge);
        cx.scene.pop_clip();
    }

    fn event(&mut self, _: &mut neo::EventCx<Message>, _: &neo::Event) -> neo::Status {
        neo::Status::Ignored
    }
}

/// Makes every mention of one entity in a value a mention of another.
fn repoint(value: &mut Value, was: u64, now: u64) {
    match value {
        Value::Entity(entity) if *entity == was => *entity = now,
        Value::List(items) => items.iter_mut().for_each(|item| repoint(item, was, now)),
        Value::Map(fields) => fields
            .iter_mut()
            .for_each(|(_, field)| repoint(field, was, now)),
        _ => {}
    }
}

/// A component's name without where it comes from: `mira.Transform` is `Transform`.
fn short(name: &str) -> &str {
    name.rsplit('.').next().unwrap_or(name)
}

/// Puts `new` where `path` leads inside `value`: field names through maps, places through
/// lists. Says whether there was such a place.
fn put(value: &mut Value, path: &[String], new: Value) -> bool {
    let Some((step, rest)) = path.split_first() else {
        *value = new;
        return true;
    };
    let inside = match value {
        Value::Map(fields) => fields
            .iter_mut()
            .find(|(name, _)| name == step)
            .map(|(_, field)| field),
        Value::List(items) => step.parse::<usize>().ok().and_then(|at| items.get_mut(at)),
        _ => None,
    };
    inside.is_some_and(|inside| put(inside, rest, new))
}

/// The numbers of a list that is nothing but two to four of them: a vector, a colour.
fn numbers(items: &[Value]) -> Option<Vec<f64>> {
    if !(2..=4).contains(&items.len()) {
        return None;
    }
    items
        .iter()
        .map(|item| match item {
            Value::Float(value) => Some(*value),
            _ => None,
        })
        .collect()
}

/// A colour, if that is what a value is: fields `r`, `g`, `b` and perhaps `a`, all numbers.
/// mira keeps colours linear.
fn colour(fields: &[(String, Value)]) -> Option<[f64; 4]> {
    let part = |name: &str| {
        fields.iter().find_map(|(field, value)| match value {
            Value::Float(value) if field == name => Some(*value),
            _ => None,
        })
    };
    let named = fields
        .iter()
        .all(|(field, _)| matches!(field.as_str(), "r" | "g" | "b" | "a"));
    (named && fields.len() >= 3).then_some(())?;
    Some([part("r")?, part("g")?, part("b")?, part("a").unwrap_or(1.0)])
}

/// A linear amount of light as the number a screen is told, and back: what a colour code
/// and a colour picker count in.
fn encoded(linear: f64) -> f64 {
    if linear <= 0.003_130_8 {
        linear * 12.92
    } else {
        1.055 * linear.powf(1.0 / 2.4) - 0.055
    }
}

fn linear(encoded: f64) -> f64 {
    if encoded <= 0.040_45 {
        encoded / 12.92
    } else {
        ((encoded + 0.055) / 1.055).powf(2.4)
    }
}

/// A row of the inspector: what the field is called, and the control for it.
fn field_row(name: &str, depth: usize, control: Element<Message>) -> Element<Message> {
    row()
        .spacing(8.0)
        .align(Align::Center)
        .push(
            text(format!("{}{name}", "  ".repeat(depth)))
                .mono()
                .tone(Tone::Muted)
                .width(112.0),
        )
        .push(control)
        .into()
}

/// Reads with the assets the game knows by name given as those names, if it has an asset
/// server: so a field that names a mesh says which, and can be given another by name.
fn named<R>(world: &mira::ecs::World, read: impl FnOnce() -> R) -> R {
    match world.get_resource::<mira::asset_server::AssetServer>() {
        Some(server) => server.named(read),
        None => read(),
    }
}

/// Adds the controls for a value to the inspector's rows: one for each plain field, and
/// what is inside a field under its name. Each control sends the field's whole new value.
fn fields(
    rows: Column<Message>,
    component: &str,
    path: &mut Vec<String>,
    value: &Value,
    typed: Option<&(AssetField, String)>,
) -> Column<Message> {
    fields_of(rows, component, false, path, value, typed)
}

/// As [`fields`], for a component of the chosen entity or (`setting`) one of the world's
/// settings.
fn fields_of(
    mut rows: Column<Message>,
    component: &str,
    setting: bool,
    path: &mut Vec<String>,
    value: &Value,
    typed: Option<&(AssetField, String)>,
) -> Column<Message> {
    let depth = path.len();
    let name = path.last().cloned().unwrap_or_default();
    let edited = {
        let (component, path) = (component.to_owned(), path.clone());
        move |value: Value| {
            if setting {
                Message::Setting(component.clone(), path.clone(), value)
            } else {
                Message::Edited(component.clone(), path.clone(), value)
            }
        }
    };
    let said = |shown: String| -> Element<Message> { text(shown).mono().into() };
    let control: Element<Message> = match value {
        Value::Bool(on) => toggle(*on, move |on| edited(Value::Bool(on))).into(),
        // A hundredth at a step: fine enough to show and set a light's 0.03.
        Value::Float(number) => number_field(*number)
            .step(0.01)
            .on_scrub(Message::Scrub)
            .on_change(move |number| edited(Value::Float(number)))
            .width(Length::Fill)
            .into(),
        Value::Int(number) => number_field(*number as f64)
            .step(1.0)
            .on_change(move |number| edited(Value::Int(number.round() as i64)))
            .width(Length::Fill)
            .into(),
        Value::List(items) if numbers(items).is_some() => {
            let parts = numbers(items).expect("checked just above");
            let whole = parts.clone();
            vector_field_scrubbed(
                &parts,
                0.1,
                move |part, number| {
                    let mut whole = whole.clone();
                    whole[part] = number;
                    edited(Value::List(whole.into_iter().map(Value::Float).collect()))
                },
                Message::Scrub,
            )
        }
        // A colour is picked as one; how see-through it is stays a number beside it.
        Value::Map(parts) if colour(parts).is_some() => {
            let [r, g, b, a] = colour(parts).expect("checked just above");
            let has_alpha = parts.iter().any(|(field, _)| field == "a");
            let whole = move |[r, g, b, a]: [f64; 4]| {
                let mut fields = vec![
                    ("r".to_owned(), Value::Float(r)),
                    ("g".to_owned(), Value::Float(g)),
                    ("b".to_owned(), Value::Float(b)),
                ];
                if has_alpha {
                    fields.push(("a".to_owned(), Value::Float(a)));
                }
                Value::Map(fields)
            };
            let shown = Color::rgb(encoded(r) as f32, encoded(g) as f32, encoded(b) as f32);
            let picked = edited.clone();
            let picker = color_field(shown)
                .on_scrub(Message::Scrub)
                .on_change(move |to: Color| {
                    picked(whole([
                        linear(to.r as f64),
                        linear(to.g as f64),
                        linear(to.b as f64),
                        a,
                    ]))
                });
            if !has_alpha {
                picker.into()
            } else {
                row()
                    .spacing(6.0)
                    .push(picker)
                    .push(
                        number_field(a)
                            .step(0.01)
                            .range(0.0..=1.0)
                            .label("A")
                            .on_change(move |a| edited(whole([r, g, b, a])))
                            .width(72.0),
                    )
                    .into()
            }
        }
        // What has parts is a name, with the parts under it.
        Value::Map(_) | Value::List(_) => {
            if depth > 0 {
                rows = rows.push(field_row(&name, depth - 1, said(String::new())));
            }
            let inside: Vec<(String, &Value)> = match value {
                Value::Map(fields) => fields
                    .iter()
                    .map(|(name, field)| (name.clone(), field))
                    .collect(),
                Value::List(items) => items
                    .iter()
                    .enumerate()
                    .map(|(at, item)| (at.to_string(), item))
                    .collect(),
                _ => Vec::new(),
            };
            for (step, field) in inside {
                path.push(step);
                rows = fields_of(rows, component, setting, path, field, typed);
                path.pop();
            }
            return rows;
        }
        // Shown, and not yet changed here.
        Value::Null => said("none".to_owned()),
        Value::Text(written) => text_input("", written.clone())
            .on_input(move |written| edited(Value::Text(written)))
            .width(Length::Fill)
            .into(),
        // An entity is named by dropping one on the field from the tree; a click on the
        // field goes to the entity it names.
        Value::Entity(bits) => {
            let named = Entity::from_bits(*bits);
            let label = format!("entity {}", named.index());
            let field = reference_field(icons::BOX, Some(&label), Message::Chosen(named), None);
            drop_area(field, move |dropped: Entity, _| {
                edited(Value::Entity(dropped.to_bits()))
            })
            .into()
        }
        // An asset is named by typing its name, as a scene names it (`hen.glb#mesh0`,
        // `wall.png`), and giving it with Enter: of the kind it was. Escape lets it go.
        Value::Asset { kind, name } => {
            let field = AssetField { setting, component: component.to_owned(), path: path.clone() };
            let shown = match typed {
                Some((at, typed)) if *at == field => typed.clone(),
                _ => name.clone(),
            };
            let (typing, giving) = (field.clone(), field);
            row()
                .spacing(6.0)
                .align(Align::Center)
                .push(text(kind.clone()).size(11.5).tone(Tone::Faint))
                .push(
                    text_input(kind.clone(), shown)
                        .on_input(move |written| Message::AssetTyped(typing.clone(), written))
                        .on_submit(Message::AssetNamed(giving, kind.clone()))
                        .on_cancel(Message::AssetLetGo)
                        .width(Length::Fill),
                )
                .into()
        }
    };
    rows.push(field_row(&name, depth.saturating_sub(1), control))
}

/// Passes on to a game what was done in the picture of it: the pointer, its buttons and
/// wheel, the keys. `scale` is how many of the game's pixels make one of the window's points.
pub fn play_input(game: &mut mira::app::App, scale: f32, event: ViewportEvent) {
    // The game counts in pixels; the window, in points.
    let pixels = move |at: Point| Vec2::new(at.x * scale, at.y * scale);
    match event {
        ViewportEvent::Moved(at) => {
            if let Some(mouse) = game.world.get_resource_mut::<Mouse>() {
                mouse.position = Some(pixels(at));
            }
        }
        ViewportEvent::Pressed(at, button) | ViewportEvent::Released(at, button) => {
            let down = matches!(event, ViewportEvent::Pressed(..));
            if let Some(mouse) = game.world.get_resource_mut::<Mouse>() {
                mouse.position = Some(pixels(at));
            }
            let button = match button {
                PointerButton::Primary => MouseButton::Left,
                PointerButton::Secondary => MouseButton::Right,
                _ => MouseButton::Middle,
            };
            if let Some(buttons) = game.world.get_resource_mut::<ButtonInput<MouseButton>>() {
                if down {
                    buttons.press(button);
                } else {
                    buttons.release(button);
                }
            }
        }
        ViewportEvent::Wheel(_, delta) => {
            // The window says how far content moves; the game, how far the wheel turned:
            // the other way, and in lines.
            if let Some(mouse) = game.world.get_resource_mut::<Mouse>() {
                mouse.scroll += Vec2::new(-delta.x, -delta.y) / 48.0;
            }
        }
        ViewportEvent::Motion(delta) => {
            if let Some(mouse) = game.world.get_resource_mut::<Mouse>() {
                mouse.delta += Vec2::new(delta.x, delta.y);
            }
        }
        ViewportEvent::Key(key) => {
            let Some(code) = key_code(&key) else { return };
            if let Some(keys) = game.world.get_resource_mut::<ButtonInput<KeyCode>>() {
                if key.pressed {
                    keys.press(code);
                } else {
                    keys.release(code);
                }
            }
        }
        // Nothing is held any more: the game must not go on thinking so.
        ViewportEvent::AllReleased => {
            if let Some(keys) = game.world.get_resource_mut::<ButtonInput<KeyCode>>() {
                keys.release_all();
            }
            if let Some(buttons) = game.world.get_resource_mut::<ButtonInput<MouseButton>>() {
                buttons.release_all();
            }
        }
        ViewportEvent::Focused(false) => {
            if let Some(mouse) = game.world.get_resource_mut::<Mouse>() {
                mouse.position = None;
            }
        }
        ViewportEvent::Focused(true) | ViewportEvent::Captured(_) => {}
    }
}

/// The key the game knows a window's key by: where it is on the keyboard, as near as the
/// name of what it types can say.
pub fn key_code(key: &KeyEvent) -> Option<KeyCode> {
    Some(match &key.key {
        Key::Enter => KeyCode::Enter,
        Key::Space => KeyCode::Space,
        Key::Tab => KeyCode::Tab,
        Key::Escape => KeyCode::Escape,
        Key::Backspace => KeyCode::Backspace,
        Key::Delete => KeyCode::Delete,
        Key::Left => KeyCode::ArrowLeft,
        Key::Right => KeyCode::ArrowRight,
        Key::Up => KeyCode::ArrowUp,
        Key::Down => KeyCode::ArrowDown,
        Key::Home => KeyCode::Home,
        Key::End => KeyCode::End,
        Key::PageUp => KeyCode::PageUp,
        Key::PageDown => KeyCode::PageDown,
        Key::F(n @ 1..=12) => mira::input::key_named(&format!("F{n}"))?,
        Key::Character(typed) => {
            let mut letters = typed.chars();
            let (letter, None) = (letters.next()?, letters.next()) else {
                return None;
            };
            match letter.to_ascii_uppercase() {
                letter @ 'A'..='Z' => mira::input::key_named(&format!("Key{letter}"))?,
                digit @ '0'..='9' => mira::input::key_named(&format!("Digit{digit}"))?,
                _ => return None,
            }
        }
        _ => return None,
    })
}

impl App for Editor {
    type Message = Message;

    /// Neo's look, as the person has set it for their desktop (light or dark, accent,
    /// corners, how see-through and how blurred), with the window glass unless it was
    /// turned off for this app in its settings. Glass is the app's default whatever the
    /// desktop's own windows are.
    fn theme(&self, system: Scheme) -> Theme {
        let mut theme = self.desktop.theme(system);
        theme.glass.enabled = self.desktop.prefs.glass;
        theme
    }

    /// A File menu, for a new scene; a Window menu, to open and shut each panel; and a View
    /// menu, for how the scene is drawn.
    fn menus(&self) -> Vec<Menu<Message>> {
        let window = PANELS.iter().filter(|panel| **panel != GAME).fold(
            Menu::new("Window"),
            |menu, panel| {
                let open = self.layout.contains(panel) || self.drawer == Some(*panel);
                let label = format!("{} {panel}", if open { "Hide" } else { "Show" });
                menu.push(MenuEntry::new(label, Message::Panel((*panel).to_owned())))
            },
        );
        // How the scene is drawn, the mode it is in marked.
        let now = self
            .game
            .world
            .get_resource::<ViewMode>()
            .copied()
            .unwrap_or_default();
        let view = ViewMode::ALL.into_iter().fold(Menu::new("View"), |menu, mode| {
            let mark = if mode == now { "✓ " } else { "" };
            let label = format!("{mark}{}", mode.name());
            menu.push(MenuEntry::new(label, Message::ViewMode(mode)))
        });
        // A new scene of either kind, as Unity asks at the start.
        let file = Menu::new("File")
            .push(MenuEntry::new("New 2D scene", Message::NewScene(GameMode::TwoD)))
            .push(MenuEntry::new("New 3D scene", Message::NewScene(GameMode::ThreeD)));
        vec![file, window, view]
    }

    /// Lines for polygons, where the graphics card has them, for the wireframe view; and
    /// block compression, for pictures processed ahead of time.
    fn wanted_features(&self, available: wgpu::Features) -> wgpu::Features {
        available & (wgpu::Features::POLYGON_MODE_LINE | wgpu::Features::TEXTURE_COMPRESSION_BC)
    }

    fn app_menu(&self) -> Vec<MenuEntry<Message>> {
        self.desktop.app_menu(Message::Desktop)
    }

    fn subscriptions(&self) -> Vec<Subscription<Message>> {
        // Follows the desktop's appearance when it is changed elsewhere.
        vec![Desktop::subscription(Message::Desktop(DesktopMsg::Poll))]
    }

    fn on_key(&self, key: &KeyEvent) -> Option<Message> {
        // Command on a Mac, Control elsewhere; with Shift, Z goes the other way.
        // Delete or Backspace, with nothing being typed anywhere, takes the chosen entity away.
        if key.pressed
            && matches!(key.key, Key::Delete | Key::Backspace)
            && self.chosen.is_some()
            && self.naming.is_none()
        {
            return Some(Message::Delete);
        }
        let held = key.modifiers.logo || key.modifiers.ctrl;
        let Key::Character(letter) = &key.key else {
            return None;
        };
        match (key.pressed && held, letter.to_lowercase().as_str()) {
            (true, "z") if key.modifiers.shift => Some(Message::Redo),
            (true, "z") => Some(Message::Undo),
            (true, "y") => Some(Message::Redo),
            (true, "s") => Some(Message::Save),
            (true, "d") => Some(Message::Duplicate),
            _ => None,
        }
    }

    /// Room for a game and the panels round it.
    fn window(&self) -> WindowSettings {
        WindowSettings {
            size: neo::Size::new(1440.0, 900.0),
            min_size: Some(neo::Size::new(960.0, 600.0)),
            app_id: Some("dev.mira.Editor".to_owned()),
            ..WindowSettings::default()
        }
    }

    fn title(&self) -> String {
        "mira".to_owned()
    }

    fn wanted_limits(&self, available: &wgpu::Limits) -> wgpu::Limits {
        // As the game asks for in a window of its own: room for big merged meshes.
        wgpu::Limits {
            max_buffer_size: available.max_buffer_size,
            ..wgpu::Limits::default()
        }
    }

    /// The game goes on, and answers its debug connection, while the window is covered.
    fn steps_unseen(&self) -> bool {
        true
    }

    fn graphics(&mut self, graphics: &Graphics) {
        self.graphics = Some(graphics.clone());
    }

    fn step(&mut self, _now: Instant, _dt: Duration) -> bool {
        // The app's own camera flies by the clock, whether or not the game is running.
        let now = Instant::now();
        let since = self
            .stepped
            .replace(now)
            .map_or(0.0, |last| now.duration_since(last).as_secs_f32().min(0.1));
        self.fly_on(since);
        let (Some(graphics), (width, height)) = (&self.graphics, self.size) else {
            return false;
        };
        if width == 0 || height == 0 {
            return false;
        }
        if !self.hosted {
            let format = wgpu::TextureFormat::Rgba8UnormSrgb;
            let (device, queue) = (graphics.device.clone(), graphics.queue.clone());
            self.game.host(device, queue, format, width, height);
            self.hosted = true;
        }
        self.aim_player();
        self.game.update();
        let mut changed = self.listen();
        changed |= self.hear_runs();
        changed |= self.hear_output();
        // An open Log or MCP panel shows what is new, even when nothing else has changed.
        if self.drawer == Some(LOG) || self.drawer == Some(MCP) || self.layout.shown().iter().any(|shown| *shown == LOG || *shown == MCP) {
            let up_to = (
                mira::logging::lines(self.heard_up_to.0).last().map(|line| line.number).or(self.heard_up_to.0),
                self.game.mcp_calls(self.heard_up_to.1).last().map(|call| call.number).or(self.heard_up_to.1),
            );
            changed |= std::mem::replace(&mut self.heard_up_to, up_to) != up_to;
        }
        if let Some((camera, shown)) = &mut self.player {
            let frame = view_texture(&self.game.world, *camera);
            if frame.as_ref() != shown.as_ref().map(|(texture, _)| texture) {
                *shown = frame.map(pictured);
                changed = true;
            }
        }
        let frame = frame_texture(&self.game.world);
        if frame.as_ref() != self.shown.as_ref().map(|(texture, _)| texture) {
            self.shown = frame.map(pictured);
            changed = true;
        }
        // The circuit of rules follows the game's signals as they are now.
        mira_ui::signal_graph::sync(&self.game.world, &mut self.graph);
        // And the script shown, its file as it is now, while it is shown.
        if self.layout.shown().contains(&SCRIPT) {
            changed |= self.keep_script_read();
        }
        changed |= self.keep_script_renames();
        if self.layout.shown().contains(&TEXTURES) {
            changed |= self.keep_textures();
        }
        let handles = self.handled();
        changed |= std::mem::replace(&mut self.handles, handles) != handles;
        let outline = self.outlined();
        changed |= std::mem::replace(&mut self.outline, outline) != outline;
        let status = self.look();
        // The lists are read a few times a second: often enough to watch, and not a walk
        // of every component on every frame.
        if status.frame.is_multiple_of(10) || status.frame != self.status.frame && status.paused {
            let lists = Lists::of(&self.game, self.chosen);
            if lists != self.lists {
                self.lists = lists;
                changed = true;
            }
        }
        changed |= std::mem::replace(&mut self.status, status) != status;
        changed
    }

    fn update(&mut self, message: Message) {
        match message {
            Message::Resized(bounds, scale) => {
                let size = (
                    (bounds.w * scale).round() as u32,
                    (bounds.h * scale).round() as u32,
                );
                self.scale = scale;
                if std::mem::replace(&mut self.size, size) != size && self.hosted {
                    self.game.host_resized(size.0, size.1);
                }
            }
            Message::PlayerResized(bounds, scale) => {
                self.player_size = (
                    (bounds.w * scale).round() as u32,
                    (bounds.h * scale).round() as u32,
                );
            }
            Message::Input(event) => self.hear(event),
            Message::Pause => {
                if let Some(live) = self.resource::<Live>() {
                    if live.is_paused() {
                        live.resume();
                    } else {
                        live.pause();
                    }
                }
            }
            Message::PlayInEditor => self.play_in_editor(),
            Message::Step => {
                if let Some(live) = self.resource::<Live>() {
                    live.step_frames(1);
                }
            }
            Message::Tool(tool) => {
                self.tool = tool;
                self.held = None;
            }
            Message::Chosen(entity) => {
                self.chosen = Some(entity);
                self.lists = Lists::of(&self.game, self.chosen);
            }
            Message::Opened(entity, open) => {
                self.shut.retain(|shut| *shut != entity);
                if !open {
                    self.shut.push(entity);
                }
            }
            Message::Moved(dragged, onto, place) => {
                // Into an entity makes it the parent; beside one, a child of the same parent.
                let parent = match place {
                    Place::Into => Some(onto),
                    Place::Before | Place::After => {
                        self.game.world.get::<Parent>(onto).map(|parent| parent.0)
                    }
                };
                let parent = parent.map(|parent| Value::Entity(parent.to_bits()));
                self.joins = false;
                self.change(dragged, "mira.Parent", Vec::new(), parent);
            }
            Message::AssetTyped(field, written) => {
                self.asset_typed = Some((field, written));
            }
            Message::AssetLetGo => {
                self.asset_typed = None;
            }
            Message::AssetNamed(field, kind) => {
                // What was typed in this field, if anything; the name as it is otherwise.
                let Some((at, name)) = self.asset_typed.take() else { return };
                if at != field {
                    self.asset_typed = Some((at, name));
                    return;
                }
                let name = name.trim().to_owned();
                if name.is_empty() {
                    return;
                }
                let value = Value::Asset { kind, name };
                self.update(if field.setting {
                    Message::Setting(field.component, field.path, value)
                } else {
                    Message::Edited(field.component, field.path, value)
                });
            }
            Message::Edited(component, path, value) => {
                let Some(entity) = self.chosen else { return };
                // The component as it is now, with the one field changed, put back whole.
                let Some(mut whole) = self.component(entity, &component) else {
                    return;
                };
                if put(&mut whole, &path, value) {
                    self.change(entity, &component, path, Some(whole));
                }
            }
            Message::Desktop(message) => {
                self.desktop.update(message);
            }
            Message::Setting(setting, path, value) => {
                let Some(mut whole) = self.part(None, &setting) else {
                    return;
                };
                if put(&mut whole, &path, value) {
                    self.change_of(None, &setting, path, Some(whole));
                }
            }
            Message::Graph(done) => {
                use mira_ui::armature::App as _;
                self.graph.update(done);
                // What was done in the picture of the rules is done to the rules.
                let edits = self.graph.take_edits();
                if let Some(signals) = self.resource::<Signals>() {
                    mira_ui::signal_graph::apply(edits, signals);
                }
                self.lists = Lists::of(&self.game, self.chosen);
            }
            Message::Script(done) => {
                use mira_ui::armature::App as _;
                self.script.update(done);
            }
            Message::ShowScript(path) => {
                self.script_read = ScriptRead { shown: Some(path), ..ScriptRead::default() };
                self.keep_script_read();
            }
            Message::ScriptNewName(name) => self.script_rename.name = name,
            Message::Textures(asked) => self.texture_asked(asked),
            Message::RenameInScript => self.rename_in_script(),
            Message::SceneView(own) => self.look_through(own),
            Message::Flat(flat) => self.make_flat(flat),
            Message::NewScene(mode) => self.new_scene(mode),
            Message::Place(what) => self.put_in(what),
            Message::PlaceFeature(name) => self.put_in_feature(&name),
            Message::PlaceModel(name) => self.put_in_model(&name),
            Message::RunFor(panel, which) => self.run_for(&panel, which),
            Message::StopFor(panel) => self.stop_for(&panel),
            Message::PlaceScene(name) => self.put_in_scene(&name),
            Message::SavePrefab => self.save_prefab(),
            Message::Rescan => self.files = Some(panels::project_files(&self.assets_root())),
            Message::AssetFilter(filter) => self.asset_filter = filter,
            Message::Delete => {
                if let Some(entity) = self.chosen {
                    self.joins = false;
                    self.change_of(Some(entity), WHOLE, Vec::new(), None);
                }
            }
            Message::Duplicate => {
                let Some(entity) = self.chosen else { return };
                let kept = self.whole(entity);
                let Some(copy) = self.remake(&kept, false) else {
                    return;
                };
                // A little to one side, so that it can be seen to be there.
                if let Some(place) = self.game.world.get_mut::<Transform>(copy) {
                    place.translation += Vec3::new(0.6, 0.0, 0.6);
                }
                self.chosen = Some(copy);
                let made = self.whole(copy);
                self.remember(copy, None, Some(made));
            }
            Message::Drawer(drawer) => {
                self.drawer = (self.drawer != Some(drawer)).then_some(drawer);
            }
            Message::Panel(panel) => self.toggle_panel(&panel),
            Message::Output(said) => self.said_in_output(said),
            Message::Jump(standing) => {
                while self.done.len() > standing && !self.done.is_empty() {
                    self.update(Message::Undo);
                }
                while self.done.len() < standing && !self.undone.is_empty() {
                    self.update(Message::Redo);
                }
            }
            Message::Record(on) => {
                if let Some(history) = self.resource::<mira::live::History>() {
                    history.recording = on;
                }
            }
            Message::Rewind(frames) => {
                mira::live::History::rewind(&mut self.game.world, frames);
                self.lists = Lists::of(&self.game, self.chosen);
            }
            Message::ViewMode(mode) => {
                if let Some(now) = self.resource::<ViewMode>() {
                    *now = mode;
                    self.told = format!("drawn {}", mode.name().to_lowercase());
                }
            }
            Message::PhysicsDrawn(which, on) => {
                if let Some(shown) = self.resource::<PhysicsDebug>() {
                    match which {
                        Drawn::Colliders => shown.colliders = on,
                        Drawn::Contacts => shown.contacts = on,
                        Drawn::Velocities => shown.velocities = on,
                        Drawn::Joints => shown.joints = on,
                    }
                }
            }
            Message::Speed(speed) => {
                if let Some(time) = self.resource::<Time>() {
                    time.set_scale(speed);
                }
            }
            Message::Forgive => {
                if let Some(live) = self.resource::<Live>() {
                    live.clear_failures();
                    live.resume();
                }
            }
            Message::Reload => {
                let reloaded = self.game.reload_native_plugins();
                self.told = format!("{reloaded} plugins reloaded");
            }
            Message::Scrub(began) => {
                self.scrubbing = began;
                self.joins = false;
            }
            // The change goes on the other list before it is carried out, so that if carrying
            // it out makes an entity again, as a new one, the change is told of it too.
            Message::Undo => {
                if let Some(change) = self.done.pop() {
                    self.undone.push(change.clone());
                    self.put_part(change.entity, &change.component, change.before.as_ref());
                    self.joins = false;
                }
            }
            Message::Redo => {
                if let Some(change) = self.undone.pop() {
                    self.done.push(change.clone());
                    self.put_part(change.entity, &change.component, change.after.as_ref());
                    self.joins = false;
                }
            }
            Message::Save => {
                // A file this app didn't open whole, or make, is not saved over: what it has
                // that the world doesn't (parts that didn't load, a level never opened) would
                // be lost. The scene is saved beside it instead.
                let held_back = self.why_not_save_over();
                let to = match &held_back {
                    Some(_) => beside(&self.scene),
                    None => self.scene.clone(),
                };
                // While the game plays, the scene as it was edited is what is saved, not what the
                // game has made of it.
                let world = &self.game.world;
                let saved = match (&self.played_from, world.get_resource::<TypeRegistry>()) {
                    (Some(played), _) => played.scene.save(&to),
                    (None, Some(registry)) => Scene::capture(world, registry).save(&to),
                    (None, None) => Err(anyhow::anyhow!("the game has nothing registered to save")),
                };
                self.told = match (saved, held_back) {
                    (Ok(()), None) => {
                        self.saved_scene = true;
                        format!("saved {}", to.display())
                    }
                    (Ok(()), Some(why)) => format!("saved {} and not over {}: {why}", to.display(), self.scene.display()),
                    (Err(why), _) => format!("not saved: {why}"),
                };
            }
            Message::Naming(edit) => match edit {
                TreeEdit::Begin(entity) => {
                    let named = self.component(entity, "mira.Name");
                    let now = match named {
                        Some(Value::Text(name)) => name,
                        _ => String::new(),
                    };
                    self.naming = Some((entity, now));
                }
                TreeEdit::Typed(typed) => {
                    if let Some((_, name)) = &mut self.naming {
                        *name = typed;
                    }
                }
                TreeEdit::Done => {
                    if let Some((entity, name)) = self.naming.take() {
                        let name = name.trim();
                        // No name is no component, not an empty one.
                        let to = (!name.is_empty()).then(|| Value::Text(name.to_owned()));
                        self.joins = false;
                        self.change(entity, "mira.Name", Vec::new(), to);
                    }
                }
                TreeEdit::Dropped => self.naming = None,
            },
            Message::Writing(action) => {
                self.writing.apply(action);
            }
            Message::Ask => {
                let asked = self.writing.text().trim().to_owned();
                if asked.is_empty() || self.working {
                    return;
                }
                self.writing = Document::new("");
                self.note(Speaker::You, asked.clone());
                self.working = true;
                let told = format!("{}{asked}", self.context());
                self.agent.ask(&told, self.heard.0.clone());
            }
            Message::Approve(id, allowed) => {
                let Some(at) = self.asks.iter().position(|(asked, _)| *asked == id) else {
                    return;
                };
                let (_, place) = self.asks.remove(at);
                if let Some(approvals) = self.resource::<mira::remote::Approvals>() {
                    approvals.answer(id, allowed);
                }
                // The question gives way to a line saying how it was answered.
                if let Some(Entry::Ask(asked)) = self.said.get(place) {
                    let wanted = asked.what.trim_start_matches("The agent wants to use ");
                    let said = if allowed {
                        format!("Allowed: {wanted}")
                    } else {
                        format!("Refused: {wanted}")
                    };
                    self.said[place] = Entry::Said(Said::new(Speaker::Note, said));
                }
            }
            Message::Unfolded(id, open) => {
                if let Some(tool) = self.tool(&id) {
                    tool.open = open;
                }
            }
            Message::Stop => {
                self.agent.stop();
                if std::mem::take(&mut self.working) {
                    self.note(Speaker::Note, "Stopped.");
                }
            }
            Message::Arranged(layout) => {
                // Kept for next time; an arrangement that can't be written is still used.
                if self.keeps_layout {
                    let _ = std::fs::create_dir_all(".mira")
                        .and_then(|()| std::fs::write(LAYOUT_FILE, layout.encode()));
                }
                self.layout = layout;
            }
        }
    }

    fn view(&self) -> Element<Message> {
        let Status { paused, frame } = self.status;
        // The tool bar is mira's own, not a row of Neo's buttons: small flat icons side by
        // side with nothing between them, a thin line between one group and the next, and
        // the one filled button the one that runs the game.
        let tool = |glyph, press: Option<Message>| {
            icon_button(glyph, 30.0)
                .kind(ButtonKind::Ghost)
                .on_press_maybe(press)
        };
        let gap = || {
            container(Divider::vertical())
                .height(18.0)
                .padding([5.0, 0.0])
        };
        let (undo, redo) = self.can_undo();
        let said = if self.told.is_empty() {
            format!("frame {frame}")
        } else {
            format!("{}  ·  frame {frame}", self.told)
        };
        let bar = row()
            .align(Align::Center)
            .push(
                icon_button(if paused { icons::PLAY } else { icons::PAUSE }, 30.0)
                    .kind(ButtonKind::Accent)
                    .on_press(Message::Pause),
            )
            .push(tool(icons::STEP_FORWARD, paused.then_some(Message::Step)))
            // Play from the scene as edited, and stop to have it back.
            .push(
                tool(
                    if self.played_from.is_some() { icons::CIRCLE_STOP } else { icons::CIRCLE_PLAY },
                    Some(Message::PlayInEditor),
                )
                .selected(self.played_from.is_some()),
            )
            .push(gap())
            .push(tool(icons::UNDO_2, undo.then_some(Message::Undo)))
            .push(tool(icons::REDO_2, redo.then_some(Message::Redo)))
            .push(tool(icons::SAVE, Some(Message::Save)))
            .push(gap())
            // What the pointer does in the picture: move things, play the game, look about.
            .push(
                tool(icons::MOUSE_POINTER_2, Some(Message::Tool(Tool::Move)))
                    .selected(self.tool == Tool::Move),
            )
            .push(
                tool(icons::GAMEPAD_2, Some(Message::Tool(Tool::Play)))
                    .selected(self.tool == Tool::Play),
            )
            .push(
                tool(icons::MOUSE, Some(Message::Tool(Tool::Look)))
                    .selected(self.tool == Tool::Look),
            )
            .push(gap())
            // The scene through the app's own camera, to fly about with, or the game's.
            .push(
                tool(icons::VIDEO, Some(Message::SceneView(self.view.is_none())))
                    .selected(self.view.is_some()),
            )
            // Whether the app's camera looks flat at the 2D plane, as Unity's 2D button does.
            .push(
                Button::new(text("2D").size(12.5).weight(Weight::SEMIBOLD))
                    .kind(ButtonKind::Ghost)
                    .padding([7.0, 0.0])
                    .height(30.0)
                    .radius(15.0)
                    .selected(self.flat_view())
                    .on_press(Message::Flat(!self.flat_view())),
            )
            .push(Space::fill_x())
            .push(tool(
                icons::SETTINGS,
                Some(Message::Desktop(DesktopMsg::OpenSettings)),
            ));
        // No strip of its own: the buttons sit side by side with nothing between them, a
        // little in from the window's edge, and one line marks where the bar ends and the
        // panels begin.
        let bar = column()
            .width(Length::Fill)
            .push(container(bar).padding([10.0, 3.0]).width(Length::Fill))
            .push(Divider::horizontal());
        // Tabs as plain rectangles parted by lines, not raised pills: there are many panels,
        // and lines take less room than gaps.
        let panels = dock(
            &self.layout,
            |panel| panel.to_owned(),
            |panel| self.panel(panel),
            Message::Arranged,
        )
        .tabs(TabStyle::Flat);
        // Along the bottom, a strip: a plain label for each drawer, lines between them and
        // one line over the strip, and at its other end what the app has to say. A drawer
        // opens over the strip, between it and the panels.
        let mut strip = row().align(Align::Center);
        for drawer in DRAWERS {
            let open = self.drawer == Some(drawer);
            let label = text(drawer)
                .size(12.5)
                .weight(if open {
                    Weight::SEMIBOLD
                } else {
                    Weight::MEDIUM
                })
                .tone(if open { Tone::Accent } else { Tone::Muted });
            strip = strip
                .push(
                    mouse_area(container(label).padding([14.0, 5.0]))
                        .on_press(move || Message::Drawer(drawer)),
                )
                .push(container(Divider::vertical()).height(16.0));
        }
        strip = strip.push(Space::fill_x()).push(
            container(
                text(if paused {
                    format!("paused  ·  {said}")
                } else {
                    said
                })
                .size(12.0)
                .tone(Tone::Muted),
            )
            .padding([12.0, 0.0]),
        );
        let mut whole = column()
            .width(Length::Fill)
            .height(Length::Fill)
            .push(bar)
            .push(container(panels).height(Length::Fill));
        if let Some(drawer) = self.drawer {
            whole = whole
                .push(Divider::horizontal())
                .push(container(self.panel(drawer)).height(DRAWER_HEIGHT));
        }
        let whole = whole.push(Divider::horizontal()).push(strip);
        // The settings panel, over everything while it is open.
        self.desktop
            .with_settings(whole, "mira Settings", Message::Desktop, vec![])
    }
}

/// The scene file the game was opened from, and what kept it from being opened whole, if
/// anything did: parts that could not be loaded (components no plugin registered), or a file
/// that could not be read. The engine app won't save over such a file.
pub struct OpenedScene {
    pub path: std::path::PathBuf,
    pub problem: Option<String>,
}

/// Opens a scene file into the world, and records how that went as [`OpenedScene`].
pub fn open_scene(world: &mut mira::ecs::World, path: &std::path::Path) {
    let problem = match Scene::load(path) {
        Ok(scene) => {
            let spawned = world.resource_scope(|world, registry: &mut TypeRegistry| scene.spawn(world, registry));
            for skipped in &spawned.skipped {
                log::warn!("{}: {skipped}", path.display());
            }
            match spawned.skipped.len() {
                0 => None,
                left => Some(format!("{left} part(s) of it could not be loaded, and would be lost (first: {})", spawned.skipped[0])),
            }
        }
        Err(why) => {
            log::error!("can't open {}: {why}", path.display());
            Some(format!("it could not be read: {why}"))
        }
    };
    world.insert_resource(OpenedScene { path: path.to_owned(), problem });
}

/// Where a scene goes that must not go over `scene`: beside it, as `<name>.saved.json`.
fn beside(scene: &std::path::Path) -> std::path::PathBuf {
    let stem = scene.file_stem().map_or("scene".into(), |stem| stem.to_string_lossy().into_owned());
    scene.with_file_name(format!("{stem}.saved.json"))
}

/// Opens the engine app on a game, and returns when its window is closed.
///
/// The app's agent is Claude Code, given the game's tools: the game serves them itself over
/// MCP, on a port of its own and with a token of its own. See [`agent::ClaudeCode`].
pub fn run(game: mira::app::App) -> Result<(), Box<dyn std::error::Error>> {
    app(game).run()
}

/// The engine app on a game, with its agent, not yet opened: for saying more about it
/// first (`with_scene`, `with_agent`) and then [`Editor::run`].
pub fn app(mut game: mira::app::App) -> Editor {
    // The game serves the agent's tools itself, with a token of its own so that nothing else
    // on the machine drives it through them. Another MCP server the game was started with
    // (`MIRA_MCP`) is replaced: the agent's must be the one that asks for its token.
    let token = mira::mcp_http::new_token();
    let serving = game.serve_mcp_with_token("127.0.0.1:0", &token);
    let mut editor = Editor::new(game);
    // The Output Log's MCP line calls the same server, and the MCP panel says how to reach it.
    editor.output.token = Some(token.clone());
    match serving {
        Ok(address) => {
            editor.with_agent(agent::ClaudeCode::new(format!("http://{address}/mcp"), token))
        }
        // An agent with no way to the game would only guess: better none.
        Err(err) => {
            log::error!("the agent can't be given the game's tools: {err}");
            editor
        }
    }
}

impl Editor {
    /// Opens the app's window, and returns when it is closed.
    pub fn run(self) -> Result<(), Box<dyn std::error::Error>> {
        neo::run(self)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(key: Key) -> KeyEvent {
        KeyEvent {
            key,
            pressed: true,
            repeat: false,
            modifiers: Default::default(),
            text: None,
        }
    }

    #[test]
    fn a_windows_keys_are_the_games_keys() {
        let typed = |letter: &str| key_code(&key(Key::Character(letter.to_owned())));
        assert_eq!(typed("w"), Some(KeyCode::KeyW));
        assert_eq!(
            typed("W"),
            Some(KeyCode::KeyW),
            "held with shift, the same key"
        );
        assert_eq!(typed("7"), Some(KeyCode::Digit7));
        assert_eq!(key_code(&key(Key::Space)), Some(KeyCode::Space));
        assert_eq!(key_code(&key(Key::Left)), Some(KeyCode::ArrowLeft));
        assert_eq!(key_code(&key(Key::F(5))), Some(KeyCode::F5));
        // What the game has no key for is not passed on as some other key.
        assert_eq!(typed("é"), None);
        assert_eq!(typed("ab"), None);
        assert_eq!(key_code(&key(Key::F(40))), None);
        assert_eq!(key_code(&key(Key::Other)), None);
    }

    #[test]
    fn the_arrangement_is_kept_only_while_it_fits_the_panels_there_are() {
        let first = first_layout();
        assert_eq!(first.shown(), [GAME, ENTITIES, INSPECTOR]);
        assert!(DRAWERS.iter().all(|drawer| !first.contains(drawer)));
        // Written and read back, it is the same; rearranged, it is still taken.
        assert_eq!(kept_layout(&first.encode()), Some(first.clone()));
        let stacked = first.with(SIGNALS, ENTITIES, Side::Middle);
        assert_eq!(
            kept_layout(&format!("{}\n", stacked.encode())),
            Some(stacked)
        );
        // Panels may be shut: the game alone is an arrangement.
        let alone = Dock::tabs([GAME]);
        assert_eq!(kept_layout(&alone.encode()), Some(alone));
        // One with a panel there no longer is, or without the game, or no arrangement at
        // all, is not taken.
        assert_eq!(
            kept_layout(&Dock::tabs([GAME, "Blueprints"]).encode()),
            None
        );
        assert_eq!(kept_layout(&Dock::tabs([PROFILER]).encode()), None);
        assert_eq!(kept_layout("not a layout"), None);
        assert!(PANELS
            .iter()
            .all(|panel| !panel.contains([',', '*', '(', ')'])));
    }

    #[test]
    fn the_view_menu_changes_how_the_scene_is_drawn() {
        let mut game = mira::app::App::new();
        game.world.insert_resource(ViewMode::default());
        let mut editor = Editor::new(game);
        let view = &editor.menus()[2];
        assert_eq!(view.entries.len(), ViewMode::ALL.len());
        editor.update(Message::ViewMode(ViewMode::Wireframe));
        assert_eq!(
            editor.game.world.get_resource::<ViewMode>().copied(),
            Some(ViewMode::Wireframe)
        );
    }

    /// The Script panel reads its script beside the app and shows it as boxes, typed by Idyll,
    /// and reads it again when the file is saved; a script with a mistake is shown round it.
    #[test]
    fn the_script_panel_reads_its_script_and_follows_its_file() {
        if std::process::Command::new(mira::plugin::scripts::idyll()).arg("--version").output().is_err() {
            assert!(std::env::var("MIRA_REQUIRE_IDYLL").as_deref() != Ok("1"), "Idyll is required but could not be run");
            eprintln!("skipped: no Idyll here");
            return;
        }
        let folder = std::env::temp_dir().join(format!("mira-script-panel-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let file = folder.join("Shapes.idl");
        std::fs::write(&file, "area : Float -> Float\narea r = r * r\n\nrun : () -> Float\nrun () = area 2.0\n").unwrap();
        let mut editor = Editor::new(mira::app::App::new());
        editor.script_read.shown = Some(file.clone());
        let read = |editor: &mut Editor, want: usize| {
            let began = std::time::Instant::now();
            // Until what its names mean has been read as well.
            while editor.script.parts().len() != want || editor.script_read.reading.is_some() {
                assert!(began.elapsed() < std::time::Duration::from_secs(240), "never read: {:?}", editor.script.parts());
                editor.keep_script_read();
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
        };
        read(&mut editor, 2);
        assert_eq!(editor.script.parts()[1].uses, ["value:area"]);
        assert_eq!(editor.script.parts()[0].signature.as_deref(), Some("area : Float -> Float"));
        assert_eq!(editor.script.parts()[0].ty.as_deref(), Some("Float -> Float"), "typed by Idyll");
        assert!(folder.join(".mira").join("names").join("ScriptShapes").join("src").join("Main.idl").exists());
        // Saved with one more, and a mistake: read again, round it.
        std::fs::write(&file, "area : Float -> Float\narea r = r * r\n\ntwice : Float -> Float\ntwice x = x + x\n\nbroken = )\n\nrun : () -> Float\nrun () = twice (area 2.0)\n").unwrap();
        let later = std::time::SystemTime::now() + std::time::Duration::from_secs(2);
        std::fs::File::options().write(true).open(&file).unwrap().set_modified(later).unwrap();
        // The equation Idyll can't read is no declaration (its tree has it as an `Error`):
        // the rest are read round it.
        read(&mut editor, 3);
        let names: Vec<&str> = editor.script.parts().iter().map(|part| part.name.as_str()).collect();
        assert_eq!(names, ["area", "twice", "run"]);
        assert_eq!(editor.script.parts()[2].uses, ["value:twice", "value:area"], "by name, as Idyll resolves nothing in a script that doesn't parse");
        let _ = std::fs::remove_dir_all(&folder);
    }

    /// The box chosen in the Script panel is renamed as typed, in its script where it is
    /// meant: the file is written, and the box keeps its place and stays chosen; a name that
    /// can't be is said why, and nothing is written.
    #[test]
    fn a_box_in_the_script_panel_is_renamed_in_its_script() {
        if std::process::Command::new(mira::plugin::scripts::idyll()).arg("--version").output().is_err() {
            assert!(std::env::var("MIRA_REQUIRE_IDYLL").as_deref() != Ok("1"), "Idyll is required but could not be run");
            eprintln!("skipped: no Idyll here");
            return;
        }
        let folder = std::env::temp_dir().join(format!("mira-script-rename-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let mut game = mira::app::App::new();
        game.load_scripts(&folder).unwrap();
        game.native_plugins().hot_reload = false;
        let text = "area : Float -> Float\narea r = r * r\n\ntwice : Float -> Float\ntwice x = area x + area x\n";
        let (file, _) = game.write_script("Shapes.idl", text).unwrap();
        let mut editor = Editor::new(game);
        editor.script_read.shown = Some(file.clone());
        let settle = |editor: &mut Editor, done: &dyn Fn(&Editor) -> bool| {
            let began = std::time::Instant::now();
            while !done(editor) {
                assert!(began.elapsed() < std::time::Duration::from_secs(240), "never: {:?}", editor.script_rename.said);
                editor.game.update();
                editor.keep_script_read();
                editor.keep_script_renames();
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
        };
        settle(&mut editor, &|editor| editor.script.parts().len() == 2 && editor.script_read.reading.is_none());
        // Chosen, and put somewhere.
        let point = mira_ui::armature::Point::new(100.0, 100.0);
        editor.update(Message::Script(mira_ui::script_graph::Message::Pointer(point)));
        editor.update(Message::Script(mira_ui::script_graph::Message::Hold(mira_ui::script_graph::HeldAt::Part { id: "value:area".into(), grip: mira_ui::armature::Point::new(1.0, 1.0) })));
        editor.update(Message::Script(mira_ui::script_graph::Message::Pointer(point)));
        editor.update(Message::Script(mira_ui::script_graph::Message::Release));
        assert_eq!(editor.script.chosen().map(|part| part.id.as_str()), Some("value:area"));
        editor.update(Message::ScriptNewName("square".into()));
        editor.update(Message::RenameInScript);
        settle(&mut editor, &|editor| editor.script_rename.said.as_deref().is_some_and(|said| said.starts_with("renamed") || said.contains("not renamed")));
        assert_eq!(editor.script_rename.said.as_deref(), Some("renamed area to square"));
        assert_eq!(std::fs::read_to_string(&file).unwrap(), text.replace("area", "square"));
        settle(&mut editor, &|editor| editor.script.parts().iter().any(|part| part.name == "square") && editor.script_read.reading.is_none());
        assert_eq!(editor.script.chosen().map(|part| part.id.as_str()), Some("value:square"), "still chosen");
        assert!(editor.script_rename.name.is_empty());
        // `twice`'s parameter `x` would take it over: said why, and nothing written.
        editor.update(Message::ScriptNewName("x".into()));
        editor.update(Message::RenameInScript);
        settle(&mut editor, &|editor| editor.script_rename.said.as_deref().is_some_and(|said| said.contains("not renamed")));
        assert_eq!(std::fs::read_to_string(&file).unwrap(), text.replace("area", "square"));
        let _ = std::fs::remove_dir_all(&folder);
    }

    /// The reading of a script's names has its own while, from when its outline came: a
    /// reading near the end of its minute is not given up before its names can come.
    #[test]
    fn a_scripts_names_are_waited_for_from_when_its_outline_came() {
        let file = std::env::temp_dir().join(format!("mira-script-late-{}", std::process::id())).join("Late.idl");
        let mut editor = Editor::new(mira::app::App::new());
        editor.script_read.shown = Some(file.clone());
        // Read as it is (not there), so no other reading is begun.
        editor.script_read.read = Some(None);
        let (tell, heard) = std::sync::mpsc::channel();
        editor.script_read.reading = Some((heard, std::time::Instant::now() + std::time::Duration::from_millis(50)));
        tell.send((file.clone(), Ok((Vec::new(), None)), false)).unwrap();
        assert!(editor.keep_script_read());
        let (_, until) = editor.script_read.reading.as_ref().expect("still reading its names");
        assert!(*until > std::time::Instant::now() + panels::LONGEST_STUDY - std::time::Duration::from_secs(5));
        // Past where the outline's minute would have ended, the names still come.
        std::thread::sleep(std::time::Duration::from_millis(100));
        assert!(!editor.keep_script_read());
        assert!(editor.script_read.reading.is_some(), "given up");
        tell.send((file, Ok((Vec::new(), Some("typed".into()))), true)).unwrap();
        assert!(editor.keep_script_read());
        assert!(editor.script_read.reading.is_none());
    }

    /// The panel lists the game's Idyll scripts, and shows the first.
    #[test]
    fn the_script_panel_lists_the_games_idyll_scripts() {
        let folder = std::env::temp_dir().join(format!("mira-script-list-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let mut game = mira::app::App::new();
        game.load_scripts(&folder).unwrap();
        game.native_plugins().hot_reload = false;
        let mut editor = Editor::new(game);
        assert!(editor.idyll_scripts().is_empty());
        let (file, _) = editor.game.write_script("Lights.idl", "main : () -> ()\nmain () = ()\n").unwrap();
        assert_eq!(editor.idyll_scripts(), [file]);
        let _ = std::fs::remove_dir_all(&folder);
    }

    /// A script that isn't there (deleted, renamed) is told of once, and not read again and
    /// again: only once it is there again.
    #[test]
    fn a_script_not_there_is_not_read_every_frame() {
        let folder = std::env::temp_dir().join(format!("mira-script-gone-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let file = folder.join("Gone.idl");
        let _ = std::fs::remove_file(&file);
        let mut editor = Editor::new(mira::app::App::new());
        editor.script_read.shown = Some(file.clone());
        let began = std::time::Instant::now();
        let mut told = 0;
        while began.elapsed() < std::time::Duration::from_millis(500) {
            told += usize::from(editor.keep_script_read());
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        assert!(told <= 1, "read {told} times");
        assert!(editor.script_read.reading.is_none(), "still reading");
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn panels_are_opened_and_shut_from_the_window_menu() {
        let mut editor = Editor::new(mira::app::App::new());
        editor.layout = first_layout();
        assert!(!editor.layout.contains(PROFILER) && editor.drawer.is_none());
        // Every panel but the game has an entry, saying what choosing it will do.
        let window = &editor.menus()[1];
        assert_eq!(window.entries.len(), PANELS.len() - 1);
        // Opened, a panel joins the inspector's group, in front.
        let open = first_layout().with(PROFILER, INSPECTOR, Side::Middle);
        assert!(open.shown().contains(&PROFILER));
        // (Arranging writes the layout to a file; the model is what is checked here.)
        let shut = open.clone().without(PROFILER).expect("other panels remain");
        assert!(!shut.contains(PROFILER));
        // The game's panel is never shut.
        editor.toggle_panel(GAME);
        assert!(editor.layout.contains(GAME));
        // A drawer opens over the strip along the bottom, one at a time, and is shut by
        // being asked for again; it is never a panel of the dock.
        editor.toggle_panel(LOG);
        assert_eq!(editor.drawer, Some(LOG));
        editor.update(Message::Drawer(MCP));
        assert_eq!(editor.drawer, Some(MCP));
        editor.update(Message::Drawer(MCP));
        assert!(editor.drawer.is_none() && !editor.layout.contains(LOG));
        // An arrangement kept from when they were panels has them taken out; and the Console,
        // which is the Log's command line now, with them.
        let old = first_layout()
            .with(LOG, GAME, Side::Bottom)
            .with(AGENT, LOG, Side::Middle)
            .with(OLD_CONSOLE, AGENT, Side::Middle);
        assert_eq!(kept_layout(&old.encode()), Some(first_layout()));
    }

    #[test]
    fn the_console_runs_what_the_debug_connection_understands() {
        use panels::request;
        let asked = request("entities with=mira.Camera limit=5").expect("a command");
        assert_eq!(asked.field("cmd"), Some(&Value::Text("entities".into())));
        assert_eq!(
            asked.field("with"),
            Some(&Value::Text("mira.Camera".into()))
        );
        assert_eq!(asked.field("limit"), Some(&Value::Int(5)));
        assert_eq!(
            request("signal_set name=open value=true")
                .unwrap()
                .field("value"),
            Some(&Value::Bool(true))
        );
        assert_eq!(
            panels::short_path("mira::transform::propagate_transforms"),
            "transform::propagate_transforms"
        );
        assert_eq!(
            panels::short_path("mira_ecs::event::event_update_system<mira::app::AppExit>"),
            "event::event_update_system<AppExit>"
        );
        assert_eq!(panels::short_path("setup"), "setup");
        assert_eq!(request(""), None);
        assert_eq!(
            request("pause now"),
            None,
            "what follows the command is name=value"
        );

        let mut game = mira::app::App::new();
        game.add_plugins(mira::time::TimePlugin);
        let mut editor = Editor::new(game);
        for typed in ["pause", "status", "fly away", "explode"] {
            editor.update(Message::Output(output::Said::Typed(typed.into())));
            editor.update(Message::Output(output::Said::Submit));
        }
        assert!(editor.output.typed.is_empty());
        assert!(editor.game().world.resource::<Live>().is_paused());
        let answers: Vec<&str> = editor
            .output
            .asked
            .iter()
            .map(|asked| asked.answer.as_deref().unwrap_or_default())
            .collect();
        assert!(answers[1].contains("\"paused\": true"), "{}", answers[1]);
        assert!(answers[2].starts_with("A command is a word"));
        assert!(
            answers[3].starts_with("refused: there is no command"),
            "{}",
            answers[3]
        );
        let failed: Vec<bool> = editor.output.asked.iter().map(|asked| asked.failed).collect();
        assert_eq!(failed, [false, false, true, true]);
        // Nothing typed, nothing run.
        editor.update(Message::Output(output::Said::Submit));
        assert_eq!(editor.output.asked.len(), 4);
    }

    /// The command line goes back through what was run with Up and forward with Down, as a
    /// shell does, and offers the names that fit what is typed, each way it speaks.
    #[test]
    fn the_command_line_remembers_and_offers() {
        use output::{offered, Said, Speaks};
        let mut game = mira::app::App::new();
        game.add_plugins(mira::time::TimePlugin);
        let mut editor = Editor::new(game);
        let say = |editor: &mut Editor, said: Said| editor.update(Message::Output(said));
        for typed in ["status", "pause", "pause", "resume"] {
            say(&mut editor, Said::Typed(typed.into()));
            say(&mut editor, Said::Submit);
        }
        // The same line twice running is remembered once.
        let back = |editor: &mut Editor, way| {
            say(editor, Said::Arrow(way));
            editor.output.typed.clone()
        };
        assert_eq!(back(&mut editor, -1), "resume");
        assert_eq!(back(&mut editor, -1), "pause");
        assert_eq!(back(&mut editor, -1), "status");
        assert_eq!(back(&mut editor, -1), "status", "the first stays the first");
        assert_eq!(back(&mut editor, 1), "pause");
        assert_eq!(back(&mut editor, 1), "resume");
        assert_eq!(back(&mut editor, 1), "", "past the last, an empty line");
        // Typing starts again from the newest.
        say(&mut editor, Said::Typed("x".into()));
        assert_eq!(back(&mut editor, -1), "resume");

        assert!(offered("sig", Speaks::Cmd).iter().all(|name| name.starts_with("sig")));
        assert!(offered("sig", Speaks::Cmd).contains(&"signal_set".to_owned()));
        assert!(offered("screen", Speaks::Mcp).contains(&"mira_screenshot".to_owned()));
        assert!(offered("mira_scr", Speaks::Mcp).contains(&"mira_screenshot".to_owned()));
        assert!(offered("", Speaks::Cmd).is_empty() && offered("pause now", Speaks::Cmd).is_empty());
        assert!(!offered("pause", Speaks::Cmd).contains(&"pause".to_owned()), "what is all typed is not offered");
        say(&mut editor, Said::Take("signal_set".into()));
        assert_eq!(editor.output.typed, "signal_set ");

        // Clear puts away what was said, and what is said after shows.
        say(&mut editor, Said::Clear);
        assert!(editor.output.asked.is_empty());
        say(&mut editor, Said::Typed("status".into()));
        say(&mut editor, Said::Submit);
        assert_eq!(editor.output.asked.len(), 1);
    }

    /// A tool called from the MCP line goes through the game's own server, as an agent's
    /// does: its answer comes back to the line once the game has given it, and the call is
    /// in the MCP panel's list with the agents'.
    #[test]
    fn the_mcp_line_calls_the_games_own_server() {
        use output::{Said, Speaks};
        let mut game = mira::app::App::new();
        game.add_plugins(mira::time::TimePlugin);
        game.world.resource_mut::<Signals>().set("door.open", true);
        let token = mira::mcp_http::new_token();
        game.serve_mcp_with_token("127.0.0.1:0", &token).unwrap();
        let mut editor = Editor::new(game);
        editor.output.token = Some(token);
        let say = |editor: &mut Editor, said: Said| editor.update(Message::Output(said));
        say(&mut editor, Said::Speak(Speaks::Mcp));
        for typed in ["signal_set name=door.open value=false", "mira_nothing"] {
            say(&mut editor, Said::Typed(typed.into()));
            say(&mut editor, Said::Submit);
        }
        let began = Instant::now();
        while editor.output.asked.iter().any(|asked| asked.answer.is_none()) {
            assert!(began.elapsed() < Duration::from_secs(30), "no answer came");
            editor.game.update();
            editor.hear_output();
            std::thread::sleep(Duration::from_millis(2));
        }
        let asked = &editor.output.asked;
        assert!(!asked[0].failed, "{:?}", asked[0].answer);
        assert!(asked[1].failed && asked[1].answer.as_deref().unwrap_or_default().contains("no tool"), "{:?}", asked[1].answer);
        editor.game.update();
        assert!(!editor.game.world.resource::<Signals>().is_true("door.open"));
        let calls = editor.game.mcp_calls(None);
        // The two were made at once, on threads of their own: either may be kept first.
        let mut tools: Vec<&str> = calls.iter().map(|call| call.tool.as_str()).collect();
        tools.sort_unstable();
        assert_eq!(tools, ["mira_nothing", "mira_signal_set"]);
        assert!(calls.iter().all(|call| call.client == "the app's command line" && call.own));
        // The command to reach the server carries its token when it wants one.
        assert!(output::connect_command("http://127.0.0.1:1/mcp", Some("t0k")).ends_with("--header \"Authorization: Bearer t0k\""));
        assert_eq!(output::connect_command("http://127.0.0.1:1/mcp", None), "claude mcp add --transport http mira http://127.0.0.1:1/mcp");

        // With no server, the line says so and waits for nothing.
        let mut editor = Editor::new(mira::app::App::new());
        say(&mut editor, Said::Speak(Speaks::Mcp));
        say(&mut editor, Said::Typed("status".into()));
        say(&mut editor, Said::Submit);
        assert!(editor.output.asked[0].failed && editor.output.asked[0].answer.as_deref().unwrap_or_default().contains("serves no MCP"));
    }

    #[test]
    fn a_setting_of_the_world_is_changed_and_taken_back_like_anything_else() {
        use mira::prelude::*;
        #[derive(Clone, Debug, PartialEq, Reflect, Default)]
        #[reflect(name = "test.Weather", default)]
        struct Weather {
            rain: f32,
            windy: bool,
        }
        let mut game = mira::app::App::new();
        game.add_plugins(mira::transform::TransformPlugin)
            .insert_resource(Weather {
                rain: 0.2,
                windy: false,
            })
            .register_resource_type::<Weather>();
        let entity = game.world.spawn(Transform::IDENTITY);
        let mut editor = Editor::new(game);
        let weather = |editor: &Editor| editor.game().world.resource::<Weather>().clone();
        let set = |editor: &mut Editor, field: &str, value: Value| {
            editor.update(Message::Setting(
                "test.Weather".into(),
                vec![field.into()],
                value,
            ));
        };
        set(&mut editor, "rain", Value::Float(0.9));
        set(&mut editor, "windy", Value::Bool(true));
        assert_eq!(
            weather(&editor),
            Weather {
                rain: 0.9,
                windy: true
            }
        );
        // A field that isn't there, or a setting there isn't, changes nothing.
        set(&mut editor, "snow", Value::Float(1.0));
        editor.update(Message::Setting("test.Tides".into(), vec![], Value::Null));
        assert_eq!(editor.done.len(), 2);
        // Settings and entities share the one history, and it can be jumped about in.
        editor.update(Message::Chosen(entity));
        editor.update(Message::Naming(TreeEdit::Begin(entity)));
        editor.update(Message::Naming(TreeEdit::Typed("Cloud".into())));
        editor.update(Message::Naming(TreeEdit::Done));
        assert_eq!(editor.done.len(), 3);
        editor.update(Message::Jump(1));
        assert_eq!(
            (
                weather(&editor).windy,
                editor.game().world.get::<Name>(entity)
            ),
            (false, None)
        );
        assert_eq!(weather(&editor).rain, 0.9);
        editor.update(Message::Jump(0));
        assert_eq!(weather(&editor).rain, 0.2);
        editor.update(Message::Jump(3));
        assert_eq!(
            editor.game().world.get::<Name>(entity),
            Some(&Name::new("Cloud"))
        );
        assert_eq!(editor.can_undo(), (true, false));
        // Past the end is the end.
        editor.update(Message::Jump(99));
        assert_eq!(editor.done.len(), 3);
    }

    #[test]
    fn an_asset_a_field_names_is_changed_by_typing_its_name() {
        use mira::prelude::*;
        let mut game = mira::app::App::new();
        game.add_plugins(mira::transform::TransformPlugin)
            .insert_resource(mira::asset_server::AssetServer::new(std::env::temp_dir()))
            .init_resource::<mira::assets::Assets<Mesh>>()
            .register_type::<Mesh3d>();
        mira::asset_server::AssetServer::resolve(&mut game.world, "mesh", "shape:cube:1").unwrap();
        let cube = game.world.resource::<mira::asset_server::AssetServer>().find::<Mesh>("shape:cube:1").unwrap();
        let entity = game.world.spawn((Transform::IDENTITY, Mesh3d(cube)));
        let mut editor = Editor::new(game);
        editor.update(Message::Chosen(entity));
        let named = |editor: &Editor| match editor.component(entity, "mira.Mesh3d") {
            Some(Value::Asset { kind, name }) => (kind, name),
            other => panic!("the mesh as {other:?}"),
        };
        assert_eq!(named(&editor), ("mesh".to_owned(), "shape:cube:1".to_owned()));
        let field = AssetField { setting: false, component: "mira.Mesh3d".into(), path: Vec::new() };

        // Typed, nothing changes until it is given.
        editor.update(Message::AssetTyped(field.clone(), "shape:sph".into()));
        editor.update(Message::AssetTyped(field.clone(), " shape:sphere:1 ".into()));
        assert_eq!(named(&editor).1, "shape:cube:1");
        // Given for another field, it is kept for this one.
        let other = AssetField { path: vec!["elsewhere".into()], ..field.clone() };
        editor.update(Message::AssetNamed(other, "mesh".into()));
        assert_eq!(named(&editor).1, "shape:cube:1");
        let done = editor.done.len();
        editor.update(Message::AssetNamed(field.clone(), "mesh".into()));
        assert_eq!(named(&editor), ("mesh".to_owned(), "shape:sphere:1".to_owned()), "the name given, trimmed");
        assert_eq!(editor.done.len(), done + 1, "and it can be undone");
        assert!(editor.asset_typed.is_none());

        // Let go, or given empty, nothing changes.
        editor.update(Message::AssetTyped(field.clone(), "shape:cube:2".into()));
        editor.update(Message::AssetLetGo);
        editor.update(Message::AssetNamed(field.clone(), "mesh".into()));
        editor.update(Message::AssetTyped(field.clone(), "  ".into()));
        editor.update(Message::AssetNamed(field.clone(), "mesh".into()));
        assert_eq!(named(&editor).1, "shape:sphere:1");
        assert_eq!(editor.done.len(), done + 1);
    }

    #[test]
    fn the_games_time_is_slowed_and_gone_back_in() {
        use mira::prelude::*;
        let mut game = mira::app::App::new();
        game.add_plugins(mira::time::TimePlugin)
            .add_plugins(mira::transform::TransformPlugin);
        let entity = game.world.spawn(Transform::IDENTITY);
        let mut editor = Editor::new(game);
        editor.update(Message::Speed(0.5));
        assert_eq!(editor.game().world.resource::<Time>().scale(), 0.5);
        editor.update(Message::Record(true));
        assert!(
            editor
                .game()
                .world
                .resource::<mira::live::History>()
                .recording
        );
        // A moment every frame, for the test's sake.
        editor
            .game_mut()
            .world
            .resource_mut::<mira::live::History>()
            .every = 1;
        for step in 1..=4 {
            editor
                .game_mut()
                .world
                .get_mut::<Transform>(entity)
                .unwrap()
                .translation
                .x = step as f32;
            editor.game_mut().update();
        }
        let kept = editor
            .game()
            .world
            .resource::<mira::live::History>()
            .moments()
            .len();
        assert!(kept >= 2, "moments are kept while recording: {kept}");
        editor.update(Message::Rewind(2));
        let back = editor
            .game()
            .world
            .get::<Transform>(entity)
            .unwrap()
            .translation
            .x;
        assert!(back < 4.0, "back before the last move: {back}");
        assert!(editor.game().world.resource::<Live>().is_paused());
        // Failures forgotten, the game goes on.
        editor.update(Message::Forgive);
        assert!(!editor.game().world.resource::<Live>().is_paused());
    }

    #[test]
    fn the_lists_say_what_is_in_the_game() {
        use mira::prelude::*;
        let mut game = mira::app::App::new();
        game.add_plugins(mira::transform::TransformPlugin)
            .add_plugins(SignalPlugin);
        let entity = game.world.spawn(Transform::from_xyz(1.0, 2.0, 3.0));
        game.world.resource_mut::<Signals>().set("open", true);
        let lists = Lists::of(&game, Some(entity));
        assert_eq!(
            lists.entities,
            [(entity, vec!["Transform".to_owned()], None)]
        );
        assert_eq!(lists.signals, [("open".to_owned(), Signal::Bool(false))]);
        game.update();
        assert_eq!(
            Lists::of(&game, None).signals,
            [("open".to_owned(), Signal::Bool(true))]
        );
        assert_eq!(lists.chosen[0].0, "mira.Transform");
    }

    #[test]
    fn a_field_changed_in_the_inspector_is_changed_in_the_game() {
        use mira::prelude::*;
        let mut game = mira::app::App::new();
        game.add_plugins(mira::transform::TransformPlugin);
        let entity = game.world.spawn(Transform::from_xyz(1.0, 2.0, 3.0));
        let mut editor = Editor::new(game);
        editor.update(Message::Chosen(entity));
        let edit = |editor: &mut Editor, path: &[&str], value: Value| {
            let path = path.iter().map(|step| step.to_string()).collect();
            editor.update(Message::Edited("mira.Transform".into(), path, value));
        };
        // A whole vector, as the vector field sends it; then one part of another.
        let moved = Value::List(vec![
            Value::Float(5.0),
            Value::Float(2.0),
            Value::Float(3.0),
        ]);
        edit(&mut editor, &["translation"], moved);
        edit(&mut editor, &["scale", "1"], Value::Float(4.0));
        let at = *editor.game().world.get::<Transform>(entity).unwrap();
        assert_eq!(at.translation, Vec3::new(5.0, 2.0, 3.0));
        assert_eq!(at.scale, Vec3::new(1.0, 4.0, 1.0));
        // The inspector shows what the game now has.
        let shown = &editor.lists.chosen[0].1;
        assert_eq!(shown.get_path("translation.0"), Some(&Value::Float(5.0)));

        // A field that isn't there, or a value the component can't be made from, changes
        // nothing.
        edit(&mut editor, &["weight"], Value::Float(9.0));
        edit(&mut editor, &["translation"], Value::Text("north".into()));
        assert_eq!(*editor.game().world.get::<Transform>(entity).unwrap(), at);

        // Where a path leads, and where it doesn't.
        let mut value = Value::Map(vec![(
            "a".into(),
            Value::List(vec![Value::Int(1), Value::Int(2)]),
        )]);
        assert!(put(&mut value, &["a".into(), "1".into()], Value::Int(7)));
        assert_eq!(value.get_path("a.1"), Some(&Value::Int(7)));
        assert!(!put(&mut value, &["a".into(), "5".into()], Value::Int(7)));
        assert!(!put(&mut value, &["b".into()], Value::Int(7)));
        assert_eq!(
            numbers(&[Value::Float(1.0), Value::Float(2.0)]),
            Some(vec![1.0, 2.0])
        );
        assert_eq!(numbers(&[Value::Float(1.0)]), None);
        assert_eq!(numbers(&[Value::Float(1.0), Value::Int(2)]), None);

        // A colour is known by its fields, and goes to a picker and back unchanged.
        let rgba = |parts: &[(&str, f64)]| -> Vec<(String, Value)> {
            parts
                .iter()
                .map(|(name, value)| (name.to_string(), Value::Float(*value)))
                .collect()
        };
        assert_eq!(
            colour(&rgba(&[("r", 0.7), ("g", 0.1), ("b", 0.1), ("a", 0.5)])),
            Some([0.7, 0.1, 0.1, 0.5])
        );
        assert_eq!(
            colour(&rgba(&[("r", 0.7), ("g", 0.1), ("b", 0.1)])),
            Some([0.7, 0.1, 0.1, 1.0])
        );
        assert_eq!(colour(&rgba(&[("x", 0.7), ("y", 0.1), ("z", 0.1)])), None);
        assert_eq!(colour(&rgba(&[("r", 0.7), ("g", 0.1)])), None);
        for amount in [0.0, 0.002, 0.18, 0.5, 1.0] {
            assert!((linear(encoded(amount)) - amount).abs() < 1e-9, "{amount}");
        }
        assert!(
            (encoded(0.214) - 0.5).abs() < 0.001,
            "middle grey on a screen"
        );
    }

    #[test]
    fn entities_are_a_tree_that_dragging_rearranges() {
        use mira::prelude::*;
        let mut game = mira::app::App::new();
        game.add_plugins(mira::transform::TransformPlugin);
        let tank = game.world.spawn(Transform::IDENTITY);
        let turret = game.world.spawn((Transform::IDENTITY, Parent(tank)));
        let barrel = game.world.spawn((Transform::IDENTITY, Parent(turret)));
        let crate_ = game.world.spawn(Transform::IDENTITY);
        let mut editor = Editor::new(game);
        editor.lists = Lists::of(&editor.game, None);
        let shape = |nodes: &[TreeNode<Entity>]| -> Vec<(Entity, usize)> {
            nodes
                .iter()
                .map(|node| (node.id, node.children.len()))
                .collect()
        };
        let top = editor.entity_tree(None);
        assert_eq!(shape(&top), [(tank, 1), (crate_, 0)]);
        assert_eq!(shape(&top[0].children), [(turret, 1)]);
        assert!(top[0].open && top[0].label.starts_with(&tank.index().to_string()));

        // Shut, an entity keeps its children but does not show them open.
        editor.update(Message::Opened(tank, false));
        assert!(!editor.entity_tree(None)[0].open);
        editor.update(Message::Opened(tank, true));

        // Dropped into the crate, the barrel is the crate's; beside the tank, nobody's.
        editor.update(Message::Moved(barrel, crate_, Place::Into));
        assert_eq!(
            editor.game.world.get::<Parent>(barrel),
            Some(&Parent(crate_))
        );
        assert_eq!(shape(&editor.entity_tree(None)), [(tank, 1), (crate_, 1)]);
        editor.update(Message::Moved(barrel, tank, Place::After));
        assert_eq!(editor.game.world.get::<Parent>(barrel), None);
        // Beside the turret, it is the tank's, as the turret is.
        editor.update(Message::Moved(crate_, turret, Place::Before));
        assert_eq!(editor.game.world.get::<Parent>(crate_), Some(&Parent(tank)));

        // Choosing one shows what it is made of.
        editor.update(Message::Chosen(turret));
        let made_of: Vec<&str> = editor
            .lists
            .chosen
            .iter()
            .map(|(name, _)| name.as_str())
            .collect();
        assert_eq!(made_of, ["mira.Transform", "mira.Parent"]);
    }

    /// An agent that says what it was told to, for tests.
    struct Scripted(Vec<Heard>, std::rc::Rc<std::cell::Cell<u32>>);

    impl Agent for Scripted {
        fn ask(&mut self, asked: &str, heard: Sender<Heard>) {
            let _ = heard.send(Heard::Text(format!("asked: {asked}. ")));
            for said in self.0.drain(..) {
                let _ = heard.send(said);
            }
        }

        fn stop(&mut self) {
            self.1.set(self.1.get() + 1);
        }
    }

    #[test]
    fn a_conversation_with_the_agent_is_kept_as_it_is_said() {
        let stops = std::rc::Rc::new(std::cell::Cell::new(0));
        let script = vec![
            Heard::Text("The clock ".into()),
            Heard::Text("is paused.".into()),
            Heard::Tool {
                id: "t1".into(),
                name: "mira_signals".into(),
            },
            Heard::Given {
                id: "t1".into(),
                more: "{\"only\": \"true\"}".into(),
            },
            Heard::Back {
                id: "t1".into(),
                text: "blue.contesting = true".into(),
                failed: false,
                picture: Some((1, 1, vec![9, 9, 9, 255])),
            },
            Heard::Text("Blue is on a site.".into()),
            Heard::Done,
        ];
        let mut editor =
            Editor::new(mira::app::App::new()).with_agent(Scripted(script, stops.clone()));
        let write = |editor: &mut Editor, text: &str| {
            editor.writing = Document::new(text);
            editor.update(Message::Ask);
        };
        // Nothing written, nothing asked.
        write(&mut editor, "  ");
        assert!(editor.said().is_empty() && !editor.working);

        write(&mut editor, "Why is the clock stopped?");
        assert!(editor.working && editor.writing.text().is_empty());
        // Asked again while it works: not sent, and what was written is kept.
        write(&mut editor, "And now?");
        assert_eq!(editor.said().len(), 1);
        assert_eq!(editor.writing.text(), "And now?");

        assert!(editor.listen());
        let all = editor.said();
        let said: Vec<(Speaker, &str)> = all
            .iter()
            .map(|said| (said.who, said.text.as_str()))
            .collect();
        assert_eq!(
            said,
            [
                (Speaker::You, "Why is the clock stopped?"),
                // What comes in pieces is one answer, until something else happens.
                (
                    Speaker::Them,
                    "asked: Why is the clock stopped?. The clock is paused."
                ),
                (Speaker::Note, "mira_signals"),
                (Speaker::Them, "Blue is on a site."),
            ]
        );
        assert!(!editor.working && !editor.listen());
        // The use of the tool is a row: what it was given, what came back, and its picture;
        // it opens and shuts.
        let Some(Entry::Tool(tool)) = editor.said.get(2) else {
            panic!("a row for the tool");
        };
        assert_eq!(
            (tool.summary.as_str(), tool.result.as_str()),
            ("{\"only\": \"true\"}", "blue.contesting = true")
        );
        assert!(tool.state == ToolState::Done && tool.image.is_some() && !tool.open);
        editor.update(Message::Unfolded("t1".into(), true));
        assert!(matches!(&editor.said[2], Entry::Tool(tool) if tool.open));

        // Stopped while at work, it is told so and the conversation says so; when not at
        // work, stopping says nothing.
        write(&mut editor, "And now?");
        editor.update(Message::Stop);
        assert_eq!(stops.get(), 1);
        assert_eq!(
            editor
                .said()
                .last()
                .map(|said| said.text.clone())
                .as_deref(),
            Some("Stopped.")
        );
        let length = editor.said().len();
        editor.update(Message::Stop);
        assert_eq!(editor.said().len(), length);

        // With no agent, asking says how to have one.
        let mut alone = Editor::new(mira::app::App::new());
        write(&mut alone, "Hello?");
        alone.listen();
        assert!(alone.said()[1].text.contains("There is no agent"));
        assert!(!alone.working);
    }

    #[test]
    fn what_is_changed_can_be_taken_back_and_made_again() {
        use mira::prelude::*;
        let mut game = mira::app::App::new();
        game.add_plugins(mira::transform::TransformPlugin);
        let entity = game.world.spawn(Transform::from_xyz(1.0, 0.0, 0.0));
        let other = game.world.spawn(Transform::IDENTITY);
        let mut editor = Editor::new(game);
        editor.update(Message::Chosen(entity));
        let x = |editor: &Editor| {
            editor
                .game()
                .world
                .get::<Transform>(entity)
                .unwrap()
                .translation
                .x
        };
        let slide = |editor: &mut Editor, to: f64| {
            let whole = Value::List(vec![Value::Float(to), Value::Float(0.0), Value::Float(0.0)]);
            editor.update(Message::Edited(
                "mira.Transform".into(),
                vec!["translation".into()],
                whole,
            ));
        };
        assert_eq!(editor.can_undo(), (false, false));

        // A drag is many changes and one thing to take back.
        editor.update(Message::Scrub(true));
        for to in [2.0, 3.0, 4.0] {
            slide(&mut editor, to);
        }
        editor.update(Message::Scrub(false));
        // A second drag of the same field is a second thing.
        editor.update(Message::Scrub(true));
        slide(&mut editor, 9.0);
        editor.update(Message::Scrub(false));
        assert_eq!((x(&editor), editor.done.len()), (9.0, 2));
        editor.update(Message::Undo);
        assert_eq!(x(&editor), 4.0);
        editor.update(Message::Undo);
        assert_eq!((x(&editor), editor.can_undo()), (1.0, (false, true)));
        editor.update(Message::Undo);
        assert_eq!(x(&editor), 1.0, "nothing more to take back");
        editor.update(Message::Redo);
        editor.update(Message::Redo);
        assert_eq!((x(&editor), editor.can_undo()), (9.0, (true, false)));
        // A new change after taking one back leaves nothing to make again.
        editor.update(Message::Undo);
        slide(&mut editor, 5.0);
        assert_eq!(editor.can_undo(), (true, false));
        // Changing a thing to what it is already is no change.
        let before = editor.done.len();
        slide(&mut editor, 5.0);
        assert_eq!(editor.done.len(), before);

        // A parent given and a name given are taken back as what they were: nothing.
        editor.update(Message::Moved(entity, other, Place::Into));
        assert_eq!(
            editor.game().world.get::<Parent>(entity),
            Some(&Parent(other))
        );
        editor.update(Message::Naming(TreeEdit::Begin(entity)));
        editor.update(Message::Naming(TreeEdit::Typed(" Tank ".into())));
        editor.update(Message::Naming(TreeEdit::Done));
        assert_eq!(
            editor.game().world.get::<Name>(entity),
            Some(&Name::new("Tank"))
        );
        assert_eq!(editor.entity_tree(Some(other))[0].label, "Tank");
        editor.update(Message::Undo);
        assert_eq!(editor.game().world.get::<Name>(entity), None);
        editor.update(Message::Undo);
        assert_eq!(editor.game().world.get::<Parent>(entity), None);
        editor.update(Message::Redo);
        assert_eq!(
            editor.game().world.get::<Parent>(entity),
            Some(&Parent(other))
        );
        // A name being typed and dropped changes nothing; an empty one takes the name away.
        editor.update(Message::Naming(TreeEdit::Begin(entity)));
        editor.update(Message::Naming(TreeEdit::Typed("Lorry".into())));
        editor.update(Message::Naming(TreeEdit::Dropped));
        assert_eq!(editor.game().world.get::<Name>(entity), None);

        // The keys for these.
        let key = |letter: &str, shift: bool| KeyEvent {
            key: Key::Character(letter.into()),
            pressed: true,
            repeat: false,
            modifiers: neo::Modifiers {
                logo: true,
                shift,
                ..Default::default()
            },
            text: None,
        };
        assert!(matches!(
            editor.on_key(&key("z", false)),
            Some(Message::Undo)
        ));
        assert!(matches!(
            editor.on_key(&key("Z", true)),
            Some(Message::Redo)
        ));
        assert!(matches!(
            editor.on_key(&key("s", false)),
            Some(Message::Save)
        ));
        assert!(editor.on_key(&key("q", false)).is_none());
    }

    /// An entity is never put inside itself or what is inside it; and deleting one whose
    /// hierarchy has a circle anyway (from a file) still ends.
    #[test]
    fn an_entity_is_never_put_inside_itself() {
        use mira::prelude::*;
        let mut game = mira::app::App::new();
        game.add_plugins(mira::transform::TransformPlugin);
        let tank = game.world.spawn(Transform::IDENTITY);
        let turret = game.world.spawn((Transform::IDENTITY, Parent(tank)));
        let gun = game.world.spawn((Transform::IDENTITY, Parent(turret)));
        let mut editor = Editor::new(game);
        editor.update(Message::Moved(tank, gun, Place::Into));
        editor.update(Message::Moved(tank, turret, Place::Into));
        editor.update(Message::Moved(tank, tank, Place::Into));
        assert_eq!(editor.game.world.get::<Parent>(tank), None);
        assert!(editor.told.contains("inside itself"), "{}", editor.told);
        // A move that makes no circle is made.
        editor.update(Message::Moved(gun, tank, Place::Into));
        assert_eq!(editor.game.world.get::<Parent>(gun), Some(&Parent(tank)));
        // A circle made some other way is walked once.
        editor.game.world.insert(tank, Parent(gun));
        editor.game.update();
        let kept = editor.whole(tank);
        assert!(matches!(kept, Value::List(ref parts) if parts.len() <= 3));
    }

    /// A scene file that wasn't opened whole, or wasn't opened at all, is not saved over: the
    /// scene goes beside it.
    #[test]
    fn a_scene_file_not_opened_whole_is_not_saved_over() {
        use mira::prelude::*;
        let file = std::env::temp_dir().join(format!("mira-not-whole-{}.json", std::process::id()));
        let beside = file.with_file_name(format!("mira-not-whole-{}.saved.json", std::process::id()));
        let level = r#"{"version": 1, "entities": [{"id": 1, "components": {"game.Score": {"n": 3}}}]}"#;
        std::fs::write(&file, level).unwrap();
        let build = || {
            let mut game = mira::app::App::new();
            game.add_plugins(mira::transform::TransformPlugin);
            game
        };
        // Opened, with a part no plugin registered.
        let mut game = build();
        open_scene(&mut game.world, &file);
        game.world.spawn(Transform::IDENTITY);
        let mut editor = Editor::new(game).with_scene(&file);
        editor.update(Message::Save);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), level, "{}", editor.told);
        assert!(beside.exists() && editor.told.contains("not over"), "{}", editor.told);
        // Never opened: not saved over either.
        let mut editor = Editor::new(build()).with_scene(&file);
        editor.update(Message::Save);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), level);
        // A file this app made itself is saved over as often as it likes.
        let _ = std::fs::remove_file(&file);
        let mut editor = Editor::new(build()).with_scene(&file);
        editor.update(Message::Save);
        editor.update(Message::Save);
        assert!(editor.told.starts_with("saved ") && !editor.told.contains("not over"), "{}", editor.told);
        let _ = std::fs::remove_file(&file);
        let _ = std::fs::remove_file(&beside);
    }

    /// Played from the editor, the game changes the scene as it likes; stopped, the scene is
    /// back as it was edited, and what was done while it played is not left to undo.
    #[test]
    fn a_game_played_in_the_editor_leaves_the_scene_as_it_was_edited() {
        use mira::{app::Stage, ecs::{Commands, Query, With}, prelude::*};
        #[derive(Clone, Copy, Debug, Default, PartialEq, mira::reflect::Reflect)]
        #[reflect(name = "test.Mover")]
        struct Mover;
        impl mira::ecs::Component for Mover {}
        fn moves(mut movers: Query<&mut Transform, With<Mover>>, mut commands: Commands) {
            for mut at in &mut movers {
                at.translation.x += 1.0;
            }
            commands.spawn((Transform::IDENTITY, Name::new("Made while playing")));
        }
        let mut game = mira::app::App::new();
        game.add_plugins(mira::time::TimePlugin).add_plugins(mira::transform::TransformPlugin);
        game.register_type::<Mover>().add_systems(Stage::Update, moves);
        let mover = game.world.spawn((Transform::from_xyz(0.0, 0.0, 0.0), Mover, Name::new("Crate")));
        game.world.resource_mut::<Live>().pause();
        game.update();
        let mut editor = Editor::new(game);
        // Edited by hand, before playing: that stays.
        editor.update(Message::Chosen(mover));
        editor.update(Message::Edited("mira.Transform".into(), vec!["translation".into(), "1".into()], Value::Float(5.0)));
        let edited = editor.game.world.get::<Transform>(mover).unwrap().translation;
        assert_eq!(edited.y, 5.0);
        let (done, entities) = (editor.done.len(), editor.game.world.entity_count());

        editor.update(Message::PlayInEditor);
        assert!(editor.is_playing_in_editor());
        for _ in 0..5 {
            editor.game.update();
        }
        // Changed by hand while playing: that goes with the rest.
        editor.update(Message::Edited("mira.Transform".into(), vec!["translation".into(), "2".into()], Value::Float(9.0)));
        assert!(editor.game.world.get::<Transform>(mover).unwrap().translation.x >= 5.0);
        assert!(editor.game.world.entity_count() > entities);

        editor.update(Message::PlayInEditor);
        assert!(!editor.is_playing_in_editor());
        assert!(editor.game.world.resource::<Live>().is_paused());
        assert_eq!(editor.game.world.get::<Transform>(mover).map(|at| at.translation), Some(edited));
        assert_eq!(editor.game.world.entity_count(), entities, "what was made while playing is gone");
        assert_eq!(editor.done.len(), done, "what was done while playing is not left to undo");
        assert!(editor.told.starts_with("stopped"), "{}", editor.told);
        // The edit made before playing can still be undone.
        editor.update(Message::Undo);
        assert_eq!(editor.game.world.get::<Transform>(mover).unwrap().translation.y, 0.0);
    }

    /// A game to play in the editor: a crate the game moves a step a frame and, given the
    /// word, takes away; and the crate.
    fn moving_game() -> (mira::app::App, Entity) {
        use mira::{app::Stage, ecs::{Commands, Entity, Query, Res, With}, prelude::*, signal::Signals};
        #[derive(Clone, Copy, Debug, Default, PartialEq, mira::reflect::Reflect)]
        #[reflect(name = "test.Mover")]
        struct Mover;
        impl mira::ecs::Component for Mover {}
        fn moves(mut movers: Query<(Entity, &mut Transform), With<Mover>>, signals: Res<Signals>, mut commands: Commands) {
            for (entity, mut at) in &mut movers {
                at.translation.x += 1.0;
                if signals.is_true("take.away") {
                    commands.despawn(entity);
                }
            }
        }
        let mut game = mira::app::App::new();
        game.add_plugins(mira::time::TimePlugin).add_plugins(mira::transform::TransformPlugin);
        game.register_type::<Mover>().add_systems(Stage::Update, moves);
        let mover = game.world.spawn((Transform::from_xyz(0.0, 0.0, 0.0), Mover, Name::new("Crate")));
        game.world.resource_mut::<Live>().pause();
        game.update();
        (game, mover)
    }

    fn edit_y(editor: &mut Editor, entity: Entity, y: f64) {
        editor.update(Message::Chosen(entity));
        editor.update(Message::Scrub(false));
        editor.update(Message::Edited("mira.Transform".into(), vec!["translation".into(), "1".into()], Value::Float(y)));
        editor.update(Message::Scrub(false));
    }

    fn y(editor: &Editor, entity: Entity) -> f32 {
        editor.game.world.get::<mira::transform::Transform>(entity).unwrap().translation.y
    }

    /// Undone and edited while playing, the history is as it was when play began once it
    /// stops: every edit before playing can be undone, to the value it had.
    #[test]
    fn the_history_is_had_back_whole_when_play_stops() {
        let (game, mover) = moving_game();
        let mut editor = Editor::new(game);
        // Two edits apart (typing into one field soon after joins them into one).
        edit_y(&mut editor, mover, 1.0);
        editor.update(Message::Edited("mira.Transform".into(), vec!["translation".into(), "2".into()], Value::Float(6.0)));
        edit_y(&mut editor, mover, 2.0);
        assert_eq!(editor.done.len(), 3);
        editor.update(Message::PlayInEditor);
        editor.game.update();
        editor.update(Message::Undo);
        edit_y(&mut editor, mover, 7.0);
        editor.update(Message::PlayInEditor);
        assert_eq!(y(&editor, mover), 2.0);
        assert_eq!(editor.done.len(), 3);
        editor.update(Message::Undo);
        assert_eq!(y(&editor, mover), 1.0, "the last edit taken back");
        // And made again as it was made, not as it was changed while playing.
        editor.update(Message::Redo);
        assert_eq!(y(&editor, mover), 2.0, "the edit made before playing, made again");
        editor.update(Message::Undo);
        editor.update(Message::Undo);
        editor.update(Message::Undo);
        assert_eq!(y(&editor, mover), 0.0, "and the first");
    }

    /// Saved while playing, the file holds the scene as it was edited, not as played.
    #[test]
    fn saving_while_playing_saves_the_scene_as_edited() {
        let (game, mover) = moving_game();
        let file = std::env::temp_dir().join(format!("mira-editor-play-save-{}.json", std::process::id()));
        let _ = std::fs::remove_file(&file);
        let mut editor = Editor::new(game).with_scene(&file);
        edit_y(&mut editor, mover, 3.0);
        editor.update(Message::PlayInEditor);
        for _ in 0..5 {
            editor.game.update();
        }
        assert!(editor.game.world.get::<mira::transform::Transform>(mover).unwrap().translation.x > 0.0);
        editor.update(Message::Save);
        let saved = Scene::load(&file).unwrap();
        let text = saved.to_json();
        assert!(text.contains("3"), "{text}");
        let crate_at = &saved.entities.iter().find(|entity| entity.components.iter().any(|(name, _)| name == "test.Mover")).unwrap().components;
        let at = crate_at.iter().find(|(name, _)| name == "mira.Transform").unwrap().1.get_path("translation").cloned();
        assert_eq!(at, Some(Value::List(vec![Value::Float(0.0), Value::Float(3.0), Value::Float(0.0)])), "{text}");
        let _ = std::fs::remove_file(&file);
    }

    /// Taken away by the game while playing, an entity comes back when play stops, and an
    /// edit made to it before can still be undone; and the signals are back as they were.
    #[test]
    fn what_the_game_took_away_comes_back_with_its_history() {
        use mira::signal::Signals;
        let (mut game, mover) = moving_game();
        game.world.resource_mut::<Signals>().set_fact("door.open", false);
        game.update();
        let mut editor = Editor::new(game);
        edit_y(&mut editor, mover, 4.0);
        editor.update(Message::PlayInEditor);
        editor.game.world.resource_mut::<Signals>().set_fact("door.open", true);
        editor.game.world.resource_mut::<Signals>().set("take.away", true);
        for _ in 0..3 {
            editor.game.update();
        }
        assert!(!editor.game.world.contains_entity(mover));
        editor.update(Message::PlayInEditor);
        let back = editor.game.world.query::<(Entity, &mira::transform::Name)>().iter().find(|(_, name)| name.0 == "Crate").expect("the crate is back").0;
        assert_eq!(y(&editor, back), 4.0);
        editor.update(Message::Undo);
        assert_eq!(y(&editor, back), 0.0, "the edit before playing undone, on the crate as it is now");
        let signals = editor.game.world.resource::<Signals>();
        assert_eq!(signals.fact("door.open"), Some(mira::signal::Signal::Bool(false)));
        assert_eq!(signals.get("take.away"), None);
    }

    #[test]
    fn the_scene_is_saved_and_can_be_spawned_again() {
        use mira::prelude::*;
        let build = || {
            let mut game = mira::app::App::new();
            game.add_plugins(mira::transform::TransformPlugin);
            game
        };
        let mut game = build();
        let tank = game
            .world
            .spawn((Transform::from_xyz(3.0, 0.0, 0.0), Name::new("Tank")));
        game.world
            .spawn((Transform::IDENTITY, Name::new("Turret"), Parent(tank)));
        let file = std::env::temp_dir().join(format!("mira-scene-{}.json", std::process::id()));
        let mut editor = Editor::new(game).with_scene(&file);
        editor.update(Message::Save);
        assert!(editor.told.starts_with("saved "), "{}", editor.told);

        let mut again = build();
        let scene = Scene::load(&file).expect("the saved scene reads");
        again
            .world
            .resource_scope(|world, registry: &mut TypeRegistry| {
                scene.spawn(world, registry);
            });
        let lists = Lists::of(&again, None);
        let mut names: Vec<&str> = lists.names.iter().map(|(_, name)| name.as_str()).collect();
        names.sort_unstable();
        assert_eq!(names, ["Tank", "Turret"]);
        // The turret is still the tank's, whatever their ids are now.
        let parents: Vec<Option<Entity>> = lists
            .entities
            .iter()
            .map(|(_, _, parent)| *parent)
            .collect();
        assert_eq!(parents.iter().filter(|parent| parent.is_some()).count(), 1);
        let _ = std::fs::remove_file(&file);

        // Somewhere that can't be written says so.
        let mut nowhere = Editor::new(build()).with_scene("/no/such/folder/scene.json");
        nowhere.update(Message::Save);
        assert!(nowhere.told.starts_with("not saved"), "{}", nowhere.told);
    }

    #[test]
    fn the_window_is_glass_unless_turned_off_for_the_app() {
        let mut editor = Editor::new(mira::app::App::new());
        // Whatever the desktop's own windows are, and whatever was last chosen here.
        editor.desktop.appearance.glass.enabled = false;
        editor.desktop.prefs.glass = true;
        let theme = editor.theme(Scheme::Dark);
        assert!(theme.glass.enabled, "glass by default");
        assert_eq!(
            theme.scheme,
            editor.desktop.appearance.theme(Scheme::Dark).scheme
        );
        editor.desktop.prefs.glass = false;
        assert!(!editor.theme(Scheme::Dark).glass.enabled);
        // The settings panel opens from the bar and from the app's menu, and shuts.
        assert!(!editor.settings_open() && editor.app_menu().len() == 1);
        editor.update(Message::Desktop(DesktopMsg::OpenSettings));
        assert!(editor.settings_open());
        editor.update(Message::Desktop(DesktopMsg::CloseSettings));
        assert!(!editor.settings_open());
    }

    #[test]
    fn an_entity_is_chosen_and_moved_in_the_picture() {
        use mira::prelude::*;
        let mut game = mira::app::App::new();
        game.add_plugins(mira::transform::TransformPlugin);
        // Looking straight down from ten metres up, north at the top of the picture.
        let eye = Transform::from_xyz(0.0, 10.0, 0.0).looking_at(Vec3::ZERO, Vec3::NEG_Z);
        game.world.spawn((eye, Camera::default()));
        let near = game.world.spawn(Transform::from_xyz(2.0, 3.0, 0.0));
        let far = game.world.spawn(Transform::from_xyz(2.0, 0.0, 0.0));
        let carrier = game.world.spawn(Transform::from_xyz(-3.0, 0.0, 1.0));
        let carried = game
            .world
            .spawn((Transform::from_xyz(0.0, 0.0, -2.0), Parent(carrier)));
        game.update();
        let mut editor = Editor::new(game);
        editor.update(Message::Resized(Rect::new(0.0, 0.0, 800.0, 600.0), 1.0));
        assert_eq!(editor.tool, Tool::Move);

        // Where a point of the world is in the picture, in points.
        let shown = |editor: &mut Editor, point: Vec3| {
            let (camera, eye) = editor.eye().expect("a camera");
            let at = scene::in_picture(&camera, eye, point, 800.0 / 600.0).expect("in view");
            Point::new(at.x * 800.0, at.y * 600.0)
        };
        let place = |editor: &Editor, entity: Entity| {
            editor
                .game()
                .world
                .get::<Transform>(entity)
                .unwrap()
                .translation
        };
        let press = |at| Message::Input(ViewportEvent::Pressed(at, PointerButton::Primary));
        let release = |at| Message::Input(ViewportEvent::Released(at, PointerButton::Primary));

        // Two things in a line from the eye: the nearer is the one chosen.
        // (Taken hold of by the middle of its top, so that where it goes is easy to say.)
        let at = shown(&mut editor, Vec3::new(2.0, 3.25, 0.0));
        editor.update(press(at));
        assert_eq!(editor.chosen(), Some(near));
        // Dragged, it slides over level ground at the height it was taken hold of, to
        // under the pointer, and keeps its height.
        let to = shown(&mut editor, Vec3::new(-1.0, 3.25, 2.0));
        editor.update(Message::Input(ViewportEvent::Moved(to)));
        editor.update(Message::Input(ViewportEvent::Moved(to)));
        editor.update(release(to));
        let moved = place(&editor, near);
        assert!(
            (moved - Vec3::new(-1.0, 3.0, 2.0)).length() < 0.02,
            "{moved}"
        );
        assert_eq!(
            place(&editor, far),
            Vec3::new(2.0, 0.0, 0.0),
            "the one behind stays"
        );
        // The whole drag is one change.
        assert_eq!(editor.done.len(), 1);
        editor.update(Message::Undo);
        assert_eq!(place(&editor, near), Vec3::new(2.0, 3.0, 0.0));

        // A child is moved to where the pointer is in the world, whatever its parent is.
        editor.game_mut().update();
        let at = shown(&mut editor, Vec3::new(-3.0, 0.25, -1.0));
        editor.update(press(at));
        assert_eq!(editor.chosen(), Some(carried));
        let to = shown(&mut editor, Vec3::new(1.0, 0.25, 1.0));
        editor.update(Message::Input(ViewportEvent::Moved(to)));
        editor.update(release(to));
        let local = place(&editor, carried);
        assert!(
            (local - Vec3::new(4.0, 0.0, 0.0)).length() < 0.02,
            "{local}"
        );

        // The chosen entity has handles: east, up and south. Taken by the one that points
        // up, it moves up and down and no other way.
        editor.game_mut().update();
        let own = Vec3::new(1.0, 0.0, 1.0);
        let handles = editor.handled().expect("handles on the chosen one");
        assert!(handles.length > 0.5 && handles.ends[0].x > handles.middle.x);
        let up = Point::new(handles.ends[2].x * 800.0, handles.ends[2].y * 600.0);
        editor.update(press(up));
        assert!(
            matches!(editor.held, Some(Held { handle: Some((way, ..)), .. }) if way == Vec3::Z)
        );
        // (Seen from above, south is the one that can be read; up points at the eye.)
        let further = shown(&mut editor, own + Vec3::Z * (handles.length + 1.5));
        editor.update(Message::Input(ViewportEvent::Moved(further)));
        editor.update(release(further));
        let local = place(&editor, carried);
        assert!(
            (local - Vec3::new(4.0, 0.0, 1.5)).length() < 0.05,
            "{local}"
        );
        editor.game_mut().update();

        // A press on nothing takes hold of nothing; the chosen entity is framed in the
        // picture; with another tool, the picture is the game's and nothing is moved.
        editor.update(press(Point::new(790.0, 10.0)));
        assert!(editor.held.is_none());
        editor.game_mut().update();
        let [left, top, right, bottom] = editor.outlined().expect("the chosen one is in view");
        assert!(left < right && top < bottom && right - left < 0.3);
        editor.update(Message::Tool(Tool::Play));
        let before = place(&editor, carried);
        let at = shown(&mut editor, Vec3::new(1.0, 0.25, 1.0));
        editor.update(press(at));
        editor.update(Message::Input(ViewportEvent::Moved(Point::new(10.0, 10.0))));
        assert_eq!(place(&editor, carried), before);
    }

    #[test]
    fn a_feature_of_the_games_is_put_in_and_taken_back() {
        use mira::prelude::*;
        let mut game = mira::app::App::new();
        game.add_plugins(mira::time::TimePlugin)
            .add_plugins(mira::transform::TransformPlugin)
            .add_plugins(mira::physics::PhysicsPlugin);
        let mut editor = Editor::new(game);
        let vehicles = |editor: &mut Editor| {
            let world = &mut editor.game_mut().world;
            world.query::<&Vehicle>().iter().count()
        };
        editor.update(Message::PlaceFeature("Car".to_owned()));
        let car = editor.chosen().expect("the car is chosen");
        assert!(editor.game().world.has::<Vehicle>(car));
        // It has run, and been given what it needs, by the time it is taken back.
        editor.game_mut().update();
        editor.update(Message::Undo);
        assert_eq!((vehicles(&mut editor), editor.chosen()), (0, None));
        editor.update(Message::Redo);
        assert_eq!(vehicles(&mut editor), 1);
        // One the game has not got is said to be missing, and nothing is made.
        editor.update(Message::PlaceFeature("Dragon".to_owned()));
        assert_eq!(vehicles(&mut editor), 1);
        assert!(editor.told.contains("Dragon"), "{}", editor.told);
    }

    #[test]
    fn what_is_put_on_land_stands_where_the_picture_shows_it() {
        use mira::{land::Land, physics::PhysicsPlugin, prelude::*, time::TimePlugin};
        let mut game = mira::app::App::new();
        game.add_plugins(TimePlugin)
            .add_plugins(mira::transform::TransformPlugin)
            .add_plugins(PhysicsPlugin);
        // A hillside far over nought, and a valley far under it.
        game.add_land("sides", |at: Vec2, _: u32| at.x * 0.3);
        game.world.spawn(Land {
            clearing: 0.0,
            ..Land::new("sides")
        });
        let eye = game.world.spawn((Transform::IDENTITY, Camera::default()));
        let mut editor = Editor::new(game);
        for x in [100.0, -100.0] {
            let from = Vec3::new(x, x * 0.3 + 20.0, 0.0);
            let looks = Transform::from_translation(from).looking_at(from - Vec3::new(10.0, 12.0, 3.0), Vec3::Y);
            *editor.game_mut().world.get_mut::<Transform>(eye).unwrap() = looks;
            editor.game_mut().update();
            for name in ["Car", "Person"] {
                editor.update(Message::PlaceFeature(name.to_owned()));
                let thing = editor.chosen().expect("it is chosen");
                let at = editor.game().world.get::<Transform>(thing).unwrap().translation;
                let over = at.y - at.x * 0.3;
                assert!((0.3..1.2).contains(&over), "a {name} is {over} m over the hill at {at}");
                // Under the middle of the picture, or as good as.
                let aside = (at - from).cross(looks.forward()).length();
                assert!(aside < 1.0, "{aside} m from where one looks");
            }
        }
    }

    #[test]
    fn things_are_put_in_the_scene_copied_and_taken_away() {
        use mira::prelude::*;
        let mut game = mira::app::App::new();
        game.add_plugins(mira::transform::TransformPlugin);
        let mut editor = Editor::new(game);
        let count = |editor: &Editor| editor.game().world.entity_count();
        let named = |editor: &Editor, entity: Entity| {
            editor
                .game()
                .world
                .get::<Name>(entity)
                .map(|name| name.0.clone())
        };

        // A new thing is chosen, named, and can be taken back and made again.
        editor.update(Message::Place(Placed::Empty));
        let parent = editor.chosen().expect("the new one is chosen");
        assert_eq!(
            (count(&editor), named(&editor, parent).as_deref()),
            (1, Some("Empty"))
        );
        editor.update(Message::Place(Placed::Camera));
        let camera = editor.chosen().unwrap();
        assert!(!editor.game().world.get::<Camera>(camera).unwrap().active);
        editor.update(Message::Undo);
        assert_eq!((count(&editor), editor.chosen()), (1, None));
        editor.update(Message::Redo);
        assert_eq!(count(&editor), 2);
        let camera = editor
            .done
            .last()
            .unwrap()
            .entity
            .expect("the camera, made again");
        assert_eq!(named(&editor, camera).as_deref(), Some("Camera"));
        // Shapes need the game's meshes; without them nothing is made.
        editor.update(Message::Place(Placed::Cube));
        assert_eq!(count(&editor), 2);

        // The camera under the empty; then the empty taken away takes it too.
        editor.update(Message::Moved(camera, parent, Place::Into));
        editor.game_mut().update();
        editor.update(Message::Chosen(parent));
        editor.update(Message::Delete);
        assert_eq!((count(&editor), editor.chosen()), (0, None));
        // Taken back, both are there again, the one under the other, as new entities, and
        // what was done to them before still undoes.
        editor.update(Message::Undo);
        assert_eq!(count(&editor), 2);
        let lists = Lists::of(editor.game(), None);
        let empty = lists
            .names
            .iter()
            .find(|(_, name)| name == "Empty")
            .unwrap()
            .0;
        let camera = lists
            .names
            .iter()
            .find(|(_, name)| name == "Camera")
            .unwrap()
            .0;
        assert_eq!(
            editor.game().world.get::<Parent>(camera),
            Some(&Parent(empty))
        );
        assert_eq!(
            editor.chosen(),
            Some(empty),
            "the one that was chosen is chosen again"
        );
        editor.update(Message::Undo);
        assert_eq!(
            editor.game().world.get::<Parent>(camera),
            None,
            "the move, taken back"
        );
        editor.update(Message::Redo);
        editor.update(Message::Redo);
        assert_eq!(count(&editor), 0, "taken away again");
        editor.update(Message::Undo);
        assert_eq!(count(&editor), 2, "and back, a third lot of entities");

        // A copy is beside the one copied, with its children, and is one thing to take back.
        editor.game_mut().update();
        let lists = Lists::of(editor.game(), None);
        let empty = lists
            .names
            .iter()
            .find(|(_, name)| name == "Empty")
            .unwrap()
            .0;
        editor.update(Message::Chosen(empty));
        editor.update(Message::Duplicate);
        assert_eq!(count(&editor), 4);
        let copy = editor.chosen().unwrap();
        assert_ne!(copy, empty);
        let (here, there) = (
            editor
                .game()
                .world
                .get::<Transform>(empty)
                .unwrap()
                .translation,
            editor
                .game()
                .world
                .get::<Transform>(copy)
                .unwrap()
                .translation,
        );
        assert!((there - here).length() > 0.5);
        editor.update(Message::Undo);
        assert_eq!(count(&editor), 2);

        // The keys for these: only with something chosen, and not while a name is typed.
        let key = |key: Key| KeyEvent {
            key,
            pressed: true,
            repeat: false,
            modifiers: Default::default(),
            text: None,
        };
        editor.update(Message::Chosen(empty));
        assert!(matches!(
            editor.on_key(&key(Key::Delete)),
            Some(Message::Delete)
        ));
        editor.update(Message::Naming(TreeEdit::Begin(empty)));
        assert!(editor.on_key(&key(Key::Backspace)).is_none());
    }

    #[test]
    fn the_scene_is_looked_over_with_the_apps_own_camera() {
        use mira::prelude::*;
        let mut game = mira::app::App::new();
        game.add_plugins(mira::transform::TransformPlugin);
        let games = game.world.spawn((
            Transform::from_xyz(0.0, 5.0, 10.0).looking_at(Vec3::ZERO, Vec3::Y),
            Camera::orthographic(20.0),
        ));
        game.update();
        let mut editor = Editor::new(game);
        editor.update(Message::Resized(Rect::new(0.0, 0.0, 800.0, 600.0), 1.0));
        let active = |editor: &Editor, entity: Entity| {
            editor
                .game()
                .world
                .get::<Camera>(entity)
                .is_some_and(|camera| camera.active)
        };

        // Its own camera starts where the game's is, looking the same way, in perspective;
        // the game's is no longer looked through, and can now be picked like anything else.
        editor.update(Message::SceneView(true));
        let own = editor.view.as_ref().expect("the scene view").entity;
        assert!(active(&editor, own) && !active(&editor, games));
        let (here, there) = (
            *editor.game().world.get::<Transform>(own).unwrap(),
            *editor.game().world.get::<Transform>(games).unwrap(),
        );
        assert!((here.translation - there.translation).length() < 1e-4);
        assert!((here.forward() - there.forward()).length() < 1e-3);
        assert_eq!(
            editor
                .game()
                .world
                .get::<Camera>(own)
                .unwrap()
                .orthographic_height,
            None
        );
        // It is the app's own: not in the tree, not in a saved scene.
        editor.game_mut().update();
        let lists = Lists::of(editor.game(), None);
        assert_eq!(lists.entities.len(), 1);
        assert!(editor.game().world.get::<NotSaved>(own).is_some());

        // The right button held and the pointer moved turns it; W flies it forward.
        let input = |event| Message::Input(event);
        editor.update(input(ViewportEvent::Pressed(
            Point::new(400.0, 300.0),
            PointerButton::Secondary,
        )));
        editor.update(input(ViewportEvent::Moved(Point::new(500.0, 300.0))));
        let w = KeyEvent {
            key: Key::Character("w".into()),
            pressed: true,
            repeat: false,
            modifiers: Default::default(),
            text: None,
        };
        editor.update(input(ViewportEvent::Key(w)));
        editor.fly_on(0.5);
        let after = *editor.game().world.get::<Transform>(own).unwrap();
        assert!((after.forward() - here.forward()).length() > 0.3, "turned");
        assert!(
            ((after.translation - here.translation).length() - 4.0).abs() < 1e-3,
            "flown"
        );
        // Let go, it stays where it is; the wheel moves it along the way it looks.
        editor.update(input(ViewportEvent::Released(
            Point::new(500.0, 300.0),
            PointerButton::Secondary,
        )));
        editor.fly_on(0.5);
        assert_eq!(
            editor
                .game()
                .world
                .get::<Transform>(own)
                .unwrap()
                .translation,
            after.translation
        );
        editor.update(input(ViewportEvent::Wheel(
            Point::new(0.0, 0.0),
            Point::new(0.0, -100.0),
        )));
        let nearer = editor
            .game()
            .world
            .get::<Transform>(own)
            .unwrap()
            .translation;
        assert!(((nearer - after.translation).dot(after.forward()) - 2.0).abs() < 1e-3);
        // The game's camera is where it was, through all of it.
        assert_eq!(
            editor
                .game()
                .world
                .get::<Transform>(games)
                .unwrap()
                .translation,
            there.translation
        );

        // Given back, the game's camera is the one looked through and the app's is gone.
        editor.update(Message::SceneView(false));
        assert!(editor.view.is_none() && active(&editor, games));
        assert!(!editor.game().world.contains_entity(own));
        // Asked for twice, or given back twice, nothing more happens.
        editor.update(Message::SceneView(false));
        assert_eq!(editor.game().world.entity_count(), 1);
    }

    #[test]
    fn the_projects_files_are_found_by_name() {
        use panels::{project_files, AssetKind};
        let root = std::env::temp_dir().join(format!("mira-project-{}", std::process::id()));
        for folder in [
            "res/models",
            "res/textures",
            "target/debug",
            ".git",
            "scenes",
        ] {
            std::fs::create_dir_all(root.join(folder)).unwrap();
        }
        for (file, bytes) in [
            ("res/models/hen.glb", 2048),
            ("res/models/notes.txt", 10),
            ("res/textures/Wall.PNG", 300),
            ("scenes/level.json", 40),
            ("target/debug/built.json", 5),
            (".git/index.json", 5),
            ("top.hdr", 1),
        ] {
            std::fs::write(root.join(file), vec![0u8; bytes]).unwrap();
        }
        let found: Vec<(String, AssetKind, u64)> = project_files(&root)
            .into_iter()
            .map(|file| (file.name, file.kind, file.size))
            .collect();
        // By name, sorted; what tools keep and what the engine can't use left out.
        assert_eq!(
            found,
            [
                ("res/models/hen.glb".to_owned(), AssetKind::Model, 2048),
                ("res/textures/Wall.PNG".to_owned(), AssetKind::Image, 300),
                ("scenes/level.json".to_owned(), AssetKind::Scene, 40),
                ("top.hdr".to_owned(), AssetKind::Image, 1),
            ]
        );
        assert!(project_files(&root.join("nowhere")).is_empty());
        let _ = std::fs::remove_dir_all(&root);

        // A game with nowhere to keep models says so, and nothing is made.
        let mut editor = Editor::new(mira::app::App::new());
        editor.update(Message::PlaceModel("res/models/hen.glb".into()));
        assert_eq!(editor.game().world.entity_count(), 0);
        assert!(editor.told.contains("nowhere to keep models"));
    }

    #[test]
    fn an_entity_is_saved_as_a_prefab_and_placed_again() {
        use mira::prelude::*;
        let root = std::env::temp_dir().join(format!("mira-prefabs-{}", std::process::id()));
        let mut game = mira::app::App::new();
        game.add_plugins(mira::transform::TransformPlugin)
            .insert_resource(AssetServer::new(&root));
        let tank = game
            .world
            .spawn((Transform::from_xyz(3.0, 0.0, 4.0), Name::new("Light Tank")));
        game.world.spawn((
            Transform::from_xyz(0.0, 1.0, 0.0),
            Name::new("Turret"),
            Parent(tank),
        ));
        game.update();
        let mut editor = Editor::new(game);
        editor.update(Message::Chosen(tank));
        editor.update(Message::SavePrefab);
        assert_eq!(editor.told, "saved prefabs/light-tank.json");
        // It is among the project's files, and placed, it is a second tank with its turret.
        editor.update(Message::Rescan);
        let files = editor.files.clone().expect("looked for");
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].name, "prefabs/light-tank.json");
        editor.update(Message::PlaceScene(files[0].name.clone()));
        assert_eq!(editor.game().world.entity_count(), 4);
        let copy = editor.chosen().expect("the placed one is chosen");
        assert_ne!(copy, tank);
        assert_eq!(
            editor.game().world.get::<Name>(copy),
            Some(&Name::new("Light Tank"))
        );
        assert_eq!(
            mira::relation::related::<Parent>(&editor.game().world, copy).len(),
            1
        );
        // Taken back as one thing.
        editor.update(Message::Undo);
        assert_eq!(editor.game().world.entity_count(), 2);
        // Saved again, the same tank updates its file; another of the same name gets its own.
        editor.update(Message::Chosen(tank));
        editor.update(Message::SavePrefab);
        assert_eq!(editor.told, "saved prefabs/light-tank.json");
        let twin = editor.game.world.spawn((Transform::IDENTITY, Name::new("Light Tank")));
        editor.update(Message::Chosen(twin));
        editor.update(Message::SavePrefab);
        assert_eq!(editor.told, "saved prefabs/light-tank-2.json");
        editor.game.world.despawn(twin);
        // A file that is no scene says so and adds nothing.
        std::fs::write(root.join("prefabs/broken.json"), "not a scene").unwrap();
        editor.update(Message::PlaceScene("prefabs/broken.json".into()));
        assert!(editor.told.contains("could not be read"), "{}", editor.told);
        assert_eq!(editor.game().world.entity_count(), 2);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_panel_runs_a_program_and_shows_what_it_says() {
        // git's own log of this repository: something short that is always there.
        let mut editor = Editor::new(mira::app::App::new());
        assert_eq!(panels::programs(CHANGES).len(), 3);
        assert!(panels::programs("Nothing").is_empty());
        editor.update(Message::RunFor(CHANGES.into(), 2));
        let started = Instant::now();
        loop {
            editor.hear_runs();
            let run = &editor.runs[0].1;
            if run.ended.is_some() {
                break;
            }
            assert!(
                started.elapsed() < Duration::from_secs(20),
                "git did not finish"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
        let (panel, run) = &editor.runs[0];
        assert_eq!(
            (panel.as_str(), run.which, run.ended),
            (CHANGES, 2, Some(true))
        );
        assert!(!run.lines.is_empty() && run.running.is_none());
        // Run again, it starts afresh; one that isn't there is not run; stopping one that
        // has ended does nothing.
        editor.update(Message::RunFor(CHANGES.into(), 9));
        editor.update(Message::StopFor(CHANGES.into()));
        editor.update(Message::StopFor(TESTS.into()));
        assert_eq!(editor.runs.len(), 1);
        assert_eq!(editor.runs[0].1.ended, Some(true));

        // What a scene uses by name is found wherever in a component it is.
        let value = Value::Map(vec![
            (
                "mesh".into(),
                Value::Asset {
                    kind: "mesh".into(),
                    name: "hen.glb#mesh0".into(),
                },
            ),
            (
                "textures".into(),
                Value::List(vec![
                    Value::Null,
                    Value::Asset {
                        kind: "image".into(),
                        name: "wall.png".into(),
                    },
                ]),
            ),
            ("size".into(), Value::Float(1.0)),
        ]);
        let mut named = Vec::new();
        panels::assets_in(&value, &mut named);
        assert_eq!(named, ["mesh  hen.glb#mesh0", "image  wall.png"]);
    }

    #[test]
    fn the_agent_asks_leave_and_is_told_what_is_chosen() {
        use mira::prelude::*;
        use mira::remote::Approvals;
        /// Keeps what it was asked, to be looked at.
        struct Listening(std::rc::Rc<std::cell::RefCell<Vec<String>>>);
        impl Agent for Listening {
            fn ask(&mut self, asked: &str, _: Sender<Heard>) {
                self.0.borrow_mut().push(asked.to_owned());
            }
            fn stop(&mut self) {}
        }
        let mut game = mira::app::App::new();
        game.add_plugins(mira::transform::TransformPlugin);
        let tank = game.world.spawn((Transform::IDENTITY, Name::new("Tank")));
        let told = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let mut editor = Editor::new(game).with_agent(Listening(told.clone()));

        // With nothing chosen, the agent hears only what was typed; with something chosen,
        // which thing "it" is comes first. The conversation shows only what was typed.
        editor.writing = Document::new("What is in the scene?");
        editor.update(Message::Ask);
        editor.working = false;
        editor.update(Message::Chosen(tank));
        editor.writing = Document::new("Make it red.");
        editor.update(Message::Ask);
        let told = told.borrow();
        assert_eq!(told[0], "What is in the scene?");
        assert!(told[1].contains("\"Tank\"") && told[1].contains(&tank.to_bits().to_string()));
        assert!(told[1].contains("mira.Transform") && told[1].ends_with("Make it red."));
        assert_eq!(editor.said()[1].text, "Make it red.");

        // A question from the agent's tools is shown once, with its buttons, and answered
        // from there; then it is a line in the conversation.
        editor.game_mut().world.init_resource::<Approvals>();
        let id = editor
            .game_mut()
            .world
            .resource_mut::<Approvals>()
            .ask("Edit", "src/main.rs");
        assert!(editor.listen() && !editor.listen());
        let Some(Entry::Ask(asked)) = editor.said.last() else {
            panic!("the question is in the conversation");
        };
        assert_eq!(asked.what, "The agent wants to use Edit");
        assert_eq!(asked.choices.len(), 2);
        editor.update(Message::Approve(id, true));
        assert_eq!(editor.said().last().unwrap().text, "Allowed: Edit");
        let approvals = editor.game().world.resource::<Approvals>();
        assert_eq!(approvals.waiting().count(), 0, "it has its answer");
        // Answered twice, or one that was never asked: nothing more.
        let length = editor.said.len();
        editor.update(Message::Approve(id, false));
        editor.update(Message::Approve(99, true));
        assert_eq!(editor.said.len(), length);
    }

    #[test]
    fn what_is_done_in_the_viewport_reaches_the_game() {
        let mut game = mira::app::App::new();
        game.add_plugins(mira::input::InputPlugin);
        let mut editor = Editor::new(game);
        editor.update(Message::Resized(Rect::new(0.0, 40.0, 400.0, 300.0), 2.0));
        // With the tool that makes the picture the game's.
        editor.update(Message::Tool(Tool::Play));
        assert_eq!(editor.size, (800, 600));

        // Points in the window are pixels in the game.
        let at = Point::new(100.0, 50.0);
        editor.update(Message::Input(ViewportEvent::Pressed(
            at,
            PointerButton::Primary,
        )));
        editor.update(Message::Input(ViewportEvent::Key(key(Key::Character(
            "d".into(),
        )))));
        editor.update(Message::Input(ViewportEvent::Motion(Point::new(3.0, -2.0))));
        // The wheel turned up a notch: content moving down, as the window tells it.
        let wheel = ViewportEvent::Wheel(at, Point::new(0.0, -48.0));
        editor.update(Message::Input(wheel));
        let world = &editor.game().world;
        let mouse = world.resource::<Mouse>();
        assert_eq!(mouse.position, Some(Vec2::new(200.0, 100.0)));
        assert_eq!(
            (mouse.delta, mouse.scroll),
            (Vec2::new(3.0, -2.0), Vec2::new(0.0, 1.0))
        );
        assert!(world
            .resource::<ButtonInput<MouseButton>>()
            .pressed(MouseButton::Left));
        assert!(world
            .resource::<ButtonInput<KeyCode>>()
            .pressed(KeyCode::KeyD));

        // The viewport let go of everything: nothing stays held in the game.
        editor.update(Message::Input(ViewportEvent::AllReleased));
        let world = &editor.game().world;
        assert!(!world
            .resource::<ButtonInput<MouseButton>>()
            .pressed(MouseButton::Left));
        assert!(!world
            .resource::<ButtonInput<KeyCode>>()
            .pressed(KeyCode::KeyD));
    }

    /// A 2D game, as `mira new --2d` starts one: the 2D starter scene, its sprites drawn.
    fn game_2d() -> mira::app::App {
        use mira::prelude::*;
        let mut game = mira::app::App::new();
        game.add_plugins(mira::time::TimePlugin)
            .add_plugins(mira::transform::TransformPlugin)
            .init_resource::<ButtonInput<KeyCode>>()
            .init_resource::<AssetServer>()
            .init_resource::<Assets<Mesh>>()
            .init_resource::<Assets<mira::render::Image>>();
        game.add_plugins(mira::mode::ModePlugin)
            .add_plugins(mira::sprite::SpritePlugin)
            .add_plugins(mira::physics::PhysicsPlugin)
            .add_plugins(crate::starter_2d::Starter2dPlugin);
        crate::starter_2d::scene(&mut game.world);
        game.update();
        game
    }

    fn named_entity(editor: &mut Editor, name: &str) -> Option<Entity> {
        let world = &mut editor.game_mut().world;
        let named = world.query::<(Entity, &Name)>();
        let found = named.iter().find(|(_, called)| called.0 == name).map(|(entity, _)| entity);
        found
    }

    fn placed(editor: &Editor, entity: Entity) -> Transform {
        *editor.game().world.get::<Transform>(entity).expect("a place")
    }

    /// Where a point of the world is in the picture, in points, for an 800 by 600 picture.
    fn shown_at(editor: &mut Editor, point: Vec3) -> Point {
        let (camera, eye) = editor.eye().expect("a camera");
        let at = scene::in_picture(&camera, eye, point, 800.0 / 600.0).expect("in view");
        Point::new(at.x * 800.0, at.y * 600.0)
    }

    #[test]
    fn a_2d_game_is_looked_over_flat_panned_and_zoomed() {
        let mut editor = Editor::new(game_2d());
        editor.update(Message::Resized(Rect::new(0.0, 0.0, 800.0, 600.0), 1.0));
        let games = named_entity(&mut editor, "Camera").expect("the game's camera");
        let theirs = placed(&editor, games).translation;

        // The scene camera starts flat: orthographic, as tall as the game's, at its x and y,
        // looking down -Z from in front of the plane.
        editor.update(Message::SceneView(true));
        let view = editor.view.as_ref().expect("the scene view");
        let own = view.entity;
        assert!(view.flat);
        let camera = *editor.game().world.get::<Camera>(own).unwrap();
        assert_eq!(camera.orthographic_height, Some(12.0));
        let here = placed(&editor, own);
        assert!((here.translation - Vec3::new(theirs.x, theirs.y, mira::mode::CAMERA_2D_DISTANCE)).length() < 1e-4, "{}", here.translation);
        assert!((here.forward() - Vec3::NEG_Z).length() < 1e-4);

        // The right button held and dragged pans, the scene staying under the pointer: 100
        // points across a 600-point-tall picture of 12 m is 2 m.
        let input = Message::Input;
        editor.update(input(ViewportEvent::Pressed(Point::new(400.0, 300.0), PointerButton::Secondary)));
        editor.update(input(ViewportEvent::Moved(Point::new(500.0, 360.0))));
        let w = KeyEvent { key: Key::Character("w".into()), pressed: true, repeat: false, modifiers: Default::default(), text: None };
        editor.update(input(ViewportEvent::Key(w)));
        editor.fly_on(0.5);
        editor.update(input(ViewportEvent::Released(Point::new(500.0, 360.0), PointerButton::Secondary)));
        let panned = placed(&editor, own);
        let by = panned.translation - here.translation;
        assert!((by - Vec3::new(-2.0, 1.2, 0.0)).length() < 1e-3, "panned by {by}: W flew nothing");
        assert!((panned.forward() - Vec3::NEG_Z).length() < 1e-4, "and nothing turned");
        // The middle button pans too.
        editor.update(input(ViewportEvent::Pressed(Point::new(100.0, 100.0), PointerButton::Middle)));
        editor.update(input(ViewportEvent::Moved(Point::new(70.0, 100.0))));
        editor.update(input(ViewportEvent::Released(Point::new(70.0, 100.0), PointerButton::Middle)));
        assert!((placed(&editor, own).translation.x - panned.translation.x - 0.6).abs() < 1e-3);

        // The wheel zooms, keeping what is under the pointer there.
        editor.game_mut().update();
        let corner = Point::new(200.0, 150.0);
        let world_at = |editor: &mut Editor, at: Point| {
            let (camera, eye) = editor.eye().unwrap();
            let (aspect, at) = editor.place(at);
            scene::on_plane(scene::sight(&camera, eye, at, aspect), 0.0).unwrap()
        };
        let before = world_at(&mut editor, corner);
        editor.update(input(ViewportEvent::Wheel(corner, Point::new(0.0, -100.0))));
        editor.game_mut().update();
        let height = editor.game().world.get::<Camera>(own).unwrap().orthographic_height.unwrap();
        assert!(height < 12.0, "zoomed in to {height}");
        let after = world_at(&mut editor, corner);
        assert!((after - before).length() < 1e-3, "{before} became {after}");
        // As far as it goes, and no further.
        for _ in 0..200 {
            editor.update(input(ViewportEvent::Wheel(corner, Point::new(0.0, -100.0))));
        }
        assert_eq!(editor.game().world.get::<Camera>(own).unwrap().orthographic_height, Some(0.5));
        for _ in 0..400 {
            editor.update(input(ViewportEvent::Wheel(corner, Point::new(0.0, 100.0))));
        }
        assert_eq!(editor.game().world.get::<Camera>(own).unwrap().orthographic_height, Some(500.0));

        // The 2D button puts the scene view in depth, looking the same way at the same place,
        // and back.
        let flat_at = placed(&editor, own).translation;
        editor.update(Message::Flat(false));
        assert!(!editor.view.as_ref().unwrap().flat);
        let deep = *editor.game().world.get::<Camera>(own).unwrap();
        assert_eq!(deep.orthographic_height, None);
        let there = placed(&editor, own);
        assert!((there.forward() - Vec3::NEG_Z).length() < 1e-4);
        assert!((there.translation.truncate() - flat_at.truncate()).length() < 1e-3);
        assert!(there.translation.z > 1.0);
        editor.update(Message::Flat(true));
        assert!(editor.view.as_ref().unwrap().flat);
        assert!(editor.game().world.get::<Camera>(own).unwrap().orthographic_height.is_some());
        let back = placed(&editor, own).translation;
        assert!((back - flat_at).length() < 1e-2, "{back} and {flat_at}");
    }

    #[test]
    fn the_2d_button_follows_the_game_and_flattens_a_3d_view() {
        use mira::prelude::*;
        let mut game = mira::app::App::new();
        game.add_plugins(mira::transform::TransformPlugin).add_plugins(mira::mode::ModePlugin);
        game.world.spawn((Transform::from_xyz(0.0, 5.0, 10.0).looking_at(Vec3::ZERO, Vec3::Y), Camera::default()));
        game.update();
        let mut editor = Editor::new(game);
        editor.update(Message::Resized(Rect::new(0.0, 0.0, 800.0, 600.0), 1.0));
        // In a 3D game it starts in depth.
        assert!(!editor.flat_view());
        editor.update(Message::SceneView(true));
        let own = editor.view.as_ref().unwrap().entity;
        assert!(!editor.view.as_ref().unwrap().flat);
        // Pressed, the view is flat, looking down -Z.
        editor.update(Message::Flat(true));
        assert!(editor.flat_view());
        let camera = *editor.game().world.get::<Camera>(own).unwrap();
        assert!(camera.orthographic_height.is_some());
        assert!((placed(&editor, own).forward() - Vec3::NEG_Z).length() < 1e-4);
        // Shut and opened again, it is as it was left.
        editor.update(Message::SceneView(false));
        editor.update(Message::SceneView(true));
        assert!(editor.view.as_ref().unwrap().flat);
        // Pressed with the scene view shut, it is remembered for when it opens.
        editor.update(Message::SceneView(false));
        editor.update(Message::Flat(false));
        assert!(!editor.flat_view());
    }

    #[test]
    fn a_sprite_is_picked_and_dragged_in_its_own_plane() {
        let mut editor = Editor::new(game_2d());
        editor.update(Message::Resized(Rect::new(0.0, 0.0, 800.0, 600.0), 1.0));
        let player = named_entity(&mut editor, "Player").unwrap();
        let ball = named_entity(&mut editor, "Ball").unwrap();
        let press = |at| Message::Input(ViewportEvent::Pressed(at, PointerButton::Primary));
        let release = |at| Message::Input(ViewportEvent::Released(at, PointerButton::Primary));

        // The ball, a picture of a disc, is picked where it is drawn.
        let at = placed(&editor, ball).translation;
        let pointer = shown_at(&mut editor, at);
        editor.update(press(pointer));
        editor.update(release(pointer));
        assert_eq!(editor.chosen(), Some(ball));

        // The player is taken a little off its middle and dragged: it slides across and up,
        // at its own z, to under the pointer.
        let own = placed(&editor, player).translation;
        let taken = own + Vec3::new(0.2, 0.3, 0.0);
        let pointer = shown_at(&mut editor, taken);
        editor.update(press(pointer));
        assert_eq!(editor.chosen(), Some(player));
        let to = shown_at(&mut editor, Vec3::new(3.2, 1.3, own.z));
        editor.update(Message::Input(ViewportEvent::Moved(to)));
        editor.update(release(to));
        let moved = placed(&editor, player).translation;
        assert!((moved - Vec3::new(3.0, 1.0, own.z)).length() < 0.02, "{moved}");
        assert_eq!(moved.z, own.z, "z is kept as it was");
        assert_eq!(editor.done.len(), 1);
    }

    #[test]
    fn in_2d_things_are_put_in_the_middle_of_the_picture_on_the_plane() {
        let mut editor = Editor::new(game_2d());
        editor.update(Message::Resized(Rect::new(0.0, 0.0, 800.0, 600.0), 1.0));
        let camera = named_entity(&mut editor, "Camera").unwrap();
        let middle = placed(&editor, camera).translation.truncate().extend(0.0);
        for what in [Placed::Cube, Placed::Empty, Placed::Ball] {
            editor.update(Message::Place(what));
            let at = placed(&editor, editor.chosen().unwrap()).translation;
            assert!((at - middle).length() < 1e-3, "{what:?} is at {at}, not {middle}");
        }
        editor.update(Message::PlaceFeature("Circle".to_owned()));
        let circle = editor.chosen().unwrap();
        assert!(editor.game().world.get::<mira::sprite::Sprite>(circle).is_some());
        assert!((placed(&editor, circle).translation - middle).length() < 1e-3);
        // A camera put in a 2D game is a 2D one, not looked through.
        editor.update(Message::Place(Placed::Camera));
        let put = editor.chosen().unwrap();
        let made = *editor.game().world.get::<Camera>(put).unwrap();
        assert!(made.orthographic_height.is_some() && !made.active);
        assert!((placed(&editor, put).translation - middle.with_z(mira::mode::CAMERA_2D_DISTANCE)).length() < 1e-3);

        // Looked at through the scene view, panned away, things go where it looks.
        editor.update(Message::SceneView(true));
        editor.update(Message::Input(ViewportEvent::Pressed(Point::new(400.0, 300.0), PointerButton::Secondary)));
        editor.update(Message::Input(ViewportEvent::Moved(Point::new(300.0, 300.0))));
        editor.game_mut().update();
        editor.update(Message::Place(Placed::Empty));
        let at = placed(&editor, editor.chosen().unwrap()).translation;
        assert!((at - (middle + Vec3::X * 2.0)).length() < 1e-3, "{at}");
    }

    #[test]
    fn the_place_panel_offers_2d_things_first_in_a_2d_game() {
        let mut editor = Editor::new(game_2d());
        let offered = editor.offered();
        assert_eq!(offered[0].0, "2D");
        assert_eq!(offered[0].1, vec!["Sprite".to_owned(), "Circle".to_owned()]);
        assert!(offered[1].1.iter().any(|name| name == "Car"));
        assert!(offered.iter().skip(1).all(|(_, names)| !names.iter().any(|name| name == "Sprite")));
        // In a 3D game they come last.
        mira::mode::set(&mut editor.game_mut().world, GameMode::ThreeD);
        let offered = editor.offered();
        assert_eq!(offered.last().unwrap().0, "2D");
        assert!(offered[0].1.iter().any(|name| name == "Car"));
        assert!(!offered[0].1.iter().any(|name| name == "Circle"));
    }

    #[test]
    fn the_file_menu_makes_a_new_scene_of_either_kind_and_undo_takes_it_back() {
        use mira::prelude::*;
        // The 3D starter's game, with its scene.
        let mut game = mira::app::App::new();
        game.add_plugins(mira::time::TimePlugin)
            .add_plugins(mira::transform::TransformPlugin)
            .init_resource::<ButtonInput<KeyCode>>()
            .init_resource::<ButtonInput<MouseButton>>()
            .init_resource::<Mouse>()
            .init_resource::<AssetServer>()
            .init_resource::<Assets<Mesh>>()
            .init_resource::<Assets<mira::render::Image>>();
        game.add_plugins(mira::mode::ModePlugin)
            .add_plugins(mira::sprite::SpritePlugin)
            .add_plugins(mira::physics::PhysicsPlugin)
            .add_plugins(crate::starter::StarterPlugin)
            .add_plugins(crate::starter_2d::Starter2dPlugin)
            .add_systems(mira::app::Stage::Startup, crate::starter::scene);
        // What the renderer registers, for scenes to keep: cameras, lights, shapes.
        game.register_type::<Camera>()
            .register_type::<mira::render::PointLight>()
            .register_type::<DirectionalLight>()
            .register_type::<Mesh3d>()
            .register_type::<Material>();
        game.update();
        let mut editor = Editor::new(game);
        editor.update(Message::Resized(Rect::new(0.0, 0.0, 800.0, 600.0), 1.0));
        let menus = editor.menus();
        let titles: Vec<&str> = menus.iter().map(|menu| menu.title.as_str()).collect();
        assert_eq!(titles, ["File", "Window", "View"]);
        let entries: Vec<&str> = menus[0].entries.iter().map(|entry| entry.label.as_str()).collect();
        assert_eq!(entries, ["New 2D scene", "New 3D scene"]);
        assert!(matches!(menus[0].entries[0].message, Some(Message::NewScene(GameMode::TwoD))));
        assert!(matches!(menus[0].entries[1].message, Some(Message::NewScene(GameMode::ThreeD))));

        let gun = named_entity(&mut editor, "Gun").expect("the 3D starter's gun");
        editor.update(Message::Chosen(gun));
        editor.update(Message::SceneView(true));
        let walkers = |editor: &mut Editor| editor.game_mut().world.query::<&crate::starter::Walker>().iter().count();
        let hoppers = |editor: &mut Editor| editor.game_mut().world.query::<&crate::starter_2d::Hopper>().iter().count();
        let saved = |editor: &mut Editor| {
            let world = &mut editor.game_mut().world;
            let all: Vec<Entity> = world.query::<Entity>().iter().collect();
            all.into_iter().filter(|entity| !world.has::<NotSaved>(*entity)).count()
        };
        assert_eq!((walkers(&mut editor), hoppers(&mut editor)), (1, 0));
        let before_3d = saved(&mut editor);
        let edits_before = editor.done.len();

        // A new 2D scene: the 2D starter in place of all that was there, in 2D, nothing
        // chosen, and the scene view flat on the new camera.
        editor.update(Message::NewScene(GameMode::TwoD));
        editor.game_mut().update();
        assert!(mira::mode::is_2d(&editor.game().world));
        assert_eq!((walkers(&mut editor), hoppers(&mut editor)), (0, 1));
        assert!(named_entity(&mut editor, "Gun").is_none());
        assert_eq!(editor.chosen(), None);
        let view = editor.view.as_ref().expect("the scene view, still open");
        assert!(view.flat);
        let cameras = view.games.clone();
        let games = named_entity(&mut editor, "Camera").unwrap();
        assert_eq!(cameras, vec![games]);
        assert_eq!(editor.done.len(), edits_before + 1, "one change");
        let made_2d = saved(&mut editor);

        // Taken back, the 3D scene is there again, and the mode with it.
        editor.update(Message::Undo);
        editor.game_mut().update();
        assert!(!mira::mode::is_2d(&editor.game().world));
        assert_eq!((walkers(&mut editor), hoppers(&mut editor)), (1, 0));
        assert_eq!(saved(&mut editor), before_3d);
        let gun = named_entity(&mut editor, "Gun").expect("the gun, back");
        let camera = named_entity(&mut editor, "Camera").unwrap();
        assert_eq!(editor.game().world.get::<Parent>(gun), Some(&Parent(camera)), "under its camera again");
        assert!(!editor.view.as_ref().unwrap().flat);
        // And made again.
        editor.update(Message::Redo);
        editor.game_mut().update();
        assert!(mira::mode::is_2d(&editor.game().world));
        assert_eq!((walkers(&mut editor), hoppers(&mut editor)), (0, 1));
        assert_eq!(saved(&mut editor), made_2d);
        // The ball is still a picture of a disc.
        let ball = named_entity(&mut editor, "Ball").unwrap();
        assert!(editor.game().world.get::<mira::sprite::Sprite>(ball).unwrap().image.is_some());

        // From 2D, a new 3D scene: the 3D starter, in 3D.
        editor.update(Message::NewScene(GameMode::ThreeD));
        editor.game_mut().update();
        assert!(!mira::mode::is_2d(&editor.game().world));
        assert_eq!((walkers(&mut editor), hoppers(&mut editor)), (1, 0));
        assert_eq!(*editor.game().world.resource::<ViewMode>(), ViewMode::Lit);
        editor.update(Message::Undo);
        assert!(mira::mode::is_2d(&editor.game().world));
        assert_eq!(*editor.game().world.resource::<ViewMode>(), ViewMode::Unlit);
    }

    #[test]
    fn a_new_3d_scene_needs_somewhere_to_keep_shapes() {
        let mut editor = Editor::new(game_2d());
        editor.game_mut().world.remove_resource::<AssetServer>();
        let before = editor.game().world.entity_count();
        editor.update(Message::NewScene(GameMode::ThreeD));
        assert_eq!(editor.game().world.entity_count(), before);
        assert!(mira::mode::is_2d(&editor.game().world));
        assert!(editor.told.contains("3D"), "{}", editor.told);
        assert!(editor.done.is_empty());
    }
}
