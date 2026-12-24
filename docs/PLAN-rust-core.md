# Plan: one Rust core for the CLI and both IDE plugins

Branch: `refactor/rust-core-engine` from `main` after the `--exclude-paths` scan fix (PR #21) · Started: 2026-12-22 · Owner's choice: "Rewrite core in Rust" (2026-12-22)

This file is the whole plan, written so that someone who has not seen the earlier discussion can build it or challenge
it. Read it top to bottom before touching code. Commands assume the repo root.

## Goal
One engine, written once in Rust, does every scan, selection, filetree, code graph and export. The `baic` CLI is
that engine's binary. The VS Code extension and the JetBrains plugin (IntelliJ IDEA, Android Studio and the other
JetBrains IDEs) are thin interfaces that start the same binary, bundled inside each plugin. A fix or feature is
written once, in `crates/baic-core`, and every interface gets it.

Users install the plugins from the VS Code Marketplace or the JetBrains Marketplace with **no Python and no other
runtime installed**, and they work. CLI users keep `pip install build-ai-context` and the `baic` command.

Non-goals: new export features; any change to the export format; changing the `--split` transport cap
(19_900_000 bytes) or the 19.7 MB output cap (parts 19.5 to 19.7 MB); new IDE features or UI redesign.
Behaviour stays as on `main` plus the `--exclude-paths` scan fix (CLI 1.3.0).

## Working rules
Follow this repo's AGENTS.md (it points agents to their own root rules). Product rules that bind this work:
commits carry the author's identity only, with no co-author or tool trailers; one commit per item below with its
code, tests and owning docs; behaviour is tested before each commit; nothing merges, tags or publishes without the
owner's yes.

## Where things stand (facts, checked 2026-12-22)
| Part | Where | Size | Notes |
| --- | --- | --- | --- |
| Python CLI and engine | `src/build_ai_context/` | 6,811 lines | Reference behaviour (the oracle). argparse CLI, rich progress, questionary wizard, optional tree-sitter graph extra |
| TypeScript engine port | `ide/engine-ts/src/` | 2,848 lines | Used in-process by VS Code. Already diverges (see R7) |
| Kotlin engine port | `ide/intellij/engine/` | 3,120 lines | Used in-process by JetBrains |
| VS Code host UI | `ide/vscode/src/` | 1,233 lines | Webview panel; `extensionKind: workspace` (`package.json:54`) |
| JetBrains host UI | `ide/intellij/plugin/` | 1,315 lines | Swing panel, settings |
| Shared policy | `ide/policy/policy.json` | | Category extensions, skip lists, secret and redaction patterns |
| Goldens | `ide/testdata/golden/`, `workspaces/` | 4 tiny workspaces | Generated from the Python CLI by `ide/testdata/generate_goldens.py` |
| Python tests | `tests/` | 364 test functions (372 collected) | None starts `baic` as a process; they import modules (`subprocess` only mocks `pbpaste`) |
| CI | `.github/workflows/ide-hosts.yml`, `python-publish.yml` | | Ubuntu only today. The repo is public; GitHub's standard runners are free for public repos (confirm on the first item 2b run) |
| Decisions | `docs/adr/0003` (dual in-process ports), `0006` (goldens are the parity contract) | | 0003 is replaced by this plan |

Today a behaviour fix is written three times (AGENTS.md; `docs/TESTING.md` step 3), and the copies drift: the
VS Code host does not pass exclude paths to its scan (`ide/vscode/src/extension.ts` `scanOptions`), and both
engines walk every file, `.git` and `node_modules` included, and read each one before exclusions apply
(`ide/engine-ts/src/scan.ts` `walkFiles`, `ide/intellij/engine/.../Scan.kt`). Selection state (checked files,
search, format filter, large files starting unchecked) is a fourth and fifth copy: `ide/vscode/src/state.ts`
(199 lines) and `ide/intellij/engine/.../HostState.kt` (146 lines).

## Target architecture
```
crates/
  baic-core/            library: all engine logic, no terminal I/O
    src/policy.rs       policy.json embedded with include_str!
    src/decode.rs       bytes -> text exactly as Python (see Parity rules)
    src/ignore.rs       gitignore rebasing + gitwildmatch, ported from scanner.py + pathspec 1.1.1
    src/scan.rs         walk with prune (exclude paths, default dirs, ignored dirs), forced paths, formats
    src/select.rs       categories, paths, name filters, keywords, exclusions, path-input splitting
    src/filetree.rs  graph.rs  sizecap.rs  chunk.rs  redact.rs
    src/write/          text bundles, manifest, prompt, overview, tar-gz payload, --split, restore
    src/protocol.rs     request/response/event types for `baic serve` (serde)
  baic/                 binary: CLI (clap) + `baic serve`; progress (indicatif) and wizard (inquire) only here
python/                 maturin packaging only (bindings = "bin"): PyPI package build-ai-context 2.0.0
ide/vscode/             thin client: panel, settings, spawns bundled `baic serve`; no engine code
ide/intellij/plugin/    thin client: panel, settings, spawns bundled `baic serve`; no engine code
tests/parity/           differential harness (Python oracle vs Rust binary)
```
Deleted at the end: `ide/engine-ts/`, `ide/intellij/engine/`, the engine modules in `src/build_ai_context/`,
`ide/testdata/generate_goldens.py` (goldens are regenerated by the Rust CLI from then on).

