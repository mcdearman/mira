//! The Output Log and the MCP panel: what the engine and the game have said, with a line at
//! the bottom to tell the game things, as in the editors people know; and what agents are
//! doing to the game through the MCP server it serves.
//!
//! The command line speaks two ways. **Cmd** is the debug connection's commands (`pause`,
//! `entities with=mira.Camera`), answered at once. **MCP** calls one of the game's MCP tools
//! (`mira_screenshot width=640`, the `mira_` may be left off) through the server, as an agent
//! would, so the call shows in the MCP panel with the agents' own; its answer comes when the
//! game has given it.

use std::sync::mpsc::{channel, Receiver, Sender};

use mira::{
    logging,
    mcp_http::{call_tool, McpCall, ToolAnswer},
    reflect::{json, Value},
};
use neo::{prelude::*, Image};

use super::{panels::request, Editor, Message};

/// How many of the log's last lines are shown.
const SHOWN: usize = 400;
/// How many commands are kept, with their answers, and how many typed lines are kept to go
/// back to with Up.
const ASKED_KEPT: usize = 60;
const HISTORY_KEPT: usize = 100;
/// The names offered under the line as it is typed.
const OFFERED: usize = 8;

/// Which way the command line speaks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Speaks {
    /// The debug connection's commands, answered at once.
    Cmd,
    /// The game's MCP tools, called through its server.
    Mcp,
}

/// Something done in the Output Log or the MCP panel.
#[derive(Clone, Debug)]
pub enum Said {
    /// What is in the command line now.
    Typed(String),
    /// Enter: run it.
    Submit,
    /// Up (-1) or Down (1): back and forward through what was run.
    Arrow(i32),
    /// The command line speaks this way from now on.
    Speak(Speaks),
    /// A name offered under the line was clicked: it is put in the line.
    Take(String),
    /// Lines of this level are shown, or not: 0 errors, 1 warnings, 2 information, 3 the rest.
    Level(usize),
    /// Only lines with this in them are shown.
    Filter(String),
    /// What has been said so far is put away.
    Clear,
    /// A call in the MCP panel is opened to show all of it, or shut.
    Open(u64),
    /// The command to give an agent to reach the game is shown, or hidden (it carries the
    /// server's token).
    ShowConnect,
}

/// A command run from the line, and what came of it.
pub struct Asked {
    pub typed: String,
    pub speaks: Speaks,
    /// The number of the last log line before it, so that it is shown among the log lines in
    /// the order things happened.
    after: Option<u64>,
    /// What came back, or nothing while it is waited for.
    pub answer: Option<String>,
    pub failed: bool,
    pictures: Vec<Image>,
}

/// What a call through the server sent back, for the command it was made for.
type Came = (usize, Result<(ToolAnswer, Vec<(u32, u32, Vec<u8>)>), String>);

/// Tells a command made through the server how it ended, when the thread making it ends
/// without having said.
struct Tell {
    place: usize,
    tell: Option<Sender<Came>>,
}

impl Drop for Tell {
    fn drop(&mut self) {
        if let Some(tell) = self.tell.take() {
            let _ = tell.send((self.place, Err("the call ended without an answer".to_owned())));
        }
    }
}

/// The Output Log's and the MCP panel's own state.
pub struct Output {
    pub typed: String,
    pub speaks: Speaks,
    history: Vec<String>,
    /// Where in the history Up has gone back to, and what was being typed before it did, to
    /// have back when Down comes past the newest.
    back: Option<usize>,
    draft: String,
    pub asked: Vec<Asked>,
    /// How many commands were let go from the front of `asked`, so that an answer still on
    /// its way finds its own.
    let_go: usize,
    /// Errors, warnings, information, and the rest: whether each is shown.
    levels: [bool; 4],
    pub filter: String,
    /// What was said up to this log line has been put away.
    cleared: Option<u64>,
    came: (Sender<Came>, Receiver<Came>),
    /// The calls opened in the MCP panel.
    open: Vec<u64>,
    connect_shown: bool,
    /// The token the game's MCP server wants, if the app gave it one.
    pub token: Option<String>,
}

