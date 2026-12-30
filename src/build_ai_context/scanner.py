"""
File scanning, detection, and selection for build_ai_context.
"""

from __future__ import annotations

import base64
import fnmatch
import functools
import hashlib
import os
import posixpath
import time
import re
import string
import subprocess
from collections import defaultdict
from pathlib import Path, PurePosixPath
from typing import NamedTuple
from collections.abc import Callable, Iterable, Iterator, Sequence

import pathspec

from build_ai_context.constants import (
    CATEGORY_ALIASES,
    CATEGORY_DESCRIPTIONS,
    CATEGORY_EXTENSIONS,
    DEFAULT_EXCLUDED_DIRS,
    DEFAULT_EXCLUDED_PREFIXES,
    DEFAULT_SECRET_PATTERNS,
    DEFAULT_TEXT_ENCODING,
    EXCLUDED_DIRS_WHEN,
    EXTRA_EXCLUDED_PATTERNS,
    GENERATED_FILES_DIR,
    SPECIAL_FILENAMES,
    TEXT_SECRET_PATTERNS,
)
from build_ai_context.formats import policy_for_path
from build_ai_context.models import SourceFile


# ---------------------------------------------------------------------------
# .gitignore and path filtering
# ---------------------------------------------------------------------------


def _read_gitignore_lines(gitignore_path: Path) -> list[str]:
    """Read one .gitignore without letting an encoding issue disable filtering."""
    if not gitignore_path.is_file():
        return []
    try:
        text = gitignore_path.read_text(encoding=DEFAULT_TEXT_ENCODING)
    except UnicodeDecodeError:
        text = gitignore_path.read_text(errors="ignore")
    return [line for line in text.lstrip("\ufeff").splitlines() if _is_usable_pattern(line)]


def _git_dir(folder: Path) -> Path | None:
    """The folder git keeps a repository's shared files in, when `folder` is the top of one.

    Worktrees and submodules have a `.git` file that names theirs.
    """
    git = folder / ".git"
    if git.is_dir():
        return git
    if not git.is_file():
        return None
    try:
        text = git.read_text(encoding="utf-8")
        if not text.startswith("gitdir:"):
            return None
        git = folder / text.removeprefix("gitdir:").strip()
        if (git / "commondir").is_file():
            git = git / (git / "commondir").read_text(encoding="utf-8").strip()
    except (OSError, UnicodeDecodeError):
        return None
    return git


def _read_ignore_lines(folder: Path, names: Iterable[str] = (".git", ".gitignore")) -> list[str]:
    """The rules a folder adds: a repository's info/exclude, then its .gitignore, which wins.

    `names` are the folder's entries, when the caller has listed them.
    """
    lines: list[str] = []
    lowered = {name.lower() for name in names}
    if ".git" in lowered and (git := _git_dir(folder)):
        lines += _read_gitignore_lines(git / "info" / "exclude")
    if ".gitignore" in lowered:
        lines += _read_gitignore_lines(folder / ".gitignore")
    return [line for line in lines if line.strip() and not line.startswith("#")]


def letter_case_readings(root: Path) -> tuple[bool, ...]:
    """Whether .gitignore rules match any letter case, as git reads them in this project.

    Usually one answer, from git's core.ignorecase. Without a Git repository, or when git does not
    say, both: a path then counts as ignored when either reading hides it.
    """
    root = root.absolute()
    # On a Mac without the developer tools, starting git opens an install window.
    if any((folder / ".git").exists() for folder in (root, *root.parents)):
        answers = []
        for words in (["rev-parse", "--git-dir"], ["config", "--type=bool", "core.ignorecase"]):
            command = ["git", "-C", str(root), *words]
            try:
                done = subprocess.run(
                    command, stdin=subprocess.DEVNULL, capture_output=True, timeout=10
                )
            except (OSError, subprocess.TimeoutExpired):
                return (False, True)
            answers.append((done.returncode, done.stdout.strip()))
        if answers[0][0] == 0 and answers[1][0] in (0, 1):  # 1: not set, so git tells case apart
            return (answers[1][1] == b"true",)
    return (False, True)


_CAPITAL = re.compile("[A-Z]")
_LOWER = str.maketrans(string.ascii_uppercase, string.ascii_lowercase)


@functools.cache
def _any_case(rule: str) -> str:
    """The rule for a path in lower case. Git does not fold "\\A" or "[A]": they match nothing."""

    def fold(found: re.Match) -> str:
        if found[0].startswith("\\"):
            return "\x02" if "A" <= found[0][1] <= "Z" else found[0]
        if found[1] is None:
            return found[0].translate(_LOWER)
        members = re.sub(
            "(.-.)|[A-Z]", lambda m: m[0].translate(_LOWER) if m[1] else "\x02", found[1]
        )
        return f"[{members}]"

    folded = re.sub(r"\\.|\[([!^]?\]?[^\]]*)\]|[A-Z]+", fold, rule)
    return folded if _is_usable_pattern(folded) else rule


# Names with little in common: rules that hide every one hide a whole folder ("out/*"),
# not some names in it ("_*").
UNLIKE_NAMES = ("_", "a", "A", "0", "_a0")

# Ends the last name of every rule and path, so none matches through a folder above.
_END = "\x01"


@functools.cache
def _end_rule(line: str) -> list[str]:
    # git drops spaces at the end, but no tabs.
    rule = re.sub(r"((?:\\ )?) *$", r"\1", line, count=1)
    if not rule or rule.startswith("#") or rule in ("/", "!/"):
        return []
    slash = "/" if rule.endswith("/") else ""
    name = re.sub(r"(?<!\\)\*{3,}", "**", rule.removesuffix("/"))
    names = [name]
    # In a rule with a slash, "**" crosses folders after a plain name too: "/logs**/*.txt".
    glued = re.fullmatch(r"(!?[^*?\[\\]*[^*?\[\\/!])\*\*(/.*)?", name)
    if glued and "/" in name:
        start, rest = glued[1], glued[2] or ""
        names = [f"{start}*/**{rest}", start + rest[1:] if rest else f"{start}*"]
    return [re.sub(r"(^!?|/)\*\*$", r"\1**/*", name) + _END + slash for name in names]


