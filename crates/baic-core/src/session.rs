//! Selection state for one workspace root (D13): the catalog, the filters, search, format filter, the
//! checked set and the large-file rule. The IDE plugins keep none of this; they call these methods.

use crate::paths::{expanduser, resolve};
use crate::protocol::{FileRow, FilterParams, OpenParams, Page, SessionCounts};
use crate::scan::{self, ReadMode, ScanOptions, SourceFile};
use crate::select;
use crate::text::is_py_space;
use std::collections::HashSet;
use std::path::PathBuf;

/// Most rows one page returns.
pub const PAGE_LIMIT: u32 = 100;

pub struct Session {
    root: PathBuf,
    read_mode: ReadMode,
    files: Vec<SourceFile>,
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
    pub fn open(params: &OpenParams) -> Result<Session, String> {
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
            skip_secret_files: !params.include_secret_files,
            force_ignored_paths: select::expand_explicit_path_inputs(
                std::slice::from_ref(&params.forced_paths),
                &root,
            ),
            force_include_formats: params.force_include_formats.clone(),
            exclude_formats: vec![params.exclude_formats.clone()],
            prune_paths: pruned.clone(),
            only_paths: None,
        };
        let read_mode = if params.transport == "text" {
            ReadMode::Full
        } else {
            ReadMode::Metadata
        };
        let (files, _) = scan::scan(&root, &options, read_mode).map_err(|e| e.to_string())?;
        let mut session = Session {
            root,
            read_mode,
            files,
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

    /// Files to export: checked and still selected by the filters, in path order.
    pub fn checked_files(&self) -> Vec<&SourceFile> {
        self.selected
            .iter()
            .map(|&i| &self.files[i])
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
        let checked = self.checked_files();
        SessionCounts {
            total: clamp(self.files.len() as u64),
            selected: clamp(self.selected.len() as u64),
            visible: clamp(self.visible().count() as u64),
            checked: clamp(checked.len() as u64),
            checked_lines: clamp(checked.iter().map(|f| f.line_count).sum()),
            oversized: clamp(
                self.selected
                    .iter()
                    .filter(|&&i| self.oversized(&self.files[i]))
                    .count() as u64,
            ),
            missing_paths: self.missing.clone(),
            formats,
        }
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
        let session = Session::open(&OpenParams {
            root: root.to_string_lossy().into_owned(),
            exclude_paths: "modules/".to_string(),
            transport: "text".to_string(),
            ..Default::default()
        })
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
        assert_eq!(session.counts().checked, 3);
        session.set_format("");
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
