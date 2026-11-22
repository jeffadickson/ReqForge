use regex::Regex;
use reqforge_core::{ClosureReport, portable_path};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::process::Command;
use std::sync::OnceLock;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiffHunk {
    pub file: String,
    pub start_line: usize,
    pub end_line: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImpactedRequirement {
    pub id: String,
    pub title: String,
    pub current_tier: reqforge_core::ClosureTier,
    pub reasons: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImpactReport {
    pub base_ref: String,
    pub changed_files: Vec<String>,
    pub impacted: Vec<ImpactedRequirement>,
}

fn diff_header_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^\+\+\+ b/(.+)$").unwrap())
}

fn hunk_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^@@ -\d+(?:,\d+)? \+(\d+)(?:,(\d+))? @@").unwrap())
}

/// Parse unified diff (`git diff --unified=0`) into changed files and 1-based line ranges.
// @req[impl RF-IMP-001@v1]
pub fn parse_unified_diff(diff: &str) -> (BTreeSet<String>, Vec<DiffHunk>) {
    let mut files = BTreeSet::new();
    let mut hunks = Vec::new();
    let mut current_file: Option<String> = None;

    for line in diff.lines() {
        if let Some(caps) = diff_header_re().captures(line)
            && let Some(m) = caps.get(1)
        {
            let f = portable_path(m.as_str().trim());
            files.insert(f.clone());
            current_file = Some(f);
            continue;
        }
        if let Some(caps) = hunk_re().captures(line)
            && let Some(ref f) = current_file
        {
            let start: usize = caps
                .get(1)
                .and_then(|m| m.as_str().parse().ok())
                .unwrap_or(1);
                let count: usize = caps
                    .get(2)
                    .and_then(|m| m.as_str().parse().ok())
                    .unwrap_or(1);
                let end = if count == 0 {
                    start.max(1)
                } else {
                    start + count - 1
                };
                hunks.push(DiffHunk {
                    file: f.clone(),
                    start_line: start.max(1),
                    end_line: end.max(1),
                });
            }
    }

    (files, hunks)
}

/// Map parsed diff files and line hunks to all impacted requirements in `report`.
// @req[impl RF-IMP-001@v1]
pub fn compute_impact_from_diff(
    report: &ClosureReport,
    base_ref: &str,
    diff: &str,
) -> ImpactReport {
    let (changed_files, hunks) = parse_unified_diff(diff);
    let mut reasons_by_id: BTreeMap<String, Vec<String>> = BTreeMap::new();

    for (id, verdict) in &report.requirements {
        let mut reasons = Vec::new();

        // 1. Spec file modified
        if changed_files.contains(&verdict.location.file) {
            reasons.push(format!("spec file modified: {}", verdict.location.file));
        }

        // 2. Impl anchor span overlap
        for imp in &verdict.impl_anchors {
            if hunks.iter().any(|h| {
                h.file == imp.file && spans_overlap(h.start_line, h.end_line, imp.span[0], imp.span[1])
            }) {
                reasons.push(format!(
                    "impl span {}:{}..={} modified ({})",
                    imp.file, imp.span[0], imp.span[1], imp.symbol
                ));
            }
        }

        // 3. Verify anchor span overlap
        for ver in &verdict.verify_anchors {
            if hunks.iter().any(|h| {
                h.file == ver.file && spans_overlap(h.start_line, h.end_line, ver.span[0], ver.span[1])
            }) {
                reasons.push(format!(
                    "verify span {}:{}..={} modified ({})",
                    ver.file, ver.span[0], ver.span[1], ver.symbol
                ));
            }
        }

        // 4. Formal anchor span overlap
        for fm in &verdict.formal_anchors {
            if hunks.iter().any(|h| {
                h.file == fm.file && spans_overlap(h.start_line, h.end_line, fm.span[0], fm.span[1])
            }) {
                reasons.push(format!(
                    "formal span {}:{}..={} modified ({})",
                    fm.file, fm.span[0], fm.span[1], fm.symbol
                ));
            }
        }

        if !reasons.is_empty() {
            reasons_by_id.insert(id.clone(), reasons);
        }
    }

    // Propagate impact to direct children whose parent was impacted.
    let direct_ids: BTreeSet<String> = reasons_by_id.keys().cloned().collect();
    for (id, verdict) in &report.requirements {
        if let Some(parent) = &verdict.parent
            && direct_ids.contains(parent) {
                reasons_by_id
                    .entry(id.clone())
                    .or_default()
                    .push(format!("parent requirement {parent} impacted"));
            }
    }

    let impacted = reasons_by_id
        .into_iter()
        .filter_map(|(id, reasons)| {
            report.requirements.get(&id).map(|v| ImpactedRequirement {
                id,
                title: v.title.clone(),
                current_tier: v.tier,
                reasons,
            })
        })
        .collect();

    ImpactReport {
        base_ref: base_ref.to_string(),
        changed_files: changed_files.into_iter().collect(),
        impacted,
    }
}

