//! `--redact`: replace common secret shapes with `<REDACTED>`, in the same order as `redact.py`.

use regex::{Captures, Regex};
use std::sync::OnceLock;

pub const REDACTION_MARK: &str = "<REDACTED>";

/// The block a private key is replaced with (built from parts so it never reads as a key in source).
static PRIVATE_KEY_REPLACEMENT: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
    let label = ["PRIVATE", "KEY"].join(" ");
    format!("-----BEGIN {label}-----\n{REDACTION_MARK}\n-----END {label}-----")
});

struct Patterns {
    private_key: Regex,
    bearer: Regex,
    bearer_json: Regex,
    api_key_header: Regex,
    jwt: Regex,
    tokens: Vec<Regex>,
    json_secret: Regex,
    yaml_secret: Regex,
    url_secret: Regex,
    base64_secret: Regex,
    hex_token: Regex,
    env_secret: Regex,
}

fn patterns() -> &'static Patterns {
    static CELL: OnceLock<Patterns> = OnceLock::new();
    CELL.get_or_init(|| {
        let re = |p: &str| Regex::new(p).expect("redaction patterns compile");
        Patterns {
            private_key: re(r"(?s)-----BEGIN [A-Z0-9 ]*PRIVATE KEY-----.*?-----END [A-Z0-9 ]*PRIVATE KEY-----"),
            bearer: re(r"(?i)(Authorization\s*:\s*Bearer\s+)([A-Za-z0-9\-_\.=]+)"),
            bearer_json: re(r#"(?i)("Authorization"\s*:\s*")Bearer\s+[^"]+(")"#),
            api_key_header: re(
                r#"(?i)((?:x-api-key|api-key|apikey|api_key)["\s:=]+)(["']?[A-Za-z0-9_\-\.]{8,}["']?)"#,
            ),
            jwt: re(r"\beyJ[A-Za-z0-9_\-]{10,}\.[A-Za-z0-9_\-]{10,}\.[A-Za-z0-9_\-]{10,}\b"),
            tokens: [
                r"(AKIA[0-9A-Z]{16})",
                r"(gh[pousr]_[A-Za-z0-9_]{36,251})",
                r"(xox[bpors]-[0-9]{10,13}-[0-9]{10,13}[a-zA-Z0-9-]*)",
                r"(AIza[0-9A-Za-z\-_]{35})",
                r"(sk_live_[0-9a-zA-Z]{24,})",
                r"(SK[0-9a-fA-F]{32})",
            ]
            .iter()
            .map(|p| re(p))
            .collect(),
            json_secret: re(
                r#"(?i)("(?:api[_-]?key|token|secret|password|client[_-]?secret|access[_-]?token|refresh[_-]?token|bearer|auth_token|private[_-]?key|credentials)"\s*:\s*)"[^"]*""#,
            ),
            yaml_secret: re(
                r"(?i)(api[_-]?key|token|secret|password|client[_-]?secret|access[_-]?token|refresh[_-]?token|bearer|auth_token|private[_-]?key|credentials|secret[_-]?key|signing[_-]?key)\s*:\s*(\S+)",
            ),
            url_secret: re(
                r#"(?i)\b((?:token|access_token|refresh_token|api_key|apikey|secret|sig|signature|auth|bearer|password|passwd|pwd)=)([^&\s"]+)"#,
            ),
            base64_secret: re(
                r#"(?i)((?:secret|private|signing)[_-]?key(?:_[a-z]+)?)\s*=\s*['"]([A-Za-z0-9+/]{20,}={0,2})['"]"#,
            ),
            hex_token: re(
                r#"(?i)((?:secret|token|password|auth)[_-]?(?:key|value|hash|secret)?)\s*=\s*['"]([0-9a-f]{32,})['"]"#,
            ),
            env_secret: re(
                r"(?m)^\s*(?:export\s+)?(?P<key>(?:SECRET_KEY|API_KEY|PRIVATE_KEY|SIGNING_KEY|CLIENT_SECRET|API_SECRET|ACCESS_KEY|AUTH_TOKEN|BEARER_TOKEN|CREDENTIALS|TOKEN|PASSWORD|PASS|SIGNING_SECRET|API_PASSWORD|CLIENT_KEY)[A-Z0-9_]*)\s*=\s*(?P<val>.*)$",
            ),
        }
    })
}

fn py_strip(text: &str) -> &str {
    text.trim_matches(crate::text::is_py_space)
}

/// `redact_text`.
pub fn redact_text(text: &str) -> String {
    if text.is_empty() {
        return String::new();
    }
    let p = patterns();
    let mut text = p
        .private_key
        .replace_all(text, PRIVATE_KEY_REPLACEMENT.as_str())
        .into_owned();
    text = p.bearer.replace_all(&text, "${1}<REDACTED>").into_owned();
    text = p
        .bearer_json
        .replace_all(&text, "${1}Bearer <REDACTED>${2}")
        .into_owned();
    text = p
        .api_key_header
        .replace_all(&text, "${1}<REDACTED>")
        .into_owned();
    text = p.jwt.replace_all(&text, REDACTION_MARK).into_owned();
    for token in &p.tokens {
        text = token.replace_all(&text, REDACTION_MARK).into_owned();
    }
    text = p
        .json_secret
        .replace_all(&text, "${1}\"<REDACTED>\"")
        .into_owned();
    text = p
        .yaml_secret
        .replace_all(&text, |m: &Captures| {
            let value = py_strip(&m[2]);
            if value.is_empty() || ["\"\"", "''", "null", "~"].contains(&value) {
                m[0].to_string()
            } else {
                format!("{}: {REDACTION_MARK}", &m[1])
            }
        })
        .into_owned();
    text = p
        .url_secret
        .replace_all(&text, "${1}<REDACTED>")
        .into_owned();
    text = p
        .base64_secret
        .replace_all(&text, "${1}=\"<REDACTED>\"")
        .into_owned();
    text = p
        .hex_token
        .replace_all(&text, "${1}='<REDACTED>'")
        .into_owned();
    p.env_secret
        .replace_all(&text, |m: &Captures| {
            let key = &m["key"];
            let value = m
                .name("val")
                .map_or("", |v| v.as_str())
                .trim_end_matches(crate::text::is_py_space);
            if py_strip(value).is_empty() {
                return m[0].to_string();
            }
            let v = py_strip(value);
            let quoted = |q: char| v.starts_with(q) && v.ends_with(q);
            if quoted('"') || quoted('\'') {
                let q = &v[..1];
                format!("{key}={q}{REDACTION_MARK}{q}")
            } else {
                format!("{key}={REDACTION_MARK}")
            }
        })
        .into_owned()
}

#[cfg(test)]
mod tests {
    use super::redact_text;

    #[test]
    fn common_secrets_are_redacted() {
        assert_eq!(
            redact_text("Authorization: Bearer abc.def"),
            "Authorization: Bearer <REDACTED>"
        );
        assert_eq!(redact_text("API_KEY=\"xyz\""), "API_KEY=\"<REDACTED>\"");
        assert_eq!(redact_text("password: hunter2"), "password: <REDACTED>");
        assert_eq!(redact_text("token: ~"), "token: ~");
        assert_eq!(
            redact_text("{\"token\": \"t\"}"),
            "{\"token\": \"<REDACTED>\"}"
        );
        assert_eq!(redact_text("plain text"), "plain text");
    }
}
