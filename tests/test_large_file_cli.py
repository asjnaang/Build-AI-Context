"""Tests for oversized-file UX and non-interactive all-file exports."""
import json
import os
import pytest
from pathlib import Path

from tests.manifest_paths import selected_paths
from build_ai_context.cli import build_parser, run_exporter
from build_ai_context.cli_ui import select_oversized_files_for_inclusion
from build_ai_context.exporter import CodeExporter
from build_ai_context.models import SourceFile


def _source(tmp_path: Path, name: str, line_count: int) -> SourceFile:
    path = tmp_path / name
    lines = [f"line_{index}" for index in range(line_count)]
    path.write_text("\n".join(lines))
    return SourceFile(
        abs_path=path,
        rel_path=Path(name),
        category="python",
        line_count=line_count,
        size_bytes=path.stat().st_size,
        sha256="test",
        lines=lines,
    )


def test_all_flag_enables_non_interactive_export():
    args = build_parser().parse_args(["--all"])
    assert args.non_interactive is True
    assert args.select_all is True
    assert args.categories == []
    assert args.paths == []
    assert args.keywords == []


def test_oversized_prompt_enter_keeps_files_excluded(tmp_path, monkeypatch):
    source = _source(tmp_path, "large.py", 3001)
    exporter = CodeExporter()
    exporter._questionary_available = False
    monkeypatch.setattr("builtins.input", lambda _: "")

    selected = select_oversized_files_for_inclusion(
        [source],
        [{"path": "large.py", "reason": "large_file_exceeds_skip_threshold"}],
        exporter,
    )

    assert selected == []


def test_oversized_prompt_can_include_selected_file(tmp_path, monkeypatch):
    first = _source(tmp_path, "first.py", 3001)
    second = _source(tmp_path, "second.py", 3002)
    exporter = CodeExporter()
    exporter._questionary_available = False
    monkeypatch.setattr("builtins.input", lambda _: "2")

    selected = select_oversized_files_for_inclusion(
        [first, second],
        [
            {"path": "first.py", "reason": "large_file_exceeds_skip_threshold"},
            {"path": "second.py", "reason": "large_file_exceeds_skip_threshold"},
        ],
        exporter,
    )

    assert selected == [second]


def test_manifest_separates_included_warnings_from_actual_skips(tmp_path):
    project = tmp_path / "project"
    project.mkdir()
    warning_file = project / "warning.py"
    warning_file.write_text("\n".join(f"line_{index}" for index in range(1501)))
    skipped_file = project / "skipped.py"
    skipped_file.write_text("\n".join(f"line_{index}" for index in range(3001)))
    output = tmp_path / "output"
    args = build_parser().parse_args(
        [str(project), "--transport", "text", "--all", "--output-dir", str(output)]
    )

    result, _, _ = run_exporter(args, None)

    assert result == 0
    manifest = json.loads(next(output.glob("*_manifest_*.json")).read_text())
    assert manifest["summary"]["warning_count"] == 1
    assert manifest["summary"]["skipped_during_pack_count"] == 1
    assert manifest["warnings"][0]["path"] == "warning.py"
    assert manifest["warnings"][0]["reason"] == "large_file_warning"
    assert manifest["skipped_during_pack"][0]["path"] == "skipped.py"
    assert manifest["skipped_during_pack"][0]["reason"] == "large_file_exceeds_skip_threshold"
    bundle_text = "".join(path.read_text() for path in output.glob("*_bundle_*.txt"))
    assert "===== BEGIN FILE: warning.py =====" in bundle_text
    assert "===== BEGIN FILE: skipped.py =====" not in bundle_text


def test_interactive_export_can_force_include_oversized_file(tmp_path, monkeypatch):
    project = tmp_path / "project"
    project.mkdir()
    oversized = project / "oversized.py"
    oversized.write_text("\n".join(f"line_{index}" for index in range(3001)))
    output = tmp_path / "output"
    args = build_parser().parse_args(
        [str(project), "--transport", "text", "--output-dir", str(output)]
    )

    def select_all(_exporter, files, _root):
        return list(files), {
            "selection_mode": "all",
            "selected_categories": [],
            "selected_paths": [],
            "name_filters": [],
            "missing_paths": [],
        }

    monkeypatch.setattr("build_ai_context.cli.render_category_table", lambda *_: None)
    monkeypatch.setattr("build_ai_context.cli.render_folder_table", lambda *_: None)
    monkeypatch.setattr("build_ai_context.cli.interactive_select_files", select_all)
    monkeypatch.setattr(
        "build_ai_context.cli.select_oversized_files_for_inclusion",
        lambda files, _items, _exporter: list(files),
    )

    result, _, _ = run_exporter(args, None)

    assert result == 0
    manifest = json.loads(next(output.glob("*_manifest_*.json")).read_text())
    assert manifest["summary"]["skipped_during_pack_count"] == 0
    assert manifest["skipped_during_pack"] == []
    assert manifest["warnings"][0]["path"] == "oversized.py"
    bundle_text = "".join(path.read_text() for path in output.glob("*_bundle_*.txt"))
    assert "===== BEGIN FILE: oversized.py =====" in bundle_text


