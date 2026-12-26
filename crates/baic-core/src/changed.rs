//! `--changed`: the files that differ from another branch, the project files they import, and the diff
//! (`src/build_ai_context/changed.py`).

use crate::graph;
use crate::redact::redact_text;
use crate::scan::SourceFile;
use serde_json::{json, Map, Value};
use std::collections::HashSet;
use std::path::Path;
use std::process::{Command, Stdio};

pub const DIFF_NAME: &str = "baic_changes.diff";
const MAIN_BRANCHES: [&str; 5] = [
    "origin/HEAD",
    "origin/main",
    "origin/master",
    "main",
    "master",
];
/// Paths go to Git as arguments, and Windows takes at most 32,767 characters of them.
const PATHS_PER_CALL: usize = 100;

/// What differs between the files on disk and the commit where the branches parted.
#[derive(Debug, Clone)]
pub struct Changes {
    pub since: String,
    pub commit: String,
    pub changed: Vec<String>,
    pub deleted: Vec<String>,
}

/// Git's answer, or `None` when it refuses.
fn git(root: &Path, words: &[&str]) -> Result<Option<Vec<u8>>, String> {
    let done = Command::new("git")
        .args(["-c", "core.quotePath=false", "--literal-pathspecs", "-C"])
        .arg(root)
        .args(words)
        .stdin(Stdio::null())
        .output()
        .map_err(|_| "--changed needs git, which was not found".to_string())?;
    Ok(done.status.success().then_some(done.stdout))
}

fn paths(answer: Option<Vec<u8>>) -> Vec<String> {
    String::from_utf8_lossy(&answer.unwrap_or_default())
        .split('\0')
        .filter(|path| !path.is_empty())
        .map(String::from)
        .collect()
}

/// Compare with `since`, or with the main branch when it is empty.
pub fn find_changes(root: &Path, since: &str) -> Result<Changes, String> {
    if git(root, &["rev-parse", "--is-inside-work-tree"])?.is_none() {
        return Err(format!(
            "--changed needs a Git repository, and {} is not in one",
            root.display()
        ));
    }
    let names: &[&str] = if since.is_empty() {
        &MAIN_BRANCHES
    } else {
        &[since]
    };
    let mut known = None;
    for name in names {
        let commit = format!("{name}^{{commit}}");
        // An answer to a name that looks like an option would mean something else.
        if !name.starts_with('-')
            && git(root, &["rev-parse", "--verify", "--quiet", &commit])?.is_some()
        {
            known = Some(*name);
            break;
        }
    }
    let Some(name) = known else {
        let missing = if since.is_empty() {
            "no main branch was found".to_string()
        } else {
            format!("{since} is not a branch, tag or commit here")
        };
        return Err(format!(
            "--changed: {missing}. Name one, such as --changed main"
        ));
    };
    let base = git(root, &["merge-base", name, "HEAD"])?
        .ok_or_else(|| format!("--changed: {name} and this branch have no common commit"))?;
    let commit = String::from_utf8_lossy(&base).trim().to_string();
    let diff = |filter: &str| {
        let words = [
            "diff",
            "--name-only",
            "-z",
            "--no-renames",
            "--relative",
            filter,
            &commit,
        ];
        git(root, &words).map(paths)
    };
    let mut changed = diff("--diff-filter=d")?;
    let new = ["ls-files", "--others", "--exclude-standard", "-z"];
    changed.extend(paths(git(root, &new)?));
    changed.sort();
    changed.dedup();
    let mut deleted = diff("--diff-filter=D")?;
    deleted.sort();
    Ok(Changes {
        since: name.to_string(),
        commit,
        changed,
        deleted,
    })
}

impl Changes {
    /// The changed files that are in `selected`.
    pub fn exported(&self, selected: &[SourceFile]) -> Vec<String> {
        let paths: HashSet<&str> = selected.iter().map(|f| f.rel_path.as_str()).collect();
        self.changed
            .iter()
            .filter(|path| paths.contains(path.as_str()))
            .cloned()
            .collect()
    }

    /// The changed files and the files they import, in the order of the scan, and how many were imported.
    pub fn select(&self, all_files: &[SourceFile]) -> (Vec<SourceFile>, usize) {
        let mut wanted: HashSet<String> = self.changed.iter().cloned().collect();
        let mut read: Vec<SourceFile> = all_files
            .iter()
            .filter(|f| wanted.contains(&f.rel_path))
            .cloned()
            .collect();
        for file in &mut read {
            // A scan for tar-gz reads no text.
            if file.bytes.is_none() && file.encoding == "text" {
                file.bytes = std::fs::read(&file.abs_path).ok();
            }
        }
        let mut imported = graph::imported_files(&read, all_files);
        imported.retain(|path| !wanted.contains(path));
        let count = imported.len();
        wanted.extend(imported);
        let selected = all_files.iter().filter(|f| wanted.contains(&f.rel_path));
        (selected.cloned().collect(), count)
    }

    /// `selection_metadata`, without `missing_paths`.
    pub fn metadata(&self, selected: &[SourceFile]) -> Map<String, Value> {
        let mut meta = Map::new();
        meta.insert("selection_mode".into(), json!("changed"));
        meta.insert("selected_categories".into(), json!([]));
        meta.insert("selected_paths".into(), json!(self.exported(selected)));
        meta.insert("name_filters".into(), json!([]));
        meta.insert("missing_paths".into(), json!([]));
        meta.insert("changed_since".into(), json!(self.since));
        meta.insert("changed_since_commit".into(), json!(self.commit));
        meta.insert("deleted_paths".into(), json!(self.deleted));
        meta
    }

    /// The diff of the exported files only, so that a file kept out of the export stays out of it too.
    pub fn diff(
        &self,
        root: &Path,
        selected: &[SourceFile],
        redact: bool,
    ) -> Result<String, String> {
        let mut all = Vec::new();
        for paths in self.exported(selected).chunks(PATHS_PER_CALL) {
            let mut words = vec![
                "diff",
                "--no-ext-diff",
                "--no-color",
                "--no-renames",
                "--relative",
                &self.commit,
                "--",
            ];
            words.extend(paths.iter().map(String::as_str));
            all.extend(git(root, &words)?.unwrap_or_default());
        }
        let text = String::from_utf8_lossy(&all).into_owned();
        Ok(if redact { redact_text(&text) } else { text })
    }

    /// The task, or a review when there is none, and where the changes are.
    pub fn task(&self, task: Option<&str>, has_diff: bool) -> String {
        let task = task
            .filter(|task| !task.is_empty())
            .unwrap_or("Review the changes on this branch.");
        let location = if has_diff {
            format!("The changes since `{}` are in `{DIFF_NAME}`. ", self.since)
        } else {
            String::new()
        };
        format!(
            "{task}\n\n{location}The export holds each changed file whole, and the project files it imports. \
             In the manifest, `selection.selected_paths` lists the changed files and `selection.deleted_paths` \
             the deleted ones."
        )
    }
}
