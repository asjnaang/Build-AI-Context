"""
Secret redaction module for build_ai_context.

Automatically redacts tokens, API keys, passwords, and other secrets
from source code before bundling.
"""

from __future__ import annotations

import re
from collections.abc import Sequence

REDACTION_MARK = "<REDACTED>"

# ---------------------------------------------------------------------------
# Compiled patterns
# ---------------------------------------------------------------------------

# JWT tokens (three base64 segments)
_RE_JWT = re.compile(r"\beyJ[A-Za-z0-9_\-]{10,}\.[A-Za-z0-9_\-]{10,}\.[A-Za-z0-9_\-]{10,}\b")

# Authorization: Bearer <token>
_RE_BEARER = re.compile(
    r"(Authorization\s*:\s*Bearer\s+)([A-Za-z0-9\-_\.=]+)",
    flags=re.IGNORECASE,
)
_RE_BEARER_JSON = re.compile(
    r'("Authorization"\s*:\s*")Bearer\s+[^"]+(")',
    flags=re.IGNORECASE,
)

# API key patterns in headers/variables
_RE_API_KEY_HEADER = re.compile(
    r'(?i)((?:x-api-key|api-key|apikey|api_key)["\s:=]+)(["\']?[A-Za-z0-9_\-\.]{8,}["\']?)',
)

# JSON-style secret keys
_RE_JSON_SECRET = re.compile(
    r'(?i)("(?:api[_-]?key|token|secret|password|client[_-]?secret|access[_-]?token|'
    r'refresh[_-]?token|bearer|auth_token|private[_-]?key|credentials)"'
    r'\s*:\s*)"[^"]*"',
)

# YAML-style secrets - only match clearly secret-related keys, not bare "key"
_RE_YAML_SECRET = re.compile(
    r"(?i)(api[_-]?key|token|secret|password|client[_-]?secret|access[_-]?token|"
    r"refresh[_-]?token|bearer|auth_token|private[_-]?key|credentials|"
    r"secret[_-]?key|signing[_-]?key)"
    r"\s*:\s*(\S+)",
)

# URL query params with secrets - only match clearly secret params, not bare "key="
_RE_URL_SECRET = re.compile(
    r"(?i)\b((?:token|access_token|refresh_token|api_key|apikey|secret|"
    r"sig|signature|auth|bearer|password|passwd|pwd)=)([^&\s\"]+)",
)

# Private keys. A key that ends on its own line, then the marks and lines of a longer one
_KEY_NAME = r"[A-Z0-9 ]*PRIVATE KEY(?: BLOCK)?-----"
_RE_KEY_ONE_LINE = re.compile(rf"(-----BEGIN {_KEY_NAME})[^\n]*?(-----END {_KEY_NAME})")
_RE_KEY_BEGIN = re.compile(rf"-----BEGIN {_KEY_NAME}")
_RE_KEY_END = re.compile(rf"-----END {_KEY_NAME}")
_RE_KEY_DATA = re.compile(r"[A-Za-z0-9+/=]{16,}")
# Indentation and up to two diff marks, kept in front of a hidden line
_RE_LINE_LEAD = re.compile(r"^[ \t]*[+\-]{0,2}[ \t]*")
# A line that can belong to a key whose end is missing: key data, quoted or not, or a key header
_RE_KEY_LINE = re.compile(
    r"^[ \t+\-\"']*(?:(?:Proc-Type|DEK-Info|Version|Comment): [^\n]*"
    r"|[A-Za-z0-9+/=]*(?:\\[rn])*[ \t\r\"'+,;)\\]*)$",
)

# ENV-style secrets (UPPERCASE names only to avoid false positives), also in diff lines.
# The name starts with a known secret word, or has one after a prefix (DB_PASSWORD, API_TOKEN).
# A bare "KEY" suffix (CACHE_KEY) or a longer word (MAX_TOKENS, COMPASS) does not count.
_RE_ENV_SECRET = re.compile(
    r"(?m)^(?P<lead>[ \t]*(?:[+\-]{1,2}[ \t]*)?(?:export[ \t]+)?)"
    r"(?P<key>"
    r"(?:SECRET_KEY|API_KEY|PRIVATE_KEY|SIGNING_KEY|CLIENT_SECRET|API_SECRET|"
    r"ACCESS_KEY|AUTH_TOKEN|BEARER_TOKEN|CREDENTIALS|TOKEN|PASSWORD|PASS|"
    r"SIGNING_SECRET|API_PASSWORD|CLIENT_KEY)[A-Z0-9_]*"
    r"|[A-Z0-9_]*_(?:SECRET|PASSWORD|PASSWD|PASS|TOKEN|CREDENTIALS|API_KEY|ACCESS_KEY|"
    r"PRIVATE_KEY|SIGNING_KEY|CLIENT_KEY|SECRET_KEY)[0-9]*(?:_[A-Z0-9_]*)?"
    r")"
    r"[ \t]*=[ \t]*(?P<val>.*)$",
)

# Base64-encoded secrets in assignments (e.g., secret_key = "dGhpcyBpcyBhIHNlY3JldA==")
_RE_BASE64_SECRET = re.compile(
    r'(?i)((?:secret|private|signing)[_-]?key(?:_[a-z]+)?)\s*=\s*[\'"]([A-Za-z0-9+/]{20,}={0,2})[\'"]',
)

# Generic hex token assignments (32+ hex chars) - require secret-related prefix
_RE_HEX_TOKEN = re.compile(
    r'(?i)((?:secret|token|password|auth)[_-]?(?:key|value|hash|secret)?)\s*=\s*[\'"]([0-9a-f]{32,})[\'"]',
)