impl Default for Output {
    fn default() -> Self {
        Self {
            typed: String::new(),
            speaks: Speaks::Cmd,
            history: Vec::new(),
            back: None,
            draft: String::new(),
            asked: Vec::new(),
            let_go: 0,
            levels: [true, true, true, false],
            filter: String::new(),
            cleared: None,
            came: channel(),
            open: Vec::new(),
            connect_shown: false,
            token: None,
        }
    }
}

/// Which of the four kinds a level is.
fn kind(level: log::Level) -> usize {
    match level {
        log::Level::Error => 0,
        log::Level::Warn => 1,
        log::Level::Info => 2,
        _ => 3,
    }
}

/// A tool's full name: `screenshot` is `mira_screenshot`.
fn tool_name(word: &str) -> String {
    if word.starts_with("mira_") {
        word.to_owned()
    } else {
        format!("mira_{word}")
    }
}

/// The names the line can start with, speaking that way.
fn names(speaks: Speaks) -> Vec<String> {
    match speaks {
        Speaks::Cmd => mira::remote::COMMANDS.iter().map(|name| (*name).to_owned()).collect(),
        Speaks::Mcp => mira::mcp::tool_names(false),
    }
}

/// The names that begin with what is typed (its first word, while only that is typed), and
/// are not already all of it.
pub(super) fn offered(typed: &str, speaks: Speaks) -> Vec<String> {
    let word = typed.trim_start();
    if word.is_empty() || word.contains(char::is_whitespace) {
        return Vec::new();
    }
    let word = word.to_lowercase();
    let mut fits: Vec<String> = names(speaks)
        .into_iter()
        .filter(|name| {
            let short = name.strip_prefix("mira_").unwrap_or(name);
            (name.starts_with(&word) || short.starts_with(&word)) && *name != word && short != word
        })
        .collect();
    fits.sort();
    fits.truncate(OFFERED);
    fits
}

impl Editor {
    /// Does what was done in the Output Log or the MCP panel.
    pub(super) fn said_in_output(&mut self, said: Said) {
        let output = &mut self.output;
        match said {
            Said::Typed(typed) => {
                output.typed = typed;
                output.back = None;
            }
            Said::Submit => self.run_line(),
            Said::Arrow(way) => {
                let history = &output.history;
                if history.is_empty() {
                    return;
                }
                let at = match (output.back, way < 0) {
                    (None, true) => {
                        output.draft = output.typed.clone();
                        Some(history.len() - 1)
                    }
                    // Down with nothing gone back to leaves the line as it is.
                    (None, false) => return,
                    (Some(at), true) => Some(at.saturating_sub(1)),
                    (Some(at), false) => (at + 1 < history.len()).then_some(at + 1),
                };
                output.back = at;
                output.typed = match at {
                    Some(at) => history[at].clone(),
                    None => std::mem::take(&mut output.draft),
                };
            }
            Said::Speak(speaks) => output.speaks = speaks,
            Said::Take(name) => output.typed = format!("{name} "),
            Said::Level(level) => {
                if let Some(shown) = output.levels.get_mut(level) {
                    *shown = !*shown;
                }
            }
            Said::Filter(filter) => output.filter = filter,
            Said::Clear => {
                output.cleared = logging::lines(None).last().map(|line| line.number);
                output.let_go += output.asked.len();
                output.asked.clear();
            }
            Said::Open(number) => {
                if let Some(at) = output.open.iter().position(|open| *open == number) {
                    output.open.remove(at);
                } else {
                    output.open.push(number);
                }
            }
            Said::ShowConnect => output.connect_shown = !output.connect_shown,
        }
    }

