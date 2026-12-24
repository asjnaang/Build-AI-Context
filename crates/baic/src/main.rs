//! `baic`: the Build AI Context command line, `baic serve`, the engine server the IDE plugins start, and
//! `baic mcp`, the server coding agents start.
//! The command line follows the Python CLI (`src/build_ai_context/cli.py`): the same options, messages
//! and exit codes; `serve` speaks the engine protocol (JSON-RPC 2.0 with Content-Length headers).

mod console;
mod export;
mod mcp;
mod serve;
mod wizard;

use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.as_slice() {
        [only] if only == "serve" => serve::run(),
        [first, folders @ ..] if first == "mcp" => mcp::run(folders),
        _ => export::run(&args),
    }
}
