//! Panes an agent opens beside the game, to show the person what it is looking at as the game
//! runs: a few values watched, one plotted over time, a table of entities, a note, or the
//! scene from a second camera.
//!
//! A pane says *what* to show (a component's field on an entity, a resource, a signal, the
//! frame rate), not the values themselves: the engine reads them again every frame, so what
//! the person sees moves as they play, with no agent asking. An agent opens one with the MCP
//! tool `mira_pane_open` and changes or closes it with `mira_pane_update` and
//! `mira_pane_close`; `mira_panes` lists them with what each shows now. The person can close
//! any, and the agent is told.
//!
//! The panes are kept in the game ([`Panes`]), so whatever draws the game draws them: Mira
//! Live on the desktop beside the game, and through a relay, the same panes for an agent
//! anywhere.

use std::collections::VecDeque;

use glam::Vec3;

use crate::{
    app::App,
    ecs::{Entity, World},
    reflect::{TypeRegistry, Value},
    render::{Camera, ViewTarget},
    transform::{GlobalTransform, Name, Transform},
};

/// How many panes may be open at once.
pub const MOST_PANES: usize = 12;
/// How many rows a watch pane or a table may have.
pub const MOST_ROWS: usize = 40;
/// How many samples a plot keeps, at most.
pub const MOST_SAMPLES: usize = 2000;

/// What kind of pane it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaneKind {
    /// Rows of a label and a value, each read live.
    Watch,
    /// One number over time, as a line.
    Plot,
    /// The entities with a component, a row each, a column for each field asked for.
    Table,
    /// Words the agent writes, and adds to.
    Text,
    /// The scene from a camera of the pane's own: fixed, or following an entity.
    View,
}

impl PaneKind {
    pub fn name(self) -> &'static str {
        match self {
            PaneKind::Watch => "watch",
            PaneKind::Plot => "plot",
            PaneKind::Table => "table",
            PaneKind::Text => "text",
            PaneKind::View => "view",
        }
    }

    fn named(name: &str) -> Result<Self, String> {
        Ok(match name {
            "watch" => PaneKind::Watch,
            "plot" => PaneKind::Plot,
            "table" => PaneKind::Table,
            "text" => PaneKind::Text,
            "view" => PaneKind::View,
            other => return Err(format!("there is no kind of pane `{other}`: it is watch, plot, table, text or view")),
        })
    }
}

/// Where a value is read from.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Source {
    /// An entity by its number, or by its name (the first with that `mira.Name`).
    pub entity: Option<u64>,
    pub named: Option<String>,
    /// A component of that entity.
    pub component: Option<String>,
    /// Or a resource.
    pub resource: Option<String>,
    /// Or a signal.
    pub signal: Option<String>,
    /// Or something of the game itself: `frame`, `fps`, `frame_ms`, `seconds`, `paused`,
    /// `entities`.
    pub stat: Option<String>,
    /// A field inside the component or resource, parts joined by dots (`translation.1`).
    pub path: Option<String>,
}

/// The game-wide numbers a source can name with `stat`.
pub const STATS: &[&str] = &["frame", "fps", "frame_ms", "seconds", "paused", "entities"];

impl Source {
    fn from_value(value: &Value) -> Result<Self, String> {
        let text = |key: &str| -> Result<Option<String>, String> {
            match value.field(key) {
                None | Some(Value::Null) => Ok(None),
                Some(Value::Text(text)) => Ok(Some(text.clone())),
                Some(_) => Err(format!("`{key}` must be text")),
            }
        };
        let entity = match value.field("entity") {
            None | Some(Value::Null) => None,
            Some(Value::Int(bits)) => Some(*bits as u64),
            Some(Value::Entity(bits)) => Some(*bits),
            Some(Value::Float(bits)) if bits.fract() == 0.0 && *bits >= 0.0 => Some(*bits as u64),
            Some(_) => return Err("`entity` must be an entity's number".to_owned()),
        };
        let source = Source {
            entity,
            named: text("named")?,
            component: text("component")?,
            resource: text("resource")?,
            signal: text("signal")?,
            stat: text("stat")?,
            path: text("path")?,
        };
        let kinds = [source.component.is_some(), source.resource.is_some(), source.signal.is_some(), source.stat.is_some()];
        match kinds.iter().filter(|given| **given).count() {
            0 => return Err("a value is read from a `component` (with `entity` or `named`), a `resource`, a `signal` or a `stat`".to_owned()),
            1 => {}
            _ => return Err("a value is read from one of `component`, `resource`, `signal` and `stat`, not several".to_owned()),
        }
        if source.component.is_some() && source.entity.is_none() && source.named.is_none() {
            return Err("a component is read from an entity: give `entity` or `named`".to_owned());
        }
        if let Some(stat) = &source.stat {
            if !STATS.contains(&stat.as_str()) {
                return Err(format!("there is no stat `{stat}`: it is one of {}", STATS.join(", ")));
            }
        }
        Ok(source)
    }

