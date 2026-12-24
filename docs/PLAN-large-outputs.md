# Plan: keep every output under 19.7 MB

> Updated 2026-12-24: the limit is now 19.9 MB (19,900,000 bytes) for every generated file, parts are 19.7 to
> 19.9 MB, splitting is the default, and `--no-split` writes a single file. `--split` is still accepted and changes
> nothing. Text bundles have the same byte limit. The text below records the first version of this work.

Status: item 1 done (CLI --tree/--graph capped, tested); items 2-4 open.

## Goal
On a large codebase, or a parent folder holding many repos or modules, no file BAIC writes may exceed
19.7 MB (19,700,000 bytes). When an output is larger, it is written as parts of 19.5 to 19.7 MB each
(the last part may be smaller). `--split` must work for the file tree and the code graph. Graph and tree
generation must be faster on large inputs and show live progress so the terminal never looks stuck.

Non-goals: changing what the graph or tree contains; changing restore of existing payloads.

## Done when
- A synthetic multi-repo folder whose tree and JSON/TXT graph exceed 20 MB produces only files of at most
  19,700,000 bytes; every part but the last is at least 19,500,000 bytes.
- Each JSON graph part parses on its own and carries the header fields plus `part: {index, count}`;
  concatenating the parts' `catalog` and `imports` arrays equals the unsplit graph.
- Each tree part repeats `root:` and `file_count:` and adds `part: i/N`; the union of `paths:` equals the
  unsplit tree.
- `--split` with `--tree`/`--graph` no longer has no effect (test fails on current main).
- Graph generation on the synthetic folder is measurably faster than on main (before/after timings
  recorded), and a live stage with `done/total` updates covers extraction, ranking and writing.
- Python, TypeScript engine and Kotlin engine suites pass (docs/TESTING.md).

## Analysis (evidence)
- Root cause of "--split did nothing": `cli.py` `run_quick_artifacts` (around lines 350-410) never reads
  `args.split`; it writes the tree and graph with one `write_text` each and no size check.
  `--split` only reaches the tar-gz transport (`writing.py` around 505-760, `exporter.py:277`).
- Current split cap is 19.9 MB, not 19.7: `writing.py:368`, `exporter.py:278`, `cli.py:158`,
  `ide/engine-ts/src/gzip.ts:20`, `ide/intellij/engine/.../Gzip.kt:157`, README lines 147 and 188,
  VS Code and IntelliJ setting labels. The packer (best-fit decreasing plus rebalancing,
  `writing.py` around 650-720) has no 19.5 MB floor: it balances parts, so parts can sit well below it.
- The export path embeds the full file tree in bundle 1 (`ide/engine-ts/src/write.ts:222`, Python
  equivalent in `writing.py`), so a huge tree also inflates bundle 1.
- Graph speed: `graph.generate_graph` (`graph.py:64`) parses files one by one with no progress callback;
  after the scan stage nothing is shown until the file is written. `_pagerank` is O(rounds x (n+E)),
  fine. Main costs to measure: per-file tree-sitter/AST extraction (parallelisable with a process pool),
  `"\n".join(source.lines)` per file, and `json.dumps(indent=2)` of one huge object.
- Last week's progress fix to follow: commit bda045a (`cli_progress.ExportProgress.stage`,
  `ProgressStage.update(done, total, detail)` at most ten times a second).
- The IDE engines write standalone tree and graph too (`writeStandaloneFiletree`, `writeStandaloneGraph`
  in `ide/engine-ts/src/write.ts`, Kotlin `Write.kt`), so the cap is a format change for all three engines.

## Risks
- R1: a single catalog entry larger than 200 KB stops a part reaching 19.5 MB; split its symbols across parts.
- R2: a 19.5 MB floor for tar-gz payloads needs file pieces small enough to fill parts; current members go
  up to 3/8 of a payload. Changing piece size changes payload layout in all three engines and the goldens.
- R3: multi-byte UTF-8 paths: measure parts in encoded bytes, never in characters.

## Items (one commit each)
1. Shared size-capped writer for text and JSON outputs (19.5-19.7 MB parts, byte-exact), used by the CLI
   tree and graph, standalone and inside exports; `--split` honoured; tests with two oversize outputs.
2. Graph and tree speed plus live progress: extraction progress (`done/total`), optional parallel
   extraction, streamed formatting; before/after timings on the synthetic folder.
3. Dropped: the owner keeps the tar-gz `--split` payload cap at 19,900,000 bytes, which works in use.
4. Same tree/graph cap in engine-ts and the IntelliJ engine with shared goldens.

## Decisions
- Outputs over the cap are always split, with or without `--split` (the owner: no file may cross 19.7 MB).
- MB means 1,000,000 bytes, matching the existing 19.9 MB cap.

## Open questions for the owner
- Adversarial review of this plan before building: recommended no (cost), unless items 3-4 are taken on.

## Results so far (item 1)
- Synthetic folder: 20 repos x 600 Python files (12,000 files, 49 MB). `baic --graph --tree --format json`:
  main wrote one 88,290,177-byte graph; this branch writes 5 parts of 19,697,613-19,698,145 bytes plus a
  9,499,813-byte last part, valid JSON each, with catalog and imports equal to main's. Wall time 9.8 s on
  main vs 10.6 s here (graph stage 6.2 s; scan about 4 s dominates). Live `done/total` progress now covers
  graph extraction.
- Local repos: the parent folder of the owner's cloned repos (10,277 files) gives a 16,727,036-byte JSON graph
  and a 764,091-byte tree, both under the cap, so each stays one file. A `--split` export of one repo restores
  with every restored file identical to the source; the 19.9 MB transport cap is unchanged.
- Python suite: 369 passed (361 before). New `tests/test_output_cap.py` CLI case fails on main.
- Not yet: speed-up (parallel extraction), the filetree embedded in text bundles, IDE engines.

## Left for later
- Manifest JSON size on folders with hundreds of thousands of files (not yet measured).
