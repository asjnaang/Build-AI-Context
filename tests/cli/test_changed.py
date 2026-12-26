"""`--changed` through a real `baic` process, on small Git repositories (see test_cli_process.py)."""
from __future__ import annotations

import os
import subprocess

import pytest

from tests.cli.test_cli_process import bundles, manifest, run
from tests.manifest_paths import selected_paths

IDENTITY = {f"GIT_{role}_{key}": value for role in ("AUTHOR", "COMMITTER")
            for key, value in (("NAME", "T"), ("EMAIL", "t@example.com"))}


@pytest.fixture
def project(tmp_path):
    """A branch that changed one file, and left the file it imports and an unrelated one alone."""
    root = tmp_path / "project"
    write(root, {
        "app/main.py": "from .helper import help_me\n\nprint(help_me())\n",
        "app/helper.py": "from .deep import x\n\ndef help_me():\n    return x\n",
        "app/deep.py": "x = 1\n",
        "app/old.py": "old = 1\n",
        "other/alone.py": "alone = 1\n",
        ".gitignore": ".gen_files/\nignored.py\n",
    })
    git(root, "init", "-qb", "main")
    commit(root)
    git(root, "checkout", "-qb", "topic")
    write(root, {"app/main.py": "from .helper import help_me\n\nprint(help_me(), 'new')\n"})
    (root / "app/old.py").unlink()
    commit(root)
    return root


def write(root, files):
    for name, text in files.items():
        (root / name).parent.mkdir(parents=True, exist_ok=True)
        (root / name).write_bytes(text.encode("utf-8"))


def git(root, *words):
    env = {**os.environ, **IDENTITY, "GIT_CONFIG_NOSYSTEM": "1", "GIT_CONFIG_GLOBAL": os.devnull}
    subprocess.run(["git", "-C", str(root), *words], check=True, env=env, capture_output=True)


def commit(root):
    git(root, "add", "-A")
    git(root, "commit", "-qm", "work")


def export(root, out, *words):
    return run(root, "--output-dir", out, *words).stdout


@pytest.mark.parametrize("transport", ["text", "tar-gz"])
def test_changed_files_come_with_what_they_import_and_the_diff(project, tmp_path, transport):
    write(project, {"app/new.py": "import other.alone\n", "ignored.py": "1\n", "app/uncommitted ü.py": "u = 1\n"})
    out = tmp_path / "out"
    text = export(project, out, "--changed", "main", "--transport", transport)
    data = manifest(out)
    assert sorted(selected_paths(data)) == [
        "app/helper.py", "app/main.py", "app/new.py", "app/uncommitted ü.py", "other/alone.py"]
    selection = data["selection"]
    assert selection["selection_mode"] == "changed" and selection["changed_since"] == "main"
    assert selection["selected_paths"] == ["app/main.py", "app/new.py", "app/uncommitted ü.py"]
    assert selection["deleted_paths"] == ["app/old.py"]
    assert "3 changed since main, and 2 that they import." in text
    diff = (out / "baic_changes.diff").read_text(encoding="utf-8")
    assert "+print(help_me(), 'new')" in diff and "old = 1" not in diff
    prompt = (out / "baic_prompt.md").read_text(encoding="utf-8")
    assert "Review the changes on this branch." in prompt and "`baic_changes.diff`" in prompt


def test_the_main_branch_is_found_and_its_later_commits_are_not_changes(project, tmp_path):
    git(project, "checkout", "-q", "main")
    write(project, {"other/alone.py": "alone = 2\n"})
    commit(project)
    git(project, "checkout", "-q", "topic")
    export(project, tmp_path / "out", "--changed", "--task", "Look at the print")
    assert selected_paths(manifest(tmp_path / "out")) == ["app/helper.py", "app/main.py"]
    prompt = (tmp_path / "out" / "baic_prompt.md").read_text(encoding="utf-8")
    assert "Look at the print\n\nThe changes since `main`" in prompt


def test_a_subfolder_and_exclusions_hold_for_the_diff_too(project, tmp_path):
    write(project, {"app/helper.py": "secret_idea = 1\n", "other/alone.py": "alone = 3\n", "app/.env": "A=1\n"})
    git(project, "add", "-A")
    text = export(project / "app", tmp_path / "out", "--changed", "main", "--exclude-paths", "helper.py")
    assert selected_paths(manifest(tmp_path / "out")) == ["main.py"]
    diff = (tmp_path / "out" / "baic_changes.diff").read_text(encoding="utf-8")
    assert "a/main.py" in diff and not any(word in diff for word in ("secret_idea", "alone", "A=1"))
    assert ".env" in text.split("not exported:")[1]


def test_redact_reaches_the_diff(project, tmp_path):
    token = "ghp_" + "a1B2" * 9
    write(project, {"app/main.py": f"token = '{token}'\n"})
    out = tmp_path / "out"
    export(project, out, "--changed", "main", "--transport", "text", "--redact")
    assert "+token = " in (out / "baic_changes.diff").read_text(encoding="utf-8")
    assert token not in (out / "baic_changes.diff").read_text(encoding="utf-8") + bundles(out)


def test_what_cannot_work_is_said(project, tmp_path):
    for words, code, message in [
        (["--changed", "nowhere"], 1, "nowhere is not a branch, tag or commit here"),
        (["--changed=--all"], 1, "--all is not a branch, tag or commit here"),
        (["--changed", "main", "--all"], 2, "without another selection"),
    ]:
        done = run(project, *words, check=False)
        assert done.returncode == code and message in done.stderr
    outside = tmp_path / "outside"
    write(outside, {"a.py": "a = 1\n"})
    assert "needs a Git repository" in run(outside, "--changed", check=False).stderr
    git(project, "checkout", "-q", "main")
    out = tmp_path / "none"
    assert "No file differs from main" in export(project, out, "--changed")
    assert not out.exists()
