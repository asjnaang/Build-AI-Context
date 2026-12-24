//! The agent prompts written next to each export, embedded from `prompts/`.

pub const GZIP_PROMPT: &str = include_str!("../../../prompts/baic_prompt_gzip.md");
pub const TEXT_PROMPT: &str = include_str!("../../../prompts/baic_prompt_text.md");

/// Explains a filetree or code graph written as parts.
pub const PARTS_PROMPT: &str = include_str!("../../../prompts/baic_prompt_parts.md");

/// Prompt template for a transport (`tar-gz` or `text`).
pub fn for_transport(transport: &str) -> Option<&'static str> {
    match transport {
        "tar-gz" => Some(GZIP_PROMPT),
        "text" => Some(TEXT_PROMPT),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn both_prompts_are_embedded() {
        assert!(!super::GZIP_PROMPT.is_empty() && !super::TEXT_PROMPT.is_empty());
        assert!(super::for_transport("zip").is_none());
    }
}
