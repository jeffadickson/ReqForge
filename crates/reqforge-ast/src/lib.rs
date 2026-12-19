pub mod annotation;

use annotation::{
    ParsedAnnotation, has_potential_req_marker, parse_annotations_in_text,
    parse_attribute_annotations, parse_comment_annotations,
};
use regex::Regex;
use reqforge_core::{
    AnchorQuality, AnnotationKind, CodeAnnotation, Language, hex_lower, portable_path,
    sha256_lf_str,
};
use sha2::{Digest, Sha256};
use std::path::Path;
use std::sync::OnceLock;
use tree_sitter::{Node, Parser};

/// Extract all requirement annotations (`@req[...]`, C# XDoc `<req .../>`/`<satisfies .../>`,
/// Doxygen `@satisfies`/`@verifies`, and native attributes/decorators) in `source`, anchored to
/// Tree-sitter AST symbols (with deterministic regex fallback for unsupported languages).
// @req[impl RF-AST-002@v1]
// @req[impl RF-AST-004@v1]
pub fn extract_annotations(
    rel_path: &str,
    source: &str,
    custom_assertion_patterns: &[String],
) -> Vec<CodeAnnotation> {
    let portable = portable_path(rel_path);
    let ext = Path::new(&portable)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("");
    let language = Language::from_extension(ext);

    // Fast path: skip Tree-sitter completely if the file contains no known requirement marker!
    if !has_potential_req_marker(source) {
        return Vec::new();
    }

    match language {
        Language::Unknown => extract_fallback(&portable, source, custom_assertion_patterns),
        lang => extract_with_treesitter(&portable, source, lang, custom_assertion_patterns),
    }
}

