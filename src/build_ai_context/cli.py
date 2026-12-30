"""
Command-line interface for build_ai_context package.
"""

from __future__ import annotations

import argparse
import json
import re
import subprocess
import sys
from pathlib import Path

from build_ai_context import filetree as filetree_module
from build_ai_context import graph as graph_module
from build_ai_context import sizecap
from build_ai_context.writing import write_parts_prompt
from build_ai_context import __version__
from build_ai_context.changed import (
    DIFF_NAME,
    diff_text,
    find_changes,
    select_changed,
    task_with_changes,
)
from build_ai_context.cli_progress import ExportProgress
from build_ai_context.cli_ui import (
    interactive_select_files,
    render_category_table,
    render_folder_table,
    select_oversized_files_for_inclusion,
)
from build_ai_context.constants import (
    DEFAULT_MAX_LINES,
    LARGE_FILE_SKIP_LINES,
    extract_timestamp_from_dir_name,
    generate_timestamp,
)
from build_ai_context.exporter import CodeExporter
from build_ai_context.planning import build_export_plan
from build_ai_context.restore import RestoreError, restore_export
from build_ai_context.scanner import (
    expand_explicit_path_inputs,
    merge_excluded_paths,
    resolve_scan_scope,
    split_walk_exclusions,
)


class ExportAllAction(argparse.Action):
    """Enable non-interactive export while retaining an explicit all-files intent."""

    def __call__(self, parser, namespace, values, option_string=None):
        del parser, values, option_string
        setattr(namespace, self.dest, True)
        setattr(namespace, "non_interactive", True)


class ExportPathsAction(argparse.Action):
    """Export the listed paths directly: naming them is already the selection."""

    def __call__(self, parser, namespace, values, option_string=None):
        del parser, option_string
        setattr(namespace, self.dest, values)
        if values:
            setattr(namespace, "non_interactive", True)
from build_ai_context.update_source_file_headers import DEFAULT_EXCLUDES, walk_and_update


class SplitListAction(argparse.Action):
    """Take values separated by spaces, commas or both.

    A keyword keeps the spaces it is quoted with, and "\\," in it is a comma.
    """

    def __call__(self, parser, namespace, values, option_string=None):
        del parser, option_string
        separator = "," if self.dest == "keywords" else r"[,;\s]"
        parts = [p for v in values for p in re.split(separator, v.replace("\\,", "\0"))]
        found = [part.replace("\0", ",").strip() for part in parts if part.strip()]
        if values and not found:
            raise argparse.ArgumentError(self, "no value given")
        setattr(namespace, self.dest, found)


def report_unmatched_paths(
    exporter, all_files, root: Path, args, selection_metadata, pruned_paths=()
) -> None:
    """Warn about --paths entries that matched no scanned file and record them in the manifest.

    A path inside an --exclude-paths folder was skipped on purpose, so it is not reported.
    """
    if not args.paths:
        return
    _, _, unmatched = exporter.filter_files_by_paths(
        all_files, root, expand_explicit_path_inputs(args.paths, root)
    )

    def excluded(item: str) -> bool:
        rel = exporter._normalize_selection_paths([item], root)
        return bool(rel) and any(
            rel[0] == pruned or rel[0].startswith(pruned + "/") for pruned in pruned_paths
        )

    unmatched = [item for item in unmatched if not excluded(item)]
    if not unmatched:
        return
    missing = list(selection_metadata.get("missing_paths") or [])
    missing.extend(item for item in unmatched if item not in missing)
    selection_metadata["missing_paths"] = missing
    hint = "" if getattr(args, "force_ignored", False) else " Git-ignored folders need --force-ignored."
    exporter.print_warning(
        f"{len(unmatched)} {'path' if len(unmatched) == 1 else 'paths'} matched no files: "
        f"{', '.join(unmatched)}.{hint}"
    )

