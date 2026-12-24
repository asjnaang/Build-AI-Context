//! Export writers: the transport plan, text bundles, the manifest, the agent prompt and the project
//! overview, as `planning.py` and `writing.py` write them.

use crate::chunking::{render_chunk_block, FileChunk};
use crate::pyjson;
use crate::scan::SourceFile;
use crate::text;
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;
use std::io::Write;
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
    /// A filetree too large for a text bundle, written beside the bundles instead of in one.
    pub filetree_parts: &'a [String],
    pub timestamp: &'a str,
    pub task: Option<&'a str>,
    pub transport: &'a str,
    pub binary_policy: &'a str,
    pub cancel: &'a crate::cancel::Cancel,
    pub omitted: &'a [Value],
}

fn folder_name(root: &Path) -> String {
    root.file_name()
        .map(|n| n.to_string_lossy().replace(' ', "_"))
        .unwrap_or_default()
}

const MANIFEST_SCHEMA_VERSION: u32 = 6;

/// The manifest fields every transport shares, in the Python key order.
pub fn base_manifest(ctx: &ExportContext, bundle_count: usize) -> Map<String, Value> {
    let mut m = Map::new();
    m.insert("tool".into(), json!("build-ai-context"));
    m.insert("schema_version".into(), json!(MANIFEST_SCHEMA_VERSION));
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

/// `write_parts_prompt`: explain a filetree or code graph written as parts. Nothing is written when none of
/// `groups` (a label and its files) was split.
pub fn write_parts_prompt(
    groups: &[(&str, Vec<PathBuf>)],
    output_dir: &Path,
    folder: &str,
    timestamp: &str,
    task: Option<&str>,
) -> std::io::Result<Option<PathBuf>> {
    if groups.iter().all(|(_, paths)| paths.len() < 2) {
        return Ok(None);
    }
    let listing: Vec<String> = groups
        .iter()
        .map(|(label, paths)| {
            let mut text = format!(
                "### {label} ({} {})\n",
                paths.len(),
                if paths.len() == 1 { "file" } else { "files" }
            );
            for (index, path) in paths.iter().enumerate() {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                text.push_str(&format!("\n{}. `{name}`", index + 1));
            }
            text
        })
        .collect();
    let mut content = crate::prompts::PARTS_PROMPT.replacen("[FILES]", &listing.join("\n\n"), 1);
    if let Some(task) = task {
        content = content.replacen(TASK_PLACEHOLDER, task, 1);
    }
    let target = output_dir.join(format!("{folder}_parts_prompt_{timestamp}.md"));
    write_atomic(&target, content)?;
    Ok(Some(target))
}

/// `_warn_oversized`: a sentence for each written file over the size limit (`--no-split` output, or a very
/// large manifest).
pub fn oversized_messages(paths: &[PathBuf], no_split: bool) -> Vec<String> {
    let hint = if no_split {
        " Leave out --no-split to get parts."
    } else {
        ""
    };
    paths
        .iter()
        .filter_map(|path| {
            let size = std::fs::metadata(path).ok()?.len();
            let name = path.file_name()?.to_string_lossy();
            (size > crate::sizecap::MAX_OUTPUT_BYTES as u64).then(|| {
                format!(
                    "{name} is {} bytes, over the 19.9 MB that many chats accept.{hint}",
                    crate::pipeline::thousands(size as u128)
                )
            })
        })
        .collect()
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
    write_atomic(
        ctx.output_dir.join(PROMPT_OUTPUT_NAME),
        prompt_content(ctx.transport, ctx.task),
    )?;
    let lookup: std::collections::HashMap<&str, &SourceFile> = ctx
        .transported
        .iter()
        .map(|f| (f.rel_path.as_str(), f))
        .collect();
    let mut bundle_records = Vec::new();
    if !ctx.filetree_parts.is_empty() {
        let paths = crate::sizecap::write_parts(
            &ctx.output_dir.join(ctx.filetree_name),
            ctx.filetree_parts,
        )?;
        let names: Vec<String> = paths
            .iter()
            .map(|p| crate::paths::name(&p.to_string_lossy()).to_string())
            .collect();
        manifest.insert("filetree_files".into(), json!(names));
    }
    for (index, bundle) in bundles.iter().enumerate() {
        ctx.cancel.check().map_err(std::io::Error::other)?;
        let index = index + 1;
        let name = format!("{folder}_bundle_{index:03}_{}.txt", ctx.timestamp);
        let mut text_out = String::new();
        let mut next_line = 1;
        let mut files = Vec::new();
        if index == 1 && !ctx.filetree_content.is_empty() {
            let block = crate::filetree::block(ctx.filetree_content);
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
        write_atomic(ctx.output_dir.join(&name), text_out)?;
        bundle_records.push(json!({"bundle": name, "files": files}));
    }
    manifest.insert("bundles".into(), Value::Array(bundle_records));
    let manifest_path = ctx
        .output_dir
        .join(format!("{folder}_manifest_{}.json", ctx.timestamp));
    write_atomic(&manifest_path, pyjson::manifest(&Value::Object(manifest)))?;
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
    write_atomic(&path, lines.join("\n"))?;
    Ok(path)
}

const GZIP_LEVEL: u32 = 1;
const SPLIT_GZIP_LEVEL: u32 = 4;

struct Physical {
    path: String,
    category: String,
    encoding: String,
    mode: u32,
    data: Vec<u8>,
    sha256: String,
}

/// tar-gz transport: one payload text file, or parts when it would pass `MAX_OUTPUT_BYTES` (unless
/// `no_split`), the prompt and the manifest. Also returns how many parts a split wrote.
pub fn write_targz_export(
    ctx: &ExportContext,
    no_split: bool,
) -> Result<(PathBuf, Option<usize>), String> {
    use crate::targz;
    let io = |e: std::io::Error| e.to_string();
    std::fs::create_dir_all(ctx.output_dir).map_err(io)?;
    let folder = folder_name(ctx.root);
    let mut manifest = base_manifest(ctx, 0);
    write_atomic(
        ctx.output_dir.join(PROMPT_OUTPUT_NAME),
        prompt_content(ctx.transport, ctx.task),
    )
    .map_err(io)?;
    let mut logical: Vec<&SourceFile> = ctx.transported.iter().collect();
    logical.sort_by(|a, b| a.rel_path.cmp(&b.rel_path));
    let bytes_of = |f: &SourceFile| -> Result<Vec<u8>, String> {
        ctx.cancel.check()?;
        match &f.bytes {
            Some(b) => Ok(b.clone()),
            None => {
                let data = std::fs::read(&f.abs_path).map_err(io)?;
                if data.len() as u64 != f.size_bytes || targz::sha256_hex(&data) != f.sha256 {
                    return Err(format!("Source changed during export: {}", f.rel_path));
                }
                Ok(data)
            }
        }
    };
    let mut split = false;
    let mut single_archive: Option<Vec<u8>> = None;
    {
        let mut members = Vec::new();
        for f in &logical {
            members.push((f.rel_path.clone(), f.mode, bytes_of(f)?));
        }
        let borrowed: Vec<(String, u32, &[u8])> = members
            .iter()
            .map(|(p, m, d)| (p.clone(), *m, d.as_slice()))
            .collect();
        let archive = targz::gzip(&targz::archive_tar(&borrowed), GZIP_LEVEL);
        let name = format!("{folder}_context_{}.tar.gz", ctx.timestamp);
        if !no_split
            && targz::payload_bytes(&name, &archive).0.len() > crate::sizecap::MAX_OUTPUT_BYTES
        {
            split = true;
        } else {
            single_archive = Some(archive);
        }
    }
    let mut physical: Vec<Physical> = Vec::new();
    let mut reassembly: Vec<Value> = Vec::new();
    let mut owner: std::collections::HashMap<String, String> = Default::default();
    let cap = crate::sizecap::MAX_OUTPUT_BYTES;
    for f in &logical {
        let data = bytes_of(f)?;
        let max_member = if split {
            (cap * 3 / 8)
                .saturating_sub((128 * 1024).min(cap / 8))
                .max(1)
        } else {
            usize::MAX
        };
        if data.len() <= max_member {
            physical.push(Physical {
                path: f.rel_path.clone(),
                category: f.category.clone(),
                encoding: f.encoding.clone(),
                mode: f.mode,
                sha256: f.sha256.clone(),
                data,
            });
            continue;
        }
        let count = data.len().div_ceil(max_member);
        let key = &targz::sha256_hex(f.rel_path.as_bytes())[..16];
        let mut members = Vec::new();
        for (index, part) in data.chunks(max_member).enumerate() {
            let path = format!(".baic-file-parts/{key}/{:06}-of-{count:06}.part", index + 1);
            owner.insert(path.clone(), f.rel_path.clone());
            members.push(path.clone());
            physical.push(Physical {
                path,
                category: f.category.clone(),
                encoding: "base64".to_string(),
                mode: f.mode,
                sha256: targz::sha256_hex(part),
                data: part.to_vec(),
            });
        }
        let mut record = Map::new();
        record.insert("path".into(), json!(f.rel_path));
        record.insert("size_bytes".into(), json!(f.size_bytes));
        record.insert("sha256".into(), json!(f.sha256));
        record.insert("mode".into(), json!(f.mode));
        record.insert("members".into(), json!(members));
        reassembly.push(Value::Object(record));
    }
    // Groups of physical members (indexes) and their archives.
    let (groups, archives): (Vec<Vec<usize>>, Vec<Vec<u8>>) = if split {
        let probe = format!("{folder}_context_part_001_of_999_{}.tar.gz", ctx.timestamp);
        let compressed: Vec<Vec<u8>> = physical
            .iter()
            .map(|p| {
                ctx.cancel.check()?;
                Ok(targz::gzip(
                    &targz::member_bytes(&p.path, p.mode, &p.data),
                    SPLIT_GZIP_LEVEL,
                ))
            })
            .collect::<Result<_, String>>()?;
        let end_blocks = targz::gzip(&[0u8; 1024], GZIP_LEVEL);
        let payload_size = |archive: usize| -> usize {
            let body = archive.div_ceil(3) * 4;
            let wrapped = body as i64 + (body as i64 - 1).div_euclid(76) + 1;
            let header = format!(
                "BAIC-ENCODED-CONTEXT-V1\narchive-name: {probe}\ncontent-format: tar+gzip\ntransport-encoding: base64\narchive-size-bytes: {archive}\narchive-sha256: {z}\nbase64-body-size-bytes: {body}\nbase64-body-sha256: {z}\n\n",
                z = "0".repeat(64)
            );
            header.len() + wrapped as usize
        };
        let (mut low, mut high) = (0usize, cap);
        while low < high {
            let middle = (low + high).div_ceil(2);
            if payload_size(middle) <= cap {
                low = middle;
            } else {
                high = middle - 1;
            }
        }
        let budget = low.saturating_sub(end_blocks.len()).max(1);
        let items: Vec<crate::packing::Item> = physical
            .iter()
            .zip(&compressed)
            .map(|(p, c)| crate::packing::Item {
                path: p.path.clone(),
                weight: c.len(),
            })
            .collect();
        let index_of: std::collections::HashMap<&str, usize> = physical
            .iter()
            .enumerate()
            .map(|(i, p)| (p.path.as_str(), i))
            .collect();
        let mut parts: Vec<(Vec<usize>, Vec<u8>)> = Vec::new();
        for group in crate::packing::pack(&items, budget) {
            let mut members: Vec<usize> = group.iter().map(|i| index_of[i.path.as_str()]).collect();
            members.sort_by(|a, b| physical[*a].path.cmp(&physical[*b].path));
            let mut archive: Vec<u8> = Vec::new();
            for &m in &members {
                archive.extend_from_slice(&compressed[m]);
            }
            archive.extend_from_slice(&end_blocks);
            if targz::payload_bytes(&probe, &archive).0.len() > cap {
                let first = &physical[members[0]].path;
                return Err(format!(
                    "File cannot fit in one {cap}-byte payload: {}",
                    owner.get(first).unwrap_or(first)
                ));
            }
            parts.push((members, archive));
        }
        parts.sort_by(|a, b| physical[a.0[0]].path.cmp(&physical[b.0[0]].path));
        parts.into_iter().unzip()
    } else {
        let members: Vec<(String, u32, &[u8])> = physical
            .iter()
            .map(|p| (p.path.clone(), p.mode, p.data.as_slice()))
            .collect();
        let archive = match single_archive.take() {
            Some(archive) => archive,
            None => targz::gzip(&targz::archive_tar(&members), GZIP_LEVEL),
        };
        (vec![(0..physical.len()).collect()], vec![archive])
    };
    let part_count = groups.len();
    let mut records = Vec::new();
    let mut part_of: std::collections::HashMap<usize, usize> = Default::default();
    for (index, (members, archive)) in groups.iter().zip(&archives).enumerate() {
        let part = index + 1;
        let suffix = if split {
            format!("_part_{part:03}_of_{part_count:03}")
        } else {
            String::new()
        };
        let archive_name = format!("{folder}_context{suffix}_{}.tar.gz", ctx.timestamp);
        let payload_name = format!("{folder}_payload{suffix}_{}.txt", ctx.timestamp);
        let (payload, body) = targz::payload_bytes(&archive_name, archive);
        if split && payload.len() > cap {
            return Err(format!(
                "Generated payload exceeds split limit: {payload_name}"
            ));
        }
        write_atomic(ctx.output_dir.join(&payload_name), &payload).map_err(io)?;
        for &m in members {
            part_of.insert(m, part);
        }
        let mut record = Map::new();
        record.insert("part".into(), json!(part));
        record.insert("part_count".into(), json!(part_count));
        record.insert("payload".into(), json!(payload_name));
        record.insert("payload_size_bytes".into(), json!(payload.len()));
        record.insert("payload_sha256".into(), json!(targz::sha256_hex(&payload)));
        record.insert("base64_body_size_bytes".into(), json!(body.len()));
        record.insert("base64_body_sha256".into(), json!(targz::sha256_hex(&body)));
        record.insert("archive_name".into(), json!(archive_name));
        record.insert("archive_size_bytes".into(), json!(archive.len()));
        record.insert("archive_sha256".into(), json!(targz::sha256_hex(archive)));
        records.push(Value::Object(record));
    }
    let entries: Vec<Value> = physical
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let mut entry = Map::new();
            entry.insert("path".into(), json!(p.path));
            entry.insert("category".into(), json!(p.category));
            entry.insert("size_bytes".into(), json!(p.data.len()));
            entry.insert("sha256".into(), json!(p.sha256));
            // Fields at their default (text content, mode 0644, the only payload) are left out.
            if p.encoding != "text" {
                entry.insert("content_kind".into(), json!("binary"));
            }
            if p.mode != 0o644 {
                entry.insert("mode".into(), json!(p.mode));
            }
            if split {
                entry.insert("payload_part".into(), json!(part_of[&i]));
            }
            Value::Object(entry)
        })
        .collect();
    let mut transport = Map::new();
    transport.insert("format".into(), json!("tar+gzip+base64"));
    transport.insert("split".into(), json!(split));
    transport.insert("payload_count".into(), json!(part_count));
    transport.insert("payloads".into(), Value::Array(records.clone()));
    transport.insert("deterministic".into(), json!(true));
    transport.insert("reassembly".into(), Value::Array(reassembly.clone()));
    if split {
        transport.insert(
            "auto_split".into(),
            json!({"reason": "single payload over the output cap", "max_output_bytes": crate::sizecap::MAX_OUTPUT_BYTES}),
        );
    }
    if !split {
        if let Value::Object(first) = &records[0] {
            for (key, value) in first {
                if !["part", "part_count"].contains(&key.as_str()) {
                    transport.insert(key.clone(), value.clone());
                }
            }
        }
    }
    if let Some(Value::Object(summary)) = manifest.get_mut("summary") {
        summary.insert("transported_file_count".into(), json!(entries.len()));
        summary.insert(
            "transported_total_bytes".into(),
            json!(physical.iter().map(|p| p.data.len()).sum::<usize>()),
        );
    }
    manifest.insert("transport".into(), Value::Object(transport));
    manifest.insert("archive_entries".into(), Value::Array(entries));
    manifest.insert("payload_count".into(), json!(part_count));
    manifest.insert("bundle_count".into(), json!(0));
    manifest.insert("bundles".into(), json!([]));
    let path = ctx
        .output_dir
        .join(format!("{folder}_manifest_{}.json", ctx.timestamp));
    write_atomic(&path, pyjson::manifest(&Value::Object(manifest)) + "\n").map_err(io)?;
    Ok((path, split.then_some(part_count)))
}

