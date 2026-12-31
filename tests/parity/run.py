#!/usr/bin/env python3
"""Differential parity harness: run two baic CLIs on the same inputs and diff every artifact.

    python3 tests/parity/run.py --oracle A/bin/baic --candidate B/bin/baic [--large] [--local FILE]

Each workspace in the corpus is copied once to a scratch folder; both CLIs run every argument set of the
matrix against that copy with their own --output-dir. Artifacts are compared by the Parity rules in
docs/PLAN-rust-core.md:
- text artifacts byte for byte after normalizing timestamps and the project root;
- tar-gz payloads by restored content (each CLI restores its own payload) plus the size invariants,
  with archive hashes and sizes masked in the manifest and prompt.
Prints one line per case and exits 1 on any difference. Standard library only.
"""
from __future__ import annotations

import argparse
import base64
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
CORPUS = ROOT / "ide" / "testdata" / "workspaces"
MAX_OUTPUT_BYTES = 19_900_000  # sizecap.MAX_OUTPUT_BYTES
MAX_SPLIT_PAYLOAD_BYTES = 19_900_000  # tar-gz payload cap
MIN_PART_BYTES = 19_700_000  # sizecap.MIN_PART_BYTES: every tree/graph part but the last
PART_TEXT = re.compile(r"^part: (\d+)/(\d+)$", re.M)
PART_JSON = re.compile(r'"part":\s*\{\s*"index":\s*(\d+),\s*"count":\s*(\d+)')

STAMP = re.compile(r"\d{8}T\d{6}(?:Z|[+-]\d{4})?")
ISO = re.compile(r"\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(?:\.\d+)?(?:Z|[+-]\d{2}:?\d{2})?")
MASKED_KEYS = re.compile(r"(_sha256|_size_bytes)$")

# Argument sets run on every workspace. {first_dir} is the workspace's first top-level folder.
MATRIX = {
    "all-text": ["--all", "--transport", "text"],
    "all-gz": ["--all"],
    "redact": ["--all", "--transport", "text", "--redact"],
    "max-lines": ["--all", "--transport", "text", "--max-file-lines", "40"],
    "binary-skip": ["--all", "--transport", "text", "--binary-policy", "skip"],
    "binary-compressed": ["--all", "--transport", "text", "--binary-policy", "compressed-only"],
    "exclude-dir": ["--all", "--transport", "text", "--exclude-paths", "{first_dir}"],
    "exclude-formats": ["--all", "--transport", "text", "--exclude-formats", "md", "json"],
    "split": ["--all", "--split"],
    "no-split": ["--all", "--no-split"],
    "text-no-split": ["--all", "--transport", "text", "--no-split"],
    "map-no-split": ["--tree", "--graph", "--no-split"],
    "map-task": ["--tree", "--graph", "--task", "Explain the modules"],
    "tree": ["--tree"],
    "graph-txt": ["--graph"],
    "graph-json": ["--graph", "--format", "json"],
}


# Extra argument sets for one workspace, keyed by its folder name.
EXTRA = {
    "patterns": {
        "space-paths": ["--paths", "src/my file.py ff.py", "--transport", "text"],
        "bare-exclude": ["--all", "--transport", "text", "--exclude-paths", "ff.py", "missing/x", "src"],
        "keywords-unicode": ["--keywords", "ömega", "ÜNÏ", "--transport", "text"],
        "keywords-gz": ["--keywords", "kept", "Y"],
        "category-alias": ["--categories", "py", "TS", "--transport", "text"],
        "stem-and-ext": ["--paths", "naïve", ".ts", "upper", "--transport", "text"],
        "absolute": ["--paths", "{root}/src", "--transport", "text"],
        "backslash": ["--paths", "src\\gen", "docs\\a\\final.md", "--transport", "text"],
        "forced-gitignored": ["--all", "--force-ignored", "--paths", "src/sub", "logs", "--transport", "text"],
        "force-formats": ["--all", "--force-include-formats", "log", "lock"],
        "force-bundle": ["--all", "--transport", "text", "--force-bundle"],
        "overview-task": ["--all", "--transport", "text", "--project-overview", "--task", "Fix the ÄÖ bug"],
    },
    "edge": {
        "forced": ["--all", "--transport", "text", "--force-ignored", "--paths", "ignored_dir/forced"],
        "forced-in-excluded": [
            "--all", "--transport", "text", "--force-ignored", "--paths", "excluded/forced.py",
            "--exclude-paths", "excluded",
        ],
        "paths-only": ["--paths", "sub", "docs", "--transport", "text"],
        "paths-root": ["--paths", ".", "--transport", "text"],
        "paths-dotted": ["--paths", "./sub/../docs", "sub/kept.py", "--transport", "text"],
        "paths-missing": ["--paths", "missing/x", "../outside", "--transport", "text"],
        "paths-and-all": ["--all", "--paths", "sub", "--transport", "text"],
        "paths-ignored": ["--paths", "ignored_dir", "--transport", "text"],
        "forced-normal-folder": ["--paths", "sub", "--force-ignored", "--transport", "text"],
        "forced-root": ["--paths", ".", "--force-ignored", "--exclude-paths", "docs", "--transport", "text"],
        "paths-tree": ["--tree", "--paths", "sub"],
        "forced-paths-graph": ["--graph", "--paths", "ignored_dir", "sub", "--force-ignored"],
        "keywords": ["--keywords", "LINE_7", "--transport", "text"],
        "keywords-commas": ["--keywords", "LINE_7,x", "LINE_7", "--transport", "text"],
        "categories-commas": ["--categories", "python,config_docs", "web_ui", "--transport", "text"],
        "formats-commas": ["--all", "--force-include-formats", ".rs,.zip", "--exclude-formats", ".md,json"],
        "categories": ["--categories", "python", "--transport", "text"],
        "secrets-included": ["--all", "--transport", "text", "--include-secret-files"],
    },
}