def test_task_flag_replaces_generated_prompt_placeholder(tmp_path):
    project = tmp_path / "project"
    project.mkdir()
    (project / "app.py").write_text("print('hello')\n")
    output = tmp_path / "output"
    task = "Go through these files and fix the issues we discussed before."
    args = build_parser().parse_args(
        [str(project), "--transport", "text", "--all", "--output-dir", str(output), "--task", task]
    )

    result, _, _ = run_exporter(args, None)

    assert result == 0
    prompt = (output / "baic_prompt.md").read_text()
    assert task in prompt
    assert "[PASTE THE SPECIFIC FEATURE / BUGFIX / REFACTOR REQUEST HERE]" not in prompt
    assert f"```text\n{task}\n```" in prompt


def test_generated_prompt_keeps_placeholder_without_task(tmp_path):
    project = tmp_path / "project"
    project.mkdir()
    (project / "app.py").write_text("print('hello')\n")
    output = tmp_path / "output"
    args = build_parser().parse_args(
        [str(project), "--transport", "text", "--all", "--output-dir", str(output)]
    )

    result, _, _ = run_exporter(args, None)

    assert result == 0
    prompt = (output / "baic_prompt.md").read_text()
    assert "[PASTE THE SPECIFIC FEATURE / BUGFIX / REFACTOR REQUEST HERE]" in prompt



def test_task_clipboard_alias_reads_pbpaste_and_updates_prompt(tmp_path, monkeypatch):
    project = tmp_path / "project"
    project.mkdir()
    (project / "app.py").write_text("print('hello')\n")
    output = tmp_path / "output"
    task = """Review this JSON:
{"_meta": {"updated_by_display_name": "Example User (TS)"}}
Do not reinterpret $HOME, *.json, or `commands`.
"""
    args = build_parser().parse_args(
        [str(project), "--transport", "text", "--all", "--output-dir", str(output), "--tc"]
    )
    completed = __import__("subprocess").CompletedProcess(["pbpaste"], 0, task, "")
    monkeypatch.setattr("build_ai_context.cli.subprocess.run", lambda *args, **kwargs: completed)
    result, _, _ = run_exporter(args, None)
    assert result == 0
    assert task in (output / "baic_prompt.md").read_text()


def test_task_clipboard_long_option_is_supported():
    args = build_parser().parse_args(["--task-clipboard"])
    assert args.task_clipboard is True


def test_task_and_clipboard_are_mutually_exclusive():
    with pytest.raises(SystemExit):
        build_parser().parse_args(["--task", "one", "--tc"])


def test_task_clipboard_rejects_empty_clipboard(monkeypatch):
    from build_ai_context.cli import resolve_task_content
    args = build_parser().parse_args(["--tc"])
    completed = __import__("subprocess").CompletedProcess(["pbpaste"], 0, "", "")
    monkeypatch.setattr("build_ai_context.cli.subprocess.run", lambda *args, **kwargs: completed)
    with pytest.raises(ValueError, match="does not contain task text"):
        resolve_task_content(args)


def test_task_clipboard_reports_missing_pbpaste(monkeypatch):
    from build_ai_context.cli import resolve_task_content
    args = build_parser().parse_args(["--tc"])

    def missing_pbpaste(*args, **kwargs):
        raise FileNotFoundError

    monkeypatch.setattr("build_ai_context.cli.subprocess.run", missing_pbpaste)
    with pytest.raises(ValueError, match="requires the macOS pbpaste command"):
        resolve_task_content(args)



def test_multiple_comma_terminated_path_arguments_are_normalized(tmp_path):
    project = tmp_path / "project"
    first = project / "src" / "service.py"
    second = project / "src" / "materialization.py"
    third = project / "tests" / "test_service.py"
    for path in (first, second, third):
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(f"# {path.name}\n")
    output = tmp_path / "output"
    args = build_parser().parse_args(
        [
            str(project),
            "--transport", "text",
            "--non-interactive",
            "--output-dir",
            str(output),
            "--paths",
            "src/service.py,",
            "src/materialization.py,",
            "tests/test_service.py",
            "--task",
            "Review all selected files.",
        ]
    )

    result, _, _ = run_exporter(args, None)

    assert result == 0
    manifest = json.loads(next(output.glob("*_manifest_*.json")).read_text())
    assert selected_paths(manifest) == [
        "src/materialization.py",
        "src/service.py",
        "tests/test_service.py",
    ]
    assert manifest["selection"]["missing_paths"] == []