/// A new `.partial` sibling of `path`. It must not exist yet, so a file or link already there is never
/// written through.
fn create_partial(path: &Path) -> std::io::Result<(PathBuf, std::fs::File)> {
    let mut attempt = 0u32;
    loop {
        let mut name = path.as_os_str().to_owned();
        name.push(format!(".{}-{attempt}.partial", std::process::id()));
        let partial = PathBuf::from(name);
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&partial)
        {
            Ok(file) => return Ok((partial, file)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && attempt < 1000 => {
                attempt += 1
            }
            Err(e) => return Err(e),
        }
    }
}

/// Write through a `.partial` sibling and rename it into place, so an export killed part way leaves no file
/// that looks complete. The manifest is written last, so a folder without one is an unfinished export.
pub fn write_atomic(path: impl AsRef<Path>, data: impl AsRef<[u8]>) -> std::io::Result<()> {
    let path = path.as_ref();
    let (partial, mut file) = create_partial(path)?;
    let written = file.write_all(data.as_ref());
    drop(file);
    written
        .and_then(|()| std::fs::rename(&partial, path))
        .inspect_err(|_| {
            let _ = std::fs::remove_file(&partial);
        })
}

#[cfg(test)]
mod atomic_tests {
    #[test]
    fn write_atomic_leaves_only_the_target() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("out.txt");
        super::write_atomic(&target, b"one").unwrap();
        super::write_atomic(&target, b"two").unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), b"two");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn write_atomic_keeps_a_file_that_has_the_partial_name() {
        let dir = tempfile::tempdir().unwrap();
        let taken = dir
            .path()
            .join(format!("out.txt.{}-0.partial", std::process::id()));
        std::fs::write(&taken, b"mine").unwrap();
        super::write_atomic(dir.path().join("out.txt"), b"new").unwrap();
        assert_eq!(std::fs::read(&taken).unwrap(), b"mine");
    }
}