class FolderByFolderRules:
    """Ignore rules as git applies them: each decides about a path itself, not what lies below.

    The scan goes down folder by folder and leaves ignored folders out, so what they hold needs no
    rule. A rule that brings a folder back ("!*/") says nothing about the files in it.
    """

    def __init__(self, lines: Iterable[str], readings: Sequence[bool], prefix: str = "") -> None:
        """`readings` as from letter_case_readings; `prefix` leads from the rules to the paths."""
        rules = [rule for line in lines for rule in _end_rule(line)]
        self._prefix = f"{prefix}/" if prefix else ""
        self._readings = [
            (fold, pathspec.PathSpec.from_lines("gitwildmatch", texts))
            for fold in readings
            for texts in [map(_any_case, rules) if fold else rules]
        ]
        self._lower = not _CAPITAL.search("\n".join([prefix, *rules]))

    def match_file(self, path: str) -> bool:
        """Whether any reading hides this path, a folder when it ends with a slash."""
        if self._lower and not _CAPITAL.search(path):  # all readings agree
            return next(self._hidden(path))
        return any(self._hidden(path))

    def surely_hide(self, folder: str) -> bool:
        """Whether every reading hides this folder."""
        return all(self._hidden(f"{folder}/"))

    def _hidden(self, path: str) -> Iterator[bool]:
        slash = "/" if path.endswith("/") else ""
        name = f"{self._prefix}{path.removesuffix('/')}{_END}{slash}"
        for fold, spec in self._readings:
            yield spec.match_file(name.translate(_LOWER) if fold else name)

    def hide_all_in(self, folder: str) -> bool:
        """Whether rules about this folder ("out/*"), not about any ("*"), hide all in it."""
        folder = self._prefix + folder
        parent = folder[: folder.rfind("/") + 1]
        return all(
            self._hides_only(spec, *(p.translate(_LOWER) if fold else p for p in paths))
            for name in UNLIKE_NAMES
            for paths in [(f"{folder}/{name}{_END}", f"{parent}{name}{_END}")]
            for fold, spec in self._readings
        )

    @staticmethod
    def _hides_only(spec: pathspec.PathSpec, inside: str, beside: str) -> bool:
        """Whether a rule hides one path, is not about the other, and none after it differs."""
        for rule in reversed(spec.patterns):
            if rule.include is not None and rule.regex.search(inside):
                if not rule.include or not rule.regex.search(beside):
                    return rule.include
        return False


def _rules_above(root: Path, readings: Sequence[bool]) -> tuple[list[str], str]:
    """The rules between the top of the repository and `root`, with the path from one to the other.

    Nothing when `root` is the top or in no repository, or when these rules hide `root` itself:
    whoever scans an ignored folder wants what is in it.
    """
    if (root / ".git").exists():
        return [], ""
    top = next((parent for parent in root.parents if (parent / ".git").exists()), None)
    if top is None:
        return [], ""
    rel_root = root.relative_to(top)
    lines = _read_ignore_lines(top)
    folders = [folder for folder in reversed(rel_root.parents) if folder.parts]
    for folder in folders:
        lines += _rebase_gitignore_lines(_read_gitignore_lines(top / folder / ".gitignore"), folder)
    rules = FolderByFolderRules(lines, readings)
    scanned = rel_root.as_posix()
    if rules.hide_all_in(scanned) or any(
        rules.surely_hide(folder.as_posix()) for folder in [*folders, rel_root]
    ):
        return [], ""
    return lines, scanned


def _is_usable_pattern(line: str) -> bool:
    """False for a line that git accepts but can never match, such as ``[z-a]`` or ``name\\``."""
    try:
        pathspec.PathSpec.from_lines("gitwildmatch", [line])
    except (ValueError, re.error):
        return False
    return True


def _rebase_gitignore_lines(lines: Sequence[str], base: Path) -> list[str]:
    """Rebase patterns from a nested .gitignore to the scan root."""
    if not base.parts:
        return list(lines)
    # The folder's own name is not a pattern: ``app/[id]`` is a usual one.
    prefix = re.sub(r"([\\*?\[])", r"\\\1", base.as_posix().rstrip("/"))
    if prefix.startswith(("#", "!")):
        prefix = f"\\{prefix}"
    rebased: list[str] = []
    for line in lines:
        stripped = line.strip()
        if not stripped or stripped.startswith("#"):
            rebased.append(line)
            continue
        negated = line.startswith("!")
        pattern = line[1:] if negated else line
        if pattern.strip() in ("/", "/**/"):
            continue  # hides nothing by itself, but with the folder's name before it would hide the folder
        escaped_prefix = "!" if negated else ""
        if pattern.startswith("/"):
            rebased.append(f"{escaped_prefix}{prefix}/{pattern.lstrip('/')}")
        elif "/" in pattern.rstrip("/"):
            rebased.append(f"{escaped_prefix}{prefix}/{pattern}")
        else:
            rebased.append(f"{escaped_prefix}{prefix}/{pattern}")
            rebased.append(f"{escaped_prefix}{prefix}/**/{pattern}")
    return rebased


def load_gitignore_spec(root: Path) -> pathspec.PathSpec:
    """Load .gitignore patterns from the project root."""
    return pathspec.PathSpec.from_lines("gitwildmatch", _read_gitignore_lines(root / ".gitignore"))


