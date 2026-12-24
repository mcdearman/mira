//! The relay between a game on a phone and agents elsewhere.
//!
//! A game on a phone can't be reached from outside: it serves MCP on the phone's own loopback
//! address, and the phone has no address an agent could reach anyway. So the game connects out
//! to this relay over a WebSocket (`/phone`), and the relay serves the game's MCP tools to
//! agents over the protocol's HTTP transport (`/mcp`), passing each request to the phone and its
//! answer back, and what the game tells as it happens to every agent that listens.
//!
//! ```sh
//! mira-relay --listen 0.0.0.0:7890
//! claude mcp add --transport http mira http://<relay>:7890/mcp --header "Authorization: Bearer <agent token>"
//! ```
//!
//! Two tokens guard it, both given as `Authorization: Bearer <token>`: the phone's
//! (`MIRA_RELAY_PHONE_TOKEN`) and the agents' (`MIRA_RELAY_AGENT_TOKEN`). Either one left unset
//! is made up at start and printed. One phone is connected at a time; a phone that connects
//! takes the place of the one before. The relay speaks plain HTTP and WebSocket: put it behind
//! TLS (a reverse proxy, or a private network such as Tailscale) anywhere but a test.

use std::{
    collections::HashMap,
    io::{ErrorKind, Read, Write},
    net::{TcpListener, TcpStream},
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc, Arc, Mutex,
    },
    time::{Duration, Instant},
};

use tungstenite::{protocol::Role, Message, WebSocket};

/// The most a request's headers may take.
const MAX_HEAD: usize = 16 * 1024;
/// The most a request's body may take.
const MAX_BODY: usize = 8 * 1024 * 1024;
/// How long an agent waits for the phone to answer one request.
const PATIENCE: Duration = Duration::from_secs(90);
/// How often the phone is pinged, so that a connection that has died is noticed.
const PING_EVERY: Duration = Duration::from_secs(20);
/// How many things the game told may wait for one listening agent before it is let go.
const MOST_WAITING_TOLD: usize = 1024;

/// What became of a request put to the phone.
enum Reply {
    /// The game's answer; `None` for a notification, which has none.
    Answer(Option<String>),
    /// The phone went away before it answered.
    Gone,
}

#[derive(Default)]
struct Relay {
    phone_token: String,
    agent_token: String,
    /// Where to send what is for the phone, while one is connected, with which connection
    /// it is (each counts up from the last).
    phone: Mutex<Option<(u64, mpsc::Sender<String>)>>,
    connections: AtomicU64,
    /// When the phone connected, and what it said it is.
    phone_since: Mutex<Option<(Instant, String)>>,
    /// Requests sent to the phone and not yet answered, by the number given each.
    waiting: Mutex<HashMap<u64, mpsc::SyncSender<Reply>>>,
    next: AtomicU64,
    /// Agents listening for what the game tells.
    listeners: Mutex<Vec<mpsc::SyncSender<String>>>,
}

fn main() {
    let mut listen = "127.0.0.1:7890".to_owned();
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--listen" => listen = args.next().unwrap_or_else(|| usage()),
            "--help" | "-h" => usage(),
            _ => usage(),
        }
    }
    let phone_token = std::env::var("MIRA_RELAY_PHONE_TOKEN").ok().filter(|t| !t.is_empty());
    let agent_token = std::env::var("MIRA_RELAY_AGENT_TOKEN").ok().filter(|t| !t.is_empty());
    let relay = Arc::new(Relay {
        phone_token: phone_token.clone().unwrap_or_else(new_token),
        agent_token: agent_token.clone().unwrap_or_else(new_token),
        ..Default::default()
    });
    let listener = TcpListener::bind(&listen).unwrap_or_else(|err| {
        eprintln!("mira-relay: can't listen on {listen}: {err}");
        std::process::exit(1);
    });
    let at = listener.local_addr().map(|a| a.to_string()).unwrap_or(listen);
    println!("mira-relay: listening on {at}");
    println!("  phone:  ws://{at}/phone");
    println!("  agents: http://{at}/mcp");
    if phone_token.is_none() {
        println!("  phone token (MIRA_RELAY_PHONE_TOKEN unset, so made up): {}", relay.phone_token);
    }
    if agent_token.is_none() {
        println!("  agent token (MIRA_RELAY_AGENT_TOKEN unset, so made up): {}", relay.agent_token);
    }
    println!(
        "  claude mcp add --transport http mira http://{at}/mcp --header \"Authorization: Bearer <agent token>\""
    );
    run(listener, relay);
}

/// Serves each connection on a thread of its own.
fn run(listener: TcpListener, relay: Arc<Relay>) {
    for stream in listener.incoming() {
        let Ok(stream) = stream else { continue };
        let relay = relay.clone();
        let _ = std::thread::Builder::new().name("mira-relay-connection".to_owned()).spawn(move || serve(stream, &relay));
    }
}

