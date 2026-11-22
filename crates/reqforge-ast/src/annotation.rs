use regex::Regex;
use reqforge_core::AnnotationKind;
use std::collections::BTreeMap;
use std::sync::OnceLock;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedAnnotation {
    pub kind: AnnotationKind,
    pub req_id: String,
    pub req_version: Option<String>,
    pub attrs: BTreeMap<String, String>,
}

/// Fast zero-allocation pre-filter used before invoking Tree-sitter so unannotated files
/// are skipped in microseconds while supporting all 4 traceability syntaxes:
/// 1. Universal comment tag: `@req[impl ID@v1]`
/// 2. C# / .NET XDoc XML tags: `/// <req kind="impl" id="ID@v1" />`, `<satisfies id="..." />`, `<verifies .../>`, `<proves .../>`
/// 3. Doxygen / Javadoc / SV tags: `/// @satisfies ID@v1`, `\verifies ID@v1`, `@proves ID@v1`
/// 4. Native language attributes & decorators: `[ReqImpl("...")]`, `#[req_impl("...")]`, `@req_impl("...")`, `[[req::impl("...")]]`, `(* req_impl = "..." *)`
// @req[impl RF-AST-001@v1]
// @req[impl RF-AST-004@v1]
pub fn has_potential_req_marker(text: &str) -> bool {
    text.contains("@req[")
        || text.contains("<req ")
        || text.contains("<satisfies")
        || text.contains("<verifies")
        || text.contains("<proves")
        || text.contains("<refines")
        || text.contains("@satisfies")
        || text.contains("@verifies")
        || text.contains("@proves")
        || text.contains("\\satisfies")
        || text.contains("\\verifies")
        || text.contains("\\proves")
        || text.contains("ReqImpl")
        || text.contains("ReqVerify")
        || text.contains("ReqFormal")
        || text.contains("ReqRefines")
        || text.contains("Requirement(")
        || text.contains("[Req(")
        || text.contains("#[req(")
        || text.contains("@req(")
        || text.contains("req_impl")
        || text.contains("req_verify")
        || text.contains("req_formal")
        || text.contains("req_refines")
        || text.contains("req::")
}

fn tag_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"@req\[([^\]]+)\]").expect("valid static regex"))
}

fn xdoc_tag_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)<(req|satisfies|verifies|proves|refines)\b([^>]*?)/?>")
            .expect("valid static regex")
    })
}

fn xml_attr_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r#"([A-Za-z_][A-Za-z0-9_-]*)\s*=\s*(?:"([^"]*)"|'([^']*)')"#)
            .expect("valid static regex")
    })
}

fn doxygen_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(?im)[@\\](satisfies|verifies|proves|refines)\s+([A-Za-z][A-Za-z0-9._-]*(?:@v?[0-9]+)?)([^\r\n*]*)",
        )
        .expect("valid static regex")
    })
}

fn native_attr_kind_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        // Matches:
        // - C#: [ReqImpl("ID@v1")], [ReqVerify("ID@v1", Test = "...")], [Requirement("ID@v1", Kind = "verify")]
        // - Rust: #[req_impl("ID@v1")], #[req_verify("ID@v1")]
        // - Python: @req_impl("ID@v1"), @req_verify("ID@v1")
        // - C++20: [[req::impl("ID@v1")]], [[req::verify("ID@v1")]]
        Regex::new(
            r#"(?i)\b(?:req::(impl|verify|formal|refines)|req_(impl|verify|formal|refines)|Req(Impl|Verify|Formal|Refines)|Requirement)\s*\(([^)]*)\)"#,
        )
        .expect("valid static regex")
    })
}

fn native_attr_generic_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        // Matches `[Req("impl", "ID@v1")]`, `#[req(impl, "ID@v1")]`, `@req("verify", "ID@v1")`
        Regex::new(
            r#"(?i)(?:\[|#\[|@)\s*req\s*\(\s*"?(impl|verify|formal|refines)"?\s*,\s*"([^"]+)"([^)]*)\)"#,
        )
        .expect("valid static regex")
    })
}

fn sv_attr_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        // Matches SystemVerilog IEEE 1800-2023 synthesis-safe attributes:
        // `(* req_impl = "SV-001@v1" *)`, `(* req_formal = "SV-002@v1", prop = "p_no_overflow" *)`
        Regex::new(r#"(?i)\(\*([^*]*req_(?:impl|verify|formal|refines)[^*]*)\*\)"#)
            .expect("valid static regex")
    })
}

fn parse_kind(raw: &str) -> Option<AnnotationKind> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "impl" | "satisfies" | "implements" => Some(AnnotationKind::Impl),
        "verify" | "verifies" | "test" => Some(AnnotationKind::Verify),
        "formal" | "proves" | "proof" => Some(AnnotationKind::Formal),
        "refines" => Some(AnnotationKind::Refines),
        _ => None,
    }
}

