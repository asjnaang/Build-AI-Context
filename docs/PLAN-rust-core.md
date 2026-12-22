# Plan: one Rust core for the CLI and both IDE plugins

Branch: `claude/project-thread-vy7cnw` from `main` (8d38b05) · Started: 2026-12-22

## Goal
One engine, written once in Rust, does every scan, selection, filetree, code graph and export. The `baic` CLI is
that engine's binary; the VS Code and JetBrains plugins are thin interfaces that run the same binary
(`baic serve`). No second or third copy of engine logic remains, so a fix lands in one place.

Non-goals: new export features; changing the export format, the `--split` cap (19_900_000) or the 19.7 MB output
cap; new IDE features. Behaviour stays as on `main` plus the `--exclude-paths` prune already on this branch.

## Done when
- [ ] `cargo test` passes; the Rust CLI reproduces every golden in `ide/testdata/golden/` byte for byte
  (timestamps normalized) and the CLI flows table in `docs/RELEASING.md`.
- [ ] Owner's layout (main app + 12,740 module files): `--all --exclude-paths modules/ --force-ignored --paths
  <graph> <tree>` selects the same files as the Python CLI, at least as fast (0.36 s today).
- [ ] VS Code and JetBrains panels run on `baic serve`; `ide/engine-ts/` and `ide/intellij/engine/` are deleted.
- [ ] `pip install build-ai-context` installs the Rust `baic` (wheels per platform); VSIX and plugin zip carry the
  binary for each platform; CI builds macOS arm64/x64, Linux x64/arm64, Windows x64.
- [ ] Python engine modules deleted; ADR 0007 supersedes ADR 0003; README, TESTING and RELEASING updated.

## Analysis
- Today: Python CLI 6,811 lines (`src/build_ai_context/`), TypeScript port 2,848 (`ide/engine-ts/src/`), Kotlin
  port 3,120 (`ide/intellij/engine/`); parity is held only by goldens (ADR 0006). Every behaviour fix is written
  three times (AGENTS.md, docs/TESTING.md step 3).
- ADR 0003 rejected shelling out to Python (IDE users would need Python) and a Rust binary for rewrite cost. A
  bundled Rust binary removes the Python need, so the remaining cost is the rewrite itself.
- The TypeScript port is the smallest full engine (scan, select, filetree, graph incl. a Python-AST emulation,
  text and tar-gz writers, redact, chunking) and is the template for the Rust core; the Python CLI adds the
  interactive wizard, progress, `--tree/--graph` parts (`sizecap.py`), `--split`, restore and update-headers.
- Reuse: `ide/policy/policy.json` (loaded by the core), goldens and `path-input-cases.json` as Rust tests;
  `ignore` crate (ripgrep's walker: nested .gitignore, parallel) for scanning.
- Pattern: Ruff and uv ship a Rust binary through PyPI wheels (maturin `bindings = "bin"`); Ruff's VS Code
  extension bundles the binary per platform and talks to it over stdio.
- R1: a byte-level difference in bundles, manifest, filetree or graph breaks agents' expectations.
- R2: nested .gitignore and forced-path rules differ between the `ignore` crate and pathspec.
- R3: Windows paths (separators, drive letters) in selection and manifests.
- R4: IDE cannot find or start the binary (wrong platform, quarantine on macOS, permissions).
- R5: users who installed with pip lose `baic` if a wheel is missing for their platform.
- R6: interactive wizard and progress output change look and keystrokes.

## Decisions
| Question | Answer | By |
| --- | --- | --- |
| Shared engine form | Rust core, CLI binary, plugins call `baic serve` | owner, 2026-12-22 |
| CLI distribution | Rust binary on PyPI via maturin (same package name and `baic` command) | pending owner |
| Current CLI fix | Ship as its own PR first | pending owner |
| Adversarial review | Recommend no; goldens and CI are the check | pending owner |

## Review
None yet.

## Items (one commit each)
1. Rust workspace (`crates/baic-core`, `crates/baic`), policy loading, scan (prune, gitignore, forced paths,
   formats) and selection, with golden scan/select and path-input tests.
2. Filetree, code graph (txt/json), 19.7 MB part splitting; `--tree`/`--graph` match goldens.
3. Export writers: text bundles, manifest, prompt, overview, redact, chunking, tar-gz payload, `--split`, restore.
4. Full CLI surface: every flag, progress, interactive wizard, update-headers; CLI flows table passes; Python
   black-box tests ported.
5. `baic serve` (JSON lines over stdio) and the VS Code thin client; delete `ide/engine-ts/`.
6. JetBrains thin client; delete `ide/intellij/engine/`.
7. Packaging and CI (PyPI wheels, per-platform VSIX, plugin zip with binaries); delete Python engine; ADR 0007; docs.

## Variant paths
| Item | Path | Test or observation |
| --- | --- | --- |
| 1 | R2 nested .gitignore, forced path inside ignored and inside excluded folder | TODO |
| 1 | R3 Windows separators | TODO |
| 2 | R1 filetree/graph bytes vs goldens; parts at 19.7 MB | TODO |
| 3 | R1 bundles/manifest/prompt vs goldens; `--split` at 19_900_000 | TODO |
| 4 | R6 wizard keystrokes, empty selection, missing paths | TODO |
| 5 | R4 binary missing or wrong platform in VS Code | TODO |
| 6 | R4 binary missing or wrong platform in JetBrains | TODO |
| 7 | R5 wheel per platform installs and runs `baic --help` | TODO |

## Status
- [ ] 1 Rust core: scan and selection
- [ ] 2 Rust core: filetree, graph, parts
- [ ] 3 Rust core: export writers
- [ ] 4 Rust CLI surface
- [ ] 5 VS Code on `baic serve`
- [ ] 6 JetBrains on `baic serve`
- [ ] 7 Packaging, CI, removals, docs

## Results
| Goal / Done-when line | Evidence | State |
| --- | --- | --- |
| | | |

## Left for later
- Homebrew formula and a standalone install script.
