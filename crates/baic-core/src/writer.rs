//! Export writers: the transport plan, text bundles, the manifest, the agent prompt and the project
//! overview, as `planning.py` and `writing.py` write them.

use crate::chunking::{render_chunk_block, FileChunk};
use crate::pyjson;
use crate::scan::SourceFile;
use crate::text;
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub const TASK_PLACEHOLDER: &str = "[PASTE THE SPECIFIC FEATURE / BUGFIX / REFACTOR REQUEST HERE]";
pub const PROMPT_OUTPUT_NAME: &str = "baic_prompt.md";

fn is_binary_format(rel_path: &str) -> bool {
    matches!(
        crate::paths::suffix(crate::paths::name(rel_path))
            .to_lowercase()
            .as_str(),
        ".gz" | ".pdf"
    )
}

/// `build_export_plan`: the files the transport carries and the ones the binary policy leaves out.
pub fn build_export_plan(
    selected: &[SourceFile],
    transport: &str,
    binary_policy: &str,
) -> (Vec<SourceFile>, Vec<Value>) {
    let mut carried = Vec::new();
    let mut omitted = Vec::new();
    for file in selected {
        let binary = is_binary_format(&file.rel_path);
        let reason = if binary && binary_policy == "skip" {
            Some("binary_policy_skip")
        } else if binary && binary_policy == "compressed-only" && transport == "text" {
            Some("binary_policy_requires_compressed_transport")
        } else {
            None
        };
        match reason {
            Some(reason) => {
                let mut entry = Map::new();
                entry.insert("path".into(), json!(file.rel_path));
                entry.insert("reason".into(), json!(reason));
                entry.insert(
                    "content_kind".into(),
                    json!(if binary { "binary" } else { "text" }),
                );
                entry.insert("binary_policy".into(), json!(binary_policy));
                entry.insert("transport".into(), json!(transport));
                omitted.push(Value::Object(entry));
            }
            None => carried.push(file.clone()),
        }
    }
    (carried, omitted)
}

/// The prompt written next to the export, with `--task` in place of the placeholder.
pub fn prompt_content(transport: &str, task: Option<&str>) -> String {
    let template = crate::prompts::for_transport(transport).unwrap_or_default();
    match task {
        Some(task) => template.replacen(TASK_PLACEHOLDER, task, 1),
        None => template.to_string(),
    }
}

/// `datetime.now(timezone.utc).isoformat()`.
pub fn utc_isoformat() -> String {
    let now = chrono::Utc::now();
    if now.timestamp_subsec_micros() == 0 {
        now.format("%Y-%m-%dT%H:%M:%S+00:00").to_string()
    } else {
        now.format("%Y-%m-%dT%H:%M:%S%.6f+00:00").to_string()
    }
}

fn local_isoformat() -> String {
    let now = chrono::Local::now();
    if now.timestamp_subsec_micros() == 0 {
        now.format("%Y-%m-%dT%H:%M:%S%:z").to_string()
    } else {
        now.format("%Y-%m-%dT%H:%M:%S%.6f%:z").to_string()
    }
}

/// Everything the manifest records about one export, before transport-specific parts.
pub struct ExportContext<'a> {
    pub root: &'a Path,
    pub selected: &'a [SourceFile],
    pub transported: &'a [SourceFile],
    pub output_dir: &'a Path,
    pub max_lines: usize,
    pub max_file_lines: i64,
    pub skipped_counts: &'a BTreeMap<String, u64>,
    pub selection: &'a Map<String, Value>,
    pub skip_secret_files: bool,
    pub skipped_during_pack: &'a [Value],
    pub warnings: &'a [Value],
    pub filetree_name: &'a str,
    pub filetree_content: &'a str,
    pub timestamp: &'a str,
    pub task: Option<&'a str>,
    pub transport: &'a str,
    pub binary_policy: &'a str,
    pub omitted: &'a [Value],
}

fn folder_name(root: &Path) -> String {
    root.file_name()
        .map(|n| n.to_string_lossy().replace(' ', "_"))
        .unwrap_or_default()
}

