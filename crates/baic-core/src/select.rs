//! Selection: path-input splitting, `--paths`, `--exclude-paths`, `--exclude-formats`, keywords and
//! categories, as the Python CLI's `scanner.py` does them.

use crate::paths::{self, as_posix, expanduser, relative_posix, resolve};
use crate::policy::scan_policy;
use crate::scan::{normalize_exclude_formats, SourceFile};
use crate::text::{self, is_py_space, splitlines};
use std::collections::{HashMap, HashSet};
use std::path::Path;

fn split_segments(line: &str) -> impl Iterator<Item = &str> {
    line.split([',', ';'])
}

fn words(segment: &str) -> Vec<&str> {
    segment
        .split(is_py_space)
        .filter(|w| !w.is_empty())
        .collect()
}

fn strip(text: &str) -> &str {
    text.trim_matches(is_py_space)
}

fn is_absolute(text: &str) -> bool {
    Path::new(text).is_absolute()
}

/// `expand_explicit_path_inputs`: split on lines, commas and semicolons, and on spaces except inside the
/// longest run of words that names an existing path.
pub fn expand_explicit_path_inputs(raw_paths: &[String], root: &Path) -> Vec<String> {
    let mut expanded: Vec<String> = Vec::new();
    let exists = |candidate: &str| {
        let path = expanduser(candidate);
        let target = if path.is_absolute() {
            path
        } else {
            root.join(path)
        };
        target.exists()
    };
    for raw in raw_paths {
        for line in splitlines(raw) {
            for segment in split_segments(line) {
                let words = words(segment);
                let mut start = 0;
                while start < words.len() {
                    let end = (start + 2..=words.len())
                        .rev()
                        .find(|&stop| exists(&words[start..stop].join(" ")))
                        .unwrap_or(start + 1);
                    let value = words[start..end].join(" ");
                    let value = strip(&value).to_string();
                    if !value.is_empty() && !expanded.contains(&value) {
                        expanded.push(value);
                    }
                    start = end;
                }
            }
        }
    }
    expanded
}

/// `_normalize_selection_paths`.
pub fn normalize_selection_paths(raw_paths: &[String], root: &Path) -> Vec<String> {
    let mut normalized: Vec<String> = Vec::new();
    for raw in raw_paths {
        let value = strip(raw);
        if value.is_empty() {
            continue;
        }
        let candidate = expanduser(value);
        let value = if candidate.is_absolute() {
            let resolved = resolve(&candidate);
            relative_posix(&resolved, root).unwrap_or_else(|| as_posix(&resolved))
        } else {
            paths::normpath_posix(value)
        };
        if !normalized.contains(&value) {
            normalized.push(value);
        }
    }
    normalized
}

/// `split_walk_exclusions`: existing paths inside the root are pruned from the walk; the rest are
/// matched after selection.
pub fn split_walk_exclusions(raw_paths: &[String], root: &Path) -> (Vec<String>, Vec<String>) {
    let resolved_root = resolve(root);
    let mut pruned: Vec<String> = Vec::new();
    let mut leftover: Vec<String> = Vec::new();
    for raw in expand_explicit_path_inputs(raw_paths, root) {
        let candidate = expanduser(&raw);
        let target = if candidate.is_absolute() {
            candidate.clone()
        } else {
            root.join(&candidate)
        };
        let mut rel_text = String::new();
        if raw.contains('/') || raw.contains('\\') || candidate.is_absolute() || target.is_dir() {
            if let Some(rel) = relative_posix(&resolve(&target), &resolved_root) {
                if target.exists() && rel != "." {
                    rel_text = rel;
                }
            }
        }
        let is_link = std::fs::symlink_metadata(&target).is_ok_and(|m| m.file_type().is_symlink());
        if !rel_text.is_empty() && !is_link {
            if !pruned.contains(&rel_text) {
                pruned.push(rel_text);
            }
        } else if !leftover.contains(&raw) {
            leftover.push(raw);
        }
    }
    (pruned, leftover)
}

/// `resolve_scan_scope`: the root-relative paths a `--paths` scan may enter. Inputs that are missing or
/// outside the root add nothing, so they never widen the scan.
pub fn resolve_scan_scope(raw_paths: &[String], root: &Path) -> Vec<String> {
    let mut scope: Vec<String> = Vec::new();
    for raw in expand_explicit_path_inputs(raw_paths, root) {
        let candidate = expanduser(&raw);
        let targets = if candidate.is_absolute() {
            // A symlink is found at its own place as well as at its target.
            vec![paths::normalize_absolute(&candidate), resolve(&candidate)]
        } else {
            vec![paths::normalize_absolute(&root.join(&candidate))]
        };
        for target in targets {
            if let Some(rel) = relative_posix(&target, root) {
                if target.exists() && !scope.contains(&rel) {
                    scope.push(rel);
                }
            }
        }
    }
    scope
}