    /// Runs what is in the command line, the way it speaks.
    pub(super) fn run_line(&mut self) {
        let typed = std::mem::take(&mut self.output.typed);
        let typed = typed.trim().to_owned();
        self.output.back = None;
        if typed.is_empty() {
            return;
        }
        if self.output.history.last() != Some(&typed) {
            self.output.history.push(typed.clone());
            let over = self.output.history.len().saturating_sub(HISTORY_KEPT);
            self.output.history.drain(..over);
        }
        let speaks = self.output.speaks;
        let after = logging::lines(None).last().map(|line| line.number);
        let mut asked = Asked { typed: typed.clone(), speaks, after, answer: None, failed: false, pictures: Vec::new() };
        match (speaks, request(&typed)) {
            (_, None) => {
                asked.answer = Some("A command is a word, then name=value for each thing it takes.".to_owned());
                asked.failed = true;
            }
            (Speaks::Cmd, Some(command)) => {
                let line = mira::remote::respond(&mut self.game, &json::to_line(&command));
                let (answer, failed) = match json::parse(&line) {
                    Ok(answer) => match (answer.field("ok"), answer.field("error")) {
                        (Some(ok), _) => (json::to_string(ok), false),
                        (_, Some(Value::Text(why))) => (format!("refused: {why}"), true),
                        _ => (line, true),
                    },
                    Err(_) => (line, true),
                };
                asked.answer = Some(answer);
                asked.failed = failed;
                self.lists = super::Lists::of(&self.game, self.chosen);
            }
            (Speaks::Mcp, Some(command)) => match self.game.mcp_address() {
                None => {
                    asked.answer = Some("This game serves no MCP, so there are no tools to call.".to_owned());
                    asked.failed = true;
                }
                Some(address) => {
                    let Value::Map(mut fields) = command else { unreachable!("a request is a map") };
                    let tool = match fields.remove(0) {
                        (_, Value::Text(word)) => tool_name(&word),
                        _ => unreachable!("a request starts with its command"),
                    };
                    let token = self.output.token.clone();
                    let tell = self.output.came.0.clone();
                    let place = self.output.let_go + self.output.asked.len();
                    // Off the app's thread: the game has to go on running frames to answer.
                    std::thread::spawn(move || {
                        // Whatever happens on this thread, the command is told how it ended:
                        // if it stops short (a panic), with that, rather than left waiting.
                        let mut tell = Tell { place, tell: Some(tell) };
                        let answer = call_tool(address, token.as_deref(), "the app's command line", &tool, Value::Map(fields)).map(|answer| {
                            let pictures = answer
                                .pictures
                                .iter()
                                .filter_map(|data| super::agent::from_base64(data))
                                .filter_map(|bytes| image::load_from_memory(&bytes).ok())
                                .map(|picture| {
                                    let picture = picture.to_rgba8();
                                    (picture.width(), picture.height(), picture.into_raw())
                                })
                                .collect();
                            (answer, pictures)
                        });
                        if let Some(sender) = tell.tell.take() {
                            let _ = sender.send((place, answer));
                        }
                    });
                }
            },
        }
        self.output.asked.push(asked);
        let over = self.output.asked.len().saturating_sub(ASKED_KEPT);
        self.output.asked.drain(..over);
        self.output.let_go += over;
    }

    /// Takes the answers of calls made from the line that have come. True if any had.
    pub(super) fn hear_output(&mut self) -> bool {
        let mut heard = false;
        while let Ok((place, came)) = self.output.came.1.try_recv() {
            heard = true;
            let Some(asked) = place.checked_sub(self.output.let_go).and_then(|at| self.output.asked.get_mut(at)) else {
                continue;
            };
            match came {
                Ok((answer, pictures)) => {
                    asked.failed = answer.failed;
                    asked.answer = Some(if answer.text.is_empty() && !pictures.is_empty() { String::new() } else { answer.text });
                    asked.pictures = pictures.into_iter().map(|(width, height, pixels)| Image::new(width, height, pixels)).collect();
                }
                Err(why) => {
                    asked.failed = true;
                    asked.answer = Some(why);
                }
            }
        }
        heard
    }

