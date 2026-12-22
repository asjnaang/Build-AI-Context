# Plan: one Rust core for the CLI and both IDE plugins

Branch: `refactor/rust-core-engine` from `main` after the `--exclude-paths` scan fix (PR #21) · Started: 2026-12-22 · Owner's choice: "Rewrite core in Rust" (2026-12-22)
`--exclude-paths` scan fix) · Started: 2026-12-22 · Owner's choice: "Rewrite core in Rust" (2026-12-22)

This file is the whole plan, written so that an agent who has not seen the conversation can build it or challenge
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

## Owner rules every session follows
- Read the user's root `~/AGENTS.md` and follow it strictly, with the tools it names (see this repo's AGENTS.md).
- Token efficient: local tools first, cloud tokens for judgment only.
- No AI attribution anywhere: no co-author or tool trailers, no AI mention in commits, branch names, PR titles,
  bodies or comments. Branch names follow the repo style (`fix/…`, `feat/…`, `refactor/…`), never a tool name.
- Git identity per repo: `asjnaang` with the GitHub noreply address; check author and committer after committing.
  Leak-check staged changes before every commit.
- Test before committing; one commit per item below (code, tests, owning docs together); push the branch after
  each item. Pull requests, merges, tags and publishing only on the owner's yes.
- Every question to the owner carries a recommendation backed by checking. Report measured results only.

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
| Python tests | `tests/` | 372 tests | Only 3 run the CLI as a process; the rest import modules |
| CI | `.github/workflows/ide-hosts.yml`, `python-publish.yml` | | Ubuntu only today. Repo is public, so macOS and Windows runners cost nothing |
| Decisions | `docs/adr/0003` (dual in-process ports), `0006` (goldens are the parity contract) | | 0003 is replaced by this plan |

