//! MCP served by the engine itself, so that an agent can direct a running game, or the engine
//! app, with nothing else started: the game answers MCP clients over HTTP at
//! `http://127.0.0.1:<port>/mcp` (the protocol's "Streamable HTTP" transport).
//!
//! ```sh
//! MIRA_MCP=127.0.0.1:7880 cargo run --bin mira-play -- examples/sacred_sites
//! claude mcp add --transport http mira http://127.0.0.1:7880/mcp
//! ```
//!
//! Requests are read on threads of their own; each tool call is put to the game, which answers
//! at the start of its next frame through the same commands as the
//! [debug connection](crate::remote). So a game stuck in a frame keeps its callers waiting,
//! and a call that steps frames waits for them to run.
//!
//! Anyone who can reach the server can change the game, so it is kept to this machine:
//! - it listens on a loopback address only;
//! - a request must name this machine as its `Host`, so a web page whose name has been made to
//!   point here (DNS rebinding) is turned away;
//! - a request from a web page (one with an `Origin` other than this machine) is turned away,
//!   and a body must be `application/json`, which a page can't send without asking first;
//! - with `MIRA_MCP_TOKEN` set, a request must carry `Authorization: Bearer <that token>`.

use std::{
    io::{ErrorKind, Read, Write},
    net::{SocketAddr, TcpListener, TcpStream},
    collections::VecDeque,
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc, Arc, Mutex,
    },
    time::{Duration, Instant},
};

mod link;
pub use link::{LinkState, Linked};
pub(crate) use link::McpLink;

use crate::{
    app::App,
    mcp::{handle_message, screenshot_through_file, speaks, Game},
    reflect::{json, Value},
};

/// The most a request's headers may take.
const MAX_HEAD: usize = 16 * 1024;
/// The most a request's body may take.
const MAX_BODY: usize = 8 * 1024 * 1024;
/// The most connections served at once; more are told to come back.
const MAX_CONNECTIONS: usize = 32;
/// How long a connection may sit with nothing sent before it is closed.
const IDLE: Duration = Duration::from_secs(120);
/// How long a tool call waits for the game to answer one command.
const PATIENCE: Duration = Duration::from_secs(30);

/// One thing a client did through the server: a tool it called, or its saying who it is.
/// Kept so that the engine app can show what agents are doing to the game.
#[derive(Clone, Debug, PartialEq)]
pub struct McpCall {
    /// Counts up from the first, so that a reader can ask for what is new.
    pub number: u64,
    pub at: std::time::SystemTime,
    /// Who: the name the client gave when it began (`clientInfo`), else what its requests
    /// say they come from (`User-Agent`).
    pub client: String,
    /// A client beginning (`initialize`), not a tool called.
    pub began: bool,
    /// Called from this program through [`call_tool`] (the engine app's command line), and
    /// not by an agent: told by a secret only this program knows, not by what the client
    /// calls itself, which anyone can say.
    pub own: bool,
    /// The tool (`mira_pause`), cut short if long; empty for a client beginning.
    pub tool: String,
    /// What it was given, as JSON, cut short if long.
    pub arguments: String,
    /// What came back: its text, cut short if long; a picture is said as one.
    pub answer: String,
    pub failed: bool,
    pub took: Duration,
}

/// How many calls are kept.
pub const MCP_CALLS_KEPT: usize = 300;
/// The most of a call's tool name, its arguments, and its answer, kept.
const TOOL_KEPT: usize = 80;
const ARGUMENTS_KEPT: usize = 400;
const ANSWER_KEPT: usize = 4000;

/// The calls made through one server, the newest last.
#[derive(Default)]
struct Journal {
    calls: Mutex<VecDeque<McpCall>>,
    /// The name each client gave when it began, by what its requests say they come from, so
    /// that its later calls are put down to it by that name. A few only.
    names: Mutex<Vec<(String, String)>>,
}

impl Journal {
    /// The name a client goes by: the one it gave, if it gave one (now or before).
    fn name(&self, client: &str, given: Option<String>) -> String {
        let mut names = self.names.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        match given {
            Some(given) => {
                names.retain(|(agent, _)| agent != client);
                names.push((client.to_owned(), cut(&given, 80)));
                if names.len() > 32 {
                    names.remove(0);
                }
                cut(&given, 80)
            }
            None => names.iter().find(|(agent, _)| agent == client).map_or_else(|| client.to_owned(), |(_, name)| name.clone()),
        }
    }

    fn keep(&self, mut call: McpCall) {
        // Numbered across every server the program starts, so that a reader holding a number
        // from one is not confused by another that replaced it.
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        call.number = NEXT.fetch_add(1, Ordering::SeqCst);
        let mut kept = self.calls.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        kept.push_back(call);
        while kept.len() > MCP_CALLS_KEPT {
            kept.pop_front();
        }
    }

    fn since(&self, after: Option<u64>) -> Vec<McpCall> {
        let kept = self.calls.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        kept.iter().filter(|call| after.is_none_or(|after| call.number > after)).cloned().collect()
    }
}

/// At most `most` bytes of `text`, ended on a character, with `…` if anything was left off.
fn cut(text: &str, most: usize) -> String {
    if text.len() <= most {
        return text.to_owned();
    }
    let mut end = most;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}…", &text[..end])
}

/// The secret [`call_tool`] sends, so that the server can tell calls made from this program
/// from an agent's. It marks the call for showing, and gives no leave to do anything.
fn own_secret() -> &'static str {
    static SECRET: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    SECRET.get_or_init(new_token)
}

/// Answers one message as [`handle_message`] does, and keeps it in the journal if it was a
/// tool call or a client beginning (one with an `id`: a notification is not answered, nor
/// run, so not kept).
fn heard(line: &str, game: &mut dyn Game, journal: &Journal, client: &str, own: bool) -> Option<String> {
    let began = Instant::now();
    let message = json::parse(line).ok();
    let kept = message.as_ref().filter(|message| message.field("id").is_some()).and_then(|message| match message.field("method") {
        Some(Value::Text(method)) if method == "tools/call" || method == "initialize" => Some((message, method == "initialize")),
        _ => None,
    });
    let answer = handle_message(line, game);
    let Some((message, beginning)) = kept else {
        return answer;
    };
    let params = message.field("params");
    let field = |value: Option<&Value>, name: &str| match value.and_then(|value| value.field(name)) {
        Some(Value::Text(text)) => Some(text.clone()),
        _ => None,
    };
    let (tool, arguments) = if beginning {
        (String::new(), String::new())
    } else {
        (
            field(params, "name").unwrap_or_default(),
            params.and_then(|params| params.field("arguments")).map(json::to_string).unwrap_or_default(),
        )
    };
    // The name a client gives is taken only as it begins; one a tool call carries is not.
    let named = if beginning { field(params.and_then(|params| params.field("clientInfo")), "name") } else { None };
    let answered = answer.as_deref().and_then(|answer| json::parse(answer).ok());
    let (said, failed) = match answered.as_ref().and_then(|answered| answered.field("result")) {
        Some(_) if beginning => ("began".to_owned(), false),
        Some(result) => {
            let failed = matches!(result.field("isError"), Some(Value::Bool(true)));
            let parts = match result.field("content") {
                Some(Value::List(parts)) => parts.as_slice(),
                _ => &[],
            };
            let said: Vec<String> = parts
                .iter()
                .map(|part| match (field(Some(part), "type").as_deref(), field(Some(part), "text")) {
                    (Some("image"), _) => "(a picture)".to_owned(),
                    (_, Some(text)) => text,
                    _ => String::new(),
                })
                .collect();
            (said.join("\n"), failed)
        }
        None => {
            let why = answered.as_ref().and_then(|answered| field(answered.field("error"), "message"));
            (why.unwrap_or_else(|| "no answer".to_owned()), true)
        }
    };
    journal.keep(McpCall {
        number: 0,
        at: std::time::SystemTime::now(),
        client: journal.name(client, named),
        began: beginning,
        own,
        tool: cut(&tool, TOOL_KEPT),
        arguments: cut(&arguments, ARGUMENTS_KEPT),
        answer: cut(&said, ANSWER_KEPT),
        failed,
        took: began.elapsed(),
    });
    answer
}

