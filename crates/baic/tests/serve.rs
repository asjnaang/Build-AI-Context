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
        let reply = self.reply();
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "{method} took {:?}",
            started.elapsed()
        );
        assert_eq!(reply["id"], json!(id));
        reply
    }

    fn send(&mut self, message: Value) {
        write_message(&mut self.stdin, &message).unwrap();
    }

    /// The next reply, past any progress notifications.
    fn reply(&mut self) -> Value {
        loop {
            let message = read_message(&mut self.stdout).unwrap().expect("a reply");
            if message.get("id").is_some() {
                return message;
            }
        }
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
    // b.ts keeps its check, but a hidden file is not counted or exported.
    assert_eq!(searched["result"]["checked"], json!(1));
    // Opening again with keepSelection keeps the search and the check on the large file.
    let kept = server.request(
        20,
        "session/open",
        json!({"root": root, "excludePaths": "modules", "transport": "tar-gz", "keepSelection": true}),
    );
    assert_eq!(kept["result"]["visible"], json!(1));
    let all = server.request(21, "session/setSearch", json!({"root": root, "text": ""}));
    assert_eq!(all["result"]["checked"], json!(2), "{all}");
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

fn start_session(root: &std::path::Path, max_file_lines: u32) -> (Server, String) {
    let root = root.to_string_lossy().into_owned();
    let mut server = Server::start();
    server.request(
        1,
        "initialize",
        json!({"protocol": PROTOCOL_VERSION, "client": "test 0"}),
    );
    let opened = server.request(
        2,
        "session/open",
        json!({"root": root, "includeSecretFiles": true, "transport": "tar-gz"}),
    );
    assert!(opened["result"]["total"].as_u64().unwrap() > 0, "{opened}");
    server.request(
        3,
        "session/setFilters",
        json!({"root": root, "maxFileLines": max_file_lines}),
    );
    (server, root)
}

#[test]
fn export_writes_the_visible_checked_files_and_restore_rebuilds_them() {
    let dir = tempfile::tempdir().unwrap();
    let ws = dir.path().join("ws");
    std::fs::create_dir_all(ws.join("src/deep")).unwrap();
    std::fs::write(ws.join(".gitignore"), "x\n").unwrap();
    std::fs::write(ws.join("src/a.py"), "a = 1\n").unwrap();
    std::fs::write(ws.join("src/deep/b.py"), "b = 1\n").unwrap();
    std::fs::write(ws.join("notes.md"), "# n\n").unwrap();
    std::fs::write(ws.join("google-services.json"), "{}\n").unwrap();
    let (mut server, root) = start_session(&ws, 100);

    let counts = server.request(
        4,
        "session/setSearch",
        json!({"root": root, "text": "src/"}),
    );
    assert_eq!(counts["result"]["checked"], json!(2), "{counts}");
    let out = dir.path().join("out").to_string_lossy().into_owned();
    let export = server.request(
        5,
        "session/export",
        json!({"root": root, "outputDir": out, "transport": "tar-gz", "graph": "txt"}),
    );
    let result = &export["result"];
    assert_eq!(result["filesExported"], json!(2), "{export}");
    assert_eq!(result["graphPaths"].as_array().unwrap().len(), 1);
    // updateGitignore was not asked for.
    let ignore = std::fs::read_to_string(ws.join(".gitignore")).unwrap();
    assert_eq!(ignore, "x\n");

    let dest = dir.path().join("restored");
    let restored = server.request(6, "restore", json!({"path": out, "dest": dest}));
    assert_eq!(restored["result"]["restoredCount"], json!(2), "{restored}");
    assert!(dest.join("src/deep/b.py").is_file() && !dest.join("notes.md").exists());

    // Secret-like files in the catalog stay out unless the export asks for them.
    server.request(7, "session/setSearch", json!({"root": root, "text": ""}));
    for (id, include, files) in [(8, false, 3), (9, true, 4)] {
        let export = server.request(
            id,
            "session/export",
            json!({"root": root, "transport": "text", "includeSecretFiles": include, "graph": "txt",
                "outputDir": dir.path().join(format!("secret-{include}"))}),
        );
        assert_eq!(export["result"]["filesExported"], json!(files), "{export}");
        let folder = export["result"]["outputDir"].as_str().unwrap();
        let named = std::fs::read_dir(folder).unwrap().any(|entry| {
            let text = std::fs::read_to_string(entry.unwrap().path()).unwrap();
            text.contains("google-services.json")
        });
        assert_eq!(named, include);
    }
    let tree = server.request(10, "session/writeTree", json!({"root": root}));
    let path = tree["result"]["paths"][0].as_str().unwrap();
    assert!(std::fs::read_to_string(path).unwrap().contains("deep/b.py"));
}

#[test]
fn rows_show_the_folder_tree_in_windows() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("src/deep")).unwrap();
    std::fs::create_dir_all(dir.path().join("src-gen")).unwrap();
    for file in ["src/a.py", "src/deep/b.py", "src-gen/c.py", "z.py"] {
        std::fs::write(dir.path().join(file), "x\n").unwrap();
    }
    let (mut server, root) = start_session(dir.path(), 0);
    let mut id = 10;
    let mut rows = |params: Value| -> (u64, Vec<String>) {
        id += 1;
        let mut params = params;
        params["root"] = json!(root);
        let reply = server.request(id, "session/rows", params);
        let lines = reply["result"]["rows"].as_array().unwrap();
        let text = |row: &Value| {
            let mark = match (row["folder"] == true, row["open"] == true) {
                (true, true) => "-",
                (true, false) => "+",
                _ => "",
            };
            let indent = " ".repeat(row["depth"].as_u64().unwrap() as usize);
            format!("{indent}{mark}{}", row["name"].as_str().unwrap())
        };
        (
            reply["result"]["total"].as_u64().unwrap(),
            lines.iter().map(text).collect(),
        )
    };
    let all = |list: &[&str]| list.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    // Top-level folders start open, deeper ones closed.
    assert_eq!(
        rows(json!({"limit": 50})),
        (
            6,
            all(&["-src-gen", " c.py", "-src", " a.py", " +deep", "z.py"])
        )
    );
    assert_eq!(
        rows(json!({"limit": 50, "toggled": ["src/deep", "src-gen"]})),
        (
            6,
            all(&["+src-gen", "-src", " a.py", " -deep", "  b.py", "z.py"])
        )
    );
    assert_eq!(
        rows(json!({"offset": 2, "limit": 2})),
        (6, all(&["-src", " a.py"]))
    );
}

