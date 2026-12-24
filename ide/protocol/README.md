# Engine protocol types

`baic serve` speaks JSON-RPC 2.0 with `Content-Length` headers on stdin and stdout. Its messages are defined
once, in `crates/baic-core/src/protocol.rs`. The files in `generated/` are made from that file by
`./generate.sh` (typeshare); never edit them by hand. The VS Code and JetBrains clients use them from item 7
and 8 of `docs/PLAN-rust-core.md`; until then they are only checked for staleness in CI.
