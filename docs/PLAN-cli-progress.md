# Plan: CLI progress for long exports

Branch: `readme-makeover` from `main` (`3a6f20d`) · Started: 2026-12-14

## Goal
Make long CLI exports clearly show what is working, with useful progress where totals are known and an elapsed spinner where they are not. Measure the existing reader and compression paths separately before choosing any speed change, and correct README claims about split payloads and secret handling found during review.

Non-goals: change the export format or IDE hosts, or rewrite the engine in Rust without a measured bottleneck and material gain.

## Done when
- [x] Owner approves the numbered terminal behavior rules below (owner's instruction to proceed on 2026-12-14).
- [x] README accurately qualifies split payload counts and filename-based secret exclusions.
- [ ] CLI progress stays visible during scan, preparation, and write/compression; TTY and redirected output are readable and do not invent a percentage.
- [ ] Existing export bytes/manifest behavior stays the same; focused tests and full Python suite pass.
- [ ] Separate copied workloads exercise the 32+ snapshot-reader path and large split compression. Record actual reader/fallback, exact content and split settings, stage timings, and before/after observations.
- [ ] Apply the required Python minor version bump in its own commit and complete the CLI checks in `docs/RELEASING.md` that apply to this CLI-only change.

## Analysis
- CLI prints scan, detected, and selected messages, then synchronously chunks/packs/writes without interim status (`src/build_ai_context/cli.py:435-620`).
- Scan walks directories, accumulates candidates, and reads snapshots before returning; it has no progress callback (`src/build_ai_context/scanner.py:208-227`, `354-471`).
- TAR/gzip export compresses source data and split members in the writer (`src/build_ai_context/writing.py:449-460`, `545-566`).
- Rich is already a runtime dependency; `CodeExporter` has an optional Rich console (`pyproject.toml:40`, `src/build_ai_context/exporter.py:25-58`).
- Snapshot reading already uses the optional Rust `baic_native` reader for 32+ files, with a threaded Python fallback (`src/build_ai_context/scanner.py:199-227`). Existing tests check Python/Rust reader equivalence and split compression count/level (`tests/test_scale.py:110-124`, `tests/test_split_performance.py:10-98`). Gzip is already level 1 for unsplit payloads and level 4 per split member (`src/build_ai_context/writing.py:31-32`).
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
2. Add truthful live progress to the Python CLI's scan, preparation, and write path. Benchmark two isolated workloads before/after: (a) 64 supported 1 MiB `.py` files to cross the `>=32` snapshot-reader threshold, recording whether the native reader actually ran or Python fallback was used; (b) one 48 MiB deterministic incompressible `.pdf` with `--transport tar-gz --split` to exercise multi-payload compression. Record stage and end-to-end timings and artifact validation. Update focused tests, user docs, and `docs/FIX-LOG.md`. Files: `src/build_ai_context/cli.py`, `src/build_ai_context/exporter.py`, `src/build_ai_context/scanner.py`, `src/build_ai_context/writing.py`, relevant tests, `README.md`, `docs/FIX-LOG.md`. Check: focused progress tests, full Python suite via `agentic-run`, CLI observation on isolated workspaces.
3. Bump only the Python package for the new CLI behavior, using the minor version required by `docs/RELEASING.md`, as a separate release commit after implementation. Files: `pyproject.toml`. Check: metadata version validation and required CLI sanity checks.

## Variant paths
| Item | Path (fresh, resumed, rebuilt, legacy data, empty input, killed mid-run, gate bypass, span start/end) | Test or observation |
| --- | --- | --- |
| 1 | Split and unsplit wording; secret-like paths vs inline credentials | Verified README wording against `src/build_ai_context/writing.py:449-566`, `src/build_ai_context/scanner.py:109`, `ide/policy/policy.json:204-223`, and `src/build_ai_context/redact.py:109`; `git diff --check` passed. |
| 2 | TTY small/multi-file export and redirected output | Planned: verify active stages, elapsed time, counts, clean logs, and unchanged artifacts. |
| 2 | Single 48 MiB file where file-count progress cannot advance | Planned: verify elapsed spinner/current item and no false percentage. |
| 2 | Empty workspace and export failure | Planned: status closes cleanly; existing message and exit behavior remain intact. |
| 2 | Process interrupted during write | Planned: run on disposable output; confirm status exits and accurately describe partial-state behavior. |
| 2 | Existing callers with no progress callback / non-CLI API | Planned: focused tests prove no new output and identical result. |
| 2 | 64 x 1 MiB supported `.py` files; unsplit tar-gz; reader threshold is 32 | Planned: baseline and post-change scan/export timing; instrument actual native-reader invocation or record fallback explicitly. |
| 2 | One 48 MiB deterministic incompressible `.pdf`; `--transport tar-gz --split` | Planned: baseline and post-change scan, compression, payload-write and end-to-end timings; validate restored bytes and payload count. |
| 3 | Python distribution version | Planned: validate `pyproject.toml` is the intended minor version and release commit is separate. |

## Status
- [x] 1 Correct README payload and secret claims (commit subject: `Qualify README export behavior claims`).
- [ ] 2 Add truthful CLI progress and measure reader/compression paths.
- [ ] 3 Bump Python package version in a separate release commit.

## Results
| Goal / Done-when line | Evidence | State |
| --- | --- | --- |
| README accuracy | README clarifies split payload count and path-based exclusions; content redaction details match implementation. `git diff --check` passed. | done |
| CLI progress rules | Approved by owner in this turn. | done |
| CLI progress / tests | | not done |
| Reader/compression benchmark | | not done |
| Python version bump | | not done |

## Left for later
- Rust rewrite or additional native modules: defer unless the measured pipeline identifies Python work as a material bottleneck and a representative benchmark shows a meaningful end-to-end gain.
