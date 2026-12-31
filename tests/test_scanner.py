"""Tests for scanner module functions."""

import json
import subprocess

import pytest
from pathlib import Path

from build_ai_context.scanner import (
    parse_intelligent_input,
    filter_files_by_paths,
    exclude_files,
    _normalize_selection_paths,
    scan_supported_files,
)
from build_ai_context.models import SourceFile
from build_ai_context.exporter import CodeExporter


@pytest.fixture
def sample_files(tmp_path):
    """Create a sample set of source files in a temporary directory."""
    (tmp_path / "src").mkdir()
    (tmp_path / "src" / "main.py").write_text("print('hello')")
    (tmp_path / "src" / "utils.py").write_text("def foo(): pass")
    (tmp_path / "README.md").write_text("# Project")
    (tmp_path / "docs" / "guide.md").mkdir(parents=True, exist_ok=True)
    (tmp_path / "docs" / "guide.md" / "index.md").write_text("Guide")
    # Create SourceFile objects manually for testing
    files = []
    for rel_path in ["src/main.py", "src/utils.py", "README.md", "docs/guide.md/index.md"]:
        abs_path = tmp_path / rel_path
        text = abs_path.read_text()
        lines = text.splitlines()
        files.append(
            SourceFile(
                abs_path=abs_path,
                rel_path=Path(rel_path),
                category="python" if rel_path.endswith(".py") else "config_docs",
                line_count=len(lines),
                lines=lines,
                size_bytes=abs_path.stat().st_size,
                sha256="dummy",
            )
        )
    return tmp_path, files