### `baic serve` protocol (one process per IDE window)
- One schema: request, response and event types are Rust structs in `crates/baic-core/src/protocol.rs`.
  `ide/protocol/generate.sh` generates the TypeScript and Kotlin client types from them with typeshare 1.13.4,
  plus the protocol version constant; CI fails when the committed files in `ide/protocol/generated/` are stale.
  No hand-written protocol types in the clients.
- Framing: JSON-RPC 2.0 with `Content-Length` headers over stdin/stdout (the LSP base protocol), so VS Code uses
  `vscode-jsonrpc` and JetBrains uses lsp4j's JSON-RPC instead of custom framing code. stdout carries protocol
  only; logs and panics go to stderr.
- Handshake: `initialize {protocol: 1, client: "vscode 0.3.0"}` -> `{protocol, engine, capabilities}`. Mismatch ->
  the client shows "plugin and engine versions differ" and stops. Clients only start their bundled binary, never a
  `baic` on PATH.
- Session state lives in the core (D13). The server holds one session per workspace root: the catalog, the
  filters, the search text, the format filter, the checked set and the large-file rule (large files start
  unchecked). `HostState` in both plugins is replaced by it; a plugin keeps only widgets and RPC calls.
- Methods (each mirrors a host action today):
  - `session/open` (root, scan options: include secrets, forced paths, force-include formats, exclude formats,
    exclude paths, as raw strings) -> catalog counts. Any change to a scan option, exclude paths included, rescans.
  - `session/setFilters` (raw strings exactly as typed: categories, paths, filename, keywords; max file lines)
    -> counts. The core splits paths with `expand_explicit_path_inputs`; clients never pre-split.
  - `session/setSearch` (text), `session/setFormat` (format) -> counts.
  - `session/toggleFile` (relPath, checked), `session/setVisibleChecked` (checked), `session/addPaths` (current
    file or explorer selection) -> counts.
  - `session/page` (offset, limit 100) -> the visible rows with checked, oversized and line count.
  - `session/rows` (offset, limit 200, folders the user opened or closed) -> the visible files as an indented folder
    tree, so the panel keeps its tree and draws only a window of it.
  - `session/export` (transport, split, redact, binary policy, force bundle, task, project overview,
    updateGitignore) -> result paths. It exports the checked files that the search and format filter show, as the panel always did.
  - `tree`, `graph` (format, updateGitignore); `restore` (path, dest, force); `$/cancelRequest` (id); `ping`.
- Speed rules (D12): the catalog stores metadata and bytes, never per-line arrays; reads run in parallel (rayon);
  keyword search runs on bytes; clients debounce typing by 75 ms and render only the visible page; every request
  has a timeout, and `ping` detects a hung server, which is killed and restarted like a crashed one.
- Notifications: `$/progress` (throttled to 10 per second, same text as CLI stage lines).
- Exports write into a temporary folder next to the target and rename on success, so a cancel, crash or kill
  leaves no half-written export.
- Clients: VS Code uses a small client of its own (`ide/vscode/src/engine.ts`), so the extension keeps having no
  runtime dependency; JetBrains uses
  a small JSON-RPC client over the generated types, because a bundled lsp4j can clash with the IDE's own copy.
  Multi-root workspaces: one session per root folder (today both hosts use only the first folder). JetBrains
  Gateway and VS Code remote: the binary for the backend's OS runs on the backend.
- Process handling: the client restarts the server once after a crash, then shows the error. Windows: start with
  `CREATE_NO_WINDOW` inside a Job object so closing or cancelling kills the whole tree; JetBrains copies the
  bundled exe to a versioned folder and checks its SHA-256 on every plugin version.
- Why a long-lived server (D10): the panels re-run selection on every keystroke, and keyword search needs file
  text; a server keeps the catalog in memory. The fallback if the server proves fragile is one-shot `baic`
  calls with a catalog cache on disk; both keep selection in the core.

