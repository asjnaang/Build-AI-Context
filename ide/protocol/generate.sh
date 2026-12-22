#!/usr/bin/env bash
# Regenerates the plugin protocol types from crates/baic-core/src/protocol.rs, the one definition.
# Needs typeshare-cli 1.13.4 (`cargo install typeshare-cli --version 1.13.4 --locked`).
# CI runs this and fails when the committed files differ.
set -euo pipefail
cd "$(dirname "$0")/../.."
out=ide/protocol/generated
version=$(sed -n 's/^pub const PROTOCOL_VERSION: u32 = \([0-9][0-9]*\);$/\1/p' crates/baic-core/src/protocol.rs)
[ -n "$version" ] || { echo "PROTOCOL_VERSION not found in protocol.rs" >&2; exit 1; }
rm -f "$out/protocol.ts" "$out/Protocol.kt"
typeshare crates/baic-core --lang=typescript --output-file="$out/protocol.ts" >/dev/null 2>&1
typeshare crates/baic-core --lang=kotlin --java-package=com.buildaicontext.protocol \
  --output-file="$out/Protocol.kt" >/dev/null 2>&1
printf '\n/** Must equal the engine'"'"'s protocol version (crates/baic-core/src/protocol.rs). */\nexport const PROTOCOL_VERSION = %s;\n' \
  "$version" >> "$out/protocol.ts"
printf '\n/** Must equal the engine'"'"'s protocol version (crates/baic-core/src/protocol.rs). */\nconst val PROTOCOL_VERSION: Int = %s\n' \
  "$version" >> "$out/Protocol.kt"
