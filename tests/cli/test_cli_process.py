"""CLI behaviour checked through a real `baic` process, so the same tests can run against any build.

Set BAIC_BIN to the binary under test (for example a Rust build); by default the `baic` installed next to
the running Python is used. Inputs come from ide/testdata/workspaces/edge, copied per test.
"""
from __future__ import annotations

import json
import os
import shutil
import subprocess
import sys
from pathlib import Path

import pytest

from tests.manifest_paths import selected_paths

EDGE = Path(__file__).resolve().parents[2] / "ide" / "testdata" / "workspaces" / "edge"


def _binary() -> str:
    explicit = os.environ.get("BAIC_BIN")
    if explicit:
        return explicit
    local = Path(sys.executable).with_name("baic")
    return str(local) if local.exists() else (shutil.which("baic") or "baic")


BAIC = _binary()


def run(*args, check=True):
    proc = subprocess.run([BAIC, *map(str, args)], capture_output=True, text=True, env={**os.environ, "NO_COLOR": "1"})
    if check and proc.returncode != 0:
        raise AssertionError(f"baic {' '.join(map(str, args))} exited {proc.returncode}:\n{proc.stdout}{proc.stderr}")
    return proc


@pytest.fixture
def edge(tmp_path):
    project = tmp_path / "edge"
    shutil.copytree(EDGE, project)
    return project


def manifest(out: Path) -> dict:
    return json.loads(next(out.glob("*_manifest_*.json")).read_text(encoding="utf-8"))


def bundles(out: Path) -> str:
    return "".join(path.read_text(encoding="utf-8") for path in sorted(out.glob("*_bundle_*.txt")))


def test_version_runs():
    assert "build-ai-context" in run("--version").stdout


def test_all_applies_nested_gitignore_default_dirs_and_secrets(edge, tmp_path):
    out = tmp_path / "out"
    run(edge, "--non-interactive", "--all", "--transport", "text", "--output-dir", out)
    selected = set(selected_paths(manifest(out)))
    assert {"sub/kept.py", "sub/keep.log", "crlf.py", "bom.py", "docs/name with space.md"} <= selected
    assert not {"sub/local.txt", "ignored_dir/forced/data.py", "build/out.py", "server.pem"} & selected
    assert "===== BEGIN FILE: crlf.py =====" in bundles(out)


def test_force_ignored_paths_add_only_the_requested_folder(edge, tmp_path):
    out = tmp_path / "out"
    run(edge, "--all", "--transport", "text", "--force-ignored", "--paths", "ignored_dir/forced", "--output-dir", out)
    selected = set(selected_paths(manifest(out)))
    assert "ignored_dir/forced/data.py" in selected
    assert "ignored_dir/other.py" not in selected


def test_ignored_paths_without_force_ignored_are_reported(edge, tmp_path):
    proc = run(edge, "--non-interactive", "--paths", "ignored_dir/forced", "--transport", "text",
               "--output-dir", tmp_path / "out")
    assert "--force-ignored" in " ".join((proc.stdout + proc.stderr).split())


def test_exclude_paths_win_over_forced_paths_and_are_not_missing(edge, tmp_path):
    out = tmp_path / "out"
    run(edge, "--all", "--transport", "text", "--force-ignored", "--paths", "excluded/forced.py",
        "--exclude-paths", "excluded", "--output-dir", out)
    data = manifest(out)
    assert not [path for path in selected_paths(data) if path.startswith("excluded/")]
    assert data["selection"]["excluded_paths"] == ["excluded"]
    assert data["selection"]["missing_paths"] == []
    assert "excluded/" not in next(out.glob("*_bundle_001_*.txt")).read_text(encoding="utf-8").split("paths:", 1)[-1]


def test_exclude_formats_remove_extensions(edge, tmp_path):
    out = tmp_path / "out"
    run(edge, "--non-interactive", "--all", "--transport", "text", "--exclude-formats", "md", ".kt", "--output-dir", out)
    selected = selected_paths(manifest(out))
    assert not [path for path in selected if path.endswith((".md", ".kt"))]
    assert manifest(out)["selection"]["excluded_formats"] == [".md", ".kt"]


def test_redact_masks_placeholder_secrets(edge, tmp_path):
    out = tmp_path / "out"
    run(edge, "--non-interactive", "--all", "--transport", "text", "--redact", "--output-dir", out)
    text = bundles(out)
    assert "placeholder-value-for-redaction" not in text
    assert "token: <REDACTED>" in text


def test_tree_and_graph_write_only_to_the_output_folder(edge, tmp_path):
    out = tmp_path / "out"
    run(edge, "--tree", "--graph", "--output-dir", out)
    names = sorted(path.name for path in out.iterdir())
    assert any("_file_tree_" in name for name in names) and any("_code_graph_" in name for name in names)
    assert not (edge / ".gen_files").exists()


def test_graph_lists_only_direct_class_methods(edge, tmp_path):
    out = tmp_path / "out"
    run(edge, "--graph", "--format", "json", "--output-dir", out)
    graph = json.loads(next(out.glob("*_code_graph_*.json")).read_text(encoding="utf-8"))
    text = json.dumps(graph)
    assert "Box.get" in text and "Box.fetch" in text
    assert "hidden_in_try" not in text and "hidden_in_if" not in text


def test_gzip_export_restores_byte_identical(edge, tmp_path):
    out, restored = tmp_path / "out", tmp_path / "restored"
    run(edge, "--non-interactive", "--all", "--output-dir", out)
    run("--restore", out, "--restore-output", restored)
    files = [path for path in restored.rglob("*") if path.is_file()]
    assert files
    for path in files:
        assert path.read_bytes() == (edge / path.relative_to(restored)).read_bytes(), path
