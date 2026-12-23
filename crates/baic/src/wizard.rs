//! The interactive wizard of the Python CLI (`cli_ui.py`): the category and folder tables, the five
//! selection modes, the checkbox lists, the oversized-file question and the "export more?" loop. Prompts
//! read lines from stdin with the same wording. A checkbox list is drawn on the terminal when stdin and
//! stdout are both terminals (keys as in questionary: arrows or j/k, space, a, i, Enter, Ctrl-C);
//! otherwise it falls back to the numbered lists Python prints without questionary.

use crate::console;
use crate::export::Fail;
use baic_core::scan::SourceFile;
use baic_core::select;
use serde_json::{json, Map, Value};
use std::io::{BufRead, IsTerminal, Write};
use std::path::Path;

/// `input(prompt)`: the prompt without a newline, then one line from stdin. End of input is Python's
/// EOFError.
pub fn input(prompt: &str) -> Result<String, Fail> {
    print!("{prompt}");
    let _ = std::io::stdout().flush();
    let mut line = String::new();
    let read = std::io::stdin()
        .lock()
        .read_line(&mut line)
        .map_err(|e| Fail::Unexpected(e.to_string()))?;
    if read == 0 {
        return Err(Fail::Unexpected("EOF when reading a line".into()));
    }
    while line.ends_with('\n') || line.ends_with('\r') {
        line.pop();
    }
    Ok(line)
}

fn interactive_terminal() -> bool {
    std::io::stdin().is_terminal() && std::io::stdout().is_terminal()
}

/// `ask_choice`.
fn ask_choice(prompt: &str, valid: &[&str], default: Option<&str>) -> Result<String, Fail> {
    loop {
        let mut suffix = format!(" [{}]", valid.join("/"));
        if let Some(d) = default {
            suffix.push_str(&format!(" (default: {d})"));
        }
        let raw = input(&format!("{prompt}{suffix}: "))?.trim().to_lowercase();
        if raw.is_empty() {
            if let Some(d) = default {
                return Ok(d.to_string());
            }
        }
        if let Some(choice) = valid.iter().find(|c| c.to_lowercase() == raw) {
            return Ok(choice.to_string());
        }
        println!("Please choose one of: {}", valid.join(", "));
    }
}

/// `parse_csv_input`.
fn csv(raw: &str) -> Vec<String> {
    raw.split(',')
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty())
        .collect()
}

fn description(category: &str) -> String {
    baic_core::policy::policy()["categoryDescriptions"][category]
        .as_str()
        .unwrap_or(category)
        .to_string()
}

struct Stats {
    files: u64,
    lines: u64,
    bytes: u64,
}

/// `summarize_by_category`, sorted by category.
fn by_category(files: &[SourceFile]) -> Vec<(String, Stats)> {
    let mut map: std::collections::BTreeMap<String, Stats> = Default::default();
    for f in files {
        let s = map.entry(f.category.clone()).or_insert(Stats {
            files: 0,
            lines: 0,
            bytes: 0,
        });
        s.files += 1;
        s.lines += f.line_count;
        s.bytes += f.size_bytes;
    }
    map.into_iter().collect()
}

/// `summarize_top_folders(files, 15)`: `render_folder_table` passes its row limit as the folder depth.
fn top_folders(files: &[SourceFile]) -> Vec<(String, u64, u64)> {
    let mut map: std::collections::HashMap<String, (u64, u64)> = Default::default();
    for f in files {
        let parts: Vec<&str> = f.rel_path.split('/').take(15).collect();
        let folder = if parts.len() > 1 {
            parts[..parts.len() - 1].join("/")
        } else {
            ".".to_string()
        };
        let e = map.entry(folder).or_insert((0, 0));
        e.0 += 1;
        e.1 += f.line_count;
    }
    let mut rows: Vec<(String, u64, u64)> = map.into_iter().map(|(k, (a, b))| (k, a, b)).collect();
    rows.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    rows
}

/// Python's `round` (half to even) for `ratio * remaining / total` in Rich's `ratio_reduce`.
fn round_half_even(x: f64) -> i64 {
    let r = x.round();
    if (x - x.trunc()).abs() == 0.5 {
        let t = x.trunc();
        if (t as i64) % 2 == 0 {
            t as i64
        } else {
            r as i64
        }
    } else {
        r as i64
    }
}