    /// The Output Log: what has been said, and the command line.
    pub(super) fn log_panel(&self) -> Element<Message> {
        let output = &self.output;
        let wanted = output.filter.to_lowercase();
        let lines = logging::lines(output.cleared);
        let mut counts = [0usize; 4];
        for line in &lines {
            counts[kind(line.level)] += 1;
        }
        let shows = |line: &logging::Line| {
            output.levels[kind(line.level)]
                && (wanted.is_empty() || line.text.to_lowercase().contains(&wanted) || line.from.to_lowercase().contains(&wanted))
        };
        // The last of those that are shown: a line looked for is found however far back.
        let shown_lines: Vec<&logging::Line> = lines.iter().filter(|line| shows(line)).collect();
        let from = shown_lines.len().saturating_sub(SHOWN);
        let mut rows = column().spacing(1.0).width(Length::Fill);
        let mut shown = 0;
        // The commands, each after the log line that was last when it was run.
        let mut asked = output.asked.iter().peekable();
        for line in &shown_lines[from..] {
            while let Some(next) = asked.next_if(|next| next.after.is_none_or(|after| after < line.number)) {
                rows = rows.push(asked_row(next));
                shown += 1;
            }
            shown += 1;
            rows = rows.push(line_row(line));
        }
        for next in asked {
            rows = rows.push(asked_row(next));
            shown += 1;
        }
        let said: Element<Message> = if shown == 0 {
            super::panels::nothing(icons::TERMINAL, "Nothing said yet, or nothing shown of what was.")
        } else {
            scrollable(container(rows).padding(8.0)).follow_end(true).into()
        };

        // Over it: which levels are shown, how many there are of each, a box to narrow it, and
        // Clear.
        let mut bar = row().spacing(4.0).align(Align::Center);
        for (at, (name, tone)) in [("Errors", Tone::Bad), ("Warnings", Tone::Warn), ("Info", Tone::Inherit), ("Debug", Tone::Muted)].into_iter().enumerate() {
            let on = output.levels[at];
            bar = bar.push(
                Button::new(
                    row()
                        .spacing(5.0)
                        .align(Align::Center)
                        .push(text(name).size(12.0).tone(if on { tone } else { Tone::Faint }))
                        .push(text(counts[at].to_string()).mono().size(11.0).tone(Tone::Faint)),
                )
                .kind(ButtonKind::Ghost)
                .selected(on)
                .on_press(Message::Output(Said::Level(at))),
            );
        }
        bar = bar
            .push(Space::fill_x())
            .push(container(text_input("Show only lines with…", output.filter.clone()).on_input(|filter| Message::Output(Said::Filter(filter)))).width(240.0))
            .push(Button::new(icon(icons::ERASER).size(14.0)).kind(ButtonKind::Ghost).on_press(Message::Output(Said::Clear)));

        // Under it: the line, which way it speaks, and the names that fit what is typed.
        let speaking = match output.speaks {
            Speaks::Cmd => 0,
            Speaks::Mcp => 1,
        };
        let mut offers = row().spacing(4.0).align(Align::Center);
        for name in offered(&output.typed, output.speaks) {
            offers = offers.push(Button::new(text(name.clone()).mono().size(11.5)).kind(ButtonKind::Ghost).on_press(Message::Output(Said::Take(name))));
        }
        let placeholder = match output.speaks {
            Speaks::Cmd => "A command, then name=value…  (pause · entities with=mira.Camera · describe)",
            Speaks::Mcp => "A tool, then name=value…  (status · screenshot width=640 · signals)",
        };
        let line = row()
            .spacing(6.0)
            .align(Align::Center)
            .push(segmented(["Cmd", "MCP"], Some(speaking), |at| Message::Output(Said::Speak(if at == 0 { Speaks::Cmd } else { Speaks::Mcp }))))
            .push(
                text_input(placeholder, output.typed.clone())
                    .on_input(|typed| Message::Output(Said::Typed(typed)))
                    .on_submit(Message::Output(Said::Submit))
                    .on_arrow(|way| Message::Output(Said::Arrow(way)))
                    .width(Length::Fill),
            );
        column()
            .width(Length::Fill)
            .height(Length::Fill)
            .push(container(bar).padding([4.0, 6.0]))
            .push(Divider::horizontal())
            .push(container(said).height(Length::Fill))
            .push(container(offers).padding([0.0, 6.0]))
            .push(container(line).padding([6.0, 6.0]))
            .into()
    }

