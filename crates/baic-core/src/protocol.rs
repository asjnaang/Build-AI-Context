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
    /// The client canceled the request with `$/cancelRequest`.
    pub const REQUEST_CANCELED: i32 = -32800;
    /// The engine hit a bug; the server keeps running.
    pub const INTERNAL_ERROR: i32 = -32603;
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
    /// Keep the filters, the search and the checks of the session already open for this root.
    pub keep_selection: bool,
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
    /// Visible files that are checked: what `session/export` writes.
    pub checked: u32,
    pub checked_lines: u32,
    /// Visible files at or over the line limit.
    pub oversized: u32,
    /// Every category in the catalog with its file count, sorted by name.
    pub categories: Vec<CategoryCount>,
    /// Path filter entries that matched no file, as typed.
    pub missing_paths: Vec<String>,
    /// Extensions present in the catalog, for the format filter.
    pub formats: Vec<String>,
}

#[typeshare]
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CategoryCount {
    pub name: String,
    pub count: u32,
}

/// `session/rows`: the visible files as an indented folder tree, one row each.
#[typeshare]
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RowsParams {
    /// The root given to `session/open`.
    pub root: String,
    pub offset: u32,
    /// At most 200 rows a request.
    pub limit: u32,
    /// Folders the user opened or closed. Top-level folders start open, the others closed, and all are
    /// open while a search or format filter is set.
    pub toggled: Vec<String>,
}

#[typeshare]
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TreeRow {
    /// True for a folder row.
    pub folder: bool,
    pub name: String,
    pub rel_path: String,
    pub depth: u32,
    /// Folders only.
    pub open: bool,
    /// Files only.
    pub checked: bool,
    pub oversized: bool,
}

#[typeshare]
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Rows {
    pub offset: u32,
    /// All rows, not only the ones returned.
    pub total: u32,
    pub rows: Vec<TreeRow>,
}

/// `session/export`: write the visible checked files.
#[typeshare]
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ExportParams {
    /// The root given to `session/open`.
    pub root: String,
    /// Empty for a new folder under `.gen_files`; a relative path is taken from the root.
    pub output_dir: String,
    /// `tar-gz` or `text`.
    pub transport: String,
    /// Write one file whatever its size; by default an output over 19.9 MB becomes parts.
    pub no_split: bool,
    pub redact: bool,
    pub force_bundle: bool,
    /// `include`, `skip` or `compressed-only`; empty means `include`.
    pub binary_policy: String,
    pub task: String,
    pub project_overview: bool,
    /// `txt`, `json`, or empty for no code graph.
    pub graph: String,
    /// False leaves secret-like files out even when the catalog holds them.
    pub include_secret_files: bool,
    pub update_gitignore: bool,
}

#[typeshare]
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportResult {
    pub output_dir: String,
    pub manifest_path: String,
    pub prompt_path: String,
    /// Empty when no code graph was asked for.
    pub graph_paths: Vec<String>,
    pub files_exported: u32,
    pub packages: u32,
    /// Parts an oversized tar-gz payload was split into; 0 when it was not.
    pub auto_split_parts: u32,
    /// A sentence for each file over the size limit.
    pub oversized: Vec<String>,
}

/// `session/writeTree` and `session/writeGraph`: write one artifact of the whole catalog to `.gen_files`.
#[typeshare]
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ArtifactParams {
    /// The root given to `session/open`.
    pub root: String,
    /// `txt` or `json`; the file tree is always text.
    pub format: String,
    /// Write one file whatever its size.
    pub no_split: bool,
    pub update_gitignore: bool,
}

#[typeshare]
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtifactResult {
    /// One path, or one for each part when the artifact is over 19.9 MB.
    pub paths: Vec<String>,
    /// The prompt that explains the parts; empty when there is one file.
    pub prompt_path: String,
    /// A sentence for each file over the size limit.
    pub oversized: Vec<String>,
}

/// `restore`: rebuild the files of a gzip export.
#[typeshare]
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RestoreParams {
    /// An export folder or its manifest file.
    pub path: String,
    pub dest: String,
    /// Replace the contents of a folder that is not empty.
    pub force: bool,
}

#[typeshare]
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RestoreResult {
    pub destination: String,
    pub restored_count: u32,
}

/// `$/progress` notification: a stage of a running request.
#[typeshare]
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProgressParams {
    /// The id of the request it belongs to.
    pub id: u32,
    pub message: String,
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
    "session/rows",
    "session/export",
    "session/writeTree",
    "session/writeGraph",
    "restore",
    "$/progress",
    "$/cancelRequest",
];
