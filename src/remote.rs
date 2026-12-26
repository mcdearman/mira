//! The debug connection: a running game answers questions and takes orders over a local
//! socket, so it can be inspected and changed from outside while it runs.
//!
//! The protocol is one JSON object per line each way. A request has a `cmd` and its
//! arguments, and optionally an `id` that the answer repeats:
//!
//! ```text
//! {"cmd": "get", "entity": 4294967297, "component": "mira.Transform"}
//! {"ok": {"translation": [0.0, 2.0, 0.0], "rotation": [0.0, 0.0, 0.0, 1.0], "scale": [1.0, 1.0, 1.0]}}
//! ```
//!
//! A request that can't be carried out is answered `{"error": "why"}`. Requests are handled
//! at the start of a frame, between frames of the game, and whether or not it is paused.
//! See `docs/LIVE.md` for the commands.

use std::{
    io::{ErrorKind, Read, Write},
    net::{SocketAddr, TcpListener, TcpStream},
    time::Duration,
};

use crate::{
    app::{App, Stage},
    ecs::{ComponentKey, Entity},
    input::{key_named, InjectedInput, Played},
    live::{FrameStats, History, Live},
    reflect::{json, Scene, Schema, TypeRegistry, Value},
    signal::{Op, Signal, Signals},
    time::Time,
    transform::despawn_recursive,
};

/// The longest request line taken; a client that sends more without a newline is dropped.
const MAX_LINE: usize = 4 * 1024 * 1024;
/// The most answers kept for a client that isn't reading them; past this it is dropped.
const MAX_OUTGOING: usize = 64 * 1024 * 1024;
/// The most frames one `input` command may play over.
const MAX_INPUT_FRAMES: u32 = 36_000;

struct Client {
    stream: TcpStream,
    unread: Vec<u8>,
    /// Answers not yet taken by the client, sent as it reads without holding up the game.
    outgoing: Vec<u8>,
    /// Hung up, broke the protocol, or fell too far behind: dropped once what it is owed is
    /// sent, if it is still reading.
    gone: bool,
    /// Frames since it went, so one that never reads what it is owed is let go in the end.
    gone_for: u32,
    /// What this client last knew, if it asked to be told of changes.
    watching: Option<Known>,
}

/// The state a watching client has been told of, to tell it only what is new.
pub(crate) struct Known {
    failures: usize,
    paused: bool,
    signals: Vec<(String, Signal)>,
    /// The number of the last log line looked at.
    logged: Option<u64>,
    /// Each plugin loaded, and how many times.
    plugins: Vec<(String, u32)>,
    /// Each script that has a problem, and what.
    problems: Vec<(String, String)>,
    /// The number of the last rename in a script that has finished.
    renamed: u64,
}

/// The most log lines told in one go: past that, how many more there were.
const MOST_LINES_TOLD: usize = 64;
/// The most of a log line's text told, in bytes.
const MOST_LINE_TOLD: usize = 16 * 1024;

impl Known {
    pub(crate) fn of(app: &App) -> Self {
        let live = app.world.resource::<Live>();
        Self {
            failures: live.failures().len(),
            paused: live.is_paused(),
            signals: app
                .world
                .get_resource::<Signals>()
                .map_or(Vec::new(), |signals| {
                    signals
                        .graph()
                        .into_iter()
                        .map(|node| (node.name, node.value))
                        .collect()
                }),
            logged: crate::logging::last_number(),
            plugins: app.plugins_loaded().map(|(name, times)| (name.to_owned(), times)).collect(),
            problems: app.script_problems().map(|(script, problem)| (script.display().to_string(), problem.to_owned())).collect(),
            renamed: app.script_renames().last().map_or(0, |renamed| renamed.number),
        }
    }

    /// What has happened since this was last brought up to date, oldest first.
    pub(crate) fn news(&mut self, app: &App) -> Vec<Value> {
        let now = Self::of(app);
        let mut news = Vec::new();
        let event = |kind: &str, mut fields: Vec<(&'static str, Value)>| {
            fields.insert(0, ("event", Value::Text(kind.to_owned())));
            map(fields)
        };
        let live = app.world.resource::<Live>();
        for failure in live.failures().iter().skip(self.failures) {
            news.push(event("failure", vec![("failure", failure_value(failure))]));
        }
        for (name, value) in &now.signals {
            let before = self
                .signals
                .iter()
                .find(|(known, _)| known == name)
                .map(|(_, v)| *v);
            // The same, whatever it is: a number that is no number (NaN) is not news again
            // every frame.
            let same = |a: Signal, b: Signal| match (a, b) {
                (Signal::Number(a), Signal::Number(b)) => a == b || (a.is_nan() && b.is_nan()),
                (a, b) => a == b,
            };
            if !before.is_some_and(|before| same(before, *value)) {
                let value = match value {
                    Signal::Bool(b) => Value::Bool(*b),
                    Signal::Number(n) => Value::Float(*n),
                };
                news.push(event(
                    "signal",
                    vec![("name", Value::Text(name.clone())), ("value", value)],
                ));
            }
        }
        // Warnings and errors logged since, as many as is reasonable at once.
        let since = crate::logging::since(self.logged, now.logged, log::Level::Warn, MOST_LINES_TOLD);
        for line in &since.lines {
            // A line of any length is told up to a point.
            let mut text = line.text.clone();
            if text.len() > MOST_LINE_TOLD {
                let mut end = MOST_LINE_TOLD;
                while !text.is_char_boundary(end) {
                    end -= 1;
                }
                text.truncate(end);
                text.push_str(" [cut short]");
            }
            news.push(event(
                "log",
                vec![
                    ("level", Value::Text(line.level.as_str().to_ascii_lowercase())),
                    ("from", Value::Text(line.from.clone())),
                    ("text", Value::Text(text)),
                    ("number", Value::Int(line.number as i64)),
                ],
            ));
        }
        // Those past the most told at once, and those (of any level) let go from the log
        // before they could be read.
        if since.more > 0 || since.lost > 0 {
            news.push(event(
                "log_skipped",
                vec![("lines", Value::Int(since.more as i64)), ("lost", Value::Int(since.lost.min(i64::MAX as u64) as i64))],
            ));
        }
        // Plugins loaded, loaded again (a script built anew, a library replaced) or let go.
        for (name, times) in &now.plugins {
            match self.plugins.iter().find(|(known, _)| known == name) {
                None => news.push(event("plugin_loaded", vec![("name", Value::Text(name.clone()))])),
                Some((_, before)) if before != times => news.push(event(
                    "plugin_reloaded",
                    vec![("name", Value::Text(name.clone())), ("times", Value::Int(i64::from(*times)))],
                )),
                Some(_) => {}
            }
        }
        for (name, _) in self.plugins.iter().filter(|(known, _)| !now.plugins.iter().any(|(name, _)| name == known)) {
            news.push(event("plugin_unloaded", vec![("name", Value::Text(name.clone()))]));
        }
        // Scripts that won't build or load, and those that do again.
        for (script, problem) in &now.problems {
            if !self.problems.iter().any(|known| known.0 == *script && known.1 == *problem) {
                news.push(event(
                    "script_problem",
                    vec![("script", Value::Text(script.clone())), ("problem", Value::Text(problem.clone()))],
                ));
            }
        }
        for (script, _) in self.problems.iter().filter(|(known, _)| !now.problems.iter().any(|(script, _)| script == known)) {
            news.push(event("script_fixed", vec![("script", Value::Text(script.clone()))]));
        }
        // Renames in scripts finished since: made, or why not; and how many were let go
        // before they could be told (the game keeps the last few).
        let oldest = app.script_renames().next().map_or(0, |renamed| renamed.number);
        if oldest > self.renamed + 1 {
            news.push(event("script_renames_skipped", vec![("renames", Value::Int((oldest - self.renamed - 1).min(i64::MAX as u64) as i64))]));
        }
        for renamed in app.script_renames().filter(|renamed| renamed.number > self.renamed) {
            let mut fields = vec![
                ("script", Value::Text(renamed.script.display().to_string())),
                ("id", Value::Text(renamed.id.clone())),
                ("to", Value::Text(renamed.to.clone())),
            ];
            match &renamed.problem {
                None => news.push(event("script_renamed", fields)),
                Some(problem) => {
                    fields.push(("problem", Value::Text(problem.clone())));
                    news.push(event("script_rename_refused", fields));
                }
            }
        }
        if now.paused != self.paused {
            let frame = app
                .world
                .get_resource::<Time>()
                .map_or(0, Time::frame_count);
            news.push(event(
                if now.paused { "paused" } else { "resumed" },
                vec![("frame", Value::Int(frame as i64))],
            ));
        }
        *self = now;
        news
    }
}

fn failure_value(failure: &crate::live::Failure) -> Value {
    map([
        ("system", Value::Text(failure.system.clone())),
        ("stage", Value::Text(format!("{:?}", failure.stage))),
        ("frame", Value::Int(failure.frame as i64)),
        ("message", Value::Text(failure.message.clone())),
        ("location", Value::Text(failure.location.clone())),
        (
            "stack",
            texts(failure.stack.lines().map(|line| line.trim().to_owned())),
        ),
    ])
}

/// Listens for debuggers. Held by the app; made by [`App::listen_for_debugger`].
pub struct DebugServer {
    listener: TcpListener,
    clients: Vec<Client>,
}

impl DebugServer {
    fn bind(address: &str) -> std::io::Result<Self> {
        let listener = TcpListener::bind(address)?;
        let bound = listener.local_addr()?;
        if !bound.ip().is_loopback() {
            return Err(std::io::Error::new(
                ErrorKind::InvalidInput,
                format!("debuggers are answered on this machine only (a loopback address), not on {bound}"),
            ));
        }
        listener.set_nonblocking(true)?;
        Ok(Self {
            listener,
            clients: Vec::new(),
        })
    }

    /// Takes in new connections and returns the requests that have arrived, each with the
    /// client it came from.
    fn requests(&mut self) -> Vec<(usize, String)> {
        while let Ok((stream, _)) = self.listener.accept() {
            if stream.set_nonblocking(true).is_ok() {
                let _ = stream.set_nodelay(true);
                self.clients.push(Client {
                    stream,
                    unread: Vec::new(),
                    outgoing: Vec::new(),
                    gone: false,
                    gone_for: 0,
                    watching: None,
                });
            }
        }
        let mut requests = Vec::new();
        for (index, client) in self.clients.iter_mut().enumerate() {
            if client.gone {
                continue;
            }
            let mut chunk = [0u8; 4096];
            loop {
                match client.stream.read(&mut chunk) {
                    Ok(0) => {
                        client.gone = true;
                        break;
                    }
                    Ok(count) => {
                        client.unread.extend_from_slice(&chunk[..count]);
                        if client.unread.len() > MAX_LINE + 4096 {
                            break;
                        }
                    }
                    Err(err) if err.kind() == ErrorKind::WouldBlock => break,
                    Err(err) if err.kind() == ErrorKind::Interrupted => {}
                    Err(_) => {
                        client.gone = true;
                        client.outgoing.clear();
                        break;
                    }
                }
            }
            while let Some(end) = client.unread.iter().position(|&byte| byte == b'\n') {
                let line: Vec<u8> = client.unread.drain(..=end).collect();
                let line = String::from_utf8_lossy(&line).trim().to_owned();
                if line.is_empty() {
                    continue;
                }
                // Every request is a JSON object. Anything else (an HTTP request a web page
                // has been made to send here, say) ends the connection before any line after
                // it, such as a request's body, is carried out.
                if !line.starts_with('{') {
                    client.outgoing.extend_from_slice(b"{\"error\": \"a request is a JSON object on one line\"}\n");
                    client.gone = true;
                    break;
                }
                requests.push((index, line));
            }
            if client.gone {
                client.unread.clear();
            } else if client.unread.len() > MAX_LINE {
                client.gone = true;
                client.unread.clear();
            }
        }
        requests
    }

    fn answer(&mut self, client: usize, line: &str) {
        let Some(client) = self.clients.get_mut(client) else {
            return;
        };
        client.outgoing.extend_from_slice(line.as_bytes());
        client.outgoing.push(b'\n');
        if client.outgoing.len() > MAX_OUTGOING {
            // It isn't reading what it asked for; the game won't keep it all.
            client.outgoing.clear();
            client.gone = true;
        }
    }

    /// Sends each client what it can take now, never waiting for one that is slow to read.
    fn flush(&mut self) {
        for client in &mut self.clients {
            while !client.outgoing.is_empty() {
                match client.stream.write(&client.outgoing) {
                    Ok(0) => break,
                    Ok(count) => {
                        client.outgoing.drain(..count);
                    }
                    Err(err) if err.kind() == ErrorKind::Interrupted => {}
                    Err(err) if err.kind() == ErrorKind::WouldBlock => break,
                    Err(_) => {
                        client.outgoing.clear();
                        client.gone = true;
                    }
                }
            }
        }
    }

    fn drop_closed(&mut self) {
        self.flush();
        self.clients.retain_mut(|client| {
            if client.gone {
                client.gone_for += 1;
                if client.outgoing.is_empty() || client.gone_for > 600 {
                    let _ = client.stream.shutdown(std::net::Shutdown::Both);
                }
                // What it is owed goes first, if it is still taking it.
                return !client.outgoing.is_empty() && client.gone_for <= 600;
            }
            let mut probe = [0u8; 1];
            !matches!(client.stream.peek(&mut probe), Ok(0))
        });
    }
}

type Answer = Result<Value, String>;

fn text<'a>(request: &'a Value, key: &str) -> Result<&'a str, String> {
    match request.field(key) {
        Some(Value::Text(text)) => Ok(text),
        Some(_) => Err(format!("`{key}` must be text")),
        None => Err(format!("this command needs `{key}`")),
    }
}

fn number(request: &Value, key: &str) -> Result<f64, String> {
    request
        .field(key)
        .ok_or_else(|| format!("this command needs `{key}`"))?
        .as_f64()
        .ok_or_else(|| format!("`{key}` must be a number"))
}

fn entity(app: &App, request: &Value) -> Result<Entity, String> {
    let bits = match request.field("entity") {
        Some(Value::Int(bits)) => *bits as u64,
        Some(Value::Entity(bits)) => *bits,
        Some(_) => return Err("`entity` must be an entity's number".to_owned()),
        None => return Err("this command needs `entity`".to_owned()),
    };
    let entity = Entity::from_bits(bits);
    if app.world.contains_entity(entity) {
        Ok(entity)
    } else {
        Err(format!("there is no entity {bits}"))
    }
}

/// Loads the assets a value names and puts their handles where the names were, as loading
/// a scene does: so a texture or a mesh can be given by name from outside.
fn load_assets(world: &mut crate::ecs::World, value: &Value) -> Result<Value, String> {
    let mut value = value.clone();
    let mut failed = None;
    value.for_each_asset(&mut |asset| {
        let Value::Asset { kind, name } = &*asset else {
            return;
        };
        match crate::asset_server::AssetServer::resolve(world, kind, name) {
            Ok(id) => *asset = Value::Int(id as i64),
            Err(err) => failed = Some(format!("the asset `{name}`: {err:#}")),
        }
    });
    failed.map_or(Ok(value), Err)
}

/// The most of a skeleton's bones named in an answer about how a recording plays on it.
const MOST_BONES_TOLD: usize = 64;

/// A motion recording (a `.bvh`, or a model file's clips) played: on a character, retargeted
/// to its skeleton (`onto`), or on its own as an animated rig, a new entity.
fn import_animation(app: &mut App, request: &Value) -> Answer {
    use crate::{asset_server::{AssetServer, Model}, render::{retarget::{followed, BoneMatch}, AnimationGraph, GltfScene, Playing}, transform::{Name, Transform}};
    let file = text(request, "file")?.to_owned();
    let server = app.world.get_resource::<AssetServer>().ok_or("this game has no asset server")?;
    // Read now, to say what it holds; the asset server reads it again as a model's file.
    let (skeleton, clips) = GltfScene::import(server.path(&file)).map_err(|err| format!("{err:#}"))?.motion();
    let first = clips.first().ok_or_else(|| format!("`{file}` has no clips"))?.name.clone();
    let play = !matches!(request.field("play"), Some(Value::Bool(false)));
    let told_clips = Value::List(
        clips.iter().map(|clip| map([("name", Value::Text(clip.name.clone())), ("duration", Value::Float(clip.duration as f64))])).collect(),
    );
    let bones: Vec<BoneMatch> = match request.field("bones") {
        None => Vec::new(),
        Some(Value::List(pairs)) => pairs
            .iter()
            .map(|pair| match pair {
                Value::Map(_) => match (pair.field("from"), pair.field("to")) {
                    (Some(Value::Text(from)), Some(Value::Text(to))) => Ok(BoneMatch::new(from.clone(), to.clone())),
                    _ => Err("each of `bones` is {\"from\": a bone of the recording, \"to\": a bone of the model}".to_owned()),
                },
                _ => Err("each of `bones` is {\"from\": a bone of the recording, \"to\": a bone of the model}".to_owned()),
            })
            .collect::<Result<_, _>>()?,
        Some(_) => return Err("`bones` is a list of {\"from\", \"to\"}".to_owned()),
    };

    let Some(onto) = request.field("onto") else {
        // On its own: a new entity playing it, its figure drawn, standing where it is put and
        // as tall as asked.
        if !bones.is_empty() {
            return Err("`bones` is for playing a recording on a model (`onto`)".to_owned());
        }
        let at = match request.field("at") {
            Some(Value::List(xyz)) if xyz.len() == 3 => {
                let n = |i: usize| xyz[i].as_f64().map(|n| n as f32).ok_or("`at` is three numbers");
                glam::Vec3::new(n(0)?, n(1)?, n(2)?)
            }
            None => glam::Vec3::ZERO,
            Some(_) => return Err("`at` is three numbers".to_owned()),
        };
        let globals = skeleton.globals(&skeleton.rest);
        let (low, high) = globals.iter().fold((f32::MAX, f32::MIN), |(low, high), joint| (low.min(joint.w_axis.y), high.max(joint.w_axis.y)));
        let tall = if high > low { high - low } else { 0.0 };
        let height = match request.field("height") {
            Some(value) => {
                let height = value.as_f64().filter(|h| h.is_finite() && *h > 0.0).ok_or("`height` is a number above 0")? as f32;
                Some(height)
            }
            // Recordings of people are mostly in centimetres or inches: one taller than three
            // units is shown as tall as a person.
            None => (tall > 3.0).then_some(1.75),
        };
        let scale = match height {
            Some(height) if tall > 0.0 => height / tall,
            _ => 1.0,
        };
        let stem = std::path::Path::new(&file).file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_else(|| file.clone());
        let mut transform = Transform::from_translation(at);
        transform.scale = glam::Vec3::splat(scale);
        let entity = app.world.spawn((transform, Name(format!("{stem} rig")), Model::new(file.clone())));
        if play {
            app.world.insert(entity, Playing::new(first.clone()));
        }
        return Ok(map([
            ("entity", Value::Int(entity.to_bits() as i64)),
            ("clips", told_clips),
            ("bones", Value::Int(skeleton.names.len() as i64)),
            ("height", Value::Float((tall * scale) as f64)),
            ("scale", Value::Float(scale as f64)),
            ("playing", if play { Value::Text(first) } else { Value::Null }),
        ]));
    };

    // On a character: its model plays the file's clips too, made for its skeleton.
    let bits = match onto {
        Value::Int(bits) => *bits as u64,
        Value::Entity(bits) => *bits,
        _ => return Err("`onto` must be an entity's number".to_owned()),
    };
    let character = crate::ecs::Entity::from_bits(bits);
    let mut model = app.world.get::<Model>(character).cloned().ok_or_else(|| format!("entity {bits} has no model to play it on"))?;
    if model.name == file {
        return Err(format!("entity {bits}'s model is `{file}` itself"));
    }
    if !model.animations.contains(&file) {
        model.animations.push(file.clone());
    }
    model.bones.extend(bones.iter().cloned());
    // How it plays on the model's skeleton, if the model has been read.
    let scene = app.world.resource::<AssetServer>().model(&model.name);
    let how = match scene.as_ref().and_then(|scene| scene.skeleton.clone()) {
        Some(theirs) => {
            let follows = followed(&skeleton, &theirs, &model.bones);
            let named = |follows_one: bool| {
                texts(
                    follows
                        .iter()
                        .enumerate()
                        .filter(|(_, from)| from.is_some() == follows_one)
                        .take(MOST_BONES_TOLD)
                        .map(|(bone, _)| theirs.names[bone].clone()),
                )
            };
            let moved = follows.iter().filter(|from| from.is_some()).count();
            let own = scene.as_ref().is_some_and(|scene| scene.clips.iter().any(|clip| clip.name == first));
            map([
                ("moved", Value::Int(moved as i64)),
                ("resting", Value::Int((follows.len() - moved) as i64)),
                ("bones_moved", named(true)),
                ("bones_resting", named(false)),
                ("recording_bones", texts(skeleton.names.iter().take(MOST_BONES_TOLD).cloned())),
                // A clip of the model's own by that name is the one played by it.
                ("hidden_by_own_clip", Value::Bool(own)),
            ])
        }
        None if scene.is_some() => return Err(format!("entity {bits}'s model `{}` has no skeleton to play it on", model.name)),
        None => map([("loading", Value::Bool(true))]),
    };
    app.world.insert(character, model);
    // A character with an animation graph plays what the graph says: the clip is its to use.
    let graph = app.world.get::<AnimationGraph>(character).is_some();
    if play && !graph {
        app.world.insert(character, Playing::new(first.clone()));
    }
    Ok(map([
        ("entity", Value::Int(bits as i64)),
        ("clips", told_clips),
        ("retargeted", how),
        ("playing", if play && !graph { Value::Text(first) } else { Value::Null }),
        ("graph", Value::Bool(graph)),
    ]))
}

