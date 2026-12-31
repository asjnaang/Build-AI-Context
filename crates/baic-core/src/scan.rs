//! The workspace scan: walk with `.gitignore`, skip lists and pruned folders, classify, read in parallel.
//! Mirrors `scan_supported_files` in the Python CLI.

use crate::cancel::CANCELED;
use crate::filetree::GENERATED_FILES_DIR;
use crate::gitignore::{self, FolderRules, PatternError};
use crate::glob::{fnmatch, matches_any};
use crate::paths::{self, as_posix};
use crate::policy::scan_policy;
use crate::text;
use rayon::prelude::*;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// One supported file in the catalog: metadata and bytes, never per-line arrays (D12).
#[derive(Debug, Clone)]
pub struct SourceFile {
    pub abs_path: PathBuf,
    /// Root-relative POSIX path.
    pub rel_path: String,
    pub category: String,
    pub line_count: u64,
    pub size_bytes: u64,
    pub sha256: String,
    /// `text` or `base64`.
    pub encoding: String,
    pub bytes: Option<Vec<u8>>,
    pub mode: u32,
}

impl SourceFile {
    pub fn name(&self) -> &str {
        paths::name(&self.rel_path)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadMode {
    /// Read every file; line counts as decoded lines.
    Full,
    /// Read every file; line counts from newline bytes.
    Metadata,
    /// Stat and classify only.
    Paths,
    /// Read graphable source files in full and stat the rest (`--graph --no-ids`).
    Graph,
    /// The same, and read the files that can hold UI identifiers (`--graph`).
    GraphWithIds,
}

#[derive(Debug, Clone, Default)]
pub struct ScanOptions {
    pub skip_secret_files: bool,
    pub force_ignored_paths: Vec<String>,
    pub force_include_formats: Vec<String>,
    pub exclude_formats: Vec<String>,
    /// Root-relative POSIX paths the walk never enters or opens.
    pub prune_paths: Vec<String>,
    /// Root-relative POSIX paths (from `select::resolve_scan_scope`) the walk is limited to, with the
    /// folders leading to them. `None` walks the whole root.
    pub only_paths: Option<Vec<String>>,
    /// Pass over other git worktrees of the project that lie inside it: they hold the same files again.
    pub skip_worktrees: bool,
    pub cancel: crate::cancel::Cancel,
}

pub type Skipped = BTreeMap<String, u64>;
/// The catalog and what was left out of it.
pub struct CountedScan {
    pub files: Vec<SourceFile>,
    pub skipped: Skipped,
    /// Files of unsupported types, by extension.
    pub unsupported: BTreeMap<String, u64>,
    /// Folders skipped by their name alone, such as `out`, that no `.gitignore` names.
    pub skipped_folders: Vec<String>,
}

/// Binary formats with a registered policy (`formats.py`).
fn is_binary_format(suffix_lower: &str) -> bool {
    matches!(suffix_lower, ".gz" | ".pdf")
}

/// `detect_category`.
pub fn detect_category(name: &str) -> Option<&'static str> {
    let policy = scan_policy();
    if policy
        .special_filenames
        .iter()
        .any(|special| special == name)
    {
        return Some(match name {
            "Podfile" | ".swiftlint.yml" => "ios_apple",
            "AndroidManifest.xml"
            | "gradle.properties"
            | "settings.gradle"
            | "settings.gradle.kts"
            | "build.gradle"
            | "build.gradle.kts" => "java_kotlin",
            _ => "config_docs",
        });
    }
    let suffix = paths::suffix(name).to_lowercase();
    policy
        .category_extensions
        .iter()
        .find(|(_, extensions)| extensions.contains(&suffix))
        .map(|(category, _)| category.as_str())
        // Reached only with --include-secret-files.
        .or_else(|| matches_any(name, &policy.text_secret_patterns).then_some("config_docs"))
}

/// Whether a path looks like a credential file, which an export leaves out unless asked.
pub fn is_secret_like(rel: &str) -> bool {
    matches_any(rel, &scan_policy().secret_patterns)
}

/// Whether a folder of this name is always skipped.
fn is_skipped_name(name: &str) -> bool {
    let names = &scan_policy().excluded_dirs;
    names
        .iter()
        .any(|dir| dir == name || dir.contains('*') && fnmatch(name, dir))
}

/// `is_junk_folder`: whether a folder holds dependencies, build products or the like. `beside` tells whether a file next
/// to it matches one of the patterns.
fn is_junk_folder(folder: &Path, name: &str, beside: impl Fn(&[String]) -> bool) -> bool {
    let when = &scan_policy().excluded_dirs_when;
    match when.iter().find(|(dir, _)| dir == name) {
        Some((_, when)) => {
            let parent = folder.parent().and_then(Path::file_name);
            when.inside.iter().any(|dir| parent == Some(dir.as_ref()))
                || !when.beside.is_empty() && beside(&when.beside)
                || when.holds.iter().any(|entry| folder.join(entry).exists())
        }
        None => name != GENERATED_FILES_DIR && is_skipped_name(name),
    }
}

/// The folder on the way to a path under `root` that is skipped by its name, or by its name and what is around it.
pub fn skipped_folder<'a>(root: &Path, rel: &'a str) -> Option<&'a str> {
    let ends = rel.match_indices('/').map(|(i, _)| i).chain([rel.len()]);
    ends.map(|end| &rel[..end]).find_map(|folder| {
        let place = root.join(folder);
        let name = paths::name(folder);
        let beside = |patterns: &[String]| {
            let near = place.parent().and_then(|p| std::fs::read_dir(p).ok());
            near.into_iter()
                .flatten()
                .flatten()
                .any(|entry| matches_any(&entry.file_name().to_string_lossy(), patterns))
        };
        let skipped =
            place.is_dir() && (is_skipped_name(name) || is_junk_folder(&place, name, beside));
        skipped.then_some(name)
    })
}

