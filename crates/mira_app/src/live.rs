//! Mira Live on the desktop: a game to play while an agent works on it, and the panes the
//! agent opens to show you what it is looking at.
//!
//! ```text
//! cargo run --bin mira-live                       # the starter scene
//! cargo run --bin mira-live -- examples/retro_dunk  # a game that is a folder of scripts
//! ```
//!
//! It is the engine app made simple: no dock of panels, no inspector. The game fills the
//! window; along the top a strip to pause it, step a frame, go back two seconds; along the
//! bottom a line to ask the agent, with what it says above it when you want to read it; and
//! down the right, the panes an agent has opened (`mira_pane_open`), each read again by the
//! game every frame, so they move as you play. Close any you don't want: the agent is told.
//!
//! The agent is Claude Code, run on this machine with the game's tools, as in the engine app
//! ([`crate::editor::agent::ClaudeCode`]). Another agent (in a terminal, or in the cloud through
//! a relay) can use the same tools, panes too: the strip's plug button shows how to connect it.
//! See `docs/LIVE_DESKTOP.md`.

use std::{
    collections::HashMap,
    sync::mpsc::{channel, Receiver, Sender},
    time::{Duration, Instant},
};

use mira::{
    live::{History, Live},
    panes::{Pane, PaneKind, Panes, Shown},
    render::{frame_texture, view_texture},
    time::Time,
};
use mira::reflect::{json, Value};
use neo::prelude::*;
use neo::{wgpu, Graphics, Image, KeyEvent, Rect};
use neo_desktop::{AppPrefs, Desktop, DesktopMsg};

use crate::editor::{
    agent::{self, Agent, Heard, NoAgent},
    play_input,
};

/// How far Back goes: two seconds of frames, at sixty a second.
pub const BACK_FRAMES: u64 = 120;

/// How wide the column of panes is, in points.
const PANES_WIDTH: f32 = 360.0;

/// How tall what the agent has said is, when it is open.
const TRANSCRIPT_HEIGHT: f32 = 300.0;

/// What the agent is told of the window it works for, with each question.
pub const INSTRUCTIONS: &str = "You are working with a person in Mira Live: they are playing a Mira game in a window on their own computer while they ask you things, and you reach the same running game through the mira_* tools. The game keeps running while you work, so what you see may move. Besides the game, you can open panes beside it with mira_pane_open: live views the game itself reads again every frame (watched values, a plot of a number over time, a table of entities, a note in Markdown, or the scene from a camera of the pane's own, fixed or following an entity, or a map straight down). Open one whenever showing something live helps the person more than telling them once: what you are investigating, a value they are tuning, the thing they asked about. Give each a short title and an id of your own so you can update it (mira_pane_update) instead of opening another, and close panes that no longer help (mira_pane_close). mira_panes tells you what each shows now, and which the person closed (don't open those again unless asked). Keep your written answers short: the person is playing.";

/// What happens in the window.
#[derive(Clone, Debug)]
pub enum Message {
    /// The game's picture has this much room, at this many pixels to the point.
    Resized(Rect, f32),
    /// Something done in the game's picture: the game's to hear.
    Input(ViewportEvent),
    Pause,
    Step,
    Back,
    Writing(Action),
    Ask,
    Stop,
    Approve(u64, bool),
    Unfolded(String, bool),
    /// Show or hide what the agent has said.
    Transcript(bool),
    /// The person closed a pane.
    ClosePane(String),
    /// The person folded a pane down to its title, or opened it again.
    FoldPane(String),
    /// Show how to connect an agent of their own.
    Connect,
    Desktop(DesktopMsg),
}

/// The desktop Mira Live window.
pub struct LiveClient {
    game: mira::app::App,
    graphics: Option<Graphics>,
    hosted: bool,
    size: (u32, u32),
    scale: f32,
    shown: Option<(wgpu::Texture, Image)>,
    /// Each view pane's picture, by the pane's id.
    pictures: HashMap<String, (wgpu::Texture, Image)>,
    /// The panes' revision last drawn, and the panes as last read.
    panes_seen: u64,
    panes: Vec<Pane>,
    folded: Vec<String>,
    status: (bool, u64),
    agent: Box<dyn Agent>,
    said: Vec<Entry<String, Message>>,
    asks: Vec<(u64, usize)>,
    writing: Document,
    working: bool,
    heard: (Sender<Heard>, Receiver<Heard>),
    transcript: bool,
    /// What the window's own MCP server is, to tell an agent elsewhere: the address and token.
    serving: Option<(String, String)>,
    desktop: Desktop,
    /// Whether the game is a rehearsal to direct ([`crate::rehearsal`]), and whether its
    /// actors' panes have been opened.
    rehearsing: bool,
    cast_panes: bool,
    /// In a rehearsal, an agent playing each actor, made when the actor is first given a note.
    cast: Vec<Player>,
}