/// A character's motion, as the game plays it, recorded to a `.bvh` file in the asset folder:
/// begun now, written when its seconds have played.
fn record_animation(app: &mut App, request: &Value) -> Answer {
    use crate::render::{Animator, MotionRecording};
    let entity = entity(app, request)?;
    let bits = entity.to_bits();
    if app.world.get::<Animator>(entity).is_none() {
        return Err(format!("entity {bits} has no animator to record: a model with a skeleton, once it has been read"));
    }
    if app.world.get::<MotionRecording>(entity).is_some_and(|recording| !recording.done) {
        return Err(format!("entity {bits} is being recorded already"));
    }
    let file = match request.field("file") {
        Some(Value::Text(file)) => file.clone(),
        Some(_) => return Err("`file` must be text".to_owned()),
        // Named for the entity.
        None => {
            let name: String = app
                .world
                .get::<crate::transform::Name>(entity)
                .map(|name| name.0.chars().map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '_' }).collect())
                .filter(|name: &String| !name.is_empty())
                .unwrap_or_else(|| format!("entity-{bits}"));
            format!("recordings/{name}.bvh")
        }
    };
    let positive = |key: &str, default: f32| match request.field(key) {
        None => Ok(default),
        Some(value) => value.as_f64().map(|n| n as f32).ok_or(format!("`{key}` must be a number")),
    };
    let recording = MotionRecording {
        file: file.clone(),
        seconds: positive("seconds", 5.0)?,
        fps: positive("fps", 30.0)?,
        replace: matches!(request.field("replace"), Some(Value::Bool(true))),
        ..Default::default()
    };
    if let Some(why) = recording.refused() {
        return Err(why);
    }
    let there = app.world.get_resource::<crate::asset_server::AssetServer>().ok_or("this game has no asset folder to write to")?.path(&file).exists();
    if there && !recording.replace {
        return Err(format!("`{file}` is there already (ask with `replace` to write over it)"));
    }
    let frames = recording.wanted();
    let (seconds, fps) = (recording.seconds, recording.fps);
    app.world.insert(entity, recording);
    Ok(map([
        ("entity", Value::Int(bits as i64)),
        ("file", Value::Text(file)),
        ("seconds", Value::Float(seconds as f64)),
        ("fps", Value::Float(fps as f64)),
        ("frames", Value::Int(frames as i64)),
    ]))
}

