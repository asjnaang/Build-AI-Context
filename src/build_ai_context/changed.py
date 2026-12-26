"""`--changed`: the files that differ from another branch, the project files they import, and the diff."""

from __future__ import annotations

import subprocess
from dataclasses import dataclass, replace
from pathlib import Path
from typing import List, Optional, Sequence, Tuple

from .graph import imported_files
from .models import SourceFile
from .redact import redact_text

DIFF_NAME = "baic_changes.diff"
_MAIN_BRANCHES = ("origin/HEAD", "origin/main", "origin/master", "main", "master")
# Paths go to Git as arguments, and Windows takes at most 32,767 characters of them.
_PATHS_PER_CALL = 100


@dataclass(frozen=True)
class Changes:
    """What differs between the files on disk and the commit where the branches parted."""

    since: str
    commit: str
    changed: List[str]
    deleted: List[str]

    def metadata(self, selected: Sequence[SourceFile]) -> dict:
        return {
            "selection_mode": "changed",
            "selected_categories": [],
            "selected_paths": self.exported(selected),
            "name_filters": [],
            "missing_paths": [],
            "changed_since": self.since,
            "changed_since_commit": self.commit,
            "deleted_paths": self.deleted,
        }

    def exported(self, selected: Sequence[SourceFile]) -> List[str]:
        paths = {source.rel_path.as_posix() for source in selected}
        return [path for path in self.changed if path in paths]


def _git(root: Path, *words: str) -> Optional[bytes]:
    """Git's answer, or None when it refuses."""
    command = ["git", "-c", "core.quotePath=false", "--literal-pathspecs", "-C", str(root), *words]
    try:
        done = subprocess.run(command, stdin=subprocess.DEVNULL, capture_output=True)
    except FileNotFoundError as error:
        raise ValueError("--changed needs git, which was not found") from error
    return done.stdout if done.returncode == 0 else None


def _paths(answer: Optional[bytes]) -> List[str]:
    return [path for path in (answer or b"").decode("utf-8", "replace").split("\0") if path]


def find_changes(root: Path, since: str) -> Changes:
    """Compare with `since`, or with the main branch when it is empty."""
    if _git(root, "rev-parse", "--is-inside-work-tree") is None:
        raise ValueError(f"--changed needs a Git repository, and {root} is not in one")
    names = [since] if since else list(_MAIN_BRANCHES)
    for name in names:
        # An answer to a name that looks like an option would mean something else.
        known = not name.startswith("-") and _git(root, "rev-parse", "--verify", "--quiet", f"{name}^{{commit}}")
        if known:
            break
    else:
        missing = f"{since} is not a branch, tag or commit here" if since else "no main branch was found"
        raise ValueError(f"--changed: {missing}. Name one, such as --changed main")
    base = _git(root, "merge-base", name, "HEAD")
    if base is None:
        raise ValueError(f"--changed: {name} and this branch have no common commit")
    commit = base.decode().strip()
    diff = ("diff", "--name-only", "-z", "--no-renames", "--relative")
    changed = _paths(_git(root, *diff, "--diff-filter=d", commit))
    changed += _paths(_git(root, "ls-files", "--others", "--exclude-standard", "-z"))
    deleted = _paths(_git(root, *diff, "--diff-filter=D", commit))
    return Changes(name, commit, sorted(set(changed)), sorted(deleted))


def select_changed(changes: Changes, all_files: Sequence[SourceFile]) -> Tuple[List[SourceFile], int]:
    """The changed files and the files they import, in the order of the scan, and how many were imported."""
    wanted = set(changes.changed)
    changed = [source for source in all_files if source.rel_path.as_posix() in wanted]
    # A scan for tar-gz reads no text.
    read = [
        source if source.lines or source.encoding != "text" else replace(source, lines=_read_lines(source))
        for source in changed
    ]
    imported = imported_files(read, all_files) - wanted
    wanted |= imported
    return [source for source in all_files if source.rel_path.as_posix() in wanted], len(imported)


def _read_lines(source: SourceFile) -> List[str]:
    try:
        return source.abs_path.read_text(encoding="utf-8", errors="replace").splitlines()
    except OSError:
        return []


def diff_text(root: Path, changes: Changes, selected: Sequence[SourceFile], redact: bool) -> str:
    """The diff of the exported files only, so that a file kept out of the export stays out of it too."""
    paths = changes.exported(selected)
    words = ("diff", "--no-ext-diff", "--no-color", "--no-renames", "--relative", changes.commit, "--")
    parts = [
        _git(root, *words, *paths[start : start + _PATHS_PER_CALL]) or b""
        for start in range(0, len(paths), _PATHS_PER_CALL)
    ]
    text = b"".join(parts).decode("utf-8", "replace")
    return redact_text(text) if redact else text


def task_with_changes(task: Optional[str], changes: Changes, has_diff: bool) -> str:
    """The task, or a review when there is none, and where the changes are."""
    where = f"The changes since `{changes.since}` are in `{DIFF_NAME}`. " if has_diff else ""
    return (
        f"{task or 'Review the changes on this branch.'}\n\n"
        f"{where}The export holds each changed file whole, and the project files it imports. "
        "In the manifest, `selection.selected_paths` lists the changed files and `selection.deleted_paths` "
        "the deleted ones."
    )
