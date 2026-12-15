# Testing before any commit claim, merge or release

Three products ship from this repo: the Python CLI (`baic`, PyPI), the VS Code extension
and the JetBrains plugin. Verify every product the change touches (see **What to verify**).

This file is a gate, not advice. Each rule exists because skipping it shipped a broken
fix (see "Why these rules" below). If a step cannot be run, stop and report
**"built, not verified"** with the step that was missed. Do not commit it as a fix,
merge it or publish it.

Build and install commands: [`ide/README.md`](../ide/README.md). Release mechanics:
[`RELEASING.md`](RELEASING.md).

Agents: follow the tool and token rules in the user's root `~/AGENTS.md`. Run checks
through its local runner with output saved to a log, read only the tail or the
matching lines, and use the accessibility tree before screenshots.

## The order is fixed

1. **Reproduce first.** Take the reporter's exact input: the same paths, the same
   checkboxes, the same keystrokes (for example, paste with no Enter). Run it in the real
   IDE with a package built from the current `main`, and record what the UI shows. If it
   does not fail, you have not reproduced the bug yet. Do not write a fix.
2. **Write a failing automated test** for the same input, at the lowest layer that
   owns the bug (engine for selection logic, host for UI events). It must fail on
   `main`.
3. **Fix all three engines** if behaviour changes: Python CLI, `ide/engine-ts`,
   `ide/intellij/engine`, plus the shared goldens in `ide/testdata/`.
4. **Automated checks pass** (below).
5. **Before/after on the real surface of every touched product**: the CLI command and its
   output files, and the panel in each affected IDE, built locally and run on a copy of the
   reporter's data.
6. **Only now commit**, one coherent commit, with a `docs/FIX-LOG.md` entry that
   quotes the before/after observation.
7. **Owner verifies the local build** with the commands in `ide/README.md`.
8. **Merge, tag or publish only on the owner's explicit "yes"** for that change. Passing
   checks are not permission.

## What to verify, by what changed

Use `git diff --name-only main...HEAD`. If you are unsure, or the export format changed, verify all three.

| Changed | CLI | VS Code | JetBrains |
| --- | --- | --- | --- |
| `src/build_ai_context/`, `pyproject.toml`, README | yes | | |
| `ide/engine-ts/`, `ide/vscode/` | | yes | |
| `ide/intellij/` | | | yes |
| Prompt templates (`baic_prompt_*.md`), `ide/policy/policy.json`, `ide/testdata/`, export format or selection rules | yes | yes | yes |
| Docs, tests or workflows only | the tests for what they cover | | |

For each "yes", run that product's automated checks, its before/after section below, and its
row of **Versions and packages**.

## Automated checks

Every check for the touched products must pass, with no skips that the change introduced.
Run Python on 3.9 as well when `src/` changed.

```sh
# CLI
python -m pytest tests/ -q
python -m build && python -m twine check --strict dist/*
# VS Code
npm --prefix ide/engine-ts test
npm --prefix ide/vscode test
npx --prefix ide/vscode tsc --noEmit -p ide/vscode
npm --prefix ide/vscode run package
python3 ide/scripts/check-package.py ide/vscode/baic-X.Y.Z.vsix X.Y.Z
# JetBrains
(cd ide/intellij && ./gradlew :engine:test :plugin:test :plugin:buildPlugin --no-daemon)
python3 ide/scripts/check-package.py ide/intellij/plugin/build/distributions/plugin-X.Y.Z.zip X.Y.Z
```

Saved logs are the evidence. Read a log instead of rerunning the command to see it again.

## CLI before/after (when the CLI is touched)

Install each side into its own venv in a scratch folder: `main` (`git worktree add`) and the
branch. Use `pip install -e <checkout>`. Run the reporter's exact command, for example
`baic <copy> --non-interactive --paths <p1> <p2> --output-dir OUT`, on a copy of their project.

| Check | Pass when |
| --- | --- |
| Version | `pip show build-ai-context` in each venv shows the expected version |
| Reporter's exact command | Same arguments and flags, run in both venvs |
| Output | The manifest and bundles list exactly the expected files. Before shows the failure, after does not |
| Flows | The CLI flows table in RELEASING.md passes on the branch |

## UI before/after (each IDE host touched, every user-visible change)

Run it in an isolated profile (see RELEASING.md), on a **copy** of the reporter's
project. Real data is read-only.

| Check | Pass when |
| --- | --- |
| Installed build | Panel footer shows the version just built. VS Code: `--list-extensions --show-versions` in **every** profile shows `asjnaang.baic` at version X.Y.Z and no `asjnaang.build-ai-context` |
| Reporter's exact steps | Same paths, same ticks, same keystrokes as the report. No extra Enter or Refresh unless the reporter used them |
| What the reporter looks at | Assert the panel they named (for example **Files selected**). It must list exactly the expected files, with nothing extra selected by default |
| Export | The written bundle and manifest contain those files and only those |
| Before | The same steps on the `main` build show the reported failure |

Record each row as before → after in one line, and keep a short recording or cropped
screenshot locally (not committed).

Engine tests, CLI runs or a sample project do not replace this table. "Tests pass" says
nothing about what the panel shows.

## Acceptance case: Paths

Every change touching selection, Paths or ignore handling must pass this case in all three
products (CLI with `--paths`, and both IDE panels):

- Project with tracked source files (`src/*.py`, `app/*.kt`) and a git-ignored
  `outputs/` holding several run folders that contain text and binary files.
- Paste 3–5 absolute paths to `outputs/<run>` folders, separated by spaces or newlines,
  in one paste. Tick **Include ignored paths**. Do not press Enter.
- Pass when **Files selected** shows only the files inside those run folders, every
  pasted folder is represented, no source file is selected, and the export matches.
- Repeat with a pasted path that contains a space, and with the **Ignored paths to add**
  setting non-empty. The pasted folders must still be selected.
- CLI: the same paths through `--paths` with `--force-ignored`. Without `--force-ignored`,
  ignored folders are not scanned, and the CLI must say so instead of exporting nothing.

## Versions and packages

| Product | Bump when it ships | Check the built package |
| --- | --- | --- |
| CLI | `pyproject.toml` | `twine check`, wheel installs in a clean venv, `baic --help` runs |
| VS Code | `ide/vscode/package.json` (`npm version`) | `check-package.py` on the VSIX |
| JetBrains | `ide/intellij/gradle.properties`, kept equal to VS Code | `check-package.py` on the zip |

## Environment traps already hit

- `code` is not on `PATH`: use the full app path from `ide/README.md`.
- The old extension ID installed in any profile hides the new panel, so testing shows
  stale behaviour.
- A broken repo `.venv` or `JAVA_HOME` pointing at a removed JDK fails setup. Fix the
  environment and do not skip the suite.
- `distributions/` holds old zips: install by exact file name.
- Test class names that differ only in case collide on macOS (case-insensitive file
  system).
- A previous VS Code test instance holding its debug port stops relaunch: close it first.
- Background clicks and keys can be refused by the IDE: confirm the action took effect
  in the UI tree, and do not assume it did.

## Why these rules

- A fix was reported as tested after unit and engine tests only. The real IDE panel
  still showed the bug.
- A fix was verified with a substitute action (Refresh link) instead of the reporter's
  keystroke, so the reporter's path was never tested.
- Reporter screenshots came from an older installed build. No one checked the version
  shown, so time went to the wrong build.
- Changes were merged and published to both marketplaces before the owner had tried a
  local build. The Paths bug was still present in the published 0.2.1: pasted folders
  did not appear in **Files selected**, and source files were selected by default.
