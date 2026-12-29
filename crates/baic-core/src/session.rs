//! Selection state for one workspace root (D13): the catalog, the filters, search, format filter, the
//! checked set and the large-file rule. The IDE plugins keep none of this; they call these methods.

use crate::cancel::{Cancel, CANCELED};
use crate::paths::{expanduser, resolve};
use crate::pipeline::{self, Reporter};
use crate::protocol::{
    ArtifactParams, ArtifactResult, CategoryCount, ExportParams, ExportResult, FileRow,
    FilterParams, OpenParams, Page, Rows, RowsParams, SessionCounts, TreeRow,
};
use crate::scan::{self, ReadMode, ScanOptions, SourceFile};
use crate::select;
use crate::text::is_py_space;
use serde_json::{json, Map, Value};
use std::borrow::Cow;
use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;

/// Most rows one page returns.
pub const PAGE_LIMIT: u32 = 100;
/// Most rows one `session/rows` returns.
pub const ROWS_LIMIT: u32 = 200;

pub struct Session {
    root: PathBuf,
    read_mode: ReadMode,
    files: Vec<SourceFile>,
    skipped: scan::Skipped,
    exclude_formats: String,
    pruned: Vec<String>,
    leftover_excludes: Vec<String>,
    filters: FilterParams,
    search: String,
    format: String,
    /// Indexes into `files` that the filters select, sorted by path.
    selected: Vec<usize>,
    missing: Vec<String>,
    checked: HashSet<String>,
}

fn tokens(raw: &str) -> Vec<String> {
    raw.split(|c: char| c == ',' || c == ';' || is_py_space(c))
        .filter(|t| !t.is_empty())
        .map(str::to_string)
        .collect()
}

/// The format filter's key for a file: its lower-case extension, or `(no extension)`.
pub fn file_format(rel_path: &str) -> String {
    let ext = crate::paths::suffix(crate::paths::name(rel_path)).to_lowercase();
    if ext.is_empty() {
        "(no extension)".to_string()
    } else {
        ext
    }
}

fn clamp(value: u64) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

impl Session {
    /// `session/open`: scan the root with the scan options; every file under the line limit starts checked.
    pub fn open(params: &OpenParams, cancel: &Cancel) -> Result<Session, String> {
        let root = resolve(&expanduser(&params.root));
        if !root.is_dir() {
            return Err(format!(
                "Project root is not a directory: {}",
                root.display()
            ));
        }
        let (pruned, leftover) =
            select::split_walk_exclusions(std::slice::from_ref(&params.exclude_paths), &root);
        let options = ScanOptions {
            skip_worktrees: false,
            skip_secret_files: !params.include_secret_files,
            force_ignored_paths: select::expand_explicit_path_inputs(
                std::slice::from_ref(&params.forced_paths),
                &root,
            ),
            force_include_formats: params.force_include_formats.clone(),
            exclude_formats: vec![params.exclude_formats.clone()],
            prune_paths: pruned.clone(),
            only_paths: None,
            cancel: cancel.clone(),
        };
        let read_mode = if params.transport == "text" {
            ReadMode::Full
        } else {
            ReadMode::Metadata
        };
        let (files, skipped) = scan::scan(&root, &options, read_mode).map_err(|e| {
            if cancel.is_canceled() {
                CANCELED.to_string()
            } else {
                e.to_string()
            }
        })?;
        let mut session = Session {
            root,
            read_mode,
            files,
            skipped,
            exclude_formats: params.exclude_formats.clone(),
            pruned,
            leftover_excludes: leftover,
            filters: FilterParams::default(),
            search: String::new(),
            format: String::new(),
            selected: Vec::new(),
            missing: Vec::new(),
            checked: HashSet::new(),
        };
        session.apply_filters()?;
        Ok(session)
    }

    /// Take over the filters, search and checks of the session this one replaces. A file that is new starts
    /// as the line limit says.
    pub fn keep_selection(&mut self, old: &Session) -> Result<(), String> {
        self.set_filters(old.filters.clone())?;
        self.search = old.search.clone();
        self.format = old.format.clone();
        let known: HashSet<&str> = old
            .selected
            .iter()
            .map(|&i| old.files[i].rel_path.as_str())
            .collect();
        self.checked.retain(|rel| !known.contains(rel.as_str()));
        self.checked.extend(old.checked.iter().cloned());
        Ok(())
    }

