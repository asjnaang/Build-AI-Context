//! The export command line, parsed like the Python CLI's argparse setup. Item 3 implements scan and
//! selection behind the hidden `--debug-catalog json`; writing exports arrives in item 5.

use crate::console;
use crate::wizard;
use baic_core::changed;
use baic_core::paths::{expanduser, resolve};
use baic_core::pipeline;
use baic_core::scan::{self, ReadMode, ScanOptions, SourceFile};
use baic_core::select;
use baic_core::text::is_py_space;
use baic_core::writer;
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
    /// The branch to compare with, empty for the main branch.
    pub changed: Option<String>,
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
    pub no_split: bool,
    pub no_ids: bool,
    pub task: Option<String>,
    pub project_overview: bool,
    pub restore: Option<String>,
    pub restore_output: Option<String>,
    pub restore_force: bool,
    pub help: bool,
    pub version: bool,
    pub task_clipboard: bool,
    pub update_headers: bool,
    pub fancy_ui: bool,
}

#[derive(Clone, Copy)]
enum Kind {
    Flag,
    Value,
    /// `nargs="?"`: the value is optional (`--restore`, const ".").
    OptValue,
    List,
}

/// Every long option of the Python CLI, so abbreviations resolve exactly as argparse resolves them.
const OPTIONS: &[(&str, Kind)] = &[
    ("--restore", Kind::OptValue),
    ("--restore-output", Kind::Value),
    ("--restore-force", Kind::Flag),
    ("--max-file-lines", Kind::Value),
    ("--force-ignored", Kind::Flag),
    ("--force-include-formats", Kind::List),
    ("--force-bundle", Kind::Flag),
    ("--transport", Kind::Value),
    ("--split", Kind::Flag),
    ("--no-split", Kind::Flag),
    ("--no-ids", Kind::Flag),
    ("--binary-policy", Kind::Value),
    ("--output-dir", Kind::Value),
    ("--non-interactive", Kind::Flag),
    ("--all", Kind::Flag),
    ("--categories", Kind::List),
    ("--paths", Kind::List),
    ("--changed", Kind::OptValue),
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
    if option == "-h" {
        return Ok(("--help", Kind::Flag));
    }
    if !option.starts_with("--") {
        return Err(format!("unrecognized arguments: {option}"));
    }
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

/// `SplitListAction`: values separated by spaces, commas or both. A keyword keeps the spaces it is quoted with,
/// and `\\,` in it is a comma.
fn split_list(name: &str, values: &[String]) -> Result<Vec<String>, String> {
    let separates = |c: char| c == ',' || name != "--keywords" && (c == ';' || is_py_space(c));
    let found: Vec<String> = values
        .iter()
        .flat_map(|value| {
            let value = value.replace("\\,", "\0");
            let parts = value.split(separates).map(|p| p.replace('\0', ","));
            parts.collect::<Vec<_>>()
        })
        .map(|part| part.trim_matches(is_py_space).to_string())
        .filter(|part| !part.is_empty())
        .collect();
    if found.is_empty() && !values.is_empty() {
        return Err(format!("argument {name}: no value given"));
    }
    Ok(found)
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
            Kind::OptValue => match inline {
                Some(v) => values.push(v),
                None if i < argv.len() && !is_option(&argv[i]) => {
                    values.push(argv[i].clone());
                    i += 1;
                }
                None if name == "--changed" => values.push(String::new()),
                None => values.push(".".to_string()),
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
            "--categories" => args.categories = split_list(name, &values)?,
            // Naming paths is already the selection, so nothing is asked.
            "--paths" => {
                args.non_interactive |= !values.is_empty();
                args.paths = values;
            }
            "--changed" => args.changed = Some(one()),
            "--keywords" => args.keywords = split_list(name, &values)?,
            "--exclude-paths" => args.exclude_paths = values,
            "--exclude-formats" => args.exclude_formats = values,
            "--force-ignored" => args.force_ignored = true,
            "--force-include-formats" => args.force_include_formats = split_list(name, &values)?,
            "--include-secret-files" => args.include_secret_files = true,
            "--restore" => args.restore = Some(one()),
            "--restore-output" => args.restore_output = Some(one()),
            "--restore-force" => args.restore_force = true,
            "--redact" => args.redact = true,
            "--force-bundle" => args.force_bundle = true,
            // Accepted for scripts written before splitting became the default.
            "--split" => {
                if args.no_split {
                    return Err("argument --split: not allowed with argument --no-split".into());
                }
                args.split = true;
            }
            "--no-ids" => args.no_ids = true,
            "--no-split" => {
                if args.split {
                    return Err("argument --no-split: not allowed with argument --split".into());
                }
                args.no_split = true;
            }
            "--project-overview" => args.project_overview = true,
            "--task" => {
                if args.task_clipboard {
                    return Err(
                        "argument --task: not allowed with argument --task-clipboard/--tc".into(),
                    );
                }
                args.task = Some(one());
            }
            "--task-clipboard" | "--tc" => {
                if args.task.is_some() {
                    return Err(
                        "argument --task-clipboard/--tc: not allowed with argument --task".into(),
                    );
                }
                args.task_clipboard = true;
            }
            "--help" => {
                args.help = true;
                return Ok(args);
            }
            "--version" => {
                args.version = true;
                return Ok(args);
            }
            "--update-headers" => args.update_headers = true,
            "--fancy-ui" => args.fancy_ui = true,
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
    /// Set with `--changed`.
    pub changes: Option<changed::Changes>,
}

/// Why `run_exporter` stopped: an `Error: ...` line on stderr (exit 1), or Python's catch-all
/// `Unexpected error: ...` on stdout (exit 1).
pub enum Fail {
    Stderr(String),
    Unexpected(String),
}

impl From<String> for Fail {
    fn from(message: String) -> Fail {
        Fail::Unexpected(message)
    }
}

impl From<console::MarkupError> for Fail {
    fn from(error: console::MarkupError) -> Fail {
        Fail::Unexpected(error.0)
    }
}

fn sort_keys(value: Value) -> Value {
    match value {
        Value::Object(map) => {
            let mut items: Vec<(String, Value)> = map.into_iter().collect();
            items.sort_by(|a, b| a.0.cmp(&b.0));
            Value::Object(items.into_iter().map(|(k, v)| (k, sort_keys(v))).collect())
        }
        Value::Array(list) => Value::Array(list.into_iter().map(sort_keys).collect()),
        other => other,
    }
}

/// `debug_catalog_json`: `json.dumps(..., indent=1, sort_keys=True)`.
pub fn catalog_json(selected: &Selected) -> String {
    let value = json!({
        "files": selected.all_files.iter().map(file_json).collect::<Vec<_>>(),
        "selected": selected.kept.iter().map(|f| f.rel_path.clone()).collect::<Vec<_>>(),
        "selection": Value::Object(selected.meta.clone()),
        "skipped": selected.skipped,
    });
    baic_core::pyjson::dumps(&sort_keys(value), Some(1))
}

/// `report_unmatched_paths`: warn about `--paths` entries that matched no file, unless they sit inside an
/// `--exclude-paths` folder, and add them to `missing_paths`.
fn report_unmatched(
    args: &ExportArgs,
    all_files: &[SourceFile],
    root: &std::path::Path,
    pruned: &[String],
    missing: &mut Vec<String>,
) -> Result<(), Fail> {
    if args.paths.is_empty() {
        return Ok(());
    }
    let expanded = select::expand_explicit_path_inputs(&args.paths, root);
    let (_, _, unmatched) = select::filter_files_by_paths(all_files, root, &expanded);
    let unmatched: Vec<String> = unmatched
        .into_iter()
        .filter(|item| {
            let rel = select::normalize_selection_paths(std::slice::from_ref(item), root);
            !rel.first().is_some_and(|rel| {
                pruned
                    .iter()
                    .any(|p| rel == p || rel.starts_with(&format!("{p}/")))
            })
        })
        .collect();
    if unmatched.is_empty() {
        return Ok(());
    }
    for item in &unmatched {
        if !missing.contains(item) {
            missing.push(item.clone());
        }
    }
    let hint = if args.force_ignored {
        ""
    } else {
        " Git-ignored folders need --force-ignored."
    };
    console::warning(&format!(
        "{} {} matched no files: {}.{hint}",
        unmatched.len(),
        console::plural(unmatched.len(), "path", "paths"),
        unmatched.join(", ")
    ))?;
    Ok(())
}

/// `resolve_task_content`: `--task`, or the macOS clipboard with `--task-clipboard`.
fn resolve_task(args: &ExportArgs) -> Result<Option<String>, Fail> {
    if !args.task_clipboard {
        return Ok(args.task.clone());
    }
    let output = std::process::Command::new("pbpaste")
        .output()
        .map_err(|_| {
            Fail::Unexpected("--task-clipboard/--tc requires the macOS pbpaste command".into())
        })?;
    if !output.status.success() {
        return Err(Fail::Unexpected(
            "Unable to read task content from the macOS clipboard".into(),
        ));
    }
    if output.stdout.is_empty() {
        return Err(Fail::Unexpected(
            "The macOS clipboard does not contain task text".into(),
        ));
    }
    Ok(Some(String::from_utf8_lossy(&output.stdout).into_owned()))
}

/// Selected files and `selection_metadata`.
type Picked = (Vec<SourceFile>, Map<String, Value>);

/// The scan `run_exporter` hands back for the next round of the interactive loop.
pub type Scanned = (Vec<SourceFile>, baic_core::scan::Skipped);

/// Scan (or reuse `pre_scanned`) and select as `run_exporter` does, printing what it prints, up to the point
/// where an export would be written. `None`: it stopped with exit status 0 (nothing found or nothing
/// left); the second value is the scan Python returns with that early stop, if any.
pub fn select_for_export(
    args: &ExportArgs,
    pre_scanned: Option<Scanned>,
) -> Result<(Option<Selected>, Option<Scanned>), Fail> {
    if args.transport == "tar-gz" && args.redact {
        return Err(Fail::Unexpected(
            "--redact requires --transport text".into(),
        ));
    }
    let root: PathBuf = resolve(&expanduser(&args.project_root));
    if !root.exists() {
        return Err(Fail::Stderr(format!(
            "Project root does not exist: {}",
            root.display()
        )));
    }
    if !root.is_dir() {
        return Err(Fail::Stderr(format!(
            "Project root is not a directory: {}",
            root.display()
        )));
    }
    if args.max_file_lines < 0 {
        return Err(Fail::Stderr(
            "--max-file-lines must be >= 0 (0 = unlimited)".into(),
        ));
    }
    if !args.force_include_formats.is_empty() && args.transport != "tar-gz" {
        return Err(Fail::Stderr(
            "--force-include-formats requires --transport tar-gz".into(),
        ));
    }
    let root = root.as_path();
    let changes = match &args.changed {
        Some(since) => {
            let changes = changed::find_changes(root, since).map_err(Fail::Stderr)?;
            if changes.changed.is_empty() {
                console::warning(&format!(
                    "No file differs from {}, apart from {} deleted. Nothing was exported.",
                    changes.since,
                    console::thousands(changes.deleted.len() as u128)
                ))?;
                return Ok((None, None));
            }
            Some(changes)
        }
        None => None,
    };
    let scoped = !args.paths.is_empty() && !args.select_all;
    let (pruned, leftover) = select::split_walk_exclusions(&args.exclude_paths, root);
    let options = ScanOptions {
        skip_worktrees: false,
        skip_secret_files: !args.include_secret_files,
        force_ignored_paths: if args.force_ignored {
            select::expand_explicit_path_inputs(&args.paths, root)
        } else {
            Vec::new()
        },
        force_include_formats: args.force_include_formats.clone(),
        exclude_formats: args.exclude_formats.clone(),
        prune_paths: pruned.clone(),
        // Naming paths limits the scan to them; only --all adds the rest of the project.
        only_paths: scoped.then(|| select::resolve_scan_scope(&args.paths, root)),
        cancel: Default::default(),
    };
    let read_mode = if args.transport == "tar-gz" {
        ReadMode::Metadata
    } else {
        ReadMode::Full
    };
    let (all_files, skipped) = match pre_scanned {
        Some(scanned) => scanned,
        None => {
            let stage = console::Stage::begin("Scanning workspace");
            let (all_files, skipped) =
                scan::scan(root, &options, read_mode).map_err(|e| e.to_string())?;
            let total_bytes: u64 = all_files.iter().map(|f| f.size_bytes).sum();
            stage.complete(&format!(
                "{} supported {} · {} bytes",
                console::thousands(all_files.len() as u128),
                console::plural(all_files.len(), "file", "files"),
                console::thousands(total_bytes as u128)
            ));
            (all_files, skipped)
        }
    };
    if all_files.is_empty() {
        report_unmatched(args, &all_files, root, &pruned, &mut Vec::new())?;
        console::warning(
            "No supported files were found after applying .gitignore and default exclusions.",
        )?;
        return Ok((None, None));
    }
    console::info(&format!(
        "Detected {} supported {}.",
        console::thousands(all_files.len() as u128),
        console::plural(all_files.len(), "file", "files")
    ))?;
    let (selected, mut meta) = if let Some(changes) = &changes {
        select_changed(changes, &all_files)?
    } else if args.non_interactive {
        match select_non_interactive(args, &all_files, root, &pruned, read_mode)? {
            Some(picked) => picked,
            None => return Ok((None, Some((all_files, skipped)))),
        }
    } else {
        wizard::render_tables(&all_files);
        wizard::select_files(&all_files, root)?
    };
    let stage = console::Stage::begin("Applying selection and exclusions");
    let (kept, excluded_paths, excluded_formats) =
        select::exclude_files(&selected, root, &leftover, &args.exclude_formats);
    stage.complete(&format!(
        "{} files kept",
        console::thousands(kept.len() as u128)
    ));
    meta.insert(
        "excluded_paths".into(),
        json!(select::merge_excluded_paths(&pruned, &excluded_paths)),
    );
    meta.insert("excluded_formats".into(), json!(excluded_formats));
    Ok((
        Some(Selected {
            root: root.to_path_buf(),
            all_files,
            skipped,
            kept,
            meta,
            changes,
        }),
        None,
    ))
}

/// The `--changed` branch of `run_exporter`.
fn select_changed(changes: &changed::Changes, all_files: &[SourceFile]) -> Result<Picked, Fail> {
    let (selected, imported) = changes.select(all_files);
    let exported = changes.exported(&selected);
    console::info(&format!(
        "{} changed since {}, and {} that they import.",
        console::thousands(exported.len() as u128),
        changes.since,
        console::thousands(imported as u128)
    ))?;
    let left_out: Vec<&str> = changes
        .changed
        .iter()
        .filter(|path| !exported.contains(path))
        .map(String::as_str)
        .collect();
    if !left_out.is_empty() {
        console::warning(&format!(
            "{} changed, but not exported: {}{}",
            console::thousands(left_out.len() as u128),
            left_out[..left_out.len().min(10)].join(", "),
            if left_out.len() > 10 { " …" } else { "" }
        ))?;
    }
    let meta = changes.metadata(&selected);
    Ok((selected, meta))
}

/// The `--non-interactive` branch of `run_exporter`: `--all`, `--keywords`, or categories and paths.
/// `None`: no file matched the keywords.
fn select_non_interactive(
    args: &ExportArgs,
    all_files: &[SourceFile],
    root: &std::path::Path,
    pruned: &[String],
    read_mode: ReadMode,
) -> Result<Option<Picked>, Fail> {
    let all_files = all_files.to_vec();
    let pruned = pruned.to_vec();
    let expanded_paths = select::expand_explicit_path_inputs(&args.paths, root);
    let mut meta = Map::new();
    let mut missing: Vec<String> = Vec::new();
    let selected = if args.select_all {
        meta.insert("selection_mode".into(), json!("all"));
        meta.insert("selected_categories".into(), json!([]));
        meta.insert(
            "selected_paths".into(),
            json!(select::normalize_selection_paths(&expanded_paths, root)),
        );
        meta.insert("name_filters".into(), json!([]));
        // Python reports unmatched paths here and again below, so the warning prints twice.
        report_unmatched(args, &all_files, root, &pruned, &mut missing)?;
        all_files.clone()
    } else if !args.keywords.is_empty() {
        let (matched, keywords) = select::filter_files_by_keywords(
            &all_files,
            &args.keywords,
            read_mode == ReadMode::Full,
        );
        if matched.is_empty() {
            console::warning("No files found matching the keywords.")?;
            return Ok(None);
        }
        console::info(&format!(
            "Found {} {} containing keywords: {}",
            console::thousands(matched.len() as u128),
            console::plural(matched.len(), "file", "files"),
            keywords.join(", ")
        ))?;
        meta.insert("selection_mode".into(), json!("keyword"));
        meta.insert("selected_categories".into(), json!([]));
        meta.insert("selected_paths".into(), json!([]));
        meta.insert("name_filters".into(), json!(keywords));
        matched
    } else {
        let (selected, categories, normalized, found_missing) =
            select::select_non_interactive(&all_files, &args.categories, &expanded_paths, root)?;
        meta.insert("selection_mode".into(), json!("non_interactive"));
        meta.insert("selected_categories".into(), json!(categories));
        meta.insert("selected_paths".into(), json!(normalized));
        meta.insert("name_filters".into(), json!([]));
        missing = found_missing;
        selected
    };
    report_unmatched(args, &all_files, root, &pruned, &mut missing)?;
    meta.insert("missing_paths".into(), json!(missing));
    Ok(Some((selected, meta)))
}

pub const HELP: &str = include_str!("help.txt");

/// The usage block argparse prints above an error (the help text up to the blank line).
fn usage() -> &'static str {
    HELP.split("\n\n").next().unwrap_or_default()
}

/// `parser.error`: usage and the message on stderr, exit status 2.
pub fn usage_error(message: &str) -> ExitCode {
    eprintln!("{}\nbuild-ai-context: error: {message}", usage());
    ExitCode::from(2)
}

pub fn run(argv: &[String]) -> ExitCode {
    let args = match parse(argv) {
        Ok(args) => args,
        Err(message) => return usage_error(&message),
    };
    if args.help {
        print!("{HELP}");
        return ExitCode::SUCCESS;
    }
    if args.version {
        println!("build-ai-context {}", baic_core::ENGINE_VERSION);
        return ExitCode::SUCCESS;
    }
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
            Err(message) => usage_error(&message),
        };
    }
    if args.restore_output.is_some() || args.restore_force {
        return usage_error("--restore-output and --restore-force require --restore");
    }
    let mut args = args;
    if args.changed.is_some() {
        let lists = [&args.paths, &args.categories, &args.keywords];
        if args.select_all || lists.iter().any(|l| !l.is_empty()) || args.tree || args.graph {
            return usage_error(
                "--changed picks the files itself: use it without another selection, --tree or --graph",
            );
        }
        args.non_interactive = true;
    }
    let args = args;
    if args.tree || args.graph {
        return quick_artifacts(&args);
    }
    if args.update_headers {
        eprintln!("Error: --update-headers is not available in this build yet");
        return ExitCode::from(1);
    }
    // `interactive_main`: export, then offer another round on the cached scan.
    let mut pre_scanned: Option<Scanned> = None;
    loop {
        let (code, scanned) = match run_export(&args, pre_scanned.clone()) {
            Ok(result) => result,
            Err(Fail::Stderr(message)) => {
                eprintln!("Error: {message}");
                return ExitCode::from(1);
            }
            Err(Fail::Unexpected(message)) => {
                console::error(&format!("Unexpected error: {message}"));
                eprintln!("baic: {message}");
                return ExitCode::from(1);
            }
        };
        if code != ExitCode::SUCCESS || args.non_interactive {
            return code;
        }
        if scanned.is_some() {
            pre_scanned = scanned;
        }
        let answer = match wizard::input("Do you want to export more files? [Y/n]: ") {
            Ok(answer) => answer,
            Err(_) => {
                eprintln!("EOFError: EOF when reading a line");
                return ExitCode::from(1);
            }
        };
        if ["", "y", "yes"].contains(&answer.trim().to_lowercase().as_str()) {
            println!("\n{}", "=".repeat(50));
            println!("Starting new export (using cached scan)...");
            println!("{}\n", "=".repeat(50));
        } else {
            println!("\nGoodbye!");
            return ExitCode::SUCCESS;
        }
    }
}

