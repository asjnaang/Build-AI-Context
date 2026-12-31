//! `.gitignore` matching as the Python CLI does it: pathspec 1.1.1 `gitwildmatch` patterns
//! (`GitIgnoreSpecPattern`), nested files rebased onto the scan root, last matching pattern wins.

use crate::text::py_rstrip;
use regex::Regex;
use std::borrow::Cow;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, OnceLock};

const DIR_MARK_CG: &str = "(?P<ps_d>/)";
const DIR_MARK_OPT: &str = "(?:(?P<ps_d>/)|$)";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PatternError(pub String);

impl std::fmt::Display for PatternError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Invalid git pattern: {:?}", self.0)
    }
}

enum Segment {
    Translated(String),
    RangeError,
}

/// `re.escape` for one character, written for the Rust regex syntax.
fn escape_char(c: char, out: &mut String) {
    out.push_str(&regex::escape(&c.to_string()));
}

/// `_translate_segment_glob(pattern, "raise")`.
fn translate_segment_glob(pattern: &str) -> Result<Segment, ()> {
    let chars: Vec<char> = pattern.chars().collect();
    let end = chars.len();
    let mut regex = String::new();
    let mut escape = false;
    let mut i = 0;
    while i < end {
        let c = chars[i];
        i += 1;
        if escape {
            escape = false;
            escape_char(c, &mut regex);
        } else if c == '\\' {
            escape = true;
        } else if c == '*' {
            regex.push_str("[^/]*");
        } else if c == '?' {
            regex.push_str("[^/]");
        } else if c == '[' {
            let mut j = i;
            if j < end && (chars[j] == '!' || chars[j] == '^') {
                j += 1;
            }
            if j < end && chars[j] == ']' {
                j += 1;
            }
            while j < end && chars[j] != ']' {
                j += 1;
            }
            if j < end {
                j += 1;
                let mut expr = String::from("[");
                if chars[i] == '!' || chars[i] == '^' {
                    expr.push('^');
                    i += 1;
                }
                // Python copies the body as is (doubling backslashes); escape what the Rust syntax
                // would read as nested classes or set operations, which Python treats literally.
                for &b in &chars[i..j - 1] {
                    match b {
                        '\\' => expr.push_str("\\\\"),
                        '[' | '&' | '~' => {
                            expr.push('\\');
                            expr.push(b);
                        }
                        _ => expr.push(b),
                    }
                }
                expr.push(']');
                regex.push_str(&expr);
                i = j;
            } else {
                return Ok(Segment::RangeError);
            }
        } else {
            escape_char(c, &mut regex);
        }
    }
    if escape {
        return Err(());
    }
    Ok(Segment::Translated(regex))
}

