Where: product · claude
Scope: product-only (README: AI-assistant steps and manifest name)

- Problem and cause. The README's AI-assistant steps described readable bundles as the main output and `tar-gz` as an opt-in, while `tar-gz` is the default; the example prompt named `MANIFEST.json`, but exports write `*_manifest_*.json`.
- Fix. The steps name the default payload, the optional `text` bundles and the real manifest pattern. The README makeover also adds a real VS Code clip, a CLI image drawn from a real run, one install table for the terminal, VS Code and JetBrains, and how plugin updates arrive.
- Verification. Defaults checked in `cli.py`; manifest pattern in `restore.py` and in a real export. Anchors and relative links checked by script.
- Commit. This change.

Where: product · claude
Scope: product-only (Paths input in the CLI, VS Code and IntelliJ: pasted folders, names with spaces, unmatched paths)

- Problem and cause. Pasted Paths could leave the user's folders out of **Files selected** with no message. A saved "Ignored paths to add" setting replaced the pasted Paths in the ignored-folder scan, so pasting five folders when the setting held one selected that one folder; both IDEs split Paths on every space, which broke folder names containing a space; paths that matched nothing (a typo, a folder outside the workspace, an ignored folder with Include ignored paths unticked) were dropped silently in all three products, and the CLI exported nothing when a missing path shared a value with a valid one. In 0.2.0, a paste applied only after Enter or focus loss, so code files stayed selected.
- Fix. One Paths splitter in all three engines (line breaks, commas and semicolons always separate; spaces separate except inside the longest existing path), checked by shared cases in `ide/testdata/path-input-cases.json`. With Include ignored paths ticked, the scan forces the saved setting plus the pasted Paths, and a Paths change rescans when it names a new folder. Unmatched paths are named under the panel status in both IDEs, and the CLI warns and records them in `missing_paths`.
- Verification. New Python, TypeScript and Kotlin tests; the Python ones fail on `main`. In an isolated VS Code on a copy of the reporting workspace with its own settings, pasting five output folders without Enter: 0.2.0 kept 1118 files selected, 705 of them source; 0.2.1 with a one-folder setting selected 28 files from one folder; 0.2.2 selects the 413 files of the five folders only, keeps a folder name with a space, and names missing paths. Android Studio UI not verified: the isolated instance exposed no accessibility tree (window off the active Space); IntelliJ behaviour is covered by the Kotlin engine tests and the plugin builds.
- Commit. This change.

Where: product · claude
Scope: product-only (IntelliJ engine `.gitignore` directory patterns)

- Problem and cause. A `.gitignore` pattern without a trailing slash, such as `.claude`, compiled to a regex anchored at the end of the name, so the Kotlin engine skipped the directory entry but still exported the files beneath it. The CLI and the TypeScript engine ignore the whole directory, as git does.
- Fix. Every rule also matches paths beneath the matched name.
- Verification. New `GitIgnoreDirectoryRuleTest` failed before the fix and passes after; all 40 IntelliJ engine and plugin tests pass. In Android Studio on a copy of a real workspace, the export carried `.claude/launch.json` and `.claude/settings.local.json` that the CLI left out.
- Commit. This change.

Where: product · claude
Scope: product-only (VS Code and IntelliJ Host rescans)

- Problem and cause. Every option change starts a catalog scan. In VS Code, an older scan that finished last overwrote the newer result, so after setting several options the panel showed 493 results instead of 697. In IntelliJ, a change made during a running scan was dropped, leaving results for old options.
- Fix. VS Code stamps each scan, cancels superseded ones, and applies only the newest catalog. IntelliJ queues one rescan with the newest settings when a change arrives mid-scan.
- Verification. In an isolated VS Code with the built VSIX, the same panel steps on a copy of a real workspace showed 493 results before the fix and 697 after, matching the CLI. VS Code 20 and IntelliJ 40 tests pass.
- Commit. This change.

Where: product · claude
Scope: product-only (IDE engines and Hosts: binary formats, binary policy, forced restore, absolute ignored paths)

