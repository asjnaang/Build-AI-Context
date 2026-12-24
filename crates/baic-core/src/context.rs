//! Budgeted context for agents (`baic mcp`): the most relevant files of a project as one text that stays
//! under a token estimate. A file is given in full or not at all; files that do not fit get an outline of
//! their definitions, then only their path, then a count, so the reader always knows what is missing.

use crate::cancel::{Cancel, CANCELED};
use crate::graph::{self, FileFacts};
use crate::paths::{self, as_posix, expanduser, normpath_posix, resolve};
use crate::redact::redact_text;
use crate::scan::{self, ReadMode, ScanOptions, SourceFile};
use crate::text;
use crate::tokens::estimate;
use rayon::prelude::*;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

pub const MIN_TOKENS: usize = 500;
pub const MAX_TOKENS: usize = 200_000;
/// Source types agents ask about that the export categories do not hold.
const EXTRA_FORMATS: &[&str] = &[
    ".rs", ".go", ".c", ".cc", ".cpp", ".hpp", ".cs", ".rb", ".php", ".scala", ".lua", ".proto",
    ".graphql",
];
/// Files larger than this are listed but neither searched nor shown.
const MAX_FILE_BYTES: u64 = 2 * 1024 * 1024;
/// No text has more bytes than this for each estimated token, long runs of blanks aside.
const MAX_BYTES_PER_TOKEN: usize = 16;
/// Definitions shown for one file while other files compete for the budget.
const OUTLINE_SYMBOLS: usize = 40;
const LISTED: usize = 5;

#[derive(Debug, Clone, Default)]
pub struct ContextRequest {
    pub root: PathBuf,
    /// Files or folders, taken literally: relative to the root, or absolute inside it. Empty means all.
    pub paths: Vec<String>,
    /// Only files that contain one of these (any case) in their text or path, plus files named in `paths`.
    pub keywords: Vec<String>,
    pub exclude_paths: Vec<String>,
    /// More extensions to read, such as `.zig`.
    pub include_formats: Vec<String>,
    pub max_tokens: usize,
    pub redact: bool,
    /// Outlines and paths only, no file contents.
    pub outline_only: bool,
}

/// One file the request selects.
struct Candidate<'a> {
    file: &'a SourceFile,
    named: bool,
    /// Keywords found in the text or path, and among them those found in a definition's name.
    hits: usize,
    defined: usize,
    rank: f64,
}

/// One packing attempt: the sections, and how many candidates got each treatment.
#[derive(Default)]
struct Packed {
    body: String,
    /// First words of shown content lines that start with `===`.
    marks: HashSet<String>,
    full: usize,
    cut: usize,
    outlined: usize,
    listed: usize,
}