fn usage() -> ! {
    eprintln!("usage: mira-relay [--listen address:port]   (127.0.0.1:7890 unless told)");
    eprintln!("tokens: MIRA_RELAY_PHONE_TOKEN for the phone, MIRA_RELAY_AGENT_TOKEN for agents");
    std::process::exit(2);
}

/// A token from the system's randomness, as hexadecimal.
fn new_token() -> String {
    let mut bytes = [0u8; 16];
    if std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut bytes)).is_err() {
        // No /dev/urandom: the time and the process, which is only good enough for a test.
        let seed = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos()
            ^ u128::from(std::process::id()) << 64;
        bytes = seed.to_le_bytes();
    }
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Whether two byte strings are equal, in a time that doesn't depend on where they differ.
fn same(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |d, (x, y)| d | (x ^ y)) == 0
}

/// An HTTP request's head, as far as the relay cares.
struct Request {
    method: String,
    path: String,
    /// Header names in lower case.
    headers: HashMap<String, String>,
}

impl Request {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(name).map(String::as_str)
    }

    /// Whether it carries `Authorization: Bearer <token>`.
    fn carries(&self, token: &str) -> bool {
        self.header("authorization")
            .and_then(|a| a.strip_prefix("Bearer "))
            .is_some_and(|given| same(given.trim().as_bytes(), token.as_bytes()))
    }
}

/// Reads a request's head, and returns it with whatever of the body came with it.
fn read_head(stream: &mut TcpStream) -> Option<(Request, Vec<u8>)> {
    let mut bytes = Vec::new();
    let mut chunk = [0u8; 4096];
    let end = loop {
        if let Some(at) = bytes.windows(4).position(|w| w == b"\r\n\r\n") {
            break at;
        }
        if bytes.len() > MAX_HEAD {
            return None;
        }
        let n = stream.read(&mut chunk).ok()?;
        if n == 0 {
            return None;
        }
        bytes.extend_from_slice(&chunk[..n]);
    };
    let head = std::str::from_utf8(&bytes[..end]).ok()?;
    let mut lines = head.split("\r\n");
    let mut first = lines.next()?.split(' ');
    let (method, path) = (first.next()?.to_owned(), first.next()?.to_owned());
    let headers = lines
        .filter_map(|line| line.split_once(':'))
        .map(|(name, value)| (name.trim().to_ascii_lowercase(), value.trim().to_owned()))
        .collect();
    let rest = bytes[end + 4..].to_vec();
    Some((Request { method, path, headers }, rest))
}

fn respond(stream: &mut TcpStream, status: u16, kind: &str, body: &[u8]) {
    let reason = match status {
        200 => "OK",
        202 => "Accepted",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        411 => "Length Required",
        413 => "Payload Too Large",
        503 => "Service Unavailable",
        504 => "Gateway Timeout",
        _ => "",
    };
    let head = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(head.as_bytes()).and_then(|_| stream.write_all(body)).and_then(|_| stream.flush());
}

fn refuse(stream: &mut TcpStream, status: u16, why: &str) {
    respond(stream, status, "text/plain; charset=utf-8", why.as_bytes());
}

