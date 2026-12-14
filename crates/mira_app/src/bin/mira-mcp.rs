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
        atomic::{AtomicBool, AtomicU8, Ordering},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};

use mira::{
    mcp::{handle_message, notification, Game},
    reflect::{json, Value},
};

/// Standard output, shared by the answers and the news: each line written whole.
type Out = Arc<Mutex<Box<dyn Write + Send>>>;

/// Writes one line of the protocol, whole; false once it can't be written.
fn say(out: &Out, line: &str) -> bool {
    let mut out = out.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    writeln!(out, "{line}").and_then(|()| out.flush()).is_ok()
}

/// What the watcher needs to know, as the calls change it: which game to watch (one
/// launched is somewhere else), whether the client has begun, and the least level it wants.
#[derive(Default)]
struct Watching {
    address: Mutex<String>,
    begun: AtomicBool,
    least: AtomicU8,
}

impl Watching {
    fn address(&self) -> String {
        self.address.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clone()
    }
}

/// The longest line taken from the game being watched: past it, the connection is let go.
const MOST_WATCHED_LINE: usize = 16 * 1024 * 1024;

/// Watches the game where `watching` says, telling what happens on `out` once the client has
/// begun; watching it again whenever it is started again, or another is launched, until `out`
/// can't be written.
fn watch(watching: Arc<Watching>, out: Out) {
    loop {
        let address = watching.address();
        // Watched until the game goes, or another is to be watched.
        if let Some(mut lines) = TcpStream::connect(&address)
            .ok()
            .filter(|mut stream| stream.write_all(b"{\"cmd\": \"watch\"}\n").is_ok())
            .filter(|stream| stream.set_read_timeout(Some(Duration::from_millis(500))).is_ok())
            .map(BufReader::new)
        {
            let mut line = Vec::new();
            while watching.address() == address {
                let room = MOST_WATCHED_LINE.saturating_sub(line.len()) as u64;
                match std::io::Read::take(&mut lines, room).read_until(b'\n', &mut line) {
                    Ok(0) => break,
                    // Waited for, and the rest of the line still to come.
                    Ok(_) if !line.ends_with(b"\n") => {
                        if line.len() >= MOST_WATCHED_LINE {
                            break;
                        }
                        continue;
                    }
                    Ok(_) => {}
                    Err(err) if matches!(err.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => continue,
                    Err(_) => break,
                }
                let event = json::parse(String::from_utf8_lossy(&line).trim());
                line.clear();
                let Ok(event) = event else { continue };
                // The answer to asking is not news; nor is anything said before the client
                // has begun, or less than it asked to be told of.
                let wanted = watching.begun.load(Ordering::SeqCst) && mira::mcp::wanted(&event, watching.least.load(Ordering::SeqCst));
                if event.field("event").is_none() || !wanted {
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
    /// What the watcher is to watch, kept the same as `address`.
    watching: Arc<Watching>,
    /// A game this server started, and where what it prints is kept.
    child: Option<(std::process::Child, PathBuf)>,
}

impl Remote {
    /// Stops the game this server launched, if it is still going.
    fn stop_child(&mut self) {
        if let Some((mut child, _)) = self.child.take() {
            // On Windows the shell's `exec` starts the game as a process of its own under the
            // shell, which stopping the shell would leave running: the whole tree is stopped.
            #[cfg(windows)]
            {
                let _ = std::process::Command::new("taskkill")
                    .args(["/PID", &child.id().to_string(), "/T", "/F"])
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .status();
            }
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
        *self.watching.address.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = address.clone();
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

    fn set_log_level(&mut self, least: u8) {
        self.watching.least.store(least, Ordering::SeqCst);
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
    let out: Out = Arc::new(Mutex::new(Box::new(std::io::stdout())));
    let watching = Arc::new(Watching { address: Mutex::new(address.clone()), ..Default::default() });
    {
        let (watching, out) = (watching.clone(), out.clone());
        std::thread::spawn(move || watch(watching, out));
    }
    let mut game = Remote {
        address,
        watching: watching.clone(),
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
            watching.begun.store(true, Ordering::SeqCst);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::net::TcpListener;

    use mira::{app::App, signal::Signals, time::TimePlugin};

    use super::*;

    /// What the watcher writes, kept to be read.
    #[derive(Clone, Default)]
    struct Kept(Arc<Mutex<Vec<u8>>>);

    impl Write for Kept {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl Kept {
        fn text(&self) -> String {
            String::from_utf8_lossy(&self.0.lock().unwrap()).into_owned()
        }
    }

    fn watcher(address: &str) -> (Arc<Watching>, Kept) {
        let kept = Kept::default();
        let out: Out = Arc::new(Mutex::new(Box::new(kept.clone())));
        let watching = Arc::new(Watching { address: Mutex::new(address.to_owned()), ..Default::default() });
        watching.begun.store(true, Ordering::SeqCst);
        let looking = watching.clone();
        std::thread::spawn(move || watch(looking, out));
        (watching, kept)
    }

    /// Runs the game, a signal changing now and then, until `until` says it has what it
    /// waits for, or a while has gone by.
    fn run_until(app: &mut App, kept: &Kept, within: Duration, until: impl Fn(&str) -> bool) -> bool {
        let began = Instant::now();
        while began.elapsed() < within {
            let flip = (began.elapsed().as_millis() / 200).is_multiple_of(2);
            app.world.resource_mut::<Signals>().set("lamp", flip);
            app.update();
            if until(&kept.text()) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        false
    }

    /// A game launched from here listens somewhere else than at first: the watcher watches it
    /// there, as `mira_launch` moves it.
    #[test]
    fn the_watcher_follows_a_game_launched_elsewhere() {
        let (watching, kept) = watcher("127.0.0.1:1");
        let mut app = App::new();
        app.add_plugins(TimePlugin);
        let address = app.listen_for_debugger("127.0.0.1:0").unwrap();
        // As `launch` does, having started the game there.
        let mut remote = Remote { address: "127.0.0.1:1".to_owned(), watching: watching.clone(), child: None };
        remote.address = address.to_string();
        *remote.watching.address.lock().unwrap() = address.to_string();
        assert!(run_until(&mut app, &kept, Duration::from_secs(30), |told| told.contains("lamp")), "nothing told: {}", kept.text());
    }

    /// A client that asked (`logging/setLevel`) for errors and worse is told of no signal
    /// changing.
    #[test]
    fn the_watcher_tells_only_what_the_client_asked_for() {
        let mut app = App::new();
        app.add_plugins(TimePlugin);
        let address = app.listen_for_debugger("127.0.0.1:0").unwrap();
        let (watching, kept) = watcher(&address.to_string());
        let mut remote = Remote { address: address.to_string(), watching: watching.clone(), child: None };
        remote.set_log_level(mira::mcp::severity("error").unwrap());
        // Two seconds of a lamp going on and off, which is told at the level of information.
        assert!(!run_until(&mut app, &kept, Duration::from_secs(2), |told| told.contains("lamp")), "{}", kept.text());
        remote.set_log_level(0);
        assert!(run_until(&mut app, &kept, Duration::from_secs(30), |told| told.contains("lamp")));
    }

    /// A game stopped is stopped, not only the shell that started it: on Windows the shell's
    /// `exec` leaves the game a process of its own beneath it.
    #[cfg(windows)]
    #[test]
    fn a_game_stopped_is_stopped_and_not_only_its_shell() {
        let folder = std::env::temp_dir().join(format!("mira-mcp-stop-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let said = folder.join("pid.txt");
        let _ = std::fs::remove_file(&said);
        let child = std::process::Command::new("sh")
            .arg("-c")
            .arg("exec powershell -NoProfile -Command '[IO.File]::WriteAllText(\"pid.txt\", $PID); Start-Sleep 120'")
            .current_dir(&folder)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let began = Instant::now();
        let pid = loop {
            if let Some(pid) = std::fs::read_to_string(&said).ok().and_then(|text| text.trim().parse::<u32>().ok()) {
                break pid;
            }
            assert!(began.elapsed() < Duration::from_secs(60), "the game never started");
            std::thread::sleep(Duration::from_millis(100));
        };
        let running = |pid: u32| {
            let listed = std::process::Command::new("tasklist").args(["/FI", &format!("PID eq {pid}"), "/NH"]).output().unwrap();
            String::from_utf8_lossy(&listed.stdout).contains(&pid.to_string())
        };
        assert!(running(pid));
        let mut remote = Remote { address: String::new(), watching: Arc::default(), child: Some((child, folder.join("log"))) };
        remote.stop_child();
        let began = Instant::now();
        while running(pid) {
            assert!(began.elapsed() < Duration::from_secs(10), "the game {pid} goes on after its shell was stopped");
            std::thread::sleep(Duration::from_millis(100));
        }
        let _ = std::fs::remove_dir_all(&folder);
    }

    /// Something at the watched address that sends a line with no end is let go once it is
    /// too long, and watched afresh, rather than read into without end.
    #[test]
    fn a_line_with_no_end_is_let_go() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap().to_string();
        let (_watching, _kept) = watcher(&address);
        let (mut first, _) = listener.accept().unwrap();
        let endless = vec![b'x'; 1024 * 1024];
        let mut sent = 0;
        // Until it stops reading: the watcher has let the connection go.
        while first.write_all(&endless).is_ok() {
            sent += endless.len();
            assert!(sent <= MOST_WATCHED_LINE + 64 * 1024 * 1024, "still read after {sent} bytes");
        }
        listener.set_nonblocking(true).unwrap();
        let began = Instant::now();
        loop {
            if listener.accept().is_ok() {
                break;
            }
            assert!(began.elapsed() < Duration::from_secs(20), "not watched afresh");
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}
