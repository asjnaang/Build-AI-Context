//! The `baic serve` loop. stdout carries protocol messages only; diagnostics go to stderr.

use baic_core::cancel::{Cancel, CANCELED};
use baic_core::pipeline::Reporter;
use baic_core::protocol::{
    error_code, AddPathsParams, ArtifactParams, CheckedParams, ExportParams, FilterParams,
    FormatParams, InitializeParams, InitializeResult, OpenParams, PageParams, PingResult,
    ProgressParams, RestoreParams, RestoreResult, RowsParams, SearchParams, ToggleParams,
    CAPABILITIES, PROTOCOL_VERSION,
};
use baic_core::restore::restore_export;
use baic_core::rpc::{error, read_message, response, write_message};
use baic_core::session::Session;
use baic_core::ENGINE_VERSION;
use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{self, BufReader};
use std::panic::{self, AssertUnwindSafe};
use std::path::Path;
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex, MutexGuard, PoisonError};

type Output = Arc<Mutex<io::Stdout>>;
type Running = Arc<Mutex<HashMap<String, Cancel>>>;

/// Requests run one at a time in this order, on their own thread.
enum Work {
    Request {
        id: Value,
        method: String,
        params: Option<Value>,
        cancel: Cancel,
    },
    Exit,
}

fn send(output: &Output, message: &Value) -> io::Result<()> {
    write_message(&mut *lock(output), message)
}

/// A panic is caught per request, so a poisoned lock still guards valid data.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// This thread reads messages. It answers `ping` and handles `$/cancelRequest` itself, so both work while
/// a scan or an export runs.
pub fn run() -> ExitCode {
    let output: Output = Arc::new(Mutex::new(io::stdout()));
    let running: Running = Default::default();
    let initialized = Arc::new(AtomicBool::new(false));
    let (work, queue) = mpsc::channel();
    let worker = {
        let (output, running, initialized) = (output.clone(), running.clone(), initialized.clone());
        std::thread::spawn(move || run_worker(queue, &output, &running, &initialized))
    };
    let mut reader = BufReader::new(io::stdin().lock());
    loop {
        let message = match read_message(&mut reader) {
            Ok(Some(message)) => message,
            Ok(None) => break,
            Err(err) => {
                eprintln!("baic serve: unreadable message: {err}");
                let reply = error(&Value::Null, error_code::PARSE_ERROR, &err.to_string());
                if send(&output, &reply).is_err() {
                    break;
                }
                continue;
            }
        };
        let method = message
            .get("method")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if method == "exit" {
            break;
        }
        if method == "$/cancelRequest" {
            let id = message.pointer("/params/id").unwrap_or(&Value::Null);
            if let Some(cancel) = lock(&running).get(&id.to_string()) {
                cancel.cancel();
            }
            continue;
        }
        let Some(id) = message.get("id").cloned() else {
            continue; // unknown notifications are ignored
        };
        if method == "ping" && initialized.load(Ordering::SeqCst) {
            let result = PingResult {
                engine: ENGINE_VERSION.to_string(),
            };
            if send(&output, &response(&id, to_json(result))).is_err() {
                break;
            }
            continue;
        }
        let cancel = Cancel::new();
        lock(&running).insert(id.to_string(), cancel.clone());
        let request = Work::Request {
            method: method.to_string(),
            params: message.get("params").cloned(),
            id,
            cancel,
        };
        if work.send(request).is_err() {
            break;
        }
    }
    // The client is gone or leaving: stop what still runs, then report whether it said goodbye.
    for cancel in lock(&running).values() {
        cancel.cancel();
    }
    let _ = work.send(Work::Exit);
    match worker.join() {
        Ok(true) => ExitCode::SUCCESS,
        _ => ExitCode::from(1),
    }
}