def prepare(project: Path) -> None:
    """Add generated inputs too large to commit: a file longer than one bundle (8,000 lines)."""
    if project.name == "edge":
        (project / "chunked.py").write_text("".join(f"N{i} = {i}\n" for i in range(12_000)), encoding="utf-8")


# Stage timings ("· 0.3s", "stopped after 1.2s") differ from run to run.
# A file-name timestamp (20261223T073553) that a wrapped output line may break.
WRAPPED_STAMP = re.compile(r"\d(?:\n?\d){7}\n?T(?:\n?\d){6}")
ELAPSED = re.compile(r"(· |after )\d+\.\ds")


def normalize(text: str, project: Path) -> str:
    text = text.replace(str(project), "PROJECT_ROOT")
    text = ISO.sub("TIMESTAMP", text)
    return STAMP.sub("TIMESTAMP", text)


def mask_transport(value):
    """Replace compressed-archive hashes and sizes, which depend on the deflate implementation."""
    if isinstance(value, dict):
        return {k: ("MASKED" if MASKED_KEYS.search(k) else mask_transport(v)) for k, v in value.items()}
    if isinstance(value, list):
        return [mask_transport(v) for v in value]
    return value


def transport_values(manifest: dict) -> list:
    found = []

    def walk(value):
        if isinstance(value, dict):
            for key, item in value.items():
                if MASKED_KEYS.search(key) and isinstance(item, (str, int)):
                    found.append(str(item))
                walk(item)
        elif isinstance(value, list):
            for item in value:
                walk(item)

    walk(manifest.get("transport", {}))
    return sorted(set(found), key=len, reverse=True)


def run_cli(binary: str, project: Path, args: list, out: Path, columns: int = 80) -> tuple[int, str]:
    out.mkdir(parents=True, exist_ok=True)
    cmd = [binary, str(project), "--non-interactive", *args, "--output-dir", str(out)]
    if "--tree" in args or "--graph" in args:
        cmd.remove("--non-interactive")
    proc = subprocess.run(
        # Python writes a pipe in the locale encoding (cp1252 on Windows); the Rust CLI always writes UTF-8.
        cmd, capture_output=True, encoding="utf-8", errors="replace",
        env={**os.environ, "NO_COLOR": "1", "PYTHONIOENCODING": "utf-8", "COLUMNS": str(columns)},
    )
    return proc.returncode, proc.stdout