fn spans_overlap(a_start: usize, a_end: usize, b_start: usize, b_end: usize) -> bool {
    a_start <= b_end && b_start <= a_end
}

pub fn git_diff_text(root_dir: &Path, base_ref: Option<&str>) -> Result<(String, String), String> {
    let mut cmd = Command::new("git");
    cmd.current_dir(root_dir).arg("diff").arg("--unified=0");
    let label = match base_ref {
        Some(r) => {
            cmd.arg(r);
            r.to_string()
        }
        None => "HEAD".to_string(),
    };
    let output = cmd
        .output()
        .map_err(|e| format!("failed to run git diff: {e}"))?;
    if !output.status.success() {
        return Err(format!(
            "git diff failed: {}",
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    Ok((label, String::from_utf8_lossy(&output.stdout).into_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use reqforge_core::*;

    // @req[verify RF-IMP-001@v1]
    #[test]
    fn maps_git_diff_hunks_to_exact_impacted_requirements() {
        let mut reqs = BTreeMap::new();
        reqs.insert(
            "DEMO-1".to_string(),
            RequirementVerdict {
                id: "DEMO-1".to_string(),
                version: "v1".to_string(),
                title: "CRC".to_string(),
                statement: "shall compute crc".to_string(),
                acceptance: String::new(),
                statement_sha256: "a".to_string(),
                acceptance_sha256: "b".to_string(),
                parent: None,
                children: vec![],
                optional: false,
                derived: false,
                manual_verification: false,
                tags: vec![],
                location: SourceLocation::new("requirements/spec.md", 3, 1),
                required_tier: ClosureTier::T1Claimed,
                tier: ClosureTier::T3Witnessed,
                staleness: vec![],
                reasons: vec![],
                impl_anchors: vec![ImplEvidence {
                    file: "src/crc.rs".to_string(),
                    symbol: "crc8".to_string(),
                    symbol_kind: "function_item".to_string(),
                    span: [10, 25],
                    symbol_sha256: "s1".to_string(),
                    anchor_quality: AnchorQuality::Ast,
                    doc_summary: None,
                    coverage: None,
                }],
                verify_anchors: vec![],
                formal_anchors: vec![],
                waiver: None,
            },
        );
        reqs.insert(
            "DEMO-2".to_string(),
            RequirementVerdict {
                id: "DEMO-2".to_string(),
                version: "v1".to_string(),
                title: "Other".to_string(),
                statement: "other".to_string(),
                acceptance: String::new(),
                statement_sha256: "c".to_string(),
                acceptance_sha256: "d".to_string(),
                parent: None,
                children: vec![],
                optional: false,
                derived: false,
                manual_verification: false,
                tags: vec![],
                location: SourceLocation::new("requirements/spec.md", 10, 1),
                required_tier: ClosureTier::T1Claimed,
                tier: ClosureTier::T3Witnessed,
                staleness: vec![],
                reasons: vec![],
                impl_anchors: vec![ImplEvidence {
                    file: "src/other.rs".to_string(),
                    symbol: "other".to_string(),
                    symbol_kind: "function_item".to_string(),
                    span: [1, 10],
                    symbol_sha256: "s2".to_string(),
                    anchor_quality: AnchorQuality::Ast,
                    doc_summary: None,
                    coverage: None,
                }],
                verify_anchors: vec![],
                formal_anchors: vec![],
                waiver: None,
            },
        );
        let report = ClosureReport {
            schema_version: 1,
            reqforge_version: "0.1.0".to_string(),
            project: "demo".to_string(),
            project_version: "0.1.0".to_string(),
            git_sha: None,
            dirty_worktree: false,
            spec_lock_sha256: None,
            artifacts: vec![],
            summary: ClosureSummary {
                total: 2,
                t0_untraced: 0,
                t1_claimed: 0,
                t2_executed: 0,
                t3_witnessed: 2,
                t4_proven: 0,
                waived: 0,
                stale: 0,
                failing_policy: 0,
                elapsed_ms: 1,
                cache_hits: 0,
                cache_misses: 0,
            },
            requirements: reqs,
            diagnostics: vec![],
        };

        let diff = r#"diff --git a/src/crc.rs b/src/crc.rs
--- a/src/crc.rs
+++ b/src/crc.rs
@@ -14,1 +14,2 @@ fn crc8() {
+    acc ^= 0x07;
"#;
        let impact = compute_impact_from_diff(&report, "HEAD", diff);
        assert_eq!(impact.impacted.len(), 1);
        assert_eq!(impact.impacted[0].id, "DEMO-1");
    }
}
