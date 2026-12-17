# Contributing

Thanks for helping. Small, focused pull requests are easiest to review: one fix or feature
per pull request, with its tests.

## Setup

```bash
python3 -m venv .venv
.venv/bin/python -m pip install -e ".[dev]"
```

The CLI supports Python 3.9 and later. The IDE plugins need Node.js (VS Code) and a JDK
(JetBrains); run `npm ci` in `ide/engine-ts` and `ide/vscode` before their tests.

## Checks

Run the checks for the parts you changed:

```bash
.venv/bin/python -m pytest tests/ -q                       # Python CLI
npm --prefix ide/engine-ts test                            # TypeScript engine
npm --prefix ide/vscode test                               # VS Code plugin
(cd ide/intellij && ./gradlew :engine:test --no-daemon)    # Kotlin engine
```

## What to know before changing behavior

- The Python CLI (`src/build_ai_context/`), the TypeScript engine (`ide/engine-ts/`) and the
  Kotlin engine (`ide/intellij/engine/`) produce the same export format. A change to that
  format goes into all three, together with the shared golden fixtures in `ide/testdata/`.
  If you only know one of the languages, say so in the pull request and we will help.
- Product terms are in [`CONTEXT.md`](CONTEXT.md); past decisions are in [`docs/adr/`](docs/adr/).
- For a bug fix, add a test that fails without the fix.
- How each file format is handled is defined in one place, `src/build_ai_context/formats.py`.
  Add new binary formats there.
- Leave version numbers alone. Releases are cut by the maintainer
  ([`docs/RELEASING.md`](docs/RELEASING.md)).

## Reporting

Bugs and ideas: open an issue. Security problems: see [`SECURITY.md`](SECURITY.md).

By contributing you agree that your contribution is licensed under the MIT License of this
repository.
