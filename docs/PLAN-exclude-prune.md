# Plan: skip excluded paths during the scan

Branch: `fix/exclude-paths-scan-prune` from `main` (8d38b05) · Started: 2026-12-22

## Goal
`--exclude-paths` (CLI) and the Exclude paths field (VS Code, JetBrains) skip an existing file or folder during
the scan: it is never walked or read, also with `--force-ignored`. Same rule in all three engines.

Non-goals: restructuring into one shared engine (options go to the owner first); gitignore pruning in the IDE
walkers; changing the `--split` cap (19_900_000) or the 19.7 MB output cap.

## Done when
- [x] Owner's command (`--all --exclude-paths modules/ --force-ignored --paths <graph> <tree>`) on a main app with
  12,740 module files never walks or reads `modules/` and selects the same files as `main`; timed before/after.
- [x] CLI tests that fail on `main` pass; full Python suite passes.
- [ ] engine-ts and IntelliJ engine prune excluded paths (and default-excluded folders) in the walk; hosts pass
  exclude paths into the scan and rescan when they change; engine tests and goldens pass.
- [ ] Shared-engine options compared and put to the owner.

## Analysis
- CLI walked and read every file, then dropped `--exclude-paths` after selection (`scanner.py` `exclude_files`,
  `cli.py` "Applying selection and exclusions").
- IDE hosts never pass exclude paths to `scan()` (`vscode/src/extension.ts` `scanOptions`, `BaicController.kt`
  `ScanOptions(...)`); both engines walk every file, `.git` and `node_modules` included (`scan.ts` `walkFiles`,
  `Scan.kt` `walkFiles`), and read each non-skipped file.
- Reuse: `expand_explicit_path_inputs`, `_normalize_selection_paths`, `exclude_files` for leftover inputs.
- R1: a bare name like `Notes.kt` or a missing path must still match after the scan as before.
- R2: an excluded folder holding a `--force-ignored` path: exclusion must win (as it did after selection).
- R3: absolute paths, and paths outside the root, must not prune anything wrong.
- R4: manifest `selection.excluded_paths` now lists the excluded path, not every file under it.
- R5: `--tree`/`--graph` ignored `--exclude-paths` in the CLI while the IDE scan dropped them.

## Decisions
| Question | Answer | By |
| --- | --- | --- |
| Manifest `excluded_paths` for a pruned folder | The folder path (`modules`), not thousands of file names | default |
| Excluded folders in the filetree | Left out (they are not scanned); matches the IDE behaviour | default |
| Adversarial review | Not run; asked in the report, recommend no | default |

## Review
None requested.

## Items (one commit each)
1. CLI prunes excluded paths in the walk · files: `scanner.py`, `cli.py`, `exporter.py`, README · check: new tests
2. IDE engines and hosts prune excluded and default-excluded folders · files: `engine-ts/src/scan.ts`,
   `vscode/src/extension.ts`, `intellij/engine/.../Scan.kt`, `BaicController.kt` · check: engine tests, goldens

## Variant paths
| Item | Path | Test or observation |
| --- | --- | --- |
| 1 | owner's layout, folder excluded with --force-ignored (R2) | `test_excluded_folder_is_never_walked_or_read`; mainapp run 15.67 s → 0.36 s, same 21 files |
| 1 | absolute path, file path, bare name, missing path (R1, R3) | `test_exclude_paths_mixes_pruned_and_name_matches` |
| 1 | manifest records the folder (R4) | `test_cli_exclusions_apply_after_path_selection_and_are_recorded` updated |
| 1 | --tree with --exclude-paths (R5) | `test_tree_honours_exclude_paths` |
| 1 | cached rescan loop (interactive "export more") | same `args`, prune list recomputed each pass (`run_exporter`) |
| 2 | engine walk prunes excluded and default-excluded folders, forced paths kept | TODO |

`python3 <skill>/scripts/plan_check.py <this file>` must pass before each item commit.

## Status
- [x] 1 Skip --exclude-paths during the CLI scan
- [ ] 2 IDE engines skip excluded and default-excluded folders during the scan

## Results
| Goal / Done-when line | Evidence | State |
| --- | --- | --- |
| CLI | tests above; 372 Python tests pass; mainapp timing | done |

## Left for later
- IDE walkers still read nested `.gitignore` only at the root (CLI reads every level): separate parity fix.
