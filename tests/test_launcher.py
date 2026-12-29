"""Which engine the `baic` command runs, with small stand-ins for the Rust program."""

import os
import signal
import stat
import subprocess
import sys

import pytest

from build_ai_context import launcher

pytestmark = pytest.mark.skipif(os.name == "nt", reason="the stand-ins are shell scripts")


@pytest.fixture
def run(tmp_path, monkeypatch):
    """Run the command in its own process with a stand-in program, or none."""

    def run(script, *args, engine=""):
        program = tmp_path / "bin" / "baic"
        program.parent.mkdir(exist_ok=True)
        if script is not None:
            program.write_text(f"#!/bin/sh\n{script}\n")
            program.chmod(program.stat().st_mode | stat.S_IXUSR)
        code = (
            "import sys; from pathlib import Path; from build_ai_context import launcher; "
            f"launcher.rust_program = lambda: Path({str(program)!r}); "
            "sys.exit(launcher.main())"
        )
        env = {**os.environ, "BAIC_ENGINE": engine}
        return subprocess.run(
            [sys.executable, "-c", code, *args], capture_output=True, text=True, env=env, cwd=tmp_path
        )

    return run


WORKS = 'echo "rust $*"; exit 3'
VERSION_ONLY = '[ "$1" = --version ] && exit 0; '


def test_the_rust_program_gets_the_arguments_and_gives_the_status(run):
    done = run(VERSION_ONLY + WORKS, "--tree", "a b")
    assert (done.returncode, done.stdout, done.stderr) == (3, "rust --tree a b\n", "")


@pytest.mark.parametrize(
    "script, reason",
    [
        ("kill -9 $$", f"signal {signal.SIGKILL.value}"),
        ("exit 126", "status 126"),
    ],
)
def test_a_program_that_cannot_start_leaves_the_work_to_python(run, tmp_path, script, reason):
    (tmp_path / "a.py").write_text("x = 1\n")
    done = run(script, "--tree", "--non-interactive", "--output-dir", str(tmp_path / "out"))
    assert done.returncode == 0, done.stderr
    assert reason in done.stderr and "Using the Python engine" in done.stderr
    assert "a.py" in next((tmp_path / "out").glob("*file_tree*")).read_text()


def test_a_program_the_system_refuses_leaves_the_work_to_python(run, tmp_path):
    (tmp_path / "bin").mkdir()
    (tmp_path / "bin" / "baic").write_text("not executable")
    done = run(None, "--help")
    assert done.returncode == 0
    assert "Using the Python engine" in done.stderr and "usage:" in done.stdout


def test_an_installation_without_the_program_says_nothing(run):
    done = run(None, "--help")
    assert (done.returncode, done.stderr) == (0, "")


def test_the_engine_can_be_chosen(run):
    assert "usage:" in run(VERSION_ONLY + WORKS, "--help", engine="python").stdout
    refused = run("exit 1", "--help", engine="rust")
    assert refused.returncode == 1 and "cannot run" in refused.stderr


def test_commands_and_options_of_one_engine_reach_it(run):
    assert run(VERSION_ONLY + WORKS, "mcp", engine="python").stdout == "rust mcp\n"
    assert "rust" not in run(WORKS, "--version").stdout


def test_a_command_only_rust_has_says_so_without_it(run):
    missing = run(None, "mcp")
    assert missing.returncode == 1 and "cannot run" in missing.stderr


def test_a_program_that_hangs_is_given_up(tmp_path, monkeypatch):
    program = tmp_path / "baic"
    program.write_text("#!/bin/sh\nexec sleep 60\n")
    program.chmod(0o755)
    monkeypatch.setattr(launcher, "START_SECONDS", 0.2)
    assert "did not start" in launcher.why_not(program)


def test_a_program_refused_after_the_check_leaves_the_work_to_python(tmp_path, monkeypatch, capsys):
    program = tmp_path / "baic"
    program.write_text("#!/bin/sh\nexit 0\n")
    program.chmod(0o755)

    def refuse(*_):
        raise PermissionError(1, "Operation not permitted")

    monkeypatch.setattr(launcher, "rust_program", lambda: program)
    monkeypatch.setattr(launcher.os, "execv", refuse)
    monkeypatch.setattr(sys, "argv", ["baic", "--help"])
    monkeypatch.delenv("BAIC_ENGINE", raising=False)
    with pytest.raises(SystemExit) as done:
        launcher.main()
    assert done.value.code == 0
    assert "Operation not permitted" in capsys.readouterr().err