/// The agent playing one actor.
struct Player {
    actor: mira::ecs::Entity,
    name: String,
    agent: Box<dyn Agent>,
    heard: (Sender<Heard>, Receiver<Heard>),
    /// What it has said in answer to the note it is on.
    said: String,
}

/// Mira Live on a game, with Claude Code as its agent, not yet opened.
pub fn app(mut game: mira::app::App) -> LiveClient {
    // Back needs moments kept: the engine keeps one every thirty frames when asked.
    game.world.resource_mut::<History>().recording = true;
    let token = mira::mcp_http::new_token();
    let serving = game.serve_mcp_with_token("127.0.0.1:0", &token);
    let mut live = LiveClient::new(game);
    match serving {
        Ok(address) => {
            let url = format!("http://{address}/mcp");
            live.serving = Some((url.clone(), token.clone()));
            live.with_agent(agent::ClaudeCode::new(url, token).with_instructions(INSTRUCTIONS))
        }
        Err(err) => {
            log::error!("the agent can't be given the game's tools: {err}");
            live
        }
    }
}

/// Mira Live on a rehearsal ([`crate::rehearsal`]): notes typed to an actor by name go to that
/// actor (at once to the engine, then to the agent playing them); `action`, `cut` and
/// `playback` work the takes; anything else goes to the assistant, told it is directing.
pub fn rehearsal(mut game: mira::app::App) -> LiveClient {
    game.world.resource_mut::<History>().recording = true;
    let token = mira::mcp_http::new_token();
    let serving = game.serve_mcp_with_token("127.0.0.1:0", &token);
    let mut live = LiveClient::new(game);
    live.rehearsing = true;
    match serving {
        Ok(address) => {
            let url = format!("http://{address}/mcp");
            live.serving = Some((url.clone(), token.clone()));
            let told = format!("{INSTRUCTIONS}\n\n{}", crate::rehearsal::DIRECTING);
            live.with_agent(agent::ClaudeCode::new(url, token).with_instructions(told))
        }
        Err(err) => {
            log::error!("the agent can't be given the game's tools: {err}");
            live
        }
    }
}

impl LiveClient {
    pub fn new(game: mira::app::App) -> Self {
        Self {
            game,
            graphics: None,
            hosted: false,
            size: (0, 0),
            scale: 1.0,
            shown: None,
            pictures: HashMap::new(),
            panes_seen: u64::MAX,
            panes: Vec::new(),
            folded: Vec::new(),
            status: (false, 0),
            agent: Box::new(NoAgent),
            rehearsing: false,
            cast_panes: false,
            cast: Vec::new(),
            said: Vec::new(),
            asks: Vec::new(),
            writing: Document::new(""),
            working: false,
            heard: channel(),
            transcript: false,
            serving: None,
            desktop: Desktop::with_prefs_file(AppPrefs::path_for("mira-live")),
        }
    }

    /// Gives the window the agent its line asks.
    pub fn with_agent(mut self, agent: impl Agent + 'static) -> Self {
        self.agent = Box::new(agent);
        self
    }

    /// Opens the window, and returns when it is closed.
    pub fn run(self) -> Result<(), Box<dyn std::error::Error>> {
        if let Some((url, token)) = &self.serving {
            println!("mira-live: the game's tools are at {url}");
            println!("  claude mcp add --transport http mira {url} --header \"Authorization: Bearer {token}\"");
        }
        neo::run(self)?;
        Ok(())
    }

    pub fn game(&self) -> &mira::app::App {
        &self.game
    }

    pub fn game_mut(&mut self) -> &mut mira::app::App {
        &mut self.game
    }

    /// What has been said with the agent.
    pub fn said(&self) -> &[Entry<String, Message>] {
        &self.said
    }

    /// The panes as last drawn.
    pub fn panes(&self) -> &[Pane] {
        &self.panes
    }

    /// The command that connects Claude Code elsewhere on this machine to this game.
    pub fn connect_command(&self) -> Option<String> {
        self.serving.as_ref().map(|(url, token)| {
            format!("claude mcp add --transport http mira {url} --header \"Authorization: Bearer {token}\"")
        })
    }

