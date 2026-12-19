use crate::EngineError;
use globset::{Glob, GlobSetBuilder};
use ignore::WalkBuilder;
use reqforge_ast::discover_symbols;
use reqforge_config::ResolvedConfig;
use reqforge_core::portable_path;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MappingSuggestion {
    pub req_id: String,
    pub req_version: String,
    pub kind: String,
    pub confidence: String,
    pub file: String,
    pub line: usize,
    pub symbol: String,
    pub reason: String,
    pub annotation_snippet: String,
    pub external_links_toml: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MapReport {
    pub schema_version: u32,
    pub project: String,
    pub scanned_files: usize,
    pub suggestions: Vec<MappingSuggestion>,
}

const GENERIC_SYMBOLS: &[&str] = &[
    "new", "run", "get", "set", "main", "len", "add", "map", "fmt", "drop", "clone", "default",
    "from", "into", "read", "write", "open", "close", "load", "save", "build", "parse", "check",
    "init", "test", "next", "push", "pop", "find", "list", "send", "exec", "call", "make", "data",
    "item", "name", "type", "value", "error", "result", "ok", "err",
];

/// Suggest missing `@req[verify]` / `@req[impl]` annotations by tracing calls from unannotated
/// tests to anchored `@req[impl]` symbols and matching identifier tokens.
// @req[impl RF-CLI-001@v1]
pub fn suggest_mappings(
    resolved: &ResolvedConfig,
    untraced_only: bool,
) -> Result<MapReport, EngineError> {
    let report = crate::evaluate(resolved, None)?;

    let mut anchored_pairs: BTreeSet<(String, String)> = BTreeSet::new();
    let mut impl_to_reqs: BTreeMap<String, Vec<(String, String)>> = BTreeMap::new();
    let mut missing_impl_reqs: Vec<(String, String, BTreeSet<String>)> = Vec::new();
    let mut missing_verify_reqs: Vec<(String, String, BTreeSet<String>)> = Vec::new();

    for (id, v) in &report.requirements {
        for a in &v.impl_anchors {
            anchored_pairs.insert((portable_path(&a.file), a.symbol.clone()));
            let bare = a.symbol.rsplit("::").next().unwrap_or(&a.symbol);
            if is_specific_symbol(bare) {
                impl_to_reqs
                    .entry(bare.to_string())
                    .or_default()
                    .push((id.clone(), v.version.clone()));
            }
        }
        for a in &v.verify_anchors {
            anchored_pairs.insert((portable_path(&a.file), a.symbol.clone()));
        }
        for a in &v.formal_anchors {
            anchored_pairs.insert((portable_path(&a.file), a.symbol.clone()));
        }

        let tokens = tokenize_words(&format!("{} {}", id, v.title));
        if v.impl_anchors.is_empty() {
            missing_impl_reqs.push((id.clone(), v.version.clone(), tokens.clone()));
        }
        if v.verify_anchors.is_empty() && v.formal_anchors.is_empty() {
            missing_verify_reqs.push((id.clone(), v.version.clone(), tokens));
        }
    }

    let mut inc_builder = GlobSetBuilder::new();
    for pat in &resolved.config.sources.paths {
        inc_builder.add(Glob::new(&portable_path(pat))?);
    }
    let inc_set = inc_builder.build()?;

    let mut exc_builder = GlobSetBuilder::new();
    for pat in &resolved.config.sources.exclude {
        exc_builder.add(Glob::new(&portable_path(pat))?);
    }
    let exc_set = exc_builder.build()?;

    let mut scanned_files = 0usize;
    let mut suggestions = Vec::new();
    let mut seen_suggestions: BTreeSet<(String, String, String, String)> = BTreeSet::new();

    // Collect medium-confidence candidates per missing requirement
    let mut medium_impl: BTreeMap<String, Vec<(usize, MappingSuggestion)>> = BTreeMap::new();
    let mut medium_verify: BTreeMap<String, Vec<(usize, MappingSuggestion)>> = BTreeMap::new();

    let walker = WalkBuilder::new(&resolved.root_dir)
        .hidden(false)
        .git_ignore(true)
        .build();

    let mut files = Vec::new();
    for entry in walker.flatten() {
        if entry.file_type().is_some_and(|ft| ft.is_file()) {
            let p = entry.path();
            if let Ok(rel) = p.strip_prefix(&resolved.root_dir) {
                let rel_str = portable_path(&rel.to_string_lossy());
                if inc_set.is_match(&rel_str) && !exc_set.is_match(&rel_str) {
                    files.push((rel_str, p.to_path_buf()));
                }
            }
        }
    }
    files.sort_by(|a, b| a.0.cmp(&b.0));

    for (rel_file, abs_path) in files {
        let Ok(source) = std::fs::read_to_string(&abs_path) else {
            continue;
        };
        scanned_files += 1;
        let symbols = discover_symbols(&rel_file, &source);
        for sym in symbols {
            if anchored_pairs.contains(&(sym.file.clone(), sym.name.clone())) {
                continue;
            }
            let body_idents = extract_identifiers(&sym.body_text);
            let sym_tokens = tokenize_words(&sym.name);

            if sym.is_test {
                // High-confidence: unannotated test calls an anchored @req[impl] symbol.
                for (impl_name, reqs) in &impl_to_reqs {
                    if body_idents.contains(impl_name) {
                        for (req_id, req_ver) in reqs {
                            if untraced_only
                                && report
                                    .requirements
                                    .get(req_id)
                                    .is_some_and(|v| !v.verify_anchors.is_empty() || !v.formal_anchors.is_empty())
                            {
                                continue;
                            }
                            let key = (
                                req_id.clone(),
                                "verify".to_string(),
                                sym.file.clone(),
                                sym.name.clone(),
                            );
                            if seen_suggestions.insert(key) {
                                suggestions.push(make_suggestion(
                                    req_id,
                                    req_ver,
                                    "verify",
                                    "high",
                                    &sym.file,
                                    sym.start_line,
                                    &sym.name,
                                    &format!("test calls @req[impl {req_id}] symbol `{impl_name}`"),
                                    sym.language.display_name(),
                                ));
                            }
                        }
                    }
                }

                // Medium-confidence for requirements still lacking any verify/formal anchor.
                for (req_id, req_ver, req_tokens) in &missing_verify_reqs {
                    let overlap = sym_tokens.intersection(req_tokens).count();
                    if overlap >= 2 {
                        let key = (
                            req_id.clone(),
                            "verify".to_string(),
                            sym.file.clone(),
                            sym.name.clone(),
                        );
                        if !seen_suggestions.contains(&key) {
                            let s = make_suggestion(
                                req_id,
                                req_ver,
                                "verify",
                                "medium",
                                &sym.file,
                                sym.start_line,
                                &sym.name,
                                &format!("test name overlaps {overlap} requirement keywords"),
                                sym.language.display_name(),
                            );
                            medium_verify.entry(req_id.clone()).or_default().push((overlap, s));
                        }
                    }
                }
            } else {
                // Medium-confidence impl suggestion for requirements lacking any impl anchor.
                for (req_id, req_ver, req_tokens) in &missing_impl_reqs {
                    let overlap = sym_tokens.intersection(req_tokens).count();
                    if overlap >= 2 {
                        let s = make_suggestion(
                            req_id,
                            req_ver,
                            "impl",
                            "medium",
                            &sym.file,
                            sym.start_line,
                            &sym.name,
                            &format!("symbol name overlaps {overlap} requirement keywords"),
                            sym.language.display_name(),
                        );
                        medium_impl.entry(req_id.clone()).or_default().push((overlap, s));
                    }
                }
            }
        }
    }

    for (_, mut list) in medium_impl {
        list.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.file.cmp(&b.1.file)).then_with(|| a.1.line.cmp(&b.1.line)));
        for (_, s) in list.into_iter().take(3) {
            let key = (s.req_id.clone(), s.kind.clone(), s.file.clone(), s.symbol.clone());
            if seen_suggestions.insert(key) {
                suggestions.push(s);
            }
        }
    }
    for (_, mut list) in medium_verify {
        list.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.file.cmp(&b.1.file)).then_with(|| a.1.line.cmp(&b.1.line)));
        for (_, s) in list.into_iter().take(3) {
            let key = (s.req_id.clone(), s.kind.clone(), s.file.clone(), s.symbol.clone());
            if seen_suggestions.insert(key) {
                suggestions.push(s);
            }
        }
    }

    suggestions.sort_by(|a, b| {
        let conf_rank = |c: &str| if c == "high" { 0u8 } else { 1u8 };
        a.req_id
            .cmp(&b.req_id)
            .then_with(|| a.kind.cmp(&b.kind))
            .then_with(|| conf_rank(&a.confidence).cmp(&conf_rank(&b.confidence)))
            .then_with(|| a.file.cmp(&b.file))
            .then_with(|| a.line.cmp(&b.line))
    });

    Ok(MapReport {
        schema_version: 1,
        project: resolved.config.project.name.clone(),
        scanned_files,
        suggestions,
    })
}

