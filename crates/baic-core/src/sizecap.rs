//! Keep every generated text output at or under the upload size cap, as `sizecap.py` does: an output that
//! fits is written whole; a larger one becomes self-describing parts, each repeating the header and adding
//! `part: i/N`, with every part but the last between [`MIN_PART_BYTES`] and [`MAX_OUTPUT_BYTES`].

use std::path::{Path, PathBuf};

pub const MAX_OUTPUT_BYTES: usize = 19_900_000;
pub const MIN_PART_BYTES: usize = 19_700_000;
/// `--no-split`: no size limit, so every output stays whole.
pub const NO_LIMIT: usize = usize::MAX;
const PART_DIGITS: usize = 999_999;

/// A heading and its blocks; each block is one or more lines.
pub type Section = (String, Vec<String>);

/// A JSON list section: its key and items.
pub type JsonSection = (String, Vec<serde_json::Value>);

/// Header lines, then each section as a blank line, its heading and its blocks.
pub fn render_unsplit(header: &[String], sections: &[Section]) -> String {
    let mut lines: Vec<&str> = header.iter().map(String::as_str).collect();
    for (heading, blocks) in sections {
        lines.push("");
        lines.push(heading);
        lines.extend(blocks.iter().map(String::as_str));
    }
    lines.join("\n")
}

/// Cut an oversized multi-line block at line ends, repeating its first line.
fn split_block(block: &str, limit: usize) -> Vec<String> {
    let mut lines = block.split('\n');
    let head = lines.next().unwrap_or_default();
    let mut pieces = Vec::new();
    let mut current = vec![head];
    let mut size = head.len();
    for line in lines {
        let cost = line.len() + 1;
        if current.len() > 1 && size + cost > limit {
            pieces.push(current.join("\n"));
            current = vec![head];
            size = head.len();
        }
        current.push(line);
        size += cost;
    }
    pieces.push(current.join("\n"));
    pieces
}

/// `split_text`: the output whole if it fits, else size-capped parts.
pub fn split_text(
    header: &[String],
    sections: &[Section],
    max_bytes: Option<usize>,
    min_bytes: Option<usize>,
) -> Vec<String> {
    let high = max_bytes.unwrap_or(MAX_OUTPUT_BYTES);
    let low = min_bytes.unwrap_or(MIN_PART_BYTES).min(high);
    let whole = render_unsplit(header, sections);
    if whole.len() <= high {
        return vec![whole];
    }
    let base = header.join("\n").len() + 1 + format!("part: {PART_DIGITS}/{PART_DIGITS}").len();
    let piece_limit = (high as i64 - base as i64 - 64)
        .min(high as i64 - low as i64 - 64)
        .max(1) as usize;
    let mut parts: Vec<Vec<(usize, String)>> = Vec::new();
    let mut current: Vec<(usize, String)> = Vec::new();
    let mut size = base;
    let mut open_section: Option<usize> = None;
    for (index, (heading, blocks)) in sections.iter().enumerate() {
        let heading_cost = 2 + heading.len();
        for block in blocks {
            let pieces = if block.len() > piece_limit {
                split_block(block, piece_limit)
            } else {
                vec![block.clone()]
            };
            for piece in pieces {
                let mut cost = 1
                    + piece.len()
                    + if open_section == Some(index) {
                        0
                    } else {
                        heading_cost
                    };
                if !current.is_empty() && size + cost > high {
                    parts.push(std::mem::take(&mut current));
                    size = base;
                    cost = 1 + piece.len() + heading_cost;
                }
                current.push((index, piece));
                size += cost;
                open_section = Some(index);
            }
        }
    }
    if !current.is_empty() || parts.is_empty() {
        parts.push(current);
    }
    let total = parts.len();
    parts
        .into_iter()
        .enumerate()
        .map(|(number, part)| {
            let mut lines: Vec<String> = header.to_vec();
            lines.push(format!("part: {}/{total}", number + 1));
            let mut last: Option<usize> = None;
            for (index, piece) in part {
                if last != Some(index) {
                    lines.push(String::new());
                    lines.push(sections[index].0.clone());
                    last = Some(index);
                }
                lines.push(piece);
            }
            lines.join("\n")
        })
        .collect()
}

/// Bytes an item adds as one element of an `indent=2` list nested `indent` deep.
fn item_cost(item: &serde_json::Value, indent: usize) -> usize {
    let text = crate::pyjson::dumps(item, Some(2));
    text.len() + indent * (text.matches('\n').count() + 1) + 2
}

/// Cut a catalog entry with very many symbols into entries for the same path.
fn split_item(item: &serde_json::Value, limit: usize) -> Vec<serde_json::Value> {
    use serde_json::Value;
    let Some(symbols) = item.get("symbols").and_then(Value::as_array) else {
        return vec![item.clone()];
    };
    let Value::Object(map) = item else {
        return vec![item.clone()];
    };
    let with = |list: Vec<Value>| {
        let mut entry = serde_json::Map::new();
        for (key, value) in map {
            if key != "symbols" {
                entry.insert(key.clone(), value.clone());
            }
        }
        entry.insert("symbols".to_string(), Value::Array(list));
        Value::Object(entry)
    };
    let empty_cost = item_cost(&with(Vec::new()), 4);
    let mut pieces = Vec::new();
    let mut current: Vec<Value> = Vec::new();
    let mut size = empty_cost;
    for symbol in symbols {
        let cost = item_cost(symbol, 8);
        if !current.is_empty() && size + cost > limit {
            pieces.push(with(std::mem::take(&mut current)));
            size = empty_cost;
        }
        current.push(symbol.clone());
        size += cost;
    }
    pieces.push(with(current));
    pieces
}

