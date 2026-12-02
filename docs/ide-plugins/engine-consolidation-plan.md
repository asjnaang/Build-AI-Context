# Shared engine and IDE adapters implementation plan

**Goal.** Run common export behavior from one implementation across the CLI, VS Code, and IntelliJ Platform. Keep native integrations in each IDE package and share IDE workflows that have the same semantics.

**Starting point.** ADR 0003 deliberately chose separate in-process ports to avoid runtime prerequisites. ADR 0006 describes artifact parity. Keep those constraints during migration and revise the ADRs once installed-package evidence supports a replacement. The prompt templates already have a shared source. The shared policy JSON and parity fixtures are foundations to extend.

## Findings

| Finding | Evidence and impact |
| --- | --- |
| Nested ignore rules diverge | Both IDE engines load the root `.gitignore` only. The CLI rebases nested rules in `scanner.py`. An IDE catalog can offer files the workspace intended to ignore. Test nested rules, negations, and explicit includes through Export. |
| IDE selection state is duplicated | `ide/vscode/src/state.ts` and Kotlin `HostState.kt` independently handle filtering, checking, limits, categories, and result counts. Both derive the selection more than once for one interaction. Both rebuild checked state on scan and certain filter changes, which can replace manual choices. Decide the intended transitions before changing them. |
| Keyword input has different meanings | VS Code sends one trimmed string from the panel and its command. Kotlin's `HostState.setKeywords` splits on commas, semicolons, and whitespace. A phrase or list can therefore yield different selections. Cover phrases, separators, paths with spaces, and clearing a filter. |
| VS Code cancellation and scan ordering need direct tests | The async scan executes synchronous filesystem operations without a yield in its walk. Cancellation callbacks may be delayed while the extension host is busy. The host tracks a count of scans and applies results without a generation check. Reproduce responsiveness and stale-result scenarios before deciding how much concurrency control is needed. VS Code also selects the first workspace folder only. Define explicit multi-root scope and keep catalog, settings, and active export bound to the chosen root. |
| Work is repeated in the scan and render paths | The IDE scanners read file bytes and then separately probe for binary content. VS Code also re-runs selection and replaces panel markup during refresh. Measure large-workspace time, memory, and input latency. Reuse snapshots and derived views where the captured inputs are identical. |
| Force-bundle semantics need reconciliation | The Python CLI calls `force_bundle_json_files`, with JSON sampling. Both IDE writers clear the file-line limit under `forceBundle`. Determine which outputs each transport promises before exposing a shared option with one meaning. |
| Export and restore logic are maintained in three languages | Scanning, matching, redaction, chunking, artifact generation, transport, and restore have parallel implementations under `src/build_ai_context`, `ide/engine-ts`, and `ide/intellij/engine`. The TS and Kotlin golden suites currently compare filetree, text graph, and one text bundle against one fixture. Those checks cover a subset of ADR 0006. |
| Shared defaults still have two sources | Python constants mirror fields in `ide/policy/policy.json`. The lock test compares selected fields. The schemas, prompt resources, author metadata, and settings defaults also pass through host-specific build paths. Give each common value one owning source and verify what lands in installed artifacts. |
| CI misses common inputs and has a stale artifact path | The IDE push path filter watches one Python source file and omits `prompts/**`. The VS Code artifact glob expects `build-ai-context-*.vsix`, while packaging emits `baic-*.vsix`. Test and publish from clean builds so stale files cannot satisfy the check. |

## Ownership and interfaces

- **Shared engine** owns workspace rules, selection, redaction, export planning, filetree, graph, output formats, manifests, compression and restore validation. Use explicit request and result types. Keep paths, progress and cancellation explicit. Keep machine-local state within the running operation.
- **Shared IDE workflow** owns catalog lifecycle, checkbox and filter rules, derived panel data, option compatibility, and export/restore orchestration. Expose the same commands and state transitions to both renderers. The CLI has its own interaction flow and consumes the same engine operations.
- **VS Code adapter** owns activation, workspace trust, folder selection, settings integration, webview rendering and messages, dialogs, notifications, and lifecycle.
- **IntelliJ adapter** owns platform services, Swing rendering, settings persistence, project tasks and UI-thread dispatch, actions, notifications, and lifecycle. Android Studio and IntelliJ use this adapter.
- **CLI adapter** owns arguments, terminal prompts, exit status, and Python package entry points. Preserve CLI-only commands and options as documented.
- Share presentation labels and defaults where their meaning is identical. Keep each renderer native. Do not share widget markup or require users to install Python, Node, or a separate JRE to use either plugin.

## Implementation order

### 1. Establish a baseline and close release regressions