def build_parser() -> argparse.ArgumentParser:
    """Build the argument parser."""
    parser = argparse.ArgumentParser(
        prog="build-ai-context",
        description="Export supported source files into AI-friendly text bundles with a manifest. "
        "Use 'baic' as a short alias for 'build-ai-context'.",
    )
    parser.add_argument(
        "project_root",
        nargs="?",
        default=".",
        help="Project root to scan. Defaults to the current working directory.",
    )
    parser.add_argument(
        "--restore",
        nargs="?",
        const=".",
        metavar="EXPORT_PATH",
        help=(
            "Restore exact files from a tar-gz BAIC export directory or manifest. "
            "When EXPORT_PATH is omitted, read the export from the current directory. "
            "By default, create PROJECT_NAME in the current directory."
        ),
    )
    parser.add_argument(
        "--restore-output",
        metavar="DIR",
        help=(
            "Destination directory for --restore. Defaults to PROJECT_NAME under the "
            "current working directory."
        ),
    )
    parser.add_argument(
        "--restore-force",
        action="store_true",
        help=(
            "Replace an existing restore destination. Requires --restore and never "
            "modifies the export source directory."
        ),
    )
    # Bundle packing size is fixed at DEFAULT_MAX_LINES (8000). Only the per-source
    # file inclusion threshold is CLI-overridable.
    parser.add_argument(
        "--max-file-lines",
        type=int,
        default=LARGE_FILE_SKIP_LINES,
        metavar="N",
        help=(
            f"Skip individual repo source files with >= N lines when bundling "
            f"(default: {LARGE_FILE_SKIP_LINES}). Use 0 to include any size "
            f"(large files are still split across fixed {DEFAULT_MAX_LINES}-line bundles)."
        ),
    )
    parser.add_argument(
        "--force-ignored",
        action="store_true",
        help=(
            "Include supported files under explicit --paths even when those paths "
            "are excluded by .gitignore or generated-file/default exclusion rules. "
            "Dependency and build folders inside them, such as node_modules, need to be "
            "listed themselves. Secret-like files still require --include-secret-files."
        ),
    )
    parser.add_argument(
        "--force-include-formats",
        action=SplitListAction,
        nargs="+",
        default=[],
        metavar="EXT",
        help=(
            "Include otherwise unsupported file extensions with --transport tar-gz. "
            "Values may be written as rs, .rs, or *.rs, separated by spaces or commas. Binary files are preserved "
            "byte-for-byte in the compressed payload."
        ),
    )
    parser.add_argument(
        "--force-bundle",
        action="store_true",
        help=(
            "Bundle selected files regardless of --max-file-lines. Oversized JSON "
            "is sampled in memory when possible; source files are never modified."
        ),
    )
    parser.add_argument(
        "--transport",
        choices=["tar-gz", "text"],
        default="tar-gz",
        help=(
            "Context transport (default: tar-gz). text creates readable framed bundles; "
            "tar-gz creates one Base64 text payload containing a deterministic tar.gz archive."
        ),
    )
    split_group = parser.add_mutually_exclusive_group()
    # Accepted for scripts written before splitting became the default.
    split_group.add_argument("--split", action="store_true", help=argparse.SUPPRESS)
    split_group.add_argument(
        "--no-split",
        action="store_true",
        help=(
            "Write each output as a single file, whatever its size. Without it, no generated "
            "file is over 19.9 MB: a larger tar-gz payload, filetree or code graph is written "
            "as numbered parts, and text bundles are closed before the limit."
        ),
    )
    parser.add_argument(
        "--no-ids",
        action="store_true",
        help=(
            "Leave the UI identifiers out of the code graph. The Rust engine lists where each "
            "Android, iOS, web and Flutter identifier is declared and used; the Python engine "
            "has no such section."
        ),
    )
    parser.add_argument(
        "--binary-policy",
        choices=["include", "skip", "compressed-only"],
        default="include",
        help=(
            "Binary-source policy (default: include). include Base64-wraps binary "
            "formats in text transport; skip excludes them; compressed-only includes "
            "them only with --transport tar-gz."
        ),
    )
    parser.add_argument(
        "--output-dir",
        default=None,
        help="Optional output directory. Defaults to .gen_files/exported_sources_{project}_{timestamp}.",
    )
    parser.add_argument(
        "--non-interactive",
        action="store_true",
        help="Run without prompts. Optionally combine with --categories and/or --paths.",
    )
    parser.add_argument(
        "--all",
        dest="select_all",
        action=ExportAllAction,
        nargs=0,
        default=False,
        help=(
            "Export all normally discoverable supported files without prompts. Explicit "
            "--paths are additive; with --force-ignored, only ignored files under those "
            "paths are additionally included."
        ),
    )
    parser.add_argument(
        "--categories",
        action=SplitListAction,
        nargs="*",
        default=[],
        help="Categories to include in non-interactive mode, separated by spaces or commas. "
        "Example: --categories python typescript web_ui",
    )
    parser.add_argument(
        "--paths",
        action=ExportPathsAction,
        nargs="*",
        default=[],
        help="Relative paths, absolute paths, or filenames to export without prompts, separated by "
        "spaces or commas. "
        "Only these paths are scanned, unless --all is also given.",
    )
    parser.add_argument(
        "--changed",
        nargs="?",
        const="",
        default=None,
        metavar="BRANCH",
        help="Export the files that differ from BRANCH (default: the main branch), "
        "uncommitted ones too, with the project files they import and the diff.",
    )
    parser.add_argument(
        "--keywords",
        action=SplitListAction,
        nargs="*",
        default=[],
        help="Keywords to search in file content (non-interactive mode), separated by spaces or "
        "commas. Quote a keyword with spaces, and write \\, for a comma in one.",
    )
    parser.add_argument(
        "--exclude-paths",
        nargs="*",
        default=[],
        help="Files or folders to skip, separated by spaces or commas: existing ones are never "
        "scanned or read.",
    )
    parser.add_argument(
        "--exclude-formats",
        nargs="*",
        default=[],
        help="File extensions to remove from the final selected set, such as .json .md, "
        "separated by spaces or commas.",
    )
    task_group = parser.add_mutually_exclusive_group()
    task_group.add_argument(
        "--task",
        default=None,
        help="Replace the Task placeholder in the generated transport-specific prompt.",
    )
    task_group.add_argument(
        "--task-clipboard",
        "--tc",
        action="store_true",
        help="Read the Task Contract from the macOS clipboard using pbpaste.",
    )
    parser.add_argument(
        "--include-secret-files",
        action="store_true",
        help="Include text files that look like secrets: .env files, *.pem, *.key, id_rsa and "
        "Firebase configs. Certificates and keystores also need their extension in --force-include-formats.",
    )
    parser.add_argument(
        "--fancy-ui",
        action="store_true",
        help="Use checkbox-style interactive selection with questionary.",
    )
    parser.add_argument(
        "--project-overview",
        action="store_true",
        help="Generate PROJECT_OVERVIEW.txt alongside the manifest and bundles.",
    )
    parser.add_argument(
        "--tree",
        action="store_true",
        help="Generate only a filetree in the current directory and exit.",
    )
    parser.add_argument(
        "--graph",
        action="store_true",
        help="Generate only a code graph (catalog + imports) and exit. "
        "Combine with --tree to write both artifacts.",
    )
    parser.add_argument(
        "--format",
        dest="output_format",
        choices=["txt", "json"],
        default="txt",
        help="Graph output format (default: txt). Used with --graph.",
    )
    parser.add_argument(
        "--redact",
        action="store_true",
        default=False,
        help="Redact secrets and tokens from the output (default: disabled).",
    )
    parser.add_argument(
        "--debug-catalog",
        choices=["json"],
        default=None,
        help=argparse.SUPPRESS,
    )
    parser.add_argument(
        "--update-headers",
        action="store_true",
        help="Run the update-source-file-headers script to tag all project files with metadata headers.",
    )
    parser.add_argument(
        "--version",
        action="version",
        version=f"%(prog)s {__version__}",
    )
    return parser


