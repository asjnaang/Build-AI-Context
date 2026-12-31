# Releasing Build AI Context

This is the single release runbook for people and coding agents. It covers the
three distributions, the version rules, the pipeline, local verification of the
CLI and both IDE hosts, and what "done" means.

## Distributions

| Target | Identifier | Version source | Workflow | Release record |
| --- | --- | --- | --- | --- |
| PyPI | `build-ai-context` | `version` in [`pyproject.toml`](../pyproject.toml) | [`python-publish.yml`](../.github/workflows/python-publish.yml) | tag `X.Y.Z` and a GitHub release with the wheel and sdist |
| Visual Studio Marketplace | `asjnaang.baic` | `version` in [`ide/vscode/package.json`](../ide/vscode/package.json) (and its `package-lock.json`) | [`ide-hosts.yml`](../.github/workflows/ide-hosts.yml) | tag `vscode-vX.Y.Z` |
| JetBrains Marketplace | `com.asjnaang.buildaicontext` | `version` in [`ide/intellij/gradle.properties`](../ide/intellij/gradle.properties) | [`ide-hosts.yml`](../.github/workflows/ide-hosts.yml) | tag `jetbrains-vX.Y.Z` |

The JetBrains plugin runs in IntelliJ IDEA, Android Studio and the other IntelliJ
Platform IDEs from one build.

## How a release happens

Releases are automatic. Nobody uploads by hand and nobody pushes release tags.

1. Open a pull request against `main`. `ide-hosts.yml` runs on every pull request:
   Python tests, the Rust core tests, VS Code compile and tests, VSIX
   packaging and archive check, the Kotlin engine tests, and the plugin ZIP build and
   archive check. Publish jobs are skipped on pull requests.
2. Merge with a merge commit once every check passes.
3. The push to `main` starts the workflows whose paths changed:
   - `python-publish.yml` when `pyproject.toml`, the workflow, or
     `.github/scripts/release_state.py` changed.
   - `ide-hosts.yml` when anything under `ide/`, the workflow, or
     `release_state.py` changed.
4. Each workflow first runs [`release_state.py`](../.github/scripts/release_state.py)
   for its targets. A target publishes only when its release tag is missing **and**
   its store does not list the version.
   - Already in the store but untagged (an earlier manual upload): the version is
     tagged, not uploaded again.
   - Already tagged: skipped.
   - PyPI only: a `.devN` or local version is skipped, and a version lower than the
     newest on PyPI fails the run.
5. Publishing:
   - PyPI tests on Python 3.13 and 3.14, builds, checks with `twine check --strict`, publishes through
     Trusted Publishing, then creates the tag and GitHub release. A version has nine wheels: the universal
     one with the Python engine, and eight that also hold the Rust program for one system, which
     `rust-build.yml` builds and installs on Linux, macOS and Windows first. pip picks the right one.
   - VS Code publishes eight packages of one version with `vsce publish --oidc` (Trusted
     Publishing): Linux, Alpine, macOS and Windows, each for x64 and arm64. `rust-build.yml`
     builds them, each with its own engine, and starts the engine on Linux, macOS and Windows
     first. The store gives every user the right one. If a runner was missing, rerun the
     failed jobs.
   - JetBrains uploads the tested ZIP to the stable channel with the
     `JETBRAINS_MARKETPLACE_TOKEN` secret. JetBrains moderates updates, so a
     successful upload can take days to appear publicly.
   - `tag-ide` tags each IDE version that published successfully.
6. A failed publish job leaves no tag. Fix the cause and rerun the failed jobs of the
   same run, or merge the fix: the next run publishes whatever is still untagged.

Credentials: PyPI and VS Code store no token; they trust this repository's
workflow and environment. The JetBrains token is an environment secret. The
`pypi`, `vscode-marketplace` and `jetbrains-marketplace` environments accept
deployments from `main` only. Actions are pinned to commit SHAs and Dependabot
proposes updates.

## Version rules

Use semantic versions. Never reuse a version: every store rejects a second upload.

| What changed | Bump |
| --- | --- |
| Python package: `src/build_ai_context/`, `prompts/`, `ide/policy/policy.json`, README (it is the PyPI description) | `pyproject.toml` |
| IDE hosts: anything under `ide/` that ships, `prompts/`, `ide/policy/policy.json` | both `ide/vscode/package.json` and `ide/intellij/gradle.properties` |
| Tests, docs, workflows only | nothing |

- Bug fix: patch (`1.1.0` → `1.1.1`). New behavior: minor. Breaking change: major.
- Keep the VS Code and JetBrains versions equal so both stores describe the same
  product.
- Bump VS Code with `npm version X.Y.Z --no-git-tag-version` in `ide/vscode` so the
  lockfile follows.
- Bump in the same pull request as the change, as its own commit
  (`Release build-ai-context X.Y.Z and IDE plugins A.B.C`).
- A `X.Y.Z.devN` version in `pyproject.toml` is safe on `main`: it is never published.

## Local verification before the release pull request

[`TESTING.md`](TESTING.md) is the mandatory gate: reproduce first, then before/after for every
product the change touches (CLI, VS Code, JetBrains), then nothing is merged or
published without the owner's explicit yes.

