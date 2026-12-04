//! An MCP server for a running mira game: lets an AI agent see the scene and read and change
//! the game's state. An MCP client starts this and talks to it over standard input and
//! output; this talks to the game over its debug connection.
//!
//! ```sh
//! MIRA_DEBUG=127.0.0.1:7878 cargo run --example host -- chase     # the game
//! claude mcp add mira -- cargo run --quiet --bin mira-mcp          # tell an agent about it
//! ```
//!
//! The game is found at `--at address`, else at `MIRA_DEBUG`, else at 127.0.0.1:7878. It
//! doesn't have to be running when this starts: each tool call connects afresh, and says so
//! if nothing answers. See `docs/MCP.md`.
//!
//! What happens in the game (a failure, a signal changing, a warning logged, a script that
//! won't build) is told on standard output as it happens, as log messages, once the client has
//! begun: a connection that watches the game is kept open beside the calls, and made again
//! whenever the game is started again.

use std::{
    io::{BufRead, BufReader, Write},
    net::TcpStream,
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};

use mira::{
    mcp::{handle_message, notification, Game},
    reflect::{json, Value},
};

/// Standard output, shared by the answers and the news: each line written whole.
type Out = Arc<Mutex<std::io::Stdout>>;

/// Writes one line of the protocol, whole; false once it can't be written.
fn say(out: &Out, line: &str) -> bool {
    let mut out = out.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    writeln!(out, "{line}").and_then(|()| out.flush()).is_ok()
}

/// Watches the game at `address`, telling what happens on `out` once `begun`, and watching
/// it again whenever it is started again, until `out` can't be written.
fn watch(address: String, out: Out, begun: Arc<AtomicBool>) {
    loop {
        // Watched until the game goes.
        if let Some(mut lines) = TcpStream::connect(&address)
            .ok()
            .filter(|mut stream| stream.write_all(b"{\"cmd\": \"watch\"}\n").is_ok())
            .map(BufReader::new)
        {
            let mut line = String::new();
            loop {
                line.clear();
                match lines.read_line(&mut line) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {}
                }
                let Ok(event) = json::parse(line.trim()) else { continue };
                // The answer to asking is not news; nor is anything said before the client
                // has begun.
                if event.field("event").is_none() || !begun.load(Ordering::SeqCst) {
                    continue;
                }
                if !say(&out, &notification(&event)) {
                    return;
                }
            }
        }
        std::thread::sleep(Duration::from_millis(500));
    }
}

struct Remote {
    address: String,
    /// A game this server started, and where what it prints is kept.
    child: Option<(std::process::Child, PathBuf)>,
}

