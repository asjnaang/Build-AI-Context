"""Every package states the same license and carries the same license files."""

import json
import re
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
FOLDERS = [ROOT, ROOT / "python", ROOT / "ide" / "vscode"]


def test_license_files_are_the_same_everywhere():
    for name in ("LICENSE", "NOTICE"):
        assert len({(folder / name).read_text(encoding="utf-8") for folder in FOLDERS}) == 1
    title = (ROOT / "LICENSE").read_text(encoding="utf-8").split("\n")[1:3]
    assert [line.strip() for line in title] == ["Apache License", "Version 2.0, January 2004"]


def test_metadata_names_apache_2():
    for path in ("pyproject.toml", "python/pyproject.toml", "Cargo.toml"):
        text = (ROOT / path).read_text(encoding="utf-8")
        assert re.findall(r'^license = "(.+)"$', text, re.MULTILINE) == ["Apache-2.0"], path
        assert "MIT" not in text, path
    package = json.loads((ROOT / "ide/vscode/package.json").read_text(encoding="utf-8"))
    lock = json.loads((ROOT / "ide/vscode/package-lock.json").read_text(encoding="utf-8"))
    assert package["license"] == lock["packages"][""]["license"] == "Apache-2.0"