/// `run_quick_artifacts`: write `--tree` (and, from item 4b, `--graph`) after one scan.
fn quick_artifacts(args: &ExportArgs) -> ExitCode {
    use baic_core::filetree;
    let root = resolve(&expanduser(&args.project_root));
    if !root.exists() {
        eprintln!("Error: Project root does not exist: {}", root.display());
        return ExitCode::from(1);
    }
    if !root.is_dir() {
        eprintln!("Error: Project root is not a directory: {}", root.display());
        return ExitCode::from(1);
    }
    let parts_summary = |paths: &[PathBuf]| -> String {
        let total: u64 = paths
            .iter()
            .map(|p| std::fs::metadata(p).map(|m| m.len()).unwrap_or(0))
            .sum();
        if paths.len() == 1 {
            format!("{} bytes", console::thousands(total as u128))
        } else {
            format!(
                "{} parts of at most 19.9 MB · {} bytes",
                paths.len(),
                console::thousands(total as u128)
            )
        }
    };
    let print_written = |label: &str, paths: &[PathBuf]| -> Result<(), Fail> {
        if paths.len() == 1 {
            console::success(&format!("{label}: {}", paths[0].display()))?;
        } else {
            console::success(&format!(
                "{label} in {} parts (each at most 19.9 MB):",
                paths.len()
            ))?;
            for path in paths {
                console::success(&format!("  {}", path.display()))?;
            }
        }
        Ok(())
    };
    let result = (|| -> Result<bool, Fail> {
        console::text(&format!("Scanning project: {}", root.display()));
        let stage = console::Stage::begin("Scanning workspace");
        let (pruned, _) = select::split_walk_exclusions(&args.exclude_paths, &root);
        let options = ScanOptions {
            skip_secret_files: true,
            force_ignored_paths: if args.force_ignored {
                select::expand_explicit_path_inputs(&args.paths, &root)
            } else {
                Vec::new()
            },
            prune_paths: pruned,
            only_paths: (!args.paths.is_empty() && !args.select_all)
                .then(|| select::resolve_scan_scope(&args.paths, &root)),
            ..Default::default()
        };
        let read_mode = if args.graph && args.no_ids {
            ReadMode::Graph
        } else if args.graph {
            ReadMode::GraphWithIds
        } else {
            ReadMode::Paths
        };
        let (files, _) = scan::scan(&root, &options, read_mode).map_err(|e| e.to_string())?;
        stage.complete(&format!(
            "{} supported files",
            console::thousands(files.len() as u128)
        ));
        if files.is_empty() {
            console::warning("No supported files found.")?;
            return Ok(false);
        }
        console::info(&format!(
            "Detected {} supported {}.",
            console::thousands(files.len() as u128),
            console::plural(files.len(), "file", "files")
        ))?;
        let timestamp = filetree::generate_timestamp();
        let output_root = match &args.output_dir {
            Some(dir) => {
                let dir = resolve(&expanduser(dir));
                std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
                dir
            }
            None => filetree::generated_files_dir(&root).map_err(|e| e.to_string())?,
        };
        let mut groups = Vec::new();
        if args.tree {
            let stage = console::Stage::begin("Writing filetree");
            let written =
                pipeline::write_tree(&files, &root, &output_root, &timestamp, args.no_split)
                    .map_err(|e| e.to_string())?;
            stage.complete(&format!(
                "{} paths · {}",
                console::thousands(files.len() as u128),
                parts_summary(&written)
            ));
            filetree::update_gitignore(&root).map_err(|e| e.to_string())?;
            print_written("Filetree created", &written)?;
            for message in writer::oversized_messages(&written, args.no_split) {
                console::warning(&message)?;
            }
            groups.push(("File tree", written));
        }
        if args.graph {
            let json_format = args.output_format == "json";
            let stage = console::Stage::begin("Building code graph");
            let written = pipeline::write_graph(
                &files,
                &root,
                &output_root,
                json_format,
                !args.no_ids,
                &timestamp,
                args.no_split,
            )
            .map_err(|e| e.to_string())?;
            stage.complete(&parts_summary(&written));
            filetree::update_gitignore(&root).map_err(|e| e.to_string())?;
            print_written("Code graph created", &written)?;
            for message in writer::oversized_messages(&written, args.no_split) {
                console::warning(&message)?;
            }
            groups.push(("Code graph", written));
        }
        let task = resolve_task(args)?;
        let prompt = writer::write_parts_prompt(
            &groups,
            &output_root,
            &filetree::folder_name(&root),
            &timestamp,
            task.as_deref(),
        )
        .map_err(|e| e.to_string())?;
        if let Some(path) = prompt {
            console::success(&format!("Prompt for the parts: {}", path.display()))?;
        }
        Ok(true)
    })();
    match result {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(1),
        Err(Fail::Stderr(message) | Fail::Unexpected(message)) => {
            console::error(&format!("Unexpected error: {message}"));
            ExitCode::from(1)
        }
    }
}