def test_line_comma_and_mixed_path_input_select_the_same_files(tmp_path):
    project = tmp_path / "project"
    requested = ["src/one.py", "src/two.py", "tests/test_one.py"]
    for relative_path in requested:
        path = project / relative_path
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(f"# {path.name}\n")

    variants = [
        "\n".join(requested),
        ",".join(requested),
        ",\n".join(requested),
    ]
    for index, path_input in enumerate(variants):
        output = tmp_path / f"output-{index}"
        args = build_parser().parse_args(
            [
                str(project),
                "--non-interactive",
                "--output-dir",
                str(output),
                "--paths",
                path_input,
            ]
        )

        result, _, _ = run_exporter(args, None)

        assert result == 0
        manifest = json.loads(next(output.glob("*_manifest_*.json")).read_text())
        assert selected_paths(manifest) == sorted(requested)
        assert manifest["selection"]["missing_paths"] == []



def test_force_bundle_defaults_to_false():
    args = build_parser().parse_args([])
    assert args.force_bundle is False
    assert args.force_ignored is False


def test_force_bundle_samples_json_without_modifying_source(tmp_path):
    project = tmp_path / "project"
    project.mkdir()
    source = project / "catalog.json"
    original = json.dumps({
        "_meta": {"version": 7},
        **{f"page-{i}": {"state": str(i), "aa_data": {"kind": "page"}} for i in range(30)},
        **{f"click-{i}": {"aa_data": {"kind": "click", "name": str(i)}} for i in range(30)},
        **{f"error-{i}": {"aa_data": {"error": str(i)}} for i in range(30)},
    }, indent=2)
    source.write_text(original)
    output = tmp_path / "output"
    args = build_parser().parse_args([
        str(project), "--transport", "text", "--all", "--output-dir", str(output),
        "--max-file-lines", "100", "--force-bundle",
    ])
    result, _, _ = run_exporter(args, None)
    assert result == 0
    assert source.read_text() == original
    manifest = json.loads(next(output.glob("*_manifest_*.json")).read_text())
    sample = next(item for item in manifest["warnings"]
                  if item["reason"] == "force_bundled_json_sample")
    assert sample["bundled_line_count"] < 100
    assert sample["representatives_per_shape"] >= 3
    bundle = next(output.glob("*_bundle_*.txt")).read_text()
    assert "===== BEGIN FILE: catalog.json =====" in bundle
    assert '"_meta"' in bundle


def test_force_bundle_preserves_array_shapes(tmp_path):
    project = tmp_path / "project"
    project.mkdir()
    source = project / "values.json"
    source.write_text(json.dumps({"items": [
        *({"kind": "object", "value": i} for i in range(25)),
        *(f"scalar-{i}" for i in range(25)),
    ]}, indent=2))
    output = tmp_path / "output"
    args = build_parser().parse_args([
        str(project), "--transport", "text", "--all", "--output-dir", str(output),
        "--max-file-lines", "50", "--force-bundle",
    ])
    result, _, _ = run_exporter(args, None)
    assert result == 0
    bundle = next(output.glob("*_bundle_*.txt")).read_text()
    assert '"kind": "object"' in bundle
    assert '"scalar-0"' in bundle


def test_force_bundle_includes_invalid_json_without_line_limit(tmp_path):
    project = tmp_path / "project"
    project.mkdir()
    (project / "invalid.json").write_text("{\n" + "not-json\n" * 20 + "}")
    output = tmp_path / "output"
    args = build_parser().parse_args([
        str(project), "--transport", "text", "--all", "--output-dir", str(output),
        "--max-file-lines", "10", "--force-bundle",
    ])
    result, _, _ = run_exporter(args, None)
    assert result == 0
    manifest = json.loads(next(output.glob("*_manifest_*.json")).read_text())
    assert manifest["skipped_during_pack"] == []
    assert any(item["reason"] == "force_bundle_invalid_json"
               for item in manifest["warnings"])
    bundle = next(output.glob("*_bundle_*.txt")).read_text()
    assert "===== BEGIN FILE: invalid.json =====" in bundle


