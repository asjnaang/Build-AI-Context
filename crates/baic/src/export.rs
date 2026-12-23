//! The export command line, parsed like the Python CLI's argparse setup. Item 3 implements scan and
//! selection behind the hidden `--debug-catalog json`; writing exports arrives in item 5.

use baic_core::paths::{expanduser, resolve};
use baic_core::scan::{self, ReadMode, ScanOptions, SourceFile};
use baic_core::select;
use serde_json::{json, Map, Value};
use std::path::PathBuf;
use std::process::ExitCode;

#[derive(Debug, Default)]
pub struct ExportArgs {
    pub project_root: String,
    pub non_interactive: bool,
    pub select_all: bool,
    pub categories: Vec<String>,
    pub paths: Vec<String>,
    pub keywords: Vec<String>,
    pub exclude_paths: Vec<String>,
    pub exclude_formats: Vec<String>,
    pub force_ignored: bool,
    pub force_include_formats: Vec<String>,
    pub include_secret_files: bool,
    pub transport: String,
    pub debug_catalog: Option<String>,
    pub tree: bool,
    pub graph: bool,
    pub output_format: String,
    pub output_dir: Option<String>,
    pub redact: bool,
    pub max_file_lines: i64,
    pub force_bundle: bool,
    pub binary_policy: String,
    pub split: bool,
    pub task: Option<String>,
    pub project_overview: bool,
    pub restore: Option<String>,
    pub restore_output: Option<String>,
    pub restore_force: bool,
}

#[derive(Clone, Copy)]
enum Kind {
    Flag,
    Value,
    List,
}

/// Every long option of the Python CLI, so abbreviations resolve exactly as argparse resolves them.
const OPTIONS: &[(&str, Kind)] = &[
    ("--restore", Kind::Value),
    ("--restore-output", Kind::Value),
    ("--restore-force", Kind::Flag),
    ("--max-file-lines", Kind::Value),
    ("--force-ignored", Kind::Flag),
    ("--force-include-formats", Kind::List),
    ("--force-bundle", Kind::Flag),
    ("--transport", Kind::Value),
    ("--split", Kind::Flag),
    ("--binary-policy", Kind::Value),
    ("--output-dir", Kind::Value),
    ("--non-interactive", Kind::Flag),
    ("--all", Kind::Flag),
    ("--categories", Kind::List),
    ("--paths", Kind::List),
    ("--keywords", Kind::List),
    ("--exclude-paths", Kind::List),
    ("--exclude-formats", Kind::List),
    ("--task", Kind::Value),
    ("--task-clipboard", Kind::Flag),
    ("--tc", Kind::Flag),
    ("--include-secret-files", Kind::Flag),
    ("--fancy-ui", Kind::Flag),
    ("--project-overview", Kind::Flag),
    ("--tree", Kind::Flag),
    ("--graph", Kind::Flag),
    ("--format", Kind::Value),
    ("--redact", Kind::Flag),
    ("--debug-catalog", Kind::Value),
    ("--update-headers", Kind::Flag),
    ("--version", Kind::Flag),
    ("--help", Kind::Flag),
];

fn lookup(option: &str) -> Result<(&'static str, Kind), String> {
    if let Some(&(name, kind)) = OPTIONS.iter().find(|(name, _)| *name == option) {
        return Ok((name, kind));
    }
    let candidates: Vec<&(&str, Kind)> = OPTIONS
        .iter()
        .filter(|(name, _)| name.starts_with(option))
        .collect();
    match candidates.as_slice() {
        [(name, kind)] => Ok((name, *kind)),
        [] => Err(format!("unrecognized arguments: {option}")),
        many => Err(format!(
            "ambiguous option: {option} could match {}",
            many.iter().map(|(n, _)| *n).collect::<Vec<_>>().join(", ")
        )),
    }
}

fn is_option(arg: &str) -> bool {
    arg.starts_with('-') && arg.len() > 1 && arg.parse::<f64>().is_err()
}