/// `run_exporter` after selection: plan, chunk, pack and write the export.
/// `run_exporter`: the exit status and, for the interactive loop, the scan to reuse.
fn run_export(
    args: &ExportArgs,
    pre_scanned: Option<Scanned>,
) -> Result<(ExitCode, Option<Scanned>), Fail> {
    let task = resolve_task(args)?;
    let (selected, early_scan) = select_for_export(args, pre_scanned)?;
    let Some(selected) = selected else {
        return Ok((ExitCode::SUCCESS, early_scan));
    };
    if args.debug_catalog.is_some() {
        println!("{}", catalog_json(&selected));
        return Ok((ExitCode::SUCCESS, None));
    }
    let Selected {
        root,
        all_files,
        skipped,
        kept,
        meta,
        changes,
    } = selected;
    if kept.is_empty() {
        console::warning("No files remain after applying exclusions. Nothing was exported.")?;
        return Ok((ExitCode::SUCCESS, None));
    }
    let count = |n: usize, one: &str, many: &str| {
        format!(
            "{} {}",
            console::thousands(n as u128),
            console::plural(n, one, many)
        )
    };
    console::info(&format!(
        "Selected {} out of {} supported {}.",
        count(kept.len(), "file", "files"),
        console::thousands(all_files.len() as u128),
        console::plural(all_files.len(), "file", "files")
    ))?;
    let mut task = task;
    let mut diff = String::new();
    if let Some(changes) = &changes {
        diff = changes.diff(&root, &kept, args.redact)?;
        let limit = baic_core::sizecap::MAX_OUTPUT_BYTES;
        if !args.no_split && diff.len() as u64 > limit as u64 {
            console::warning(&format!(
                "The diff is over {} bytes, so it was left out.",
                console::thousands(limit as u128)
            ))?;
            diff.clear();
        }
        task = Some(changes.task(task.as_deref(), !diff.is_empty()));
    }
    let opts = baic_core::pipeline::ExportOptions {
        transport: args.transport.clone(),
        no_split: args.no_split,
        redact: args.redact,
        max_file_lines: args.max_file_lines,
        force_bundle: args.force_bundle,
        binary_policy: args.binary_policy.clone(),
        task,
        output_dir: args.output_dir.clone(),
        project_overview: args.project_overview,
        include_secret_files: args.include_secret_files,
        ask_oversized: !args.non_interactive,
        update_gitignore: true,
        cancel: Default::default(),
    };
    let mut reporter = CliReporter::default();
    let outcome = baic_core::pipeline::write_export(
        root.clone(),
        &all_files,
        &skipped,
        kept,
        &meta,
        &opts,
        &mut reporter,
    );
    if let Some(error) = reporter.error.take() {
        return Err(error);
    }
    let outcome = outcome?;
    let diff_path = outcome.output_dir.join(changed::DIFF_NAME);
    if !diff.is_empty() {
        std::fs::write(&diff_path, &diff).map_err(|e| Fail::Unexpected(e.to_string()))?;
    }
    for message in &outcome.oversized {
        console::warning(message)?;
    }
    console::success("\nExport complete.")?;
    console::text(&format!(
        "Output directory : {}",
        outcome.output_dir.display()
    ));
    console::text(&format!(
        "Manifest         : {}",
        outcome.manifest_path.display()
    ));
    if let Some(path) = &outcome.overview_path {
        console::text(&format!("Project overview : {}", path.display()));
    }
    console::success(&format!("Packages created : {}", outcome.packages))?;
    console::success(&format!("Files exported   : {}", outcome.files_exported))?;
    if !diff.is_empty() {
        console::text(&format!("Diff             : {}", diff_path.display()));
    }
    if !outcome.warnings.is_empty() {
        console::warning("\nFiles included with warnings:")?;
        for entry in &outcome.warnings {
            warning_entry(entry, &root)?;
        }
    }
    if !outcome.skipped_during.is_empty() {
        console::warning("\nFiles/chunks excluded during processing:")?;
        for entry in &outcome.skipped_during {
            warning_entry(entry, &root)?;
        }
    }
    if !args.non_interactive {
        let package = if args.transport == "tar-gz" {
            "Base64 payload text file"
        } else {
            "text bundle file(s)"
        };
        println!(
            "\n📝 Open 'baic_prompt.md' in the output directory and replace the description under ## Task if --task was not supplied.\nUpload the generated {package}, manifest JSON, and baic_prompt.md to your AI assistant.\n\n"
        );
    }
    Ok((ExitCode::SUCCESS, Some((all_files, skipped))))
}