/// Resolve a non-invasive external link (`file` + `symbol_name`) onto its Tree-sitter AST span
/// and normalized `symbol_sha256` without modifying the target source file.
// @req[impl RF-AST-002@v1]
pub fn resolve_external_symbol(
    link: &reqforge_core::ExternalLink,
    source: &str,
    custom_assertion_patterns: &[String],
) -> Option<CodeAnnotation> {
    let portable = portable_path(&link.file);
    let ext = Path::new(&portable)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("");
    let lang = Language::from_extension(ext);
    let ts_lang = ts_language(lang)?;
    let mut parser = Parser::new();
    parser.set_language(&ts_lang).ok()?;
    let tree = parser.parse(source, None)?;
    let bytes = source.as_bytes();
    let mut symbols = Vec::new();
    collect_symbol_nodes(tree.root_node(), lang, &mut symbols);

    let matched_node = symbols.into_iter().find(|&node| {
        let name = extract_symbol_name(node, bytes, lang);
        name == link.symbol || name.ends_with(&format!("::{}", link.symbol))
    })?;

    let ann = ParsedAnnotation {
        kind: link.kind,
        req_id: link.req_id.clone(),
        req_version: link.req_version.clone(),
        attrs: Default::default(),
    };
    let comment_line = matched_node.start_position().row + 1;
    Some(build_code_annotation(
        &portable,
        source,
        bytes,
        lang,
        comment_line,
        ann,
        Some(matched_node),
        custom_assertion_patterns,
    ))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveredSymbol {
    pub file: String,
    pub language: Language,
    pub name: String,
    pub kind: String,
    pub start_line: usize,
    pub end_line: usize,
    pub is_test: bool,
    pub body_text: String,
}

/// Discover code symbols and identify likely test functions using Tree-sitter AST spans.
pub fn discover_symbols(rel_path: &str, source: &str) -> Vec<DiscoveredSymbol> {
    let portable = portable_path(rel_path);
    let ext = Path::new(&portable)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("");
    let lang = Language::from_extension(ext);
    let Some(ts_lang) = ts_language(lang) else {
        return Vec::new();
    };
    let mut parser = Parser::new();
    if parser.set_language(&ts_lang).is_err() {
        return Vec::new();
    }
    let Some(tree) = parser.parse(source, None) else {
        return Vec::new();
    };

    let bytes = source.as_bytes();
    let lines: Vec<&str> = source.lines().collect();
    let mut nodes = Vec::new();
    collect_symbol_nodes(tree.root_node(), lang, &mut nodes);

    let mut out = Vec::with_capacity(nodes.len());
    for node in nodes {
        let name = extract_symbol_name(node, bytes, lang);
        let start_line = node.start_position().row + 1;
        let end_line = node.end_position().row + 1;
        let body_text = node.utf8_text(bytes).unwrap_or("").to_string();

        let prev_start = start_line.saturating_sub(4);
        let prev_end = start_line.saturating_sub(1).min(lines.len());
        let prev_context = if prev_start < prev_end {
            lines[prev_start..prev_end].join("\n")
        } else {
            String::new()
        };
        let header_line = lines.get(start_line.saturating_sub(1)).copied().unwrap_or("");
        let is_test = name.starts_with("test_")
            || name.starts_with("Test")
            || name.starts_with("Should")
            || prev_context.contains("#[test]")
            || prev_context.contains("::test]")
            || prev_context.contains("[Test]")
            || prev_context.contains("[Fact]")
            || prev_context.contains("[Theory]")
            || prev_context.contains("@pytest")
            || prev_context.contains("TEST(")
            || prev_context.contains("TEST_F(")
            || header_line.contains("TEST(")
            || header_line.contains("TEST_F(");

        out.push(DiscoveredSymbol {
            file: portable.clone(),
            language: lang,
            name,
            kind: node.kind().to_string(),
            start_line,
            end_line,
            is_test,
            body_text,
        });
    }
    out
}

fn ts_language(lang: Language) -> Option<tree_sitter::Language> {
    match lang {
        Language::Rust => Some(tree_sitter_rust::LANGUAGE.into()),
        Language::Python => Some(tree_sitter_python::LANGUAGE.into()),
        Language::C => Some(tree_sitter_c::LANGUAGE.into()),
        Language::Cpp => Some(tree_sitter_cpp::LANGUAGE.into()),
        Language::SystemVerilog => Some(tree_sitter_systemverilog::LANGUAGE.into()),
        Language::CSharp => Some(tree_sitter_c_sharp::LANGUAGE.into()),
        Language::Unknown => None,
    }
}

fn extract_with_treesitter(
    rel_path: &str,
    source: &str,
    lang: Language,
    custom_assertion_patterns: &[String],
) -> Vec<CodeAnnotation> {
    let Some(ts_lang) = ts_language(lang) else {
        return extract_fallback(rel_path, source, custom_assertion_patterns);
    };
    let mut parser = Parser::new();
    if parser.set_language(&ts_lang).is_err() {
        return extract_fallback(rel_path, source, custom_assertion_patterns);
    }
    let Some(tree) = parser.parse(source, None) else {
        return extract_fallback(rel_path, source, custom_assertion_patterns);
    };

    let bytes = source.as_bytes();
    let root = tree.root_node();

    // 1. Collect all comment nodes, Python docstrings, AND native attribute/decorator nodes.
    let mut carrier_nodes = Vec::new();
    collect_annotation_carrier_nodes(root, bytes, lang, &mut carrier_nodes);

    // 2. Also collect all candidate symbol nodes for fallback proximity anchoring.
    let mut symbol_nodes = Vec::new();
    collect_symbol_nodes(root, lang, &mut symbol_nodes);

    let mut out = Vec::new();
    for cnode in carrier_nodes {
        let Ok(ctext) = cnode.utf8_text(bytes) else {
            continue;
        };
        if !has_potential_req_marker(ctext) {
            continue;
        }
        let parsed = if is_native_attribute_node(cnode, lang) {
            parse_attribute_annotations(ctext)
        } else {
            parse_comment_annotations(ctext)
        };
        if parsed.is_empty() {
            continue;
        }
        let comment_line = cnode.start_position().row + 1;
        let anchor = find_anchor_node(cnode, root, &symbol_nodes, lang, bytes);

        for ann in parsed {
            out.push(build_code_annotation(
                rel_path,
                source,
                bytes,
                lang,
                comment_line,
                ann,
                anchor,
                custom_assertion_patterns,
            ));
        }
    }

    out
}

fn is_comment_node(node: Node<'_>) -> bool {
    let k = node.kind();
    k.contains("comment")
}

fn is_native_attribute_node(node: Node<'_>, lang: Language) -> bool {
    let k = node.kind();
    match lang {
        Language::Rust => k == "attribute_item" || k == "inner_attribute_item",
        Language::Python => k == "decorator",
        Language::CSharp => k == "attribute_list",
        Language::Cpp | Language::C => k == "attribute_declaration" || k == "attribute_specifier",
        Language::SystemVerilog => k == "attribute_instance",
        Language::Unknown => false,
    }
}

fn collect_annotation_carrier_nodes<'a>(
    node: Node<'a>,
    bytes: &[u8],
    lang: Language,
    out: &mut Vec<Node<'a>>,
) {
    if is_comment_node(node) || is_native_attribute_node(node, lang) {
        out.push(node);
        return;
    }
    // Support Python docstrings as annotation carriers.
    if lang == Language::Python
        && node.kind() == "expression_statement"
        && let Some(child) = node.named_child(0)
        && child.kind() == "string"
        && let Ok(t) = child.utf8_text(bytes)
        && has_potential_req_marker(t)
    {
        out.push(child);
        return;
    }
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        collect_annotation_carrier_nodes(child, bytes, lang, out);
    }
}