Today a behaviour fix is written three times (AGENTS.md; `docs/TESTING.md` step 3), and the copies drift:
the plugins never passed exclude paths to their scan and read every file.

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
tools/parity/           differential harness (Python oracle vs Rust binary)
```
Deleted at the end: `ide/engine-ts/`, `ide/intellij/engine/`, the engine modules in `src/build_ai_context/`,
`ide/testdata/generate_goldens.py` (goldens are regenerated by the Rust CLI from then on).

### `baic serve` protocol (one process per IDE window)
- Transport: JSON lines over stdin/stdout. stdout carries protocol only; logs go to stderr.
- Handshake: first message `{"type":"hello","protocol":1,"client":"vscode 0.3.0"}`; server answers with
  `protocol`, `engine` version and capabilities. Mismatch -> the client shows "plugin and engine versions differ"
  and stops. Clients only ever start their bundled binary, never a `baic` on PATH.
- Requests carry `id`: `scan` (workspace, options) -> catalog summary held server-side; `select` (filters) ->
  counts plus a paged file list; `export` (selection, options) -> result paths; `tree`, `graph`; `cancel` (id).
- Events: `progress` (throttled to 10 per second, same text as CLI stage lines), `done`, `error`.
- Exports write into a temporary folder next to the target and rename on success, so a cancel, crash or kill
  leaves no half-written export.
- The client restarts the server once after a crash, then shows the error.
- Why a long-lived server and not one process per call: the panels re-run selection on every keystroke; without
  a server-held catalog the clients would either rescan each time (slow on large repos) or keep their own
  selection logic (the duplication this plan removes).

### Packaging
| Target | Rust triple | VS Code target | JetBrains folder | PyPI wheel |
| --- | --- | --- | --- | --- |
| macOS Apple silicon | aarch64-apple-darwin | darwin-arm64 | bin/darwin-arm64 | macosx arm64 |
| macOS Intel | x86_64-apple-darwin | darwin-x64 | bin/darwin-x64 | macosx x86_64 |
| Linux x64 | x86_64-unknown-linux-musl (static) | linux-x64, alpine-x64 | bin/linux-x64 | manylinux + musllinux x86_64 |
| Linux arm64 | aarch64-unknown-linux-musl (static) | linux-arm64, alpine-arm64 | bin/linux-arm64 | manylinux + musllinux aarch64 |
| Windows x64 | x86_64-pc-windows-msvc | win32-x64 | bin/windows-x64 | win_amd64 |
| Windows arm64 | aarch64-pc-windows-msvc | win32-arm64 | bin/windows-arm64 | win_arm64 |
- VS Code: one platform-specific VSIX per target (`vsce package --target`), plus a universal VSIX without a
  binary that shows "this platform is not supported yet" (Marketplace serves the matching one; Remote-SSH, WSL and
  containers get the remote side's target because of `extensionKind: workspace`).
- JetBrains: one zip with all binaries (about 6 x 3-5 MB). On first run copy the binary for this OS into a
  versioned folder under the IDE's system path, set the exec bit (zip extraction drops it) and start it from
  there, so a plugin update never fights a running or locked exe on Windows.
- macOS: ad-hoc sign at least (`codesign -s -`); arm64 binaries must be signed to run. Check Gatekeeper on the
  owner's Mac. Windows: note Defender risk for an unsigned exe; signing is Left for later unless it bites.
- PyPI 2.0.0: maturin `bindings = "bin"` wheels for the table above. For two releases also publish a
  `py3-none-any` wheel of the last Python engine as the fallback for other platforms (pip prefers a platform wheel)
  and as the rollback. `import build_ai_context` (the old Python API) ends in 2.0; say so in the changelog.

## Parity rules (what "same behaviour" means)
Python 1.3.0 (with the exclude-paths fix) is the oracle, run on **Python 3.12** with **pathspec 1.1.1** pinned.
- Text artifacts (bundles, manifest, prompt, overview, filetree, graph txt/json): byte for byte after normalizing
  timestamps (`\d{8}T\d{6}Z`, ISO times) and the project root.
- tar-gz payloads and `--split` parts: compressed bytes may differ (different deflate). Parity = the restored file
  set and bytes are identical, payload ≤ 19_900_000 bytes, every output file ≤ 19.7 MB, parts 19.5 to 19.7 MB
  except the last, part metadata identical.
- Decoding: try `utf-8` then `utf-8-sig` then `latin-1` in Python's order (a BOM is kept under `utf-8`); split lines
  exactly like `str.splitlines` (also `\v \f \x1c \x1d \x1e \x85 \u2028 \u2029`); hashes over the same line list.
- Ignore rules: port `scanner.py` rebasing of nested `.gitignore` into one spec and pathspec's gitwildmatch
  translation as they are, including forced paths re-including paths under ignored folders. Do not use git's own
  semantics (`.ignore`, global excludes, `.git/info/exclude`, hidden-file filters are all off).
- Regex: Python semantics where they differ (`$` before a final `\n`, case folding); a fixture corpus covers every
  redaction and secret pattern.
- Python code graph: the default install has no tree-sitter, so the oracle is `graph.py`'s `ast` engine
  (direct children of a class body only are methods; syntax errors give engine `error`) on Python 3.12, and the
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
- CLI flags to keep (all 30): `--all --binary-policy --categories --exclude-formats --exclude-paths --fancy-ui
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

## Decisions
| # | Question | Answer | By |
| --- | --- | --- | --- |
| D1 | Shared engine form | Rust core; CLI binary; plugins bundle it and call `baic serve` | owner, 2026-12-22 |
| D2 | Plugins need Python? | No. Binaries bundled per platform | owner, 2026-12-22 |
| D3 | CLI distribution | Rust `baic` on PyPI 2.0.0 via maturin bin wheels; Python fallback wheel for two releases | default |
| D4 | Ship the exclude-paths fix first | Yes, PR from `fix/exclude-paths-scan-prune` | default |
| D5 | Template for the port | Python code (oracle), not the TS port | review 1 |
| D6 | Optional `[graph]` tree-sitter engine for non-Python languages | Not in 2.0; note in changelog; Left for later | default |
| D7 | `--update-headers` | Keep and port in item 6 (CLI feature, 474 lines) | default |
| D8 | During migration (R12) | Fixes go to Python and get a parity fixture; Rust must match before its item closes | default |
| D9 | Outside review | Run before building; owner asked for it | owner, 2026-12-22 |

