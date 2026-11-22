pub mod markdown;
pub mod rst;
pub mod sdoc;

use reqforge_core::{Diagnostic, Requirement};
use std::path::Path;

#[derive(Debug, Clone, Default)]
pub struct ParsedSpecFile {
    pub requirements: Vec<Requirement>,
    pub diagnostics: Vec<Diagnostic>,
}

/// Parse a specification file based on its extension (`.md`, `.sdoc`, `.rst`).
pub fn parse_spec_file(rel_path: &str, text: &str) -> ParsedSpecFile {
    let ext = Path::new(rel_path)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();

    match ext.as_str() {
        "sdoc" => sdoc::parse_sdoc(rel_path, text),
        "rst" => rst::parse_rst(rel_path, text),
        _ => markdown::parse_markdown(rel_path, text),
    }
}