pub fn parse(argv: &[String]) -> Result<ExportArgs, String> {
    let mut args = ExportArgs {
        project_root: ".".to_string(),
        transport: "tar-gz".to_string(),
        output_format: "txt".to_string(),
        max_file_lines: 3000,
        binary_policy: "include".to_string(),
        ..Default::default()
    };
    let mut positional: Vec<String> = Vec::new();
    let mut i = 0;
    while i < argv.len() {
        let arg = &argv[i];
        i += 1;
        if arg == "--" {
            positional.extend(argv[i..].iter().cloned());
            break;
        }
        if !is_option(arg) {
            positional.push(arg.clone());
            continue;
        }
        let (option, inline) = match arg.split_once('=') {
            Some((o, v)) if o.starts_with("--") => (o, Some(v.to_string())),
            _ => (arg.as_str(), None),
        };
        let (name, kind) = lookup(option)?;
        let mut values: Vec<String> = Vec::new();
        match kind {
            Kind::Flag => {
                if inline.is_some() {
                    return Err(format!("argument {name}: ignored explicit argument"));
                }
            }
            Kind::Value => match inline {
                Some(v) => values.push(v),
                None if i < argv.len() && !is_option(&argv[i]) => {
                    values.push(argv[i].clone());
                    i += 1;
                }
                None => return Err(format!("argument {name}: expected one argument")),
            },
            Kind::List => {
                if let Some(v) = inline {
                    values.push(v);
                } else {
                    while i < argv.len() && !is_option(&argv[i]) && argv[i] != "--" {
                        values.push(argv[i].clone());
                        i += 1;
                    }
                }
            }
        }
        let one = || values.first().cloned().unwrap_or_default();
        match name {
            "--non-interactive" => args.non_interactive = true,
            "--all" => {
                args.select_all = true;
                args.non_interactive = true;
            }
            "--categories" => args.categories = values,
            "--paths" => args.paths = values,
            "--keywords" => args.keywords = values,
            "--exclude-paths" => args.exclude_paths = values,
            "--exclude-formats" => args.exclude_formats = values,
            "--force-ignored" => args.force_ignored = true,
            "--force-include-formats" => args.force_include_formats = values,
            "--include-secret-files" => args.include_secret_files = true,
            "--restore" => args.restore = Some(one()),
            "--restore-output" => args.restore_output = Some(one()),
            "--restore-force" => args.restore_force = true,
            "--redact" => args.redact = true,
            "--force-bundle" => args.force_bundle = true,
            "--split" => args.split = true,
            "--project-overview" => args.project_overview = true,
            "--task" => args.task = Some(one()),
            "--max-file-lines" => {
                let value = one();
                args.max_file_lines = value.trim().parse().map_err(|_| {
                    format!("argument --max-file-lines: invalid int value: '{value}'")
                })?;
            }
            "--binary-policy" => {
                let value = one();
                if !["include", "skip", "compressed-only"].contains(&value.as_str()) {
                    return Err(format!(
                        "argument --binary-policy: invalid choice: '{value}' (choose from 'include', 'skip', 'compressed-only')"
                    ));
                }
                args.binary_policy = value;
            }
            "--tree" => args.tree = true,
            "--graph" => args.graph = true,
            "--output-dir" => args.output_dir = Some(one()),
            "--format" => {
                let value = one();
                if value != "txt" && value != "json" {
                    return Err(format!(
                        "argument --format: invalid choice: '{value}' (choose from 'txt', 'json')"
                    ));
                }
                args.output_format = value;
            }
            "--transport" => {
                let value = one();
                if value != "tar-gz" && value != "text" {
                    return Err(format!(
                        "argument --transport: invalid choice: '{value}' (choose from 'tar-gz', 'text')"
                    ));
                }
                args.transport = value;
            }
            "--debug-catalog" => {
                let value = one();
                if value != "json" {
                    return Err(format!(
                        "argument --debug-catalog: invalid choice: '{value}' (choose from 'json')"
                    ));
                }
                args.debug_catalog = Some(value);
            }
            // Accepted now, implemented by later items.
            _ => {}
        }
    }
    match positional.as_slice() {
        [] => {}
        [root] => args.project_root = root.clone(),
        [_, extra @ ..] => return Err(format!("unrecognized arguments: {}", extra.join(" "))),
    }
    Ok(args)
}

