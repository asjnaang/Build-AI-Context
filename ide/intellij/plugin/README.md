# Build AI Context (baic)

Export the open project into AI-readable text bundles. No Python, Node, or extra JRE.

Works in IntelliJ IDEA, Android Studio, WebStorm, PyCharm, and other IntelliJ Platform IDEs.

The **Build AI Context** tool window is one export-first panel: search, file format, **Export N files**, a checkable file tree, Options, and Last export.

gzip (tar-gz) is the default. Export writes bundles, a manifest, and `baic_prompt.md`. Restore unpacks a previous gzip export. The plugin stays on your machine.

## Install

See the [JetBrains Marketplace listing](https://plugins.jetbrains.com/plugin/36665-build-ai-context) for availability. You can also build the plugin from a checkout:

```bash
cd ide/intellij
./gradlew :plugin:buildPlugin
```

In the IDE, go to **Settings → Plugins**, open the gear menu, and choose **Install Plugin from Disk…**. Select the generated `plugin-*.zip` in `ide/intellij/plugin/build/distributions/` and restart.

## Use

1. Open a project. The catalog loads in the background.
2. Open the **Build AI Context** tool window (right side). It starts on the open project; **…** at the top chooses any other folder on your computer, without opening another window. Everything then works on that folder, and output goes into its own `.gen_files/`. **Back to current project** returns. Changing the folder clears the search and the ticks.
3. **Search files** matches path, filename, or category. **File format** narrows by extension (`All formats` clears it).
4. Uncheck files you do not want, or use **Select all results**. Oversized files start unchecked and show `large`.
5. Click **Export N files**. Only checked files in the current results are exported.
6. **Restore gzip** unpacks a previous export. **Refresh** reloads the catalog.

**Export options** holds package (gzip/text), task, categories, keywords, filename and paths; its **Advanced options** hold ignored paths, large files, single file, exclusions and extra formats. An output over 19.9 MB is written as numbered parts unless **Single file (no split)** is on. **Last export** opens the folder and `baic_prompt.md`.

## Mapping to `baic`

This Host covers the same workflow as the `baic` CLI: catalog, search and file-format filtering, selection by category / path / content keyword, gzip or text transport, restore, redact, secret skip, oversized-file handling, filetree, code graph, and project overview.

Settings live under **Settings → Tools → Build AI Context**. For sample projects, disable gitignore updates and set the output directory outside the project tree.

## Privacy

Scan and export run inside the IDE. Export writes to disk. Before sharing, review the selected files and manifest for personal data, credentials, and private paths. Gzip preserves original file bytes. Text redaction covers common credential patterns in file contents.