    /// `session/setFilters`: re-select, and reset the checked set to the selection under the line limit.
    pub fn set_filters(&mut self, filters: FilterParams) -> Result<(), String> {
        let saved = (
            std::mem::replace(&mut self.filters, filters),
            self.selected.clone(),
            self.missing.clone(),
            self.checked.clone(),
        );
        if let Err(message) = self.apply_filters() {
            (self.filters, self.selected, self.missing, self.checked) = saved;
            return Err(message);
        }
        Ok(())
    }

    pub fn set_search(&mut self, text: &str) {
        self.search = text.to_string();
    }

    pub fn set_format(&mut self, format: &str) {
        self.format = format.to_string();
    }

    /// `session/toggleFile`; a path outside the catalog is ignored.
    pub fn toggle_file(&mut self, rel_path: &str, checked: bool) {
        if !self.files.iter().any(|f| f.rel_path == rel_path) {
            return;
        }
        if checked {
            self.checked.insert(rel_path.to_string());
        } else {
            self.checked.remove(rel_path);
        }
    }

    /// `session/setVisibleChecked`: check or uncheck every file the search and format filter show.
    pub fn set_visible_checked(&mut self, checked: bool) {
        let visible: Vec<String> = self
            .visible()
            .map(|i| self.files[i].rel_path.clone())
            .collect();
        for rel in visible {
            if checked {
                self.checked.insert(rel);
            } else {
                self.checked.remove(&rel);
            }
        }
    }

    /// `session/addPaths`: add paths (the current file, an explorer selection) to the path filter.
    pub fn add_paths(&mut self, paths: &[String]) -> Result<(), String> {
        let mut filters = self.filters.clone();
        let existing =
            select::expand_explicit_path_inputs(std::slice::from_ref(&filters.paths), &self.root);
        for path in paths {
            if !existing.contains(path) {
                if !filters.paths.trim().is_empty() {
                    filters.paths.push('\n');
                }
                filters.paths.push_str(path);
            }
        }
        self.set_filters(filters)
    }

    fn oversized(&self, file: &SourceFile) -> bool {
        self.filters.max_file_lines > 0 && file.line_count >= u64::from(self.filters.max_file_lines)
    }

    fn apply_filters(&mut self) -> Result<(), String> {
        let root = self.root.clone();
        let filters = &self.filters;
        let mut selected: Vec<SourceFile> =
            if filters.categories_constrained && filters.categories.is_empty() {
                Vec::new()
            } else {
                self.files.clone()
            };
        let mut missing = Vec::new();
        let expanded =
            select::expand_explicit_path_inputs(std::slice::from_ref(&filters.paths), &root);
        let path_filter = !expanded.is_empty();
        if !selected.is_empty() && (!filters.categories.is_empty() || path_filter) {
            let mut inputs = expanded.clone();
            if path_filter {
                let parsed =
                    select::parse_intelligent_input(&expanded.join("\n"), &self.files, &root);
                if !parsed.is_empty() {
                    inputs = parsed;
                }
            }
            let (chosen, _, _, not_found) =
                select::select_non_interactive(&selected, &filters.categories, &inputs, &root)?;
            selected = chosen;
            missing = not_found;
        }
        if path_filter {
            let (_, _, unmatched) = select::filter_files_by_paths(&self.files, &root, &expanded);
            for item in unmatched {
                let rel = select::normalize_selection_paths(std::slice::from_ref(&item), &root);
                let inside_pruned = rel.first().is_some_and(|rel| {
                    self.pruned
                        .iter()
                        .any(|p| rel == p || rel.starts_with(&format!("{p}/")))
                });
                if !inside_pruned && !missing.contains(&item) {
                    missing.push(item);
                }
            }
        }
        let names: Vec<String> = tokens(&filters.filename)
            .into_iter()
            .map(|n| n.to_lowercase())
            .collect();
        if !names.is_empty() {
            selected.retain(|f| {
                let name = f.name().to_lowercase();
                names.iter().any(|n| name.contains(n.as_str()))
            });
        }
        let keywords = tokens(&filters.keywords);
        if !keywords.is_empty() {
            selected = select::filter_files_by_keywords(
                &selected,
                &keywords,
                self.read_mode == ReadMode::Full,
            )
            .0;
        }
        if !self.leftover_excludes.is_empty() {
            selected = select::exclude_files(&selected, &root, &self.leftover_excludes, &[]).0;
        }
        let selected_paths: HashSet<&str> = selected.iter().map(|f| f.rel_path.as_str()).collect();
        self.selected = (0..self.files.len())
            .filter(|&i| selected_paths.contains(self.files[i].rel_path.as_str()))
            .collect();
        self.missing = missing;
        self.checked = self
            .selected
            .iter()
            .map(|&i| &self.files[i])
            .filter(|f| !self.oversized(f))
            .map(|f| f.rel_path.clone())
            .collect();
        Ok(())
    }