class TestParseIntelligentInput:
    """Tests for parse_intelligent_input function."""

    def test_empty_input(self, sample_files):
        root, files = sample_files
        result = parse_intelligent_input("", files, root)
        assert result == []

    def test_single_filename(self, sample_files):
        root, files = sample_files
        result = parse_intelligent_input("main.py", files, root)
        assert "src/main.py" in result

    def test_multiple_comma_separated(self, sample_files):
        root, files = sample_files
        result = parse_intelligent_input("main.py, utils.py", files, root)
        assert len(result) == 2
        assert "src/main.py" in result
        assert "src/utils.py" in result

    def test_multiple_space_separated(self, sample_files):
        root, files = sample_files
        result = parse_intelligent_input("main.py utils.py", files, root)
        assert len(result) == 2

    def test_folder_name(self, sample_files):
        root, files = sample_files
        result = parse_intelligent_input("src", files, root)
        assert "src/main.py" in result
        assert "src/utils.py" in result

    def test_folder_path(self, sample_files):
        root, files = sample_files
        result = parse_intelligent_input("docs/guide.md", files, root)
        assert "docs/guide.md/index.md" in result

    def test_absolute_path(self, sample_files):
        root, files = sample_files
        abs_path = (root / "README.md").resolve()
        result = parse_intelligent_input(str(abs_path), files, root)
        assert "README.md" in result

    def test_partial_match(self, sample_files):
        root, files = sample_files
        result = parse_intelligent_input("main", files, root)
        assert "src/main.py" in result

    def test_extension_match(self, sample_files):
        root, files = sample_files
        result = parse_intelligent_input(".md", files, root)
        assert "README.md" in result
        assert "docs/guide.md/index.md" in result

    def test_paths_with_spaces_do_not_select_unrelated_files(self, tmp_path):
        requested = [
            "services/data/North Region Config_JSON_Consolidate_v1.81.json",
            "services/data/west desk config_consolidated json_v1.8.json",
            "services/data/east desk config_consolidated json_v18.json",
        ]
        unrelated = [
            "frontend/Settings/SettingsPanel.tsx",
            "frontend/InputForms/InputAccordion.tsx",
            "services/compare_search_algorithms.py",
        ]
        files = []
        for relative_path in requested + unrelated:
            path = tmp_path / relative_path
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text("content")
            files.append(
                SourceFile(
                    abs_path=path,
                    rel_path=Path(relative_path),
                    category="config_docs",
                    line_count=1,
                    size_bytes=7,
                    sha256="dummy",
                    lines=["content"],
                )
            )

        raw = "\n".join(requested)
        result = parse_intelligent_input(raw, files, tmp_path)

        assert result == requested
        assert not set(result).intersection(unrelated)

    def test_mixed_line_and_comma_input_preserves_spaces(self, tmp_path):
        requested = [
            "services/data/North Region Config_JSON_Consolidate_v1.81.json",
            "services/data/plain.json",
            "frontend/src/main.tsx",
        ]
        files = []
        for relative_path in requested:
            path = tmp_path / relative_path
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text("content")
            files.append(
                SourceFile(
                    abs_path=path,
                    rel_path=Path(relative_path),
                    category="config_docs",
                    line_count=1,
                    size_bytes=7,
                    sha256="dummy",
                    lines=["content"],
                )
            )

        raw = f"{requested[0]},\n{requested[1]}; {requested[2]}"
        result = parse_intelligent_input(raw, files, tmp_path)

        assert result == requested

    def test_combined_comma_space_and_line_separators_select_all_paths(self, tmp_path):
        requested = [
            "data/Sampled_master_files",
            "docs/master_data_import_runbook.md",
            "scripts/master_data_db.sh",
            "scripts/import_master_data.py",
            "scripts/create_master_data_postgres.sql",
            "data/path with spaces/reference data.json",
        ]
        files = []
        for relative_path in requested:
            path = tmp_path / relative_path
            if path.suffix:
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text("content")
                file_paths = [path]
            else:
                path.mkdir(parents=True, exist_ok=True)
                child = path / "sample.json"
                child.write_text("content")
                file_paths = [child]
            for file_path in file_paths:
                files.append(
                    SourceFile(
                        abs_path=file_path,
                        rel_path=file_path.relative_to(tmp_path),
                        category="config_docs",
                        line_count=1,
                        size_bytes=7,
                        sha256="dummy",
                        lines=["content"],
                    )
                )

        raw = (
            f"{tmp_path / requested[0]}, {tmp_path / requested[1]}, "
            f"{tmp_path / requested[2]} {tmp_path / requested[3]} "
            f"{tmp_path / requested[4]}\n{tmp_path / requested[5]}"
        )
        result = parse_intelligent_input(raw, files, tmp_path)

        assert result == [
            "data/Sampled_master_files/sample.json",
            "docs/master_data_import_runbook.md",
            "scripts/master_data_db.sh",
            "scripts/import_master_data.py",
            "scripts/create_master_data_postgres.sql",
            "data/path with spaces/reference data.json",
        ]

    def test_unresolved_text_does_not_become_substring_search(self, sample_files):
        root, files = sample_files
        result = parse_intelligent_input("read main documentation", files, root)
        assert result == []


class TestFilterFilesByPaths:
    """Tests for filter_files_by_paths function."""

    def test_empty_paths(self, sample_files):
        root, files = sample_files
        matched, norm, missing = filter_files_by_paths(files, root, [])
        assert matched == files
        assert norm == []
        assert missing == []

    def test_exact_rel_path(self, sample_files):
        root, files = sample_files
        matched, norm, missing = filter_files_by_paths(files, root, ["src/main.py"])
        assert len(matched) == 1
        assert matched[0].rel_path.as_posix() == "src/main.py"
        assert norm == ["src/main.py"]
        assert missing == []

    def test_folder_path(self, sample_files):
        root, files = sample_files
        matched, norm, missing = filter_files_by_paths(files, root, ["src"])
        assert len(matched) == 2
        assert {f.rel_path.as_posix() for f in matched} == {"src/main.py", "src/utils.py"}

    def test_nonexistent_path(self, sample_files):
        root, files = sample_files
        matched, norm, missing = filter_files_by_paths(files, root, ["nonexistent"])
        assert matched == []
        assert missing == ["nonexistent"]

    def test_mixed_existing_nonexisting(self, sample_files):
        root, files = sample_files
        matched, norm, missing = filter_files_by_paths(files, root, ["src", "nonexistent"])
        assert len(matched) == 2
        assert missing == ["nonexistent"]

    def test_absolute_path(self, sample_files):
        root, files = sample_files
        abs_path = str((root / "README.md").resolve())
        matched, norm, missing = filter_files_by_paths(files, root, [abs_path])
        assert len(matched) == 1
        assert matched[0].rel_path.as_posix() == "README.md"

    def test_filename_only(self, sample_files):
        root, files = sample_files
        matched, norm, missing = filter_files_by_paths(files, root, ["main.py"])
        assert len(matched) == 1
        assert matched[0].rel_path.as_posix() == "src/main.py"

    def test_duplicate_paths(self, sample_files):
        root, files = sample_files
        matched, norm, missing = filter_files_by_paths(files, root, ["src", "src"])
        # Should not duplicate files
        assert len(matched) == 2