#[test]
fn cancel_and_ping_work_while_an_export_runs() {
    let dir = tempfile::tempdir().unwrap();
    let ws = dir.path().join("ws");
    std::fs::create_dir(&ws).unwrap();
    for index in 0..12u64 {
        let mut state = index + 1;
        let body: String = (0..200_000)
            .map(|_| {
                state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
                format!("{:x}\n", state >> 40)
            })
            .collect();
        std::fs::write(ws.join(format!("f{index}.txt")), body).unwrap();
    }
    let (mut server, root) = start_session(&ws, 0);
    let export = |id: u64, name: &str| {
        let out = dir.path().join(name);
        json!({"jsonrpc": "2.0", "id": id, "method": "session/export",
            "params": {"root": root, "outputDir": out, "transport": "tar-gz"}})
    };
    server.send(export(10, "first"));
    server.send(export(11, "second"));
    server.send(json!({"jsonrpc": "2.0", "method": "$/cancelRequest", "params": {"id": 11}}));
    server.send(json!({"jsonrpc": "2.0", "id": 12, "method": "ping"}));
    assert_eq!(server.reply()["id"], json!(12), "ping waits for no export");
    let first = server.reply();
    assert_eq!(first["result"]["filesExported"], json!(12), "{first}");
    let second = server.reply();
    assert_eq!(second["error"]["code"], json!(error_code::REQUEST_CANCELED));
    assert!(!dir.path().join("second").exists());

    // Canceled part way: nothing is left behind.
    server.send(export(13, "third"));
    let started = read_message(&mut server.stdout).unwrap().unwrap();
    assert_eq!(started["method"], json!("$/progress"));
    server.send(json!({"jsonrpc": "2.0", "method": "$/cancelRequest", "params": {"id": 13}}));
    let third = server.reply();
    assert_eq!(third["error"]["code"], json!(error_code::REQUEST_CANCELED));
    assert!(!dir.path().join("third").exists());
}
