use reqforge_core::WaiverRecord;
use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum WaiverError {
    #[error("invalid waivers.toml: {0}")]
    Toml(#[from] toml::de::Error),
    #[error("unsupported waivers schema_version {0}; expected 1")]
    UnsupportedSchema(u32),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WaiversFile {
    pub schema_version: u32,
    #[serde(default)]
    pub waivers: Vec<WaiverRecord>,
}

/// Parse `.reqforge/waivers.toml` containing human-owned hash-pinned manual reviews / waivers.
// @req[impl RF-EVID-003@v1]
pub fn parse_waivers(toml_text: &str) -> Result<Vec<WaiverRecord>, WaiverError> {
    let parsed: WaiversFile = toml::from_str(toml_text)?;
    if parsed.schema_version != 1 {
        return Err(WaiverError::UnsupportedSchema(parsed.schema_version));
    }
    Ok(parsed.waivers)
}

#[cfg(test)]
mod tests {
    use super::*;

    // @req[verify RF-EVID-003@v1]
    #[test]
    fn parses_hash_pinned_waivers_file() {
        let raw = r#"
schema_version = 1

[[waivers]]
req_id = "DEMO-REV-001"
req_sha256 = "abc123"
symbol_sha256 = "def456"
reviewer = "alice@example.com"
rationale = "Verified by manual timing inspection."
kind = "inspection"
"#;
        let waivers = parse_waivers(raw).unwrap();
        assert_eq!(waivers.len(), 1);
        assert_eq!(waivers[0].req_id, "DEMO-REV-001");
        assert_eq!(waivers[0].reviewer, "alice@example.com");
    }
}