- Problem and cause. The VS Code and IntelliJ engines skipped the CLI's registered binary formats (`.pdf`, `.gz`) as unreadable, ignored `--binary-policy`, wrote no `transport_policy` omissions, and dropped absolute ignored paths that the CLI forced in. Restore into a non-empty folder could only fail in both Hosts.
- Fix. Both engines scan registered binary formats as Base64 lines (encoding `base64`, no line limits), apply the include/skip/compressed-only plan with the CLI's omission records and large-binary warnings, and normalize absolute forced paths. Both Hosts gained a binary policy setting and a confirmed forced restore.
- Verification. New Python-generated `binary-formats` goldens (include, compressed-only) match byte-for-byte in TypeScript and Kotlin. On `main` the same fixture gave the PDF and gzip as `binary` skips and the absolute ignored folders as missing. Python 349 passed, 1 skipped; TypeScript 32, Kotlin 39, VS Code 20 passed; IntelliJ plugin built. A TypeScript gzip export of the fixture restored byte-identical, and a second restore was refused without force and succeeded with it.
- Commit. This change.

Where: product · codex
Scope: product-only (README export behavior claims)

- Problem and cause. The README promised exactly three attachments for every project and implied automatic secret-value protection. Split exports can contain multiple payloads, and default exclusions match secret-like paths rather than credentials inside file contents.
- Fix. Qualify the default payload count and distinguish path-based exclusions from text-transport redaction.
- Verification. Compared the wording with `--split` payload generation, scanner path patterns, and the redaction implementation.
- Commit. This change.

Where: product · codex
Scope: product-only (Python CLI export progress)

- Problem and cause. The CLI printed scan and selection summaries, then went quiet while it split, packed, compressed, and wrote large exports.
- Fix. Show a live TTY stage with elapsed time and truthful counters where available; redirected output gets concise stage start/completion lines. Optional callbacks leave non-CLI callers unchanged.
- Verification. Progress tests and the full Python suite passed. TTY output showed live elapsed status and advancing compression/payload counts; redirected gzip, text and path/task flows emitted concise stage logs. Gzip restored the 50,331,648-byte fixture exactly. Three-run before/after timings showed no material speed change; split compression level 1 was 6.9% faster than level 4 but missed the 15% threshold, so level 4 remains. The 64-file workload used the Python fallback because the optional native module is unavailable here.
- Commit. This change.

Where: product · agent
Scope: all-users (CLI `--tree` and `--graph`)

- Problem and cause. `baic --tree` and `baic --graph` always wrote into the project's `.gen_files/` and ignored `--output-dir`, unlike a full export.
- Fix. Both quick artifacts write to `--output-dir` when it is given, and to `.gen_files/` otherwise.
- Verification. New CLI test `test_tree_and_graph_honor_output_dir` failed before the fix. Full suite on Python 3.9 and 3.12: 341 passed, 1 skipped. On a Now in Android copy, `--tree --graph --output-dir` wrote both files there and created no `.gen_files/`.
- Commit. This change.

Where: developer-tooling · agent
Scope: developer-tooling-only (Python and IDE publication surfaces)

- Problem and cause. The source distribution bundled IDE operator material and test fixtures. Public product READMEs repeated publisher identifiers and carried old IDE mockups.
- Fix. Allowlist Python build inputs, remove the optional Python author, trim product READMEs and VSIX assets, and replace the legacy manual publishing workflow documents with a release operations reference.
- Verification. Rebuilt the source archive, wheel, and VSIX and checked their contents. Python tests passed with 340 passing and one skipped. VS Code tests passed with 17 passing.
- Commit. This change.

Where: developer-tooling · agent
Scope: developer-tooling-only (PyPI release workflow)

- Problem and cause. The first automated 1.1.0 release stopped before publishing: `ubuntu-latest` is now Ubuntu 26.04, and `actions/setup-python` has no Python 3.9 build for it. A change to the workflow alone also did not start a release run, because only `pyproject.toml` triggered it.
- Fix. The Python 3.9 test job runs on `ubuntu-24.04`; 3.12 stays on `ubuntu-latest`. Changes to `python-publish.yml` or `release_state.py` also start the workflow, which publishes only versions PyPI does not have.
- Verification. The setup-python manifest lists Python 3.9.25 for Ubuntu 22.04 and 24.04 only. actionlint and zizmor report no findings. Merging this change reruns the 1.1.0 release.
- Commit. This change.

Where: developer-tooling · agent
Scope: developer-tooling-only (PyPI, VS Code and JetBrains release workflows)