/// `print_warning_entry`: the entry as a Python dict repr with the absolute path in place of the relative one.
fn warning_entry(entry: &Value, root: &std::path::Path) -> Result<(), Fail> {
    let Some(path) = entry.get("path").and_then(Value::as_str) else {
        return Ok(console::warning(&format!("  - {}", py_repr(entry)))?);
    };
    let candidate = expanduser(path);
    let absolute = if candidate.is_absolute() {
        candidate
    } else {
        root.join(candidate)
    };
    let absolute = resolve(&absolute);
    let rest: Map<String, Value> = entry
        .as_object()
        .map(|m| {
            m.iter()
                .filter(|(k, _)| *k != "path")
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect()
        })
        .unwrap_or_default();
    let suffix = if rest.is_empty() {
        "'}".to_string()
    } else {
        let repr = py_repr(&Value::Object(rest));
        format!("', {}", &repr[1..])
    };
    console::text(&format!("  - {{'path': '{}{suffix}", absolute.display()));
    Ok(())
}

/// Python's `repr` for JSON-like values (dict, list, str, int, float, bool, None).
fn py_repr(value: &Value) -> String {
    match value {
        Value::Null => "None".into(),
        Value::Bool(b) => if *b { "True" } else { "False" }.into(),
        Value::Number(n) => match n.as_f64() {
            Some(f) if n.is_f64() => baic_core::pyjson::float_repr(f),
            _ => n.to_string(),
        },
        Value::String(text) => py_str_repr(text),
        Value::Array(items) => format!(
            "[{}]",
            items.iter().map(py_repr).collect::<Vec<_>>().join(", ")
        ),
        Value::Object(map) => format!(
            "{{{}}}",
            map.iter()
                .map(|(k, v)| format!("{}: {}", py_str_repr(k), py_repr(v)))
                .collect::<Vec<_>>()
                .join(", ")
        ),
    }
}

