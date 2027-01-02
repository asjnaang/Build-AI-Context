"""Rules for the GitHub workflows that nothing else checks before a release."""

import re
from pathlib import Path

WORKFLOWS = Path(__file__).parents[1] / ".github/workflows"


def test_a_called_workflow_has_a_lock_for_each_caller():
    """One lock for all callers lets a release of the plugins cancel a release to PyPI, and the other way round."""
    called = [p for p in WORKFLOWS.glob("*.yml") if re.search(r"^  workflow_call:", p.read_text("utf-8"), re.MULTILINE)]
    assert called
    for path in called:
        group = re.search(r"^concurrency:\n  group: (.+)$", path.read_text("utf-8"), re.MULTILINE)
        assert group, f"{path.name} has no lock: two pushes would build side by side"
        assert "github.workflow }}" in group[1] and "github.ref }}" in group[1], path.name
