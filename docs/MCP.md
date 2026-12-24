# Use baic from a coding agent (MCP)

`baic mcp FOLDER` is a [Model Context Protocol](https://modelcontextprotocol.io) server. A coding agent starts it
and asks for the context of a project, or a part of it, under a token limit. It gets one text back instead of
reading the project file by file.

The server reads the folders you name and nothing else. It writes no files and opens no network connection.

## Install

The server is part of the Rust `baic`. The `baic` that `pip install build-ai-context` installs today is the Python
CLI, which has no `mcp` command. Until the Rust CLI is on PyPI, build it with Rust 1.90 or newer and a C compiler, into
a folder of its own so that it does not replace the `baic` from pip:

```bash
cargo install --git https://github.com/asjnaang/build-ai-context --locked --root ~/.baic baic
~/.baic/bin/baic mcp --help
```

## Connect your agent

Give the full path of the program and of the project, because agents differ in the folder they start servers in.

| Agent | Set-up |
| --- | --- |
| Claude Code | `claude mcp add baic -- ~/.baic/bin/baic mcp /path/to/project` |
| Codex | `codex mcp add baic -- ~/.baic/bin/baic mcp /path/to/project` |
| Cursor and other clients with a JSON file | The entry below, in `.cursor/mcp.json` or your client's file |

```json
{
  "mcpServers": {
    "baic": { "command": "/path/to/.baic/bin/baic", "args": ["mcp", "/path/to/project"] }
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
| `paths` | Files or folders, relative to the project or absolute inside it, taken exactly as written |
| `keywords` | `get_context` only. Words or phrases, any case; files that hold none are left out unless named in `paths` |
| `max_tokens` | 500 to 200,000 |
| `exclude_paths` | Files or folders to leave out |
| `include_formats` | More text file extensions to read, such as `.zig` |
| `redact` | `get_context` only. Replace values that look like secrets. It can also change ordinary code, so it is off by default |
| `project` | Which folder, when the server has several |

Files come in this order: files named in `paths`, files with the most of your keywords, files that define something
named after a keyword, files that the most other files import, then by path.

A file is complete, or it is marked as cut with its line range: a file named in `paths` that does not fit, or the first file
when none fits. The first lines of an answer count what is complete, cut,
outlined, listed by path and not shown, and name the paths and keywords that matched nothing.

## Limits

- **Tokens are estimated.** Models count differently, so the limit is kept against an estimate made to lean high. Measured
  with the o200k tokenizer, the estimate for a typical source file is 7 to 25 percent above the real count. Files full of
  hashes or signatures can be under it, so an answer made of them can go over the limit, by a third in the worst case seen.
- **Outlines and import order** cover Python, JavaScript, TypeScript, Java, Kotlin, Swift and Dart. Other languages are
  listed by path and ordered by path.
- **What is left out.** The project's `.gitignore` files, the folders baic always skips, links, binary files, and names that
  look like keys or `.env` files. A secret inside an ordinary file is not detected. A `.gitignore` above the served folder
  is not read, so serve the top folder of a repository. A `.gitignore` that is a link is followed for its rules.
- **Size.** Files over 2 MB are listed and marked, not searched or shown.