    fn visible(&self) -> impl Iterator<Item = usize> + '_ {
        let query = self.search.trim().to_lowercase();
        self.selected.iter().copied().filter(move |&i| {
            let file = &self.files[i];
            (query.is_empty()
                || file.rel_path.to_lowercase().contains(&query)
                || file.category.to_lowercase().contains(&query))
                && (self.format.is_empty() || file_format(&file.rel_path) == self.format)
        })
    }

    /// Files to export: visible and checked, in path order. A file hidden by the search keeps its check
    /// but is not exported until it shows again.
    pub fn checked_files(&self) -> Vec<&SourceFile> {
        self.visible()
            .map(|i| &self.files[i])
            .filter(|f| self.checked.contains(&f.rel_path))
            .collect()
    }

    pub fn counts(&self) -> SessionCounts {
        let mut formats: Vec<String> = self
            .files
            .iter()
            .map(|f| file_format(&f.rel_path))
            .collect::<HashSet<_>>()
            .into_iter()
            .collect();
        formats.sort();
        let mut categories: BTreeMap<&str, u32> = BTreeMap::new();
        for file in &self.files {
            *categories.entry(&file.category).or_default() += 1;
        }
        let checked = self.checked_files();
        SessionCounts {
            total: clamp(self.files.len() as u64),
            selected: clamp(self.selected.len() as u64),
            visible: clamp(self.visible().count() as u64),
            checked: clamp(checked.len() as u64),
            checked_lines: clamp(checked.iter().map(|f| f.line_count).sum()),
            oversized: clamp(
                self.visible()
                    .filter(|&i| self.oversized(&self.files[i]))
                    .count() as u64,
            ),
            categories: categories
                .into_iter()
                .map(|(name, count)| CategoryCount {
                    name: name.to_string(),
                    count,
                })
                .collect(),
            missing_paths: self.missing.clone(),
            formats,
        }
    }

    /// `session/rows`: the visible files as a folder tree. Files are sorted by path, so the files of a folder
    /// follow each other and one pass lists the tree in order.
    pub fn rows(&self, params: &RowsParams) -> Rows {
        let filtering = !self.search.trim().is_empty() || !self.format.is_empty();
        let toggled: HashSet<&str> = params.toggled.iter().map(String::as_str).collect();
        let first = params.offset as usize;
        let last = first + params.limit.clamp(1, ROWS_LIMIT) as usize;
        let mut rows = Vec::new();
        let mut total = 0usize;
        let mut push = |row: TreeRow| {
            if (first..last).contains(&total) {
                rows.push(row);
            }
            total += 1;
        };
        // The folders above the previous file, each with whether its content shows.
        let mut open_folders: Vec<(&str, bool)> = Vec::new();
        for i in self.visible() {
            let file = &self.files[i];
            let rel = file.rel_path.as_str();
            while open_folders.last().is_some_and(|(folder, _)| {
                !rel.strip_prefix(folder)
                    .is_some_and(|rest| rest.starts_with('/'))
            }) {
                open_folders.pop();
            }
            let known = open_folders
                .last()
                .map_or(0, |(folder, _)| folder.len() + 1);
            for (at, _) in rel[known..].match_indices('/') {
                let folder = &rel[..known + at];
                let depth = open_folders.len();
                let shown = open_folders.last().map_or(true, |(_, shows)| *shows);
                let open = (filtering || depth == 0) != toggled.contains(folder);
                if shown {
                    push(TreeRow {
                        folder: true,
                        name: folder.rsplit('/').next().unwrap_or(folder).to_string(),
                        rel_path: folder.to_string(),
                        depth: depth as u32,
                        open,
                        ..Default::default()
                    });
                }
                open_folders.push((folder, shown && open));
            }
            if open_folders.last().map_or(true, |(_, shows)| *shows) {
                push(TreeRow {
                    name: file.name().to_string(),
                    rel_path: rel.to_string(),
                    depth: open_folders.len() as u32,
                    checked: self.checked.contains(rel),
                    oversized: self.oversized(file),
                    ..Default::default()
                });
            }
        }
        Rows {
            offset: params.offset,
            total: clamp(total as u64),
            rows,
        }
    }

    /// The manifest's `selection` record.
    fn selection_record(&self) -> Map<String, Value> {
        let filters = &self.filters;
        let expanded =
            select::expand_explicit_path_inputs(std::slice::from_ref(&filters.paths), &self.root);
        let names = tokens(&filters.filename);
        let keywords = tokens(&filters.keywords);
        let formats = scan::normalize_exclude_formats(std::slice::from_ref(&self.exclude_formats));
        let excluded = select::merge_excluded_paths(&self.pruned, &self.leftover_excludes);
        let filtered = filters.categories_constrained
            || !filters.categories.is_empty()
            || !expanded.is_empty()
            || !names.is_empty()
            || !keywords.is_empty()
            || !excluded.is_empty()
            || !formats.is_empty();
        let mut record = Map::new();
        let mut put = |key: &str, value: Value| record.insert(key.to_string(), value);
        put(
            "selection_mode",
            json!(if filtered {
                "composed"
            } else {
                "non_interactive"
            }),
        );
        put("selected_categories", json!(filters.categories));
        put(
            "selected_paths",
            json!(select::normalize_selection_paths(&expanded, &self.root)),
        );
        put(
            "name_filters",
            json!(if names.is_empty() { keywords } else { names }),
        );
        put("missing_paths", json!(self.missing));
        put("excluded_paths", json!(excluded));
        put("excluded_formats", json!(formats));
        record
    }

    /// `session/export`.
    pub fn export(
        &self,
        params: &ExportParams,
        cancel: &Cancel,
        reporter: &mut dyn Reporter,
    ) -> Result<ExportResult, String> {
        if !["tar-gz", "text"].contains(&params.transport.as_str()) {
            return Err(format!("unknown transport: {:?}", params.transport));
        }
        if params.redact && params.transport == "tar-gz" {
            return Err("Redact requires text transport.".into());
        }
        let policy = match params.binary_policy.as_str() {
            "" => "include",
            known @ ("include" | "skip" | "compressed-only") => known,
            other => return Err(format!("unknown binary policy: {other:?}")),
        };
        let json_graph = match params.graph.as_str() {
            "" => None,
            "txt" => Some(false),
            "json" => Some(true),
            other => return Err(format!("unknown graph format: {other:?}")),
        };
        let files: Vec<SourceFile> = self
            .checked_files()
            .into_iter()
            .filter(|f| params.include_secret_files || !scan::is_secret_like(&f.rel_path))
            .cloned()
            .collect();
        if files.is_empty() {
            return Err("No files selected.".into());
        }
        // Checking a file over the line limit is the choice to include it.
        let unlimited = params.force_bundle || files.iter().any(|f| self.oversized(f));
        let output_dir = match params.output_dir.trim() {
            "" => None,
            dir => Some(
                self.root
                    .join(expanduser(dir))
                    .to_string_lossy()
                    .into_owned(),
            ),
        };
        let options = pipeline::ExportOptions {
            transport: params.transport.clone(),
            no_split: params.no_split,
            redact: params.redact,
            max_file_lines: if unlimited {
                0
            } else {
                i64::from(self.filters.max_file_lines)
            },
            force_bundle: params.force_bundle,
            binary_policy: policy.to_string(),
            task: Some(params.task.trim().to_string()).filter(|t| !t.is_empty()),
            output_dir,
            project_overview: params.project_overview,
            include_secret_files: params.include_secret_files,
            ask_oversized: false,
            update_gitignore: params.update_gitignore,
            cancel: cancel.clone(),
        };
        // Without consent not even the names of secret-like files go into the tree, overview or graph.
        let hidden =
            |f: &SourceFile| !params.include_secret_files && scan::is_secret_like(&f.rel_path);
        let catalog: Cow<[SourceFile]> = if self.files.iter().any(hidden) {
            self.files.iter().filter(|f| !hidden(f)).cloned().collect()
        } else {
            Cow::Borrowed(&self.files)
        };
        let outcome = pipeline::write_export(
            self.root.clone(),
            &catalog,
            &self.skipped,
            files,
            &self.selection_record(),
            &options,
            reporter,
        )?;
        let mut graph_paths = Vec::new();
        if let Some(json_format) = json_graph {
            reporter.begin("Building code graph");
            graph_paths = pipeline::write_graph(
                &catalog,
                &self.root,
                &outcome.output_dir,
                json_format,
                true,
                &outcome.timestamp,
                params.no_split,
            )
            .map_err(|e| e.to_string())?;
            crate::writer::write_parts_prompt(
                &[("Code graph", graph_paths.clone())],
                &outcome.output_dir,
                &crate::filetree::folder_name(&self.root),
                &outcome.timestamp,
                Some(params.task.as_str()).filter(|task| !task.is_empty()),
            )
            .map_err(|e| e.to_string())?;
        }
        let text = |path: &std::path::Path| path.to_string_lossy().into_owned();
        Ok(ExportResult {
            output_dir: text(&outcome.output_dir),
            manifest_path: text(&outcome.manifest_path),
            prompt_path: text(&outcome.prompt_path),
            graph_paths: graph_paths.iter().map(|p| text(p)).collect(),
            files_exported: clamp(outcome.files_exported as u64),
            packages: clamp(outcome.packages),
            auto_split_parts: clamp(outcome.auto_split_parts.unwrap_or(0) as u64),
            oversized: outcome
                .oversized
                .into_iter()
                .chain(crate::writer::oversized_messages(
                    &graph_paths,
                    params.no_split,
                ))
                .collect(),
        })
    }

    /// `session/writeTree`, or `session/writeGraph` when `graph` is true: the whole catalog, as the CLI's
    /// `--tree` and `--graph`.
    pub fn write_artifact(
        &self,
        params: &ArtifactParams,
        graph: bool,
    ) -> Result<ArtifactResult, String> {
        let io = |e: std::io::Error| e.to_string();
        let dir = crate::filetree::generated_files_dir(&self.root).map_err(io)?;
        let stamp = crate::filetree::generate_timestamp();
        let paths = if graph {
            let json_format = params.format == "json";
            pipeline::write_graph(
                &self.files,
                &self.root,
                &dir,
                json_format,
                true,
                &stamp,
                params.no_split,
            )
        } else {
            pipeline::write_tree(&self.files, &self.root, &dir, &stamp, params.no_split)
        }
        .map_err(io)?;
        if params.update_gitignore {
            crate::filetree::update_gitignore(&self.root).map_err(io)?;
        }
        let oversized = crate::writer::oversized_messages(&paths, params.no_split);
        let label = if graph { "Code graph" } else { "File tree" };
        let folder = crate::filetree::folder_name(&self.root);
        let groups = [(label, paths.clone())];
        let prompt =
            crate::writer::write_parts_prompt(&groups, &dir, &folder, &stamp, None).map_err(io)?;
        Ok(ArtifactResult {
            prompt_path: prompt.map_or(String::new(), |p| p.to_string_lossy().into_owned()),
            oversized,
            paths: paths
                .iter()
                .map(|p| p.to_string_lossy().into_owned())
                .collect(),
        })
    }

    /// `session/page`: visible rows from `offset`, at most [`PAGE_LIMIT`].
    pub fn page(&self, offset: u32, limit: u32) -> Page {
        let limit = limit.clamp(1, PAGE_LIMIT) as usize;
        let visible: Vec<usize> = self.visible().collect();
        let rows = visible
            .iter()
            .skip(offset as usize)
            .take(limit)
            .map(|&i| {
                let file = &self.files[i];
                FileRow {
                    rel_path: file.rel_path.clone(),
                    category: file.category.clone(),
                    line_count: clamp(file.line_count),
                    checked: self.checked.contains(&file.rel_path),
                    oversized: self.oversized(file),
                }
            })
            .collect();
        Page {
            offset,
            visible: clamp(visible.len() as u64),
            rows,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn workspace() -> (tempfile::TempDir, Session) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::create_dir_all(root.join("src/app")).unwrap();
        fs::create_dir_all(root.join("docs")).unwrap();
        fs::create_dir_all(root.join("modules/big")).unwrap();
        fs::write(root.join("src/app/main.py"), "print('needle')\n").unwrap();
        fs::write(root.join("src/app/util.ts"), "export const x = 1;\n").unwrap();
        fs::write(root.join("docs/guide.md"), "# Guide\n").unwrap();
        fs::write(root.join("src/long.py"), "x = 1\n".repeat(50)).unwrap();
        fs::write(root.join("modules/big/m.py"), "m = 1\n").unwrap();
        fs::write(root.join("Makefile"), "all:\n").unwrap();
        let session = Session::open(
            &OpenParams {
                root: root.to_string_lossy().into_owned(),
                exclude_paths: "modules/".to_string(),
                transport: "text".to_string(),
                ..Default::default()
            },
            &Cancel::default(),
        )
        .unwrap();
        (dir, session)
    }

    fn filters(max: u32) -> FilterParams {
        FilterParams {
            max_file_lines: max,
            ..Default::default()
        }
    }

    #[test]
    fn excluded_folder_is_never_in_the_catalog() {
        let (_dir, session) = workspace();
        let counts = session.counts();
        assert_eq!(counts.total, 5);
        assert!(session
            .page(0, 100)
            .rows
            .iter()
            .all(|r| !r.rel_path.starts_with("modules")));
        assert_eq!(counts.formats, ["(no extension)", ".md", ".py", ".ts"]);
    }

    #[test]
    fn large_files_start_unchecked_and_toggles_survive_search_changes() {
        let (_dir, mut session) = workspace();
        session.set_filters(filters(40)).unwrap();
        let counts = session.counts();
        assert_eq!(
            (counts.selected, counts.checked, counts.oversized),
            (5, 4, 1)
        );
        session.toggle_file("src/long.py", true);
        session.set_search("app");
        assert_eq!(session.counts().visible, 2);
        session.set_search("");
        assert_eq!(session.counts().checked, 5);
        session.set_format(".py");
        session.set_visible_checked(false);
        assert_eq!(session.counts().checked, 0);
        session.set_format("");
        assert_eq!(session.counts().checked, 3);
        let page = session.page(0, 2);
        assert_eq!((page.visible, page.rows.len()), (5, 2));
    }

    #[test]
    fn filters_compose_and_report_missing_paths() {
        let (_dir, mut session) = workspace();
        session
            .set_filters(FilterParams {
                paths: "src, nope/x.py".to_string(),
                keywords: "NEEDLE".to_string(),
                ..filters(0)
            })
            .unwrap();
        let counts = session.counts();
        assert_eq!(counts.selected, 1);
        assert_eq!(counts.missing_paths, ["nope/x.py"]);
        session
            .set_filters(FilterParams {
                categories: vec!["python".to_string()],
                filename: "LONG".to_string(),
                ..filters(0)
            })
            .unwrap();
        assert_eq!(session.page(0, 10).rows[0].rel_path, "src/long.py");
        session
            .set_filters(FilterParams {
                categories_constrained: true,
                ..filters(0)
            })
            .unwrap();
        assert_eq!(session.counts().selected, 0);
        assert!(session
            .set_filters(FilterParams {
                categories: vec!["cobol".to_string()],
                ..filters(0)
            })
            .is_err());
        let counts = session.counts();
        assert_eq!(
            (counts.selected, counts.checked),
            (0, 0),
            "a rejected filter keeps the previous one"
        );
    }

    #[test]
    fn add_paths_appends_to_the_path_filter() {
        let (_dir, mut session) = workspace();
        session.add_paths(&["docs/guide.md".to_string()]).unwrap();
        session.add_paths(&["Makefile".to_string()]).unwrap();
        let rows: Vec<String> = session
            .page(0, 10)
            .rows
            .into_iter()
            .map(|r| r.rel_path)
            .collect();
        assert_eq!(rows, ["Makefile", "docs/guide.md"]);
    }
}
