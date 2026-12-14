# Plan: CLI progress for long exports

Branch: `readme-makeover` from `main` (`3a6f20d`) · Started: 2026-12-14

## Goal
Make long CLI exports clearly show what is working, with useful progress where totals are known and an elapsed spinner where they are not. Measure the existing reader and compression paths separately before choosing any speed change, and correct README claims about split payloads and secret handling found during review.

Non-goals: change the export format or IDE hosts, or rewrite the engine in Rust without a measured bottleneck and material gain.

## Done when
- [x] Owner approves the numbered terminal behavior rules below (owner's instruction to proceed on 2026-12-14).
- [x] README accurately qualifies split payload counts and filename-based secret exclusions.
- [x] CLI progress stays visible during scan, preparation, and write/compression; TTY and redirected output are readable and do not invent a percentage.
- [x] Existing export bytes/manifest behavior stays the same; focused tests and full Python suite pass.
- [x] Separate copied workloads exercise the 32+ snapshot-reader path and large split compression. Record actual reader/fallback, exact content and split settings, stage timings, and before/after observations.
- [x] Apply the required Python minor version bump in its own commit and complete the CLI checks in `docs/RELEASING.md` that apply to this CLI-only change.

## Analysis
- CLI prints scan, detected, and selected messages, then synchronously chunks/packs/writes without interim status (`src/build_ai_context/cli.py:435-620`).
- Scan walks directories, accumulates candidates, and reads snapshots before returning; it has no progress callback (`src/build_ai_context/scanner.py:208-227`, `354-471`).
- TAR/gzip export compresses source data and split members in the writer (`src/build_ai_context/writing.py:449-460`, `545-566`).
- Rich is already a runtime dependency; `CodeExporter` has an optional Rich console (`pyproject.toml:40`, `src/build_ai_context/exporter.py:25-58`).
- Snapshot reading already uses the optional Rust `baic_native` reader for 32+ files, with a threaded Python fallback (`src/build_ai_context/scanner.py:199-227`). Existing tests check Python/Rust reader equivalence and split compression count/level (`tests/test_scale.py:110-124`, `tests/test_split_performance.py:10-98`). Gzip is already level 1 for unsplit payloads and level 4 per split member (`src/build_ai_context/writing.py:31-32`).
- Benchmark fixtures are isolated under `/tmp/baic-cli-progress-fixtures`: 64 `.py` files with 1 MiB each of repeated `# fixed benchmark input\nvalue = 42\n` text, unsplit tar-gz; and one 48 MiB `.pdf` consisting of a fixed header plus deterministic pseudo-random bytes (`Random(424242)`), with `--transport tar-gz --split`. The 64-file workload crosses the `>=32` snapshot-reader threshold. In all runs here `baic_native` was unavailable, so the 64-file scan used the Python thread-pool fallback; the one-file workload used the Python single-file path. No Rust crate/module is present in this checkout.
- Repeated end-to-end before/after measurements (three runs per workload, same fixtures): for 64 files, baseline median was 0.1706 s total (0.0611 s scan, 0.0991 s write), versus 0.1628 s (0.0580 s scan, 0.0954 s write) with progress; each produced one payload and restored byte-for-byte. For the 48 MiB split PDF, baseline median was 1.4963 s total (0.0284 s scan, 1.4660 s write), versus 1.5186 s (0.0281 s scan, 1.4865 s write); each produced four payloads and restored byte-for-byte. Run-to-run spread exceeded these small differences, so this does not show a material speed change. Initial baseline/post single samples and exact hashes remain in `/tmp/baic_cli_progress_baseline.json` and `/tmp/baic_cli_progress_after_final.json`.
- Split compression level experiment on the same 48 MiB PDF, three runs each: level 4 median 1.4441 s end-to-end; level 1 median 1.3444 s (6.9% faster), with four payloads, largest payload 19,814,768 bytes under the 19,900,000-byte cap, and exact restore on every run. This misses the predeclared 15% threshold, so retain level 4. The result is specific to this input profile and is not a reason to trade payload headroom for a small gain.
- The source tree has no Rust crate/module; the optional reader import is absent here and its parity test skips without an installed extension. This benchmark can evaluate the Python fallback and compression path, but cannot compare an active Rust implementation on this machine.
- Reuse: the existing Rich console, scanner snapshot flow, and writer's known file/member counts.
- Risks: status updates must not distort timings, flood redirected logs, hide exceptions, or imply a false ETA; output format and non-CLI APIs must stay unchanged.
- The run log mentioned in the request was not attached. Verification uses isolated synthetic workspaces; behavior on that other repo remains unverified without its log/data.
- Review report validated all four findings. The first README claim ignored the existing split transport (`README.md:540-544`, writer `writing.py:449-566`); the second confused filename-based path exclusions with content redaction (`README.md:331-385`, scanner `scanner.py:354-471`). The release runbook requires a Python bump for `src/build_ai_context/` and a minor bump for new behavior, as its own commit (`docs/RELEASING.md:61-75`). The old benchmark had no workload sizes, content profile, split setting, or proof of which reader executed.
- Process errors: I used truncated release-runbook output and did not verify README claims before listing it as a change; I also wrote a benchmark criterion without its path-triggering inputs or runtime-path evidence. Fix: inspect exact rule/claim ranges before planning, and specify workload, threshold, content, mode and observed implementation for every architecture benchmark.

## Decisions
| Question | Answer | By |
| --- | --- | --- |
| Which host gets the progress change? | Python CLI only; the symptom is terminal output and no export-format behavior changes. | default |
| What architecture change is justified now? | None yet. Benchmark existing Rust snapshot reader and Python/zlib pipeline before proposing more native code. | default |
| How to handle the missing run log? | Verify with isolated workloads and report the other-repo limitation. | default |
| Should split compression change from level 4? | Keep level 4. Level 1 was 6.9% faster on the measured 48 MiB PDF, below the 15% threshold; both made four payloads and restored exactly, with level 1's largest payload at 19,814,768 bytes. | measured |

## Terminal behavior rules (approval required before implementation)
1. During CLI export, show the current stage: scanning, preparing bundles, or writing/compressing the export.
2. For unknown-duration work, use a live spinner with elapsed time on a TTY. For measurable work, show truthful file/byte/payload counts and the current relative path where useful.
3. For redirected output, emit concise stage start/completion lines with elapsed time; do not emit ANSI animation or repeated per-file noise.
4. On completion or failure, stop the live status cleanly and preserve existing errors, outputs, and exit codes.
5. Keep selection, artifact bytes, manifest, restore behavior, and both IDE hosts unchanged.
Success means a user can tell which work is active and see it advance on long/multi-file work, while a single huge file still has an elapsed heartbeat and no misleading percentage.

## Review
Owner supplied an independent review report on 2026-12-14; all findings accepted. README claim fixes are item 1, progress and specified benchmarks are item 2, and the required Python minor bump is item 3. The owner authorized proceeding with the approved behavior rules.

## Items (one commit each)
1. Correct README payload-count and automatic-secret wording. Files: `README.md`, `docs/FIX-LOG.md`. Check: verify wording against split writer, scanner exclusion rules, and redaction behavior.
2. Add truthful live progress to the Python CLI's scan, chunk preparation, and write path. Benchmark two isolated workloads before/after: (a) 64 supported 1 MiB `.py` files to cross the `>=32` snapshot-reader threshold, recording whether the native reader actually ran or Python fallback was used; (b) one 48 MiB deterministic incompressible `.pdf` with `--transport tar-gz --split` to exercise multi-payload compression. Compare split compression levels 1 and 4 on (b), three runs each, and adopt level 1 only if it meets the decision threshold above. Record stage/end-to-end timings and artifact validation. Update focused tests, user docs, and `docs/FIX-LOG.md`. Files: `src/build_ai_context/cli.py`, `src/build_ai_context/cli_progress.py`, `src/build_ai_context/chunking.py`, `src/build_ai_context/scanner.py`, `src/build_ai_context/writing.py`, relevant tests, `README.md`, `docs/FIX-LOG.md`. Check: focused progress tests, full Python suite via `agentic-run`, CLI observation on isolated workspaces.
3. Bump only the Python package for the new CLI behavior, using the minor version required by `docs/RELEASING.md`, as a separate release commit after implementation. Files: `pyproject.toml`. Check: metadata version validation and required CLI sanity checks.

## Variant paths
| Item | Path (fresh, resumed, rebuilt, legacy data, empty input, killed mid-run, gate bypass, span start/end) | Test or observation |
| --- | --- | --- |
| 1 | Split and unsplit wording; secret-like paths vs inline credentials | Verified README wording against `src/build_ai_context/writing.py:449-566`, `src/build_ai_context/scanner.py:109`, `ide/policy/policy.json:204-223`, and `src/build_ai_context/redact.py:109`; `git diff --check` passed. |
| 2 | TTY multi-payload export and redirected output | TTY showed spinner/elapsed time, compression advancing 0/7→7/7 and payload writing 0/4→4/4; completed in 1.5 s. Redirected gzip, text, and path/task exports printed concise elapsed stage summaries; the 14.5 s text export reported 111 chunks/bundles. |
| 2 | Single 48 MiB file where progress could appear stuck | TTY showed the current `database.pdf` and determinate split-member/payload counts; the spinner remained active. No percentage was shown for unknown-total work. |
| 2 | Empty workspace and export failure | Empty-workspace and failure/interrupt behavior covered by progress tests; the KeyboardInterrupt test confirms status closure and preserves the interrupt. |
| 2 | Existing callers with no progress callback / non-CLI API | Focused tests verify callback-free behavior remains compatible. |
| 2 | 64 x 1 MiB supported `.py` files; unsplit tar-gz; reader threshold is 32 | Three-run median: baseline 0.1706 s total (0.0611 scan, 0.0991 write); after 0.1628 s (0.0580 scan, 0.0954 write). One payload, exact restore. Native module unavailable; Python thread-pool fallback ran. Differences are within run-to-run spread. |
| 2 | One 48 MiB deterministic incompressible `.pdf`; `--transport tar-gz --split` | Three-run median: baseline 1.4963 s total (0.0284 scan, 1.4660 write); after 1.5186 s (0.0281 scan, 1.4865 write). Four payloads, exact restore; no material speed change. |
| 2 | Same 48 MiB `.pdf` and split settings; compression level 4 vs 1, three runs each | Level 4 median 1.4441 s; level 1 1.3444 s (6.9% faster), four payloads and exact restore both; max payload 19,814,768/19,900,000 bytes. Kept level 4 because the gain misses 15%. |
| 3 | Python distribution version | `pyproject.toml` is 1.2.0; wheel and sdist built, strict Twine check passed, and the version bump is staged for its separate release commit. Python 3.9 is unavailable on this machine, so the full Python suite ran on 3.13. |

## Status
- [x] 1 Correct README payload and secret claims (commit subject: `Qualify README export behavior claims`).
- [x] 2 Add truthful CLI progress and measure reader/compression paths (commit subject: `Show live progress during CLI exports`).
- [x] 3 Bump Python package version in a separate release commit (commit subject: `Release build-ai-context 1.2.0`).

## Results
| Goal / Done-when line | Evidence | State |
| --- | --- | --- |
| README accuracy | README clarifies split payload count and path-based exclusions; content redaction details match implementation. `git diff --check` passed. | done |
| CLI progress rules | Approved by owner in this turn. | done |
| CLI progress / tests | Focused suite: 14 passed. Full Python suite: 347 passed, 1 skipped. TTY and redirected CLI flows passed; gzip restore matched the 50,331,648-byte source exactly. | done |
| Reader/compression benchmark | Explicit 64-file and 48 MiB split workloads; actual Python fallback recorded; before/after artifact restore passed. Rust reader unavailable; compression level 1 below 15% adoption threshold. | done |
| Python version bump and release checks | `pyproject.toml` 1.2.0; wheel/sdist build and strict Twine checks passed. Python tests: 347 passed, 1 skipped on Python 3.13. TypeScript engine: 28 passed; VS Code: 17 passed and package check passed; JetBrains tests/build and package check passed. CLI gzip, text/redaction, path/task, tree/graph, and restore flows passed on isolated fixtures; restore was byte-identical. Python 3.9 is not installed locally. | done |

## Left for later
- Rust rewrite or additional native modules: defer unless the measured pipeline identifies Python work as a material bottleneck and a representative benchmark shows a meaningful end-to-end gain.
