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

/// Scan and select as `run_exporter` does, up to the point where an export would be written.
pub fn catalog(args: &ExportArgs) -> Result<Option<Value>, String> {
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
    let mut sorted_meta: Vec<(String, Value)> = meta.into_iter().collect();
    sorted_meta.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(Some(json!({
        "files": all_files.iter().map(file_json).collect::<Vec<_>>(),
        "selected": kept.iter().map(|f| f.rel_path.clone()).collect::<Vec<_>>(),
        "selection": Value::Object(sorted_meta.into_iter().collect()),
        "skipped": skipped,
    })))
}

pub fn run(argv: &[String]) -> ExitCode {
    let args = match parse(argv) {
        Ok(args) => args,
        Err(message) => {
            eprintln!("usage: baic [options] [project_root]\nbaic: error: {message}");
            return ExitCode::from(2);
        }
    };
    if args.tree || args.graph {
        return quick_artifacts(&args);
    }
    if args.debug_catalog.is_none() {
        eprintln!("baic: exports are not available in this build yet; use the Python baic 1.x");
        return ExitCode::from(2);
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
