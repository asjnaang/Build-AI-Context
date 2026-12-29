//! Budgeted context for agents (`baic mcp`): the most relevant files of a project as one text that stays
//! under a token estimate. A file is given in full or not at all; files that do not fit get an outline of
//! their definitions, then only their path, then a count, so the reader always knows what is missing.

use crate::cancel::{Cancel, CANCELED};
use crate::graph::{self, FileFacts};
use crate::paths::{self, as_posix, expanduser, normpath_posix, resolve};
use crate::policy::scan_policy;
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
const BOM: &[u8] = b"\xef\xbb\xbf";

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
    /// Keywords found in the text or path, and among them those in the file's name and in a definition's name.
    hits: usize,
    in_name: usize,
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
    if !root.is_dir() {
        return Err(format!("{} is no longer there", root.display()));
    }
    let wanted = literal_paths(&request.paths, root, "paths")?;
    let excluded = literal_paths(&request.exclude_paths, root, "exclude_paths")?;
    // Answering would show the very files the caller wants out.
    let lost: Vec<String> = excluded
        .iter()
        .filter(|path| !root.join(path).exists())
        .map(|path| clean(path))
        .collect();
    if !lost.is_empty() {
        return Err(format!(
            "Nothing was read, because exclude_paths names what is not there: {}. Give a list of files and folders \
             relative to the project, without wildcards.",
            lost.join(", ")
        ));
    }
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
        skip_worktrees: true,
        cancel: cancel.clone(),
        ..Default::default()
    };
    // Source files are read whole for the graph; other files only when they are searched or shown.
    let scan::CountedScan {
        mut files,
        skipped,
        unsupported,
        skipped_folders,
    } = scan::scan_counting_types(root, &options, ReadMode::Graph).map_err(|e| {
        match cancel.is_canceled() {
            true => CANCELED.to_string(),
            false => e.to_string(),
        }
    })?;
    cancel.check()?;
    // A folder can become a link while the scan runs; what was read through it is not the project's.
    files.retain(|f| f.abs_path.starts_with(root));
    let (secrets, mut files): (Vec<SourceFile>, Vec<SourceFile>) =
        files.into_iter().partition(|f| holds_secrets(&f.rel_path));
    files.par_iter_mut().for_each(prepare);

    let mut notes: Vec<Note> = Vec::new();
    let mut unmatched = Vec::new();
    for path in &wanted {
        if path != "." && !files.iter().any(|f| within(&f.rel_path, path)) {
            unmatched.push(explain_unmatched(path, root, &files));
        }
    }
    add_note(&mut notes, "Not included from paths", &unmatched);
    // Ordinary source can lie in a folder with such a name, and the agent has to know that it was not read.
    let mut skipped_folders: Vec<String> = skipped_folders
        .iter()
        .filter(|path| {
            !path
                .split('/')
                .any(|part| part.starts_with('.') && part != ".github")
        })
        .map(|path| clean(path))
        .collect();
    skipped_folders.sort();
    add_note(
        &mut notes,
        "Folders skipped by their name, not read",
        &skipped_folders,
    );
    let secrets: Vec<String> = secrets.iter().map(|f| clean(&f.rel_path)).collect();
    add_note(&mut notes, "Named like a secret, not read", &secrets);
    let unread: u64 = ["binary", "read_error"]
        .iter()
        .filter_map(|k| skipped.get(*k))
        .sum();
    if unread > 0 {
        let full = format!(
            "Not text (or not UTF-8) or unreadable, though of a type baic reads: {unread}."
        );
        notes.push(Note {
            short: full.clone(),
            full,
        });
    }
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
            "Types not read (the extension of a text type can be added with include_formats)",
            &types,
        );
    }

    let selected: Vec<&SourceFile> = files
        .iter()
        .filter(|f| wanted.is_empty() || wanted.iter().any(|path| within(&f.rel_path, path)))
        .collect();
    if selected.is_empty() {
        return Err(refusal("No readable file matches the request.", &notes));
    }
    // Ranked over the whole project, so imports from outside the selection count.
    let graph = graph::graph_data(&files, root, false, cancel);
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
        .filter(|(_, (_, _, unread))| *unread)
        .map(|(file, _)| clean(&file.rel_path))
        .collect();
    add_note(
        &mut notes,
        "Not searched (binary, unreadable or over 2 MB)",
        &unsearched,
    );

    let mut candidates: Vec<Candidate> = selected
        .iter()
        .zip(&found)
        .map(|(file, (hits, defined, _))| Candidate {
            file,
            named: wanted.contains(&file.rel_path),
            hits: hits.iter().filter(|hit| **hit).count(),
            in_name: {
                let name = file.name().to_lowercase();
                keywords
                    .iter()
                    .filter(|k| name.contains(k.as_str()))
                    .count()
            },
            defined: *defined,
            rank: graph.ranks.get(&file.rel_path).copied().unwrap_or(0.0),
        })
        .filter(|c| keywords.is_empty() || c.named || c.hits > 0)
        .collect();
    if candidates.is_empty() {
        return Err(refusal(
            "No selected file contains any of the keywords.",
            &notes,
        ));
    }
    candidates.sort_by(|a, b| {
        b.named
            .cmp(&a.named)
            .then(b.hits.cmp(&a.hits))
            .then(b.in_name.cmp(&a.in_name))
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
                let cost = estimate(&note.full) + 1;
                // A note is never dropped: when there is no room for the names, the count stays.
                let line = match cost <= room {
                    true => {
                        room -= cost;
                        &note.full
                    }
                    false => &note.short,
                };
                head.push_str(line);
                head.push('\n');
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
            Ok(as_on_disk(rel, root))
        })
        .collect()
}

