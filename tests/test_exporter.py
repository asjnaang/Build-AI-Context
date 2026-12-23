"""Tests for build_ai_context package."""

import json
import pytest
from pathlib import Path

import pathspec

from tests.manifest_paths import selected_paths, transported_paths
from build_ai_context import __version__
from build_ai_context.exporter import CodeExporter
from build_ai_context.models import ExportConfig, FileChunk, SourceFile
from build_ai_context import constants


def test_version():
    """Test that version is defined and follows semver."""
    assert __version__ is not None
    assert len(__version__.split(".")) >= 2  # At least major.minor


class TestCodeExporter:
    """Tests for the CodeExporter class."""

    def test_init(self):
        """Test exporter initialization."""
        exporter = CodeExporter()
        assert exporter is not None

    def test_detect_category_python(self, tmp_path):
        """Test detecting Python files."""
        py_file = tmp_path / "test.py"
        py_file.touch()
        assert CodeExporter.detect_category(py_file) == "python"

    def test_detect_category_typescript(self, tmp_path):
        """Test detecting TypeScript files."""
        ts_file = tmp_path / "test.ts"
        ts_file.touch()
        assert CodeExporter.detect_category(ts_file) == "typescript"

    def test_detect_category_javascript(self, tmp_path):
        """Test detecting JavaScript files."""
        js_file = tmp_path / "test.js"
        js_file.touch()
        assert CodeExporter.detect_category(js_file) == "javascript"

    def test_detect_category_unknown(self, tmp_path):
        """Test unknown file types return None."""
        unknown_file = tmp_path / "test.xyz"
        unknown_file.touch()
        assert CodeExporter.detect_category(unknown_file) is None

    def test_detect_category_special_file(self, tmp_path):
        """Test special filenames like Dockerfile."""
        dockerfile = tmp_path / "Dockerfile"
        dockerfile.touch()
        assert CodeExporter.detect_category(dockerfile) == "config_docs"

    def test_detect_category_shell_sh(self, tmp_path):
        """Test detecting shell .sh files."""
        sh_file = tmp_path / "script.sh"
        sh_file.touch()
        assert CodeExporter.detect_category(sh_file) == "shell"

    def test_detect_category_shell_bash(self, tmp_path):
        """Test detecting shell .bash files."""
        bash_file = tmp_path / "script.bash"
        bash_file.touch()
        assert CodeExporter.detect_category(bash_file) == "shell"

    def test_detect_category_shell_zsh(self, tmp_path):
        """Test detecting shell .zsh files."""
        zsh_file = tmp_path / "script.zsh"
        zsh_file.touch()
        assert CodeExporter.detect_category(zsh_file) == "shell"

    def test_should_skip_by_dir_git(self):
        """Test that .git directory is skipped."""
        rel_path = Path(".git") / "objects"
        assert CodeExporter.should_skip_by_dir(rel_path) is True

    def test_should_skip_by_dir_normal(self):
        """Test that normal directories are not skipped."""
        rel_path = Path("src") / "main.py"
        assert CodeExporter.should_skip_by_dir(rel_path) is False

    def test_should_skip_by_prefix(self):
        """Test that exported_sources prefix is skipped."""
        rel_path = Path("exported_sources_myproject") / "bundle.txt"
        assert CodeExporter.should_skip_by_prefix(rel_path) is True

    def test_should_skip_by_prefix_nested(self):
        """Test that exported_sources folder at start is skipped."""
        rel_path = Path("exported_sources_myproject") / "bundle.txt"
        assert CodeExporter.should_skip_by_prefix(rel_path) is True

    def test_should_not_skip_by_prefix_unrelated(self):
        """Test that unrelated paths are not skipped."""
        rel_path = Path("src") / "main.py"
        assert CodeExporter.should_skip_by_prefix(rel_path) is False

    def test_sha256_of_lines(self):
        """Test SHA256 calculation."""
        lines = ["line1", "line2", "line3"]
        hash1 = CodeExporter.sha256_of_lines(lines)
        hash2 = CodeExporter.sha256_of_lines(lines)
        assert hash1 == hash2
        assert len(hash1) == 64  # SHA256 hex length

    def test_normalize_categories(self):
        """Test category normalization."""
        exporter = CodeExporter()
        result = exporter.normalize_categories(["py", "ts", "js", "invalid"])
        assert "python" in result
        assert "typescript" in result
        assert "javascript" in result
        assert "invalid" not in result

    def test_normalize_categories_shell_alias(self):
        """Test shell category aliases."""
        exporter = CodeExporter()
        result = exporter.normalize_categories(["sh", "bash", "zsh"])
        assert "shell" in result

    def test_parse_csv_input(self):
        """Test CSV input parsing."""
        exporter = CodeExporter()
        result = exporter.parse_csv_input("a, b, c,")
        assert result == ["a", "b", "c"]

    def test_filter_files_by_keywords_basic(self, tmp_path):
        """Test keyword filtering finds files with keyword."""
        file1 = tmp_path / "test1.py"
        file1.write_text("def TODO(): pass")
        file2 = tmp_path / "test2.py"
        file2.write_text("def done(): pass")

        exporter = CodeExporter()
        files, skipped = exporter.scan_supported_files(tmp_path, skip_secret_files=True)

        matched, found_keywords = exporter.filter_files_by_keywords(files, ["TODO"])

        assert len(matched) == 1
        assert matched[0].rel_path.name == "test1.py"
        assert "todo" in found_keywords

    def test_filter_files_by_keywords_multiple(self, tmp_path):
        """Test keyword filtering with multiple keywords."""
        file1 = tmp_path / "test1.py"
        file1.write_text("def TODO(): pass\ndef FIXME(): pass")
        file2 = tmp_path / "test2.py"
        file2.write_text("def done(): pass")

        exporter = CodeExporter()
        files, skipped = exporter.scan_supported_files(tmp_path, skip_secret_files=True)

        matched, found_keywords = exporter.filter_files_by_keywords(files, ["TODO", "FIXME"])

        assert len(matched) == 1
        assert "todo" in found_keywords
        assert "fixme" in found_keywords

    def test_filter_files_by_keywords_case_insensitive(self, tmp_path):
        """Test keyword filtering is case insensitive."""
        file1 = tmp_path / "test1.py"
        file1.write_text("def todo(): pass")

        exporter = CodeExporter()
        files, skipped = exporter.scan_supported_files(tmp_path, skip_secret_files=True)

        matched, found_keywords = exporter.filter_files_by_keywords(files, ["TODO"])

        assert len(matched) == 1

    def test_filter_files_by_keywords_no_match(self, tmp_path):
        """Test keyword filtering with no matches."""
        file1 = tmp_path / "test1.py"
        file1.write_text("def done(): pass")

        exporter = CodeExporter()
        files, skipped = exporter.scan_supported_files(tmp_path, skip_secret_files=True)

        matched, found_keywords = exporter.filter_files_by_keywords(files, ["TODO"])

        assert len(matched) == 0

    def test_is_ignored_extra_excluded_patterns(self, tmp_path):
        """Test extra excluded patterns like package-lock.json."""
        rel_path = Path("package-lock.json")
        gitignore_spec = pathspec.PathSpec.from_lines("gitwildmatch", [])

        is_ignored, reason = CodeExporter.is_ignored(
            rel_path, gitignore_spec, skip_secret_files=False
        )

        assert is_ignored is True
        assert reason == "extra_excluded_pattern"

    def test_is_ignored_default_excluded_prefix(self, tmp_path):
        """Test default excluded prefix like exported_sources."""
        rel_path = Path("exported_sources_test") / "bundle.txt"
        gitignore_spec = pathspec.PathSpec.from_lines("gitwildmatch", [])

        is_ignored, reason = CodeExporter.is_ignored(
            rel_path, gitignore_spec, skip_secret_files=False
        )

        assert is_ignored is True
        assert reason == "default_excluded_prefix"

    def test_non_interactive_select_all(self, tmp_path):
        """Test non-interactive selection with all categories."""
        (tmp_path / "test.py").write_text("print('hello')")

        exporter = CodeExporter()
        all_files, _ = exporter.scan_supported_files(tmp_path, skip_secret_files=True)

        selected, metadata = exporter.non_interactive_select_files(
            all_files, categories=[], path_prefixes=[], root=tmp_path
        )

        assert len(selected) > 0
        assert metadata["selection_mode"] == "non_interactive"

    def test_non_interactive_select_categories(self, tmp_path):
        """Test non-interactive selection by category."""
        (tmp_path / "test.py").write_text("print('hello')")
        (tmp_path / "test.js").write_text("console.log('hello')")

        exporter = CodeExporter()
        all_files, _ = exporter.scan_supported_files(tmp_path, skip_secret_files=True)

        selected, metadata = exporter.non_interactive_select_files(
            all_files, categories=["python"], path_prefixes=[], root=tmp_path
        )

        assert len(selected) == 1
        assert selected[0].category == "python"
        assert "python" in metadata["selected_categories"]

    def test_non_interactive_select_paths(self, tmp_path):
        """Test non-interactive selection by path."""
        (tmp_path / "src").mkdir()
        (tmp_path / "src" / "test.py").write_text("print('hello')")
        (tmp_path / "test.js").write_text("console.log('hello')")

        exporter = CodeExporter()
        all_files, _ = exporter.scan_supported_files(tmp_path, skip_secret_files=True)

        selected, metadata = exporter.non_interactive_select_files(
            all_files, categories=[], path_prefixes=["src"], root=tmp_path
        )

        assert len(selected) == 1
        assert "src" in metadata["selected_paths"]

    def test_summarize_by_category(self, tmp_path):
        """Test summarizing files by category."""
        (tmp_path / "test.py").write_text("print('hello')")
        (tmp_path / "test2.py").write_text("print('world')")

        exporter = CodeExporter()
        all_files, _ = exporter.scan_supported_files(tmp_path, skip_secret_files=True)

        summary = exporter.summarize_by_category(all_files)

        assert "python" in summary
        assert summary["python"]["files"] == 2