class TestNormalizeSelectionPaths:
    """Tests for _normalize_selection_paths."""

    def test_absolute_path(self, sample_files):
        root, _ = sample_files
        abs_path = str((root / "README.md").resolve())
        norm = _normalize_selection_paths([abs_path], root)
        assert norm == ["README.md"]

    def test_relative_path(self, sample_files):
        root, _ = sample_files
        norm = _normalize_selection_paths(["src/main.py"], root)
        assert norm == ["src/main.py"]

    def test_trailing_slash(self, sample_files):
        root, _ = sample_files
        norm = _normalize_selection_paths(["src/"], root)
        assert norm == ["src"]

    def test_empty_string(self, sample_files):
        root, _ = sample_files
        norm = _normalize_selection_paths([""], root)
        assert norm == []


class TestInteractiveSelection:
    """Integration tests for interactive selection via monkeypatching."""

    def test_path_selection_interactive(self, sample_files, monkeypatch):
        """Test that interactive path selection works (mock input)."""
        root, files = sample_files
        exporter = CodeExporter()
        exporter._questionary_available = False  # force numbered-list fallback
        # Simulate user choosing mode 3, entering path "src", then confirming deselection
        inputs = iter(["3", "src", "c"])
        monkeypatch.setattr("builtins.input", lambda _: next(inputs))
        # Mock filter_files_by_paths to verify correct arguments
        from build_ai_context import cli_ui

        called_with = []
        original_filter = exporter.filter_files_by_paths

        def mock_filter(*args, **kwargs):
            called_with.append((args, kwargs))
            return original_filter(*args, **kwargs)

        monkeypatch.setattr(exporter, "filter_files_by_paths", mock_filter)

        selected, metadata = cli_ui.interactive_select_files(exporter, files, root)
        # Ensure filter_files_by_paths was called with correct order
        assert len(called_with) == 1
        args, kwargs = called_with[0]
        # args should be (all_files, root, path_prefixes)
        assert args[0] == files
        assert args[1] == root
        assert isinstance(args[2], list)
        # Should have selected the two python files
        assert len(selected) == 2
        assert metadata["selection_mode"] == "path"