// @req[impl RF-AST-003@v1]
fn is_target_symbol(node: Node<'_>, lang: Language) -> bool {
    let k = node.kind();
    match lang {
        Language::Rust => matches!(
            k,
            "function_item"
                | "impl_item"
                | "struct_item"
                | "enum_item"
                | "trait_item"
                | "mod_item"
                | "const_item"
                | "static_item"
        ),
        Language::Python => matches!(
            k,
            "function_definition" | "class_definition" | "decorated_definition"
        ),
        Language::C => matches!(
            k,
            "function_definition" | "struct_specifier" | "enum_specifier" | "declaration"
        ),
        Language::Cpp => matches!(
            k,
            "function_definition"
                | "class_specifier"
                | "struct_specifier"
                | "namespace_definition"
        ),
        Language::SystemVerilog => matches!(
            k,
            "module_declaration"
                | "interface_declaration"
                | "package_declaration"
                | "class_declaration"
                | "property_declaration"
                | "sequence_declaration"
                | "always_construct"
                | "function_declaration"
                | "task_declaration"
                | "concurrent_assertion_item"
                | "immediate_assertion_statement"
                | "assert_property_statement"
                | "cover_property_statement"
                | "generate_region"
                | "loop_generate_construct"
                | "continuous_assign"
        ),
        Language::CSharp => matches!(
            k,
            "method_declaration"
                | "class_declaration"
                | "record_declaration"
                | "struct_declaration"
                | "interface_declaration"
                | "property_declaration"
                | "constructor_declaration"
        ),
        Language::Unknown => false,
    }
}

fn is_decorator_or_attr(node: Node<'_>, lang: Language) -> bool {
    let k = node.kind();
    if is_comment_node(node) {
        return true;
    }
    match lang {
        Language::Rust => k == "attribute_item" || k == "inner_attribute_item",
        Language::Python => k == "decorator",
        Language::SystemVerilog => k == "attribute_instance",
        Language::CSharp => k == "attribute_list",
        _ => false,
    }
}

fn collect_symbol_nodes<'a>(node: Node<'a>, lang: Language, out: &mut Vec<Node<'a>>) {
    if is_target_symbol(node, lang) {
        out.push(node);
    }
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        collect_symbol_nodes(child, lang, out);
    }
}

fn find_anchor_node<'a>(
    cnode: Node<'a>,
    _root: Node<'a>,
    all_symbols: &[Node<'a>],
    lang: Language,
    bytes: &[u8],
) -> Option<Node<'a>> {
    // 0. For native attribute/decorator nodes (C# attribute_list, Python decorator, C++ attribute,
    //    SV attribute_instance), Tree-sitter often places them as direct children of the target symbol.
    if is_native_attribute_node(cnode, lang)
        && let Some(parent) = cnode.parent()
        && is_target_symbol(parent, lang)
    {
        return Some(parent);
    }

    // 1. Check following siblings (skipping adjacent comments / attributes / decorators).
    let mut sib = cnode.next_sibling();
    while let Some(s) = sib {
        if is_decorator_or_attr(s, lang) {
            sib = s.next_sibling();
            continue;
        }
        if is_target_symbol(s, lang) {
            return Some(s);
        }
        // In C++, GoogleTest macros like `TEST(Suite, Case) { ... }` may parse as
        // `function_definition` or `expression_statement` / `declaration`.
        if lang == Language::Cpp
            && let Ok(txt) = s.utf8_text(bytes)
                && txt.trim_start().starts_with("TEST") {
                    return Some(s);
                }
        // In SystemVerilog, a label or assertion block might wrap a concurrent_assertion_item
        if lang == Language::SystemVerilog
            && let Some(found) = first_descendant_symbol(s, lang)
                && found.start_position().row <= cnode.end_position().row + 3 {
                    return Some(found);
                }
        break;
    }

    // 2. Check next target symbol starting within 4 lines after the comment (handles
    //    tree-sitter grammars where comments attach inside a slightly different wrapper node).
    let c_end_row = cnode.end_position().row;
    let mut best_after: Option<Node<'a>> = None;
    for &sym in all_symbols {
        let s_row = sym.start_position().row;
        if s_row >= c_end_row && s_row <= c_end_row + 4 {
            // Prefer the outermost symbol starting on the earliest row (e.g., decorated_definition
            // over inner function_definition, or always_construct over inner statement).
            match best_after {
                None => best_after = Some(sym),
                Some(prev) => {
                    if s_row < prev.start_position().row
                        || (s_row == prev.start_position().row
                            && sym.byte_range().len() > prev.byte_range().len())
                    {
                        best_after = Some(sym);
                    }
                }
            }
        }
    }
    if best_after.is_some() {
        return best_after;
    }

    // 3. Check enclosing ancestor symbol (e.g., comment placed inside a function or module body).
    let mut cur = cnode.parent();
    while let Some(p) = cur {
        if is_target_symbol(p, lang) {
            return Some(p);
        }
        cur = p.parent();
    }

    None
}

fn first_descendant_symbol<'a>(node: Node<'a>, lang: Language) -> Option<Node<'a>> {
    if is_target_symbol(node, lang) {
        return Some(node);
    }
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if let Some(f) = first_descendant_symbol(child, lang) {
            return Some(f);
        }
    }
    None
}

