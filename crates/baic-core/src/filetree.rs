//! The filetree artifact (`--tree`), output folder names and the `.gitignore` rule for generated files,
//! as `filetree.py` writes them.

use crate::scan::SourceFile;
use crate::sizecap::{self, Section};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub const GENERATED_FILES_DIR: &str = ".gen_files";

/// Local wall-clock time as `YYYYMMDDTHHMMSS`.
pub fn generate_timestamp() -> String {
    chrono::Local::now().format("%Y%m%dT%H%M%S").to_string()
}

/// The root folder's name with spaces replaced, or `project`.
pub fn folder_name(root: &Path) -> String {
    let name = root
        .file_name()
        .map(|n| n.to_string_lossy().replace(' ', "_"))
        .unwrap_or_default();
    if name.is_empty() {
        "project".to_string()
    } else {
        name
    }
}

fn layout(files: &[SourceFile], root: &Path) -> (Vec<String>, Vec<Section>) {
    let mut paths: Vec<&str> = files.iter().map(|f| f.rel_path.as_str()).collect();
    paths.sort_unstable();
    let mut types: BTreeMap<&str, usize> = BTreeMap::new();
    for file in files {
        *types.entry(file.category.as_str()).or_default() += 1;
    }
    let header = vec![
        format!("root: {}", folder_name(root)),
        format!("file_count: {}", paths.len()),
    ];
    let sections = vec![
        (
            "paths:".to_string(),
            paths.iter().map(|p| format!("{p},")).collect(),
        ),
        (
            "types:".to_string(),
            types.iter().map(|(c, n)| format!("{c}: {n}")).collect(),
        ),
    ];
    (header, sections)
}

/// The whole filetree as one string, as text bundles embed it.
pub fn generate_parts_unsplit(files: &[SourceFile], root: &Path) -> String {
    let (header, sections) = layout(files, root);
    sizecap::render_unsplit(&header, &sections)
}

/// The filetree as one string, or as parts that each fit the size cap.
pub fn generate_parts(files: &[SourceFile], root: &Path, max_bytes: usize) -> Vec<String> {
    let (header, sections) = layout(files, root);
    sizecap::split_text(&header, &sections, Some(max_bytes), None)
}

/// The filetree as the first text bundle embeds it.
pub fn block(content: &str) -> String {
    let rule = "=".repeat(60);
    format!(
        "{rule}\n===== FILETREE: Project Structure =====\n{rule}\n{content}\n{rule}\n===== END FILETREE =====\n{rule}\n"
    )
}

/// Bytes the filetree takes in the first text bundle.
pub fn embedded_bytes(content: &str) -> usize {
    if content.is_empty() {
        0
    } else {
        block(content).len()
    }
}

/// `filetree_for_text`: the filetree to embed in the first text bundle, or the parts to write beside the
/// bundles. Only a filetree too large for one bundle is written as separate parts; one of the two is empty.
pub fn for_text(
    files: &[SourceFile],
    root: &Path,
    max_bytes: Option<usize>,
) -> (String, Vec<String>) {
    let content = generate_parts_unsplit(files, root);
    match max_bytes {
        Some(limit) if embedded_bytes(&content) > limit => {
            (String::new(), generate_parts(files, root, limit))
        }
        _ => (content, Vec::new()),
    }
}

fn is_link(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink())
}

/// `<root>/.gen_files`, created if needed. A link there is refused, so nothing is written elsewhere.
pub fn generated_files_dir(root: &Path) -> std::io::Result<PathBuf> {
    let output = root.join(GENERATED_FILES_DIR);
    if is_link(&output) {
        return Err(std::io::Error::other(format!(
            "{} is a link. Remove it, or choose a folder with --output-dir.",
            output.display()
        )));
    }
    std::fs::create_dir_all(&output)?;
    Ok(output)
}

const LEGACY_PATTERNS: &[&str] = &[
    "exported_sources**",
    "exported_sources*",
    "exported_sources*/",
    "*_file_tree_*.txt",
    "*_code_graph_*.txt",
    "*_code_graph_*.json",
    ".gapply-logs",
    ".gapply-logs*",
    "git_commit_exports",
    "git_commit_exports/",
];

/// `update_gitignore`: replace legacy generated-output rules with one `.gen_files/**` rule, if the
/// root has a `.gitignore`.
pub fn update_gitignore(root: &Path) -> std::io::Result<()> {
    let path = root.join(".gitignore");
    // Never write through a link: its target may be outside the project.
    if is_link(&path) || !path.is_file() {
        return Ok(());
    }
    let raw = std::fs::read(&path)?;
    let original = String::from_utf8(raw)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    // read_text applies universal newlines before splitlines.
    let normalized = original.replace("\r\n", "\n").replace('\r', "\n");
    let strip = |s: &str| s.trim_matches(crate::text::is_py_space).to_string();
    let mut lines: Vec<String> = crate::text::splitlines(&normalized)
        .into_iter()
        .filter(|line| !LEGACY_PATTERNS.contains(&strip(line).as_str()))
        .map(str::to_string)
        .collect();
    let rule = format!("{GENERATED_FILES_DIR}/**");
    if !lines.iter().any(|line| strip(line) == rule) {
        if lines.last().is_some_and(|l| !strip(l).is_empty()) {
            lines.push(String::new());
        }
        lines.push("# Generated files created by build".to_string());
        lines.push(rule);
    }
    let updated = lines.join("\n") + "\n";
    if updated != normalized {
        crate::writer::write_atomic(&path, updated)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gitignore_gets_one_generated_rule() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(".gitignore");
        std::fs::write(&path, "node_modules\n*_file_tree_*.txt\n").unwrap();
        update_gitignore(dir.path()).unwrap();
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "node_modules\n\n# Generated files created by build\n.gen_files/**\n"
        );
        update_gitignore(dir.path()).unwrap();
        assert!(std::fs::read_to_string(&path)
            .unwrap()
            .ends_with(".gen_files/**\n"));
    }
}
