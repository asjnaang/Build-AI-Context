Where: developer-tooling · agent
Scope: developer-tooling-only (VS Code and Android Studio export panels)

- Problem and cause. Panel updates could reset the VS Code file tree position, and export controls crowded the file browser.
- Fix. Keep tree position and disclosure state during updates, collapse export options, and show in-panel progress and result actions in both IDEs.
- Verification. VS Code host and engine tests, Kotlin engine tests, and both packages. The installed VSIX exported filtered files and all restored files matched the source bytes.
- Commit. This change.
