//! Text bundles: split files into chunks under the bundle line limit and pack the chunks, as
//! `chunking.py` does, plus `--force-bundle` sampling of large JSON files.

use crate::pyjson;
use crate::redact::{mask_private_keys, redact_text};
use crate::scan::SourceFile;
use crate::text;
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};

pub const BUNDLE_MAX_LINES: usize = 8000;
pub const LARGE_FILE_WARN_LINES: usize = 1500;
pub const LARGE_FILE_SKIP_LINES: usize = 3000;

#[derive(Debug, Clone)]
pub struct FileChunk {
    pub rel_path: String,
    pub category: String,
    pub chunk_index: usize,
    pub chunk_count: usize,
    pub start_line: usize,
    pub end_line: usize,
    pub total_file_lines: usize,
    pub lines: Vec<String>,
    pub encoding: String,
}

/// Lines the Python CLI keeps for a file: decoded lines, or Base64 in 76-character lines.
pub fn source_lines(file: &SourceFile) -> Vec<String> {
    let Some(bytes) = &file.bytes else {
        return Vec::new();
    };
    if file.encoding == "base64" {
        let encoded = crate::select::base64_encode(bytes);
        return encoded
            .as_bytes()
            .chunks(76)
            .map(|c| String::from_utf8_lossy(c).into_owned())
            .collect();
    }
    text::splitlines(&text::decode(bytes))
        .into_iter()
        .map(str::to_string)
        .collect()
}

fn rule() -> String {
    "=".repeat(60)
}

pub fn bundle_header(chunk: &FileChunk) -> String {
    format!(
        "{r}\n===== BEGIN FILE: {} =====\n# category : {}\n# encoding : {}\n# chunk : {}/{}\n# line_range : {}-{}\n# total_lines : {}\n{r}\n",
        chunk.rel_path,
        chunk.category,
        chunk.encoding,
        chunk.chunk_index,
        chunk.chunk_count,
        chunk.start_line,
        chunk.end_line,
        chunk.total_file_lines,
        r = rule()
    )
}

pub fn bundle_footer(chunk: &FileChunk) -> String {
    format!(
        "{r}\n===== END FILE: {} (chunk {}/{}) =====\n{r}\n",
        chunk.rel_path,
        chunk.chunk_index,
        chunk.chunk_count,
        r = rule()
    )
}

pub fn render_chunk_block(chunk: &FileChunk, redact: bool) -> String {
    let mut out = bundle_header(chunk);
    for line in &chunk.lines {
        if redact {
            out.push_str(&redact_text(line));
        } else {
            out.push_str(line);
        }
        out.push('\n');
    }
    out.push_str(&bundle_footer(chunk));
    out
}

/// Bytes a chunk's header and footer can take, with room for the largest numbers (`chunk_frame_bytes`).
fn chunk_frame_bytes(file: &SourceFile) -> usize {
    const TOP: usize = 999_999_999;
    let frame = FileChunk {
        rel_path: file.rel_path.clone(),
        category: file.category.clone(),
        chunk_index: TOP,
        chunk_count: TOP,
        start_line: TOP,
        end_line: TOP,
        total_file_lines: TOP,
        lines: Vec::new(),
        encoding: file.encoding.clone(),
    };
    render_chunk_block(&frame, false).len()
}

fn line_costs(lines: &[String], redact: bool) -> Vec<usize> {
    lines
        .iter()
        .map(|line| {
            1 + if redact {
                redact_text(line).len()
            } else {
                line.len()
            }
        })
        .collect()
}

/// Lines a chunk's header and footer add (`chunk_overhead_lines`).
pub fn chunk_overhead_lines(redact: bool) -> usize {
    let dummy = FileChunk {
        rel_path: "dummy.py".to_string(),
        category: "python".to_string(),
        chunk_index: 1,
        chunk_count: 1,
        start_line: 1,
        end_line: 1,
        total_file_lines: 1,
        lines: vec!["x".to_string()],
        encoding: "text".to_string(),
    };
    text::splitlines(&render_chunk_block(&dummy, redact)).len() - 1
}

fn line_limits_apply(rel_path: &str) -> bool {
    !matches!(
        crate::paths::suffix(crate::paths::name(rel_path))
            .to_lowercase()
            .as_str(),
        ".gz" | ".pdf"
    )
}

fn event(pairs: &[(&str, Value)]) -> Map<String, Value> {
    pairs
        .iter()
        .map(|(k, v)| (k.to_string(), v.clone()))
        .collect()
}

