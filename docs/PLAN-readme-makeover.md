# Handoff — README makeover

Project and branch · Build-AI-Context / `readme-makeover`
Date · 2026-12-16

## Objective

Make the README easier for new users and more convincing without any claim the code does not support: a
real clip of the IDE plugin, one install table for the terminal, VS Code and JetBrains, how plugin updates
arrive, and the long reference folded away.

## Verified state

- `249af36` adds `docs/assets/vscode-export.webp` (16 s, 254 KB, recorded on VS Code extension 0.2.1 in an
  isolated profile on a clean `git archive` copy) and `docs/assets/cli-export.svg`, drawn from a real run by
  `docs/assets/render_cli_demo.py PROJECT_DIR` (run it on a clean copy, not a working tree).
- `5d715b6` reworks `README.md`: hero + clip, Get started table, What changes in plain words, terminal section,
  VS Code and JetBrains section with "Staying up to date", reference folded into `<details>`. Fixes the
  AI-assistant steps (`tar-gz` is the default) and the manifest name (`*_manifest_*.json`, not `MANIFEST.json`).
- Checked: every claim against the code; the Visual Studio Marketplace listing is live; the extension is not on
  Open VSX; all anchors and relative links resolve; leak check passes.
- Not checked: Python tests (local `.venv` pointed at an old path); PyPI rendering. Images use
  `raw.githubusercontent.com/.../main/` URLs, so they show only after merge.
- The branch also carries three commits from another session (`1df61bc`, `ec47c44`, `546fc43`: Paths fix and
  the 1.2.1 / 0.2.2 release). Decide whether they belong in this branch before opening a PR.

## Remaining work

1. Re-record the clip on extension 0.2.2 without the Extensions update badge. Launch VS Code with
   `--remote-debugging-port`, a short `--user-data-dir` and `--extensions-dir`, install the VSIX, drive the
   panel webview and capture with a CDP screencast; crop to the panel and editor, encode animated WebP
   (15 fps, lossy q 78). Check one frame sheet and read the frames for paths. The clip was already pushed,
   so replace it with a new commit.
2. Measured number: a script plus a test counting files on disk, exported and skipped (dependencies, builds,
   secret-like files) on this repo. Own commit.
3. "Measured on this repository" section with the numbers, rerun command and limits; hero ends with the number.
4. "Everything it can do" table: selection modes, file tree, code graph, redaction, split, restore, task prompt.
5. Privacy line under Get started: runs on your machine and uploads nothing (no network code in the CLI, the
   TypeScript engine or the Kotlin engine).
6. Link `ide/vscode/CHANGELOG.md`; the CLI has no changelog yet (owner decision).
7. Plain-words pass on folded reference lines ("BAIC writes readable, framed…").
8. Run tests: fresh `.venv`, `pip install -e .` plus pytest, `python -m pytest tests/ -q` (owner approved
   installing dev dependencies: pending).
9. Social preview 1280x640 from the clip (kept out of git).
10. Optional: JetBrains still or clip.

Owner only: repo topics (`vscode-extension`, `jetbrains-plugin`), description naming the IDE plugins, social
preview upload, Open VSX publishing, check the images on GitHub and PyPI after merge.

## Next action

`git pull` on `readme-makeover`, reread this file, then start with item 1 or 2.
