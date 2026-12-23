//! The `baic serve` loop. stdout carries protocol messages only; diagnostics go to stderr.

use baic_core::protocol::{
    error_code, AddPathsParams, CheckedParams, FilterParams, FormatParams, InitializeParams,
    InitializeResult, OpenParams, PageParams, PingResult, SearchParams, ToggleParams, CAPABILITIES,
    PROTOCOL_VERSION,
};
use baic_core::rpc::{error, read_message, response, write_message};
use baic_core::session::Session;
use baic_core::ENGINE_VERSION;
use serde::de::DeserializeOwned;
use serde_json::Value;
use std::collections::HashMap;
use std::io::{self, BufReader};
use std::process::ExitCode;

pub fn run() -> ExitCode {
    let stdin = io::stdin();
    let mut reader = BufReader::new(stdin.lock());
    let stdout = io::stdout();
    let mut writer = stdout.lock();
    let mut initialized = false;
    let mut shutdown = false;
    let mut sessions: HashMap<String, Session> = HashMap::new();
    loop {
        let message = match read_message(&mut reader) {
            Ok(Some(message)) => message,
            Ok(None) => {
                return if shutdown {
                    ExitCode::SUCCESS
                } else {
                    ExitCode::from(1)
                }
            }
            Err(err) => {
                eprintln!("baic serve: unreadable message: {err}");
                let _ = write_message(
                    &mut writer,
                    &error(&Value::Null, error_code::PARSE_ERROR, &err.to_string()),
                );
                continue;
            }
        };
        let id = message.get("id").cloned();
        let method = message
            .get("method")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if method == "exit" {
            return if shutdown {
                ExitCode::SUCCESS
            } else {
                ExitCode::from(1)
            };
        }
        let Some(id) = id else { continue }; // other notifications are ignored for now
        let reply = handle(
            method,
            message.get("params"),
            &id,
            &mut initialized,
            &mut shutdown,
            &mut sessions,
        );
        if let Err(err) = write_message(&mut writer, &reply) {
            eprintln!("baic serve: cannot write: {err}");
            return ExitCode::from(1);
        }
    }
}

fn handle(
    method: &str,
    params: Option<&Value>,
    id: &Value,
    initialized: &mut bool,
    shutdown: &mut bool,
    sessions: &mut HashMap<String, Session>,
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
        method if method.starts_with("session/") => session_method(method, params, id, sessions),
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
) -> Value {
    let invalid = |message: String| error(id, error_code::INVALID_PARAMS, &message);
    if method == "session/open" {
        let params: OpenParams = match parse(params) {
            Ok(params) => params,
            Err(message) => return invalid(message),
        };
        return match Session::open(&params) {
            Ok(session) => {
                let counts = session.counts();
                sessions.insert(params.root, session);
                response(id, serde_json::to_value(counts).expect("serializable"))
            }
            Err(message) => error(id, error_code::REQUEST_FAILED, &message),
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