def resolve_task_content(args) -> str | None:
    """Return task text from --task or the macOS clipboard."""
    if not getattr(args, "task_clipboard", False):
        return getattr(args, "task", None)
    try:
        completed = subprocess.run(["pbpaste"], check=True, capture_output=True, text=True)
    except FileNotFoundError as exc:
        raise ValueError("--task-clipboard/--tc requires the macOS pbpaste command") from exc
    except subprocess.CalledProcessError as exc:
        raise ValueError("Unable to read task content from the macOS clipboard") from exc
    if not completed.stdout:
        raise ValueError("The macOS clipboard does not contain task text")
    return completed.stdout


def check_changed(parser, args) -> None:
    """`--changed` is a selection of its own and asks nothing."""
    if args.changed is not None:
        if args.select_all or args.paths or args.categories or args.keywords or args.tree or args.graph:
            parser.error("--changed picks the files itself: use it without another selection, --tree or --graph")
        args.non_interactive = True


def main() -> int:
    """Main entry point for the CLI."""
    parser = build_parser()
    args = parser.parse_args()

    if args.restore:
        try:
            destination, restored_count = restore_export(
                Path(args.restore),
                Path(args.restore_output) if args.restore_output else None,
                force=args.restore_force,
            )
        except RestoreError as error:
            parser.error(str(error))
        print(f"Restore complete: {restored_count} file(s) written to {destination}")
        return 0

    if args.restore_output or args.restore_force:
        parser.error("--restore-output and --restore-force require --restore")

    check_changed(parser, args)

    # Handle --update-headers
    if args.update_headers:
        return run_update_headers(args)

    if args.tree or args.graph:
        return run_quick_artifacts(args)

    result, _, _ = run_exporter(args, None)
    return result


def run_update_headers(args) -> int:
    """Run the update-source-file-headers script."""
    root = Path(args.project_root).expanduser().resolve()
    if not root.exists():
        print(f"Error: Project root does not exist: {root}", file=sys.stderr)
        return 1
    if not root.is_dir():
        print(f"Error: Project root is not a directory: {root}", file=sys.stderr)
        return 1
    return walk_and_update(root, set(DEFAULT_EXCLUDES), False)


