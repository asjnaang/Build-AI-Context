# Plan: IDE and CLI export parity

Branch: `fix/ide-cli-export-parity` from `main` · Started: 2026-12-14

## Goal
Make the VS Code and IntelliJ Platform Hosts expose the CLI's export and restore behavior, including ignored-path exports and the options that change exported results. Keep path filtering responsive for multiple requested paths.

Non-goals: terminal-only controls (`--version`, `--non-interactive`, `--fancy-ui`, clipboard prompts), the maintenance-only `--update-headers` command, changes to user source data, push, PR, or merge.

## Done when
- [ ] Absolute paths inside a Workspace, including several ignored directories, produce the same Catalog and Selection in Python, TypeScript, and Kotlin; ignored and secret safety rules remain in force.
- [ ] Both Hosts can reproduce CLI `--all --paths`: all supported files plus selected ignored paths. The existing Paths filter remains a composed Selection filter.
- [ ] Both Hosts can set every export/restore option that changes results, and option combinations produce the same artifacts as the CLI.
- [ ] On a copy of the provided ignored output folders, the CLI and both IDE Hosts can export and restore selected files byte-for-byte; an empty or invalid Selection keeps Export disabled.
- [ ] The automated checks, CLI flows, IDE UI flows, and package checks in `docs/RELEASING.md` pass on the final tree. The Python and both IDE versions are bumped for the new behavior.

## Analysis
- Python converts absolute selections to Workspace-relative paths in `_normalize_selection_paths` (`src/build_ai_context/scanner.py:729-747`) and normalizes forced ignored paths before walking (`src/build_ai_context/scanner.py:376`).
- The TypeScript scanner only applies `posixRel` to forced paths (`ide/engine-ts/src/scan.ts:154`); Kotlin compares raw forced paths with relative catalog paths (`ide/intellij/engine/src/main/kotlin/com/buildaicontext/engine/Scan.kt:95`). Both therefore miss absolute paths that Python includes.
- CLI `--all --paths` adds explicit ignored content to the full Selection (`tests/test_large_file_cli.py:613-654`). The Hosts currently reuse their Paths Selection filter as the force-scan request, which narrows results instead of adding ignored paths to all results.
- Python path selection calls `Path.resolve()` for every catalog file inside each requested path loop (`src/build_ai_context/scanner.py:631-648`); the supplied CLI log was interrupted in that loop after about 36 seconds.
- Python carries source encoding through `FileChunk`, Bundle headers, and manifest records. The TypeScript and Kotlin `FileChunk` models drop that metadata, so the regenerated CLI golden exposes a text Bundle and manifest mismatch in both ports.
- The expanded golden comparison also shows that both IDE manifests omit `transported_files`, `transport_policy`, and transport summary counts; their scan skip reasons differ from the CLI for ignored secret-shaped paths.
- VS Code rescans when `forceIgnored` changes but only refreshes on a Paths edit (`ide/vscode/src/extension.ts:282-290`). IntelliJ scans when the checkbox changes (`ide/intellij/plugin/src/main/kotlin/com/buildaicontext/BaicPanel.kt:166-171`) but a Paths edit only updates Host state (`ide/intellij/plugin/src/main/kotlin/com/buildaicontext/BaicPanel.kt:126`).
- Existing CLI options include binary policy, excluded formats, and forced restore (`src/build_ai_context/cli.py:80-88, 145-160, 194-207`). The Hosts already expose most export options; those three are missing from the Host settings and controls. Restore engines already accept a force argument (`ide/engine-ts/src/gzip.ts:436`; Kotlin and Python counterparts).
- Existing Python tests cover absolute ignored paths (`tests/test_scanner.py:480-525`); the TypeScript and Kotlin scan tests cover only relative forced paths (`ide/engine-ts/test/scan.test.ts`, `ide/intellij/engine/src/test/kotlin/com/buildaicontext/engine/GzipExportTest.kt:122-131`). Golden outputs are the parity contract (`docs/adr/0006-golden-artifacts-are-the-parity-contract.md`); composed filters are intentional (`docs/adr/0005-composed-selection-filters.md`).
- Current release versions on `main`: Python `1.1.1`, VS Code `0.1.4`, IntelliJ `0.1.4`.
- Reuse: `_normalize_selection_paths`, current scan option plumbing, existing Host settings/configurable panels, `restoreExport(force=...)`, and shared fixtures under `ide/testdata/`.
- Risks: preserve exclusions and secret safety when force-including ignored paths; do not make an empty or out-of-Workspace path fall back to all files; forced restore must retain staged replacement safety; verify the IntelliJ path-field rescan does not launch a scan per keystroke.

