"""
Data models for build_ai_context package.
"""

from __future__ import annotations

from dataclasses import dataclass, field
from pathlib import Path

from build_ai_context.constants import DEFAULT_MAX_LINES, LARGE_FILE_SKIP_LINES


@dataclass(frozen=True)
class SourceFile:
    """Represents a discovered source file with its metadata."""

    abs_path: Path
    rel_path: Path
    category: str
    line_count: int
    size_bytes: int
    sha256: str
    lines: list[str] = field(repr=False)
    encoding: str = "text"
    snapshot_bytes: bytes | None = field(default=None, repr=False)
    mode: int | None = None


@dataclass(frozen=True)
class FileChunk:
    """Represents a chunk of a file, used when splitting large files."""

    rel_path: Path
    category: str
    chunk_index: int
    chunk_count: int
    start_line: int
    end_line: int
    total_file_lines: int
    lines: list[str] = field(repr=False)
    encoding: str = "text"

    @property
    def line_count(self) -> int:
        """Return the number of lines in this chunk."""
        return len(self.lines)


@dataclass
class ExportConfig:
    """Configuration for the export process."""

    project_root: Path
    max_lines: int = DEFAULT_MAX_LINES
    max_file_lines: int = LARGE_FILE_SKIP_LINES
    output_dir: Path | None = None
    include_secret_files: bool = False
    categories: list[str] = field(default_factory=list)
    paths: list[str] = field(default_factory=list)
    name_filters: list[str] = field(default_factory=list)
    interactive: bool = True
    fancy_ui: bool = False
    project_overview: bool = False


@dataclass
class ExportResult:
    """Result of an export operation."""

    output_dir: Path
    manifest_path: Path
    overview_path: Path | None
    bundles_created: int
    files_exported: int
    skipped_items: list[dict] = field(default_factory=list)
    missing_paths: list[str] = field(default_factory=list)
    filetree_path: Path | None = None