def collect(out: Path, project: Path, binary: str, scratch: Path) -> tuple[dict, list]:
    """Return {stable name: normalized text} and a list of invariant failures."""
    problems = []
    files = {}
    manifest = None
    for path in sorted(p for p in out.rglob("*") if p.is_file()):
        if path.stat().st_size > MAX_OUTPUT_BYTES:
            problems.append(f"{path.name} is {path.stat().st_size} bytes (> {MAX_OUTPUT_BYTES})")
        head = path.read_bytes()[:4096].decode("utf-8", "replace")
        part = PART_TEXT.search(head) or PART_JSON.search(head)
        if part and "_prompt_" not in path.name and int(part.group(1)) < int(part.group(2)) and path.stat().st_size < MIN_PART_BYTES:
            problems.append(f"{path.name} is part {part.group(1)}/{part.group(2)} with {path.stat().st_size} bytes")
        name = STAMP.sub("TIMESTAMP", path.relative_to(out).as_posix())
        files[name] = path
        if "_manifest_" in name:
            manifest = json.loads(path.read_text(encoding="utf-8"))
    texts = {}
    gz = manifest is not None and manifest.get("transport", {}).get("format", "").startswith("tar")
    masks = transport_values(manifest) if gz else []
    for name, path in files.items():
        if gz and "_payload_" in name:
            if manifest["transport"].get("split") and path.stat().st_size > MAX_SPLIT_PAYLOAD_BYTES:
                problems.append(f"{name} is {path.stat().st_size} bytes (> {MAX_SPLIT_PAYLOAD_BYTES})")
            continue
        text = path.read_text(encoding="utf-8", errors="surrogateescape")
        if gz and "_manifest_" in name:
            text = json.dumps(mask_transport(json.loads(text)), indent=2, sort_keys=True)
        elif gz:
            for value in masks:
                text = text.replace(value, "MASKED")
        texts[name] = normalize(text, project)
    if gz:
        restored = scratch / "restored"
        code = subprocess.run(
            [binary, "--restore", str(out), "--restore-output", str(restored)], capture_output=True, text=True
        ).returncode
        if code:
            problems.append(f"restore exited {code}")
        for path in sorted(p for p in restored.rglob("*") if p.is_file()):
            texts["restored/" + path.relative_to(restored).as_posix()] = path.read_bytes().hex()
    return texts, problems


def exported_nothing(log: str) -> bool:
    """The CLI said it had nothing to write, however the message wrapped."""
    text = " ".join(log.split())
    return "Nothing was exported" in text or "No supported files were found" in text


def compare_case(oracle: str, candidate: str, project: Path, args: list, scratch: Path) -> list:
    results = {}
    for side, binary in (("oracle", oracle), ("candidate", candidate)):
        # Both sides write to the same path, so a long temporary folder wraps the same way in both outputs.
        side_dir = scratch / "side"
        out = side_dir / "out"
        # Rich leaves the last column free on a Windows pipe; the Rust CLI does not, so give Python one more.
        columns = 81 if os.name == "nt" and side == "oracle" else 80
        code, log = run_cli(binary, project, args, out, columns)
        texts, problems = collect(out, project, binary, side_dir)
        log = ELAPSED.sub(r"\1Ns", WRAPPED_STAMP.sub("TIMESTAMP", log.replace(str(out), "OUTPUT_DIR")))
        results[side] = (code, normalize(log, project), texts, problems)
        shutil.rmtree(side_dir)
    (o_code, o_log, o_texts, o_probs), (c_code, c_log, c_texts, c_probs) = results["oracle"], results["candidate"]
    # An invariant broken by both sides is a known oracle issue: report it, but only a candidate-only
    # break fails the case, because parity is the contract.
    stable = lambda p: STAMP.sub("TIMESTAMP", p)
    shared = {stable(p) for p in o_probs} & {stable(p) for p in c_probs}
    for problem in sorted(shared):
        print(f"       known (both sides): {problem}")
    diffs = [f"candidate: {p}" for p in c_probs if stable(p) not in shared]
    if o_code != c_code:
        diffs.append(f"exit code {o_code} vs {c_code}")
    # Non-terminal output (stdout) is part of the contract (plan R6); stderr may differ (tracebacks).
    if o_log != c_log:
        o_lines, c_lines = o_log.splitlines(), c_log.splitlines()
        line = next((i for i, (a, b) in enumerate(zip(o_lines, c_lines)) if a != b), min(len(o_lines), len(c_lines)))
        show = lambda lines: (lines[line][:120] if line < len(lines) else "<end>")
        diffs.append(f"stdout line {line + 1}: {show(o_lines)!r} vs {show(c_lines)!r}")
    for name in sorted(set(o_texts) | set(c_texts)):
        if name not in o_texts or name not in c_texts:
            diffs.append(f"{name}: only in {'oracle' if name in o_texts else 'candidate'}")
        elif o_texts[name] != c_texts[name]:
            o_lines, c_lines = o_texts[name].splitlines(), c_texts[name].splitlines()
            line = next((i for i, (a, b) in enumerate(zip(o_lines, c_lines)) if a != b), min(len(o_lines), len(c_lines)))
            show = lambda lines: (lines[line][:120] if line < len(lines) else "<end>")
            diffs.append(f"{name}: line {line + 1}: {show(o_lines)!r} vs {show(c_lines)!r}")
    if not o_texts and not c_texts and o_log == c_log and exported_nothing(o_log):
        pass  # both found nothing to export, e.g. Windows-style separators on another platform
    elif not o_texts:
        diffs.append("oracle wrote nothing")
    return diffs