fn py_str_repr(text: &str) -> String {
    let quote = if text.contains('\'') && !text.contains('"') {
        '"'
    } else {
        '\''
    };
    let mut out = String::new();
    out.push(quote);
    for c in text.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c == quote => {
                out.push('\\');
                out.push(c);
            }
            c if (c as u32) < 0x20 || (0x7f..0xa1).contains(&(c as u32)) => {
                out.push_str(&format!("\\x{:02x}", c as u32))
            }
            c => out.push(c),
        }
    }
    out.push(quote);
    out
}

/// Prints the pipeline's stages as the Python CLI does and asks about oversized files in the wizard.
#[derive(Default)]
struct CliReporter {
    stage: Option<console::Stage>,
    error: Option<Fail>,
}

impl baic_core::pipeline::Reporter for CliReporter {
    fn begin(&mut self, label: &str) {
        self.stage = Some(console::Stage::begin(label));
    }
    fn complete(&mut self, summary: &str) {
        if let Some(stage) = self.stage.take() {
            stage.complete(summary);
        }
    }
    fn info(&mut self, message: &str) {
        if let Err(error) = console::info(message) {
            self.error.get_or_insert(error.into());
        }
    }
    fn oversized(
        &mut self,
        files: &[SourceFile],
        skipped: &[Value],
    ) -> Result<Vec<SourceFile>, String> {
        wizard::select_oversized(files, skipped).map_err(|error| match error {
            Fail::Stderr(m) | Fail::Unexpected(m) => m,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_are_split_at_spaces_and_commas() {
        let parsed = |words: &[&str]| {
            let argv: Vec<String> = words.iter().map(|w| w.to_string()).collect();
            parse(&argv)
        };
        let args = parsed(&["--categories", "python,web_ui,", "go"]).unwrap();
        assert_eq!(args.categories, ["python", "web_ui", "go"]);
        let args = parsed(&["--force-include-formats", ".rs, .zip"]).unwrap();
        assert_eq!(args.force_include_formats, [".rs", ".zip"]);
        let args = parsed(&["--keywords", r"add(a\, b),x", "def login"]).unwrap();
        assert_eq!(args.keywords, ["add(a, b)", "x", "def login"]);
        let error = parsed(&["--keywords", ","]).unwrap_err();
        assert_eq!(error, "argument --keywords: no value given");
    }
}
