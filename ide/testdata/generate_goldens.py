#!/usr/bin/env python3
"""Generate golden Export artifacts from the current Python CLI."""

from __future__ import annotations

import json
import re
import shutil
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
WORKSPACE = ROOT / "ide" / "testdata" / "workspaces" / "small-py"
GOLDEN = ROOT / "ide" / "testdata" / "golden" / "small-py"
FORCED_PATHS_WORKSPACE = ROOT / "ide" / "testdata" / "workspaces" / "forced-paths"
FORCED_PATHS_GOLDEN = ROOT / "ide" / "testdata" / "golden" / "forced-paths"
BINARY_WORKSPACE = ROOT / "ide" / "testdata" / "workspaces" / "binary-formats"
BINARY_GOLDEN = ROOT / "ide" / "testdata" / "golden" / "binary-formats"

TIMESTAMP_RE = re.compile(r"\d{8}T\d{6}(?:Z|[+-]\d{4})?")
ISO_RE = re.compile(r"\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(?:\.\d+)?(?:\+00:00|Z)")


def _normalize(text: str, project_root: Path) -> str:
    text = TIMESTAMP_RE.sub("TIMESTAMP", text)
    text = ISO_RE.sub("TIMESTAMP", text)
    text = text.replace(str(project_root), "PROJECT_ROOT")
    text = text.replace(project_root.as_posix(), "PROJECT_ROOT")
    return text


def _run_cli(argv: list[str]) -> int:
    from build_ai_context.cli import interactive_main

    old = sys.argv
    try:
        sys.argv = ["baic", *argv]
        return int(interactive_main())
    finally:
        sys.argv = old


