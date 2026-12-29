"""A named pipe in a project never stops a scan: opening one waits until something writes to it."""

import os
import signal

from pytest import fixture, mark

from build_ai_context.scanner import scan_supported_files
from build_ai_context.update_source_file_headers import walk_and_update

pytestmark = mark.skipif(not hasattr(os, "mkfifo"), reason="no named pipes here")


@fixture
def workspace(tmp_path):
    """A project with a named pipe. A scan that waits for it fails after ten seconds."""

    def stop(*_):
        raise TimeoutError("waited for the named pipe")

    (tmp_path / "app.py").write_text("x = 1\n", encoding="utf-8")
    os.mkfifo(tmp_path / "pipe.py")
    previous = signal.signal(signal.SIGALRM, stop)
    signal.alarm(10)
    yield tmp_path
    signal.alarm(0)
    signal.signal(signal.SIGALRM, previous)


# "paths" comes first: it reads on the main thread, so the alarm can end it.
@mark.parametrize("read_mode", ["paths", "metadata", "graph", "full"])
def test_a_named_pipe_is_skipped(workspace, read_mode):
    for force in ([], ["pipe.py"]):
        files, skipped = scan_supported_files(
            workspace, True, force_ignored_paths=force, read_mode=read_mode
        )
        assert [f.rel_path.as_posix() for f in files] == ["app.py"]
        assert skipped["special_file"] == 1


def test_headers_skip_a_named_pipe(workspace):
    assert walk_and_update(workspace, [], False) == 0


def test_a_file_that_goes_away_during_the_scan_is_not_a_special_one(tmp_path, monkeypatch):
    gone = tmp_path / "gone.py"
    gone.write_text("x = 1\n", encoding="utf-8")
    walked = list(os.walk(tmp_path))
    gone.unlink()
    monkeypatch.setattr(os, "walk", lambda *_, **__: walked)
    files, skipped = scan_supported_files(tmp_path, True)
    assert files == []
    assert skipped == {"read_error": 1}
