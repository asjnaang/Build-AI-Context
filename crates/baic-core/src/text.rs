//! Text rules that must match Python exactly: `str.splitlines`, `str.isspace`, the scanner's decoding
//! (UTF-8, else Latin-1) and its two line counts.

/// Line boundaries of Python's `str.splitlines` (`\r\n` counts as one).
fn is_line_break(c: char) -> bool {
    matches!(
        c,
        '\n' | '\r'
            | '\x0b'
            | '\x0c'
            | '\x1c'
            | '\x1d'
            | '\x1e'
            | '\u{85}'
            | '\u{2028}'
            | '\u{2029}'
    )
}

/// Python's `str.splitlines()` without keepends.
pub fn splitlines(text: &str) -> Vec<&str> {
    let mut lines = Vec::new();
    let mut start = 0;
    let mut chars = text.char_indices().peekable();
    while let Some((index, c)) = chars.next() {
        if is_line_break(c) {
            lines.push(&text[start..index]);
            let mut end = index + c.len_utf8();
            if c == '\r' {
                if let Some(&(next, '\n')) = chars.peek() {
                    chars.next();
                    end = next + 1;
                }
            }
            start = end;
        }
    }
    if start < text.len() {
        lines.push(&text[start..]);
    }
    lines
}

/// Python's `str.isspace` for one character (Unicode White_Space plus the separators `\x1c`-`\x1f`).
pub fn is_py_space(c: char) -> bool {
    c.is_whitespace() || matches!(c, '\x1c'..='\x1f')
}

/// Python's `str.rstrip()` with no argument.
pub fn py_rstrip(text: &str) -> &str {
    text.trim_end_matches(is_py_space)
}

/// The scanner's decode: UTF-8 (a BOM is kept, as `utf-8` keeps it), else Latin-1.
pub fn decode(data: &[u8]) -> std::borrow::Cow<'_, str> {
    match std::str::from_utf8(data) {
        Ok(text) => std::borrow::Cow::Borrowed(text),
        Err(_) => std::borrow::Cow::Owned(data.iter().map(|&b| b as char).collect()),
    }
}

/// Lines as the Python scanner keeps them (`text_lines_from_bytes`).
pub fn line_count_decoded(data: &[u8]) -> usize {
    splitlines(&decode(data)).len()
}

/// Line count without decoding (`metadata` read mode): newlines, plus one for an unterminated last line.
pub fn line_count_raw(data: &[u8]) -> usize {
    let mut count = data.iter().filter(|&&b| b == b'\n').count();
    if let Some(&last) = data.last() {
        if last != b'\n' && last != b'\r' {
            count += 1;
        }
    }
    count
}

/// Lines of Base64 text, 76 characters each, for a binary file of `size` bytes.
pub fn base64_line_count(size: u64) -> u64 {
    let encoded = size.div_ceil(3) * 4;
    encoded.div_ceil(76)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splitlines_matches_python() {
        assert_eq!(splitlines("a\r\nb\rc\nd"), ["a", "b", "c", "d"]);
        assert_eq!(splitlines("a\n"), ["a"]);
        assert_eq!(splitlines("a\n\n"), ["a", ""]);
        assert_eq!(splitlines("\x0cx\u{2028}y\u{85}z\x1d"), ["", "x", "y", "z"]);
        assert!(splitlines("").is_empty());
        assert_eq!(splitlines("\r\r\n"), ["", ""]);
    }

    #[test]
    fn decode_falls_back_to_latin1_and_counts_lines() {
        assert_eq!(decode(b"caf\xe9"), "caf\u{e9}");
        assert_eq!(line_count_decoded(b"a\r\nb\x0cc"), 3);
        assert_eq!(line_count_raw(b"a\r\nb\x0cc"), 2);
        assert_eq!(line_count_raw(b"a\r"), 0);
        assert_eq!(line_count_raw(b""), 0);
        assert_eq!(base64_line_count(0), 0);
        assert_eq!(base64_line_count(57), 1);
        assert_eq!(base64_line_count(58), 2);
    }

    #[test]
    fn rstrip_uses_python_whitespace() {
        assert_eq!(py_rstrip("a \t\x1c\u{3000}"), "a");
    }
}