def main() -> int:
    sys.path.insert(0, str(ROOT / "src"))
    GOLDEN.mkdir(parents=True, exist_ok=True)

    with tempfile.TemporaryDirectory() as tmp:
        tmp_path = Path(tmp)
        dest = tmp_path / "small-py"
        shutil.copytree(WORKSPACE, dest, ignore=shutil.ignore_patterns(".DS_Store"))
        export_dir = tmp_path / "export"
        code = _run_cli([str(dest), "--all", "--transport", "text", "--output-dir", str(export_dir)])
        if code != 0:
            print(f"export failed: {code}", file=sys.stderr)
            return code

        for path in sorted(export_dir.iterdir()):
            if path.is_file():
                stable = TIMESTAMP_RE.sub("TIMESTAMP", path.name)
                out = GOLDEN / stable
                out.write_text(_normalize(path.read_text(encoding="utf-8"), dest), encoding="utf-8")
                if stable.endswith("_bundle_001_TIMESTAMP.txt"):
                    (GOLDEN / "bundle.txt").write_text(out.read_text(encoding="utf-8"), encoding="utf-8")
                if stable == "baic_prompt.md":
                    out.rename(GOLDEN / "prompt.md")
                if "_manifest_" in stable:
                    (GOLDEN / "manifest.json").write_text(out.read_text(encoding="utf-8"), encoding="utf-8")

        code = _run_cli(["--tree", str(dest)])
        if code != 0:
            print(f"tree failed: {code}", file=sys.stderr)
            return code
        code = _run_cli(["--graph", "--format", "txt", str(dest)])
        if code != 0:
            print(f"graph txt failed: {code}", file=sys.stderr)
            return code
        code = _run_cli(["--graph", "--format", "json", str(dest)])
        if code != 0:
            print(f"graph json failed: {code}", file=sys.stderr)
            return code

        for path in (dest / ".gen_files").glob("*_file_tree_*.txt"):
            (GOLDEN / "filetree.txt").write_text(
                _normalize(path.read_text(encoding="utf-8"), dest), encoding="utf-8"
            )
        for path in (dest / ".gen_files").glob("*_code_graph_*.txt"):
            (GOLDEN / "graph.txt").write_text(
                _normalize(path.read_text(encoding="utf-8"), dest), encoding="utf-8"
            )
        for path in (dest / ".gen_files").glob("*_code_graph_*.json"):
            (GOLDEN / "graph.json").write_text(
                _normalize(path.read_text(encoding="utf-8"), dest), encoding="utf-8"
            )

        index = {
            "files": sorted(p.name for p in GOLDEN.iterdir() if p.is_file() and p.name != "index.json"),
        }
        (GOLDEN / "index.json").write_text(json.dumps(index, indent=2) + "\n", encoding="utf-8")

    with tempfile.TemporaryDirectory() as tmp:
        tmp_path = Path(tmp)
        dest = tmp_path / "forced-paths"
        shutil.copytree(FORCED_PATHS_WORKSPACE, dest, ignore=shutil.ignore_patterns(".DS_Store"))
        export_dir = tmp_path / "forced-paths-export"
        alpha = dest / "outputs" / "alpha"
        beta = dest / "outputs" / "beta"
        code = _run_cli(
            [
                str(dest),
                "--all",
                "--force-ignored",
                "--paths",
                str(alpha),
                str(beta),
                "--transport",
                "text",
                "--output-dir",
                str(export_dir),
            ]
        )
        if code != 0:
            print(f"forced paths export failed: {code}", file=sys.stderr)
            return code

        FORCED_PATHS_GOLDEN.mkdir(parents=True, exist_ok=True)
        for path in sorted(export_dir.iterdir()):
            if not path.is_file():
                continue
            stable = TIMESTAMP_RE.sub("TIMESTAMP", path.name)
            text = _normalize(path.read_text(encoding="utf-8"), dest)
            if stable == "baic_prompt.md":
                (FORCED_PATHS_GOLDEN / "prompt.md").write_text(text, encoding="utf-8")
            elif "_bundle_001_TIMESTAMP.txt" in stable:
                (FORCED_PATHS_GOLDEN / "bundle.txt").write_text(text, encoding="utf-8")
            elif "_manifest_TIMESTAMP.json" in stable:
                (FORCED_PATHS_GOLDEN / "manifest.json").write_text(text, encoding="utf-8")

        index = {
            "files": sorted(
                path.name for path in FORCED_PATHS_GOLDEN.iterdir() if path.is_file() and path.name != "index.json"
            ),
        }
        (FORCED_PATHS_GOLDEN / "index.json").write_text(json.dumps(index, indent=2) + "\n", encoding="utf-8")

    # Registered binary formats (.pdf, .gz) under each text-transport binary policy.
    BINARY_GOLDEN.mkdir(parents=True, exist_ok=True)
    for policy in ("include", "compressed-only"):
        with tempfile.TemporaryDirectory() as tmp:
            tmp_path = Path(tmp)
            dest = tmp_path / "binary-formats"
            shutil.copytree(BINARY_WORKSPACE, dest, ignore=shutil.ignore_patterns(".DS_Store"))
            export_dir = tmp_path / "binary-formats-export"
            code = _run_cli(
                [str(dest), "--all", "--transport", "text", "--binary-policy", policy, "--output-dir", str(export_dir)]
            )
            if code != 0:
                print(f"binary formats export failed ({policy}): {code}", file=sys.stderr)
                return code
            for path in sorted(export_dir.iterdir()):
                stable = TIMESTAMP_RE.sub("TIMESTAMP", path.name)
                text = _normalize(path.read_text(encoding="utf-8"), dest)
                if "_bundle_001_TIMESTAMP.txt" in stable:
                    (BINARY_GOLDEN / f"{policy}-bundle.txt").write_text(text, encoding="utf-8")
                elif "_manifest_TIMESTAMP.json" in stable:
                    (BINARY_GOLDEN / f"{policy}-manifest.json").write_text(text, encoding="utf-8")

    print(f"wrote goldens to {GOLDEN} and {FORCED_PATHS_GOLDEN}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