#[allow(clippy::too_many_arguments)]
fn make_suggestion(
    req_id: &str,
    req_ver: &str,
    kind: &str,
    confidence: &str,
    file: &str,
    line: usize,
    symbol: &str,
    reason: &str,
    lang: &str,
) -> MappingSuggestion {
    let comment_prefix = if lang == "python" { "#" } else { "//" };
    let annotation_snippet = format!("{comment_prefix} @req[{kind} {req_id}@{req_ver}]");
    let external_links_toml = format!(
        "[[links]]\nreq_id = \"{req_id}\"\nkind = \"{kind}\"\nfile = \"{file}\"\nsymbol = \"{symbol}\"\nreq_version = \"{req_ver}\""
    );
    MappingSuggestion {
        req_id: req_id.to_string(),
        req_version: req_ver.to_string(),
        kind: kind.to_string(),
        confidence: confidence.to_string(),
        file: file.to_string(),
        line,
        symbol: symbol.to_string(),
        reason: reason.to_string(),
        annotation_snippet,
        external_links_toml,
    }
}

fn is_specific_symbol(name: &str) -> bool {
    if name.len() < 3 {
        return false;
    }
    let lower = name.to_ascii_lowercase();
    !GENERIC_SYMBOLS.contains(&lower.as_str())
}