def path_matches_any_pattern(rel_path: str, patterns: Iterable[str]) -> bool:
    """Check if a path matches any of the given patterns."""
    pattern = _any_pattern(tuple(patterns))
    path = os.path.normcase(rel_path)
    return bool(pattern.match(path) or pattern.match(os.path.basename(path)))


@functools.lru_cache(maxsize=16)
def _any_pattern(patterns: tuple[str, ...]) -> re.Pattern[str]:
    """One expression for all of them: a scan asks about every path."""
    if not patterns:
        return re.compile(r"(?!)")
    return re.compile("|".join(fnmatch.translate(os.path.normcase(p)) for p in patterns))


def should_skip_by_dir(rel_path: Path) -> bool:
    """Check if a path should be skipped based on directory name."""
    return any(_is_skipped_name(part) for part in rel_path.parts)


@functools.cache
def _is_skipped_name(name: str) -> bool:
    return name in DEFAULT_EXCLUDED_DIRS or path_matches_any_pattern(
        name, (pattern for pattern in DEFAULT_EXCLUDED_DIRS if "*" in pattern)
    )


def is_junk_folder(folder: Path, beside: Iterable[str]) -> bool:
    """Whether a folder holds dependencies, build products or the like; `beside` are the files next to it."""
    if folder.name == GENERATED_FILES_DIR:
        return False
    when = EXCLUDED_DIRS_WHEN.get(folder.name)
    if when is None:
        return _is_skipped_name(folder.name)
    return (
        folder.parent.name in when.get("in", ())
        or any(path_matches_any_pattern(name, when.get("beside", ())) for name in beside)
        or any((folder / name).exists() for name in when.get("holds", ()))
    )


def should_skip_by_prefix(rel_path: Path) -> bool:
    """Check if a path should be skipped based on directory prefix."""
    rel_str = rel_path.as_posix()
    return any(rel_str.startswith(prefix) for prefix in DEFAULT_EXCLUDED_PREFIXES)


def is_ignored(
    rel_path: Path,
    gitignore_spec: pathspec.PathSpec | FolderByFolderRules,
    skip_secret_files: bool,
    folder: bool = False,
) -> tuple[bool, str]:
    """Check if a file or folder should be ignored and return the reason."""
    rel_str = rel_path.as_posix()
    if any(map(_is_skipped_name, rel_path.parts if folder else rel_path.parts[:-1])):
        return True, "default_excluded_dir"
    if should_skip_by_prefix(rel_path):
        return True, "default_excluded_prefix"
    # The slash lets rules for folders, such as "!docs/", decide about this one.
    if gitignore_spec.match_file(f"{rel_str}/" if folder else rel_str):
        return True, ".gitignore"
    if path_matches_any_pattern(rel_str, EXTRA_EXCLUDED_PATTERNS):
        return True, "extra_excluded_pattern"
    if skip_secret_files and path_matches_any_pattern(rel_str, DEFAULT_SECRET_PATTERNS):
        return True, "secret_like_file"
    return False, ""


# ---------------------------------------------------------------------------
# File detection and reading
# ---------------------------------------------------------------------------


def detect_category(path: Path) -> str | None:
    """Detect the category of a file based on its name and extension."""
    name = path.name
    suffix = path.suffix.lower()
    if name in SPECIAL_FILENAMES:
        if name in {"Podfile", ".swiftlint.yml"}:
            return "ios_apple"
        if name in {
            "AndroidManifest.xml",
            "gradle.properties",
            "settings.gradle",
            "settings.gradle.kts",
            "build.gradle",
            "build.gradle.kts",
        }:
            return "java_kotlin"
        return "config_docs"
    for category, extensions in CATEGORY_EXTENSIONS.items():
        if suffix in extensions:
            return category
    # Reached only with --include-secret-files.
    return "config_docs" if path_matches_any_pattern(name, TEXT_SECRET_PATTERNS) else None


def is_probably_binary(path: Path) -> bool:
    """Check if a file is likely binary by reading a sample."""
    try:
        with path.open("rb") as fh:
            sample = fh.read(4096)
        return b"\x00" in sample
    except OSError:
        return True


def binary_lines_from_bytes(data: bytes) -> list[str]:
    """Return binary bytes as wrapped Base64 text lines."""
    encoded = base64.b64encode(data).decode("ascii")
    return [encoded[index : index + 76] for index in range(0, len(encoded), 76)]


def read_binary_lines(path: Path) -> list[str]:
    """Return binary file bytes as wrapped Base64 text lines."""
    return binary_lines_from_bytes(path.read_bytes())


def text_lines_from_bytes(data: bytes) -> list[str]:
    """Decode a byte snapshot with the scanner's supported encodings."""
    encodings = ["utf-8", "utf-8-sig", "latin-1"]
    last_error: Exception | None = None
    for encoding in encodings:
        try:
            return data.decode(encoding).splitlines()
        except UnicodeDecodeError as exc:
            last_error = exc
    if last_error is not None:
        return data.decode("utf-8", errors="ignore").splitlines()
    return []


def read_text_lines(path: Path) -> list[str]:
    """Read a text file with multiple encoding attempts."""
    return text_lines_from_bytes(path.read_bytes())


def sha256_of_lines(lines: Sequence[str]) -> str:
    """Calculate SHA256 hash of file lines."""
    joined = "\n".join(lines).encode("utf-8", errors="ignore")
    return hashlib.sha256(joined).hexdigest()


def _read_one_snapshot(path: Path) -> tuple[int, bytes, str] | None:
    """Read one file's permission bits, bytes, and SHA-256."""
    try:
        with path.open("rb") as source_stream:
            raw_bytes = source_stream.read()
            mode = os.fstat(source_stream.fileno()).st_mode & 0o777
        return mode, raw_bytes, hashlib.sha256(raw_bytes).hexdigest()
    except OSError:
        return None