class TestCategorySelection:
    """Tests for interactive category selection."""

    def test_select_categories_interactive_with_questionary(self, sample_files, monkeypatch):
        """Test category selection when questionary is available."""
        pytest.importorskip("questionary")
        root, files = sample_files
        exporter = CodeExporter()
        # Mock questionary
        mock_questionary = type(
            "MockQuestionary",
            (),
            {
                "Choice": lambda self, title, value: (title, value),
                "checkbox": lambda self, title, choices: type(
                    "MockCheckbox", (), {"ask": lambda self: ["python", "config_docs"]}
                )(),
            },
        )()
        exporter._questionary_available = True
        exporter._questionary = mock_questionary

        from build_ai_context.cli_ui import select_categories_interactive

        result = select_categories_interactive(exporter, files)
        assert result == ["python", "config_docs"]

    def test_select_categories_interactive_without_questionary(self, sample_files, monkeypatch):
        """Test category selection without questionary (fallback)."""
        root, files = sample_files
        exporter = CodeExporter()
        exporter._questionary_available = False

        # Simulate user entering "python, config_docs"
        inputs = iter(["python, config_docs"])
        monkeypatch.setattr("builtins.input", lambda _: next(inputs))

        from build_ai_context.cli_ui import select_categories_interactive

        result = select_categories_interactive(exporter, files)
        assert set(result) == {"python", "config_docs"}

    def test_select_categories_interactive_all(self, sample_files, monkeypatch):
        """Test selecting all categories by pressing Enter."""
        root, files = sample_files
        exporter = CodeExporter()
        exporter._questionary_available = False

        inputs = iter([""])  # empty input selects all
        monkeypatch.setattr("builtins.input", lambda _: next(inputs))

        from build_ai_context.cli_ui import select_categories_interactive

        result = select_categories_interactive(exporter, files)
        # Should return all detected categories
        summary = exporter.summarize_by_category(files)
        expected = sorted(summary.keys())
        assert result == expected

    def test_select_categories_interactive_numbers(self, sample_files, monkeypatch):
        """Test selecting categories by numbers."""
        root, files = sample_files
        exporter = CodeExporter()
        exporter._questionary_available = False

        inputs = iter(["1,2"])  # select first two categories
        monkeypatch.setattr("builtins.input", lambda _: next(inputs))

        from build_ai_context.cli_ui import select_categories_interactive

        result = select_categories_interactive(exporter, files)
        summary = exporter.summarize_by_category(files)
        expected = sorted(summary.keys())[:2]
        assert result == expected

    def test_select_categories_interactive_numbers(self, sample_files, monkeypatch):
        """Test selecting categories by numbers."""
        root, files = sample_files
        exporter = CodeExporter()
        exporter._questionary_available = False

        inputs = iter(["1,2"])  # select first two categories
        monkeypatch.setattr("builtins.input", lambda _: next(inputs))

        from build_ai_context.cli_ui import select_categories_interactive

        result = select_categories_interactive(exporter, files)
        summary = exporter.summarize_by_category(files)
        expected = sorted(summary.keys())[:2]
        assert result == expected


class TestGeneratedFilesTraversal:
    def test_generated_files_directory_is_pruned_without_gitignore(self, tmp_path):
        generated = tmp_path / ".gen_files"
        generated.mkdir()
        (generated / "bundle.txt").write_text("generated")
        (tmp_path / "app.py").write_text("print('included')")
        files, skipped = scan_supported_files(tmp_path, skip_secret_files=True)
        assert [item.rel_path.as_posix() for item in files] == ["app.py"]
        assert skipped["default_excluded_dir"] == 1


class TestGitignoreAwareTraversal:
    """Regression coverage for pruning and nested repository ignore rules."""

    def test_root_gitignore_prunes_ignored_repository_before_descent(self, tmp_path, monkeypatch):
        included = tmp_path / "frontend"
        ignored = tmp_path / "unused-repo"
        included.mkdir()
        ignored.mkdir()
        (included / "app.ts").write_text("export const app = true")
        (ignored / "never-read.py").write_text("raise AssertionError")
        (tmp_path / ".gitignore").write_text("unused-repo/\n")

        original_read = Path.read_text

        def guarded_read(path, *args, **kwargs):
            if path.name == "never-read.py":
                raise AssertionError("ignored repository was traversed")
            return original_read(path, *args, **kwargs)

        monkeypatch.setattr(Path, "read_text", guarded_read)
        files, skipped = scan_supported_files(tmp_path, skip_secret_files=True)

        assert [item.rel_path.as_posix() for item in files] == ["frontend/app.ts"]
        assert skipped[".gitignore"] == 1

    def test_nested_gitignore_is_applied_within_each_repository(self, tmp_path):
        repo = tmp_path / "backend"
        generated = repo / "generated"
        generated.mkdir(parents=True)
        (repo / ".gitignore").write_text("generated/\n")
        (repo / "main.py").write_text("print('included')")
        (generated / "large.py").write_text("print('ignored')")

        files, skipped = scan_supported_files(tmp_path, skip_secret_files=True)

        assert [item.rel_path.as_posix() for item in files] == ["backend/main.py"]
        assert skipped[".gitignore"] == 1