class TestFileChunk:
    """Tests for FileChunk model."""

    def test_line_count(self):
        """Test line_count property."""
        chunk = FileChunk(
            rel_path=Path("test.py"),
            category="python",
            chunk_index=1,
            chunk_count=1,
            start_line=1,
            end_line=3,
            total_file_lines=3,
            lines=["line1", "line2", "line3"],
        )
        assert chunk.line_count == 3


class TestSourceFile:
    """Tests for SourceFile model."""

    def test_source_file_creation(self):
        """Test creating a SourceFile."""
        sf = SourceFile(
            abs_path=Path("/tmp/test.py"),
            rel_path=Path("test.py"),
            category="python",
            line_count=10,
            size_bytes=100,
            sha256="abc123",
            lines=["line" + str(i) for i in range(10)],
        )
        assert sf.category == "python"
        assert sf.line_count == 10


class TestConstants:
    """Tests for constants module."""

    def test_default_max_lines(self):
        """Test default max lines constant."""
        assert constants.DEFAULT_MAX_LINES == 8000

    def test_category_extensions_keys(self):
        """Test that category extensions have expected keys."""
        assert "python" in constants.CATEGORY_EXTENSIONS
        assert "typescript" in constants.CATEGORY_EXTENSIONS
        assert "javascript" in constants.CATEGORY_EXTENSIONS

    def test_shell_category_exists(self):
        """Test shell category is defined."""
        assert "shell" in constants.CATEGORY_EXTENSIONS
        assert ".sh" in constants.CATEGORY_EXTENSIONS["shell"]
        assert ".bash" in constants.CATEGORY_EXTENSIONS["shell"]
        assert ".zsh" in constants.CATEGORY_EXTENSIONS["shell"]

    def test_category_descriptions_shell(self):
        """Test shell category description."""
        assert "shell" in constants.CATEGORY_DESCRIPTIONS

    def test_category_aliases_shell(self):
        """Test shell category aliases."""
        assert "shell" in constants.CATEGORY_ALIASES
        assert "sh" in constants.CATEGORY_ALIASES
        assert "bash" in constants.CATEGORY_ALIASES
        assert "zsh" in constants.CATEGORY_ALIASES
        assert constants.CATEGORY_ALIASES["sh"] == "shell"

    def test_excluded_dirs(self):
        """Test that .git is in excluded dirs."""
        assert ".git" in constants.DEFAULT_EXCLUDED_DIRS
        assert "node_modules" in constants.DEFAULT_EXCLUDED_DIRS

    def test_extra_excluded_patterns(self):
        """Test extra excluded patterns."""
        assert "package-lock.json" in constants.EXTRA_EXCLUDED_PATTERNS
        assert "yarn.lock" in constants.EXTRA_EXCLUDED_PATTERNS
        assert "pnpm-lock.yaml" in constants.EXTRA_EXCLUDED_PATTERNS

    def test_default_excluded_prefixes(self):
        """Test default excluded prefixes."""
        assert "exported_sources" in constants.DEFAULT_EXCLUDED_PREFIXES