- Problem and cause. Every PyPI release run since 1.0.10 failed with `400 File already exists`: each version was uploaded by hand before the GitHub release triggered the workflow, which also authenticated with a long-lived API token. IDE packages published only from a manually pushed `ide-v*` tag.
- Fix. Both workflows run on pushes to `main`. `.github/scripts/release_state.py` publishes a version only when its release tag is missing and the store does not list it; a version the store already has is only tagged. PyPI publishes only when `pyproject.toml` changes, never for `.devN`, and fails for a version lower than the newest on PyPI. IDE packages publish only when `ide/` changes. PyPI and VS Code use Trusted Publishing; JetBrains keeps its token in a `main`-only environment. Actions are pinned to commit SHAs and Dependabot updates them.
- Verification. `release_state.py` against the live stores: VS Code and JetBrains 0.1.2 → publish; PyPI 1.0.21 → publish, 1.0.20 → tag only, 1.0.19 → error, 1.0.22.dev1 → skip. actionlint and zizmor report no findings. Local build plus `twine check --strict` pass for 1.0.21.
- Commit. This change.

Where: developer-tooling · agent
Scope: all-users (Python 3.9, which `requires-python` allows)

- Problem and cause. `icons.py` used a `str | None` annotation evaluated at import time, and `.gitignore` updates called `Path.write_text(newline=...)`, which arrived in Python 3.10. On 3.9 the test suite could not collect, and `.gitignore` updates raised `TypeError`.
- Fix. Postponed annotations in `icons.py`; the `.gitignore` writer opens the file with `newline="\n"`.
- Verification. Full test suite on Python 3.9 and 3.12: 340 passed, 1 skipped. The release workflow now tests both versions before publishing.
- Commit. This change.

Where: developer-tooling · agent
Scope: developer-tooling-only (VS Code and Android Studio tool-window titles)

- Problem and cause. The open panel in both IDEs was titled AI Context.
- Fix. The activity-bar view and the IntelliJ tool window are titled Build AI Context. Marketplace listings stay Build AI Context (baic) so search still finds baic and build-ai-context.
- Verification. VS Code host tests. Android Studio plugin build includes the tool window id.
- Commit. This change.

Where: developer-tooling · agent
Scope: developer-tooling-only (VS Code extension id)

- Problem and cause. The Visual Studio Marketplace already has an extension named `build-ai-context`, owned by another publisher, so this package could not be uploaded under that name.
- Fix. The VS Code extension id is `baic` (`asjnaang.baic`). Both IDE listing titles are `Build AI Context (baic)`. Descriptions and the VS Code keywords include `baic` and `build-ai-context`. The CLI and PyPI package stay `build-ai-context`.
- Verification. VS Code host tests and a packaged VSIX whose manifest name is `baic` and whose display name is `Build AI Context (baic)`. Android Studio plugin build.
- Commit. This change.

Where: developer-tooling · agent
Scope: developer-tooling-only (VS Code and Android Studio export panels)

- Problem and cause. The Android Studio export control was a flat full-width field, the format row and status lines were clipped to one locked height, and the file list could not be collapsed the way export options can.
- Fix. Both panels use the same stack: search, format, status, a filled Export button, select-all, a collapsible Files section, then collapsible export options. The Android Studio header sizes each row to its text, and the format menu stays inside the row.
- Verification. VS Code panel tests. Android Studio plugin compile.
- Commit. This change.

Where: developer-tooling · agent
Scope: developer-tooling-only (CLI and both IDE export packages)

- Problem and cause. `baic_prompt_gzip.md` and `baic_prompt_text.md` were copied into the Python package and `ide/engine-ts`. A prompt edit had to be repeated, and an older `prompt.md` was still sitting beside the copies.
- Fix. The templates live only in `prompts/`. The CLI resolves that directory in a checkout and ships the same bytes in the wheel. VS Code compile and the IntelliJ engine copy them into package resources. Installed hosts still do not read the repo at runtime.
- Verification. Prompt path test, Python export tests, TypeScript engine tests (28), VS Code host tests (17), and a clean Kotlin engine test run. A temp project gzip export, text export, restore, `--tree`, and `--graph` matched the shared templates. Two split-performance tests still fail on the parent commit.
- Commit. This change.

Where: developer-tooling · agent
Scope: developer-tooling-only (VS Code and Android Studio export engines)

