//! Drives a real `baic serve` process over stdio, the way a plugin will.

use baic_core::protocol::{error_code, PROTOCOL_VERSION};
use baic_core::rpc::{read_message, write_message};
use serde_json::{json, Value};
use std::io::BufReader;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::time::{Duration, Instant};

struct Server {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
}

impl Server {
    fn start() -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_baic"))
            .arg("serve")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("baic starts");
        let stdin = child.stdin.take().unwrap();
        let stdout = BufReader::new(child.stdout.take().unwrap());
        Server {
            child,
            stdin,
            stdout,
        }
    }

    fn request(&mut self, id: u64, method: &str, params: Value) -> Value {
        let started = Instant::now();
        write_message(
            &mut self.stdin,
            &json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}),
        )
        .unwrap();
        let reply = read_message(&mut self.stdout).unwrap().expect("a reply");
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "{method} took {:?}",
            started.elapsed()
        );
        assert_eq!(reply["id"], json!(id));
        reply
    }

    fn notify(&mut self, method: &str) {
        write_message(
            &mut self.stdin,
            &json!({"jsonrpc": "2.0", "method": method}),
        )
        .unwrap();
    }

    fn wait(mut self) -> i32 {
        drop(self.stdin);
        self.child.wait().unwrap().code().unwrap_or(-1)
    }
}

#[test]
fn handshake_ping_and_clean_exit() {
    let mut server = Server::start();
    let init = server.request(
        1,
        "initialize",
        json!({"protocol": PROTOCOL_VERSION, "client": "test 0"}),
    );
    assert_eq!(init["result"]["protocol"], json!(PROTOCOL_VERSION));
    assert_eq!(init["result"]["engine"], json!(baic_core::ENGINE_VERSION));
    assert!(init["result"]["capabilities"]
        .as_array()
        .unwrap()
        .contains(&json!("ping")));
    assert_eq!(
        server.request(2, "ping", json!({}))["result"]["engine"],
        json!(baic_core::ENGINE_VERSION)
    );
    assert_eq!(
        server.request(3, "shutdown", Value::Null)["result"],
        Value::Null
    );
    server.notify("exit");
    assert_eq!(server.wait(), 0);
}

#[test]
fn wrong_protocol_version_is_refused() {
    let mut server = Server::start();
    let reply = server.request(
        1,
        "initialize",
        json!({"protocol": PROTOCOL_VERSION + 1, "client": "old 0"}),
    );
    assert_eq!(reply["error"]["code"], json!(error_code::PROTOCOL_MISMATCH));
    assert!(reply["error"]["message"]
        .as_str()
        .unwrap()
        .contains("versions differ"));
    // Still not initialized after a refusal.
    assert_eq!(
        server.request(2, "ping", json!({}))["error"]["code"],
        json!(error_code::SERVER_NOT_INITIALIZED)
    );
}

#[test]
fn requests_before_initialize_and_unknown_methods_are_errors() {
    let mut server = Server::start();
    assert_eq!(
        server.request(1, "ping", json!({}))["error"]["code"],
        json!(error_code::SERVER_NOT_INITIALIZED)
    );
    server.request(
        2,
        "initialize",
        json!({"protocol": PROTOCOL_VERSION, "client": "test 0"}),
    );
    assert_eq!(
        server.request(3, "export", json!({}))["error"]["code"],
        json!(error_code::METHOD_NOT_FOUND)
    );
}

#[test]
fn exit_without_shutdown_and_closed_stdin_exit_non_zero() {
    let mut server = Server::start();
    server.notify("exit");
    assert_eq!(server.wait(), 1);
    assert_eq!(Server::start().wait(), 1);
}

#[test]
fn version_matches_the_engine() {
    let out = Command::new(env!("CARGO_BIN_EXE_baic"))
        .arg("--version")
        .output()
        .unwrap();
    assert_eq!(
        String::from_utf8(out.stdout).unwrap().trim(),
        format!("build-ai-context {}", baic_core::ENGINE_VERSION)
    );
}