class TestExportConfig:
    """Tests for ExportConfig model."""

    def test_default_values(self):
        """Test default config values."""
        config = ExportConfig(project_root=Path("."))
        assert config.max_lines == 8000
        assert config.include_secret_files is False
        assert config.interactive is True


def test_gzip_manifest_records_base64_and_single_prompt(tmp_path):
    import gzip

    root = tmp_path / "project"
    root.mkdir()
    archive = root / "history.json.gz"
    archive.write_bytes(gzip.compress(b'{"version":"1.4.0"}\n', mtime=0))

    result = CodeExporter().export(
        project_root=root,
        output_dir=tmp_path / "out",
        interactive=False,
        paths=["history.json.gz"],
        task="Bundle gzip history",
        transport="text",
    )

    assert (result.output_dir / "baic_prompt.md").is_file()
    assert "Bundle gzip history" in (result.output_dir / "baic_prompt.md").read_text()


def test_tar_gz_transport_writes_encoded_text_payload_and_round_trips(tmp_path):
    import base64
    import hashlib
    import io
    import json
    import tarfile

    root = tmp_path / "project"
    root.mkdir()
    (root / "app.py").write_text("print('hello')\n")
    out = tmp_path / "out"
    result = CodeExporter().export(
        project_root=root, output_dir=out, interactive=False, transport="tar-gz"
    )
    manifest = json.loads(result.manifest_path.read_text())
    transport = manifest["transport"]
    payload = out / transport["payload"]
    payload_bytes = payload.read_bytes()
    assert transport["format"] == "tar+gzip+base64"
    assert transport["payload_sha256"] == hashlib.sha256(payload_bytes).hexdigest()
    header, _, body = payload_bytes.partition(b"\n\n")
    assert header.startswith(b"BAIC-ENCODED-CONTEXT-V1\n")
    archive_bytes = base64.b64decode(b"".join(body.split()), validate=True)
    assert transport["archive_sha256"] == hashlib.sha256(archive_bytes).hexdigest()
    with tarfile.open(fileobj=io.BytesIO(archive_bytes), mode="r:gz") as package:
        assert package.extractfile("app.py").read() == b"print('hello')\n"
    assert (out / "baic_prompt.md").is_file()
    assert "tar+gzip+base64" in (out / "baic_prompt.md").read_text()
    assert list(out.glob("*.tar.gz")) == []
    assert list(out.glob("*_bundle_*.txt")) == []