/// Runs the requests; true when the client sent `shutdown`.
fn run_worker(
    queue: mpsc::Receiver<Work>,
    output: &Output,
    running: &Running,
    ready: &AtomicBool,
) -> bool {
    let mut initialized = false;
    let mut shutdown = false;
    let mut sessions: HashMap<String, Session> = HashMap::new();
    while let Ok(Work::Request {
        id,
        method,
        params,
        cancel,
    }) = queue.recv()
    {
        let mut progress = Progress { id: &id, output };
        let reply = panic::catch_unwind(AssertUnwindSafe(|| {
            handle(
                &method,
                params.as_ref(),
                &id,
                &mut initialized,
                &mut shutdown,
                &mut sessions,
                &cancel,
                &mut progress,
            )
        }))
        .unwrap_or_else(|_| {
            // The message and place are on stderr. A session may be half changed, so start afresh.
            sessions.clear();
            let text = format!("the engine failed on {method}; refresh the catalog and try again");
            error(&id, error_code::INTERNAL_ERROR, &text)
        });
        ready.store(initialized, Ordering::SeqCst);
        lock(running).remove(&id.to_string());
        if let Err(err) = send(output, &reply) {
            eprintln!("baic serve: cannot write: {err}");
            return false;
        }
    }
    shutdown
}

/// Sends each stage of a request as a `$/progress` notification.
struct Progress<'a> {
    id: &'a Value,
    output: &'a Output,
}

impl Reporter for Progress<'_> {
    fn begin(&mut self, label: &str) {
        let params = ProgressParams {
            id: self.id.as_u64().unwrap_or(0) as u32,
            message: label.to_string(),
        };
        let _ = send(
            self.output,
            &json!({"jsonrpc": "2.0", "method": "$/progress", "params": params}),
        );
    }
}

fn to_json(value: impl Serialize) -> Value {
    serde_json::to_value(value).expect("protocol types serialize")
}

/// The reply code for a failed request.
fn failure(message: String) -> (i32, String) {
    if message == CANCELED {
        (error_code::REQUEST_CANCELED, message)
    } else {
        (error_code::REQUEST_FAILED, message)
    }
}

#[allow(clippy::too_many_arguments)]
fn handle(
    method: &str,
    params: Option<&Value>,
    id: &Value,
    initialized: &mut bool,
    shutdown: &mut bool,
    sessions: &mut HashMap<String, Session>,
    cancel: &Cancel,
    progress: &mut Progress,
) -> Value {
    if method == "initialize" {
        let params: InitializeParams = match params.cloned().map(serde_json::from_value) {
            Some(Ok(params)) => params,
            _ => {
                return error(
                    id,
                    error_code::INVALID_PARAMS,
                    "initialize needs {protocol, client}",
                )
            }
        };
        if params.protocol != PROTOCOL_VERSION {
            return error(
                id,
                error_code::PROTOCOL_MISMATCH,
                &format!(
                    "plugin and engine versions differ: client protocol {}, engine {} speaks protocol {}",
                    params.protocol, ENGINE_VERSION, PROTOCOL_VERSION
                ),
            );
        }
        *initialized = true;
        let result = InitializeResult {
            protocol: PROTOCOL_VERSION,
            engine: ENGINE_VERSION.to_string(),
            capabilities: CAPABILITIES.iter().map(|name| name.to_string()).collect(),
        };
        return response(id, serde_json::to_value(result).expect("serializable"));
    }
    if !*initialized {
        return error(
            id,
            error_code::SERVER_NOT_INITIALIZED,
            "send initialize first",
        );
    }
    match method {
        "ping" => response(
            id,
            serde_json::to_value(PingResult {
                engine: ENGINE_VERSION.to_string(),
            })
            .expect("serializable"),
        ),
        "shutdown" => {
            *shutdown = true;
            response(id, Value::Null)
        }
        "restore" => {
            let p: RestoreParams = match parse(params) {
                Ok(p) => p,
                Err(message) => return error(id, error_code::INVALID_PARAMS, &message),
            };
            match restore_export(Path::new(&p.path), Some(Path::new(&p.dest)), p.force) {
                Ok((destination, count)) => response(
                    id,
                    to_json(RestoreResult {
                        destination: destination.to_string_lossy().into_owned(),
                        restored_count: count as u32,
                    }),
                ),
                Err(message) => error(id, error_code::REQUEST_FAILED, &message),
            }
        }
        method if method.starts_with("session/") => {
            session_method(method, params, id, sessions, cancel, progress)
        }
        _ => error(
            id,
            error_code::METHOD_NOT_FOUND,
            &format!("unknown method: {method}"),
        ),
    }
}