def test_force_bundle_includes_oversized_non_json_without_max_lines_override(tmp_path):
    project = tmp_path / "project"
    project.mkdir()
    source = project / "history.txt"
    source.write_text("\n".join(f"line_{index}" for index in range(3500)))
    output = tmp_path / "output"
    args = build_parser().parse_args([
        str(project), "--transport", "text", "--all", "--output-dir", str(output), "--force-bundle",
    ])

    result, _, _ = run_exporter(args, None)

    assert result == 0
    manifest = json.loads(next(output.glob("*_manifest_*.json")).read_text())
    assert manifest["skipped_during_pack"] == []
    assert selected_paths(manifest) == ["history.txt"]
    bundle_text = "".join(path.read_text() for path in output.glob("*_bundle_*.txt"))
    assert "===== BEGIN FILE: history.txt =====" in bundle_text


def test_force_ignored_cli_exports_explicit_generated_path(tmp_path):
    project = tmp_path / "project"
    generated = project / ".gen_files" / "git_commit_exports" / "run"
    generated.mkdir(parents=True)
    (generated / "history.txt").write_text("commit history\n")
    (project / ".gitignore").write_text(".gen_files/**\n")
    output = tmp_path / "output"
    args = build_parser().parse_args([
        str(project),
        "--non-interactive",
        "--paths",
        str(generated),
        "--force-ignored",
        "--force-bundle",
        "--output-dir",
        str(output),
    ])

    result, _, _ = run_exporter(args, None)

    assert result == 0
    manifest = json.loads(next(output.glob("*_manifest_*.json")).read_text())
    assert selected_paths(manifest) == [
        ".gen_files/git_commit_exports/run/history.txt"
    ]
    assert manifest["skipped_during_pack"] == []


def test_force_ignored_cli_exports_multiple_ignored_directories_from_one_quoted_value(tmp_path):
    project = tmp_path / "project"
    first = project / "ignored output one"
    second = project / "ignored-output-two"
    first.mkdir(parents=True)
    second.mkdir(parents=True)
    (first / "first.txt").write_text("first\n")
    (second / "second.txt").write_text("second\n")
    (project / ".gitignore").write_text("ignored output one/\nignored-output-two/\n")
    output = tmp_path / "output"

    args = build_parser().parse_args([
        str(project),
        "--non-interactive",
        "--paths",
        f"{first} {second}",
        "--force-ignored",
        "--output-dir",
        str(output),
    ])

    result, _, _ = run_exporter(args, None)

    assert result == 0
    manifest = json.loads(next(output.glob("*_manifest_*.json")).read_text())
    assert selected_paths(manifest) == [
        "ignored output one/first.txt",
        "ignored-output-two/second.txt",
    ]
    assert manifest["selection"]["missing_paths"] == []


def test_cli_exclusions_apply_after_path_selection_and_are_recorded(tmp_path):
    project = tmp_path / "project"
    for relative_path in (
        "src/main.py",
        "src/generated/schema.py",
        "src/config.json",
        "tests/test_main.py",
    ):
        path = project / relative_path
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(f"# {path.name}\n")
    output = tmp_path / "output"
    args = build_parser().parse_args([
        str(project), "--transport", "text", "--non-interactive", "--paths", "src", "tests",
        "--exclude-paths", "src/generated", "--exclude-formats", "json",
        "--output-dir", str(output),
    ])
    result, _, _ = run_exporter(args, None)
    assert result == 0
    manifest = json.loads(next(output.glob("*_manifest_*.json")).read_text())
    assert selected_paths(manifest) == ["src/main.py", "tests/test_main.py"]
    assert manifest["selection"]["excluded_paths"] == ["src/generated"]
    assert manifest["selection"]["excluded_formats"] == [".json"]
    bundle = "".join(path.read_text() for path in output.glob("*_bundle_*.txt"))
    assert "===== BEGIN FILE: src/main.py =====" in bundle
    assert "===== BEGIN FILE: tests/test_main.py =====" in bundle
    assert "===== BEGIN FILE: src/generated/schema.py =====" not in bundle
    assert "===== BEGIN FILE: src/config.json =====" not in bundle


def test_cli_exclusions_can_remove_every_selected_file(tmp_path):
    project = tmp_path / "project"
    project.mkdir()
    (project / "only.py").write_text("print('hello')\n")
    output = tmp_path / "output"
    args = build_parser().parse_args([
        str(project), "--transport", "text", "--all", "--exclude-formats", "py", "--output-dir", str(output)
    ])
    result, _, _ = run_exporter(args, None)
    assert result == 0
    assert not output.exists()


def test_transport_defaults_to_tar_gz_and_supports_text():
    assert build_parser().parse_args([]).transport == "tar-gz"
    assert build_parser().parse_args(["--transport", "text"]).transport == "text"


def test_tar_gz_task_uses_gzip_prompt_name(tmp_path):
    project = tmp_path / "project"
    project.mkdir()
    (project / "app.py").write_text("print('hello')\n")
    output = tmp_path / "output"
    task = "Inspect the compressed package."
    args = build_parser().parse_args([
        str(project), "--transport", "tar-gz", "--all",
        "--output-dir", str(output), "--task", task,
    ])

    result, _, _ = run_exporter(args, None)

    assert result == 0
    assert task in (output / "baic_prompt.md").read_text()


