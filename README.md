<h1 align="center">build-ai-context</h1>

<p align="center"><b>Your whole project. Any AI chat. Two attachments and one prompt.</b></p>

<p align="center">
Copy-pasting files into ChatGPT, Claude or Gemini loses some, mangles others and leaks secrets.<br>
Build AI Context packs exactly the files you choose into two attachments the AI can unpack and check, plus a prompt you paste once,
from your terminal, VS Code or a JetBrains IDE.<br>
On this repository's working copy it packs 176 of 12,284 files: 1.2 MB instead of 300 MB.
</p>

<p align="center">
<a href="#get-started">Get started</a> ·
<a href="#what-changes">What changes</a> ·
<a href="#measured-on-this-repository">Measured on this repository</a> ·
<a href="#vs-code-and-jetbrains-ides">VS Code and JetBrains</a> ·
<a href="#everything-it-can-do">Everything it can do</a> ·
<a href="#reference">Reference</a>
</p>

<table>
<tr>
<th>Terminal</th>
<th>VS Code</th>
<th>Android Studio</th>
</tr>
<tr>
<td><a href="docs/assets/e2e-terminal.mp4"><img src="docs/assets/e2e-terminal.webp" width="280" alt="In the terminal, baic exports the Kotlin files that mention Worker with the request written into the prompt; the payload and manifest are attached in a chat, the prompt is pasted as the first message, and the returned diff is applied with git apply"></a></td>
<td><a href="docs/assets/e2e-vscode.mp4"><img src="docs/assets/e2e-vscode.webp" width="280" alt="In VS Code, the panel exports the files that mention Worker, the Task placeholder in the prompt is replaced with the request, the payload and manifest are attached in a chat with the prompt pasted once, and the returned diff is applied with git apply"></a></td>
<td><a href="docs/assets/e2e-android-studio.mp4"><img src="docs/assets/e2e-android-studio.webp" width="280" alt="In Android Studio, the tool window takes the request in its Task field and exports the files that mention Worker; the payload and manifest are attached in a chat with the prompt pasted once, and the returned diff is applied with git apply"></a></td>
</tr>
<tr>
<td align="center"><a href="docs/assets/e2e-terminal.mp4">▶ Play full screen</a> · 2 min</td>
<td align="center"><a href="docs/assets/e2e-vscode.mp4">▶ Play full screen</a> · 2 min</td>
<td align="center"><a href="docs/assets/e2e-android-studio.mp4">▶ Play full screen</a> · 2½ min</td>
</tr>
</table>

<p align="center"><sub>Export with your request, attach the payload and manifest, paste the prompt once, then apply the returned <code>.diff</code>. Shown on Google's Sunflower sample app. AIPilot is a mock chat standing in for any AI chat; its replies are staged, the diff is real.</sub></p>

---

## Get started