def load_snapshots(paths: Sequence[Path]) -> list[tuple[int, bytes, str] | None]:
    """Read file bytes in order, on a small thread pool for larger batches."""
    if len(paths) < 32:
        return [_read_one_snapshot(path) for path in paths]
    from concurrent.futures import ThreadPoolExecutor

    workers = min(8, len(paths), os.cpu_count() or 1)
    with ThreadPoolExecutor(max_workers=workers) as pool:
        return list(pool.map(_read_one_snapshot, paths))


def _graphable_suffixes() -> set:
    from build_ai_context.graph import GRAPHABLE_EXTENSIONS

    return GRAPHABLE_EXTENSIONS


def _base64_line_count(size_bytes: int) -> int:
    encoded_size = ((size_bytes + 2) // 3) * 4
    return (encoded_size + 75) // 76


def _source_from_snapshot(
    path: Path,
    rel_path: Path,
    category: str,
    encoding: str,
    force_format: bool,
    snapshot: tuple[int, bytes, str] | None,
    keep_lines: bool,
) -> tuple[SourceFile | None, str]:
    """Build a source record from bytes already read, or a skip reason."""
    if snapshot is None:
        return None, "read_error"
    mode, raw_bytes, sha256 = snapshot
    binary = b"\x00" in raw_bytes[:4096]
    format_policy = policy_for_path(path)
    if binary and format_policy.content_kind != "binary" and not force_format:
        return None, "binary"
    if force_format and binary:
        encoding = "base64"
    if keep_lines:
        lines = (
            binary_lines_from_bytes(raw_bytes)
            if encoding == "base64"
            else text_lines_from_bytes(raw_bytes)
        )
        line_count = len(lines)
    else:
        lines = []
        if encoding == "base64":
            line_count = _base64_line_count(len(raw_bytes))
        else:
            line_count = raw_bytes.count(b"\n")
            if raw_bytes and not raw_bytes.endswith((b"\n", b"\r")):
                line_count += 1
    return (
        SourceFile(
            abs_path=path,
            rel_path=rel_path,
            category=category,
            line_count=line_count,
            size_bytes=len(raw_bytes),
            sha256=sha256,
            lines=lines,
            encoding=encoding,
            snapshot_bytes=raw_bytes,
            mode=mode,
        ),
        "",
    )


def _classify_all(
    pending: Sequence[tuple[Path, Path, str, str, bool]],
) -> Iterable[tuple[SourceFile | None, str]]:
    """`_source_from_stat` for each entry, in order. Threads help: the time goes into opening files."""
    from concurrent.futures import ThreadPoolExecutor

    batch_size = 1024
    batches = [pending[start : start + batch_size] for start in range(0, len(pending), batch_size)]
    with ThreadPoolExecutor(max_workers=min(8, os.cpu_count() or 1)) as pool:
        for results in pool.map(lambda batch: [_source_from_stat(*item) for item in batch], batches):
            yield from results


def _source_from_stat(
    path: Path,
    rel_path: Path,
    category: str,
    encoding: str,
    force_format: bool,
) -> tuple[SourceFile | None, str]:
    """Classify a file from its size and a short sample, without keeping the body."""
    try:
        stat_result = path.stat()
    except OSError:
        return None, "read_error"
    format_policy = policy_for_path(path)
    binary = False
    if format_policy.content_kind != "binary":
        try:
            with path.open("rb") as source_stream:
                binary = b"\x00" in source_stream.read(4096)
        except OSError:
            return None, "read_error"
    if binary and not force_format:
        return None, "binary"
    if force_format and binary:
        encoding = "base64"
    size_bytes = stat_result.st_size
    if encoding == "base64":
        line_count = _base64_line_count(size_bytes)
    else:
        line_count = 0
    return (
        SourceFile(
            abs_path=path,
            rel_path=rel_path,
            category=category,
            line_count=line_count,
            size_bytes=size_bytes,
            sha256="",
            lines=[],
            encoding=encoding,
            snapshot_bytes=None,
            mode=stat_result.st_mode & 0o777,
        ),
        "",
    )


def _normalize_include_formats(values: Sequence[str]) -> set[str]:
    """Normalize user-supplied extensions to lowercase dotted suffixes."""
    normalized: set[str] = set()
    for value in values:
        extension = value.strip().lower()
        if extension.startswith("*."):
            extension = extension[1:]
        elif extension.startswith("*"):
            extension = extension[1:]
        if extension and not extension.startswith("."):
            extension = f".{extension}"
        if extension not in {"", "."}:
            normalized.add(extension)
    return normalized


class _Visited(NamedTuple):
    """What the scan knows of a folder when it enters it."""

    rules: tuple[list[str], FolderByFolderRules]
    ignored: str = ""  # why it is skipped, when it is entered only to reach a forced path in it
    force: str = ""  # see force_of
    junk: bool = False  # it is junk or lies in some


def scan_supported_files(
    root: Path,
    skip_secret_files: bool,
    force_ignored_paths: Sequence[str] = (),
    force_include_formats: Sequence[str] = (),
    exclude_formats: Sequence[str] = (),
    metadata_only: bool = False,
    read_mode: str | None = None,
    on_progress: Callable[[str], None] | None = None,
    prune_paths: Sequence[str] = (),
    only_paths: Sequence[str] | None = None,
) -> tuple[list[SourceFile], dict[str, int]]:
    """Scan supported files after applying authoritative format exclusions.

    prune_paths are root-relative POSIX paths (from split_walk_exclusions) that
    the walk never enters or opens; they win over force_ignored_paths.

    only_paths are root-relative POSIX paths (from resolve_scan_scope). When given,
    the walk enters only those paths and the folders leading to them, whose
    .gitignore rules still apply. None walks the whole root.

    read_mode:
      full — read every included file (default)
      metadata — keep bytes and counts, do not decode line lists
      graph — read graphable source text and only stat other files
      paths — stat and classify, do not keep file bodies
    """
    if read_mode is None:
        read_mode = "metadata" if metadata_only else "full"
    if read_mode not in {"full", "metadata", "graph", "paths"}:
        raise ValueError("read_mode must be full, metadata, graph, or paths")
    # The walk enters no links, so every path below the real root is already real.
    root = root.resolve()
    graphable_suffixes = _graphable_suffixes() if read_mode == "graph" else set()
    normalized_forced_paths = _normalize_selection_paths(force_ignored_paths, root)
    normalized_forced_formats = _normalize_include_formats(force_include_formats)
    normalized_excluded_formats = set(_normalize_exclude_formats(exclude_formats))
    pruned = {value.rstrip("/") for value in prune_paths if value.strip("/")}

    scope = None if only_paths is None else set(only_paths)
    scope_parents = {
        parent.as_posix() for value in scope or () for parent in PurePosixPath(value).parents
    }

    def in_scope(rel_path: Path) -> bool:
        return scope is None or any(
            item.as_posix() in scope for item in (rel_path, *rel_path.parents)
        )

    forced = set(normalized_forced_paths)
    forced_parents = {
        parent.as_posix() for value in forced for parent in PurePosixPath(value).parents
    }
    def force_of(rel_path: Path, junk: bool, around: _Visited) -> str:
        """How much of a path --force-ignored brings in: "" for nothing, "inside" for all but junk, "whole".

        A listed folder comes in without the junk in it. Junk that is listed itself comes in whole.
        """
        if rel_path.as_posix() in forced:
            return "whole" if junk or around.junk else "inside"
        return "" if junk and around.force == "inside" else around.force

    def never_forced(rel_path: Path) -> bool:
        return rel_path.name == ".git" or (
            skip_secret_files
            and path_matches_any_pattern(rel_path.as_posix(), DEFAULT_SECRET_PATTERNS)
        )

    discovered: list[SourceFile] = []
    skipped_reasons: dict[str, int] = defaultdict(int)
    pending: list[tuple[Path, Path, str, str, bool]] = []
    readings = letter_case_readings(root)
    above, prefix = _rules_above(root, readings)

    def with_rules_of(lines: list[str], folder: Path, own: list[str]):
        """The lines, for the folders below, and what to match with."""
        lines = [*lines, *_rebase_gitignore_lines(own, Path(prefix, folder))]
        return lines, FolderByFolderRules(lines, readings, prefix)

    start = with_rules_of(above, Path(), _read_ignore_lines(root))
    visited = {root: _Visited(start, force="inside" if "." in forced else "")}
    last_report = [0.0]

    def report(detail: str, force: bool = False) -> None:
        """Send a progress line at most ten times a second, so large scans stay live."""
        if not on_progress:
            return
        now = time.monotonic()
        if force or now - last_report[0] >= 0.1:
            last_report[0] = now
            on_progress(detail)

    folders_seen = 0
    files_seen = 0
    for dirpath, dirnames, filenames in os.walk(root, topdown=True):
        current_dir = Path(dirpath)
        current_rel = current_dir.relative_to(root)
        folders_seen += 1
        files_seen += len(filenames)
        report(
            f"Walking {folders_seen:,} folders · {files_seen:,} files seen · "
            f"{len(pending):,} supported · {current_rel.as_posix() or '.'}"
        )
        folder = visited.pop(current_dir)
        rules = folder.rules
        if current_rel.parts:
            own = _read_ignore_lines(current_dir, [*dirnames, *filenames])
            if own:
                rules = with_rules_of(rules[0], current_rel, own)
        gitignore_spec = rules[1]

        kept_dirs: list[str] = []
        for dirname in dirnames:
            rel_dir = current_rel / dirname
            if not in_scope(rel_dir) and rel_dir.as_posix() not in scope_parents:
                continue
            if rel_dir.as_posix() in pruned:
                skipped_reasons["excluded_path"] += 1
                continue
            _, reason = is_ignored(rel_dir, gitignore_spec, skip_secret_files, folder=True)
            junk = is_junk_folder(current_dir / dirname, filenames)
            reason = "default_excluded_dir" if junk else reason or folder.ignored
            force = force_of(rel_dir, junk, folder)
            on_the_way = force or rel_dir.as_posix() in forced_parents
            if reason and (not on_the_way or never_forced(rel_dir)):
                skipped_reasons[reason] += 1
            else:
                kept_dirs.append(dirname)
                visited[current_dir / dirname] = _Visited(rules, reason, force, junk or folder.junk)
        dirnames[:] = kept_dirs

        for filename in filenames:
            path = current_dir / filename
            rel_path = current_rel / filename
            if not in_scope(rel_path):
                continue
            if rel_path.as_posix() in pruned:
                skipped_reasons["excluded_path"] += 1
                continue
            if path.suffix.lower() in normalized_excluded_formats:
                skipped_reasons["excluded_format"] += 1
                continue
            _, reason = is_ignored(rel_path, gitignore_spec, skip_secret_files)
            reason = reason or folder.ignored
            if reason:
                junk = path_matches_any_pattern(filename, EXTRA_EXCLUDED_PATTERNS)
                if not force_of(rel_path, junk, folder) or never_forced(rel_path):
                    skipped_reasons[reason] += 1
                    continue
            category = detect_category(path)
            force_format = path.suffix.lower() in normalized_forced_formats
            if not category and not force_format:
                skipped_reasons["unsupported_type"] += 1
                continue
            # A link's name says nothing about its target, which may be private or outside the project.
            # A target inside the project is scanned under its own path and rules.
            if path.is_symlink():
                skipped_reasons["symbolic_link"] += 1
                continue
            # Opening a named pipe waits for a writer, so only regular files are read.
            if not path.is_file() and path.exists():
                skipped_reasons["special_file"] += 1
                continue
            if not category:
                category = "config_docs"
            encoding = policy_for_path(path).scanner_encoding
            pending.append((path, rel_path, category, encoding, force_format))
            report(
                f"Walking {folders_seen:,} folders · {files_seen:,} files seen · "
                f"{len(pending):,} supported · {rel_path.as_posix()}"
            )

    body_indexes = [
        index
        for index, (path, _rel_path, _category, _encoding, _force_format) in enumerate(pending)
        if read_mode in {"full", "metadata"}
        or (read_mode == "graph" and path.suffix.lower() in graphable_suffixes)
    ]
    snapshots: dict[int, tuple[int, bytes, str] | None] = {}
    if body_indexes:
        count = len(body_indexes)
        report(f"Reading 0/{count:,} {'file' if count == 1 else 'files'}", force=True)
        batch_size = 256
        for start in range(0, count, batch_size):
            batch = body_indexes[start : start + batch_size]
            loaded = load_snapshots([pending[index][0] for index in batch])
            snapshots.update(zip(batch, loaded))
            done = start + len(batch)
            report(
                f"Reading {done:,}/{count:,} files · {pending[batch[-1]][1].as_posix()}",
                force=done == count,
            )

    others = [item for index, item in enumerate(pending) if index not in snapshots]
    classified = _classify_all(others)
    total_pending = len(pending)
    for index, (path, rel_path, category, encoding, force_format) in enumerate(pending):
        report(f"Cataloguing {index + 1:,}/{total_pending:,} files · {rel_path.as_posix()}")
        if index in snapshots:
            source, reason = _source_from_snapshot(
                path,
                rel_path,
                category,
                encoding,
                force_format,
                snapshots[index],
                keep_lines=read_mode in {"full", "graph"},
            )
        else:
            source, reason = next(classified)
        if source is None:
            skipped_reasons[reason] += 1
            continue
        discovered.append(source)
    discovered.sort(key=lambda item: item.rel_path.as_posix())
    if on_progress:
        count = len(discovered)
        on_progress(f"Catalogued {count:,} supported {'file' if count == 1 else 'files'}")
    return discovered, dict(sorted(skipped_reasons.items()))


# ---------------------------------------------------------------------------
# Selection helpers
# ---------------------------------------------------------------------------


def summarize_by_category(files: Sequence[SourceFile]) -> dict[str, dict[str, int]]:
    """Summarize files by category."""
    summary: dict[str, dict[str, int]] = defaultdict(lambda: {"files": 0, "lines": 0, "bytes": 0})
    for item in files:
        summary[item.category]["files"] += 1
        summary[item.category]["lines"] += item.line_count
        summary[item.category]["bytes"] += item.size_bytes
    return dict(summary)


def summarize_top_folders(
    files: Sequence[SourceFile], max_depth: int = 2
) -> dict[str, dict[str, int]]:
    """Summarize files by top-level folders."""
    summary: dict[str, dict[str, int]] = defaultdict(lambda: {"files": 0, "lines": 0})
    for item in files:
        parts = item.rel_path.parts[:max_depth]
        folder = "/".join(parts[:-1]) if len(parts) > 1 else "."
        summary[folder]["files"] += 1
        summary[folder]["lines"] += item.line_count
    return dict(sorted(summary.items(), key=lambda pair: (-pair[1]["files"], pair[0])))


def normalize_categories(values: Sequence[str]) -> list[str]:
    """Normalize category names using aliases."""
    normalized: list[str] = []
    for value in values:
        key = value.strip().lower()
        if not key:
            continue
        mapped = CATEGORY_ALIASES.get(key, key)
        if mapped in CATEGORY_DESCRIPTIONS and mapped not in normalized:
            normalized.append(mapped)
    return normalized


def parse_csv_input(raw: str) -> list[str]:
    """Parse comma-separated input into a list of strings."""
    return [token.strip() for token in raw.split(",") if token.strip()]


def _resolve_selection_token(
    token: str, all_path_strs: set[str], all_names: set[str], root: Path
) -> list[str]:
    """Resolve one selection token without broad substring matching."""
    candidate = token.strip()
    if not candidate:
        return []
    if Path(candidate).is_absolute():
        try:
            candidate = Path(candidate).resolve().relative_to(root).as_posix()
        except ValueError:
            return []
    if candidate in all_path_strs:
        return [candidate]
    if candidate in all_names:
        return sorted(
            path for path in all_path_strs if path == candidate or path.endswith("/" + candidate)
        )
    suffix_matches = sorted(path for path in all_path_strs if path.endswith("/" + candidate))
    if suffix_matches:
        return suffix_matches
    if candidate.startswith(".") and "/" not in candidate:
        extension_matches = sorted(path for path in all_path_strs if Path(path).suffix == candidate)
        if extension_matches:
            return extension_matches
    if "/" not in candidate and " " not in candidate:
        stem_matches = sorted(path for path in all_path_strs if Path(path).stem == candidate)
        if stem_matches:
            return stem_matches
    directory_prefix = candidate.rstrip("/") + "/"
    return sorted(path for path in all_path_strs if path.startswith(directory_prefix))


def parse_intelligent_input(raw: str, files: Sequence[SourceFile], root: Path) -> list[str]:
    """Parse line-, comma-, semicolon-, or legacy space-separated path input."""
    if not raw.strip():
        return []

    all_path_strs = {f.rel_path.as_posix() for f in files}
    all_names = {f.rel_path.name for f in files}
    found_paths: list[str] = []

    def add_matches(token: str) -> bool:
        matches = _resolve_selection_token(token, all_path_strs, all_names, root)
        for match in matches:
            if match not in found_paths:
                found_paths.append(match)
        return bool(matches)

    def add_segment(segment: str) -> None:
        candidate = segment.strip()
        if not candidate or add_matches(candidate):
            return

        # A quoted --paths value can contain several space-separated paths,
        # while an individual path may itself contain spaces. Find a complete
        # partition and prefer the longest resolvable path at each position.
        words = candidate.split()
        memo: dict[int, list[list[str]] | None] = {}

        def partition(start: int) -> list[list[str]] | None:
            if start == len(words):
                return []
            if start in memo:
                return memo[start]
            for end in range(len(words), start, -1):
                matches = _resolve_selection_token(
                    " ".join(words[start:end]), all_path_strs, all_names, root
                )
                if not matches:
                    continue
                remainder = partition(end)
                if remainder is not None:
                    memo[start] = [matches] + remainder
                    return memo[start]
            memo[start] = None
            return None

        resolved_groups = partition(0)
        if resolved_groups is None:
            return
        for matches in resolved_groups:
            for match in matches:
                if match not in found_paths:
                    found_paths.append(match)

    for raw_line in raw.splitlines():
        for segment in re.split(r"[,;]+", raw_line):
            add_segment(segment)

    return found_paths


# ---------------------------------------------------------------------------
# Non-interactive selection
# ---------------------------------------------------------------------------


def filter_files_by_paths(
    files: Sequence[SourceFile],
    root: Path,
    raw_paths: Sequence[str],
) -> tuple[list[SourceFile], list[str], list[str]]:
    """Filter files by path patterns."""
    normalized_paths = _normalize_selection_paths(raw_paths, root)
    if not normalized_paths:
        return list(files), [], []

    matched: list[SourceFile] = []
    matched_ids: set = set()
    missing_inputs: list[str] = []
    # Compute each path string once; membership uses object identity, so the work stays
    # linear in the number of files instead of quadratic in the number of matches.
    rel_texts = [(item, item.rel_path.as_posix()) for item in files]

    def add_matches(items: Sequence[SourceFile]) -> None:
        for item in items:
            if id(item) not in matched_ids:
                matched_ids.add(id(item))
                matched.append(item)

    absolute_candidates = {
        Path(normalized) for normalized in normalized_paths if Path(normalized).is_absolute()
    }
    absolute_candidate_text = {str(candidate) for candidate in absolute_candidates}
    resolved_files: dict[Path, list[SourceFile]] = defaultdict(list)
    if absolute_candidates:
        # Resolve each source once. Resolving inside the per-input scan multiplies
        # filesystem work by the number of requested paths.
        for item in files:
            resolved_files[item.abs_path].append(item)

    for raw_input, normalized in zip(raw_paths, normalized_paths):
        raw_candidate = Path(raw_input).expanduser()
        raw_name = raw_candidate.name
        looks_like_file_name_only = (
            not raw_candidate.is_absolute() and "/" not in raw_input and "\\" not in raw_input
        )

        prefix = normalized.rstrip("/") + "/"
        exact_matches = [
            item
            for item, rel in rel_texts
            if normalized in (rel, ".") or rel.startswith(prefix)
        ]
        if normalized in absolute_candidate_text:
            exact_ids = {id(item) for item in exact_matches}
            exact_matches.extend(
                item
                for item in resolved_files.get(Path(normalized), [])
                if id(item) not in exact_ids
            )

        if exact_matches:
            add_matches(exact_matches)
            continue

        if looks_like_file_name_only:
            basename_matches = [item for item in files if item.rel_path.name == raw_name]
            if basename_matches:
                add_matches(basename_matches)
                continue

        missing_inputs.append(raw_input)

    rel_by_id = {id(item): rel for item, rel in rel_texts}
    matched.sort(key=lambda item: rel_by_id.get(id(item)) or item.rel_path.as_posix())
    return matched, normalized_paths, missing_inputs


def expand_explicit_path_inputs(raw_paths: Sequence[str], root: Path) -> list[str]:
    """Split combined CLI path values using paths that actually exist on disk.

    Line breaks, commas and semicolons always separate paths. Spaces separate
    them too, except inside the longest run of words that names an existing
    path, so paths containing spaces stay whole and a missing word never
    swallows its neighbours. The IDE engines implement the same rule
    (ide/testdata/path-input-cases.json).
    """
    expanded: list[str] = []

    def add(candidate: str) -> None:
        value = candidate.strip()
        if value and value not in expanded:
            expanded.append(value)

    def exists(candidate: str) -> bool:
        path = Path(candidate).expanduser()
        return (path if path.is_absolute() else root / path).exists()

    def split_segment(segment: str) -> None:
        words = segment.split()
        start = 0
        while start < len(words):
            # Longest run of words that names an existing path; otherwise one word.
            end = next(
                (
                    stop
                    for stop in range(len(words), start + 1, -1)
                    if exists(" ".join(words[start:stop]))
                ),
                start + 1,
            )
            add(" ".join(words[start:end]))
            start = end

    for raw in raw_paths:
        for line in raw.splitlines():
            for segment in re.split(r"[,;]+", line):
                split_segment(segment)
    return expanded


def split_walk_exclusions(raw_paths: Sequence[str], root: Path) -> tuple[list[str], list[str]]:
    """Split --exclude-paths into paths the scan can skip outright and the rest.

    An input that names an existing file or folder inside root is returned as a
    root-relative POSIX path, so the walk never enters or reads it. Every other
    input (a bare file name, a missing path, a path outside root) is returned
    unchanged for exclude_files to match against the scanned set, as before.
    """
    resolved_root = root.resolve()
    pruned: list[str] = []
    leftover: list[str] = []
    for raw in expand_explicit_path_inputs(raw_paths, root):
        candidate = Path(raw).expanduser()
        target = candidate if candidate.is_absolute() else root / candidate
        rel_text = ""
        if "/" in raw or "\\" in raw or candidate.is_absolute() or target.is_dir():
            try:
                rel = target.resolve().relative_to(resolved_root)
                rel_text = rel.as_posix() if target.exists() and rel.parts else ""
            except (OSError, ValueError):
                rel_text = ""
        if rel_text and not target.is_symlink():
            if rel_text not in pruned:
                pruned.append(rel_text)
        elif raw not in leftover:
            leftover.append(raw)
    return pruned, leftover


def resolve_scan_scope(raw_paths: Sequence[str], root: Path) -> list[str]:
    """Return the root-relative paths a --paths scan may enter.

    Inputs that are missing or outside root add nothing: they never widen the
    scan, and are reported by name after it.
    """
    scope: list[str] = []
    for raw in expand_explicit_path_inputs(raw_paths, root):
        candidate = Path(raw).expanduser()
        if not candidate.is_absolute():
            targets = [Path(os.path.normpath(root / candidate))]
        else:
            # A symlink is found at its own place as well as at its target.
            targets = [Path(os.path.normpath(candidate)), candidate.resolve()]
        for target in targets:
            if target.is_relative_to(root) and target.exists():
                rel = target.relative_to(root).as_posix()
                if rel not in scope:
                    scope.append(rel)
    return scope


def merge_excluded_paths(pruned: Sequence[str], matched: Sequence[str]) -> list[str]:
    """Combine walk-time and post-selection exclusions for the manifest, without repeats."""
    merged: list[str] = []
    for value in [*pruned, *matched]:
        if value not in merged:
            merged.append(value)
    return merged


def _normalize_selection_paths(raw_paths: Sequence[str], root: Path) -> list[str]:
    """Normalize path selections."""
    normalized: list[str] = []
    for raw in raw_paths:
        value = raw.strip()
        if not value:
            continue
        candidate = Path(value).expanduser()
        if candidate.is_absolute():
            try:
                rel = candidate.resolve().relative_to(root)
                value = rel.as_posix()
            except Exception:
                value = candidate.resolve().as_posix()
        else:
            value = posixpath.normpath(value)
        if value not in normalized:
            normalized.append(value)
    return normalized


def _normalize_exclude_formats(raw_formats: Sequence[str]) -> list[str]:
    """Normalize extension exclusions from repeated, comma, or newline-separated values."""
    normalized: list[str] = []
    for raw in raw_formats:
        for token in re.split(r"[,;\s]+", raw):
            value = token.strip().lower()
            if not value:
                continue
            if value.startswith("*."):
                value = value[1:]
            elif not value.startswith("."):
                value = "." + value
            if value not in normalized:
                normalized.append(value)
    return normalized


def exclude_files(
    files: Sequence[SourceFile],
    root: Path,
    raw_paths: Sequence[str] = (),
    raw_formats: Sequence[str] = (),
) -> tuple[list[SourceFile], list[str], list[str]]:
    """Remove path and extension matches from the final set selected for bundling."""
    path_inputs: list[str] = []
    if raw_paths:
        parsed = parse_intelligent_input("\n".join(raw_paths), files, root)
        path_inputs = parsed or list(raw_paths)
    if path_inputs:
        excluded_by_path, normalized_paths, _ = filter_files_by_paths(files, root, path_inputs)
    else:
        excluded_by_path, normalized_paths = [], []
    excluded_path_set = {item.rel_path.as_posix() for item in excluded_by_path}
    normalized_formats = _normalize_exclude_formats(raw_formats)
    kept = [
        item
        for item in files
        if item.rel_path.as_posix() not in excluded_path_set
        and item.rel_path.suffix.lower() not in normalized_formats
    ]
    kept.sort(key=lambda item: item.rel_path.as_posix())
    return kept, normalized_paths, normalized_formats


def _searchable_text(item: SourceFile) -> str:
    """Return text for keyword search without forcing every scan to keep lines."""
    if item.lines:
        return "\n".join(item.lines)
    if not item.snapshot_bytes or item.encoding == "base64":
        return ""
    return "\n".join(text_lines_from_bytes(item.snapshot_bytes))


def filter_files_by_keywords(
    files: Sequence[SourceFile], keywords: Sequence[str]
) -> tuple[list[SourceFile], list[str]]:
    """Filter files by keywords found in their content."""
    matched: list[SourceFile] = []
    matched_keywords: list[str] = []
    keywords_lower = [k.lower() for k in keywords]

    for item in files:
        content_lower = _searchable_text(item).lower()
        found_keywords = [kw for kw in keywords_lower if kw in content_lower]
        if found_keywords:
            matched.append(item)
            for kw in found_keywords:
                if kw not in matched_keywords:
                    matched_keywords.append(kw)

    matched.sort(key=lambda item: item.rel_path.as_posix())
    return matched, sorted(matched_keywords)


def non_interactive_select_files(
    all_files: Sequence[SourceFile],
    categories: Sequence[str],
    path_prefixes: Sequence[str],
    root: Path,
) -> tuple[list[SourceFile], dict[str, object]]:
    """Select files non-interactively based on categories and paths."""
    selected = list(all_files)
    if categories:
        normalized_categories = normalize_categories(categories)
        invalid = [
            item
            for item in categories
            if CATEGORY_ALIASES.get(item.strip().lower(), item.strip().lower())
            not in CATEGORY_DESCRIPTIONS
        ]
        if invalid:
            raise ValueError(f"Unsupported categories requested: {', '.join(invalid)}")
        selected = [item for item in selected if item.category in normalized_categories]
        categories = normalized_categories
    else:
        categories = []
    missing_paths: list[str] = []
    normalized_paths: list[str] = []
    if path_prefixes:
        selected, normalized_paths, missing_paths = filter_files_by_paths(
            selected, root, path_prefixes
        )
    selected.sort(key=lambda item: item.rel_path.as_posix())
    return selected, {
        "selection_mode": "non_interactive",
        "selected_categories": list(categories),
        "selected_paths": normalized_paths,
        "name_filters": [],
        "missing_paths": missing_paths,
    }