/// The manifest fields every transport shares, in the Python key order.
pub fn base_manifest(ctx: &ExportContext, bundle_count: usize) -> Map<String, Value> {
    let paths = |files: &[SourceFile]| -> Vec<String> {
        files.iter().map(|f| f.rel_path.clone()).collect()
    };
    let mut m = Map::new();
    m.insert("tool".into(), json!("build-ai-context"));
    m.insert("created_at_utc".into(), json!(utc_isoformat()));
    m.insert(
        "project_root".into(),
        json!(ctx
            .root
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default()),
    );
    m.insert("max_lines_per_bundle".into(), json!(ctx.max_lines));
    m.insert("max_file_lines".into(), json!(ctx.max_file_lines));
    m.insert("bundle_count".into(), json!(bundle_count));
    m.insert(
        "skip_secret_like_files".into(),
        json!(ctx.skip_secret_files),
    );
    m.insert("selection".into(), Value::Object(ctx.selection.clone()));
    m.insert("selected_files".into(), json!(paths(ctx.selected)));
    m.insert("transported_files".into(), json!(paths(ctx.transported)));
    let mut policy = Map::new();
    policy.insert("transport".into(), json!(ctx.transport));
    policy.insert("binary_policy".into(), json!(ctx.binary_policy));
    policy.insert("omitted_files".into(), json!(ctx.omitted));
    m.insert("transport_policy".into(), Value::Object(policy));
    m.insert("filetree".into(), json!(ctx.filetree_name));
    let mut summary = Map::new();
    summary.insert("selected_file_count".into(), json!(ctx.selected.len()));
    summary.insert(
        "selected_total_lines".into(),
        json!(ctx.selected.iter().map(|f| f.line_count).sum::<u64>()),
    );
    summary.insert(
        "selected_total_bytes".into(),
        json!(ctx.selected.iter().map(|f| f.size_bytes).sum::<u64>()),
    );
    summary.insert(
        "transported_file_count".into(),
        json!(ctx.transported.len()),
    );
    summary.insert(
        "transported_total_bytes".into(),
        json!(ctx.transported.iter().map(|f| f.size_bytes).sum::<u64>()),
    );
    summary.insert("policy_omitted_count".into(), json!(ctx.omitted.len()));
    summary.insert("skipped_counts".into(), json!(ctx.skipped_counts));
    summary.insert(
        "skipped_during_pack_count".into(),
        json!(ctx.skipped_during_pack.len()),
    );
    summary.insert("warning_count".into(), json!(ctx.warnings.len()));
    m.insert("summary".into(), Value::Object(summary));
    m.insert("skipped_during_pack".into(), json!(ctx.skipped_during_pack));
    m.insert("warnings".into(), json!(ctx.warnings));
    m.insert("bundles".into(), json!([]));
    m
}

