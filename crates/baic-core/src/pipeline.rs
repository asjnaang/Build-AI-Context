//! The export pipeline after selection, shared by the CLI and `baic serve`: JSON sampling, chunks and
//! bundles (text) or the tar-gz payloads, the filetree, the manifest and the prompt, and the project
//! overview. It reports its stages through a [`Reporter`], so the CLI can print them as Python does and
//! the server can send them as progress.

use crate::cancel::Cancel;
use crate::paths::{expanduser, resolve};
use crate::scan::{Skipped, SourceFile};
use crate::{chunking, filetree, sizecap, writer};
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};

/// `f"{n:,}"`.
pub fn thousands(value: impl Into<u128>) -> String {
    let digits = value.into().to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

pub fn plural<'a>(count: usize, one: &'a str, many: &'a str) -> &'a str {
    if count == 1 {
        one
    } else {
        many
    }
}

fn count(n: usize, one: &str, many: &str) -> String {
    format!("{} {}", thousands(n as u128), plural(n, one, many))
}

/// A `YYYYMMDDTHHMMSS` timestamp (optionally `Z` or `+HHMM`), as `extract_timestamp_from_dir_name` accepts it.
pub fn is_timestamp(text: &str) -> bool {
    let b = text.as_bytes();
    if b.len() < 15 || !b[..8].iter().all(u8::is_ascii_digit) || b[8] != b'T' {
        return false;
    }
    if !b[9..15].iter().all(u8::is_ascii_digit) {
        return false;
    }
    match &b[15..] {
        [] | [b'Z'] => true,
        [sign, rest @ ..] if (*sign == b'+' || *sign == b'-') && rest.len() == 4 => {
            rest.iter().all(u8::is_ascii_digit)
        }
        _ => false,
    }
}

/// Export settings: the CLI's options, or what a plugin sends.
#[derive(Debug, Clone)]
pub struct ExportOptions {
    pub transport: String,
    /// Write one file whatever its size; by default an output over `MAX_OUTPUT_BYTES` becomes parts.
    pub no_split: bool,
    pub redact: bool,
    pub max_file_lines: i64,
    pub force_bundle: bool,
    pub binary_policy: String,
    pub task: Option<String>,
    pub output_dir: Option<String>,
    pub project_overview: bool,
    pub include_secret_files: bool,
    /// Ask the reporter which files over `max_file_lines` to include anyway (the interactive CLI).
    pub ask_oversized: bool,
    /// Keep the project's `.gitignore` rule for generated files current.
    pub update_gitignore: bool,
    pub cancel: Cancel,
}

/// Where the pipeline reports its stages; every method has a quiet default.
pub trait Reporter {
    fn begin(&mut self, _label: &str) {}
    fn complete(&mut self, _summary: &str) {}
    fn info(&mut self, _message: &str) {}
    /// Files over `max_file_lines` the user includes anyway (only asked with `ask_oversized`).
    fn oversized(
        &mut self,
        _files: &[SourceFile],
        _skipped: &[Value],
    ) -> Result<Vec<SourceFile>, String> {
        Ok(Vec::new())
    }
}

/// What an export wrote.
#[derive(Debug, Clone)]
pub struct ExportOutcome {
    /// The stamp in the export's file names.
    pub timestamp: String,
    pub output_dir: PathBuf,
    pub manifest_path: PathBuf,
    pub overview_path: Option<PathBuf>,
    pub prompt_path: PathBuf,
    /// `payload_count`, or the number of text bundles.
    pub packages: u64,
    pub files_exported: usize,
    pub warnings: Vec<Value>,
    pub skipped_during: Vec<Value>,
    /// Set when a single tar-gz payload went over `MAX_OUTPUT_BYTES` and was split.
    pub auto_split_parts: Option<usize>,
    /// A sentence for each file over the size limit.
    pub oversized: Vec<String>,
}

/// Write an export of `selected_files` (already filtered and excluded) as `run_exporter` does from the
/// "Sampling selected JSON files" stage to the project overview.
#[allow(clippy::too_many_arguments)]
pub fn write_export(
    root: PathBuf,
    all_files: &[SourceFile],
    skipped: &Skipped,
    selected_files: Vec<SourceFile>,
    meta: &Map<String, Value>,
    opts: &ExportOptions,
    reporter: &mut dyn Reporter,
) -> Result<ExportOutcome, String> {
    let mut created = None;
    write_export_into(
        root,
        all_files,
        skipped,
        selected_files,
        meta,
        opts,
        reporter,
        &mut created,
    )
    .inspect_err(|_| {
        // A canceled export leaves nothing behind, but never removes a folder that was already there.
        if let (true, Some(dir)) = (opts.cancel.is_canceled(), &created) {
            let _ = std::fs::remove_dir_all(dir);
        }
    })
}

fn size_limit(no_split: bool) -> usize {
    if no_split {
        sizecap::NO_LIMIT
    } else {
        sizecap::MAX_OUTPUT_BYTES
    }
}

/// Write the file tree of `files` into `dir`, in parts when it is over the output cap.
pub fn write_tree(
    files: &[SourceFile],
    root: &Path,
    dir: &Path,
    timestamp: &str,
    no_split: bool,
) -> std::io::Result<Vec<PathBuf>> {
    let name = format!("{}_file_tree_{timestamp}.txt", filetree::folder_name(root));
    sizecap::write_parts(
        &dir.join(name),
        &filetree::generate_parts(files, root, size_limit(no_split)),
    )
}

/// Write the code graph of `files` into `dir`, in parts when it is over the output cap.
pub fn write_graph(
    files: &[SourceFile],
    root: &Path,
    dir: &Path,
    json_format: bool,
    with_ids: bool,
    timestamp: &str,
    no_split: bool,
) -> std::io::Result<Vec<PathBuf>> {
    let ext = if json_format { "json" } else { "txt" };
    let name = format!(
        "{}_code_graph_{timestamp}.{ext}",
        filetree::folder_name(root)
    );
    let parts =
        crate::graph::generate_parts(files, root, json_format, with_ids, size_limit(no_split));
    sizecap::write_parts(&dir.join(name), &parts)
}

#[allow(clippy::too_many_arguments)]
fn write_export_into(
    root: PathBuf,
    all_files: &[SourceFile],
    skipped: &Skipped,
    selected_files: Vec<SourceFile>,
    meta: &Map<String, Value>,
    opts: &ExportOptions,
    reporter: &mut dyn Reporter,
    created: &mut Option<PathBuf>,
) -> Result<ExportOutcome, String> {
    opts.cancel.check()?;
    let task = opts.task.clone();
    let kept = selected_files;
    let max_file_lines = opts.max_file_lines as usize;
    let mut force_events = Vec::new();
    let mut selected_files = kept;
    if opts.force_bundle && opts.transport == "text" {
        reporter.begin("Sampling selected JSON files");
        let (files, events) = chunking::force_bundle_json_files(selected_files, max_file_lines);
        selected_files = files;
        force_events = events;
        reporter.complete(&format!(
            "{} selected {}",
            thousands(selected_files.len() as u128),
            plural(selected_files.len(), "file", "files")
        ));
    }
    let (transport_files, omitted) =
        writer::build_export_plan(&selected_files, &opts.transport, &opts.binary_policy);
    let to_values = |items: Vec<Map<String, Value>>| -> Vec<Value> {
        items.into_iter().map(Value::Object).collect()
    };
    let max_bytes = (!opts.no_split).then_some(sizecap::MAX_OUTPUT_BYTES);
    let text_limit = max_bytes.filter(|_| opts.transport == "text");
    let (filetree_content, filetree_parts) = filetree::for_text(all_files, &root, text_limit);
    let (bundles, warnings, skipped_during) = if opts.transport == "tar-gz" {
        let warnings: Vec<Value> = transport_files
            .iter()
            .filter(|f| max_file_lines > 0 && f.line_count as usize >= max_file_lines)
            .map(|f| {
                json!({"path": f.rel_path, "reason": "large_file_warning", "line_count": f.line_count, "threshold": max_file_lines})
            })
            .collect();
        (Vec::new(), warnings, Vec::new())
    } else {
        let effective = if opts.force_bundle { 0 } else { max_file_lines };
        reporter.begin("Preparing file chunks");
        let (chunks, items) = chunking::split_into_chunks(
            &transport_files,
            chunking::BUNDLE_MAX_LINES,
            opts.redact,
            effective,
            max_bytes,
        );
        reporter.complete(&format!(
            "{} chunks from {}",
            thousands(chunks.len() as u128),
            count(transport_files.len(), "file", "files")
        ));
        let mut chunks = chunks;
        let (warn, other): (Vec<_>, Vec<_>) = items
            .into_iter()
            .partition(|i| i.get("reason") == Some(&json!("large_file_warning")));
        let mut warnings = to_values(warn);
        warnings.extend(to_values(force_events));
        let mut other = to_values(other);
        if opts.ask_oversized {
            let forced = reporter.oversized(&selected_files, &other)?;
            if !forced.is_empty() {
                let forced_paths: Vec<String> = forced.iter().map(|f| f.rel_path.clone()).collect();
                reporter.begin("Preparing selected large files");
                let (forced_chunks, forced_items) = chunking::split_into_chunks(
                    &forced,
                    chunking::BUNDLE_MAX_LINES,
                    opts.redact,
                    0,
                    max_bytes,
                );
                reporter.complete(&format!(
                    "{} chunks",
                    thousands(forced_chunks.len() as u128)
                ));
                chunks.extend(forced_chunks);
                let (forced_warn, forced_skipped): (Vec<_>, Vec<_>) = forced_items
                    .into_iter()
                    .partition(|i| i.get("reason") == Some(&json!("large_file_warning")));
                warnings.extend(to_values(forced_warn));
                other.retain(|i| {
                    !i.get("path")
                        .and_then(Value::as_str)
                        .is_some_and(|p| forced_paths.iter().any(|f| f == p))
                });
                other.extend(to_values(forced_skipped));
            }
        }
        let chunk_count = chunks.len();
        reporter.begin("Packing file chunks");
        let (bundles, pack_skipped) = chunking::pack_chunks(
            chunks,
            chunking::BUNDLE_MAX_LINES,
            opts.redact,
            max_bytes,
            filetree::embedded_bytes(&filetree_content),
        );
        reporter.complete(&format!(
            "{} bundles from {} chunks",
            thousands(bundles.len() as u128),
            thousands(chunk_count as u128)
        ));
        let mut skipped_during = other;
        skipped_during.extend(to_values(pack_skipped));
        (bundles, warnings, skipped_during)
    };
    let folder = filetree::folder_name(&root);
    let output_dir = match &opts.output_dir {
        Some(dir) => resolve(&expanduser(dir)),
        None => {
            let prefix = crate::policy::policy()["defaultOutputDir"]
                .as_str()
                .unwrap_or("exported_sources")
                .to_string();
            let export = filetree::generated_files_dir(&root)
                .map_err(|e| e.to_string())?
                .join(format!(
                    "{prefix}_{folder}_{}",
                    filetree::generate_timestamp()
                ));
            if export.is_symlink() {
                return Err(format!(
                    "{} is a link. Remove it and try again.",
                    export.display()
                ));
            }
            export
        }
    };
    let dir_name = output_dir
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let last = dir_name.rsplit('_').next().unwrap_or_default().to_string();
    let timestamp = if is_timestamp(&last) {
        last
    } else {
        filetree::generate_timestamp()
    };
    opts.cancel.check()?;
    if let Some(parent) = output_dir.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    // Only a folder this call made itself is removed when the export is canceled.
    match std::fs::create_dir(&output_dir) {
        Ok(()) => *created = Some(output_dir.clone()),
        Err(_) if output_dir.is_dir() => {}
        Err(e) => return Err(e.to_string()),
    }
    reporter.begin("Writing filetree");
    reporter.complete(&count(all_files.len(), "path", "paths"));
    let filetree_name = format!("{folder}_file_tree_{timestamp}.txt");
    if opts.update_gitignore {
        filetree::update_gitignore(&root).map_err(|e| e.to_string())?;
    }
    let ctx = writer::ExportContext {
        root: &root,
        selected: &selected_files,
        transported: &transport_files,
        output_dir: &output_dir,
        max_lines: chunking::BUNDLE_MAX_LINES,
        max_file_lines: opts.max_file_lines,
        skipped_counts: skipped,
        selection: meta,
        skip_secret_files: !opts.include_secret_files,
        skipped_during_pack: &skipped_during,
        warnings: &warnings,
        filetree_name: &filetree_name,
        filetree_content: &filetree_content,
        filetree_parts: &filetree_parts,
        timestamp: &timestamp,
        task: task.as_deref(),
        transport: &opts.transport,
        binary_policy: &opts.binary_policy,
        cancel: &opts.cancel,
        omitted: &omitted,
    };
    reporter.begin("Writing export");
    let (manifest_path, auto_parts) = if opts.transport == "tar-gz" {
        writer::write_targz_export(&ctx, opts.no_split)?
    } else {
        (
            writer::write_text_export(&ctx, &bundles, opts.redact).map_err(|e| e.to_string())?,
            None,
        )
    };
    reporter.complete(&if opts.transport == "text" {
        format!(
            "{} · {} text {}",
            count(transport_files.len(), "file", "files"),
            thousands(bundles.len() as u128),
            plural(bundles.len(), "bundle", "bundles")
        )
    } else {
        count(transport_files.len(), "file", "files")
    });
    if let Some(parts) = auto_parts {
        reporter.info(&format!(
            "The payload was over {} bytes, so it was written as {parts} {}. Use --no-split for a single file.",
            thousands(crate::sizecap::MAX_OUTPUT_BYTES as u128),
            plural(parts, "part", "parts")
        ));
    }
    let mut overview_path = None;
    if opts.project_overview {
        reporter.begin("Writing project overview");
        let mode = meta
            .get("selection_mode")
            .and_then(Value::as_str)
            .unwrap_or("unknown");
        let manifest_name = manifest_path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        overview_path = Some(
            writer::write_project_overview(
                &root,
                all_files,
                &selected_files,
                &output_dir,
                mode,
                &manifest_name,
            )
            .map_err(|e| e.to_string())?,
        );
        reporter.complete("project summary");
    }
    let packages = std::fs::read_to_string(&manifest_path)
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .and_then(|m| m.get("payload_count").and_then(Value::as_u64))
        .unwrap_or(bundles.len() as u64);
    let mut written: Vec<PathBuf> = std::fs::read_dir(&output_dir)
        .map_err(|e| e.to_string())?
        .filter_map(|entry| entry.ok().map(|e| e.path()))
        .filter(|p| {
            p.file_name()
                .is_some_and(|n| n.to_string_lossy().contains(&timestamp))
        })
        .collect();
    written.sort();
    let oversized = writer::oversized_messages(&written, opts.no_split);
    Ok(ExportOutcome {
        timestamp,
        prompt_path: output_dir.join(writer::PROMPT_OUTPUT_NAME),
        output_dir,
        manifest_path,
        overview_path,
        packages,
        files_exported: selected_files.len(),
        warnings,
        skipped_during,
        auto_split_parts: auto_parts,
        oversized,
    })
}