/// `rich._ratio.ratio_reduce`.
fn ratio_reduce(total: i64, ratios: &[i64], maximums: &[i64], values: &[i64]) -> Vec<i64> {
    let ratios: Vec<i64> = ratios
        .iter()
        .zip(maximums)
        .map(|(r, m)| if *m != 0 { *r } else { 0 })
        .collect();
    let mut total_ratio: i64 = ratios.iter().sum();
    if total_ratio == 0 {
        return values.to_vec();
    }
    let mut remaining = total;
    let mut out = Vec::new();
    for ((ratio, maximum), value) in ratios.iter().zip(maximums).zip(values) {
        if *ratio != 0 && total_ratio > 0 {
            let distributed = (*maximum).min(round_half_even(
                *ratio as f64 * remaining as f64 / total_ratio as f64,
            ));
            out.push(value - distributed);
            remaining -= distributed;
            total_ratio -= ratio;
        } else {
            out.push(*value);
        }
    }
    out
}

/// `Table._collapse_widths` followed by the even reduction Rich falls back to.
fn fit_widths(mut widths: Vec<i64>, max_width: i64) -> Vec<i64> {
    let mut total: i64 = widths.iter().sum();
    let mut excess = total - max_width;
    while total > 0 && excess > 0 {
        let max_column = *widths.iter().max().unwrap_or(&0);
        let second = widths
            .iter()
            .map(|w| if *w != max_column { *w } else { 0 })
            .max()
            .unwrap_or(0);
        let difference = max_column - second;
        let ratios: Vec<i64> = widths.iter().map(|w| i64::from(*w == max_column)).collect();
        if difference == 0 {
            break;
        }
        let max_reduce = vec![excess.min(difference); widths.len()];
        widths = ratio_reduce(excess, &ratios, &max_reduce, &widths);
        total = widths.iter().sum();
        excess = total - max_width;
    }
    if total > max_width {
        let excess = total - max_width;
        let ones = vec![1; widths.len()];
        widths = ratio_reduce(excess, &ones, &widths.clone(), &widths);
    }
    widths
}

/// A Rich `Table` with the default heavy-head box, as Rich draws it, columns narrowed and cells wrapped
/// when the table is wider than the console.
fn table(title: &str, headers: &[&str], right: &[bool], rows: &[Vec<String>]) {
    let cells = |s: &str| s.chars().count();
    let mut natural: Vec<i64> = headers.iter().map(|h| cells(h) as i64 + 2).collect();
    for row in rows {
        for (i, cell) in row.iter().enumerate() {
            natural[i] = natural[i].max(cells(cell) as i64 + 2);
        }
    }
    let borders = headers.len() as i64 + 1;
    let max_width = console::width() as i64 - borders;
    let widths: Vec<usize> = if natural.iter().sum::<i64>() > max_width {
        fit_widths(natural, max_width)
    } else {
        natural
    }
    .into_iter()
    .map(|w| (w - 2).max(1) as usize)
    .collect();
    let total: usize = widths.iter().map(|w| w + 2).sum::<usize>() + widths.len() + 1;
    for line in console::wrap(title, total) {
        let line = line.trim_end();
        let left = (total.saturating_sub(cells(line))) / 2;
        let right_pad = total.saturating_sub(cells(line) + left);
        println!("{}{line}{}", " ".repeat(left), " ".repeat(right_pad));
    }
    let rule = |l: &str, m: &str, r: &str, fill: &str| {
        let parts: Vec<String> = widths.iter().map(|w| fill.repeat(w + 2)).collect();
        println!("{l}{}{r}", parts.join(m));
    };
    let row_lines = |row: &[String], bar: &str| {
        let wrapped: Vec<Vec<String>> = row
            .iter()
            .enumerate()
            .map(|(i, c)| {
                console::wrap(c, widths[i])
                    .into_iter()
                    .map(|l| l.trim_end().to_string())
                    .collect()
            })
            .collect();
        let height = wrapped.iter().map(Vec::len).max().unwrap_or(1);
        for n in 0..height {
            let parts: Vec<String> = wrapped
                .iter()
                .enumerate()
                .map(|(i, lines)| {
                    let c = lines.get(n).map(String::as_str).unwrap_or("");
                    let pad = widths[i].saturating_sub(cells(c));
                    if right[i] {
                        format!(" {}{c} ", " ".repeat(pad))
                    } else {
                        format!(" {c}{} ", " ".repeat(pad))
                    }
                })
                .collect();
            println!("{bar}{}{bar}", parts.join(bar));
        }
    };
    rule("┏", "┳", "┓", "━");
    // Header cells follow their column's justification, as in Rich.
    let header_cells: Vec<String> = headers.iter().map(|h| h.to_string()).collect();
    row_lines(&header_cells, "┃");
    rule("┡", "╇", "┩", "━");
    for row in rows {
        row_lines(row, "│");
    }
    rule("└", "┴", "┘", "─");
}