/// `GitIgnoreSpecPattern.pattern_to_regex`: `None` for a line that is not a pattern.
pub fn pattern_to_regex(line: &str) -> Result<Option<(String, bool)>, PatternError> {
    let mut pattern = if line.ends_with("\\ ") {
        line
    } else {
        py_rstrip(line)
    };
    if pattern.is_empty() || pattern.starts_with('#') || pattern == "/" {
        return Ok(None);
    }
    let include = if let Some(rest) = pattern.strip_prefix('!') {
        pattern = rest;
        false
    } else {
        true
    };
    let error = || PatternError(line.to_string());
    let mut segs: Vec<&str> = pattern.split('/').collect();
    let is_dir_pattern = segs.last().is_some_and(|s| s.is_empty());
    // __normalize_segments
    if segs[0].is_empty() {
        segs.remove(0);
    } else if (segs.len() == 1 || (segs.len() == 2 && segs[1].is_empty())) && segs[0] != "**" {
        segs.insert(0, "**");
    }
    if segs.is_empty() {
        return Err(error());
    }
    if segs.last().is_some_and(|s| s.is_empty()) {
        *segs.last_mut().unwrap() = "**";
    }
    let mut i = segs.len() - 1;
    while i > 0 {
        if segs[i - 1] == "**" && segs[i] == "**" {
            segs.remove(i);
        }
        i -= 1;
    }
    let count = segs.len();
    let override_regex = if count == 1 && segs[0] == "**" {
        Some(if is_dir_pattern { DIR_MARK_CG } else { "." })
    } else if count == 2 && segs[0] == "**" && segs[1] == "*" {
        Some(".")
    } else if count == 3 && segs[0] == "**" && segs[1] == "*" && segs[2] == "**" {
        Some(if is_dir_pattern { DIR_MARK_CG } else { "/" })
    } else {
        None
    };
    if let Some(regex) = override_regex {
        return Ok(Some((regex.to_string(), include)));
    }
    // __translate_segments
    let mut out = String::new();
    let mut need_slash = false;
    let end = count - 1;
    for (i, seg) in segs.iter().enumerate() {
        if *seg == "**" {
            if i == 0 {
                out.push_str("^(?:.+/)?");
            } else if i < end {
                out.push_str("(?:/.+)?");
                need_slash = true;
            } else {
                out.push_str(if is_dir_pattern { DIR_MARK_CG } else { "/" });
            }
        } else {
            if i == 0 {
                out.push('^');
            }
            if need_slash {
                out.push('/');
            }
            if *seg == "*" {
                out.push_str("[^/]+");
            } else {
                match translate_segment_glob(seg) {
                    Ok(Segment::Translated(regex)) => out.push_str(&regex),
                    Ok(Segment::RangeError) => return Ok(None),
                    Err(()) => return Err(error()),
                }
            }
            if i == end {
                out.push_str(DIR_MARK_OPT);
            }
            need_slash = true;
        }
    }
    Ok(Some((out, include)))
}

type Compiled = Result<Option<(Arc<Regex>, bool)>, PatternError>;

/// Compile each distinct line once per process; nested `.gitignore` files repeat their parents' lines.
fn compile(line: &str) -> Compiled {
    static CACHE: OnceLock<Mutex<HashMap<String, Compiled>>> = OnceLock::new();
    let cache = CACHE.get_or_init(Default::default);
    if let Some(hit) = cache.lock().unwrap().get(line) {
        return hit.clone();
    }
    let compiled = match pattern_to_regex(line) {
        Ok(Some((regex, include))) => match Regex::new(&regex) {
            Ok(regex) => Ok(Some((Arc::new(regex), include))),
            Err(_) => Err(PatternError(line.to_string())),
        },
        Ok(None) => Ok(None),
        Err(error) => Err(error),
    };
    cache
        .lock()
        .unwrap()
        .insert(line.to_string(), compiled.clone());
    compiled
}

/// Ends the last name of every rule and path, so a rule cannot match a path through a folder above it.
const END: char = '\x01';

/// Names with little in common: rules that hide every one hide a whole folder (`out/*`), not some names in it (`_*`).
const UNLIKE_NAMES: [&str; 5] = ["_", "a", "A", "0", "_a0"];

/// `FolderByFolderRules._end_rule`.
fn end_rule(line: &str) -> Vec<String> {
    // git drops spaces at the end, but no tabs.
    let trimmed = line.trim_end_matches(' ');
    let rule = if trimmed.len() < line.len() && trimmed.ends_with('\\') {
        &line[..trimmed.len() + 1]
    } else {
        trimmed
    };
    if rule.is_empty() || rule.starts_with('#') || rule == "/" || rule == "!/" {
        return Vec::new();
    }
    let (name, slash) = match rule.strip_suffix('/') {
        Some(name) => (name, "/"),
        None => (rule, ""),
    };
    let mut plain = String::new();
    for c in name.chars() {
        if !(c == '*' && plain.ends_with("**") && !plain.ends_with("\\**")) {
            plain.push(c);
        }
    }
    let mut names = vec![plain.clone()];
    // In a rule with a slash, git lets "**" cross folders after a plain name too: "/logs**", "/logs**/*.txt".
    let wild = plain.find(['*', '?', '[', '\\']).unwrap_or(plain.len());
    let (start, rest) = plain.split_at(wild);
    if plain.contains('/') && !matches!(start.chars().last(), None | Some('/' | '!')) {
        if rest == "**" {
            names = vec![format!("{start}*"), format!("{start}*/**")];
        } else if let Some(rest) = rest.strip_prefix("**/") {
            names = vec![format!("{start}*/**/{rest}"), format!("{start}{rest}")];
        }
    }
    let end = |name: &String| {
        let above = name.strip_suffix("**");
        let whole = above.is_some_and(|a| a.is_empty() || a == "!" || a.ends_with('/'));
        let all = if whole { "/*" } else { "" };
        format!("{name}{all}{END}{slash}")
    };
    names.iter().map(end).collect()
}