    /// What agents are doing to the game through its MCP server, and how to reach it.
    pub(super) fn mcp_panel(&self) -> Element<Message> {
        let output = &self.output;
        let Some(address) = self.game.mcp_address() else {
            return super::panels::nothing(icons::UNPLUG, "This game serves no MCP. The app serves it for its agent; a game run alone serves it with MIRA_MCP.");
        };
        let url = format!("http://{address}/mcp");
        let guarded = self.game.mcp_guarded();
        let calls = self.game.mcp_calls(None);
        let mut clients: Vec<(String, usize)> = Vec::new();
        for call in calls.iter().filter(|call| !call.began) {
            let who = if call.own { "you".to_owned() } else { call.client.clone() };
            match clients.iter_mut().find(|(client, _)| *client == who) {
                Some((_, count)) => *count += 1,
                None => clients.push((who, 1)),
            }
        }
        let mut head = column().spacing(6.0).width(Length::Fill).push(
            row()
                .spacing(8.0)
                .align(Align::Center)
                .push(icon(icons::SERVER).size(14.0).tone(Tone::Good))
                .push(text(format!("Serving MCP at {url}")).mono().size(12.5))
                .push(text(if guarded { "· a token is wanted  · times in UTC" } else { "· open to this machine  · times in UTC" }).size(12.0).tone(Tone::Muted))
                .push(Space::fill_x())
                .push(Button::new(text(if output.connect_shown { "Hide the command" } else { "Connect an agent…" }).size(12.0)).kind(ButtonKind::Ghost).on_press(Message::Output(Said::ShowConnect))),
        );
        if output.connect_shown {
            let token = if guarded { output.token.as_deref() } else { None };
            head = head
                .push(text("Give Claude Code the game's tools with this (select it and copy):").size(12.0).tone(Tone::Muted))
                .push(text_input("", connect_command(&url, token)).width(Length::Fill));
            if guarded && token.is_none() {
                head = head.push(text("The server wants the token it was started with (MIRA_MCP_TOKEN).").size(12.0).tone(Tone::Warn));
            }
        }
        if !clients.is_empty() {
            let said: Vec<String> = clients.iter().map(|(client, count)| format!("{client}: {count}")).collect();
            head = head.push(text(format!("Calls by  {}", said.join("  ·  "))).size(12.0).tone(Tone::Muted));
        }

        let mut rows = column().spacing(2.0).width(Length::Fill);
        for call in &calls {
            rows = rows.push(self.call_row(call));
        }
        let listed: Element<Message> = if calls.is_empty() {
            super::panels::nothing(icons::PLUG, "No agent has called a tool yet. Calls made from the Output Log's MCP line show here too.")
        } else {
            scrollable(container(rows).padding(8.0)).follow_end(true).into()
        };
        column()
            .width(Length::Fill)
            .height(Length::Fill)
            .push(container(head).padding([8.0, 8.0]))
            .push(Divider::horizontal())
            .push(container(listed).height(Length::Fill))
            .into()
    }