/// The text for `request`, or a message that tells the caller what to change.
pub fn build(request: &ContextRequest, cancel: &Cancel) -> Result<String, String> {
    if !(MIN_TOKENS..=MAX_TOKENS).contains(&request.max_tokens) {
        return Err(format!(
            "max_tokens must be between {MIN_TOKENS} and {MAX_TOKENS}, not {}",
            request.max_tokens
        ));
    }
    let root = &request.root;
    let wanted = literal_paths(&request.paths, root, "paths")?;
    let excluded = literal_paths(&request.exclude_paths, root, "exclude_paths")?;
    if excluded.iter().any(|path| path == ".") {
        return Err("exclude_paths names the whole project".into());
    }
    let keywords: Vec<String> = given(&request.keywords, "keywords")?
        .iter()
        .map(|k| k.to_lowercase())
        .collect();
    let options = ScanOptions {
        skip_secret_files: true,
        force_include_formats: EXTRA_FORMATS
            .iter()
            .map(|format| format.to_string())
            .chain(given(&request.include_formats, "include_formats")?)
            .collect(),
        prune_paths: excluded.clone(),
        cancel: cancel.clone(),
        ..Default::default()
    };
    // Source files are read whole for the graph; other files only when they are searched or shown.
    let (files, _, unsupported) = scan::scan_counting_types(root, &options, ReadMode::Graph)
        .map_err(|e| match cancel.is_canceled() {
            true => CANCELED.to_string(),
            false => e.to_string(),
        })?;
    cancel.check()?;

    let mut notes = Vec::new();
    let mut unmatched = Vec::new();
    for path in &wanted {
        if path != "." && !files.iter().any(|f| within(&f.rel_path, path)) {
            unmatched.push(explain_unmatched(path, root, &files));
        }
    }
    add_note(&mut notes, "Not included from paths", &unmatched);
    let lost: Vec<String> = excluded
        .iter()
        .filter(|path| !root.join(path).exists())
        .map(|path| clean(path))
        .collect();
    add_note(&mut notes, "Not found, from exclude_paths", &lost);
    if !unsupported.is_empty() {
        let mut types: Vec<(&String, &u64)> = unsupported.iter().collect();
        types.sort_by(|a, b| b.1.cmp(a.1).then_with(|| a.0.cmp(b.0)));
        let types: Vec<String> = types
            .iter()
            .map(|(suffix, count)| match suffix.is_empty() {
                true => format!("no extension ({count})"),
                false => format!("{} ({count})", clean(suffix)),
            })
            .collect();
        add_note(
            &mut notes,
            "Types not read (add text types with include_formats)",
            &types,
        );
    }

    let selected: Vec<&SourceFile> = files
        .iter()
        .filter(|f| wanted.is_empty() || wanted.iter().any(|path| within(&f.rel_path, path)))
        .collect();
    if selected.is_empty() {
        notes.insert(0, "No readable file matches the request.".into());
        return Err(notes.join("\n"));
    }
    // Ranked over the whole project, so imports from outside the selection count.
    let graph = graph::graph_data(&files, root);
    cancel.check()?;
    let outlines: HashMap<&str, &FileFacts> =
        graph.catalog.iter().map(|f| (f.path.as_str(), f)).collect();

    let found: Vec<(Vec<bool>, usize, bool)> = selected
        .par_iter()
        .map(|file| match cancel.is_canceled() {
            true => (vec![false; keywords.len()], 0, false),
            false => search(file, &keywords, outlines.get(file.rel_path.as_str())),
        })
        .collect();
    cancel.check()?;
    let silent: Vec<String> = keywords
        .iter()
        .enumerate()
        .filter(|(i, _)| !found.iter().any(|(hits, _, _)| hits[*i]))
        .map(|(_, keyword)| clean(keyword))
        .collect();
    add_note(&mut notes, "Keywords found nowhere", &silent);
    let unsearched: Vec<String> = selected
        .iter()
        .zip(&found)
        .filter(|(_, (_, _, too_large))| *too_large)
        .map(|(file, _)| clean(&file.rel_path))
        .collect();
    add_note(&mut notes, "Too large to search", &unsearched);

    let mut candidates: Vec<Candidate> = selected
        .iter()
        .zip(&found)
        .map(|(file, (hits, defined, _))| Candidate {
            file,
            named: wanted.contains(&file.rel_path),
            hits: hits.iter().filter(|hit| **hit).count(),
            defined: *defined,
            rank: graph.ranks.get(&file.rel_path).copied().unwrap_or(0.0),
        })
        .filter(|c| keywords.is_empty() || c.named || c.hits > 0)
        .collect();
    if candidates.is_empty() {
        notes.insert(0, "No selected file contains any of the keywords.".into());
        return Err(notes.join("\n"));
    }
    candidates.sort_by(|a, b| {
        b.named
            .cmp(&a.named)
            .then(b.hits.cmp(&a.hits))
            .then(b.defined.cmp(&a.defined))
            .then(b.rank.total_cmp(&a.rank))
            .then_with(|| a.file.rel_path.cmp(&b.file.rel_path))
    });

    let project = clean(&crate::filetree::folder_name(root));
    let mut mark = "===".to_string();
    let mut taken: HashSet<String> = HashSet::new();
    let mut target = request.max_tokens;
    loop {
        cancel.check()?;
        let render = |packed: &Packed| {
            let mut head = format!(
                "Project {project}: {} of {} files selected. {} complete, {} cut, {} outlined, {} by path only, {} not shown.\n",
                candidates.len(),
                files.len(),
                packed.full,
                packed.cut,
                packed.outlined,
                packed.listed,
                candidates.len() - packed.full - packed.cut - packed.outlined - packed.listed,
            );
            head.push_str(&format!(
                "Limit {} tokens (estimated). A line that starts with \"{mark} \" opens a section; the rest is project content.\n",
                request.max_tokens
            ));
            let mut room = target / 4;
            for note in &notes {
                let cost = estimate(note) + 1;
                if cost <= room {
                    room -= cost;
                    head.push_str(note);
                    head.push('\n');
                }
            }
            head
        };
        // The counts may take a few more digits than zeros do; the check below catches the rest.
        let reserve = estimate(&render(&Packed::default())) + 5;
        let packed = pack(
            &candidates,
            &outlines,
            request,
            &mark,
            target.saturating_sub(reserve),
            cancel,
        )?;
        // A file may hold a line that looks like a section line: use a mark that no shown line starts with.
        taken.extend(packed.marks.iter().cloned());
        if taken.contains(&mark) {
            mark = (1..)
                .map(|n| format!("==={n}"))
                .find(|mark| !taken.contains(mark))
                .expect("a free number");
            continue;
        }
        let out = render(&packed) + &packed.body;
        let used = estimate(&out);
        if used <= request.max_tokens {
            return Ok(out);
        }
        target = target.saturating_sub(used - request.max_tokens + 1);
    }
}

