"""
Constants and configuration for build_ai_context package.
"""

import json
from datetime import datetime, timedelta, timezone
from pathlib import Path

_policy_path = Path(__file__).with_name("policy.json")
if not _policy_path.is_file():
    _policy_path = Path(__file__).resolve().parents[2] / "ide" / "policy" / "policy.json"
_policy = json.loads(_policy_path.read_text(encoding="utf-8"))

# Fixed bundle line limit and CLI defaults for source-file thresholds.
DEFAULT_MAX_LINES: int = _policy["bundleMaxLines"]
GENERATED_FILES_DIR: str = ".gen_files"
DEFAULT_OUTPUT_DIR: str = _policy["defaultOutputDir"]
DEFAULT_TEXT_ENCODING: str = _policy["textEncoding"]
LARGE_FILE_WARN_LINES: int = _policy["largeFileWarnLines"]
LARGE_FILE_SKIP_LINES: int = _policy["largeFileSkipLines"]

CATEGORY_EXTENSIONS: dict[str, set[str]] = {
    category: set(extensions) for category, extensions in _policy["categoryExtensions"].items()
}
SPECIAL_FILENAMES: set[str] = set(_policy["specialFilenames"])
DEFAULT_EXCLUDED_DIRS: set[str] = set(_policy["defaultExcludedDirs"])
# Skipped only with a file of these names beside the folder, or one of these entries in it.
EXCLUDED_DIRS_WHEN: dict[str, dict[str, list[str]]] = _policy["excludedDirsWhen"]
DEFAULT_EXCLUDED_PREFIXES: set[str] = set(_policy["defaultExcludedPrefixes"])
EXTRA_EXCLUDED_PATTERNS: set[str] = set(_policy["extraExcludedPatterns"])
DEFAULT_SECRET_PATTERNS: set[str] = set(_policy["defaultSecretPatterns"])
# Those of them that --include-secret-files brings in as text.
TEXT_SECRET_PATTERNS: set[str] = set(_policy["textSecretPatterns"])
CATEGORY_DESCRIPTIONS: dict[str, str] = dict(_policy["categoryDescriptions"])
CATEGORY_ALIASES: dict[str, str] = dict(_policy["categoryAliases"])

# Files to check for framework detection
INTERESTING_FILES: set[str] = {
    "pyproject.toml",
    "requirements.txt",
    "requirements-dev.txt",
    "requirements-ci.txt",
    "Pipfile",
    "package.json",
    "package-lock.json",
    "yarn.lock",
    "pnpm-lock.yaml",
    "tsconfig.json",
    "Podfile",
    "Gemfile",
    "Fastfile",
    "Makefile",
    "Dockerfile",
    "Jenkinsfile",
    "AndroidManifest.xml",
    "gradle.properties",
    "settings.gradle",
    "settings.gradle.kts",
    "build.gradle",
    "build.gradle.kts",
}


SINGAPORE_TIMEZONE = timezone(timedelta(hours=8), "Asia/Singapore")


def local_now() -> datetime:
    """Return the permission-free system-local time, falling back to Singapore."""
    try:
        current = datetime.now().astimezone()
        if current.utcoffset() is not None:
            return current
    except (OSError, ValueError):
        pass
    return datetime.now(SINGAPORE_TIMEZONE)


def generate_timestamp() -> str:
    """Generate a timestamp using local wall-clock time as YYYYMMDDTHHMMSS."""
    return local_now().strftime("%Y%m%dT%H%M%S")


def is_timestamp(s: str) -> bool:
    """Return True for current local timestamps and legacy UTC timestamps."""
    import re

    return bool(re.fullmatch(r"\d{8}T\d{6}(?:Z|[+-]\d{4})?", s))


def extract_timestamp_from_dir_name(dir_name: str) -> str:
    """Extract timestamp from directory name if present, else generate a new one."""
    parts = dir_name.split("_")
    if parts:
        last = parts[-1]
        if is_timestamp(last):
            return last
    return generate_timestamp()