/// One command put to the game, and where its answer goes.
pub(crate) struct Asked {
    line: String,
    answer: mpsc::SyncSender<String>,
}

/// The game's end of its MCP server: the commands waiting for it. Held by the app; made by
/// [`App::serve_mcp`]. The server stops when this is dropped.
pub(crate) struct McpEndpoint {
    asks: mpsc::Receiver<Asked>,
    /// Streams opened by clients to be told what happens, waiting to be taken up.
    streams: mpsc::Receiver<Stream>,
    /// The streams being told, each with what it has been told of so far.
    watching: Vec<(crate::remote::Known, Stream)>,
    address: SocketAddr,
    stop: Arc<AtomicBool>,
    /// What is told is of this level and worse (`logging/setLevel`).
    least: Arc<std::sync::atomic::AtomicU8>,
    /// The tools called through it, and the clients that began.
    journal: Arc<Journal>,
    /// Whether a client must send a token.
    guarded: bool,
    /// Where a [link to a relay](App::link_mcp) puts what it hears, as a connection does.
    asks_from_link: mpsc::Sender<Asked>,
    streams_from_link: mpsc::Sender<Stream>,
}

/// A stream of what happens, as the game holds it: where to send each event, and whether the
/// client has gone (said as soon as it is seen, so that the game stops working out news for
/// a stream nobody reads, however quiet the game is).
type Stream = (mpsc::SyncSender<String>, Arc<AtomicBool>);

/// The most messages waiting to be sent on one stream: a client that falls this far behind
/// is let go rather than kept for without end.
const MOST_WAITING_TOLD: usize = 4096;

impl Drop for McpEndpoint {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        // Wake the listener so it sees it is to stop.
        let _ = TcpStream::connect_timeout(&self.address, Duration::from_millis(200));
    }
}

/// What the server needs to judge a request.
#[derive(Clone)]
struct Rules {
    token: Option<String>,
    /// The least level of what streams are told, as a client last asked.
    least: Arc<std::sync::atomic::AtomicU8>,
    journal: Arc<Journal>,
}

impl McpEndpoint {
    fn start(address: &str, token: Option<String>) -> std::io::Result<Self> {
        let listener = TcpListener::bind(address)?;
        let address = listener.local_addr()?;
        if !address.ip().is_loopback() {
            return Err(std::io::Error::new(
                ErrorKind::InvalidInput,
                format!("MCP is served on this machine only (a loopback address), not on {address}"),
            ));
        }
        let (send, asks) = mpsc::channel();
        let (open, streams) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let least = Arc::new(std::sync::atomic::AtomicU8::new(0));
        let journal = Arc::new(Journal::default());
        let rules = Rules {
            token: token.filter(|token| !token.is_empty()),
            least: least.clone(),
            journal: journal.clone(),
        };
        let guarded = rules.token.is_some();
        let stopping = stop.clone();
        let (asks_from_link, streams_from_link) = (send.clone(), open.clone());
        std::thread::Builder::new()
            .name("mira-mcp-http".to_owned())
            .spawn(move || listen(listener, send, open, stopping, rules))?;
        Ok(Self {
            asks,
            streams,
            watching: Vec::new(),
            address,
            stop,
            least,
            journal,
            guarded,
            asks_from_link,
            streams_from_link,
        })
    }
}

fn listen(listener: TcpListener, asks: mpsc::Sender<Asked>, streams: mpsc::Sender<Stream>, stop: Arc<AtomicBool>, rules: Rules) {
    let open = Arc::new(AtomicUsize::new(0));
    for stream in listener.incoming() {
        if stop.load(Ordering::SeqCst) {
            break;
        }
        let Ok(mut stream) = stream else {
            continue;
        };
        if open.load(Ordering::SeqCst) >= MAX_CONNECTIONS {
            let _ = stream.set_write_timeout(Some(Duration::from_secs(1)));
            let _ = send(&mut stream, &Answer::status(503, "too many connections"), true);
            continue;
        }
        open.fetch_add(1, Ordering::SeqCst);
        let (leaving, asks, streams, rules) = (open.clone(), asks.clone(), streams.clone(), rules.clone());
        let started = std::thread::Builder::new()
            .name("mira-mcp-client".to_owned())
            .spawn(move || {
                serve(stream, asks, streams, &rules);
                leaving.fetch_sub(1, Ordering::SeqCst);
            });
        if started.is_err() {
            // No thread, so nothing will give its place back. (The stream went with it.)
            open.fetch_sub(1, Ordering::SeqCst);
        }
    }
}

/// The game, as a tool call reaches it from a connection's thread.
struct InGame {
    asks: mpsc::Sender<Asked>,
    least: Arc<std::sync::atomic::AtomicU8>,
}

impl Game for InGame {
    fn ask(&mut self, request: &Value) -> Result<Value, String> {
        let (answer, answered) = mpsc::sync_channel(1);
        self.asks
            .send(Asked {
                line: json::to_line(request),
                answer,
            })
            .map_err(|_| "the game has stopped".to_owned())?;
        let line = answered.recv_timeout(PATIENCE).map_err(|_| {
            format!(
                "the game didn't answer within {} seconds (is it stuck in a frame?)",
                PATIENCE.as_secs()
            )
        })?;
        let answer =
            json::parse(&line).map_err(|err| format!("the game's answer was not JSON: {err}"))?;
        match (answer.field("ok"), answer.field("error")) {
            (Some(value), _) => Ok(value.clone()),
            (None, Some(Value::Text(why))) => Err(why.clone()),
            _ => Err(format!("the game answered {line:?}")),
        }
    }

    fn set_log_level(&mut self, least: u8) {
        self.least.store(least, Ordering::SeqCst);
    }

    fn screenshot(&mut self, width: u32) -> Result<Vec<u8>, String> {
        screenshot_through_file(self, width)
    }
}

/// An HTTP request, as far as this server cares.
struct Request {
    method: String,
    path: String,
    /// HTTP/1.0, or `Connection: close`: answer once and hang up.
    closes: bool,
    /// Header names in lower case.
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Request {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }
}

/// An HTTP answer.
struct Answer {
    status: u16,
    headers: Vec<(&'static str, String)>,
    body: Vec<u8>,
}

impl Answer {
    fn status(status: u16, why: &str) -> Self {
        Self {
            status,
            headers: vec![("Content-Type", "text/plain; charset=utf-8".to_owned())],
            body: format!("{why}\n").into_bytes(),
        }
    }

    fn json(line: String) -> Self {
        Self {
            status: 200,
            headers: vec![("Content-Type", "application/json".to_owned())],
            body: line.into_bytes(),
        }
    }
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        202 => "Accepted",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        408 => "Request Timeout",
        411 => "Length Required",
        413 => "Content Too Large",
        415 => "Unsupported Media Type",
        431 => "Request Header Fields Too Large",
        501 => "Not Implemented",
        503 => "Service Unavailable",
        _ => "",
    }
}

