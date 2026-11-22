use crate::ParsedSpecFile;
use regex::Regex;
use reqforge_core::{
    ClosureTier, Diagnostic, Requirement, SourceLocation, SpecFormat, sha256_lf_str,
};
use std::collections::BTreeMap;
use std::sync::OnceLock;

fn field_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^([A-Z][A-Z0-9_]*):\s*(.*)$").unwrap())
}

/// Parse StrictDoc `.sdoc` files (`[DOCUMENT]`, `[GRAMMAR]`, `[[SECTION]]`, `[REQUIREMENT]`,
/// multiline `>>>...<<<` fields, and `RELATIONS:`).
// @req[impl RF-SPEC-002@v1]
pub fn parse_sdoc(rel_path: &str, text: &str) -> ParsedSpecFile {
    let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
    let lines: Vec<&str> = normalized.split('\n').collect();
    let mut out = ParsedSpecFile::default();

    let mut i = 0;
    while i < lines.len() {
        let trimmed = lines[i].trim();
        if trimmed != "[REQUIREMENT]" {
            i += 1;
            continue;
        }
        let req_line = i + 1;
        i += 1;

        let mut fields: BTreeMap<String, String> = BTreeMap::new();
        let mut parent: Option<String> = None;
        let mut in_relations = false;
        let mut pending_rel_type: Option<String> = None;

        while i < lines.len() {
            let line = lines[i];
            let t = line.trim();

            if t == "[REQUIREMENT]"
                || t == "[[SECTION]]"
                || t == "[[/SECTION]]"
                || t == "[DOCUMENT]"
                || t == "[GRAMMAR]"
                || t == "[TEXT]"
            {
                break;
            }

            if t.is_empty() {
                i += 1;
                continue;
            }

            if t == "RELATIONS:" {
                in_relations = true;
                pending_rel_type = None;
                i += 1;
                continue;
            }

            if in_relations {
                if let Some(rest) = t.strip_prefix("- TYPE:") {
                    pending_rel_type = Some(rest.trim().to_string());
                } else if let Some(rest) = t.strip_prefix("VALUE:")
                    && pending_rel_type.as_deref() == Some("Parent") && parent.is_none() {
                        parent = Some(rest.trim().to_string());
                    }
                i += 1;
                continue;
            }

            if let Some(caps) = field_re().captures(line)
                && let (Some(k), Some(v)) = (caps.get(1), caps.get(2))
            {
                let key = k.as_str().to_string();
                let val_raw = v.as_str();
                let value = if val_raw.trim() == ">>>" {
                    let mut buf = Vec::new();
                    i += 1;
                    let mut closed = false;
                    while i < lines.len() {
                        if lines[i].trim() == "<<<" {
                            closed = true;
                            break;
                        }
                        buf.push(lines[i]);
                        i += 1;
                    }
                    if !closed {
                        out.diagnostics.push(Diagnostic::error(
                            "REQ_SDOC_UNTERMINATED",
                            format!("Unterminated multiline field '{key}'"),
                            Some(SourceLocation::new(rel_path, req_line, 1)),
                            fields.get("UID").cloned(),
                        ));
                    }
                    buf.join("\n").trim().to_string()
                } else {
                    val_raw.trim().to_string()
                };
                fields.insert(key, value);
            }
            i += 1;
        }

        let Some(id) = fields.get("UID").cloned().filter(|s| !s.is_empty()) else {
            out.diagnostics.push(Diagnostic::error(
                "REQ_SDOC_MISSING_UID",
                "StrictDoc [REQUIREMENT] block is missing UID".to_string(),
                Some(SourceLocation::new(rel_path, req_line, 1)),
                None,
            ));
            continue;
        };

        let version = fields
            .get("VERSION")
            .cloned()
            .filter(|s| !s.is_empty())
            .map(|v| {
                if v.starts_with('v') {
                    v
                } else {
                    format!("v{v}")
                }
            })
            .unwrap_or_else(|| "v1".to_string());

        let title = fields
            .get("TITLE")
            .cloned()
            .unwrap_or_else(|| id.clone());
        let statement = fields
            .get("STATEMENT")
            .cloned()
            .unwrap_or_else(|| title.clone());
        let acceptance = fields
            .get("VERIFICATION")
            .or_else(|| fields.get("ACCEPTANCE"))
            .cloned()
            .unwrap_or_default();

        let tags = fields
            .get("TAGS")
            .map(|raw| {
                raw.split(',')
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .collect()
            })
            .unwrap_or_default();

        let min_tier = fields
            .get("MIN_TIER")
            .and_then(|v| ClosureTier::parse_short(v));
        let optional = fields
            .get("OPTIONAL")
            .is_some_and(|v| v.eq_ignore_ascii_case("true"));
        let derived = fields
            .get("DERIVED")
            .is_some_and(|v| v.eq_ignore_ascii_case("true"));
        let manual_verification = fields
            .get("MANUAL_VERIFICATION")
            .is_some_and(|v| v.eq_ignore_ascii_case("true"));

        let statement_sha256 = sha256_lf_str(&statement);
        let acceptance_sha256 = sha256_lf_str(&acceptance);

        out.requirements.push(Requirement {
            id,
            version,
            title,
            statement,
            acceptance,
            statement_sha256,
            acceptance_sha256,
            parent,
            tags,
            min_tier,
            optional,
            derived,
            manual_verification,
            format: SpecFormat::StrictDoc,
            location: SourceLocation::new(rel_path, req_line, 1),
        });
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    // @req[verify RF-SPEC-002@v1]
    #[test]
    fn parses_strictdoc_requirements_and_relations() {
        let sdoc = r#"[DOCUMENT]
TITLE: Sample

[[SECTION]]
TITLE: Core

[REQUIREMENT]
UID: DOC-031
STATUS: Proposed
TAGS: M1, Config
TITLE: Explicit config loading
STATEMENT: >>>
DocForge shall load --config when supplied.
<<<
VERIFICATION: >>>
Build in a child directory and confirm missing-config failure.
<<<
RELATIONS:
- TYPE: Parent
  VALUE: DOC-001
"#;
        let parsed = parse_sdoc("requirements/sample.sdoc", sdoc);
        assert!(parsed.diagnostics.is_empty());
        assert_eq!(parsed.requirements.len(), 1);
        let r = &parsed.requirements[0];
        assert_eq!(r.id, "DOC-031");
        assert_eq!(r.version, "v1");
        assert_eq!(r.parent.as_deref(), Some("DOC-001"));
        assert_eq!(r.statement, "DocForge shall load --config when supplied.");
        assert_eq!(
            r.acceptance,
            "Build in a child directory and confirm missing-config failure."
        );
        assert_eq!(r.tags, vec!["M1", "Config"]);
    }
}
