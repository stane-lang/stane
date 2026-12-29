//! A stdio Language Server Protocol companion. Stdout is reserved for frames.
#![forbid(unsafe_code)]
mod files;
mod server;

use serde_json::{json, Value};
use std::io::{self, BufRead, ErrorKind, Read, Write};
use std::process::ExitCode;

fn frame(input: &mut impl BufRead) -> io::Result<Option<Vec<u8>>> {
    let bad = || io::Error::new(ErrorKind::InvalidData, "invalid LSP frame");
    if input.fill_buf()?.is_empty() {
        return Ok(None);
    }
    let mut headers = input.take(8192);
    let mut length = None;
    loop {
        let mut line = String::new();
        headers.read_line(&mut line)?;
        let line = line.strip_suffix("\r\n").ok_or_else(bad)?;
        if line.is_empty() {
            break;
        }
        let (key, value) = line.split_once(':').ok_or_else(bad)?;
        if key.eq_ignore_ascii_case("Content-Length") {
            let size = value.trim().parse::<usize>().map_err(|_| bad())?;
            if size == 0 || size > 512 * 1024 || length.replace(size).is_some() {
                return Err(bad());
            }
        }
    }
    let mut body = vec![0; length.ok_or_else(bad)?];
    input.read_exact(&mut body)?;
    Ok(Some(body))
}

fn error(id: &Value, code: i32, message: &str) -> Value {
    json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}})
}

fn run(mut input: impl BufRead, mut output: impl Write) -> io::Result<ExitCode> {
    let mut session = server::Session::default();
    while let Some(body) = frame(&mut input)? {
        let response = match serde_json::from_slice::<Value>(&body) {
            Err(_) => error(&Value::Null, -32700, "Parse error"),
            Ok(msg) if msg["jsonrpc"] != "2.0" || !msg["method"].is_string() => {
                error(&Value::Null, -32600, "Invalid request")
            }
            Ok(msg) if msg["method"] == "exit" && msg.get("id").is_none() => {
                return Ok(if session.shutdown {
                    ExitCode::SUCCESS
                } else {
                    ExitCode::FAILURE
                });
            }
            Ok(msg) => match session.handle(&msg) {
                Some(value) => value,
                None => continue,
            },
        };
        let body = serde_json::to_vec(&response)?;
        write!(output, "Content-Length: {}\r\n\r\n", body.len())?;
        output.write_all(&body)?;
        output.flush()?;
    }
    Ok(ExitCode::SUCCESS)
}

fn main() -> io::Result<ExitCode> {
    run(io::stdin().lock(), io::stdout().lock())
}

#[cfg(test)]
mod tests;