/// `is_ignored`: the first reason a root-relative path is skipped. `in_skipped`: a folder above it is, by its name.
fn ignore_reason(
    rel: &str,
    rules: &Rules,
    skip_secret_files: bool,
    folder: bool,
    in_skipped: bool,
) -> Option<&'static str> {
    let policy = scan_policy();
    if in_skipped || folder && is_skipped_name(paths::name(rel)) {
        return Some("default_excluded_dir");
    }
    if policy
        .excluded_prefixes
        .iter()
        .any(|prefix| rel.starts_with(prefix.as_str()))
    {
        return Some("default_excluded_prefix");
    }
    // The slash lets rules for folders, such as `!docs/`, decide about this one.
    let slash = if folder { "/" } else { "" };
    if rules.found.matches(&format!("{rel}{slash}")) {
        return Some(".gitignore");
    }
    if matches_any(rel, &policy.extra_excluded_patterns) {
        return Some("extra_excluded_pattern");
    }
    if skip_secret_files && matches_any(rel, &policy.secret_patterns) {
        return Some("secret_like_file");
    }
    None
}

/// `_normalize_include_formats`.
pub fn normalize_include_formats(values: &[String]) -> HashSet<String> {
    let mut normalized = HashSet::new();
    for value in values {
        let mut ext = value.trim_matches(text::is_py_space).to_lowercase();
        if let Some(rest) = ext.strip_prefix('*') {
            ext = rest.to_string();
        }
        if !ext.is_empty() && !ext.starts_with('.') {
            ext = format!(".{ext}");
        }
        if !ext.is_empty() && ext != "." {
            normalized.insert(ext);
        }
    }
    normalized
}

/// `_normalize_exclude_formats`: repeated, comma, semicolon or whitespace separated values.
pub fn normalize_exclude_formats(raw: &[String]) -> Vec<String> {
    let mut normalized: Vec<String> = Vec::new();
    for value in raw {
        for token in value.split(|c: char| c == ',' || c == ';' || text::is_py_space(c)) {
            let mut ext = token.to_lowercase();
            if ext.is_empty() {
                continue;
            }
            if let Some(rest) = ext.strip_prefix("*.") {
                ext = format!(".{rest}");
            } else if !ext.starts_with('.') {
                ext = format!(".{ext}");
            }
            if !normalized.contains(&ext) {
                normalized.push(ext);
            }
        }
    }
    normalized
}

#[cfg(unix)]
fn mode_of(meta: &std::fs::Metadata, _path: &Path) -> u32 {
    use std::os::unix::fs::PermissionsExt;
    meta.permissions().mode() & 0o777
}