| Where you work | Install | First export |
| --- | --- | --- |
| Terminal (Python 3.13+) | `uv tool install --python 3.13 build-ai-context`, or `pip install build-ai-context` | Run `baic` in your project and follow the menu |
| VS Code | [Build AI Context (baic)](https://marketplace.visualstudio.com/items?itemName=asjnaang.baic) on the Visual Studio Marketplace | Open **Build AI Context** in the Activity Bar, tick files, click **Export** |
| IntelliJ IDEA, Android Studio, PyCharm, WebStorm and other JetBrains IDEs | [Build AI Context (baic)](https://plugins.jetbrains.com/plugin/36665-build-ai-context) on JetBrains Marketplace | Open the **Build AI Context** tool window, tick files, click **Export** |

`pip` needs no admin rights and no compiler. On common macOS, Linux and Windows systems it installs the fast Rust
engine with the Python one, and `baic` uses Python by itself where the Rust program is missing or not allowed to run.

No Python 3.13 yet? [uv](https://docs.astral.sh/uv/getting-started/installation/) fetches it with the command above. On an older
Python, `pip` installs the last version that supported it. The IDE plugins do not need Python. Each export lands in `.gen_files/` in your project: one payload text
file, one `*_manifest_*.json` and one `baic_prompt.md`. Attach the payload and manifest to your AI chat, then paste
`baic_prompt.md` as your first message, with your request in its `## Task` block. The chat keeps the prompt in its
history: after that, just keep talking, and for a new export attach only its payload and manifest.

**Runs on your machine and uploads nothing.** The CLI and both IDE plugins have no network code: they read
your project and write the export to disk, and you decide what to attach.

## What changes

| You want to | Copy-pasting by hand | With Build AI Context |
| --- | --- | --- |
| Share a whole project | Paste files one by one and hope nothing is cut off | Two attachments, the files and a manifest, plus a prompt you paste once; very large exports are split into numbered parts |
| Know which file the AI means | The AI guesses where a snippet came from | Every file keeps its path, and the manifest lets the AI check each file byte for byte |
| Keep junk and secrets out | Dependencies, build output and `.env` files slip in | Those, known secret-like files and old exports are skipped automatically; an optional redaction mode replaces API keys, tokens and passwords |
| Explain the project layout | You describe it in the chat | An optional file tree and code map (definitions and imports) go with the export |

**Pick files your way:** everything, by language, by path, a mix with name filters, or by words in
the code (find every file that mentions `authenticate`).

## Measured on this repository

A default export (`baic . --non-interactive --all`) of this repository's working copy at commit `3a626fb`,
after the developer setup: a Python `.venv` with the dev dependencies, `npm ci` and the tests in
`ide/engine-ts` and `ide/vscode`, and the Kotlin engine tests in `ide/intellij`.

| What | Files | Size |
| --- | ---: | ---: |
| On disk, without `.git` | 12,284 | 300.5 MB |
| **Exported** | **176** | **1.2 MB** |
| Skipped: installed packages (`.venv`, `node_modules`) | 11,744 | |
| Skipped: build output and caches | 324 | |
| Skipped: secret-like files (two test fixtures) | 2 | |
| Skipped: other (images, lockfiles, CI settings, unsupported types) | 38 | |

Rerun it on your own checkout, or point it at any project folder:

```bash
.venv/bin/python docs/assets/measure_export.py .
```

**Limits.** The counts depend on what is installed in the checkout: a fresh clone of the same commit has 214
files, of which the same 176 are exported. The script counts files and bytes, not AI tokens. It was run on
Linux; the clip and the terminal image on this page come from separate runs. How each skipped file is grouped is
defined in [`docs/assets/measure_export.py`](docs/assets/measure_export.py).

## In the terminal

The command is `build-ai-context`, or `baic` for short.

<p align="center">
<img src="docs/assets/cli-export.svg" width="760" alt="baic selects 39 Python files out of 172 supported files and writes the export and its manifest">
</p>

```bash
# Interactive mode (recommended for first use)
baic

# Export everything supported
baic . --all

# Export specific languages
baic . --non-interactive --categories python typescript

# Also export ignored or generated paths you name
baic . --all --force-ignored --paths outputs/knowledge outputs/latest-run
```

Long exports show what they are doing and for how long, with counts when the total is known. When the output
goes to a file or another program, each stage prints one line when it starts and one when it ends. The image above was drawn from a
real run on this repository by [`docs/assets/render_cli_demo.py`](docs/assets/render_cli_demo.py).

## VS Code and JetBrains IDEs

Each IDE shows one **Build AI Context** panel: the working folder, search, file format, Export, a checkable file tree, Options and
Last export (Reveal output, Manifest, Open prompt). The panel uses the same compressed package as the CLI's
default (`tar-gz`, labelled **gzip** in the IDE) and writes the same `baic_prompt.md`. No Python is needed.

**Staying up to date.** Plugin releases are published to the Visual Studio Marketplace and JetBrains
Marketplace from this repository, so your IDE offers each new version through its normal extension or plugin
updates. The panel footer shows the installed version (for example `Build AI Context v0.2.1`). If an older VS
Code copy installed under the previous ID `asjnaang.build-ai-context` is still present, the extension tells you
to uninstall it and reload the window. What changed in each version of the CLI and the plugins is in the
[release notes](https://github.com/asjnaang/build-ai-context/releases).

To build the plugins yourself, see [`ide/README.md`](ide/README.md), [`ide/vscode/README.md`](ide/vscode/README.md)
and [`ide/intellij/plugin/README.md`](ide/intellij/plugin/README.md).

## For coding agents

`baic mcp` lets a coding agent ask for "the context for this folder, under this many tokens" and get one compact answer
instead of reading the project file by file: the most relevant files in full, outlines with line numbers for the rest.
It only reads, and only the folders you name. It needs the Rust engine, which pip installs on common
systems. Set-up, tools and limits: [docs/MCP.md](docs/MCP.md).

## Everything it can do

| Feature | What you get | In the terminal |
| --- | --- | --- |
| Pick files | Everything, by language, by path, a mix with name filters, or every file that contains a word | `baic` menu, `--categories`, `--paths`, `--keywords` |
| File tree | A list of every exported path, so the AI sees the project layout | `--tree`, included in every export |
| Code graph | The definitions in each file and which files import which, most-imported first | `--graph` |
| Redaction | API keys, tokens and passwords replaced with `<REDACTED>` in the readable export | `--transport text --redact` |
| Split | Any output over 19.9 MB cut into numbered parts, for chats with upload limits | On by default; `--no-split` turns it off |
| Restore | The exact files rebuilt from a compressed export | `--restore` |
| Task prompt | Your question written into `baic_prompt.md`, ready to send | `--task`, `--tc` |

The panels start on the open project. **…** at the top chooses any other folder on your computer, as `baic FOLDER`
does in the terminal: search, export, file tree and code graph then use that folder and write to its own
`.gen_files/`. **Back to current project** returns, and every launch starts on the open project again.

The VS Code and JetBrains panels offer the same features through search, **File format** and **Options**.

## Reference

Everything below is folded; open the part you need.
<details>
<summary><b>Interactive mode</b></summary>

Run `baic` with no flags for a menu: export everything, pick by language, by path, a mix of languages,
paths and name filters, or every file containing a word. A checkbox list then lets you untick files before
export, and you can run several exports in one session.

</details>

<details>
<summary><b>CLI Options</b></summary>

| Option | Description | Example |
|--------|-------------|---------|
| `project_root` | Directory to scan (default: current) | `baic /path/to/project` |
| `--tree` | Generate filetree only, exit; over 19.9 MB it becomes parts with a prompt | `baic --tree .` |
| `--graph` | Generate code graph only (catalog + imports), exit; over 19.9 MB it becomes parts with a prompt | `baic --graph .` |
| `--format` | Graph file format: `txt` (default) or `json` | `--graph --format json` |
| `--categories` | Export by category | `--categories python typescript` |
| `--all` | Export all normally discoverable files; explicit `--paths` remain additive | `--all --force-ignored --paths outputs/run` |
| `--paths` | Export these files or folders without prompts. Only they are scanned, unless `--all` is also given | `--paths src tests` |
| `--changed [BRANCH]` | Export what differs from a branch (default: the main one), uncommitted files too, with the project files those import and the diff | `baic --changed main` |
| `--keywords` | Search in code content | `--keywords TODO FIXME` |
| `--exclude-paths` | Skip files/folders during the scan (never read) | `--exclude-paths tests fixtures` |
| `--exclude-formats` | Remove file extensions from the final selected set | `--exclude-formats .json .md` |
| `--task` | Write your task into the generated prompt | `--task "Fix the reported issue"` |
| `--task-clipboard`, `--tc` | Write the task from the macOS clipboard into the prompt | `--tc` |
| `--non-interactive` | Run without prompts | `--non-interactive` |
| `--max-file-lines` | Skip repo source files with ≥ N lines when bundling (default: 3000; `0` = no limit). Bundle output size stays fixed at 8000 lines. | `--max-file-lines 10000` |
| `--force-ignored` | Include everything under `--paths`, also what `.gitignore` leaves out: a listed folder comes in with all supported files in it, earlier exports in `.gen_files` too. Dependency and build folders inside it, such as `node_modules`, come in only when listed themselves. Leave parts out with `--exclude-paths` or `--exclude-formats`; secret-like files still require `--include-secret-files` | `--paths .gen_files/reports --force-ignored` |
| `--force-include-formats` | Include otherwise unsupported extensions in `tar-gz` transport; accepts `rs`, `.rs`, or `*.rs` | `--force-include-formats .rs .sqlite3` |
| `--force-bundle` | Bundle selected files regardless of the per-file line limit; oversized JSON is sampled when possible | `--paths reports --force-bundle` |
| `--transport` | `tar-gz` (default) or readable `text` bundles | `--transport text` |
| `--no-split` | Write each output as one file, whatever its size. By default no payload, text bundle, file tree or code graph is over 19.9 MB | `--no-split` |
| `BAIC_ENGINE` | Environment variable: `python` always uses the Python engine, `rust` never falls back to it | `BAIC_ENGINE=python baic .` |
| `--no-ids` | Leave the UI identifiers out of the code graph | `--graph --no-ids` |
| `--binary-policy` | `include` (default), `skip`, or `compressed-only` | `--binary-policy compressed-only` |
| `--output-dir` | Custom output folder | `--output-dir ./my-bundles` |
| `--project-overview` | Generate architecture overview | `--project-overview` |
| `--include-secret-files` | Include `.env` files, `*.pem`, `*.key`, `id_rsa`, `id_ed25519` and Firebase configs (careful!) | `--include-secret-files` |
| `--redact` | Redact secrets from output | `--redact` |
| `--restore` | Rebuild the exact files from a `tar-gz` export | `baic --restore ./export-dir` |
| `--update-headers` | Add or repair path headers in Python and front-end source files | `baic --update-headers .` |
| `--version` | Show version | `--version` |

Options that take several values accept spaces, commas or both: `--exclude-formats .json .md` and
`--exclude-formats .json,.md` do the same. `--keywords` is the exception: only spaces separate keywords, a comma is part
of one, and a keyword that holds spaces is quoted, as in `--keywords "def login" "add(a, b)"`. In the VS Code and
JetBrains panels, spaces and commas both separate keywords. A path with a comma in its name can't be given; name the
folder around it.

### Including project-specific formats

Use `--force-include-formats` when a project contains extensions that are not in the built-in
category registry and the output uses the default `tar-gz` transport:

```bash
baic . --all --force-include-formats .rs .sqlite3
```

The override is intentionally rejected with `--transport text`. Compressed transport preserves
the original bytes, while readable text bundles would need a stable text or binary representation
policy. Existing ignore rules, secret-file protection, and explicit exclusions still apply. A forced
binary file is detected and represented internally as Base64, then archived from its original byte
snapshot.

</details>

<details>
<summary><b>Categories Supported</b></summary>

| Category | Extensions |
|----------|------------|
| `python` | `.py` |
| `typescript` | `.ts`, `.tsx` |
| `javascript` | `.js`, `.jsx`, `.mjs`, `.cjs` |
| `java_kotlin` | `.java`, `.kt`, `.kts`, `.gradle` |
| `ios_apple` | `.swift`, `.m`, `.h`, `.plist` |
| `web_ui` | `.html`, `.css`, `.scss`, `.vue`, `.svelte` |
| `shell` | `.sh`, `.bash`, `.zsh` |
| `flutter` | `.dart` |
| `config_docs` | `.json`, `.jsonl`, `.yaml`, `.toml`, `.md`, `.txt`, `.log`, `.sql`, `.csv` |

`.log` and `.jsonl` files are supported as config/docs. Files ignored by `.gitignore` remain
excluded by default; include a specific ignored path with `--paths <path> --force-ignored`.

### Category Aliases

Shortcuts you can use: `py`→`python`, `ts`→`typescript`, `js`→`javascript`, `android`→`java_kotlin`, `ios`→`ios_apple`, `web`→`web_ui`, `sh`→`shell`, `dart`→`flutter`

</details>

<details>
<summary><b>Output files</b></summary>


The default package (`tar-gz`) writes three files: one payload text file and one manifest to attach, and
`baic_prompt.md` to paste as your first message. The payload holds your selected files, unchanged, in a compressed archive written out as text,
because many AI chats accept text files but not archives. The manifest lets the AI check the payload and every
file in it.

No file is over 19.9 MB by default, because many chats refuse larger ones:

| Output | When it would be over 19.9 MB |
|--------|-------------------------------|
| Compressed payload | Written as `*_payload_part_001_of_003_*.txt` and so on; the prompt explains how to join them |
| Text bundle | Closed early, and the next file goes into a new bundle |
| File tree inside a text export | Written beside the bundles as `*_file_tree_*_part01of02.txt`; the prompt says to read them |
| `--tree` or `--graph` | Written as `*_part01of03` files, plus one `*_parts_prompt_*.md` that lists the parts in order |

`--no-split` keeps each of these in one file. Text bundles still end after 8,000 lines. The manifest is always one
file; baic warns if a very large project takes it over the limit. A text export leaves out a file that has a single
line over the limit, and names it; the compressed export takes it.

With `--transport text` you get a readable package instead: `*_bundle_*.txt` files of up to 8,000 lines each,
with every file between a `BEGIN FILE` and an `END FILE` line, plus the manifest and `baic_prompt.md`.

Examples:

```bash
# Export with the default gzip transport.
baic . --all
baic . --non-interactive --paths src tests

# Readable text bundles instead of the compressed payload.
baic . --all --transport text
```

Redaction works only with `--transport text`: the compressed package keeps every file byte for byte, so it
cannot change them. The archive lives inside the text payload; no `.tar.gz`, `.gz` or `.zip` file is left in the
output folder.

PDF files are binary. With `--transport text`, BAIC wraps their original bytes as Base64 in the readable
bundle, just as it does for `.gz` files; the manifest records `encoding: base64`, the original byte size,
and the original SHA-256. With `--transport tar-gz`, the PDF is stored byte-for-byte in the internal TAR
before the payload is Gzip-compressed and Base64-encoded. PDFs larger than 15 MiB are called out in the
manifest warnings and in the completion output. Because most PDFs already compress their streams, Gzip may
not reduce their size significantly.

Use `--binary-policy include` to retain supported binary files in either transport, `skip` to omit them, or
`compressed-only` to omit them from readable text bundles while retaining them with `--transport tar-gz`.
BAIC never switches package type on its own. The manifest lists each packed file once, with its size and SHA-256,
and separately the files a binary policy left out, with their counts, so the AI can tell them apart.

</details>

<details>
<summary><b>File tree</b></summary>


Generate a path list that AI agents can parse: one full relative path per line, each ending with a comma:

```bash
# Generate filetree only (quick project overview)
baic --tree .
baic --tree /path/to/project

# Filetree is automatically included in exports
baic . --non-interactive
```

Example filetree output:
```
root: myproject
file_count: 4

paths:
README.md,
main.py,
src/app.kt,
src/config.xml,

types:
config_docs: 2
java_kotlin: 1
python: 1
```

</details>

<details>
<summary><b>Changed files</b></summary>

`baic --changed` packs a branch for review: each changed file whole, the project files those import, and the diff.

```bash
baic --changed                              # what differs from the main branch
baic --changed develop --transport text     # from another branch, as readable text
baic --changed --redact --transport text    # secrets masked, in the diff too
```

It compares the files on disk with the commit where your branch left the other one, so uncommitted and new files
count, and later commits on the other branch don't. The diff is `baic_changes.diff` in the output folder, and it covers
only files that are in the export. A new file you haven't added to Git yet is packed whole but isn't in the diff;
`git add` it first to see it there too. The manifest lists the changed and the deleted files. Imports are found as for the
code graph, one step deep. It needs `git`.

</details>

<details>
<summary><b>Code graph</b></summary>


`baic --graph` writes a short map of the project for the AI: the functions and classes defined in each file,
and which files import which. It scans once and exits, like `--tree`.

```bash
# Graph only (txt by default)
baic --graph .
baic --graph /path/to/project

# Same facts as JSON
baic --graph --format json .

# Tree + graph, one scan
baic --tree --graph .
```

With the Rust engine, Python is parsed with tree-sitter and the other languages with patterns; `build-ai-context[graph]` changes nothing there.

With the Python engine, Python is parsed with the stdlib `ast` module. TypeScript/JavaScript, Kotlin, Swift, Java, and Dart use tree-sitter when `build-ai-context[graph]` is installed (`pip install 'build-ai-context[graph]'`, Python 3.10+). Without that extra, those languages still get a heuristic catalog + imports so `--graph` never requires a native wheel.

Example:

```
root: myproject
file_count: 4
parsed: 3
skipped: 1
engine: ast, tree-sitter
languages: python=2, typescript=1

catalog:
src/cli.py:
  rank: 0.4120,
  fn: main @12,
  fn: run_exporter @40,
src/models.py:
  rank: 0.1881,
  class: SourceFile @14,

imports:
src/cli.py --> src/exporter.py,
src/cli.py --> src/models.py,
```

Files that many other files import come first (ranked with PageRank over the project's own imports, like
Aider's repo map). Each definition carries its line number so the AI can point to it. In TypeScript and JavaScript,
exported constants (`export const NAME`) are listed as `const`; local ones are not. `--format json` gives the
same facts for other tools.

**UI identifiers.** The graph ends with an `ids` section when the project has any: where each identifier is declared
and used. An identifier seen in a running app, a UI test or a crash report then leads to its code.

```
ids:
login_btn:
  declared: android res/layout/fragment_login.xml @5 in LoginFragment > Button,
  used: android LoginFragment.kt @88 in LoginFragment.onViewCreated,
login_submit:
  declared: android ui/Login.kt @12 in LoginScreen > Button = LoginTags.SUBMIT,
row_*:
  declared: android ui/Login.kt @14 in LoginScreen > Row = "row_$it",
```

| Platform | Declared by | Used by |
| --- | --- | --- |
| Android | `android:id`, `type="id"` items, Compose `testTag` | `R.id`, view binding (`binding.x`, `binding.apply { x }`), `onNodeWithTag`, `hasTestTag`, `By.res` |
| iOS | `accessibilityIdentifier` in SwiftUI, UIKit and Objective-C | XCUITest queries such as `app.buttons["…"]` |
| Web | `data-testid`, `data-test`, `data-cy`, `data-qa`, `id` | `getByTestId`, `getElementById`, `[data-testid=…]` |
| React Native | `testID`, `nativeID` | `getByTestId`, `by.id` |
| Flutter | `Key`, `ValueKey`, `Semantics(identifier:)` | `find.byKey`, `bySemanticsIdentifier` |

- `com.app:id/login_btn`, `@+id/login_btn` and `R.id.login_btn` are all listed as `login_btn`.
- After `=` comes what the source writes. A constant is followed to its text, and a part built at run time is `*`.
- What cannot be read from the source is under `(set at run time)` with its expression, never guessed. In JSON its `id`
  is `null`. A constant is followed only where it is in reach: in the same file, imported, or in the same package.
- Storyboards and xibs are not read. The section comes from the Rust engine; the Python engine and the JetBrains
  plugin do not write it. `--no-ids` leaves it out.

It is not a full call graph. Imports of the project's own files are linked to those files where possible;
third-party and standard-library imports stay as module names.

</details>

<details>
<summary><b>Redaction and what gets skipped</b></summary>


Redaction is off by default. Use the text transport to redact common credential patterns before sharing:

```bash
# Without redaction (default) - code stays intact
baic . --non-interactive

# With redaction - secrets are replaced with <REDACTED>
baic . --non-interactive --transport text --redact
```

Redaction covers patterns such as API keys, tokens, passwords, and private keys in text bundle contents, also in pasted diffs. Review the selected files, manifest, and any task text before sharing. These can include personal data, project and file names, or other private information. Gzip preserves the original file bytes.

<details>
<summary><b>What Gets Excluded</b></summary>

### Automatically Skipped (No config needed)

- **Dependencies and build output**: `node_modules`, `__pycache__`, `.venv`, `.gradle`, `Pods`, `build`, `dist`, `out`, `target`
  and many more, for web, Python, Java, iOS, Android, Flutter, .NET, C++, Rust, Go, PHP, Ruby and others. The whole
  list is in [`ide/policy/policy.json`](ide/policy/policy.json)
- **Only sometimes**: `bin` beside a .NET project file, `env` when it is a Python or conda environment, `vendor` when it holds
  downloaded Go or PHP packages, and `vendor/bundle`. Otherwise their files are exported like any others
- **Tool folders**: `.git`, `.idea`, `.vscode` and the like, but not `.github`
- **Generated outputs**: `.gen_files` folders, plus legacy `exported_sources*` folders for backward compatibility
- **Lock files**: `package-lock.json`, `npm-shrinkwrap.json`, `yarn.lock`, `pnpm-lock.yaml`
- **System files**: `.DS_Store`, `thumbs.db`, `*.swp`

### Large Files

Line thresholds apply only to textual source formats. Base64 is a transport representation, so binary formats are
controlled by `--binary-policy` and byte-size warnings rather than by encoded line count.

- **>= 1500 lines**: Exported and reported under manifest `warnings`
- **>= 3000 lines**: Excluded by default; interactive mode lets you select files to include anyway

Use `--force-bundle` to disable the per-file line limit for selected files. For oversized JSON, the exporter samples the document when retaining its
schema and representative values is more useful than skipping them. The exporter
retains up to five representatives per structural shape, reducing to a minimum of
three when necessary. Sampling is in memory and never rewrites source files.

```bash
baic . --non-interactive --paths data --force-bundle

# Include an explicitly requested generated/ignored directory
baic . --non-interactive --paths .gen_files/git_commit_exports/run \
    --force-ignored --force-bundle
```

### Secrets (Known secret-like paths skipped by default; include with `--include-secret-files`)

- `.env` files and variants
- Private keys (`*.pem`, `*.key`, `id_rsa`, `id_ed25519`)
- Certificates, keystores, Firebase configs. Certificates and keystores also need their extension in
  `--force-include-formats`, such as `.crt` or `.p12`

These exclusions match known file and path patterns; they do not detect or remove credentials embedded in ordinary source files. `--redact` replaces common credential patterns only in text transport, and is off by default. Review the selected files and output before sharing.

</details>

</details>

<details>
<summary><b>Exclusions and the task prompt</b></summary>

### Exclude paths or file formats from a selection

An excluded file or folder that exists is skipped during the scan: baic never walks into it or
reads it, even with `--force-ignored`, so it is also left out of the filetree, `--tree` and
`--graph`, and the manifest records the path you excluded. Other inputs (a bare file name, or a
path that matches nothing on disk) are removed from the selected set just before bundling.

```bash
# Include src and tests, then remove fixtures and all JSON/Markdown files
baic . --non-interactive --paths src tests \
    --exclude-paths tests/fixtures \
    --exclude-formats .json .md
```

`--exclude-paths` accepts the same relative paths, absolute paths, filenames, folders, commas,
and multiline input as `--paths`. `--exclude-formats` accepts `json`, `.json`, or `*.json`.

### Include the task in the generated AI prompt

```bash
baic . --non-interactive --paths src/components src/utils \
    --task "Review these files and fix the issues we discussed."
```

The task replaces the placeholder under `## Task` in the transport-specific source template. Both transports
still generate the same prompt file name, `baic_prompt.md`. The templates live once, in
`prompts/baic_prompt_gzip.md` and `prompts/baic_prompt_text.md`. The CLI wheel and both IDE packages copy
those files at build time. `prompts/baic_prompt_parts.md` is the prompt for a file tree or code graph in parts.
Omit `--task` to keep the placeholder.

For long multiline tasks, JSON, quotes, or other shell-sensitive content, copy the
complete task and use `--tc` (or `--task-clipboard`). The CLI reads the clipboard
internally, so the content is not parsed by the shell:

```bash
baic . --non-interactive --paths src/components src/utils --tc
```

Simple aliases are sufficient:

```zsh
alias baicp='baic . --non-interactive --paths'
alias baick='baic . --non-interactive --keywords'
alias baica='baic . --all'
```

</details>

<details>
<summary><b>Using the export with an AI assistant</b></summary>

1. **Run the exporter**: `baic . --categories python`, or click **Export** in the IDE panel.
2. **Write your request**: pass `--task "..."`, fill the panel's **Task** field, or replace the placeholder in the
   `## Task` block of `baic_prompt.md`.
3. **Attach the payload and manifest**: the `*_payload_*.txt` file from the default `tar-gz` package (or the
   readable `*_bundle_*.txt` files if you chose `--transport text`) and the `*_manifest_*.json` file.
4. **Paste the prompt as your first message**: paste the whole of `baic_prompt.md` into the chat box instead of
   attaching it. The AI validates and extracts the exact repository files before it works on your request.
5. **Keep talking**: the prompt stays in the chat history, so later messages need no prompt. For a new export in
   the same chat, attach only its payload and manifest.
6. **Apply the fix**: for code changes the prompt asks for Git-compatible `.diff` files, zipped when there are
   several. Check one with `git apply --check FILE.diff`, then apply it with `git apply FILE.diff`.

Example request for the `## Task` block:
> "Find the authentication logic in src/auth.py and add password reset functionality."

</details>

<details>
<summary><b>Large exports and restore</b></summary>

#### Large files in a compressed export

One PDF, SQLite database or already compressed file can be bigger than a
19.9 MB payload. Such a file is cut into parts across payloads, the manifest records how to join them
(`transport.reassembly`), and the extractor in `baic_prompt.md` or `baic --restore` puts the original back byte for
byte. Each payload can still be checked on its own.

#### Restore a compressed export

A `tar-gz` export can be rebuilt byte-for-byte from its generated manifest and payload files. The restore source
and destination both have useful defaults:

- `baic --restore` reads the export from the current directory.
- The default destination is `PROJECT_NAME` under the current working directory, derived from the manifest's
  `project_root`.
- Passing an export directory or exact manifest changes only the source. It does not make that directory the
  destination.

From inside an export directory:

```bash
baic --restore
```

From its parent or any other directory:

```bash
baic --restore ./exported_sources_my-project_20261112T120000
```

Both commands create `./my-project` unless `--restore-output` is supplied:

```bash
baic --restore ./exported_sources_my-project_20261112T120000 \
  --restore-output ./rebuilt-project
```

An existing destination is rejected. Use `--restore-force` with `--restore` only when that complete destination
should be replaced. BAIC never restores over or deletes the export source directory.

Restore validates the manifest, every payload and Base64 body, decoded archives, safe paths, entry hashes, and
split-file reassembly before atomically publishing the rebuilt files. Readable `text` bundles are not accepted
because they may be redacted and do not preserve every selected source byte.

</details>

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md). Releases are automated from `main`. Version rules, local CLI and IDE checks, and the release checklist are in [docs/RELEASING.md](docs/RELEASING.md). Coding agents start at [AGENTS.md](AGENTS.md).

## License

Apache License 2.0. See [LICENSE](LICENSE) and [NOTICE](NOTICE). Versions published before
the change in December 2026 were released under the MIT License and stay under it.