/// A `PathSpec.from_lines("gitwildmatch", lines)`.
pub struct Spec {
    patterns: Vec<(Arc<Regex>, bool)>,
}

impl Spec {
    pub fn from_lines<S: AsRef<str>>(lines: &[S]) -> Result<Spec, PatternError> {
        let mut patterns = Vec::new();
        for line in lines {
            if let Some(found) = compile(line.as_ref())? {
                patterns.push(found);
            }
        }
        Ok(Spec { patterns })
    }

    /// `match_file` on a root-relative POSIX path.
    pub fn matches(&self, path: &str) -> bool {
        let path = path
            .strip_prefix('/')
            .or_else(|| path.strip_prefix("./"))
            .unwrap_or(path);
        self.patterns
            .iter()
            .rev()
            .find(|(regex, _)| regex.is_match(path))
            .is_some_and(|(_, include)| *include)
    }

    /// Whether a rule hides one path, is not about the other, and none after it says otherwise.
    fn hides_only(&self, inside: &str, beside: &str) -> bool {
        for (regex, include) in self.patterns.iter().rev() {
            if regex.is_match(inside) && !(*include && regex.is_match(beside)) {
                return *include;
            }
        }
        false
    }
}

/// `_read_gitignore_lines`: UTF-8 lines, or the bytes that decode when the file is not UTF-8.
pub fn read_lines(path: &Path) -> Vec<String> {
    // Opening a named pipe waits for a writer.
    if !path.is_file() {
        return Vec::new();
    }
    let Ok(data) = std::fs::read(path) else {
        return Vec::new();
    };
    let text = match String::from_utf8(data) {
        Ok(text) => text,
        // Python falls back to the locale encoding with errors="ignore": UTF-8 on macOS and Linux,
        // the ANSI code page (cp1252 on most Western systems) on Windows.
        Err(error) if cfg!(windows) => decode_cp1252(error.as_bytes()),
        Err(error) => String::from_utf8_lossy(error.as_bytes()).replace('\u{fffd}', ""),
    };
    // read_text uses universal newlines before splitlines.
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    crate::text::splitlines(text.trim_start_matches('\u{feff}'))
        .into_iter()
        // git accepts lines that can never match, such as `[z-a]` or `name\`.
        .filter(|line| compile(line).is_ok())
        .map(str::to_string)
        .collect()
}

/// The rules of a repository's `info/exclude`, when `folder` is the top of one.
pub fn read_exclude_lines(folder: &Path) -> Vec<String> {
    match git_dir(folder) {
        Some(dir) => read_lines(&dir.join("info/exclude")),
        None => Vec::new(),
    }
}

/// The folder git keeps a repository's shared files in. Worktrees and submodules have a `.git` file that names theirs.
fn git_dir(folder: &Path) -> Option<PathBuf> {
    let git = folder.join(".git");
    if git.is_dir() {
        return Some(git);
    }
    if !git.is_file() {
        return None;
    }
    let text = std::fs::read_to_string(git).ok()?;
    let dir = folder.join(text.strip_prefix("gitdir:")?.trim());
    Some(match std::fs::read_to_string(dir.join("commondir")) {
        Ok(common) => dir.join(common.trim()),
        Err(_) => dir,
    })
}

