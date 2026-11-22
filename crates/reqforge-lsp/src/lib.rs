use regex::Regex;
use reqforge_config::ResolvedConfig;
use reqforge_core::{ClosureReport, Severity, portable_path};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::sync::OnceLock;

/// Run a zero-overhead stdio Language Server Protocol (LSP 3.17) server providing:
/// - Live `publishDiagnostics` on open/save/change
/// - `hover` showing requirement text, closure tier, coverage, and staleness
/// - `definition` jumping from `@req[... ID ...]` to the spec definition
/// - `completion` for requirement IDs and `@vN` tags
/// - `rename` for cross-file requirement ID refactoring
// @req[impl RF-LSP-001@v1]
pub fn run_stdio_lsp<R: BufRead, W: Write>(
    resolved: &ResolvedConfig,
    mut reader: R,
    mut writer: W,
) -> std::io::Result<()> {
    let mut open_docs: BTreeMap<String, String> = BTreeMap::new();
    let mut cached_report = reqforge_engine::evaluate(resolved, None).ok();

    while let Some(msg) = read_lsp_message(&mut reader)? {
        let method = msg.get("method").and_then(Value::as_str).unwrap_or("");
        let id = msg.get("id").cloned();

        match method {
            "initialize" => {
                let resp = json!({
                    "jsonrpc": "2.0",
                    "id": id.unwrap_or(Value::Null),
                    "result": {
                        "capabilities": {
                            "textDocumentSync": 1,
                            "hoverProvider": true,
                            "definitionProvider": true,
                            "completionProvider": {
                                "triggerCharacters": ["[", " ", "@"]
                            },
                            "renameProvider": true
                        },
                        "serverInfo": {
                            "name": "reqforge-lsp",
                            "version": reqforge_engine::REQFORGE_VERSION
                        }
                    }
                });
                write_lsp_message(&mut writer, &resp)?;
            }
            "initialized" => {}
            "shutdown" => {
                let resp = json!({
                    "jsonrpc": "2.0",
                    "id": id.unwrap_or(Value::Null),
                    "result": null
                });
                write_lsp_message(&mut writer, &resp)?;
            }
            "exit" => break,
            "textDocument/didOpen" => {
                if let Some(td) = msg.pointer("/params/textDocument") {
                    let uri = td.get("uri").and_then(Value::as_str).unwrap_or("");
                    let text = td.get("text").and_then(Value::as_str).unwrap_or("");
                    open_docs.insert(uri.to_string(), text.to_string());
                    cached_report = reqforge_engine::evaluate(resolved, None).ok();
                    if let Some(ref rep) = cached_report {
                        publish_diagnostics_for_uri(resolved, rep, uri, &mut writer)?;
                    }
                }
            }
            "textDocument/didChange" => {
                if let Some(uri) = msg.pointer("/params/textDocument/uri").and_then(Value::as_str)
                    && let Some(text) = msg
                        .pointer("/params/contentChanges/0/text")
                        .and_then(Value::as_str)
                    {
                        open_docs.insert(uri.to_string(), text.to_string());
                    }
            }
            "textDocument/didSave" => {
                cached_report = reqforge_engine::evaluate(resolved, None).ok();
                if let Some(uri) = msg.pointer("/params/textDocument/uri").and_then(Value::as_str)
                    && let Some(ref rep) = cached_report {
                        publish_diagnostics_for_uri(resolved, rep, uri, &mut writer)?;
                    }
            }
            "textDocument/hover" => {
                let result = handle_hover(resolved, cached_report.as_ref(), &open_docs, &msg);
                let resp = json!({
                    "jsonrpc": "2.0",
                    "id": id.unwrap_or(Value::Null),
                    "result": result
                });
                write_lsp_message(&mut writer, &resp)?;
            }
            "textDocument/definition" => {
                let result = handle_definition(resolved, cached_report.as_ref(), &open_docs, &msg);
                let resp = json!({
                    "jsonrpc": "2.0",
                    "id": id.unwrap_or(Value::Null),
                    "result": result
                });
                write_lsp_message(&mut writer, &resp)?;
            }
            "textDocument/completion" => {
                let result = handle_completion(cached_report.as_ref());
                let resp = json!({
                    "jsonrpc": "2.0",
                    "id": id.unwrap_or(Value::Null),
                    "result": result
                });
                write_lsp_message(&mut writer, &resp)?;
            }
            "textDocument/rename" => {
                let result = handle_rename(resolved, cached_report.as_ref(), &open_docs, &msg);
                let resp = json!({
                    "jsonrpc": "2.0",
                    "id": id.unwrap_or(Value::Null),
                    "result": result
                });
                write_lsp_message(&mut writer, &resp)?;
            }
            _ => {
                if let Some(req_id) = id {
                    let resp = json!({
                        "jsonrpc": "2.0",
                        "id": req_id,
                        "error": { "code": -32601, "message": format!("Method not found: {method}") }
                    });
                    write_lsp_message(&mut writer, &resp)?;
                }
            }
        }
    }

    Ok(())
}