fn file_json(file: &SourceFile) -> Value {
    json!({
        "category": file.category,
        "encoding": file.encoding,
        "line_count": file.line_count,
        "mode": file.mode,
        "path": file.rel_path,
        "sha256": file.sha256,
        "size_bytes": file.size_bytes,
    })
}

/// The scan and selection result `run_exporter` builds before writing.
pub struct Selected {
    pub root: PathBuf,
    pub all_files: Vec<SourceFile>,
    pub skipped: baic_core::scan::Skipped,
    pub kept: Vec<SourceFile>,
    /// `selection_metadata` in the Python key order.
    pub meta: Map<String, Value>,
}

/// Scan and select as `run_exporter` does, up to the point where an export would be written.
pub fn catalog(args: &ExportArgs) -> Result<Option<Value>, String> {
    let Some(selected) = select_for_export(args)? else {
        return Ok(None);
    };
    let mut sorted_meta: Vec<(String, Value)> = selected.meta.into_iter().collect();
    sorted_meta.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(Some(json!({
        "files": selected.all_files.iter().map(file_json).collect::<Vec<_>>(),
        "selected": selected.kept.iter().map(|f| f.rel_path.clone()).collect::<Vec<_>>(),
        "selection": Value::Object(sorted_meta.into_iter().collect()),
        "skipped": selected.skipped,
    })))
}