/// The path as the disk spells it: macOS and Windows find a file in another letter case or accent form, and the
/// scan knows it only by its own name. Links are left alone, so their targets stay untold.
fn as_on_disk(rel: String, root: &Path) -> String {
    let mut place = root.to_path_buf();
    for part in rel.split('/') {
        place.push(part);
        if place.is_symlink() || !place.exists() {
            return rel;
        }
    }
    paths::relative_posix(&resolve(&place), root).unwrap_or(rel)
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
    // What lies behind a link is outside the project, so not even its existence is told.
    let mut place = root.to_path_buf();
    for part in path.split('/') {
        place.push(part);
        if place.is_symlink() {
            return format!("{shown} (is or goes through a link)");
        }
    }
    if place.exists() {
        return format!("{shown} ({})", why_not_read(path, &place));
    }
    if path.contains('*') {
        return format!("{shown} (not found; wildcards are not supported, name the folder)");
    }
    let name = paths::name(path).to_lowercase();
    let same: Vec<String> = files
        .iter()
        .filter(|f| f.name().to_lowercase() == name)
        .take(3)
        .map(|f| clean(&f.rel_path))
        .collect();
    match same.is_empty() {
        true => format!("{shown} (not found)"),
        false => format!("{shown} (not found; same name: {})", same.join(", ")),
    }
}

/// Credential files the export's shorter list does not name. An agent sends what it reads to a model, so this list is
/// wider, and letter case does not matter.
fn holds_secrets(rel: &str) -> bool {
    let name = paths::name(rel).to_lowercase();
    if scan::is_secret_like(&name)
        || name.ends_with(".env")
        || name.ends_with(".tfstate")
        || name.ends_with(".tfvars")
    {
        return true;
    }
    let Some((stem, suffix)) = name.rsplit_once('.') else {
        return false;
    };
    let data = [
        "json",
        "yaml",
        "yml",
        "toml",
        "properties",
        "ini",
        "txt",
        "xml",
        "bak",
    ]
    .contains(&suffix);
    let named = [
        "credentials",
        "secrets",
        "secret",
        "service-account",
        "service_account",
        "serviceaccount",
        "client_secret",
        "id_rsa",
        "id_ed25519",
    ];
    let properties = ["local", "key", "keystore", "signing"];
    data && (named.iter().any(|n| {
        stem == *n
            || stem
                .strip_prefix(n)
                // Layouts and prose are named after what they are about: res/layout/secret_questions.xml.
                .is_some_and(|rest| {
                    rest.starts_with(['-', '_', '.']) && !["xml", "txt"].contains(&suffix)
                })
    }) || suffix == "properties" && properties.contains(&stem)
        || scan::is_secret_like(stem))
}