    fn to_value(&self) -> Value {
        let mut fields = Vec::new();
        if let Some(entity) = self.entity {
            fields.push(("entity".to_owned(), Value::Int(entity as i64)));
        }
        for (key, given) in [
            ("named", &self.named),
            ("component", &self.component),
            ("resource", &self.resource),
            ("signal", &self.signal),
            ("stat", &self.stat),
            ("path", &self.path),
        ] {
            if let Some(given) = given {
                fields.push((key.to_owned(), Value::Text(given.clone())));
            }
        }
        Value::Map(fields)
    }

    /// A label for it when none was given.
    fn label(&self) -> String {
        let base = if let Some(stat) = &self.stat {
            stat.clone()
        } else if let Some(signal) = &self.signal {
            signal.clone()
        } else if let Some(resource) = &self.resource {
            short(resource).to_owned()
        } else {
            let who = self.named.clone().unwrap_or_else(|| self.entity.map_or_else(String::new, |e| format!("#{e}")));
            format!("{who} {}", self.component.as_deref().map_or("", short))
        };
        match &self.path {
            Some(path) if !path.is_empty() => format!("{base}.{path}"),
            _ => base,
        }
    }

    /// The value now, or why there is none.
    fn read(&self, world: &World, game: &GameNow) -> Result<Value, String> {
        if let Some(stat) = &self.stat {
            return Ok(match stat.as_str() {
                "frame" => Value::Int(game.frame as i64),
                "fps" => Value::Float(game.fps),
                "frame_ms" => Value::Float(game.frame_ms),
                "seconds" => Value::Float(game.seconds),
                "paused" => Value::Bool(game.paused),
                _ => Value::Int(world.entity_count() as i64),
            });
        }
        if let Some(signal) = &self.signal {
            let signals = world
                .get_resource::<crate::signal::Signals>()
                .ok_or("this game has no signals")?;
            return match signals.get(signal) {
                Some(crate::signal::Signal::Bool(b)) => Ok(Value::Bool(b)),
                Some(crate::signal::Signal::Number(n)) => Ok(Value::Float(n)),
                None => Err(format!("no signal `{signal}`")),
            };
        }
        let registry = world.get_resource::<TypeRegistry>().ok_or("no type registry")?;
        let whole = if let Some(resource) = &self.resource {
            let kind = registry.resource(resource).ok_or_else(|| format!("no resource `{resource}`"))?;
            (kind.get)(world).ok_or_else(|| format!("the world has no `{resource}`"))?
        } else {
            let name = self.component.as_deref().unwrap_or_default();
            let kind = registry.get(name).ok_or_else(|| format!("no component `{name}`"))?;
            let entity = self.find(world)?;
            (kind.get)(world, entity).ok_or_else(|| format!("it has no `{}`", short(name)))?
        };
        match self.path.as_deref() {
            None | Some("") => Ok(whole),
            Some(path) => whole
                .get_path(path)
                .cloned()
                .ok_or_else(|| format!("no `{path}` in it")),
        }
    }

    /// The entity it names.
    fn find(&self, world: &World) -> Result<Entity, String> {
        if let Some(bits) = self.entity {
            let entity = Entity::from_bits(bits);
            return if world.contains_entity(entity) {
                Ok(entity)
            } else {
                Err(format!("entity {bits} is gone"))
            };
        }
        let named = self.named.as_deref().unwrap_or_default();
        named_entity(world, named).ok_or_else(|| format!("nothing is named `{named}`"))
    }
}

/// The first entity with this name.
fn named_entity(world: &World, named: &str) -> Option<Entity> {
    let registry = world.get_resource::<TypeRegistry>()?;
    let kind = registry.get("mira.Name")?;
    (kind.entities)(world)
        .into_iter()
        .filter(|entity| world.get::<Name>(*entity).is_some_and(|name| name.0 == named))
        .min()
}

/// A row of a watch pane, or a column of a table: what it is called, and where its value is
/// read from (for a table, the entity is the row's).
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub label: String,
    pub source: Source,
}

impl Row {
    fn from_value(value: &Value, in_table: bool) -> Result<Self, String> {
        let label = match value.field("label") {
            Some(Value::Text(label)) => Some(label.clone()),
            _ => None,
        };
        let source = if in_table {
            // A column: a component of the row's entity, or the entity's own name or number.
            let text = |key: &str| match value.field(key) {
                Some(Value::Text(text)) => Some(text.clone()),
                _ => None,
            };
            let component = text("component");
            let path = text("path");
            if component.is_none() && !matches!(path.as_deref(), Some("entity" | "name")) {
                return Err("a column names a `component` of the row's entity (and a `path` in it), or `path` \"name\" or \"entity\"".to_owned());
            }
            Source { component, path, ..Source::default() }
        } else {
            Source::from_value(value)?
        };
        let label = label.unwrap_or_else(|| match (&source.component, &source.path) {
            (None, Some(path)) if in_table => path.clone(),
            (Some(component), path) if in_table => match path {
                Some(path) => format!("{}.{path}", short(component)),
                None => short(component).to_owned(),
            },
            _ => source.label(),
        });
        Ok(Row { label, source })
    }

    fn to_value(&self) -> Value {
        let mut fields = vec![("label".to_owned(), Value::Text(self.label.clone()))];
        if let Value::Map(source) = self.source.to_value() {
            fields.extend(source);
        }
        Value::Map(fields)
    }
}