pub fn select_for_export(args: &ExportArgs) -> Result<Option<Selected>, String> {
    if args.transport == "tar-gz" && args.redact {
        return Err("--redact requires --transport text".to_string());
    }
    let root: PathBuf = resolve(&expanduser(&args.project_root));
    if !root.exists() {
        return Err(format!("Project root does not exist: {}", root.display()));
    }
    if !root.is_dir() {
        return Err(format!(
            "Project root is not a directory: {}",
            root.display()
        ));
    }
    if args.max_file_lines < 0 {
        return Err("--max-file-lines must be >= 0 (0 = unlimited)".to_string());
    }
    if !args.force_include_formats.is_empty() && args.transport != "tar-gz" {
        return Err("--force-include-formats requires --transport tar-gz".to_string());
    }
    let root = root.as_path();
    let (pruned, leftover) = select::split_walk_exclusions(&args.exclude_paths, root);
    let options = ScanOptions {
        skip_secret_files: !args.include_secret_files,
        force_ignored_paths: if args.force_ignored {
            select::expand_explicit_path_inputs(&args.paths, root)
        } else {
            Vec::new()
        },
        force_include_formats: args.force_include_formats.clone(),
        exclude_formats: args.exclude_formats.clone(),
        prune_paths: pruned.clone(),
    };
    let read_mode = if args.transport == "tar-gz" {
        ReadMode::Metadata
    } else {
        ReadMode::Full
    };
    let (all_files, skipped) = scan::scan(root, &options, read_mode).map_err(|e| e.to_string())?;
    if all_files.is_empty() || !args.non_interactive {
        return Ok(None);
    }
    let expanded_paths = select::expand_explicit_path_inputs(&args.paths, root);
    let mut meta = Map::new();
    let (selected, mut missing) = if args.select_all {
        meta.insert("selection_mode".into(), json!("all"));
        meta.insert("selected_categories".into(), json!([]));
        meta.insert(
            "selected_paths".into(),
            json!(select::normalize_selection_paths(&expanded_paths, root)),
        );
        meta.insert("name_filters".into(), json!([]));
        (all_files.clone(), Vec::new())
    } else if !args.keywords.is_empty() {
        let (matched, keywords) = select::filter_files_by_keywords(
            &all_files,
            &args.keywords,
            read_mode == ReadMode::Full,
        );
        if matched.is_empty() {
            return Ok(None);
        }
        meta.insert("selection_mode".into(), json!("keyword"));
        meta.insert("selected_categories".into(), json!([]));
        meta.insert(
            "selected_paths".into(),
            json!(matched
                .iter()
                .map(|f| f.rel_path.clone())
                .collect::<Vec<_>>()),
        );
        meta.insert("name_filters".into(), json!(keywords));
        (matched, Vec::new())
    } else {
        let mut inputs = args.paths.clone();
        if !args.paths.is_empty() {
            let parsed =
                select::parse_intelligent_input(&expanded_paths.join("\n"), &all_files, root);
            if !parsed.is_empty() {
                inputs = parsed;
            }
        }
        let (selected, categories, normalized, missing) =
            select::select_non_interactive(&all_files, &args.categories, &inputs, root)?;
        meta.insert("selection_mode".into(), json!("non_interactive"));
        meta.insert("selected_categories".into(), json!(categories));
        meta.insert("selected_paths".into(), json!(normalized));
        meta.insert("name_filters".into(), json!([]));
        (selected, missing)
    };
    // report_unmatched_paths: --paths entries that matched nothing, unless inside a pruned folder.
    if !args.paths.is_empty() {
        let (_, _, unmatched) = select::filter_files_by_paths(&all_files, root, &expanded_paths);
        for item in unmatched {
            let rel = select::normalize_selection_paths(std::slice::from_ref(&item), root);
            let inside_pruned = rel.first().is_some_and(|rel| {
                pruned
                    .iter()
                    .any(|p| rel == p || rel.starts_with(&format!("{p}/")))
            });
            if !inside_pruned && !missing.contains(&item) {
                missing.push(item);
            }
        }
    }
    meta.insert("missing_paths".into(), json!(missing));
    let (kept, excluded_paths, excluded_formats) =
        select::exclude_files(&selected, root, &leftover, &args.exclude_formats);
    meta.insert(
        "excluded_paths".into(),
        json!(select::merge_excluded_paths(&pruned, &excluded_paths)),
    );
    meta.insert("excluded_formats".into(), json!(excluded_formats));
    // Like the Python CLI, the catalog is printed before the "no files remain" check.
    Ok(Some(Selected {
        root: root.to_path_buf(),
        all_files,
        skipped,
        kept,
        meta,
    }))
}

pub fn run(argv: &[String]) -> ExitCode {
    let args = match parse(argv) {
        Ok(args) => args,
        Err(message) => {
            eprintln!("usage: baic [options] [project_root]\nbaic: error: {message}");
            return ExitCode::from(2);
        }
    };
    if let Some(source) = &args.restore {
        let output = args.restore_output.as_ref().map(std::path::PathBuf::from);
        return match baic_core::restore::restore_export(
            std::path::Path::new(source),
            output.as_deref(),
            args.restore_force,
        ) {
            Ok((destination, count)) => {
                println!(
                    "Restore complete: {count} file(s) written to {}",
                    destination.display()
                );
                ExitCode::SUCCESS
            }
            Err(message) => {
                eprintln!("usage: baic [options] [project_root]\nbaic: error: {message}");
                ExitCode::from(2)
            }
        };
    }
    if args.restore_output.is_some() || args.restore_force {
        eprintln!("usage: baic [options] [project_root]\nbaic: error: --restore-output and --restore-force require --restore");
        return ExitCode::from(2);
    }
    if args.tree || args.graph {
        return quick_artifacts(&args);
    }
    if args.debug_catalog.is_none() {
        return match run_export(&args) {
            Ok(code) => code,
            Err(message) => {
                eprintln!("Error: {message}");
                ExitCode::from(1)
            }
        };
    }
    match catalog(&args) {
        Ok(Some(value)) => {
            println!("{}", serde_json::to_string_pretty(&value).unwrap());
            ExitCode::SUCCESS
        }
        Ok(None) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("Error: {message}");
            ExitCode::from(1)
        }
    }
}

