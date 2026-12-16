<h1 align="center">build-ai-context</h1>

<p align="center"><b>Your whole project. Any AI chat. Three attachments.</b></p>

<p align="center">
Copy-pasting files into ChatGPT, Claude or Gemini loses some, mangles others and leaks secrets.<br>
Build AI Context packs exactly the files you choose into three uploads the AI can unpack and check,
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

<p align="center">
<img src="https://raw.githubusercontent.com/asjnaang/build-ai-context/main/docs/assets/vscode-export.webp" width="760" alt="In VS Code, narrowing the file list to Python files under src and clicking Export writes the package and opens the generated prompt">
</p>

---

## Get started

| Where you work | Install | First export |
| --- | --- | --- |
| Terminal (Python 3.9+) | `pip install build-ai-context` | Run `baic` in your project and follow the menu |
| VS Code | [Build AI Context (baic)](https://marketplace.visualstudio.com/items?itemName=asjnaang.baic) on the Visual Studio Marketplace | Open **Build AI Context** in the Activity Bar, tick files, click **Export** |
| IntelliJ IDEA, Android Studio, PyCharm, WebStorm and other JetBrains IDEs | [Build AI Context (baic)](https://plugins.jetbrains.com/plugin/36665-build-ai-context) on JetBrains Marketplace | Open the **Build AI Context** tool window, tick files, click **Export** |

The IDE plugins do not need Python. Each export lands in `.gen_files/` in your project: one payload text
file, one `*_manifest_*.json` and one `baic_prompt.md`. Attach all three to your AI chat and add your question.

**Runs on your machine and uploads nothing.** The CLI and both IDE plugins have no network code: they read
your project and write the export to disk, and you decide what to attach.

## What changes

| You want to | Copy-pasting by hand | With Build AI Context |
| --- | --- | --- |
| Share a whole project | Paste files one by one and hope nothing is cut off | Three attachments: the files, a manifest and a ready prompt; very large exports can be split into more parts |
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
<img src="https://raw.githubusercontent.com/asjnaang/build-ai-context/main/docs/assets/cli-export.svg" width="760" alt="baic selects 39 Python files out of 172 supported files and writes the export and its manifest">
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

Long exports show the active stage and elapsed time. File, chunk and payload counts appear when the work has a
known total; redirected output uses concise stage start and completion lines. The image above was drawn from a
real run on this repository by [`docs/assets/render_cli_demo.py`](docs/assets/render_cli_demo.py).

## VS Code and JetBrains IDEs

Each IDE shows one **Build AI Context** panel: search, file format, Export, a checkable file tree, Options and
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

## Everything it can do

| Feature | What you get | In the terminal |
| --- | --- | --- |
| Pick files | Everything, by language, by path, a mix with name filters, or every file that contains a word | `baic` menu, `--categories`, `--paths`, `--keywords` |
| File tree | A list of every exported path, so the AI sees the project layout | `--tree`, included in every export |
| Code graph | The definitions in each file and which files import which, most-imported first | `--graph` |
| Redaction | API keys, tokens and passwords replaced with `<REDACTED>` in the readable export | `--transport text --redact` |
| Split | A very large export cut into parts of at most 19.9 MB for chats with upload limits | `--split` |
| Restore | The exact files rebuilt from a compressed export | `--restore` |
| Task prompt | Your question written into `baic_prompt.md`, ready to send | `--task`, `--tc` |

The VS Code and JetBrains panels offer the same features through search, **File format** and **Options**.

## Develop from a checkout

```bash
python3 -m venv .venv
.venv/bin/python -m pip install -e .
.venv/bin/baic --version
```

Use `.venv/bin/baic` directly or activate the environment with
`source .venv/bin/activate` so the shell selects this checkout's command.
If a Python upgrade leaves an existing virtual environment unable to start,
create a fresh one in a new directory with the current interpreter.

## Reference

Everything below is folded; open the part you need.
<details>
<summary><b>Interactive Mode (5 Ways to Select Files)</b></summary>

When you run `baic` without flags, you'll see an interactive menu. Choose how to select files:

### 1) all - Export Everything Supported
Export all supported files in your project. Simple and complete.

### 2) category - Pick by Language/Type
Select specific categories like `python`, `typescript`, `java_kotlin`, `shell`, etc.

```bash
# In interactive mode, choose option 2, then enter:
python,shell,config_docs
```

### 3) path - Pick Files/Folders by Path
Specify exact paths, filenames, or folder names:

```bash
# Non-interactive - handles spaces intelligently
baic . --non-interactive --paths src app tests

# Mixed commas and spaces work too
baic . --non-interactive --paths "main.py utils.py, helpers.py"
```

The tool intelligently parses paths even if you mix commas and spaces or omit separators.

When `--all` and `--paths` are combined, `--all` selects every normally discoverable supported file and
`--paths` supplies additional explicit locations. Ignored/default-excluded content is added only when
`--force-ignored` is also present, and that bypass is restricted to the supplied paths. Unrelated ignored
content remains excluded. `--exclude-paths` and `--exclude-formats` still remove files from the final set.

### 4) mixed - Categories + Paths + Name Filters
Combine categories, paths, and filename filters:

```bash
# Select python files in src folder containing "auth" or "login"
# In interactive mode: choose 4, then enter categories, paths, and filters
```

### 5) keyword - Search Code Content
Search for keywords in your actual code and export files containing them:

```bash
# Non-interactive
baic . --non-interactive --keywords TODO FIXME,BUG,HACK

# Interactive - great for finding:
# - TODO/FIXME comments
# - Function names (e.g., "authenticate", "validate")
# - Error handling patterns
```

In interactive mode, you'll see a checkbox UI with all matching files pre-selected. Uncheck any files you don't want, then press Enter to bundle.

</details>

<details>
<summary><b>CLI Options</b></summary>

| Option | Description | Example |
|--------|-------------|---------|
| `project_root` | Directory to scan (default: current) | `baic /path/to/project` |
| `--tree` | Generate filetree only, exit | `baic --tree .` |
| `--graph` | Generate code graph only (catalog + imports), exit | `baic --graph .` |
| `--format` | Graph file format: `txt` (default) or `json` | `--graph --format json` |
| `--categories` | Export by category | `--categories python typescript` |
| `--all` | Export all normally discoverable files; explicit `--paths` remain additive | `--all --force-ignored --paths outputs/run` |
| `--paths` | Export by path/filename | `--paths src tests` |
| `--keywords` | Search in code content | `--keywords TODO FIXME` |
| `--exclude-paths` | Remove files/folders from the final selected set | `--exclude-paths tests fixtures` |
| `--exclude-formats` | Remove file extensions from the final selected set | `--exclude-formats .json *.md` |
| `--task` | Replace the generated prompt's Task Contract placeholder | `--task "Fix the reported issue"` |
| `--task-clipboard`, `--tc` | Read the Task Contract from the macOS clipboard | `--tc` |
| `--non-interactive` | Run without prompts | `--non-interactive` |
| `--all` | Export everything supported without prompts | `baic . --all` |
| `--max-file-lines` | Skip repo source files with ≥ N lines when bundling (default: 3000; `0` = no limit). Bundle output size stays fixed at 8000 lines. | `--max-file-lines 10000` |
| `--force-ignored` | Include supported files under explicit `--paths` even when ignored; secret-like files still require `--include-secret-files` | `--paths .gen_files/reports --force-ignored` |
| `--force-include-formats` | Include otherwise unsupported extensions in `tar-gz` transport; accepts `rs`, `.rs`, or `*.rs` | `--force-include-formats .rs .sqlite3` |
| `--force-bundle` | Bundle selected files regardless of the per-file line limit; oversized JSON is sampled when possible | `--paths reports --force-bundle` |
| `--transport` | `tar-gz` (default) or readable `text` bundles | `--transport text` |
| `--split` | Split `tar-gz` transport into deterministic payloads capped at 18 MiB each | `--split` |
| `--binary-policy` | `include` (default), `skip`, or `compressed-only` | `--binary-policy compressed-only` |
| `--output-dir` | Custom output folder | `--output-dir ./my-bundles` |
| `--project-overview` | Generate architecture overview | `--project-overview` |
| `--include-secret-files` | Include .env, keys, etc. (careful!) | `--include-secret-files` |
| `--redact` | Redact secrets from output | `--redact` |
| `--version` | Show version | `--version` |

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


The default `tar-gz` transport keeps the generated package within the three-attachment workflow: one payload text file, one manifest, and one `baic_prompt.md`. The optional `text` transport preserves the readable framed-bundle behavior: BAIC writes readable, framed
`*_bundle_*.txt` files capped at 8000 rendered lines, one manifest JSON, and the single `baic_prompt.md`.

Use `--transport tar-gz` when attachment count matters. BAIC deterministically TARs and Gzip-compresses the
selected exact source bytes, Base64-encodes the archive, and writes one `*_payload_*.txt` attachment instead of
a binary archive. The output is one payload text file, one manifest JSON, and the single `baic_prompt.md`. The
manifest validates the payload, Base64 body, decoded archive, and every source entry.

Examples:

```bash
# Export with the default gzip transport.
baic . --all
baic . --non-interactive --paths src tests

# One compressed text payload for agents that reject binary archive attachments.
baic . --all --transport tar-gz
```

Redaction remains available with the optional `text` transport; `--redact` cannot be combined with `--transport tar-gz` because compressed transport preserves exact selected bytes. `tar-gz` is an internal archive representation;
no `.tar.gz`, `.gz`, or `.zip` attachment remains in the generated output directory.

PDF files are binary. With `--transport text`, BAIC wraps their original bytes as Base64 in the readable
bundle, just as it does for `.gz` files; the manifest records `encoding: base64`, the original byte size,
and the original SHA-256. With `--transport tar-gz`, the PDF is stored byte-for-byte in the internal TAR
before the payload is Gzip-compressed and Base64-encoded. PDFs larger than 15 MiB are called out in the
manifest warnings and in the completion output. Because most PDFs already compress their streams, Gzip may
not reduce their size significantly.

Use `--binary-policy include` to retain supported binary files in either transport, `skip` to omit them, or
`compressed-only` to omit them from readable text bundles while retaining them with `--transport tar-gz`.
BAIC never silently changes transport. The manifest records selected files, transported files, policy omissions,
and their counts separately so downstream agents can distinguish user selection from delivered source.

Format behavior is defined centrally in `src/build_ai_context/formats.py`. Add future binary formats there instead
of duplicating scanner, line-limit, redaction, transport, and warning conditions across modules. Export planning is
transport-neutral; renderers consume an explicit plan rather than inferring compressed archive membership from
text-bundle chunks.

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
<summary><b>Code graph</b></summary>


`baic --graph` writes a small map of the repo for AI agents: a per-file catalog of defs, plus import edges. Same flag style as `--tree`. One scan, then exit.

```bash
# Graph only (txt by default)
baic --graph .
baic --graph /path/to/project

# Same facts as JSON
baic --graph --format json .

# Tree + graph, one scan
baic --tree --graph .
```

Python is parsed with the stdlib `ast` module. TypeScript/JavaScript, Kotlin, Swift, Java, and Dart use tree-sitter when `build-ai-context[graph]` is installed (`pip install 'build-ai-context[graph]'`, Python 3.10+). Without that extra, those languages still get a heuristic catalog + imports so `--graph` never requires a native wheel.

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

Catalog files are ordered by PageRank on local import edges (same idea as Aider's repo map): hubs other files import show up first. Each def includes its line so an agent can jump there. `--format json` is the same payload for tools.

This is not a full call graph. Local imports are resolved to project files when we can; third-party / stdlib names stay as module strings.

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

Redaction covers patterns such as API keys, tokens, and passwords in text bundle contents. Review the selected files, manifest, and any task text before sharing. These can include personal data, project and file names, or other private information. Gzip preserves the original file bytes.

<details>
<summary><b>What Gets Excluded</b></summary>

### Automatically Skipped (No config needed)

- **Directories**: `.git`, `node_modules`, `__pycache__`, `.gradle`, `build`, `dist`, `target`, `.github`
- **Generated outputs**: `.gen_files` folders, plus legacy `exported_sources*` folders for backward compatibility
- **Lock files**: `package-lock.json`, `yarn.lock`, `pnpm-lock.yaml`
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
- Private keys (`*.pem`, `*.key`, `id_rsa`)
- Certificates, keystores, Firebase configs

These exclusions match known file and path patterns; they do not detect or remove credentials embedded in ordinary source files. `--redact` replaces common credential patterns only in text transport, and is off by default. Review the selected files and output before sharing.

</details>

</details>

<details>
<summary><b>Usage Examples</b></summary>

### Export Python code for Claude/GPT review

```bash
baic /my-project --non-interactive --categories python --project-overview
```

### Find all files with TODO comments

```bash
# Interactive
baic
# Choose option 5, enter: TODO

# Or non-interactive
baic . --non-interactive --keywords TODO
```

### Export specific folders

```bash
baic . --non-interactive --paths src/components src/utils
```

### Exclude paths or file formats from a selection

Exclusions run after categories, paths, or keyword selection and immediately before bundling.
They do not change the project-wide filetree, which still describes all scanned supported files.

```bash
# Include src and tests, then remove fixtures and all JSON/Markdown files
baic . --non-interactive --paths src tests \
    --exclude-paths tests/fixtures \
    --exclude-formats .json md
```

`--exclude-paths` accepts the same relative paths, absolute paths, filenames, folders, commas,
and multiline input as `--paths`. `--exclude-formats` accepts `json`, `.json`, or `*.json`.

### Include the task in the generated AI prompt

```bash
baic . --non-interactive --paths src/components src/utils \
    --task "Review these files and fix the issues we discussed."
```

The task replaces the placeholder under `## Task` in the transport-specific source template. Both transports
still generate the same attachment name, `baic_prompt.md`. The templates live once, in
`prompts/baic_prompt_gzip.md` and `prompts/baic_prompt_text.md`. The CLI wheel and both IDE packages copy
those files at build time. Omit `--task` to keep the placeholder.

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

### Full export with overview

```bash
baic /path/to/project \
    --non-interactive \
    --categories python typescript web_ui \
    --max-file-lines 10000 \
    --project-overview \
    --output-dir ./ai-review-bundles
```

### Stay in the tool for multiple exports

```bash
baic
# Export python files...
# When asked "Do you want to export more files?" answer Y
# Export shell scripts...
# Answer N to exit
```

</details>

<details>
<summary><b>Using the export with an AI assistant</b></summary>

1. **Run the exporter**: `baic . --categories python`, or click **Export** in the IDE panel.
2. **Upload the payload**: attach the `*_payload_*.txt` file from the default `tar-gz` package, or the readable
   `*_bundle_*.txt` files if you chose `--transport text`.
3. **Upload the manifest and prompt**: attach the `*_manifest_*.json` file and the generated `baic_prompt.md`.
4. **Ask away**: the AI validates and extracts the exact repository files before working.

Example prompt to AI:
> "I've uploaded my Python project. Using the manifest, find the authentication logic in src/auth.py and help me add password reset functionality."

</details>

<details>
<summary><b>CLI options (full list)</b></summary>


```
usage: build-ai-context [-h] [--max-file-lines N] [--output-dir OUTPUT_DIR]
                       [--non-interactive] [--categories [CATEGORIES ...]]
                       [--paths [PATHS ...]] [--keywords [KEYWORDS ...]]
                       [--exclude-paths [EXCLUDE_PATHS ...]]
                       [--exclude-formats [EXCLUDE_FORMATS ...]]
                       [--task TASK | --task-clipboard] [--force-ignored] [--force-bundle]
                       [--include-secret-files] [--project-overview]
                       [--tree] [--graph] [--format {txt,json}] [--redact] [--version]
                       [project_root]

positional arguments:
  project_root          Project root to scan (default: current directory)

options:
  -h, --help            Show help message
  --version             Show version
  --tree                Generate filetree only and exit
  --graph               Generate code graph (catalog + imports) and exit
  --format {txt,json}   Graph file format (default: txt)
  --redact              Redact secrets from output (default: disabled)
  --max-file-lines N    Skip repo source files with >= N lines (default: 3000;
                        0 disables the per-file limit). Output bundles are
                        always packed to 8000 lines max.
  --force-ignored       Include ignored files under explicit --paths
  --force-bundle        Bundle selected files without the per-file line limit
  --output-dir DIR      Custom output directory
  --non-interactive     Run without prompts
  --categories CATS     Categories to export
  --paths PATHS         Files/folders to export
  --keywords KEYWORDS   Keywords to search in file content
  --exclude-paths PATHS Remove files/folders from the final selected set
  --exclude-formats EXT Remove extensions from the final selected set
  --task TASK            Replace the Task placeholder in the transport-specific prompt
  --task-clipboard, --tc Read the Task Contract from the macOS clipboard
  --include-secret-files Include secret-like files
  --project-overview    Generate PROJECT_OVERVIEW.txt
```

</details>

<details>
<summary><b>Large exports and restore</b></summary>

#### Large files with compressed split transport

With `--transport tar-gz --split`, a single PDF, SQLite database, or existing compressed file may exceed the payload limit. Such files are divided into deterministic transport members, recorded in `transport.reassembly`, and restored byte-for-byte by the generated extractor. Each payload remains an independently validated tar+gzip+base64 document.

#### How compressed split transport is packed

With `--transport tar-gz --split`, BAIC limits each complete text payload to **19,900,000 bytes**. The limit
includes the payload header, wrapped Base64 body, and line breaks, not only the gzip archive.

Each logical TAR file member is compressed once as an independent deterministic gzip member. RFC 1952 permits
concatenated gzip members, so standard gzip readers decode the concatenation into one ordinary TAR byte stream.
This gives the planner an exact additive compressed size for every file or oversized-file part before grouping.
The planner then:

1. applies best-fit decreasing bin packing using those exact compressed sizes;
2. runs a bounded exact search over the least-filled three-to-five payloads to eliminate a locally avoidable bin;
3. appends the compressed TAR end marker and validates the final Base64 text payload against 19,900,000 bytes.

The bounded search is intentionally local and capped at 250,000 states. It fixes patterns where three partially
filled payloads can be redistributed into two without restoring the previous repeated whole-archive compression
cost. Every payload except the unavoidable final residual is filled as closely as indivisible member sizes allow.
Oversized source files remain represented by deterministic `.baic-file-parts/` members and are reassembled from
`transport.reassembly` after extraction and SHA-256 validation.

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

Contributions welcome! Please feel free to submit a Pull Request.

Releases are automated from `main`. Version rules, local CLI and IDE checks, and the release checklist are in [docs/RELEASING.md](docs/RELEASING.md). Coding agents start at [AGENTS.md](AGENTS.md).

## License

MIT License - see LICENSE file for details.
