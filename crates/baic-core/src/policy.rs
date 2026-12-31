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

/// The scanner's view of the policy, typed.
pub struct ScanPolicy {
    /// Categories in file order; the first one listing a suffix wins.
    pub category_extensions: Vec<(String, Vec<String>)>,
    pub category_aliases: Vec<(String, String)>,
    pub category_names: Vec<String>,
    pub special_filenames: Vec<String>,
    /// Folder names to skip; some hold a `*`.
    pub excluded_dirs: Vec<String>,
    /// Folders skipped only in some places, by name.
    pub excluded_dirs_when: Vec<(String, SkippedWhen)>,
    pub excluded_prefixes: Vec<String>,
    pub extra_excluded_patterns: Vec<String>,
    pub secret_patterns: Vec<String>,
    /// Those of them that `--include-secret-files` brings in as text.
    pub text_secret_patterns: Vec<String>,
}

/// What makes an export skip a folder: any one of these is enough.
pub struct SkippedWhen {
    /// Names of the folder it lies in.
    pub inside: Vec<String>,
    /// Names of a file next to it; some hold a `*`.
    pub beside: Vec<String>,
    /// Entries in it.
    pub holds: Vec<String>,
}

fn strings(value: &Value) -> Vec<String> {
    value
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

/// Typed policy, parsed once.
pub fn scan_policy() -> &'static ScanPolicy {
    static SCAN: OnceLock<ScanPolicy> = OnceLock::new();
    SCAN.get_or_init(|| {
        let p = policy();
        let pairs = |key: &str| -> Vec<(String, Value)> {
            p[key]
                .as_object()
                .map(|map| map.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
                .unwrap_or_default()
        };
        ScanPolicy {
            category_extensions: pairs("categoryExtensions")
                .into_iter()
                .map(|(k, v)| (k, strings(&v)))
                .collect(),
            category_aliases: pairs("categoryAliases")
                .into_iter()
                .filter_map(|(k, v)| v.as_str().map(|v| (k, v.to_string())))
                .collect(),
            category_names: pairs("categoryDescriptions")
                .into_iter()
                .map(|(k, _)| k)
                .collect(),
            special_filenames: strings(&p["specialFilenames"]),
            excluded_dirs: strings(&p["defaultExcludedDirs"]),
            excluded_dirs_when: pairs("excludedDirsWhen")
                .into_iter()
                .map(|(name, when)| {
                    let when = SkippedWhen {
                        inside: strings(&when["in"]),
                        beside: strings(&when["beside"]),
                        holds: strings(&when["holds"]),
                    };
                    (name, when)
                })
                .collect(),
            excluded_prefixes: strings(&p["defaultExcludedPrefixes"]),
            extra_excluded_patterns: strings(&p["extraExcludedPatterns"]),
            secret_patterns: strings(&p["defaultSecretPatterns"]),
            text_secret_patterns: strings(&p["textSecretPatterns"]),
        }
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
