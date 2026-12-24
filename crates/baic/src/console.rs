//! Output as the Python CLI writes it when stdout is not a terminal: Rich markup (`[cyan]...[/cyan]`) is
//! resolved and the text is word-wrapped at the console width the way Rich 15 does it, and export stages
//! print `[BAIC] <label>…` and `[BAIC] <label> complete · <summary> · <seconds>s`. On a terminal the stage
//! lines go to stderr as one transient line instead, like Rich's live progress.

use std::io::{IsTerminal, Write};
use std::time::Instant;

pub fn width() -> usize {
    std::env::var("COLUMNS")
        .ok()
        .and_then(|v| v.trim().parse::<usize>().ok())
        .filter(|w| *w > 0)
        .unwrap_or(80)
}

/// A Rich markup error, worded as Rich words it.
#[derive(Debug)]
pub struct MarkupError(pub String);

/// `rich.markup.render`, keeping only the plain text (styles are not drawn off a terminal).
pub fn render_markup(markup: &str) -> Result<String, MarkupError> {
    if !markup.contains('[') {
        return Ok(markup.to_string());
    }
    let chars: Vec<char> = markup.chars().collect();
    let mut out = String::new();
    let mut stack: Vec<String> = Vec::new();
    let mut position = 0usize; // char index of unconsumed text
    let mut i = 0usize;
    let plain = |text: String| text.replace("\\[", "[");
    while i < chars.len() {
        // RE_TAGS: ((\\*)\[([a-z#/@][^[]*?)])
        let start = i;
        let mut j = i;
        while j < chars.len() && chars[j] == '\\' {
            j += 1;
        }
        let ok_open = j + 1 < chars.len()
            && chars[j] == '['
            && (chars[j + 1].is_ascii_lowercase() || "#/@".contains(chars[j + 1]));
        let close = if ok_open {
            (j + 1..chars.len())
                .take_while(|&k| chars[k] != '[')
                .find(|&k| chars[k] == ']')
        } else {
            None
        };
        let Some(close) = close else {
            i = if j > i { j } else { i + 1 };
            continue;
        };
        let escapes = j - start;
        if start > position {
            out.push_str(&plain(chars[position..start].iter().collect()));
        }
        let end = close + 1;
        let tag: String = chars[j + 1..close].iter().collect();
        let (backslashes, escaped) = (escapes / 2, escapes % 2);
        out.push_str(&"\\".repeat(backslashes));
        if escaped == 1 {
            out.push_str(&plain(chars[j..end].iter().collect()));
        } else {
            let name = tag.split('=').next().unwrap_or_default().to_string();
            if let Some(closing) = name.strip_prefix('/') {
                let closing = closing.trim();
                let markup_text = format!("[{tag}]");
                if closing.is_empty() {
                    if stack.pop().is_none() {
                        return Err(MarkupError(format!(
                            "closing tag '[/]' at position {start} has nothing to close"
                        )));
                    }
                } else {
                    let wanted = closing.to_lowercase();
                    match stack.iter().rposition(|n| n.to_lowercase() == wanted) {
                        Some(k) => {
                            stack.remove(k);
                        }
                        None => {
                            return Err(MarkupError(format!(
                                "closing tag '{markup_text}' at position {start} doesn't match any open tag"
                            )))
                        }
                    }
                }
            } else {
                stack.push(name.trim().to_string());
            }
        }
        position = end;
        i = end;
    }
    if position < chars.len() {
        out.push_str(&plain(chars[position..].iter().collect()));
    }
    Ok(out)
}

fn cell_len(text: &str) -> usize {
    text.chars().map(char_width).sum()
}

fn char_width(c: char) -> usize {
    let cp = c as u32;
    if cp < 0x20 || (0x7f..0xa0).contains(&cp) || cp == 0x200b {
        return 0;
    }
    let wide = matches!(cp,
        0x1100..=0x115f | 0x2e80..=0x303e | 0x3041..=0x33ff | 0x3400..=0x4dbf | 0x4e00..=0x9fff
        | 0xa000..=0xa4cf | 0xac00..=0xd7a3 | 0xf900..=0xfaff | 0xfe30..=0xfe4f | 0xff00..=0xff60
        | 0xffe0..=0xffe6 | 0x1f300..=0x1f64f | 0x1f900..=0x1f9ff | 0x20000..=0x3fffd);
    if wide {
        2
    } else if unicode_combining(cp) {
        0
    } else {
        1
    }
}

fn unicode_combining(cp: u32) -> bool {
    matches!(cp, 0x0300..=0x036f | 0x1ab0..=0x1aff | 0x1dc0..=0x1dff | 0x20d0..=0x20ff | 0xfe20..=0xfe2f)
}