/// Compute SHA-256 over the comment- and whitespace-normalized Tree-sitter token stream.
// @req[impl RF-AST-002@v1]
pub fn normalized_ast_sha256(node: Node<'_>, bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hash_normalized_tokens(node, bytes, &mut hasher);
    hex_lower(&hasher.finalize())
}

fn hash_normalized_tokens(node: Node<'_>, bytes: &[u8], hasher: &mut Sha256) {
    if is_comment_node(node) {
        return;
    }
    if node.child_count() == 0 {
        let text = node.utf8_text(bytes).unwrap_or("");
        let trimmed = text.trim();
        if trimmed == "," {
            // Skip trailing comma before closing delimiter so formatter wrapping (rustfmt/black)
            // does not cause false symbol staleness.
            let mut sib = node.next_sibling();
            while let Some(s) = sib {
                if is_comment_node(s) {
                    sib = s.next_sibling();
                    continue;
                }
                if matches!(s.kind(), ")" | "}" | "]") {
                    return;
                }
                break;
            }
        }
        if !trimmed.is_empty() {
            hasher.update(node.kind().as_bytes());
            hasher.update([0x1f]);
            hasher.update(trimmed.as_bytes());
            hasher.update([0x00]);
        }
        return;
    }
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        hash_normalized_tokens(child, bytes, hasher);
    }
}

#[allow(clippy::too_many_arguments)]
fn build_code_annotation(
    rel_path: &str,
    source: &str,
    bytes: &[u8],
    lang: Language,
    comment_line: usize,
    ann: ParsedAnnotation,
    anchor: Option<Node<'_>>,
    custom_assertion_patterns: &[String],
) -> CodeAnnotation {
    let total_lines = source.lines().count().max(1);
    let (symbol, symbol_kind, start_line, end_line, symbol_sha256, anchor_quality, node_text) =
        if let Some(node) = anchor {
            let sym_name = extract_symbol_name(node, bytes, lang);
            let sym_kind = node.kind().to_string();
            let s_line = node.start_position().row + 1;
            let e_line = node.end_position().row + 1;
            let sha = normalized_ast_sha256(node, bytes);
            let txt = collect_non_comment_text(node, bytes);
            (sym_name, sym_kind, s_line, e_line, sha, AnchorQuality::Ast, txt)
        } else {
            let end_l = (comment_line + 1).min(total_lines);
            let fallback_slice = source
                .lines()
                .skip(comment_line.saturating_sub(1))
                .take(end_l.saturating_sub(comment_line.saturating_sub(1)))
                .collect::<Vec<_>>()
                .join("\n");
            (
                format!("{rel_path}:L{comment_line}"),
                "file_span".to_string(),
                comment_line,
                end_l,
                sha256_lf_str(&fallback_slice),
                AnchorQuality::Fallback,
                fallback_slice,
            )
        };

    let canonical_test_id = if ann.kind == AnnotationKind::Verify {
        ann.attrs
            .get("test")
            .cloned()
            .or_else(|| derive_canonical_test_id(rel_path, lang, &symbol, anchor, bytes))
    } else {
        None
    };

    let has_assertions = if ann.kind == AnnotationKind::Verify {
        detect_assertions(lang, &node_text, custom_assertion_patterns)
    } else {
        true
    };

    let doc_summary = extract_leading_doc_summary(source, start_line);

    CodeAnnotation {
        kind: ann.kind,
        req_id: ann.req_id,
        req_version: ann.req_version,
        attrs: ann.attrs,
        language: lang,
        file: rel_path.to_string(),
        comment_line,
        symbol,
        symbol_kind,
        start_line,
        end_line,
        symbol_sha256,
        anchor_quality,
        doc_summary,
        canonical_test_id,
        has_assertions,
    }
}

/// Extract structured leading doc-comments (`///`, `//!`, `/** ... */`, C# XML `<summary>`)
/// immediately above `start_line` (1-based), ignoring bare `@req[...]` tag lines.
// @req[impl RF-AST-003@v1]
fn extract_leading_doc_summary(source: &str, start_line: usize) -> Option<String> {
    let lines: Vec<&str> = source.lines().collect();
    if start_line <= 1 || lines.is_empty() {
        return None;
    }
    let mut collected = Vec::new();
    let mut idx = start_line.saturating_sub(2).min(lines.len().saturating_sub(1));
    loop {
        let trimmed = lines[idx].trim();
        if trimmed.is_empty()
            || trimmed.starts_with('[')
            || trimmed.starts_with("#[")
            || trimmed.starts_with('@')
            || trimmed.starts_with("(*")
        {
            if idx == 0 {
                break;
            }
            idx -= 1;
            continue;
        }
        if let Some(doc) = trimmed
            .strip_prefix("///")
            .or_else(|| trimmed.strip_prefix("//!"))
        {
            let clean = strip_xml_doc_tags(doc.trim());
            if !clean.is_empty() && !has_potential_req_marker(doc) {
                collected.push(clean);
            }
        } else if trimmed.starts_with("//") && trimmed.contains("@req[") {
            // Skip plain @req comment lines directly between doc-comment and symbol
        } else if trimmed.starts_with('*') || trimmed.starts_with("/**") || trimmed.ends_with("*/")
        {
            let clean = trimmed
                .trim_start_matches("/**")
                .trim_end_matches("*/")
                .trim_start_matches('*')
                .trim();
            if !clean.is_empty() && !clean.contains("@req[") {
                collected.push(clean.to_string());
            }
            if trimmed.starts_with("/**") {
                break;
            }
        } else {
            break;
        }
        if idx == 0 {
            break;
        }
        idx -= 1;
    }
    if collected.is_empty() {
        return None;
    }
    collected.reverse();
    Some(collected.join(" "))
}

