//! `baic serve` protocol types: the one definition of every message. TypeScript and Kotlin client
//! types are generated from this file with `typeshare` (see `ide/protocol/README.md`); never edit
//! the generated files by hand.

use serde::{Deserialize, Serialize};
use typeshare::typeshare;

/// Bumped on any incompatible change; client and server must agree exactly.
pub const PROTOCOL_VERSION: u32 = 1;

/// JSON-RPC error codes used by the server.
pub mod error_code {
    pub const PARSE_ERROR: i32 = -32700;
    pub const INVALID_REQUEST: i32 = -32600;
    pub const METHOD_NOT_FOUND: i32 = -32601;
    pub const INVALID_PARAMS: i32 = -32602;
    pub const SERVER_NOT_INITIALIZED: i32 = -32002;
    pub const PROTOCOL_MISMATCH: i32 = -32001;
}

/// `initialize` request: the first request a client sends.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InitializeParams {
    /// Must equal the server's protocol version.
    pub protocol: u32,
    /// Client name and version, for logs, e.g. `vscode 0.3.0`.
    pub client: String,
}

/// `initialize` result.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InitializeResult {
    pub protocol: u32,
    pub engine: String,
    /// Methods this server answers, so a client can refuse an engine that lacks one.
    pub capabilities: Vec<String>,
}

/// `ping` result: lets a client tell a hung server from a slow request.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PingResult {
    pub engine: String,
}

/// Methods implemented so far; grows item by item.
pub const CAPABILITIES: &[&str] = &["initialize", "ping", "shutdown", "exit"];