/// Python's `st_mode & 0o777` on Windows: read-only or not, plus execute bits for programs.
#[cfg(not(unix))]
fn mode_of(meta: &std::fs::Metadata, path: &Path) -> u32 {
    let mut mode = if meta.permissions().readonly() {
        0o444
    } else {
        0o666
    };
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    if matches!(ext.as_str(), "exe" | "bat" | "cmd" | "com") {
        mode |= 0o111;
    }
    mode
}

struct Pending {
    path: PathBuf,
    rel: String,
    category: &'static str,
    encoding: &'static str,
    force_format: bool,
}

/// The ignore rules a folder's entries are matched against, shared by every folder that adds none.
struct Rules {
    lines: Vec<String>,
    found: FolderRules,
}

struct Folder {
    path: PathBuf,
    rel: String,
    /// The rules of the folders above it.
    inherited: Arc<Rules>,
    /// Why it is skipped, when it is entered only to reach a forced path in it.
    ignored: Option<&'static str>,
    force: Force,
    /// It is junk or lies in some.
    junk: bool,
}

/// How much of a folder --force-ignored brings in.
#[derive(Clone, Copy, PartialEq)]
enum Force {
    Nothing,
    /// All but the junk in it.
    Inside,
    Whole,
}

/// What one folder adds to the scan. Folders are visited in parallel and merged in order.
#[derive(Default)]
struct Visit {
    folders: Vec<Folder>,
    pending: Vec<Pending>,
    skipped: HashMap<&'static str, u64>,
    unsupported: BTreeMap<String, u64>,
    skipped_folders: Vec<String>,
}

impl Visit {
    fn skip(&mut self, reason: &'static str) {
        *self.skipped.entry(reason).or_default() += 1;
    }
}

struct Walker<'a> {
    options: &'a ScanOptions,
    forced: HashSet<String>,
    forced_parents: HashSet<String>,
    /// How rules are read for letter case (`letter_case_readings`).
    letter_case: Vec<bool>,
    /// Leads from the rules to the scanned folder (`rules_above`).
    prefix: String,
    scope: Option<HashSet<String>>,
    scope_parents: HashSet<String>,
    forced_formats: HashSet<String>,
    excluded_formats: Vec<String>,
    pruned: HashSet<String>,
    skipped: Skipped,
    /// Files skipped as `unsupported_type`, by extension.
    unsupported: BTreeMap<String, u64>,
    skipped_folders: Vec<String>,
    pending: Vec<Pending>,
}

