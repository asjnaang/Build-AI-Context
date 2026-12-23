//! The message CPython's `json.loads` raises for invalid JSON (C scanner, Python 3.13 wording), so a
//! `--force-bundle` warning names the same error as the Python CLI. Only called after serde rejects
//! the text.

fn ws(s: &[char], mut i: usize) -> usize {
    while i < s.len() && matches!(s[i], ' ' | '\t' | '\n' | '\r') {
        i += 1;
    }
    i
}

type Fail = (&'static str, usize);

fn string(s: &[char], quote: usize) -> Result<usize, Fail> {
    let mut i = quote + 1;
    loop {
        let Some(&c) = s.get(i) else {
            return Err(("Unterminated string starting at", quote));
        };
        match c {
            '"' => return Ok(i + 1),
            '\\' => {
                let Some(&e) = s.get(i + 1) else {
                    return Err(("Unterminated string starting at", quote));
                };
                if e == 'u' {
                    let hex: String = s.iter().skip(i + 2).take(4).collect();
                    if hex.len() < 4 || !hex.chars().all(|h| h.is_ascii_hexdigit()) {
                        return Err(("Invalid \\uXXXX escape", i + 1));
                    }
                    i += 6;
                } else if "\"\\/bfnrt".contains(e) {
                    i += 2;
                } else {
                    return Err(("Invalid \\escape", i));
                }
            }
            c if (c as u32) < 0x20 => return Err(("Invalid control character at", i)),
            _ => i += 1,
        }
    }
}

fn number(s: &[char], i: usize) -> Option<usize> {
    let mut j = i;
    if s.get(j) == Some(&'-') {
        j += 1;
    }
    match s.get(j) {
        Some('0') => j += 1,
        Some(c) if c.is_ascii_digit() => {
            while s.get(j).is_some_and(char::is_ascii_digit) {
                j += 1;
            }
        }
        _ => return None,
    }
    if s.get(j) == Some(&'.') && s.get(j + 1).is_some_and(char::is_ascii_digit) {
        j += 1;
        while s.get(j).is_some_and(char::is_ascii_digit) {
            j += 1;
        }
    }
    if matches!(s.get(j), Some('e' | 'E')) {
        let mut k = j + 1;
        if matches!(s.get(k), Some('+' | '-')) {
            k += 1;
        }
        if s.get(k).is_some_and(char::is_ascii_digit) {
            while s.get(k).is_some_and(char::is_ascii_digit) {
                k += 1;
            }
            j = k;
        }
    }
    Some(j)
}

fn starts(s: &[char], i: usize, word: &str) -> bool {
    word.chars()
        .enumerate()
        .all(|(k, c)| s.get(i + k) == Some(&c))
}

/// `scan_once`: the end of the value at `i`, `Err(None)` for "no value here" (StopIteration).
fn value(s: &[char], i: usize) -> Result<usize, Option<Fail>> {
    match s.get(i) {
        Some('"') => string(s, i).map_err(Some),
        Some('{') => object(s, i + 1).map_err(Some),
        Some('[') => array(s, i + 1).map_err(Some),
        Some('n') if starts(s, i, "null") => Ok(i + 4),
        Some('t') if starts(s, i, "true") => Ok(i + 4),
        Some('f') if starts(s, i, "false") => Ok(i + 5),
        Some('N') if starts(s, i, "NaN") => Ok(i + 3),
        Some('I') if starts(s, i, "Infinity") => Ok(i + 8),
        Some('-') if starts(s, i, "-Infinity") => Ok(i + 9),
        _ => number(s, i).ok_or(None),
    }
}

fn object(s: &[char], mut end: usize) -> Result<usize, Fail> {
    end = ws(s, end);
    match s.get(end) {
        Some('}') => return Ok(end + 1),
        Some('"') => {}
        _ => return Err(("Expecting property name enclosed in double quotes", end)),
    }
    loop {
        end = string(s, end)?;
        end = ws(s, end);
        if s.get(end) != Some(&':') {
            return Err(("Expecting ':' delimiter", end));
        }
        end = ws(s, end + 1);
        end = value(s, end).map_err(|e| e.unwrap_or(("Expecting value", end)))?;
        end = ws(s, end);
        let next = s.get(end).copied();
        end += 1;
        match next {
            Some('}') => return Ok(end),
            Some(',') => {}
            _ => return Err(("Expecting ',' delimiter", end - 1)),
        }
        let comma = end - 1;
        end = ws(s, end);
        match s.get(end) {
            Some('"') => {}
            Some('}') => return Err(("Illegal trailing comma before end of object", comma)),
            _ => return Err(("Expecting property name enclosed in double quotes", end)),
        }
    }
}

fn array(s: &[char], mut end: usize) -> Result<usize, Fail> {
    end = ws(s, end);
    if s.get(end) == Some(&']') {
        return Ok(end + 1);
    }
    loop {
        end = value(s, end).map_err(|e| e.unwrap_or(("Expecting value", end)))?;
        end = ws(s, end);
        let next = s.get(end).copied();
        end += 1;
        match next {
            Some(']') => return Ok(end),
            Some(',') => {}
            _ => return Err(("Expecting ',' delimiter", end - 1)),
        }
        let comma = end - 1;
        end = ws(s, end);
        if s.get(end) == Some(&']') {
            return Err(("Illegal trailing comma before end of array", comma));
        }
    }
}

/// `str(json.JSONDecodeError)` for `text`, or `None` if Python would accept it.
pub fn decode_error(text: &str) -> Option<String> {
    let s: Vec<char> = text.chars().collect();
    let found: Option<Fail> = if s.first() == Some(&'\u{feff}') {
        Some(("Unexpected UTF-8 BOM (decode using utf-8-sig)", 0))
    } else {
        let start = ws(&s, 0);
        match value(&s, start) {
            Err(e) => Some(e.unwrap_or(("Expecting value", start))),
            Ok(end) => {
                let end = ws(&s, end);
                (end != s.len()).then_some(("Extra data", end))
            }
        }
    };
    let (message, pos) = found?;
    if message.starts_with("Unexpected UTF-8 BOM") {
        return Some(format!("{message}: line 1 column 1 (char 0)"));
    }
    let before = &s[..pos];
    let line = before.iter().filter(|&&c| c == '\n').count() + 1;
    let column = match before.iter().rposition(|&c| c == '\n') {
        Some(nl) => pos - nl,
        None => pos + 1,
    };
    Some(format!(
        "{message}: line {line} column {column} (char {pos})"
    ))
}

#[cfg(test)]
mod tests {
    use super::decode_error;

    #[test]
    fn messages_match_cpython() {
        // Expected strings from CPython 3.13 json.loads.
        let cases = [
            (
                "{\"a\": 1,}",
                "Illegal trailing comma before end of object: line 1 column 8 (char 7)",
            ),
            (
                "[1, 2,]",
                "Illegal trailing comma before end of array: line 1 column 6 (char 5)",
            ),
            (
                "{a: 1}",
                "Expecting property name enclosed in double quotes: line 1 column 2 (char 1)",
            ),
            (
                "{\"a\" 1}",
                "Expecting ':' delimiter: line 1 column 6 (char 5)",
            ),
            ("[1 2]", "Expecting ',' delimiter: line 1 column 4 (char 3)"),
            ("", "Expecting value: line 1 column 1 (char 0)"),
            ("{\"a\": }", "Expecting value: line 1 column 7 (char 6)"),
            ("1 2", "Extra data: line 1 column 3 (char 2)"),
            (
                "\"abc",
                "Unterminated string starting at: line 1 column 1 (char 0)",
            ),
            ("\n// c\n{}", "Expecting value: line 2 column 1 (char 1)"),
            ("\"a\\x\"", "Invalid \\escape: line 1 column 3 (char 2)"),
            (
                "\"a\\u12\"",
                "Invalid \\uXXXX escape: line 1 column 4 (char 3)",
            ),
            (
                "\"a\nb\"",
                "Invalid control character at: line 1 column 3 (char 2)",
            ),
        ];
        for (text, expected) in cases {
            assert_eq!(decode_error(text).as_deref(), Some(expected), "{text:?}");
        }
        assert_eq!(decode_error("{\"a\": [1, 2.5e3, null]}"), None);
    }
}