def read_catalog(binary: str, project: Path, args: list) -> tuple:
    """Run one side with the hidden --debug-catalog json; the JSON starts at the first line that is "{"."""
    cmd = [binary, str(project), "--non-interactive", *args, "--debug-catalog", "json"]
    proc = subprocess.run(
        cmd, capture_output=True, encoding="utf-8", errors="replace", env={**os.environ, "NO_COLOR": "1"}
    )
    lines = proc.stdout.splitlines()
    start = next((i for i, line in enumerate(lines) if line == "{"), None)
    if start is not None:
        return proc.returncode, json.loads("\n".join(lines[start:]))
    return proc.returncode, ("nothing to export" if exported_nothing(proc.stdout) else None)


def first_difference(a, b, where="") -> str:
    if type(a) is not type(b):
        return f"{where or '/'}: {a!r:.80} vs {b!r:.80}"
    if isinstance(a, dict):
        for key in sorted(set(a) | set(b)):
            if key not in a or key not in b:
                return f"{where}/{key}: only in {'oracle' if key in a else 'candidate'}"
            found = first_difference(a[key], b[key], f"{where}/{key}")
            if found:
                return found
        return ""
    if isinstance(a, list):
        for index, (x, y) in enumerate(zip(a, b)):
            found = first_difference(x, y, f"{where}[{index}]")
            if found:
                return found
        return f"{where}: {len(a)} vs {len(b)} items" if len(a) != len(b) else ""
    return "" if a == b else f"{where or '/'}: {a!r:.80} vs {b!r:.80}"


def compare_catalog(oracle: str, candidate: str, project: Path, args: list) -> list:
    """Item 3 parity: the scan and selection result, before anything is written."""
    (o_code, o_cat), (c_code, c_cat) = (read_catalog(b, project, args) for b in (oracle, candidate))
    diffs = []
    if o_code != c_code:
        diffs.append(f"exit code {o_code} vs {c_code}")
    if o_cat is None:
        diffs.append("oracle wrote no catalog")
    found = first_difference(o_cat, c_cat)
    if found:
        diffs.append(found)
    return diffs


def make_patterns(dest: Path) -> Path:
    """A workspace of ignore and path-input corners: nested and negated patterns, spaces, Unicode, links."""
    files = {
        ".gitignore": "*.log\n!keep.log\n/root_only.txt\nlogs/\ndocs/**/draft*\n\\#hash.py\nspace\\ \n**/gen/*.py\n",
        "a.log": "x\n", "keep.log": "kept\n", "root_only.txt": "r\n", "#hash.py": "h = 1\n",
        "space ": "trailing space\n", "nested/root_only.txt": "kept\n", "logs/x.py": "x = 1\n",
        "docs/a/b/draft1.md": "d\n", "docs/a/final.md": "f\n", "src/gen/out.py": "o = 1\n",
        "src/gen/keep.ts": "k\n", "src/my file.py": "print('ÄÖ ünïcode')\n", "src/naïve.py": "n = 'Ωmega'\n",
        "src/.gitignore": "*.tmp.py\n!important.tmp.py\nsub/\n", "src/a.tmp.py": "t\n",
        "src/important.tmp.py": "i\n", "src/sub/hidden.py": "s\n", "src/deep/sub/also.py": "a\n",
        "crlf/.gitignore": "*.bak.py\r\n# c\r\n", "crlf/x.bak.py": "b\n", "crlf/y.py": "y\r\nz\r\n",
        "Makefile": "all:\n\techo\n", "Podfile": "pod\n", "dir.with.dots/file.TS": "t\n",
        "upper/README.MD": "# R\n", "ff.py": "a\x0cb\u2028c\n", "empty.py": "",
        "node_modules/m.js": "m\n", "exported_sources_x/e.py": "e\n", "pkg/yarn.lock": "y\n",
        "pkg/.env.local": "SECRET=1\n", "pkg/id_rsa": "k\n", "pkg/id_ed25519": "k\n",
    }
    records = [{"id": i, "name": f"n{i}", "tags": ["a", "b"], "meta": {"ok": i % 2 == 0, "score": i / 7}} for i in range(400)]
    files["data/big.json"] = json.dumps({"_meta": {"v": 1}, "records": records, "extra": {"x": 1, "y": "é"}}, indent=2)
    # Invalid in the same way on every Python version the harness runs (no trailing comma).
    files["data/bad.json"] = "{\n" + "\n".join(f'"k{i}": {i},' for i in range(3200)) + "\n// end\n}"
    for rel, text in files.items():
        path = dest / rel
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(text.encode("utf-8"))
    (dest / "latin").mkdir()
    (dest / "latin" / ".gitignore").write_bytes("caf\xe9.py\n".encode("latin-1"))
    (dest / "latin" / "café.py").write_text("c\n", encoding="utf-8")
    (dest / "latin" / "other.py").write_bytes(b"x = '\xe9'\n")
    if hasattr(os, "symlink"):
        try:
            os.symlink("src", dest / "src_link", target_is_directory=True)
            os.symlink("ff.py", dest / "ff_link.py")
            os.symlink("missing.py", dest / "broken.py")
        except OSError:
            pass
    return dest