fn strip_xml_doc_tags(s: &str) -> String {
    static XML_RE: OnceLock<Regex> = OnceLock::new();
    let re = XML_RE.get_or_init(|| Regex::new(r"</?[A-Za-z][^>]*>").unwrap());
    re.replace_all(s, "").trim().to_string()
}

fn collect_non_comment_text(node: Node<'_>, bytes: &[u8]) -> String {
    let mut out = String::new();
    collect_non_comment_inner(node, bytes, &mut out);
    out
}

fn collect_non_comment_inner(node: Node<'_>, bytes: &[u8], out: &mut String) {
    if is_comment_node(node) {
        return;
    }
    if node.child_count() == 0 {
        if let Ok(t) = node.utf8_text(bytes) {
            out.push_str(t);
            out.push(' ');
        }
        return;
    }
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        collect_non_comment_inner(child, bytes, out);
    }
}

fn extract_symbol_name(node: Node<'_>, bytes: &[u8], lang: Language) -> String {
    // Unwrap Python decorated_definition
    if lang == Language::Python && node.kind() == "decorated_definition" {
        let mut cursor = node.walk();
        for child in node.named_children(&mut cursor) {
            if matches!(child.kind(), "function_definition" | "class_definition") {
                return extract_symbol_name(child, bytes, lang);
            }
        }
    }

    // Check GoogleTest macros in C++
    if lang == Language::Cpp
        && let Ok(txt) = node.utf8_text(bytes)
            && let Some(gt) = parse_gtest_name(txt) {
                return gt;
            }

    // Standard Tree-sitter `name` field works across Rust, Python, C, C++
    if let Some(name_node) = node.child_by_field_name("name")
        && let Ok(t) = name_node.utf8_text(bytes) {
            let trimmed = t.trim();
            if !trimmed.is_empty() {
                return trimmed.to_string();
            }
        }

    // C/C++ function_definition stores name inside declarator
    if matches!(lang, Language::C | Language::Cpp)
        && let Some(decl) = node.child_by_field_name("declarator")
            && let Some(ident) = find_first_identifier(decl, bytes) {
                return ident;
            }

    // Rust impl_item: try `type` field
    if lang == Language::Rust && node.kind() == "impl_item"
        && let Some(ty) = node.child_by_field_name("type")
            && let Ok(t) = ty.utf8_text(bytes) {
                return format!("impl {}", t.trim());
            }

    // SystemVerilog: inspect header/identifier or assertion label
    if lang == Language::SystemVerilog {
        let text = node.utf8_text(bytes).unwrap_or("");
        if node.kind() == "module_declaration"
            && let Some(m) = sv_module_re().captures(text)
            && let Some(cap) = m.get(1)
        {
            return cap.as_str().to_string();
        }
        if node.kind() == "always_construct" {
            let head = text.split_whitespace().next().unwrap_or("always");
            return format!("{head}@L{}", node.start_position().row + 1);
        }
        if let Some(m) = sv_label_re().captures(text.trim_start())
            && let Some(cap) = m.get(1)
        {
            return cap.as_str().to_string();
        }
        if let Some(ident) = find_first_identifier(node, bytes) {
            return ident;
        }
    }

    format!("{}@L{}", node.kind(), node.start_position().row + 1)
}

fn sv_module_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\bmodule\s+(?:automatic\s+|static\s+)?([A-Za-z_]\w*)").unwrap())
}

fn sv_label_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^([A-Za-z_]\w*)\s*:").unwrap())
}

fn gtest_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"\bTEST(?:_F|_P)?\s*\(\s*([A-Za-z_]\w*)\s*,\s*([A-Za-z_]\w*)\s*\)").unwrap()
    })
}

fn parse_gtest_name(text: &str) -> Option<String> {
    let caps = gtest_re().captures(text)?;
    Some(format!(
        "{}.{}",
        caps.get(1)?.as_str(),
        caps.get(2)?.as_str()
    ))
}