/// Give the text one kind of line end and no byte order mark, so that outlines and shown lines have the same numbers.
/// Very large files are never shown, so they are not parsed either.
fn prepare(file: &mut SourceFile) {
    let Some(bytes) = &mut file.bytes else {
        return;
    };
    if file.size_bytes > MAX_FILE_BYTES {
        bytes.clear();
    } else if bytes.starts_with(BOM) || bytes.contains(&b'\r') {
        *bytes = plain_text(bytes).into_bytes();
    }
}

fn plain_text(bytes: &[u8]) -> String {
    text::decode(bytes.strip_prefix(BOM).unwrap_or(bytes))
        .replace("\r\n", "\n")
        .replace('\r', "\n")
}

/// Why the scan left out a path that exists.
fn why_not_read(path: &str, place: &Path) -> String {
    let skipped = &scan_policy().excluded_dirs;
    if let Some(folder) = path
        .split('/')
        .find(|part| skipped.iter().any(|d| d == part))
    {
        return format!("in {folder}, which baic always skips");
    }
    if scan::is_secret_like(path) || holds_secrets(path) {
        return "named like a secret, never read".into();
    }
    let name = paths::name(path);
    if place.is_file() && scan::detect_category(name).is_none() {
        return match paths::suffix(name) {
            "" => "not a type baic reads".into(),
            suffix => format!(
                "not a type baic reads by itself; if it is text, add {suffix} to include_formats"
            ),
        };
    }
    "exists, but is ignored, binary or holds nothing baic reads".into()
}

/// Something the caller has to know about its request, in full and as a count.
struct Note {
    full: String,
    short: String,
}

fn add_note(notes: &mut Vec<Note>, label: &str, items: &[String]) {
    if items.is_empty() {
        return;
    }
    let more = match items.len().saturating_sub(LISTED) {
        0 => String::new(),
        n => format!(" and {n} more"),
    };
    let shown = items[..items.len().min(LISTED)].join(", ");
    notes.push(Note {
        full: format!("{label}: {shown}{more}."),
        short: format!("{label}: {}.", items.len()),
    });
}

fn refusal(message: &str, notes: &[Note]) -> String {
    let lines = notes.iter().map(|note| note.full.as_str());
    std::iter::once(message)
        .chain(lines)
        .collect::<Vec<_>>()
        .join("\n")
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

/// Which keywords the file holds, how many of them a definition is named after, and whether its text could
/// not be searched.
fn search(
    file: &SourceFile,
    keywords: &[String],
    facts: Option<&&FileFacts>,
) -> (Vec<bool>, usize, bool) {
    if keywords.is_empty() {
        return (Vec::new(), 0, false);
    }
    let path = file.rel_path.to_lowercase();
    let body = content(file).map(|bytes| text::decode(&bytes).to_lowercase());
    let unread = body.is_none();
    let body = body.unwrap_or_default();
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
    (hits, defined, unread)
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
        let section = outlines
            .get(candidate.file.rel_path.as_str())
            .and_then(|facts| outline(facts, mark, limit, for_outlines - spent, request.redact));
        match section {
            Some(section) => {
                spent += estimate(&section);
                packed.body.push_str(&section);
                packed.outlined += 1;
            }
            None => unlisted.push(candidate),
        }
    }
    add_paths(
        &mut packed,
        &unlisted,
        mark,
        left - spent,
        request.outline_only,
    );
    Ok(packed)
}