def run_tree_only(args) -> int:
    """Generate only a filetree. Kept as an alias of run_quick_artifacts."""
    return run_quick_artifacts(args)


def _parts_summary(paths) -> str:
    total = sum(path.stat().st_size for path in paths)
    if len(paths) == 1:
        return f"{total:,} bytes"
    return f"{len(paths)} parts of at most {sizecap.MAX_OUTPUT_BYTES / 1e6:.1f} MB · {total:,} bytes"


def _warn_oversized(exporter, paths, no_split: bool) -> None:
    """Name each written file over the size limit: --no-split output, or a very large manifest."""
    for path in paths:
        size = path.stat().st_size
        if size > sizecap.MAX_OUTPUT_BYTES:
            hint = " Leave out --no-split to get parts." if no_split else ""
            exporter.print_warning(
                f"{path.name} is {size:,} bytes, over the 19.9 MB that many chats accept.{hint}"
            )


def _print_written(exporter, label: str, paths) -> None:
    if len(paths) == 1:
        exporter.print_success(f"{label}: {paths[0]}")
        return
    exporter.print_success(f"{label} in {len(paths)} parts (each at most 19.9 MB):")
    for path in paths:
        exporter.print_success(f"  {path}")


def run_quick_artifacts(args) -> int:
    """Write --tree and/or --graph artifacts after a single scan, then exit."""
    exporter = CodeExporter()

    try:
        root = Path(args.project_root).expanduser().resolve()
        if not root.exists():
            print(f"Error: Project root does not exist: {root}", file=sys.stderr)
            return 1
        if not root.is_dir():
            print(f"Error: Project root is not a directory: {root}", file=sys.stderr)
            return 1

        exporter.print_path("Scanning project: ", root, style="cyan")

        if args.graph:
            read_mode = "graph"
        else:
            read_mode = "paths"
        with ExportProgress(exporter._console).stage("Scanning workspace") as stage:
            stage.describe(root.name)
            pruned_paths, _ = split_walk_exclusions(getattr(args, "exclude_paths", []), root)
            all_files, _skipped_reasons = exporter.scan_supported_files(
                root,
                skip_secret_files=True,
                force_ignored_paths=(
                    expand_explicit_path_inputs(args.paths, root) if args.force_ignored else []
                ),
                only_paths=(
                    resolve_scan_scope(args.paths, root)
                    if args.paths and not args.select_all
                    else None
                ),
                read_mode=read_mode,
                on_progress=stage.describe,
                prune_paths=pruned_paths,
            )
            stage.complete(f"{len(all_files):,} supported files")
        if not all_files:
            exporter.print_warning("No supported files found.")
            return 1

        exporter.print_info(
            f"Detected {len(all_files):,} supported "
            f"{'file' if len(all_files) == 1 else 'files'}."
        )

        timestamp = generate_timestamp()
        folder_name = root.name.replace(" ", "_")
        if getattr(args, "output_dir", None):
            output_root = Path(args.output_dir).expanduser().resolve()
            output_root.mkdir(parents=True, exist_ok=True)
        else:
            output_root = exporter.generated_files_dir(root)
        wrote_any = False
        groups = []

        progress = ExportProgress(exporter._console)
        if getattr(args, "tree", False):
            filetree_name = f"{folder_name}_file_tree_{timestamp}.txt"
            with progress.stage("Writing filetree") as stage:
                stage.describe(f"{len(all_files):,} paths")
                parts = filetree_module.generate_filetree_parts(
                    all_files, root, max_bytes=sizecap.NO_LIMIT if args.no_split else None
                )
                written = sizecap.write_parts(output_root / filetree_name, parts)
                stage.complete(f"{len(all_files):,} paths · {_parts_summary(written)}")
            exporter.update_gitignore(root, filetree_name)
            groups.append(("File tree", written))
            _print_written(exporter, "Filetree created", written)
            _warn_oversized(exporter, written, args.no_split)
            wrote_any = True

        if getattr(args, "graph", False):
            output_format = getattr(args, "output_format", "txt") or "txt"
            ext = "json" if output_format == "json" else "txt"
            graph_name = f"{folder_name}_code_graph_{timestamp}.{ext}"
            with progress.stage("Building code graph") as stage:
                parts = graph_module.generate_graph_parts(
                    all_files,
                    root,
                    output_format=output_format,
                    on_progress=stage.update,
                    max_bytes=sizecap.NO_LIMIT if args.no_split else None,
                )
                stage.describe("writing")
                written = sizecap.write_parts(output_root / graph_name, parts)
                stage.complete(_parts_summary(written))
            exporter.update_gitignore(root, graph_name)
            groups.append(("Code graph", written))
            _print_written(exporter, "Code graph created", written)
            _warn_oversized(exporter, written, args.no_split)
            wrote_any = True

        prompt_path = write_parts_prompt(
            groups, output_root, folder_name, timestamp, resolve_task_content(args)
        )
        if prompt_path is not None:
            exporter.print_success(f"Prompt for the parts: {prompt_path}")

        return 0 if wrote_any else 1

    except Exception as exc:
        exporter.print_error(f"Unexpected error: {exc}")
        return 1