/// The camera of a view pane: where it stands and what it looks at, or the entity it follows
/// and from how far.
#[derive(Clone, Debug, PartialEq)]
pub struct ViewSpec {
    pub from: Vec3,
    pub at: Vec3,
    /// Followed: the camera stands at the entity plus `from`, looking at it plus `at`.
    pub follow: Option<Source>,
    pub size: (u32, u32),
    /// How tall a view straight down is, in metres; otherwise a perspective camera.
    pub orthographic_height: Option<f32>,
}

/// What a pane shows now.
#[derive(Clone, Debug, PartialEq)]
pub enum Shown {
    Nothing,
    /// A watch pane's rows: each label and its value, in words, or why it has none.
    Rows(Vec<(String, Result<String, String>)>),
    /// A plot's samples, oldest first, and its latest value or why there is none.
    Plot { samples: VecDeque<f64>, latest: Result<f64, String> },
    /// A table's column headings and its rows (an entity each), in words.
    Table { headers: Vec<String>, rows: Vec<(u64, Vec<String>)>, total: usize },
    /// A view's camera, once it is made.
    View(Option<Entity>),
}

/// A pane an agent has opened.
#[derive(Clone, Debug)]
pub struct Pane {
    pub id: String,
    pub title: String,
    pub kind: PaneKind,
    /// A watch pane's rows, or a table's columns.
    pub rows: Vec<Row>,
    /// What a plot plots.
    pub source: Option<Source>,
    /// A table's entities: those with this component.
    pub with: Option<String>,
    /// A text pane's words (Markdown), or a note under any other pane.
    pub text: String,
    pub view: Option<ViewSpec>,
    /// How many samples a plot keeps.
    pub history: usize,
    /// Read every this many frames (1, every frame).
    pub every: u32,
    /// Who opened it (the client's name, as the MCP server knows it), if known.
    pub by: Option<String>,
    pub shown: Shown,
    /// The frame it was opened on.
    pub opened_at: u64,
    /// The frame a plot last took a sample on: one a frame, however often it is read.
    sampled_at: Option<u64>,
}

impl Pane {
    fn new(id: String, kind: PaneKind) -> Self {
        Pane {
            id,
            title: String::new(),
            kind,
            rows: Vec::new(),
            source: None,
            with: None,
            text: String::new(),
            view: None,
            history: 300,
            every: 1,
            by: None,
            shown: Shown::Nothing,
            opened_at: 0,
            sampled_at: None,
        }
    }

    /// Takes in what a request says of the pane: everything it gives, the rest as it was.
    fn take(&mut self, request: &Value) -> Result<(), String> {
        if let Some(title) = request.field("title") {
            self.title = match title {
                Value::Text(title) => title.clone(),
                _ => return Err("`title` must be text".to_owned()),
            };
        }
        match request.field("text") {
            None | Some(Value::Null) => {}
            Some(Value::Text(text)) => self.text = text.clone(),
            Some(_) => return Err("`text` must be text".to_owned()),
        }
        match request.field("append") {
            None | Some(Value::Null) => {}
            Some(Value::Text(more)) => {
                // A paragraph of its own, as Markdown reads it.
                if !self.text.is_empty() {
                    while !self.text.ends_with("\n\n") {
                        self.text.push('\n');
                    }
                }
                self.text.push_str(more);
                // A pane written to forever keeps its last 20 000 characters.
                if self.text.len() > 20_000 {
                    let mut cut = self.text.len() - 20_000;
                    while !self.text.is_char_boundary(cut) {
                        cut += 1;
                    }
                    self.text.drain(..cut);
                }
            }
            Some(_) => return Err("`append` must be text".to_owned()),
        }
        if let Some(every) = request.field("every").and_then(Value::as_f64) {
            self.every = every.clamp(1.0, 600.0) as u32;
        }
        if let Some(history) = request.field("history").and_then(Value::as_f64) {
            self.history = (history as usize).clamp(2, MOST_SAMPLES);
        }
        match self.kind {
            PaneKind::Watch => {
                if let Some(rows) = request.field("rows") {
                    self.rows = rows_of(rows, false)?;
                }
                if self.rows.is_empty() {
                    return Err("a watch pane needs `rows`: a list of values to watch, each with a `label` and where it is read from".to_owned());
                }
            }
            PaneKind::Table => {
                if let Some(with) = request.field("with") {
                    self.with = match with {
                        Value::Text(with) => Some(with.clone()),
                        _ => return Err("`with` must be a component's name".to_owned()),
                    };
                }
                if let Some(columns) = request.field("columns") {
                    self.rows = rows_of(columns, true)?;
                }
                if self.with.is_none() {
                    return Err("a table needs `with`: the component its entities have".to_owned());
                }
                if self.rows.is_empty() {
                    self.rows = vec![Row { label: "name".to_owned(), source: Source { path: Some("name".to_owned()), ..Source::default() } }];
                }
            }
            PaneKind::Plot => {
                if let Some(source) = request.field("source") {
                    self.source = Some(Source::from_value(source)?);
                } else if request.field("component").is_some()
                    || request.field("resource").is_some()
                    || request.field("signal").is_some()
                    || request.field("stat").is_some()
                {
                    self.source = Some(Source::from_value(request)?);
                }
                if self.source.is_none() {
                    return Err("a plot needs `source`: where its number is read from".to_owned());
                }
                if let Shown::Plot { samples, .. } = &mut self.shown {
                    while samples.len() > self.history {
                        samples.pop_front();
                    }
                }
            }
            PaneKind::Text => {}
            PaneKind::View => {
                let mut view = self.view.clone().unwrap_or(ViewSpec {
                    from: Vec3::new(0.0, 12.0, 12.0),
                    at: Vec3::ZERO,
                    follow: None,
                    size: (480, 270),
                    orthographic_height: None,
                });
                if let Some(from) = request.field("from") {
                    view.from = vec3(from, "from")?;
                }
                if let Some(at) = request.field("at") {
                    view.at = vec3(at, "at")?;
                }
                match request.field("follow") {
                    None => {}
                    Some(Value::Null) => view.follow = None,
                    Some(follow @ Value::Map(_)) => {
                        let mut source = Source::from_value(&with_component(follow))?;
                        source.component = None;
                        view.follow = Some(source);
                    }
                    Some(Value::Text(named)) => view.follow = Some(Source { named: Some(named.clone()), ..Source::default() }),
                    Some(Value::Int(bits)) => view.follow = Some(Source { entity: Some(*bits as u64), ..Source::default() }),
                    Some(_) => return Err("`follow` is an entity's number, its name, or {\"entity\": …} / {\"named\": …}".to_owned()),
                }
                if let (Some(width), Some(height)) = (
                    request.field("width").and_then(Value::as_f64),
                    request.field("height").and_then(Value::as_f64),
                ) {
                    view.size = ((width as u32).clamp(64, 1920), (height as u32).clamp(64, 1080));
                }
                match request.field("top_down").or(request.field("orthographic_height")) {
                    None => {}
                    Some(Value::Null) | Some(Value::Bool(false)) => view.orthographic_height = None,
                    Some(height) => view.orthographic_height = Some(height.as_f64().unwrap_or(30.0).max(0.5) as f32),
                }
                if view.follow.is_none() && view.from.distance(view.at) < 1e-4 {
                    return Err("a view looks from one place (`from`) at another (`at`)".to_owned());
                }
                self.view = Some(view);
            }
        }
        if self.title.is_empty() {
            self.title = self.kind.name().to_owned();
        }
        Ok(())
    }

