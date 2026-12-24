//! File links are never exported or written through. Cases are shared with the CLI and the Kotlin engine.
#![cfg(unix)]

use baic_core::filetree::{generated_files_dir, update_gitignore};
use baic_core::scan::{scan, ReadMode, ScanOptions};
use baic_core::select::resolve_scan_scope;
use serde_json::Value;
use std::os::unix::fs::symlink;
use std::path::PathBuf;

const CASES: &str = include_str!("../../../ide/testdata/link-cases.json");

fn workspace() -> (tempfile::TempDir, PathBuf, PathBuf, Value) {
    let cases: Value = serde_json::from_str(CASES).unwrap();
    let base = tempfile::tempdir().unwrap();
    let top = baic_core::paths::resolve(base.path());
    let (root, outside) = (top.join("project"), top.join("outside"));
    for (dir, key) in [(&root, "files"), (&outside, "outside")] {
        std::fs::create_dir(dir).unwrap();
        for (name, text) in cases[key].as_object().unwrap() {
            std::fs::write(dir.join(name), text.as_str().unwrap()).unwrap();
        }
    }
    for (name, target) in cases["links"].as_object().unwrap() {
        let path = root.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let target = target.as_str().unwrap();
        symlink(target.replace("{outside}", outside.to_str().unwrap()), path).unwrap();
    }
    (base, root, outside, cases)
}

#[test]
fn links_are_not_exported_even_when_forced_or_named() {
    let (_base, root, _, cases) = workspace();
    let named: Vec<String> = [
        "outside.md",
        "env.md",
        "docs/relative.md",
        "folder/private.txt",
    ]
    .map(String::from)
    .to_vec();
    for force in [Vec::new(), named.clone()] {
        let options = ScanOptions {
            skip_secret_files: true,
            force_ignored_paths: force,
            ..Default::default()
        };
        let (files, skipped) = scan(&root, &options, ReadMode::Metadata).unwrap();
        let paths: Vec<&str> = files.iter().map(|f| f.rel_path.as_str()).collect();
        assert_eq!(serde_json::json!(paths), cases["exported"]);
        let count = |key: &str| cases[key].as_u64().unwrap();
        assert_eq!(
            skipped["symbolic_link"],
            count("skipped_links") + count("broken_links_the_cli_also_counts")
        );
        let options = ScanOptions {
            only_paths: Some(resolve_scan_scope(&named, &root)),
            ..options
        };
        assert!(scan(&root, &options, ReadMode::Metadata)
            .unwrap()
            .0
            .is_empty());
    }
}

#[test]
fn a_linked_gitignore_or_output_folder_is_not_written_through() {
    let (_base, root, outside, cases) = workspace();
    let ignore = root.join(".gitignore");
    std::fs::rename(&ignore, root.join("old")).unwrap();
    symlink(outside.join("rules"), &ignore).unwrap();
    update_gitignore(&root).unwrap();
    assert!(ignore.is_symlink());
    let rules = std::fs::read_to_string(outside.join("rules")).unwrap();
    assert_eq!(rules, cases["outside"]["rules"].as_str().unwrap());
    symlink(&outside, root.join(".gen_files")).unwrap();
    let error = generated_files_dir(&root).unwrap_err().to_string();
    assert!(error.contains("is a link"), "{error}");
}