### Packaging
| Target | Rust triple | VS Code target | JetBrains folder | PyPI wheel |
| --- | --- | --- | --- | --- |
| macOS Apple silicon | aarch64-apple-darwin | darwin-arm64 | bin/darwin-arm64 | macosx arm64 |
| macOS Intel | x86_64-apple-darwin | darwin-x64 | bin/darwin-x64 | macosx x86_64 |
| Linux x64 | x86_64-unknown-linux-musl (static) for plugins; x86_64-unknown-linux-gnu for PyPI | linux-x64, alpine-x64 | bin/linux-x64 | manylinux x86_64 (gnu build) + musllinux x86_64 (musl build) |
| Linux arm64 | aarch64-unknown-linux-musl (static) for plugins; aarch64-unknown-linux-gnu for PyPI | linux-arm64, alpine-arm64 | bin/linux-arm64 | manylinux aarch64 (gnu build) + musllinux aarch64 (musl build) |
| Windows x64 | x86_64-pc-windows-msvc | win32-x64 | bin/windows-x64 | win_amd64 |
| Windows arm64 | aarch64-pc-windows-msvc | win32-arm64 | bin/windows-arm64 | win_arm64 |
- VS Code: one platform-specific VSIX per target (`vsce package --target`), plus a universal VSIX without a
  binary that shows "this platform is not supported yet" (Marketplace serves the matching one; Remote-SSH, WSL and
  containers get the remote side's target because of `extensionKind: workspace`).
- JetBrains: one zip with all binaries (about 6 x 3-5 MB). On first run copy the binary for this OS into a
  versioned folder under the IDE's system path, set the exec bit (zip extraction drops it) and start it from
  there, so a plugin update never fights a running or locked exe on Windows.
- Signing is on the main path, not a fallback (D14): macOS binaries are signed with a Developer ID certificate
  and notarized; Windows binaries are Authenticode-signed. Both need the owner's accounts and certificates (paid);
  until they exist, item 2c uses ad-hoc signing and item 9 cannot ship.
- PyPI 2.0.0: maturin `bindings = "bin"` wheels for the table above only, and no sdist, so pip on any other
  platform installs 1.3.x, the newest version it can use (the fallback and rollback, with no mislabelled wheel).
  `import build_ai_context` (the Python API, `CodeExporter`) ends in 2.0: the changelog says so and 2.0 ships a
  small stub module whose import error points to the `baic` CLI.
- Signing gate (R4): a local build has no quarantine flag, so a local check passes when a Marketplace download
  would fail. The gate uses store-shaped packages: download the VSIX and zip as artifacts, set
  `com.apple.quarantine`, check with `spctl --assess`, and start the binary from the extension or plugin folder
  (never `/tmp`); on Windows, a fresh runner with Defender on starts the downloaded exe.

## Parity rules (what "same behaviour" means)
The latest Python 1.x on `main` is the oracle (1.4.0; 1.5.0 once automatic splitting in `fix/gzip-auto-split` merges), run on **Python 3.12** with **pathspec 1.1.1**, pinned in `tests/parity/requirements-oracle.txt` (the package keeps `pathspec>=0.9.0` for users).
- Text artifacts (bundles, manifest, prompt, overview, filetree, graph txt/json): byte for byte after normalizing
  timestamps (file stamps from `generate_timestamp`, `constants.py:75-77`: `\d{8}T\d{6}(?:Z|[+-]\d{4})?`, plus ISO times in JSON) and the project root.
- tar-gz payloads and `--split` parts: compressed bytes may differ (different deflate). Parity = the restored file
  set and bytes are identical, every output file ≤ 19.9 MB unless `--no-split`, parts 19.7 to 19.9 MB
  except the last, part metadata identical.
- Decoding: try `utf-8` then `utf-8-sig` then `latin-1` in Python's order (a BOM is kept under `utf-8`); split lines
  exactly like `str.splitlines` (also `\v \f \x1c \x1d \x1e \x85 \u2028 \u2029`); hashes over the same line list.
- Ignore rules: port `scanner.py` rebasing of nested `.gitignore` into one spec and pathspec's gitwildmatch
  translation as they are, including forced paths re-including paths under ignored folders. Do not use git's own
  semantics (`.ignore`, global excludes, `.git/info/exclude`, hidden-file filters are all off).
- Regex: Python semantics where they differ (`$` before a final `\n`, case folding); a fixture corpus covers every
  redaction and secret pattern.
- Python code graph: the default install has no tree-sitter, so the oracle is `graph.py`'s `ast` engine
  (only direct `FunctionDef`/`AsyncFunctionDef` children of a top-level class body are methods, and only top-level functions count, so a `def` under `try:` or `if` is omitted, `graph.py:178-186`; syntax errors give engine `error`) on Python 3.12, and the
  regex engines for other languages. Rust parses Python with tree-sitter-python and maps nodes to the same symbols;
  any ERROR node gives `error`. The optional `[graph]` tree-sitter engine for other languages is not ported in
  2.0 (decision D6).
- CLI terminal look: byte-identical output when stdout is not a terminal; wizard flows on a terminal are tested
  with scripted pty sessions; visual differences (rich vs indicatif) are listed in the changelog.

## Analysis
- Ports must start from the Python code, not the TypeScript port: the TS Python-graph emulation counts any deeper
  `def` under a class as a method (`ide/engine-ts/src/graph.ts:91-102`), while `graph.py` takes only direct
  children of the class body.
- `scanner.py` decoding and line splitting (`:170`, hashes `:185`), gitignore rebasing (`:49-71`, `:403-410`),
  forced re-inclusion (`:419`), and the new prune (`split_walk_exclusions`) are the scan contract.
- `writing.py:462-618` writes PAX tar at two compression levels; `sizecap.py` holds the 19.7 MB parts.
- CLI options to keep (29 flags plus the `project_root` argument; `--tc` is the short form of `--task-clipboard`, `cli.py:90-306`): `--all --binary-policy --categories --exclude-formats --exclude-paths --fancy-ui
  --force-bundle --force-ignored --force-include-formats --format --graph --include-secret-files --keywords
  --max-file-lines --non-interactive --output-dir --paths --project-overview --redact --restore --restore-force
  --restore-output --split --task --task-clipboard --tc --transport --tree --update-headers --version`.
- R1: a byte difference in text artifacts breaks agents and users relying on the format.
- R2: ignore rules or forced paths differ from pathspec (nested `.gitignore`, folders without trailing slash).
- R3: Windows paths (separators, drive letters, case) in selection, manifests and restore.
- R4: a plugin cannot find, start or update its binary (wrong platform, exec bit lost, Gatekeeper, locked exe).
- R5: pip users on a platform with no wheel lose `baic`, or `import build_ai_context` users break.
- R6: wizard keystrokes and progress output change.
- R7: the existing ports already diverge from Python, so plugin users will see output changes when they move to
  the core; each difference must be listed, not hidden.
- R8: decoding and line splitting (BOM, latin-1, form feed, `\u2028`) change line counts, chunks and hashes.
- R9: compressed payload sizes differ, so split points or the 19.7 MB parts land differently.
- R10: protocol version skew between a plugin and its binary, or a crashed or hung server.
- R11: a cancel or kill mid-export leaves partial files that look complete.
- R12: the old Python engine and the Rust core both live in the repo during migration, so a fix lands in one only.
- R13: found by item 1: without `--split`, a tar-gz payload is one file and can pass 19.7 MB (55.9 MB on the
  generated large workspace). The owner chose automatic splitting (2026-12-22); it lands in Python first on
  `fix/gzip-auto-split` (CLI 1.4.0, D8), then the Rust writer matches it in item 5.

## Decisions
| # | Question | Answer | By |
| --- | --- | --- | --- |
| D1 | Shared engine form | Rust core; CLI binary; plugins bundle it and call `baic serve` | owner, 2026-12-22 |
| D2 | Plugins need Python? | No. Binaries bundled per platform | owner, 2026-12-22 |
| D3 | CLI distribution | Rust `baic` on PyPI 2.0.0 via maturin bin wheels, no sdist; other platforms keep 1.3.x | review 2 |
| D4 | Ship the exclude-paths fix first | Done: CLI 1.3.0 (PR #21). The plugins still walk and read every file until items 7-8, unless the owner asks for a stopgap | owner, 2026-12-22 |
| D5 | Template for the port | Python code (oracle), not the TS port | review 1 |
| D6 | Optional `[graph]` tree-sitter engine for non-Python languages | Not in 2.0; note in changelog; Left for later | default |
| D7 | `--update-headers` | Not engine (ADR 0006): off the critical path; item 10 after the release | review 2 |
| D8 | During migration (R12) | Fixes go to Python and get a parity fixture; Rust must match before its item closes | default |
| D9 | Outside review | Run before building; owner asked for it | owner, 2026-12-22 |
| D10 | Long-lived `baic serve` vs one-shot calls | Server (keystroke selection, keyword search need the catalog in memory); one-shot with a disk cache is the fallback | default, review 2 suggested the fallback |
| D11 | Protocol framing and types | JSON-RPC 2.0 with Content-Length; client types generated from the Rust structs with typeshare (it writes TS and Kotlin directly, so no intermediate JSON Schema) | review 2; typeshare chosen in item 2a |
| D12 | Speed | Metadata plus bytes in the catalog, parallel reads, keyword search on bytes, page size 100, 75 ms debounce, request timeout and ping; faster than the item-1 Python baseline | review 3 |
| D13 | Where selection state lives | In the core session (checked set, search, format, large-file rule); plugins hold none | review 3 |
| D14 | Signing | Developer ID with notarization on macOS, Authenticode on Windows, as the main path; needs the owner's paid accounts | review 3; owner to decide the accounts |

## Review
Review 1 (independent read-only review, 2026-12-22). Findings and disposition:
- Blockers: packaging was last (accepted: now item 2); goldens too thin to be the oracle (accepted: item 1
  differential harness and CLI-level tests); TS port is the wrong template (accepted: D5).
- Major: custom gitignore semantics (accepted: Parity rules); `str.splitlines` and decoding order (accepted);
  graph oracle version and tree-sitter extra (accepted: Python 3.12, D6); compressed bytes not comparable (accepted:
  tar-gz parity definition); distribution gaps (accepted: musl, alpine, win32-arm64, universal VSIX, exec bit,
  versioned copy, ad-hoc signing); PyPI fallback and 2.0 (accepted: D3); `baic serve` needs a spec (accepted:
  protocol section; adjusted: kept a long-lived server, reason in the protocol section).
- Minor: wizard parity (accepted: Parity rules); CI and macOS runners (accepted; repo is public so runners are
  free); regex corpus (accepted); `update_source_file_headers.py` (decided D7); plan table said no review (fixed).
- Suggested Go instead of Rust because Go cross-compiles to macOS from Linux: rejected; the owner chose Rust, and
  CI builds macOS on GitHub's macOS runners.
Review 2 (independent read-only review of PR #22 at 012c412, 2026-12-22). Findings and disposition:
- Blockers: `serve` lacked restore and `updateGitignore` (accepted: protocol methods); an item 6 pre-release would
  publish because `release_state.py:45` skips only dev and local versions (accepted: item 2a skips pre-releases,
  and items 1-8 stay on this branch); the timestamp rule did not match `generate_timestamp` (accepted: rule fixed).
- Major: protocol types would be a third port (accepted: D11, one generated schema); fallback wheel mislabels the
  engine (accepted: D3, no sdist, 1.3.x stays the fallback; import stub); item 2 is several commits (accepted:
  2a, 2b, 2c); JSON lines and newlines (adjusted: serde never writes raw newlines, but JSON-RPC with Content-Length
  is adopted so both clients use standard libraries; Windows Job object, no window, exe checksum accepted); dev
  packaging (accepted: item 6 states both trees; oracle pins pathspec in the harness, not in the package); D4 is
  done (accepted: D4 updated); graph walk details (accepted: item 4 fixtures); session rules in a public file
  (accepted: removed, review prompt moved out of the repo); signing as a gate (accepted: Packaging); D7 (accepted).
- Minor: duplicate header (fixed); test counts (fixed: 364 functions, none start `baic`); flag count (fixed);
  timing baseline (accepted: item 1 measures Python 1.3.0 on the same host); runner cost (stated, confirmed in 2b).

Review 3 (independent read-only review of `f0cbff2`, 2026-12-22). Findings and disposition:
- Blockers: plugin selection state would stay duplicated (accepted: D13, session methods); Ubuntu pip would not
  get 2.0 from a musl binary (accepted: gnu manylinux and musl musllinux wheels per Linux arch, Packaging); a
  local-Mac signing check passes falsely (accepted: D14 and the quarantined gate).
- Major: speed (accepted: D12 and Done when); missing host actions (accepted: method list); clients pre-split
  paths (accepted: raw strings); exclude-path edits must rescan (accepted); hung server (accepted: `ping`, timeouts).
- Blind spots: plugin scan facts corrected (Where things stand); multi-root, lsp4j clash, Gateway (accepted:
  Clients); prompts embedded with the policy (accepted: item 2a); store-shaped packages for item 9 (accepted).

## Items (one commit each, in order; push after each)
1. **Parity harness and CLI-level tests (Python only).** `tests/parity/run.py`: runs two CLIs (paths given) over a
   corpus x flag matrix and diffs artifacts by the Parity rules; prints a table and exits non-zero on any diff.
   Corpus: `ide/testdata/workspaces/*`, new edge fixtures in `ide/testdata/workspaces/edge/` (a file longer than one bundle and the large workspace are generated at run time) (nested `.gitignore`,
   forced path inside ignored and inside excluded folders, CRLF, BOM, latin-1, form feed and `\u2028`, binary
   formats, secrets, files over `--max-file-lines`, multi-chunk files, a generated tree/graph over 19.7 MB, a split
   payload over 40 MB, Windows-style names), plus local-only repos listed in `tests/parity/corpus.local.txt`
   (gitignored: the owner's repos and two pinned public repos). Convert the key `tests/` cases into CLI process
   tests in `tests/cli/` that take the binary path from `BAIC_BIN`. Check: harness Python-vs-Python is zero diff;
   CLI tests pass on Python.
2a. **Rust workspace and handshake.** `crates/baic-core`, `crates/baic`, policy and `prompts/baic_prompt_*.md`
   embedded, `baic --version`,
   `baic serve` with `initialize`, `ping`, `shutdown` and `exit` (request timeout in the test client), generated
   TS and Kotlin types with a staleness check, and a `rust-core` CI job (fmt, clippy, tests, staleness); `release_state.py` skips pre-releases (`is_prerelease`). Check: `cargo test`; handshake
   test over stdio; a pre-release version is skipped by `release_state.py` (test fails on `main`).
2b. **CI build of every target.** Matrix builds the six triples (musl via cross or zigbuild on Linux; macOS on a
   macos-14 arm64 runner, cross-compiling x86_64; Windows on windows runners), plus maturin wheels: manylinux
   from the gnu builds and musllinux from the musl builds. Check: all jobs green; `pip install` of the wheel and
   `baic --version` on Ubuntu and on Alpine containers; artifacts listed with sizes; runner minutes billed
   (expected none for a public repo).
2c. **Plugin-layout smoke.** A platform VSIX and the JetBrains zip carrying the stub; smoke jobs on Linux x64,
   Windows x64 and macOS arm64 start the binary from the packaged layout (exec bit, versioned copy, checksum) and
   complete the handshake. Linux and Windows arm64: built and checksummed only, not started, until arm runners are
   used. Plugins still use their old engines; nothing ships. Check: all smoke jobs green.
3. **Core scan and selection.** decode, ignore, scan with prune, forced paths, formats, path-input splitting,
   select, exclusions, and the session state of D13 (checked set, search, format, large-file rule, paging),
   with D12's parallel reads and byte-based keyword search. Rust CLI writes the catalog with a hidden `--debug-catalog json`; the harness compares it
   with the same dump from Python (added to Python in this item). Check: harness zero diff on scan/select.
4. **Filetree, graph and parts.** filetree, graph txt/json (Python ast emulation via tree-sitter-python, regex
   engines), `sizecap` parts; `--tree` and `--graph`. Check: harness zero diff; graph fixtures for PEP 695,
   syntax errors, nested classes, decorators, async, a `def` under `try:` in a class and under `if` at module
   level (both omitted by the oracle).
5. **Export writers.** chunking, redact, binary policies, force-bundle, text bundles, manifest, prompt, overview,
   tar-gz payload, `--split`, `--restore`. Check: harness zero diff (tar-gz by restored content and invariants).
6. **Full CLI surface.** An argparse-compatible parser with every option and identical help text where practical, progress to stderr,
   wizard on a terminal, exit codes. maturin packaging in `python/` beside the root hatchling `pyproject.toml`
   (Python 1.3.x): `pip install -e .` keeps installing the Python oracle for the harness, `maturin develop -m
   python/pyproject.toml` installs the Rust `baic` into a separate venv, and `tests/parity/run.py --oracle
   <venv-a>/bin/baic --candidate <venv-b>/bin/baic` compares them. Pre-release `2.0.0a1` built in CI, never
   published (2a). Check: harness zero diff on the full matrix; `tests/cli` pass against
   the Rust binary; pty wizard tests; CLI flows table in `docs/RELEASING.md`; owner's layout timing.
7. **VS Code on `baic serve`.** Full protocol in the core; the extension keeps its panel and settings, replaces
   every `engine-ts` call and `state.ts` with session calls, renders only the visible page (windowed list) and
   debounces typing; delete `ide/engine-ts/` and `ide/vscode/src/state.ts`. Check: extension tests against the
   bundled binary; list every output change versus the old port (R7); owner's UI before/after on a Mac.
8. **JetBrains on `baic serve`.** Same for the Kotlin plugin, `HostState` included; delete `ide/intellij/engine/`. Check: plugin tests;
   owner's check in IntelliJ IDEA and Android Studio on a Mac.
9. **Release and removal.** Signing gate passed with store-shaped, quarantined packages and signed binaries
   (D14). Publish workflows for PyPI wheels (no sdist),
   platform VSIXs and the plugin zip; versions: CLI 2.0.0, IDE plugins the next unused minor version (0.3.0 is released, 0.4.0 carries automatic splitting). After a release that the owner confirms works, delete
   the Python engine modules and `generate_goldens.py` (goldens regenerate from the Rust CLI); ADR 0007 replaces
   ADR 0003; update README, AGENTS.md, TESTING.md, RELEASING.md and `ide/README.md` to "fix once in
   `crates/baic-core`". Check: clean installs on macOS, Linux and Windows of all three products; on an
   unlisted platform pip installs 1.3.x.
10. **`--update-headers` in Rust** (D7), after the release; until then 2.0 keeps it out and the changelog says so.

## Where each check runs
| Check | Cloud Linux build host | GitHub runners | Owner's Mac |
| --- | --- | --- | --- |
| cargo tests, harness, Python tests | yes (Linux x64) | yes | optional |
| Build all targets | Linux targets only | yes (all) | |
| Binary starts from plugin layout | Linux | macOS, Windows, Linux | |
| VS Code and JetBrains panels, Gatekeeper | no | headless tests only | yes (required for items 7-9) |

## Rollback
Until item 9, `main` keeps shipping the Python CLI and the current plugins; each item merges only when green.
After 2.0, the Python fallback wheel (`pip install build-ai-context==1.3.x`) and the previous plugin versions in
both marketplaces are the rollback.

## Variant paths
| Item | Path | Test or observation |
| --- | --- | --- |
| 1 | Python-vs-Python harness is zero diff (harness itself is trusted) | `tests/parity/run.py` oracle = candidate = 1.3.0: 66 cases, 0 failing; with `--large`: tree, graph txt/json, split, all-gz all ok |
| 1 | harness catches a real difference | oracle 1.3.0 vs candidate 1.2.3: exclude-dir and forced-in-excluded fail on every workspace, all-gz passes |
| 1 | CLI process tests fail on the old behaviour | `BAIC_BIN=<1.2.3>`: `test_exclude_paths_win_over_forced_paths_and_are_not_missing` fails, 9 pass; 1.3.0: 10 pass on Python 3.9 and 3.13 |
| 1 | invariants: files ≤ 19.7 MB, non-last tree/graph parts ≥ 19.5 MB, split payloads ≤ 19_900_000 | `--large`: tree/graph parts and 3 split payloads within limits; R13 found and reported as a known oracle issue |
| 2a | R10 handshake with wrong protocol version is refused; pre-release not published | `crates/baic/tests/serve.rs`: handshake, ping, clean exit, mismatch refused and still uninitialized, calls before initialize, unknown method, exit without shutdown and closed stdin exit 1; framing round trip with a newline and Unicode in a path; `tests/test_release_state.py`: 2.0.0a1 and rc skipped, 1.4.0 and post releases publish |
| 2b | every triple builds; artifacts checksummed | `rust-build.yml` run 51021590533: all 8 jobs green. Linux musl and gnu (x86_64, aarch64): wheel installed, `baic --version` run on Ubuntu and in Alpine. Windows x86_64 and arm64 and aarch64-apple-darwin: wheel installed and run. x86_64-apple-darwin is cross-built on the arm64 runner and checksummed, not started. 8 binary artifacts with SHA256SUMS. Public repo, so standard runners cost nothing. Run 51017739421 had both macOS jobs cancelled for runner capacity; the rerun picked them up |
| 2c | R4 binary missing, wrong platform, exec bit lost, locked exe on update | `ide/scripts/engine_layout.py` and `tests/test_engine_layout.py`: a package without this platform is refused by name, a binary failing its checksum is not started, zip extraction drops the exec bit and the versioned copy restores it, an update installs beside a running engine (on Windows the running exe is shown locked). `rust-build.yml` run 51219912746: 6 platform VSIXs and the JetBrains zip pass `check-package.py`; smoke on Linux x64 and Windows x64 installs, starts and updates the engine from both packages and refuses a foreign VSIX. macOS arm64: `tests/test_engine_layout.py` with a release build passes on a Mac (install, start, update, foreign package refused) and `codesign --verify` accepts the ad-hoc signature; the store-shaped CI smoke still waits for a GitHub macOS runner |
| 3 | R2 nested `.gitignore`, forced inside ignored, forced inside excluded, folder pattern without slash | `tests/parity/run.py --catalog`: zero diff with Python 1.x on the five fixture workspaces and the generated `patterns` workspace (nested and negated patterns, folder patterns, escaped `#` and trailing space, CRLF and Latin-1 `.gitignore`, symlinks), including `forced`, `forced-in-excluded` and `forced-gitignored` |
| 3 | R3 Windows separators and drive letters in `--paths` and `--exclude-paths` | `ide-hosts.yml` job `rust-core-windows`: the same catalog harness against Python on Windows is zero diff, with the `absolute` (drive letter) and `backslash` cases; a non-UTF-8 `.gitignore` decodes with the code page as Python does |
| 3 | R8 BOM, latin-1, CRLF, form feed, `\u2028` line counts and hashes | edge `bom.py`, `crlf.py`, `latin1.txt` and patterns `ff.py`, `empty.py`: line counts and SHA-256 equal in text (decoded lines) and tar-gz (newline bytes) modes |
| 3 | R12 exclude-paths prune behaves as on `fix/exclude-paths-scan-prune` | `exclude-dir`, `forced-in-excluded` and `bare-exclude` (an existing folder, a bare name, a missing path) are zero diff, including `skipped.excluded_path` and `excluded_paths` |
| 3 | D13 session: toggled file survives a search change; large files start unchecked; export uses the checked set | `crates/baic-core/src/session.rs` tests and `crates/baic/tests/serve.rs`: large files start unchecked, a toggle survives search and format changes, filters compose and report missing paths, a rejected filter keeps the previous state; `checked_files` is what item 5 exports. Speed (D12): the catalog of /tmp/mainapp (12,740 files) takes 0.46 s in Rust and 6.2 s in Python |
| 4 | R1 filetree and graph bytes; parts at 19.7 MB; PEP 695 and syntax errors | `tests/parity/run.py --only tree graph-txt graph-json`: byte-identical filetree and graph (txt and JSON) on the fixtures, the generated `patterns` and `--large` workspaces (filetree and graph split into parts within 19.5 to 19.7 MB) and three real repositories; CI runs it against Python on Linux and Windows. Edge `pep695.py`, `syntax_error.py`, `bom.py` and `graph_cases.py` (nested classes, decorators, async, a `def` under `try:` in a class and under `if` at module level) match the oracle. Graph of /tmp/mainapp: 0.9 s in Rust, 9.9 s in Python |
| 5 | R1 bundles, manifest, prompt, overview bytes; R9 tar-gz restore and caps; `--split` at 19_900_000 | `tests/parity/run.py` (all 126 cases, `--large` and three real repositories) against Python 1.4.0: text bundles, manifest, prompt and overview byte-identical; tar-gz archives byte-identical to Python's (same `archive_sha256`), so `--split` parts fall at the same points under the 19_900_000 cap; each CLI restores its own payload with `--restore` to the same files. A single payload over 19.7 MB splits automatically as in 1.4.0 (55.9 MB on the large workspace). CI runs the full harness against Python on Linux and Windows |
| 5 | R11 killed mid-export leaves no complete-looking output | Every output file is written to a `.partial` name and renamed into place, and the manifest is written last, so an unfinished export has no manifest and `--restore` refuses it. Killing a `--split` export of the large workspace at 0.3 to 7 s left either a folder with no manifest or a complete export |
| 6 | R6 wizard keystrokes on a pty; non-terminal output identical; empty selection; missing paths | The harness now compares stdout too (stage timings and output folder masked): all 126 cases, `--catalog`, `--large` and three real repositories match Python 1.4.0 line for line, including Rich's word wrap at 80 columns, its markup (`[x]` in a path is dropped as Rich drops it) and the warning lists. Help, `--version`, usage errors (exit 2) and the `Error:` and `Unexpected error:` paths match. `tests/cli` passes against both CLIs, and `tests/cli/test_wizard_pty.py` drives the category and keyword checkboxes with the same keys on a pty and gets the same export from both. Scripted wizard runs on a pipe (all five modes, the oversized-file question, the export-more loop, end of input) print the same as Python without questionary. Known differences: help is laid out for 80 columns at any width; on a pipe Python's questionary checkboxes crash with EOFError while Rust falls back to the numbered lists; `missing_paths` of the path mode is sorted (Python's comes from a set, so its order changes between runs); Rich emoji codes such as `:smile:` are not replaced; on Windows a pipe gets UTF-8, not cp1252, and text wraps at the full width, where Python leaves one column free. Owner's layout command on /tmp/mainapp: 0.16 to 0.21 s for the Rust CLI (binary or wheel) against 0.34 to 0.67 s for Python, same selection. The wheel (`maturin build` in `python/`, 2.0.0a1, 1.7 MB) installs a `baic` that passes the harness CLI 1.4.0 and 1.5.0 behaviour (scan limited to `--paths`, forcing only ignored paths, manifest schema 6, automatic splitting) is ported and covered by the `paths-*` and `forced-*` cases: `--catalog` and the full matrix with `--large` have 0 failing cases on macOS arm64 |
| 7 | R7 every VS Code output change versus the old TS port is listed | See "VS Code changes" below: the same exports of the five fixture workspaces from the old engine and from `baic serve`, compared file by file |
| 7 | R10 server crash restarts once; cancel stops a long scan; a hung server is detected by `ping` | `ide/vscode/test/engine.test.ts`: killed while idle and with a request open, the engine starts again once with the same filters, and a second crash before the next scan is an error; an engine that stops answering is stopped, a slow one is not. `crates/baic/tests/serve.rs`: `ping` answers during an export, a canceled export leaves no folder. In VS Code on macOS an idle crash recovers in 1.2 s on 12,749 files |
| 7 | D12 search on 12,740 files within 100 ms after debounce | 2 to 5 ms in the engine; in the VS Code panel the results are on screen 79 ms after the last key, 75 ms of it debounce |
| 8 | R7 every JetBrains output change versus the old Kotlin port is listed | TODO |
| 9 | R5 wheel per platform installs and runs `baic --help`; unlisted platform gets 1.3.x; Gatekeeper and Defender | TODO |
| 10 | `--update-headers` output matches Python on the corpus | TODO |

An item is done only when its rows here are filled with the test or observation, and each test for a risk fails
on the code before the item.

## Status
- [x] 1 Parity harness and CLI-level tests (`Add a Python-only parity harness and CLI process tests`)
- [x] 2a Rust workspace and handshake (`Add the Rust engine workspace with the serve handshake`)
- [x] 2b CI build of every target (`Build the Rust baic for every target in CI`)
- [ ] 2c Plugin-layout smoke
- [x] 3 Rust core: scan and selection (`Port scan and selection to the Rust core`, `Hold the panel selection in a Rust core session`)
- [x] 4 Rust core: filetree, graph, parts (`Write the filetree from the Rust core`, `Build the code graph in the Rust core`)
- [x] 5 Rust core: export writers (`Write text exports from the Rust core`, `Write tar-gz, split and restore from the Rust core`, `Finish the Rust export writers`)
- [x] 6 Rust CLI surface and PyPI packaging (`Give the Rust CLI the Python CLI's output, help and wizard`)
- [ ] 7 VS Code on `baic serve` (built and tested, panel driven on macOS arm64 with no Python on PATH; the owner's check is open)
- [ ] 8 JetBrains on `baic serve`
- [ ] 9 Release, removals, ADR 0007, docs
- [ ] 10 `--update-headers` in Rust

## Results
| Goal / Done-when line | Evidence | State |
| --- | --- | --- |
| Item 1: harness and CLI process tests | Variant rows for item 1; 385 Python tests pass on 3.9 and 3.13 | done |
| Item 2a: workspace and handshake | 9 Rust tests, clippy clean; 391 Python tests; `tests/cli` version test passes against the Rust binary | done |

## VS Code changes
What a user of the extension sees or gets differently after item 7. Each one makes the extension match the CLI,
except where noted.
- Nested `.gitignore` rules that re-include a file (`!keep.log`) are followed; the old engine left the file out.
- The code graph lists the same symbols as `--graph`; the old one counted some nested functions as methods.
- File trees and code graphs over 19.9 MB are written in parts, with a prompt that lists them.
- Exclude paths are applied before the scan, so those folders are never read. The manifest lists the folder as typed
  (`docs`) instead of every file in it, and a change rescans.
- Several words in Keywords are separate keywords, as in the CLI and the JetBrains plugin; the old panel searched for
  the whole phrase.
- `skipped_counts` counts an ignored folder once and does not look inside it.
- PROJECT_OVERVIEW.txt shows the local time, and manifest fields keep the CLI's order.
- An export with no matching file is refused; the old engine could write an empty one from a command.
- Extension only: switching gzip or text rescans and keeps the ticks; a folder row shows an arrow instead of the
  browser's disclosure mark; a crashed engine starts again once, after which files are ticked as after a scan.

## Done when
- [ ] Harness: zero diffs between the latest Python 1.x and the Rust CLI over the full corpus and
  flag matrix; `cargo test` and `tests/cli` pass on Linux, macOS and Windows runners.
- [ ] Owner's layout (main app + 12,740 module files): `baic --all --exclude-paths modules/ --force-ignored
  --paths <graph> <tree>` selects the same files as Python and is faster than Python measured on the same host in
  item 1 (cloud host today: 0.36 s editable install, 0.79 s from the wheel). In both panels, typing in search on
  that layout updates the list within 100 ms after the debounce.
- [ ] VS Code and JetBrains panels run on the bundled `baic serve` on a Mac with no Python on PATH;
  `ide/engine-ts/` and `ide/intellij/engine/` are deleted.
- [ ] `pip install build-ai-context` gives the Rust `baic` on every Packaging target, Ubuntu and Alpine included; VSIXs and the plugin zip
  install and run on macOS, Linux and Windows.
- [ ] Python engine deleted; ADR 0007 replaces ADR 0003; docs say a fix is written once in `crates/baic-core`.

## Left for later
- Optional tree-sitter graph engine for non-Python languages (D6).
- Homebrew formula and a standalone install script.
- R13 lands in Python on `fix/gzip-auto-split` (CLI 1.5.0); the Rust writer already matches it (item 5) and this
  branch carries that change until it is on `main`.