/// `render_category_table` and `render_folder_table`.
pub fn render_tables(files: &[SourceFile]) {
    let rows: Vec<Vec<String>> = by_category(files)
        .into_iter()
        .map(|(cat, s)| {
            vec![
                description_cell(&cat).0,
                description_cell(&cat).1,
                s.files.to_string(),
                s.lines.to_string(),
                s.bytes.to_string(),
            ]
        })
        .collect();
    table(
        "Detected source files by category",
        &["Category", "Description", "Files", "Lines", "Bytes"],
        &[false, false, true, true, true],
        &rows,
    );
    let rows: Vec<Vec<String>> = top_folders(files)
        .into_iter()
        .take(15)
        .map(|(folder, n, lines)| vec![folder, n.to_string(), lines.to_string()])
        .collect();
    table(
        "Top folders (showing first 15)",
        &["Folder", "Files", "Lines"],
        &[false, true, true],
        &rows,
    );
}

fn description_cell(category: &str) -> (String, String) {
    (category.to_string(), description(category))
}

fn render_selection_modes() {
    let modes = [
        ("1", "all", "Export everything supported"),
        (
            "2",
            "category",
            "Pick categories (python, typescript, etc.)",
        ),
        ("3", "path", "Pick files/folders by path"),
        ("4", "mixed", "Categories + paths + name filters"),
        ("5", "keyword", "Search by keywords in file content"),
    ];
    println!("\n{}", "=".repeat(75));
    println!("{:^75}", "Selection modes");
    println!("{}", "=".repeat(75));
    for (num, name, desc) in modes {
        println!("│ {num}) {name:<12} -> {desc:<57} │");
    }
    println!("{}", "─".repeat(75));
}