/// `merge_excluded_paths`.
pub fn merge_excluded_paths(pruned: &[String], matched: &[String]) -> Vec<String> {
    let mut merged: Vec<String> = Vec::new();
    for value in pruned.iter().chain(matched) {
        if !merged.contains(value) {
            merged.push(value.clone());
        }
    }
    merged
}

struct Index<'a> {
    paths: HashSet<&'a str>,
    names: HashSet<&'a str>,
    sorted: Vec<&'a str>,
}

impl<'a> Index<'a> {
    fn new(files: &'a [SourceFile]) -> Self {
        let mut sorted: Vec<&str> = files.iter().map(|f| f.rel_path.as_str()).collect();
        sorted.sort_unstable();
        sorted.dedup();
        Index {
            paths: sorted.iter().copied().collect(),
            names: files.iter().map(|f| f.name()).collect(),
            sorted,
        }
    }

    fn filter(&self, keep: impl Fn(&str) -> bool) -> Vec<String> {
        self.sorted
            .iter()
            .filter(|p| keep(p))
            .map(|p| p.to_string())
            .collect()
    }

    /// `_resolve_selection_token`.
    fn resolve_token(&self, token: &str, root: &Path) -> Vec<String> {
        let mut candidate = strip(token).to_string();
        if candidate.is_empty() {
            return Vec::new();
        }
        if is_absolute(&candidate) {
            match relative_posix(&resolve(Path::new(&candidate)), root) {
                Some(rel) => candidate = rel,
                None => return Vec::new(),
            }
        }
        if self.paths.contains(candidate.as_str()) {
            return vec![candidate];
        }
        let slash_candidate = format!("/{candidate}");
        if self.names.contains(candidate.as_str()) {
            return self.filter(|p| p == candidate || p.ends_with(&slash_candidate));
        }
        let suffix_matches = self.filter(|p| p.ends_with(&slash_candidate));
        if !suffix_matches.is_empty() {
            return suffix_matches;
        }
        if candidate.starts_with('.') && !candidate.contains('/') {
            let matches = self.filter(|p| paths::suffix(paths::name(p)) == candidate);
            if !matches.is_empty() {
                return matches;
            }
        }
        if !candidate.contains('/') && !candidate.contains(' ') {
            let matches = self.filter(|p| paths::stem(paths::name(p)) == candidate);
            if !matches.is_empty() {
                return matches;
            }
        }
        let prefix = format!("{}/", candidate.trim_end_matches('/'));
        self.filter(|p| p.starts_with(&prefix))
    }
}

/// `parse_intelligent_input`: resolve typed path input against the catalog.
pub fn parse_intelligent_input(raw: &str, files: &[SourceFile], root: &Path) -> Vec<String> {
    if strip(raw).is_empty() {
        return Vec::new();
    }
    let index = Index::new(files);
    let mut found: Vec<String> = Vec::new();
    let add = |matches: Vec<String>, found: &mut Vec<String>| {
        for m in matches {
            if !found.contains(&m) {
                found.push(m);
            }
        }
    };
    for line in splitlines(raw) {
        for segment in split_segments(line) {
            let candidate = strip(segment);
            if candidate.is_empty() {
                continue;
            }
            let direct = index.resolve_token(candidate, root);
            if !direct.is_empty() {
                add(direct, &mut found);
                continue;
            }
            // Partition the words into resolvable runs, preferring the longest run at each position.
            let words = words(candidate);
            let mut memo: HashMap<usize, Option<Vec<Vec<String>>>> = HashMap::new();
            fn partition(
                start: usize,
                words: &[&str],
                index: &Index,
                root: &Path,
                memo: &mut HashMap<usize, Option<Vec<Vec<String>>>>,
            ) -> Option<Vec<Vec<String>>> {
                if start == words.len() {
                    return Some(Vec::new());
                }
                if let Some(hit) = memo.get(&start) {
                    return hit.clone();
                }
                for end in (start + 1..=words.len()).rev() {
                    let matches = index.resolve_token(&words[start..end].join(" "), root);
                    if matches.is_empty() {
                        continue;
                    }
                    if let Some(mut rest) = partition(end, words, index, root, memo) {
                        rest.insert(0, matches);
                        memo.insert(start, Some(rest.clone()));
                        return Some(rest);
                    }
                }
                memo.insert(start, None);
                None
            }
            if let Some(groups) = partition(0, &words, &index, root, &mut memo) {
                for group in groups {
                    add(group, &mut found);
                }
            }
        }
    }
    found
}

