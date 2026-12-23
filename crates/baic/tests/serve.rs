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

#[test]
fn session_methods_hold_the_selection() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("src")).unwrap();
    std::fs::create_dir_all(dir.path().join("modules/m")).unwrap();
    std::fs::write(dir.path().join("src/a.py"), "a = 1\n").unwrap();
    std::fs::write(dir.path().join("src/b.ts"), "b\n".repeat(30)).unwrap();
    std::fs::write(dir.path().join("modules/m/c.py"), "c\n").unwrap();
    let root = dir.path().to_string_lossy().into_owned();
    let mut server = Server::start();
    server.request(
        1,
        "initialize",
        json!({"protocol": PROTOCOL_VERSION, "client": "test 0"}),
    );
    let missing = server.request(2, "session/page", json!({"root": root, "limit": 10}));
    assert_eq!(missing["error"]["code"], json!(error_code::NO_SESSION));
    let opened = server.request(
        3,
        "session/open",
        json!({"root": root, "excludePaths": "modules", "transport": "text"}),
    );
    assert_eq!(opened["result"]["total"], json!(2), "{opened}");
    let filtered = server.request(
        4,
        "session/setFilters",
        json!({"root": root, "maxFileLines": 20}),
    );
    assert_eq!(filtered["result"]["checked"], json!(1));
    assert_eq!(filtered["result"]["oversized"], json!(1));
    server.request(
        5,
        "session/toggleFile",
        json!({"root": root, "relPath": "src/b.ts", "checked": true}),
    );
    let searched = server.request(
        6,
        "session/setSearch",
        json!({"root": root, "text": "a.py"}),
    );
    assert_eq!(searched["result"]["visible"], json!(1));
    assert_eq!(searched["result"]["checked"], json!(2));
    let page = server.request(
        7,
        "session/page",
        json!({"root": root, "offset": 0, "limit": 100}),
    );
    assert_eq!(page["result"]["rows"][0]["relPath"], json!("src/a.py"));
    let refused = server.request(
        8,
        "session/setFilters",
        json!({"root": root, "categories": ["cobol"]}),
    );
    assert_eq!(refused["error"]["code"], json!(error_code::REQUEST_FAILED));
    let bad = server.request(
        9,
        "session/toggleFile",
        json!({"root": root, "checked": "yes"}),
    );
    assert_eq!(bad["error"]["code"], json!(error_code::INVALID_PARAMS));
    server.request(10, "shutdown", Value::Null);
    server.notify("exit");
    assert_eq!(server.wait(), 0);
}
