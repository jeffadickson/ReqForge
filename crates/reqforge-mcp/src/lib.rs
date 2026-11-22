use reqforge_config::ResolvedConfig;
use reqforge_core::ClosureTier;
use reqforge_engine::impact::{compute_impact_from_diff, git_diff_text};
use serde_json::{Value, json};
use std::io::{BufRead, Write};

const PROTOCOL_VERSION: &str = "2024-11-05";

/// **DEPRECATED:** Read-only, non-certifying stdio JSON-RPC MCP adapter.
///
/// Prefer invoking the `reqforge` CLI directly with `--format json` (see `AGENTS.md`),
/// which exposes 100% of engine capabilities with zero persistent tool-schema context overhead.
/// Enforces separation of powers: exposes query/validation tools only (never lock/waive/seal).
// @req[impl RF-MCP-001@v1]
#[deprecated(
    since = "0.1.0",
    note = "Prefer direct `reqforge` CLI commands with `--format json` (see AGENTS.md)."
)]
pub fn run_stdio_server<R: BufRead, W: Write>(
    resolved: &ResolvedConfig,
    mut reader: R,
    mut writer: W,
) -> std::io::Result<()> {
    let mut line = String::new();
    loop {
        line.clear();
        let n = reader.read_line(&mut line)?;
        if n == 0 {
            break;
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let req: Value = match serde_json::from_str(trimmed) {
            Ok(v) => v,
            Err(e) => {
                let err_resp = json!({
                    "jsonrpc": "2.0",
                    "id": null,
                    "error": { "code": -32700, "message": format!("Parse error: {e}") }
                });
                writeln!(writer, "{err_resp}")?;
                writer.flush()?;
                continue;
            }
        };

        if let Some(resp) = handle_request(resolved, &req) {
            writeln!(writer, "{resp}")?;
            writer.flush()?;
        }
    }
    Ok(())
}

// @req[impl RF-MCP-001@v1]
pub fn handle_request(resolved: &ResolvedConfig, req: &Value) -> Option<Value> {
    let method = req.get("method").and_then(Value::as_str).unwrap_or("");
    let id = req.get("id").cloned();

    // JSON-RPC notifications (no id) require no response.
    if id.is_none() && method.starts_with("notifications/") {
        return None;
    }

    let resp_id = id.unwrap_or(Value::Null);

    match method {
        "initialize" => Some(json!({
            "jsonrpc": "2.0",
            "id": resp_id,
            "result": {
                "protocolVersion": PROTOCOL_VERSION,
                "capabilities": {
                    "tools": {}
                },
                "serverInfo": {
                    "name": "reqforge-mcp",
                    "version": reqforge_engine::REQFORGE_VERSION
                }
            }
        })),
        "ping" => Some(json!({
            "jsonrpc": "2.0",
            "id": resp_id,
            "result": {}
        })),
        "tools/list" => Some(json!({
            "jsonrpc": "2.0",
            "id": resp_id,
            "result": {
                "tools": tool_definitions()
            }
        })),
        "tools/call" => {
            let params = req.get("params").cloned().unwrap_or(Value::Null);
            let name = params.get("name").and_then(Value::as_str).unwrap_or("");
            let args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
            let tool_result = dispatch_tool(resolved, name, &args);
            Some(json!({
                "jsonrpc": "2.0",
                "id": resp_id,
                "result": tool_result
            }))
        }
        _ => Some(json!({
            "jsonrpc": "2.0",
            "id": resp_id,
            "error": {
                "code": -32601,
                "message": format!("Method not found: {method}")
            }
        })),
    }
}

pub fn tool_definitions() -> Vec<Value> {
    vec![
        json!({
            "name": "req_get",
            "description": "Retrieve full specification metadata, AST anchors, and live closure verdict for a requirement ID.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "id": { "type": "string", "description": "Requirement identifier (e.g. RF-AST-001)" }
                },
                "required": ["id"]
            }
        }),
        json!({
            "name": "req_list_gaps",
            "description": "List all requirements below a target closure tier or carrying staleness/anti-gaming flags.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "min_tier": { "type": "string", "description": "Target minimum tier: T1, T2, T3, or T4 (default T3)" }
                }
            }
        }),
        json!({
            "name": "req_impact",
            "description": "Compute requirements impacted by working-tree or ref-to-ref git diff hunks.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "base_ref": { "type": "string", "description": "Optional git ref to diff against (defaults to HEAD)" }
                }
            }
        }),
        json!({
            "name": "req_validate_closure",
            "description": "Run incremental read-only closure validation and return structured tier summary and diagnostics. Cannot lock specs or seal bundles.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "min_tier": { "type": "string", "description": "Optional minimum tier override (T0..T4)" }
                }
            }
        }),
        json!({
            "name": "req_metrics",
            "description": "Return open-requirements metrics, per-language & per-tag breakdowns, and burn-down history snapshots.",
            "inputSchema": { "type": "object", "properties": {} }
        }),
        json!({
            "name": "req_explain_tier",
            "description": "Return an actionable checklist of exact missing evidence preventing a requirement from reaching T3_WITNESSED or T4_PROVEN.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "id": { "type": "string", "description": "Requirement identifier" }
                },
                "required": ["id"]
            }
        }),
    ]
}