class TestForceIgnoredTraversal:
    def test_explicit_ignored_generated_path_can_be_scanned(self, tmp_path):
        generated = tmp_path / ".gen_files" / "git_commit_exports" / "run"
        generated.mkdir(parents=True)
        (generated / "history.txt").write_text("commit history")
        (tmp_path / ".gitignore").write_text(".gen_files/**\n")
        (tmp_path / "app.py").write_text("print('normal')")

        files, skipped = scan_supported_files(
            tmp_path,
            skip_secret_files=True,
            force_ignored_paths=[str(generated)],
        )

        assert [item.rel_path.as_posix() for item in files] == [
            ".gen_files/git_commit_exports/run/history.txt",
            "app.py",
        ]
        assert skipped.get("default_excluded_dir", 0) == 0

    def test_force_ignored_is_limited_to_requested_paths(self, tmp_path):
        requested = tmp_path / ".gen_files" / "requested"
        unrelated = tmp_path / ".gen_files" / "unrelated"
        requested.mkdir(parents=True)
        unrelated.mkdir(parents=True)
        (requested / "include.txt").write_text("include")
        (unrelated / "exclude.txt").write_text("exclude")

        files, _ = scan_supported_files(
            tmp_path,
            skip_secret_files=True,
            force_ignored_paths=[str(requested)],
        )

        assert [item.rel_path.as_posix() for item in files] == [".gen_files/requested/include.txt"]

    def test_absolute_forced_paths_match_shared_ignored_workspace(self):
        root = Path("ide/testdata/workspaces/forced-paths").resolve()
        alpha = root / "outputs" / "alpha"
        beta = root / "outputs" / "beta"

        files, _ = scan_supported_files(
            root,
            skip_secret_files=True,
            force_ignored_paths=[str(alpha), str(beta)],
            force_include_formats=[".sqlite3"],
        )
        selected, _, missing = filter_files_by_paths(files, root, [str(alpha), str(beta)])

        assert not missing
        assert [item.rel_path.as_posix() for item in selected] == [
            "outputs/alpha/alpha.py",
            "outputs/beta/beta.py",
            "outputs/beta/cache.sqlite3",
        ]

    def test_multiple_absolute_paths_do_not_resolve_each_source_per_path(self, monkeypatch):
        root = Path("ide/testdata/workspaces/forced-paths").resolve()
        alpha = root / "outputs" / "alpha"
        beta = root / "outputs" / "beta"
        files, _ = scan_supported_files(
            root,
            skip_secret_files=True,
            force_ignored_paths=[str(alpha), str(beta)],
            force_include_formats=[".sqlite3"],
        )
        source_paths = {item.abs_path for item in files}
        original_resolve = Path.resolve
        resolved_sources = []

        def tracked_resolve(path, *args, **kwargs):
            if path in source_paths:
                resolved_sources.append(path)
            return original_resolve(path, *args, **kwargs)

        monkeypatch.setattr(Path, "resolve", tracked_resolve)
        selected, _, missing = filter_files_by_paths(files, root, [str(alpha), str(beta)])

        assert not missing
        assert len(selected) == 3
        assert len(resolved_sources) <= len(files)

    def test_force_ignored_does_not_bypass_secret_safety(self, tmp_path):
        generated = tmp_path / ".gen_files" / "requested"
        generated.mkdir(parents=True)
        (generated / ".env").write_text("TOKEN=secret")
        (generated / "safe.txt").write_text("safe")

        files, skipped = scan_supported_files(
            tmp_path,
            skip_secret_files=True,
            force_ignored_paths=[str(generated)],
        )

        assert [item.rel_path.as_posix() for item in files] == [".gen_files/requested/safe.txt"]
        assert sum(skipped.values()) == 1


if __name__ == "__main__":
    pytest.main([__file__])


def test_expand_explicit_path_inputs_splits_quoted_existing_directories(tmp_path):
    from build_ai_context.scanner import expand_explicit_path_inputs

    first = tmp_path / "ignored output one"
    second = tmp_path / "ignored-output-two"
    first.mkdir()
    second.mkdir()

    assert expand_explicit_path_inputs([f"{first} {second}"], tmp_path) == [
        str(first),
        str(second),
    ]


