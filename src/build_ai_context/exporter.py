"""
Core export functionality for build_ai_context package.
"""

from __future__ import annotations

from pathlib import Path
from typing import Callable, Dict, List, Optional, Sequence, Tuple

from build_ai_context import chunking, filetree, graph, scanner, sizecap, writing
from build_ai_context.constants import extract_timestamp_from_dir_name
from build_ai_context.formats import policy_for_path
from build_ai_context.models import ExportConfig, ExportResult, FileChunk, SourceFile
from build_ai_context.planning import build_export_plan


class CodeExporter:
    """
    Main exporter class for converting source code files to AI-friendly text bundles.

    This class handles scanning, filtering, chunking, and exporting source files
    into text bundles with a manifest for AI assistant consumption.
    """

    def __init__(self, config: ExportConfig | None = None, redact: bool = False):
        """Initialize the exporter with optional configuration."""
        self.config = config
        self.redact = redact
        self._rich_available = False
        self._console = None
        self._questionary_available = False
        self._setup_optional_dependencies()

    def _setup_optional_dependencies(self) -> None:
        """Set up optional dependencies for enhanced output."""
        try:
            from rich.console import Console
            from rich.table import Table
            from rich.text import Text

            self._rich_available = True
            self._console = Console()
            self._table_class = Table
            self._text_class = Text
        except ImportError:
            self._rich_available = False
            self._console = None
            self._table_class = None
            self._text_class = None

        try:
            import questionary

            self._questionary_available = True
            self._questionary = questionary
        except ImportError:
            self._questionary_available = False
            self._questionary = None

    def print_info(self, message: str) -> None:
        """Print an informational message."""
        if self._console:
            self._console.print(f"[cyan]{message}[/cyan]")
        else:
            print(message)

    def print_success(self, message: str) -> None:
        """Print a success message."""
        if self._console:
            self._console.print(f"[green]{message}[/green]")
        else:
            print(message)

    def print_warning(self, message: str) -> None:
        """Print a warning message."""
        if self._console:
            self._console.print(f"[yellow]{message}[/yellow]")
        else:
            print(message)

    def print_error(self, message: str) -> None:
        """Print an error message."""
        if self._console:
            self._console.print(f"[bold red]{message}[/bold red]")
        else:
            print(message)

    @staticmethod
    def _path_uri(path: Path) -> str:
        """Return a file URI suitable for terminal hyperlinks."""
        return path.expanduser().resolve().as_uri()

    def print_path(self, label: str, path: Path, style: str = "green") -> None:
        """Print a filesystem path using the same navigable Rich link as scan output."""
        resolved = path.expanduser().resolve()
        uri = self._path_uri(resolved)
        if self._console and self._text_class:
            line = self._text_class(label, style=style)
            line.append(str(resolved), style=f"{style} link {uri}")
            self._console.print(line)
        else:
            print(f"{label}\033]8;;{uri}\033\\{resolved}\033]8;;\033\\")

    def print_warning_entry(self, entry: Dict[str, object], root: Path) -> None:
        """Print warning metadata with its absolute path using the standard path link."""
        raw_path = entry.get("path")
        if not isinstance(raw_path, str):
            self.print_warning(f"  - {entry}")
            return
        absolute = Path(raw_path).expanduser()
        if not absolute.is_absolute():
            absolute = root / absolute
        absolute = absolute.resolve()
        suffix_items = {key: value for key, value in entry.items() if key != "path"}
        suffix = "'}" if not suffix_items else "', " + repr(suffix_items)[1:]
        prefix = "  - {'path': '"
        uri = self._path_uri(absolute)
        if self._console and self._text_class:
            line = self._text_class(prefix, style="yellow")
            line.append(str(absolute), style=f"yellow link {uri}")
            line.append(suffix, style="yellow")
            self._console.print(line)
        else:
            linked = f"\033]8;;{uri}\033\\{absolute}\033]8;;\033\\"
            print(prefix + linked + suffix)

    # -------------------------------------------------------------------------
    # Delegated methods from scanner module
    # -------------------------------------------------------------------------
    load_gitignore_spec = staticmethod(scanner.load_gitignore_spec)
    path_matches_any_pattern = staticmethod(scanner.path_matches_any_pattern)
    should_skip_by_dir = staticmethod(scanner.should_skip_by_dir)
    should_skip_by_prefix = staticmethod(scanner.should_skip_by_prefix)
    is_ignored = staticmethod(scanner.is_ignored)
    detect_category = staticmethod(scanner.detect_category)
    is_probably_binary = staticmethod(scanner.is_probably_binary)
    read_text_lines = staticmethod(scanner.read_text_lines)
    sha256_of_lines = staticmethod(scanner.sha256_of_lines)
    scan_supported_files = staticmethod(scanner.scan_supported_files)
    summarize_by_category = staticmethod(scanner.summarize_by_category)
    summarize_top_folders = staticmethod(scanner.summarize_top_folders)
    normalize_categories = staticmethod(scanner.normalize_categories)
    parse_csv_input = staticmethod(scanner.parse_csv_input)
    filter_files_by_paths = staticmethod(scanner.filter_files_by_paths)
    _normalize_selection_paths = staticmethod(scanner._normalize_selection_paths)
    filter_files_by_keywords = staticmethod(scanner.filter_files_by_keywords)
    exclude_files = staticmethod(scanner.exclude_files)

    def parse_intelligent_input(
        self, raw: str, files: Sequence[SourceFile], root: Path
    ) -> List[str]:
        """Intelligently parse input that might have mixed commas, spaces, or no separators."""
        return scanner.parse_intelligent_input(raw, files, root)

    def non_interactive_select_files(
        self,
        all_files: Sequence[SourceFile],
        categories: Sequence[str],
        path_prefixes: Sequence[str],
        root: Path,
    ) -> Tuple[List[SourceFile], Dict[str, object]]:
        """Select files non-interactively based on categories and paths."""
        return scanner.non_interactive_select_files(all_files, categories, path_prefixes, root)

    # -------------------------------------------------------------------------
    # Delegated methods from chunking module
    # -------------------------------------------------------------------------
    bundle_header = staticmethod(chunking.bundle_header)
    bundle_footer = staticmethod(chunking.bundle_footer)

    def render_chunk_block(self, chunk: FileChunk) -> str:
        """Render a complete chunk block with header and footer."""
        return chunking.render_chunk_block(chunk, self.redact)

    def chunk_overhead_lines(self) -> int:
        """Calculate the overhead lines added by chunk headers and footers."""
        return chunking.chunk_overhead_lines(self.redact)

    def force_bundle_json_files(
        self, files: Sequence[SourceFile], max_file_lines: int | None
    ) -> Tuple[List[SourceFile], List[Dict[str, object]]]:
        """Create representative in-memory samples for oversized JSON files."""
        return chunking.force_bundle_json_files(files, max_file_lines)

    def split_into_chunks(
        self,
        files: Sequence[SourceFile],
        max_lines: int,
        max_file_lines: int | None = None,
        on_progress: Optional[Callable[[int, int, str], None]] = None,
        max_bytes: int | None = None,
    ) -> Tuple[List[FileChunk], List[Dict[str, object]]]:
        """Split files into chunks respecting max lines."""
        return chunking.split_into_chunks(
            files,
            max_lines,
            self.redact,
            max_file_lines=max_file_lines,
            on_progress=on_progress,
            max_bytes=max_bytes,
        )

    def pack_chunks(
        self,
        chunks: Sequence[FileChunk],
        max_lines: int,
        on_progress: Optional[Callable[[int, int, str], None]] = None,
        max_bytes: int | None = None,
        first_bundle_bytes: int = 0,
    ) -> Tuple[List[List[FileChunk]], List[Dict[str, object]]]:
        """Pack chunks into bundles respecting max lines."""
        return chunking.pack_chunks(
            chunks,
            max_lines,
            self.redact,
            on_progress=on_progress,
            max_bytes=max_bytes,
            first_bundle_bytes=first_bundle_bytes,
        )

    # -------------------------------------------------------------------------
    # Delegated methods from filetree module
    # -------------------------------------------------------------------------
    sanitize_output_dir_name = staticmethod(filetree.sanitize_output_dir_name)
    generated_files_dir = staticmethod(filetree.generated_files_dir)

    def generate_filetree(self, files: Sequence[SourceFile], root: Path) -> str:
        """Generate a path-list filetree for AI assistants."""
        return filetree.generate_filetree(files, root)

    def generate_graph(
        self, files: Sequence[SourceFile], root: Path, output_format: str = "txt"
    ) -> str:
        """Generate a catalog + imports graph for AI assistants."""
        return graph.generate_graph(files, root, output_format=output_format)

    update_gitignore = staticmethod(filetree.update_gitignore)

    # -------------------------------------------------------------------------
    # Delegated methods from writing module
    # -------------------------------------------------------------------------
    detect_dependency_files = staticmethod(writing.detect_dependency_files)
    detect_frameworks = staticmethod(writing.detect_frameworks)
    suggest_reading_order = staticmethod(writing.suggest_reading_order)

    def write_project_overview(
        self,
        root: Path,
        all_files: Sequence[SourceFile],
        selected_files: Sequence[SourceFile],
        output_dir: Path,
        selection_metadata: Dict[str, object],
        manifest_name: str,
    ) -> Path:
        """Generate a PROJECT_OVERVIEW.txt file."""
        return writing.write_project_overview(
            root,
            all_files,
            selected_files,
            output_dir,
            selection_metadata,
            manifest_name,
            self.summarize_by_category,
            self.summarize_top_folders,
        )

    def write_bundles_and_manifest(
        self,
        root: Path,
        selected_files: Sequence[SourceFile],
        bundles: Sequence[Sequence[FileChunk]],
        output_dir: Path,
        max_lines: int,
        skipped_reasons: Dict[str, int],
        selection_metadata: Dict[str, object],
        skip_secret_files: bool,
        skipped_during_pack: Sequence[Dict[str, object]],
        filetree_name: Optional[str] = None,
        filetree_content: Optional[str] = None,
        timestamp: Optional[str] = None,
        max_file_lines: int | None = None,
        warnings: Sequence[Dict[str, object]] = (),
        task: Optional[str] = None,
        transport: str = "text",
        transport_files: Sequence[SourceFile] | None = None,
        binary_policy: str = "include",
        policy_omissions: Sequence[Dict[str, object]] = (),
        split: bool = False,
        split_payload_max_bytes: int = sizecap.MAX_OUTPUT_BYTES,
        no_split: bool = False,
        filetree_parts: Sequence[str] = (),
        on_progress: Optional[Callable[[str, int, int, str], None]] = None,
    ) -> Path:
        """Write bundles and manifest to the output directory."""
        return writing.write_bundles_and_manifest(
            root,
            selected_files,
            bundles,
            output_dir,
            max_lines,
            skipped_reasons,
            selection_metadata,
            skip_secret_files,
            skipped_during_pack,
            filetree_name,
            filetree_content,
            timestamp,
            self.redact,
            max_file_lines=max_file_lines,
            warnings=warnings,
            task=task,
            transport=transport,
            transport_files=transport_files,
            binary_policy=binary_policy,
            policy_omissions=policy_omissions,
            split=split,
            split_payload_max_bytes=split_payload_max_bytes,
            no_split=no_split,
            filetree_parts=filetree_parts,
            on_progress=on_progress,
        )

    # -------------------------------------------------------------------------
    # Main export method
    # -------------------------------------------------------------------------
    def export(
        self,
        project_root: Path | str | None = None,
        max_lines: int = 8000,
        max_file_lines: int | None = None,
        output_dir: Path | str | None = None,
        include_secret_files: bool = False,
        categories: List[str] | None = None,
        paths: List[str] | None = None,
        interactive: bool = True,
        project_overview: bool = False,
        include_filetree: bool = True,
        task: Optional[str] = None,
        force_bundle: bool = False,
        force_ignored: bool = False,
        transport: str = "tar-gz",
        binary_policy: str = "include",
        exclude_paths: List[str] | None = None,
        exclude_formats: List[str] | None = None,
        force_include_formats: List[str] | None = None,
        split: bool = False,
        no_split: bool = False,
    ) -> ExportResult:
        """Run the full export process."""
        root = Path(project_root or Path.cwd()).expanduser().resolve()
        if transport not in {"tar-gz", "text"}:
            raise ValueError("transport must be 'tar-gz' or 'text'")
        if transport == "tar-gz" and self.redact:
            raise ValueError("redact requires text transport")
        if force_include_formats and transport != "tar-gz":
            raise ValueError("force_include_formats requires tar-gz transport")
        if not root.exists():
            raise ValueError(f"Project root does not exist: {root}")
        if not root.is_dir():
            raise ValueError(f"Project root is not a directory: {root}")

        self.print_info(f"Scanning project: {root}")

        skip_secret_files = not include_secret_files
        pruned_paths, leftover_excludes = scanner.split_walk_exclusions(exclude_paths or [], root)
        all_files, skipped_reasons = self.scan_supported_files(
            root,
            skip_secret_files,
            force_ignored_paths=(
                scanner.expand_explicit_path_inputs(paths or [], root) if force_ignored else []
            ),
            force_include_formats=force_include_formats or [],
            exclude_formats=exclude_formats or [],
            metadata_only=transport == "tar-gz",
            prune_paths=pruned_paths,
            only_paths=(
                scanner.resolve_scan_scope(paths, root) if paths and not interactive else None
            ),
        )

        if not all_files:
            self.print_warning("No supported files found.")
            return ExportResult(
                output_dir=Path(output_dir or "."),
                manifest_path=Path("."),
                overview_path=None,
                bundles_created=0,
                files_exported=0,
                filetree_path=None,
            )

        self.print_info(f"Detected {len(all_files)} supported file(s).")

        if interactive:
            self.print_warning("Interactive mode not yet implemented in package API.")
            self.print_info("Falling back to non-interactive mode with all files.")
            selected_files = list(all_files)
            selection_metadata = {
                "selection_mode": "all",
                "selected_categories": [],
                "selected_paths": [],
                "name_filters": [],
                "missing_paths": [],
            }
        else:
            selected_files, selection_metadata = self.non_interactive_select_files(
                all_files,
                categories=categories or [],
                path_prefixes=paths or [],
                root=root,
            )

        selected_files, excluded_paths, excluded_formats = self.exclude_files(
            selected_files, root, leftover_excludes, exclude_formats or []
        )
        selection_metadata["excluded_paths"] = scanner.merge_excluded_paths(
            pruned_paths, excluded_paths
        )
        selection_metadata["excluded_formats"] = excluded_formats
        if not selected_files:
            self.print_warning("No files remain after applying exclusions. Nothing was exported.")
            return ExportResult(
                output_dir=Path(output_dir or "."),
                manifest_path=Path("."),
                overview_path=None,
                bundles_created=0,
                files_exported=0,
                filetree_path=None,
            )

        # Bundle packing size defaults to DEFAULT_MAX_LINES (8000) via max_lines.
        # max_file_lines only controls which source files are skipped for size.
        force_bundle_events: List[Dict[str, object]] = []
        if force_bundle and transport == "text":
            selected_files, force_bundle_events = self.force_bundle_json_files(
                selected_files, max_file_lines
            )
        export_plan = build_export_plan(selected_files, transport, binary_policy)
        transport_files = list(export_plan.transport_files)
        max_bytes = None if no_split else sizecap.MAX_OUTPUT_BYTES
        filetree_content, filetree_parts = filetree.filetree_for_text(
            all_files, root, max_bytes if transport == "text" else None
        )
        if transport == "tar-gz":
            bundles = []
            skipped_during_split = []
            skipped_during_processing = []
            warnings = [
                {
                    "path": source.rel_path.as_posix(),
                    "reason": "large_file_warning",
                    "line_count": source.line_count,
                    "threshold": max_file_lines,
                }
                for source in transport_files
                if max_file_lines and source.line_count >= max_file_lines
            ]
        else:
            effective_max_file_lines = 0 if force_bundle else max_file_lines
            chunks, split_items = self.split_into_chunks(
                transport_files,
                max_lines,
                max_file_lines=effective_max_file_lines,
                max_bytes=max_bytes,
            )
            warnings = [
                item for item in split_items if item.get("reason") == "large_file_warning"
            ]
            skipped_during_split = [
                item for item in split_items if item.get("reason") != "large_file_warning"
            ]
            bundles, skipped_during_pack = self.pack_chunks(
                chunks,
                max_lines,
                max_bytes=max_bytes,
                first_bundle_bytes=filetree.embedded_bytes(filetree_content),
            )
            skipped_during_processing = skipped_during_split + skipped_during_pack
            warnings.extend(force_bundle_events)
        oversized_binaries = [
            source
            for source in transport_files
            if policy_for_path(source.rel_path).size_warning_bytes is not None
            and source.size_bytes > policy_for_path(source.rel_path).size_warning_bytes
        ]
        warnings.extend(
            {
                "path": source.rel_path.as_posix(),
                "reason": (
                    "large_binary_in_compressed_payload"
                    if transport == "tar-gz"
                    else "large_binary_base64_expansion"
                ),
                "content_kind": "binary",
                "size_bytes": source.size_bytes,
                "threshold_bytes": policy_for_path(source.rel_path).size_warning_bytes,
                "transport": "tar+gzip+base64" if transport == "tar-gz" else "text",
                "recommendation": (
                    None
                    if transport == "tar-gz"
                    else "Use --transport tar-gz to reduce attachment count and avoid Base64 bundle expansion."
                ),
            }
            for source in oversized_binaries
        )

        out_dir = (
            Path(output_dir).expanduser().resolve()
            if output_dir
            else self.generated_files_dir(root, self.sanitize_output_dir_name(root))
        )

        # Extract timestamp from output_dir name for consistency
        dir_name = out_dir.name
        timestamp = extract_timestamp_from_dir_name(dir_name)

        # The filetree covers every scanned file: the whole project, or just the listed paths
        out_dir.mkdir(parents=True, exist_ok=True)
        folder_name = root.name.replace(" ", "_")
        filetree_name = f"{folder_name}_file_tree_{timestamp}.txt"
        self.update_gitignore(root, filetree_name)

        manifest_path = self.write_bundles_and_manifest(
            root=root,
            selected_files=selected_files,
            transport_files=transport_files,
            bundles=bundles,
            output_dir=out_dir,
            max_lines=max_lines,
            max_file_lines=max_file_lines,
            skipped_reasons=skipped_reasons,
            selection_metadata=selection_metadata,
            skip_secret_files=skip_secret_files,
            skipped_during_pack=skipped_during_processing,
            warnings=warnings,
            filetree_name=filetree_name,
            filetree_content=filetree_content,
            timestamp=timestamp,
            task=task,
            transport=transport,
            binary_policy=binary_policy,
            policy_omissions=export_plan.omitted_files,
            split=split,
            no_split=no_split,
            filetree_parts=filetree_parts,
        )

        overview_path = None
        if project_overview:
            overview_path = self.write_project_overview(
                root=root,
                all_files=all_files,
                selected_files=selected_files,
                output_dir=out_dir,
                selection_metadata=selection_metadata,
                manifest_name=manifest_path.name,
            )

        self.print_success("\nExport complete.")
        self.print_path("Output directory : ", out_dir)
        self.print_path("Manifest         : ", manifest_path)
        for source in oversized_binaries:
            size_mib = source.size_bytes / (1024 * 1024)
            if transport == "tar-gz":
                self.print_warning(
                    f"Large binary file in compressed payload: {source.rel_path.as_posix()} "
                    f"({size_mib:.1f} MiB). Binary data is preserved exactly inside "
                    "the gzip-compressed archive; already-compressed formats may not shrink much."
                )
            else:
                self.print_warning(
                    f"Large binary file will expand in text bundles: "
                    f"{source.rel_path.as_posix()} ({size_mib:.1f} MiB). "
                    "Use --transport tar-gz to reduce attachment count and avoid Base64 expansion."
                )
        if overview_path is not None:
            self.print_path("Project overview : ", overview_path)
        self.print_success(f"Bundles created  : {len(bundles)}")
        self.print_success(f"Files selected   : {len(selected_files)}")
        self.print_success(f"Files transported: {len(transport_files)}")
        if export_plan.omitted_files:
            self.print_warning(
                f"Policy omissions  : {len(export_plan.omitted_files)} "
                f"(binary policy: {binary_policy})"
            )

        return ExportResult(
            output_dir=out_dir,
            manifest_path=manifest_path,
            overview_path=overview_path,
            bundles_created=1 if transport == "tar-gz" else len(bundles),
            files_exported=len(selected_files) - len(skipped_during_split),
            skipped_items=skipped_during_processing,
            missing_paths=list(selection_metadata.get("missing_paths", [])),
            filetree_path=None,
        )