- [ ] Fix IDE CI input paths and require one expected VSIX and ZIP with the intended identities and versions. Add prompt changes and shared behavior or fixture changes to the workflow triggers.
- [ ] Remove the email from both package manifests, Gradle vendor metadata, and tracked release instructions. Check nested archives and public listing fields separately. Record that previously published artifacts and Git history need separate remediation if removal is required.
- [ ] Reproduce the VS Code overlap in the packaged extension and fix it in the webview adapter. On a copy of a real workspace, check both sections open and collapsed at short and normal heights, selections retained, and Android Studio behavior preserved.
- [ ] Record baseline scan time, peak memory, cancellation responsiveness, and startup/installed size on the same synthetic small and large workspaces. Keep private screenshots and workspace data local.

### 2. Make parity executable

- [ ] Extend the existing fixture generator and engine tests to run common requests against Python, TS and Kotlin. Compare catalog entries and skip reasons, selected paths, text chunks, decompressed gzip contents, manifest semantics, prompts, filetrees, both graph formats, and overview. Normalize only declared fields such as timestamps, test roots and compression metadata.
- [ ] Add export in each writer and restore in each reader. Cover malformed artifacts, integrity failures, destination containment, and failure cleanup using synthetic data. Add fixtures for nested ignores, explicit include precedence, secret defaults, Unicode and path spaces, size thresholds, binary files, and split packaging.
- [ ] Use shared IDE state-transition vectors for scan completion, manual checks, search and format filters, category constraints, settings changes, cancel, and an older result arriving after a newer request. Before agreeing expected results, capture the currently observed behavior to distinguish fixes from migrations.
- [ ] Treat separately versioned artifact compatibility and host-only features as explicit cases in this contract. A legitimate exception needs a fixture and owning documentation.

### 3. Consolidate contracts and fix established divergences

- [ ] Make the existing policy JSON the build-time or packaged runtime source for Python as well as both IDEs. Validate the whole schema. Generate host settings metadata from a shared option table only for truly shared settings, including default, supported transport, and user-facing semantics. Keep settings keys and existing persisted values compatible.
- [ ] Fix nested ignore handling and verify secret and explicit-include precedence. Pick a keyword and path grammar, then route panel and command entry points through the same parser. Define force-bundle behavior per transport and align the implementations or document an explicit mode distinction.
- [ ] Make selection a single derivation per inputs and share it across tree, counts and export. Define which state changes preserve checks and which deliberately reset them. Snapshot root/settings per request, discard obsolete scan results, and move VS Code blocking work off the interactive extension host path. Check responsiveness and cancellation before and after.
- [ ] Protect shared execution at the point of file access and when committing output. Verify a canceled or failed run leaves a consistent workspace and that retries do not mix old and new artifacts.

### 4. Prove a single implementation can ship

- [ ] Prototype one portable implementation with a narrow versioned request/result interface. Start with pure selection and policy evaluation, then exercise a real filesystem export and restore. Compare a bundled native worker with in-process bindings or a WASM build against the baseline. Measure startup, cancellation, memory, artifacts and build complexity. A portable subset can move first if the full filesystem path fails the packaging checks.
- [ ] Use actual VSIX, JetBrains ZIP and Python wheel installs for the proof. Check the supported OS/architecture matrix, workspace trust, VS Code local and remote execution where supported, offline use, Android Studio and IntelliJ compatibility, and Python packaging cost. Record build, distribution and verification dependencies. Keep the current ports during the proof.
- [ ] Select a runtime only after the proof. Plan the rollout for existing users and retain existing artifact restore compatibility. Update ADRs with measured tradeoffs and the resulting support matrix.

### 5. Adopt by operation and remove redundant implementations

- [ ] Migrate policy and selection, then scan/catalog, then export and restore, one vertical slice at a time. Run the same contracts and package checks at each cutover. Delete the replaced implementation in the same slice once all three entry points use the shared path.
- [ ] Move the IDE state reducer and view model into a shared module or engine service. Move only editor-independent behavior. Keep rendering, editor trust, native prompts, settings adapters, and scheduling in the two host packages.
- [ ] Validate the installed builds on a copy of the same representative workspace. Cover scan, filter/check, export, restore, cancellation, trust, and empty/error states. Compare the baseline and keep a local recording of the UI checks. Review remaining host-package code against the ownership list.

### 6. Automate marketplace releases

- [ ] Once package privacy gates pass, add a versioned IDE release trigger. Build once, test and inspect the exact archives, then hand those archives and their checksums to the publish jobs. Keep marketplace credentials scoped to the publish jobs. Reuse existing publisher and plugin IDs and the JetBrains alpha channel unless a promotion is authorized.
- [ ] Make each store publish independently retryable. Verify acceptance against the expected package identity, version and channel, and distinguish JetBrains moderation from public availability. Keep artifact and release evidence free of credentials and local data.
- [ ] Exercise the pipeline without external writes first. Provision required marketplace credentials with explicit authorization and verify the first authorized release end to end. Treat subsequent store acceptance checks as part of the release outcome.

Commit each verified implementation slice separately. Record confirmed fixes in the product fix log and track open parity exceptions until resolved.