fn parse<T: DeserializeOwned>(params: Option<&Value>) -> Result<T, String> {
    serde_json::from_value(params.cloned().unwrap_or(Value::Null)).map_err(|e| e.to_string())
}

/// Session methods (D13): every one but `session/page` answers with the session counts.
fn session_method(
    method: &str,
    params: Option<&Value>,
    id: &Value,
    sessions: &mut HashMap<String, Session>,
    cancel: &Cancel,
    progress: &mut Progress,
) -> Value {
    let invalid = |message: String| error(id, error_code::INVALID_PARAMS, &message);
    if method == "session/open" {
        let params: OpenParams = match parse(params) {
            Ok(params) => params,
            Err(message) => return invalid(message),
        };
        return match Session::open(&params, cancel) {
            Ok(mut session) => {
                if let (true, Some(old)) = (params.keep_selection, sessions.get(&params.root)) {
                    if let Err(message) = session.keep_selection(old) {
                        return error(id, error_code::REQUEST_FAILED, &message);
                    }
                }
                let counts = session.counts();
                sessions.insert(params.root, session);
                response(id, serde_json::to_value(counts).expect("serializable"))
            }
            Err(message) => {
                let (code, message) = failure(message);
                error(id, code, &message)
            }
        };
    }
    let root = params
        .and_then(|p| p.get("root"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let Some(session) = sessions.get_mut(&root) else {
        return error(
            id,
            error_code::NO_SESSION,
            &format!("no session for {root:?}; call session/open first"),
        );
    };
    let outcome: Result<Option<Value>, (i32, String)> = (|| {
        let bad = |message: String| (error_code::INVALID_PARAMS, message);
        match method {
            "session/setFilters" => {
                let p: FilterParams = parse(params).map_err(bad)?;
                session
                    .set_filters(p)
                    .map_err(|m| (error_code::REQUEST_FAILED, m))?;
            }
            "session/setSearch" => {
                session.set_search(&parse::<SearchParams>(params).map_err(bad)?.text)
            }
            "session/setFormat" => {
                session.set_format(&parse::<FormatParams>(params).map_err(bad)?.format)
            }
            "session/toggleFile" => {
                let p: ToggleParams = parse(params).map_err(bad)?;
                session.toggle_file(&p.rel_path, p.checked);
            }
            "session/setVisibleChecked" => {
                session.set_visible_checked(parse::<CheckedParams>(params).map_err(bad)?.checked)
            }
            "session/addPaths" => {
                let p: AddPathsParams = parse(params).map_err(bad)?;
                session
                    .add_paths(&p.paths)
                    .map_err(|m| (error_code::REQUEST_FAILED, m))?;
            }
            "session/page" => {
                let p: PageParams = parse(params).map_err(bad)?;
                let page = session.page(p.offset, p.limit);
                return Ok(Some(serde_json::to_value(page).expect("serializable")));
            }
            "session/rows" => {
                let p: RowsParams = parse(params).map_err(bad)?;
                return Ok(Some(to_json(session.rows(&p))));
            }
            "session/export" => {
                let p: ExportParams = parse(params).map_err(bad)?;
                let result = session.export(&p, cancel, progress).map_err(failure)?;
                return Ok(Some(to_json(result)));
            }
            "session/writeTree" | "session/writeGraph" => {
                let p: ArtifactParams = parse(params).map_err(bad)?;
                let graph = method == "session/writeGraph";
                let result = session.write_artifact(&p, graph).map_err(failure)?;
                return Ok(Some(to_json(result)));
            }
            _ => {
                return Err((
                    error_code::METHOD_NOT_FOUND,
                    format!("unknown method: {method}"),
                ))
            }
        }
        Ok(None)
    })();
    match outcome {
        Ok(Some(value)) => response(id, value),
        Ok(None) => response(
            id,
            serde_json::to_value(session.counts()).expect("serializable"),
        ),
        Err((code, message)) => error(id, code, &message),
    }
}