/// Text transport: bundles (the filetree first in bundle 1), the prompt and the manifest.
pub fn write_text_export(
    ctx: &ExportContext,
    bundles: &[Vec<FileChunk>],
    redact: bool,
) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(ctx.output_dir)?;
    let folder = folder_name(ctx.root);
    let mut manifest = base_manifest(ctx, bundles.len());
    std::fs::write(
        ctx.output_dir.join(PROMPT_OUTPUT_NAME),
        prompt_content(ctx.transport, ctx.task),
    )?;
    let lookup: std::collections::HashMap<&str, &SourceFile> = ctx
        .transported
        .iter()
        .map(|f| (f.rel_path.as_str(), f))
        .collect();
    let mut bundle_records = Vec::new();
    let rule = "=".repeat(60);
    for (index, bundle) in bundles.iter().enumerate() {
        let index = index + 1;
        let name = format!("{folder}_bundle_{index:03}_{}.txt", ctx.timestamp);
        let mut text_out = String::new();
        let mut next_line = 1;
        let mut files = Vec::new();
        if index == 1 && !ctx.filetree_content.is_empty() {
            let block = format!(
                "{rule}\n===== FILETREE: Project Structure =====\n{rule}\n{}\n{rule}\n===== END FILETREE =====\n{rule}\n",
                ctx.filetree_content
            );
            let count = text::splitlines(&block).len();
            text_out.push_str(&block);
            let mut entry = Map::new();
            entry.insert("path".into(), json!(ctx.filetree_name));
            entry.insert("category".into(), json!("filetree"));
            entry.insert(
                "size_bytes".into(),
                json!(ctx.filetree_content.chars().count()),
            );
            entry.insert("sha256".into(), json!(""));
            entry.insert("total_file_lines".into(), json!(count));
            entry.insert("chunk_index".into(), json!(1));
            entry.insert("chunk_count".into(), json!(1));
            entry.insert("file_start_line".into(), json!(1));
            entry.insert("file_end_line".into(), json!(count));
            entry.insert("file_line_count".into(), json!(count));
            entry.insert("bundle_start_line".into(), json!(1));
            entry.insert("bundle_end_line".into(), json!(count));
            entry.insert("bundle_line_count".into(), json!(count));
            files.push(Value::Object(entry));
            next_line = count + 1;
        }
        for chunk in bundle {
            let Some(source) = lookup.get(chunk.rel_path.as_str()) else {
                continue;
            };
            let block = render_chunk_block(chunk, redact);
            let count = text::splitlines(&block).len();
            let start = next_line;
            let end = next_line + count - 1;
            next_line = end + 1;
            text_out.push_str(&block);
            let mut entry = Map::new();
            entry.insert("path".into(), json!(chunk.rel_path));
            entry.insert("category".into(), json!(chunk.category));
            entry.insert("encoding".into(), json!(chunk.encoding));
            entry.insert("size_bytes".into(), json!(source.size_bytes));
            entry.insert("sha256".into(), json!(source.sha256));
            entry.insert("total_file_lines".into(), json!(source.line_count));
            entry.insert("chunk_index".into(), json!(chunk.chunk_index));
            entry.insert("chunk_count".into(), json!(chunk.chunk_count));
            entry.insert("file_start_line".into(), json!(chunk.start_line));
            entry.insert("file_end_line".into(), json!(chunk.end_line));
            entry.insert("file_line_count".into(), json!(chunk.lines.len()));
            entry.insert("bundle_start_line".into(), json!(start));
            entry.insert("bundle_end_line".into(), json!(end));
            entry.insert("bundle_line_count".into(), json!(count));
            files.push(Value::Object(entry));
        }
        std::fs::write(ctx.output_dir.join(&name), text_out)?;
        bundle_records.push(json!({"bundle": name, "files": files}));
    }
    manifest.insert("bundles".into(), Value::Array(bundle_records));
    let manifest_path = ctx
        .output_dir
        .join(format!("{folder}_manifest_{}.json", ctx.timestamp));
    std::fs::write(
        &manifest_path,
        pyjson::dumps_unicode(&Value::Object(manifest), Some(2)),
    )?;
    Ok(manifest_path)
}