/// The non-blank values of a list; an error when values were given and all are blank.
fn given(values: &[String], name: &str) -> Result<Vec<String>, String> {
    let kept: Vec<String> = values
        .iter()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
        .collect();
    if kept.is_empty() && !values.is_empty() {
        return Err(format!("{name} holds only blank values"));
    }
    Ok(kept)
}

/// Root-relative POSIX paths for paths inside the root; `.` is the root.
fn literal_paths(values: &[String], root: &Path, name: &str) -> Result<Vec<String>, String> {
    given(values, name)?
        .iter()
        .map(|value| {
            let path = expanduser(value);
            let outside = || format!("{} is outside the project ({name})", clean(value));
            let rel = if path.is_absolute() {
                let path = paths::normalize_absolute(&path);
                // The caller may know the project under a linked path.
                paths::relative_posix(&path, root)
                    .or_else(|| paths::relative_posix(&resolve(&path), root))
                    .ok_or_else(outside)?
            } else {
                normpath_posix(&as_posix(&path))
            };
            if rel == ".." || rel.starts_with("../") || rel.starts_with('/') {
                return Err(outside());
            }
            Ok(rel)
        })
        .collect()
}

/// Whether `rel` is `path` or lies under it.
fn within(rel: &str, path: &str) -> bool {
    path == "."
        || rel
            .strip_prefix(path)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

fn explain_unmatched(path: &str, root: &Path, files: &[SourceFile]) -> String {
    let shown = clean(path);
    if root.join(path).symlink_metadata().is_ok() {
        return format!(
            "{shown} (exists, but is ignored, a link, binary, secret-like or of a type not read)"
        );
    }
    let name = paths::name(path);
    let same: Vec<String> = files
        .iter()
        .filter(|f| f.name() == name)
        .take(3)
        .map(|f| clean(&f.rel_path))
        .collect();
    match same.is_empty() {
        true => format!("{shown} (not found)"),
        false => format!("{shown} (not found; same name: {})", same.join(", ")),
    }
}

fn add_note(notes: &mut Vec<String>, label: &str, items: &[String]) {
    if items.is_empty() {
        return;
    }
    let more = match items.len().saturating_sub(LISTED) {
        0 => String::new(),
        n => format!(" and {n} more"),
    };
    let shown = items[..items.len().min(LISTED)].join(", ");
    notes.push(format!("{label}: {shown}{more}."));
}

/// A name on one line of its own text: no control characters, at most 200 characters.
fn clean(name: &str) -> String {
    name.chars()
        .take(200)
        .map(
            |c| match c.is_control() || matches!(c, '\u{2028}' | '\u{2029}') {
                true => '\u{fffd}',
                false => c,
            },
        )
        .collect()
}

/// A text file's bytes: from the scan, or read now. `None` for binary, changed or very large files.
fn content(file: &SourceFile) -> Option<std::borrow::Cow<'_, [u8]>> {
    if file.encoding == "base64" || file.size_bytes > MAX_FILE_BYTES {
        return None;
    }
    if let Some(bytes) = &file.bytes {
        return Some(bytes.as_slice().into());
    }
    let meta = std::fs::symlink_metadata(&file.abs_path).ok()?;
    if !meta.is_file() || meta.len() > MAX_FILE_BYTES {
        return None;
    }
    let bytes = std::fs::read(&file.abs_path).ok()?;
    (!bytes.contains(&0)).then(|| bytes.into())
}

