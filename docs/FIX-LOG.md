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