## Decisions
| Question | Answer | By |
| --- | --- | --- |
| How broad is CLI parity? | All export-affecting CLI features in both Hosts; terminal-only and maintenance commands remain out of scope. | owner |
| Adversarial review | No external review. | owner |

## Review
None requested by the owner (2026-12-14).

## Items (one commit each)
1. Match the Python CLI Bundle and Manifest contract: carry source encoding through TypeScript and Kotlin chunks, add transport summaries, align forced-secret skip accounting, and refresh the generated goldens. · files: TypeScript/Kotlin scan/types/chunk/writers/tests, generated shared goldens, fix log. · check: full golden artifact comparison passes in both ports.
2. Match CLI path behavior in all engines and Hosts: normalize absolute ignored paths, give additive ignored-path inclusion its own Host input, rescan when those paths change, avoid repeated filesystem resolution, and add a Python-generated shared artifact fixture. · files: Python scanner/tests, TypeScript and Kotlin scan/select/tests, both Host panels/controllers, shared fixtures/goldens, fix log. · check: targeted Python, engine, and Host tests; a counted path-resolution regression; golden artifacts.
3. Expose the remaining export/restore options in both Hosts: binary policy, excluded formats, and forced restore, with matching engine behavior, validation, tests, docs, and fix log. · files: both Host settings/panels/controllers, TypeScript and Kotlin engines, shared fixtures/tests, docs. · check: targeted engine/Host tests and equivalent CLI/Host artifact comparison.
4. Bump Python and both IDE versions for the new behavior; record final evidence in this plan. · files: `pyproject.toml`, VS Code package/lockfile, IntelliJ `gradle.properties`, this plan. · check: version sync and full release-runbook sanity checks.

## Variant paths
| Item | Path (fresh, resumed, rebuilt, legacy data, empty input, killed mid-run, gate bypass, span start/end) | Test or observation |
| --- | --- | --- |
| 1 | Fresh text and binary source chunks; ignored secret-shaped paths; legacy fixture outputs without encoding metadata; rebuilt Bundle and Manifest golden from current Python CLI. | Pending |
| 2 | Relative Selection path; absolute path under Workspace; multiple ignored directories; `--all` plus additive ignored paths; force ignored off/on; paths edited before/after enabling; empty and missing paths; cancellation during scan; `.git` and secret paths remain excluded. Measure path-filter start through returned Selection. | Pending |
| 3 | Default settings; each binary policy; text/gzip combinations; excluded format patterns; force restore to empty and occupied destinations; source/destination overlap; settings restored from defaults. | Pending |
| 4 | All three versions remain aligned with release rules; build and inspect both IDE packages and Python distribution. | Pending |

## Status
- [x] 1 Match chunk encoding metadata and text Bundle output to the CLI.
- [x] 2 Match CLI path behavior in all engines and Hosts (engine goldens; Host UI flow on real data still pending).
- [x] 3 Binary formats and binary policy in both engines (shared `binary-formats` goldens), `baic.binaryPolicy` / IntelliJ binary policy setting, confirmed forced restore in both Hosts. Merged `feat/cli-export-progress` first (`26fe042`).
- [x] 4 IDE plugins bumped to 0.2.0; Python stays at the unreleased 1.2.0 from the merged progress branch.
- [x] 5a Real-data-copy IDE UI flows in both Hosts (screenshots kept locally).
- [ ] 5b Local UI recording; release-runbook package checks.

## Results
| Goal / Done-when line | Evidence | State |
| --- | --- | --- |
| Absolute ignored paths and responsive selection | `forced-paths` golden passes in TS and Kotlin; on `main` TS returned only `main.py` | verified in both Hosts on a real-data copy |
| Host options match CLI artifacts | `binary-formats` include/compressed-only goldens pass in TS and Kotlin; on `main` TS skipped both as `binary` | verified in both Hosts on a real-data copy |
| Real-data-copy CLI and IDE flows, restores, release checks, version sync | Same CLI options on a real-workspace copy: before the fix both Hosts showed 0 results with Export disabled; after it, VS Code and Android Studio both showed 697 results and exported the CLI's 697 paths; a CLI restore of each IDE export matched its source byte for byte (106 pdf/gz). The UI runs found and fixed the stale-scan race and the IntelliJ gitignored-directory bug. | UI and restore verified; recording and package checks pending |

## Left for later
- None identified.