/// `split_json`: `json.dumps(indent=2)` output whole if it fits, else valid JSON parts, each with
/// `"part": {"index", "count"}` after the header keys.
pub fn split_json(
    header: &serde_json::Map<String, serde_json::Value>,
    sections: &[JsonSection],
    max_bytes: Option<usize>,
    min_bytes: Option<usize>,
) -> Vec<String> {
    use serde_json::{json, Value};
    let high = max_bytes.unwrap_or(MAX_OUTPUT_BYTES);
    let low = min_bytes.unwrap_or(MIN_PART_BYTES).min(high);
    let keys: Vec<&str> = sections.iter().map(|(k, _)| k.as_str()).collect();
    let render = |head: &serde_json::Map<String, Value>, bodies: &[Vec<String>]| -> String {
        let mut shell = head.clone();
        for (index, key) in keys.iter().enumerate() {
            shell.insert(key.to_string(), Value::String(format!("\0{index}")));
        }
        let mut text = crate::pyjson::dumps(&Value::Object(shell), Some(2));
        for (index, _) in keys.iter().enumerate() {
            let body = bodies.get(index).filter(|b| !b.is_empty());
            let value = match body {
                Some(body) => format!("[\n{}\n  ]", body.join(",\n")),
                None => "[]".to_string(),
            };
            text = text.replacen(&format!("\"\\u0000{index}\""), &value, 1);
        }
        text + "\n"
    };
    let item_text = |item: &Value| -> String {
        crate::pyjson::dumps(item, Some(2))
            .split('\n')
            .map(|line| format!("    {line}"))
            .collect::<Vec<_>>()
            .join("\n")
    };
    let texts: Vec<Vec<String>> = sections
        .iter()
        .map(|(_, items)| items.iter().map(item_text).collect())
        .collect();
    let whole = render(header, &texts);
    if whole.len() <= high {
        return vec![whole];
    }
    let mut reserve_head = header.clone();
    reserve_head.insert(
        "part".to_string(),
        json!({"index": PART_DIGITS, "count": PART_DIGITS}),
    );
    let base = render(&reserve_head, &[]).len() + 4 * keys.len();
    let piece_limit = (high as i64 - base as i64 - 64)
        .min(high as i64 - low as i64 - 64)
        .max(1) as usize;
    let mut parts: Vec<Vec<Vec<String>>> = Vec::new();
    let mut current: Vec<Vec<String>> = vec![Vec::new(); keys.len()];
    let mut current_empty = true;
    let mut size = base;
    for (section, (_, items)) in sections.iter().enumerate() {
        for (item, text) in items.iter().zip(&texts[section]) {
            let pieces: Vec<String> = if text.len() + 2 > piece_limit {
                split_item(item, piece_limit)
                    .iter()
                    .map(item_text)
                    .collect()
            } else {
                vec![text.clone()]
            };
            for piece in pieces {
                let cost = piece.len() + 2;
                if !current_empty && size + cost > high {
                    parts.push(std::mem::replace(
                        &mut current,
                        vec![Vec::new(); keys.len()],
                    ));
                    size = base;
                }
                current[section].push(piece);
                current_empty = false;
                size += cost;
            }
        }
    }
    if !current_empty || parts.is_empty() {
        parts.push(current);
    }
    let total = parts.len();
    parts
        .iter()
        .enumerate()
        .map(|(number, part)| {
            let mut head = header.clone();
            head.insert(
                "part".to_string(),
                json!({"index": number + 1, "count": total}),
            );
            render(&head, part)
        })
        .collect()
}

/// `part_paths`: `<stem>_part01of03<suffix>`; a single part keeps the original name.
pub fn part_paths(path: &Path, count: usize) -> Vec<PathBuf> {
    if count <= 1 {
        return vec![path.to_path_buf()];
    }
    let width = 2.max(count.to_string().len());
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let stem = crate::paths::stem(&name).to_string();
    let suffix = crate::paths::suffix(&name).to_string();
    (1..=count)
        .map(|index| {
            path.with_file_name(format!(
                "{stem}_part{index:0width$}of{count:0width$}{suffix}"
            ))
        })
        .collect()
}

/// Write each part as UTF-8 and return the written paths in order.
pub fn write_parts(path: &Path, parts: &[String]) -> std::io::Result<Vec<PathBuf>> {
    let paths = part_paths(path, parts.len());
    for (target, content) in paths.iter().zip(parts) {
        crate::writer::write_atomic(target, content.as_bytes())?;
    }
    Ok(paths)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn small_output_is_whole_and_large_output_is_split_within_limits() {
        let header = strings(&["root: x", "file_count: 3"]);
        let sections = vec![("paths:".to_string(), strings(&["a,", "b,", "c,"]))];
        assert_eq!(
            split_text(&header, &sections, None, None),
            ["root: x\nfile_count: 3\n\npaths:\na,\nb,\nc,"]
        );
        let blocks: Vec<String> = (0..400).map(|i| format!("path/{i:04},")).collect();
        let sections = vec![("paths:".to_string(), blocks)];
        let parts = split_text(&header, &sections, Some(1000), Some(900));
        assert!(parts.len() > 1);
        for (i, part) in parts.iter().enumerate() {
            assert!(part.len() <= 1000);
            assert!(part.contains(&format!("part: {}/{}", i + 1, parts.len())));
            if i + 1 < parts.len() {
                assert!(part.len() >= 900, "part {i} has {}", part.len());
            }
        }
    }

    #[test]
    fn part_names() {
        let names = part_paths(Path::new("/o/x_file_tree_1.txt"), 3);
        assert_eq!(names[2], Path::new("/o/x_file_tree_1_part03of03.txt"));
        assert_eq!(
            part_paths(Path::new("/o/a.txt"), 1),
            [Path::new("/o/a.txt")]
        );
    }
}
