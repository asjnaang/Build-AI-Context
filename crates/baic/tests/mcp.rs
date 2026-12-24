//! Drives a real `baic mcp` process over stdio, as a coding agent's client does.

use serde_json::{json, Value};
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};
use tempfile::TempDir;

struct Server {
    child: Child,
    stdin: Option<ChildStdin>,
    lines: Receiver<String>,
}

impl Server {
    fn start(folders: &[&Path]) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_baic"))
            .arg("mcp")
            .args(folders)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .expect("baic starts");
        let stdin = child.stdin.take();
        let stdout = BufReader::new(child.stdout.take().unwrap());
        let (send, lines) = mpsc::channel();
        std::thread::spawn(move || {
            for line in stdout.lines() {
                if send.send(line.unwrap()).is_err() {
                    break;
                }
            }
        });
        Server {
            child,
            stdin,
            lines,
        }
    }

    fn send(&mut self, message: Value) {
        writeln!(self.stdin.as_mut().unwrap(), "{message}").unwrap();
    }

    /// Every line on stdout must be one protocol message.
    fn reply(&mut self) -> Value {
        let line = self
            .lines
            .recv_timeout(Duration::from_secs(20))
            .expect("a reply");
        let message: Value = serde_json::from_str(&line).expect("stdout carries only messages");
        assert_eq!(message["jsonrpc"], "2.0");
        message
    }

    /// The handshake of 2025-11-25 and older.
    fn handshake(&mut self) -> Value {
        self.send(
            json!({"jsonrpc": "2.0", "id": 0, "method": "initialize", "params": {
            "protocolVersion": "2025-06-18", "capabilities": {},
            "clientInfo": {"name": "test", "version": "0"}}}),
        );
        let reply = self.reply();
        self.send(json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
        reply
    }

    fn call(&mut self, id: u64, tool: &str, arguments: Value) -> Value {
        self.send(json!({"jsonrpc": "2.0", "id": id, "method": "tools/call",
            "params": {"name": tool, "arguments": arguments}}));
        let reply = self.reply();
        assert_eq!(reply["id"], json!(id));
        reply
    }

    fn end(mut self) -> i32 {
        drop(self.stdin.take());
        let started = Instant::now();
        loop {
            if let Some(status) = self.child.try_wait().unwrap() {
                return status.code().unwrap_or(-1);
            }
            // The MCP library lets a running call finish for up to 5 seconds after the client is gone.
            assert!(started.elapsed() < Duration::from_secs(10), "still running");
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

fn project() -> TempDir {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir(dir.path().join("src")).unwrap();
    fs::write(
        dir.path().join("src/login.py"),
        "def login():\n    return 1\n",
    )
    .unwrap();
    fs::write(
        dir.path().join("src/app.py"),
        "import login\n\nclass App:\n    pass\n",
    )
    .unwrap();
    fs::write(dir.path().join(".env"), "PASSWORD=x\n").unwrap();
    dir
}

fn text(reply: &Value) -> &str {
    reply["result"]["content"][0]["text"]
        .as_str()
        .expect("text")
}

#[test]
fn a_client_with_the_handshake_reads_a_project() {
    let dir = project();
    let mut server = Server::start(&[dir.path()]);
    let init = server.handshake();
    assert_eq!(init["result"]["protocolVersion"], "2025-06-18");
    assert_eq!(init["result"]["serverInfo"]["name"], "baic");
    assert!(init["result"]["instructions"]
        .as_str()
        .unwrap()
        .contains("project_map"));

    server.send(json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"}));
    let tools = server.reply();
    let tools = tools["result"]["tools"].as_array().unwrap();
    let names: Vec<&str> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["get_context", "project_map"]);
    for tool in tools {
        assert_eq!(tool["annotations"]["readOnlyHint"], true);
        assert!(tool["inputSchema"].get("required").is_none());
    }

    let reply = server.call(
        2,
        "get_context",
        json!({"keywords": ["LOGIN"], "max_tokens": 900}),
    );
    assert_ne!(reply["result"]["isError"], true);
    assert!(text(&reply).contains("=== file src/login.py, 2 lines, complete\ndef login():"));
    let reply = server.call(3, "project_map", json!({}));
    assert!(text(&reply).contains("=== outline src/app.py\nclass App @3"));
    assert!(!text(&reply).contains("return 1") && !text(&reply).contains("PASSWORD"));

    // What the agent can fix comes back as a tool error it can read.
    for (id, arguments, wants) in [
        (4, json!({"max_tokens": 5}), "between 500 and 200000"),
        (5, json!({"paths": ["../"]}), "outside the project"),
        (6, json!({"project": "/"}), "Set project to one of"),
    ] {
        let reply = server.call(id, "get_context", arguments);
        assert_eq!(reply["result"]["isError"], true);
        assert!(text(&reply).contains(wants), "{reply}");
    }
    for (id, tool, arguments) in [
        (7, "nothing", json!({})),
        (8, "get_context", json!({"path": "src"})),
        (9, "get_context", json!({"paths": {"src": true}})),
    ] {
        let reply = server.call(id, tool, arguments);
        let failed = reply.get("error").is_some() || reply["result"]["isError"] == true;
        assert!(failed, "{reply}");
    }
    assert!(text(&server.call(10, "project_map", json!({}))).contains("2 of 2 files"));
    assert_eq!(server.end(), 0);
}

#[test]
fn a_client_without_the_handshake_reads_a_project() {
    let dir = project();
    let mut server = Server::start(&[dir.path()]);
    let meta = json!({"io.modelcontextprotocol/protocolVersion": "2026-07-28",
        "io.modelcontextprotocol/clientInfo": {"name": "test", "version": "0"},
        "io.modelcontextprotocol/clientCapabilities": {}});
    server.send(json!({"jsonrpc": "2.0", "id": "d", "method": "server/discover", "params": {"_meta": meta}}));
    let found = server.reply();
    let versions = found["result"]["supportedVersions"].as_array().unwrap();
    assert!(versions.contains(&json!("2026-07-28")) && versions.contains(&json!("2025-11-25")));
    server.send(
        json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {
        "_meta": meta, "name": "get_context", "arguments": {"paths": ["src/login.py"]}}}),
    );
    let reply = server.reply();
    assert_eq!(reply["result"]["resultType"], "complete");
    assert!(text(&reply).contains("1 complete"));
    assert_eq!(server.end(), 0);
}

#[test]
fn several_projects_need_a_choice() {
    let (one, two) = (project(), project());
    fs::write(two.path().join("only_two.md"), "second\n").unwrap();
    let mut server = Server::start(&[one.path(), two.path()]);
    server.handshake();
    let reply = server.call(1, "project_map", json!({}));
    assert_eq!(reply["result"]["isError"], true);
    let reply = server.call(2, "project_map", json!({"project": two.path()}));
    assert!(text(&reply).contains("only_two.md"));
    assert_eq!(server.end(), 0);
}

/// The temporary folder is the caller's own spelling of it: a short name on Windows, a linked path on macOS.
#[test]
fn an_absolute_path_is_found_however_the_client_spells_it() {
    let dir = project();
    let mut server = Server::start(&[dir.path()]);
    server.handshake();
    let file = dir.path().join("src").join("login.py");
    let reply = server.call(1, "get_context", json!({"paths": [file]}));
    assert!(text(&reply).contains("def login()"), "{reply}");
    assert!(!text(&reply).contains("class App"), "{reply}");
    assert_eq!(server.end(), 0);
}

/// Clients send `null` for what is not set, one text for a list, a list as JSON text, or 5000.0 for 5000.
#[test]
fn arguments_as_real_clients_send_them() {
    let dir = project();
    let mut server = Server::start(&[dir.path()]);
    server.handshake();
    let name = dir.path().file_name().unwrap().to_str().unwrap();
    for (id, arguments) in [
        json!({"paths": "src/login.py"}),
        json!({"paths": "[\"src/login.py\"]"}),
        json!({"paths": ["src/login.py"], "keywords": null, "max_tokens": null, "exclude_paths": null,
            "include_formats": null, "redact": null, "project": null}),
        json!({"paths": ["src/login.py"], "max_tokens": 5000.0, "project": ""}),
        json!({"paths": ["src/login.py"], "max_tokens": "5000", "project": name}),
    ]
    .into_iter()
    .enumerate()
    {
        let reply = server.call(id as u64 + 1, "get_context", arguments.clone());
        assert_eq!(reply["result"]["isError"], json!(false), "{arguments}: {reply}");
        assert!(text(&reply).contains("1 complete"), "{arguments}: {reply}");
    }
    for (id, arguments, why) in [
        (20, json!({"max_tokens": -1}), "max_tokens must be"),
        (21, json!({"max_tokens": 99.5}), "max_tokens must be"),
        (22, json!({"paths": [1]}), "list of texts"),
    ] {
        let reply = server.call(id, "get_context", arguments);
        assert_eq!(reply["result"]["isError"], json!(true));
        assert!(text(&reply).contains(why), "{reply}");
    }
    server.end();
}

/// Some clients refuse a schema with a number format or a list of types.
#[test]
fn the_tool_schemas_are_plain() {
    let dir = project();
    let mut server = Server::start(&[dir.path()]);
    server.handshake();
    server.send(json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"}));
    let reply = server.reply();
    for tool in reply["result"]["tools"].as_array().unwrap() {
        assert_eq!(tool["_meta"]["anthropic/maxResultSizeChars"], 500_000);
        for (name, value) in tool["inputSchema"]["properties"].as_object().unwrap() {
            assert!(value["type"].is_string(), "{name}: {value}");
            assert!(value.get("format").is_none(), "{name}: {value}");
        }
    }
    server.end();
}

#[test]
fn a_canceled_call_and_a_closed_client_end_the_work() {
    let dir = tempfile::tempdir().unwrap();
    for i in 0..3_000 {
        let body = format!("def f{i}():\n    return {i}\n").repeat(150);
        fs::write(dir.path().join(format!("m{i}.py")), body).unwrap();
    }
    let mut server = Server::start(&[dir.path()]);
    server.handshake();
    let started = Instant::now();
    server.call(10, "project_map", json!({}));
    let whole = started.elapsed();
    server.send(json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": {"name": "project_map", "arguments": {}}}));
    std::thread::sleep(whole / 10);
    server.send(
        json!({"jsonrpc": "2.0", "method": "notifications/cancelled", "params": {"requestId": 1}}),
    );
    // One call runs at a time, so a request that is refused at once shows how long the canceled one held on.
    let started = Instant::now();
    let refused = server.call(11, "get_context", json!({"max_tokens": 5}));
    assert!(text(&refused).contains("between 500"));
    assert!(
        started.elapsed() < whole / 2,
        "{:?} of {whole:?}",
        started.elapsed()
    );
    // Nothing more is said about the canceled call, and the next one works.
    let reply = server.call(2, "get_context", json!({"paths": ["m1.py"]}));
    assert!(text(&reply).contains("def f1()"));
    server.send(json!({"jsonrpc": "2.0", "id": 3, "method": "tools/call",
        "params": {"name": "project_map", "arguments": {}}}));
    assert_eq!(server.end(), 0);
}

#[test]
fn bad_folders_stop_the_start() {
    let run = |args: &[&str], cwd: &Path| {
        let out = Command::new(env!("CARGO_BIN_EXE_baic"))
            .arg("mcp")
            .args(args)
            .current_dir(cwd)
            .stdin(Stdio::null())
            .output()
            .unwrap();
        assert!(out.stdout.is_empty() || args.contains(&"--help"));
        out.status.code().unwrap()
    };
    let dir = project();
    assert_eq!(run(&["no-such-folder"], dir.path()), 2);
    assert_eq!(run(&["--port", "1"], dir.path()), 2);
    assert_eq!(run(&["--help"], dir.path()), 0);
    let top = dir.path().ancestors().last().unwrap();
    assert_eq!(run(&[], top), 2);
}