fn find_first_identifier(node: Node<'_>, bytes: &[u8]) -> Option<String> {
    let k = node.kind();
    if matches!(
        k,
        "identifier" | "field_identifier" | "qualified_identifier" | "simple_identifier"
    )
        && let Ok(t) = node.utf8_text(bytes) {
            let s = t.trim();
            if !s.is_empty() {
                return Some(s.to_string());
            }
        }
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if let Some(id) = find_first_identifier(child, bytes) {
            return Some(id);
        }
    }
    None
}

fn derive_canonical_test_id(
    rel_path: &str,
    lang: Language,
    symbol: &str,
    anchor: Option<Node<'_>>,
    bytes: &[u8],
) -> Option<String> {
    match lang {
        Language::Rust => {
            let mut mods = Vec::new();
            if let Some(mut cur) = anchor.and_then(|n| n.parent()) {
                while let Some(p) = cur.parent() {
                    if cur.kind() == "mod_item"
                        && let Some(name) = cur.child_by_field_name("name")
                            && let Ok(t) = name.utf8_text(bytes) {
                                mods.push(t.trim().to_string());
                            }
                    cur = p;
                }
            }
            mods.reverse();
            if mods.is_empty() {
                Some(symbol.to_string())
            } else {
                mods.push(symbol.to_string());
                Some(mods.join("::"))
            }
        }
        Language::Python => {
            let mut classes = Vec::new();
            if let Some(mut cur) = anchor.and_then(|n| n.parent()) {
                while let Some(p) = cur.parent() {
                    if cur.kind() == "class_definition"
                        && let Some(name) = cur.child_by_field_name("name")
                            && let Ok(t) = name.utf8_text(bytes) {
                                classes.push(t.trim().to_string());
                            }
                    cur = p;
                }
            }
            classes.reverse();
            let mut parts = vec![rel_path.to_string()];
            parts.extend(classes);
            parts.push(symbol.to_string());
            Some(parts.join("::"))
        }
        Language::Cpp | Language::C => Some(symbol.to_string()),
        Language::SystemVerilog => Some(symbol.to_string()),
        Language::CSharp => Some(symbol.to_string()),
        Language::Unknown => Some(symbol.to_string()),
    }
}

/// Anti-gaming assertion detector on comment-stripped verify symbol text.
// @req[impl RF-GUARD-001@v1]
pub fn detect_assertions(
    lang: Language,
    non_comment_text: &str,
    custom_patterns: &[String],
) -> bool {
    let compact = non_comment_text
        .replace(" !", "!")
        .replace(" (", "(")
        .replace(" . ", ".");
    for pat in custom_patterns {
        if !pat.is_empty() && (non_comment_text.contains(pat) || compact.contains(pat)) {
            return true;
        }
    }
    match lang {
        Language::Rust => {
            compact.contains("assert!")
                || compact.contains("assert_eq!")
                || compact.contains("assert_ne!")
                || compact.contains("debug_assert")
                || compact.contains("matches!")
                || compact.contains("should_panic")
                || compact.contains("unwrap_err(")
                || compact.contains("expect(")
                || compact.contains("panic!")
        }
        Language::Python => {
            non_comment_text.contains("assert ")
                || compact.contains("assert(")
                || compact.contains("pytest.raises")
                || compact.contains("self.assert")
                || compact.contains("assertEqual")
                || compact.contains("assertTrue")
                || compact.contains("assertFalse")
        }
        Language::C | Language::Cpp => {
            compact.contains("EXPECT_")
                || compact.contains("ASSERT_")
                || compact.contains("assert(")
                || compact.contains("REQUIRE(")
                || compact.contains("CHECK(")
        }
        Language::SystemVerilog => {
            non_comment_text.contains("assert")
                || compact.contains("`FAIL")
                || compact.contains("$error")
                || compact.contains("$fatal")
        }
        Language::CSharp => {
            compact.contains("Assert.")
                || compact.contains("Assert(")
                || compact.contains("Should(")
                || compact.contains("ShouldBe")
                || compact.contains("Data.Require(")
        }
        Language::Unknown => non_comment_text.contains("assert"),
    }
}