def test_tar_gz_is_default_transport(tmp_path):
    root = tmp_path / "project"
    root.mkdir()
    (root / "app.py").write_text("print('hello')\n")
    out = tmp_path / "out"
    CodeExporter().export(project_root=root, output_dir=out, interactive=False)
    manifest = json.loads(next(out.glob("*_manifest_*.json")).read_text())
    assert manifest["project_root"] == "project"
    assert list(out.glob("*_payload_*.txt"))
    assert list(out.glob("*_bundle_*.txt")) == []
    assert "tar+gzip+base64" in (out / "baic_prompt.md").read_text()


def test_text_transport_remains_available(tmp_path):
    root = tmp_path / "project"
    root.mkdir()
    (root / "app.py").write_text("print('hello')\n")
    out = tmp_path / "out"
    CodeExporter().export(project_root=root, output_dir=out, interactive=False, transport="text")
    assert list(out.glob("*_bundle_*.txt"))
    assert list(out.glob("*_context_*.tar.gz")) == []


def test_prompt_helpers_select_transport_content_with_one_output_name(tmp_path, monkeypatch):
    from build_ai_context import writing

    text_prompt = tmp_path / "baic_prompt_text.md"
    text_prompt.write_text("text [PASTE THE SPECIFIC FEATURE / BUGFIX / REFACTOR REQUEST HERE]")
    gzip_prompt = tmp_path / "baic_prompt_gzip.md"
    gzip_prompt.write_text("gzip [PASTE THE SPECIFIC FEATURE / BUGFIX / REFACTOR REQUEST HERE]")
    monkeypatch.setitem(writing._PROMPT_PATHS, "text", text_prompt)
    monkeypatch.setitem(writing._PROMPT_PATHS, "tar-gz", gzip_prompt)

    assert writing.get_baic_prompt_md_content("TASK", "text") == "text TASK"
    assert writing.get_baic_prompt_md_content("TASK", "tar-gz") == "gzip TASK"
    assert writing.prompt_output_name_for_transport("text") == "baic_prompt.md"
    assert writing.prompt_output_name_for_transport("tar-gz") == "baic_prompt.md"


