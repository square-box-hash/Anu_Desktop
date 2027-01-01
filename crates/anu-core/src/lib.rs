//! Core logic for Anu Desktop.
//!
//! Strictly decoupled from UI rendering (`anu-ui`) and GPU graph rendering
//! (`anu-graph`). All network IO, keychain access, routing, memory, and
//! storage operations live here.

pub mod config;
pub mod harness;
pub mod mcp;
pub mod memory;
pub mod providers;
pub mod router;
pub mod search;
pub mod skills;
pub mod store;
pub mod updater;

/// Extracts the exact raw Markdown source for clipboard copy without mangling
/// formatting, math delimiters, or code fences.
pub fn extract_copy_text(raw_markdown: &str) -> String {
    raw_markdown.to_owned()
}

#[cfg(test)]
mod tests {
    use super::extract_copy_text;

    #[test]
    fn copy_text_extraction_returns_markdown_source_unchanged() {
        let sample = "## **Heading**\n\n- Bullet `code` with $m_1 + m_2$\n\n```rust\nlet x = 1;\n```\n";
        assert_eq!(extract_copy_text(sample), sample);
    }
}