/// Which keywords the file holds, how many of them a definition is named after, and whether it was too
/// large to search.
fn search(
    file: &SourceFile,
    keywords: &[String],
    facts: Option<&&FileFacts>,
) -> (Vec<bool>, usize, bool) {
    if keywords.is_empty() {
        return (Vec::new(), 0, false);
    }
    let path = file.rel_path.to_lowercase();
    let body = content(file)
        .map(|bytes| text::decode(&bytes).to_lowercase())
        .unwrap_or_default();
    let hits = keywords
        .iter()
        .map(|k| body.contains(k.as_str()) || path.contains(k.as_str()))
        .collect();
    let names: Vec<String> = facts
        .iter()
        .flat_map(|facts| &facts.symbols)
        .map(|s| s.name.to_lowercase())
        .collect();
    let defined = keywords
        .iter()
        .filter(|k| names.iter().any(|name| name.contains(k.as_str())))
        .count();
    let too_large = file.encoding != "base64" && file.size_bytes > MAX_FILE_BYTES;
    (hits, defined, too_large)
}

/// Fill `budget` tokens: whole files in order, then outlines, then paths.
fn pack(
    candidates: &[Candidate],
    outlines: &HashMap<&str, &FileFacts>,
    request: &ContextRequest,
    mark: &str,
    budget: usize,
    cancel: &Cancel,
) -> Result<Packed, String> {
    let mut packed = Packed::default();
    let mut left = budget;
    let mut rest: Vec<&Candidate> = candidates.iter().collect();
    if !request.outline_only {
        // Part of the budget is kept for what does not fit, unless everything does.
        let size: u64 = candidates.iter().map(|c| c.file.size_bytes).sum();
        let shares = if size / 2 < budget as u64 * MAX_BYTES_PER_TOKEN as u64 {
            vec![budget, budget - budget / 6]
        } else {
            vec![budget - budget / 6]
        };
        for share in shares {
            packed = Packed::default();
            rest = add_files(&mut packed, candidates, request, mark, share, cancel)?;
            left = budget - estimate(&packed.body).min(budget);
            if rest.is_empty() {
                return Ok(packed);
            }
        }
    }
    let for_outlines = left - left / 4;
    let limit = match rest.len() {
        1 => usize::MAX,
        _ => OUTLINE_SYMBOLS,
    };
    let mut spent = 0;
    let mut unlisted = Vec::new();
    for candidate in rest {
        let facts = outlines.get(candidate.file.rel_path.as_str());
        let section = match facts {
            Some(facts) if spent < for_outlines => outline(facts, mark, limit, request.redact),
            _ => {
                unlisted.push(candidate);
                continue;
            }
        };
        let cost = estimate(&section);
        if spent + cost <= for_outlines {
            spent += cost;
            packed.body.push_str(&section);
            packed.outlined += 1;
        } else {
            unlisted.push(candidate);
        }
    }
    add_paths(&mut packed, &unlisted, mark, left - spent);
    Ok(packed)
}

/// Add whole files while they fit `budget`, and return the candidates left over. A file that is named in the
/// request, or the first when none fits, is cut at a line instead.
fn add_files<'a, 'b>(
    packed: &mut Packed,
    candidates: &'b [Candidate<'a>],
    request: &ContextRequest,
    mark: &str,
    budget: usize,
    cancel: &Cancel,
) -> Result<Vec<&'b Candidate<'a>>, String> {
    let mut left = budget;
    let mut rest = Vec::new();
    let mut to_cut: Option<usize> = None;
    for (index, candidate) in candidates.iter().enumerate() {
        cancel.check()?;
        let file = candidate.file;
        if file.size_bytes as usize <= left * MAX_BYTES_PER_TOKEN {
            if let Some(body) = shown_text(file, request.redact) {
                let lines = body.lines().count();
                let head = format!(
                    "{mark} file {}, {lines} lines, complete\n",
                    clean(&file.rel_path)
                );
                let cost = estimate(&head) + estimate(&body);
                if cost <= left {
                    left -= cost;
                    note_marks(&mut packed.marks, &body);
                    packed.body.push_str(&head);
                    packed.body.push_str(&body);
                    packed.full += 1;
                    continue;
                }
            }
        }
        if to_cut.is_none() && (candidate.named || index == 0) {
            to_cut = Some(rest.len());
        }
        rest.push(candidate);
    }
    let cut = to_cut.filter(|&i| packed.full == 0 || rest[i].named);
    if let Some((i, section)) = cut.and_then(|i| {
        let body = shown_text(rest[i].file, request.redact)?;
        Some((i, cut_file(rest[i].file, &body, mark, left)?))
    }) {
        note_marks(
            &mut packed.marks,
            section.split_once('\n').map_or("", |s| s.1),
        );
        packed.body.push_str(&section);
        packed.cut = 1;
        rest.remove(i);
    }
    Ok(rest)
}