impl Walker<'_> {
    fn in_scope(&self, rel: &str) -> bool {
        match &self.scope {
            None => true,
            Some(scope) => scope.contains(rel) || parents(rel).any(|p| scope.contains(p)),
        }
    }

    /// `force_of`: how much of a path --force-ignored brings in. A listed folder comes in without the junk in it. Junk
    /// that is listed itself comes in whole.
    fn force_of(&self, rel: &str, junk: bool, around: &Folder) -> Force {
        if self.forced.contains(rel) {
            if junk || around.junk {
                Force::Whole
            } else {
                Force::Inside
            }
        } else if junk && around.force == Force::Inside {
            Force::Nothing
        } else {
            around.force
        }
    }

    fn never_forced(&self, rel: &str) -> bool {
        paths::name(rel) == ".git"
            || self.options.skip_secret_files && matches_any(rel, &scan_policy().secret_patterns)
    }

    /// Walk one level of folders at a time, each level in parallel, so a deep tree cannot exhaust the stack.
    fn walk(&mut self, root: PathBuf, rules: Rules) -> Result<(), PatternError> {
        let mut level = vec![Folder {
            path: root,
            rel: String::new(),
            inherited: Arc::new(rules),
            ignored: None,
            force: if self.forced.contains(".") {
                Force::Inside
            } else {
                Force::Nothing
            },
            junk: false,
        }];
        while !level.is_empty() {
            let visits: Vec<Result<Visit, PatternError>> =
                level.par_iter().map(|folder| self.visit(folder)).collect();
            level.clear();
            for visit in visits {
                let visit = visit?;
                level.extend(visit.folders);
                self.pending.extend(visit.pending);
                self.skipped_folders.extend(visit.skipped_folders);
                for (reason, count) in visit.skipped {
                    *self.skipped.entry(reason.to_string()).or_default() += count;
                }
                for (suffix, count) in visit.unsupported {
                    *self.unsupported.entry(suffix).or_default() += count;
                }
            }
        }
        Ok(())
    }

    /// The rules for a folder's entries: the inherited ones and its own, if it has any.
    fn rules(
        &self,
        folder: &Folder,
        has_git: bool,
        has_gitignore: bool,
    ) -> Result<Arc<Rules>, PatternError> {
        let mut own = Vec::new();
        // The root's own rules are already in those the walk starts with.
        if !folder.rel.is_empty() {
            if has_git {
                own.extend(gitignore::read_exclude_lines(&folder.path));
            }
            if has_gitignore {
                own.extend(gitignore::read_lines(&folder.path.join(".gitignore")));
            }
        }
        if own
            .iter()
            .all(|line| line.is_empty() || line.starts_with('#'))
        {
            return Ok(folder.inherited.clone());
        }
        let mut lines = folder.inherited.lines.clone();
        lines.extend(gitignore::rebase(&own, &joined(&self.prefix, &folder.rel)));
        let found = FolderRules::new(&lines, &self.letter_case, &self.prefix)?;
        Ok(Arc::new(Rules { lines, found }))
    }

    /// One folder's supported files, and its folders to walk with the ignore rules they inherit.
    fn visit(&self, folder: &Folder) -> Result<Visit, PatternError> {
        if self.options.cancel.is_canceled() {
            return Err(PatternError(CANCELED.into()));
        }
        let mut visit = Visit::default();
        let Ok(entries) = std::fs::read_dir(&folder.path) else {
            return Ok(visit);
        };
        let mut dirs = Vec::new();
        let mut files = Vec::new();
        let mut has_git = false;
        let mut has_gitignore = false;
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            // The listing already says what an entry is; only a link needs its target looked up.
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            has_git |= name == ".git";
            let is_link = kind.is_symlink();
            // os.walk classifies with is_dir(), which follows symlinks.
            let is_dir = kind.is_dir()
                || is_link && std::fs::metadata(entry.path()).is_ok_and(|m| m.is_dir());
            if is_dir {
                dirs.push((name, entry.path(), is_link));
            } else {
                has_gitignore |= name.eq_ignore_ascii_case(".gitignore");
                files.push((name, entry.path(), kind));
            }
        }
        let rules = self.rules(folder, has_git, has_gitignore)?;
        let join = |name: &str| joined(&folder.rel, name);
        let in_skipped = folder.rel.split('/').any(is_skipped_name);
        for (name, path, is_link) in dirs {
            let rel = join(&name);
            if !self.in_scope(&rel) && !self.scope_parents.contains(&rel) {
                continue;
            }
            if self.pruned.contains(&rel) {
                visit.skip("excluded_path");
                continue;
            }
            let beside =
                |patterns: &[String]| files.iter().any(|(f, _, _)| matches_any(f, patterns));
            let junk = is_junk_folder(&path, &name, beside);
            let reason = if junk {
                Some("default_excluded_dir")
            } else {
                ignore_reason(
                    &rel,
                    &rules,
                    self.options.skip_secret_files,
                    true,
                    in_skipped,
                )
                .or(folder.ignored)
            };
            let force = self.force_of(&rel, junk, folder);
            let on_the_way = force != Force::Nothing || self.forced_parents.contains(&rel);
            match reason {
                Some(reason) if !on_the_way || self.never_forced(&rel) => {
                    if reason == "default_excluded_dir" && !rules.found.matches(&format!("{rel}/"))
                    {
                        visit.skipped_folders.push(rel);
                    }
                    visit.skip(reason)
                }
                _ if self.options.skip_worktrees && is_worktree(&path) => visit.skip("worktree"),
                // os.walk lists a symlinked folder but does not enter it.
                _ if is_link => {}
                _ => visit.folders.push(Folder {
                    path,
                    rel,
                    inherited: rules.clone(),
                    ignored: reason,
                    force,
                    junk: junk || folder.junk,
                }),
            }
        }
        for (name, path, kind) in files {
            let rel = join(&name);
            if !self.in_scope(&rel) {
                continue;
            }
            if self.pruned.contains(&rel) {
                visit.skip("excluded_path");
                continue;
            }
            let suffix = paths::suffix(&name).to_lowercase();
            if self.excluded_formats.contains(&suffix) {
                visit.skip("excluded_format");
                continue;
            }
            let reason = ignore_reason(
                &rel,
                &rules,
                self.options.skip_secret_files,
                false,
                in_skipped,
            )
            .or(folder.ignored);
            if let Some(reason) = reason {
                let junk = matches_any(&name, &scan_policy().extra_excluded_patterns);
                if self.force_of(&rel, junk, folder) == Force::Nothing || self.never_forced(&rel) {
                    visit.skip(reason);
                    continue;
                }
            }
            let force_format = self.forced_formats.contains(&suffix);
            let category = match detect_category(&name) {
                Some(category) => category,
                None if force_format => "config_docs",
                None => {
                    *visit.unsupported.entry(suffix).or_default() += 1;
                    visit.skip("unsupported_type");
                    continue;
                }
            };
            // A link's name says nothing about its target, which may be private or outside the project.
            // A target inside the project is scanned under its own path and rules.
            if kind.is_symlink() {
                visit.skip("symbolic_link");
                continue;
            }
            // Opening a named pipe waits for a writer, so only regular files are read.
            if !kind.is_file() {
                visit.skip("special_file");
                continue;
            }
            let encoding = if is_binary_format(&suffix) {
                "base64"
            } else {
                "text"
            };
            visit.pending.push(Pending {
                path,
                rel,
                category,
                encoding,
                force_format,
            });
        }
        Ok(visit)
    }
}

