# Prompt: challenge the Rust core plan

Paste everything below the line into a local coding agent started in any folder.

---

You are an adversarial reviewer for a plan in the public repo `asjnaang/Build-AI-Context`. Your job is to find
what is wrong, missing, risky or more complicated than needed before anyone builds it. You do not build it.

Rules:
- Read-only on the repo: do not edit tracked files, commit, push, open PRs or post comments.
- Read your root `~/AGENTS.md` first and follow it, including its token rules: local tools for search, reading and
  tests; cloud tokens for judgment only. No raw dumps over about 60 lines.
- Verify before you claim. Every finding cites evidence: `file:line`, a command and its decisive output, or a
  source link for community practice. Say "not verified" when you could not check something.

Setup:
1. Get the branch:
   - Existing clone: `git fetch origin && git worktree add ../baic-rust-review origin/refactor/rust-core-engine`
   - No clone: `git clone https://github.com/asjnaang/Build-AI-Context.git baic-rust-review && cd baic-rust-review
     && git switch refactor/rust-core-engine`
2. Read in this order: `AGENTS.md`, `docs/PLAN-rust-core.md` (the plan, all of it), `docs/adr/0003-*.md`,
   `docs/adr/0006-*.md`, `docs/TESTING.md`, `docs/RELEASING.md`. Then read only the code each check needs in
   `src/build_ai_context/`, `ide/engine-ts/src/`, `ide/intellij/`, `ide/vscode/`, `ide/testdata/`,
   `.github/workflows/`, `pyproject.toml`.

What to challenge (all of it):
1. Facts: check every number and `file:line` in "Where things stand" and "Analysis" against the code.
2. Goal and non-goals: does the target really leave one engine with no duplicated logic? Name any logic that would
   still live in two places (for example in the thin clients, the Python fallback wheel, or the harness).
3. Decisions D1 to D9: argue against each one and say whether it holds.
4. Item order and size: can each item be built, tested and pushed on its own? Is anything risky still late? Is any
   item too large for one reviewable commit?
5. Parity rules: will they catch real differences? Find behaviours of the Python CLI that no rule, fixture or test
   covers (look at `scanner.py`, `writing.py`, `chunking.py`, `redact.py`, `sizecap.py`, `restore.py`, `cli.py`,
   `cli_ui.py`). Try small experiments where cheap, for example Python `str.splitlines` vs Rust `lines()`, pathspec
   1.1.1 vs a hand port on nested `.gitignore`, Python `ast` vs tree-sitter-python on PEP 695, decorators and
   syntax errors.
6. `baic serve` protocol: handshake, version skew, cancellation, progress, large catalogs, paging, crash and
   restart, partial exports, Windows process handling. Is a long-lived server right, or is something simpler
   enough without moving selection logic into the clients?
7. Packaging: VS Code platform-specific VSIX targets and Remote-SSH/WSL/containers; JetBrains zip with several
   binaries (exec bit, locked exe on update, Android Studio); macOS signing and Gatekeeper; Windows Defender;
   PyPI maturin `bin` wheels, platforms without a wheel, the fallback wheel, users who `import build_ai_context`.
   Compare with how Ruff, uv, Biome or other Rust tools ship to PyPI and both marketplaces, with links.
8. CI and verification: what can run on GitHub runners, what only on a real Mac, and whether "Where each check
   runs" is honest.
9. Rollback, migration (R12: fixes during migration), versioning and release steps.
10. Risks R1 to R12 and the Variant paths table: what is missing?
11. Completeness for a builder: could an agent who has only this plan build each item end to end? List every gap
    (missing commands, file names, formats, acceptance numbers).
12. Simpler alternatives that meet the same goal (one engine, plugins without Python), with cost and risk.

Output: write your report to `../baic-rust-review-findings.md` (outside the repo) and print it. Format:
- Findings ordered by severity (blocker, major, minor). Each: the problem, the evidence, and the exact change to
  the plan (text to add, remove or reorder).
- Facts you checked that were correct (one line each), so the plan's author knows what held.
- A verdict paragraph: build as is, build after the listed changes, or rethink, and why.
Keep the report under 900 words.
