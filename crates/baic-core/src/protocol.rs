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
    /// A session method named a root without an open session.
    pub const NO_SESSION: i32 = -32003;
    /// The engine refused the request (for example an unknown category); the message says why.
    pub const REQUEST_FAILED: i32 = -32004;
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

/// `session/open`: scan a workspace root. Any change to these options needs a new `session/open`.
#[typeshare]
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct OpenParams {
    pub root: String,
    pub include_secret_files: bool,
    /// Paths to include even when git-ignored, as typed (the core splits them).
    pub forced_paths: String,
    pub force_include_formats: Vec<String>,
    /// Extensions as typed, e.g. `md, json`.
    pub exclude_formats: String,
    /// Paths as typed; existing folders are never walked.
    pub exclude_paths: String,
    /// `tar-gz` counts lines from newline bytes, `text` from decoded lines, as the CLI does.
    pub transport: String,
}

/// `session/setFilters`: every field as typed; an empty field is no filter.
#[typeshare]
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct FilterParams {
    /// The root given to `session/open`.
    pub root: String,
    pub categories: Vec<String>,
    /// True when the categories list is a choice (an empty list then selects nothing).
    pub categories_constrained: bool,
    pub paths: String,
    pub filename: String,
    pub keywords: String,
    /// Files with at least this many lines start unchecked; 0 checks every file.
    pub max_file_lines: u32,
}

#[typeshare]
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SearchParams {
    /// The root given to `session/open`.
    pub root: String,
    pub text: String,
}

#[typeshare]
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct FormatParams {
    /// The root given to `session/open`.
    pub root: String,
    /// An extension such as `.py`, `(no extension)`, or empty for every format.
    pub format: String,
}

#[typeshare]
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ToggleParams {
    /// The root given to `session/open`.
    pub root: String,
    pub rel_path: String,
    pub checked: bool,
}

#[typeshare]
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CheckedParams {
    /// The root given to `session/open`.
    pub root: String,
    pub checked: bool,
}

/// `session/addPaths`: the current file or an explorer selection, added to the path filter.
#[typeshare]
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AddPathsParams {
    /// The root given to `session/open`.
    pub root: String,
    pub paths: Vec<String>,
}

#[typeshare]
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PageParams {
    /// The root given to `session/open`.
    pub root: String,
    pub offset: u32,
    /// At most 100 rows a page.
    pub limit: u32,
}

/// What every session method returns: enough for the panel's header, badges and warnings.
#[typeshare]
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionCounts {
    /// Supported files in the catalog.
    pub total: u32,
    /// Files the filters select.
    pub selected: u32,
    /// Selected files that also match the search and format filter.
    pub visible: u32,
    pub checked: u32,
    /// Checked files that will be exported, across all filters.
    pub checked_lines: u32,
    pub oversized: u32,
    /// Path filter entries that matched no file, as typed.
    pub missing_paths: Vec<String>,
    /// Extensions present in the catalog, for the format filter.
    pub formats: Vec<String>,
}

#[typeshare]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileRow {
    pub rel_path: String,
    pub category: String,
    pub line_count: u32,
    pub checked: bool,
    pub oversized: bool,
}

#[typeshare]
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Page {
    pub offset: u32,
    pub visible: u32,
    pub rows: Vec<FileRow>,
}

/// Methods implemented so far; grows item by item.
pub const CAPABILITIES: &[&str] = &[
    "initialize",
    "ping",
    "shutdown",
    "exit",
    "session/open",
    "session/setFilters",
    "session/setSearch",
    "session/setFormat",
    "session/toggleFile",
    "session/setVisibleChecked",
    "session/addPaths",
    "session/page",
];