fn map(fields: impl IntoIterator<Item = (&'static str, Value)>) -> Value {
    Value::Map(
        fields
            .into_iter()
            .map(|(key, value)| (key.to_owned(), value))
            .collect(),
    )
}

fn texts(items: impl IntoIterator<Item = String>) -> Value {
    Value::List(items.into_iter().map(Value::Text).collect())
}

fn signal_of(value: &Value) -> Result<Signal, String> {
    match value {
        Value::Bool(b) => Ok(Signal::Bool(*b)),
        Value::Int(_) | Value::Float(_) => Ok(Signal::Number(value.as_f64().unwrap_or(0.0))),
        _ => Err("a signal's value is true, false or a number".to_owned()),
    }
}

fn op_of(request: &Value) -> Result<Op, String> {
    let value = request.field("value").map(signal_of).transpose()?;
    let seconds = request.field("seconds").and_then(Value::as_f64);
    Op::named(text(request, "op")?, value, seconds)
}

const STAGES: [Stage; 13] = [
    Stage::PreStartup,
    Stage::Startup,
    Stage::First,
    Stage::PreUpdate,
    Stage::FixedFirst,
    Stage::FixedUpdate,
    Stage::FixedLast,
    Stage::Update,
    Stage::PostUpdate,
    Stage::Last,
    Stage::Extract,
    Stage::Prepare,
    Stage::Render,
];

fn with_registry<R>(
    app: &mut App,
    body: impl FnOnce(&mut crate::ecs::World, &TypeRegistry) -> R,
) -> R {
    app.world
        .resource_scope(|world, registry: &mut TypeRegistry| body(world, registry))
}

/// A type's shape as plain data: what an agent or an inspector needs to know to write a
/// value of it.
pub fn schema_value(schema: &Schema) -> Value {
    let fields = |fields: &[(&'static str, Schema)]| {
        Value::Map(
            fields
                .iter()
                .map(|(name, schema)| ((*name).to_owned(), schema_value(schema)))
                .collect(),
        )
    };
    let of = |kind: &str, rest: Vec<(&'static str, Value)>| {
        let mut entries = vec![("type".to_owned(), Value::Text(kind.to_owned()))];
        entries.extend(rest.into_iter().map(|(key, value)| (key.to_owned(), value)));
        Value::Map(entries)
    };
    match schema {
        Schema::Any => Value::Text("any".to_owned()),
        Schema::Unit => Value::Text("nothing".to_owned()),
        Schema::Bool => Value::Text("bool".to_owned()),
        Schema::Int => Value::Text("integer".to_owned()),
        Schema::Float => Value::Text("number".to_owned()),
        Schema::Text => Value::Text("text".to_owned()),
        Schema::Entity => Value::Text("entity".to_owned()),
        Schema::List(item) => of("list", vec![("of", schema_value(item))]),
        Schema::Array(item, count) => of(
            "array",
            vec![
                ("of", schema_value(item)),
                ("length", Value::Int(*count as i64)),
            ],
        ),
        Schema::Optional(item) => of("optional", vec![("of", schema_value(item))]),
        Schema::Tuple(items) => of(
            "tuple",
            vec![("of", Value::List(items.iter().map(schema_value).collect()))],
        ),
        Schema::Fields(named) => fields(named),
        Schema::Struct { name, fields } => of(
            "struct",
            vec![
                ("name", Value::Text((*name).to_owned())),
                ("fields", schema_value(fields)),
            ],
        ),
        Schema::Enum { name, variants } => of(
            "enum",
            vec![
                ("name", Value::Text((*name).to_owned())),
                ("variants", fields(variants)),
            ],
        ),
    }
}

/// The scene in words: where the camera is, and what there is, nearest first, with where on
/// the screen each thing appears, how big each thing drawn is, and what hides it. For when a
/// picture is more than is needed, or there is no window to take one of.
fn describe(app: &mut App, limit: usize) -> String {
    use crate::{
        render::{Camera, Mesh, Mesh3d},
        transform::GlobalTransform,
        window::Window,
    };
    use std::fmt::Write;

    let mut out = String::new();
    let time = app.world.get_resource::<Time>();
    let frame = time.map_or(0, Time::frame_count);
    let paused = app.world.resource::<Live>().is_paused();
    let _ = writeln!(
        out,
        "frame {frame}, {}, {} entities",
        if paused { "paused" } else { "running" },
        app.world.entity_count()
    );

    let aspect = app
        .world
        .get_resource::<Window>()
        .map(|window| window.size())
        .filter(|size| size.y > 0)
        .map_or(16.0 / 9.0, |size| size.x as f32 / size.y as f32);
    let camera = app
        .world
        .query::<(Entity, &Camera, &GlobalTransform)>()
        .iter()
        .find(|(_, camera, _)| camera.active)
        .map(|(entity, camera, at)| (entity, camera.projection(aspect) * at.0.inverse(), *at));
    let eye = match &camera {
        Some((entity, _, at)) => {
            let (p, f) = (at.translation(), at.forward());
            let _ = writeln!(
                out,
                "camera #{} at ({:.1}, {:.1}, {:.1}) looking along ({:.2}, {:.2}, {:.2})",
                entity.to_bits(),
                p.x,
                p.y,
                p.z,
                f.x,
                f.y,
                f.z
            );
            Some(p)
        }
        None => {
            let _ = writeln!(out, "no active camera; distances are from the origin");
            None
        }
    };

    // Each placed entity: where it is, and, for one drawn, the box it fills in the world.
    let placed: Vec<(Entity, glam::Vec3, Option<Box3>)> = {
        let found: Vec<(Entity, glam::Mat4, Option<crate::assets::Handle<Mesh>>)> =
            app.world.query::<(Entity, &GlobalTransform, Option<&Mesh3d>)>().iter().map(|(entity, at, mesh)| (entity, at.0, mesh.map(|mesh| mesh.0))).collect();
        let meshes = app.world.get_resource::<crate::assets::Assets<Mesh>>();
        let mut bounds: std::collections::HashMap<crate::assets::Handle<Mesh>, Option<Box3>> = Default::default();
        found
            .into_iter()
            .map(|(entity, at, mesh)| {
                let local = mesh.and_then(|mesh| *bounds.entry(mesh).or_insert_with(|| meshes.and_then(|meshes| meshes.get(mesh)).and_then(mesh_bounds)));
                (entity, at.w_axis.truncate(), local.and_then(|local| world_box(local, &at)))
            })
            .collect()
    };
    // What hides what: a drawn thing on screen is hidden behind another drawn thing whose box
    // the lines from the camera to its middle and to (near) each of its corners all go into
    // before they come to its own box: in front of all of it, not of its middle only (a cup on
    // a table hides none of the table), and not one that only overlaps it. Of those, the
    // nearest. A box the camera is in (a room, a sky) hides nothing. Worked out only so far:
    // past a bound of work, the rest are not looked at, and that is said.
    let boxes: Vec<(Entity, glam::Vec3, glam::Vec3)> = placed
        .iter()
        .filter_map(|(entity, _, bounds)| bounds.map(|(low, high)| (*entity, low, high)))
        .filter(|(_, low, high)| eye.is_none_or(|eye| !(eye.cmpge(*low).all() && eye.cmple(*high).all())))
        .collect();
    let mut work_left = MOST_HIDING_WORK;
    let mut hidden_by = |entity: Entity, (low, high): Box3| -> Option<Entity> {
        let eye = eye?;
        let middle = (low + high) / 2.0;
        // Its middle, and its corners drawn a little in (so that a line grazing an edge
        // isn't taken for one into it).
        let corners = (0..8).map(|i| glam::Vec3::new(if i & 1 == 0 { low.x } else { high.x }, if i & 2 == 0 { low.y } else { high.y }, if i & 4 == 0 { low.z } else { high.z }));
        let points: Vec<glam::Vec3> = std::iter::once(middle).chain(corners.map(|corner| middle.lerp(corner, 0.9))).collect();
        let rays: Vec<(glam::Vec3, f32)> = points
            .iter()
            .map(|point| (*point - eye).normalize_or_zero())
            .filter(|toward| *toward != glam::Vec3::ZERO)
            .map(|toward| (toward, ray_into_box(eye, toward, low, high).unwrap_or(0.0)))
            .collect();
        if rays.is_empty() {
            return None;
        }
        let mut nearest: Option<(Entity, f32)> = None;
        for (other, other_low, other_high) in boxes.iter().filter(|(other, ..)| *other != entity) {
            if work_left == 0 {
                return None;
            }
            work_left -= 1;
            // Into it before its own box, on every line.
            let entered: Option<f32> = rays.iter().try_fold(f32::INFINITY, |first, (toward, own)| {
                let at = ray_into_box(eye, *toward, *other_low, *other_high).filter(|at| *at < *own - 1e-4)?;
                Some(first.min(at))
            });
            if let Some(at) = entered {
                if nearest.is_none_or(|(_, was)| at < was) {
                    nearest = Some((*other, at));
                }
            }
        }
        nearest.map(|(other, _)| other)
    };
    let mut lines: Vec<(u8, f32, String)> = Vec::new();
    let mut hidden_count = 0;
    let registry = app.world.resource::<TypeRegistry>();
    let server = app.world.get_resource::<crate::asset_server::AssetServer>();
    for (entity, position, bounds) in placed {
        if camera
            .as_ref()
            .is_some_and(|(camera, ..)| *camera == entity)
        {
            continue;
        }
        let distance = position.distance(eye.unwrap_or(glam::Vec3::ZERO));
        let (seen, place) = match &camera {
            Some((_, view_projection, _)) => {
                let clip = *view_projection * position.extend(1.0);
                let (x, y) = (clip.x / clip.w, clip.y / clip.w);
                if clip.w <= 0.0 {
                    (false, "behind the camera".to_owned())
                } else if x.abs() > 1.0 || y.abs() > 1.0 {
                    let side = if x < -1.0 {
                        "to the left"
                    } else if x > 1.0 {
                        "to the right"
                    } else if y > 1.0 {
                        "above"
                    } else {
                        "below"
                    };
                    (false, format!("out of view {side}"))
                } else {
                    let across = if x < -0.33 {
                        "left"
                    } else if x > 0.33 {
                        "right"
                    } else {
                        "centre"
                    };
                    let up = if y > 0.33 {
                        "top"
                    } else if y < -0.33 {
                        "bottom"
                    } else {
                        "middle"
                    };
                    (true, format!("on screen, {up} {across}"))
                }
            }
            None => (false, "not drawn".to_owned()),
        };
        // Drawn and on screen, but behind something else drawn: said so, and told after those
        // that can be seen.
        let hidden = match (seen, bounds) {
            (true, Some(bounds)) => hidden_by(entity, bounds),
            _ => None,
        };
        let place = match hidden {
            Some(other) => {
                hidden_count += 1;
                format!("{place}, hidden behind #{}", other.to_bits())
            }
            None => place,
        };
        let size = bounds.map_or(String::new(), |(low, high)| {
            let size = high - low;
            format!(", size {:.1}×{:.1}×{:.1}", size.x, size.y, size.z)
        });
        // What it is made of: what is worked out from that (where it is in the world) is not.
        let mut made_of: Vec<String> = registry
            .saved()
            .filter(|component| (component.get)(&app.world, entity).is_some())
            .map(|component| component.name.trim_start_matches("mira.").to_owned())
            .filter(|name| name != "Transform")
            .collect();
        let mesh = app
            .world
            .get::<Mesh3d>(entity)
            .and_then(|mesh| server?.name_of::<Mesh>(mesh.0));
        if let (Some(mesh), Some(slot)) = (mesh, made_of.iter_mut().find(|name| *name == "Mesh3d"))
        {
            *slot = format!("Mesh3d {mesh}");
        }
        // Seen first, then hidden on screen, then the rest.
        let rank = match (seen, hidden) {
            (true, None) => 0,
            (true, Some(_)) => 1,
            (false, _) => 2,
        };
        lines.push((
            rank,
            distance,
            format!(
                "#{} at ({:.1}, {:.1}, {:.1}){size}, {distance:.1} away, {place}: {}",
                entity.to_bits(),
                position.x,
                position.y,
                position.z,
                if made_of.is_empty() {
                    "nothing registered".to_owned()
                } else {
                    made_of.join(", ")
                }
            ),
        ));
    }
    // What can be seen first, then what is hidden on screen, then the rest; nearest first.
    let on_screen = lines.iter().filter(|line| line.0 < 2).count();
    lines.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
    let total = lines.len();
    match hidden_count {
        0 => {
            let _ = writeln!(out, "{total} placed entities, {on_screen} on screen");
        }
        hidden => {
            let _ = writeln!(out, "{total} placed entities, {on_screen} on screen, {hidden} of them hidden behind others");
        }
    }
    if work_left == 0 {
        let _ = writeln!(out, "(what hides what was worked out only so far: there are too many things drawn)");
    }
    for (_, _, line) in lines.iter().take(limit) {
        let _ = writeln!(out, "{line}");
    }
    if total > limit {
        let _ = writeln!(
            out,
            "… and {} more (raise `limit` to list them)",
            total - limit
        );
    }
    out
}

/// The most boxes looked at, all told, in working out what hides what in one `describe`.
const MOST_HIDING_WORK: usize = 200_000;

/// A box lined up with the axes: its lowest corner and its highest.
type Box3 = (glam::Vec3, glam::Vec3);

/// The box a mesh fills in its own space, if it has any points that are numbers.
fn mesh_bounds(mesh: &crate::render::Mesh) -> Option<Box3> {
    let mut points = mesh.vertices.iter().map(|vertex| glam::Vec3::from(vertex.position)).filter(|point| point.is_finite());
    let first = points.next()?;
    Some(points.fold((first, first), |(low, high), point| (low.min(point), high.max(point))))
}

/// The box (lined up with the world) that a box in an entity's own space fills, placed by
/// `at`; none where that is no number.
fn world_box((low, high): Box3, at: &glam::Mat4) -> Option<Box3> {
    let corners = (0..8).map(|i| glam::Vec3::new(if i & 1 == 0 { low.x } else { high.x }, if i & 2 == 0 { low.y } else { high.y }, if i & 4 == 0 { low.z } else { high.z }));
    let mut placed = corners.map(|corner| at.transform_point3(corner));
    let first = placed.next()?;
    let (low, high) = placed.fold((first, first), |(low, high), point| (low.min(point), high.max(point)));
    (low.is_finite() && high.is_finite()).then_some((low, high))
}

/// How far along a ray from `from` going `toward` (of length one) it first enters a box, if
/// it does ahead of `from`.
fn ray_into_box(from: glam::Vec3, toward: glam::Vec3, low: glam::Vec3, high: glam::Vec3) -> Option<f32> {
    let (mut near, mut far) = (0.0_f32, f32::INFINITY);
    for axis in 0..3 {
        let (start, way) = (from[axis], toward[axis]);
        if way.abs() < 1e-9 {
            if start < low[axis] || start > high[axis] {
                return None;
            }
            continue;
        }
        let (a, b) = ((low[axis] - start) / way, (high[axis] - start) / way);
        near = near.max(a.min(b));
        far = far.min(a.max(b));
        if near > far {
            return None;
        }
    }
    Some(near)
}

/// Plays a key or button going down, coming up, or both a few frames apart.
fn play_button(
    injected: &mut InjectedInput,
    action: &str,
    frames: u32,
    played: impl Fn(bool) -> Played,
) -> Result<(), String> {
    match action {
        "press" => injected.play(played(true)),
        "release" => injected.play(played(false)),
        "tap" => {
            injected.play(played(true));
            injected.play_after(frames, played(false));
        }
        other => {
            return Err(format!(
                "there is no action `{other}`; use press, release or tap"
            ))
        }
    }
    Ok(())
}

/// Where a request says to put something: the origin, unless `at` says.
fn placed_at(request: &Value) -> Result<glam::Vec3, String> {
    match request.field("at") {
        Some(Value::List(xyz)) if xyz.len() == 3 => {
            let n = |i: usize| xyz[i].as_f64().map(|n| n as f32).ok_or("`at` is three numbers");
            Ok(glam::Vec3::new(n(0)?, n(1)?, n(2)?))
        }
        None => Ok(glam::Vec3::ZERO),
        Some(_) => Err("`at` is three numbers".to_owned()),
    }
}

/// Carries out one request.
fn handle(app: &mut App, request: &Value) -> Answer {
    let done = Ok(Value::Bool(true));
    match text(request, "cmd")? {
        "actors" | "actor_beat" | "actor_note" | "take" => {
            crate::actor::command(app, text(request, "cmd")?, request).unwrap_or_else(|| Err("not an actor's command".to_owned()))
        }
        "status" => {
            let live = app.world.resource::<Live>();
            let (paused, failures) = (live.is_paused(), live.failures().len());
            let (stepping, reached) = (live.steps_left(), live.reached());
            let time = app.world.get_resource::<Time>();
            Ok(map([
                (
                    "frame",
                    Value::Int(time.map_or(0, Time::frame_count) as i64),
                ),
                (
                    "seconds",
                    Value::Float(time.map_or(0.0, |t| t.elapsed().as_secs_f64())),
                ),
                (
                    "time_scale",
                    Value::Float(time.map_or(1.0, |t| t.scale() as f64)),
                ),
                ("paused", Value::Bool(paused)),
                ("stepping", Value::Int(stepping as i64)),
                ("reached", Value::Bool(reached)),
                ("failures", Value::Int(failures as i64)),
                ("entities", Value::Int(app.world.entity_count() as i64)),
                (
                    "instances",
                    app.world
                        .get_resource::<crate::render::MeshRenderer>()
                        .map_or(Value::Null, |renderer| Value::Int(renderer.instance_count() as i64)),
                ),
            ]))
        }
        "quit" => {
            // The same event a game sends itself to stop: the loop ends after this frame.
            match app
                .world
                .get_resource_mut::<crate::ecs::Events<crate::app::AppExit>>()
            {
                Some(events) => {
                    events.send(crate::app::AppExit);
                    done
                }
                None => Err("this game has no way to be told to stop".to_owned()),
            }
        }
        "pause" => {
            app.world.resource_mut::<Live>().pause();
            done
        }
        "resume" => {
            app.world.resource_mut::<Live>().resume();
            done
        }
        "step" => {
            let frames = request
                .field("frames")
                .and_then(Value::as_f64)
                .unwrap_or(1.0);
            app.world
                .resource_mut::<Live>()
                .step_frames(frames.max(1.0) as u32);
            done
        }
        "run_until" => {
            let signal = text(request, "signal")?;
            if app.world.resource::<Signals>().get(signal).is_none() {
                return Err(format!("there is no signal `{signal}`"));
            }
            let frames = request
                .field("max_frames")
                .and_then(Value::as_f64)
                .unwrap_or(600.0);
            app.world
                .resource_mut::<Live>()
                .step_until(signal, frames.max(1.0) as u32);
            done
        }
        "input" => {
            let injected = app
                .world
                .get_resource_mut::<InjectedInput>()
                .ok_or("this game takes no input")?;
            let frames = request
                .field("frames")
                .and_then(Value::as_f64)
                .unwrap_or(1.0)
                .clamp(1.0, f64::from(MAX_INPUT_FRAMES)) as u32;
            let action = match request.field("action") {
                Some(Value::Text(action)) => action.as_str(),
                None => "tap",
                Some(_) => return Err("`action` is press, release or tap".to_owned()),
            };
            let mut played = 0;
            let pair = |key: &str| match request.field(key) {
                Some(Value::List(pair)) if pair.len() == 2 => {
                    match (pair[0].as_f64(), pair[1].as_f64()) {
                        (Some(x), Some(y)) => Ok(Some(glam::Vec2::new(x as f32, y as f32))),
                        _ => Err(format!("`{key}` is two numbers")),
                    }
                }
                Some(_) => Err(format!("`{key}` is two numbers")),
                None => Ok(None),
            };
            // Where the pointer is comes before what its buttons do there.
            if let Some(position) = pair("mouse_position")? {
                injected.play(Played::Cursor(position));
                played += 1;
            }
            if let Some(Value::Text(name)) = request.field("key") {
                let key = key_named(name).ok_or_else(|| {
                    format!("there is no key `{name}`; keys are named like KeyW, Space, ArrowLeft, Digit1, ShiftLeft")
                })?;
                play_button(injected, action, frames, |down| Played::Key(key, down))?;
                played += 1;
            }
            if let Some(Value::Text(name)) = request.field("mouse_button") {
                let button = match name.to_ascii_lowercase().as_str() {
                    "left" => crate::input::MouseButton::Left,
                    "right" => crate::input::MouseButton::Right,
                    "middle" => crate::input::MouseButton::Middle,
                    _ => {
                        return Err(format!(
                            "there is no mouse button `{name}`; use left, right or middle"
                        ))
                    }
                };
                play_button(injected, action, frames, |down| {
                    Played::Button(button, down)
                })?;
                played += 1;
            }
            if let Some(motion) = pair("mouse_motion")? {
                injected.play(Played::Motion(motion));
                played += 1;
            }
            if let Some(lines) = pair("mouse_scroll")? {
                injected.play(Played::Scroll(lines));
                played += 1;
            }
            if let Some(Value::Text(text)) = request.field("text") {
                injected.type_text(text.clone());
                played += 1;
            }
            // A controller's button, pressed as a key is, and a stick or trigger put somewhere.
            if let Some(Value::Text(name)) = request.field("pad_button") {
                let button = crate::gamepad::PadButton::named(&format!("Pad{name}"))
                    .or_else(|| crate::gamepad::PadButton::named(name))
                    .ok_or_else(|| format!("there is no controller button `{name}`; they are named like South, LeftBumper, Start, Up"))?;
                play_button(injected, action, frames, |down| Played::PadButton(button, down))?;
                played += 1;
            }
            if let Some(Value::Text(name)) = request.field("pad_axis") {
                let axis = crate::gamepad::PadAxis::named(&format!("Pad{name}"))
                    .or_else(|| crate::gamepad::PadAxis::named(name))
                    .ok_or_else(|| format!("there is no controller axis `{name}`; they are LeftX, LeftY, RightX, RightY, LeftPull and RightPull"))?;
                injected.play(Played::PadAxis(axis, number(request, "value")? as f32));
                played += 1;
            }
            // A finger: down at one place, drawn to another over the frames, and lifted.
            if let Some(from) = pair("touch")? {
                let to = pair("touch_to")?.unwrap_or(from);
                injected.swipe(from, to, frames);
                played += 1;
            }
            // A second finger beside it, over the same frames: the two pinch and twist.
            if let Some(from) = pair("touch2")? {
                let to = pair("touch2_to")?.unwrap_or(from);
                injected.swipe_finger(1, from, to, frames);
                played += 1;
            }
            if played == 0 {
                return Err(
                    "give a `key`, a `mouse_button`, `mouse_motion`, `mouse_position`, `mouse_scroll`, `text`, `touch` (and `touch2`), a `pad_button` or a `pad_axis`"
                        .to_owned(),
                );
            }
            Ok(Value::Int(played))
        }
        "window" => {
            // What a phone does to an app, to be tried anywhere: its window taken as it is
            // put away, and another given as it is brought back.
            match text(request, "to")? {
                "away" => crate::window::put_away(&mut app.world),
                "back" => crate::window::brought_back(&mut app.world),
                other => return Err(format!("`to` is away or back, not `{other}`")),
            }
            done
        }
        "time_scale" => {
            let scale = number(request, "scale")? as f32;
            if !scale.is_finite() {
                return Err("`scale` must be a finite number".to_owned());
            }
            app.world
                .get_resource_mut::<Time>()
                .ok_or("this app keeps no time")?
                .set_scale(scale);
            done
        }
        "record" => {
            let history = app.world.resource_mut::<History>();
            if let Some(Value::Bool(on)) = request.field("on") {
                history.recording = *on;
            }
            if let Some(every) = request.field("every").and_then(Value::as_f64) {
                history.every = every.max(1.0) as u64;
            }
            if let Some(keep) = request.field("keep").and_then(Value::as_f64) {
                history.keep = keep.max(1.0) as usize;
            }
            Ok(map([
                ("recording", Value::Bool(history.recording)),
                ("every", Value::Int(history.every as i64)),
                ("keep", Value::Int(history.keep as i64)),
                ("snapshots", Value::Int(history.moments().len() as i64)),
            ]))
        }
        "history" => Ok(Value::List(
            app.world
                .resource::<History>()
                .moments()
                .into_iter()
                .map(|moment| {
                    map([
                        ("frame", Value::Int(moment.frame as i64)),
                        ("seconds", Value::Float(moment.seconds)),
                    ])
                })
                .collect(),
        )),
        "rewind" => {
            let moment = match request.field("to_frame").and_then(Value::as_f64) {
                Some(frame) => History::rewind_to(&mut app.world, frame.max(0.0) as u64),
                None => {
                    let frames = request
                        .field("frames")
                        .and_then(Value::as_f64)
                        .unwrap_or(60.0);
                    History::rewind(&mut app.world, frames.max(0.0) as u64)
                }
            };
            let moment = moment.ok_or("there is no snapshot that far back (is recording on?)")?;
            Ok(map([
                ("frame", Value::Int(moment.frame as i64)),
                ("seconds", Value::Float(moment.seconds)),
            ]))
        }
        "failures" => Ok(Value::List(
            app.world
                .resource::<Live>()
                .failures()
                .iter()
                .map(failure_value)
                .collect(),
        )),
        "systems" => {
            let only = request.field("stage").and_then(|stage| match stage {
                Value::Text(name) => Some(name.as_str()),
                _ => None,
            });
            let stages = STAGES
                .into_iter()
                .filter(|stage| {
                    only.is_none_or(|name| name.eq_ignore_ascii_case(&format!("{stage:?}")))
                })
                .map(|stage| {
                    let systems = app.systems(stage).into_iter().map(|system| {
                        map([
                            ("name", Value::Text(system.name)),
                            ("sets", texts(system.sets)),
                            ("before", texts(system.before)),
                            ("after", texts(system.after)),
                            ("conditions", Value::Int(system.conditions as i64)),
                            ("suspended", Value::Bool(system.suspended)),
                            (
                                "main_thread",
                                system.main_thread.map_or(Value::Null, Value::Bool),
                            ),
                            (
                                "batch",
                                system
                                    .batch
                                    .map_or(Value::Null, |batch| Value::Int(batch as i64)),
                            ),
                            (
                                "access",
                                system.access.map_or(
                                    Value::Text("the whole world".into()),
                                    |access| {
                                        map([
                                            ("reads", texts(access.reads)),
                                            ("writes", texts(access.writes)),
                                            ("resource_reads", texts(access.resource_reads)),
                                            ("resource_writes", texts(access.resource_writes)),
                                        ])
                                    },
                                ),
                            ),
                            ("runs", Value::Int(system.stats.runs as i64)),
                            (
                                "last_micros",
                                Value::Float(system.stats.last.as_secs_f64() * 1e6),
                            ),
                            (
                                "total_millis",
                                Value::Float(system.stats.total.as_secs_f64() * 1e3),
                            ),
                        ])
                    });
                    (format!("{stage:?}"), Value::List(systems.collect()))
                })
                .filter(|(_, systems)| !matches!(systems, Value::List(list) if list.is_empty()))
                .collect();
            Ok(Value::Map(stages))
        }
        "passes" => {
            let graph = app
                .world
                .get_resource_mut::<crate::render::RenderGraph>()
                .ok_or("this game has no renderer")?;
            let passes = graph.describe().map_err(|circle| circle.to_string())?;
            let slots = |slots: Vec<&'static str>| texts(slots.into_iter().map(str::to_owned));
            let passes = passes.into_iter().map(|pass| {
                map([
                    ("name", Value::Text(pass.name.to_owned())),
                    ("reads", slots(pass.reads)),
                    ("writes", slots(pass.writes)),
                    ("micros", pass.took.map_or(Value::Null, |took| Value::Int(took.as_micros() as i64))),
                    ("card_micros", pass.on_card.map_or(Value::Null, |took| Value::Int(took.as_micros() as i64))),
                ])
            });
            Ok(map([("passes", Value::List(passes.collect()))]))
        }
        "assets" => {
            let server = app
                .world
                .get_resource::<crate::asset_server::AssetServer>()
                .ok_or("this game has no asset server")?;
            let assets = server.known().into_iter().map(|name| {
                let state = format!("{:?}", server.state(&name)).to_lowercase();
                let needs = texts(server.dependencies(&name).into_iter().map(str::to_owned));
                let ready = Value::Bool(server.is_ready(&name));
                map([
                    ("name", Value::Text(name)),
                    ("state", Value::Text(state)),
                    ("ready", ready),
                    ("needs", needs),
                ])
            });
            Ok(map([
                ("loading", Value::Int(server.loading() as i64)),
                ("assets", Value::List(assets.collect())),
            ]))
        }
        "types" => {
            let registry = app.world.resource::<TypeRegistry>();
            Ok(map([
                (
                    "components",
                    texts(registry.iter().map(|t| t.name.to_owned())),
                ),
                (
                    "resources",
                    texts(registry.resources().map(|t| t.name.to_owned())),
                ),
            ]))
        }
        "schema" => {
            let name = text(request, "name")?;
            let registry = app.world.resource::<TypeRegistry>();
            let schema = match (registry.get(name), registry.resource(name)) {
                (Some(component), _) => (component.schema)(),
                (None, Some(resource)) => (resource.schema)(),
                (None, None) => return Err(format!("there is no type `{name}`")),
            };
            Ok(schema_value(&schema))
        }
        "profile" => {
            // Where the time goes: frames, then stages, then the systems that cost most.
            let count = request
                .field("systems")
                .and_then(Value::as_f64)
                .unwrap_or(10.0) as usize;
            let millis = |time: Duration| Value::Float(time.as_secs_f64() * 1e3);
            // A frame is the engine's work and then the card's: the slower of the two is
            // what holds the frames back.
            let card = app.world.get_resource::<crate::render::RenderGraph>().and_then(|graph| graph.on_card());
            let stats = app.world.resource::<FrameStats>();
            let mean = stats.mean();
            let slower = mean.max(card.unwrap_or_default());
            let frames = map([
                ("measured", Value::Int(stats.frames().count() as i64)),
                ("mean_millis", millis(mean)),
                ("worst_millis", millis(stats.worst())),
                ("card_millis", card.map_or(Value::Null, millis)),
                (
                    "could_reach_fps",
                    Value::Float(if slower.is_zero() {
                        0.0
                    } else {
                        1.0 / slower.as_secs_f64()
                    }),
                ),
            ]);
            let stages = Value::Map(
                stats
                    .stages()
                    .iter()
                    .map(|(stage, took)| (format!("{stage:?}"), millis(*took)))
                    .collect(),
            );
            let mut systems: Vec<(String, crate::ecs::SystemInfo)> = STAGES
                .into_iter()
                .flat_map(|stage| {
                    app.systems(stage)
                        .into_iter()
                        .map(move |system| (format!("{stage:?}"), system))
                })
                .filter(|(_, system)| system.stats.runs > 0)
                .collect();
            systems.sort_by_key(|(_, system)| std::cmp::Reverse(system.stats.last));
            let systems = systems.into_iter().take(count).map(|(stage, system)| {
                let mean = system.stats.total / system.stats.runs.max(1) as u32;
                map([
                    ("system", Value::Text(system.name)),
                    ("stage", Value::Text(stage)),
                    ("last_millis", millis(system.stats.last)),
                    ("mean_millis", millis(mean)),
                    ("runs", Value::Int(system.stats.runs as i64)),
                ])
            });
            Ok(map([
                ("frames", frames),
                ("stages", stages),
                ("systems", Value::List(systems.collect())),
            ]))
        }
        "unregistered" => {
            // What the world holds that can't be reached by name: invisible to scenes,
            // to stepping back, and to whoever is on the other end of this connection.
            let registry = app.world.resource::<TypeRegistry>();
            let components = app
                .world
                .component_kinds()
                .into_iter()
                .filter(|(key, name, _)| match key {
                    ComponentKey::Type(rust_type) => !registry.knows_type(*rust_type),
                    ComponentKey::Dynamic(_) => registry.get(name).is_none(),
                })
                .map(|(_, name, entities)| {
                    map([
                        ("type", Value::Text(name)),
                        ("entities", Value::Int(entities as i64)),
                    ])
                });
            let resources = app
                .world
                .resource_kinds()
                .into_iter()
                .filter(|(rust_type, _)| !registry.knows_type(*rust_type))
                .map(|(_, name)| name.to_owned());
            Ok(map([
                ("components", Value::List(components.collect())),
                ("resources", texts(resources)),
            ]))
        }
        "describe" => {
            let limit = request
                .field("limit")
                .and_then(Value::as_f64)
                .unwrap_or(40.0) as usize;
            Ok(Value::Text(describe(app, limit)))
        }
        "screenshot" => {
            let path = text(request, "path")?;
            let screenshot = app
                .world
                .get_resource_mut::<crate::render::Screenshot>()
                .ok_or(
                    "this game draws nothing (it has no renderer), so there is nothing to see",
                )?;
            screenshot.request(path);
            // The frame after this request is the one saved.
            Ok(map([("path", Value::Text(path.to_owned()))]))
        }
        "screenshot_from" => {
            // A picture from anywhere, with a camera of its own: the window's view stays.
            let path = text(request, "path")?.to_owned();
            let point = |key: &str| -> Result<glam::Vec3, String> {
                match request.field(key) {
                    Some(Value::List(xyz)) if xyz.len() == 3 => {
                        let n = |i: usize| xyz[i].as_f64().map(|n| n as f32).ok_or(format!("`{key}` is three numbers"));
                        Ok(glam::Vec3::new(n(0)?, n(1)?, n(2)?))
                    }
                    _ => Err(format!("this command needs `{key}`, three numbers")),
                }
            };
            let (from, at) = (point("from")?, point("at")?);
            let size = |key: &str, default: u32| request.field(key).and_then(Value::as_f64).map_or(default, |n| n.clamp(16.0, 8192.0) as u32);
            app.shoot_from(path.clone(), from, at, (size("width", 1280), size("height", 720)))?;
            Ok(map([("path", Value::Text(path))]))
        }
        "changes" => {
            // What changed since a mark (or, with none, a mark for how things are now).
            let since = match request.field("since") {
                None | Some(Value::Null) => None,
                Some(mark) => Some(mark.as_f64().filter(|mark| *mark >= 0.0 && mark.fract() == 0.0).ok_or("`since` is a mark, as a `changes` answer gave")? as u64),
            };
            let limit = match request.field("limit") {
                None | Some(Value::Null) => None,
                Some(limit) => Some(limit.as_f64().filter(|limit| *limit >= 0.0).ok_or("`limit` is how many changes, at most")? as usize),
            };
            let values = !matches!(request.field("values"), Some(Value::Bool(false)));
            crate::changes::changes(app, since, limit, values)
        }
        "entities" => {
            // Entities by what they have, optionally only those with one component.
            let with = match request.field("with") {
                Some(Value::Text(name)) => Some(name.clone()),
                _ => None,
            };
            let limit = request
                .field("limit")
                .and_then(Value::as_f64)
                .unwrap_or(200.0) as usize;
            let registry = app.world.resource::<TypeRegistry>();
            let mut found: std::collections::BTreeMap<Entity, Vec<String>> = Default::default();
            for component in registry.iter() {
                for entity in (component.entities)(&app.world) {
                    found
                        .entry(entity)
                        .or_default()
                        .push(component.name.to_owned());
                }
            }
            if let Some(with) = &with {
                if registry.get(with).is_none() {
                    return Err(format!("there is no component `{with}`"));
                }
                found.retain(|_, components| components.contains(with));
            }
            let total = found.len();
            let listed = found.into_iter().take(limit).map(|(entity, components)| {
                map([
                    ("entity", Value::Int(entity.to_bits() as i64)),
                    ("components", texts(components)),
                ])
            });
            Ok(map([
                ("entities", Value::List(listed.collect())),
                ("total", Value::Int(total as i64)),
            ]))
        }
        "get" => {
            let entity = entity(app, request)?;
            let registry = app.world.resource::<TypeRegistry>();
            match request.field("component") {
                Some(Value::Text(name)) => {
                    let component = registry
                        .get(name)
                        .ok_or_else(|| format!("there is no component `{name}`"))?;
                    (component.get)(&app.world, entity)
                        .ok_or_else(|| format!("the entity has no `{name}`"))
                }
                _ => Ok(Value::Map(
                    registry
                        .iter()
                        .filter_map(|c| Some((c.name.to_owned(), (c.get)(&app.world, entity)?)))
                        .collect(),
                )),
            }
        }
        "set" => {
            let entity = entity(app, request)?;
            let name = text(request, "component")?;
            let new = request.field("value").ok_or("this command needs `value`")?;
            let path = request.field("path").and_then(|path| match path {
                Value::Text(path) => Some(path.as_str()),
                _ => None,
            });
            with_registry(app, |world, registry| {
                let component = registry
                    .get(name)
                    .ok_or_else(|| format!("there is no component `{name}`"))?;
                let new = load_assets(world, new)?;
                let value = match path {
                    None | Some("") => new,
                    Some(path) => {
                        let mut value = (component.get)(world, entity)
                            .ok_or_else(|| format!("the entity has no `{name}`"))?;
                        if !value.set_path(path, new) {
                            return Err(format!("`{name}` has no `{path}`"));
                        }
                        value
                    }
                };
                (component.insert)(world, entity, &value).map_err(|err| err.to_string())?;
                Ok(Value::Bool(true))
            })
        }
        "remove" => {
            let entity = entity(app, request)?;
            let name = text(request, "component")?;
            with_registry(app, |world, registry| {
                let component = registry
                    .get(name)
                    .ok_or_else(|| format!("there is no component `{name}`"))?;
                (component.remove)(world, entity);
                Ok(Value::Bool(true))
            })
        }
        "spawn" => {
            let Some(Value::Map(components)) = request.field("components") else {
                return Err("this command needs `components`, a map of component values".to_owned());
            };
            with_registry(app, |world, registry| {
                for (name, _) in components {
                    if registry.get(name).is_none() {
                        return Err(format!("there is no component `{name}`"));
                    }
                }
                let entity = world.spawn_empty();
                for (name, value) in components {
                    let component = registry.get(name).expect("checked above");
                    let inserted = load_assets(world, value)
                        .and_then(|value| (component.insert)(world, entity, &value).map_err(|err| err.to_string()));
                    if let Err(err) = inserted {
                        world.despawn(entity);
                        return Err(format!("`{name}`: {err}"));
                    }
                }
                Ok(Value::Int(entity.to_bits() as i64))
            })
        }
        "despawn" => {
            let entity = entity(app, request)?;
            Ok(Value::Int(despawn_recursive(&mut app.world, entity) as i64))
        }
        "resource" => {
            let name = text(request, "name")?;
            match request.field("value") {
                None => {
                    let registry = app.world.resource::<TypeRegistry>();
                    let resource = registry
                        .resource(name)
                        .ok_or_else(|| format!("there is no resource `{name}`"))?;
                    (resource.get)(&app.world).ok_or_else(|| format!("the world has no `{name}`"))
                }
                Some(new) => {
                    // With `path`, only that part of it (`gravity`, `color.0`), the rest as it is.
                    let path = request.field("path").and_then(|path| match path {
                        Value::Text(path) => Some(path.as_str()),
                        _ => None,
                    });
                    with_registry(app, |world, registry| {
                        let resource = registry
                            .resource(name)
                            .ok_or_else(|| format!("there is no resource `{name}`"))?;
                        let value = match path {
                            None | Some("") => new.clone(),
                            Some(path) => {
                                let mut value = (resource.get)(world).ok_or_else(|| format!("the world has no `{name}`"))?;
                                if !value.set_path(path, new.clone()) {
                                    return Err(format!("`{name}` has no `{path}`"));
                                }
                                value
                            }
                        };
                        (resource.insert)(world, &value).map_err(|err| err.to_string())?;
                        Ok(Value::Bool(true))
                    })
                }
            }
        }
        "scripts" => {
            // The game's scripts, as the engine keeps them built, and the plugins loaded.
            let scripts = app
                .scripts()
                .map(|(source, problem, building)| {
                    map([
                        ("script", Value::Text(source.display().to_string())),
                        ("builds", Value::Bool(problem.is_none())),
                        ("building", Value::Bool(building)),
                        ("problem", problem.map_or(Value::Null, |said| Value::Text(said.to_owned()))),
                    ])
                })
                .collect();
            let plugins = app
                .native_plugins()
                .loaded()
                .map(|(name, generation)| map([("plugin", Value::Text(name.to_owned())), ("loads", Value::Int(i64::from(generation)))]))
                .collect();
            Ok(map([("scripts", Value::List(scripts)), ("plugins", Value::List(plugins))]))
        }
        "script_read" => {
            // A script's text, by its file's name or its plugin's.
            let (source, text) = app.script_text(text(request, "script")?)?;
            Ok(map([("script", Value::Text(source.display().to_string())), ("text", Value::Text(text))]))
        }
        "script_write" => {
            // A script written, or a new one made, and built again on the next frame.
            let name = text(request, "script")?.to_owned();
            let (source, new) = app.write_script(&name, text(request, "text")?)?;
            Ok(map([("script", Value::Text(source.display().to_string())), ("new", Value::Bool(new))]))
        }
        "script_rename" => {
            // A definition renamed in an Idyll script where it is meant, beside the game: told
            // of as `script_renamed` (or `script_rename_refused`) when it is done.
            let name = text(request, "script")?.to_owned();
            let source = app.rename_in_script(&name, text(request, "id")?, text(request, "to")?)?;
            Ok(map([("script", Value::Text(source.display().to_string())), ("renaming", Value::Bool(true))]))
        }
        "features" => Ok(crate::feature::told(&app.world)),
        "place" => {
            let facing = match request.field("facing") {
                None | Some(Value::Null) => None,
                Some(degrees) => Some(degrees.as_f64().ok_or("`facing` is a number of degrees")?),
            };
            let entity = crate::feature::place(&mut app.world, text(request, "feature")?, placed_at(request)?)?;
            if let Some(degrees) = facing {
                if let Some(transform) = app.world.get_mut::<crate::transform::Transform>(entity) {
                    // Clockwise from north, which is -Z, as on a compass.
                    transform.rotation = glam::Quat::from_rotation_y(-(degrees as f32).to_radians());
                }
            }
            Ok(Value::Int(entity.to_bits() as i64))
        }
        "spawn_prefab" => {
            // An instance of a prefab, at a place: built from the prefab's file the next frame.
            let name = text(request, "prefab")?.to_owned();
            let at = placed_at(request)?;
            if !app.world.contains_resource::<crate::prefab::Prefabs>() {
                return Err("this game has no prefabs (no PrefabPlugin)".to_owned());
            }
            let entity = app
                .world
                .spawn((crate::transform::Transform::from_translation(at), crate::prefab::PrefabInstance::new(name)));
            Ok(Value::Int(entity.to_bits() as i64))
        }
        "import_animation" => import_animation(app, request),
        "record_animation" => record_animation(app, request),
        "save_prefab" => {
            // An entity and what is under it, saved as a prefab to place again.
            let root = entity(app, request)?;
            let name = text(request, "name")?.to_owned();
            let replace = matches!(request.field("replace"), Some(Value::Bool(true)));
            let (prefab, entities) = crate::prefab::save_prefab(&mut app.world, root, &name, replace)?;
            Ok(map([("prefab", Value::Text(prefab)), ("entities", Value::Int(entities as i64))]))
        }
        "load_scene" => {
            // A scene file's entities put into the world, beside what is there.
            let path = text(request, "path")?;
            let scene = Scene::load(path).map_err(|err| format!("{err:#}"))?;
            with_registry(app, |world, registry| {
                let spawned = scene.spawn(world, registry);
                Ok(map([
                    ("entities", Value::List(spawned.entities.iter().map(|entity| Value::Int(entity.to_bits() as i64)).collect())),
                    ("left_out", Value::List(spawned.skipped.into_iter().map(Value::Text).collect())),
                ]))
            })
        }
        "save_scene" => {
            let path = text(request, "path")?;
            with_registry(app, |world, registry| {
                let scene = Scene::capture(world, registry);
                scene.save(path).map_err(|err| format!("{err:#}"))?;
                Ok(Value::Int(scene.entities.len() as i64))
            })
        }
        "reload_plugins" => Ok(Value::Int(app.reload_native_plugins() as i64)),
        "pane_open" => {
            let frame = app.world.get_resource::<Time>().map_or(0, Time::frame_count);
            let by = match request.field("by") {
                Some(Value::Text(by)) => Some(by.clone()),
                _ => None,
            };
            let id = app.world.resource_mut::<crate::panes::Panes>().open(request, frame, by)?;
            // Read at once, so the answer says what the person sees.
            crate::panes::refresh(app);
            let panes = app.world.resource::<crate::panes::Panes>();
            Ok(panes.get(&id).map_or(Value::Null, crate::panes::Pane::to_value))
        }
        "pane_update" => {
            app.world.resource_mut::<crate::panes::Panes>().update(request)?;
            done
        }
        "pane_close" => {
            let id = text(request, "id")?;
            if app.world.resource_mut::<crate::panes::Panes>().close(id) {
                done
            } else {
                Err(format!("there is no pane `{id}`"))
            }
        }
        "panes" => Ok(app.world.resource::<crate::panes::Panes>().to_value()),
        "signals" => Ok(app.world.resource::<Signals>().to_value()),
        "signal_set" => {
            let value = signal_of(request.field("value").ok_or("this command needs `value`")?)?;
            app.world
                .resource_mut::<Signals>()
                .set(text(request, "name")?, value);
            done
        }
        "signal_force" => {
            let value = match request.field("value") {
                None | Some(Value::Null) => None,
                Some(value) => Some(signal_of(value)?),
            };
            let name = text(request, "name")?;
            if app.world.resource_mut::<Signals>().force(name, value) {
                done
            } else {
                Err(format!("there is no signal `{name}`"))
            }
        }
        "signal_connect" => {
            let (name, to) = (text(request, "name")?, text(request, "to")?);
            let input = number(request, "input")? as usize;
            if app.world.resource_mut::<Signals>().connect(name, input, to) {
                done
            } else {
                Err(format!("`{name}` has no input {input}"))
            }
        }
        "signal_define" => {
            let op = op_of(request)?;
            let inputs: Vec<String> = match request.field("inputs") {
                Some(Value::List(inputs)) => inputs
                    .iter()
                    .map(|input| match input {
                        Value::Text(name) => Ok(name.clone()),
                        _ => Err("`inputs` must be a list of signal names".to_owned()),
                    })
                    .collect::<Result<_, _>>()?,
                None => Vec::new(),
                Some(_) => return Err("`inputs` must be a list of signal names".to_owned()),
            };
            app.world
                .resource_mut::<Signals>()
                .define(text(request, "name")?, op, inputs);
            done
        }
        "signals_save" => {
            let path = text(request, "path")?;
            app.world.resource::<Signals>().save_rules(path)?;
            done
        }
        "signals_load" => {
            let path = text(request, "path")?;
            let defined = app.world.resource_mut::<Signals>().load_rules(path)?;
            Ok(Value::Int(defined as i64))
        }
        "approval_ask" => {
            // Someone outside (an agent's tools) wants a yes or a no from whoever is at
            // the app. It waits in the world until the app shows it and it is answered.
            let (what, detail) = (text(request, "what")?, text(request, "detail")?);
            app.world.init_resource::<Approvals>();
            let id = app.world.resource_mut::<Approvals>().ask(what, detail);
            Ok(map([("id", Value::Int(id as i64))]))
        }
        "approval_answer" => {
            let id = number(request, "id")? as u64;
            let approvals = app
                .world
                .get_resource_mut::<Approvals>()
                .ok_or("nothing has been asked")?;
            match approvals.take_answer(id) {
                Some(Some(allowed)) => Ok(map([
                    ("answered", Value::Bool(true)),
                    ("allowed", Value::Bool(allowed)),
                ])),
                Some(None) => Ok(map([("answered", Value::Bool(false))])),
                None => Err(format!("nothing numbered {id} was asked")),
            }
        }
        "signal_rename" => {
            let (name, to) = (text(request, "name")?, text(request, "to")?);
            app.world.resource_mut::<Signals>().rename(name, to)?;
            done
        }
        "signal_remove" => {
            let name = text(request, "name")?;
            if app.world.resource_mut::<Signals>().remove(name) {
                done
            } else {
                Err(format!("there is no signal `{name}`"))
            }
        }
        // Answered by the server itself when it comes over a socket.
        "watch" => Err("watching needs a connection that stays open".to_owned()),
        other => Err(format!("there is no command `{other}`")),
    }
}

/// Draws the signal graph (what the `signals` command answers) as text: each signal that
/// nothing else reads, with what it reads below it, and so on down to the sources.
///
/// ```text
/// ○ red.wins = false  (compare GreaterOrEqual)
/// ├─ ● red.clock = 7  (timer)
/// │  ├─ ● red.clock.running = true  (and) *
/// │  │  ├─ ● red.holds_all = true  (source)
/// ```
///
/// `●` is true or not zero, `*` changed on the last update, `!` is forced.
pub fn signals_text(graph: &Value) -> String {
    let Value::List(nodes) = graph else {
        return String::new();
    };
    let name_of = |node: &Value| match node.field("name") {
        Some(Value::Text(name)) => name.clone(),
        _ => String::new(),
    };
    let inputs_of = |node: &Value| match node.field("inputs") {
        Some(Value::List(inputs)) => inputs
            .iter()
            .filter_map(|input| match input {
                Value::Text(name) => Some(name.clone()),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    };
    let find = |name: &str| nodes.iter().find(|node| name_of(node) == name);
    let read: std::collections::HashSet<String> = nodes.iter().flat_map(inputs_of).collect();

    fn line(node: &Value, name: &str) -> String {
        let value = match node.field("value") {
            Some(Value::Bool(b)) => b.to_string(),
            Some(Value::Float(n)) if n.fract() == 0.0 && n.abs() < 1e15 => format!("{n:.0}"),
            Some(Value::Float(n)) => format!("{n:.3}"),
            _ => "?".to_owned(),
        };
        let on = !matches!(value.as_str(), "false" | "0" | "?");
        let flag = |key: &str, mark: &str| match node.field(key) {
            Some(Value::Bool(true)) => mark.to_owned(),
            _ => String::new(),
        };
        let kind = match node.field("kind") {
            Some(Value::Text(kind)) => kind.as_str(),
            _ => "?",
        };
        let problem = match node.field("problem") {
            Some(Value::Text(problem)) => format!("  ({problem})"),
            _ => String::new(),
        };
        format!(
            "{} {name} = {value}  ({kind}){}{}{problem}",
            if on { "●" } else { "○" },
            flag("changed", " *"),
            flag("forced", " !"),
        )
    }

    let mut out = String::new();
    // (name, the prefix its line gets, the prefix its children's lines get, its ancestors)
    let mut pending: Vec<(String, String, String, Vec<String>)> = nodes
        .iter()
        .map(name_of)
        .filter(|name| !read.contains(name))
        .rev()
        .map(|name| (name, String::new(), String::new(), Vec::new()))
        .collect();
    let mut drawn = std::collections::HashSet::new();
    loop {
        let Some((name, prefix, below, above)) = pending.pop() else {
            // Signals on a circle have nothing above them: start again from the first of
            // them that hasn't been drawn.
            match nodes.iter().map(name_of).find(|name| !drawn.contains(name)) {
                Some(name) => pending.push((name, String::new(), String::new(), Vec::new())),
                None => break,
            }
            continue;
        };
        drawn.insert(name.clone());
        let Some(node) = find(&name) else {
            out += &format!("{prefix}? {name}  (no such signal)\n");
            continue;
        };
        if above.contains(&name) {
            out += &format!("{prefix}↺ {name}\n");
            continue;
        }
        out += &format!("{prefix}{}\n", line(node, &name));
        let inputs = inputs_of(node);
        let mut path = above.clone();
        path.push(name);
        for (index, input) in inputs.iter().enumerate().rev() {
            let last = index + 1 == inputs.len();
            pending.push((
                input.clone(),
                format!("{below}{}", if last { "└─ " } else { "├─ " }),
                format!("{below}{}", if last { "   " } else { "│  " }),
                path.clone(),
            ));
        }
    }
    out
}

/// Questions waiting for a yes or a no from the person at the app: an agent asking to do
/// something it may not do unasked. A resource; the app shows what is here and answers it.
#[derive(Default)]
pub struct Approvals {
    next: u64,
    asked: Vec<Approval>,
}

/// One question: what is wanted, the particulars, and the answer once there is one.
#[derive(Clone, Debug, PartialEq)]
pub struct Approval {
    pub id: u64,
    pub what: String,
    pub detail: String,
    pub answer: Option<bool>,
}

impl Approvals {
    /// Puts a question, and returns the number to ask after it by.
    pub fn ask(&mut self, what: &str, detail: &str) -> u64 {
        self.next += 1;
        self.asked.push(Approval {
            id: self.next,
            what: what.to_owned(),
            detail: detail.to_owned(),
            answer: None,
        });
        self.next
    }

    /// The questions still waiting, oldest first.
    pub fn waiting(&self) -> impl Iterator<Item = &Approval> {
        self.asked.iter().filter(|asked| asked.answer.is_none())
    }

    /// Answers a question. Says whether there was one to answer.
    pub fn answer(&mut self, id: u64, allowed: bool) -> bool {
        match self.asked.iter_mut().find(|asked| asked.id == id) {
            Some(asked) => {
                asked.answer = Some(allowed);
                true
            }
            None => false,
        }
    }

    /// The answer to a question, taking the question away if it has one: nothing if there
    /// was no such question, nothing inside if it is still waiting.
    fn take_answer(&mut self, id: u64) -> Option<Option<bool>> {
        let at = self.asked.iter().position(|asked| asked.id == id)?;
        let answer = self.asked[at].answer;
        if answer.is_some() {
            self.asked.remove(at);
        }
        Some(answer)
    }
}

/// The commands the protocol understands, by name: for offering them as one is typed (the
/// engine app's command line).
pub const COMMANDS: &[&str] = &[
    "status", "quit", "pause", "resume", "step", "run_until",
    "input", "window", "time_scale", "record", "history", "rewind", "failures", "systems",
    "passes", "assets", "types", "schema", "profile", "unregistered", "describe", "screenshot",
    "screenshot_from", "changes", "entities", "get", "set", "remove", "spawn", "despawn",
    "resource", "scripts", "script_read", "script_write", "script_rename", "features", "place", "spawn_prefab", "import_animation", "record_animation",
    "save_prefab", "load_scene", "save_scene", "reload_plugins", "signals", "signal_set",
    "signal_force", "signal_connect", "signal_define", "signals_save", "signals_load",
    "approval_ask", "approval_answer", "signal_rename", "signal_remove", "watch",
    "pane_open", "pane_update", "pane_close", "panes",
    "actors", "actor_beat", "actor_note", "take",
];

/// Answers one line of the protocol with one line.
pub fn respond(app: &mut App, line: &str) -> String {
    let (id, answer) = match json::parse(line) {
        Ok(request) => (request.field("id").cloned(), handle(app, &request)),
        Err(err) => (None, Err(format!("not JSON: {err}"))),
    };
    let mut fields = Vec::new();
    if let Some(id) = id {
        fields.push(("id".to_owned(), id));
    }
    fields.push(match answer {
        Ok(value) => ("ok".to_owned(), value),
        Err(why) => ("error".to_owned(), Value::Text(why)),
    });
    json::to_line(&Value::Map(fields))
}

impl App {
    /// Starts answering debuggers on a local address (`"127.0.0.1:7878"`; port 0 picks a
    /// free one) and returns the address in use. The game then answers requests at the start
    /// of every frame. Anyone who can connect can change the game, so listen only on the
    /// machine itself.
    pub fn listen_for_debugger(&mut self, address: &str) -> std::io::Result<SocketAddr> {
        let server = DebugServer::bind(address)?;
        let address = server.listener.local_addr()?;
        log::info!("listening for debuggers on {address}");
        self.debug = Some(server);
        Ok(address)
    }

    /// Where the game is listening for debuggers, if it is.
    pub fn debugger_address(&self) -> Option<SocketAddr> {
        self.debug.as_ref()?.listener.local_addr().ok()
    }

    /// Listens where `MIRA_DEBUG` says (`MIRA_DEBUG=127.0.0.1:7878`), if it is set.
    pub fn listen_for_debugger_from_env(&mut self) -> &mut Self {
        if let Ok(address) = std::env::var("MIRA_DEBUG") {
            if let Err(err) = self.listen_for_debugger(&address) {
                log::error!("can't listen for debuggers on {address}: {err}");
            }
        }
        self
    }

    pub(crate) fn serve_debuggers(&mut self) {
        let Some(mut server) = self.debug.take() else {
            return;
        };
        for (client, line) in server.requests() {
            // `watch` is about the connection, which only the server knows.
            let watch = json::parse(&line).ok().and_then(|request| {
                let on = match request.field("cmd") {
                    Some(Value::Text(cmd)) if cmd == "watch" => {
                        !matches!(request.field("on"), Some(Value::Bool(false)))
                    }
                    _ => return None,
                };
                Some((on, request.field("id").cloned()))
            });
            let answer = match watch {
                Some((on, id)) => {
                    server.clients[client].watching = on.then(|| Known::of(self));
                    let mut fields = Vec::new();
                    fields.extend(id.map(|id| ("id".to_owned(), id)));
                    fields.push(("ok".to_owned(), Value::Bool(on)));
                    json::to_line(&Value::Map(fields))
                }
                None => respond(self, &line),
            };
            server.answer(client, &answer);
        }
        // Tell the clients that asked what has changed since the last frame.
        for client in 0..server.clients.len() {
            let news = match &mut server.clients[client].watching {
                Some(known) => known.news(self),
                None => continue,
            };
            for event in news {
                server.answer(client, &json::to_line(&event));
            }
        }
        server.drop_closed();
        // A request may have replaced the server; the one that was serving stays.
        self.debug = Some(server);
    }
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader};

    use super::*;
    use crate::{
        ecs::{Res, ResMut},
        physics::{Collider, RigidBody},
        time::TimePlugin,
        transform::{Parent, Transform, TransformPlugin},
    };

    #[derive(Default)]
    struct Frames(u32);

    fn app() -> App {
        let mut app = App::new();
        app.add_plugins(TimePlugin).add_plugins(TransformPlugin);
        app.register_type::<RigidBody>()
            .register_type::<Collider>()
            .register_resource_type::<crate::render::Fog>()
            .init_resource::<Frames>();
        app.world
            .resource_mut::<Time>()
            .set_fixed_step(Some(Duration::from_millis(10)));
        app.add_signal("warm", |frames: Res<Frames>| frames.0 >= 2)
            .add_systems(Stage::Update, |mut frames: ResMut<Frames>| frames.0 += 1);
        app
    }

    /// The commands offered by name are exactly those the protocol answers: the arms of the
    /// match in `handle` (read from this file, so that none has to be run to see it), each
    /// offered once.
    #[test]
    fn the_commands_offered_are_the_ones_there_are() {
        let source = include_str!("remote.rs");
        let start = source.find("fn handle(app: &mut App, request: &Value) -> Answer {").expect("the function that runs commands");
        let end = start + source[start..].find("other => Err(format!(\"there is no command").expect("its last arm");
        let mut arms: Vec<&str> = source[start..end]
            .lines()
            .filter(|line| line.starts_with("        \"") && line.contains("=>"))
            .flat_map(|line| line.split("=>").next().unwrap_or_default().split('|'))
            .map(|name| name.trim().trim_matches('"'))
            .collect();
        arms.sort_unstable();
        let mut offered = COMMANDS.to_vec();
        offered.sort_unstable();
        assert_eq!(offered, arms, "what is offered and what is answered differ");
    }

    /// Sends a request written with single quotes for double, and returns what `ok` holds.
    fn ask(app: &mut App, request: &str) -> Value {
        let answer = json::parse(&respond(app, &request.replace('\'', "\""))).unwrap();
        match answer.field("ok") {
            Some(value) => value.clone(),
            None => panic!("{request} was refused: {answer:?}"),
        }
    }

    /// An agent opens panes that the game reads again every frame: a value moves in them as
    /// the game runs, a plot gathers samples (and stops while paused), a table lists the
    /// entities, and the agent is told of each and of the panes the person closed.
    #[test]
    fn panes_are_read_live_as_the_game_runs() {
        let mut app = app();
        let ball = app
            .world
            .spawn((Transform::from_xyz(1.0, 0.0, 0.0), crate::transform::Name::new("Ball"), RigidBody::default()));
        app.add_systems(Stage::Update, move |world: &mut crate::ecs::World| {
            if let Some(transform) = world.get_mut::<Transform>(ball) {
                transform.translation.x += 1.0;
            }
        });
        app.update();
        let opened = ask(
            &mut app,
            "{'cmd': 'pane_open', 'id': 'ball', 'kind': 'watch', 'title': 'Ball', 'rows': [{'label': 'x', 'named': 'Ball', 'component': 'mira.Transform', 'path': 'translation.0'}, {'label': 'warm', 'signal': 'warm'}, {'label': 'gone', 'named': 'Nobody', 'component': 'mira.Transform'}]}",
        );
        let x_now = |value: &Value| match value.get_path("now.x") {
            Some(Value::Text(x)) => x.parse::<f64>().unwrap(),
            other => panic!("no x in {other:?}"),
        };
        let first = x_now(&opened);
        assert!(matches!(opened.get_path("now.gone.missing"), Some(Value::Text(why)) if why.contains("Nobody")), "{opened:?}");
        ask(&mut app, "{'cmd': 'pane_open', 'id': 'plot', 'kind': 'plot', 'source': {'named': 'Ball', 'component': 'mira.Transform', 'path': 'translation.0'}}");
        ask(&mut app, "{'cmd': 'pane_open', 'id': 'bodies', 'kind': 'table', 'with': 'mira.RigidBody', 'columns': [{'path': 'name'}, {'component': 'mira.Transform', 'path': 'translation.0'}]}");
        for _ in 0..3 {
            app.update();
        }
        let panes = ask(&mut app, "{'cmd': 'panes'}");
        let Some(Value::List(open)) = panes.field("panes") else { panic!("{panes:?}") };
        assert_eq!(open.len(), 3);
        assert_eq!(x_now(&open[0]), first + 3.0, "the value moved with the game");
        assert_eq!(open[1].get_path("now.samples"), Some(&Value::Int(4)));
        assert_eq!(open[2].get_path("now.rows.0.1"), Some(&Value::Text("Ball".into())), "{:?}", open[2]);
        // Paused, the value stays and the plot gathers nothing more.
        ask(&mut app, "{'cmd': 'pause'}");
        app.update();
        app.update();
        let panes = ask(&mut app, "{'cmd': 'panes'}");
        assert_eq!(panes.get_path("panes.1.now.samples"), Some(&Value::Int(4)));
        ask(&mut app, "{'cmd': 'pane_update', 'id': 'ball', 'title': 'The ball'}");
        app.world.resource_mut::<crate::panes::Panes>().close_by_person("plot");
        ask(&mut app, "{'cmd': 'pane_close', 'id': 'bodies'}");
        assert!(refused(&mut app, "{'cmd': 'pane_close', 'id': 'bodies'}").contains("no pane"));
        let panes = ask(&mut app, "{'cmd': 'panes'}");
        assert_eq!(panes.get_path("panes.0.title"), Some(&Value::Text("The ball".into())));
        assert_eq!(panes.get_path("closed_by_person.0.id"), Some(&Value::Text("plot".into())));
    }

    fn refused(app: &mut App, request: &str) -> String {
        let answer = json::parse(&respond(app, &request.replace('\'', "\""))).unwrap();
        match answer.field("error") {
            Some(Value::Text(why)) => why.clone(),
            _ => panic!("{request} was not refused: {answer:?}"),
        }
    }

    #[test]
    fn the_world_can_be_read_and_changed_by_name() {
        let mut app = app();
        let parent = app.world.spawn(Transform::from_xyz(1.0, 2.0, 3.0));
        let child = app.world.spawn((Transform::IDENTITY, Parent(parent)));
        app.update();

        let listed = ask(&mut app, "{'cmd': 'entities', 'with': 'mira.Parent'}");
        assert_eq!(listed.field("total"), Some(&Value::Int(1)));
        assert_eq!(
            listed.get_path("entities.0.entity"),
            Some(&Value::Int(child.to_bits() as i64))
        );
        assert_eq!(
            ask(&mut app, "{'cmd': 'entities', 'limit': 1}").field("total"),
            Some(&Value::Int(2))
        );

        let bits = parent.to_bits();
        let all = ask(&mut app, &format!("{{'cmd': 'get', 'entity': {bits}}}"));
        let transform = all.field("mira.Transform").expect("its transform");
        assert_eq!(
            transform.get_path("translation.2"),
            Some(&Value::Float(3.0))
        );
        ask(&mut app, &format!("{{'cmd': 'set', 'entity': {bits}, 'component': 'mira.Transform', 'path': 'translation.1', 'value': 9.5}}"));
        assert_eq!(
            app.world.get::<Transform>(parent).unwrap().translation.y,
            9.5
        );
        // A whole component, on an entity that hadn't one; and taken away again.
        ask(&mut app, &format!("{{'cmd': 'set', 'entity': {bits}, 'component': 'mira.RigidBody', 'value': {{'mass': 4.0}}}}"));
        assert_eq!(app.world.get::<RigidBody>(parent).unwrap().mass, 4.0);
        ask(
            &mut app,
            &format!("{{'cmd': 'remove', 'entity': {bits}, 'component': 'mira.RigidBody'}}"),
        );
        assert!(!app.world.has::<RigidBody>(parent));

        let spawned = ask(&mut app, "{'cmd': 'spawn', 'components': {'mira.Transform': {'translation': [0, 5, 0], 'rotation': [0, 0, 0, 1], 'scale': [1, 1, 1]}}}");
        let Value::Int(spawned) = spawned else {
            panic!("the new entity's number");
        };
        assert_eq!(
            app.world
                .get::<Transform>(Entity::from_bits(spawned as u64))
                .unwrap()
                .translation
                .y,
            5.0
        );
        assert_eq!(
            ask(&mut app, &format!("{{'cmd': 'despawn', 'entity': {bits}}}")),
            Value::Int(2),
            "children go too"
        );
        assert_eq!(app.world.entity_count(), 1);

        ask(
            &mut app,
            "{'cmd': 'resource', 'name': 'mira.Fog', 'value': {'density': 0.5}}",
        );
        assert_eq!(app.world.resource::<crate::render::Fog>().density, 0.5);
        assert_eq!(
            ask(&mut app, "{'cmd': 'resource', 'name': 'mira.Fog'}").field("density"),
            Some(&Value::Float(0.5))
        );
        let types = ask(&mut app, "{'cmd': 'types'}");
        assert!(
            matches!(types.field("components"), Some(Value::List(names)) if names.contains(&Value::Text("mira.Collider".into())))
        );

        // What can't be done says why, and changes nothing.
        // The shape of a type, for whoever has to write one.
        let shape = ask(&mut app, "{'cmd': 'schema', 'name': 'mira.Transform'}");
        assert_eq!(shape.field("type"), Some(&Value::Text("struct".into())));
        assert_eq!(
            shape.get_path("fields.translation.length"),
            Some(&Value::Int(3))
        );
        assert_eq!(
            ask(&mut app, "{'cmd': 'schema', 'name': 'mira.Fog'}").get_path("fields.density"),
            Some(&Value::Text("number".into()))
        );
        assert!(refused(&mut app, "{'cmd': 'schema', 'name': 'mira.Nothing'}").contains("no type"));
        assert!(refused(&mut app, "{'cmd': 'screenshot', 'path': 'x.png'}").contains("no renderer"));
        assert_eq!(
            refused(&mut app, "{'cmd': 'get', 'entity': 77}"),
            "there is no entity 77"
        );
        assert_eq!(
            refused(&mut app, "{'cmd': 'fly'}"),
            "there is no command `fly`"
        );
        assert!(refused(&mut app, "not json").starts_with("not JSON"));
        assert!(refused(
            &mut app,
            "{'cmd': 'spawn', 'components': {'mira.Transform': 3}}"
        )
        .contains("mira.Transform"));
        assert_eq!(
            app.world.entity_count(),
            1,
            "a spawn that fails leaves nothing behind"
        );
        let answer = json::parse(&respond(&mut app, r#"{"id": 12, "cmd": "status"}"#)).unwrap();
        assert_eq!(answer.field("id"), Some(&Value::Int(12)));
    }

    /// What changed since a mark: entities spawned and despawned, components added, removed
    /// and changed (with what each is now), resources changed; each told once, from the mark
    /// asked about, with only so many at a time and a mark too old to be kept refused.
    #[test]
    fn what_changed_since_a_mark_is_told() {
        let mut app = app();
        let still = app.world.spawn(Transform::from_xyz(0.0, 0.0, 0.0));
        let moved = app.world.spawn(Transform::from_xyz(1.0, 0.0, 0.0));
        let gone = app.world.spawn(Transform::from_xyz(2.0, 0.0, 0.0));
        app.world.insert_resource(crate::render::Fog::default());
        app.update();
        let first = ask(&mut app, "{'cmd': 'changes'}");
        let mark = first.field("mark").and_then(Value::as_f64).unwrap();
        assert!(first.field("entities").and_then(Value::as_f64).unwrap() >= 3.0);
        // Nothing done: nothing told.
        let quiet = ask(&mut app, &format!("{{'cmd': 'changes', 'since': {mark}}}"));
        for list in ["spawned", "despawned", "added", "removed", "changed"] {
            assert_eq!(quiet.field(list), Some(&Value::List(Vec::new())), "{list}: {quiet:?}");
        }
        // Followed on from the mark that answer gave (the one asked from gave way to it).
        let mark = quiet.field("mark").and_then(Value::as_f64).unwrap();
        app.world.get_mut::<Transform>(moved).unwrap().translation.y = 5.0;
        app.world.despawn(gone);
        let new = app.world.spawn(Transform::from_xyz(9.0, 0.0, 0.0));
        app.world.insert(still, RigidBody::kinematic());
        let density = app.world.resource::<crate::render::Fog>().density;
        app.world.resource_mut::<crate::render::Fog>().density = density + 0.125;
        let told = ask(&mut app, &format!("{{'cmd': 'changes', 'since': {mark}}}"));
        let has = |list: &str, entity: Entity, component: Option<&str>| match told.field(list) {
            Some(Value::List(items)) => items.iter().any(|item| {
                item.field("entity") == Some(&Value::Int(entity.to_bits() as i64)) && component.is_none_or(|name| item.field("component") == Some(&Value::Text(name.to_owned())))
            }),
            _ => false,
        };
        assert!(has("changed", moved, Some("mira.Transform")), "{told:?}");
        let value = match told.field("changed") {
            Some(Value::List(items)) => items.iter().find(|item| item.field("entity") == Some(&Value::Int(moved.to_bits() as i64))).and_then(|item| item.get_path("value.translation.1")).and_then(Value::as_f64),
            _ => None,
        };
        assert_eq!(value, Some(5.0), "with what it is now");
        assert!(has("spawned", new, None));
        assert!(has("added", still, Some("mira.RigidBody")));
        assert!(!has("changed", still, Some("mira.Transform")), "what didn't change isn't told");
        assert!(matches!(told.field("despawned"), Some(Value::List(gone_list)) if gone_list.contains(&Value::Int(gone.to_bits() as i64))));
        assert!(matches!(told.field("resources"), Some(Value::List(resources)) if resources.iter().any(|resource| resource.field("name") == Some(&Value::Text("mira.Fog".into())))));
        // From the new mark, none of that again; the mark asked from gave way to it.
        let next = told.field("mark").and_then(Value::as_f64).unwrap();
        assert!(refused(&mut app, &format!("{{'cmd': 'changes', 'since': {mark}}}")).contains("no mark"));
        let after = ask(&mut app, &format!("{{'cmd': 'changes', 'since': {next}, 'values': false, 'limit': null}}"));
        assert_eq!(after.field("changed"), Some(&Value::List(Vec::new())));
        // Only so many told at once, with how many more.
        let base = ask(&mut app, "{'cmd': 'changes'}").field("mark").and_then(Value::as_f64).unwrap();
        for at in 0..4 {
            app.world.spawn(Transform::from_xyz(at as f32, 1.0, 0.0));
        }
        let some = ask(&mut app, &format!("{{'cmd': 'changes', 'since': {base}, 'limit': 1}}"));
        assert_eq!(some.field("more"), Some(&Value::Int(3)), "{some:?}");
        // One asker following the game, however often, holds one mark: another's stays.
        let theirs = ask(&mut app, "{'cmd': 'changes'}").field("mark").and_then(Value::as_f64).unwrap();
        let mut mine = ask(&mut app, "{'cmd': 'changes'}").field("mark").and_then(Value::as_f64).unwrap();
        for _ in 0..3 * crate::changes::MOST_MARKS {
            mine = ask(&mut app, &format!("{{'cmd': 'changes', 'since': {mine}}}")).field("mark").and_then(Value::as_f64).unwrap();
        }
        ask(&mut app, &format!("{{'cmd': 'changes', 'since': {theirs}}}"));
        // Marks past the last kept are gone.
        for _ in 0..crate::changes::MOST_MARKS {
            ask(&mut app, "{'cmd': 'changes'}");
        }
        assert!(refused(&mut app, &format!("{{'cmd': 'changes', 'since': {mine}}}")).contains("no mark"));
        assert!(refused(&mut app, "{'cmd': 'changes', 'since': -1}").contains("mark"));
        assert!(refused(&mut app, "{'cmd': 'changes', 'limit': 'many'}").contains("limit"));
    }

    /// An entity that only loses (or gains) what can be told of it is not despawned (or
    /// spawned); a resource taken away is told of.
    #[test]
    fn what_is_told_of_an_entity_alive_throughout_and_a_resource_taken_away() {
        let mut app = app();
        let bare = app.world.spawn(RigidBody::kinematic());
        let empty = app.world.spawn_empty();
        app.world.insert_resource(crate::render::Fog::default());
        let mark = ask(&mut app, "{'cmd': 'changes'}").field("mark").and_then(Value::as_f64).unwrap();
        app.world.remove::<RigidBody>(bare);
        app.world.insert(empty, RigidBody::kinematic());
        app.world.remove_resource::<crate::render::Fog>();
        let told = ask(&mut app, &format!("{{'cmd': 'changes', 'since': {mark}}}"));
        let id = |e: Entity| Value::Int(e.to_bits() as i64);
        let list = |name: &str| match told.field(name) {
            Some(Value::List(items)) => items.clone(),
            _ => Vec::new(),
        };
        assert!(!list("despawned").contains(&id(bare)), "still alive: {told:?}");
        assert!(list("removed").iter().any(|item| item.field("entity") == Some(&id(bare))), "{told:?}");
        assert!(!list("spawned").iter().any(|item| item.field("entity") == Some(&id(empty))), "it was there before: {told:?}");
        assert!(list("added").iter().any(|item| item.field("entity") == Some(&id(empty))), "{told:?}");
        assert!(list("resources").iter().any(|item| item.field("name") == Some(&Value::Text("mira.Fog".into())) && item.field("removed") == Some(&Value::Bool(true))), "{told:?}");
    }

    /// Two fingers played in at once pinch, and are bound as any finger is.
    #[test]
    fn two_fingers_are_played_in_from_outside_and_pinch() {
        use crate::actions::{Actions, Binding};
        let mut app = app();
        app.add_plugins(crate::input::InputPlugin);
        app.world.resource_mut::<Actions>().bind_axis("zoom", Binding::named("PinchIn").unwrap(), Binding::named("PinchOut").unwrap());
        ask(&mut app, "{'cmd': 'input', 'touch': [300, 500], 'touch_to': [200, 500], 'touch2': [400, 500], 'touch2_to': [500, 500], 'frames': 4}");
        let mut zoom = Vec::new();
        for _ in 0..6 {
            app.update();
            zoom.push(app.world.resource::<Actions>().value("zoom"));
        }
        assert!(zoom.contains(&1.0) && !zoom.contains(&-1.0), "{zoom:?}");
        assert_eq!(*zoom.last().unwrap(), 0.0, "lifted: still");
        assert!(refused(&mut app, "{'cmd': 'input', 'touch2': [1]}").contains("two numbers"));
        // Over a single frame, as `frames` is unless it is said: the pinch is seen, not lost
        // with the fingers' lifting.
        ask(&mut app, "{'cmd': 'input', 'touch': [300, 500], 'touch_to': [200, 500], 'touch2': [400, 500], 'touch2_to': [500, 500]}");
        let mut zoom = Vec::new();
        for _ in 0..4 {
            app.update();
            zoom.push(app.world.resource::<Actions>().value("zoom"));
        }
        assert!(zoom.contains(&1.0), "{zoom:?}");
    }

    #[test]
    fn a_finger_is_played_in_from_outside() {
        use crate::{actions::Actions, touch::Swipe};
        let mut app = app();
        app.add_plugins(crate::input::InputPlugin);
        app.world.resource_mut::<Actions>().bind("up", Swipe::Up).bind("fire", crate::actions::Binding::Tap);
        // Drawn up the screen over three frames: "up" is pressed the frame it has gone far
        // enough, and no longer.
        ask(&mut app, "{'cmd': 'input', 'touch': [300, 500], 'touch_to': [300, 380], 'frames': 3}");
        let mut pressed = Vec::new();
        for _ in 0..5 {
            app.update();
            pressed.push(app.world.resource::<Actions>().just_pressed("up"));
        }
        assert_eq!(pressed.iter().filter(|pressed| **pressed).count(), 1, "{pressed:?}");
        // Put down and lifted where it was: a tap.
        ask(&mut app, "{'cmd': 'input', 'touch': [40, 40]}");
        app.update();
        assert!(!app.world.resource::<Actions>().just_pressed("fire"));
        app.update();
        assert!(app.world.resource::<Actions>().just_pressed("fire"));
        assert!(refused(&mut app, "{'cmd': 'input', 'touch': 4}").contains("two numbers"));
    }

    #[test]
    fn a_controller_is_played_in_from_outside() {
        use crate::{
            actions::Actions,
            gamepad::{PadAxis, PadButton},
        };
        let mut app = app();
        app.add_plugins(crate::input::InputPlugin);
        app.world.resource_mut::<Actions>().bind("jump", PadButton::South).bind_stick("across", PadAxis::LeftX);
        ask(&mut app, "{'cmd': 'input', 'pad_button': 'South', 'frames': 2}");
        ask(&mut app, "{'cmd': 'input', 'pad_axis': 'LeftX', 'value': -1}");
        app.update();
        let actions = app.world.resource::<Actions>();
        assert!(actions.just_pressed("jump") && actions.value("across") == -1.0);
        app.update();
        assert!(app.world.resource::<Actions>().pressed("jump"));
        app.update();
        let actions = app.world.resource::<Actions>();
        // The button is let go; the stick stays where it was put.
        assert!(actions.just_released("jump") && actions.value("across") == -1.0);
        assert!(refused(&mut app, "{'cmd': 'input', 'pad_button': 'Turbo'}").contains("South"));
        assert!(refused(&mut app, "{'cmd': 'input', 'pad_axis': 'LeftX'}").contains("value"));
    }

    #[test]
    fn time_systems_and_signals_are_under_control() {
        let mut app = app();
        app.update();
        ask(&mut app, "{'cmd': 'pause'}");
        app.update();
        app.update();
        assert_eq!(app.world.resource::<Frames>().0, 1);
        let status = ask(&mut app, "{'cmd': 'status'}");
        assert_eq!(status.field("paused"), Some(&Value::Bool(true)));
        assert_eq!(status.field("frame"), Some(&Value::Int(1)));
        ask(&mut app, "{'cmd': 'step', 'frames': 2}");
        for _ in 0..4 {
            app.update();
        }
        assert_eq!(app.world.resource::<Frames>().0, 3);
        ask(&mut app, "{'cmd': 'resume'}");
        ask(&mut app, "{'cmd': 'time_scale', 'scale': 0.5}");
        app.update();
        assert_eq!(app.world.resource::<Frames>().0, 4);
        assert_eq!(app.world.resource::<Time>().scale(), 0.5);

        let systems = ask(&mut app, "{'cmd': 'systems', 'stage': 'update'}");
        let Some(Value::List(update)) = systems.field("Update") else {
            panic!("the Update stage: {systems:?}");
        };
        assert_eq!(update.len(), 1);
        assert_eq!(update[0].field("runs"), Some(&Value::Int(4)));
        let writes = update[0].get_path("access.resource_writes.0");
        assert!(
            matches!(writes, Some(Value::Text(name)) if name.ends_with("Frames")),
            "{writes:?}"
        );
        assert!(
            matches!(ask(&mut app, "{'cmd': 'systems'}"), Value::Map(stages) if stages.len() > 2)
        );
        assert_eq!(
            ask(&mut app, "{'cmd': 'failures'}"),
            Value::List(Vec::new())
        );

        // Stepping back: record, look at what there is, go back.
        assert!(refused(&mut app, "{'cmd': 'rewind', 'frames': 1}").contains("recording"));
        let recording = ask(
            &mut app,
            "{'cmd': 'record', 'on': true, 'every': 1, 'keep': 3}",
        );
        assert_eq!(recording.field("recording"), Some(&Value::Bool(true)));
        for _ in 0..5 {
            app.update();
        }
        let Value::List(moments) = ask(&mut app, "{'cmd': 'history'}") else {
            panic!("a list of moments");
        };
        assert_eq!(moments.len(), 3, "only the last three are kept");
        let frame = app.world.resource::<Time>().frame_count();
        let back = ask(&mut app, "{'cmd': 'rewind', 'frames': 2}");
        assert_eq!(back.field("frame"), Some(&Value::Int(frame as i64 - 2)));
        assert_eq!(
            ask(&mut app, "{'cmd': 'status'}").field("paused"),
            Some(&Value::Bool(true))
        );
        ask(&mut app, "{'cmd': 'record', 'on': false}");
        ask(&mut app, "{'cmd': 'resume'}");
        app.update();

        // The signal graph: read it, add to it, rewire it, force it.
        let graph = ask(&mut app, "{'cmd': 'signals'}");
        assert_eq!(graph.get_path("0.name"), Some(&Value::Text("warm".into())));
        assert_eq!(graph.get_path("0.value"), Some(&Value::Bool(true)));
        ask(
            &mut app,
            "{'cmd': 'signal_set', 'name': 'limit', 'value': 3}",
        );
        ask(
            &mut app,
            "{'cmd': 'signal_define', 'name': 'cold', 'op': 'not', 'inputs': ['warm']}",
        );
        ask(&mut app, "{'cmd': 'signal_define', 'name': 'long', 'op': 'held_for', 'seconds': 60, 'inputs': ['warm']}");
        app.update();
        let signals = |app: &App| {
            let s = app.world.resource::<Signals>();
            (s.is_true("cold"), s.number("limit"), s.is_true("long"))
        };
        assert_eq!(signals(&app), (false, 3.0, false));
        ask(
            &mut app,
            "{'cmd': 'signal_force', 'name': 'warm', 'value': false}",
        );
        app.update();
        assert!(signals(&app).0);
        ask(&mut app, "{'cmd': 'signal_force', 'name': 'warm'}");
        ask(
            &mut app,
            "{'cmd': 'signal_connect', 'name': 'cold', 'input': 0, 'to': 'limit'}",
        );
        app.update();
        assert!(!signals(&app).0);
        // A rule can be renamed; what reads it follows, and a source can't be.
        ask(
            &mut app,
            "{'cmd': 'signal_rename', 'name': 'cold', 'to': 'chilly'}",
        );
        assert_eq!(
            refused(
                &mut app,
                "{'cmd': 'signal_rename', 'name': 'warm', 'to': 'hot'}"
            ),
            "`warm` is a source: the game names it, and reads it by that name"
        );
        ask(
            &mut app,
            "{'cmd': 'signal_rename', 'name': 'chilly', 'to': 'cold'}",
        );
        // A question for whoever is at the app waits until it is answered there, and is
        // gone once the answer has been collected.
        let asked = ask(
            &mut app,
            "{'cmd': 'approval_ask', 'what': 'Edit', 'detail': 'src/main.rs'}",
        );
        let id = asked.field("id").and_then(Value::as_f64).unwrap() as u64;
        let waiting = format!("{{'cmd': 'approval_answer', 'id': {id}}}");
        assert_eq!(
            ask(&mut app, &waiting).field("answered"),
            Some(&Value::Bool(false))
        );
        let approvals = app.world.resource_mut::<Approvals>();
        assert_eq!(
            approvals
                .waiting()
                .map(|asked| asked.what.as_str())
                .collect::<Vec<_>>(),
            ["Edit"]
        );
        assert!(approvals.answer(id, true) && !approvals.answer(id + 1, true));
        let answered = ask(&mut app, &waiting);
        assert_eq!(answered.field("allowed"), Some(&Value::Bool(true)));
        assert_eq!(
            refused(&mut app, &waiting),
            format!("nothing numbered {id} was asked")
        );
        ask(&mut app, "{'cmd': 'signal_remove', 'name': 'long'}");
        assert_eq!(
            refused(
                &mut app,
                "{'cmd': 'signal_force', 'name': 'long', 'value': true}"
            ),
            "there is no signal `long`"
        );
        assert!(refused(
            &mut app,
            "{'cmd': 'signal_define', 'name': 'x', 'op': 'xor'}"
        )
        .contains("xor"));
    }

    #[test]
    fn the_signal_graph_is_drawn_as_a_tree() {
        let mut app = app();
        let signals = app.world.resource_mut::<Signals>();
        signals.set("limit", 3.0);
        signals.set("always", true);
        signals.define("ready", Op::And, ["warm", "always", "gone"]);
        signals.define("tick", Op::Not, ["tock"]);
        signals.define("tock", Op::Or, ["tick", "ready"]);
        for _ in 0..4 {
            app.update();
        }
        app.world
            .resource_mut::<Signals>()
            .force("always", Some(Signal::Bool(false)));
        app.update();
        let graph = ask(&mut app, "{'cmd': 'signals'}");
        let drawn = signals_text(&graph);
        let lines: Vec<&str> = drawn.lines().collect();
        assert_eq!(lines[0], "● limit = 3  (constant)");
        // `tick` and `tock` read each other, so nothing is above them: the first line that
        // isn't `limit` must still reach every node.
        for name in ["warm", "always", "ready", "tick", "tock", "gone"] {
            assert!(drawn.contains(name), "{name} is missing from:\n{drawn}");
        }
        assert!(
            drawn.contains("○ always = false  (constant) * !"),
            "{drawn}"
        );
        assert!(drawn.contains("? gone  (no such signal)"), "{drawn}");
        assert!(
            drawn.contains("↺ "),
            "the circle is closed, not followed for ever:\n{drawn}"
        );
        assert!(drawn.contains("├─ ") && drawn.contains("└─ "), "{drawn}");
        assert_eq!(signals_text(&Value::Null), "");
    }

    /// A picture from a viewpoint is refused, saying why, by a game that draws nothing, or
    /// asked for from nowhere in particular.
    #[test]
    fn a_picture_from_a_viewpoint_says_why_it_cant_be() {
        let mut app = app();
        assert!(refused(&mut app, "{'cmd': 'screenshot_from', 'path': 'x.png', 'from': [0, 5, 5], 'at': [0, 0, 0]}").contains("draws nothing"));
        assert!(refused(&mut app, "{'cmd': 'screenshot_from', 'path': 'x.png', 'from': [0, 5], 'at': [0, 0, 0]}").contains("three numbers"));
        assert!(refused(&mut app, "{'cmd': 'screenshot_from', 'path': 'x.png', 'at': [0, 0, 0]}").contains("`from`"));
    }

    /// A signal that is no number (NaN) is told of once, not again every frame.
    #[test]
    fn a_signal_that_is_no_number_is_news_once() {
        let mut app = app();
        app.world.resource_mut::<Signals>().set("speed", f64::NAN);
        app.update();
        let mut known = Known::of(&app);
        // News of the speed only: the test's game has signals of its own.
        let mut news = move |app: &App| known.news(app).into_iter().filter(|event| event.field("name") == Some(&Value::Text("speed".to_owned()))).count();
        app.world.resource_mut::<Signals>().set("speed", 1.0);
        app.update();
        assert_eq!(news(&app), 1, "a change is news");
        app.world.resource_mut::<Signals>().set("speed", f64::NAN);
        app.update();
        assert_eq!(news(&app), 1, "and back");
        app.update();
        assert_eq!(news(&app), 0, "the same NaN is no news");
        app.update();
        assert_eq!(news(&app), 0);
    }

    /// An agent reads and writes the game's scripts by name, and only those: a new one is
    /// made in the scripts' folder, and a name reaching elsewhere is refused.
    #[test]
    fn scripts_are_read_and_written_by_name() {
        let mut app = app();
        let folder = std::env::temp_dir().join(format!("mira-remote-scripts-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        app.load_scripts(&folder).unwrap();
        let written = ask(&mut app, "{'cmd': 'script_write', 'script': 'Chase.idl', 'text': 'use Mira as M'}");
        assert_eq!(written.field("new"), Some(&Value::Bool(true)));
        let read = ask(&mut app, "{'cmd': 'script_read', 'script': 'chase'}");
        assert_eq!(read.field("text"), Some(&Value::Text("use Mira as M".to_owned())));
        assert!(refused(&mut app, "{'cmd': 'script_write', 'script': '../Chase.idl', 'text': 'x'}").contains(".idl"));
        assert!(refused(&mut app, "{'cmd': 'script_read', 'script': 'nothing'}").contains("Chase.idl"));
        assert!(refused(&mut app, "{'cmd': 'script_write', 'script': 'Chase.idl'}").contains("`text`"));
        let _ = std::fs::remove_dir_all(&folder);
    }

    /// A watcher that falls behind the renames the game keeps is told how many it missed,
    /// then those still kept, each once.
    #[test]
    fn renames_let_go_before_they_are_told_are_counted() {
        let mut app = app();
        let mut known = Known::of(&app);
        let script = std::path::Path::new("Shapes.idl");
        for at in 0..40 {
            app.tell_renamed(script, "value:area", &format!("a{at}"), None);
        }
        let news = known.news(&app);
        let kinds: Vec<&Value> = news.iter().filter_map(|event| event.field("event")).collect();
        assert_eq!(kinds[0], &Value::Text("script_renames_skipped".into()), "{news:?}");
        assert_eq!(news[0].field("renames"), Some(&Value::Int(8)));
        assert_eq!(kinds.iter().filter(|kind| **kind == &Value::Text("script_renamed".into())).count(), 32);
        assert!(known.news(&app).is_empty(), "each once");
        app.tell_renamed(script, "value:a39", "b", Some("no".into()));
        let news = known.news(&app);
        assert_eq!(news.len(), 1, "{news:?}");
        assert_eq!(news[0].field("event"), Some(&Value::Text("script_rename_refused".into())));
    }

    /// An agent renames a definition in an Idyll script: begun at once, done beside the game,
    /// told of when it is (made, or refused and why), and the script written only when made.
    #[test]
    fn an_agent_renames_in_a_script_and_is_told_how_it_went() {
        if std::process::Command::new(crate::plugin::scripts::idyll()).arg("--version").output().is_err() {
            assert!(std::env::var("MIRA_REQUIRE_IDYLL").as_deref() != Ok("1"), "Idyll is required but could not be run");
            eprintln!("skipped: no Idyll here");
            return;
        }
        let mut app = app();
        let folder = std::env::temp_dir().join(format!("mira-remote-rename-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        app.load_scripts(&folder).unwrap();
        // Not built while it is renamed in: this is about the rename.
        app.native_plugins().hot_reload = false;
        let text = "area : Float -> Float\narea r = r * r\n\ntwice : Float -> Float\ntwice x = area x + area x\n";
        ask(&mut app, &format!("{{'cmd': 'script_write', 'script': 'Shapes.idl', 'text': '{}'}}", text.replace('\n', "\\n")));
        let mut known = Known::of(&app);
        let mut told = |app: &mut App| {
            let began = std::time::Instant::now();
            loop {
                app.update();
                let news: Vec<Value> = known.news(app).into_iter().filter(|event| matches!(event.field("event"), Some(Value::Text(kind)) if kind.starts_with("script_rename"))).collect();
                if !news.is_empty() {
                    return news;
                }
                assert!(began.elapsed() < Duration::from_secs(180), "never told");
                std::thread::sleep(Duration::from_millis(20));
            }
        };
        let begun = ask(&mut app, "{'cmd': 'script_rename', 'script': 'Shapes.idl', 'id': 'value:area', 'to': 'square'}");
        assert_eq!(begun.field("renaming"), Some(&Value::Bool(true)));
        // One at a time in a script.
        assert!(refused(&mut app, "{'cmd': 'script_rename', 'script': 'Shapes.idl', 'id': 'value:twice', 'to': 'double'}").contains("already"));
        let news = told(&mut app);
        assert_eq!(news.len(), 1, "{news:?}");
        assert_eq!(news[0].field("event"), Some(&Value::Text("script_renamed".into())), "{news:?}");
        assert_eq!(news[0].field("id"), Some(&Value::Text("value:area".into())));
        let written = std::fs::read_to_string(folder.join("Shapes.idl")).unwrap();
        assert_eq!(written, text.replace("area", "square"));
        // A name a parameter would take over (`twice`'s `x`): refused, saying why, and
        // nothing written.
        ask(&mut app, "{'cmd': 'script_rename', 'script': 'shapes', 'id': 'value:square', 'to': 'x'}");
        let news = told(&mut app);
        assert_eq!(news[0].field("event"), Some(&Value::Text("script_rename_refused".into())), "{news:?}");
        assert!(matches!(news[0].field("problem"), Some(Value::Text(why)) if !why.is_empty()));
        assert_eq!(std::fs::read_to_string(folder.join("Shapes.idl")).unwrap(), written);
        assert!(refused(&mut app, "{'cmd': 'script_rename', 'script': 'nothing', 'id': 'value:a', 'to': 'b'}").contains("Shapes.idl"));
        assert!(refused(&mut app, "{'cmd': 'script_rename', 'script': 'Shapes.idl', 'id': 'value:a'}").contains("`to`"));
        let _ = std::fs::remove_dir_all(&folder);
    }

    /// An agent saves what is in the world as a prefab and places it again; a name that
    /// would reach out of the prefabs' folder is refused, and one there already is saved
    /// over only when asked.
    #[test]
    fn what_is_in_the_world_is_saved_as_a_prefab() {
        use crate::prefab::{PrefabInstance, PrefabPlugin, Prefabs};
        let mut app = app();
        let root = std::env::temp_dir().join(format!("mira-save-prefab-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        app.world.insert_resource(crate::asset_server::AssetServer::new(&root));
        app.register_type::<crate::transform::Name>().register_type::<crate::transform::Parent>();
        let cart = app.world.spawn((Transform::from_xyz(1.0, 0.0, 0.0), crate::transform::Name::new("Cart")));
        app.world.spawn((Transform::from_xyz(0.0, 1.0, 0.0), crate::transform::Name::new("Wheel"), crate::transform::Parent(cart)));
        app.update();
        let bits = cart.to_bits();
        for bad in ["../away", "a/b", "a.json", "", "CON", " x"] {
            let why = refused(&mut app, &format!("{{'cmd': 'save_prefab', 'entity': {bits}, 'name': '{bad}'}}"));
            assert!(why.contains("plain name"), "{bad}: {why}");
        }
        assert!(!root.parent().unwrap().join("away.json").exists());
        let saved = ask(&mut app, &format!("{{'cmd': 'save_prefab', 'entity': {bits}, 'name': 'cart'}}"));
        assert_eq!(saved.field("prefab"), Some(&Value::Text("prefabs/cart.json".to_owned())));
        assert_eq!(saved.field("entities"), Some(&Value::Int(2)));
        assert!(root.join("prefabs").join("cart.json").exists());
        let again = refused(&mut app, &format!("{{'cmd': 'save_prefab', 'entity': {bits}, 'name': 'cart'}}"));
        assert!(again.contains("replace"), "{again}");
        ask(&mut app, &format!("{{'cmd': 'save_prefab', 'entity': {bits}, 'name': 'cart', 'replace': true}}"));
        let saved = std::fs::read_to_string(root.join("prefabs").join("cart.json")).unwrap();
        // Nothing that would leave it empty, or holding only itself, is saved over it.
        let ghost = app.world.spawn((Transform::IDENTITY, crate::reflect::NotSaved));
        let why = refused(&mut app, &format!("{{'cmd': 'save_prefab', 'entity': {}, 'name': 'cart', 'replace': true}}", ghost.to_bits()));
        assert!(why.contains("not one that is saved"), "{why}");
        let bare = app.world.spawn_empty();
        let why = refused(&mut app, &format!("{{'cmd': 'save_prefab', 'entity': {}, 'name': 'cart', 'replace': true}}", bare.to_bits()));
        assert!(why.contains("nothing registered"), "{why}");
        app.register_type::<PrefabInstance>();
        let placed_here = app.world.spawn((Transform::IDENTITY, PrefabInstance::new("prefabs/cart.json")));
        let why = refused(&mut app, &format!("{{'cmd': 'save_prefab', 'entity': {}, 'name': 'cart', 'replace': true}}", placed_here.to_bits()));
        assert!(why.contains("itself"), "{why}");
        app.world.despawn(placed_here);
        assert_eq!(std::fs::read_to_string(root.join("prefabs").join("cart.json")).unwrap(), saved, "the prefab is as it was");

        // Placed again, it is built from the file: the cart and its wheel.
        app.add_plugins(PrefabPlugin);
        assert!(app.world.contains_resource::<Prefabs>());
        let placed = ask(&mut app, "{'cmd': 'spawn_prefab', 'prefab': 'prefabs/cart.json', 'at': [5, 0, 0]}");
        let instance = Entity::from_bits(placed.as_f64().unwrap() as u64);
        assert!(app.world.get::<PrefabInstance>(instance).is_some());
        let names = |app: &mut App| app.world.query::<&crate::transform::Name>().iter().filter(|name| name.0 == "Wheel").count();
        let before = names(&mut app);
        for _ in 0..3 {
            app.update();
        }
        assert_eq!(names(&mut app), before + 1, "the wheel came with it");

        // Saved again with more in it, what is placed from then on has it at once, even with
        // files not watched.
        app.world.resource_mut::<Prefabs>().hot_reload = false;
        app.world.spawn((Transform::IDENTITY, crate::transform::Name::new("Wheel"), crate::transform::Parent(cart)));
        ask(&mut app, &format!("{{'cmd': 'save_prefab', 'entity': {bits}, 'name': 'cart', 'replace': true}}"));
        let before = names(&mut app);
        ask(&mut app, "{'cmd': 'spawn_prefab', 'prefab': 'prefabs/cart.json', 'at': [9, 0, 0]}");
        for _ in 0..3 {
            app.update();
        }
        // The new instance has two wheels, and the one placed before is rebuilt with two.
        assert_eq!(names(&mut app), before + 3, "placed as it was saved last");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// An agent puts a scene file into the world, places a prefab, and reads how the game's
    /// scripts stand.
    #[test]
    fn scenes_prefabs_and_scripts_are_reached() {
        use crate::prefab::{PrefabInstance, Prefabs};
        let mut app = app();
        app.register_type::<crate::transform::Name>();
        let file = std::env::temp_dir().join(format!("mira-load-scene-{}.json", std::process::id()));
        std::fs::write(
            &file,
            r#"{"version": 1, "entities": [{"id": 1, "components": {"mira.Name": "Crate", "mira.Transform": {"translation": [1, 2, 3], "rotation": [0, 0, 0, 1], "scale": [1, 1, 1]}}}, {"id": 2, "components": {"game.Unknown": 1}}]}"#,
        )
        .unwrap();
        let before = app.world.entity_count();
        let loaded = ask(&mut app, &format!("{{'cmd': 'load_scene', 'path': '{}'}}", file.display().to_string().replace('\\', "/")));
        assert_eq!(app.world.entity_count(), before + 2);
        assert!(matches!(loaded.field("entities"), Some(Value::List(made)) if made.len() == 2));
        assert!(matches!(loaded.field("left_out"), Some(Value::List(left)) if left.len() == 1), "{loaded:?}");
        assert!(refused(&mut app, "{'cmd': 'load_scene', 'path': 'no/such/scene.json'}").contains("no/such"));
        let _ = std::fs::remove_file(&file);

        app.init_resource::<Prefabs>();
        let placed = ask(&mut app, "{'cmd': 'spawn_prefab', 'prefab': 'prefabs/crate.json', 'at': [4, 0, 2]}");
        let entity = Entity::from_bits(placed.as_f64().unwrap() as u64);
        assert_eq!(app.world.get::<PrefabInstance>(entity).map(|instance| instance.prefab.as_str()), Some("prefabs/crate.json"));
        assert_eq!(app.world.get::<Transform>(entity).unwrap().translation, glam::Vec3::new(4.0, 0.0, 2.0));
        assert!(refused(&mut app, "{'cmd': 'spawn_prefab', 'prefab': 'x', 'at': [1, 2]}").contains("three numbers"));

        let scripts = ask(&mut app, "{'cmd': 'scripts'}");
        assert_eq!(scripts.field("scripts"), Some(&Value::List(Vec::new())));
        assert_eq!(scripts.field("plugins"), Some(&Value::List(Vec::new())));
    }

    #[test]
    fn a_command_in_an_http_body_is_not_carried_out() {
        // What a web page's `fetch` to this port would send: the headers fail as JSON, and
        // the body must not then be run as a command.
        let mut app = app();
        let address = app.listen_for_debugger("127.0.0.1:0").unwrap();
        let mut stream = TcpStream::connect(address).unwrap();
        stream
            .write_all(b"POST / HTTP/1.1
Host: 127.0.0.1
Content-Type: text/plain
Content-Length: 17

{\"cmd\": \"pause\"}
")
            .unwrap();
        for _ in 0..50 {
            app.update();
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(!app.world.resource::<Live>().is_paused());
        // And the connection was let go.
        assert!(app.debug.as_ref().unwrap().clients.is_empty());
    }

    #[test]
    fn debuggers_are_answered_on_this_machine_only() {
        let refused = app().listen_for_debugger("0.0.0.0:0").unwrap_err();
        assert_eq!(refused.kind(), ErrorKind::InvalidInput);
    }

    #[test]
    fn a_huge_time_scale_does_not_stop_the_game() {
        let mut app = app();
        app.world.resource_mut::<Time>().set_fixed_step(None);
        app.update();
        assert!(refused(&mut app, "{'cmd': 'time_scale', 'scale': 1e300}").contains("finite"));
        ask(&mut app, "{'cmd': 'time_scale', 'scale': 1e30}");
        for _ in 0..3 {
            app.update();
            std::thread::sleep(Duration::from_millis(2));
        }
        let scale = app.world.resource::<Time>().scale();
        assert!(scale.is_finite() && scale <= Time::MAX_SCALE, "{scale}");
    }

    #[test]
    fn a_long_swipe_is_kept_to_a_bound() {
        let mut app = app();
        app.add_plugins(crate::input::InputPlugin);
        app.update();
        let started = std::time::Instant::now();
        ask(&mut app, "{'cmd': 'input', 'touch': [0, 0], 'touch_to': [9, 0], 'frames': 1e12}");
        assert!(started.elapsed() < Duration::from_secs(1), "{:?}", started.elapsed());
    }

    #[test]
    fn a_line_with_no_end_is_not_kept_forever() {
        let mut app = app();
        let address = app.listen_for_debugger("127.0.0.1:0").unwrap();
        let writer = std::thread::spawn(move || {
            let mut stream = TcpStream::connect(address).unwrap();
            let block = vec![b'x'; 1 << 20];
            for _ in 0..(MAX_LINE >> 20) + 8 {
                if stream.write_all(&block).is_err() {
                    return;
                }
            }
        });
        let mut most = 0;
        // Until the writer is done and the client let go, by time and not by a count of
        // frames: under load the frames can run out first.
        let began = std::time::Instant::now();
        while began.elapsed() < Duration::from_secs(60) {
            app.update();
            let server = app.debug.as_ref().unwrap();
            most = most.max(server.clients.iter().map(|client| client.unread.len()).sum::<usize>());
            if writer.is_finished() && server.clients.is_empty() {
                break;
            }
        }
        let let_go = app.debug.as_ref().unwrap().clients.is_empty();
        // The server goes before the writer is waited for: a writer still writing to a
        // connection nobody reads would otherwise be waited for for ever.
        drop(app);
        let _ = writer.join();
        assert!(most <= MAX_LINE + 4096 + 4096, "{most}");
        assert!(let_go, "the client was never let go");
    }

    #[test]
    fn a_client_that_never_reads_does_not_hold_up_the_game() {
        let mut app = app();
        let address = app.listen_for_debugger("127.0.0.1:0").unwrap();
        let mut stream = TcpStream::connect(address).unwrap();
        // Enough answers to fill the connection's buffers many times over: waiting on each
        // once they are full, as the server once did, would take minutes.
        let requests = "{\"cmd\": \"systems\"}
".repeat(1000);
        let writer = std::thread::spawn(move || {
            let _ = stream.write_all(requests.as_bytes());
            // Kept open, and never read.
            std::thread::sleep(Duration::from_secs(5));
            drop(stream);
        });
        let started = std::time::Instant::now();
        for _ in 0..20 {
            app.update();
        }
        assert!(started.elapsed() < Duration::from_secs(10), "{:?}", started.elapsed());
        drop(writer);
    }

    #[test]
    fn a_debugger_connects_over_a_socket() {
        let mut app = app();
        let address = app.listen_for_debugger("127.0.0.1:0").unwrap();
        let mut stream = TcpStream::connect(address).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        // Two requests in one write, and the start of a third.
        stream
            .write_all(b"{\"cmd\": \"pause\"}\n{\"id\": 2, \"cmd\": \"status\"}\n{\"cmd\": \"res")
            .unwrap();
        let mut answers = BufReader::new(stream.try_clone().unwrap());
        let mut read = |app: &mut App| {
            // The game answers between frames; give the bytes a moment to arrive.
            let mut line = String::new();
            for _ in 0..200 {
                app.update();
                answers
                    .get_mut()
                    .set_read_timeout(Some(Duration::from_millis(20)))
                    .unwrap();
                if answers.read_line(&mut line).is_ok() && line.ends_with('\n') {
                    break;
                }
            }
            json::parse(&line).unwrap_or_else(|_| panic!("an answer, not {line:?}"))
        };
        assert_eq!(read(&mut app).field("ok"), Some(&Value::Bool(true)));
        let status = read(&mut app);
        assert_eq!(status.field("id"), Some(&Value::Int(2)));
        assert_eq!(status.get_path("ok.paused"), Some(&Value::Bool(true)));
        stream.write_all(b"ume\"}\n").unwrap();
        assert_eq!(read(&mut app).field("ok"), Some(&Value::Bool(true)));
        assert!(!app.world.resource::<Live>().is_paused());

        // Hanging up is noticed, and the game carries on.
        drop(answers);
        drop(stream);
        for _ in 0..50 {
            app.update();
            if app.debug.as_ref().unwrap().clients.is_empty() {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(app.debug.as_ref().unwrap().clients.is_empty());
    }
    /// Warnings and errors logged are news, each once; lines that say less are not; and a
    /// flood of them is told up to a point, then how many more there were.
    #[test]
    fn warnings_and_errors_logged_are_news() {
        let _writing = crate::logging::writing_to_the_log();
        let app = app();
        let mut known = Known::of(&app);
        let ours = |news: Vec<Value>| -> Vec<Value> {
            news.into_iter()
                .filter(|event| matches!(event.field("text"), Some(Value::Text(text)) if text.starts_with("logged-news")))
                .collect()
        };
        crate::logging::keep(log::Level::Info, "game", "logged-news: only said".into());
        crate::logging::keep(log::Level::Warn, "game", "logged-news: careful".into());
        crate::logging::keep(log::Level::Error, "game", "logged-news: broken".into());
        let told = ours(known.news(&app));
        assert_eq!(told.len(), 2, "{told:?}");
        assert_eq!(told[0].field("level"), Some(&Value::Text("warn".into())));
        assert_eq!(told[0].field("from"), Some(&Value::Text("game".into())));
        assert_eq!(told[1].field("level"), Some(&Value::Text("error".into())));
        assert!(ours(known.news(&app)).is_empty(), "each once");
        for n in 0..100 {
            crate::logging::keep(log::Level::Warn, "game", format!("logged-news: {n}"));
        }
        let told = known.news(&app);
        let lines = told.iter().filter(|event| event.field("event") == Some(&Value::Text("log".into()))).count();
        assert!(lines <= MOST_LINES_TOLD, "{lines}");
        let skipped = told.iter().find(|event| event.field("event") == Some(&Value::Text("log_skipped".into()))).expect("told how many more");
        assert!(matches!(skipped.field("lines"), Some(Value::Int(n)) if *n >= 100 - MOST_LINES_TOLD as i64));
    }

    #[test]
    fn a_watching_client_is_told_what_happens() {
        let _writing = crate::logging::writing_to_the_log();
        fn fragile(broken: Option<Res<Broken>>) {
            assert!(broken.is_none(), "it broke");
        }
        struct Broken;

        let mut app = app();
        app.world.resource_mut::<Live>().catch_failures = true;
        app.add_systems(Stage::Update, fragile);
        let address = app.listen_for_debugger("127.0.0.1:0").unwrap();
        let mut stream = TcpStream::connect(address).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_millis(20)))
            .unwrap();
        let mut lines = BufReader::new(stream.try_clone().unwrap());
        // Runs frames until a whole line has arrived, or says what did instead.
        // Lines other tests log (into the one log of the program) are news too: passed over.
        let mut next = |app: &mut App| {
            let mut line = String::new();
            for _ in 0..300 {
                app.update();
                if lines.read_line(&mut line).is_ok() && line.ends_with('\n') {
                    let told = json::parse(&line).unwrap();
                    match told.field("event") {
                        Some(Value::Text(kind)) if kind.starts_with("log") => line.clear(),
                        _ => return told,
                    }
                }
            }
            panic!("nothing arrived; so far {line:?}");
        };
        let event = |value: &Value| match value.field("event") {
            Some(Value::Text(kind)) => kind.clone(),
            _ => panic!("not an event: {value:?}"),
        };

        stream
            .write_all(b"{\"id\": 1, \"cmd\": \"watch\"}\n")
            .unwrap();
        assert_eq!(next(&mut app).field("ok"), Some(&Value::Bool(true)));
        // `warm` comes true on its own as the frames go by: the first thing worth telling.
        let told = next(&mut app);
        assert_eq!(event(&told), "signal");
        assert_eq!(told.field("name"), Some(&Value::Text("warm".into())));
        assert_eq!(told.field("value"), Some(&Value::Bool(true)));

        // A system fails: the failure with its stack, then the pause it caused.
        app.world.insert_resource(Broken);
        let told = next(&mut app);
        assert_eq!(event(&told), "failure");
        assert_eq!(
            told.get_path("failure.message"),
            Some(&Value::Text("it broke".into()))
        );
        assert_eq!(event(&next(&mut app)), "paused");

        // Requests are still answered on the same connection, in among the news.
        app.world.remove_resource::<Broken>();
        stream.write_all(b"{\"cmd\": \"resume\"}\n").unwrap();
        assert_eq!(next(&mut app).field("ok"), Some(&Value::Bool(true)));
        assert_eq!(event(&next(&mut app)), "resumed");
        // And no more once it asks not to be told.
        stream
            .write_all(b"{\"cmd\": \"watch\", \"on\": false}\n")
            .unwrap();
        assert_eq!(next(&mut app).field("ok"), Some(&Value::Bool(false)));
        app.world.resource_mut::<Signals>().set("quiet", true);
        stream
            .write_all(b"{\"id\": 9, \"cmd\": \"status\"}\n")
            .unwrap();
        assert_eq!(
            next(&mut app).field("id"),
            Some(&Value::Int(9)),
            "the next line is the answer"
        );
        assert!(refused(&mut app, "{'cmd': 'watch'}").contains("stays open"));
    }
    /// What is drawn is told with its size, and what is behind something else drawn, from
    /// where the camera is, is told as hidden behind it (after what can be seen); a box the
    /// camera is inside hides nothing.
    #[test]
    fn the_scene_says_how_big_things_are_and_what_hides_what() {
        use crate::{
            assets::Assets,
            render::{Camera, Mesh, Mesh3d},
        };
        let mut app = app();
        app.register_type::<Camera>().register_type::<Mesh3d>();
        app.world.init_resource::<Assets<Mesh>>();
        let cube = app.world.resource_mut::<Assets<Mesh>>().add(Mesh::cube(1.0));
        app.world.spawn((Transform::from_xyz(0.0, 0.0, 0.0), Camera::default()));
        let wall = app.world.spawn((Transform::from_xyz(0.0, 0.0, -5.0).with_scale(glam::Vec3::new(4.0, 3.0, 0.5)), Mesh3d(cube)));
        let behind = app.world.spawn((Transform::from_xyz(0.0, 0.0, -10.0), Mesh3d(cube)));
        let beside = app.world.spawn((Transform::from_xyz(6.0, 0.0, -10.0), Mesh3d(cube)));
        // A room about the camera: it hides nothing.
        app.world.spawn((Transform::from_xyz(0.0, 0.0, 0.0).with_scale(glam::Vec3::splat(100.0)), Mesh3d(cube)));
        app.update();
        let Value::Text(words) = ask(&mut app, "{'cmd': 'describe'}") else { panic!("text") };
        let line = |entity: Entity| words.lines().find(|line| line.starts_with(&format!("#{} ", entity.to_bits()))).unwrap_or_else(|| panic!("{entity:?} in {words}"));
        let size = |entity: Entity| {
            let line = line(entity);
            let at = line.find("size ").unwrap_or_else(|| panic!("{line}")) + 5;
            line[at..].split(',').next().unwrap().to_owned()
        };
        assert_eq!(size(wall), format!("{:.1}×{:.1}×{:.1}", 4.0, 3.0, 0.5), "{words}");
        assert_eq!(size(behind), "1.0×1.0×1.0");
        assert!(line(behind).contains(&format!("hidden behind #{}", wall.to_bits())), "{words}");
        assert!(!line(beside).contains("hidden"), "{words}");
        assert!(!line(wall).contains("hidden"), "the room the camera is in hides nothing: {words}");
        assert!(words.contains("of them hidden behind others"), "{words}");
        // What can be seen is told before what is hidden.
        let order = |entity: Entity| words.lines().position(|text| text == line(entity)).unwrap();
        assert!(order(wall) < order(behind) && order(beside) < order(behind), "{words}");
    }

    /// What hides what is in front of all of a thing, not only of its middle; two that
    /// overlap don't hide each other; and what is hidden is told before what is off screen,
    /// nearest first.
    #[test]
    fn only_what_is_in_front_of_all_of_a_thing_hides_it() {
        use crate::{
            assets::Assets,
            render::{Camera, Mesh, Mesh3d},
        };
        let mut app = app();
        app.register_type::<Camera>().register_type::<Mesh3d>();
        app.world.init_resource::<Assets<Mesh>>();
        let (small, big) = {
            let meshes = app.world.resource_mut::<Assets<Mesh>>();
            (meshes.add(Mesh::cube(1.0)), meshes.add(Mesh::cube(2.0)))
        };
        app.world.spawn((Transform::from_xyz(0.0, 0.0, 0.0), Camera::default()));
        // Two overlapping: the front one is seen, the back one hidden behind it.
        let front = app.world.spawn((Transform::from_xyz(0.0, 0.0, -10.0), Mesh3d(big)));
        let back = app.world.spawn((Transform::from_xyz(0.0, 0.0, -10.5), Mesh3d(big)));
        // A small thing before a broad wall's middle hides none of it.
        let wall = app.world.spawn((Transform::from_xyz(3.0, 0.0, -30.0).with_scale(glam::Vec3::new(20.0, 20.0, 1.0)), Mesh3d(small)));
        app.world.spawn((Transform::from_xyz(3.0, 0.0, -20.0), Mesh3d(small)));
        // Two behind a broad near screen, and one behind the camera.
        app.world.spawn((Transform::from_xyz(-6.0, 0.0, -5.0).with_scale(glam::Vec3::new(8.0, 3.0, 0.5)), Mesh3d(small)));
        let near = app.world.spawn((Transform::from_xyz(-6.0, 0.0, -9.0), Mesh3d(small)));
        let far = app.world.spawn((Transform::from_xyz(-6.0, 0.0, -12.0), Mesh3d(small)));
        let behind_camera = app.world.spawn(Transform::from_xyz(0.0, 0.0, 8.0));
        app.update();
        let Value::Text(words) = ask(&mut app, "{'cmd': 'describe', 'limit': 100}") else { panic!("text") };
        let line = |entity: Entity| words.lines().find(|line| line.starts_with(&format!("#{} ", entity.to_bits()))).unwrap_or_else(|| panic!("{entity:?} in {words}"));
        assert!(!line(front).contains("hidden"), "{words}");
        assert!(line(back).contains(&format!("hidden behind #{}", front.to_bits())), "{words}");
        assert!(!line(wall).contains("hidden"), "a small thing before its middle: {words}");
        assert!(line(near).contains("hidden") && line(far).contains("hidden"), "{words}");
        let order = |entity: Entity| words.lines().position(|text| text == line(entity)).unwrap();
        assert!(order(near) < order(behind_camera) && order(far) < order(behind_camera), "hidden before off screen: {words}");
        assert!(order(near) < order(far), "nearest hidden first: {words}");
        assert!(!words.contains("worked out only so far"));
    }

    #[test]
    fn the_scene_is_described_in_words() {
        use crate::render::{Camera, Material};

        let mut app = app();
        app.register_type::<Camera>().register_type::<Material>();
        let camera = app
            .world
            .spawn((Transform::from_xyz(0.0, 1.0, 0.0), Camera::default()));
        let ahead = app
            .world
            .spawn((Transform::from_xyz(0.0, 1.0, -5.0), Material::default()));
        let far = app.world.spawn(Transform::from_xyz(0.2, 1.0, -40.0));
        let aside = app.world.spawn(Transform::from_xyz(-300.0, 1.0, -5.0));
        let behind = app.world.spawn(Transform::from_xyz(0.0, 1.0, 8.0));
        let low = app.world.spawn(Transform::from_xyz(3.0, -1.0, -6.0));
        app.update();

        let Value::Text(words) = ask(&mut app, "{'cmd': 'describe'}") else {
            panic!("text");
        };
        let lines: Vec<&str> = words.lines().collect();
        assert_eq!(lines[0], "frame 1, running, 6 entities");
        assert!(
            lines[1].starts_with(&format!(
                "camera #{} at (0.0, 1.0, 0.0) looking along (0.00, 0.00, -1.00)",
                camera.to_bits()
            )),
            "{}",
            lines[1]
        );
        assert_eq!(lines[2], "5 placed entities, 3 on screen");
        // On screen first, nearest first; then the rest, nearest first.
        let line = |entity: Entity| {
            let tag = format!("#{} ", entity.to_bits());
            lines
                .iter()
                .position(|line| line.starts_with(&tag))
                .unwrap_or_else(|| panic!("{tag} in {words}"))
        };
        assert_eq!(
            [line(ahead), line(low), line(far), line(behind), line(aside)],
            [3, 4, 5, 6, 7],
            "{words}"
        );
        assert_eq!(
            lines[3],
            format!(
                "#{} at (0.0, 1.0, -5.0), 5.0 away, on screen, middle centre: Material",
                ahead.to_bits()
            )
        );
        assert!(
            lines[4].contains("on screen, bottom right: nothing registered"),
            "{}",
            lines[4]
        );
        assert!(
            lines[6].contains("behind the camera") && lines[7].contains("out of view to the left"),
            "{words}"
        );

        // A long scene is cut short, and says so; with no camera, it still says what is where.
        let Value::Text(short) = ask(&mut app, "{'cmd': 'describe', 'limit': 2}") else {
            panic!("text");
        };
        assert!(
            short.ends_with("… and 3 more (raise `limit` to list them)\n"),
            "{short}"
        );
        app.world.despawn(camera);
        let Value::Text(blind) = ask(&mut app, "{'cmd': 'describe'}") else {
            panic!("text");
        };
        assert!(
            blind.contains("no active camera") && blind.contains("not drawn"),
            "{blind}"
        );
    }
    #[test]
    fn the_passes_that_draw_a_frame_are_told_in_order() {
        use crate::render::{Pass, RenderGraph};
        fn nothing(_: &mut crate::ecs::World, _: &mut crate::render::PassContext) {}

        let mut app = app();
        // Without a renderer there is nothing to tell.
        assert!(refused(&mut app, "{'cmd': 'passes'}").contains("no renderer"));

        let mut graph = RenderGraph::default();
        graph
            .add(Pass::new("post", nothing).reads(&["scene"]).writes(&["frame"]))
            .add(Pass::new("main", nothing).writes(&["scene"]));
        graph.timed([("main", std::time::Duration::from_micros(250))]);
        graph.timed_on_card([("main", std::time::Duration::from_micros(7000))]);
        app.world.insert_resource(graph);
        let told = ask(&mut app, "{'cmd': 'passes'}");
        let Some(Value::List(passes)) = told.field("passes") else {
            panic!("passes: {told:?}");
        };
        let names: Vec<_> = passes.iter().map(|pass| pass.field("name").cloned()).collect();
        assert_eq!(names, [Some(Value::Text("main".into())), Some(Value::Text("post".into()))]);
        assert_eq!(passes[0].field("micros"), Some(&Value::Int(250)));
        assert_eq!(passes[1].field("micros"), Some(&Value::Null));
        assert_eq!(passes[0].field("card_micros"), Some(&Value::Int(7000)));
        assert_eq!(passes[1].field("card_micros"), Some(&Value::Null));
        assert_eq!(passes[1].field("reads"), Some(&Value::List(vec![Value::Text("scene".into())])));
    }

    #[test]
    fn state_that_cannot_be_seen_is_reported() {
        struct Secret(#[allow(dead_code)] u32);
        impl crate::ecs::Component for Secret {}
        struct Hidden;

        let mut app = app();
        app.world.spawn((Transform::IDENTITY, Secret(1)));
        app.world.spawn(Secret(2));
        app.world.insert_resource(Hidden);
        app.update();
        let report = ask(&mut app, "{'cmd': 'unregistered'}");
        let Some(Value::List(components)) = report.field("components") else {
            panic!("components: {report:?}");
        };
        let named = |part: &str| {
            components.iter().find(|component| {
                matches!(component.field("type"), Some(Value::Text(name)) if name.ends_with(part))
            })
        };
        assert_eq!(
            named("::Secret").unwrap().field("entities"),
            Some(&Value::Int(2))
        );
        assert!(
            named("::Transform").is_none(),
            "registered types are not listed"
        );
        assert!(
            named("::GlobalTransform").is_none(),
            "where things are in the world can be read by name"
        );
        let Some(Value::List(resources)) = report.field("resources") else {
            panic!("resources");
        };
        let has = |part: &str| {
            resources
                .iter()
                .any(|name| matches!(name, Value::Text(name) if name.ends_with(part)))
        };
        assert!(has("::Hidden") && has("Frames"));
        assert!(!has("Fog"), "a registered resource is not listed");
    }
    #[test]
    fn the_profile_says_where_the_time_goes() {
        let mut app = app();
        app.add_systems(Stage::Update, |_: Res<Frames>| {
            std::thread::sleep(Duration::from_millis(3));
        });
        for _ in 0..5 {
            app.update();
        }
        let profile = ask(&mut app, "{'cmd': 'profile', 'systems': 2}");
        assert_eq!(profile.get_path("frames.measured"), Some(&Value::Int(5)));
        let number = |path: &str| profile.get_path(path).and_then(Value::as_f64).unwrap();
        assert!(
            number("frames.mean_millis") >= 3.0
                && number("frames.worst_millis") >= number("frames.mean_millis")
        );
        assert!(number("frames.could_reach_fps") < 334.0);
        assert!(number("stages.Update") >= 3.0, "{profile:?}");
        assert!(number("stages.Update") <= number("frames.worst_millis"));
        // The costliest system first, and only as many as asked for.
        let Some(Value::List(systems)) = profile.field("systems") else {
            panic!("systems");
        };
        assert_eq!(systems.len(), 2);
        assert_eq!(
            systems[0].field("stage"),
            Some(&Value::Text("Update".into()))
        );
        assert!(
            systems[0]
                .field("last_millis")
                .and_then(Value::as_f64)
                .unwrap()
                >= 3.0
        );
        assert_eq!(systems[0].field("runs"), Some(&Value::Int(5)));
    }

    /// A small motion recording: hips that rise and turn, a spine and a head above them.
    const NOD: &str = "HIERARCHY
ROOT Hips
{
  OFFSET 0 0 0
  CHANNELS 6 Xposition Yposition Zposition Zrotation Xrotation Yrotation
  JOINT Spine
  {
    OFFSET 0 40 0
    CHANNELS 3 Zrotation Xrotation Yrotation
    JOINT Head
    {
      OFFSET 0 50 0
      CHANNELS 3 Zrotation Xrotation Yrotation
      End Site { OFFSET 0 20 0 }
    }
  }
}
MOTION
Frames: 2
Frame Time: 0.5
0 90 0 0 0 0  0 0 0  0 0 0
0 95 0 0 30 0 10 0 0 0 30 0
";

    /// A game with an asset folder holding `files`, that reads and shows models.
    fn game_with_assets(test: &str, files: &[(&str, &[u8])]) -> (App, std::path::PathBuf) {
        let root = std::env::temp_dir().join(format!("mira-{test}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for (file, bytes) in files {
            let path = root.join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, bytes).unwrap();
        }
        std::fs::create_dir_all(&root).unwrap();
        let mut app = app();
        app.insert_resource(crate::asset_server::AssetServer::new(&root))
            .init_resource::<crate::assets::Assets<crate::render::Mesh>>()
            .init_resource::<crate::assets::Assets<crate::render::Image>>()
            .add_systems(crate::app::Stage::PreUpdate, (crate::asset_server::update_asset_server, crate::asset_server::show_models));
        (app, root)
    }

    /// Updates the game until `done`, for at most two minutes (a model is read on a worker).
    fn update_until(app: &mut App, done: impl Fn(&App) -> bool) -> bool {
        let began = std::time::Instant::now();
        while began.elapsed() < std::time::Duration::from_secs(120) {
            app.update();
            if done(app) {
                return true;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        false
    }

    #[test]
    fn a_recording_is_imported_as_an_animated_rig() {
        use crate::{asset_server::Model, render::{Animator, Playing, Skinned}, transform::Parent};
        let (mut app, root) = game_with_assets("import-rig", &[("mocap/nod.bvh", NOD.as_bytes())]);

        let made = ask(&mut app, "{'cmd': 'import_animation', 'file': 'mocap/nod.bvh', 'at': [2, 0, 1], 'height': 1.8}");
        let rig = Entity::from_bits(made.field("entity").unwrap().as_f64().unwrap() as u64);
        assert_eq!(made.field("bones"), Some(&Value::Int(4)));
        assert_eq!(made.field("playing"), Some(&Value::Text("nod".to_owned())));
        let clips = made.field("clips").unwrap();
        assert_eq!(clips, &Value::List(vec![map([("name", Value::Text("nod".to_owned())), ("duration", Value::Float(0.5))])]));
        // It stands 1.8 tall: its joints rest 110 apart, from the hips to the head's end.
        let transform = *app.world.get::<Transform>(rig).unwrap();
        assert_eq!(transform.translation, glam::Vec3::new(2.0, 0.0, 1.0));
        assert!((transform.scale.y - 1.8 / 110.0).abs() < 1e-6);
        assert_eq!(app.world.get::<crate::transform::Name>(rig).unwrap().0, "nod rig");
        assert_eq!(app.world.get::<Model>(rig).unwrap().name, "mocap/nod.bvh");
        assert_eq!(app.world.get::<Playing>(rig).unwrap().clip, "nod");

        // Read as a model is, it plays the recording, its figure drawn and moved by it.
        let shown = update_until(&mut app, |app| app.world.get::<Animator>(rig).is_some_and(|animator| animator.clip("nod").is_some()));
        assert!(shown, "the rig plays its recording");
        let figure = app.world.query::<(&Parent, &Skinned)>().iter().filter(|(parent, _)| parent.0 == rig).count();
        assert_eq!(figure, 1, "its figure, skinned to it");

        // Without a size, one as big as a person in centimetres stands as tall as one.
        let made = ask(&mut app, "{'cmd': 'import_animation', 'file': 'mocap/nod.bvh', 'play': false}");
        assert!((made.field("height").unwrap().as_f64().unwrap() - 1.75).abs() < 1e-5);
        assert_eq!(made.field("playing"), Some(&Value::Null));
        let unplayed = Entity::from_bits(made.field("entity").unwrap().as_f64().unwrap() as u64);
        assert!(app.world.get::<Playing>(unplayed).is_none());

        // What isn't a recording, or isn't there, says so.
        std::fs::write(root.join("mocap/bad.bvh"), "HIERARCHY ROOT A { OFFSET 0 0 } MOTION").unwrap();
        assert!(refused(&mut app, "{'cmd': 'import_animation', 'file': 'mocap/bad.bvh'}").contains("number"));
        assert!(refused(&mut app, "{'cmd': 'import_animation', 'file': 'mocap/none.bvh'}").contains("none.bvh"));
        assert!(refused(&mut app, "{'cmd': 'import_animation'}").contains("`file`"));
        assert!(refused(&mut app, "{'cmd': 'import_animation', 'file': 'mocap/nod.bvh', 'height': -1}").contains("above 0"));
        assert!(refused(&mut app, "{'cmd': 'import_animation', 'file': 'mocap/nod.bvh', 'bones': [{'from': 'Hips', 'to': 'pelvis'}]}").contains("onto"));
        // Nothing outside the game's folder is read.
        let outside = root.parent().unwrap().join(format!("mira-outside-{}.bvh", std::process::id()));
        std::fs::write(&outside, NOD).unwrap();
        let why = refused(&mut app, &format!("{{'cmd': 'import_animation', 'file': '../{}'}}", outside.file_name().unwrap().to_string_lossy()));
        assert!(!why.is_empty());
        let _ = std::fs::remove_file(outside);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_recording_is_played_on_a_character_with_its_bones_matched() {
        use crate::{asset_server::{AssetServer, Model}, render::{Animator, Playing}};
        let citizen = std::fs::read(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("res/paris/models/citizen.glb")).unwrap();
        let (mut app, root) = game_with_assets("import-onto", &[("citizen.glb", &citizen), ("mocap/nod.bvh", NOD.as_bytes())]);
        let person = app.world.spawn((Transform::IDENTITY, Model::new("citizen.glb")));
        let bits = person.to_bits();
        assert!(update_until(&mut app, |app| app.world.resource::<AssetServer>().model("citizen.glb").is_some()));

        // The recording's bones are named otherwise than the citizen's: nothing it moves is the
        // citizen's, as the answer says, to be put right.
        let first = ask(&mut app, &format!("{{'cmd': 'import_animation', 'file': 'mocap/nod.bvh', 'onto': {bits}}}"));
        let how = first.field("retargeted").unwrap();
        assert_eq!(how.field("moved"), Some(&Value::Int(0)));
        assert_eq!(how.field("recording_bones"), Some(&texts(["Hips", "Spine", "Head", "Head_end"].map(String::from))));
        assert_eq!(first.field("playing"), Some(&Value::Text("nod".to_owned())));

        // With the bones matched, they follow it.
        let bones = "[{'from': 'Hips', 'to': 'Bip01 Pelvis'}, {'from': 'Spine', 'to': 'Bip01 Spine'}, {'from': 'Head', 'to': 'Bip01 Head'}]";
        let matched = ask(&mut app, &format!("{{'cmd': 'import_animation', 'file': 'mocap/nod.bvh', 'onto': {bits}, 'bones': {bones}}}"));
        let how = matched.field("retargeted").unwrap();
        assert_eq!(how.field("moved"), Some(&Value::Int(3)));
        // In the order of the model's file.
        let Some(Value::List(moved)) = how.field("bones_moved") else { panic!("bones_moved") };
        let mut moved: Vec<&str> = moved.iter().filter_map(|bone| if let Value::Text(bone) = bone { Some(bone.as_str()) } else { None }).collect();
        moved.sort_unstable();
        assert_eq!(moved, ["Bip01 Head", "Bip01 Pelvis", "Bip01 Spine"]);
        assert_eq!(how.field("hidden_by_own_clip"), Some(&Value::Bool(false)));
        let model = app.world.get::<Model>(person).unwrap().clone();
        assert_eq!(model.animations, ["mocap/nod.bvh"], "named once, however often imported");
        assert_eq!(model.bones.len(), 3);
        assert_eq!(app.world.get::<Playing>(person).unwrap().clip, "nod");
        let plays = update_until(&mut app, |app| app.world.get::<Animator>(person).is_some_and(|animator| animator.clip("nod").is_some()));
        assert!(plays, "the citizen plays the recording");

        // Not onto what can't play it.
        let bare = app.world.spawn(Transform::IDENTITY).to_bits();
        assert!(refused(&mut app, &format!("{{'cmd': 'import_animation', 'file': 'mocap/nod.bvh', 'onto': {bare}}}")).contains("no model"));
        assert!(refused(&mut app, &format!("{{'cmd': 'import_animation', 'file': 'mocap/nod.bvh', 'onto': {bits}, 'bones': ['Hips']}}")).contains("from"));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_characters_motion_is_recorded_to_a_file_to_be_imported_again() {
        use crate::render::{bvh, motion_recording::record_motion, Animator, MotionRecording};
        let (mut app, root) = game_with_assets("record", &[("mocap/nod.bvh", NOD.as_bytes())]);
        app.add_systems(crate::app::Stage::Last, record_motion);
        let made = ask(&mut app, "{'cmd': 'import_animation', 'file': 'mocap/nod.bvh', 'play': false, 'height': 1.1}");
        let rig = Entity::from_bits(made.field("entity").unwrap().as_f64().unwrap() as u64);
        let bits = rig.to_bits();
        // Not before it has an animator to record.
        assert!(refused(&mut app, &format!("{{'cmd': 'record_animation', 'entity': {bits}}}")).contains("no animator"));
        assert!(update_until(&mut app, |app| app.world.get::<Animator>(rig).is_some()));

        for (bad, why) in [
            ("'file': 'take.json'", "no `.bvh`"),
            ("'file': '../take.bvh'", "asset folder"),
            ("'file': '/tmp/take.bvh'", "asset folder"),
            ("'seconds': 0", "seconds"),
            ("'fps': 1000", "fps"),
            ("'file': 'mocap/nod.bvh'", "there already"),
        ] {
            let said = refused(&mut app, &format!("{{'cmd': 'record_animation', 'entity': {bits}, {bad}}}"));
            assert!(said.contains(why), "{bad}: {said}");
        }

        // Half a second at ten frames a second: six frames, named for the rig.
        let begun = ask(&mut app, &format!("{{'cmd': 'record_animation', 'entity': {bits}, 'seconds': 0.5, 'fps': 10}}"));
        assert_eq!(begun.field("file"), Some(&Value::Text("recordings/nod_rig.bvh".to_owned())));
        assert_eq!(begun.field("frames"), Some(&Value::Int(6)));
        assert!(refused(&mut app, &format!("{{'cmd': 'record_animation', 'entity': {bits}}}")).contains("already"));
        // While it records, the character walks along x and nods its head down.
        let done = update_until(&mut app, |app| app.world.get::<MotionRecording>(rig).is_some_and(|recording| recording.done));
        assert!(done);
        assert_eq!(ask(&mut app, "{'cmd': 'failures'}"), Value::List(Vec::new()));
        let recording = app.world.get::<MotionRecording>(rig).unwrap().clone();
        assert_eq!((recording.frames, recording.problem.as_str()), (6, ""));
        let text = std::fs::read_to_string(root.join("recordings/nod_rig.bvh")).unwrap();
        let read = bvh::parse(&text, "again").unwrap();
        assert_eq!(read.skeleton.names, ["Hips", "Spine", "Head", "Head_end", "Head_end_end"]);
        assert!((read.clip.duration - 0.5).abs() < 1e-6);

        // Recorded again with the character moving: what it did is what is written.
        let _ = std::fs::remove_file(root.join("recordings/nod_rig.bvh"));
        ask(&mut app, &format!("{{'cmd': 'record_animation', 'entity': {bits}, 'seconds': 0.5, 'fps': 10, 'file': 'recordings/walk.bvh'}}"));
        let head = app.world.get::<Animator>(rig).unwrap().skeleton.find("Head").unwrap();
        let began = app.world.get::<Transform>(rig).unwrap().translation;
        let mut frames = 0;
        while !app.world.get::<MotionRecording>(rig).unwrap().done && frames < 1000 {
            frames += 1;
            app.world.get_mut::<Transform>(rig).unwrap().translation.x += 0.01;
            // No animation runs in this game: its pose is set here, as animation would.
            let animator = app.world.get_mut::<Animator>(rig).unwrap();
            animator.pose = animator.skeleton.rest.clone();
            animator.pose[head].1 = glam::Quat::from_rotation_x(-0.5);
            app.update();
        }
        let read = bvh::parse(&std::fs::read_to_string(root.join("recordings/walk.bvh")).unwrap(), "walk").unwrap();
        let rest = read.skeleton.rest.clone();
        let at = |time: f32| -> Vec<(glam::Vec3, glam::Quat, glam::Vec3)> {
            (0..rest.len()).map(|node| read.clip.sample_node(node, time, rest[node])).collect()
        };
        let (first, last) = (at(0.0), at(0.5));
        // The hips went along x, in the rig's own units (it stands 1.1 tall for 110 units).
        let scale = app.world.get::<Transform>(rig).unwrap().scale.x;
        let walked = (last[0].0 - first[0].0).x * scale;
        assert!((walked - 0.5).abs() < 0.03, "walked {walked}, moved {}", app.world.get::<Transform>(rig).unwrap().translation.x - began.x);
        // And the head turned down, as it was.
        let nod = read.skeleton.globals(&last)[2];
        let (_, turn, _) = nod.to_scale_rotation_translation();
        assert!(turn.abs_diff_eq(glam::Quat::from_rotation_x(-0.5), 1e-3) || turn.abs_diff_eq(-glam::Quat::from_rotation_x(-0.5), 1e-3), "{turn}");
        // What was recorded plays again as a rig.
        let again = ask(&mut app, "{'cmd': 'import_animation', 'file': 'recordings/walk.bvh'}");
        assert_eq!(again.field("playing"), Some(&Value::Text("walk".to_owned())));
        let _ = std::fs::remove_dir_all(root);
    }
}