/// `write_project_overview`: PROJECT_OVERVIEW.txt.
pub fn write_project_overview(
    root: &Path,
    all: &[SourceFile],
    selected: &[SourceFile],
    output_dir: &Path,
    selection_mode: &str,
    manifest_name: &str,
) -> std::io::Result<PathBuf> {
    let name = |f: &SourceFile| crate::paths::name(&f.rel_path).to_string();
    let deps = [
        "package.json",
        "requirements.txt",
        "pyproject.toml",
        "Cargo.toml",
        "go.mod",
        "pom.xml",
        "build.gradle",
        "build.gradle.kts",
        "Gemfile",
        "Podfile",
        "composer.json",
        "setup.py",
        "setup.cfg",
    ];
    let dep_files: Vec<&str> = all
        .iter()
        .filter(|f| deps.contains(&name(f).as_str()))
        .map(|f| f.rel_path.as_str())
        .collect();
    let indicators: &[(&str, &[&str])] = &[
        ("typescript", &["tsconfig.json"]),
        ("react", &["*.tsx"]),
        ("vue", &["*.vue"]),
        ("svelte", &["*.svelte"]),
        ("django", &["manage.py", "settings.py"]),
        ("flask", &["app.py", "wsgi.py"]),
        ("fastapi", &["main.py", "requirements.txt"]),
        ("spring", &["pom.xml", "build.gradle"]),
        ("rails", &["Gemfile", "config.ru"]),
        ("flutter", &["pubspec.yaml"]),
    ];
    let frameworks: Vec<&str> = indicators
        .iter()
        .filter(|(_, list)| {
            list.iter().any(|ind| {
                let tail = ind.replace('*', "");
                all.iter().any(|f| {
                    let n = name(f);
                    n == *ind || n.ends_with(&tail)
                })
            })
        })
        .map(|(fw, _)| *fw)
        .collect();
    // summarize_by_category keeps first-seen order; a stable sort by file count follows.
    let mut categories: Vec<(String, (usize, u64))> = Vec::new();
    for f in selected {
        match categories.iter_mut().find(|(c, _)| *c == f.category) {
            Some((_, s)) => {
                s.0 += 1;
                s.1 += f.line_count;
            }
            None => categories.push((f.category.clone(), (1, f.line_count))),
        }
    }
    categories.sort_by_key(|c| std::cmp::Reverse(c.1 .0));
    let mut folders: Vec<(String, (usize, u64))> = Vec::new();
    for f in selected {
        let parts: Vec<&str> = f.rel_path.split('/').take(2).collect();
        let folder = if parts.len() > 1 {
            parts[..parts.len() - 1].join("/")
        } else {
            ".".to_string()
        };
        match folders.iter_mut().find(|(c, _)| *c == folder) {
            Some((_, s)) => {
                s.0 += 1;
                s.1 += f.line_count;
            }
            None => folders.push((folder, (1, f.line_count))),
        }
    }
    folders.sort_by(|a, b| b.1 .0.cmp(&a.1 .0).then_with(|| a.0.cmp(&b.0)));
    let mut reading: Vec<String> = Vec::new();
    let add = |path: &str, reading: &mut Vec<String>| {
        if !reading.iter().any(|p| p == path) {
            reading.push(path.to_string());
        }
    };
    let entries = ["main.py", "app.py", "index.ts", "index.js", "Main.kt"];
    for f in all.iter().filter(|f| entries.contains(&name(f).as_str())) {
        reading.push(f.rel_path.clone());
    }
    let configs = [
        "package.json",
        "tsconfig.json",
        "settings.py",
        "application.yaml",
    ];
    for f in all.iter().filter(|f| configs.contains(&name(f).as_str())) {
        add(&f.rel_path, &mut reading);
    }
    let key_dirs = ["src", "lib", "app", "core", "models", "services"];
    for f in all {
        let first = f.rel_path.split('/').next().unwrap_or_default();
        if key_dirs.contains(&first) {
            add(&f.rel_path, &mut reading);
        }
    }
    let descriptions = &crate::policy::policy()["categoryDescriptions"];
    let rule = "=".repeat(60);
    let dash = "-".repeat(40);
    let mut lines: Vec<String> = vec![
        rule.clone(),
        format!(
            "PROJECT OVERVIEW: {}",
            root.file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default()
        ),
        rule.clone(),
        format!("Generated: {}", local_isoformat()),
        format!("Manifest: {manifest_name}"),
        String::new(),
        "📊 PROJECT STATISTICS".into(),
        dash.clone(),
        format!("  Total files in project: {}", all.len()),
        format!("  Files exported: {}", selected.len()),
        format!("  Selection mode: {selection_mode}"),
        String::new(),
    ];
    if !frameworks.is_empty() {
        lines.push("🚀 DETECTED FRAMEWORKS".into());
        lines.push(dash.clone());
        lines.extend(frameworks.iter().map(|fw| format!("  • {fw}")));
        lines.push(String::new());
    }
    if !dep_files.is_empty() {
        lines.push("📦 DEPENDENCY FILES".into());
        lines.push(dash.clone());
        lines.extend(dep_files.iter().take(10).map(|d| format!("  • {d}")));
        lines.push(String::new());
    }
    lines.push("📁 FILES BY CATEGORY".into());
    lines.push(dash.clone());
    for (cat, (files, count)) in &categories {
        let desc = descriptions[cat.as_str()].as_str().unwrap_or(cat);
        lines.push(format!(
            "  {cat:<15} {files:>4} files  {count:>7} lines  | {desc}"
        ));
    }
    lines.push(String::new());
    lines.push("📂 TOP FOLDERS".into());
    lines.push(dash.clone());
    for (folder, (files, count)) in folders.iter().take(10) {
        lines.push(format!("  {folder:<20} {files:>4} files  {count:>7} lines"));
    }
    lines.push(String::new());
    if !reading.is_empty() {
        lines.push("📖 SUGGESTED READING ORDER".into());
        lines.push(dash);
        for (i, path) in reading.iter().take(20).enumerate() {
            lines.push(format!("  {:>3}. {path}", i + 1));
        }
        if reading.len() > 20 {
            lines.push(format!("  ... and {} more", reading.len() - 20));
        }
        lines.push(String::new());
    }
    lines.push(rule.clone());
    lines.push("END OF PROJECT OVERVIEW".into());
    lines.push(rule);
    let path = output_dir.join("PROJECT_OVERVIEW.txt");
    std::fs::write(&path, lines.join("\n"))?;
    Ok(path)
}