Run everything on this machine first. Work on a copy of a sample project, never on
the original: exports write `.gen_files/` and update `.gitignore`. The reference
sample is [Now in Android](https://github.com/android/nowinandroid).

### Automated checks

```bash
python -m pytest tests/ -q
cargo test --workspace && npm --prefix ide/vscode run stage-engine
npm --prefix ide/vscode test && npm --prefix ide/vscode run package
python3 ide/scripts/check-package.py ide/vscode/baic-X.Y.Z.vsix X.Y.Z
(cd ide/intellij && ./gradlew :engine:test :plugin:buildPlugin --no-daemon)
python3 ide/scripts/check-package.py ide/intellij/plugin/build/distributions/plugin-X.Y.Z.zip X.Y.Z
python -m build && python -m twine check --strict dist/*
```

### CLI flows on the sample copy

| Flow | Command | Pass when |
| --- | --- | --- |
| Gzip export | `baic . --non-interactive --all --output-dir OUT/gz` | payload, manifest and `baic_prompt.md` written |
| Text export with redaction | `baic . --non-interactive --all --transport text --redact --output-dir OUT/text` | text bundles written |
| Paths and task | `baic . --non-interactive --paths app core/data --task "smoke test" --output-dir OUT/paths` | only those paths exported |
| Tree and graph | `baic . --tree --graph --output-dir OUT/tg` | both files in `OUT/tg`, no `.gen_files/` in the project |
| Restore | `baic --restore OUT/gz --restore-output OUT/restored` | every restored file is byte-identical to the project (`cmp`) |
| Wizard | `baic . --transport text --output-dir OUT/wizard`, then `2`, pick a category with Space and Enter, Enter again, `n` | only that category exported, "Goodbye!" printed |

### IDE flows (Android Studio, IntelliJ IDEA, VS Code)

Test in an isolated IDE profile so the developer's running IDE and settings are not
touched. For IntelliJ Platform IDEs, point `STUDIO_PROPERTIES` (Android Studio) or
`IDEA_PROPERTIES` (IntelliJ IDEA) at a properties file in a scratch folder:

```properties
idea.config.path=SCRATCH/config
idea.system.path=SCRATCH/system
idea.plugins.path=SCRATCH/plugins
idea.log.path=SCRATCH/log
disable.android.first.run=true
```

Unzip the built plugin into `SCRATCH/plugins`, start the IDE binary with the sample
copy as its argument, and quit it afterwards. For VS Code, use
`--user-data-dir` and `--extensions-dir` in a short scratch path, then
`code --install-extension baic-X.Y.Z.vsix`.

Drive and check the UI through the accessibility tree; capture screenshots only when
the tree lacks the information. The panel exposes stable names: the
**Build AI Context** tool-window button, the **Search files** field, the
**File format** menu, the **Export** button, and a status line of the form
`N results · M selected · gzip`. The **Tools** menu holds Export, Restore gzip,
Refresh catalog, Generate Filetree and Generate Code Graph.

| Flow | Pass when |
| --- | --- |
| Plugin loads | the tool-window button and the five Tools actions exist |
| Scan | the result count equals the CLI's supported-file count for the sample |
| Search | searching `ForYou` shows the number of supported files whose path contains it; clearing restores the full count |
| Export | the export folder holds payload, manifest and `baic_prompt.md`; `baic --restore` of that folder gives byte-identical files, as many as were selected |
| Filetree and Code Graph | each action writes its file under `.gen_files/` |

## What done means

A release is done only when all of these hold:

- [ ] Local automated checks, CLI flows and IDE flows above pass on the current tree.
- [ ] Versions are bumped per the rules, in their own commit.
- [ ] The pull request checks all pass and the PR is merged with a merge commit.
- [ ] Every release workflow run on `main` succeeded, with the expected jobs published
      and the others skipped.
- [ ] The tags exist: `X.Y.Z`, `vscode-vA.B.C`, `jetbrains-vA.B.C` as applicable.
- [ ] PyPI serves the version: `https://pypi.org/pypi/build-ai-context/X.Y.Z/json`
      returns 200. The project's "latest" field can lag behind its CDN.
- [ ] The VS Code Marketplace lists the version (it can take minutes after upload).
- [ ] JetBrains accepted the upload; public availability follows moderation.

## Commits and pull requests

- One commit per coherent change, with its tests and docs. Imperative, sentence-case
  subjects, matching the history.
- Commits, PR descriptions and merge commits carry the author's identity only: no
  co-author or tool trailers, no generated-by lines. Merge with an explicit subject
  and an empty body.
- A fix commit's body states the problem, its cause, the fix and how it was verified.

## Lessons already paid for

- Uploading a version by hand and then letting a workflow publish it fails with
  `400 File already exists`. Let the workflow publish.
- `ubuntu-latest` moves. Python 3.9 is unavailable on Ubuntu 26.04 runners.
- Raising `requires-python` strands older Pythons on the last release that allowed them: pip picks it without a word.
  Publish every fix they need before the release that raises the minimum.
- JetBrains does not list updates under moderation, so the git tag is the record of
  what was uploaded.
- The VSIX is named `baic-X.Y.Z.vsix`; the extension id is `baic`.
- The PyPI "latest" field in the JSON API can lag; query the version endpoint.