/// Whether git keeps this folder as another worktree of a repository: its `.git` file names `.../worktrees/NAME`.
/// A submodule's names `.../modules/NAME`, also when it lies in a worktree.
fn is_worktree(folder: &Path) -> bool {
    let link = folder.join(".git");
    if !link.is_file() {
        return false;
    }
    let text = std::fs::read_to_string(link).unwrap_or_default();
    let target = text.trim().trim_end_matches(['/', '\\']);
    target.rsplit(['/', '\\']).nth(1) == Some("worktrees")
}

fn read_snapshot(path: &Path) -> Option<(u32, Vec<u8>)> {
    let bytes = std::fs::read(path).ok()?;
    let meta = std::fs::metadata(path).ok()?;
    Some((mode_of(&meta, path), bytes))
}

fn classify(pending: &Pending, read_mode: ReadMode) -> Result<SourceFile, &'static str> {
    // A graph names no hashes.
    let hashed = !matches!(read_mode, ReadMode::Graph | ReadMode::GraphWithIds);
    let read_mode = match read_mode {
        ReadMode::Graph | ReadMode::GraphWithIds
            if crate::graph::is_graphable(&pending.rel)
                || read_mode == ReadMode::GraphWithIds && crate::ui_ids::can_hold(&pending.rel) =>
        {
            ReadMode::Full
        }
        ReadMode::Graph | ReadMode::GraphWithIds => ReadMode::Paths,
        other => other,
    };
    let suffix = paths::suffix(paths::name(&pending.rel)).to_lowercase();
    let mut encoding = pending.encoding;
    // The walk starts at the resolved root and enters no links, so the path is already the real one.
    let abs_path = pending.path.clone();
    if read_mode == ReadMode::Paths {
        let mut binary = false;
        let meta = if is_binary_format(&suffix) {
            std::fs::metadata(&pending.path)
        } else {
            std::fs::File::open(&pending.path).and_then(|mut file| {
                use std::io::Read;
                let mut sample = Vec::with_capacity(4096);
                file.by_ref().take(4096).read_to_end(&mut sample)?;
                binary = sample.contains(&0);
                file.metadata()
            })
        }
        .map_err(|_| "read_error")?;
        if binary && !pending.force_format {
            return Err("binary");
        }
        if pending.force_format && binary {
            encoding = "base64";
        }
        let line_count = if encoding == "base64" {
            text::base64_line_count(meta.len())
        } else {
            0
        };
        return Ok(SourceFile {
            abs_path,
            rel_path: pending.rel.clone(),
            category: pending.category.to_string(),
            line_count,
            size_bytes: meta.len(),
            sha256: String::new(),
            encoding: encoding.to_string(),
            bytes: None,
            mode: mode_of(&meta, &pending.path),
        });
    }
    let (mode, bytes) = read_snapshot(&pending.path).ok_or("read_error")?;
    let binary = bytes[..bytes.len().min(4096)].contains(&0);
    if binary && !is_binary_format(&suffix) && !pending.force_format {
        return Err("binary");
    }
    if pending.force_format && binary {
        encoding = "base64";
    }
    let size = bytes.len() as u64;
    let line_count = if encoding == "base64" {
        text::base64_line_count(size)
    } else if read_mode == ReadMode::Full {
        text::line_count_decoded(&bytes) as u64
    } else {
        text::line_count_raw(&bytes) as u64
    };
    Ok(SourceFile {
        abs_path,
        rel_path: pending.rel.clone(),
        category: pending.category.to_string(),
        line_count,
        size_bytes: size,
        sha256: if hashed {
            format!("{:x}", Sha256::digest(&bytes))
        } else {
            String::new()
        },
        encoding: encoding.to_string(),
        bytes: Some(bytes),
        mode,
    })
}