/// Add whole files while they fit `budget`, and return the candidates left over. A file named in the request
/// that does not fit is cut at a line in its place; so is the first possible file when nothing fits.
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
    let named = candidates.iter().filter(|c| c.named).count();
    for (index, candidate) in candidates.iter().enumerate() {
        cancel.check()?;
        let file = candidate.file;
        let may_fit = file.size_bytes as usize <= left * MAX_BYTES_PER_TOKEN;
        if !may_fit && !candidate.named {
            rest.push(candidate);
            continue;
        }
        let Some(body) = shown_text(file, request.redact) else {
            rest.push(candidate);
            continue;
        };
        let lines = body.lines().count();
        let state = match request.redact {
            true if shown_text(file, false).is_some_and(|raw| raw.lines().count() != lines) => {
                "complete but for redacted lines, so line numbers differ"
            }
            _ => "complete",
        };
        let head = format!(
            "{mark} file {}, {lines} lines, {state}\n",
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
        // Named files share what is left, and leave half of it when other files were asked for too.
        let share = match candidate.named {
            true if named < candidates.len() => left / (named - index) / 2,
            true => left / (named - index),
            false => 0,
        };
        match cut_file(file, &body, mark, share) {
            Some(section) => left -= packed.add_cut(&section),
            None => rest.push(candidate),
        }
    }
    if packed.full + packed.cut == 0 {
        // The first few are enough: a project where none of them has a line that fits is not text to read.
        for at in 0..rest.len().min(20) {
            let file = rest[at].file;
            let section =
                shown_text(file, request.redact).and_then(|body| cut_file(file, &body, mark, left));
            if let Some(section) = section {
                packed.add_cut(&section);
                rest.remove(at);
                break;
            }
        }
    }
    Ok(rest)
}

impl Packed {
    /// Adds a cut file's section and returns its cost.
    fn add_cut(&mut self, section: &str) -> usize {
        note_marks(
            &mut self.marks,
            section.split_once('\n').map_or("", |s| s.1),
        );
        self.body.push_str(section);
        self.cut += 1;
        estimate(section)
    }
}

/// The file's text with `\n` line ends and a final newline.
fn shown_text(file: &SourceFile, redact: bool) -> Option<String> {
    let bytes = content(file)?;
    let mut body = plain_text(&bytes);
    if redact {
        body = redact_text(&body);
    }
    if !body.is_empty() && !body.ends_with('\n') {
        body.push('\n');
    }
    Some(body)
}

fn note_marks(marks: &mut HashSet<String>, body: &str) {
    // Other characters that some readers show as a line end count too.
    let ends = ['\n', '\u{b}', '\u{c}', '\u{85}', '\u{2028}', '\u{2029}'];
    for line in body.split(ends).filter(|line| line.starts_with("===")) {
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

/// The definitions that fit `budget`, at most `limit`, and how many more there are.
fn outline(
    facts: &FileFacts,
    mark: &str,
    limit: usize,
    budget: usize,
    redact: bool,
) -> Option<String> {
    let head = format!("{mark} outline {}\n", clean(&facts.path));
    let total = facts.symbols.len();
    // Room for the head, the line end and "; 1234 more".
    let mut left = budget.checked_sub(estimate(&head) + 6)?;
    let mut list = String::new();
    let mut shown = 0;
    for symbol in facts.symbols.iter().take(limit) {
        let mut entry = match symbol.line {
            Some(line) => format!("{} {} @{line}", symbol.kind, clean(&symbol.name)),
            None => format!("{} {}", symbol.kind, clean(&symbol.name)),
        };
        if redact {
            entry = redact_text(&entry);
        }
        if shown > 0 {
            entry.insert_str(0, "; ");
        }
        let cost = estimate(&entry);
        if cost > left {
            break;
        }
        left -= cost;
        list.push_str(&entry);
        shown += 1;
    }
    if shown == 0 {
        return None;
    }
    if total > shown {
        list.push_str(&format!("; {} more", total - shown));
    }
    Some(format!("{head}{list}\n"))
}

/// Name files folder by folder while they fit.
fn add_paths(
    packed: &mut Packed,
    files: &[&Candidate],
    mark: &str,
    budget: usize,
    outline_only: bool,
) {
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
        let kind = if file.encoding == "base64" {
            " (binary)"
        } else if file.size_bytes > MAX_FILE_BYTES {
            " (over 2 MB)"
        } else if candidate.named && !outline_only {
            // It would have been cut otherwise.
            " (no line fits, or unreadable)"
        } else {
            ""
        };
        folders[at].1.push(format!("{}{kind}", clean(file.name())));
    }
    let mut lines = String::new();
    for (folder, names) in folders {
        // A folder's name must not look like a section line either.
        let dot = if folder.starts_with("===") { "./" } else { "" };
        let start = format!("{dot}{}/:", clean(folder));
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