fn split_id_version(raw: &str) -> (String, Option<String>) {
    let trimmed = raw.trim();
    match trimmed.split_once('@') {
        Some((id, ver)) if !id.is_empty() && !ver.is_empty() => (
            id.to_string(),
            Some(if ver.starts_with('v') {
                ver.to_string()
            } else {
                format!("v{ver}")
            }),
        ),
        _ => (trimmed.to_string(), None),
    }
}

fn parse_kv_pairs(rest: &str, attrs: &mut BTreeMap<String, String>) {
    for caps in xml_attr_re().captures_iter(rest) {
        if let Some(k) = caps.get(1) {
            let val = caps
                .get(2)
                .or_else(|| caps.get(3))
                .map(|m| m.as_str().to_string())
                .unwrap_or_default();
            attrs.insert(k.as_str().to_ascii_lowercase(), val);
        }
    }
    for tok in rest.split_whitespace() {
        if let Some((k, v)) = tok.split_once('=') {
            let key = k.trim_matches(|c: char| !c.is_alphanumeric() && c != '_');
            let val = v.trim_matches(|c: char| matches!(c, '"' | '\'' | ',' | ')'));
            if !key.is_empty() && !val.is_empty() {
                attrs
                    .entry(key.to_ascii_lowercase())
                    .or_insert_with(|| val.to_string());
            }
        }
    }
}

