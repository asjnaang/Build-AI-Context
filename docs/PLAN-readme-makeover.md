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
  VS Code and JetBrains section with "Staying up to date", reference folded into `<details>`.
- `3a626fb` adds `docs/assets/measure_export.py` and `tests/test_measure_export.py`: counts files on disk
  (without `.git`), runs `baic --non-interactive --all` into a temporary folder and groups the skipped files
  (dependencies, build output, secret-like, other).
- `c0c57ad` adds "Measured on this repository" (working copy after the developer setup: 12,284 files and
  300.5 MB on disk, 176 files and 1.2 MB exported; a fresh clone has 214 files) and ends the hero with it.
- `b5b0d71` adds the "Everything it can do" table; `47b26e0` the privacy line ("Runs on your machine and uploads
  nothing", checked: no network code in the CLI, the TypeScript engine or the Kotlin engine); `07ab007` links the
  GitHub release notes. `ide/vscode/CHANGELOG.md` stops at 0.1.0, so it is not linked.
- `8810e2e` rewrites folded reference lines in plain words and fixes the `--split` size in the options table
  (18 MiB there; the code and the rest of the README say 19.9 MB).
- Checked on a Linux cloud computer: 359 Python tests pass in a fresh `.venv`; `ide/engine-ts` and `ide/vscode`
  `npm test` pass; Kotlin `:engine:test` passes. `:plugin:test` and `:plugin:buildPlugin` could not run there
  (the IntelliJ platform download host is blocked). All README anchors and relative links resolve; the leak
  check on every commit since `main` is clean.
- README images use repo-relative paths (`docs/assets/...`), so they show on every branch on GitHub. Not checked:
  PyPI rendering; PyPI does not resolve relative image paths, so the images will not show on the PyPI page.
- The three commits from another session (`1df61bc`, `ec47c44`, `546fc43`) are now on `main` through #15, so a
  PR from this branch carries only the README work.

## Remaining work

1. Owner picks one clip; delete the other and its README mention. Both recorded on extension 0.2.2 from a clean
   copy with `docs/assets/record_vscode_demo.cjs` + `encode_demo.sh` (checked: exported counts match the captions,
   OCR of one frame per second shows no paths):
   - A `docs/assets/vscode-export.webp` (in the README hero now): 20 s loop, whole project (182 files), Export,
     the three files, the prompt. 311 KB.
   - B `docs/assets/vscode-walkthrough.webp`: 38 s captioned walkthrough, search + format filter, untick/tick,
     Export, manifest, prompt. 466 KB. To use it, swap the hero `src` or link it in the VS Code section.
2. Optional: JetBrains still or clip (needs the Mac).
3. Optional: a CLI changelog, or bring `ide/vscode/CHANGELOG.md` up to 0.2.2 (owner decision).

Owner only: repo topics (`vscode-extension`, `jetbrains-plugin`), description naming the IDE plugins, social
preview upload (a 1280x640 image was made from the clip's last frame, kept out of git), Open VSX publishing,
check the images on GitHub and PyPI after merge, and the pull request.

## Next action

On the Mac: pull `readme-makeover`, reread this file, then pick a clip (item 1).