def test_force_include_formats_requires_tar_gz(tmp_path, capsys):
    """Readable text transport rejects unknown-format overrides."""
    project = tmp_path / "project"
    project.mkdir()
    (project / "main.rs").write_text("fn main() {}\n")
    args = build_parser().parse_args([
        str(project),
        "--transport",
        "text",
        "--all",
        "--force-include-formats",
        ".rs",
    ])

    result, _, _ = run_exporter(args, None)

    assert result == 1
    assert "requires --transport tar-gz" in capsys.readouterr().err


def test_force_include_formats_exports_original_bytes_in_tar_gz(tmp_path):
    """Unknown binary formats are preserved exactly in compressed transport."""
    import base64
    import io
    import json
    import tarfile

    project = tmp_path / "project"
    project.mkdir()
    content = b"SQLite format 3\x00\x01\x02"
    (project / "cache.sqlite3").write_bytes(content)
    output = tmp_path / "output"
    args = build_parser().parse_args([
        str(project),
        "--transport",
        "tar-gz",
        "--all",
        "--force-include-formats",
        "sqlite3",
        "--output-dir",
        str(output),
    ])

    result, _, _ = run_exporter(args, None)

    assert result == 0
    manifest_path = next(output.glob("*_manifest_*.json"))
    manifest = json.loads(manifest_path.read_text())
    payload = output / manifest["transport"]["payload"]
    _, body = payload.read_bytes().split(b"\n\n", 1)
    archive_bytes = base64.b64decode(b"".join(body.split()), validate=True)
    with tarfile.open(fileobj=io.BytesIO(archive_bytes), mode="r:gz") as archive:
        extracted = archive.extractfile("cache.sqlite3")
        assert extracted is not None
        assert extracted.read() == content
    entry = next(item for item in manifest["archive_entries"] if item["path"] == "cache.sqlite3")
    assert entry["content_kind"] == "binary"


def test_exclude_formats_precedes_force_include_and_final_bundling(tmp_path):
    """An excluded format never enters discovery or the compressed archive."""
    import base64
    import io
    import json
    import tarfile

    project = tmp_path / "project"
    project.mkdir()
    (project / "page.html").write_text("<html>excluded</html>\n")
    sqlite = project / "knowledge.sqlite3"
    sqlite.write_bytes(b"SQLite format 3\x00\x01")
    output = tmp_path / "output"
    args = build_parser().parse_args([
        str(project),
        "--transport",
        "tar-gz",
        "--all",
        "--force-include-formats",
        ".sqlite3",
        "--exclude-formats",
        ".html",
        "--output-dir",
        str(output),
    ])

    result, _, _ = run_exporter(args, None)

    assert result == 0
    manifest_path = next(output.glob("*_manifest_*.json"))
    manifest = json.loads(manifest_path.read_text())
    assert selected_paths(manifest) == ["knowledge.sqlite3"]
    assert manifest["selection"]["excluded_formats"] == [".html"]
    assert manifest["summary"]["skipped_counts"]["excluded_format"] == 1
    payload = output / manifest["transport"]["payload"]
    _, body = payload.read_bytes().split(b"\n\n", 1)
    archive_bytes = base64.b64decode(b"".join(body.split()), validate=True)
    with tarfile.open(fileobj=io.BytesIO(archive_bytes), mode="r:gz") as archive:
        assert archive.getnames() == ["knowledge.sqlite3"]


def test_all_with_paths_adds_only_explicit_ignored_content(tmp_path):
    """--all keeps normal root files and force-includes only requested ignored paths."""
    project = tmp_path / "project"
    requested = project / "outputs" / "requested"
    unrelated = project / "outputs" / "unrelated"
    requested.mkdir(parents=True)
    unrelated.mkdir(parents=True)
    (project / ".gitignore").write_text("outputs/\n")
    (project / "app.py").write_text("print('app')\n")
    (project / "README.md").write_text("# Project\n")
    (requested / "run.log").write_text("requested\n")
    sqlite = requested / "knowledge.sqlite3"
    sqlite.write_bytes(b"SQLite format 3\x00\x01")
    (unrelated / "private.log").write_text("unrelated\n")
    output = tmp_path / "output"
    args = build_parser().parse_args([
        str(project),
        "--all",
        "--force-ignored",
        "--force-include-formats",
        ".sqlite3",
        "--paths",
        str(requested),
        "--output-dir",
        str(output),
    ])

    result, _, _ = run_exporter(args, None)

    assert result == 0
    manifest = json.loads(next(output.glob("*_manifest_*.json")).read_text())
    assert selected_paths(manifest) == [
        "README.md",
        "app.py",
        "outputs/requested/knowledge.sqlite3",
        "outputs/requested/run.log",
    ]
    assert "outputs/unrelated/private.log" not in selected_paths(manifest)
    assert manifest["selection"]["selection_mode"] == "all"
    assert manifest["selection"]["selected_paths"] == ["outputs/requested"]


