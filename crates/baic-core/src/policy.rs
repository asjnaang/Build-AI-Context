//! Shared policy (categories, skip lists, secret and redaction patterns), embedded at build time
//! from `ide/policy/policy.json`, the same file the Python CLI checks its constants against.

use serde_json::Value;
use std::sync::OnceLock;

/// The policy file exactly as shipped.
pub const POLICY_JSON: &str = include_str!("../../../ide/policy/policy.json");

/// Parsed policy; parsing is checked by a unit test, so this cannot fail at run time.
pub fn policy() -> &'static Value {
    static POLICY: OnceLock<Value> = OnceLock::new();
    POLICY.get_or_init(|| {
        serde_json::from_str(POLICY_JSON).expect("ide/policy/policy.json is valid JSON")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn policy_parses_and_has_the_keys_the_engine_needs() {
        let policy = policy();
        for key in [
            "bundleMaxLines",
            "categoryExtensions",
            "defaultExcludedDirs",
            "defaultSecretPatterns",
        ] {
            assert!(policy.get(key).is_some(), "missing {key}");
        }
        assert_eq!(policy["bundleMaxLines"], 8000);
    }
}
