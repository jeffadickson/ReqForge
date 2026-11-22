use crate::ParsedSpecFile;
use regex::Regex;
use reqforge_core::{
    ClosureTier, Diagnostic, Requirement, SourceLocation, SpecFormat, sha256_lf_str,
};
use std::sync::OnceLock;

fn heading_req_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"^#{1,6}\s+r\[([A-Za-z][A-Za-z0-9._-]*)(?:@(v[0-9]+))?\]\s*(.*)$").unwrap()
    })
}

fn inline_req_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"^r\[([A-Za-z][A-Za-z0-9._-]*)(?:@(v[0-9]+))?\]\s*(.*)$").unwrap()
    })
}

fn comment_meta_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^<!--\s*([a-z_]+)\s*:\s*(.*?)\s*-->$").unwrap())
}

/// Parse Tracey-style Markdown requirements (`r[ID@vN]`).
// @req[impl RF-SPEC-001@v1]
pub fn parse_markdown(rel_path: &str, text: &str) -> ParsedSpecFile {
    let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
    let lines: Vec<&str> = normalized.split('\n').collect();
    let mut out = ParsedSpecFile::default();
    let mut in_fence = false;

    let mut i = 0;
    while i < lines.len() {
        let trimmed = lines[i].trim();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            in_fence = !in_fence;
            i += 1;
            continue;
        }
        if in_fence {
            i += 1;
            continue;
        }

        let caps = heading_req_re()
            .captures(trimmed)
            .or_else(|| inline_req_re().captures(trimmed));

        if let Some(c) = caps
            && let Some(id_match) = c.get(1)
        {
            let start_line = i + 1;
            let id = id_match.as_str().to_string();
            let version = c
                .get(2)
                .map(|m| m.as_str().to_string())
                .unwrap_or_else(|| "v1".to_string());
            let title = c
                .get(3)
                .map_or_else(String::new, |m| m.as_str().trim().to_string());

            let mut stmt_lines: Vec<String> = Vec::new();
            let mut acceptance = String::new();
            let mut parent: Option<String> = None;
            let mut tags: Vec<String> = Vec::new();
            let mut min_tier: Option<ClosureTier> = None;
            let mut optional = false;
            let mut derived = false;
            let mut manual_verification = false;

            i += 1;
            let mut body_fence = false;
            while i < lines.len() {
                let raw = lines[i];
                let t = raw.trim();
                if t.starts_with("```") || t.starts_with("~~~") {
                    body_fence = !body_fence;
                    stmt_lines.push(raw.to_string());
                    i += 1;
                    continue;
                }
                if !body_fence {
                    if t.starts_with('#') || inline_req_re().is_match(t) {
                        break;
                    }
                    if let Some(mc) = comment_meta_re().captures(t)
                        && let (Some(km), Some(vm)) = (mc.get(1), mc.get(2))
                    {
                        let key = km.as_str();
                        let val = vm.as_str().trim();
                        match key {
                            "acceptance" | "verification" => {
                                if !acceptance.is_empty() {
                                    acceptance.push('\n');
                                }
                                acceptance.push_str(val);
                            }
                            "parent" => {
                                if !val.is_empty() {
                                    parent = Some(val.to_string());
                                }
                            }
                            "tags" => {
                                for tag in val.split(',') {
                                    let tg = tag.trim();
                                    if !tg.is_empty() {
                                        tags.push(tg.to_string());
                                    }
                                }
                            }
                            "optional" => optional = val.eq_ignore_ascii_case("true"),
                            "derived" => derived = val.eq_ignore_ascii_case("true"),
                            "manual_verification" | "manual" => {
                                manual_verification = val.eq_ignore_ascii_case("true")
                            }
                            "min_tier" => {
                                if let Some(tier) = ClosureTier::parse_short(val) {
                                    min_tier = Some(tier);
                                } else {
                                    out.diagnostics.push(Diagnostic::error(
                                        "REQ_SPEC_MIN_TIER",
                                        format!("Invalid min_tier '{val}' on {id}"),
                                        Some(SourceLocation::new(rel_path, i + 1, 1)),
                                        Some(id.clone()),
                                    ));
                                }
                            }
                            _ => {}
                        }
                        i += 1;
                        continue;
                    }
                }
                stmt_lines.push(raw.to_string());
                i += 1;
            }

            let statement = stmt_lines.join("\n").trim().to_string();
            let final_title = if title.is_empty() {
                statement
                    .lines()
                    .next()
                    .unwrap_or(&id)
                    .trim()
                    .to_string()
            } else {
                title
            };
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
                format: SpecFormat::Markdown,
                location: SourceLocation::new(rel_path, start_line, 1),
            });
            continue;
        }
        i += 1;
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    // @req[verify RF-SPEC-001@v1]
    #[test]
    fn parses_markdown_reqs_with_lf_crlf_hash_parity() {
        let lf = "# Spec\n\n### r[DEMO-001@v2] Fast Parser\nThe engine shall parse in <10ms.\n<!-- acceptance: Benchmark completes in under 10ms. -->\n<!-- parent: DEMO-000 -->\n<!-- tags: perf, core -->\n<!-- min_tier: T3 -->\n";
        let crlf = lf.replace('\n', "\r\n");

        let p_lf = parse_markdown("requirements/spec.md", lf);
        let p_crlf = parse_markdown("requirements/spec.md", &crlf);

        assert!(p_lf.diagnostics.is_empty());
        assert_eq!(p_lf.requirements.len(), 1);
        let r = &p_lf.requirements[0];
        assert_eq!(r.id, "DEMO-001");
        assert_eq!(r.version, "v2");
        assert_eq!(r.title, "Fast Parser");
        assert_eq!(r.statement, "The engine shall parse in <10ms.");
        assert_eq!(r.acceptance, "Benchmark completes in under 10ms.");
        assert_eq!(r.parent.as_deref(), Some("DEMO-000"));
        assert_eq!(r.tags, vec!["perf", "core"]);
        assert_eq!(r.min_tier, Some(ClosureTier::T3Witnessed));
        assert_eq!(r.statement_sha256, p_crlf.requirements[0].statement_sha256);
        assert_eq!(r.acceptance_sha256, p_crlf.requirements[0].acceptance_sha256);
    }
}