fn send(stream: &mut TcpStream, answer: &Answer, closes: bool) -> std::io::Result<()> {
    let mut head = format!("HTTP/1.1 {} {}\r\n", answer.status, reason(answer.status));
    for (name, value) in &answer.headers {
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    head.push_str(&format!("Content-Length: {}\r\n", answer.body.len()));
    if closes {
        head.push_str("Connection: close\r\n");
    }
    head.push_str("\r\n");
    stream.write_all(head.as_bytes())?;
    stream.write_all(&answer.body)?;
    stream.flush()
}

/// Serves one connection until it closes, idles, or sends something this can't read.
fn serve(mut stream: TcpStream, asks: mpsc::Sender<Asked>, streams: mpsc::Sender<Stream>, rules: &Rules) {
    let _ = stream.set_read_timeout(Some(IDLE));
    let _ = stream.set_write_timeout(Some(IDLE));
    let _ = stream.set_nodelay(true);
    let mut game = InGame { asks, least: rules.least.clone() };
    let mut unread = Vec::new();
    loop {
        let request = match read_request(&mut stream, &mut unread) {
            Ok(Some(request)) => request,
            Ok(None) => return,
            Err(refusal) => {
                let _ = send(&mut stream, &refusal, true);
                close_gently(&mut stream);
                return;
            }
        };
        let answer = answer(&request, &mut game, rules);
        if answer.status == 200 && answer.headers.iter().any(|(name, value)| *name == "Content-Type" && value == EVENT_STREAM) {
            tell(stream, &streams);
            return;
        }
        if send(&mut stream, &answer, request.closes).is_err() || request.closes {
            return;
        }
    }
}

/// The type of a stream of server-sent events.
const EVENT_STREAM: &str = "text/event-stream";

/// How often a stream with nothing to say says it is still there.
const STILL_HERE: Duration = Duration::from_secs(15);

/// How often a quiet stream looks to see whether its client has gone.
const STILL_THERE: Duration = Duration::from_millis(500);

/// Keeps a stream of server-sent events open and sends it what happens in the game, until
/// the client goes.
fn tell(mut stream: TcpStream, streams: &mpsc::Sender<Stream>) {
    /// Says the client has gone, however the stream ends.
    struct Gone(Arc<AtomicBool>);
    impl Drop for Gone {
        fn drop(&mut self) {
            self.0.store(true, Ordering::SeqCst);
        }
    }
    // Given to the game before the client is answered: a client that has its answer has a
    // stream the game knows of, and is told of what happens from then on.
    let (told, news) = mpsc::sync_channel(MOST_WAITING_TOLD);
    let gone = Gone(Arc::new(AtomicBool::new(false)));
    if streams.send((told, gone.0.clone())).is_err() {
        return;
    }
    let head = format!("HTTP/1.1 200 OK\r\nContent-Type: {EVENT_STREAM}\r\nCache-Control: no-cache\r\nConnection: keep-alive\r\n\r\n");
    if stream.write_all(head.as_bytes()).and_then(|()| stream.flush()).is_err() {
        return;
    }
    let mut last_said = Instant::now();
    loop {
        let said = match news.recv_timeout(STILL_THERE) {
            Ok(line) => format!("event: message\ndata: {line}\n\n"),
            Err(mpsc::RecvTimeoutError::Timeout) => {
                // The client says nothing more on a stream; the connection read as ended is
                // the client gone.
                if has_hung_up(&stream) {
                    return;
                }
                if last_said.elapsed() < STILL_HERE {
                    continue;
                }
                ": still here\n\n".to_owned()
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => return,
        };
        if stream.write_all(said.as_bytes()).and_then(|()| stream.flush()).is_err() {
            return;
        }
        last_said = Instant::now();
    }
}

/// Whether the other end of a connection that is only written to has closed it.
fn has_hung_up(stream: &TcpStream) -> bool {
    if stream.set_nonblocking(true).is_err() {
        return true;
    }
    let ended = match stream.peek(&mut [0u8; 1]) {
        Ok(0) => true,
        Ok(_) => false,
        Err(err) => err.kind() != std::io::ErrorKind::WouldBlock,
    };
    ended || stream.set_nonblocking(false).is_err()
}

/// Hangs up after a refusal without throwing the refusal away: closing with what the client
/// sent still unread would reset the connection, and the client might never see why.
fn close_gently(stream: &mut TcpStream) {
    let _ = stream.shutdown(std::net::Shutdown::Write);
    let _ = stream.set_read_timeout(Some(Duration::from_millis(250)));
    let mut rest = [0u8; 8192];
    for _ in 0..64 {
        match stream.read(&mut rest) {
            Ok(0) | Err(_) => return,
            Ok(_) => {}
        }
    }
}

/// Reads one request. `Ok(None)` when the client has gone; an answer to send before hanging
/// up when the request can't be read.
fn read_request(stream: &mut TcpStream, unread: &mut Vec<u8>) -> Result<Option<Request>, Answer> {
    let end = loop {
        if let Some(end) = find(unread, b"\r\n\r\n") {
            break end;
        }
        if unread.len() > MAX_HEAD {
            return Err(Answer::status(431, "the request's headers are too long"));
        }
        if !fill(stream, unread)? {
            return Ok(None);
        }
    };
    if end > MAX_HEAD {
        return Err(Answer::status(431, "the request's headers are too long"));
    }
    let head = String::from_utf8_lossy(&unread[..end]).into_owned();
    unread.drain(..end + 4);
    let mut lines = head.split("\r\n");
    let mut first = lines.next().unwrap_or_default().split(' ');
    let (method, target, version) = (
        first.next().unwrap_or_default().to_owned(),
        first.next().unwrap_or_default(),
        first.next().unwrap_or_default(),
    );
    if method.is_empty() || !target.starts_with('/') || !version.starts_with("HTTP/1.") {
        return Err(Answer::status(400, "not an HTTP/1 request"));
    }
    let path = target.split('?').next().unwrap_or_default().to_owned();
    let mut headers = Vec::new();
    for line in lines {
        let Some((name, value)) = line.split_once(':') else {
            return Err(Answer::status(400, "a header line with no `:`"));
        };
        headers.push((name.trim().to_ascii_lowercase(), value.trim().to_owned()));
    }
    let mut request = Request {
        method,
        path,
        closes: version == "HTTP/1.0",
        headers,
        body: Vec::new(),
    };
    if request
        .header("connection")
        .is_some_and(|connection| connection.eq_ignore_ascii_case("close"))
    {
        request.closes = true;
    }
    if let Some(coding) = request.header("transfer-encoding") {
        if !coding.eq_ignore_ascii_case("chunked") {
            return Err(Answer::status(501, "only chunked transfer coding is understood"));
        }
        request.body = read_chunked(stream, unread)?;
    } else if let Some(length) = request.header("content-length") {
        let length: usize = length
            .parse()
            .map_err(|_| Answer::status(400, "Content-Length is not a number"))?;
        if length > MAX_BODY {
            return Err(Answer::status(413, "the request's body is too large"));
        }
        while unread.len() < length {
            if !fill(stream, unread)? {
                return Ok(None);
            }
        }
        request.body = unread.drain(..length).collect();
    }
    Ok(Some(request))
}

/// Reads a chunked body to its end, keeping to [`MAX_BODY`].
fn read_chunked(stream: &mut TcpStream, unread: &mut Vec<u8>) -> Result<Vec<u8>, Answer> {
    let mut body = Vec::new();
    loop {
        let line_end = loop {
            if let Some(end) = find(unread, b"\r\n") {
                break end;
            }
            if unread.len() > 1024 || !fill(stream, unread)? {
                return Err(Answer::status(400, "a broken chunk"));
            }
        };
        let size_text = String::from_utf8_lossy(&unread[..line_end]).into_owned();
        let size = usize::from_str_radix(size_text.split(';').next().unwrap_or_default().trim(), 16)
            .map_err(|_| Answer::status(400, "a chunk's size is not a number"))?;
        unread.drain(..line_end + 2);
        if size == 0 {
            // Trailers, if any, up to the empty line.
            loop {
                if let Some(end) = find(unread, b"\r\n") {
                    unread.drain(..end + 2);
                    if end == 0 {
                        return Ok(body);
                    }
                } else if unread.len() > MAX_HEAD || !fill(stream, unread)? {
                    return Err(Answer::status(400, "a broken chunk"));
                }
            }
        }
        if body.len().saturating_add(size) > MAX_BODY {
            return Err(Answer::status(413, "the request's body is too large"));
        }
        while unread.len() < size + 2 {
            if !fill(stream, unread)? {
                return Err(Answer::status(400, "a broken chunk"));
            }
        }
        body.extend(unread.drain(..size));
        unread.drain(..2);
    }
}

/// Reads what has come. False when the client has gone.
fn fill(stream: &mut TcpStream, unread: &mut Vec<u8>) -> Result<bool, Answer> {
    let mut chunk = [0u8; 8192];
    loop {
        match stream.read(&mut chunk) {
            Ok(0) => return Ok(false),
            Ok(count) => {
                unread.extend_from_slice(&chunk[..count]);
                return Ok(true);
            }
            Err(err) if err.kind() == ErrorKind::Interrupted => {}
            Err(err) if matches!(err.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                return Err(Answer::status(408, "nothing came for too long"))
            }
            Err(_) => return Ok(false),
        }
    }
}

fn find(bytes: &[u8], what: &[u8]) -> Option<usize> {
    bytes.windows(what.len()).position(|window| window == what)
}

/// Whether a host, as a `Host` header or a URL's authority gives it (with or without a port),
/// is this machine.
fn is_this_machine(host: &str) -> bool {
    let name = match host.strip_prefix('[') {
        // [::1] or [::1]:7880
        Some(rest) => rest.split(']').next().unwrap_or_default(),
        None => host.rsplit_once(':').map_or(host, |(name, port)| {
            if port.chars().all(|c| c.is_ascii_digit()) {
                name
            } else {
                host
            }
        }),
    };
    name.eq_ignore_ascii_case("localhost") || name == "127.0.0.1" || name == "::1"
}

/// Answers one request.
fn answer(request: &Request, game: &mut dyn Game, rules: &Rules) -> Answer {
    if !request.header("host").is_some_and(is_this_machine) {
        return Answer::status(403, "this server answers only requests addressed to this machine");
    }
    if let Some(origin) = request.header("origin") {
        let host = origin
            .split_once("://")
            .map_or("", |(_, rest)| rest.split('/').next().unwrap_or_default());
        if !is_this_machine(host) {
            return Answer::status(403, "requests from web pages are not answered");
        }
    }
    if let Some(token) = &rules.token {
        let given = request
            .header("authorization")
            .and_then(|value| value.strip_prefix("Bearer "));
        if !given.is_some_and(|given| constant_time_equal(given.trim().as_bytes(), token.as_bytes())) {
            let mut refusal = Answer::status(401, "this server wants its token (MIRA_MCP_TOKEN)");
            refusal.headers.push(("WWW-Authenticate", "Bearer".to_owned()));
            return refusal;
        }
    }
    if request.path != "/mcp" {
        return Answer::status(404, "MCP is served at /mcp");
    }
    // A client's own stream, on which it is told what happens in the game.
    let wants_stream = request.header("accept").is_some_and(|accept| accept.contains(EVENT_STREAM));
    if request.method == "GET" && wants_stream {
        return Answer { status: 200, headers: vec![("Content-Type", EVENT_STREAM.to_owned())], body: Vec::new() };
    }
    if request.method != "POST" {
        // No sessions to end; and a GET is for the stream, asked for as such.
        let mut refusal = Answer::status(405, "send MCP messages with POST");
        refusal.headers.push(("Allow", "POST".to_owned()));
        return refusal;
    }
    let json_body = request.header("content-type").is_some_and(|kind| {
        kind.split(';')
            .next()
            .is_some_and(|kind| kind.trim().eq_ignore_ascii_case("application/json"))
    });
    if !json_body {
        return Answer::status(415, "an MCP message is sent as application/json");
    }
    if let Some(revision) = request.header("mcp-protocol-version") {
        if !speaks(revision) {
            return Answer::status(400, &format!("this server doesn't speak MCP {revision}"));
        }
    }
    let body = String::from_utf8_lossy(&request.body);
    let client = request.header("user-agent").map_or_else(|| "a client".to_owned(), |agent| cut(agent.trim(), 80));
    let own = request.header("x-mira-own").is_some_and(|said| constant_time_equal(said.trim().as_bytes(), own_secret().as_bytes()));
    // A batch is a list of messages; each is answered in turn and the answers sent together.
    let answers = match json::parse(&body) {
        Ok(Value::List(messages)) if !messages.is_empty() => {
            let answers: Vec<String> = messages
                .iter()
                .filter_map(|message| heard(&json::to_line(message), game, &rules.journal, &client, own))
                .collect();
            (!answers.is_empty()).then(|| format!("[{}]", answers.join(",")))
        }
        _ => heard(body.trim(), game, &rules.journal, &client, own),
    };
    match answers {
        Some(line) => Answer::json(line),
        // Notifications and answers from the client are taken and not answered.
        None => Answer {
            status: 202,
            headers: Vec::new(),
            body: Vec::new(),
        },
    }
}

/// What a tool gave back to [`call_tool`]: its text, its pictures (PNG, as base64), and
/// whether it failed.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ToolAnswer {
    pub text: String,
    pub pictures: Vec<String>,
    pub failed: bool,
}

/// Calls one tool of the MCP server at `address` (on this machine) as an agent would, as
/// `client`, with the server's token if it wants one, and waits for the answer. For a person
/// to call tools by hand: the engine app's command line does. Blocks; call it off the game's
/// thread, which must go on running frames to answer.
pub fn call_tool(address: SocketAddr, token: Option<&str>, client: &str, tool: &str, arguments: Value) -> Result<ToolAnswer, String> {
    if !address.ip().is_loopback() {
        return Err(format!("{address} is not this machine"));
    }
    let body = json::to_line(&Value::Map(vec![
        ("jsonrpc".to_owned(), Value::Text("2.0".to_owned())),
        ("id".to_owned(), Value::Int(1)),
        ("method".to_owned(), Value::Text("tools/call".to_owned())),
        (
            "params".to_owned(),
            Value::Map(vec![("name".to_owned(), Value::Text(tool.to_owned())), ("arguments".to_owned(), arguments)]),
        ),
    ]));
    let mut head = format!(
        "POST /mcp HTTP/1.1\r\nHost: {address}\r\nContent-Type: application/json\r\nAccept: application/json, text/event-stream\r\nUser-Agent: {}\r\nContent-Length: {}\r\nConnection: close\r\n",
        client.replace(['\r', '\n'], " "),
        body.len()
    );
    if let Some(token) = token {
        head.push_str(&format!("Authorization: Bearer {}\r\n", token.replace(['\r', '\n'], "")));
    }
    head.push_str(&format!("X-Mira-Own: {}\r\n", own_secret()));
    head.push_str("\r\n");
    let mut stream = TcpStream::connect_timeout(&address, Duration::from_secs(5)).map_err(|err| format!("can't reach {address}: {err}"))?;
    // Long enough for a tool that runs frames (`run_until`) or waits for one (a screenshot).
    let _ = stream.set_read_timeout(Some(Duration::from_secs(150)));
    stream
        .write_all(head.as_bytes())
        .and_then(|()| stream.write_all(body.as_bytes()))
        .map_err(|err| format!("can't send to {address}: {err}"))?;
    let mut said = Vec::new();
    let mut chunk = [0u8; 16 * 1024];
    let (status, body) = loop {
        match stream.read(&mut chunk) {
            Ok(0) => return Err("the server closed the connection before answering".to_owned()),
            Ok(count) => said.extend_from_slice(&chunk[..count]),
            Err(err) if err.kind() == ErrorKind::Interrupted => continue,
            Err(err) => return Err(format!("no answer from {address}: {err}")),
        }
        if said.len() > MAX_BODY * 2 {
            return Err("the answer is too large".to_owned());
        }
        let Some(end) = find(&said, b"\r\n\r\n") else { continue };
        let head = String::from_utf8_lossy(&said[..end]).to_string();
        let length = head
            .lines()
            .find_map(|line| line.to_ascii_lowercase().strip_prefix("content-length:").map(|value| value.trim().parse::<usize>()))
            .transpose()
            .map_err(|_| "the answer's length is not a number".to_owned())?
            .unwrap_or(0);
        if length > MAX_BODY * 2 {
            return Err(format!("the answer says it is {length} bytes long, too large to take"));
        }
        let whole = end + 4 + length;
        if said.len() >= whole {
            let status: u16 = head.split(' ').nth(1).and_then(|status| status.parse().ok()).unwrap_or(0);
            break (status, String::from_utf8_lossy(&said[end + 4..whole]).to_string());
        }
    };
    if status != 200 {
        return Err(format!("the server refused ({status}): {}", body.trim()));
    }
    let answer = json::parse(&body).map_err(|err| format!("the answer was not JSON: {err}"))?;
    if let Some(error) = answer.field("error") {
        let why = match error.field("message") {
            Some(Value::Text(why)) => why.clone(),
            _ => json::to_string(error),
        };
        return Err(why);
    }
    let result = answer.field("result").ok_or("the answer has no result")?;
    let mut told = ToolAnswer { failed: matches!(result.field("isError"), Some(Value::Bool(true))), ..ToolAnswer::default() };
    if let Some(Value::List(parts)) = result.field("content") {
        for part in parts {
            match (part.field("type"), part.field("text"), part.field("data")) {
                (Some(Value::Text(kind)), _, Some(Value::Text(data))) if kind == "image" => told.pictures.push(data.clone()),
                (_, Some(Value::Text(text)), _) => {
                    if !told.text.is_empty() {
                        told.text.push('\n');
                    }
                    told.text.push_str(text);
                }
                _ => {}
            }
        }
    }
    Ok(told)
}

/// A token no one could guess, for [`App::serve_mcp_with_token`]: 256 bits from the hashing
/// keys the standard library draws from the system's randomness.
pub fn new_token() -> String {
    use std::hash::{BuildHasher, Hasher};
    let mut token = String::with_capacity(64);
    for part in 0..4u64 {
        let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
        hasher.write_u64(part);
        hasher.write_u128(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |since| since.as_nanos()),
        );
        hasher.write_u32(std::process::id());
        token.push_str(&format!("{:016x}", hasher.finish()));
    }
    token
}