/// `split_into_chunks`: chunks, and the files skipped or warned about. With `max_bytes`, a chunk with its
/// header and footer stays within it; a file with a single line over it cannot be cut and is skipped.
pub fn split_into_chunks(
    files: &[SourceFile],
    max_lines: usize,
    redact: bool,
    max_file_lines: usize,
    max_bytes: Option<usize>,
) -> (Vec<FileChunk>, Vec<Map<String, Value>>) {
    let overhead = chunk_overhead_lines(redact);
    let mut chunks = Vec::new();
    let mut skipped = Vec::new();
    for file in files {
        let mut lines = source_lines(file);
        let total = lines.len();
        if total == 0 {
            continue;
        }
        let limits = line_limits_apply(&file.rel_path);
        if limits && max_file_lines > 0 && total >= max_file_lines {
            skipped.push(event(&[
                ("path", json!(file.rel_path)),
                ("reason", json!("large_file_exceeds_skip_threshold")),
                ("line_count", json!(total)),
                ("threshold", json!(max_file_lines)),
            ]));
            continue;
        }
        if redact {
            // Before cutting: a private key can run from one chunk into the next.
            lines = mask_private_keys(&lines);
        }
        let costs = match max_bytes {
            Some(_) => line_costs(&lines, redact),
            None => vec![0; total],
        };
        let room = max_bytes.map_or(0, |limit| limit.saturating_sub(chunk_frame_bytes(file)));
        if costs.iter().any(|&cost| cost > room) {
            skipped.push(event(&[
                ("path", json!(file.rel_path)),
                ("reason", json!("line_exceeds_max_bytes")),
                ("line_count", json!(total)),
                ("max_bytes", json!(max_bytes)),
            ]));
            continue;
        }
        if limits && total >= LARGE_FILE_WARN_LINES {
            skipped.push(event(&[
                ("path", json!(file.rel_path)),
                ("reason", json!("large_file_warning")),
                ("line_count", json!(total)),
                ("threshold", json!(LARGE_FILE_WARN_LINES)),
            ]));
        }
        let effective = if max_lines > overhead {
            max_lines - overhead
        } else {
            max_lines
        };
        let mut ranges = Vec::new();
        let (mut start, mut size) = (0, 0);
        for (number, cost) in costs.into_iter().enumerate() {
            if number > start && (number - start >= effective || size + cost > room) {
                ranges.push((start, number));
                (start, size) = (number, 0);
            }
            size += cost;
        }
        ranges.push((start, total));
        let count = ranges.len();
        for (i, (start, end)) in ranges.into_iter().enumerate() {
            chunks.push(FileChunk {
                rel_path: file.rel_path.clone(),
                category: file.category.clone(),
                chunk_index: i + 1,
                chunk_count: count,
                start_line: start + 1,
                end_line: end,
                total_file_lines: total,
                lines: lines[start..end].to_vec(),
                encoding: file.encoding.clone(),
            });
        }
    }
    (chunks, skipped)
}

/// `pack_chunks`: bundles of chunks under the line limit and, when given, the byte limit, and chunks too
/// large for any bundle. `first_bundle_bytes` is taken in the first bundle before any chunk (the filetree);
/// when no chunk fits beside it, the first bundle is empty.
pub fn pack_chunks(
    chunks: Vec<FileChunk>,
    max_lines: usize,
    redact: bool,
    max_bytes: Option<usize>,
    first_bundle_bytes: usize,
) -> (Vec<Vec<FileChunk>>, Vec<Map<String, Value>>) {
    let overhead = chunk_overhead_lines(redact);
    let mut bundles = Vec::new();
    let mut skipped = Vec::new();
    let mut current: Vec<FileChunk> = Vec::new();
    let mut current_lines = 0;
    let mut current_bytes = first_bundle_bytes;
    for chunk in chunks {
        let needed = chunk.lines.len() + overhead;
        if needed > max_lines {
            skipped.push(event(&[
                ("path", json!(chunk.rel_path)),
                ("reason", json!("chunk_exceeds_max_lines")),
                ("line_count", json!(chunk.lines.len())),
                ("max_lines", json!(max_lines)),
            ]));
            continue;
        }
        let bytes = max_bytes.map_or(0, |_| render_chunk_block(&chunk, redact).len());
        let over_lines = current_lines + needed > max_lines && !current.is_empty();
        let over_bytes =
            max_bytes.is_some_and(|limit| current_bytes > 0 && current_bytes + bytes > limit);
        if over_lines || over_bytes {
            bundles.push(std::mem::take(&mut current));
            current_lines = 0;
            current_bytes = 0;
        }
        current.push(chunk);
        current_lines += needed;
        current_bytes += bytes;
    }
    if !current.is_empty() {
        bundles.push(current);
    }
    (bundles, skipped)
}

/// `_json_shape` as a comparable key.
fn json_shape(value: &Value) -> String {
    match value {
        Value::Object(map) => {
            let mut items: Vec<(String, String)> = map
                .iter()
                .map(|(k, v)| (k.clone(), json_shape(v)))
                .collect();
            items.sort();
            format!("object{items:?}")
        }
        Value::Array(items) => {
            let mut shapes: Vec<String> = items.iter().map(json_shape).collect();
            shapes.sort();
            shapes.dedup();
            format!("array{shapes:?}")
        }
        Value::Null => "null".to_string(),
        Value::Bool(_) => "bool".to_string(),
        Value::Number(n) if n.is_f64() => "float".to_string(),
        Value::Number(_) => "int".to_string(),
        Value::String(_) => "str".to_string(),
    }
}

