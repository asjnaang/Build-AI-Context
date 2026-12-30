# Use baic from a coding agent (MCP)

`baic mcp FOLDER` is a [Model Context Protocol](https://modelcontextprotocol.io) server. A coding agent starts it
and asks for the context of a project, or a part of it, under a token limit. It gets one text back instead of
reading the project file by file.

The server reads the folders you name and nothing else, apart from the ignore rules of the Git repository around them.
When it scans, it asks `git` whether letter case counts there. It writes no files and opens no network connection.

## Install

The server is part of the Rust engine, which `pip install build-ai-context` brings along since 1.7.0 on common macOS,
Linux and Windows systems:

```bash
uv tool install --python 3.13 build-ai-context    # or: pip install build-ai-context
baic mcp --help
which baic                                        # the full path, for the set-up below
```

Where pip has no Rust engine for your system, build it with Rust 1.90 or newer and a C compiler, into a folder of its
own: `cargo install --git https://github.com/asjnaang/build-ai-context --locked --root ~/.baic baic`.

## Connect your agent

Give the full path of the program and of the project, because agents differ in the folder they start servers in.

| Agent | Set-up |
| --- | --- |
| Claude Code | `claude mcp add baic -- /path/to/baic mcp /path/to/project` |
| Codex | `codex mcp add baic -- /path/to/baic mcp /path/to/project` |
| Cursor and other clients with a JSON file | The entry below, in `.cursor/mcp.json` or your client's file |

```json
{
  "mcpServers": {
    "baic": { "command": "/path/to/baic", "args": ["mcp", "/path/to/project"] }
  }
}
```

You can name several folders; the agent then says which one it means in `project`. Without a folder, the server uses
the folder it was started in, and refuses your home folder and the top of the disk.

## Tools

Both only read, and both rescan on every call, so an answer has the files as they are now.

| Tool | Answer | Default limit |
| --- | --- | --- |
| `project_map` | Classes and functions with line numbers, most-imported files first, then the other paths. No contents | 4,000 tokens |
| `get_context` | Whole files that fit the limit, an outline of those that do not, then the other paths | 10,000 tokens |

| Argument | Meaning |
| --- | --- |
| `paths` | Files or folders, relative to the project or absolute inside it. Wildcards are not supported |
| `keywords` | `get_context` only. Words or phrases, any case; files that hold none are left out unless named in `paths` |
| `max_tokens` | 500 to 200,000 |
| `exclude_paths` | Files or folders to leave out. When one of them is not there, nothing is read and the answer says so |
| `include_formats` | More text file extensions to read, such as `.zig` |
| `redact` | `get_context` only. Replace values that look like secrets. It can also change ordinary code, so it is off by default |
| `project` | Which folder, when the server has several: its full path, or its name when that is enough |

Files come in this order: files named in `paths`, files with the most of your keywords, files named after a keyword,
files that define something named after one, files that the most other files import, then by path.

A file is complete, or it is marked as cut with its line range: a file named in `paths` that does not fit, or the first file
when none fits. The first lines of an answer count what is complete, cut,
outlined, listed by path and not shown, and name the paths and keywords that matched nothing.

## Limits

- **Tokens are estimated.** Models count differently, so the limit is kept against an estimate made to lean high. Measured
  with the o200k tokenizer, the estimate for a typical source file is 7 to 25 percent above the real count. Files full of
  hashes, long random words or rare scripts can be under it: the worst translation file measured was 65 percent over, and
  made-up text of random letters three times.
- **Outlines and import order** cover Python, JavaScript, TypeScript, Java, Kotlin, Swift and Dart. Other languages are
  listed by path and ordered by path.
- **Large answers in Claude Code.** It moves tool answers over 50,000 characters into a file by default. These tools ask
  for its highest limit, 500,000 characters, so that `max_tokens` decides the size.
- **What is left out.** What Git ignores through `.gitignore` files and `.git/info/exclude`, also when they lie above the
  served folder (unless they ignore that folder itself); folders baic always skips by name (such as `.github`, `build`,
  `bin`, `env`, `out` and `node_modules`); links; other git worktrees inside the project; files that are not UTF-8 or
  similar text; text files of a type it does not know (`LICENSE`, `Makefile`). An answer names the skipped folders that no
  `.gitignore` covers, because ordinary source can lie in them. Letter case counts as Git's `core.ignorecase` says;
  outside a Git repository, a path that either reading ignores is left out. Not read for this: your global ignore file
  (`core.excludesFile`). Classes such as `[[:digit:]]` are not understood.
- **Secrets.** Files named like credentials (`.env`, `prod.env`, `secrets.yaml`, `credentials.json`, `local.properties`,
  `*.pem`, `*.tfvars` and similar, in any letter case) are never read. A secret inside another file is not detected.
- **Size.** Files over 2 MB are listed and marked, not searched or shown.
