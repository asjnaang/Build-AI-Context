"""Tests for ide/scripts/engine_layout.py against a real Rust baic binary (set BAIC_ENGINE to its path)."""

import importlib.util
import os
import tempfile
import unittest
from pathlib import Path
from zipfile import ZipFile

ROOT = Path(__file__).resolve().parents[1]
SPEC = importlib.util.spec_from_file_location("engine_layout", ROOT / "ide" / "scripts" / "engine_layout.py")
layout = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(layout)
ENGINE = os.environ.get("BAIC_ENGINE")


@unittest.skipUnless(ENGINE, "BAIC_ENGINE is not set to a Rust baic binary")
class EngineLayoutTest(unittest.TestCase):
    def setUp(self):
        self.work = Path(tempfile.mkdtemp())
        self.key = layout.host_key()
        triple, _ = layout.PLATFORMS[self.key]
        built = self.work / "artifacts" / f"baic-{triple}"
        built.mkdir(parents=True)
        (built / layout.exe_name(self.key)).write_bytes(Path(ENGINE).read_bytes())
        (built / "THIRD-PARTY-NOTICES.txt").write_text("- serde 1.0.0: MIT\n", encoding="utf-8")
        self.bin = self.work / "bin"
        layout.stage(self.work / "artifacts", self.bin, [self.key])

    def package(self, name="baic.vsix", tamper=False):
        archive = self.work / name
        with ZipFile(archive, "w") as package:
            for path in sorted(self.bin.rglob("*")):
                if path.is_file():
                    data = path.read_bytes() + (b"x" if tamper and path.name != "SHA256SUMS" else b"")
                    package.writestr("extension/bin/" + path.relative_to(self.bin).as_posix(), data)
        return archive

    def test_installs_starts_and_updates_from_the_package(self):
        engine = layout.smoke(self.package(), self.key, "1.0.0", self.work / "run")
        self.assertTrue(engine)
        self.assertTrue((self.work / "run" / "engines" / "1.0.0" / self.key).is_dir())
        self.assertTrue((self.work / "run" / "engines" / "1.0.0-next" / self.key).is_dir())

    def test_package_without_this_platform_is_refused_by_name(self):
        other = "windows-arm64" if self.key != "windows-arm64" else "linux-x64"
        with self.assertRaisesRegex(layout.LayoutError, f"no baic engine for {other} .*carries: {self.key}"):
            layout.smoke(self.package(), other, "1.0.0", self.work / "run")
        self.assertEqual(layout.main(["smoke", str(self.package()), "--key", other, "--expect-missing"]), 0)

    def test_binary_that_fails_its_checksum_is_not_started(self):
        with self.assertRaisesRegex(layout.LayoutError, "does not match its checksum"):
            layout.smoke(self.package(tamper=True), self.key, "1.0.0", self.work / "run")
        self.assertFalse((self.work / "run" / "engines").exists())

    def test_stage_names_a_missing_build(self):
        with self.assertRaisesRegex(layout.LayoutError, "missing build for darwin-x64"):
            layout.stage(self.work / "artifacts", self.work / "other", ["darwin-x64"])


if __name__ == "__main__":
    unittest.main()