pub fn read_lsp_message<R: BufRead>(reader: &mut R) -> std::io::Result<Option<Value>> {
    let mut content_length: Option<usize> = None;
    let mut header = String::new();
    loop {
        header.clear();
        let n = reader.read_line(&mut header)?;
        if n == 0 {
            return Ok(None);
        }
        let trimmed = header.trim();
        if trimmed.is_empty() {
            break;
        }
        if let Some(rest) = trimmed.strip_prefix("Content-Length:") {
            content_length = rest.trim().parse::<usize>().ok();
        }
    }
    let Some(len) = content_length else {
        return Ok(None);
    };
    let mut buf = vec![0u8; len];
    reader.read_exact(&mut buf)?;
    let val = serde_json::from_slice(&buf)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    Ok(Some(val))
}

pub fn write_lsp_message<W: Write>(writer: &mut W, msg: &Value) -> std::io::Result<()> {
    let body = serde_json::to_vec(msg)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    write!(writer, "Content-Length: {}\r\n\r\n", body.len())?;
    writer.write_all(&body)?;
    writer.flush()
}

fn publish_diagnostics_for_uri<W: Write>(
    resolved: &ResolvedConfig,
    report: &ClosureReport,
    uri: &str,
    writer: &mut W,
) -> std::io::Result<()> {
    let rel = uri_to_rel_path(resolved, uri);
    let diags: Vec<Value> = report
        .diagnostics
        .iter()
        .filter(|d| {
            d.location
                .as_ref()
                .is_some_and(|l| l.file == rel || rel.ends_with(&format!("/{}", l.file)))
        })
        .map(|d| {
            let line = d
                .location
                .as_ref()
                .map(|l| l.line.saturating_sub(1))
                .unwrap_or(0);
            let sev = match d.severity {
                Severity::Error => 1,
                Severity::Warning => 2,
            };
            json!({
                "range": {
                    "start": { "line": line, "character": 0 },
                    "end": { "line": line, "character": 120 }
                },
                "severity": sev,
                "code": d.code,
                "source": "reqforge",
                "message": d.message
            })
        })
        .collect();

    let notif = json!({
        "jsonrpc": "2.0",
        "method": "textDocument/publishDiagnostics",
        "params": {
            "uri": uri,
            "diagnostics": diags
        }
    });
    write_lsp_message(writer, &notif)
}

fn req_id_at_position(
    resolved: &ResolvedConfig,
    open_docs: &BTreeMap<String, String>,
    msg: &Value,
) -> Option<String> {
    let uri = msg.pointer("/params/textDocument/uri")?.as_str()?;
    let line_idx = msg.pointer("/params/position/line")?.as_u64()? as usize;
    let char_idx = msg.pointer("/params/position/character")?.as_u64()? as usize;

    let text = open_docs.get(uri).cloned().or_else(|| {
        let path = uri_to_abs_path(resolved, uri);
        std::fs::read_to_string(path).ok()
    })?;

    let line = text.lines().nth(line_idx)?;
    id_under_cursor(line, char_idx)
}

fn id_token_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"[A-Za-z][A-Za-z0-9._-]*").unwrap())
}

fn id_under_cursor(line: &str, col: usize) -> Option<String> {
    for m in id_token_re().find_iter(line) {
        if col >= m.start() && col <= m.end() {
            return Some(m.as_str().to_string());
        }
    }
    None
}