/// A questionary checkbox. `None` when cancelled (Ctrl-C), as `.ask()` returns.
fn checkbox(
    message: &str,
    titles: &[String],
    checked: &[bool],
) -> Result<Option<Vec<usize>>, Fail> {
    use crossterm::event::{read, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
    use crossterm::{cursor, execute, terminal};
    let mut state = checked.to_vec();
    let mut at = 0usize;
    let mut out = std::io::stdout();
    let hint = "(Use arrow keys to move, <space> to select, <a> to toggle, <i> to invert)";
    terminal::enable_raw_mode().map_err(|e| Fail::Unexpected(e.to_string()))?;
    let result = (|| -> std::io::Result<Option<Vec<usize>>> {
        let draw = |out: &mut std::io::Stdout,
                    state: &[bool],
                    at: usize,
                    first: bool|
         -> std::io::Result<()> {
            if !first {
                execute!(out, cursor::MoveUp(titles.len() as u16))?;
            }
            execute!(
                out,
                cursor::MoveToColumn(0),
                terminal::Clear(terminal::ClearType::FromCursorDown)
            )?;
            write!(out, "? {message} {hint}\r\n")?;
            for (i, title) in titles.iter().enumerate() {
                let pointer = if i == at { "»" } else { " " };
                let mark = if state[i] { "●" } else { "○" };
                if i + 1 == titles.len() {
                    write!(out, "{pointer} {mark} {title}")?;
                } else {
                    write!(out, "{pointer} {mark} {title}\r\n")?;
                }
            }
            out.flush()
        };
        draw(&mut out, &state, at, true)?;
        loop {
            let Event::Key(KeyEvent {
                code,
                modifiers,
                kind,
                ..
            }) = read()?
            else {
                continue;
            };
            if kind == KeyEventKind::Release {
                continue;
            }
            match code {
                KeyCode::Char('c') if modifiers.contains(KeyModifiers::CONTROL) => return Ok(None),
                KeyCode::Up | KeyCode::Char('k') => at = (at + titles.len() - 1) % titles.len(),
                KeyCode::Down | KeyCode::Char('j') => at = (at + 1) % titles.len(),
                KeyCode::Char(' ') => state[at] = !state[at],
                KeyCode::Char('a') => {
                    let all = state.iter().all(|s| *s);
                    state.iter_mut().for_each(|s| *s = !all);
                }
                KeyCode::Char('i') => state.iter_mut().for_each(|s| *s = !*s),
                KeyCode::Enter => {
                    return Ok(Some(
                        state
                            .iter()
                            .enumerate()
                            .filter(|(_, s)| **s)
                            .map(|(i, _)| i)
                            .collect(),
                    ))
                }
                _ => continue,
            }
            draw(&mut out, &state, at, false)?;
        }
    })();
    let _ = terminal::disable_raw_mode();
    let _ = execute!(
        out,
        cursor::MoveUp(titles.len() as u16),
        cursor::MoveToColumn(0),
        terminal::Clear(terminal::ClearType::FromCursorDown)
    );
    match result {
        Ok(Some(picked)) => {
            let count = picked.len();
            println!(
                "\r? {message} done ({count} selection{})",
                if count == 1 { "" } else { "s" }
            );
            Ok(Some(picked))
        }
        Ok(None) => {
            println!("\r? {message} (cancelled)");
            Ok(None)
        }
        Err(e) => Err(Fail::Unexpected(e.to_string())),
    }
}

/// `_confirm_file_selection`: `(selected, confirmed)`.
fn confirm_selection(files: Vec<SourceFile>) -> Result<(Vec<SourceFile>, bool), Fail> {
    if files.is_empty() {
        return Ok((files, true));
    }
    if interactive_terminal() {
        let titles: Vec<String> = files.iter().map(|f| f.rel_path.clone()).collect();
        return Ok(
            match checkbox(
                "Select files to include (deselect any that are unnecessary):",
                &titles,
                &vec![true; files.len()],
            )? {
                None => (Vec::new(), false),
                Some(picked) => (picked.into_iter().map(|i| files[i].clone()).collect(), true),
            },
        );
    }
    let mut indexed = files;
    loop {
        println!("\nCurrently selected ({} file(s)):", indexed.len());
        for (i, f) in indexed.iter().enumerate() {
            println!("  {:>4}. {}", i + 1, f.rel_path);
        }
        println!();
        println!("Enter file number(s) to toggle (include/exclude),");
        println!("'a' to toggle all, 'd' to deselect all, 'c' to confirm, or 'q' to cancel:");
        let raw = input("  > ")?.trim().to_lowercase();
        match raw.as_str() {
            "c" | "" => return Ok((indexed, true)),
            "q" => return Ok((Vec::new(), false)),
            "a" => {
                indexed.clear();
                println!("All files deselected. Type 'c' to confirm or add files back by number.");
                continue;
            }
            "d" => {
                indexed.clear();
                println!("All files deselected.");
                continue;
            }
            _ => {}
        }
        let mut toggled = false;
        for part in raw.replace(',', " ").split_whitespace() {
            if !part.chars().all(|c| c.is_ascii_digit()) {
                continue;
            }
            let idx: usize = part.parse().unwrap_or(0);
            if (1..=indexed.len()).contains(&idx) {
                toggled = true;
                let removed = indexed.remove(idx - 1);
                println!("  Toggled off: {}", removed.rel_path);
            } else {
                println!(
                    "  Number {idx} is out of range (1-{}), ignored.",
                    indexed.len()
                );
            }
        }
        if !toggled {
            println!("No valid numbers entered. Try again.");
        }
    }
}

/// `select_categories_interactive`.
fn select_categories(files: &[SourceFile]) -> Result<Vec<String>, Fail> {
    let summary = by_category(files);
    let categories: Vec<String> = summary.iter().map(|(c, _)| c.clone()).collect();
    if categories.is_empty() {
        return Ok(Vec::new());
    }
    let display: Vec<String> = summary
        .iter()
        .enumerate()
        .map(|(i, (cat, s))| {
            format!(
                "{}) {cat:<15} ({}) - {} files, {} lines",
                i + 1,
                description(cat),
                s.files,
                s.lines
            )
        })
        .collect();
    if interactive_terminal() {
        let picked = checkbox(
            "Select categories to include:",
            &display,
            &vec![false; display.len()],
        )?
        .unwrap_or_default();
        return Ok(picked.into_iter().map(|i| categories[i].clone()).collect());
    }
    println!("\nDetected categories:");
    for line in &display {
        println!("  {line}");
    }
    println!("\nEnter category numbers (comma-separated) or category names (comma-separated).");
    println!("Press Enter to select all categories.");
    let raw = input("Selection: ")?.trim().to_string();
    if raw.is_empty() {
        return Ok(categories);
    }
    let mut picked: Vec<String> = Vec::new();
    for part in raw.replace(',', " ").split_whitespace() {
        let found = if part.chars().all(|c| c.is_ascii_digit()) {
            let idx: usize = part.parse().unwrap_or(0);
            (1..=categories.len())
                .contains(&idx)
                .then(|| categories[idx - 1].clone())
        } else if categories.iter().any(|c| c == part) {
            Some(part.to_string())
        } else {
            categories
                .iter()
                .find(|c| c.to_lowercase() == part.to_lowercase())
                .cloned()
        };
        if let Some(cat) = found {
            if !picked.contains(&cat) {
                picked.push(cat);
            }
        }
    }
    Ok(picked)
}

/// `interactive_select_files`: the selected files and `selection_metadata`.
pub fn select_files(
    all_files: &[SourceFile],
    root: &Path,
) -> Result<(Vec<SourceFile>, Map<String, Value>), Fail> {
    render_selection_modes();
    let mode = ask_choice(
        "Choose selection mode",
        &["1", "2", "3", "4", "5"],
        Some("1"),
    )?;
    let mut meta = Map::new();
    meta.insert("selection_mode".into(), json!(""));
    meta.insert("selected_categories".into(), json!([]));
    meta.insert("selected_paths".into(), json!([]));
    meta.insert("name_filters".into(), json!([]));
    meta.insert("missing_paths".into(), json!([]));
    let mut selected: Vec<SourceFile> = Vec::new();
    match mode.as_str() {
        "1" => {
            selected = all_files.to_vec();
            meta.insert("selection_mode".into(), json!("all"));
        }
        "2" => {
            let categories = select_categories(all_files)?;
            let picked: Vec<SourceFile> = all_files
                .iter()
                .filter(|f| categories.contains(&f.category))
                .cloned()
                .collect();
            meta.insert("selection_mode".into(), json!("category"));
            meta.insert("selected_categories".into(), json!(categories));
            let (files, confirmed) = confirm_selection(picked)?;
            if !confirmed {
                return Ok((Vec::new(), meta));
            }
            selected = files;
        }
        "3" => {
            let raw = input("Enter paths (comma/space-separated): ")?;
            let prefixes = select::parse_intelligent_input(&raw, all_files, root);
            let (picked, _, _) = select::filter_files_by_paths(all_files, root, &prefixes);
            let firsts: std::collections::HashSet<&str> = picked
                .iter()
                .map(|f| f.rel_path.split('/').next().unwrap_or_default())
                .collect();
            // Python builds this from a set, so its order varies between runs; sorted here.
            let mut missing: Vec<String> = prefixes
                .iter()
                .filter(|p| !firsts.contains(p.as_str()))
                .cloned()
                .collect::<std::collections::BTreeSet<_>>()
                .into_iter()
                .collect();
            missing.dedup();
            meta.insert("selection_mode".into(), json!("path"));
            meta.insert("selected_paths".into(), json!(prefixes));
            meta.insert("missing_paths".into(), json!(missing));
            let (files, confirmed) = confirm_selection(picked)?;
            if !confirmed {
                return Ok((Vec::new(), meta));
            }
            selected = files;
        }
        "4" => {
            let categories = csv(&input(
                "Enter categories (comma-separated, or press Enter for all): ",
            )?);
            let categories = if categories.is_empty() {
                Vec::new()
            } else {
                select::normalize_categories(&categories)
            };
            let paths_input = input("Enter paths (comma-separated, or press Enter for all): ")?;
            let prefixes = if paths_input.is_empty() {
                Vec::new()
            } else {
                select::parse_intelligent_input(&paths_input, all_files, root)
            };
            let filters = csv(&input(
                "Enter name filters (comma-separated, or press Enter): ",
            )?);
            let mut picked: Vec<SourceFile> = if categories.is_empty() {
                all_files.to_vec()
            } else {
                all_files
                    .iter()
                    .filter(|f| categories.contains(&f.category))
                    .cloned()
                    .collect()
            };
            if !prefixes.is_empty() {
                picked = select::filter_files_by_paths(&picked, root, &prefixes).0;
            }
            if !filters.is_empty() {
                picked.retain(|f| {
                    let name = baic_core::paths::name(&f.rel_path).to_lowercase();
                    filters.iter().any(|nf| name.contains(&nf.to_lowercase()))
                });
            }
            meta.insert("selection_mode".into(), json!("mixed"));
            meta.insert("selected_categories".into(), json!(categories));
            meta.insert("selected_paths".into(), json!(prefixes));
            meta.insert("name_filters".into(), json!(filters));
            let (files, confirmed) = confirm_selection(picked)?;
            if !confirmed {
                return Ok((Vec::new(), meta));
            }
            selected = files;
        }
        _ => {
            let keywords = csv(&input("Enter keywords to search in file content: ")?);
            if !keywords.is_empty() {
                let full = all_files.iter().all(|f| f.bytes.is_some());
                let (matched, found) = select::filter_files_by_keywords(all_files, &keywords, full);
                if matched.is_empty() {
                    println!("No files matched the keywords.");
                } else if interactive_terminal() {
                    let titles: Vec<String> = matched.iter().map(|f| f.rel_path.clone()).collect();
                    if let Some(picked) = checkbox(
                        "Selected list of files(You can deselect if any files are unecessary):",
                        &titles,
                        &vec![true; matched.len()],
                    )? {
                        selected = picked.into_iter().map(|i| matched[i].clone()).collect();
                        meta.insert("selection_mode".into(), json!("keyword"));
                        meta.insert("name_filters".into(), json!(keywords));
                    }
                } else {
                    println!(
                        "\nFound {} files containing {}",
                        matched.len(),
                        py_list(&found)
                    );
                    for f in &matched {
                        println!("  {}", f.rel_path);
                    }
                    let (files, confirmed) = confirm_selection(matched)?;
                    if confirmed && !files.is_empty() {
                        meta.insert("selection_mode".into(), json!("keyword"));
                        meta.insert("name_filters".into(), json!(keywords));
                    }
                    selected = if confirmed { files } else { Vec::new() };
                }
            }
        }
    }
    Ok((selected, meta))
}

fn py_list(items: &[String]) -> String {
    let quoted: Vec<String> = items
        .iter()
        .map(|s| {
            if s.contains('\'') && !s.contains('"') {
                format!("\"{s}\"")
            } else {
                format!("'{}'", s.replace('\\', "\\\\").replace('\'', "\\'"))
            }
        })
        .collect();
    format!("[{}]", quoted.join(", "))
}

/// `select_oversized_files_for_inclusion`: files over `--max-file-lines` that the user includes anyway.
pub fn select_oversized(
    files: &[SourceFile],
    skipped_items: &[Value],
) -> Result<Vec<SourceFile>, Fail> {
    let oversized: std::collections::HashSet<&str> = skipped_items
        .iter()
        .filter(|i| i.get("reason") == Some(&json!("large_file_exceeds_skip_threshold")))
        .filter_map(|i| i.get("path").and_then(Value::as_str))
        .collect();
    let candidates: Vec<&SourceFile> = files
        .iter()
        .filter(|f| oversized.contains(f.rel_path.as_str()))
        .collect();
    if candidates.is_empty() {
        return Ok(Vec::new());
    }
    println!("\nThe following files exceed --max-file-lines and will be excluded:");
    for (i, f) in candidates.iter().enumerate() {
        println!("  {}. {} ({} lines)", i + 1, f.rel_path, f.line_count);
    }
    if interactive_terminal() {
        let titles: Vec<String> = candidates
            .iter()
            .map(|f| format!("{} ({} lines)", f.rel_path, f.line_count))
            .collect();
        let picked = checkbox(
            "Select files to include anyway (Enter keeps all excluded):",
            &titles,
            &vec![false; titles.len()],
        )?
        .unwrap_or_default();
        return Ok(picked.into_iter().map(|i| candidates[i].clone()).collect());
    }
    println!("Enter numbers to include, separated by commas or spaces.");
    let raw = input("Press Enter to keep all excluded: ")?
        .trim()
        .to_string();
    let mut picked: Vec<SourceFile> = Vec::new();
    for token in raw.replace(',', " ").split_whitespace() {
        if token.chars().all(|c| c.is_ascii_digit()) {
            let idx: usize = token.parse().unwrap_or(0);
            if (1..=candidates.len()).contains(&idx) {
                let f = candidates[idx - 1];
                if !picked.iter().any(|p| p.rel_path == f.rel_path) {
                    picked.push(f.clone());
                }
            }
        }
    }
    Ok(picked)
}
