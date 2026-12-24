"""
Filetree generation for build_ai_context.
"""

from __future__ import annotations

from collections import defaultdict
from pathlib import Path
from typing import Dict, List, Optional, Sequence, Tuple

from build_ai_context import sizecap

from build_ai_context.constants import (
    DEFAULT_OUTPUT_DIR,
    GENERATED_FILES_DIR,
    generate_timestamp,
)
from build_ai_context.models import SourceFile


def sanitize_output_dir_name(root: Path) -> str:
    """Generate a sanitized output directory name with timestamp."""
    timestamp = generate_timestamp()
    project_name = root.name.replace(" ", "_") or "project"
    return f"{DEFAULT_OUTPUT_DIR}_{project_name}_{timestamp}"


def _filetree_layout(files: Sequence[SourceFile], root: Path):
    paths = sorted(f.rel_path.as_posix() for f in files)
    type_counts: Dict[str, int] = defaultdict(int)
    for source in files:
        type_counts[source.category] += 1
    root_path = root.name.replace(" ", "_") or "project"
    header = [f"root: {root_path}", f"file_count: {len(paths)}"]
    types = [f"{category}: {count}" for category, count in sorted(type_counts.items())]
    return header, [("paths:", [f"{path}," for path in paths]), ("types:", types)]


def generate_filetree(files: Sequence[SourceFile], root: Path) -> str:
    """Generate a path-list filetree that AI agents can parse."""
    header, sections = _filetree_layout(files, root)
    return sizecap.render_unsplit(header, sections)


def generate_filetree_parts(
    files: Sequence[SourceFile], root: Path, max_bytes: Optional[int] = None
) -> List[str]:
    """Generate the filetree as one string, or as parts that each fit the size cap."""
    header, sections = _filetree_layout(files, root)
    return sizecap.split_text(header, sections, max_bytes=max_bytes)


def filetree_block(content: str) -> str:
    """The filetree as the first text bundle embeds it."""
    rule = "=" * 60
    return (
        f"{rule}\n===== FILETREE: Project Structure =====\n{rule}\n"
        f"{content}\n{rule}\n===== END FILETREE =====\n{rule}\n"
    )


def embedded_bytes(content: str) -> int:
    """Bytes the filetree takes in the first text bundle."""
    return len(filetree_block(content).encode("utf-8", "replace")) if content else 0


def filetree_for_text(
    files: Sequence[SourceFile], root: Path, max_bytes: Optional[int] = None
) -> Tuple[str, List[str]]:
    """The filetree to embed in the first text bundle, or the parts to write beside the bundles.

    Only a filetree too large for one bundle is written as separate parts; one of the two is empty.
    """
    content = generate_filetree(files, root)
    if max_bytes is None or embedded_bytes(content) <= max_bytes:
        return content, []
    return "", generate_filetree_parts(files, root, max_bytes=max_bytes)


def generated_files_dir(root: Path, export_name: str = "") -> Path:
    """Create the repository-local generated-files directory; return it, or an export folder in it.

    A checkout can carry links with the names used here, so none is written through.
    """
    output = root / GENERATED_FILES_DIR
    if output.is_symlink():
        raise ValueError(f"{output} is a link. Remove it, or choose a folder with --output-dir.")
    output.mkdir(parents=True, exist_ok=True)
    if not export_name:
        return output
    export = output / export_name
    if export.is_symlink() or (export.is_dir() and any(p.is_symlink() for p in export.iterdir())):
        raise ValueError(f"{export} is a link or holds links. Remove it and try again.")
    return export


def update_gitignore(root: Path, _generated_name: str = "") -> None:
    """Consolidate legacy generated-output ignores into one .gen_files rule."""
    gitignore_path = root / ".gitignore"
    if gitignore_path.is_symlink() or not gitignore_path.is_file():
        return  # never write through a link: its target may be outside the project

    legacy_patterns = {
        "exported_sources**",
        "exported_sources*",
        "exported_sources*/",
        "*_file_tree_*.txt",
        "*_code_graph_*.txt",
        "*_code_graph_*.json",
        ".gapply-logs",
        ".gapply-logs*",
        "git_commit_exports",
        "git_commit_exports/",
    }
    original = gitignore_path.read_text(encoding="utf-8")
    lines = [line for line in original.splitlines() if line.strip() not in legacy_patterns]
    generated_pattern = f"{GENERATED_FILES_DIR}/**"
    if generated_pattern not in {line.strip() for line in lines}:
        if lines and lines[-1].strip():
            lines.append("")
        lines.extend(
            [
                "# Generated files created by build",
                generated_pattern,
            ]
        )
    updated = "\n".join(lines) + "\n"
    if updated != original:
        with gitignore_path.open("w", encoding="utf-8", newline="\n") as fh:
            fh.write(updated)
