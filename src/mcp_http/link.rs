//! The game's MCP server, reached through a relay: for a game on a phone, which serves MCP on
//! the phone's own loopback address where no agent elsewhere can reach it.
//!
//! The game connects out to the relay (`mira-relay`, in `crates/mira_relay`) over a WebSocket
//! and keeps the connection, making it again when it drops. Each message the relay passes on
//! is an agent's JSON-RPC message, answered as a request to the server on this machine is (the
//! same tools, the same journal of calls); what the game tells as it happens goes back to the
//! relay for the agents listening there.
//!
//! The messages between the two, each one JSON text:
//!
//! - relay to game: `{"id": 7, "line": "<the agent's JSON-RPC message>", "client": "<who>"}`
//! - game to relay: `{"id": 7, "answer": "<the JSON-RPC answer>"}` (`null` for a notification)
//! - game to relay: `{"told": "<a notifications/message>"}`

use std::{
    net::TcpStream,
    sync::{
        atomic::{AtomicBool, AtomicU8, Ordering},
        mpsc, Arc, Mutex,
    },
    time::{Duration, Instant},
};

use tungstenite::{client::IntoClientRequest, stream::MaybeTlsStream, Message, WebSocket};

use super::{heard, Asked, InGame, Journal, Stream, MOST_WAITING_TOLD};
use crate::reflect::{json, Value};

/// Where a game's link to a relay stands.
#[derive(Clone, Debug, PartialEq)]
pub enum LinkState {
    /// No link was asked for.
    Off,
    /// Connecting, the first time or again.
    Connecting,
    /// Connected: agents at the relay reach the game.
    Connected,
    /// The last try failed, with why; it is tried again shortly.
    Failed(String),
}

/// Where the game's link to a relay stands, as a resource, for what shows it (an interface
/// over the game). Put in the world by [`App::link_mcp`](crate::app::App::link_mcp).
#[derive(Clone)]
pub struct Linked(Arc<Mutex<LinkState>>);

