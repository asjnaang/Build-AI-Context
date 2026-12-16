"""Tests for docs/assets/measure_export.py, the script behind the README's measured numbers."""
import importlib.util
from pathlib import Path

import pytest

SCRIPT = Path(__file__).resolve().parents[1] / "docs" / "assets" / "measure_export.py"


@pytest.fixture(scope="module")
def measure_export():
    spec = importlib.util.spec_from_file_location("measure_export", SCRIPT)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def _write(root: Path, rel: str, text: str = "x\n") -> None:
    path = root / rel
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(text, encoding="utf-8")


def test_group_of_sorts_left_out_files(measure_export):
    assert measure_export.group_of("ide/vscode/node_modules/a/index.js") == "dependencies"
    assert measure_export.group_of(".venv/lib/site.py") == "dependencies"
    assert measure_export.group_of("ide/intellij/build/libs/a.jar") == "build output"
    assert measure_export.group_of("src/pkg/__pycache__/a.pyc") == "build output"
    assert measure_export.group_of("config/.env") == "secret-like"
    assert measure_export.group_of("certs/server.pem") == "secret-like"
    assert measure_export.group_of("docs/logo.png") == "other"
    assert measure_export.group_of(".github/workflows/ci.yml") == "other"
    # The first matching folder decides: a key file inside a package is a dependency.
    assert measure_export.group_of("node_modules/pkg/test.key") == "dependencies"


def test_measure_counts_a_project_like_a_working_checkout(measure_export, tmp_path):
    _write(tmp_path, "src/app.py", "print('hi')\n")
    _write(tmp_path, "README.md", "# Demo\n")
    _write(tmp_path, "node_modules/left-pad/index.js", "module.exports = 1;\n")
    _write(tmp_path, ".venv/lib/python3/site.py", "x = 1\n")
    _write(tmp_path, "build/out.js", "var a = 1;\n")
    _write(tmp_path, ".env", "TOKEN=placeholder\n")
    _write(tmp_path, "logo.xyz", "not a supported type\n")
    _write(tmp_path, ".git/HEAD", "ref: refs/heads/main\n")

    result = measure_export.measure(tmp_path)

    assert result["files_on_disk"] == 7  # .git is not counted
    assert result["files_exported"] == 2
    assert result["files_skipped"] == 5
    assert result["skipped_by_group"] == {
        "dependencies": 2,
        "build output": 1,
        "secret-like": 1,
        "other": 1,
    }
    assert 0 < result["bytes_exported"] < result["bytes_on_disk"]
    assert not any(path.name.startswith("baic-measure-") for path in tmp_path.iterdir())


def test_table_lists_every_group(measure_export):
    table = measure_export.as_table({
        "files_on_disk": 3019, "files_exported": 174, "files_skipped": 2845,
        "skipped_by_group": {"dependencies": 2771, "build output": 4, "secret-like": 0,
                             "other": 70},
        "bytes_on_disk": 60_000_000, "bytes_exported": 1_179_474,
    })
    assert "| Files on disk (without .git) | 3,019 | 60.0 MB |" in table
    assert "| Files exported | 174 | 1.2 MB |" in table
    for group in ("dependencies", "build output", "secret-like", "other"):
        assert f"|   {group} |" in table