def test_all_with_paths_does_not_bypass_gitignore_without_force_ignored(tmp_path):
    """--paths stay additive metadata unless --force-ignored explicitly authorizes bypass."""
    project = tmp_path / "project"
    ignored = project / "outputs" / "requested"
    ignored.mkdir(parents=True)
    (project / ".gitignore").write_text("outputs/\n")
    (project / "app.py").write_text("print('app')\n")
    (ignored / "run.log").write_text("ignored\n")
    output = tmp_path / "output"
    args = build_parser().parse_args([
        str(project),
        "--all",
        "--paths",
        str(ignored),
        "--output-dir",
        str(output),
    ])

    result, _, _ = run_exporter(args, None)

    assert result == 0
    manifest = json.loads(next(output.glob("*_manifest_*.json")).read_text())
    assert selected_paths(manifest) == ["app.py"]
    assert "outputs/requested/run.log" not in selected_paths(manifest)


def test_paths_that_match_no_files_are_warned_and_recorded(tmp_path, capsys):
    project = tmp_path / "project"
    (project / "src").mkdir(parents=True)
    (project / "src" / "service.py").write_text("# service\n")
    output = tmp_path / "output"
    args = build_parser().parse_args(
        [
            str(project),
            "--transport", "text",
            "--non-interactive",
            "--output-dir",
            str(output),
            "--paths",
            f"{project / 'src'} {project / 'does-not-exist'}",
            str(tmp_path / "outside"),
        ]
    )

    result, _, _ = run_exporter(args, None)

    assert result == 0
    manifest = json.loads(next(output.glob("*_manifest_*.json")).read_text())
    assert selected_paths(manifest) == ["src/service.py"]
    assert manifest["selection"]["missing_paths"] == [
        str(project / "does-not-exist"),
        str(tmp_path / "outside"),
    ]
    out = capsys.readouterr()
    assert "2 paths matched no files" in out.out + out.err
    assert "--force-ignored" in out.out + out.err


def _module_app(tmp_path):
    """A main app with module repos under modules/ and generated graph/tree files."""
    project = tmp_path / "app"
    (project / "src").mkdir(parents=True)
    (project / "src" / "App.kt").write_text("fun main() = Unit\n")
    for name in ("alpha", "beta"):
        module = project / "modules" / name
        (module / "src").mkdir(parents=True)
        (module / "src" / f"{name}.kt").write_text(f"fun {name}() = Unit\n")
        (module / ".gen_files").mkdir()
        (module / ".gen_files" / "graph.json").write_text("{}\n")
    gen = project / ".gen_files"
    gen.mkdir()
    (gen / "app_code_graph.json").write_text('{"nodes": []}\n')
    (gen / "app_file_tree.txt").write_text("app/\n")
    (project / "modules.md").write_text("# module notes\n")
    return project


def _spy_scan(monkeypatch):
    """Record every folder the scan walks and every file whose bytes it reads."""
    from build_ai_context import scanner

    walked, read = [], []
    real_walk, real_load = scanner.os.walk, scanner.load_snapshots

    def walk(top, *args, **kwargs):
        for entry in real_walk(top, *args, **kwargs):
            walked.append(Path(entry[0]))
            yield entry

    def load(paths):
        read.extend(Path(path) for path in paths)
        return real_load(paths)

    monkeypatch.setattr(scanner.os, "walk", walk)
    monkeypatch.setattr(scanner, "load_snapshots", load)
    return walked, read


def test_excluded_folder_is_never_walked_or_read(tmp_path, monkeypatch):
    """--exclude-paths modules/ skips the folder during the scan, even with --force-ignored."""
    import json

    project = _module_app(tmp_path)
    output = tmp_path / "output"
    walked, read = _spy_scan(monkeypatch)
    args = build_parser().parse_args([
        str(project),
        "--all",
        "--non-interactive",
        "--exclude-paths",
        "modules/",
        "--force-ignored",
        "--paths",
        ".gen_files/app_code_graph.json",
        ".gen_files/app_file_tree.txt",
        "modules/alpha/.gen_files/graph.json",
        "--output-dir",
        str(output),
    ])

    result, all_files, skipped = run_exporter(args, CodeExporter())

    assert result == 0
    modules = project / "modules"
    assert walked and not [path for path in walked if modules in (path, *path.parents)]
    assert not [path for path in read if modules in path.parents]
    assert skipped["excluded_path"] == 1
    assert sorted(item.rel_path.as_posix() for item in all_files) == [
        ".gen_files/app_code_graph.json",
        ".gen_files/app_file_tree.txt",
        "modules.md",
        "src/App.kt",
    ]
    manifest = json.loads(next(output.glob("*_manifest_*.json")).read_text())
    assert selected_paths(manifest) == [
        ".gen_files/app_code_graph.json",
        ".gen_files/app_file_tree.txt",
        "modules.md",
        "src/App.kt",
    ]
    assert manifest["selection"]["excluded_paths"] == ["modules"]
    assert manifest["selection"]["missing_paths"] == []