/// `run_quick_artifacts`: write `--tree` (and, from item 4b, `--graph`) after one scan.
fn quick_artifacts(args: &ExportArgs) -> ExitCode {
    use baic_core::{filetree, sizecap};
    let root = resolve(&expanduser(&args.project_root));
    if !root.exists() {
        eprintln!("Error: Project root does not exist: {}", root.display());
        return ExitCode::from(1);
    }
    if !root.is_dir() {
        eprintln!("Error: Project root is not a directory: {}", root.display());
        return ExitCode::from(1);
    }
    let result = (|| -> Result<bool, String> {
        let (pruned, _) = select::split_walk_exclusions(&args.exclude_paths, &root);
        let options = ScanOptions {
            skip_secret_files: true,
            prune_paths: pruned,
            ..Default::default()
        };
        let read_mode = if args.graph {
            ReadMode::Graph
        } else {
            ReadMode::Paths
        };
        let (files, _) = scan::scan(&root, &options, read_mode).map_err(|e| e.to_string())?;
        if files.is_empty() {
            println!("No supported files found.");
            return Ok(false);
        }
        println!(
            "Detected {} supported {}.",
            files.len(),
            if files.len() == 1 { "file" } else { "files" }
        );
        let timestamp = filetree::generate_timestamp();
        let folder = filetree::folder_name(&root);
        let output_root = match &args.output_dir {
            Some(dir) => {
                let dir = resolve(&expanduser(dir));
                std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
                dir
            }
            None => filetree::generated_files_dir(&root).map_err(|e| e.to_string())?,
        };
        if args.tree {
            let name = format!("{folder}_file_tree_{timestamp}.txt");
            let parts = filetree::generate_parts(&files, &root);
            let written =
                sizecap::write_parts(&output_root.join(name), &parts).map_err(|e| e.to_string())?;
            filetree::update_gitignore(&root).map_err(|e| e.to_string())?;
            for path in written {
                println!("Filetree created: {}", path.display());
            }
        }
        if args.graph {
            let json_format = args.output_format == "json";
            let ext = if json_format { "json" } else { "txt" };
            let name = format!("{folder}_code_graph_{timestamp}.{ext}");
            let parts = baic_core::graph::generate_parts(&files, &root, json_format);
            let written =
                sizecap::write_parts(&output_root.join(name), &parts).map_err(|e| e.to_string())?;
            filetree::update_gitignore(&root).map_err(|e| e.to_string())?;
            for path in written {
                println!("Code graph created: {}", path.display());
            }
        }
        Ok(true)
    })();
    match result {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(1),
        Err(message) => {
            eprintln!("Unexpected error: {message}");
            ExitCode::from(1)
        }
    }
}