fn serve(mut stream: TcpStream, relay: &Relay) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(30)));
    let Some((request, mut body)) = read_head(&mut stream) else { return };
    let path = request.path.split('?').next().unwrap_or("");
    // A web page has no business here: anything that says it comes from one is turned away.
    if request.header("origin").is_some() {
        return refuse(&mut stream, 403, "requests from web pages are not taken");
    }
    match (request.method.as_str(), path) {
        ("GET", "/phone") => {
            if !request.carries(&relay.phone_token) {
                return refuse(&mut stream, 401, "the phone's token is wanted");
            }
            let Some(key) = request.header("sec-websocket-key") else {
                return refuse(&mut stream, 400, "a WebSocket is wanted here");
            };
            let accept = tungstenite::handshake::derive_accept_key(key.as_bytes());
            let head = format!(
                "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {accept}\r\n\r\n"
            );
            if stream.write_all(head.as_bytes()).is_err() {
                return;
            }
            let name = request.header("x-mira-device").unwrap_or("a phone").to_owned();
            phone(stream, relay, name);
        }
        ("POST", "/mcp") => {
            if !request.carries(&relay.agent_token) {
                return refuse(&mut stream, 401, "the agents' token is wanted");
            }
            let Some(length) = request.header("content-length").and_then(|l| l.parse::<usize>().ok()) else {
                return refuse(&mut stream, 411, "a Content-Length is wanted");
            };
            if length > MAX_BODY {
                return refuse(&mut stream, 413, "too large");
            }
            while body.len() < length {
                let mut chunk = vec![0u8; (length - body.len()).min(64 * 1024)];
                match stream.read(&mut chunk) {
                    Ok(0) | Err(_) => return,
                    Ok(n) => body.extend_from_slice(&chunk[..n]),
                }
            }
            body.truncate(length);
            let Ok(line) = String::from_utf8(body) else {
                return refuse(&mut stream, 400, "the body is not UTF-8");
            };
            let client = request.header("user-agent").unwrap_or("").to_owned();
            match ask(relay, line, client) {
                Ok(Some(answer)) => respond(&mut stream, 200, "application/json", answer.as_bytes()),
                Ok(None) => respond(&mut stream, 202, "application/json", b""),
                Err((status, why)) => refuse(&mut stream, status, &why),
            }
        }
        ("GET", "/mcp") => {
            if !request.carries(&relay.agent_token) {
                return refuse(&mut stream, 401, "the agents' token is wanted");
            }
            if !request.header("accept").is_some_and(|a| a.contains("text/event-stream")) {
                return refuse(&mut stream, 405, "POST a JSON-RPC message, or GET a stream with Accept: text/event-stream");
            }
            listen(stream, relay);
        }
        ("GET", "/status") => {
            if !request.carries(&relay.agent_token) {
                return refuse(&mut stream, 401, "the agents' token is wanted");
            }
            let status = match &*relay.phone_since.lock().unwrap() {
                Some((since, name)) => serde_json::json!({"phone": true, "device": name, "seconds": since.elapsed().as_secs()}),
                None => serde_json::json!({"phone": false}),
            };
            respond(&mut stream, 200, "application/json", status.to_string().as_bytes());
        }
        (_, "/mcp") | (_, "/phone") | (_, "/status") => refuse(&mut stream, 405, "not here"),
        _ => refuse(&mut stream, 404, "nothing here"),
    }
}

/// Puts an agent's request to the phone and waits for its answer.
fn ask(relay: &Relay, line: String, client: String) -> Result<Option<String>, (u16, String)> {
    let Some((_, phone)) = relay.phone.lock().unwrap().clone() else {
        return Err((503, "no phone is connected to the relay".to_owned()));
    };
    let id = relay.next.fetch_add(1, Ordering::SeqCst);
    let (answer, answered) = mpsc::sync_channel(1);
    relay.waiting.lock().unwrap().insert(id, answer);
    let sent = phone.send(serde_json::json!({"id": id, "line": line, "client": client}).to_string());
    let reply = if sent.is_ok() { answered.recv_timeout(PATIENCE).ok() } else { Some(Reply::Gone) };
    relay.waiting.lock().unwrap().remove(&id);
    match reply {
        Some(Reply::Answer(answer)) => Ok(answer),
        Some(Reply::Gone) => Err((503, "the phone went away before it answered".to_owned())),
        None => Err((504, format!("the phone didn't answer within {} seconds", PATIENCE.as_secs()))),
    }
}

/// Serves the phone's WebSocket: what is for the phone goes out, its answers and what the game
/// tells come in, until it goes or another phone takes its place.
fn phone(stream: TcpStream, relay: &Relay, name: String) {
    // Short reads, so that what is for the phone isn't held up waiting for it to say something.
    let _ = stream.set_read_timeout(Some(Duration::from_millis(20)));
    let _ = stream.set_nodelay(true);
    let mut socket = WebSocket::from_raw_socket(stream, Role::Server, None);
    let (out, for_phone) = mpsc::channel::<String>();
    let this = relay.connections.fetch_add(1, Ordering::SeqCst);
    *relay.phone.lock().unwrap() = Some((this, out));
    *relay.phone_since.lock().unwrap() = Some((Instant::now(), name.clone()));
    println!("mira-relay: {name} connected");
    let mut pinged = Instant::now();
    'connected: loop {
        loop {
            match for_phone.try_recv() {
                Ok(text) => {
                    if socket.send(Message::text(text)).is_err() {
                        break 'connected;
                    }
                }
                Err(mpsc::TryRecvError::Empty) => break,
                // Another phone has taken this one's place.
                Err(mpsc::TryRecvError::Disconnected) => break 'connected,
            }
        }
        if pinged.elapsed() > PING_EVERY {
            pinged = Instant::now();
            if socket.send(Message::Ping(Vec::new().into())).is_err() {
                break;
            }
        }
        match socket.read() {
            Ok(Message::Text(text)) => heard(relay, text.as_str()),
            Ok(Message::Close(_)) => break,
            Ok(_) => {}
            Err(tungstenite::Error::Io(err)) if matches!(err.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
            Err(_) => break,
        }
    }
    let mut phone = relay.phone.lock().unwrap();
    // Let go only if no other phone has taken this one's place.
    if phone.as_ref().is_some_and(|(which, _)| *which == this) {
        *phone = None;
        *relay.phone_since.lock().unwrap() = None;
        for (_, waiting) in relay.waiting.lock().unwrap().drain() {
            let _ = waiting.try_send(Reply::Gone);
        }
    }
    println!("mira-relay: {name} went away");
}