fn handle_hover(
    resolved: &ResolvedConfig,
    report: Option<&ClosureReport>,
    open_docs: &BTreeMap<String, String>,
    msg: &Value,
) -> Value {
    let Some(rep) = report else {
        return Value::Null;
    };
    let Some(req_id) = req_id_at_position(resolved, open_docs, msg) else {
        return Value::Null;
    };
    let Some(v) = rep.requirements.get(&req_id) else {
        return Value::Null;
    };

    let stale = if v.staleness.is_empty() {
        "Clean".to_string()
    } else {
        format!("{:?}", v.staleness)
    };
    let md = format!(
        "### `{}` @`{}` — {}\n\n- **Tier:** `{}` (required: `{}`)\n- **Status:** {}\n- **Spec:** `{}:{}`\n\n{}",
        v.id, v.version, v.title, v.tier, v.required_tier, stale, v.location.file, v.location.line, v.statement
    );

    json!({
        "contents": {
            "kind": "markdown",
            "value": md
        }
    })
}

fn handle_definition(
    resolved: &ResolvedConfig,
    report: Option<&ClosureReport>,
    open_docs: &BTreeMap<String, String>,
    msg: &Value,
) -> Value {
    let Some(rep) = report else {
        return Value::Null;
    };
    let Some(req_id) = req_id_at_position(resolved, open_docs, msg) else {
        return Value::Null;
    };
    let Some(v) = rep.requirements.get(&req_id) else {
        return Value::Null;
    };

    let abs = resolved.resolve_path(&v.location.file);
    let uri = path_to_uri(&abs);
    let line = v.location.line.saturating_sub(1);

    json!({
        "uri": uri,
        "range": {
            "start": { "line": line, "character": 0 },
            "end": { "line": line, "character": 0 }
        }
    })
}

fn handle_completion(report: Option<&ClosureReport>) -> Value {
    let Some(rep) = report else {
        return json!([]);
    };
    let items: Vec<Value> = rep
        .requirements
        .values()
        .map(|v| {
            json!({
                "label": format!("{}@{}", v.id, v.version),
                "kind": 12,
                "detail": format!("[{}] {}", v.tier, v.title),
                "documentation": v.statement,
                "insertText": format!("{}@{}", v.id, v.version),
            })
        })
        .collect();
    json!(items)
}

fn handle_rename(
    resolved: &ResolvedConfig,
    report: Option<&ClosureReport>,
    open_docs: &BTreeMap<String, String>,
    msg: &Value,
) -> Value {
    let Some(rep) = report else {
        return Value::Null;
    };
    let Some(old_id) = req_id_at_position(resolved, open_docs, msg) else {
        return Value::Null;
    };
    let Some(new_name) = msg.pointer("/params/newName").and_then(Value::as_str) else {
        return Value::Null;
    };
    let Some(v) = rep.requirements.get(&old_id) else {
        return Value::Null;
    };

    let mut files: Vec<String> = vec![v.location.file.clone()];
    for i in &v.impl_anchors {
        files.push(i.file.clone());
    }
    for t in &v.verify_anchors {
        files.push(t.file.clone());
    }
    for f in &v.formal_anchors {
        files.push(f.file.clone());
    }
    files.sort();
    files.dedup();

    let mut changes: BTreeMap<String, Vec<Value>> = BTreeMap::new();
    for rel in files {
        let abs = resolved.resolve_path(&rel);
        let Ok(content) = std::fs::read_to_string(&abs) else {
            continue;
        };
        let mut edits = Vec::new();
        for (line_idx, line) in content.lines().enumerate() {
            let mut offset = 0;
            while let Some(pos) = line[offset..].find(&old_id) {
                let start = offset + pos;
                let end = start + old_id.len();
                edits.push(json!({
                    "range": {
                        "start": { "line": line_idx, "character": start },
                        "end": { "line": line_idx, "character": end }
                    },
                    "newText": new_name
                }));
                offset = end;
            }
        }
        if !edits.is_empty() {
            changes.insert(path_to_uri(&abs), edits);
        }
    }

    json!({ "changes": changes })
}

fn uri_to_abs_path(resolved: &ResolvedConfig, uri: &str) -> PathBuf {
    if let Some(stripped) = uri.strip_prefix("file://") {
        PathBuf::from(stripped)
    } else {
        resolved.resolve_path(uri)
    }
}