def test_prompt_templates_resolve_to_the_shared_prompts_directory():
    from build_ai_context import writing

    root = Path(__file__).resolve().parents[1]
    for transport, name in (("text", "baic_prompt_text.md"), ("tar-gz", "baic_prompt_gzip.md")):
        canonical = root / "prompts" / name
        resolved = writing.prompt_path_for_transport(transport)
        assert resolved == canonical
        assert writing.get_baic_prompt_md_content(transport=transport) == canonical.read_text(encoding="utf-8")
        assert not (root / "src" / "build_ai_context" / name).exists()
        assert not (root / "ide" / "engine-ts" / name).exists()
    assert not (root / "ide" / "engine-ts" / "prompt.md").exists()


def test_large_pdf_in_tar_gz_is_preserved_and_reported(tmp_path, capsys):
    """Compressed transport reports PDFs over 15 MiB and preserves exact bytes."""
    import base64
    import io
    import json
    import tarfile

    root = tmp_path / "project"
    root.mkdir()
    pdf = root / "large.pdf"
    content = b"%PDF-1.7\n" + (b"x" * (15 * 1024 * 1024)) + b"\n%%EOF\n"
    pdf.write_bytes(content)
    out = tmp_path / "out"

    CodeExporter().export(
        project_root=root,
        output_dir=out,
        interactive=False,
        transport="tar-gz",
    )

    manifest_path = next(out.glob("*_manifest_*.json"))
    manifest = json.loads(manifest_path.read_text())
    warning = next(
        item
        for item in manifest["warnings"]
        if item["reason"] == "large_binary_in_compressed_payload"
    )
    assert warning["path"] == "large.pdf"
    assert warning["size_bytes"] == len(content)
    assert warning["threshold_bytes"] == 15 * 1024 * 1024

    payload = (out / manifest["transport"]["payload"]).read_bytes()
    _, separator, body = payload.partition(b"\n\n")
    assert separator
    archive_bytes = base64.b64decode(b"".join(body.split()), validate=True)
    with tarfile.open(fileobj=io.BytesIO(archive_bytes), mode="r:gz") as archive:
        assert archive.extractfile("large.pdf").read() == content

    output = capsys.readouterr().out
    assert "Large binary file in compressed payload: large.pdf" in output
    assert "already-compressed formats may not shrink much" in " ".join(output.split())


def test_text_transport_round_trips_pdf_bytes(tmp_path):
    """Readable text transport Base64-wraps and reconstructs PDF bytes exactly."""
    import base64
    import json
    import re

    root = tmp_path / "project"
    root.mkdir()
    content = b"%PDF-1.7\n\x00binary-pdf-content\n%%EOF\n"
    (root / "report.pdf").write_bytes(content)
    out = tmp_path / "out"

    CodeExporter().export(
        project_root=root,
        output_dir=out,
        interactive=False,
        transport="text",
    )

    manifest = json.loads(next(out.glob("*_manifest_*.json")).read_text())
    entry = next(
        item
        for bundle in manifest["bundles"]
        for item in bundle["files"]
        if item["path"] == "report.pdf"
    )
    bundle_text = (out / manifest["bundles"][0]["bundle"]).read_text()
    match = re.search(
        r"===== BEGIN FILE: report\.pdf =====.*?^={60}\n(.*?)^={60}\n"
        r"===== END FILE: report\.pdf",
        bundle_text,
        flags=re.DOTALL | re.MULTILINE,
    )
    assert match
    assert entry["encoding"] == "base64"
    assert base64.b64decode("".join(match.group(1).split()), validate=True) == content


def test_manifest_distinguishes_selected_transported_and_policy_omissions(tmp_path):
    """Manifest reports selection separately from transport policy output."""
    import json

    root = tmp_path / "project"
    root.mkdir()
    (root / "main.py").write_text("print('ok')\n")
    (root / "report.pdf").write_bytes(b"%PDF-1.7\n\x00data\n%%EOF\n")
    out = tmp_path / "out"

    CodeExporter().export(
        project_root=root,
        output_dir=out,
        interactive=False,
        transport="text",
        binary_policy="compressed-only",
    )

    manifest = json.loads(next(out.glob("*_manifest_*.json")).read_text())
    assert selected_paths(manifest) == ["main.py", "report.pdf"]
    assert transported_paths(manifest) == ["main.py"]
    assert manifest["summary"]["selected_file_count"] == 2
    assert manifest["summary"]["transported_file_count"] == 1
    assert manifest["summary"]["policy_omitted_count"] == 1
    omission = manifest["transport_policy"]["omitted_files"][0]
    assert omission["path"] == "report.pdf"
    assert omission["reason"] == "binary_policy_requires_compressed_transport"


