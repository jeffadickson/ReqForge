use reqforge_core::ExternalLink;
use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum ExternalLinksError {
    #[error("invalid external-links.toml: {0}")]
    Toml(#[from] toml::de::Error),
    #[error("unsupported external links schema_version {0}; expected 1")]
    UnsupportedSchema(u32),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExternalLinksFile {
    pub schema_version: u32,
    #[serde(default)]
    pub links: Vec<ExternalLink>,
}

/// Parse non-invasive `.reqforge/external-links.toml` (StrictDoc-style external anchoring for
/// unmodified third-party or vendored source files).
// @req[impl RF-AST-001@v1]
pub fn parse_external_links(toml_text: &str) -> Result<Vec<ExternalLink>, ExternalLinksError> {
    let parsed: ExternalLinksFile = toml::from_str(toml_text)?;
    if parsed.schema_version != 1 {
        return Err(ExternalLinksError::UnsupportedSchema(parsed.schema_version));
    }
    Ok(parsed.links)
}