/// The rules of the folders above the scanned one, up to the top of its repository, and the way from there to it.
/// Nothing when `root` is the top of a repository or in none, or when these rules hide `root` itself: whoever scans an
/// ignored folder wants what is in it.
pub fn rules_above(root: &Path, readings: &[bool]) -> Option<(Vec<String>, String)> {
    if root.join(".git").exists() {
        return None;
    }
    let top = root.ancestors().skip(1).find(|p| p.join(".git").exists())?;
    let prefix = crate::scan::rel_text(root, top)?;
    let mut lines = read_exclude_lines(top);
    lines.extend(read_lines(&top.join(".gitignore")));
    let ends: Vec<usize> = prefix.match_indices('/').map(|(i, _)| i).collect();
    for &end in &ends {
        let folder = &prefix[..end];
        lines.extend(rebase(
            &read_lines(&top.join(folder).join(".gitignore")),
            folder,
        ));
    }
    let rules = FolderRules::new(&lines, readings, "").ok()?;
    let mut folders = ends.into_iter().chain([prefix.len()]);
    if rules.hide_all_in(&prefix) || folders.any(|end| rules.surely_hide(&prefix[..end])) {
        return None;
    }
    Some((lines, prefix))
}

/// `letter_case_readings`: whether rules match any letter case, as git reads them in this project. Both answers when
/// there is no Git repository or git does not say: a path then counts as ignored when either reading hides it.
pub fn letter_case_readings(root: &Path) -> Vec<bool> {
    let both = vec![false, true];
    let Ok(root) = std::path::absolute(root) else {
        return both;
    };
    // On a Mac without the developer tools, starting git opens an install window.
    if !root.ancestors().any(|dir| dir.join(".git").exists()) {
        return both;
    }
    let git = |words: &[&str]| {
        let done = Command::new("git")
            .arg("-C")
            .arg(&root)
            .args(words)
            .stdin(Stdio::null())
            .output()
            .ok()?;
        Some((done.status.code()?, done.stdout.trim_ascii() == b"true"))
    };
    match (
        git(&["rev-parse", "--git-dir"]),
        git(&["config", "--type=bool", "core.ignorecase"]),
    ) {
        // 1: not set, so git tells case apart.
        (Some((0, _)), Some((0 | 1, any_case))) => vec![any_case],
        _ => both,
    }
}

/// `_any_case`: the rule for a path in lower case. Git does not fold `\A` and `[A]`, so these match nothing.
fn any_case(rule: &str) -> String {
    static TOKENS: OnceLock<(Regex, Regex)> = OnceLock::new();
    let (tokens, members) = TOKENS.get_or_init(|| {
        let tokens = r"\\.|\[([!^]?\]?[^\]]*)\]|[A-Z]+";
        (
            Regex::new(tokens).unwrap(),
            Regex::new("(.-.)|[A-Z]").unwrap(),
        )
    });
    let folded = tokens.replace_all(rule, |found: &regex::Captures| {
        if let Some(class) = found.get(1) {
            let fold = |m: &regex::Captures| match m.get(1) {
                Some(range) => range.as_str().to_ascii_lowercase(),
                None => "\x02".to_string(),
            };
            return format!("[{}]", members.replace_all(class.as_str(), fold));
        }
        match found[0].strip_prefix('\\') {
            Some(c) if c.chars().all(|c| c.is_ascii_uppercase()) => "\x02".to_string(),
            Some(_) => found[0].to_string(),
            None => found[0].to_ascii_lowercase(),
        }
    });
    match compile(&folded) {
        Ok(Some(_)) => folded.into_owned(),
        _ => rule.to_string(),
    }
}

/// `FolderByFolderRules`: ignore rules as git applies them, each about a path itself, not what lies below. The scan
/// leaves ignored folders out, so a rule that brings a folder back (`!*/`) says nothing about the files in it.
pub struct FolderRules {
    /// Leads from the rules to the paths: empty, or ends with a slash.
    prefix: String,
    readings: Vec<(bool, Spec)>,
    /// No rule holds a capital, so all readings agree on a path without one.
    lower: bool,
}