    /// The pane as an agent is told of it: what it shows and what that is now.
    pub fn to_value(&self) -> Value {
        let mut fields: Vec<(String, Value)> = vec![
            ("id".into(), Value::Text(self.id.clone())),
            ("title".into(), Value::Text(self.title.clone())),
            ("kind".into(), Value::Text(self.kind.name().into())),
        ];
        if self.every > 1 {
            fields.push(("every".into(), Value::Int(self.every as i64)));
        }
        if !self.text.is_empty() {
            fields.push(("text".into(), Value::Text(self.text.clone())));
        }
        match self.kind {
            PaneKind::Watch => fields.push(("rows".into(), Value::List(self.rows.iter().map(Row::to_value).collect()))),
            PaneKind::Table => {
                fields.push(("with".into(), self.with.clone().map_or(Value::Null, Value::Text)));
                fields.push(("columns".into(), Value::List(self.rows.iter().map(Row::to_value).collect())));
            }
            PaneKind::Plot => {
                if let Some(source) = &self.source {
                    fields.push(("source".into(), source.to_value()));
                }
                fields.push(("history".into(), Value::Int(self.history as i64)));
            }
            PaneKind::Text => {}
            PaneKind::View => {
                if let Some(view) = &self.view {
                    let v = |v: Vec3| Value::List(vec![Value::Float(v.x as f64), Value::Float(v.y as f64), Value::Float(v.z as f64)]);
                    fields.push(("from".into(), v(view.from)));
                    fields.push(("at".into(), v(view.at)));
                    if let Some(follow) = &view.follow {
                        fields.push(("follow".into(), follow.to_value()));
                    }
                    fields.push(("width".into(), Value::Int(view.size.0 as i64)));
                    fields.push(("height".into(), Value::Int(view.size.1 as i64)));
                    if let Some(height) = view.orthographic_height {
                        fields.push(("top_down".into(), Value::Float(height as f64)));
                    }
                }
            }
        }
        fields.push(("now".into(), self.shown_value()));
        Value::Map(fields)
    }