impl Linked {
    pub fn state(&self) -> LinkState {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

/// A game's link to a relay, held by the app. The link ends when this is dropped.
pub(crate) struct McpLink {
    state: Arc<Mutex<LinkState>>,
    stop: Arc<AtomicBool>,
}

impl Drop for McpLink {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

/// What the link needs of the game's server.
struct Server {
    asks: mpsc::Sender<Asked>,
    streams: mpsc::Sender<Stream>,
    least: Arc<AtomicU8>,
    journal: Arc<Journal>,
}

impl McpLink {
    pub(super) fn start(endpoint: &super::McpEndpoint, url: &str, token: &str, device: &str) -> Result<Self, String> {
        let mut request = url.into_client_request().map_err(|err| format!("{url} is not a relay's address: {err}"))?;
        let headers = request.headers_mut();
        headers.insert(
            "Authorization",
            format!("Bearer {token}").parse().map_err(|_| "the token can't be sent in a header".to_owned())?,
        );
        headers.insert("X-Mira-Device", device.parse().unwrap_or_else(|_| "a phone".parse().unwrap()));
        let server = Server {
            asks: endpoint.asks_from_link.clone(),
            streams: endpoint.streams_from_link.clone(),
            least: endpoint.least.clone(),
            journal: endpoint.journal.clone(),
        };
        let state = Arc::new(Mutex::new(LinkState::Connecting));
        let stop = Arc::new(AtomicBool::new(false));
        let (state_, stop_, url) = (state.clone(), stop.clone(), url.to_owned());
        std::thread::Builder::new()
            .name("mira-mcp-link".to_owned())
            .spawn(move || keep_linked(request, &url, server, &state_, &stop_))
            .map_err(|err| err.to_string())?;
        Ok(Self { state, stop })
    }

    pub(crate) fn state(&self) -> LinkState {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

/// Connects, serves the relay until the connection drops, and connects again, waiting longer
/// each time it fails (up to 10 seconds), until the link is let go.
fn keep_linked(
    request: tungstenite::handshake::client::Request,
    url: &str,
    server: Server,
    state: &Mutex<LinkState>,
    stop: &AtomicBool,
) {
    let set = |s: LinkState| *state.lock().unwrap_or_else(|e| e.into_inner()) = s;
    let mut wait = Duration::from_millis(500);
    while !stop.load(Ordering::SeqCst) {
        set(LinkState::Connecting);
        let why = match tungstenite::connect(request.clone()) {
            Ok((socket, _)) => {
                log::info!("linked to the relay at {url}");
                set(LinkState::Connected);
                wait = Duration::from_millis(500);
                serve(socket, &server, stop)
            }
            Err(err) => format!("can't reach the relay at {url}: {err}"),
        };
        if stop.load(Ordering::SeqCst) {
            break;
        }
        log::warn!("{why}; trying again in {:.1} s", wait.as_secs_f32());
        set(LinkState::Failed(why));
        std::thread::sleep(wait);
        wait = (wait * 2).min(Duration::from_secs(10));
    }
    set(LinkState::Off);
}

/// Whatever the WebSocket runs over, as a TCP stream, to set how long a read waits.
fn tcp(socket: &WebSocket<MaybeTlsStream<TcpStream>>) -> Option<&TcpStream> {
    match socket.get_ref() {
        MaybeTlsStream::Plain(stream) => Some(stream),
        MaybeTlsStream::Rustls(stream) => Some(stream.get_ref()),
        _ => None,
    }
}

/// Serves one connection to the relay until it drops; returns why it did.
fn serve(mut socket: WebSocket<MaybeTlsStream<TcpStream>>, server: &Server, stop: &AtomicBool) -> String {
    // Short reads, so that answers and news aren't held up waiting for the relay to say
    // something.
    if let Some(stream) = tcp(&socket) {
        let _ = stream.set_read_timeout(Some(Duration::from_millis(20)));
        let _ = stream.set_nodelay(true);
    }
    // What the game tells, as a stream of its own, as an agent listening on this machine has.
    let (told_to, told) = mpsc::sync_channel(MOST_WAITING_TOLD);
    let gone = Arc::new(AtomicBool::new(false));
    let _ = server.streams.send((told_to, gone.clone()));
    // Each request is answered on a thread of its own, so a call that waits for frames to run
    // doesn't hold up the others; their answers come back here to be sent.
    let (answer, answers) = mpsc::channel::<String>();
    let mut heard_from = Instant::now();
    let why = 'connected: loop {
        if stop.load(Ordering::SeqCst) {
            let _ = socket.close(None);
            break "the link was let go".to_owned();
        }
        while let Ok(line) = answers.try_recv() {
            if let Err(err) = socket.send(Message::text(line)) {
                break 'connected format!("the connection to the relay failed: {err}");
            }
        }
        while let Ok(message) = told.try_recv() {
            let line = json::to_line(&Value::Map(vec![("told".to_owned(), Value::Text(message))]));
            if let Err(err) = socket.send(Message::text(line)) {
                break 'connected format!("the connection to the relay failed: {err}");
            }
        }
        match socket.read() {
            Ok(Message::Text(text)) => {
                heard_from = Instant::now();
                put(text.as_str(), server, answer.clone());
            }
            Ok(Message::Close(_)) => break "the relay closed the connection".to_owned(),
            Ok(_) => heard_from = Instant::now(),
            Err(tungstenite::Error::Io(err))
                if matches!(err.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) =>
            {
                // The relay pings every 20 seconds: a minute with nothing means the
                // connection has died without saying so.
                if heard_from.elapsed() > Duration::from_secs(60) {
                    break "nothing heard from the relay for a minute".to_owned();
                }
            }
            Err(err) => break format!("the connection to the relay failed: {err}"),
        }
    };
    gone.store(true, Ordering::SeqCst);
    why
}

/// Answers one message the relay passed on, on a thread of its own.
fn put(text: &str, server: &Server, answer: mpsc::Sender<String>) {
    let Ok(message) = json::parse(text) else { return };
    let (Some(Value::Int(id)), Some(Value::Text(line))) = (message.field("id"), message.field("line")) else {
        return;
    };
    let client = match message.field("client") {
        Some(Value::Text(client)) if !client.is_empty() => client.clone(),
        _ => "an agent at the relay".to_owned(),
    };
    let (id, line) = (*id, line.clone());
    let (asks, least, journal) = (server.asks.clone(), server.least.clone(), server.journal.clone());
    let _ = std::thread::Builder::new().name("mira-mcp-link-call".to_owned()).spawn(move || {
        let mut game = InGame { asks, least };
        let answered = heard(&line, &mut game, &journal, &client, false);
        let reply = Value::Map(vec![
            ("id".to_owned(), Value::Int(id)),
            ("answer".to_owned(), answered.map(Value::Text).unwrap_or(Value::Null)),
        ]);
        let _ = answer.send(json::to_line(&reply));
    });
}

impl crate::app::App {
    /// Connects the game's MCP server out to a relay at `url` (`wss://relay.example/phone`,
    /// or `ws://` on a private network or for a test), with the relay's phone token, so that
    /// agents at the relay can reach the game wherever it runs: what a game on a phone needs,
    /// since nothing outside the phone can reach the server on its loopback address. `device`
    /// is what the relay calls this phone. The game serves MCP on this machine first if it
    /// doesn't yet. The link is kept, made again when it drops, until it is replaced.
    pub fn link_mcp(&mut self, url: &str, token: &str, device: &str) -> Result<(), String> {
        if self.mcp.is_none() {
            self.serve_mcp_with_token("127.0.0.1:0", &super::new_token()).map_err(|err| err.to_string())?;
        }
        let endpoint = self.mcp.as_ref().expect("served above");
        let link = McpLink::start(endpoint, url, token, device)?;
        self.world.insert_resource(Linked(link.state.clone()));
        self.link = Some(link);
        Ok(())
    }

    /// Links to the relay `MIRA_LINK` names, with the token in `MIRA_LINK_TOKEN`, if it is set.
    pub fn link_mcp_from_env(&mut self) -> &mut Self {
        if let Ok(url) = std::env::var("MIRA_LINK") {
            let token = std::env::var("MIRA_LINK_TOKEN").unwrap_or_default();
            let device = std::env::var("MIRA_LINK_DEVICE").unwrap_or_else(|_| "a game".to_owned());
            if let Err(err) = self.link_mcp(&url, &token, &device) {
                log::error!("can't link to the relay at {url}: {err}");
            }
        }
        self
    }

    /// Where the game's link to a relay stands.
    pub fn link_state(&self) -> LinkState {
        self.link.as_ref().map(McpLink::state).unwrap_or(LinkState::Off)
    }
}

#[cfg(test)]
mod tests {
    use std::net::TcpListener;

    use super::*;
    use crate::{app::App, time::TimePlugin, transform::{Transform, TransformPlugin}};

    /// A relay that takes one phone, if it brings the token, sends it `line` as an agent's
    /// request, and gives back what the phone answered.
    fn relay(listener: TcpListener, token: &'static str, line: &'static str) -> std::thread::JoinHandle<Result<String, String>> {
        std::thread::spawn(move || {
            let (stream, _) = listener.accept().map_err(|e| e.to_string())?;
            let mut socket = tungstenite::accept_hdr(stream, |request: &tungstenite::handshake::server::Request, response| {
                let given = request.headers().get("authorization").and_then(|v| v.to_str().ok());
                if given == Some(&format!("Bearer {token}")) {
                    Ok(response)
                } else {
                    Err(tungstenite::http::Response::builder().status(401).body(None).unwrap())
                }
            })
            .map_err(|e| e.to_string())?;
            let request = Value::Map(vec![
                ("id".to_owned(), Value::Int(7)),
                ("line".to_owned(), Value::Text(line.to_owned())),
                ("client".to_owned(), Value::Text("a test".to_owned())),
            ]);
            socket.send(Message::text(json::to_line(&request))).map_err(|e| e.to_string())?;
            loop {
                if let Message::Text(text) = socket.read().map_err(|e| e.to_string())? {
                    let said = json::parse(text.as_str()).map_err(|e| e.to_string())?;
                    if let (Some(Value::Int(7)), Some(Value::Text(answer))) = (said.field("id"), said.field("answer")) {
                        return Ok(answer.clone());
                    }
                }
            }
        })
    }

    fn game() -> App {
        let mut app = App::new();
        app.add_plugins(TimePlugin).add_plugins(TransformPlugin);
        app.world.spawn(Transform::from_xyz(1.0, 2.0, 3.0));
        app.update();
        app
    }

    /// An agent's tool call put through the relay is answered by the game, and kept in its
    /// journal of calls under the name the relay gave.
    #[test]
    fn a_tool_call_through_the_relay_is_answered_by_the_game() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("ws://{}/phone", listener.local_addr().unwrap());
        let relay = relay(listener, "phone-token", r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"mira_status","arguments":{}}}"#);
        let mut app = game();
        app.link_mcp(&url, "phone-token", "a test phone").unwrap();
        let began = Instant::now();
        while !relay.is_finished() && began.elapsed() < Duration::from_secs(20) {
            app.update();
            std::thread::sleep(Duration::from_millis(2));
        }
        let answer = relay.join().unwrap().unwrap();
        let answer = json::parse(&answer).unwrap();
        assert_eq!(answer.field("id"), Some(&Value::Int(1)));
        let text = match answer.field("result").and_then(|r| r.field("content")) {
            Some(Value::List(parts)) => parts.first().and_then(|p| p.field("text")).cloned(),
            _ => None,
        };
        assert!(matches!(&text, Some(Value::Text(t)) if t.contains("\"entities\": 1")), "{text:?}");
        let calls = app.mcp_calls(None);
        assert_eq!(calls.last().map(|c| (c.tool.as_str(), c.client.as_str())), Some(("mira_status", "a test")));
    }

    /// A relay that refuses the token leaves the link failed, saying why, and trying again.
    #[test]
    fn a_wrong_token_leaves_the_link_failed() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("ws://{}/phone", listener.local_addr().unwrap());
        let relay = relay(listener, "phone-token", "{}");
        let mut app = game();
        app.link_mcp(&url, "not-the-token", "a test phone").unwrap();
        let began = Instant::now();
        while !matches!(app.link_state(), LinkState::Failed(_)) && began.elapsed() < Duration::from_secs(10) {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(matches!(app.link_state(), LinkState::Failed(why) if why.contains("401")), "{:?}", app.link_state());
        assert!(relay.join().unwrap().is_err());
    }
}
