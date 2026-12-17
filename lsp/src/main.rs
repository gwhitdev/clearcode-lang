//! `clearcode-lsp`: a Language Server Protocol server for ClearCode.
//!
//! It speaks JSON-RPC over stdin/stdout with `Content-Length` framing, on one
//! thread and without touching the filesystem (documents arrive in LSP
//! messages), so it can also be built for WebAssembly (WASI).

mod convert;
mod features;
mod server;
#[cfg(test)]
mod tests;

use std::io::{self, BufRead, BufReader, Write};

use server::Server;

fn main() {
    let stdin = io::stdin();
    let mut input = BufReader::new(stdin.lock());
    let stdout = io::stdout();
    let mut output = stdout.lock();
    let mut server = Server::default();

    loop {
        let body = match read_message(&mut input) {
            Ok(Some(body)) => body,
            Ok(None) => break, // the client closed stdin
            Err(e) => {
                eprintln!("clearcode-lsp: cannot read message: {e}");
                break;
            }
        };
        let outgoing = match serde_json::from_str(&body) {
            Ok(message) => server.handle(message),
            Err(e) => vec![server::parse_error(&e.to_string())],
        };
        for message in outgoing {
            if let Err(e) = write_message(&mut output, &message.to_string()) {
                eprintln!("clearcode-lsp: cannot write message: {e}");
                std::process::exit(1);
            }
        }
        if let Some(code) = server.exit_code() {
            std::process::exit(code);
        }
    }
    // stdin closed without `exit`: the client went away.
    std::process::exit(if server.shutdown_requested() { 0 } else { 1 });
}

/// The largest message accepted. A client that announces more is broken; the
/// server stops instead of allocating without limit.
const MAX_MESSAGE_BYTES: usize = 64 * 1024 * 1024;

/// Read one message: headers, a blank line, then `Content-Length` bytes.
/// Returns `None` at the end of the input.
fn read_message(input: &mut impl BufRead) -> io::Result<Option<String>> {
    let mut length: Option<usize> = None;
    loop {
        let mut line = String::new();
        if input.read_line(&mut line)? == 0 {
            return Ok(None);
        }
        let line = line.trim_end();
        if line.is_empty() {
            if length.is_some() {
                break;
            }
            continue; // tolerate blank lines between messages
        }
        if let Some((name, value)) = line.split_once(':') {
            if name.eq_ignore_ascii_case("Content-Length") {
                length = Some(value.trim().parse().map_err(|_| {
                    io::Error::new(io::ErrorKind::InvalidData, format!("bad Content-Length: {value}"))
                })?);
            }
        }
    }
    let length = length.unwrap_or(0);
    if length > MAX_MESSAGE_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("message of {length} bytes is larger than {MAX_MESSAGE_BYTES}"),
        ));
    }
    let mut body = vec![0; length];
    input.read_exact(&mut body)?;
    String::from_utf8(body)
        .map(Some)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}

fn write_message(output: &mut impl Write, body: &str) -> io::Result<()> {
    write!(output, "Content-Length: {}\r\n\r\n{body}", body.len())?;
    output.flush()
}