    /// What the pane shows now, as an agent is told.
    fn shown_value(&self) -> Value {
        let said = |result: &Result<String, String>| match result {
            Ok(value) => Value::Text(value.clone()),
            Err(why) => Value::Map(vec![("missing".into(), Value::Text(why.clone()))]),
        };
        match &self.shown {
            Shown::Nothing => Value::Null,
            Shown::Rows(rows) => Value::Map(rows.iter().map(|(label, value)| (label.clone(), said(value))).collect()),
            Shown::Plot { samples, latest } => {
                let (low, high) = samples.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(l, h), s| (l.min(*s), h.max(*s)));
                Value::Map(vec![
                    ("latest".into(), match latest {
                        Ok(n) => Value::Float(*n),
                        Err(why) => Value::Map(vec![("missing".into(), Value::Text(why.clone()))]),
                    }),
                    ("samples".into(), Value::Int(samples.len() as i64)),
                    ("low".into(), if low.is_finite() { Value::Float(low) } else { Value::Null }),
                    ("high".into(), if high.is_finite() { Value::Float(high) } else { Value::Null }),
                ])
            }
            Shown::Table { headers, rows, total } => Value::Map(vec![
                ("headers".into(), Value::List(headers.iter().cloned().map(Value::Text).collect())),
                (
                    "rows".into(),
                    Value::List(
                        rows.iter()
                            .map(|(entity, cells)| {
                                let mut row = vec![Value::Int(*entity as i64)];
                                row.extend(cells.iter().cloned().map(Value::Text));
                                Value::List(row)
                            })
                            .collect(),
                    ),
                ),
                ("total".into(), Value::Int(*total as i64)),
            ]),
            Shown::View(camera) => Value::Map(vec![(
                "camera".into(),
                camera.map_or(Value::Null, |camera| Value::Int(camera.to_bits() as i64)),
            )]),
        }
    }
}

/// A list of rows or columns.
fn rows_of(value: &Value, in_table: bool) -> Result<Vec<Row>, String> {
    let Value::List(items) = value else {
        return Err(if in_table { "`columns` must be a list" } else { "`rows` must be a list" }.to_owned());
    };
    if items.len() > MOST_ROWS {
        return Err(format!("{MOST_ROWS} rows at most"));
    }
    items
        .iter()
        .enumerate()
        .map(|(at, item)| Row::from_value(item, in_table).map_err(|why| format!("row {}: {why}", at + 1)))
        .collect()
}

/// A follow given as a map: a source that needs no component of its own.
fn with_component(value: &Value) -> Value {
    let mut fields = match value {
        Value::Map(fields) => fields.clone(),
        _ => Vec::new(),
    };
    fields.retain(|(key, _)| key == "entity" || key == "named");
    fields.push(("component".into(), Value::Text("mira.Transform".into())));
    Value::Map(fields)
}

fn vec3(value: &Value, key: &str) -> Result<Vec3, String> {
    match value {
        Value::List(items) if items.len() == 3 => {
            let n = |i: usize| items[i].as_f64().ok_or_else(|| format!("`{key}` must be three numbers"));
            Ok(Vec3::new(n(0)? as f32, n(1)? as f32, n(2)? as f32))
        }
        _ => Err(format!("`{key}` must be [x, y, z]")),
    }
}

/// The last part of a dotted type name.
fn short(name: &str) -> &str {
    name.rsplit('.').next().unwrap_or(name)
}

/// A value in a few words, for a person to read in a pane.
pub fn words(value: &Value) -> String {
    let mut out = String::new();
    put_words(value, &mut out, 0);
    if out.chars().count() > 140 {
        out = out.chars().take(139).collect::<String>() + "…";
    }
    out
}

