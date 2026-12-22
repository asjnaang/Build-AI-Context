//! `baic`: the Build AI Context command line and `baic serve`, the engine server the IDE plugins start.
//!
//! This is item 2a of `docs/PLAN-rust-core.md`: version, help and the serve handshake. The export
//! commands arrive item by item; until item 6 the Python CLI remains the published `baic`.

mod serve;

use std::process::ExitCode;

const USAGE: &str = "usage: baic --version | baic serve\n\n\
serve  speak the engine protocol (JSON-RPC 2.0 with Content-Length headers) on stdin and stdout";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .as_slice()
    {
        ["--version"] | ["-V"] => {
            println!("build-ai-context {}", baic_core::ENGINE_VERSION);
            ExitCode::SUCCESS
        }
        ["--help"] | ["-h"] => {
            println!("{USAGE}");
            ExitCode::SUCCESS
        }
        ["serve"] => serve::run(),
        _ => {
            eprintln!("{USAGE}");
            ExitCode::from(2)
        }
    }
}