# AWS-style keys
_RE_AWS_KEY = re.compile(r"(AKIA[0-9A-Z]{16})")

# GitHub tokens
_RE_GITHUB_TOKEN = re.compile(r"(gh[pousr]_[A-Za-z0-9_]{36,251})")

# Slack tokens
_RE_SLACK_TOKEN = re.compile(
    r"(xox[bpors]-[0-9]{10,13}-[0-9]{10,13}[a-zA-Z0-9-]*)",
)

# Google API key
_RE_GOOGLE_API_KEY = re.compile(r"(AIza[0-9A-Za-z\-_]{35})")

# Stripe keys
_RE_STRIPE_KEY = re.compile(r"(sk_live_[0-9a-zA-Z]{24,})")

# Twilio API keys
_RE_TWILIO_KEY = re.compile(r"(SK[0-9a-fA-F]{32})")


def mask_private_keys(lines: Sequence[str]) -> list[str]:
    """
    Hide private keys that span lines. Returns as many lines as it gets, so line numbers hold.

    Needs the whole file: a single line of a key does not show that it is one. A key without its
    end mark is hidden for as long as the lines look like key data.
    """
    out = [_RE_KEY_ONE_LINE.sub(rf"\1{REDACTION_MARK}\2", line) for line in lines]
    index = 0
    while index < len(out):
        begins = list(_RE_KEY_BEGIN.finditer(out[index]))
        first = index + 1
        if not begins or _RE_KEY_END.search(out[index], begins[-1].end()):
            index = first
            continue
        mark = begins[-1].end()
        out[index] = out[index][:mark] + _RE_KEY_DATA.sub(REDACTION_MARK, out[index][mark:])
        last = first
        while last < len(out) and not _RE_KEY_END.search(out[last]) and not _RE_KEY_BEGIN.search(out[last]):
            last += 1
        end = _RE_KEY_END.search(out[last]) if last < len(out) else None
        if end:
            out[last] = _RE_KEY_DATA.sub(REDACTION_MARK, out[last][: end.start()]) + out[last][end.start() :]
        for number in range(first, last):
            line = out[number]
            if not end and not _RE_KEY_LINE.match(line):
                break
            lead = _RE_LINE_LEAD.match(line).group(0)
            if line[len(lead) :].strip():
                out[number] = lead + REDACTION_MARK
        index = last
    return out


def redact_text(text: str) -> str:
    """
    Redact secrets, tokens, and keys from text while preserving structure.

    This function is safe to call on any source code and will not break
    the file structure - it only replaces secret values with <REDACTED>.
    """
    if not text or not isinstance(text, str):
        return text if text else ""

    # Private keys (every line stays a line)
    if "PRIVATE KEY" in text:
        text = "\n".join(mask_private_keys(text.split("\n")))

    # Authorization headers
    text = _RE_BEARER.sub(rf"\1{REDACTION_MARK}", text)
    text = _RE_BEARER_JSON.sub(rf"\1Bearer {REDACTION_MARK}\2", text)

    # API key headers
    text = _RE_API_KEY_HEADER.sub(rf"\1{REDACTION_MARK}", text)

    # JWTs
    text = _RE_JWT.sub(REDACTION_MARK, text)

    # Cloud provider tokens
    text = _RE_AWS_KEY.sub(REDACTION_MARK, text)
    text = _RE_GITHUB_TOKEN.sub(REDACTION_MARK, text)
    text = _RE_SLACK_TOKEN.sub(REDACTION_MARK, text)
    text = _RE_GOOGLE_API_KEY.sub(REDACTION_MARK, text)
    text = _RE_STRIPE_KEY.sub(REDACTION_MARK, text)
    text = _RE_TWILIO_KEY.sub(REDACTION_MARK, text)

    # JSON secrets
    text = _RE_JSON_SECRET.sub(rf'\1"{REDACTION_MARK}"', text)

    # YAML secrets (be careful not to break non-secret YAML)
    def _redact_yaml(m: re.Match) -> str:
        key = m.group(1)
        val = m.group(2).strip()
        if not val or val in ('""', "''", "null", "~"):
            return m.group(0)
        return f"{key}: {REDACTION_MARK}"

    text = _RE_YAML_SECRET.sub(_redact_yaml, text)

    # URL query secrets
    text = _RE_URL_SECRET.sub(rf"\1{REDACTION_MARK}", text)

    # Base64 secrets
    text = _RE_BASE64_SECRET.sub(rf'\1="{REDACTION_MARK}"', text)

    # Hex token assignments
    text = _RE_HEX_TOKEN.sub(rf"\1='{REDACTION_MARK}'", text)

    # ENV secrets (UPPERCASE only)
    def _redact_env_line(m: re.Match) -> str:
        lead, key = m.group("lead"), m.group("key")
        val = (m.group("val") or "").rstrip()

        if val.strip() == "":
            return m.group(0)

        v = val.strip()
        if (v.startswith('"') and v.endswith('"')) or (v.startswith("'") and v.endswith("'")):
            q = v[0]
            return f"{lead}{key}={q}{REDACTION_MARK}{q}"
        return f"{lead}{key}={REDACTION_MARK}"

    text = _RE_ENV_SECRET.sub(_redact_env_line, text)

    return text


def redact_lines(lines: list[str]) -> list[str]:
    """Redact secrets from the lines of one file."""
    return [redact_text(line) for line in mask_private_keys(lines)]
