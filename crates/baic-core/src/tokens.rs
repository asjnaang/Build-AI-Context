//! A token estimate for text whose reader's tokenizer is unknown. Tokenizers differ by model and their
//! vocabularies are megabytes, so this counts by character class and leans high on code and prose.

/// How many tokens `text` takes, estimated. For pieces that end with a newline, the estimate of the whole is
/// never above the sum of the pieces.
pub fn estimate(text: &str) -> usize {
    // Thirds of a token, so that short runs add up instead of each rounding up.
    let mut thirds = 0usize;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        let mut run = |same: fn(char) -> bool| {
            let mut length = 1usize;
            while chars.next_if(|&next| same(next)).is_some() {
                length += 1;
            }
            length
        };
        thirds += match c {
            'a'..='z' | 'A'..='Z' => {
                // `camelCase` and `CONSTANT` split more often than plain words.
                let mut length = 1usize;
                let mut humps = usize::from(c.is_ascii_uppercase());
                while let Some(next) = chars.next_if(char::is_ascii_alphabetic) {
                    length += 1;
                    humps += usize::from(next.is_ascii_uppercase());
                }
                match length {
                    0..=24 => 3 + (length - 1) / 6 * 2 + humps,
                    // Not a word: encoded data, which splits into short pieces.
                    _ => length * 3 / 2,
                }
            }
            '0'..='9' => run(|c| c.is_ascii_digit()).div_ceil(3) * 3,
            ' ' | '\t' => match run(|c| c == ' ' || c == '\t') {
                1 => 0,
                length => 2 + length / 8,
            },
            c if c.is_ascii() => 2,
            _ => 5,
        };
    }
    thirds.div_ceil(3)
}

#[cfg(test)]
mod tests {
    use super::estimate;

    #[test]
    fn pieces_never_add_up_to_less_than_the_whole() {
        let pieces = [
            "fn main() {\n",
            "    let x = 10_000;\n",
            "}\n",
            "\n",
            "日本語 text\n",
        ];
        let whole: String = pieces.concat();
        assert!(estimate(&whole) <= pieces.iter().map(|p| estimate(p)).sum());
        assert_eq!(estimate(""), 0);
        assert!(estimate("word") >= 1);
    }
}