/// `rich._wrap.divide_line` plus `Text.wrap`: break each line into words (a word keeps the whitespace after
/// it), fold words longer than the width, and drop only the trailing whitespace that passes the width.
pub fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut lines = Vec::new();
    for line in text.split('\n') {
        let chars: Vec<char> = line.chars().collect();
        let mut breaks: Vec<usize> = Vec::new();
        let mut offset = 0usize;
        let mut pos = 0usize;
        while pos < chars.len() {
            // \s*\S+\s*
            let start = pos;
            let mut k = pos;
            while k < chars.len() && chars[k].is_whitespace() {
                k += 1;
            }
            if k == chars.len() {
                break;
            }
            while k < chars.len() && !chars[k].is_whitespace() {
                k += 1;
            }
            while k < chars.len() && chars[k].is_whitespace() {
                k += 1;
            }
            let word: String = chars[start..k].iter().collect();
            let word_len = cell_len(word.trim_end());
            if width.saturating_sub(offset) >= word_len {
                offset += cell_len(&word);
            } else if word_len > width {
                // chop_cells: pieces of at most `width` cells
                let mut pieces: Vec<(usize, usize)> = Vec::new();
                let (mut piece_start, mut cells) = (start, 0usize);
                for (idx, c) in chars.iter().enumerate().take(k).skip(start) {
                    let w = char_width(*c);
                    if cells + w > width && idx > piece_start {
                        pieces.push((piece_start, idx));
                        piece_start = idx;
                        cells = 0;
                    }
                    cells += w;
                }
                pieces.push((piece_start, k));
                for (n, (a, b)) in pieces.iter().enumerate() {
                    if *a > 0 {
                        breaks.push(*a);
                    }
                    if n + 1 == pieces.len() {
                        offset = cell_len(&chars[*a..*b].iter().collect::<String>());
                    }
                }
            } else if offset > 0 && start > 0 {
                breaks.push(start);
                offset = cell_len(&word);
            }
            pos = k;
        }
        let mut cuts = vec![0];
        cuts.extend(breaks);
        cuts.push(chars.len());
        for pair in cuts.windows(2) {
            let mut piece: String = chars[pair[0]..pair[1]].iter().collect();
            // rstrip_end(width): trailing whitespace past the width is dropped.
            while cell_len(&piece) > width && piece.ends_with(char::is_whitespace) {
                piece.pop();
            }
            lines.push(piece);
        }
    }
    lines
}

fn emit(text: &str) {
    let mut out = std::io::stdout().lock();
    for line in wrap(text, width()) {
        let _ = writeln!(out, "{line}");
    }
}

/// `Console.print(f"[{style}]{message}[/{style}]")` as `CodeExporter.print_info` and friends call it.
pub fn styled(style: &str, message: &str) -> Result<(), MarkupError> {
    let text = render_markup(&format!("[{style}]{message}[/{style}]"))?;
    emit(&text);
    Ok(())
}

pub fn info(message: &str) -> Result<(), MarkupError> {
    styled("cyan", message)
}
pub fn success(message: &str) -> Result<(), MarkupError> {
    styled("green", message)
}
pub fn warning(message: &str) -> Result<(), MarkupError> {
    styled("yellow", message)
}
pub fn error(message: &str) {
    if styled("bold red", message).is_err() {
        emit(message);
    }
}

/// Plain Rich `Text` (no markup), as `print_path` and `print_warning_entry` print.
pub fn text(content: &str) {
    emit(content);
}

/// `ExportProgress.stage`.
pub struct Stage {
    label: String,
    started: Instant,
    live: bool,
}

impl Stage {
    pub fn begin(label: &str) -> Stage {
        let live = std::io::stdout().is_terminal();
        if live {
            let mut err = std::io::stderr().lock();
            let _ = write!(err, "\r\x1b[2K{label}…");
            let _ = err.flush();
        } else {
            println!("[BAIC] {label}…");
        }
        Stage {
            label: label.to_string(),
            started: Instant::now(),
            live,
        }
    }

    pub fn complete(self, summary: &str) {
        if self.live {
            let mut err = std::io::stderr().lock();
            let _ = write!(err, "\r\x1b[2K");
            let _ = err.flush();
        }
        let elapsed = self.started.elapsed().as_secs_f64();
        let summary = if summary.is_empty() {
            String::new()
        } else {
            format!(" · {summary}")
        };
        println!("[BAIC] {} complete{summary} · {elapsed:.1}s", self.label);
    }
}

/// `f"{n:,}"`.
pub fn thousands(value: impl Into<u128>) -> String {
    let digits = value.into().to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

pub fn plural<'a>(count: usize, one: &'a str, many: &'a str) -> &'a str {
    if count == 1 {
        one
    } else {
        many
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markup_matches_rich() {
        let r = |m: &str| render_markup(&format!("[cyan]{m}[/cyan]")).map_err(|e| e.0);
        assert_eq!(r("a [brackets].txt b").unwrap(), "a .txt b");
        assert_eq!(r("x [Caps] y").unwrap(), "x [Caps] y");
        assert_eq!(r("end [bold]z").unwrap(), "end z");
        assert_eq!(r("q [a=b] r").unwrap(), "q  r");
        assert_eq!(r("esc \\[x] y").unwrap(), "esc [x] y");
        assert_eq!(
            r("x [/] y").unwrap_err(),
            "closing tag '[/cyan]' at position 13 doesn't match any open tag"
        );
    }

    #[test]
    fn wrap_matches_rich() {
        let long = format!("long {} tail", "w".repeat(90));
        assert_eq!(
            wrap(&long, 80),
            vec![
                "long ".to_string(),
                "w".repeat(80),
                format!("{} tail", "w".repeat(10))
            ]
        );
        let spaced = format!("aaa bbb  ccc   {} e", "d".repeat(70));
        assert_eq!(
            wrap(&spaced, 80),
            vec![
                "aaa bbb  ccc   ".to_string(),
                format!("{} e", "d".repeat(70))
            ]
        );
        assert_eq!(wrap("\nExport complete.", 80), vec!["", "Export complete."]);
        assert_eq!(
            wrap("1 path matched no files: ignored_dir/forced. Git-ignored folders need --force-ignored.", 80),
            vec!["1 path matched no files: ignored_dir/forced. Git-ignored folders need ", "--force-ignored."]
        );
    }
}