impl Remote {
    /// Stops the game this server launched, if it is still going.
    fn stop_child(&mut self) {
        if let Some((mut child, _)) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl Drop for Remote {
    fn drop(&mut self) {
        // A game launched for an agent doesn't outlive the agent's connection.
        self.stop_child();
    }
}

impl Game for Remote {
    fn ask(&mut self, request: &Value) -> Result<Value, String> {
        let exchange = || -> std::io::Result<String> {
            let mut stream = TcpStream::connect(&self.address)?;
            stream.set_read_timeout(Some(Duration::from_secs(10)))?;
            stream.write_all(json::to_line(request).as_bytes())?;
            stream.write_all(b"\n")?;
            let mut line = String::new();
            BufReader::new(stream).read_line(&mut line)?;
            Ok(line)
        };
        let line = exchange().map_err(|err| {
            format!(
                "no game answered at {}: {err}. Start one with MIRA_DEBUG={} set.",
                self.address, self.address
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

    fn launch(
        &mut self,
        command: &str,
        folder: Option<&str>,
        hidden: bool,
    ) -> Result<String, String> {
        self.stop_child();
        // A port nothing else has: ask the system for one, then give it up to the game.
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .and_then(|listener| listener.local_addr())
            .map_err(|err| format!("can't find a free port: {err}"))?
            .port();
        let address = format!("127.0.0.1:{port}");
        let logs = mira::private_temp::private_temp("mira-mcp").map_err(|err| format!("no folder for the game's log: {err}"))?;
        let log = logs.join(format!("mira-mcp-{}-game.log", std::process::id()));
        let out = std::fs::File::create(&log)
            .map_err(|err| format!("can't write {}: {err}", log.display()))?;
        let err = out.try_clone().map_err(|err| err.to_string())?;
        let mut shell = std::process::Command::new("sh");
        shell
            .arg("-c")
            // `exec`, so that stopping the child stops the game and not only its shell.
            .arg(format!("exec {command}"))
            .env("MIRA_DEBUG", &address)
            .env("MIRA_HIDDEN", if hidden { "1" } else { "0" })
            .stdin(std::process::Stdio::null())
            .stdout(out)
            .stderr(err);
        if let Some(folder) = folder {
            shell.current_dir(folder);
        }
        let child = shell
            .spawn()
            .map_err(|err| format!("can't run `{command}`: {err}"))?;
        self.child = Some((child, log.clone()));
        self.address = address.clone();
        // Building and loading can take a while; the game is ready when it answers.
        let started = Instant::now();
        let status = Value::Map(vec![("cmd".to_owned(), Value::Text("status".to_owned()))]);
        loop {
            if self.ask(&status).is_ok() {
                return Ok(format!(
                    "the game is running and listening on {address}; what it prints is in {}",
                    log.display()
                ));
            }
            let (child, _) = self.child.as_mut().expect("set just above");
            if let Ok(Some(code)) = child.try_wait() {
                let tail = self.log(30).unwrap_or_default();
                self.child = None;
                return Err(format!(
                    "the game stopped before it answered ({code}). It printed:\n{tail}"
                ));
            }
            if started.elapsed() > Duration::from_secs(900) {
                self.stop_child();
                return Err(
                    "the game didn't answer within fifteen minutes; it has been stopped".to_owned(),
                );
            }
            std::thread::sleep(Duration::from_millis(250));
        }
    }

    fn log(&mut self, lines: usize) -> Result<String, String> {
        let (_, log) = self
            .child
            .as_ref()
            .ok_or("no game was launched from here, so there is no log")?;
        let text = std::fs::read_to_string(log)
            .map_err(|err| format!("can't read {}: {err}", log.display()))?;
        let all: Vec<&str> = text.lines().collect();
        Ok(all[all.len().saturating_sub(lines)..].join("\n"))
    }

    fn stopped(&mut self) {
        // Give a game this server launched a moment to go by itself, then make sure.
        let Some((child, _)) = self.child.as_mut() else {
            return;
        };
        let started = Instant::now();
        while started.elapsed() < Duration::from_secs(5) {
            if matches!(child.try_wait(), Ok(Some(_))) {
                self.child = None;
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        self.stop_child();
    }

    fn screenshot(&mut self, width: u32) -> Result<Vec<u8>, String> {
        mira::mcp::screenshot_through_file(self, width)
    }

    fn launches(&self) -> bool {
        true
    }
}

fn main() {
    let mut args = std::env::args().skip(1);
    let mut address = std::env::var("MIRA_DEBUG").unwrap_or_else(|_| "127.0.0.1:7878".to_owned());
    while let Some(arg) = args.next() {
        if arg == "--at" {
            address = args.next().unwrap_or(address);
        }
    }
    let out: Out = Arc::new(Mutex::new(std::io::stdout()));
    let begun = Arc::new(AtomicBool::new(false));
    {
        let (address, out, begun) = (address.clone(), out.clone(), begun.clone());
        std::thread::spawn(move || watch(address, out, begun));
    }
    let mut game = Remote {
        address,
        child: None,
    };
    let mut input = std::io::stdin().lock();
    let mut bytes = Vec::new();
    loop {
        bytes.clear();
        match input.read_until(b'\n', &mut bytes) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        // A line that is not UTF-8 is answered as one that is not JSON, and the server goes on.
        let line = String::from_utf8_lossy(&bytes);
        if line.trim().is_empty() {
            continue;
        }
        let starting = json::parse(line.trim()).is_ok_and(|message| message.field("method") == Some(&Value::Text("initialize".into())));
        if let Some(answer) = handle_message(line.trim(), &mut game) {
            // Standard output carries the protocol and nothing else.
            if !say(&out, &answer) {
                break;
            }
        }
        // News once the client knows who it is talking to.
        if starting {
            begun.store(true, Ordering::SeqCst);
        }
    }
}
