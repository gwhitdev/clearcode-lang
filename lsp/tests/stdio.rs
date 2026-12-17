//! Runs the real `clearcode-lsp` binary and talks to it over stdio, as an
//! editor does.

use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};

use serde_json::{json, Value};

fn send(stdin: &mut impl Write, msg: Value) {
    let body = msg.to_string();
    write!(stdin, "Content-Length: {}\r\n\r\n{body}", body.len()).unwrap();
    stdin.flush().unwrap();
}

fn receive(stdout: &mut impl BufRead) -> Value {
    let mut length = 0;
    loop {
        let mut line = String::new();
        assert!(stdout.read_line(&mut line).unwrap() > 0, "server closed stdout");
        let line = line.trim_end();
        if line.is_empty() {
            break;
        }
        if let Some(v) = line.strip_prefix("Content-Length: ") {
            length = v.parse().unwrap();
        }
    }
    let mut body = vec![0; length];
    stdout.read_exact(&mut body).unwrap();
    serde_json::from_slice(&body).unwrap()
}

#[test]
fn a_session_over_stdio() {
    let mut child = Command::new(env!("CARGO_BIN_EXE_clearcode-lsp"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let mut stdout = BufReader::new(child.stdout.take().unwrap());

    send(&mut stdin, json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": { "capabilities": {} } }));
    let init = receive(&mut stdout);
    assert_eq!(init["result"]["serverInfo"]["name"], "clearcode-lsp");
    send(&mut stdin, json!({ "jsonrpc": "2.0", "method": "initialized", "params": {} }));

    let uri = "file:///t/a.clear";
    // A non-ASCII document checks that Content-Length counts bytes.
    send(&mut stdin, json!({ "jsonrpc": "2.0", "method": "textDocument/didOpen", "params": {
        "textDocument": { "uri": uri, "languageId": "clearcode", "version": 1, "text": "let s = \"😀\"\nprnt(s)" } } }));
    let diags = receive(&mut stdout);
    assert_eq!(diags["method"], "textDocument/publishDiagnostics");
    assert_eq!(diags["params"]["diagnostics"][0]["message"], "Unknown name 'prnt'");

    send(&mut stdin, json!({ "jsonrpc": "2.0", "id": 2, "method": "textDocument/hover", "params": {
        "textDocument": { "uri": uri }, "position": { "line": 1, "character": 5 } } }));
    let hover = receive(&mut stdout);
    assert_eq!(hover["id"], 2);
    assert_eq!(hover["result"]["contents"]["value"], "```clearcode\nlet s\n```");

    send(&mut stdin, json!({ "jsonrpc": "2.0", "id": 3, "method": "shutdown" }));
    assert_eq!(receive(&mut stdout)["id"], 3);
    send(&mut stdin, json!({ "jsonrpc": "2.0", "method": "exit" }));
    assert_eq!(child.wait().unwrap().code(), Some(0));
}

#[test]
fn exit_without_shutdown_is_an_error() {
    let mut child = Command::new(env!("CARGO_BIN_EXE_clearcode-lsp"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    send(&mut stdin, json!({ "jsonrpc": "2.0", "method": "exit" }));
    assert_eq!(child.wait().unwrap().code(), Some(1));
}