/// `filter_files_by_paths`: matched files (sorted), the normalized inputs and the inputs that matched nothing.
pub fn filter_files_by_paths(
    files: &[SourceFile],
    root: &Path,
    raw_paths: &[String],
) -> (Vec<SourceFile>, Vec<String>, Vec<String>) {
    let normalized_paths = normalize_selection_paths(raw_paths, root);
    if normalized_paths.is_empty() {
        return (files.to_vec(), Vec::new(), Vec::new());
    }
    let mut matched: Vec<usize> = Vec::new();
    let mut seen: HashSet<usize> = HashSet::new();
    let mut missing: Vec<String> = Vec::new();
    let absolute: HashSet<&str> = normalized_paths
        .iter()
        .filter(|n| is_absolute(n))
        .map(String::as_str)
        .collect();
    // Python zips the raw inputs with the de-duplicated normalized list; keep that pairing.
    for (raw_input, normalized) in raw_paths.iter().zip(&normalized_paths) {
        let raw_candidate = expanduser(raw_input);
        let raw_name = paths::name(raw_input);
        let file_name_only =
            !raw_candidate.is_absolute() && !raw_input.contains('/') && !raw_input.contains('\\');
        let prefix = format!("{}/", normalized.trim_end_matches('/'));
        let mut exact: Vec<usize> = files
            .iter()
            .enumerate()
            .filter(|(_, f)| {
                normalized == "." || f.rel_path == *normalized || f.rel_path.starts_with(&prefix)
            })
            .map(|(i, _)| i)
            .collect();
        if absolute.contains(normalized.as_str()) {
            for (i, f) in files.iter().enumerate() {
                if as_posix(&f.abs_path) == *normalized && !exact.contains(&i) {
                    exact.push(i);
                }
            }
        }
        if !exact.is_empty() {
            for i in exact {
                if seen.insert(i) {
                    matched.push(i);
                }
            }
            continue;
        }
        if file_name_only {
            let by_name: Vec<usize> = files
                .iter()
                .enumerate()
                .filter(|(_, f)| f.name() == raw_name)
                .map(|(i, _)| i)
                .collect();
            if !by_name.is_empty() {
                for i in by_name {
                    if seen.insert(i) {
                        matched.push(i);
                    }
                }
                continue;
            }
        }
        missing.push(raw_input.clone());
    }
    let mut out: Vec<SourceFile> = matched.into_iter().map(|i| files[i].clone()).collect();
    out.sort_by(|a, b| a.rel_path.cmp(&b.rel_path));
    (out, normalized_paths, missing)
}

/// `exclude_files`: remove path and extension matches from the selection.
pub fn exclude_files(
    files: &[SourceFile],
    root: &Path,
    raw_paths: &[String],
    raw_formats: &[String],
) -> (Vec<SourceFile>, Vec<String>, Vec<String>) {
    let mut normalized_paths = Vec::new();
    let mut excluded: HashSet<String> = HashSet::new();
    if !raw_paths.is_empty() {
        let parsed = parse_intelligent_input(&raw_paths.join("\n"), files, root);
        let inputs = if parsed.is_empty() {
            raw_paths.to_vec()
        } else {
            parsed
        };
        if !inputs.is_empty() {
            let (by_path, normalized, _) = filter_files_by_paths(files, root, &inputs);
            excluded = by_path.into_iter().map(|f| f.rel_path).collect();
            normalized_paths = normalized;
        }
    }
    let formats = normalize_exclude_formats(raw_formats);
    let mut kept: Vec<SourceFile> = files
        .iter()
        .filter(|f| {
            !excluded.contains(&f.rel_path)
                && !formats.contains(&paths::suffix(f.name()).to_lowercase())
        })
        .cloned()
        .collect();
    kept.sort_by(|a, b| a.rel_path.cmp(&b.rel_path));
    (kept, normalized_paths, formats)
}