def debug_catalog_json(all_files, skipped_reasons, selected_files, selection_metadata) -> str:
    """The scan and selection result as JSON, for comparing engines (hidden --debug-catalog json)."""
    return json.dumps(
        {
            "files": [
                {
                    "path": source.rel_path.as_posix(),
                    "category": source.category,
                    "encoding": source.encoding,
                    "size_bytes": source.size_bytes,
                    "line_count": source.line_count,
                    "sha256": source.sha256,
                    "mode": source.mode,
                }
                for source in all_files
            ],
            "skipped": dict(sorted(skipped_reasons.items())),
            "selected": [source.rel_path.as_posix() for source in selected_files],
            "selection": selection_metadata,
        },
        indent=1,
        sort_keys=True,
    )


def run_exporter(args, exporter, pre_scanned=None) -> int:
    """Run the exporter with given arguments."""
    if exporter is None:
        exporter = CodeExporter(redact=getattr(args, "redact", False))
    progress = ExportProgress(exporter._console)

    try:
        task = resolve_task_content(args)
        if args.transport == "tar-gz" and getattr(args, "redact", False):
            raise ValueError("--redact requires --transport text")
        root = Path(args.project_root).expanduser().resolve()
        if not root.exists():
            print(f"Error: Project root does not exist: {root}", file=sys.stderr)
            return 1, None, None
        if not root.is_dir():
            print(f"Error: Project root is not a directory: {root}", file=sys.stderr)
            return 1, None, None

        if args.max_file_lines < 0:
            print("Error: --max-file-lines must be >= 0 (0 = unlimited)", file=sys.stderr)
            return 1, None, None
        if args.force_include_formats and args.transport != "tar-gz":
            print(
                "Error: --force-include-formats requires --transport tar-gz",
                file=sys.stderr,
            )
            return 1, None, None

        changes = None
        if getattr(args, "changed", None) is not None:
            try:
                changes = find_changes(root, args.changed)
            except ValueError as error:
                print(f"Error: {error}", file=sys.stderr)
                return 1, None, None
            if not changes.changed:
                exporter.print_warning(
                    f"No file differs from {changes.since}, apart from {len(changes.deleted):,} deleted. "
                    "Nothing was exported."
                )
                return 0, None, None

        # Output bundle size is intentionally fixed; only source-file limit is overridable.
        bundle_max_lines = DEFAULT_MAX_LINES

        skip_secret_files = not args.include_secret_files

        # Excluded files and folders that exist are never walked or read; the rest
        # (bare file names, missing paths) are matched after selection as before.
        pruned_paths, leftover_excludes = split_walk_exclusions(
            getattr(args, "exclude_paths", []), root
        )
        # Naming paths limits the scan to them; only --all adds the rest of the project.
        scan_scope = None
        if args.paths and not args.select_all:
            scan_scope = resolve_scan_scope(args.paths, root)
        if pre_scanned:
            all_files, skipped_reasons = pre_scanned
        else:
            forced_scan_paths = (
                expand_explicit_path_inputs(args.paths, root)
                if getattr(args, "force_ignored", False)
                else []
            )
            with progress.stage("Scanning workspace") as stage:
                stage.describe(root.name)
                all_files, skipped_reasons = exporter.scan_supported_files(
                    root,
                    skip_secret_files=skip_secret_files,
                    force_ignored_paths=forced_scan_paths,
                    force_include_formats=args.force_include_formats,
                    exclude_formats=args.exclude_formats,
                    metadata_only=args.transport == "tar-gz",
                    on_progress=stage.describe,
                    prune_paths=pruned_paths,
                    only_paths=scan_scope,
                )
                stage.complete(
                    f"{len(all_files):,} supported "
                    f"{'file' if len(all_files) == 1 else 'files'} · "
                    f"{sum(source.size_bytes for source in all_files):,} bytes"
                )

        if not all_files:
            report_unmatched_paths(exporter, all_files, root, args, {}, pruned_paths)
            exporter.print_warning(
                "No supported files were found after applying .gitignore and default exclusions."
            )
            return 0, None, None

        exporter.print_info(
            f"Detected {len(all_files):,} supported "
            f"{'file' if len(all_files) == 1 else 'files'}."
        )

        if args.non_interactive:
            if changes is not None:
                selected_files, imported = select_changed(changes, all_files)
                selection_metadata = changes.metadata(selected_files)
                exported = selection_metadata["selected_paths"]
                exporter.print_info(
                    f"{len(exported):,} changed since {changes.since}, and {imported:,} that they import."
                )
                left_out = sorted(set(changes.changed) - set(exported))
                if left_out:
                    exporter.print_warning(
                        f"{len(left_out):,} changed, but not exported: {', '.join(left_out[:10])}"
                        + (" …" if len(left_out) > 10 else "")
                    )
            elif args.select_all:
                selected_files = list(all_files)
                selection_metadata = {
                    "selection_mode": "all",
                    "selected_categories": [],
                    "selected_paths": exporter._normalize_selection_paths(
                        expand_explicit_path_inputs(args.paths, root), root
                    ),
                    "name_filters": [],
                    "missing_paths": [],
                }
                report_unmatched_paths(
                    exporter, all_files, root, args, selection_metadata, pruned_paths
                )
            elif args.keywords:
                matched_files, matched_keywords = exporter.filter_files_by_keywords(
                    all_files, args.keywords
                )
                if matched_files:
                    exporter.print_info(
                        f"Found {len(matched_files):,} "
                        f"{'file' if len(matched_files) == 1 else 'files'} containing "
                        f"keywords: {', '.join(matched_keywords)}"
                    )
                    selected_files = matched_files
                    selection_metadata = {
                        "selection_mode": "keyword",
                        "selected_categories": [],
                        "selected_paths": [],
                        "name_filters": matched_keywords,
                        "missing_paths": [],
                    }
                else:
                    exporter.print_warning("No files found matching the keywords.")
                    return 0, all_files, skipped_reasons
            else:
                path_inputs = args.paths
                if scan_scope is not None:
                    path_inputs = expand_explicit_path_inputs(args.paths, root)
                elif args.paths:
                    raw_path_input = "\n".join(expand_explicit_path_inputs(args.paths, root))
                    path_inputs = exporter.parse_intelligent_input(raw_path_input, all_files, root)
                    if not path_inputs:
                        path_inputs = args.paths
                selected_files, selection_metadata = exporter.non_interactive_select_files(
                    all_files,
                    categories=args.categories,
                    path_prefixes=path_inputs,
                    root=root,
                )
            report_unmatched_paths(
                exporter, all_files, root, args, selection_metadata, pruned_paths
            )
        else:
            render_category_table(exporter, all_files)
            render_folder_table(exporter, all_files)
            selected_files, selection_metadata = interactive_select_files(exporter, all_files, root)

        with progress.stage("Applying selection and exclusions") as stage:
            stage.describe(f"{len(selected_files):,} selected files")
            selected_files, excluded_paths, excluded_formats = exporter.exclude_files(
                selected_files,
                root,
                leftover_excludes,
                getattr(args, "exclude_formats", []),
            )
            stage.complete(f"{len(selected_files):,} files kept")
        selection_metadata["excluded_paths"] = merge_excluded_paths(pruned_paths, excluded_paths)
        selection_metadata["excluded_formats"] = excluded_formats
        if getattr(args, "debug_catalog", None) == "json":
            print(debug_catalog_json(all_files, skipped_reasons, selected_files, selection_metadata))
            return 0, None, None
        if not selected_files:
            exporter.print_warning(
                "No files remain after applying exclusions. Nothing was exported."
            )
            return 0, None, None

        exporter.print_info(
            f"Selected {len(selected_files):,} "
            f"{'file' if len(selected_files) == 1 else 'files'} out of "
            f"{len(all_files):,} supported "
            f"{'file' if len(all_files) == 1 else 'files'}."
        )

        force_bundle_events: list[dict] = []
        if args.force_bundle and args.transport == "text":
            with progress.stage("Sampling selected JSON files") as stage:
                stage.describe(
                    f"{len(selected_files):,} selected "
                    f"{'file' if len(selected_files) == 1 else 'files'}"
                )
                selected_files, force_bundle_events = exporter.force_bundle_json_files(
                    selected_files, args.max_file_lines
                )
                stage.complete(
                    f"{len(selected_files):,} selected "
                    f"{'file' if len(selected_files) == 1 else 'files'}"
                )
        export_plan = build_export_plan(selected_files, args.transport, args.binary_policy)
        transport_files = list(export_plan.transport_files)
        max_bytes = None if args.no_split else sizecap.MAX_OUTPUT_BYTES
        filetree_content, filetree_parts = filetree_module.filetree_for_text(
            all_files, root, max_bytes if args.transport == "text" else None
        )
        if args.transport == "tar-gz":
            chunks = []
            warnings = [
                {
                    "path": source.rel_path.as_posix(),
                    "reason": "large_file_warning",
                    "line_count": source.line_count,
                    "threshold": args.max_file_lines,
                }
                for source in transport_files
                if args.max_file_lines and source.line_count >= args.max_file_lines
            ]
            skipped_during_split = []
        else:
            effective_max_file_lines = 0 if args.force_bundle else args.max_file_lines
            with progress.stage("Preparing file chunks", total=len(transport_files)) as stage:
                chunks, split_items = exporter.split_into_chunks(
                    transport_files,
                    bundle_max_lines,
                    max_file_lines=effective_max_file_lines,
                    on_progress=stage.update,
                    max_bytes=max_bytes,
                )
                stage.complete(
                    f"{len(chunks):,} chunks from {len(transport_files):,} "
                    f"{'file' if len(transport_files) == 1 else 'files'}"
                )
            warnings = [
                item for item in split_items if item.get("reason") == "large_file_warning"
            ]
            warnings.extend(force_bundle_events)
            skipped_during_split = [
                item for item in split_items if item.get("reason") != "large_file_warning"
            ]
        if not args.non_interactive:
            forced_files = select_oversized_files_for_inclusion(
                selected_files, skipped_during_split, exporter
            )
            if forced_files:
                forced_paths = {source.rel_path.as_posix() for source in forced_files}
                with progress.stage("Preparing selected large files", total=len(forced_files)) as stage:
                    forced_chunks, forced_items = exporter.split_into_chunks(
                        forced_files,
                        bundle_max_lines,
                        max_file_lines=0,
                        on_progress=stage.update,
                        max_bytes=max_bytes,
                    )
                    stage.complete(f"{len(forced_chunks):,} chunks")
                chunks.extend(forced_chunks)
                warnings.extend(
                    item for item in forced_items if item.get("reason") == "large_file_warning"
                )
                skipped_during_split = [
                    item for item in skipped_during_split if item.get("path") not in forced_paths
                ] + [item for item in forced_items if item.get("reason") != "large_file_warning"]
        if args.transport == "tar-gz":
            bundles, skipped_during_pack = [], []
        else:
            with progress.stage("Packing file chunks", total=len(chunks)) as stage:
                bundles, skipped_during_pack = exporter.pack_chunks(
                    chunks,
                    bundle_max_lines,
                    on_progress=stage.update,
                    max_bytes=max_bytes,
                    first_bundle_bytes=filetree_module.embedded_bytes(filetree_content),
                )
                stage.complete(f"{len(bundles):,} bundles from {len(chunks):,} chunks")
        skipped_during_processing = skipped_during_split + skipped_during_pack

        diff = ""
        if changes is not None:
            diff = diff_text(root, changes, selected_files, getattr(args, "redact", False))
            if max_bytes is not None and len(diff.encode("utf-8")) > max_bytes:
                exporter.print_warning(f"The diff is over {max_bytes:,} bytes, so it was left out.")
                diff = ""
            task = task_with_changes(task, changes, bool(diff))

        output_dir = (
            Path(args.output_dir).expanduser().resolve()
            if args.output_dir
            else exporter.generated_files_dir(root, exporter.sanitize_output_dir_name(root))
        )

        # Extract timestamp from output_dir name for consistency
        dir_name = output_dir.name
        timestamp = extract_timestamp_from_dir_name(dir_name)

        # The filetree covers every scanned file: the whole project, or just the listed paths
        output_dir.mkdir(parents=True, exist_ok=True)
        with progress.stage("Writing filetree") as stage:
            stage.complete(f"{len(all_files):,} {'path' if len(all_files) == 1 else 'paths'}")
        folder_name = root.name.replace(" ", "_")
        filetree_name = f"{folder_name}_file_tree_{timestamp}.txt"
        exporter.update_gitignore(root, filetree_name)

        write_total = len(bundles) if args.transport == "text" else None
        with progress.stage("Writing export", total=write_total) as stage:
            stage.describe(
                f"{len(transport_files):,} "
                f"{'file' if len(transport_files) == 1 else 'files'} · "
                f"{sum(source.size_bytes for source in transport_files):,} bytes"
            )
            manifest_path = exporter.write_bundles_and_manifest(
                root=root,
                selected_files=selected_files,
                transport_files=transport_files,
                bundles=bundles,
                output_dir=output_dir,
                max_lines=bundle_max_lines,
                max_file_lines=args.max_file_lines,
                skipped_reasons=skipped_reasons,
                selection_metadata=selection_metadata,
                skip_secret_files=skip_secret_files,
                skipped_during_pack=skipped_during_processing,
                warnings=warnings,
                filetree_name=filetree_name,
                filetree_content=filetree_content,
                timestamp=timestamp,
                task=task,
                transport=args.transport,
                binary_policy=args.binary_policy,
                policy_omissions=export_plan.omitted_files,
                no_split=args.no_split,
                filetree_parts=filetree_parts,
                on_progress=lambda phase, completed, total, detail: stage.update(
                    completed, total, f"{phase} · {detail}"
                ),
            )
            stage.complete(
                f"{len(transport_files):,} "
                f"{'file' if len(transport_files) == 1 else 'files'} · "
                f"{len(bundles):,} text "
                f"{'bundle' if len(bundles) == 1 else 'bundles'}"
                if args.transport == "text"
                else f"{len(transport_files):,} "
                f"{'file' if len(transport_files) == 1 else 'files'}"
            )

        if args.transport == "tar-gz" and not args.no_split:
            transport_info = json.loads(manifest_path.read_text(encoding="utf-8")).get("transport", {})
            if transport_info.get("auto_split"):
                part_total = transport_info.get("payload_count")
                exporter.print_info(
                    f"The payload was over {sizecap.MAX_OUTPUT_BYTES:,} bytes, so it was written as "
                    f"{part_total} {'part' if part_total == 1 else 'parts'}. "
                    "Use --no-split for a single file."
                )

        overview_path = None
        if args.project_overview:
            with progress.stage("Writing project overview") as stage:
                overview_path = exporter.write_project_overview(
                    root=root,
                    all_files=all_files,
                    selected_files=selected_files,
                    output_dir=output_dir,
                    selection_metadata=selection_metadata,
                    manifest_name=manifest_path.name,
                )
                stage.complete("project summary")

        if diff:
            (output_dir / DIFF_NAME).write_bytes(diff.encode("utf-8"))

        _warn_oversized(
            exporter,
            sorted(path for path in output_dir.iterdir() if timestamp in path.name),
            args.no_split,
        )
        exporter.print_success("\nExport complete.")
        exporter.print_path("Output directory : ", output_dir)
        exporter.print_path("Manifest         : ", manifest_path)
        if overview_path is not None:
            exporter.print_path("Project overview : ", overview_path)
        written_manifest = json.loads(manifest_path.read_text(encoding="utf-8"))
        exporter.print_success(
            f"Packages created : {written_manifest.get('payload_count', len(bundles))}"
        )
        exporter.print_success(f"Files exported   : {len(selected_files)}")
        if diff:
            exporter.print_path("Diff             : ", output_dir / DIFF_NAME)

        if warnings:
            exporter.print_warning("\nFiles included with warnings:")
            for entry in warnings:
                exporter.print_warning_entry(entry, root)
        if skipped_during_processing:
            exporter.print_warning("\nFiles/chunks excluded during processing:")
            for entry in skipped_during_processing:
                exporter.print_warning_entry(entry, root)

        if not args.non_interactive:
            prompt_name = "baic_prompt.md"
            package_name = (
                "Base64 payload text file" if args.transport == "tar-gz" else "text bundle file(s)"
            )
            print(
                f"\n📝 Open '{prompt_name}' in the output directory and replace the "
                f"description under ## Task if --task was not supplied.\n"
                f"Upload the generated {package_name}, manifest JSON, and {prompt_name} "
                f"to your AI assistant.\n\n"
            )

        return 0, all_files, skipped_reasons

    except Exception as exc:
        exporter.print_error(f"Unexpected error: {exc}")
        import traceback

        traceback.print_exc()
        return 1, None, None