- Problem and cause. IDE exports wrote `exported_sources_*` at the project root and appended the old gitignore patterns. The CLI writes under `.gen_files` and ignores that folder, so Reveal opened the wrong place.
- Fix. Both in-process engines use the CLI output directory and the CLI `.gitignore` update. Reveal opens the directory the engine returns. A set output folder still overrides the default.
- Verification. TypeScript engine tests (28) and Kotlin engine tests. A temp project exported by the CLI and the TypeScript engine both landed in `.gen_files/exported_sources_{project}_{timestamp}`, kept `*.pyc`, and replaced the legacy ignore lines with one `.gen_files/**` rule.
- Commit. This change.

Where: developer-tooling · agent
Scope: developer-tooling-only (VS Code and Android Studio export panels)

- Problem and cause. Panel updates could reset the VS Code file tree position, and export controls crowded the file browser.
- Fix. Keep tree position and disclosure state during updates, collapse export options, and show in-panel progress and result actions in both IDEs.
- Verification. VS Code host and engine tests, Kotlin engine tests, and both packages. The installed VSIX exported filtered files and all restored files matched the source bytes.
- Commit. This change.

Where: product · agent
Scope: product-only (CLI fixture generation and IDE releases)

- Problem and cause. The fixture generator used the default transport and searched the old output location. IDE CI used a stale VSIX name and omitted shared inputs.
- Fix. Generate text fixtures in an explicit output directory and find standalone artifacts under the workspace output directory. Watch shared inputs and use the current VSIX name in CI.
- Verification. Two clean generations match. Workflow syntax passes actionlint. Existing reference differences remain tracked in the implementation plan.
- Commit. Repair IDE fixture generation and artifact discovery.

Where: product · agent
Scope: product-only (package metadata and export manifests)

- Problem and cause. IDE metadata included an email address. Export manifests from all three engines included the absolute workspace root.
- Fix. Remove the packaged contact address and use the project directory name in portable manifests.
- Verification. Archive scan, VS Code and engine tests, and the Python exporter suite passed.
- Commit. Keep personal metadata out of IDE packages and export manifests.

Where: product · agent
Scope: product-only (VS Code panel layout)

- Problem and cause. The Files container could shrink below its contents and overlap the controls beneath it.
- Fix. Lay out the sections in document order and bound the scrollable file list.
- Verification. Installed VSIX tested at 340 and 720 pixels with 83 files and all four expansion combinations. Selection persisted and the Export action produced a gzip package.
- Commit. Prevent overlap between VS Code Files and Export options.

Where: product · agent
Scope: product-only (IDE scan snapshots)

- Problem and cause. IDE scanners reopened files for classification or decoding. Kotlin assigned one permission mode to all files.
- Fix. Calculate text, size, hash and binary classification from a single byte snapshot. Capture POSIX permission bits when the filesystem provides them.
- Verification. TypeScript and Kotlin engine suites passed, including a POSIX executable-mode test.
- Commit. Reuse byte snapshots in IDE scanners.

Where: product · agent
Scope: product-only (CLI and IDE restore)

- Problem and cause. Kotlin restored one payload and skipped hash validation. Force restore could replace an existing directory before staging completed.
- Fix. Verify all Kotlin payloads and restore recorded modes. Stage output before moving an existing destination aside in all three restore paths.
- Verification. Kotlin hash rejection and multipart restore tests, TypeScript engine suite, and Python failed-stage regression passed.
- Commit. Validate and stage gzip restores across hosts.

Where: product · agent
Scope: product-only (IntelliJ tool-window lifecycle)

- Problem and cause. The project controller kept the panel reload callback for the full project lifetime.
- Fix. Associate panel disposal with tool-window content and unsubscribe the callback when the panel is disposed.
- Verification. IntelliJ plugin compilation and packaging passed. Panel recreation has yet to be tested in the IDE.
- Commit. Dispose IntelliJ tool-window subscriptions with content.

Where: product · agent
Scope: product-only (CLI gzip split packing)

- Problem and cause. The splitter produced an underfilled tail and extra payloads on compressible inputs.
- Fix. Balance packed groups within the existing byte cap. Use gzip level 4 for split members, with one compression per member.
- Verification. All eight split performance tests and the full Python suite passed.
- Commit. Balance gzip split payloads within the size limit.

Where: product · agent
Scope: product-only (IDE export options)

- Problem and cause. The panels exposed different option groups, and the Android Studio panel could put lower controls beyond the visible area.
- Fix. Use the same task and file filters in both panels. Provide a real Advanced options button and a scrollable panel in Android Studio.
- Verification. Local UI checks opened and closed the disclosures in both hosts. Android Studio reached and edited the bottom field via scrolling. VS Code's filename filter narrowed the 83-file workspace to 11 results.
- Commit. Align IDE export controls and disclosures.