    /// One call in the MCP panel: when, who, which tool, given what, how long it took and how
    /// it went; opened, all of what it was given and what came back.
    fn call_row(&self, call: &McpCall) -> Element<Message> {
        let open = self.output.open.contains(&call.number);
        let number = call.number;
        let when = clock(call.at);
        if call.began {
            let said = if call.failed { format!("{} could not begin: {}", call.client, call.answer) } else { format!("{} began", call.client) };
            return row()
                .spacing(8.0)
                .push(text(when).mono().size(11.5).tone(Tone::Faint))
                .push(text(said).size(12.0).tone(if call.failed { Tone::Bad } else { Tone::Muted }))
                .into();
        }
        // The program's own calls are told by the secret they carried, not by a name anyone
        // could give.
        let who = if call.own { "you, from the Log".to_owned() } else { call.client.clone() };
        let tool = if call.tool.is_empty() { "(no tool named)".to_owned() } else { call.tool.clone() };
        let (mark, tone) = if call.failed { (icons::CIRCLE_X, Tone::Bad) } else { (icons::CIRCLE_CHECK, Tone::Good) };
        let summary = row()
            .spacing(8.0)
            .align(Align::Center)
            .push(text(when).mono().size(11.5).tone(Tone::Faint))
            .push(icon(mark).size(12.0).tone(tone))
            .push(text(tool).mono().size(12.5).tone(Tone::Accent).no_wrap())
            .push(text(if open { String::new() } else { call.arguments.chars().take(80).collect() }).mono().size(12.0).tone(Tone::Muted).no_wrap())
            .push(Space::fill_x())
            .push(text(who).size(11.5).tone(if call.own { Tone::Accent } else { Tone::Faint }).no_wrap())
            .push(text(format!("{} ms", call.took.as_millis())).mono().size(11.5).tone(Tone::Faint));
        let mut whole = column().spacing(3.0).width(Length::Fill).push(mouse_area(summary).on_press(move || Message::Output(Said::Open(number))));
        if open {
            if !call.arguments.is_empty() {
                whole = whole.push(container(text(format!("given  {}", call.arguments)).mono().size(12.0).tone(Tone::Muted)).padding([0.0, 22.0]));
            }
            whole = whole.push(container(text(call.answer.clone()).mono().size(12.0).tone(if call.failed { Tone::Bad } else { Tone::Inherit })).padding([0.0, 22.0]));
        }
        container(whole).padding([3.0, 2.0]).into()
    }
}

/// The command that gives Claude Code the game's tools; with the token if one is wanted.
pub(super) fn connect_command(url: &str, token: Option<&str>) -> String {
    match token {
        Some(token) => format!("claude mcp add --transport http mira {url} --header \"Authorization: Bearer {token}\""),
        None => format!("claude mcp add --transport http mira {url}"),
    }
}

/// A time of day as hours, minutes and seconds, in UTC.
fn clock(at: std::time::SystemTime) -> String {
    let seconds = at.duration_since(std::time::UNIX_EPOCH).map_or(0, |since| since.as_secs());
    format!("{:02}:{:02}:{:02}", seconds / 3600 % 24, seconds / 60 % 60, seconds % 60)
}

/// One line of the log.
fn line_row(line: &logging::Line) -> Element<Message> {
    let tone = match line.level {
        log::Level::Error => Tone::Bad,
        log::Level::Warn => Tone::Warn,
        log::Level::Info => Tone::Inherit,
        _ => Tone::Muted,
    };
    row()
        .spacing(8.0)
        .push(text(format!("{:<5}", line.level.as_str().to_lowercase())).mono().size(12.0).tone(tone))
        .push(text(line.text.clone()).mono().size(12.0).tone(tone))
        .push(Space::fill_x())
        .push(text(super::panels::short_module(&line.from)).mono().size(11.0).tone(Tone::Faint))
        .into()
}