def test_exclude_paths_mixes_pruned_and_name_matches(tmp_path, monkeypatch):
    """Existing folders and files are pruned; bare names and missing paths still match after the scan."""
    import json

    project = _module_app(tmp_path)
    (project / "src" / "Notes.kt").write_text("val notes = 1\n")
    output = tmp_path / "output"
    walked, read = _spy_scan(monkeypatch)
    args = build_parser().parse_args([
        str(project),
        "--all",
        "--non-interactive",
        "--exclude-paths",
        str(project / "modules" / "beta"),
        "modules/alpha/src/alpha.kt",
        "Notes.kt",
        "does/not/exist",
        "--output-dir",
        str(output),
    ])

    result, all_files, skipped = run_exporter(args, CodeExporter())

    assert result == 0
    assert project / "modules" / "beta" not in walked
    assert not [path for path in read if path.name in {"beta.kt", "alpha.kt"}]
    assert skipped["excluded_path"] == 2
    assert "src/Notes.kt" in {item.rel_path.as_posix() for item in all_files}
    manifest = json.loads(next(output.glob("*_manifest_*.json")).read_text())
    assert selected_paths(manifest) == ["modules.md", "src/App.kt"]
    assert manifest["selection"]["excluded_paths"][:2] == [
        "modules/beta",
        "modules/alpha/src/alpha.kt",
    ]


def test_tree_honours_exclude_paths(tmp_path, monkeypatch):
    """--tree with --exclude-paths leaves the excluded folder out of the walk and the tree."""
    from build_ai_context.cli import run_quick_artifacts

    project = _module_app(tmp_path)
    output = tmp_path / "output"
    walked, _ = _spy_scan(monkeypatch)
    args = build_parser().parse_args([
        str(project), "--tree", "--exclude-paths", "modules", "--output-dir", str(output)
    ])

    assert run_quick_artifacts(args) == 0
    tree = next(output.glob("*_file_tree_*.txt")).read_text()
    assert "App.kt" in tree and "alpha.kt" not in tree and "modules.md" in tree
    assert project / "modules" not in walked


def _mixed_workspace(tmp_path):
    """A plain parent folder with two git-style projects, a plain folder and unrelated bulk."""
    root = tmp_path / "work"
    for rel, text in {
        "group/app/src/main.py": "a = 1\n",
        "group/app/app.py": "b = 1\n",
        "group/app/.gitignore": "out/\n",
        "group/app/out/report.json": "{}\n",
        "plain/notes.md": "# notes\n",
        "bulk/deep/big.py": "c = 1\n",
        "group/other/lib.py": "d = 1\n",
    }.items():
        target = root / rel
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_text(text)
    return root


def _export_paths(root, output, *extra):
    import json

    args = build_parser().parse_args([str(root), *extra, "--output-dir", str(output)])
    result, _files, _skipped = run_exporter(args, CodeExporter())
    assert result == 0
    manifests = list(output.glob("*_manifest_*.json")) if output.exists() else []
    return json.loads(manifests[0].read_text()) if manifests else None


@pytest.mark.parametrize("absolute", [True, False])
def test_paths_limits_the_scan_to_the_listed_paths(tmp_path, monkeypatch, absolute):
    """Folders outside --paths are never walked or read, and no menu is shown."""
    root = _mixed_workspace(tmp_path)
    walked, read = _spy_scan(monkeypatch)
    monkeypatch.setattr("builtins.input", lambda *_: pytest.fail("--paths must not prompt"))
    listed = ["group/app", "plain/notes.md"]
    if absolute:
        listed = [str(root / item) for item in listed]

    manifest = _export_paths(root, tmp_path / "output", "--paths", *listed)

    assert {path.relative_to(root).as_posix() for path in walked} == {
        ".", "group", "group/app", "group/app/src", "plain",
    }
    expected = ["group/app/app.py", "group/app/src/main.py", "plain/notes.md"]
    assert sorted(path.relative_to(root).as_posix() for path in read) == expected
    assert selected_paths(manifest) == expected
    assert manifest["selection"]["missing_paths"] == []