fn uri_to_rel_path(resolved: &ResolvedConfig, uri: &str) -> String {
    let abs = uri_to_abs_path(resolved, uri);
    abs.strip_prefix(&resolved.root_dir)
        .map(|p| portable_path(&p.to_string_lossy()))
        .unwrap_or_else(|_| portable_path(&abs.to_string_lossy()))
}

fn path_to_uri(path: &std::path::Path) -> String {
    format!("file://{}", portable_path(&path.to_string_lossy()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn frame(msg: &Value) -> Vec<u8> {
        let mut out = Vec::new();
        write_lsp_message(&mut out, msg).unwrap();
        out
    }

    // @req[verify RF-LSP-001@v1]
    #[test]
    fn lsp_stdio_hover_definition_completion_and_rename() {
        let dir = std::env::temp_dir().join(format!("reqforge_lsp_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("requirements")).unwrap();
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::write(
            dir.join("reqforge.toml"),
            "schema_version = 1\n[specs]\npaths = [\"requirements/*.md\"]\n[sources]\npaths = [\"src/*.rs\"]\n[policy]\nrequire_spec_lock = false\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("requirements/spec.md"),
            "### r[LSP-001@v1] Hover Demo\nThe LSP shall display live tier.\n",
        )
        .unwrap();
        let src_path = dir.join("src/lib.rs");
        let src_text = "// @req[impl LSP-001@v1]\npub fn demo() {}\n";
        std::fs::write(&src_path, src_text).unwrap();

        let resolved = ResolvedConfig::load(None, &dir).unwrap();
        let uri = path_to_uri(&src_path);

        let mut input = Vec::new();
        input.extend(frame(&json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{}})));
        input.extend(frame(&json!({
            "jsonrpc":"2.0","method":"textDocument/didOpen",
            "params":{"textDocument":{"uri":uri,"languageId":"rust","version":1,"text":src_text}}
        })));
        input.extend(frame(&json!({
            "jsonrpc":"2.0","id":2,"method":"textDocument/hover",
            "params":{"textDocument":{"uri":uri},"position":{"line":0,"character":15}}
        })));
        input.extend(frame(&json!({
            "jsonrpc":"2.0","id":3,"method":"textDocument/definition",
            "params":{"textDocument":{"uri":uri},"position":{"line":0,"character":15}}
        })));
        input.extend(frame(&json!({
            "jsonrpc":"2.0","id":4,"method":"textDocument/completion",
            "params":{"textDocument":{"uri":uri},"position":{"line":0,"character":15}}
        })));
        input.extend(frame(&json!({
            "jsonrpc":"2.0","id":5,"method":"textDocument/rename",
            "params":{"textDocument":{"uri":uri},"position":{"line":0,"character":15},"newName":"LSP-999"}
        })));
        input.extend(frame(&json!({"jsonrpc":"2.0","id":6,"method":"shutdown"})));
        input.extend(frame(&json!({"jsonrpc":"2.0","method":"exit"})));

        let mut out_bytes = Vec::new();
        run_stdio_lsp(&resolved, Cursor::new(input), &mut out_bytes).unwrap();

        let mut cursor = Cursor::new(out_bytes);
        let mut responses = Vec::new();
        while let Some(m) = read_lsp_message(&mut cursor).unwrap() {
            responses.push(m);
        }

        // Verify hover, definition, completion, and cross-file rename responses
        let hover = responses.iter().find(|r| r["id"] == 2).unwrap();
        assert!(hover["result"]["contents"]["value"].as_str().unwrap().contains("LSP-001"));

        let def = responses.iter().find(|r| r["id"] == 3).unwrap();
        assert!(def["result"]["uri"].as_str().unwrap().ends_with("requirements/spec.md"));

        let comp = responses.iter().find(|r| r["id"] == 4).unwrap();
        assert_eq!(comp["result"][0]["label"], "LSP-001@v1");

        let ren = responses.iter().find(|r| r["id"] == 5).unwrap();
        let changes = ren["result"]["changes"].as_object().unwrap();
        assert_eq!(changes.len(), 2); // spec.md + src/lib.rs

        let _ = std::fs::remove_dir_all(&dir);
    }
}