fn dispatch_tool(resolved: &ResolvedConfig, name: &str, args: &Value) -> Value {
    match name {
        "req_get" => {
            let Some(req_id) = args.get("id").and_then(Value::as_str) else {
                return tool_error("missing required argument 'id'");
            };
            match reqforge_engine::evaluate(resolved, None) {
                Ok(report) => match report.requirements.get(req_id) {
                    Some(verdict) => tool_ok_json(verdict),
                    None => tool_error(&format!("unknown requirement ID '{req_id}'")),
                },
                Err(e) => tool_error(&e.to_string()),
            }
        }
        "req_list_gaps" => {
            let target = args
                .get("min_tier")
                .and_then(Value::as_str)
                .and_then(ClosureTier::parse_short)
                .unwrap_or(ClosureTier::T3Witnessed);
            match reqforge_engine::evaluate(resolved, Some(target)) {
                Ok(report) => {
                    let gaps: Vec<_> = report
                        .requirements
                        .values()
                        .filter(|v| {
                            !v.staleness.is_empty()
                                || (v.tier != ClosureTier::Waived
                                    && v.tier.rank() < target.rank())
                        })
                        .map(|v| {
                            json!({
                                "id": v.id,
                                "title": v.title,
                                "tier": v.tier,
                                "required_tier": target,
                                "staleness": v.staleness,
                                "reasons": v.reasons,
                            })
                        })
                        .collect();
                    tool_ok_json(&json!({
                        "target_tier": target,
                        "gap_count": gaps.len(),
                        "gaps": gaps,
                    }))
                }
                Err(e) => tool_error(&e.to_string()),
            }
        }
        "req_impact" => {
            let base = args.get("base_ref").and_then(Value::as_str);
            match reqforge_engine::evaluate(resolved, None) {
                Ok(report) => match git_diff_text(&resolved.root_dir, base) {
                    Ok((label, diff)) => {
                        let impact = compute_impact_from_diff(&report, &label, &diff);
                        tool_ok_json(&impact)
                    }
                    Err(e) => tool_error(&e),
                },
                Err(e) => tool_error(&e.to_string()),
            }
        }
        "req_validate_closure" => {
            let override_tier = args
                .get("min_tier")
                .and_then(Value::as_str)
                .and_then(ClosureTier::parse_short);
            match reqforge_engine::evaluate(resolved, override_tier) {
                Ok(report) => tool_ok_json(&json!({
                    "passed": report.passed(false),
                    "summary": report.summary,
                    "diagnostics": report.diagnostics,
                })),
                Err(e) => tool_error(&e.to_string()),
            }
        }
        "req_metrics" => match reqforge_engine::evaluate(resolved, None) {
            Ok(report) => match reqforge_engine::metrics::compute_metrics(resolved, &report) {
                Ok(met) => tool_ok_json(&met),
                Err(e) => tool_error(&e.to_string()),
            },
            Err(e) => tool_error(&e.to_string()),
        },
        "req_explain_tier" => {
            let Some(req_id) = args.get("id").and_then(Value::as_str) else {
                return tool_error("missing required argument 'id'");
            };
            match reqforge_engine::evaluate(resolved, None) {
                Ok(report) => match report.requirements.get(req_id) {
                    Some(v) => tool_ok_json(&reqforge_engine::explain_requirement(v)),
                    None => tool_error(&format!("unknown requirement ID '{req_id}'")),
                },
                Err(e) => tool_error(&e.to_string()),
            }
        }
        _ => tool_error(&format!(
            "unknown or forbidden MCP tool '{name}' (ReqForge MCP is strictly read-only)"
        )),
    }
}