    fn note(&mut self, who: Speaker, text: impl Into<String>) {
        self.said.push(Entry::Said(Said::new(who, text.into())));
    }

    fn tool(&mut self, id: &str) -> Option<&mut ToolRow<String>> {
        self.said.iter_mut().rev().find_map(|entry| match entry {
            Entry::Tool(tool) if tool.id == id => Some(tool),
            _ => None,
        })
    }

    /// Takes in what the agent has said, and what it asks leave for. Says whether there was
    /// anything.
    fn listen(&mut self) -> bool {
        let mut any = false;
        let waiting: Vec<mira::remote::Approval> = self
            .game
            .world
            .get_resource::<mira::remote::Approvals>()
            .map_or(Vec::new(), |approvals| approvals.waiting().cloned().collect());
        for asked in waiting {
            if self.asks.iter().any(|(id, _)| *id == asked.id) {
                continue;
            }
            any = true;
            // A question waits in what the agent has said, so that is shown.
            self.transcript = true;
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
        while let Ok(heard) = self.heard.1.try_recv() {
            any = true;
            match heard {
                Heard::Text(more) => match self.said.last_mut() {
                    Some(Entry::Said(last)) if last.who == Speaker::Them => last.text += &more,
                    _ => self.note(Speaker::Them, more),
                },
                Heard::Tool { id, name } => self.said.push(Entry::Tool(ToolRow::new(id, name, ""))),
                Heard::Given { id, more } => {
                    if let Some(tool) = self.tool(&id) {
                        tool.input += &more;
                        tool.summary = tool.input.chars().take(60).collect();
                    }
                }
                Heard::Back { id, text, failed, picture } => {
                    if let Some(tool) = self.tool(&id) {
                        tool.result = text;
                        tool.state = if failed { ToolState::Failed } else { ToolState::Done };
                        tool.image = picture.map(|(width, height, pixels)| Image::new(width, height, pixels));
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

    /// Takes a line typed in a rehearsal, if it is the window's own: a note to one actor, or
    /// action, cut or playback. Says whether it was.
    fn direct(&mut self, asked: &str) -> bool {
        use crate::rehearsal::Direction;
        let direction = crate::rehearsal::direction(&mut self.game.world, asked);
        let ask = |game: &mut mira::app::App, request: Value| {
            let answer = mira::remote::respond(game, &json::to_string(&request));
            let answer = json::parse(&answer).unwrap_or(Value::Null);
            match answer.field("error") {
                Some(Value::Text(why)) => Err(why.clone()),
                _ => Ok(answer.field("ok").cloned().unwrap_or(Value::Null)),
            }
        };
        let request = |fields: &[(&str, Value)]| Value::Map(fields.iter().map(|(key, value)| ((*key).to_owned(), value.clone())).collect());
        let number = |value: &Value, key: &str| value.field(key).and_then(Value::as_f64).map_or(0, |n| n as i64);
        match direction {
            Direction::Assistant => return false,
            Direction::Action => {
                self.note(Speaker::You, asked);
                match ask(&mut self.game, request(&[("cmd", Value::Text("take".into())), ("action", Value::Text("start".into()))])) {
                    Ok(answer) => self.note(Speaker::Note, format!("Rolling: take {}.", number(&answer, "recording"))),
                    Err(why) => self.note(Speaker::Note, why),
                }
            }
            Direction::Cut => {
                self.note(Speaker::You, asked);
                match ask(&mut self.game, request(&[("cmd", Value::Text("take".into())), ("action", Value::Text("stop".into()))])) {
                    Ok(answer) => {
                        let seconds = answer.field("seconds").and_then(Value::as_f64).unwrap_or(0.0);
                        self.note(Speaker::Note, format!("Cut: take {} kept, {seconds:.1} seconds. Say playback to see it.", number(&answer, "number")));
                    }
                    Err(why) => self.note(Speaker::Note, why),
                }
            }
            Direction::Playback(take) => {
                self.note(Speaker::You, asked);
                let mut fields = vec![("cmd", Value::Text("take".into())), ("action", Value::Text("play".into()))];
                if let Some(take) = take {
                    fields.push(("number", Value::Int(i64::from(take))));
                }
                match ask(&mut self.game, request(&fields)) {
                    Ok(answer) => self.note(Speaker::Note, format!("Playing back take {}.", number(&answer, "number"))),
                    Err(why) => self.note(Speaker::Note, why),
                }
            }
            Direction::Note(actor, words) => {
                self.note(Speaker::You, asked);
                // At once: the engine's own reading of the note.
                let quick = ask(&mut self.game, request(&[("cmd", Value::Text("actor_note".into())), ("actor", Value::Int(actor.to_bits() as i64)), ("note", Value::Text(words.clone()))]));
                let name = self.game.world.get::<mira::transform::Name>(actor).map_or_else(String::new, |name| name.0.clone());
                if let Ok(Value::List(changed)) = quick.as_ref().map(|answer| answer.field("changed").cloned().unwrap_or(Value::Null)) {
                    let changed: Vec<String> = changed.iter().filter_map(|c| if let Value::Text(c) = c { Some(c.clone()) } else { None }).collect();
                    if !changed.is_empty() {
                        self.note(Speaker::Note, format!("{name} heard it: {}.", changed.join("; ")));
                    }
                }
                // Then the agent playing them, for their own reading.
                self.ask_player(actor, &name, &words);
            }
        }
        true
    }

    /// Gives the agent playing an actor a note, making the agent if there is none yet. A note
    /// given while it is still on the last one stops that and starts on this.
    fn ask_player(&mut self, actor: mira::ecs::Entity, name: &str, words: &str) {
        let Some((url, token)) = self.serving.clone() else {
            self.note(Speaker::Note, format!("No agent can play {name}: the game isn't serving its tools."));
            return;
        };
        if !self.cast.iter().any(|player| player.actor == actor) {
            let character = self.game.world.get::<mira::actor::Actor>(actor).map_or_else(String::new, |actor| actor.character.clone());
            let mut agent = agent::ClaudeCode::new(url, token)
                .with_instructions(crate::rehearsal::actor_instructions(name, &character))
                .with_only_tools(&["mira_actors", "mira_actor_beat", "mira_describe"]);
            // An actor may run a smaller, quicker model, or (to try it without Claude Code) a
            // stand-in such as `scripts/rehearsal-stand-in-actor.py`.
            if let Ok(model) = std::env::var("MIRA_ACTOR_MODEL") {
                agent = agent.with_model(model);
            }
            if let Some(program) = std::env::var_os("MIRA_ACTOR_AGENT") {
                agent = agent.with_program(program);
            }
            self.cast.push(Player { actor, name: name.to_owned(), agent: Box::new(agent), heard: channel(), said: String::new() });
        }
        let Some(player) = self.cast.iter_mut().find(|player| player.actor == actor) else { return };
        player.agent.stop();
        player.said.clear();
        let asked = format!("A direction note from the director for {name}: \"{words}\". Read your beat with mira_actors, then write your new beat with mira_actor_beat.");
        player.agent.ask(&asked, player.heard.0.clone());
    }

    /// Takes in what the agents playing the actors have said: each one's answer, once it ends.
    fn listen_to_cast(&mut self) -> bool {
        let mut said = Vec::new();
        for player in &mut self.cast {
            while let Ok(heard) = player.heard.1.try_recv() {
                match heard {
                    Heard::Text(more) => player.said += &more,
                    Heard::Done => {
                        let words = std::mem::take(&mut player.said);
                        if !words.trim().is_empty() {
                            said.push((Speaker::Them, format!("{}: {}", player.name, words.trim())));
                        }
                    }
                    Heard::Failed(why) => said.push((Speaker::Note, format!("The agent playing {} stopped: {why}", player.name))),
                    _ => {}
                }
            }
        }
        let any = !said.is_empty();
        for (who, words) in said {
            self.note(who, words);
        }
        any
    }

    /// Opens a pane for each actor once the rehearsal is up: what they are doing, what they
    /// are saying, and the notes their agent hasn't answered yet.
    fn open_cast_panes(&mut self) {
        if !self.rehearsing || self.cast_panes {
            return;
        }
        let (_, actors) = mira::actor::names(&mut self.game.world);
        if actors.is_empty() {
            return;
        }
        self.cast_panes = true;
        for name in actors {
            let row = |label: &str, path: &str| {
                Value::Map(vec![
                    ("label".to_owned(), Value::Text(label.to_owned())),
                    ("named".to_owned(), Value::Text(name.clone())),
                    ("component".to_owned(), Value::Text("mira.Actor".to_owned())),
                    ("path".to_owned(), Value::Text(path.to_owned())),
                ])
            };
            let request = Value::Map(vec![
                ("cmd".to_owned(), Value::Text("pane_open".to_owned())),
                ("kind".to_owned(), Value::Text("watch".to_owned())),
                ("id".to_owned(), Value::Text(format!("actor-{}", name.to_lowercase()))),
                ("title".to_owned(), Value::Text(name.clone())),
                ("by".to_owned(), Value::Text("rehearsal".to_owned())),
                ("rows".to_owned(), Value::List(vec![row("doing", "intent"), row("saying", "saying"), row("notes waiting", "notes")])),
            ]);
            mira::remote::respond(&mut self.game, &json::to_string(&request));
        }
    }

    /// Reads the panes again when they have changed, and their pictures. Says whether
    /// anything did.
    fn look_at_panes(&mut self) -> bool {
        let Some(panes) = self.game.world.get_resource::<Panes>() else {
            return false;
        };
        let mut changed = false;
        if panes.revision() != self.panes_seen {
            self.panes_seen = panes.revision();
            self.panes = panes.iter().cloned().collect();
            let open: Vec<&str> = self.panes.iter().map(|pane| pane.id.as_str()).collect();
            self.pictures.retain(|id, _| open.contains(&id.as_str()));
            self.folded.retain(|id| open.contains(&id.as_str()));
            changed = true;
        }
        for pane in &self.panes {
            let Shown::View(Some(camera)) = pane.shown else { continue };
            let frame = view_texture(&self.game.world, camera);
            if frame.as_ref() != self.pictures.get(&pane.id).map(|(texture, _)| texture) {
                match frame {
                    Some(texture) => {
                        self.pictures.insert(pane.id.clone(), pictured(texture));
                    }
                    None => {
                        self.pictures.remove(&pane.id);
                    }
                }
                changed = true;
            }
        }
        changed
    }

    /// One pane, as a card.
    fn pane(&self, pane: &Pane) -> Element<Message> {
        let folded = self.folded.contains(&pane.id);
        let head = row()
            .align(Align::Center)
            .spacing(4.0)
            .push(text(pane.title.clone()).weight(Weight::SEMIBOLD).size(13.0))
            .push(Space::fill_x())
            .push(
                icon_button(if folded { icons::CHEVRON_DOWN } else { icons::CHEVRON_UP }, 22.0)
                    .kind(ButtonKind::Ghost)
                    .on_press(Message::FoldPane(pane.id.clone())),
            )
            .push(icon_button(icons::X, 22.0).kind(ButtonKind::Ghost).on_press(Message::ClosePane(pane.id.clone())));
        let mut card = column().spacing(6.0).width(Length::Fill).push(head);
        if !folded {
            card = card.push(self.pane_body(pane));
            if pane.kind != PaneKind::Text && !pane.text.is_empty() {
                card = card.push(text(pane.text.clone()).size(12.0).tone(Tone::Muted));
            }
        }
        container(card).padding(10.0).width(Length::Fill).surface(Surface::Card).into()
    }

    fn pane_body(&self, pane: &Pane) -> Element<Message> {
        match (&pane.kind, &pane.shown) {
            (PaneKind::Text, _) => markdown(&pane.text).into(),
            (_, Shown::Rows(rows)) => {
                let mut list = column().spacing(3.0).width(Length::Fill);
                for (label, value) in rows {
                    let value: Element<Message> = match value {
                        Ok(value) => text(value.clone()).size(12.5).mono().into(),
                        Err(why) => text(why.clone()).size(12.0).tone(Tone::Warn).into(),
                    };
                    list = list.push(
                        row()
                            .spacing(8.0)
                            .push(container(text(label.clone()).size(12.5).tone(Tone::Muted)).width(Length::Portion(2)))
                            .push(container(value).width(Length::Portion(3))),
                    );
                }
                list.into()
            }
            (_, Shown::Plot { samples, latest }) => {
                let values: Vec<f32> = samples.iter().map(|value| *value as f32).collect();
                let (low, high) = values.iter().fold((f32::INFINITY, f32::NEG_INFINITY), |(l, h), v| (l.min(*v), h.max(*v)));
                let (low, high) = if low.is_finite() { (low, high) } else { (0.0, 1.0) };
                let pad = ((high - low) * 0.1).max(1e-3);
                let latest: Element<Message> = match latest {
                    Ok(value) => text(mira::panes::number(*value)).size(20.0).weight(Weight::SEMIBOLD).mono().into(),
                    Err(why) => text(why.clone()).size(12.0).tone(Tone::Warn).into(),
                };
                column()
                    .spacing(4.0)
                    .width(Length::Fill)
                    .push(latest)
                    .push(sparkline(values, low - pad, high + pad).height(72.0))
                    .push(
                        text(if low.is_finite() && samples.len() > 1 {
                            format!("low {}  ·  high {}", mira::panes::number(low as f64), mira::panes::number(high as f64))
                        } else {
                            String::new()
                        })
                        .size(11.0)
                        .tone(Tone::Faint),
                    )
                    .into()
            }
            (_, Shown::Table { headers, rows, total }) => {
                let cell = |words: String, head: bool| -> Element<Message> {
                    let words = text(words).size(12.0);
                    let words = if head { words.tone(Tone::Muted).weight(Weight::MEDIUM) } else { words.mono() };
                    container(words).width(Length::Fill).into()
                };
                let mut table = column().spacing(3.0).width(Length::Fill);
                table = table.push(headers.iter().fold(row().spacing(6.0), |line, head| line.push(cell(head.clone(), true))));
                for (_, cells) in rows {
                    table = table.push(cells.iter().fold(row().spacing(6.0), |line, value| line.push(cell(value.clone(), false))));
                }
                if *total > rows.len() {
                    table = table.push(text(format!("and {} more", total - rows.len())).size(11.0).tone(Tone::Faint));
                }
                table.into()
            }
            (_, Shown::View(_)) => match self.pictures.get(&pane.id) {
                Some((_, image)) => {
                    let (width, height) = pane.view.as_ref().map_or((480, 270), |view| view.size);
                    // As wide as the column, as tall as the picture's shape makes it.
                    let tall = (PANES_WIDTH - 20.0) * height as f32 / width as f32;
                    let shown = picture(image).width(Length::Fill).height(tall);
                    // A map that follows something marks it in the middle.
                    match pane.view.as_ref() {
                        Some(view) if view.follow.is_some() && view.orthographic_height.is_some() => stack()
                            .push(shown)
                            .push(
                                container(container(Space::new(10.0, 10.0)).surface(Surface::Accent).radius(5.0))
                                    .width(Length::Fill)
                                    .height(tall)
                                    .center(),
                            )
                            .into(),
                        _ => shown.into(),
                    }
                }
                None => text("Drawing…").size(12.0).tone(Tone::Faint).into(),
            },
            (_, _) => text("Reading…").size(12.0).tone(Tone::Faint).into(),
        }
    }
}

fn pictured(texture: wgpu::Texture) -> (wgpu::Texture, Image) {
    // The window's canvas holds colours as they are stored, so it is given the frame's bytes
    // and not what an sRGB view would make of them.
    let view = texture.create_view(&wgpu::TextureViewDescriptor {
        format: Some(texture.format().remove_srgb_suffix()),
        ..Default::default()
    });
    let image = Image::from_texture(view, texture.width(), texture.height());
    (texture, image)
}

impl App for LiveClient {
    type Message = Message;

    fn theme(&self, system: Scheme) -> Theme {
        let mut theme = self.desktop.theme(system);
        theme.glass.enabled = self.desktop.prefs.glass;
        theme
    }

    fn app_menu(&self) -> Vec<MenuEntry<Message>> {
        self.desktop.app_menu(Message::Desktop)
    }

    fn subscriptions(&self) -> Vec<Subscription<Message>> {
        vec![Desktop::subscription(Message::Desktop(DesktopMsg::Poll))]
    }

    fn on_key(&self, key: &KeyEvent) -> Option<Message> {
        // Command or Control and a full stop stops the agent.
        let held = key.modifiers.logo || key.modifiers.ctrl;
        match &key.key {
            neo::Key::Character(letter) if key.pressed && held && letter == "." && self.working => Some(Message::Stop),
            _ => None,
        }
    }

    fn window(&self) -> WindowSettings {
        WindowSettings {
            size: neo::Size::new(1360.0, 820.0),
            min_size: Some(neo::Size::new(720.0, 480.0)),
            app_id: Some("dev.mira.Live".to_owned()),
            ..WindowSettings::default()
        }
    }

    fn title(&self) -> String {
        "Mira Live".to_owned()
    }

    fn wanted_features(&self, available: wgpu::Features) -> wgpu::Features {
        available & (wgpu::Features::POLYGON_MODE_LINE | wgpu::Features::TEXTURE_COMPRESSION_BC)
    }

    fn wanted_limits(&self, available: &wgpu::Limits) -> wgpu::Limits {
        wgpu::Limits {
            max_buffer_size: available.max_buffer_size,
            ..wgpu::Limits::default()
        }
    }

    fn steps_unseen(&self) -> bool {
        true
    }

    fn graphics(&mut self, graphics: &Graphics) {
        self.graphics = Some(graphics.clone());
    }

    fn step(&mut self, _now: Instant, _dt: Duration) -> bool {
        let (Some(graphics), (width, height)) = (&self.graphics, self.size) else {
            return false;
        };
        if width == 0 || height == 0 {
            return false;
        }
        if !self.hosted {
            let format = wgpu::TextureFormat::Rgba8UnormSrgb;
            self.game.host(graphics.device.clone(), graphics.queue.clone(), format, width, height);
            self.hosted = true;
        }
        self.game.update();
        self.open_cast_panes();
        let mut changed = self.listen();
        changed |= self.listen_to_cast();
        changed |= self.look_at_panes();
        let frame = frame_texture(&self.game.world);
        if frame.as_ref() != self.shown.as_ref().map(|(texture, _)| texture) {
            self.shown = frame.map(pictured);
            changed = true;
        }
        let status = (
            self.game.world.get_resource::<Live>().is_some_and(Live::is_paused),
            self.game.world.get_resource::<Time>().map_or(0, Time::frame_count),
        );
        // The frame number is drawn a few times a second, not every frame.
        if status.0 != self.status.0 || status.1 / 10 != self.status.1 / 10 {
            self.status = status;
            changed = true;
        }
        changed
    }

    fn update(&mut self, message: Message) {
        match message {
            Message::Resized(bounds, scale) => {
                let size = ((bounds.w * scale).round() as u32, (bounds.h * scale).round() as u32);
                self.scale = scale;
                if std::mem::replace(&mut self.size, size) != size && self.hosted {
                    self.game.host_resized(size.0, size.1);
                }
            }
            Message::Input(event) => play_input(&mut self.game, self.scale, event),
            Message::Pause => {
                if let Some(live) = self.game.world.get_resource_mut::<Live>() {
                    if live.is_paused() {
                        live.resume();
                    } else {
                        live.pause();
                    }
                }
            }
            Message::Step => {
                if let Some(live) = self.game.world.get_resource_mut::<Live>() {
                    live.pause();
                    live.step_frames(1);
                }
            }
            Message::Back => {
                if History::rewind(&mut self.game.world, BACK_FRAMES).is_none() {
                    self.note(Speaker::Note, "Nothing kept to go back to yet.");
                }
            }
            Message::Writing(action) => {
                self.writing.apply(action);
            }
            Message::Ask => {
                let asked = self.writing.text().trim().to_owned();
                if asked.is_empty() {
                    return;
                }
                // In a rehearsal, a note to an actor or a word for the takes is the window's
                // own to deal with, even while the assistant is at work.
                if self.rehearsing && self.direct(&asked) {
                    self.writing = Document::new("");
                    return;
                }
                if self.working {
                    return;
                }
                self.writing = Document::new("");
                self.note(Speaker::You, asked.clone());
                self.working = true;
                self.agent.ask(&asked, self.heard.0.clone());
            }
            Message::Approve(id, allowed) => {
                let Some(at) = self.asks.iter().position(|(asked, _)| *asked == id) else {
                    return;
                };
                let (_, place) = self.asks.remove(at);
                if let Some(approvals) = self.game.world.get_resource_mut::<mira::remote::Approvals>() {
                    approvals.answer(id, allowed);
                }
                if let Some(Entry::Ask(asked)) = self.said.get(place) {
                    let wanted = asked.what.trim_start_matches("The agent wants to use ");
                    let said = if allowed { format!("Allowed: {wanted}") } else { format!("Refused: {wanted}") };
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
            Message::Transcript(open) => self.transcript = open,
            Message::ClosePane(id) => {
                if let Some(panes) = self.game.world.get_resource_mut::<Panes>() {
                    panes.close_by_person(&id);
                }
            }
            Message::FoldPane(id) => {
                if let Some(at) = self.folded.iter().position(|folded| *folded == id) {
                    self.folded.remove(at);
                } else {
                    self.folded.push(id);
                }
            }
            Message::Connect => {
                let said = match self.connect_command() {
                    Some(command) => format!(
                        "To have Claude Code in a terminal on this machine work on this game too, panes and all, run:\n\n```\n{command}\n```\n\nThe address and token last until Mira Live is closed."
                    ),
                    None => "This game serves no tools, so no agent can reach it.".to_owned(),
                };
                self.note(Speaker::Note, said);
                self.transcript = true;
            }
            Message::Desktop(message) => {
                self.desktop.update(message);
            }
        }
    }

    fn view(&self) -> Element<Message> {
        let (paused, frame) = self.status;
        let tool = |glyph, press: Message| icon_button(glyph, 30.0).kind(ButtonKind::Ghost).on_press(press);
        let state = if self.working {
            "the agent is working"
        } else if self.panes.is_empty() {
            "ask for a pane: \"show me the player's speed\""
        } else {
            ""
        };
        let bar = row()
            .align(Align::Center)
            .spacing(2.0)
            .push(
                icon_button(if paused { icons::PLAY } else { icons::PAUSE }, 30.0)
                    .kind(ButtonKind::Accent)
                    .on_press(Message::Pause),
            )
            .push(tool(icons::STEP_FORWARD, Message::Step))
            .push(tool(icons::REWIND, Message::Back))
            .push(container(text(if paused { format!("paused  ·  frame {frame}") } else { format!("frame {frame}") }).size(12.0).tone(Tone::Muted)).padding([10.0, 0.0]))
            .push(Space::fill_x())
            .push(text(state).size(12.0).tone(Tone::Faint))
            .push(tool(icons::PLUG, Message::Connect))
            .push(tool(icons::SETTINGS, Message::Desktop(DesktopMsg::OpenSettings)));
        let bar = container(bar).padding([10.0, 4.0]).width(Length::Fill);
        let game = viewport(self.shown.as_ref().map(|(_, image)| image))
            .on_resize(Message::Resized)
            .on_input(Message::Input)
            .playing(true);
        let mut middle = row().width(Length::Fill).height(Length::Fill).push(container(game).width(Length::Fill).height(Length::Fill));
        if !self.panes.is_empty() {
            // The newest at the top, where it is seen as it opens.
            let cards = self.panes.iter().rev().fold(column().spacing(10.0).width(Length::Fill), |cards, pane| cards.push(self.pane(pane)));
            middle = middle.push(Divider::vertical()).push(
                container(scrollable(container(cards).padding(10.0)))
                    .width(PANES_WIDTH)
                    .height(Length::Fill),
            );
        }
        let asking = prompt(&self.writing, Message::Writing).on_submit(Message::Ask).placeholder(if self.working {
            "The agent is working…"
        } else {
            "Ask the agent about the game, to change it, or to show you something"
        });
        let line = row()
            .align(Align::Center)
            .spacing(6.0)
            .push(container(asking).width(Length::Fill))
            .push(button("Stop").on_press_maybe(self.working.then_some(Message::Stop)))
            .push(
                icon_button(if self.transcript { icons::CHEVRON_DOWN } else { icons::CHEVRON_UP }, 30.0)
                    .kind(ButtonKind::Ghost)
                    .on_press(Message::Transcript(!self.transcript)),
            );
        let mut whole = column()
            .width(Length::Fill)
            .height(Length::Fill)
            .push(bar)
            .push(Divider::horizontal())
            .push(middle);
        if self.transcript {
            let said: Element<Message> = if self.said.is_empty() {
                container(text("Nothing said yet.").tone(Tone::Faint)).padding(12.0).into()
            } else {
                conversation(&self.said, Message::Unfolded)
            };
            whole = whole.push(Divider::horizontal()).push(container(said).height(TRANSCRIPT_HEIGHT).width(Length::Fill));
        } else if let Some(Entry::Said(last)) = self.said.iter().rev().find(|entry| matches!(entry, Entry::Said(said) if said.who != Speaker::You)) {
            // Shut, the last thing the agent said, a line of it, over the line to ask.
            let line: String = last.text.lines().rev().find(|line| !line.trim().is_empty()).unwrap_or_default().chars().take(180).collect();
            whole = whole.push(Divider::horizontal()).push(
                mouse_area(container(text(line).size(12.5).tone(Tone::Muted)).padding([12.0, 6.0]).width(Length::Fill))
                    .on_press(|| Message::Transcript(true)),
            );
        }
        let whole = whole.push(Divider::horizontal()).push(container(line).padding([10.0, 8.0]).width(Length::Fill));
        self.desktop.with_settings(whole, "Mira Live Settings", Message::Desktop, vec![])
    }
}