fn put_words(value: &Value, out: &mut String, depth: usize) {
    use std::fmt::Write;
    match value {
        Value::Null => out.push_str("none"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Int(n) => {
            let _ = write!(out, "{n}");
        }
        Value::Float(f) => out.push_str(&number(*f)),
        Value::Text(text) => out.push_str(text),
        Value::Entity(bits) => {
            let _ = write!(out, "#{bits}");
        }
        Value::Asset { name, .. } => out.push_str(name),
        Value::List(items) => {
            out.push('[');
            for (at, item) in items.iter().enumerate() {
                if at > 0 {
                    out.push_str(", ");
                }
                if depth > 2 || out.len() > 160 {
                    out.push('…');
                    break;
                }
                put_words(item, out, depth + 1);
            }
            out.push(']');
        }
        Value::Map(fields) => {
            if depth == 0 && fields.len() == 1 {
                // A wrapper of one field (a newtype, a variant) says its insides.
                return put_words(&fields[0].1, out, depth + 1);
            }
            out.push('{');
            for (at, (key, item)) in fields.iter().enumerate() {
                if at > 0 {
                    out.push_str(", ");
                }
                if depth > 2 || out.len() > 160 {
                    out.push('…');
                    break;
                }
                out.push_str(key);
                out.push_str(": ");
                put_words(item, out, depth + 1);
            }
            out.push('}');
        }
    }
}

/// A number as a person reads it: three places at most, no trailing zeros past one.
pub fn number(f: f64) -> String {
    if !f.is_finite() {
        return format!("{f}");
    }
    if f != 0.0 && (f.abs() >= 1e7 || f.abs() < 1e-3) {
        return format!("{f:.3e}");
    }
    let mut s = format!("{f:.3}");
    while s.ends_with('0') && !s.ends_with(".0") {
        s.pop();
    }
    s
}

/// What a source reads, as a number for a plot.
fn as_number(value: &Value) -> Option<f64> {
    match value {
        Value::Bool(b) => Some(*b as u8 as f64),
        Value::Map(fields) if fields.len() == 1 => as_number(&fields[0].1),
        other => other.as_f64(),
    }
}

/// The game as panes read it, once a frame.
struct GameNow {
    frame: u64,
    seconds: f64,
    paused: bool,
    fps: f64,
    frame_ms: f64,
}

/// The panes agents have opened, and what each shows. A resource every app has.
#[derive(Default)]
pub struct Panes {
    panes: Vec<Pane>,
    next: u64,
    /// Changes whenever a pane is opened, changed, closed or shows something new, so a
    /// window knows when to draw them again.
    revision: u64,
    /// Panes the person closed, newest last, for the agent to be told (the last 20).
    closed_by_person: VecDeque<(String, String)>,
    /// The wall clock at the last refresh, and the frame rate smoothed.
    last: Option<std::time::Instant>,
    fps: f64,
    /// The cameras of view panes that have been closed, to be let go.
    dropped_cameras: Vec<Entity>,
}

impl Panes {
    /// The panes open, in the order they were opened.
    pub fn iter(&self) -> impl Iterator<Item = &Pane> {
        self.panes.iter()
    }

    pub fn get(&self, id: &str) -> Option<&Pane> {
        self.panes.iter().find(|pane| pane.id == id)
    }

    pub fn len(&self) -> usize {
        self.panes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.panes.is_empty()
    }

    /// Changes whenever anything shown in a pane does.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Opens a pane, or replaces the one with the same `id`. Returns its id.
    pub fn open(&mut self, request: &Value, frame: u64, by: Option<String>) -> Result<String, String> {
        let kind = match request.field("kind") {
            Some(Value::Text(kind)) => PaneKind::named(kind)?,
            Some(_) => return Err("`kind` must be text".to_owned()),
            None => return Err("this command needs `kind`: watch, plot, table, text or view".to_owned()),
        };
        let id = match request.field("id") {
            Some(Value::Text(id)) if !id.trim().is_empty() => id.trim().to_owned(),
            Some(Value::Text(_)) | None | Some(Value::Null) => loop {
                self.next += 1;
                let id = format!("pane-{}", self.next);
                if self.get(&id).is_none() {
                    break id;
                }
            },
            Some(_) => return Err("`id` must be text".to_owned()),
        };
        let replacing = self.panes.iter().position(|pane| pane.id == id);
        if replacing.is_none() && self.panes.len() >= MOST_PANES {
            return Err(format!("{MOST_PANES} panes are open already; close one (`mira_pane_close`) first"));
        }
        let mut pane = Pane::new(id.clone(), kind);
        pane.take(request)?;
        pane.opened_at = frame;
        pane.by = by;
        match replacing {
            Some(at) => {
                let old = std::mem::replace(&mut self.panes[at], pane);
                if let Shown::View(Some(camera)) = old.shown {
                    self.dropped_cameras.push(camera);
                }
            }
            None => self.panes.push(pane),
        }
        self.revision += 1;
        Ok(id)
    }

    /// Changes a pane: what the request gives, the rest as it was.
    pub fn update(&mut self, request: &Value) -> Result<(), String> {
        let id = match request.field("id") {
            Some(Value::Text(id)) => id.clone(),
            _ => return Err("this command needs `id`, the pane's".to_owned()),
        };
        let pane = self
            .panes
            .iter_mut()
            .find(|pane| pane.id == id)
            .ok_or_else(|| format!("there is no pane `{id}`"))?;
        let mut changed = pane.clone();
        changed.take(request)?;
        *pane = changed;
        self.revision += 1;
        Ok(())
    }

    /// Closes a pane. Says whether there was one.
    pub fn close(&mut self, id: &str) -> bool {
        let Some(at) = self.panes.iter().position(|pane| pane.id == id) else {
            return false;
        };
        let pane = self.panes.remove(at);
        if let Shown::View(Some(camera)) = pane.shown {
            self.dropped_cameras.push(camera);
        }
        self.revision += 1;
        true
    }

    /// Closes a pane because the person at the game did: the agent is told.
    pub fn close_by_person(&mut self, id: &str) -> bool {
        let title = self.get(id).map(|pane| pane.title.clone());
        if !self.close(id) {
            return false;
        }
        if self.closed_by_person.len() == 20 {
            self.closed_by_person.pop_front();
        }
        self.closed_by_person.push_back((id.to_owned(), title.unwrap_or_default()));
        true
    }

    /// The panes as an agent is told of them.
    pub fn to_value(&self) -> Value {
        let mut fields = vec![("panes".to_owned(), Value::List(self.panes.iter().map(Pane::to_value).collect()))];
        if !self.closed_by_person.is_empty() {
            fields.push((
                "closed_by_person".to_owned(),
                Value::List(
                    self.closed_by_person
                        .iter()
                        .map(|(id, title)| Value::Map(vec![("id".into(), Value::Text(id.clone())), ("title".into(), Value::Text(title.clone()))]))
                        .collect(),
                ),
            ));
        }
        Value::Map(fields)
    }

    /// The camera a view pane draws with, once it is made.
    pub fn camera(&self, id: &str) -> Option<Entity> {
        match self.get(id)?.shown {
            Shown::View(camera) => camera,
            _ => None,
        }
    }
}

/// Reads again what every pane shows. Called each frame, paused or not, after the frame's
/// systems and before the extra views are drawn (so a view pane's camera is where its
/// entity is now).
pub(crate) fn refresh(app: &mut App) {
    let world = &mut app.world;
    let Some(mut panes) = world.remove_resource::<Panes>() else {
        return;
    };
    for camera in panes.dropped_cameras.drain(..) {
        if world.contains_entity(camera) {
            world.despawn(camera);
        }
    }
    let now = std::time::Instant::now();
    if let Some(last) = panes.last.replace(now) {
        let took = now.duration_since(last).as_secs_f64();
        if took > 0.0 {
            let instant = 1.0 / took;
            panes.fps = if panes.fps == 0.0 { instant } else { panes.fps * 0.9 + instant * 0.1 };
        }
    }
    if panes.panes.is_empty() {
        world.insert_resource(panes);
        return;
    }
    let time = world.get_resource::<crate::time::Time>();
    let game = GameNow {
        frame: time.map_or(0, |time| time.frame_count()),
        seconds: time.map_or(0.0, |time| time.elapsed().as_secs_f64()),
        paused: world.get_resource::<crate::live::Live>().is_some_and(|live| live.is_paused()),
        fps: panes.fps,
        frame_ms: world
            .get_resource::<crate::live::FrameStats>()
            .and_then(|stats| stats.frames().last())
            .map_or(0.0, |took| took.as_secs_f64() * 1000.0),
    };
    let mut changed = false;
    for pane in &mut panes.panes {
        let due = (game.frame.saturating_sub(pane.opened_at)).is_multiple_of(pane.every as u64) || pane.shown == Shown::Nothing;
        if !due {
            continue;
        }
        let shown = match pane.kind {
            PaneKind::Watch => Shown::Rows(
                pane.rows
                    .iter()
                    .map(|row| (row.label.clone(), row.source.read(world, &game).map(|value| words(&value))))
                    .collect(),
            ),
            PaneKind::Plot => {
                let latest = pane
                    .source
                    .as_ref()
                    .ok_or_else(|| "nothing to plot".to_owned())
                    .and_then(|source| source.read(world, &game))
                    .and_then(|value| as_number(&value).ok_or_else(|| format!("{} is no number", words(&value))));
                let mut samples = match std::mem::replace(&mut pane.shown, Shown::Nothing) {
                    Shown::Plot { samples, .. } => samples,
                    _ => VecDeque::new(),
                };
                // A paused game adds nothing: the line stops where the game did.
                let held = (game.paused && !samples.is_empty()) || pane.sampled_at == Some(game.frame);
                if let (Ok(value), false) = (&latest, held) {
                    pane.sampled_at = Some(game.frame);
                    if samples.len() >= pane.history {
                        samples.pop_front();
                    }
                    samples.push_back(*value);
                }
                Shown::Plot { samples, latest }
            }
            PaneKind::Table => table(world, pane, &game),
            PaneKind::Text => Shown::Nothing,
            PaneKind::View => {
                let camera = match &pane.shown {
                    Shown::View(Some(camera)) if world.contains_entity(*camera) => *camera,
                    _ => match view_camera(world, pane) {
                        Some(camera) => camera,
                        None => {
                            pane.shown = Shown::View(None);
                            continue;
                        }
                    },
                };
                aim(world, camera, pane.view.as_ref());
                Shown::View(Some(camera))
            }
        };
        if pane.kind == PaneKind::Text {
            continue;
        }
        if shown != pane.shown {
            pane.shown = shown;
            changed = true;
        }
    }
    if changed {
        panes.revision += 1;
    }
    world.insert_resource(panes);
}

/// A table's rows now.
fn table(world: &World, pane: &Pane, game: &GameNow) -> Shown {
    let headers = pane.rows.iter().map(|row| row.label.clone()).collect();
    let Some(registry) = world.get_resource::<TypeRegistry>() else {
        return Shown::Nothing;
    };
    let with = pane.with.as_deref().unwrap_or_default();
    let Some(kind) = registry.get(with) else {
        return Shown::Table { headers, rows: vec![(0, vec![format!("no component `{with}`")])], total: 0 };
    };
    let mut entities = (kind.entities)(world);
    entities.sort();
    let total = entities.len();
    let rows = entities
        .into_iter()
        .take(MOST_ROWS)
        .map(|entity| {
            let cells = pane
                .rows
                .iter()
                .map(|column| match (&column.source.component, column.source.path.as_deref()) {
                    (None, Some("entity")) => format!("#{}", entity.to_bits()),
                    (None, _) => world.get::<Name>(entity).map_or_else(|| format!("#{}", entity.to_bits()), |name| name.0.clone()),
                    (Some(_), _) => {
                        let source = Source { entity: Some(entity.to_bits()), ..column.source.clone() };
                        match source.read(world, game) {
                            Ok(value) => words(&value),
                            Err(_) => "–".to_owned(),
                        }
                    }
                })
                .collect();
            (entity.to_bits(), cells)
        })
        .collect();
    Shown::Table { headers, rows, total }
}

/// Makes a view pane's camera, in a game that draws.
fn view_camera(world: &mut World, pane: &Pane) -> Option<Entity> {
    let view = pane.view.as_ref()?;
    if !world.contains_resource::<crate::render::Gpu>() {
        return None;
    }
    let camera = Camera {
        active: false,
        orthographic_height: view.orthographic_height,
        far: if view.orthographic_height.is_some() { 1000.0 } else { Camera::default().far },
        ..Camera::default()
    };
    let placed = Transform::from_translation(view.from).looking_at(view.at, up_for(view.from, view.at));
    Some(world.spawn((
        placed,
        GlobalTransform(placed.matrix()),
        camera,
        ViewTarget::new(view.size.0, view.size.1),
        Name::new(format!("pane: {}", pane.title)),
        crate::reflect::NotSaved,
    )))
}

/// Up, for a camera looking from one point to another: the world's, unless it looks straight
/// down or up, when it is the world's forward.
fn up_for(from: Vec3, at: Vec3) -> Vec3 {
    let toward = (at - from).normalize_or_zero();
    if toward.cross(Vec3::Y).length_squared() < 1e-6 {
        Vec3::NEG_Z
    } else {
        Vec3::Y
    }
}

/// Puts a view pane's camera where it should be now, and keeps its picture's size.
fn aim(world: &mut World, camera: Entity, view: Option<&ViewSpec>) {
    let Some(view) = view else { return };
    let (mut from, mut at) = (view.from, view.at);
    if let Some(follow) = &view.follow {
        let Ok(entity) = follow.find(world) else { return };
        let Some(global) = world.get::<GlobalTransform>(entity) else { return };
        let there = global.0.w_axis.truncate();
        from += there;
        at += there;
    }
    let placed = Transform::from_translation(from).looking_at(at, up_for(from, at));
    if let Some(transform) = world.get_mut::<Transform>(camera) {
        *transform = placed;
    }
    if let Some(global) = world.get_mut::<GlobalTransform>(camera) {
        global.0 = placed.matrix();
    }
    if let Some(target) = world.get_mut::<ViewTarget>(camera) {
        if (target.width, target.height) != view.size {
            *target = ViewTarget::new(view.size.0, view.size.1);
        }
    }
    if let Some(lens) = world.get_mut::<Camera>(camera) {
        lens.orthographic_height = view.orthographic_height;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reflect::json;

    fn request(text: &str) -> Value {
        json::parse(text).expect("JSON")
    }

    #[test]
    fn a_number_reads_as_a_person_writes_it() {
        assert_eq!(number(1.0), "1.0");
        assert_eq!(number(2.5), "2.5");
        assert_eq!(number(1.23456), "1.235");
        assert_eq!(number(-0.25), "-0.25");
        assert_eq!(number(0.0), "0.0");
        assert_eq!(words(&request("[1.0, 2.5, 3]")), "[1.0, 2.5, 3]");
        assert_eq!(words(&request(r#"{"0": 4.0}"#)), "4.0");
    }

    #[test]
    fn a_pane_says_what_is_wrong_with_it() {
        let mut panes = Panes::default();
        let refused = |panes: &mut Panes, text: &str| panes.open(&request(text), 0, None).unwrap_err();
        assert!(refused(&mut panes, r#"{"kind": "chart"}"#).contains("watch, plot"));
        assert!(refused(&mut panes, r#"{"kind": "watch"}"#).contains("rows"));
        assert!(refused(&mut panes, r#"{"kind": "watch", "rows": [{"component": "mira.Transform"}]}"#).contains("entity"));
        assert!(refused(&mut panes, r#"{"kind": "watch", "rows": [{"stat": "speed"}]}"#).contains("fps"));
        assert!(refused(&mut panes, r#"{"kind": "plot"}"#).contains("source"));
        assert!(refused(&mut panes, r#"{"kind": "table"}"#).contains("with"));
        assert!(refused(&mut panes, r#"{"kind": "view", "from": [0, 1, 0], "at": [0, 1, 0]}"#).contains("from"));
        assert!(panes.is_empty());
    }

    #[test]
    fn panes_are_opened_replaced_changed_and_closed() {
        let mut panes = Panes::default();
        let first = panes.open(&request(r#"{"kind": "text", "title": "Notes", "text": "hello"}"#), 0, Some("claude".into())).unwrap();
        assert_eq!(first, "pane-1");
        let named = panes.open(&request(r#"{"kind": "text", "id": "plan", "text": "a"}"#), 0, None).unwrap();
        assert_eq!(named, "plan");
        panes.open(&request(r#"{"kind": "text", "id": "plan", "title": "Plan", "text": "b"}"#), 0, None).unwrap();
        assert_eq!(panes.len(), 2, "the same id replaces");
        assert_eq!(panes.get("plan").unwrap().title, "Plan");
        panes.update(&request(r#"{"id": "plan", "append": "c"}"#)).unwrap();
        assert_eq!(panes.get("plan").unwrap().text, "b\n\nc");
        assert!(panes.update(&request(r#"{"id": "nope"}"#)).is_err());
        assert!(panes.close_by_person("plan"));
        assert!(!panes.close("plan"));
        let told = json::to_string(&panes.to_value());
        assert!(told.contains("closed_by_person") && told.contains("Plan"), "{told}");
        for _ in 1..MOST_PANES {
            panes.open(&request(r#"{"kind": "text"}"#), 0, None).unwrap();
        }
        assert!(panes.open(&request(r#"{"kind": "text"}"#), 0, None).unwrap_err().contains("close one"));
    }
}
