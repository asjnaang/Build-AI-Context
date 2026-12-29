//! Text bundles and split maps against the cases the Python CLI and the JetBrains engine also run.

use baic_core::chunking::{pack_chunks, split_into_chunks};
use baic_core::scan::SourceFile;
use baic_core::writer::write_parts_prompt;
use serde_json::Value;

fn cases(key: &str) -> Vec<Value> {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../ide/testdata/size-limit-cases.json"
    );
    let spec: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    spec[key].as_array().unwrap().clone()
}

#[test]
fn text_bundles_match_the_shared_size_cases() {
    for case in cases("bundles") {
        let name = case["name"].as_str().unwrap();
        let files: Vec<SourceFile> = case["files"]
            .as_object()
            .unwrap()
            .iter()
            .map(|(path, spec)| {
                let line = spec[2]
                    .as_str()
                    .unwrap()
                    .repeat(spec[1].as_u64().unwrap() as usize)
                    + "\n";
                SourceFile {
                    abs_path: path.into(),
                    line_count: 0,
                    size_bytes: 0,
                    sha256: String::new(),
                    mode: 0o644,
                    rel_path: path.clone(),
                    category: "config_docs".into(),
                    encoding: "text".into(),
                    bytes: Some(line.repeat(spec[0].as_u64().unwrap() as usize).into_bytes()),
                }
            })
            .collect();
        let max_lines = case["max_lines"].as_u64().unwrap() as usize;
        let max_bytes = case["max_bytes"].as_u64().map(|n| n as usize);
        let first = case["first_bundle_bytes"].as_u64().unwrap_or(0) as usize;
        let (chunks, skipped) = split_into_chunks(&files, max_lines, false, 0, max_bytes);
        let (bundles, _) = pack_chunks(chunks, max_lines, false, max_bytes, first);
        let found: Vec<Vec<String>> = bundles
            .iter()
            .map(|bundle| {
                bundle
                    .iter()
                    .map(|c| {
                        format!(
                            "{}:{}-{} {}/{}",
                            c.rel_path, c.start_line, c.end_line, c.chunk_index, c.chunk_count
                        )
                    })
                    .collect()
            })
            .collect();
        assert_eq!(serde_json::json!(found), case["expected"], "{name}");
        let left_out: Vec<&Value> = skipped
            .iter()
            .filter(|s| s["reason"] == "line_exceeds_max_bytes")
            .map(|s| &s["path"])
            .collect();
        let expected = case
            .get("skipped")
            .cloned()
            .unwrap_or(serde_json::json!([]));
        assert_eq!(serde_json::json!(left_out), expected, "{name}");
    }
}

#[test]
fn a_prompt_is_written_only_for_split_maps() {
    let dir = tempfile::tempdir().unwrap();
    let whole = ("File tree", vec![dir.path().join("p_file_tree_T.txt")]);
    let parts = (
        "Code graph",
        vec![
            dir.path().join("p_code_graph_T_part01of02.txt"),
            dir.path().join("p_code_graph_T_part02of02.txt"),
        ],
    );
    let write = |groups: &[(&str, Vec<std::path::PathBuf>)]| {
        write_parts_prompt(groups, dir.path(), "p", "T", Some("Explain [FILES]")).unwrap()
    };
    assert!(write(std::slice::from_ref(&whole)).is_none());
    let path = write(&[whole, parts]).unwrap();
    let text = std::fs::read_to_string(path).unwrap();
    assert!(text
        .contains("### File tree (1 file)\n\n1. `p_file_tree_T.txt`\n\n### Code graph (2 files)"));
    assert!(text.contains("1. `p_code_graph_T_part01of02.txt`\n2. `p_code_graph_T_part02of02.txt`"));
    assert!(text.trim_end().ends_with("Explain [FILES]"));
}

#[test]
fn split_maps_match_the_shared_part_sizes() {
    let root = std::path::Path::new("/ws");
    for case in cases("maps") {
        let kind = case["kind"].as_str().unwrap();
        let limit = case["max_bytes"].as_u64().unwrap() as usize;
        let files: Vec<SourceFile> = (0..case["files"].as_u64().unwrap())
            .map(|i| SourceFile {
                abs_path: "/ws".into(),
                rel_path: format!("{}_{i}.py", case["prefix"].as_str().unwrap()),
                category: "config_docs".into(),
                line_count: 1,
                size_bytes: 0,
                sha256: String::new(),
                encoding: "text".into(),
                bytes: Some(format!("def fn_{i}(): pass").into_bytes()),
                mode: 0o644,
            })
            .collect();
        let parts = match kind {
            "tree" => baic_core::filetree::for_text(&files, root, Some(limit)).1,
            _ => baic_core::graph::generate_parts(&files, root, kind == "json", true, limit),
        };
        let sizes: Vec<usize> = parts.iter().map(String::len).collect();
        assert_eq!(serde_json::json!(sizes), case["part_bytes"], "{kind}");
    }
}