class TestFinalSetExclusions:
    def test_excludes_folder_and_normalized_formats(self, sample_files):
        root, files = sample_files
        kept, paths, formats = exclude_files(files, root, ["docs"], ["py", "*.PY", ".py"])
        assert [item.rel_path.as_posix() for item in kept] == ["README.md"]
        assert paths == ["docs/guide.md/index.md"]
        assert formats == [".py"]

    def test_exclusions_only_apply_to_supplied_final_set(self, sample_files):
        root, files = sample_files
        selected = [item for item in files if item.rel_path.as_posix().startswith("src/")]
        kept, paths, formats = exclude_files(selected, root, ["README.md"], [".md"])
        assert [item.rel_path.as_posix() for item in kept] == [
            "src/main.py",
            "src/utils.py",
        ]
        assert paths == ["README.md"]
        assert formats == [".md"]


def test_scan_supports_log_and_jsonl_files(tmp_path):
    (tmp_path / "app.log").write_text("startup complete\n")
    (tmp_path / "events.jsonl").write_text('{"event":"startup"}\n')

    files, skipped = scan_supported_files(tmp_path, skip_secret_files=True)

    assert [(item.rel_path.as_posix(), item.category) for item in files] == [
        ("app.log", "config_docs"),
        ("events.jsonl", "config_docs"),
    ]
    assert skipped == {}


def test_gitignored_log_still_requires_force_ignored(tmp_path):
    (tmp_path / ".gitignore").write_text("*.log\n")
    (tmp_path / "app.log").write_text("startup complete\n")

    files, _ = scan_supported_files(tmp_path, skip_secret_files=True)
    assert files == []

    forced, _ = scan_supported_files(
        tmp_path,
        skip_secret_files=True,
        force_ignored_paths=["app.log"],
    )
    assert [item.rel_path.as_posix() for item in forced] == ["app.log"]


def test_scan_supports_gzip_as_base64_with_original_hash(tmp_path):
    import base64
    import gzip
    import hashlib

    payload = b"historic changelog\nversion 1.4.0\n"
    archive = tmp_path / "history.md.gz"
    archive.write_bytes(gzip.compress(payload, mtime=0))

    files, skipped = scan_supported_files(tmp_path, skip_secret_files=True)

    assert skipped == {}
    assert len(files) == 1
    source = files[0]
    assert source.encoding == "base64"
    assert base64.b64decode("".join(source.lines)) == archive.read_bytes()
    assert source.size_bytes == len(archive.read_bytes())
    assert source.sha256 == hashlib.sha256(archive.read_bytes()).hexdigest()


def test_scan_supports_pdf_as_base64_with_original_hash(tmp_path):
    """PDF bytes are preserved as Base64 for readable text bundles."""
    import base64
    import hashlib

    content = b"%PDF-1.7\n\x00binary-pdf-content\n%%EOF\n"
    pdf = tmp_path / "report.pdf"
    pdf.write_bytes(content)

    files, skipped = scan_supported_files(tmp_path, skip_secret_files=True)

    assert skipped.get("binary", 0) == 0
    assert len(files) == 1
    source = files[0]
    assert source.rel_path == Path("report.pdf")
    assert source.encoding == "base64"
    assert base64.b64decode("".join(source.lines)) == content
    assert source.size_bytes == len(content)
    assert source.sha256 == hashlib.sha256(content).hexdigest()


def test_force_include_formats_adds_unknown_text_and_binary_files(tmp_path):
    """Explicit formats include unknown text and binary files without changing defaults."""
    rust = tmp_path / "main.rs"
    database = tmp_path / "cache.sqlite3"
    other = tmp_path / "asset.unknown"
    rust.write_text("fn main() {}\n")
    database.write_bytes(b"SQLite format 3\x00\x01\x02")
    other.write_text("ignore me\n")

    files, skipped = scan_supported_files(
        tmp_path,
        skip_secret_files=True,
        force_include_formats=["rs", "*.sqlite3"],
    )

    by_name = {source.rel_path.name: source for source in files}
    assert set(by_name) == {"main.rs", "cache.sqlite3"}
    assert by_name["main.rs"].encoding == "text"
    assert by_name["cache.sqlite3"].encoding == "base64"
    assert skipped["unsupported_type"] == 1


