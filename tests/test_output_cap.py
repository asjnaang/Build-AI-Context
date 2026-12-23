"""Every --tree / --graph output stays under the size cap, split into valid parts."""

import json

import pytest

from build_ai_context import sizecap


def _text_parts_ok(parts, high, low):
    sizes = [len(part.encode("utf-8")) for part in parts]
    assert all(size <= high for size in sizes)
    assert all(size >= low for size in sizes[:-1])


def test_text_fits_is_unchanged():
    header, sections = ["root: x"], [("paths:", ["a,", "b,"])]
    assert sizecap.split_text(header, sections, 1000, 900) == ["root: x\n\npaths:\na,\nb,"]


def test_text_split_parts_cover_everything_with_multibyte_paths():
    paths = [f"modul\u00e9_{i:05d}/f\u00fcle.py," for i in range(4000)]
    types = ["python: 4000"]
    parts = sizecap.split_text(["root: r", "file_count: 4000"], [("paths:", paths), ("types:", types)], 20_000, 19_500)
    assert len(parts) > 3
    _text_parts_ok(parts, 20_000, 19_500)
    seen = []
    for number, part in enumerate(parts, 1):
        lines = part.split("\n")
        assert lines[:3] == ["root: r", "file_count: 4000", f"part: {number}/{len(parts)}"]
        seen += [line for line in lines if line.endswith(".py,")]
    assert seen == paths
    assert parts[-1].endswith("types:\npython: 4000")


def test_text_oversized_block_is_cut_and_keeps_its_first_line():
    block = "big.py:\n" + "\n".join(f"  def: f{i} @{i}," for i in range(3000))
    parts = sizecap.split_text(["root: r"], [("catalog:", ["small.py:\n  rank: 0.1,", block])], 20_000, 19_000)
    _text_parts_ok(parts, 20_000, 19_000)
    assert all("\nbig.py:\n" in part for part in parts[1:])


def test_json_split_parts_are_valid_and_complete():
    catalog = [{"path": f"r{i}/a.py", "rank": 0.1, "symbols": [{"kind": "def", "name": f"f{i}", "line": i}]} for i in range(3000)]
    imports = [{"from": f"r{i}/a.py", "to": "os"} for i in range(3000)]
    header = {"root": "r", "file_count": 3000}
    parts = sizecap.split_json(header, [("catalog", catalog), ("imports", imports)], 50_000, 49_000)
    _text_parts_ok(parts, 50_000, 49_000)
    loaded = [json.loads(part) for part in parts]
    assert [item["part"] for item in loaded] == [{"index": i, "count": len(parts)} for i in range(1, len(parts) + 1)]
    assert all(item["root"] == "r" and item["file_count"] == 3000 for item in loaded)
    assert sum((item["catalog"] for item in loaded), []) == catalog
    assert sum((item["imports"] for item in loaded), []) == imports


def test_json_fits_matches_json_dumps():
    header = {"root": "r\u00e9 \"q\"", "n": 2}
    sections = [("catalog", [{"path": "a", "symbols": [{"k": 1}]}]), ("imports", [])]
    expected = json.dumps({**header, "catalog": sections[0][1], "imports": []}, indent=2) + "\n"
    assert sizecap.split_json(header, sections, 10_000, 9_000) == [expected]


def test_json_entry_with_many_symbols_is_cut():
    symbols = [{"kind": "def", "name": f"f{i}", "line": i} for i in range(4000)]
    parts = sizecap.split_json({"root": "r"}, [("catalog", [{"path": "big.py", "rank": 1.0, "symbols": symbols}]), ("imports", [])], 30_000, 29_000)
    _text_parts_ok(parts, 30_000, 29_000)
    merged = [s for part in parts for entry in json.loads(part)["catalog"] for s in entry["symbols"]]
    assert merged == symbols


@pytest.mark.parametrize("fmt", ["txt", "json"])
def test_cli_tree_and_graph_never_exceed_cap(tmp_path, monkeypatch, fmt):
    from build_ai_context.cli import build_parser, run_quick_artifacts

    for repo in ("repo_a", "repo_b"):
        for i in range(150):
            path = tmp_path / repo / f"pkg{i % 7}" / f"mod_{i:03d}.py"
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(f"import os\nfrom pkg{i % 7} import mod_{(i + 1) % 150:03d}\n\ndef fn_{i}():\n    pass\n\nclass K{i}:\n    pass\n")
    out = tmp_path / "out"
    monkeypatch.setattr(sizecap, "MAX_OUTPUT_BYTES", 6_000)
    monkeypatch.setattr(sizecap, "MIN_PART_BYTES", 5_000)
    args = build_parser().parse_args(["--tree", "--graph", "--format", fmt, "--output-dir", str(out), str(tmp_path)])
    assert run_quick_artifacts(args) == 0
    written = sorted(out.iterdir())
    trees = [p for p in written if "_file_tree_" in p.name]
    graphs = [p for p in written if "_code_graph_" in p.name]
    assert len(trees) > 1 and len(graphs) > 1
    for group in (trees, graphs):
        sizes = [p.stat().st_size for p in group]
        assert max(sizes) <= 6_000
        assert all(size >= 5_000 for size in sizes[:-1])
    if fmt == "json":
        for p in graphs:
            json.loads(p.read_text())