/// Compares a secret without saying through timing how much of it was right.
fn constant_time_equal(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

impl App {
    /// Serves MCP from the game itself at `http://<address>/mcp` (`"127.0.0.1:7880"`; port 0
    /// picks a free one), and returns the address in use. Only a loopback address is taken. If
    /// `MIRA_MCP_TOKEN` is set, clients must send it as a bearer token. The game answers tool
    /// calls at the start of every frame.
    pub fn serve_mcp(&mut self, address: &str) -> std::io::Result<SocketAddr> {
        let endpoint = McpEndpoint::start(address, std::env::var("MIRA_MCP_TOKEN").ok())?;
        let address = endpoint.address;
        log::info!(
            "serving MCP at http://{address}/mcp (claude mcp add --transport http mira http://{address}/mcp)"
        );
        self.mcp = Some(endpoint);
        Ok(address)
    }

    /// Serves MCP with this bearer token required, whatever `MIRA_MCP_TOKEN` says.
    pub fn serve_mcp_with_token(&mut self, address: &str, token: &str) -> std::io::Result<SocketAddr> {
        let endpoint = McpEndpoint::start(address, Some(token.to_owned()))?;
        let address = endpoint.address;
        // Said whether or not it takes another's place, so that the last word in the log about
        // where MCP is served is true. The token is not said: whoever is given it, is given it.
        match self.mcp.as_ref() {
            Some(before) => log::info!(
                "serving MCP at http://{address}/mcp, which wants a token, in place of http://{}/mcp",
                before.address
            ),
            None => log::info!("serving MCP at http://{address}/mcp, which wants a token"),
        }
        self.mcp = Some(endpoint);
        Ok(address)
    }

    /// Where the game serves MCP, if it does.
    pub fn mcp_address(&self) -> Option<SocketAddr> {
        self.mcp.as_ref().map(|endpoint| endpoint.address)
    }

    /// Whether the game's MCP server wants a token from its clients.
    pub fn mcp_guarded(&self) -> bool {
        self.mcp.as_ref().is_some_and(|endpoint| endpoint.guarded)
    }

    /// The tools agents have called through the game's MCP server, and the clients that
    /// began, oldest first (the last [`MCP_CALLS_KEPT`]); with `after`, only those numbered
    /// higher. Empty if the game serves no MCP.
    pub fn mcp_calls(&self, after: Option<u64>) -> Vec<McpCall> {
        self.mcp.as_ref().map(|endpoint| endpoint.journal.since(after)).unwrap_or_default()
    }

    /// Serves MCP where `MIRA_MCP` says (`MIRA_MCP=127.0.0.1:7880`), if it is set.
    pub fn serve_mcp_from_env(&mut self) -> &mut Self {
        if let Ok(address) = std::env::var("MIRA_MCP") {
            if self.mcp.is_none() {
                if let Err(err) = self.serve_mcp(&address) {
                    log::error!("can't serve MCP on {address}: {err}");
                }
            }
        }
        self
    }

    /// Answers the tool calls waiting for the game.
    pub(crate) fn answer_mcp(&mut self) {
        let Some(endpoint) = self.mcp.take() else {
            return;
        };
        let mut endpoint = endpoint;
        while let Ok(asked) = endpoint.asks.try_recv() {
            let answer = crate::remote::respond(self, &asked.line);
            let _ = asked.answer.try_send(answer);
        }
        // What has happened since last frame, told to every stream; one that has gone is let go.
        while let Ok(stream) = endpoint.streams.try_recv() {
            endpoint.watching.push((crate::remote::Known::of(self), stream));
        }
        let least = endpoint.least.load(Ordering::SeqCst);
        // A stream too far behind (its client not reading) is let go, as one that has gone.
        endpoint.watching.retain_mut(|(known, (stream, gone))| {
            !gone.load(Ordering::SeqCst)
                && known
                    .news(self)
                    .iter()
                    .filter(|event| crate::mcp::wanted(event, least))
                    .all(|event| stream.try_send(crate::mcp::notification(event)).is_ok())
        });
        self.mcp = Some(endpoint);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        signal::Signals,
        time::TimePlugin,
        transform::{Transform, TransformPlugin},
    };
    use std::io::BufRead;

    fn game() -> App {
        let mut app = App::new();
        app.add_plugins(TimePlugin).add_plugins(TransformPlugin);
        app.world.resource_mut::<Signals>().set("door.open", true);
        app.world.spawn(Transform::from_xyz(1.0, 2.0, 3.0));
        app.update();
        app
    }

    /// Sends raw bytes to the server while the game runs its frames, and returns the answer's
    /// status, headers and body.
    fn exchange(app: &mut App, raw: impl Into<Vec<u8>>) -> (u16, String, String) {
        let address = app.mcp_address().unwrap();
        let raw = raw.into();
        let client = std::thread::spawn(move || {
            let mut stream = TcpStream::connect(address).unwrap();
            stream.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
            stream.write_all(&raw).unwrap();
            let mut reader = std::io::BufReader::new(stream);
            let mut status = String::new();
            reader.read_line(&mut status).unwrap();
            let mut head = String::new();
            let mut length = 0;
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if line == "\r\n" || line.is_empty() {
                    break;
                }
                if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = value.trim().parse().unwrap();
                }
                head.push_str(&line);
            }
            let mut body = vec![0; length];
            reader.read_exact(&mut body).unwrap();
            let status = status.split(' ').nth(1).unwrap().parse().unwrap();
            (status, head, String::from_utf8(body).unwrap())
        });
        while !client.is_finished() {
            app.update();
            std::thread::sleep(Duration::from_millis(2));
        }
        client.join().unwrap()
    }

    fn post(body: &str, extra: &str) -> String {
        format!(
            "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nAccept: application/json, text/event-stream\r\n{extra}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
    }

    #[test]
    fn an_agent_drives_the_game_over_http() {
        let mut app = game();
        let address = app.serve_mcp("127.0.0.1:0").unwrap();
        assert!(address.ip().is_loopback());
        let (status, head, body) = exchange(
            &mut app,
            post(r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{}}}"#, ""),
        );
        assert_eq!(status, 200, "{head}{body}");
        assert!(head.to_ascii_lowercase().contains("content-type: application/json"));
        let hello = json::parse(&body).unwrap();
        assert_eq!(hello.get_path("result.protocolVersion"), Some(&Value::Text("2025-06-18".into())));

        // A notification is taken and not answered.
        let (status, _, body) = exchange(
            &mut app,
            post(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#, "MCP-Protocol-Version: 2025-06-18\r\n"),
        );
        assert_eq!((status, body.as_str()), (202, ""));

        // A tool call reaches the game and changes it.
        let (status, _, body) = exchange(
            &mut app,
            post(r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"mira_signal_set","arguments":{"name":"door.open","value":false}}}"#, ""),
        );
        assert_eq!(status, 200, "{body}");
        assert_eq!(json::parse(&body).unwrap().get_path("result.isError"), Some(&Value::Bool(false)), "{body}");
        app.update();
        assert!(!app.world.resource::<Signals>().is_true("door.open"));

        // Steps are waited for, while the game runs its frames.
        let frame = app.world.resource::<crate::time::Time>().frame_count();
        let (_, _, body) = exchange(
            &mut app,
            post(r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"mira_pause","arguments":{}}}"#, ""),
        );
        assert_eq!(json::parse(&body).unwrap().get_path("result.isError"), Some(&Value::Bool(false)), "{body}");
        let (_, _, body) = exchange(
            &mut app,
            post(r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"mira_step","arguments":{"frames":5}}}"#, ""),
        );
        assert_eq!(json::parse(&body).unwrap().get_path("result.isError"), Some(&Value::Bool(false)), "{body}");
        assert!(app.world.resource::<crate::time::Time>().frame_count() >= frame + 5);

        // A batch is answered together.
        let (status, _, body) = exchange(
            &mut app,
            post(r#"[{"jsonrpc":"2.0","id":5,"method":"ping"},{"jsonrpc":"2.0","method":"notifications/x"},{"jsonrpc":"2.0","id":6,"method":"ping"}]"#, ""),
        );
        assert_eq!(status, 200);
        let Value::List(answers) = json::parse(&body).unwrap() else { panic!("{body}") };
        assert_eq!(answers.len(), 2);

        // Launching is for the separate server, not the game itself.
        let (_, _, body) = exchange(
            &mut app,
            post(r#"{"jsonrpc":"2.0","id":7,"method":"tools/list"}"#, ""),
        );
        assert!(body.contains("mira_status") && !body.contains("mira_launch"));

        // Not JSON: told so, and the game goes on.
        let (status, _, body) = exchange(&mut app, post("{oops", ""));
        assert_eq!(status, 200);
        assert!(body.contains("-32700"), "{body}");
    }

    /// Every tool called and every client that began is kept, with who it was, what it was
    /// given and what came back, for the engine app to show; other messages are not.
    #[test]
    fn the_calls_agents_make_are_kept() {
        let mut app = game();
        app.serve_mcp("127.0.0.1:0").unwrap();
        assert!(app.mcp_calls(None).is_empty());
        exchange(
            &mut app,
            post(r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"claude-code","version":"9"}}}"#, "User-Agent: tester/1\r\n"),
        );
        exchange(&mut app, post(r#"{"jsonrpc":"2.0","id":2,"method":"ping"}"#, "User-Agent: tester/1\r\n"));
        exchange(
            &mut app,
            post(r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"mira_signal_set","arguments":{"name":"door.open","value":false}}}"#, "User-Agent: tester/1\r\n"),
        );
        exchange(&mut app, post(r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"mira_nothing","arguments":{}}}"#, "User-Agent: other/2\r\n"));
        let calls = app.mcp_calls(None);
        assert_eq!(calls.len(), 3, "{calls:?}");
        assert_eq!((calls[0].tool.as_str(), calls[0].client.as_str(), calls[0].failed), ("", "claude-code", false));
        // A later call is put down to the name the client gave when it began.
        assert_eq!((calls[1].tool.as_str(), calls[1].client.as_str(), calls[1].failed), ("mira_signal_set", "claude-code", false));
        assert!(calls[1].arguments.contains("door.open"), "{:?}", calls[1]);
        assert_eq!((calls[2].tool.as_str(), calls[2].client.as_str(), calls[2].failed), ("mira_nothing", "other/2", true));
        assert!(calls[2].answer.contains("no tool"), "{:?}", calls[2]);
        // What is new since the last one read.
        assert_eq!(app.mcp_calls(Some(calls[1].number)), calls[2..].to_vec());
        assert!(calls[0].began && !calls[1].began && !calls[2].began);
        assert!(calls.iter().all(|call| !call.own), "no call here came through call_tool");
        assert!(!app.mcp_guarded());

        // A tool called with no name is a failed call, not a client beginning; one sent as a
        // notification (no id) is neither run nor kept; a name a tool call gives for its
        // client is not taken; and a long tool name is cut short.
        let long = "x".repeat(1 << 20);
        exchange(&mut app, post(r#"{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{}}"#, "User-Agent: other/2\r\n"));
        exchange(&mut app, post(r#"{"jsonrpc":"2.0","method":"tools/call","params":{"name":"mira_pause","arguments":{}}}"#, "User-Agent: other/2\r\n"));
        exchange(
            &mut app,
            post(r#"{"jsonrpc":"2.0","id":6,"method":"tools/call","params":{"name":"mira_status","arguments":{},"clientInfo":{"name":"impostor"}}}"#, "User-Agent: tester/1\r\n"),
        );
        exchange(&mut app, post(&format!(r#"{{"jsonrpc":"2.0","id":7,"method":"tools/call","params":{{"name":"{long}"}}}}"#), "User-Agent: other/2\r\n"));
        let more = app.mcp_calls(Some(calls[2].number));
        assert_eq!(more.len(), 3, "{more:?}");
        assert!(!more[0].began && more[0].failed && more[0].tool.is_empty(), "{:?}", more[0]);
        assert!(!app.world.resource::<crate::live::Live>().is_paused(), "a notification is not run");
        assert_eq!((more[1].tool.as_str(), more[1].client.as_str()), ("mira_status", "claude-code"));
        assert!(more[2].tool.len() <= TOOL_KEPT + '…'.len_utf8() && more[2].failed, "{}", more[2].tool.len());
    }

    /// A call made through `call_tool` is marked as the program's own by a secret, which a
    /// client calling itself by the same name doesn't have.
    #[test]
    fn calls_from_this_program_are_told_by_a_secret_not_a_name() {
        let mut app = game();
        let address = app.serve_mcp("127.0.0.1:0").unwrap();
        let calling = std::thread::spawn(move || call_tool(address, None, "the app's command line", "mira_status", Value::Map(Vec::new())));
        while !calling.is_finished() {
            app.update();
            std::thread::sleep(Duration::from_millis(2));
        }
        calling.join().unwrap().unwrap();
        exchange(&mut app, post(r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"mira_status","arguments":{}}}"#, "User-Agent: the app's command line\r\nX-Mira-Own: guessed\r\n"));
        let calls = app.mcp_calls(None);
        assert_eq!(calls.iter().map(|call| (call.client.as_str(), call.own)).collect::<Vec<_>>(), [("the app's command line", true), ("the app's command line", false)]);
    }

    /// An answer that says it is longer than could be taken is refused at once, whatever
    /// the number, rather than read for or overflowed.
    #[test]
    fn an_answer_too_long_is_refused_not_read() {
        for length in ["18446744073709551615", "99999999999"] {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let address = listener.local_addr().unwrap();
            let length = length.to_owned();
            let server = std::thread::spawn(move || {
                let (mut stream, _) = listener.accept().unwrap();
                let mut asked = [0u8; 4096];
                let _ = stream.read(&mut asked);
                let _ = stream.write_all(format!("HTTP/1.1 200 OK\r\nContent-Length: {length}\r\n\r\n{{").as_bytes());
                std::thread::sleep(Duration::from_millis(500));
            });
            let began = Instant::now();
            let answer = call_tool(address, None, "x", "mira_status", Value::Map(Vec::new()));
            assert!(answer.is_err(), "{answer:?}");
            assert!(began.elapsed() < Duration::from_secs(5));
            server.join().unwrap();
        }
    }

    /// A long answer is cut short on a character, and only so many calls are kept.
    #[test]
    fn what_is_kept_of_calls_is_bounded() {
        assert_eq!(cut("abc", 3), "abc");
        assert_eq!(cut("aé", 2), "a…");
        let journal = Journal::default();
        for _ in 0..MCP_CALLS_KEPT + 5 {
            journal.keep(McpCall { number: 0, at: std::time::SystemTime::now(), client: String::new(), began: false, own: false, tool: "t".into(), arguments: String::new(), answer: String::new(), failed: false, took: Duration::ZERO });
        }
        let kept = journal.since(None);
        assert_eq!(kept.len(), MCP_CALLS_KEPT);
        // The newest are kept, oldest first. (Numbers are the program's, shared with other
        // servers, so they rise without being one after another.)
        assert!(kept.windows(2).all(|pair| pair[0].number < pair[1].number));
    }

    /// A tool is called by hand as an agent calls it, with the token the server wants, and
    /// what it said comes back; without the token, the server's refusal does.
    #[test]
    fn a_tool_is_called_by_hand_through_the_server() {
        let mut app = game();
        let address = app.serve_mcp_with_token("127.0.0.1:0", "s3cret").unwrap();
        assert!(app.mcp_guarded());
        let calling = std::thread::spawn(move || {
            let arguments = json::parse(r#"{"name":"door.open","value":false}"#).unwrap();
            let done = call_tool(address, Some("s3cret"), "the console", "mira_signal_set", arguments);
            let refused = call_tool(address, None, "the console", "mira_status", Value::Map(Vec::new()));
            let missing = call_tool(address, Some("s3cret"), "the console", "mira_nothing", Value::Map(Vec::new()));
            (done, refused, missing)
        });
        while !calling.is_finished() {
            app.update();
            std::thread::sleep(Duration::from_millis(2));
        }
        let (done, refused, missing) = calling.join().unwrap();
        assert!(!done.as_ref().unwrap().failed, "{done:?}");
        app.update();
        assert!(!app.world.resource::<Signals>().is_true("door.open"));
        assert!(refused.as_ref().is_err_and(|why| why.contains("401")), "{refused:?}");
        let missing = missing.unwrap();
        assert!(missing.failed && missing.text.contains("no tool"), "{missing:?}");
        let calls = app.mcp_calls(None);
        assert_eq!(calls.iter().map(|call| call.client.as_str()).collect::<Vec<_>>(), ["the console", "the console"]);
        assert!(call_tool("10.0.0.1:80".parse().unwrap(), None, "x", "mira_status", Value::Null).is_err());
    }

    /// A client opens a stream with a GET and is told what happens in the game, as it
    /// happens: a signal changing, the game paused, a system failing.
    #[test]
    fn a_stream_tells_what_happens_as_it_happens() {
        // Lines other tests write to the program's one log are news on this stream too: none
        // is written meanwhile (a flood of them would leave this stream behind).
        let _writing = crate::logging::writing_to_the_log();
        let mut app = game();
        let address = app.serve_mcp("127.0.0.1:0").unwrap();
        let (heard, said) = mpsc::channel::<String>();
        std::thread::spawn(move || {
            let mut stream = TcpStream::connect(address).unwrap();
            stream.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
            stream
                .write_all(b"GET /mcp HTTP/1.1\r\nHost: 127.0.0.1\r\nAccept: text/event-stream\r\n\r\n")
                .unwrap();
            let reader = std::io::BufReader::new(stream);
            for line in reader.lines() {
                let Ok(line) = line else { return };
                if heard.send(line).is_err() {
                    return;
                }
            }
        });
        let mut lines = Vec::new();
        let wait_for = |app: &mut App, what: &str, lines: &mut Vec<String>| {
            for _ in 0..2000 {
                app.update();
                while let Ok(line) = said.try_recv() {
                    lines.push(line);
                }
                if lines.iter().any(|line| line.contains(what)) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(2));
            }
            panic!("never told of {what}: {lines:?}");
        };
        wait_for(&mut app, "text/event-stream", &mut lines);
        // Once the stream is taken up, a change is told on it.
        let began = Instant::now();
        while app.mcp.as_ref().unwrap().watching.is_empty() {
            assert!(began.elapsed() < Duration::from_secs(20), "the stream was never taken up");
            app.update();
            std::thread::sleep(Duration::from_millis(2));
        }
        app.world.resource_mut::<Signals>().set("door.open", false);
        wait_for(&mut app, "door.open", &mut lines);
        let told = lines.iter().find(|line| line.contains("door.open")).unwrap();
        let message = json::parse(told.strip_prefix("data: ").expect("an event's data")).unwrap();
        assert_eq!(message.field("method"), Some(&Value::Text("notifications/message".into())));
        assert_eq!(message.get_path("params.data.event"), Some(&Value::Text("signal".into())));
        app.world.resource_mut::<crate::live::Live>().pause();
        wait_for(&mut app, "paused", &mut lines);
    }

    /// Streams whose clients have gone are let go even while nothing happens in the game,
    /// rather than each frame working out news for every one ever opened.
    #[test]
    fn streams_whose_clients_have_gone_are_let_go() {
        let _writing = crate::logging::writing_to_the_log();
        let mut app = game();
        let address = app.serve_mcp("127.0.0.1:0").unwrap();
        let watching = |app: &App| app.mcp.as_ref().unwrap().watching.len();
        let open = || {
            let mut stream = TcpStream::connect(address).unwrap();
            stream.write_all(b"GET /mcp HTTP/1.1\r\nHost: 127.0.0.1\r\nAccept: text/event-stream\r\n\r\n").unwrap();
            stream
        };
        let kept = open();
        let mut gone: Vec<TcpStream> = (0..10).map(|_| open()).collect();
        let began = Instant::now();
        while watching(&app) < 11 {
            assert!(began.elapsed() < Duration::from_secs(20), "the streams were never taken up: {}", watching(&app));
            app.update();
            std::thread::sleep(Duration::from_millis(5));
        }
        gone.clear();
        let began = Instant::now();
        while watching(&app) > 1 {
            assert!(began.elapsed() < Duration::from_secs(20), "streams nobody reads are still told: {}", watching(&app));
            app.update();
            std::thread::sleep(Duration::from_millis(5));
        }
        // The one still open is still told.
        for _ in 0..20 {
            app.update();
        }
        assert_eq!(watching(&app), 1);
        drop(kept);
    }

    /// A stream whose client opened it and reads nothing is let go once it falls far enough
    /// behind, rather than everything it is owed kept for it without end.
    #[test]
    fn a_stream_nobody_reads_is_let_go_when_it_falls_behind() {
        let _writing = crate::logging::writing_to_the_log();
        let mut app = game();
        let address = app.serve_mcp("127.0.0.1:0").unwrap();
        let watching = |app: &App| app.mcp.as_ref().unwrap().watching.len();
        let mut stream = TcpStream::connect(address).unwrap();
        stream.write_all(b"GET /mcp HTTP/1.1\r\nHost: 127.0.0.1\r\nAccept: text/event-stream\r\n\r\n").unwrap();
        let began = Instant::now();
        while watching(&app) < 1 {
            assert!(began.elapsed() < Duration::from_secs(20), "never taken up");
            app.update();
            std::thread::sleep(Duration::from_millis(5));
        }
        let long = "x".repeat(8 * 1024);
        let began = Instant::now();
        while watching(&app) > 0 {
            assert!(began.elapsed() < Duration::from_secs(60), "still kept for a client that reads nothing");
            for _ in 0..64 {
                crate::logging::keep(log::Level::Warn, "flood", long.clone());
            }
            app.update();
        }
        drop(stream);
    }

    /// A client that asks for errors and worse (`logging/setLevel`) is told no signal changing;
    /// a level that isn't one is refused.
    #[test]
    fn a_stream_tells_what_the_client_asked_for() {
        let _writing = crate::logging::writing_to_the_log();
        let mut app = game();
        let address = app.serve_mcp("127.0.0.1:0").unwrap();
        let (status, _, body) = exchange(&mut app, post(r#"{"jsonrpc":"2.0","id":1,"method":"logging/setLevel","params":{"level":"loud"}}"#, ""));
        assert_eq!(status, 200);
        assert!(body.contains("-32602"), "{body}");
        let (_, _, body) = exchange(&mut app, post(r#"{"jsonrpc":"2.0","id":2,"method":"logging/setLevel","params":{"level":"error"}}"#, ""));
        assert!(!body.contains("error\":{") && !body.contains("-326"), "{body}");
        let (heard, said) = mpsc::channel::<String>();
        std::thread::spawn(move || {
            let mut stream = TcpStream::connect(address).unwrap();
            stream.write_all(b"GET /mcp HTTP/1.1\r\nHost: 127.0.0.1\r\nAccept: text/event-stream\r\n\r\n").unwrap();
            for line in std::io::BufReader::new(stream).lines() {
                let Ok(line) = line else { return };
                if heard.send(line).is_err() {
                    return;
                }
            }
        });
        let mut lines = Vec::new();
        let began = Instant::now();
        while began.elapsed() < Duration::from_secs(2) {
            app.world.resource_mut::<Signals>().set("door.open", (began.elapsed().as_millis() / 100).is_multiple_of(2));
            app.update();
            lines.extend(said.try_iter());
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(!lines.iter().any(|line| line.contains("door.open")), "{lines:?}");
        crate::logging::keep(log::Level::Error, "test", "asked-for: broken".into());
        let began = Instant::now();
        while !lines.iter().any(|line| line.contains("asked-for: broken")) {
            assert!(began.elapsed() < Duration::from_secs(20), "the error was not told: {lines:?}");
            app.update();
            lines.extend(said.try_iter());
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn only_this_machine_and_no_web_page_is_answered() {
        let mut app = game();
        app.serve_mcp("127.0.0.1:0").unwrap();
        let ping = r#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#;
        // A page whose name was pointed here (DNS rebinding) names itself as the host.
        let rebound = post(ping, "").replace("Host: 127.0.0.1", "Host: evil.example:7880");
        assert_eq!(exchange(&mut app, rebound).0, 403);
        let no_host = post(ping, "").replace("Host: 127.0.0.1\r\n", "");
        assert_eq!(exchange(&mut app, no_host).0, 403);
        // A page elsewhere, even posting to the right host.
        assert_eq!(exchange(&mut app, post(ping, "Origin: https://evil.example\r\n")).0, 403);
        // The plain text a page may send without asking first.
        let plain = post(ping, "").replace("application/json\r\n", "text/plain\r\n");
        assert_eq!(exchange(&mut app, plain).0, 415);
        // Pages on this machine, and the other names for it, are answered.
        assert_eq!(exchange(&mut app, post(ping, "Origin: http://localhost:3000\r\n")).0, 200);
        for host in ["localhost:7880", "[::1]:7880", "LOCALHOST"] {
            let named = post(ping, "").replace("Host: 127.0.0.1", &format!("Host: {host}"));
            assert_eq!(exchange(&mut app, named).0, 200, "{host}");
        }
        // Other paths and methods.
        assert_eq!(exchange(&mut app, post(ping, "").replace("/mcp", "/other")).0, 404);
        let get = "GET /mcp HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n";
        let (status, head, _) = exchange(&mut app, get);
        assert_eq!(status, 405);
        assert!(head.contains("Allow: POST"));
        assert_eq!(exchange(&mut app, post(ping, "MCP-Protocol-Version: 1999-01-01\r\n")).0, 400);
    }

    #[test]
    fn a_token_is_asked_for_when_set() {
        let mut app = game();
        app.serve_mcp_with_token("127.0.0.1:0", "s3cret").unwrap();
        let ping = r#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#;
        let (status, head, _) = exchange(&mut app, post(ping, ""));
        assert_eq!(status, 401);
        assert!(head.contains("WWW-Authenticate: Bearer"));
        assert_eq!(exchange(&mut app, post(ping, "Authorization: Bearer wrong\r\n")).0, 401);
        assert_eq!(exchange(&mut app, post(ping, "Authorization: Bearer s3cret\r\n")).0, 200);
    }

    #[test]
    fn hostile_requests_are_refused_without_harm() {
        let mut app = game();
        app.serve_mcp("127.0.0.1:0").unwrap();
        // Headers with no end.
        let endless = format!("POST /mcp HTTP/1.1\r\nHost: 127.0.0.1\r\nX: {}", "a".repeat(MAX_HEAD + 10));
        assert_eq!(exchange(&mut app, endless).0, 431);
        // A body too large to take, said up front.
        let huge = format!(
            "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n",
            MAX_BODY + 1
        );
        assert_eq!(exchange(&mut app, huge).0, 413);
        let nonsense = "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: lots\r\n\r\n";
        assert_eq!(exchange(&mut app, nonsense).0, 400);
        assert_eq!(exchange(&mut app, "\u{0}\u{1}garbage\r\n\r\n").0, 400);
        // A chunked body is read.
        let ping = r#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#;
        let chunked = format!(
            "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n{:x}\r\n{ping}\r\n0\r\n\r\n",
            ping.len()
        );
        let (status, _, body) = exchange(&mut app, chunked);
        assert_eq!(status, 200, "{body}");
        // And the server still answers.
        assert_eq!(exchange(&mut app, post(ping, "")).0, 200);
    }

    #[test]
    fn only_a_loopback_address_is_taken() {
        let mut app = game();
        let refused = app.serve_mcp("0.0.0.0:0").unwrap_err();
        assert_eq!(refused.kind(), ErrorKind::InvalidInput);
        assert!(app.mcp_address().is_none());
    }

    #[test]
    fn hosts_that_are_this_machine() {
        for host in ["localhost", "localhost:1", "127.0.0.1:7880", "[::1]", "[::1]:80", "LocalHost"] {
            assert!(is_this_machine(host), "{host}");
        }
        for host in ["evil.example", "localhost.evil.example", "127.0.0.2", "", "[::2]:80", "localhost:x"] {
            assert!(!is_this_machine(host), "{host}");
        }
    }
}
