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