def test_scoped_paths_honour_force_ignored(tmp_path):
    root = _mixed_workspace(tmp_path)
    manifest = _export_paths(
        root, tmp_path / "output", "--force-ignored", "--paths", "group/app/out", "./plain"
    )
    assert selected_paths(manifest) == ["group/app/out/report.json", "plain/notes.md"]


@pytest.mark.parametrize("pattern", ["runs/", "runs/*", "runs/**"])
def test_force_ignored_brings_in_all_of_a_listed_folder(tmp_path, pattern):
    """Listing a project brings in what it ignores too, but no junk ("out") or excluded parts."""
    root = _mixed_workspace(tmp_path)
    (root / "group/app/.gitignore").write_text(pattern + "\n")
    (root / "group/app/runs").mkdir()
    (root / "group/app/runs/run.json").write_text("{}\n")
    normal = ["group/app/app.py", "group/app/src/main.py"]
    paths = ["--paths", "group/app"]
    manifest = _export_paths(root, tmp_path / "a", "--force-ignored", *paths)
    assert selected_paths(manifest) == [normal[0], "group/app/runs/run.json", normal[1]]
    excludes = ["--exclude-paths=group/app/runs", "--exclude-formats=.json"]
    for name, exclude in zip("bc", excludes, strict=True):
        manifest = _export_paths(root, tmp_path / name, "--force-ignored", exclude, *paths)
        assert selected_paths(manifest) == normal
    manifest = _export_paths(root, tmp_path / "d", *paths)
    assert selected_paths(manifest) == normal


def test_credential_files_come_in_when_asked_for(tmp_path):
    root = _mixed_workspace(tmp_path)
    names = [".env", ".env.local", "id_ed25519", "id_rsa", "server.key", "server.pem"]
    for name in [*names, "upper.PEM"]:
        (root / "plain" / name).write_text("A=1\n")
    if os.name == "nt":  # capitals count there, as in the check that keeps these files out
        names.append("upper.PEM")
    (root / "plain/slides.key").write_bytes(b"PK\0\0")
    (root / ".gitignore").write_text("plain/*\n!plain/notes.md\n")
    paths = ["--force-ignored", "--paths", "plain"]
    manifest = _export_paths(root, tmp_path / "a", *paths)
    assert selected_paths(manifest) == ["plain/notes.md"]
    manifest = _export_paths(root, tmp_path / "b", "--include-secret-files", *paths)
    assert selected_paths(manifest) == sorted(f"plain/{name}" for name in [*names, "notes.md"])


def test_missing_name_never_widens_the_scan(tmp_path, monkeypatch, capsys):
    root = _mixed_workspace(tmp_path)
    walked, _read = _spy_scan(monkeypatch)
    manifest = _export_paths(root, tmp_path / "output", "--paths", "big.py", "plain")
    assert selected_paths(manifest) == ["plain/notes.md"]
    assert manifest["selection"]["missing_paths"] == ["big.py"]
    assert walked == [root, root / "plain"]
    assert "matched no files: big.py" in capsys.readouterr().out


def test_keywords_and_tree_stay_inside_the_listed_paths(tmp_path, monkeypatch):
    from build_ai_context.cli import run_quick_artifacts

    root = _mixed_workspace(tmp_path)
    walked, _read = _spy_scan(monkeypatch)
    manifest = _export_paths(
        root, tmp_path / "a", "--keywords", "= 1", "--paths", "group/app"
    )
    assert selected_paths(manifest) == ["group/app/app.py", "group/app/src/main.py"]
    args = build_parser().parse_args(
        [str(root), "--tree", "--paths", "plain", "--output-dir", str(tmp_path / "b")]
    )
    assert run_quick_artifacts(args) == 0
    assert root / "bulk" not in walked and root / "group/other" not in walked
    tree = next((tmp_path / "b").glob("*_file_tree_*.txt")).read_text()
    assert "notes.md" in tree and "big.py" not in tree


def test_dot_path_selects_the_whole_root(tmp_path):
    root = _mixed_workspace(tmp_path)
    manifest = _export_paths(root, tmp_path / "output", "--paths", ".")
    assert len(selected_paths(manifest)) == 5


def test_paths_outside_the_root_are_named_without_a_scan(tmp_path, monkeypatch, capsys):
    root = _mixed_workspace(tmp_path)
    outside = tmp_path / "elsewhere"
    outside.mkdir()
    walked, _read = _spy_scan(monkeypatch)
    assert _export_paths(root, tmp_path / "output", "--paths", str(outside)) is None
    assert walked in ([], [root])
    assert "matched no files" in capsys.readouterr().out
