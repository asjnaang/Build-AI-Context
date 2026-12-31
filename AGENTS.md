# Agent instructions

Read the user's root `~/AGENTS.md`, if present, and follow it strictly, with the tools and guidelines it names.

Project facts for any coding agent:

- Product vocabulary: [`CONTEXT.md`](CONTEXT.md). Decisions: [`docs/adr/`](docs/adr/).
- Releasing, version bumps, local CLI and IDE verification, and what "done" means: [`docs/RELEASING.md`](docs/RELEASING.md). Follow it for any change that ships.
- Testing gate before any fix commit, merge or release: [`docs/TESTING.md`](docs/TESTING.md). Build and install the IDE plugins: [`ide/README.md`](ide/README.md).
- Fix history is the git log: a fix commit's body states the problem, its cause, the fix and how it was verified.
- The Python CLI (`src/build_ai_context/`), the Rust core (`crates/`, used by the VS Code extension) and the Kotlin engine (`ide/intellij/engine/`) implement the same export format. A behavior change goes into all three with the shared golden fixtures in `ide/testdata/`. One exception: only the Rust core writes the code graph's `ids` section.
- The `baic` command from pip starts the Rust program and falls back to the Python engine ([`launcher.py`](src/build_ai_context/launcher.py)), so both must keep working.
- Commits, pull requests and merge commits carry the author's identity only: no co-author or tool trailers.
