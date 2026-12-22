#!/usr/bin/env python3
"""Decide whether one package's current version still needs publishing.

Usage: release_state.py {pypi|vscode|jetbrains}

Writes version, tag and publish=true|false to $GITHUB_OUTPUT (or stdout).
A version needs publishing when its release tag is absent from origin and the
store does not already list it. A version the store already lists only needs
its tag (publish=false, tag_only=true), which covers earlier manual uploads.
"""
from __future__ import annotations

import json
import os
import re
import subprocess
import sys
import urllib.error
import urllib.request
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
TIMEOUT = 30


def _get_json(url: str, body: dict | None = None, headers: dict | None = None):
    data = json.dumps(body).encode() if body is not None else None
    req = urllib.request.Request(url, data=data, headers=headers or {})
    try:
        with urllib.request.urlopen(req, timeout=TIMEOUT) as resp:
            return json.load(resp)
    except urllib.error.HTTPError as err:
        if err.code == 404:
            return None
        raise


def skip_reason(version) -> str | None:
    """Why a PyPI version must not publish from main, or None. Pre-releases stay on their branch."""
    if version.is_devrelease or version.local:
        return "a dev/local build"
    if version.is_prerelease:
        return "a pre-release"
    return None


def pypi() -> tuple[str, str, set[str]]:
    import tomllib

    from packaging.version import Version

    meta = tomllib.loads((ROOT / "pyproject.toml").read_text())["project"]
    version = Version(meta["version"])
    reason = skip_reason(version)
    if reason:
        raise SystemExit(f"skip: {version} is {reason}; bump to a release version to publish")
    data = _get_json(f"https://pypi.org/pypi/{meta['name']}/json")
    published = {Version(v) for v in data["releases"]} if data else set()
    if version not in published and published and version < max(published):
        raise SystemExit(f"error: {version} is lower than published {max(published)}; increment the version")
    return str(version), str(version), {str(v) for v in published}


def vscode() -> tuple[str, str, set[str]]:
    pkg = json.loads((ROOT / "ide/vscode/package.json").read_text())
    ext_id = f"{pkg['publisher']}.{pkg['name']}"
    data = _get_json(
        "https://marketplace.visualstudio.com/_apis/public/gallery/extensionquery",
        {"filters": [{"criteria": [{"filterType": 7, "value": ext_id}]}], "flags": 1},
        {"Content-Type": "application/json", "Accept": "application/json;api-version=3.0-preview.1"},
    )
    exts = data["results"][0]["extensions"] if data else []
    published = {v["version"] for e in exts for v in e["versions"]}
    return pkg["version"], f"vscode-v{pkg['version']}", published


def jetbrains() -> tuple[str, str, set[str]]:
    props = (ROOT / "ide/intellij/gradle.properties").read_text()
    version = re.search(r"^version=(.+)$", props, re.M).group(1).strip()
    # Updates under moderation are not listed publicly, so the tag is the record.
    data = _get_json("https://plugins.jetbrains.com/api/plugins/intellij/com.asjnaang.buildaicontext")
    published: set[str] = set()
    if data and data.get("id"):
        updates = _get_json(f"https://plugins.jetbrains.com/api/plugins/{data['id']}/updates?size=100") or []
        published = {u["version"] for u in updates}
    return version, f"jetbrains-v{version}", published


def tag_exists(tag: str) -> bool:
    out = subprocess.run(
        ["git", "ls-remote", "--tags", "origin", f"refs/tags/{tag}"],
        cwd=ROOT, capture_output=True, text=True, check=True,
    ).stdout
    return bool(out.strip())


def main() -> int:
    target = sys.argv[1] if len(sys.argv) > 1 else ""
    if target not in {"pypi", "vscode", "jetbrains"}:
        print(__doc__, file=sys.stderr)
        return 2
    outputs = {"publish": "false", "tag_only": "false", "version": "", "tag": ""}
    try:
        version, tag, published = globals()[target]()
    except SystemExit as stop:
        message = str(stop)
        print(f"{target}: {message}")
        if message.startswith("error:"):
            return 1
    else:
        outputs.update(version=version, tag=tag)
        tagged = tag_exists(tag)
        live = version in published
        if not tagged and not live:
            outputs["publish"] = "true"
        elif not tagged and live:
            outputs["tag_only"] = "true"
        print(f"{target}: version={version} tag={tag} tagged={tagged} live={live} -> publish={outputs['publish']}")
    sink = os.environ.get("GITHUB_OUTPUT")
    lines = "".join(f"{k}={v}\n" for k, v in outputs.items())
    if sink:
        with open(sink, "a") as fh:
            fh.write(lines)
    else:
        sys.stdout.write(lines)
    return 0


if __name__ == "__main__":
    sys.exit(main())
