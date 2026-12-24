"""The parity harness's own rules: normalization and masking must not hide real differences."""
from pathlib import Path

from tests.parity import run


def test_normalize_masks_file_stamps_iso_times_and_root():
    project = Path("/tmp/x/proj")
    text = "proj_manifest_20261222T083432.json at 2026-12-22T08:34:32.120Z in /tmp/x/proj/src"
    assert run.normalize(text, project) == "proj_manifest_TIMESTAMP.json at TIMESTAMP in PROJECT_ROOT/src"


def test_normalize_keeps_other_digits():
    assert run.normalize("lines 20261222 and 083432", Path("/nowhere")) == "lines 20261222 and 083432"


def test_mask_transport_hides_only_hashes_and_sizes():
    data = {"payloads": [{"payload_sha256": "ab", "payload_size_bytes": 5, "part": 1, "entries": ["a.py"]}]}
    assert run.mask_transport(data) == {
        "payloads": [{"payload_sha256": "MASKED", "payload_size_bytes": "MASKED", "part": 1, "entries": ["a.py"]}]
    }
