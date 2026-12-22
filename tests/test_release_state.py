"""release_state.py publishes only final releases from main."""
import importlib.util
from pathlib import Path

import pytest

packaging_version = pytest.importorskip("packaging.version")
SCRIPT = Path(__file__).resolve().parents[1] / ".github" / "scripts" / "release_state.py"


def _module():
    spec = importlib.util.spec_from_file_location("release_state", SCRIPT)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


@pytest.mark.parametrize(
    "version, reason",
    [
        ("2.0.0a1", "a pre-release"),
        ("2.0.0rc2", "a pre-release"),
        ("1.4.0.dev3", "a dev/local build"),
        ("1.4.0+local", "a dev/local build"),
        ("1.4.0", None),
        ("2.0.0.post1", None),
    ],
)
def test_skip_reason(version, reason):
    assert _module().skip_reason(packaging_version.Version(version)) == reason
