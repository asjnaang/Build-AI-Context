//! JSON-RPC 2.0 framing with `Content-Length` headers (the LSP base protocol) over any byte streams.

use serde_json::{json, Value};
use std::io::{self, BufRead, Read, Write};

/// Larger messages are refused: no client request comes near this, and the length is read before the body.
const MAX_MESSAGE_BYTES: usize = 64 * 1024 * 1024;
const MAX_HEADER_BYTES: u64 = 8 * 1024;

/// Reads one message. Returns `Ok(None)` at end of input.
pub fn read_message(reader: &mut impl BufRead) -> io::Result<Option<Value>> {
    let mut length: Option<usize> = None;
    let mut seen_header = false;
    let mut line = String::new();
    loop {
        line.clear();
        if reader
            .by_ref()
            .take(MAX_HEADER_BYTES)
            .read_line(&mut line)?
            == 0
        {
            return Ok(None);
        }
        let header = line.trim_end_matches(['\r', '\n']);
        if header.is_empty() {
            if seen_header {
                break;
            }
            continue;
        }
        seen_header = true;
        if let Some((name, value)) = header.split_once(':') {
            if name.trim().eq_ignore_ascii_case("content-length") {
                length = value.trim().parse().ok();
            }
        }
    }
    let length = length
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "missing Content-Length"))?;
    if length > MAX_MESSAGE_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "message is too large",
        ));
    }
    let mut body = vec![0u8; length];
    reader.read_exact(&mut body)?;
    serde_json::from_slice(&body)
        .map(Some)
        .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))
}

/// Writes one message and flushes it.
pub fn write_message(writer: &mut impl Write, message: &Value) -> io::Result<()> {
    let body = serde_json::to_vec(message)?;
    write!(writer, "Content-Length: {}\r\n\r\n", body.len())?;
    writer.write_all(&body)?;
    writer.flush()
}

pub fn response(id: &Value, result: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "result": result})
}

pub fn error(id: &Value, code: i32, message: &str) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}})
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn round_trips_messages_with_newlines_and_unicode() {
        let first = json!({"jsonrpc": "2.0", "id": 1, "params": {"path": "a\nb/ünï.md"}});
        let second = json!({"jsonrpc": "2.0", "method": "exit"});
        let mut buffer = Vec::new();
        write_message(&mut buffer, &first).unwrap();
        write_message(&mut buffer, &second).unwrap();
        let mut reader = Cursor::new(buffer);
        assert_eq!(read_message(&mut reader).unwrap(), Some(first));
        assert_eq!(read_message(&mut reader).unwrap(), Some(second));
        assert_eq!(read_message(&mut reader).unwrap(), None);
    }

    #[test]
    fn refuses_an_oversized_message_before_allocating_it() {
        let header = format!("Content-Length: {}\r\n\r\n", u64::MAX);
        let error = read_message(&mut Cursor::new(header.into_bytes())).unwrap_err();
        assert_eq!(error.to_string(), "message is too large");
    }

    #[test]
    fn rejects_a_message_without_length() {
        let mut reader = Cursor::new(b"Content-Type: x\r\n\r\n{}".to_vec());
        assert!(read_message(&mut reader).is_err());
    }
}
