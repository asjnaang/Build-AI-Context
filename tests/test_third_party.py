"""Every package with the Rust program carries the licences of the libraries inside it."""

import importlib.util
import zipfile
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parents[1]


def load(path):
    spec = importlib.util.spec_from_file_location(Path(path).stem.replace("-", "_"), ROOT / path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


third_party = load("ide/scripts/third_party.py")
layout = load("ide/scripts/engine_layout.py")
check_package = load("ide/scripts/check-package.py")
platform_wheels = load("python/platform_wheels.py")


def crate(folder, name, licence="MIT", text=None, source="registry"):
    home = folder / name
    home.mkdir()
    if text:
        (home / "LICENSE-MIT").write_text(text, encoding="utf-8")
    manifest = str(home / "Cargo.toml")
    return {
        "id": name,
        "name": name,
        "version": "1.0.0",
        "license": licence,
        "repository": None,
        "source": source,
        "manifest_path": manifest,
    }


def graph(packages, edges):
    nodes = [
        {
            "id": p["id"],
            "deps": [
                {"pkg": to, "dep_kinds": [{"kind": kind}]} for to, kind in edges.get(p["id"], [])
            ],
        }
        for p in packages
    ]
    return {"packages": packages, "resolve": {"nodes": nodes}}


def test_names_what_is_linked_and_groups_equal_texts(tmp_path):
    packages = [
        crate(tmp_path, "baic", source=None),
        crate(tmp_path, "direct", text="Copyright Ann"),
        crate(tmp_path, "deep", text="Copyright Ann"),
        crate(tmp_path, "tool", text="Copyright Bob"),
    ]
    text = third_party.notices(
        graph(packages, {"baic": [("direct", None), ("tool", "build")], "direct": [("deep", None)]})
    )
    assert "- direct 1.0.0: MIT" in text and "- deep 1.0.0: MIT" in text
    assert "tool" not in text and "- baic" not in text
    assert text.count("Copyright Ann") == 1 and "\ndeep 1.0.0, direct 1.0.0\n" in text


def test_a_library_without_a_text_is_refused_unless_apache_covers_it(tmp_path):
    packages = [crate(tmp_path, "baic", source=None), crate(tmp_path, "bare", "MIT OR Apache-2.0")]
    assert "Version 2.0, January 2004" in third_party.notices(
        graph(packages, {"baic": [("bare", None)]})
    )
    packages[1]["license"] = "MIT"
    with pytest.raises(SystemExit, match="bare 1.0.0 .MIT. has no licence text"):
        third_party.notices(graph(packages, {"baic": [("bare", None)]}))


def test_staging_needs_and_copies_the_licences(tmp_path):
    built = tmp_path / "artifacts" / "baic-x86_64-unknown-linux-musl"
    built.mkdir(parents=True)
    (built / "baic").write_bytes(b"program")
    with pytest.raises(layout.LayoutError, match="missing licences"):
        layout.stage(tmp_path / "artifacts", tmp_path / "bin", ["linux-x64"])
    (built / "THIRD-PARTY-NOTICES.txt").write_text("- serde 1.0.0: MIT\n", encoding="utf-8")
    layout.stage(tmp_path / "artifacts", tmp_path / "bin", ["linux-x64"])
    assert "serde" in (tmp_path / "bin" / "THIRD-PARTY-NOTICES.txt").read_text(encoding="utf-8")


def test_a_package_with_an_engine_and_no_licences_is_refused(tmp_path):
    package = tmp_path / "plugin.zip"
    with zipfile.ZipFile(package, "w") as archive:
        archive.writestr("extension/bin/SHA256SUMS", "")
    with zipfile.ZipFile(package, "a") as archive:
        with pytest.raises(ValueError, match="without the licences"):
            check_package.check_engine_licenses(archive)
        archive.writestr("extension/bin/THIRD-PARTY-NOTICES.txt", "- serde 1.0.0: MIT\n")
        check_package.check_engine_licenses(archive)


def test_each_wheel_carries_the_licences(tmp_path):
    universal = tmp_path / "build_ai_context-1.0-py3-none-any.whl"
    with zipfile.ZipFile(universal, "w") as wheel:
        wheel.writestr(
            "build_ai_context-1.0.dist-info/WHEEL", "Wheel-Version: 1.0\nTag: py3-none-any\n"
        )
        wheel.writestr("build_ai_context-1.0.dist-info/RECORD", "")
    rust = tmp_path / "built" / "baic-2.0-py3-none-win_amd64.whl"
    rust.parent.mkdir()
    with zipfile.ZipFile(rust, "w") as wheel:
        wheel.writestr("baic-2.0.data/scripts/baic.exe", b"program")
    with pytest.raises(SystemExit, match="need their licences"):
        platform_wheels.add_program(universal, rust, tmp_path)
    rust.with_name("THIRD-PARTY-NOTICES.txt").write_text("- serde 1.0.0: MIT\n", encoding="utf-8")
    with zipfile.ZipFile(platform_wheels.add_program(universal, rust, tmp_path)) as made:
        assert b"serde" in made.read("build_ai_context/bin/THIRD-PARTY-NOTICES.txt")
        assert b"THIRD-PARTY-NOTICES.txt" in made.read("build_ai_context-1.0.dist-info/RECORD")