def test_force_include_formats_does_not_bypass_ignore_or_secret_rules(tmp_path):
    """Format overrides do not weaken path and secret protections."""
    (tmp_path / ".gitignore").write_text("ignored.rs\n")
    (tmp_path / "ignored.rs").write_text("fn ignored() {}\n")
    (tmp_path / ".env.rs").write_text("TOKEN=secret\n")

    files, _ = scan_supported_files(
        tmp_path,
        skip_secret_files=True,
        force_include_formats=[".rs"],
    )

    assert files == []


def test_metadata_only_scan_preserves_bytes_without_materializing_content_lines(tmp_path):
    """Compressed scanning keeps exact bytes but avoids large decoded/Base64 line lists."""
    import hashlib

    text = tmp_path / "large.json"
    binary = tmp_path / "cache.sqlite3"
    text_bytes = (b'{"value": 1}\n' * 5000)
    binary_bytes = b"SQLite format 3\x00" + bytes(range(256)) * 1000
    text.write_bytes(text_bytes)
    binary.write_bytes(binary_bytes)

    files, _ = scan_supported_files(
        tmp_path,
        skip_secret_files=True,
        force_include_formats=[".sqlite3"],
        metadata_only=True,
    )

    by_name = {source.rel_path.name: source for source in files}
    assert by_name["large.json"].lines == []
    assert by_name["large.json"].line_count == 5000
    assert by_name["large.json"].snapshot_bytes == text_bytes
    assert by_name["cache.sqlite3"].lines == []
    encoded_size = ((len(binary_bytes) + 2) // 3) * 4
    assert by_name["cache.sqlite3"].line_count == (encoded_size + 75) // 76
    assert by_name["cache.sqlite3"].sha256 == hashlib.sha256(binary_bytes).hexdigest()


def _shared_path_input_cases():
    import json

    testdata = Path(__file__).resolve().parents[1] / "ide" / "testdata"
    spec = json.loads((testdata / "path-input-cases.json").read_text(encoding="utf-8"))
    return (testdata / spec["workspace"]).resolve(), spec["cases"]


@pytest.mark.parametrize("case", _shared_path_input_cases()[1], ids=lambda case: case["name"])
def test_expand_explicit_path_inputs_matches_shared_cases(case):
    from build_ai_context.scanner import expand_explicit_path_inputs

    ws, _ = _shared_path_input_cases()
    fill = lambda text: text.replace("{ws}", str(ws))
    assert expand_explicit_path_inputs([fill(case["input"])], ws) == [fill(v) for v in case["expected"]]


GITIGNORE_CASES = json.loads(
    (Path(__file__).parents[1] / "ide/testdata/gitignore-cases.json").read_text(encoding="utf-8")
)["cases"]


@pytest.mark.parametrize("case", GITIGNORE_CASES, ids=lambda case: case["name"])
def test_gitignore_cases(tmp_path, case):
    for name, body in case["files"].items():
        path = tmp_path / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(body or "x\n", encoding="utf-8")
    root = tmp_path / case.get("root", "")
    if "ignorecase" in case:
        for words in (["init", "-q"], ["config", "core.ignorecase", str(case["ignorecase"]).lower()]):
            subprocess.run(["git", "-C", str(tmp_path), *words], check=True)
    files, _ = scan_supported_files(
        root,
        skip_secret_files=True,
        force_ignored_paths=case.get("force", []),
        prune_paths=case.get("exclude", []),
        exclude_formats=case.get("exclude_formats", []),
    )
    wanted = {name for name in case["files"] if name.endswith(".txt")} - set(case["ignored"])
    wanted = {(tmp_path / name).relative_to(root).as_posix() for name in wanted}
    assert {f.rel_path.as_posix() for f in files if f.rel_path.suffix == ".txt"} == wanted