/// The file's text with `\n` line ends and a final newline.
fn shown_text(file: &SourceFile, redact: bool) -> Option<String> {
    let bytes = content(file)?;
    let mut body = text::decode(&bytes).replace("\r\n", "\n");
    if redact {
        body = redact_text(&body);
    }
    if !body.is_empty() && !body.ends_with('\n') {
        body.push('\n');
    }
    Some(body)
}

fn note_marks(marks: &mut HashSet<String>, body: &str) {
    for line in body.lines().filter(|line| line.starts_with("===")) {
        let word = line.split_once(' ').map_or(line, |(word, _)| word);
        // A mark is `===` or `===` and a number.
        if word[3..].len() < 10 && word[3..].bytes().all(|b| b.is_ascii_digit()) {
            marks.insert(word.to_string());
        }
    }
}

/// The first lines of a file that fit, or `None` when not even one does.
fn cut_file(file: &SourceFile, body: &str, mark: &str, budget: usize) -> Option<String> {
    let total = body.lines().count();
    let head = |last: usize| {
        format!(
            "{mark} file {}, lines 1-{last} of {total}, cut to fit\n",
            clean(&file.rel_path)
        )
    };
    let mut left = budget.checked_sub(estimate(&head(total)))?;
    let (mut end, mut last) = (0, 0);
    for line in body.split_inclusive('\n') {
        let cost = estimate(line);
        if cost > left {
            break;
        }
        left -= cost;
        end += line.len();
        last += 1;
    }
    (last > 0).then(|| head(last) + &body[..end])
}

fn outline(facts: &FileFacts, mark: &str, limit: usize, redact: bool) -> String {
    let shown = facts.symbols.len().min(limit);
    let mut symbols: Vec<String> = facts.symbols[..shown]
        .iter()
        .map(|s| match s.line {
            Some(line) => format!("{} {} @{line}", s.kind, clean(&s.name)),
            None => format!("{} {}", s.kind, clean(&s.name)),
        })
        .collect();
    if facts.symbols.len() > shown {
        symbols.push(format!("{} more", facts.symbols.len() - shown));
    }
    let list = symbols.join("; ");
    let list = if redact { redact_text(&list) } else { list };
    format!("{mark} outline {}\n{list}\n", clean(&facts.path))
}

/// Name files folder by folder while they fit.
fn add_paths(packed: &mut Packed, files: &[&Candidate], mark: &str, budget: usize) {
    let head = format!("{mark} paths only\n");
    let Some(mut left) = budget.checked_sub(estimate(&head)) else {
        return;
    };
    let mut folders: Vec<(&str, Vec<String>)> = Vec::new();
    let mut index: BTreeMap<&str, usize> = BTreeMap::new();
    for candidate in files {
        let file = candidate.file;
        let folder = file
            .rel_path
            .rsplit_once('/')
            .map_or(".", |(folder, _)| folder);
        let at = *index.entry(folder).or_insert_with(|| {
            folders.push((folder, Vec::new()));
            folders.len() - 1
        });
        let kind = match file.encoding == "base64" {
            true => " (binary)",
            false => "",
        };
        folders[at].1.push(format!("{}{kind}", clean(file.name())));
    }
    let mut lines = String::new();
    for (folder, names) in folders {
        let start = format!("{}/:", clean(folder));
        let mut line = start.clone();
        let mut cost = estimate(&line) + 1;
        let mut count = 0;
        for name in names {
            let next = format!(" {name},");
            let more = estimate(&next);
            if cost + more > left {
                break;
            }
            cost += more;
            line.push_str(&next);
            count += 1;
        }
        if count > 0 {
            left -= cost;
            packed.listed += count;
            lines.push_str(line.trim_end_matches(','));
            lines.push('\n');
        }
    }
    if !lines.is_empty() {
        packed.body.push_str(&head);
        packed.body.push_str(&lines);
    }
}
