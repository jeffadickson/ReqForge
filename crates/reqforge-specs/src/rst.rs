use crate::ParsedSpecFile;
use regex::Regex;
use reqforge_core::{
    ClosureTier, Diagnostic, Requirement, SourceLocation, SpecFormat, sha256_lf_str,
};
use std::collections::BTreeMap;
use std::sync::OnceLock;

fn directive_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^(\s*)\.\.\s+(req|spec|requirement)::\s*(.*)$").unwrap())
}

fn option_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^:([A-Za-z0-9_-]+):\s*(.*)$").unwrap())
}

/// Parse reStructuredText Sphinx-Needs directives (`.. req::`, `.. spec::`, `.. requirement::`).
// @req[impl RF-SPEC-003@v1]
pub fn parse_rst(rel_path: &str, text: &str) -> ParsedSpecFile {
    let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
    let lines: Vec<&str> = normalized.split('\n').collect();
    let mut out = ParsedSpecFile::default();

    let mut i = 0;
    while i < lines.len() {
        let Some(caps) = directive_re().captures(lines[i]) else {
            i += 1;
            continue;
        };

        let start_line = i + 1;
        let base_indent = caps.get(1).map_or(0, |m| m.as_str().len());
        let title = caps
            .get(3)
            .map_or_else(String::new, |m| m.as_str().trim().to_string());
        i += 1;

        // Collect indented block lines belonging to this directive
        let mut raw_body: Vec<&str> = Vec::new();
        while i < lines.len() {
            let line = lines[i];
            if line.trim().is_empty() {
                raw_body.push("");
                i += 1;
                continue;
            }
            let indent = line.len() - line.trim_start().len();
            if indent <= base_indent {
                break;
            }
            raw_body.push(line);
            i += 1;
        }

        // Compute minimum non-empty indentation for dedenting
        let min_indent = raw_body
            .iter()
            .filter(|l| !l.trim().is_empty())
            .map(|l| l.len() - l.trim_start().len())
            .min()
            .unwrap_or(0);

        let dedented: Vec<&str> = raw_body
            .iter()
            .map(|l| {
                if l.len() >= min_indent {
                    &l[min_indent..]
                } else {
                    ""
                }
            })
            .collect();

        let mut options: BTreeMap<String, String> = BTreeMap::new();
        let mut idx = 0;
        while idx < dedented.len() {
            let t = dedented[idx].trim();
            if t.is_empty() {
                idx += 1;
                continue;
            }
            if let Some(oc) = option_re().captures(t)
                && let (Some(k), Some(v)) = (oc.get(1), oc.get(2))
            {
                options.insert(
                    k.as_str().to_ascii_lowercase(),
                    v.as_str().trim().to_string(),
                );
                idx += 1;
            } else {
                break;
            }
        }

        let statement = dedented[idx..].join("\n").trim().to_string();
        let Some(id) = options.get("id").cloned().filter(|s| !s.is_empty()) else {
            out.diagnostics.push(Diagnostic::error(
                "REQ_RST_MISSING_ID",
                format!("Sphinx-Needs directive '{title}' is missing :id: option"),
                Some(SourceLocation::new(rel_path, start_line, 1)),
                None,
            ));
            continue;
        };

        let version = options
            .get("version")
            .cloned()
            .filter(|s| !s.is_empty())
            .map(|v| if v.starts_with('v') { v } else { format!("v{v}") })
            .unwrap_or_else(|| "v1".to_string());

        let acceptance = options
            .get("verification")
            .or_else(|| options.get("acceptance"))
            .cloned()
            .unwrap_or_default();

        let parent = options
            .get("links")
            .or_else(|| options.get("parent"))
            .and_then(|s| s.split(',').next())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());

        let tags = options
            .get("tags")
            .map(|raw| {
                raw.split([',', ';'])
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .collect()
            })
            .unwrap_or_default();

        let min_tier = options
            .get("min_tier")
            .and_then(|v| ClosureTier::parse_short(v));
        let optional = options
            .get("optional")
            .is_some_and(|v| v.eq_ignore_ascii_case("true"));
        let derived = options
            .get("derived")
            .is_some_and(|v| v.eq_ignore_ascii_case("true"));
        let manual_verification = options
            .get("manual_verification")
            .is_some_and(|v| v.eq_ignore_ascii_case("true"));

        let final_title = if title.is_empty() { id.clone() } else { title };
        let final_stmt = if statement.is_empty() {
            final_title.clone()
        } else {
            statement
        };

        let statement_sha256 = sha256_lf_str(&final_stmt);
        let acceptance_sha256 = sha256_lf_str(&acceptance);

        out.requirements.push(Requirement {
            id,
            version,
            title: final_title,
            statement: final_stmt,
            acceptance,
            statement_sha256,
            acceptance_sha256,
            parent,
            tags,
            min_tier,
            optional,
            derived,
            manual_verification,
            format: SpecFormat::RstNeeds,
            location: SourceLocation::new(rel_path, start_line, 1),
        });
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    // @req[verify RF-SPEC-003@v1]
    #[test]
    fn parses_sphinx_needs_rst_directives() {
        let rst = r#"
Requirements
============

.. req:: Hardware FIFO Overflow Protection
   :id: HW-FIFO-001
   :version: 2
   :tags: rtl, safety
   :links: SYS-001
   :verification: SVA assert property proves full flag blocks write pointer increment.

   The synchronous FIFO shall ignore write pulses when full is asserted.
"#;
        let parsed = parse_rst("docs/hw_reqs.rst", rst);
        assert!(parsed.diagnostics.is_empty());
        assert_eq!(parsed.requirements.len(), 1);
        let r = &parsed.requirements[0];
        assert_eq!(r.id, "HW-FIFO-001");
        assert_eq!(r.version, "v2");
        assert_eq!(r.parent.as_deref(), Some("SYS-001"));
        assert_eq!(r.tags, vec!["rtl", "safety"]);
        assert_eq!(
            r.statement,
            "The synchronous FIFO shall ignore write pulses when full is asserted."
        );
        assert_eq!(
            r.acceptance,
            "SVA assert property proves full flag blocks write pointer increment."
        );
    }
}
