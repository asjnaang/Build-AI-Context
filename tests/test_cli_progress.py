"""Progress reporting for CLI exports and opt-in engine callbacks."""

import hashlib
import json
from io import StringIO
from pathlib import Path

import pytest
from rich.console import Console

from tests.manifest_paths import selected_paths
from build_ai_context.chunking import pack_chunks, split_into_chunks
from build_ai_context.cli import build_parser, run_exporter
from build_ai_context.cli_progress import ExportProgress
from build_ai_context.exporter import CodeExporter
from build_ai_context.models import SourceFile
from build_ai_context.scanner import scan_supported_files


def test_cli_reports_export_stages_in_redirected_output(tmp_path, capsys):
    project = tmp_path / "project"
    project.mkdir()
    (project / "first.py").write_text("value = 1\n")
    (project / "second.py").write_text("value = 2\n")
    output = tmp_path / "exported_sources_project_20261214T120000"
    args = build_parser().parse_args(
        [str(project), "--all", "--transport", "text", "--output-dir", str(output)]
    )

    result = run_exporter(args, CodeExporter())

    assert result[0] == 0
    logged = capsys.readouterr().out
    for stage in (
        "Scanning workspace",
        "Preparing file chunks",
        "Packing file chunks",
        "Writing filetree",
        "Writing export",
    ):
        assert f"[BAIC] {stage}" in logged
        assert f"[BAIC] {stage} complete" in logged
    assert "supported files" in logged
    assert "bundles" in logged
    assert "\x1b[" not in logged
    manifest_path = next(output.glob("*_manifest_*.json"))
    manifest = json.loads(manifest_path.read_text())
    assert selected_paths(manifest) == ["first.py", "second.py"]


def test_scan_chunk_pack_and_writer_report_measured_work(tmp_path):
    project = tmp_path / "project"
    project.mkdir()
    (project / "first.py").write_text("value = 1\n")
    (project / "second.py").write_text("value = 2\n")
    scan_events = []
    files, _ = scan_supported_files(
        project,
        skip_secret_files=True,
        on_progress=scan_events.append,
    )

    split_events = []
    chunks, _ = split_into_chunks(
        files, 8000, on_progress=lambda *event: split_events.append(event)
    )
    pack_events = []
    bundles, _ = pack_chunks(chunks, 8000, on_progress=lambda *event: pack_events.append(event))
    write_events = []
    output = tmp_path / "output"
    exporter = CodeExporter()
    exporter.write_bundles_and_manifest(
        root=project,
        selected_files=files,
        transport_files=files,
        bundles=bundles,
        output_dir=output,
        max_lines=8000,
        max_file_lines=3000,
        skipped_reasons={},
        selection_metadata={},
        skip_secret_files=True,
        skipped_during_pack=[],
        timestamp="20261214T120000",
        transport="text",
        on_progress=lambda *event: write_events.append(event),
    )

    assert scan_events[-1] == "Catalogued 2 supported files"
    assert any(event.startswith("Walking ") for event in scan_events)
    assert any(event.startswith("Reading 2/2 files") for event in scan_events)
    assert split_events[-1][:2] == (2, 2)
    assert pack_events[-1][:2] == (2, 2)
    assert any(event[1:3] == (1, 1) for event in write_events)


def test_tty_progress_keeps_a_single_large_file_indeterminate():
    terminal = StringIO()
    console = Console(file=terminal, force_terminal=True, color_system=None, width=100)
    progress = ExportProgress(console)

    with progress.stage("Writing export", total=1) as stage:
        stage.update(0, 1, "database.pdf · 48 MiB")
        stage.complete("1 payload")

    rendered = terminal.getvalue()
    assert "Writing export" in rendered
    assert "database.pdf" in rendered
    assert "0:00" in rendered
    assert "%" not in rendered


def test_cli_closes_progress_cleanly_for_an_empty_workspace(tmp_path, capsys):
    project = tmp_path / "empty"
    project.mkdir()
    args = build_parser().parse_args([str(project), "--all"])

    result = run_exporter(args, CodeExporter())

    assert result[0] == 0
    logged = capsys.readouterr().out
    assert "Scanning workspace complete · 0 supported files · 0 bytes" in logged
    assert "No supported files were found" in logged
    assert "Writing export" not in logged


def test_tty_progress_stops_cleanly_on_keyboard_interrupt(capsys):
    terminal = StringIO()
    console = Console(file=terminal, force_terminal=True, color_system=None, width=100)
    progress = ExportProgress(console)

    with pytest.raises(KeyboardInterrupt):
        with progress.stage("Writing export") as stage:
            stage.describe("Compressing database.pdf")
            raise KeyboardInterrupt

    assert "Writing export" in terminal.getvalue()
    assert "Writing export stopped after" in capsys.readouterr().out


def test_compressed_writer_reports_member_and_payload_progress(tmp_path):
    project = tmp_path / "project"
    project.mkdir()
    path = project / "database.pdf"
    data = b"%PDF-1.7\n" + b"x" * 4096
    path.write_bytes(data)
    source = SourceFile(
        abs_path=path,
        rel_path=Path(path.name),
        category="config_docs",
        line_count=0,
        size_bytes=len(data),
        sha256=hashlib.sha256(data).hexdigest(),
        lines=[],
        encoding="base64",
        snapshot_bytes=data,
        mode=0o644,
    )
    events = []

    CodeExporter().write_bundles_and_manifest(
        root=project,
        selected_files=[source],
        transport_files=[source],
        bundles=[],
        output_dir=tmp_path / "output",
        max_lines=8000,
        max_file_lines=3000,
        skipped_reasons={},
        selection_metadata={},
        skip_secret_files=True,
        skipped_during_pack=[],
        timestamp="20261214T120000",
        transport="tar-gz",
        split=True,
        on_progress=lambda *event: events.append(event),
    )

    assert any(event[0] == "Compressing" and event[1:3] == (1, 1) for event in events)
    assert any(event[0] == "Writing payloads" and event[1:3] == (1, 1) for event in events)


def test_scan_reports_reading_progress_for_many_files(tmp_path):
    project = tmp_path / "project"
    project.mkdir()
    for index in range(600):
        (project / f"module_{index:03}.py").write_text(f"value = {index}\n")
    events = []
    files, _ = scan_supported_files(project, skip_secret_files=True, on_progress=events.append)

    assert len(files) == 600
    reading = [event for event in events if event.startswith("Reading ")]
    assert reading[0].startswith("Reading 0/600")
    assert reading[-1].startswith("Reading 600/600")
