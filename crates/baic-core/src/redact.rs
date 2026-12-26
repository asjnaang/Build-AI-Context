//! `--redact`: replace common secret shapes with `<REDACTED>`, in the same order as `redact.py`.

use regex::{Captures, Regex};
use std::sync::OnceLock;

pub const REDACTION_MARK: &str = "<REDACTED>";

/// The rest of a private key's begin and end marks.
const KEY_NAME: &str = "[A-Z0-9 ]*PRIVATE KEY(?: BLOCK)?-----";

struct Patterns {
    key_one_line: Regex,
    key_begin: Regex,
    key_end: Regex,
    key_data: Regex,
    line_lead: Regex,
    key_line: Regex,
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
            key_one_line: re(&format!("(-----BEGIN {KEY_NAME})[^\\n]*?(-----END {KEY_NAME})")),
            key_begin: re(&format!("-----BEGIN {KEY_NAME}")),
            key_end: re(&format!("-----END {KEY_NAME}")),
            key_data: re(r"[A-Za-z0-9+/=]{16,}"),
            line_lead: re(r"^[ \t]*[+\-]{0,2}[ \t]*"),
            key_line: re(
                r#"^[ \t+\-"']*(?:(?:Proc-Type|DEK-Info|Version|Comment): [^\n]*|[A-Za-z0-9+/=]*(?:\\[rn])*[ \t\r"'+,;)\\]*)$"#,
            ),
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
                r"(?m)^(?P<lead>[ \t]*(?:[+\-]{1,2}[ \t]*)?(?:export[ \t]+)?)(?P<key>(?:SECRET_KEY|API_KEY|PRIVATE_KEY|SIGNING_KEY|CLIENT_SECRET|API_SECRET|ACCESS_KEY|AUTH_TOKEN|BEARER_TOKEN|CREDENTIALS|TOKEN|PASSWORD|PASS|SIGNING_SECRET|API_PASSWORD|CLIENT_KEY)[A-Z0-9_]*|[A-Z0-9_]*_(?:SECRET|PASSWORD|PASSWD|PASS|TOKEN|CREDENTIALS|API_KEY|ACCESS_KEY|PRIVATE_KEY|SIGNING_KEY|CLIENT_KEY|SECRET_KEY)[0-9]*(?:_[A-Z0-9_]*)?)[ \t]*=[ \t]*(?P<val>.*)$",
            ),
        }
    })
}

fn py_strip(text: &str) -> &str {
    text.trim_matches(crate::text::is_py_space)
}

/// Hide private keys that span lines, keeping the number of lines (`mask_private_keys`). Needs the whole
/// file: a single line of a key does not show that it is one. A key without its end mark is hidden for as
/// long as the lines look like key data.
pub fn mask_private_keys<S: AsRef<str>>(lines: &[S]) -> Vec<String> {
    let p = patterns();
    let mut out: Vec<String> = lines
        .iter()
        .map(|line| {
            p.key_one_line
                .replace_all(line.as_ref(), "${1}<REDACTED>${2}")
                .into_owned()
        })
        .collect();
    let mut index = 0;
    while index < out.len() {
        let first = index + 1;
        let mark = p.key_begin.find_iter(&out[index]).last().map(|m| m.end());
        let Some(mark) = mark.filter(|&at| !p.key_end.is_match(&out[index][at..])) else {
            index = first;
            continue;
        };
        let rest = p.key_data.replace_all(&out[index][mark..], REDACTION_MARK);
        out[index] = format!("{}{rest}", &out[index][..mark]);
        let mut last = first;
        while last < out.len()
            && !p.key_end.is_match(&out[last])
            && !p.key_begin.is_match(&out[last])
        {
            last += 1;
        }
        let end = out
            .get(last)
            .and_then(|line| p.key_end.find(line))
            .map(|m| m.start());
        if let Some(at) = end {
            let head = p.key_data.replace_all(&out[last][..at], REDACTION_MARK);
            out[last] = format!("{head}{}", &out[last][at..]);
        }
        for line in &mut out[first..last] {
            if end.is_none() && !p.key_line.is_match(line) {
                break;
            }
            let lead = p.line_lead.find(line).map_or(0, |m| m.end());
            if !py_strip(&line[lead..]).is_empty() {
                line.replace_range(lead.., REDACTION_MARK);
            }
        }
        index = last;
    }
    out
}

/// `redact_text`.
pub fn redact_text(text: &str) -> String {
    if text.is_empty() {
        return String::new();
    }
    let p = patterns();
    let mut text = if text.contains("PRIVATE KEY") {
        mask_private_keys(&text.split('\n').collect::<Vec<_>>()).join("\n")
    } else {
        text.to_string()
    };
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
            let (lead, key) = (&m["lead"], &m["key"]);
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
                format!("{lead}{key}={q}{REDACTION_MARK}{q}")
            } else {
                format!("{lead}{key}={REDACTION_MARK}")
            }
        })
        .into_owned()
}

#[cfg(test)]
mod tests {
    use super::{mask_private_keys, redact_text};

    #[test]
    fn shared_cases() {
        let spec: serde_json::Value = serde_json::from_str(
            &include_str!("../../../ide/testdata/redact-cases.json")
                .replace("{KEY}", &["PRIVATE", "KEY"].join(" "))
                .replace("{GITHUB_TOKEN}", &format!("ghp_{}", "Ab1".repeat(12)))
                .replace("{AWS_KEY}", &["AKIA", "IOSFODNN7EXAMPLE"].concat()),
        )
        .unwrap();
        for case in spec["cases"].as_array().unwrap() {
            let list = |key: &str| -> Vec<String> {
                let items = case[key].as_array().unwrap();
                items
                    .iter()
                    .map(|v| v.as_str().unwrap().to_string())
                    .collect()
            };
            let (lines, expected) = (list("lines"), list("expected"));
            let by_line: Vec<String> = mask_private_keys(&lines)
                .iter()
                .map(|line| redact_text(line))
                .collect();
            assert_eq!(by_line, expected, "{}", case["name"]);
            assert_eq!(
                redact_text(&lines.join("\n")),
                expected.join("\n"),
                "{}",
                case["name"]
            );
        }
    }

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