fn is_valid_req_id(id: &str) -> bool {
    let mut chars = id.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    first.is_ascii_alphabetic()
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

/// Remove inline markdown backtick spans (e.g., `` `<satisfies id="ID@v1" />` ``) so doc-comment
/// prose mentioning example syntax does not trigger false-positive requirement anchors.
fn strip_backtick_spans(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut in_tick = false;
    for ch in text.chars() {
        if ch == '`' {
            in_tick = !in_tick;
            out.push(' ');
        } else if !in_tick {
            out.push(ch);
        }
    }
    out
}

/// Extract requirement annotations from comments & docstrings:
/// - Universal `@req[...]`
/// - C# / .NET XDoc XML tags (`<req .../>`, `<satisfies .../>`, `<verifies .../>`, `<proves .../>`, `<refines .../>`)
/// - Doxygen / Javadoc / SV doc tags (`@satisfies`, `\verifies`, `@proves`, `\refines`)
///
/// Inline backtick code spans in doc-comments are ignored so prose examples never produce false positives.
// @req[impl RF-AST-001@v1]
// @req[impl RF-AST-004@v1]
pub fn parse_comment_annotations(text: &str) -> Vec<ParsedAnnotation> {
    let cleaned = strip_backtick_spans(text);
    let mut results = Vec::new();

    // 1. Universal `@req[<kind> <ID>[@v<N>] [key=val ...]]` comment tags
    for caps in tag_re().captures_iter(&cleaned) {
        let Some(m) = caps.get(1) else {
            continue;
        };
        let inner = m.as_str().trim();
        let mut tokens = inner.split_whitespace();
        let Some(kind_tok) = tokens.next() else {
            continue;
        };
        let Some(kind) = parse_kind(kind_tok) else {
            continue;
        };
        let Some(id_tok) = tokens.next() else {
            continue;
        };
        let (req_id, req_version) = split_id_version(id_tok);
        if !is_valid_req_id(&req_id) {
            continue;
        }
        let mut attrs = BTreeMap::new();
        for tok in tokens {
            if let Some((k, v)) = tok.split_once('=') {
                let v = v.trim_matches('"').trim_matches('\'');
                attrs.insert(k.to_ascii_lowercase(), v.to_string());
            }
        }
        results.push(ParsedAnnotation {
            kind,
            req_id,
            req_version,
            attrs,
        });
    }

    // 2. C# / .NET XDoc XML tags
    for caps in xdoc_tag_re().captures_iter(&cleaned) {
        let (Some(tag_m), Some(attr_m)) = (caps.get(1), caps.get(2)) else {
            continue;
        };
        let mut attrs = BTreeMap::new();
        for ac in xml_attr_re().captures_iter(attr_m.as_str()) {
            if let Some(k) = ac.get(1) {
                let val = ac
                    .get(2)
                    .or_else(|| ac.get(3))
                    .map(|m| m.as_str().to_string())
                    .unwrap_or_default();
                attrs.insert(k.as_str().to_ascii_lowercase(), val);
            }
        }
        let tag_lower = tag_m.as_str().to_ascii_lowercase();
        let kind = if tag_lower == "req" {
            attrs
                .remove("kind")
                .and_then(|k| parse_kind(&k))
                .unwrap_or(AnnotationKind::Impl)
        } else {
            let Some(k) = parse_kind(&tag_lower) else {
                continue;
            };
            k
        };
        let Some(raw_id) = attrs.remove("id").or_else(|| attrs.remove("req")) else {
            continue;
        };
        let (req_id, mut req_version) = split_id_version(&raw_id);
        if !is_valid_req_id(&req_id) {
            continue;
        }
        if req_version.is_none()
            && let Some(ver) = attrs.remove("version")
            && !ver.is_empty()
        {
            req_version = Some(if ver.starts_with('v') {
                ver
            } else {
                format!("v{ver}")
            });
        }
        results.push(ParsedAnnotation {
            kind,
            req_id,
            req_version,
            attrs,
        });
    }

    // 3. Doxygen / Javadoc / SV doc tags
    for caps in doxygen_re().captures_iter(&cleaned) {
        let (Some(k_m), Some(id_m)) = (caps.get(1), caps.get(2)) else {
            continue;
        };
        let Some(kind) = parse_kind(k_m.as_str()) else {
            continue;
        };
        let (req_id, req_version) = split_id_version(id_m.as_str());
        if !is_valid_req_id(&req_id) {
            continue;
        }
        let mut attrs = BTreeMap::new();
        if let Some(rest) = caps.get(3) {
            parse_kv_pairs(rest.as_str(), &mut attrs);
        }
        results.push(ParsedAnnotation {
            kind,
            req_id,
            req_version,
            attrs,
        });
    }

    results
}

/// Extract requirement annotations from real Tree-sitter native attribute/decorator AST nodes:
/// - C# attributes: `[ReqImpl("...")]`, `[ReqVerify("...")]`, `[Requirement("...", Kind = "...")]`
/// - Rust attributes: `#[req_impl("...")]`, `#[req(impl, "...")]`
/// - Python decorators: `@req_impl("...")`, `@req_verify("...")`
/// - C++20 attributes: `[[req::impl("...")]]`
/// - SystemVerilog IEEE 1800-2023 attributes: `(* req_impl = "..." *)`
// @req[impl RF-AST-004@v1]
pub fn parse_attribute_annotations(text: &str) -> Vec<ParsedAnnotation> {
    let mut results = Vec::new();

    // 4a. Typed native attributes/decorators
    for caps in native_attr_kind_re().captures_iter(text) {
        let Some(args_m) = caps.get(4) else {
            continue;
        };
        let args = args_m.as_str();
        let mut attrs = BTreeMap::new();
        parse_kv_pairs(args, &mut attrs);

        let kind_opt = caps
            .get(1)
            .or_else(|| caps.get(2))
            .or_else(|| caps.get(3))
            .and_then(|m| parse_kind(m.as_str()))
            .or_else(|| attrs.remove("kind").and_then(|k| parse_kind(&k)));
        let kind = kind_opt.unwrap_or(AnnotationKind::Impl);

        let raw_id = extract_first_quoted_arg(args).or_else(|| attrs.remove("id"));
        let Some(raw_id) = raw_id else {
            continue;
        };
        let (req_id, mut req_version) = split_id_version(&raw_id);
        if !is_valid_req_id(&req_id) {
            continue;
        }
        if req_version.is_none()
            && let Some(ver) = attrs.remove("version")
            && !ver.is_empty()
        {
            req_version = Some(if ver.starts_with('v') {
                ver
            } else {
                format!("v{ver}")
            });
        }
        results.push(ParsedAnnotation {
            kind,
            req_id,
            req_version,
            attrs,
        });
    }

    // 4b. Generic native attributes
    for caps in native_attr_generic_re().captures_iter(text) {
        let (Some(k_m), Some(id_m)) = (caps.get(1), caps.get(2)) else {
            continue;
        };
        let Some(kind) = parse_kind(k_m.as_str()) else {
            continue;
        };
        let (req_id, req_version) = split_id_version(id_m.as_str());
        if !is_valid_req_id(&req_id) {
            continue;
        }
        let mut attrs = BTreeMap::new();
        if let Some(rest) = caps.get(3) {
            parse_kv_pairs(rest.as_str(), &mut attrs);
        }
        results.push(ParsedAnnotation {
            kind,
            req_id,
            req_version,
            attrs,
        });
    }

    // 4c. SystemVerilog synthesis-safe attributes
    for caps in sv_attr_re().captures_iter(text) {
        let Some(body_m) = caps.get(1) else {
            continue;
        };
        let mut attrs = BTreeMap::new();
        parse_kv_pairs(body_m.as_str(), &mut attrs);
        for (key, kind) in [
            ("req_impl", AnnotationKind::Impl),
            ("req_verify", AnnotationKind::Verify),
            ("req_formal", AnnotationKind::Formal),
            ("req_refines", AnnotationKind::Refines),
        ] {
            if let Some(raw_id) = attrs.remove(key) {
                let (req_id, req_version) = split_id_version(&raw_id);
                if is_valid_req_id(&req_id) {
                    results.push(ParsedAnnotation {
                        kind,
                        req_id,
                        req_version,
                        attrs: attrs.clone(),
                    });
                }
            }
        }
    }

    results
}

/// Extract all requirement annotations (both comment/XDoc/Doxygen and native attributes)
/// for fallback scanning and unit tests.
// @req[impl RF-AST-001@v1]
// @req[impl RF-AST-004@v1]
pub fn parse_annotations_in_text(text: &str) -> Vec<ParsedAnnotation> {
    let mut results = parse_comment_annotations(text);
    results.extend(parse_attribute_annotations(text));
    results
}

fn extract_first_quoted_arg(args: &str) -> Option<String> {
    let trimmed = args.trim();
    for quote in ['"', '\''] {
        if let Some(rest) = trimmed.strip_prefix(quote)
            && let Some(end) = rest.find(quote)
        {
            return Some(rest[..end].to_string());
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    // @req[verify RF-AST-001@v1]
    #[test]
    fn parses_all_annotation_kinds_and_attrs() {
        let sample = r#"
            // @req[impl RF-AST-001@v1]
            # @req[verify DEMO-PY-001@v2 test=test_router.py::test_classify]
            /* @req[formal DEMO-SV-002@v1 prop=p_no_overflow] */
            // @req[refines SYS-001]
        "#;
        let parsed = parse_annotations_in_text(sample);
        assert_eq!(parsed.len(), 4);
        assert_eq!(parsed[0].kind, AnnotationKind::Impl);
        assert_eq!(parsed[0].req_id, "RF-AST-001");
        assert_eq!(parsed[0].req_version.as_deref(), Some("v1"));

        assert_eq!(parsed[1].kind, AnnotationKind::Verify);
        assert_eq!(parsed[1].req_id, "DEMO-PY-001");
        assert_eq!(parsed[1].req_version.as_deref(), Some("v2"));
        assert_eq!(
            parsed[1].attrs.get("test").map(String::as_str),
            Some("test_router.py::test_classify")
        );

        assert_eq!(parsed[2].kind, AnnotationKind::Formal);
        assert_eq!(
            parsed[2].attrs.get("prop").map(String::as_str),
            Some("p_no_overflow")
        );

        assert_eq!(parsed[3].kind, AnnotationKind::Refines);
        assert_eq!(parsed[3].req_version, None);
    }

    // @req[verify RF-AST-004@v1]
    #[test]
    fn parses_xdoc_doxygen_and_native_language_attributes() {
        let sample = r#"
            /// <req kind="impl" id="DOC-031" version="v1" />
            /// <satisfies id="DOC-032@v2" />
            /// <verifies id="DOC-031@v1" test="ConfigCases.Load" />
            /// @satisfies CPP-001@v1
            /// \proves SV-002@v1 prop=p_no_overflow
            [ReqImpl("CS-001@v1")]
            [Requirement("CS-002@v1", Kind = "verify")]
            #[req_impl("RS-001@v1")]
            @req_verify("PY-001@v1")
            [[req::impl("CPP-002@v1")]]
            (* req_formal = "SV-003@v1", prop = "p_reset" *)
        "#;
        let parsed = parse_annotations_in_text(sample);
        let ids: Vec<(&str, AnnotationKind, Option<&str>)> = parsed
            .iter()
            .map(|p| (p.req_id.as_str(), p.kind, p.req_version.as_deref()))
            .collect();

        assert!(ids.contains(&("DOC-031", AnnotationKind::Impl, Some("v1"))));
        assert!(ids.contains(&("DOC-032", AnnotationKind::Impl, Some("v2"))));
        assert!(ids.contains(&("DOC-031", AnnotationKind::Verify, Some("v1"))));
        assert!(ids.contains(&("CPP-001", AnnotationKind::Impl, Some("v1"))));
        assert!(ids.contains(&("SV-002", AnnotationKind::Formal, Some("v1"))));
        assert!(ids.contains(&("CS-001", AnnotationKind::Impl, Some("v1"))));
        assert!(ids.contains(&("CS-002", AnnotationKind::Verify, Some("v1"))));
        assert!(ids.contains(&("RS-001", AnnotationKind::Impl, Some("v1"))));
        assert!(ids.contains(&("PY-001", AnnotationKind::Verify, Some("v1"))));
        assert!(ids.contains(&("CPP-002", AnnotationKind::Impl, Some("v1"))));
        assert!(ids.contains(&("SV-003", AnnotationKind::Formal, Some("v1"))));
    }
}