def interactive_main() -> int:
    """Main entry point for interactive mode with loop."""
    parser = build_parser()
    args = parser.parse_args()

    if args.restore:
        try:
            destination, restored_count = restore_export(
                Path(args.restore),
                Path(args.restore_output) if args.restore_output else None,
                force=args.restore_force,
            )
        except RestoreError as error:
            parser.error(str(error))
        print(f"Restore complete: {restored_count} file(s) written to {destination}")
        return 0

    if args.restore_output or args.restore_force:
        parser.error("--restore-output and --restore-force require --restore")

    check_changed(parser, args)

    # Handle --update-headers
    if args.update_headers:
        return run_update_headers(args)

    if args.tree or args.graph:
        return run_quick_artifacts(args)

    exporter = CodeExporter(redact=getattr(args, "redact", False))

    pre_scanned = None

    while True:
        result, all_files, skipped_reasons = run_exporter(args, exporter, pre_scanned)

        if result != 0:
            return result

        if args.non_interactive:
            return 0

        if all_files:
            pre_scanned = (all_files, skipped_reasons)

        user_input = input("Do you want to export more files? [Y/n]: ")

        if user_input.strip().lower() in ("", "y", "yes"):
            print("\n" + "=" * 50)
            print("Starting new export (using cached scan)...")
            print("=" * 50 + "\n")
        else:
            print("\nGoodbye!")
            return 0


if __name__ == "__main__":
    raise SystemExit(interactive_main())
