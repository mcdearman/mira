//! `mira-mcp` run as a client runs it: messages on its standard input, answers on its output.

use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};

/// A line that is not UTF-8 is answered as one that is not JSON, and the server goes on to
/// answer the next; it used to stop reading altogether.
#[test]
fn a_line_that_is_not_utf8_is_answered_and_the_server_goes_on() {
    let mut server = Command::new(env!("CARGO_BIN_EXE_mira-mcp"))
        .args(["--at", "127.0.0.1:1"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("mira-mcp runs");
    let mut input = server.stdin.take().unwrap();
    input.write_all(b"\xff\xfe not text\n").unwrap();
    input.write_all(br#"{"jsonrpc": "2.0", "id": 2, "method": "ping"}"#).unwrap();
    input.write_all(b"\n").unwrap();
    drop(input);
    let answers: Vec<String> = BufReader::new(server.stdout.take().unwrap()).lines().map_while(Result::ok).collect();
    let _ = server.wait();
    assert_eq!(answers.len(), 2, "{answers:?}");
    assert!(answers[0].contains("-32700"), "{}", answers[0]);
    assert!(answers[1].contains(r#""id": 2"#) || answers[1].contains(r#""id":2"#), "{}", answers[1]);
}

/// What happens in the game is told on standard output as it happens, once the client has
/// begun: here a signal changing, as a log message carrying the event.
#[test]
fn what_happens_in_the_game_is_told_on_standard_output() {
    use mira::{app::App, signal::Signals, time::TimePlugin};
    let mut app = App::new();
    app.add_plugins(TimePlugin);
    let address = app.listen_for_debugger("127.0.0.1:0").unwrap();
    let mut server = Command::new(env!("CARGO_BIN_EXE_mira-mcp"))
        .args(["--at", &address.to_string()])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("mira-mcp runs");
    let mut input = server.stdin.take().unwrap();
    let output = server.stdout.take().unwrap();
    let (heard, lines) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(output).lines().map_while(Result::ok) {
            if heard.send(line).is_err() {
                break;
            }
        }
    });
    input.write_all(br#"{"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "test", "version": "1"}}}"#).unwrap();
    input.write_all(b"\n").unwrap();
    input.flush().unwrap();
    let began = std::time::Instant::now();
    let mut told = None;
    let mut seen = Vec::new();
    while began.elapsed() < std::time::Duration::from_secs(60) && told.is_none() {
        // The game runs, and a signal changes now and then, until it is heard of.
        let flip = (began.elapsed().as_millis() / 300).is_multiple_of(2);
        app.world.resource_mut::<Signals>().set("lamp", flip);
        app.update();
        while let Ok(line) = lines.try_recv() {
            if line.contains("notifications/message") && line.contains("lamp") {
                told = Some(line.clone());
            }
            seen.push(line);
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    drop(input);
    let _ = server.kill();
    let _ = server.wait();
    let told = told.unwrap_or_else(|| panic!("nothing told; heard {seen:?}"));
    assert!(told.contains(r#""event": "signal""#) || told.contains(r#""event":"signal""#), "{told}");
    assert!(seen[0].contains(r#""id": 1"#) || seen[0].contains(r#""id":1"#), "the answer to beginning comes first: {seen:?}");
}