fn extract_fallback(
    rel_path: &str,
    source: &str,
    custom_assertion_patterns: &[String],
) -> Vec<CodeAnnotation> {
    let lines: Vec<&str> = source.lines().collect();
    let mut out = Vec::new();
    for (idx, line) in lines.iter().enumerate() {
        if !line.contains("@req[") {
            continue;
        }
        let comment_line = idx + 1;
        for ann in parse_annotations_in_text(line) {
            let next_line = (comment_line + 1).min(lines.len().max(1));
            let snippet = lines
                .get(idx..next_line.min(lines.len()))
                .unwrap_or(&[])
                .join("\n");
            let canonical_test_id = if ann.kind == AnnotationKind::Verify {
                ann.attrs.get("test").cloned()
            } else {
                None
            };
            let has_assertions = if ann.kind == AnnotationKind::Verify {
                detect_assertions(Language::Unknown, &snippet, custom_assertion_patterns)
            } else {
                true
            };
            out.push(CodeAnnotation {
                kind: ann.kind,
                req_id: ann.req_id,
                req_version: ann.req_version,
                attrs: ann.attrs,
                language: Language::Unknown,
                file: rel_path.to_string(),
                comment_line,
                symbol: format!("{rel_path}:L{comment_line}"),
                symbol_kind: "fallback_span".to_string(),
                start_line: comment_line,
                end_line: next_line,
                symbol_sha256: sha256_lf_str(&snippet),
                anchor_quality: AnchorQuality::Fallback,
                doc_summary: None,
                canonical_test_id,
                has_assertions,
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    // @req[verify RF-AST-002@v1]
    #[test]
    fn anchors_polyglot_symbols_and_normalizes_symbol_sha256() {
        // 1. Rust: formatting & comment edits keep same symbol_sha256; logic edit changes it.
        let rust_a = r#"
// @req[impl DEMO-RS@v1]
pub fn add(a: u32, b: u32) -> u32 {
    // a comment
    a + b
}
"#;
        let rust_b = r#"
// @req[impl DEMO-RS@v1]
pub fn add(
    a: u32,
    b: u32,
) -> u32 {
    /* different comment */
    a + b
}
"#;
        let rust_c = r#"
// @req[impl DEMO-RS@v1]
pub fn add(a: u32, b: u32) -> u32 {
    a.wrapping_add(b)
}
"#;
        let a = extract_annotations("src/lib.rs", rust_a, &[]);
        let b = extract_annotations("src/lib.rs", rust_b, &[]);
        let c = extract_annotations("src/lib.rs", rust_c, &[]);
        assert_eq!(a.len(), 1);
        assert_eq!(a[0].symbol, "add");
        assert_eq!(a[0].anchor_quality, AnchorQuality::Ast);
        assert_eq!(a[0].symbol_sha256, b[0].symbol_sha256);
        assert_ne!(a[0].symbol_sha256, c[0].symbol_sha256);

        // 2. Python
        let py = r#"
# @req[impl DEMO-PY@v1]
def classify(prio: int) -> str:
    return "high" if prio > 5 else "low"

# @req[verify DEMO-PY@v1]
def test_classify():
    assert classify(7) == "high"
"#;
        let py_anns = extract_annotations("python/router.py", py, &[]);
        assert_eq!(py_anns.len(), 2);
        assert_eq!(py_anns[0].symbol, "classify");
        assert_eq!(py_anns[1].symbol, "test_classify");
        assert!(py_anns[1].has_assertions);
        assert_eq!(
            py_anns[1].canonical_test_id.as_deref(),
            Some("python/router.py::test_classify")
        );

        // 3. C++ with GoogleTest
        let cpp = r#"
// @req[impl DEMO-CPP@v1]
int refill(int tokens) {
    return tokens + 1;
}

// @req[verify DEMO-CPP@v1]
TEST(LimiterSuite, RefillsTokens) {
    EXPECT_EQ(refill(2), 3);
}
"#;
        let cpp_anns = extract_annotations("cpp/limiter.cpp", cpp, &[]);
        assert_eq!(cpp_anns.len(), 2);
        assert_eq!(cpp_anns[0].symbol, "refill");
        assert_eq!(cpp_anns[1].symbol, "LimiterSuite.RefillsTokens");
        assert!(cpp_anns[1].has_assertions);

        // 4. SystemVerilog IEEE 1800 (module, always_ff, SVA assert property)
        let sv = r#"
module sync_fifo (
    input logic clk,
    input logic rst_n,
    input logic wr_en,
    input logic full,
    output logic [3:0] wr_ptr
);
    // @req[impl DEMO-SV-001@v1]
    always_ff @(posedge clk or negedge rst_n) begin
        if (!rst_n)
            wr_ptr <= 4'd0;
        else if (wr_en && !full)
            wr_ptr <= wr_ptr + 4'd1;
    end

    // @req[formal DEMO-SV-002@v1]
    p_no_overflow: assert property (@(posedge clk) disable iff (!rst_n)
        full |=> $stable(wr_ptr));
endmodule
"#;
        let sv_anns = extract_annotations("rtl/sync_fifo.sv", sv, &[]);
        assert_eq!(sv_anns.len(), 2);
        assert_eq!(sv_anns[0].kind, AnnotationKind::Impl);
        assert_eq!(sv_anns[0].anchor_quality, AnchorQuality::Ast);
        assert!(sv_anns[0].start_line <= 10 && sv_anns[0].end_line >= 14);
        assert_eq!(sv_anns[1].kind, AnnotationKind::Formal);
        assert_eq!(sv_anns[1].anchor_quality, AnchorQuality::Ast);
    }

    // @req[verify RF-AST-003@v1]
    #[test]
    fn anchors_csharp_and_sv_doc_comments() {
        let cs = r#"
namespace Gateway;
public static class ConfigLoader {
    /// <summary>Loads explicit configuration without searching parent folders.</summary>
    /// @req[impl DOC-031@v1]
    public static string Load(string path) {
        return path;
    }

    // @req[verify DOC-031@v1]
    [Test]
    public static void Closure031_ExplicitConfig() {
        Assert.That(Load("a.json"), Is.EqualTo("a.json"));
    }
}
"#;
        let anns = extract_annotations("src/ConfigLoader.cs", cs, &[]);
        assert_eq!(anns.len(), 2);
        assert_eq!(anns[0].language, Language::CSharp);
        assert_eq!(anns[0].symbol, "Load");
        assert_eq!(anns[0].anchor_quality, AnchorQuality::Ast);
        assert_eq!(
            anns[0].doc_summary.as_deref(),
            Some("Loads explicit configuration without searching parent folders.")
        );
        assert_eq!(anns[1].symbol, "Closure031_ExplicitConfig");
        assert!(anns[1].has_assertions);

        let sv = r#"
/// Synchronous FIFO datapath with overflow guard.
/// @req[impl DEMO-SV-001@v1]
module sync_fifo(input logic clk);
endmodule
"#;
        let sv_anns = extract_annotations("rtl/sync_fifo.sv", sv, &[]);
        assert_eq!(sv_anns.len(), 1);
        assert_eq!(sv_anns[0].symbol, "sync_fifo");
        assert_eq!(
            sv_anns[0].doc_summary.as_deref(),
            Some("Synchronous FIFO datapath with overflow guard.")
        );
    }

    // @req[verify RF-AST-004@v1]
    #[test]
    fn anchors_xdoc_doxygen_and_native_attributes_across_languages() {
        // 1. C# XDoc XML tags + native [ReqVerify("...")] attribute
        let cs = r#"
namespace DocForge;
public static class ClosureEngine {
    /// <summary>Evaluates strict configuration contracts.</summary>
    /// <req kind="impl" id="DOC-031" version="v1" />
    /// <satisfies id="DOC-032@v1" />
    public static int Validate(string cfg) => cfg.Length;

    [ReqVerify("DOC-031@v1")]
    [Test]
    public static void TestValidate() {
        Assert.Equal(3, Validate("abc"));
    }
}
"#;
        let cs_anns = extract_annotations("src/ClosureEngine.cs", cs, &[]);
        assert_eq!(cs_anns.len(), 3, "expected 3 C# XDoc+attribute annotations: {cs_anns:?}");
        assert_eq!(cs_anns[0].req_id, "DOC-031");
        assert_eq!(cs_anns[0].kind, AnnotationKind::Impl);
        assert_eq!(cs_anns[0].symbol, "Validate");
        assert_eq!(
            cs_anns[0].doc_summary.as_deref(),
            Some("Evaluates strict configuration contracts.")
        );
        assert_eq!(cs_anns[1].req_id, "DOC-032");
        assert_eq!(cs_anns[1].symbol, "Validate");
        assert_eq!(cs_anns[2].req_id, "DOC-031");
        assert_eq!(cs_anns[2].kind, AnnotationKind::Verify);
        assert_eq!(cs_anns[2].symbol, "TestValidate");
        assert!(cs_anns[2].has_assertions);

        // 2. Python native decorators
        let py = r#"
@req_impl("PY-100@v1")
def route_frame(dscp: int) -> str:
    return "hi" if dscp >= 46 else "lo"

@req_verify("PY-100@v1")
def test_route_frame():
    assert route_frame(46) == "hi"
"#;
        let py_anns = extract_annotations("src/router.py", py, &[]);
        assert_eq!(py_anns.len(), 2);
        assert_eq!(py_anns[0].symbol, "route_frame");
        assert_eq!(py_anns[1].symbol, "test_route_frame");
        assert!(py_anns[1].has_assertions);

        // 3. C++ Doxygen @satisfies + C++20 [[req::verify("...")]]
        let cpp = r#"
/// Computes burst limit.
/// @satisfies CPP-100@v1
int allow_burst(int tokens) { return tokens > 0; }
"#;
        let cpp_anns = extract_annotations("src/limiter.cpp", cpp, &[]);
        assert_eq!(cpp_anns.len(), 1);
        assert_eq!(cpp_anns[0].req_id, "CPP-100");
        assert_eq!(cpp_anns[0].symbol, "allow_burst");
        assert_eq!(cpp_anns[0].doc_summary.as_deref(), Some("Computes burst limit."));

        // 4. SystemVerilog IEEE 1800-2023 synthesis-safe attribute `(* req_impl = "..." *)`
        let sv = r#"
(* req_impl = "SV-100@v1" *)
module uart_tx(input logic clk);
endmodule
"#;
        let sv_anns = extract_annotations("rtl/uart_tx.sv", sv, &[]);
        assert_eq!(sv_anns.len(), 1);
        assert_eq!(sv_anns[0].req_id, "SV-100");
        assert_eq!(sv_anns[0].symbol, "uart_tx");
        assert_eq!(sv_anns[0].anchor_quality, AnchorQuality::Ast);
    }
}