def test_tar_gz_payload_over_cap_is_split_automatically(tmp_path):
    """Without --split, a payload that would pass 19.7 MB is written as --split parts instead."""
    import base64
    import json
    import os

    from build_ai_context.cli import build_parser, run_exporter
    from build_ai_context.restore import restore_export
    from build_ai_context.sizecap import MAX_OUTPUT_BYTES

    project = tmp_path / "project"
    project.mkdir()
    for index in range(6):
        raw = base64.b64encode(os.urandom(2_500_000)).decode()
        body = "\n".join(raw[i : i + 76] for i in range(0, len(raw), 76))
        (project / f"blob_{index}.txt").write_text(body + "\n", encoding="utf-8")
    (project / "main.py").write_text("print('hi')\n", encoding="utf-8")
    output = tmp_path / "out"

    result, _, _ = run_exporter(
        build_parser().parse_args([str(project), "--all", "--output-dir", str(output)]), None
    )

    assert result == 0
    payloads = sorted(output.glob("*_payload_part_*_of_*.txt"))
    assert len(payloads) >= 2
    assert all(path.stat().st_size <= 19_900_000 for path in payloads)
    assert not list(output.glob("*_payload_[0-9]*.txt"))
    manifest = json.loads(next(output.glob("*_manifest_*.json")).read_text())
    assert manifest["transport"]["split"] is True
    assert manifest["transport"]["auto_split"]["max_output_bytes"] == MAX_OUTPUT_BYTES
    restored = tmp_path / "restored"
    restore_export(output, restored)
    for source in project.iterdir():
        assert (restored / source.name).read_bytes() == source.read_bytes()


def test_small_tar_gz_payload_stays_single(tmp_path):
    import json

    from build_ai_context.cli import build_parser, run_exporter

    project = tmp_path / "project"
    project.mkdir()
    (project / "main.py").write_text("print('hi')\n", encoding="utf-8")
    output = tmp_path / "out"
    result, _, _ = run_exporter(
        build_parser().parse_args([str(project), "--all", "--output-dir", str(output)]), None
    )
    assert result == 0
    manifest = json.loads(next(output.glob("*_manifest_*.json")).read_text())
    assert manifest["transport"]["split"] is False
    assert "auto_split" not in manifest["transport"]
    assert len(list(output.glob("*_payload_*.txt"))) == 1


def _auto_split_cases():
    import json
    from pathlib import Path

    path = Path(__file__).resolve().parents[1] / "ide/testdata/auto-split-cases.json"
    return json.loads(path.read_text(encoding="utf-8"))


@pytest.mark.parametrize("case", _auto_split_cases()["cases"], ids=lambda case: case["name"])
def test_auto_split_shared_cases(tmp_path, monkeypatch, case):
    """The same cases run against both IDE engines."""
    import hashlib
    import json
    from pathlib import Path

    from build_ai_context import writing
    from build_ai_context.models import SourceFile
    from build_ai_context.restore import restore_export

    limit = _auto_split_cases()["split_payload_max_bytes"]
    sources = []
    for index, size in enumerate(case["files"]):
        blocks = (hashlib.sha256(f"{index}:{b}".encode()).digest() for b in range(size // 32 + 1))
        data = b"".join(blocks)[:size]
        name = Path(f"f{index:04d}.bin")
        sources.append(
            SourceFile(
                abs_path=tmp_path / name, rel_path=name, category="config_docs", line_count=0,
                size_bytes=size, sha256=hashlib.sha256(data).hexdigest(), lines=[], encoding="base64",
                snapshot_bytes=data, mode=0o644,
            )
        )

    def export(output, cap):
        monkeypatch.setattr(writing, "MAX_OUTPUT_BYTES", cap)
        output.mkdir()
        path = writing.write_bundles_and_manifest(
            root=tmp_path, selected_files=sources, transport_files=sources, bundles=[], output_dir=output,
            max_lines=8000, max_file_lines=3000, skipped_reasons={}, selection_metadata={},
            skip_secret_files=True, skipped_during_pack=[], timestamp="20260101T000000",
            transport="tar-gz", split_payload_max_bytes=limit,
        )
        return json.loads(path.read_text(encoding="utf-8")), sorted(output.glob("*_payload_*.txt"))

    cap = case.get("max_output_bytes")
    if cap is None:
        _, probe = export(tmp_path / "probe", 10**9)
        cap = probe[0].stat().st_size + case["at_payload_size"]
    manifest, payloads = export(tmp_path / "out", cap)

    assert manifest["transport"]["split"] is case["split"]
    assert ("auto_split" in manifest["transport"]) is case["split"]
    if not case["split"]:
        assert len(payloads) == 1
    assert all(("_part_" in path.name) is case["split"] for path in payloads)
    assert all(path.stat().st_size <= limit for path in payloads)
    restore_export(tmp_path / "out", tmp_path / "restored")
    for source in sources:
        assert (tmp_path / "restored" / source.rel_path).read_bytes() == source.snapshot_bytes


def test_auto_split_into_one_part_says_part(tmp_path, monkeypatch, capsys):
    from build_ai_context import sizecap, writing
    from build_ai_context.cli import build_parser, run_exporter

    monkeypatch.setattr(writing, "MAX_OUTPUT_BYTES", 10)
    monkeypatch.setattr(sizecap, "MAX_OUTPUT_BYTES", 10)
    (tmp_path / "project").mkdir()
    (tmp_path / "project" / "main.py").write_text("print('hi')\n", encoding="utf-8")
    args = build_parser().parse_args([str(tmp_path / "project"), "--all", "--output-dir", str(tmp_path / "out")])
    assert run_exporter(args, None)[0] == 0
    captured = capsys.readouterr()
    assert "written as 1 part, as with --split" in " ".join((captured.out + captured.err).split())
