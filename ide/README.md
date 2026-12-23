# IDE plugins: build, install, test

Two hosts share one export format:

| Host | Source | Package | ID |
| --- | --- | --- | --- |
| VS Code | `ide/vscode/` | `ide/vscode/baic-X.Y.Z.vsix` | `asjnaang.baic` |
| IntelliJ IDEA, Android Studio | `ide/intellij/` | `ide/intellij/plugin/build/distributions/plugin-X.Y.Z.zip` | Build AI Context |

`X.Y.Z` comes from `ide/vscode/package.json` and `ide/intellij/gradle.properties`.
Run every command from the repository root.

## Prerequisites

- Node 20+ and npm, and Rust 1.80 or later for the VS Code extension's engine.
- JDK 21. If `JAVA_HOME` points at a JDK that was removed, set it for the command:
  `(cd ide/intellij && JAVA_HOME=$(/usr/libexec/java_home -v 21) ./gradlew ...)`
- The `code` CLI is often not on `PATH` on macOS. Use the full path, or add it with
  **Shell Command: Install 'code' command in PATH**:
  `CODE="/Applications/Visual Studio Code.app/Contents/Resources/app/bin/code"`

## VS Code

```sh
npm --prefix ide/vscode ci                    # first time, or after package-lock changes
npm --prefix ide/vscode run stage-engine      # build this machine's engine into ide/vscode/bin
npm --prefix ide/vscode test                  # compile + unit tests
npm --prefix ide/vscode run package           # writes ide/vscode/baic-X.Y.Z.vsix
"$CODE" --install-extension ide/vscode/baic-X.Y.Z.vsix --force
```

Then run **Developer: Reload Window**. To reinstall, repeat `package` and `--install-extension --force`
followed by a reload.

Installs are per profile. Add `--profile NAME` to install into a profile other than Default,
and check what each profile has:

```sh
"$CODE" --list-extensions --show-versions | grep -i -e baic -e build-ai-context
"$CODE" --profile NAME --list-extensions --show-versions | grep -i -e baic -e build-ai-context
```

Only `asjnaang.baic` may appear. The retired ID `asjnaang.build-ai-context` shadows the new
panel; remove it from every profile:

```sh
"$CODE" [--profile NAME] --uninstall-extension asjnaang.build-ai-context
```

## IntelliJ IDEA and Android Studio

```sh
(cd ide/intellij && ./gradlew :engine:test :plugin:test --no-daemon)       # tests
(cd ide/intellij && ./gradlew :plugin:buildPlugin --no-daemon)             # builds the zip
ls ide/intellij/plugin/build/distributions/                                # pick plugin-X.Y.Z.zip by name
```

Install: **Settings → Plugins → ⚙ → Install Plugin from Disk…**, choose the zip, restart the IDE.
To reinstall, uninstall the plugin there first, restart, then install the new zip. The
`distributions/` folder keeps old zips: always choose the file by its exact version, never
with a glob.

To try the plugin in a throwaway IntelliJ IDEA without touching your own:
`(cd ide/intellij && ./gradlew :plugin:runIde)`.

## Which build am I running?

The panel footer shows `Build AI Context vX.Y.Z` in both hosts. Read it before you test. If it
is not the version you just built, you are testing something else: reinstall, then reload.

## Quick manual check

Open a small project, open the **Build AI Context** panel, then:

1. Footer shows the version you built.
2. Paste two or more folder paths into **Paths** (space- or newline-separated) without
   pressing Enter. The file list updates on paste.
3. **Files selected** lists the files under those folders and nothing else. Source files
   outside them are not selected.
4. Tick **Include ignored paths** for git-ignored folders. Their files appear.
5. **Export** writes the bundle and manifest. The status line reads `N results · M selected · gzip`.

The full pre-release procedure, which is mandatory, is in [`docs/TESTING.md`](../docs/TESTING.md).