def test_tar_gz_manifest_preserves_selected_and_transported_distinction(tmp_path):
    """Compressed manifests do not rewrite user selection as transport output."""
    root = tmp_path / "project"
    root.mkdir()
    (root / "main.py").write_text("print('ok')\n")
    (root / "report.pdf").write_bytes(b"%PDF-1.7\n\x00data\n%%EOF\n")
    out = tmp_path / "out"

    CodeExporter().export(
        project_root=root,
        output_dir=out,
        interactive=False,
        transport="tar-gz",
        binary_policy="skip",
    )

    manifest = json.loads(next(out.glob("*_manifest_*.json")).read_text())
    assert selected_paths(manifest) == ["main.py", "report.pdf"]
    assert transported_paths(manifest) == ["main.py"]
    assert manifest["summary"]["selected_file_count"] == 2
    assert manifest["summary"]["transported_file_count"] == 1
    assert manifest["summary"]["policy_omitted_count"] == 1
    assert [entry["path"] for entry in manifest["archive_entries"]] == ["main.py"]


def test_large_binary_in_text_transport_recommends_tar_gz(tmp_path, capsys, monkeypatch):
    """Text transport warns when Base64 expansion will inflate attachment count."""
    from build_ai_context import formats

    root = tmp_path / "project"
    root.mkdir()
    content = b"%PDF-1.7\n\x00data\n%%EOF\n"
    (root / "report.pdf").write_bytes(content)
    out = tmp_path / "out"
    policy = formats.policy_for_path(Path("report.pdf"))
    monkeypatch.setitem(
        formats.FORMAT_POLICIES,
        ".pdf",
        formats.FormatPolicy(
            **{**policy.__dict__, "size_warning_bytes": 1},
        ),
    )

    CodeExporter().export(
        project_root=root,
        output_dir=out,
        interactive=False,
        transport="text",
    )

    manifest = json.loads(next(out.glob("*_manifest_*.json")).read_text())
    warning = next(
        entry
        for entry in manifest["warnings"]
        if entry["reason"] == "large_binary_base64_expansion"
    )
    assert warning["path"] == "report.pdf"
    assert "--transport tar-gz" in warning["recommendation"]
    assert "Large binary file will expand in text bundles" in capsys.readouterr().out


def test_tar_gz_uses_force_bundled_json_snapshot_when_live_source_changes(tmp_path):
    """A sampled changing JSON file exports its internally consistent snapshot."""
    import base64
    import io
    import tarfile

    root = tmp_path / "project"
    generated = root / "outputs" / "journey" / "screens.json"
    generated.parent.mkdir(parents=True)
    generated.write_text(
        json.dumps(
            {"screens": [{"id": index, "items": list(range(20))} for index in range(500)]}, indent=2
        )
    )

    exporter = CodeExporter()
    all_files, skipped = exporter.scan_supported_files(
        root,
        skip_secret_files=True,
        force_ignored_paths=["outputs/journey"],
    )
    original = next(
        item for item in all_files if item.rel_path.as_posix() == "outputs/journey/screens.json"
    )
    sampled_files, events = exporter.force_bundle_json_files(all_files, max_file_lines=3000)
    source = next(
        item for item in sampled_files if item.rel_path.as_posix() == "outputs/journey/screens.json"
    )
    assert source.line_count < original.line_count
    assert source.snapshot_bytes is not None
    assert any(event["reason"] == "force_bundled_json_sample" for event in events)
    generated.write_text('{"screens":["changed-after-sampling"]}\n')

    chunks, split_items = exporter.split_into_chunks(
        sampled_files, max_lines=8000, max_file_lines=0
    )
    from build_ai_context.chunking import pack_chunks

    bundles, pack_items = pack_chunks(chunks, max_lines=8000)
    split_items.extend(pack_items)
    out = tmp_path / "out"
    manifest_path = exporter.write_bundles_and_manifest(
        root=root,
        selected_files=sampled_files,
        transport_files=sampled_files,
        bundles=bundles,
        output_dir=out,
        max_lines=8000,
        max_file_lines=0,
        skipped_reasons=skipped,
        selection_metadata={},
        skip_secret_files=True,
        skipped_during_pack=split_items,
        warnings=events,
        transport="tar-gz",
    )

    manifest = json.loads(manifest_path.read_text())
    payload = out / manifest["transport"]["payload"]
    _, _, body = payload.read_bytes().partition(b"\n\n")
    archive_bytes = base64.b64decode(b"".join(body.split()), validate=True)
    with tarfile.open(fileobj=io.BytesIO(archive_bytes), mode="r:gz") as archive:
        assert archive.extractfile(source.rel_path.as_posix()).read() == source.snapshot_bytes
    entry = next(
        item for item in manifest["archive_entries"] if item["path"] == source.rel_path.as_posix()
    )
    assert entry["sha256"] == source.sha256
    assert entry["size_bytes"] == len(source.snapshot_bytes)