Where: product · agent
Scope: product-only (Android Studio gzip transport)

- Problem and cause. Enabling split gzip set a manifest flag while the writer still produced a single payload.
- Fix. Write capped gzip parts with reassembly metadata for files that span parts.
- Verification. The Kotlin regression test produced multiple capped parts and restored identical bytes from an oversized file.
- Commit. Honor split gzip in the JetBrains engine.

Where: product · agent
Scope: product-only (JetBrains publishing status)

- Problem and cause. A missing publishing credential failed silently, and an HTTP redirect could count as an accepted upload.
- Fix. Report the missing environment secret and require an HTTP success status.
- Verification. actionlint passed. A local stub verified missing credentials, redirect rejection, and a successful upload response.
- Commit. Require an accepted response for JetBrains uploads.

Where: product · claude
Scope: product-only (both IDE Hosts; a real-workspace copy showed 228 of 236 files checked with Include large files ticked)

- Problem and cause. Ticking Include large files exported oversized files only after the user checked them by hand, because the Hosts kept the line limit when choosing what starts checked. The CLI's `--force-bundle` includes them.
- Fix. Include large files lifts the line limit in Host state, so oversized files start checked; unticking it unchecks them again.
- Verification. New TS and Kotlin Host tests check, uncheck and export an oversized file, and cover space-separated absolute ignored folders in the Paths box. In VS Code, a real-workspace copy with four ignored folders went from 0 results (0.1.4) to 236 results, 236 selected; the export matched the CLI file list, and a CLI restore matched the source byte for byte.
- Commit. Check large files when Include large files is ticked.

Where: product · claude
Scope: product-only (CI on a fresh checkout; 2 Python and 3 Kotlin tests failed)

- Problem and cause. The forced-paths fixture ignores its own `outputs/` folder, so its files were never committed; tests passed only where the files existed locally.
- Fix. Commit the fixture files under `outputs/` with a forced add. A synthetic `server.pem` stands in as the secret-shaped file the export must skip.
- Verification. In a fresh clone: Python 349 passed, TS engine 32, VS Code 22, Kotlin engine 42; goldens unchanged.
- Commit. Commit the ignored forced-paths fixture files.

Where: product · claude
Scope: product-only (VS Code with the earlier `asjnaang.build-ai-context` 0.1.0 still installed beside `asjnaang.baic` 0.2.0)

- Problem and cause. The old extension ID registers the same `baic.panel` view and commands. Whichever starts first wins; when the old one won, 0.2.0 failed to activate ("View provider for 'baic.panel' already registered") and the panel showed 0.1.0 behavior, so ignored folders in Paths gave 0 results although the Extensions page said 0.2.0. Separately, a panel redraw restored the Paths text by script, after which the browser stopped firing `change`, so Enter could be lost.
- Fix. VS Code detects the old ID at activation and offers Uninstall plus reload instead of failing silently. Both panels show the running version at the bottom. Paths applies on Enter, on focus loss and right after a paste in VS Code, and in IntelliJ also 0.7 s after typing stops.
- Verification. A test profile with both extensions showed the warning; Uninstall reloaded the window, and three ignored folders pasted into Paths gave 208 results in a full copy of the real workspace. Android Studio with the new build: pasting the same folders without Enter gave 208 results; both footers read the version. VS Code 25 tests, Kotlin engine tests and buildPlugin passed.
- Commit. Warn about the old extension ID, show the version, and apply Paths on paste.

Where: product · claude
Scope: product-only (README usage guidance)

- Problem and cause. The README told readers to attach all three export files, including `baic_prompt.md`. Attached as a file, the prompt has to be re-attached every turn; the prompt itself is written to be the first message of a chat and to stay in force for later bundles.
- Fix. The tagline, Get started, the comparison table, Output files and the usage steps now say: attach the payload and manifest, paste the prompt once as the first message with the request in its `## Task` block, keep talking, attach only payload and manifest for later exports, and apply returned `.diff` files with `git apply --check` then `git apply`.
- Verification. Checked against `baic_prompt.md` (session continuity, later bundles, `.diff`/ZIP delivery and `git apply --check` sections) and against the `--task` option and both panels' Task fields.
- Commit. Tell readers to paste the prompt once and attach only the payload and manifest.
