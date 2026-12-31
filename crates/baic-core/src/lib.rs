//! Build AI Context engine: the one implementation behind the `baic` CLI and both IDE plugins.
//!
//! Behaviour is defined by the Python CLI 1.x until the parity harness (`tests/parity/run.py`)
//! shows no differences; see `docs/PLAN-rust-core.md`.

pub mod cancel;
pub mod changed;
pub mod chunking;
pub mod context;
pub mod filetree;
pub mod gitignore;
pub mod glob;
pub mod graph;
pub mod packing;
pub mod paths;
pub mod pipeline;
pub mod policy;
pub mod prompts;
pub mod protocol;
pub mod pyjson;
pub mod pyjson_error;
pub mod redact;
pub mod restore;
pub mod rpc;
pub mod scan;
pub mod select;
pub mod session;
pub mod sizecap;
pub mod targz;
pub mod text;
pub mod tokens;
pub mod ui_ids;
pub mod writer;

/// Engine version, shared by the CLI and `baic serve`.
pub const ENGINE_VERSION: &str = env!("CARGO_PKG_VERSION");