def make_large(dest: Path) -> Path:
    """A workspace whose filetree and graph exceed 19.9 MB, whose payload needs parts and whose
    text bundles reach the byte limit."""
    project = dest / "large"
    for repo in range(20):
        for index in range(600):
            folder = project / f"repo{repo:02d}" / "src" / f"pkg{index % 20}"
            folder.mkdir(parents=True, exist_ok=True)
            body = "".join(f"def f{index}_{n}(x):\n    return x + {n}\n" for n in range(60))
            (folder / f"mod_{index}.py").write_text(body, encoding="utf-8")
    # Hard-to-compress text so the tar-gz payload needs several parts.
    blobs = project / "data"
    blobs.mkdir()
    for index in range(12):
        raw = base64.b64encode(os.urandom(3_000_000)).decode()
        lines = "\n".join(raw[i : i + 76] for i in range(0, len(raw), 76))
        (blobs / f"blob_{index}.txt").write_text(lines + "\n", encoding="utf-8")
    (project / "wide.txt").write_text(("w" * 14_999 + "\n") * 2000, encoding="utf-8")
    (project / "one_line.txt").write_text("z" * 21_000_000 + "\n", encoding="utf-8")
    return project


def load_local(path: Path) -> list:
    """Local corpus: one absolute folder per line; '#' starts a comment. The file stays out of git."""
    if not path.exists():
        return []
    lines = [line.split("#", 1)[0].strip() for line in path.read_text(encoding="utf-8").splitlines()]
    return [Path(line).expanduser() for line in lines if line]


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--oracle", required=True, help="baic binary of the reference implementation")
    parser.add_argument("--candidate", required=True, help="baic binary under test")
    parser.add_argument("--only", nargs="*", default=[], help="matrix case names to run")
    parser.add_argument("--large", action="store_true", help="also run a generated workspace over 19.9 MB")
    parser.add_argument("--catalog", action="store_true", help="compare only scan and selection (item 3)")
    parser.add_argument("--local", type=Path, default=Path(__file__).with_name("corpus.local.txt"))
    args = parser.parse_args()

    cases = {k: v for k, v in MATRIX.items() if not args.only or k in args.only}
    failures = 0
    with tempfile.TemporaryDirectory(prefix="baic-parity-") as tmp:
        tmp_path = Path(tmp)
        sources = sorted(p for p in CORPUS.iterdir() if p.is_dir()) + load_local(args.local)
        sources.append(make_patterns(tmp_path / "generated" / "patterns"))
        if args.large:
            sources.append(make_large(tmp_path / "generated" / "large"))
        for source in sources:
            project = tmp_path / "ws" / source.name
            shutil.copytree(source, project, symlinks=True, ignore=shutil.ignore_patterns(".git"))
            prepare(project)
            dirs = sorted(p.name for p in project.iterdir() if p.is_dir() and not p.name.startswith("."))
            extra = {k: v for k, v in EXTRA.get(source.name, {}).items() if not args.only or k in args.only}
            for name, case in {**cases, **extra}.items():
                if "{first_dir}" in " ".join(case) and not dirs:
                    continue
                argv = [
                    a.replace("{first_dir}", dirs[0] if dirs else "").replace("{root}", str(project))
                    for a in case
                ]
                if "--graph" in argv:
                    argv.append("--no-ids")  # only the Rust engine lists UI identifiers
                scratch = tmp_path / "runs" / source.name / name
                if args.catalog:
                    if "--tree" in argv or "--graph" in argv:
                        continue
                    diffs = compare_catalog(args.oracle, args.candidate, project, argv)
                else:
                    diffs = compare_case(args.oracle, args.candidate, project, argv, scratch)
                failures += bool(diffs)
                print(f"{'FAIL' if diffs else 'ok  '} {source.name:<20} {name}")
                for diff in diffs[:10]:
                    print(f"       {diff}")
                shutil.rmtree(scratch, ignore_errors=True)
    print(f"{failures} failing case(s)")
    return 1 if failures else 0


if __name__ == "__main__":
    sys.exit(main())