/// What the phone said: an answer to a request, or something the game told.
fn heard(relay: &Relay, text: &str) {
    let Ok(said) = serde_json::from_str::<serde_json::Value>(text) else { return };
    if let Some(id) = said.get("id").and_then(serde_json::Value::as_u64) {
        let answer = said.get("answer").and_then(serde_json::Value::as_str).map(str::to_owned);
        if let Some(waiting) = relay.waiting.lock().unwrap().remove(&id) {
            let _ = waiting.try_send(Reply::Answer(answer));
        }
    } else if let Some(told) = said.get("told").and_then(serde_json::Value::as_str) {
        relay.listeners.lock().unwrap().retain(|l| l.try_send(told.to_owned()).is_ok());
    }
}

/// Serves an agent's stream of what the game tells, as server-sent events.
fn listen(mut stream: TcpStream, relay: &Relay) {
    let head = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-cache\r\nConnection: keep-alive\r\n\r\n";
    if stream.write_all(head.as_bytes()).is_err() {
        return;
    }
    let (send, told) = mpsc::sync_channel(MOST_WAITING_TOLD);
    relay.listeners.lock().unwrap().push(send);
    loop {
        let written = match told.recv_timeout(Duration::from_secs(15)) {
            Ok(message) => stream.write_all(format!("event: message\ndata: {message}\n\n").as_bytes()),
            // Something now and then, so that a connection that has died is noticed.
            Err(mpsc::RecvTimeoutError::Timeout) => stream.write_all(b": still here\n\n"),
            Err(mpsc::RecvTimeoutError::Disconnected) => return,
        };
        if written.and_then(|_| stream.flush()).is_err() {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tungstenite::client::IntoClientRequest;

    fn relay() -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let at = listener.local_addr().unwrap().to_string();
        let relay = Arc::new(Relay { phone_token: "phone".into(), agent_token: "agent".into(), ..Default::default() });
        std::thread::spawn(move || run(listener, relay));
        at
    }

    /// Posts `body` to `/mcp` with `token`, and returns the status and body of the answer.
    fn post(at: &str, token: &str, body: &str) -> (u16, String) {
        let mut stream = TcpStream::connect(at).unwrap();
        let request = format!(
            "POST /mcp HTTP/1.1\r\nHost: x\r\nAuthorization: Bearer {token}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        );
        stream.write_all(request.as_bytes()).unwrap();
        let mut answer = String::new();
        stream.read_to_string(&mut answer).unwrap();
        let status = answer.split(' ').nth(1).unwrap().parse().unwrap();
        (status, answer.split("\r\n\r\n").nth(1).unwrap_or("").to_owned())
    }

    fn phone(at: &str, token: &str) -> tungstenite::Result<WebSocket<tungstenite::stream::MaybeTlsStream<TcpStream>>> {
        let mut request = format!("ws://{at}/phone").into_client_request().unwrap();
        request.headers_mut().insert("Authorization", format!("Bearer {token}").parse().unwrap());
        tungstenite::connect(request).map(|(socket, _)| socket)
    }

    #[test]
    fn an_agents_request_goes_to_the_phone_and_its_answer_comes_back() {
        let at = relay();
        assert_eq!(post(&at, "agent", "{}").0, 503, "no phone yet");
        let mut socket = phone(&at, "phone").unwrap();
        std::thread::sleep(Duration::from_millis(100));
        let agent = {
            let at = at.clone();
            std::thread::spawn(move || post(&at, "agent", r#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#))
        };
        let asked: serde_json::Value = match socket.read().unwrap() {
            Message::Text(text) => serde_json::from_str(text.as_str()).unwrap(),
            other => panic!("{other:?}"),
        };
        assert_eq!(asked["line"], r#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#);
        let answer = serde_json::json!({"id": asked["id"], "answer": r#"{"jsonrpc":"2.0","id":1,"result":{}}"#});
        socket.send(Message::text(answer.to_string())).unwrap();
        assert_eq!(agent.join().unwrap(), (200, r#"{"jsonrpc":"2.0","id":1,"result":{}}"#.to_owned()));
    }

    #[test]
    fn the_wrong_tokens_are_turned_away() {
        let at = relay();
        assert_eq!(post(&at, "phone", "{}").0, 401);
        assert!(phone(&at, "agent").is_err());
    }
}
