#!/usr/bin/env python3
"""Measure what a default `baic` export keeps and leaves out of a project.

Usage: python3 docs/assets/measure_export.py [PROJECT_DIR] [--json]

Counts every file on disk under PROJECT_DIR (everything except the `.git` folder), runs
`baic PROJECT_DIR --non-interactive --all` into a temporary folder, reads the files the
manifest lists as exported, and groups the files left out:

  dependencies  installed packages (node_modules, .venv, venv, env, Pods, ...)
  build output  build folders and tool caches (build, dist, out, target, __pycache__, ...)
  secret-like   key, certificate and .env files the export skips by default
  other         everything else: images, lockfiles, CI and editor settings, unsupported
                types, .gitignore matches

Run it with the project's own interpreter after `pip install -e .`, so the export uses this
checkout's code. It writes nothing inside PROJECT_DIR. Standard library only.
"""
from __future__ import annotations

import fnmatch
import json
import os
import subprocess
import sys
import tempfile
from pathlib import Path
from typing import Dict, List, Optional, Sequence

REPO = Path(__file__).resolve().parents[2]
POLICY = REPO / "ide" / "policy" / "policy.json"

DEPENDENCY_DIRS = {".pnpm-store", ".venv", ".yarn", "Pods", "env", "node_modules", "venv"}
# Default-excluded folders that are neither packages nor build output: version control,
# CI and editor settings. Files left out from them count as "other".
SETTINGS_DIRS = {".git", ".github", ".hg", ".idea", ".svn", ".vscode"}
GROUPS = ("dependencies", "build output", "secret-like", "other")


def _policy(key: str) -> List[str]:
    return list(json.loads(POLICY.read_text(encoding="utf-8"))[key])


def build_dirs() -> set:
    """Default-excluded folders that hold build output or caches, not installed packages."""
    return set(_policy("defaultExcludedDirs")) - DEPENDENCY_DIRS - SETTINGS_DIRS


def files_on_disk(root: Path) -> List[str]:
    """Every file under root, as POSIX paths relative to root, except inside `.git`."""
    found: List[str] = []
    for dirpath, dirnames, filenames in os.walk(root):
        dirnames[:] = [name for name in dirnames if name != ".git"]
        for name in filenames:
            found.append((Path(dirpath) / name).relative_to(root).as_posix())
    return sorted(found)


def group_of(rel_path: str, builds: Optional[set] = None,
             secret_patterns: Optional[Sequence[str]] = None) -> str:
    """Which group a left-out file belongs to. The first folder that matches decides."""
    builds = build_dirs() if builds is None else builds
    secret_patterns = _policy("defaultSecretPatterns") if secret_patterns is None else secret_patterns
    parts = rel_path.split("/")
    for part in parts[:-1]:
        if part in DEPENDENCY_DIRS:
            return "dependencies"
        if part in builds:
            return "build output"
    if any(fnmatch.fnmatch(parts[-1], pattern) for pattern in secret_patterns):
        return "secret-like"
    return "other"


def exported_files(root: Path) -> List[str]:
    """Run the real CLI with its defaults and return the paths its manifest exported."""
    code = ("import sys; from build_ai_context.cli import interactive_main as m; "
            "sys.argv=['baic', *sys.argv[1:]]; m()")
    with tempfile.TemporaryDirectory(prefix="baic-measure-") as out:
        subprocess.run(
            [sys.executable, "-c", code, str(root), "--non-interactive", "--all",
             "--output-dir", out],
            check=True, capture_output=True, text=True, env=dict(os.environ, COLUMNS="200"),
        )
        manifests = sorted(Path(out).glob("*_manifest_*.json"))
        if not manifests:
            return []
        manifest = json.loads(manifests[-1].read_text(encoding="utf-8"))
    return sorted(str(entry["path"]) for entry in manifest.get("archive_entries", []))


def measure(root: Path) -> Dict[str, object]:
    root = root.resolve()
    disk = files_on_disk(root)
    exported = set(exported_files(root))
    sizes = {rel: (root / rel).stat().st_size for rel in disk}
    builds, secrets = build_dirs(), _policy("defaultSecretPatterns")
    skipped = {group: 0 for group in GROUPS}
    for rel in disk:
        if rel not in exported:
            skipped[group_of(rel, builds, secrets)] += 1
    return {
        "files_on_disk": len(disk),
        "files_exported": len(exported),
        "files_skipped": len(disk) - len(exported),
        "skipped_by_group": skipped,
        "bytes_on_disk": sum(sizes.values()),
        "bytes_exported": sum(sizes.get(rel, 0) for rel in exported),
    }


def as_table(result: Dict[str, object]) -> str:
    def mb(value: object) -> str:
        return f"{int(value) / 1_000_000:,.1f} MB"

    rows = [
        ("Files on disk (without .git)", f"{result['files_on_disk']:,}", mb(result["bytes_on_disk"])),
        ("Files exported", f"{result['files_exported']:,}", mb(result["bytes_exported"])),
        ("Files skipped", f"{result['files_skipped']:,}", ""),
    ]
    rows += [(f"  {group}", f"{count:,}", "")
             for group, count in result["skipped_by_group"].items()]  # type: ignore[union-attr]
    lines = ["| What | Files | Size |", "| --- | ---: | ---: |"]
    lines += [f"| {what} | {files} | {size} |" for what, files, size in rows]
    return "\n".join(lines)


if __name__ == "__main__":
    args = [arg for arg in sys.argv[1:] if arg != "--json"]
    project = Path(args[0] if args else REPO)
    measured = measure(project)
    print(json.dumps(measured, indent=2) if "--json" in sys.argv else as_table(measured))