/// The folders above a root-relative path, nearest first, ending with `"."`.
fn parents(rel: &str) -> impl Iterator<Item = &str> {
    std::iter::successors(Some(rel), |path| {
        (*path != ".").then(|| path.rsplit_once('/').map_or(".", |(parent, _)| parent))
    })
    .skip(1)
}

fn all_parents<'a>(paths: impl IntoIterator<Item = &'a String>) -> HashSet<String> {
    paths
        .into_iter()
        .flat_map(|path| parents(path).map(str::to_string))
        .collect()
}

/// `scan_supported_files`: the sorted catalog and the count of each skip reason.
pub fn scan(
    root: &Path,
    options: &ScanOptions,
    read_mode: ReadMode,
) -> Result<(Vec<SourceFile>, Skipped), PatternError> {
    scan_counting_types(root, options, read_mode).map(|scan| (scan.files, scan.skipped))
}

/// [`scan`], and how many files of each unsupported extension (lower case, with its dot) it passed over.
pub fn scan_counting_types(
    root: &Path,
    options: &ScanOptions,
    read_mode: ReadMode,
) -> Result<CountedScan, PatternError> {
    let forced: HashSet<String> =
        crate::select::normalize_selection_paths(&options.force_ignored_paths, root)
            .into_iter()
            .collect();
    let mut walker = Walker {
        options,
        forced_parents: all_parents(&forced),
        forced,
        letter_case: Vec::new(),
        prefix: String::new(),
        scope: options
            .only_paths
            .as_ref()
            .map(|paths| paths.iter().cloned().collect()),
        scope_parents: all_parents(options.only_paths.iter().flatten()),
        forced_formats: normalize_include_formats(&options.force_include_formats),
        excluded_formats: normalize_exclude_formats(&options.exclude_formats),
        pruned: options
            .prune_paths
            .iter()
            .filter(|p| !p.trim_matches('/').is_empty())
            .map(|p| p.trim_end_matches('/').to_string())
            .collect(),
        skipped: Skipped::new(),
        unsupported: BTreeMap::new(),
        skipped_folders: Vec::new(),
        pending: Vec::new(),
    };
    let root = paths::resolve(root);
    walker.letter_case = gitignore::letter_case_readings(&root);
    let mut lines = Vec::new();
    if let Some((above, prefix)) = gitignore::rules_above(&root, &walker.letter_case) {
        (lines, walker.prefix) = (above, prefix);
    }
    let mut own = gitignore::read_exclude_lines(&root);
    own.extend(gitignore::read_lines(&root.join(".gitignore")));
    lines.extend(gitignore::rebase(&own, &walker.prefix));
    let found = FolderRules::new(&lines, &walker.letter_case, &walker.prefix)?;
    walker.walk(root, Rules { lines, found })?;
    let results: Vec<Result<SourceFile, &'static str>> = walker
        .pending
        .par_iter()
        .map(|pending| {
            if options.cancel.is_canceled() {
                return Err(CANCELED);
            }
            classify(pending, read_mode)
        })
        .collect();
    if options.cancel.is_canceled() {
        return Err(PatternError(CANCELED.into()));
    }
    let mut files = Vec::with_capacity(results.len());
    for result in results {
        match result {
            Ok(file) => files.push(file),
            Err(reason) => *walker.skipped.entry(reason.to_string()).or_default() += 1,
        }
    }
    files.sort_by(|a, b| a.rel_path.cmp(&b.rel_path));
    Ok(CountedScan {
        files,
        skipped: walker.skipped,
        unsupported: walker.unsupported,
        skipped_folders: walker.skipped_folders,
    })
}

