"""The interactive wizard driven by keystrokes on a pseudo-terminal, so the same keys must give the same
export from any build (plan R6). Set BAIC_BIN as for test_cli_process.py. POSIX only.
"""
from __future__ import annotations

import os
import select
import sys
import time
from pathlib import Path

import pytest

from tests.manifest_paths import selected_paths

from tests.cli.test_cli_process import BAIC, edge, manifest  # noqa: F401  (edge is a fixture)

pytestmark = pytest.mark.skipif(sys.platform == "win32", reason="needs a POSIX pty")


def drive(args: list, steps: list, timeout: float = 30.0) -> str:
    """Start baic on a pty, and for each (expected text, keys) wait for the text, then type the keys."""
    import pty

    pid, fd = pty.fork()
    if pid == 0:
        os.environ["NO_COLOR"] = "1"
        os.environ["COLUMNS"] = "100"
        os.execv(BAIC, [BAIC, *map(str, args)])
    seen, deadline = b"", time.monotonic() + timeout
    try:
        for expected, keys in steps:
            while expected.encode() not in seen:
                if time.monotonic() > deadline:
                    raise AssertionError(f"timed out waiting for {expected!r}; output:\n{seen.decode(errors='replace')}")
                ready, _, _ = select.select([fd], [], [], 0.2)
                if ready:
                    try:
                        seen += os.read(fd, 65536)
                    except OSError:
                        break
            seen = seen[seen.index(expected.encode()) + len(expected):]
            time.sleep(0.2)
            os.write(fd, keys.encode())
        while time.monotonic() < deadline:
            ready, _, _ = select.select([fd], [], [], 0.2)
            if ready:
                try:
                    chunk = os.read(fd, 65536)
                except OSError:
                    break
                if not chunk:
                    break
                seen += chunk
    finally:
        _, status = os.waitpid(pid, 0)
        os.close(fd)
    assert os.waitstatus_to_exitcode(status) == 0, seen.decode(errors="replace")
    return seen.decode(errors="replace")


def test_category_mode_with_checkboxes(edge, tmp_path):
    out = tmp_path / "out"
    drive(
        [edge, "--transport", "text", "--output-dir", out],
        [
            ("Choose selection mode", "2\r"),
            ("Select categories to include", " \r"),  # first category (config_docs)
            ("Select files to include", "\r"),  # keep every file checked
            ("export more files", "n\r"),
        ],
    )
    data = manifest(out)
    assert data["selection"]["selection_mode"] == "category"
    assert data["selection"]["selected_categories"] == ["config_docs"]
    assert selected_paths(data) and all(not p.endswith(".py") for p in selected_paths(data))


def test_keyword_mode_deselects_with_space(edge, tmp_path):
    out = tmp_path / "out"
    drive(
        [edge, "--transport", "text", "--output-dir", out],
        [
            ("Choose selection mode", "5\r"),
            ("keywords to search", "def\r"),
            ("Selected list of files", " \r"),  # uncheck the first match
            ("export more files", "n\r"),
        ],
    )
    data = manifest(out)
    assert data["selection"]["selection_mode"] == "keyword"
    assert data["selection"]["name_filters"] == ["def"]
    assert selected_paths(data)