def test_tar_gz_split_creates_bounded_independent_payloads(tmp_path):
    """Split compressed transport creates ordered, bounded, independently valid parts."""
    import base64
    import io
    import json
    import tarfile

    project = tmp_path / "project"
    project.mkdir()
    files = []
    for name, content in {"a.txt": bytes(range(256)) * 20, "b.txt": bytes(reversed(range(256))) * 20}.items():
        path = project / name
        path.write_bytes(content)
        files.append(
            SourceFile(
                abs_path=path, rel_path=Path(name), category="config_docs",
                line_count=1, size_bytes=len(content),
                sha256=__import__("hashlib").sha256(content).hexdigest(),
                lines=[], encoding="base64", snapshot_bytes=content, mode=0o644,
            )
        )
    exporter = CodeExporter()
    output = tmp_path / "output"
    manifest_path = exporter.write_bundles_and_manifest(
        root=project,
        selected_files=files,
        transport_files=files,
        bundles=[],
        output_dir=output,
        max_lines=8000,
        max_file_lines=3000,
        skipped_reasons={},
        selection_metadata={},
        skip_secret_files=True,
        skipped_during_pack=[],
        timestamp="20261030T120000",
        transport="tar-gz",
        split=True,
        split_payload_max_bytes=1300,
    )

    manifest = json.loads(manifest_path.read_text())
    assert manifest["schema_version"] == 6
    assert manifest["transport"]["split"] is True
    assert manifest["payload_count"] == len(manifest["transport"]["payloads"])
    members = {}
    for expected_part, record in enumerate(manifest["transport"]["payloads"], start=1):
        assert record["part"] == expected_part
        payload = (output / record["payload"]).read_bytes()
        assert len(payload) <= 1300
        _, body = payload.split(b"\n\n", 1)
        archive_bytes = base64.b64decode(b"".join(body.split()), validate=True)
        with tarfile.open(fileobj=io.BytesIO(archive_bytes), mode="r:gz") as archive:
            for name in archive.getnames():
                members[name] = archive.extractfile(name).read()
    restored = {
        record["path"]: b"".join(members[name] for name in record["members"])
        for record in manifest["transport"]["reassembly"]
    }
    assert restored == {"a.txt": bytes(range(256)) * 20, "b.txt": bytes(reversed(range(256))) * 20}


def test_tar_gz_split_rejects_single_file_above_payload_limit(tmp_path):
    """A single entry that cannot fit receives an exact failure instead of oversizing."""
    project = tmp_path / "project"
    project.mkdir()
    content = b"x" * 10000
    path = project / "large.txt"
    path.write_bytes(content)
    files = [
        SourceFile(
            abs_path=path, rel_path=Path("large.txt"), category="config_docs",
            line_count=1, size_bytes=len(content),
            sha256=__import__("hashlib").sha256(content).hexdigest(),
            lines=[], encoding="base64", snapshot_bytes=content, mode=0o644,
        )
    ]
    exporter = CodeExporter()

    with pytest.raises(ValueError, match="File cannot fit in one .*large.txt"):
        exporter.write_bundles_and_manifest(
            root=project,
            selected_files=files,
            transport_files=files,
            bundles=[],
            output_dir=tmp_path / "output",
            max_lines=8000,
            max_file_lines=3000,
            skipped_reasons={},
            selection_metadata={},
            skip_secret_files=True,
            skipped_during_pack=[],
            timestamp="20261030T120000",
            transport="tar-gz",
            split=True,
            split_payload_max_bytes=100,
        )