fn is_timestamp(text: &str) -> bool {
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

/// `run_exporter` after selection: plan, chunk, pack and write the export.
fn run_export(args: &ExportArgs) -> Result<ExitCode, String> {
    use baic_core::{chunking, filetree, writer};
    if !args.non_interactive {
        return Err(
            "the interactive wizard is not available in this build yet; pass --all or --paths"
                .into(),
        );
    }
    let Some(selected) = select_for_export(args)? else {
        return Ok(ExitCode::SUCCESS);
    };
    let Selected {
        root,
        all_files,
        skipped,
        kept,
        meta,
        ..
    } = selected;
    if kept.is_empty() {
        println!("No files remain after applying exclusions. Nothing was exported.");
        return Ok(ExitCode::SUCCESS);
    }
    let max_file_lines = args.max_file_lines as usize;
    let mut force_events = Vec::new();
    let mut selected_files = kept;
    if args.force_bundle && args.transport == "text" {
        let (files, events) = chunking::force_bundle_json_files(selected_files, max_file_lines);
        selected_files = files;
        force_events = events;
    }
    let (transport_files, omitted) =
        writer::build_export_plan(&selected_files, &args.transport, &args.binary_policy);
    let to_values = |items: Vec<Map<String, Value>>| -> Vec<Value> {
        items.into_iter().map(Value::Object).collect()
    };
    let (bundles, warnings, skipped_during) = if args.transport == "tar-gz" {
        let warnings: Vec<Value> = transport_files
            .iter()
            .filter(|f| max_file_lines > 0 && f.line_count as usize >= max_file_lines)
            .map(|f| {
                json!({"path": f.rel_path, "reason": "large_file_warning", "line_count": f.line_count, "threshold": max_file_lines})
            })
            .collect();
        (Vec::new(), warnings, Vec::new())
    } else {
        let effective = if args.force_bundle { 0 } else { max_file_lines };
        let (chunks, items) = chunking::split_into_chunks(
            &transport_files,
            chunking::BUNDLE_MAX_LINES,
            args.redact,
            effective,
        );
        let (warn, other): (Vec<_>, Vec<_>) = items
            .into_iter()
            .partition(|i| i.get("reason") == Some(&json!("large_file_warning")));
        let mut warnings = to_values(warn);
        warnings.extend(to_values(force_events));
        let (bundles, pack_skipped) =
            chunking::pack_chunks(chunks, chunking::BUNDLE_MAX_LINES, args.redact);
        let mut skipped_during = to_values(other);
        skipped_during.extend(to_values(pack_skipped));
        (bundles, warnings, skipped_during)
    };
    let folder = filetree::folder_name(&root);
    let output_dir = match &args.output_dir {
        Some(dir) => resolve(&expanduser(dir)),
        None => {
            let prefix = baic_core::policy::policy()["defaultOutputDir"]
                .as_str()
                .unwrap_or("exported_sources")
                .to_string();
            filetree::generated_files_dir(&root)
                .map_err(|e| e.to_string())?
                .join(format!(
                    "{prefix}_{folder}_{}",
                    filetree::generate_timestamp()
                ))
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
    std::fs::create_dir_all(&output_dir).map_err(|e| e.to_string())?;
    let filetree_content = filetree::generate_parts_unsplit(&all_files, &root);
    let filetree_name = format!("{folder}_file_tree_{timestamp}.txt");
    filetree::update_gitignore(&root).map_err(|e| e.to_string())?;
    let ctx = writer::ExportContext {
        root: &root,
        selected: &selected_files,
        transported: &transport_files,
        output_dir: &output_dir,
        max_lines: chunking::BUNDLE_MAX_LINES,
        max_file_lines: args.max_file_lines,
        skipped_counts: &skipped,
        selection: &meta,
        skip_secret_files: !args.include_secret_files,
        skipped_during_pack: &skipped_during,
        warnings: &warnings,
        filetree_name: &filetree_name,
        filetree_content: &filetree_content,
        timestamp: &timestamp,
        task: args.task.as_deref(),
        transport: &args.transport,
        binary_policy: &args.binary_policy,
        omitted: &omitted,
    };
    let manifest_path = if args.transport == "tar-gz" {
        let (path, auto_parts) = writer::write_targz_export_inner(&ctx, args.split)?;
        if let Some(parts) = auto_parts {
            println!(
                "The payload was over {} bytes, so it was written as {parts} parts, as with --split.",
                group_thousands(baic_core::sizecap::MAX_OUTPUT_BYTES)
            );
        }
        path
    } else {
        writer::write_text_export(&ctx, &bundles, args.redact).map_err(|e| e.to_string())?
    };
    if args.project_overview {
        let mode = meta
            .get("selection_mode")
            .and_then(Value::as_str)
            .unwrap_or("unknown");
        let manifest_name = manifest_path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        writer::write_project_overview(
            &root,
            &all_files,
            &selected_files,
            &output_dir,
            mode,
            &manifest_name,
        )
        .map_err(|e| e.to_string())?;
    }
    println!("Export complete.");
    println!("Output directory : {}", output_dir.display());
    println!("Manifest         : {}", manifest_path.display());
    Ok(ExitCode::SUCCESS)
}

fn group_thousands(value: usize) -> String {
    let digits = value.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}