/// A path of a folder's entry, or of the folder itself when the name is empty.
fn joined(folder: &str, name: &str) -> String {
    let slash = if folder.is_empty() || name.is_empty() {
        ""
    } else {
        "/"
    };
    format!("{folder}{slash}{name}")
}

/// Root-relative POSIX text of a path under `root`.
pub fn rel_text(path: &Path, root: &Path) -> Option<String> {
    path.strip_prefix(root).ok().map(as_posix)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gitignore_cases() {
        let spec: serde_json::Value =
            serde_json::from_str(include_str!("../../../ide/testdata/gitignore-cases.json"))
                .unwrap();
        for case in spec["cases"].as_array().unwrap() {
            let dir = tempfile::tempdir().unwrap();
            let files = case["files"].as_object().unwrap();
            for (name, body) in files {
                let path = dir.path().join(name);
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                let body = body.as_str().unwrap();
                std::fs::write(path, if body.is_empty() { "x\n" } else { body }).unwrap();
            }
            let ignored = case["ignored"].as_array().unwrap();
            let root = case["root"].as_str().unwrap_or("");
            let mut wanted: Vec<&str> = files
                .keys()
                .map(String::as_str)
                .filter(|name| name.ends_with(".txt") && !ignored.iter().any(|i| i == name))
                .filter_map(|name| name.strip_prefix(root))
                .map(|name| name.trim_start_matches('/'))
                .collect();
            wanted.sort();
            if let Some(any_case) = case["ignorecase"].as_bool() {
                let any_case = any_case.to_string();
                for words in [
                    vec!["init", "-q"],
                    vec!["config", "core.ignorecase", &any_case],
                ] {
                    let mut git = std::process::Command::new("git");
                    git.arg("-C").arg(dir.path()).args(words);
                    assert!(git.status().unwrap().success());
                }
            }
            let list = |key: &str| {
                let items = case[key].as_array().into_iter().flatten();
                items.map(|p| p.as_str().unwrap().to_string()).collect()
            };
            let options = ScanOptions {
                force_ignored_paths: list("force"),
                prune_paths: list("exclude"),
                exclude_formats: list("exclude_formats"),
                ..Default::default()
            };
            let (found, _) = scan(&dir.path().join(root), &options, ReadMode::Paths).unwrap();
            let found: Vec<&str> = found
                .iter()
                .map(|f| f.rel_path.as_str())
                .filter(|name| name.ends_with(".txt"))
                .collect();
            assert_eq!(found, wanted, "{}", case["name"]);
        }
    }

    #[test]
    fn credential_files_come_in_when_asked_for() {
        let dir = tempfile::tempdir().unwrap();
        // Capitals count on Windows only, as in the check that keeps these files out.
        let all = [
            ".env",
            ".env.local",
            "id_ed25519",
            "id_rsa",
            "server.key",
            "server.pem",
            "upper.PEM",
        ];
        for name in all {
            std::fs::write(dir.path().join(name), "A=1\n").unwrap();
        }
        let names: &[&str] = if cfg!(windows) { &all } else { &all[..6] };
        std::fs::write(dir.path().join("slides.key"), "PK\0\0").unwrap();
        for (skip_secret_files, wanted) in [(true, &names[..0]), (false, names)] {
            let options = ScanOptions {
                skip_secret_files,
                ..Default::default()
            };
            let (files, _) = scan(dir.path(), &options, ReadMode::Full).unwrap();
            let found: Vec<&str> = files.iter().map(|f| f.rel_path.as_str()).collect();
            assert_eq!(found, wanted);
        }
    }

    #[test]
    fn a_very_deep_tree_is_walked_on_a_small_stack() {
        let dir = tempfile::tempdir().unwrap();
        let mut path = dir.path().to_path_buf();
        for _ in 0..300 {
            path.push("d");
        }
        std::fs::create_dir_all(&path).unwrap();
        std::fs::write(path.join("a.py"), "x = 1\n").unwrap();
        let root = dir.path().to_path_buf();
        let files = std::thread::Builder::new()
            .stack_size(256 * 1024)
            .spawn(move || {
                scan(&root, &ScanOptions::default(), ReadMode::Metadata)
                    .unwrap()
                    .0
            })
            .unwrap()
            .join()
            .unwrap();
        assert_eq!(files.len(), 1);
    }
}
