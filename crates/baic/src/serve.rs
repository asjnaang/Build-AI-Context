//! The `baic serve` loop. stdout carries protocol messages only; diagnostics go to stderr.

use baic_core::protocol::{
    error_code, InitializeParams, InitializeResult, PingResult, CAPABILITIES, PROTOCOL_VERSION,
};
use baic_core::rpc::{error, read_message, response, write_message};
use baic_core::ENGINE_VERSION;
use serde_json::Value;
use std::io::{self, BufReader};
use std::process::ExitCode;

pub fn run() -> ExitCode {
    let stdin = io::stdin();
    let mut reader = BufReader::new(stdin.lock());
    let stdout = io::stdout();
    let mut writer = stdout.lock();
    let mut initialized = false;
    let mut shutdown = false;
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
        _ => error(
            id,
            error_code::METHOD_NOT_FOUND,
            &format!("unknown method: {method}"),
        ),
    }
}