/// A command run from the line, and its answer.
fn asked_row(asked: &Asked) -> Element<Message> {
    let way = match asked.speaks {
        Speaks::Cmd => "›",
        Speaks::Mcp => "mcp ›",
    };
    let mut rows = column().spacing(3.0).width(Length::Fill).push(text(format!("{way} {}", asked.typed)).mono().size(12.5).tone(Tone::Accent));
    match &asked.answer {
        None => rows = rows.push(text("…").mono().size(12.0).tone(Tone::Faint)),
        Some(answer) if !answer.is_empty() => {
            rows = rows.push(text(answer.clone()).mono().size(12.0).tone(if asked.failed { Tone::Bad } else { Tone::Muted }));
        }
        Some(_) => {}
    }
    for picture in &asked.pictures {
        // As wide as it is, up to a size that leaves the log readable.
        let (width, height) = (picture.width().max(1) as f32, picture.height().max(1) as f32);
        let scale = (320.0 / width).min(200.0 / height).min(1.0);
        rows = rows.push(container(viewport(Some(picture))).width(width * scale).height(height * scale));
    }
    container(rows).padding([4.0, 0.0]).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn editor() -> Editor {
        let mut game = mira::app::App::new();
        game.add_plugins(mira::time::TimePlugin);
        Editor::new(game)
    }

    /// What is being typed is not lost to the history: Down with nothing gone back to leaves
    /// it, and Down past the newest has it back.
    #[test]
    fn a_line_being_typed_outlives_the_history() {
        let mut editor = editor();
        editor.said_in_output(Said::Typed("status".into()));
        editor.said_in_output(Said::Submit);
        editor.said_in_output(Said::Typed("signal_set name=a value=tr".into()));
        editor.said_in_output(Said::Arrow(1));
        assert_eq!(editor.output.typed, "signal_set name=a value=tr");
        editor.said_in_output(Said::Arrow(-1));
        assert_eq!(editor.output.typed, "status");
        editor.said_in_output(Said::Arrow(1));
        assert_eq!(editor.output.typed, "signal_set name=a value=tr");
    }

    /// An answer that comes for a command put away (by Clear, or for there being too many)
    /// lands on nothing, not on a command that came after it.
    #[test]
    fn a_late_answer_finds_its_own_command_or_none() {
        let mut editor = editor();
        let answer = |text: &str| Ok((ToolAnswer { text: text.to_owned(), ..ToolAnswer::default() }, Vec::new()));
        editor.output.asked.push(Asked { typed: "waits".into(), speaks: Speaks::Mcp, after: None, answer: None, failed: false, pictures: Vec::new() });
        editor.said_in_output(Said::Clear);
        editor.said_in_output(Said::Typed("status".into()));
        editor.said_in_output(Said::Submit);
        // The answer for the one put away comes now, at its old place.
        editor.output.came.0.send((0, answer("late"))).unwrap();
        assert!(editor.hear_output());
        assert_eq!(editor.output.asked.len(), 1);
        assert_ne!(editor.output.asked[0].answer.as_deref(), Some("late"));

        // More than are kept: the first are let go, and an answer for one of them too.
        let mut editor = super::tests::editor();
        for _ in 0..ASKED_KEPT + 3 {
            editor.output.asked.push(Asked { typed: "waits".into(), speaks: Speaks::Mcp, after: None, answer: None, failed: false, pictures: Vec::new() });
        }
        let over = editor.output.asked.len() - ASKED_KEPT;
        editor.output.asked.drain(..over);
        editor.output.let_go += over;
        editor.output.came.0.send((1, answer("gone"))).unwrap();
        editor.output.came.0.send((over + 2, answer("mine"))).unwrap();
        editor.hear_output();
        let answers: Vec<Option<&str>> = editor.output.asked.iter().map(|asked| asked.answer.as_deref()).collect();
        assert!(!answers.contains(&Some("gone")));
        assert_eq!(answers[2], Some("mine"));
    }

    /// A thread that ends without saying (it panicked) still tells its command so.
    #[test]
    fn a_call_that_ends_short_is_told_so() {
        let (send, heard) = channel();
        std::thread::spawn(move || {
            let _tell = Tell { place: 4, tell: Some(send) };
            panic!("as a picture that wouldn't decode might");
        })
        .join()
        .unwrap_err();
        let (place, came) = heard.recv().unwrap();
        assert_eq!(place, 4);
        assert!(came.is_err());
    }
}