/// `_sample_json`: keep `per_shape` representatives of each structure; returns removed and group counts.
fn sample_json(value: &Value, per_shape: usize) -> (Value, usize, usize) {
    match value {
        Value::Array(items) => {
            let mut sampled = Vec::new();
            let mut counts: std::collections::HashMap<String, usize> = Default::default();
            let mut groups = std::collections::HashSet::new();
            let (mut removed, mut child_groups) = (0, 0);
            for item in items {
                let shape = json_shape(item);
                groups.insert(shape.clone());
                let count = counts.entry(shape).or_default();
                if *count >= per_shape {
                    removed += 1;
                    continue;
                }
                *count += 1;
                let (child, r, g) = sample_json(item, per_shape);
                sampled.push(child);
                removed += r;
                child_groups += g;
            }
            (Value::Array(sampled), removed, groups.len() + child_groups)
        }
        Value::Object(map) => {
            let mut preserved = Map::new();
            let mut grouped: Vec<(String, Vec<(&String, &Value)>)> = Vec::new();
            let (mut removed, mut group_count) = (0, 0);
            for (key, item) in map {
                if key == "_meta" {
                    let (child, r, g) = sample_json(item, per_shape);
                    preserved.insert(key.clone(), child);
                    removed += r;
                    group_count += g;
                    continue;
                }
                let shape = json_shape(item);
                match grouped.iter_mut().find(|(s, _)| *s == shape) {
                    Some((_, members)) => members.push((key, item)),
                    None => grouped.push((shape, vec![(key, item)])),
                }
            }
            for (_, members) in grouped {
                group_count += 1;
                for (key, item) in members.iter().take(per_shape) {
                    let (child, r, g) = sample_json(item, per_shape);
                    preserved.insert((*key).clone(), child);
                    removed += r;
                    group_count += g;
                }
                removed += members.len().saturating_sub(per_shape);
            }
            (Value::Object(preserved), removed, group_count)
        }
        other => (other.clone(), 0, 0),
    }
}

/// `force_bundle_json_files`: replace large JSON files with structural samples under the line limit.
pub fn force_bundle_json_files(
    files: Vec<SourceFile>,
    threshold: usize,
) -> (Vec<SourceFile>, Vec<Map<String, Value>>) {
    if threshold == 0 {
        return (files, Vec::new());
    }
    let mut out = Vec::new();
    let mut events = Vec::new();
    for file in files {
        let is_json =
            crate::paths::suffix(crate::paths::name(&file.rel_path)).to_lowercase() == ".json";
        if (file.line_count as usize) < threshold || !is_json {
            out.push(file);
            continue;
        }
        let text = source_lines(&file).join("\n");
        let payload: Value = match serde_json::from_str(&text) {
            Ok(payload) => payload,
            Err(error) => {
                events.push(event(&[
                    ("path", json!(file.rel_path)),
                    ("reason", json!("force_bundle_invalid_json")),
                    ("line_count", json!(file.line_count)),
                    ("threshold", json!(threshold)),
                    (
                        "error",
                        json!(crate::pyjson_error::decode_error(&text)
                            .unwrap_or_else(|| error.to_string())),
                    ),
                ]));
                out.push(file);
                continue;
            }
        };
        let mut replaced = None;
        for per_shape in [5, 4, 3] {
            let (sampled, removed, groups) = sample_json(&payload, per_shape);
            let text = pyjson::dumps_unicode(&sampled, Some(2));
            let line_count = text::splitlines(&text).len();
            if line_count < threshold {
                let bytes = text.into_bytes();
                let details = event(&[
                    ("path", json!(file.rel_path)),
                    ("reason", json!("force_bundled_json_sample")),
                    ("original_line_count", json!(file.line_count)),
                    ("bundled_line_count", json!(line_count)),
                    ("threshold", json!(threshold)),
                    ("representatives_per_shape", json!(per_shape)),
                    ("structure_group_count", json!(groups)),
                    ("removed_member_count", json!(removed)),
                ]);
                replaced = Some((
                    SourceFile {
                        line_count: line_count as u64,
                        size_bytes: bytes.len() as u64,
                        sha256: format!("{:x}", Sha256::digest(&bytes)),
                        bytes: Some(bytes),
                        ..file.clone()
                    },
                    details,
                ));
                break;
            }
        }
        match replaced {
            Some((replacement, details)) => {
                out.push(replacement);
                events.push(details);
            }
            None => {
                events.push(event(&[
                    ("path", json!(file.rel_path)),
                    (
                        "reason",
                        json!("force_bundle_minimum_sample_exceeds_threshold"),
                    ),
                    ("line_count", json!(file.line_count)),
                    ("threshold", json!(threshold)),
                ]));
                out.push(file);
            }
        }
    }
    (out, events)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overhead_matches_python() {
        // len(render_chunk_block(dummy).splitlines()) - 1 in Python is 11.
        assert_eq!(chunk_overhead_lines(false), 11);
    }
}