impl FolderRules {
    /// `readings` as from `letter_case_readings`.
    pub fn new<S: AsRef<str>>(
        lines: &[S],
        readings: &[bool],
        prefix: &str,
    ) -> Result<Self, PatternError> {
        let rules: Vec<String> = lines.iter().flat_map(|l| end_rule(l.as_ref())).collect();
        let read = |&fold: &bool| {
            let spec = if fold {
                Spec::from_lines(&rules.iter().map(|r| any_case(r)).collect::<Vec<_>>())
            } else {
                Spec::from_lines(&rules)
            };
            spec.map(|spec| (fold, spec))
        };
        let slash = if prefix.is_empty() { "" } else { "/" };
        Ok(FolderRules {
            lower: rules.iter().all(|rule| !has_capital(rule)),
            prefix: format!("{prefix}{slash}"),
            readings: readings.iter().map(read).collect::<Result<_, _>>()?,
        })
    }

    /// Whether any reading hides a path, a folder when it ends with a slash.
    pub fn matches(&self, path: &str) -> bool {
        let name = self.name(path);
        let agree = self.lower && !has_capital(&name);
        let count = if agree { 1 } else { self.readings.len() };
        let hides = |(fold, spec): &(bool, Spec)| spec.matches(&cased(&name, *fold));
        self.readings.iter().take(count).any(hides)
    }

    /// Whether every reading hides this folder.
    pub fn surely_hide(&self, folder: &str) -> bool {
        let name = self.name(&format!("{folder}/"));
        let hides = |(fold, spec): &(bool, Spec)| spec.matches(&cased(&name, *fold));
        self.readings.iter().all(hides)
    }

    fn name(&self, path: &str) -> String {
        match path.strip_suffix('/') {
            Some(folder) => format!("{}{folder}{END}/", self.prefix),
            None => format!("{}{path}{END}", self.prefix),
        }
    }

    /// Whether rules about this folder (`out/*`), not about any (`*`), hide all in it.
    pub fn hide_all_in(&self, folder: &str) -> bool {
        let folder = format!("{}{folder}", self.prefix);
        let parent = &folder[..folder.rfind('/').map_or(0, |i| i + 1)];
        UNLIKE_NAMES.iter().all(|name| {
            let inside = format!("{folder}/{name}{END}");
            let beside = format!("{parent}{name}{END}");
            self.readings
                .iter()
                .all(|(fold, spec)| spec.hides_only(&cased(&inside, *fold), &cased(&beside, *fold)))
        })
    }
}

fn has_capital(text: &str) -> bool {
    text.bytes().any(|b| b.is_ascii_uppercase())
}

fn cased(path: &str, fold: bool) -> Cow<'_, str> {
    if fold {
        path.to_ascii_lowercase().into()
    } else {
        path.into()
    }
}

/// cp1252 with Python's `errors="ignore"`: the five undefined bytes are dropped.
pub fn decode_cp1252(data: &[u8]) -> String {
    const HIGH: [u32; 32] = [
        0x20ac, 0, 0x201a, 0x0192, 0x201e, 0x2026, 0x2020, 0x2021, 0x02c6, 0x2030, 0x0160, 0x2039,
        0x0152, 0, 0x017d, 0, 0, 0x2018, 0x2019, 0x201c, 0x201d, 0x2022, 0x2013, 0x2014, 0x02dc,
        0x2122, 0x0161, 0x203a, 0x0153, 0, 0x017e, 0x0178,
    ];
    data.iter()
        .filter_map(|&b| match b {
            0x80..=0x9f => char::from_u32(HIGH[usize::from(b - 0x80)]).filter(|&c| c != '\0'),
            _ => Some(char::from(b)),
        })
        .collect()
}

