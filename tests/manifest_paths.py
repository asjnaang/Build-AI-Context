"""Read the file lists a manifest implies, so tests do not depend on its layout."""

from typing import Dict, List


def transported_paths(manifest: Dict) -> List[str]:
    """Return every logical file in the package, sorted."""
    paths = {entry["path"] for entry in manifest.get("archive_entries", [])}
    for record in manifest.get("transport", {}).get("reassembly", []):
        paths -= set(record["members"])
        paths.add(record["path"])
    for bundle in manifest["bundles"]:
        paths |= {item["path"] for item in bundle["files"] if item["category"] != "filetree"}
    return sorted(paths)


def selected_paths(manifest: Dict) -> List[str]:
    """Return every selected file: the packed ones and the ones left out on purpose."""
    left_out = manifest["transport_policy"]["omitted_files"] + manifest["skipped_during_pack"]
    return sorted({*transported_paths(manifest), *(item["path"] for item in left_out)})
