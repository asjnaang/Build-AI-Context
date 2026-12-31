//! `fnmatch.fnmatch` for the policy's skip and secret patterns, which use only `*` and `?`.
//! Windows folds case like `os.path.normcase`; elsewhere matching is case-sensitive.

use std::borrow::Cow;

fn fold(text: &str) -> Cow<'_, str> {
    if cfg!(windows) {
        text.to_lowercase().replace('/', "\\").into()
    } else {
        text.into()
    }
}

fn matches_chars(name: &[char], pattern: &[char]) -> bool {
    // Iterative wildcard match with backtracking on the last `*`.
    let (mut n, mut p) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while n < name.len() {
        if p < pattern.len() && (pattern[p] == '?' || pattern[p] == name[n]) {
            n += 1;
            p += 1;
        } else if p < pattern.len() && pattern[p] == '*' {
            star = Some((p, n));
            p += 1;
        } else if let Some((sp, sn)) = star {
            p = sp + 1;
            n = sn + 1;
            star = Some((sp, sn + 1));
        } else {
            return false;
        }
    }
    pattern[p..].iter().all(|&c| c == '*')
}

/// `fnmatch.fnmatch(name, pattern)` for patterns without `[`.
pub fn fnmatch(name: &str, pattern: &str) -> bool {
    debug_assert!(
        !pattern.contains('['),
        "character classes are not supported"
    );
    matches_folded(&fold(name), &fold(pattern))
}

fn matches_folded(name: &str, pattern: &str) -> bool {
    // A scan asks this for every path, so the usual patterns, with one `*` at most, are compared as text.
    match pattern.split_once('*') {
        None if !pattern.contains('?') => return name == pattern,
        Some((start, end)) if !start.contains('?') && !end.contains(['*', '?']) => {
            return name.len() >= start.len() + end.len()
                && name.starts_with(start)
                && name.ends_with(end)
        }
        _ => {}
    }
    let name: Vec<char> = name.chars().collect();
    let pattern: Vec<char> = pattern.chars().collect();
    matches_chars(&name, &pattern)
}

/// `path_matches_any_pattern`: the whole relative path or its last component matches.
pub fn matches_any(rel_path: &str, patterns: &[String]) -> bool {
    let name = rel_path.rsplit('/').next().unwrap_or(rel_path);
    patterns
        .iter()
        .any(|pattern| fnmatch(rel_path, pattern) || fnmatch(name, pattern))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wildcards() {
        assert!(fnmatch("a/b.pem", "*.pem"));
        assert!(fnmatch(".env.local", ".env.*"));
        assert!(!fnmatch(".env", ".env.*"));
        assert!(fnmatch("x~", "*~"));
        assert!(fnmatch("ab", "a?"));
        assert!(!fnmatch("abc", "a?"));
        assert!(matches_any("deep/id_rsa", &["id_rsa".to_string()]));
    }

    #[test]
    fn policy_patterns_use_only_supported_wildcards() {
        let policy = crate::policy::scan_policy();
        for pattern in policy
            .extra_excluded_patterns
            .iter()
            .chain(&policy.secret_patterns)
        {
            assert!(
                !pattern.contains('[') && !pattern.contains('\\'),
                "{pattern}"
            );
        }
    }
}