fn extract_identifiers(text: &str) -> BTreeSet<String> {
    let mut set = BTreeSet::new();
    let mut cur = String::new();
    for ch in text.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' {
            cur.push(ch);
        } else if !cur.is_empty() {
            if cur.len() >= 3 {
                set.insert(std::mem::take(&mut cur));
            } else {
                cur.clear();
            }
        }
    }
    if cur.len() >= 3 {
        set.insert(cur);
    }
    set
}

fn tokenize_words(text: &str) -> BTreeSet<String> {
    let mut tokens = BTreeSet::new();
    let mut cur = String::new();
    let push_tok = |s: &mut String, out: &mut BTreeSet<String>| {
        if s.len() >= 3 {
            let lower = s.to_ascii_lowercase();
            if !matches!(
                lower.as_str(),
                "the" | "and" | "for" | "with" | "shall" | "from" | "that" | "this" | "into" | "when" | "all"
            ) {
                out.insert(lower);
            }
        }
        s.clear();
    };
    let mut prev_lower = false;
    for ch in text.chars() {
        if ch.is_ascii_alphanumeric() {
            if ch.is_ascii_uppercase() && prev_lower && !cur.is_empty() {
                push_tok(&mut cur, &mut tokens);
            }
            cur.push(ch);
            prev_lower = ch.is_ascii_lowercase();
        } else {
            if !cur.is_empty() {
                push_tok(&mut cur, &mut tokens);
            }
            prev_lower = false;
        }
    }
    if !cur.is_empty() {
        push_tok(&mut cur, &mut tokens);
    }
    tokens
}
