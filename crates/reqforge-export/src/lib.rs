pub mod html;
pub mod metrics;

use flate2::Compression;
use flate2::write::ZlibEncoder;
use reqforge_core::{ClosureReport, Severity};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::Path;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum ExportError {
    #[error("IO error: {0}")]
    Io(#[from] std::io::Error),
    #[error("JSON serialization error: {0}")]
    Json(#[from] serde_json::Error),
}

/// Render canonical `closure-bundle.json`.
// @req[impl RF-EXP-001@v1]
pub fn render_closure_bundle(report: &ClosureReport) -> Result<String, ExportError> {
    Ok(format!("{}\n", serde_json::to_string_pretty(report)?))
}

/// Render Sphinx-Needs compatible `needs.json`.
// @req[impl RF-EXP-001@v1]
pub fn render_sphinx_needs_json(report: &ClosureReport) -> Result<String, ExportError> {
    let mut needs = BTreeMap::new();
    for (id, v) in &report.requirements {
        let mut links: Vec<String> = Vec::new();
        if let Some(parent) = &v.parent {
            links.push(parent.clone());
        }
        needs.insert(
            id.clone(),
            json!({
                "id": v.id,
                "type": "req",
                "type_name": "Requirement",
                "title": v.title,
                "description": v.statement,
                "status": v.tier.short_label(),
                "tags": v.tags,
                "links": links,
                "docname": v.location.file,
                "version": v.version,
                "reqforge_tier": v.tier.short_label(),
                "reqforge_staleness": v.staleness,
                "statement_sha256": v.statement_sha256,
                "acceptance_sha256": v.acceptance_sha256,
            }),
        );
    }

    let doc = json!({
        "current_version": report.project_version,
        "project": report.project,
        "versions": {
            &report.project_version: {
                "needs_amount": needs.len(),
                "needs": needs,
            }
        }
    });
    Ok(format!("{}\n", serde_json::to_string_pretty(&doc)?))
}

/// Render a crisp PR Markdown closure matrix.
// @req[impl RF-EXP-001@v1]
pub fn render_pr_markdown(report: &ClosureReport) -> String {
    let s = &report.summary;
    let mut out = String::new();
    out.push_str(&format!(
        "# ReqForge Closure Matrix — {}\n\n",
        report.project
    ));
    out.push_str(&format!(
        "- **Total:** {} | **T4 PROVEN:** {} | **T3 WITNESSED:** {} | **T2 EXECUTED:** {} | **T1 CLAIMED:** {} | **T0 UNTRACED:** {} | **WAIVED:** {}\n",
        s.total, s.t4_proven, s.t3_witnessed, s.t2_executed, s.t1_claimed, s.t0_untraced, s.waived
    ));
    out.push_str(&format!(
        "- **Stale:** {} | **Policy Failures:** {} | **Git SHA:** `{}`\n\n",
        s.stale,
        s.failing_policy,
        report.git_sha.as_deref().unwrap_or("unknown")
    ));

    out.push_str("| ID | Ver | Tier | Required | Impl Anchors | Verify / Formal | Staleness / Notes |\n");
    out.push_str("| --- | --- | --- | --- | --- | --- | --- |\n");
    for v in report.requirements.values() {
        let impls = if v.impl_anchors.is_empty() {
            "—".to_string()
        } else {
            v.impl_anchors
                .iter()
                .map(|i| {
                    let cov = i
                        .coverage
                        .as_ref()
                        .map(|c| format!(" ({}/{} lines)", c.lines_hit, c.lines_executable))
                        .unwrap_or_default();
                    format!("`{}`{}", i.symbol, cov)
                })
                .collect::<Vec<_>>()
                .join(", ")
        };
        let mut checks: Vec<String> = v
            .verify_anchors
            .iter()
            .map(|t| format!("`{}` ({} run)", t.symbol, t.matched_tests.len()))
            .collect();
        for f in &v.formal_anchors {
            checks.push(format!("`{}` (formal:{})", f.symbol, f.matched_proofs.len()));
        }
        let checks_str = if checks.is_empty() {
            "—".to_string()
        } else {
            checks.join(", ")
        };
        let notes = if v.staleness.is_empty() && v.reasons.is_empty() {
            "OK".to_string()
        } else {
            let mut parts: Vec<String> = v
                .staleness
                .iter()
                .map(|st| format!("{st:?}"))
                .collect();
            parts.extend(v.reasons.iter().cloned());
            parts.join("; ").replace('|', "\\|")
        };

        out.push_str(&format!(
            "| `{}` | `{}` | **{}** | `{}` | {} | {} | {} |\n",
            v.id, v.version, v.tier, v.required_tier, impls, checks_str, notes
        ));
    }
    out
}

/// Render SARIF 2.1.0 diagnostics for GitHub Code Scanning / IDE inline reporting.
// @req[impl RF-EXP-001@v1]
pub fn render_sarif(report: &ClosureReport) -> Result<String, ExportError> {
    let results: Vec<Value> = report
        .diagnostics
        .iter()
        .map(|d| {
            let level = match d.severity {
                Severity::Error => "error",
                Severity::Warning => "warning",
            };
            let mut obj = json!({
                "ruleId": d.code,
                "level": level,
                "message": { "text": d.message },
            });
            if let Some(loc) = &d.location {
                obj["locations"] = json!([{
                    "physicalLocation": {
                        "artifactLocation": { "uri": loc.file },
                        "region": {
                            "startLine": loc.line,
                            "startColumn": loc.column,
                        }
                    }
                }]);
            }
            obj
        })
        .collect();

    let sarif = json!({
        "$schema": "https://json.schemastore.org/sarif-2.1.0.json",
        "version": "2.1.0",
        "runs": [{
            "tool": {
                "driver": {
                    "name": "ReqForge",
                    "version": report.reqforge_version,
                    "informationUri": "https://github.com/jeffadickson/ReqForge",
                }
            },
            "results": results,
        }]
    });
    Ok(format!("{}\n", serde_json::to_string_pretty(&sarif)?))
}

/// Encode a Sphinx v2 zlib-compressed `objects.inv` inventory compatible with DocForge's
/// `SphinxInventory.Read` and `ExternalSymbols` (`req:item:<ID>`).
// @req[impl RF-EXP-002@v1]
pub fn encode_sphinx_inventory(report: &ClosureReport, page_route: &str) -> Result<Vec<u8>, ExportError> {
    let mut output = Vec::new();
    let project = report.project.replace(['\r', '\n'], " ");
    let version = report.project_version.replace(['\r', '\n'], " ");
    write!(
        &mut output,
        "# Sphinx inventory version 2\n# Project: {project}\n# Version: {version}\n# The remainder of this file is compressed using zlib.\n"
    )?;

    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::best());
    for v in report.requirements.values() {
        let anchor = format!("req-{}", slug(&v.id));
        let uri = format!("{page_route}#{anchor}");
        let display = v.title.replace(['\r', '\n'], " ");
        let display_field = if display == v.id || display.is_empty() {
            "-"
        } else {
            &display
        };
        writeln!(encoder, "{} req:item 1 {} {}", v.id, uri, display_field)?;
    }
    let compressed = encoder.finish()?;
    output.extend_from_slice(&compressed);
    Ok(output)
}

/// Render a DocForge-native Markdown page containing explicit `{#req-<ID>}` heading anchors
/// and live closure status tables.
// @req[impl RF-EXP-002@v1]
pub fn render_docforge_markdown(report: &ClosureReport) -> String {
    let mut out = String::new();
    out.push_str(&format!("# {} Requirements Register\n\n", report.project));
    out.push_str("Generated by ReqForge. Explicit `{#req-<ID>}` anchors match the companion Sphinx v2 `objects.inv` (`req:item:<ID>`).\n\n");

    out.push_str("| ID | Version | Title | Closure Tier | Required | Staleness |\n");
    out.push_str("| --- | --- | --- | --- | --- | --- |\n");
    for v in report.requirements.values() {
        let anchor = format!("req-{}", slug(&v.id));
        let stale = if v.staleness.is_empty() {
            "None".to_string()
        } else {
            v.staleness
                .iter()
                .map(|s| format!("{s:?}"))
                .collect::<Vec<_>>()
                .join(", ")
        };
        out.push_str(&format!(
            "| [{}](#{}) | `{}` | {} | **{}** | `{}` | {} |\n",
            v.id,
            anchor,
            v.version,
            v.title.replace('|', "\\|"),
            v.tier,
            v.required_tier,
            stale
        ));
    }
    out.push('\n');

    for v in report.requirements.values() {
        let anchor = format!("req-{}", slug(&v.id));
        out.push_str(&format!("## {} — {} {{#{}}}\n\n", v.id, v.title, anchor));
        out.push_str(&format!(
            "- **Version:** `{}` | **Tier:** `{}` | **Required:** `{}`\n",
            v.version, v.tier, v.required_tier
        ));
        if let Some(parent) = &v.parent {
            out.push_str(&format!("- **Parent:** `{parent}`\n"));
        }
        out.push_str(&format!("- **Source:** `{}:{}`\n\n", v.location.file, v.location.line));
        out.push_str(&format!("{}\n\n", v.statement));
        if !v.acceptance.is_empty() {
            out.push_str(&format!("**Verification:** {}\n\n", v.acceptance));
        }
    }

    out
}

/// Write a complete zero-lock-in DocForge export bundle (`requirements.md`, `objects.inv`,
/// `needs.json`, and `closure-bundle.json`) into `out_dir`.
// @req[impl RF-EXP-002@v1]
pub fn write_docforge_bundle(report: &ClosureReport, out_dir: &Path) -> Result<(), ExportError> {
    std::fs::create_dir_all(out_dir)?;
    std::fs::write(
        out_dir.join("requirements.md"),
        render_docforge_markdown(report),
    )?;
    std::fs::write(
        out_dir.join("objects.inv"),
        encode_sphinx_inventory(report, "requirements.html")?,
    )?;
    std::fs::write(
        out_dir.join("needs.json"),
        render_sphinx_needs_json(report)?,
    )?;
    std::fs::write(
        out_dir.join("closure-bundle.json"),
        render_closure_bundle(report)?,
    )?;
    Ok(())
}

fn slug(id: &str) -> String {
    id.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::read::ZlibDecoder;
    use reqforge_core::*;
    use std::io::Read;

    fn sample_report() -> ClosureReport {
        let mut reqs = BTreeMap::new();
        reqs.insert(
            "RF-EXP-001".to_string(),
            RequirementVerdict {
                id: "RF-EXP-001".to_string(),
                version: "v1".to_string(),
                title: "Canonical Export".to_string(),
                statement: "ReqForge shall export closure bundles.".to_string(),
                acceptance: "Bundle parses as valid JSON.".to_string(),
                statement_sha256: "aaa".to_string(),
                acceptance_sha256: "bbb".to_string(),
                parent: None,
                children: vec![],
                optional: false,
                derived: false,
                manual_verification: false,
                tags: vec!["export".to_string()],
                location: SourceLocation::new("requirements/reqforge.md", 10, 1),
                required_tier: ClosureTier::T3Witnessed,
                tier: ClosureTier::T3Witnessed,
                staleness: vec![],
                reasons: vec![],
                impl_anchors: vec![],
                verify_anchors: vec![],
                formal_anchors: vec![],
                waiver: None,
            },
        );
        ClosureReport {
            schema_version: 1,
            reqforge_version: "0.1.0".to_string(),
            project: "ReqForge".to_string(),
            project_version: "0.1.0".to_string(),
            git_sha: Some("deadbeef".to_string()),
            dirty_worktree: false,
            spec_lock_sha256: None,
            artifacts: vec![],
            summary: ClosureSummary {
                total: 1,
                t0_untraced: 0,
                t1_claimed: 0,
                t2_executed: 0,
                t3_witnessed: 1,
                t4_proven: 0,
                waived: 0,
                stale: 0,
                failing_policy: 0,
                elapsed_ms: 2,
                cache_hits: 1,
                cache_misses: 0,
            },
            requirements: reqs,
            diagnostics: vec![],
        }
    }

    // @req[verify RF-EXP-001@v1]
    #[test]
    fn exports_bundle_needs_pr_md_and_sarif() {
        let r = sample_report();
        let bundle = render_closure_bundle(&r).unwrap();
        let v: Value = serde_json::from_str(&bundle).unwrap();
        assert_eq!(v["schema_version"], 1);

        let needs = render_sphinx_needs_json(&r).unwrap();
        let nv: Value = serde_json::from_str(&needs).unwrap();
        assert_eq!(nv["versions"]["0.1.0"]["needs"]["RF-EXP-001"]["status"], "T3_WITNESSED");

        let pr = render_pr_markdown(&r);
        assert!(pr.contains("| `RF-EXP-001` |"));
        assert!(pr.contains("T3_WITNESSED"));

        let sarif = render_sarif(&r).unwrap();
        let sv: Value = serde_json::from_str(&sarif).unwrap();
        assert_eq!(sv["version"], "2.1.0");
    }

    // @req[verify RF-EXP-002@v1]
    #[test]
    fn exports_docforge_markdown_and_valid_sphinx_v2_inventory() {
        let r = sample_report();
        let md = render_docforge_markdown(&r);
        assert!(md.contains("{#req-rf-exp-001}"));

        let inv = encode_sphinx_inventory(&r, "requirements.html").unwrap();
        // Split 4 header lines + zlib payload exactly as DocForge SphinxInventory.Read expects
        let mut nl_count = 0;
        let mut split_idx = 0;
        for (i, &b) in inv.iter().enumerate() {
            if b == b'\n' {
                nl_count += 1;
                if nl_count == 4 {
                    split_idx = i + 1;
                    break;
                }
            }
        }
        let header = std::str::from_utf8(&inv[..split_idx]).unwrap();
        assert!(header.starts_with("# Sphinx inventory version 2\n# Project: ReqForge\n# Version: 0.1.0\n"));
        assert!(header.contains("zlib"));

        let mut decoder = ZlibDecoder::new(&inv[split_idx..]);
        let mut decoded = String::new();
        decoder.read_to_string(&mut decoded).unwrap();
        assert_eq!(
            decoded.trim(),
            "RF-EXP-001 req:item 1 requirements.html#req-rf-exp-001 Canonical Export"
        );
    }

    // @req[verify RF-UI-001@v1]
    #[test]
    fn exports_self_contained_html_dashboard() {
        let r = sample_report();
        let snippets: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let opts = html::HtmlOptions {
            live_mode: false,
            watch_mode: false,
            workspace_root: Some("/workspace/ReqForge".to_string()),
            repo_url: Some("https://github.com/jeffadickson/ReqForge/blob/main".to_string()),
        };
        let doc = html::render_html_dashboard(&r, &snippets, None, &opts).unwrap();
        assert!(doc.contains("<!DOCTYPE html>"));
        assert!(doc.contains("A requirements tracer for the agentic and human era"));
        assert!(doc.contains("RF-EXP-001"));
        assert!(doc.contains("T3_WITNESSED"));
        assert!(doc.contains("burndown-chart"));

        let snap = HistorySnapshot {
            timestamp_utc: "2026-11-22T06:00:00Z".to_string(),
            label: Some("sprint-1".to_string()),
            git_sha: Some("deadbeef".to_string()),
            total: 1,
            open: 0,
            closed_t3_plus: 1,
            t4_proven: 0,
            t3_witnessed: 1,
            t2_executed: 0,
            t1_claimed: 0,
            t0_untraced: 0,
            waived: 0,
            stale: 0,
            failing_policy: 0,
            closure_pct: 100.0,
        };
        let met = MetricsReport {
            schema_version: 1,
            project: "ReqForge".to_string(),
            project_version: "0.1.0".to_string(),
            current: snap.clone(),
            open_requirements: vec![],
            by_language: vec![],
            by_tag: vec![],
            burndown: vec![snap],
        };
        let met_json = metrics::render_metrics_json(&met).unwrap();
        assert!(met_json.contains("\"closure_pct\": 100.0"));
        assert!(met_json.contains("\"sprint-1\""));

        let csv = metrics::render_burndown_csv(&met);
        assert!(csv.contains("timestamp_utc,label,git_sha"));
        assert!(csv.contains("sprint-1"));
    }
}
