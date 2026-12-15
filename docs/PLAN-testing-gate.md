# Plan: IDE developer README and strict testing gate

## Goal
Give developers one place to build, install, reinstall and test both IDE plugins, and a strict
pre-release testing gate so a fix is never committed, merged or published before it works in the
real IDE on the reporter's input.

Non-goals: fixing the Paths bug (next branch, run under `docs/TESTING.md`); changing CI.

## Done when
- `ide/README.md` has build, install, reinstall, version-check and quick-test steps for VS Code and
  JetBrains, and each command matches `ide/vscode/package.json` and `ide/intellij/`.
- `docs/TESTING.md` sets a fixed order: reproduce, then a failing test, then the fix in three engines,
  then the automated checks, then UI before/after in both hosts, then commit, then the owner tests,
  then the owner's explicit yes. It includes the Paths acceptance case and the environment traps.
- `AGENTS.md` and `docs/RELEASING.md` link to both files.
- The leak scan passes on the staged diff.
- The owner has read the branch and approved it.

## Analysis
- The release steps in `docs/RELEASING.md` came with no pre-release gate. Its "What done means" list
  starts at "IDE flows pass", with no reproduce-first or owner-yes rule.
- Mistakes in the previous session:
  - "Tested" covered unit and engine tests only.
  - The Refresh link was used instead of the reporter's keystroke.
  - The **Files selected** panel was never checked.
  - The installed version was never confirmed, and the old extension ID shadowed the new one.
  - 0.2.1 was merged and published before the owner had tested it.
  - Environment traps cost time: the `.venv`, `JAVA_HOME`, `code` not on PATH, and old zips.

## Decisions
- `TESTING.md` names no private tooling (repository boundary rule). It points agents at the user's
  root `~/AGENTS.md` instead.
- Reporter paths are written generically (`outputs/<run>`). The repo does not hold machine paths.

## Items
1. [x] Docs: `ide/README.md`, `docs/TESTING.md`, and links from AGENTS.md and RELEASING.md. One commit.

## Variant paths
| Case | Check |
| --- | --- |
| `code` not on PATH | README uses the full app path |
| Old extension in a non-Default profile | README and TESTING list a per-profile check |
| Several zips in `distributions/` | Install by exact file name |
| Leak false positive (`id@version` read as an email) | Reworded; scan passes |

## Review
Not done yet. Offer it to the owner.

## Status / Results
Item 1 committed locally on `docs/testing-gate`. Nothing pushed. Waiting for the owner to read it.