/// The text a keyword search reads: decoded lines joined with `\n`, Base64 lines when the catalog
/// kept them (text export), and nothing for binaries otherwise.
fn searchable_text(file: &SourceFile, base64_lines: bool) -> String {
    let Some(bytes) = &file.bytes else {
        return String::new();
    };
    if file.encoding == "base64" {
        if !base64_lines {
            return String::new();
        }
        let encoded = base64_encode(bytes);
        return encoded
            .as_bytes()
            .chunks(76)
            .map(|c| std::str::from_utf8(c).unwrap())
            .collect::<Vec<_>>()
            .join("\n");
    }
    splitlines(&text::decode(bytes)).join("\n")
}

pub fn base64_encode(data: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let n = chunk.len();
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let v = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for i in 0..4 {
            if i <= n {
                out.push(TABLE[((v >> (18 - 6 * i)) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// `filter_files_by_keywords`: files containing any keyword (case-insensitive) and the keywords found.
pub fn filter_files_by_keywords(
    files: &[SourceFile],
    keywords: &[String],
    base64_lines: bool,
) -> (Vec<SourceFile>, Vec<String>) {
    let lowered: Vec<String> = keywords.iter().map(|k| k.to_lowercase()).collect();
    let hits: Vec<Vec<usize>> = {
        use rayon::prelude::*;
        files
            .par_iter()
            .map(|f| {
                let content = searchable_text(f, base64_lines).to_lowercase();
                lowered
                    .iter()
                    .enumerate()
                    .filter(|(_, kw)| content.contains(kw.as_str()))
                    .map(|(i, _)| i)
                    .collect()
            })
            .collect()
    };
    let mut matched = Vec::new();
    let mut found: Vec<String> = Vec::new();
    for (file, hit) in files.iter().zip(hits) {
        if !hit.is_empty() {
            matched.push(file.clone());
            for i in hit {
                if !found.contains(&lowered[i]) {
                    found.push(lowered[i].clone());
                }
            }
        }
    }
    matched.sort_by(|a, b| a.rel_path.cmp(&b.rel_path));
    found.sort();
    (matched, found)
}

fn category_key(value: &str) -> String {
    let key = strip(value).to_lowercase();
    scan_policy()
        .category_aliases
        .iter()
        .find(|(alias, _)| *alias == key)
        .map(|(_, mapped)| mapped.clone())
        .unwrap_or(key)
}

/// `normalize_categories`.
pub fn normalize_categories(values: &[String]) -> Vec<String> {
    let names = &scan_policy().category_names;
    let mut normalized: Vec<String> = Vec::new();
    for value in values {
        if strip(value).is_empty() {
            continue;
        }
        let mapped = category_key(value);
        if names.contains(&mapped) && !normalized.contains(&mapped) {
            normalized.push(mapped);
        }
    }
    normalized
}

/// A selection, the categories used, the normalized paths and the paths that matched nothing.
pub type Selection = (Vec<SourceFile>, Vec<String>, Vec<String>, Vec<String>);

/// `non_interactive_select_files` without the metadata dictionary: the selection, the categories used,
/// the normalized paths and the paths that matched nothing.
pub fn select_non_interactive(
    files: &[SourceFile],
    categories: &[String],
    path_prefixes: &[String],
    root: &Path,
) -> Result<Selection, String> {
    let mut selected = files.to_vec();
    let mut used = Vec::new();
    if !categories.is_empty() {
        let names = &scan_policy().category_names;
        let invalid: Vec<&String> = categories
            .iter()
            .filter(|c| !names.contains(&category_key(c)))
            .collect();
        if !invalid.is_empty() {
            let joined: Vec<&str> = invalid.iter().map(|s| s.as_str()).collect();
            return Err(format!(
                "Unsupported categories requested: {}",
                joined.join(", ")
            ));
        }
        used = normalize_categories(categories);
        selected.retain(|f| used.contains(&f.category));
    }
    let (mut selected, normalized, missing) = if path_prefixes.is_empty() {
        (selected, Vec::new(), Vec::new())
    } else {
        filter_files_by_paths(&selected, root, path_prefixes)
    };
    selected.sort_by(|a, b| a.rel_path.cmp(&b.rel_path));
    Ok((selected, used, normalized, missing))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_matches_the_standard_alphabet() {
        assert_eq!(base64_encode(b""), "");
        assert_eq!(base64_encode(b"f"), "Zg==");
        assert_eq!(base64_encode(b"fo"), "Zm8=");
        assert_eq!(base64_encode(b"foobar"), "Zm9vYmFy");
    }

    #[test]
    fn exclude_formats_split_like_python() {
        let raw = vec!["*.LOG, md;txt\u{a0}.gz".to_string()];
        assert_eq!(
            normalize_exclude_formats(&raw),
            [".log", ".md", ".txt", ".gz"]
        );
    }
}