fn tool_ok_json<T: serde::Serialize>(value: &T) -> Value {
    let text = serde_json::to_string_pretty(value).unwrap_or_else(|_| "{}".to_string());
    json!({
        "content": [{ "type": "text", "text": text }],
        "isError": false
    })
}

fn tool_error(msg: &str) -> Value {
    json!({
        "content": [{ "type": "text", "text": msg }],
        "isError": true
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    // @req[verify RF-MCP-001@v1]
    #[test]
    #[allow(deprecated)]
    fn mcp_stdio_round_trip_and_separation_of_powers() {
        let dir = std::env::temp_dir().join(format!("reqforge_mcp_test_{}", std::process::id()));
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
            "### r[MCP-1@v1] Demo\nShall work.\n",
        )
        .unwrap();

        let resolved = ResolvedConfig::load(None, &dir).unwrap();
        let input = concat!(
            "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\",\"params\":{}}\n",
            "{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"tools/list\"}\n",
            "{\"jsonrpc\":\"2.0\",\"id\":3,\"method\":\"tools/call\",\"params\":{\"name\":\"req_get\",\"arguments\":{\"id\":\"MCP-1\"}}}\n",
            "{\"jsonrpc\":\"2.0\",\"id\":4,\"method\":\"tools/call\",\"params\":{\"name\":\"req_list_gaps\",\"arguments\":{\"min_tier\":\"T3\"}}}\n",
            "{\"jsonrpc\":\"2.0\",\"id\":5,\"method\":\"tools/call\",\"params\":{\"name\":\"req_metrics\",\"arguments\":{}}}\n",
            "{\"jsonrpc\":\"2.0\",\"id\":6,\"method\":\"tools/call\",\"params\":{\"name\":\"req_explain_tier\",\"arguments\":{\"id\":\"MCP-1\"}}}\n",
            "{\"jsonrpc\":\"2.0\",\"id\":7,\"method\":\"tools/call\",\"params\":{\"name\":\"req_seal\",\"arguments\":{}}}\n"
        );
        let mut output = Vec::new();
        run_stdio_server(&resolved, Cursor::new(input), &mut output).unwrap();
        let out_str = String::from_utf8(output).unwrap();
        let lines: Vec<Value> = out_str
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();

        assert_eq!(lines.len(), 7);
        assert_eq!(lines[0]["result"]["serverInfo"]["name"], "reqforge-mcp");

        // Verify only read-only tools are listed (no lock/seal/waive)
        let tools = lines[1]["result"]["tools"].as_array().unwrap();
        let names: Vec<&str> = tools
            .iter()
            .map(|t| t["name"].as_str().unwrap())
            .collect();
        assert_eq!(
            names,
            vec![
                "req_get",
                "req_list_gaps",
                "req_impact",
                "req_validate_closure",
                "req_metrics",
                "req_explain_tier"
            ]
        );

        // req_get succeeded
        assert_eq!(lines[2]["result"]["isError"], false);
        assert!(lines[2]["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("MCP-1"));

        // req_list_gaps reports MCP-1 as T0 gap
        assert_eq!(lines[3]["result"]["isError"], false);
        assert!(lines[3]["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("T0_UNTRACED"));

        // req_metrics returns open requirement count & burn-down payload
        assert_eq!(lines[4]["result"]["isError"], false);
        assert!(lines[4]["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("open_requirements"));

        // req_explain_tier explains next tier action
        assert_eq!(lines[5]["result"]["isError"], false);
        assert!(lines[5]["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("missing_steps"));

        // Forbidden mutation tool rejected
        assert_eq!(lines[6]["result"]["isError"], true);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