## Review
Review 1 (fresh read-only agent session, 2026-12-22). Findings and disposition:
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
Review 2: the owner's local agent, with `docs/REVIEW-PROMPT-rust-core.md`. Record its findings here the same way.

## Items (one commit each, in order; push after each)
1. **Parity harness and CLI-level tests (Python only).** `tools/parity/run.py`: runs two CLIs (paths given) over a
   corpus x flag matrix and diffs artifacts by the Parity rules; prints a table and exits non-zero on any diff.
   Corpus: `ide/testdata/workspaces/*`, new edge fixtures in `ide/testdata/workspaces/edge/` (nested `.gitignore`,
   forced path inside ignored and inside excluded folders, CRLF, BOM, latin-1, form feed and `\u2028`, binary
   formats, secrets, files over `--max-file-lines`, multi-chunk files, a generated tree/graph over 19.7 MB, a split
   payload over 40 MB, Windows-style names), plus local-only repos listed in `tools/parity/corpus.local.toml`
   (gitignored: the owner's repos and two pinned public repos). Convert the key `tests/` cases into CLI process
   tests in `tests/cli/` that take the binary path from `BAIC_BIN`. Check: harness Python-vs-Python is zero diff;
   CLI tests pass on Python.
2. **Cross-platform skeleton.** Cargo workspace, `baic --version`, `baic serve` handshake only, policy embedded.
   CI matrix builds every target in the Packaging table; packages a platform VSIX and the JetBrains zip carrying
   the stub binary; smoke job on ubuntu, macos-14 (arm64), macos-13 (x64) and windows runners starts the binary
   from the packaged plugin layout and completes the handshake (VS Code via `@vscode/test-electron`, JetBrains via
   a plugin test). Plugins still use their old engines; nothing ships. Check: all matrix jobs green.
3. **Core scan and selection.** decode, ignore, scan with prune, forced paths, formats, path-input splitting,
   select, exclusions. Rust CLI writes the catalog with a hidden `--debug-catalog json`; the harness compares it
   with the same dump from Python (added to Python in this item). Check: harness zero diff on scan/select.
4. **Filetree, graph and parts.** filetree, graph txt/json (Python ast emulation via tree-sitter-python, regex
   engines), `sizecap` parts; `--tree` and `--graph`. Check: harness zero diff; graph fixtures for PEP 695,
   syntax errors, nested classes, decorators, async.
5. **Export writers.** chunking, redact, binary policies, force-bundle, text bundles, manifest, prompt, overview,
   tar-gz payload, `--split`, `--restore`. Check: harness zero diff (tar-gz by restored content and invariants).
6. **Full CLI surface.** clap with all 30 flags and identical help text where practical, progress to stderr,
   wizard on a terminal, `--update-headers`, exit codes. maturin packaging in `python/`; pre-release
   `2.0.0a1` built in CI (not published). Check: harness zero diff on the full matrix; `tests/cli` pass against
   the Rust binary; pty wizard tests; CLI flows table in `docs/RELEASING.md`; owner's layout timing.
7. **VS Code on `baic serve`.** Full protocol in the core; the extension keeps its panel and settings and replaces
   every `engine-ts` call with protocol calls; delete `ide/engine-ts/`. Check: extension tests against the
   bundled binary; list every output change versus the old port (R7); owner's UI before/after on a Mac.
8. **JetBrains on `baic serve`.** Same for the Kotlin plugin; delete `ide/intellij/engine/`. Check: plugin tests;
   owner's check in IntelliJ IDEA and Android Studio on a Mac.
9. **Release and removal.** Publish workflows for PyPI wheels (plus the Python fallback wheel), platform VSIXs and
   the plugin zip; versions: CLI 2.0.0, IDE plugins 0.3.0. After a release that the owner confirms works, delete
   the Python engine modules and `generate_goldens.py` (goldens regenerate from the Rust CLI); ADR 0007 replaces
   ADR 0003; update README, AGENTS.md, TESTING.md, RELEASING.md and `ide/README.md` to "fix once in
   `crates/baic-core`". Check: clean installs on macOS, Linux and Windows of all three products.

## Where each check runs
| Check | Cloud Linux host (agent) | GitHub runners | Owner's Mac |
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
| 1 | Python-vs-Python harness is zero diff (harness itself is trusted) | TODO |
| 2 | R4 binary missing, wrong platform, exec bit lost, Gatekeeper, locked exe on update | TODO |
| 2 | R10 handshake with wrong protocol version is refused | TODO |
| 3 | R2 nested `.gitignore`, forced inside ignored, forced inside excluded, folder pattern without slash | TODO |
| 3 | R3 Windows separators and drive letters in `--paths` and `--exclude-paths` | TODO |
| 3 | R8 BOM, latin-1, CRLF, form feed, `\u2028` line counts and hashes | TODO |
| 3 | R12 exclude-paths prune behaves as on `fix/exclude-paths-scan-prune` | TODO |
| 4 | R1 filetree and graph bytes; parts at 19.7 MB; PEP 695 and syntax errors | TODO |
| 5 | R1 bundles, manifest, prompt, overview bytes; R9 tar-gz restore and caps; `--split` at 19_900_000 | TODO |
| 5 | R11 killed mid-export leaves no complete-looking output | TODO |
| 6 | R6 wizard keystrokes on a pty; non-terminal output identical; empty selection; missing paths | TODO |
| 7 | R7 every VS Code output change versus the old TS port is listed | TODO |
| 7 | R10 server crash restarts once; cancel stops a long scan | TODO |
| 8 | R7 every JetBrains output change versus the old Kotlin port is listed | TODO |
| 9 | R5 wheel per platform installs and runs `baic --help`; fallback wheel on an unlisted platform | TODO |

An item is done only when its rows here are filled with the test or observation, and each test for a risk fails
on the code before the item.

## Status
- [ ] 1 Parity harness and CLI-level tests
- [ ] 2 Cross-platform skeleton and plugin round-trip
- [ ] 3 Rust core: scan and selection
- [ ] 4 Rust core: filetree, graph, parts
- [ ] 5 Rust core: export writers
- [ ] 6 Rust CLI surface and PyPI packaging
- [ ] 7 VS Code on `baic serve`
- [ ] 8 JetBrains on `baic serve`
- [ ] 9 Release, removals, ADR 0007, docs

## Results
| Goal / Done-when line | Evidence | State |
| --- | --- | --- |
| | | |

## Done when
- [ ] Harness: zero diffs between Python 1.3.x and the Rust CLI over the full corpus and
  flag matrix; `cargo test` and `tests/cli` pass on Linux, macOS and Windows runners.
- [ ] Owner's layout (main app + 12,740 module files): `baic --all --exclude-paths modules/ --force-ignored
  --paths <graph> <tree>` selects the same files as Python, in 0.36 s or less.
- [ ] VS Code and JetBrains panels run on the bundled `baic serve` on a Mac with no Python on PATH;
  `ide/engine-ts/` and `ide/intellij/engine/` are deleted.
- [ ] `pip install build-ai-context` gives the Rust `baic` on every Packaging target; VSIXs and the plugin zip
  install and run on macOS, Linux and Windows.
- [ ] Python engine deleted; ADR 0007 replaces ADR 0003; docs say a fix is written once in `crates/baic-core`.

## Left for later
- Optional tree-sitter graph engine for non-Python languages (D6).
- Windows code signing and macOS notarization, if Defender or Gatekeeper block users.
- Homebrew formula and a standalone install script.