/// `_rebase_gitignore_lines`: patterns of `<base>/.gitignore` made relative to the scan root.
pub fn rebase(lines: &[String], base: &str) -> Vec<String> {
    if base.is_empty() {
        return lines.to_vec();
    }
    // The folder's own name is not a pattern: `app/[id]` is a usual one.
    let mut prefix = String::new();
    for c in base.trim_end_matches('/').chars() {
        if matches!(c, '\\' | '*' | '?' | '[') || prefix.is_empty() && matches!(c, '#' | '!') {
            prefix.push('\\');
        }
        prefix.push(c);
    }
    let mut rebased = Vec::new();
    for line in lines {
        let stripped = line.trim_matches(crate::text::is_py_space);
        if stripped.is_empty() || stripped.starts_with('#') {
            rebased.push(line.clone());
            continue;
        }
        let negated = line.starts_with('!');
        let pattern = if negated { &line[1..] } else { line.as_str() };
        // Hides nothing by itself, but with the folder's name before it would hide the folder.
        if matches!(pattern.trim_matches(crate::text::is_py_space), "/" | "/**/") {
            continue;
        }
        let mark = if negated { "!" } else { "" };
        if pattern.starts_with('/') {
            rebased.push(format!(
                "{mark}{prefix}/{}",
                pattern.trim_start_matches('/')
            ));
        } else if pattern.trim_end_matches('/').contains('/') {
            rebased.push(format!("{mark}{prefix}/{pattern}"));
        } else {
            rebased.push(format!("{mark}{prefix}/{pattern}"));
            rebased.push(format!("{mark}{prefix}/**/{pattern}"));
        }
    }
    rebased
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(lines: &[&str]) -> Spec {
        Spec::from_lines(lines).unwrap()
    }

    #[test]
    fn translations_match_pathspec() {
        // Expected strings from pathspec 1.1.1 GitIgnoreSpecPattern.pattern_to_regex.
        let cases = [
            ("*.log", "^(?:.+/)?[^/]*\\.log(?:(?P<ps_d>/)|$)"),
            ("/build", "^build(?:(?P<ps_d>/)|$)"),
            ("build/", "^(?:.+/)?build(?P<ps_d>/)"),
            ("a/**/b", "^a(?:/.+)?/b(?:(?P<ps_d>/)|$)"),
            ("**", "."),
            ("*", "."),
            ("docs/*", "^docs/[^/]+(?:(?P<ps_d>/)|$)"),
            ("x[!a-c]?", "^(?:.+/)?x[^a-c][^/](?:(?P<ps_d>/)|$)"),
        ];
        for (pattern, expected) in cases {
            let (regex, include) = pattern_to_regex(pattern).unwrap().unwrap();
            assert_eq!(regex, expected, "{pattern}");
            assert!(include);
        }
        assert_eq!(pattern_to_regex("# c").unwrap(), None);
        assert_eq!(pattern_to_regex("   ").unwrap(), None);
        assert_eq!(pattern_to_regex("[abc").unwrap(), None);
        assert!(pattern_to_regex("bad\\").is_err());
        assert!(!pattern_to_regex("!keep").unwrap().unwrap().1);
    }

    #[test]
    fn last_matching_pattern_wins() {
        let s = spec(&["*.log", "!keep.log", "logs/"]);
        assert!(s.matches("a/b.log"));
        assert!(!s.matches("keep.log"));
        // Like pathspec, a folder pattern does not match the bare folder path, only paths inside it.
        assert!(!s.matches("logs"));
        assert!(s.matches("x/logs/y.txt"));
        assert!(!s.matches("logsx"));
        let folder = spec(&["build/"]);
        assert!(!folder.matches("build"));
        assert!(folder.matches("build/x"));
    }

    #[test]
    fn cp1252_fallback_matches_python() {
        assert_eq!(decode_cp1252(b"caf\xe9 \x80\x81x"), "caf\u{e9} \u{20ac}x");
    }

    #[test]
    fn nested_lines_are_rebased() {
        let lines: Vec<String> = ["/a", "b/c", "d", "!e", "# x", ""]
            .iter()
            .map(|s| s.to_string())
            .collect();
        assert_eq!(
            rebase(&lines, "sub"),
            [
                "sub/a",
                "sub/b/c",
                "sub/d",
                "sub/**/d",
                "!sub/e",
                "!sub/**/e",
                "# x",
                ""
            ]
        );
    }
}