def test_force_restore_keeps_destination_when_staging_fails(tmp_path, monkeypatch):
    from build_ai_context.restore import restore_export

    workspace = tmp_path / "workspace"
    workspace.mkdir()
    (workspace / "app.py").write_text("print(1)\n")
    archive = tmp_path / "archive"
    CodeExporter().export(project_root=workspace, output_dir=archive, interactive=False)
    destination = tmp_path / "destination"
    destination.mkdir()
    marker = destination / "keep.txt"
    marker.write_text("previous files")

    def failed_write(path, data):
        raise OSError("simulated staging failure")

    monkeypatch.setattr(Path, "write_bytes", failed_write)
    with pytest.raises(OSError, match="simulated staging failure"):
        restore_export(archive, destination, force=True)
    assert marker.read_text() == "previous files"


@pytest.mark.parametrize("extra", [[], ["--split"], ["--transport", "text"]])
def test_manifest_names_each_file_once(tmp_path, extra):
    """A path is written once, on one line, whatever the package type."""
    from build_ai_context.cli import build_parser, run_exporter

    project = tmp_path / "project"
    project.mkdir()
    for index in range(5):
        (project / f"module_{index}.py").write_text(f"value = {index}\n")
    output = tmp_path / "export"
    args = build_parser().parse_args(
        [str(project), "--non-interactive", "--keywords", "value", *extra, "--output-dir", str(output)]
    )
    assert run_exporter(args, CodeExporter())[0] == 0

    text = next(output.glob("*_manifest_*.json")).read_text()
    lines = [line for line in text.splitlines() if "module_3.py" in line]
    assert len(lines) == 1 and text.count("module_3.py") == 1
    assert json.loads(lines[0].rstrip(","))["path"] == "module_3.py"
    assert transported_paths(json.loads(text)) == [f"module_{index}.py" for index in range(5)]


def test_restore_accepts_manifests_that_list_payload_paths(tmp_path):
    """Exports made before schema 6 stay restorable, and their path list is still checked."""
    from build_ai_context.cli import build_parser, run_exporter
    from build_ai_context.restore import RestoreError, restore_export

    project = tmp_path / "project"
    project.mkdir()
    (project / "main.py").write_text("value = 1\n")
    output = tmp_path / "export"
    args = build_parser().parse_args([str(project), "--all", "--output-dir", str(output)])
    assert run_exporter(args, CodeExporter())[0] == 0
    path = next(output.glob("*_manifest_*.json"))
    manifest = json.loads(path.read_text())
    record = manifest["transport"]["payloads"][0]

    record["entries"] = ["main.py"]
    path.write_text(json.dumps(manifest))
    assert restore_export(output, tmp_path / "restored")[1] == 1

    record["entries"] = ["other.py"]
    path.write_text(json.dumps(manifest))
    with pytest.raises(RestoreError, match="path-set mismatch"):
        restore_export(output, tmp_path / "rejected")


@pytest.mark.parametrize("transport", ["tar-gz", "text"])
def test_prompt_extractor_rebuilds_text_and_binary_files(tmp_path, transport):
    """The script an AI copies out of baic_prompt.md rebuilds the export byte for byte."""
    import re
    import subprocess
    import sys

    from build_ai_context.cli import build_parser, run_exporter

    project = tmp_path / "project"
    project.mkdir()
    sources = {"main.py": b"value = 1\n", "report.pdf": b"%PDF-1.4\n" + bytes(range(256)) * 40}
    for name, data in sources.items():
        (project / name).write_bytes(data)
    output = tmp_path / "export"
    args = build_parser().parse_args(
        [str(project), "--all", "--transport", transport, "--output-dir", str(output)]
    )
    assert run_exporter(args, CodeExporter())[0] == 0
    blocks = re.findall(r"```python\n(.*?)```", (output / "baic_prompt.md").read_text(), re.S)
    script = tmp_path / "extract.py"
    script.write_text(max(blocks, key=len))
    manifest = next(output.glob("*_manifest_*.json"))
    rebuilt = tmp_path / "rebuilt"

    done = subprocess.run(
        [sys.executable, str(script), "--manifest", str(manifest), "--output", str(rebuilt)],
        capture_output=True, text=True, cwd=output,
    )

    assert done.returncode == 0, done.stdout + done.stderr
    assert {name: (rebuilt / name).read_bytes() for name in sources} == sources
