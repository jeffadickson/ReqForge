use crate::EngineError;
use reqforge_config::ResolvedConfig;
use reqforge_core::{
    ClosureReport, ClosureTier, GroupMetric, HistorySnapshot, Language, MetricsReport,
    OpenRequirementItem,
};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

/// Format current UTC timestamp as ISO-8601 (`YYYY-MM-DDTHH:MM:SSZ`) without external crates.
pub fn utc_now_iso8601() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    format_unix_secs_iso8601(secs)
}

fn format_unix_secs_iso8601(secs: u64) -> String {
    let days_since_epoch = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let hour = rem / 3600;
    let min = (rem % 3600) / 60;
    let sec = rem % 60;

    // Howard Hinnant's civil-from-days algorithm
    let z = days_since_epoch + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if month <= 2 { y + 1 } else { y };

    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{min:02}:{sec:02}Z")
}

/// Convert a `ClosureReport` into a point-in-time `HistorySnapshot` for burn-down tracking.
// @req[impl RF-MET-001@v1]
pub fn snapshot_from_report(report: &ClosureReport, label: Option<String>) -> HistorySnapshot {
    let s = &report.summary;
    let closed_t3_plus = s.t3_witnessed + s.t4_proven;
    let mut open = 0usize;
    for v in report.requirements.values() {
        let is_closed = v.staleness.is_empty()
            && matches!(
                v.tier,
                ClosureTier::T3Witnessed | ClosureTier::T4Proven | ClosureTier::Waived
            );
        if !is_closed {
            open += 1;
        }
    }
    let closure_pct = if s.total == 0 {
        100.0
    } else {
        ((s.total - open) as f64 / s.total as f64) * 100.0
    };

    HistorySnapshot {
        timestamp_utc: utc_now_iso8601(),
        label,
        git_sha: report.git_sha.clone(),
        total: s.total,
        open,
        closed_t3_plus,
        t4_proven: s.t4_proven,
        t3_witnessed: s.t3_witnessed,
        t2_executed: s.t2_executed,
        t1_claimed: s.t1_claimed,
        t0_untraced: s.t0_untraced,
        waived: s.waived,
        stale: s.stale,
        failing_policy: s.failing_policy,
        closure_pct: (closure_pct * 10.0).round() / 10.0,
    }
}

/// Load burn-down history snapshots from `.reqforge/history.jsonl`.
// @req[impl RF-MET-001@v1]
pub fn load_history(path: &Path) -> Result<Vec<HistorySnapshot>, EngineError> {
    if !path.exists() {
        return Ok(Vec::new());
    }
    let raw = std::fs::read_to_string(path).map_err(|source| EngineError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    let mut items = Vec::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Ok(snap) = serde_json::from_str::<HistorySnapshot>(trimmed) {
            items.push(snap);
        }
    }
    Ok(items)
}

/// Append a new `HistorySnapshot` line to `.reqforge/history.jsonl`.
// @req[impl RF-MET-001@v1]
pub fn append_snapshot(
    resolved: &ResolvedConfig,
    report: &ClosureReport,
    label: Option<String>,
) -> Result<(std::path::PathBuf, HistorySnapshot), EngineError> {
    let history_path = resolved.resolve_path(&resolved.config.cache.history_file);
    if let Some(parent) = history_path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent).map_err(|source| EngineError::Io {
            path: parent.to_path_buf(),
            source,
        })?;
    }
    let snap = snapshot_from_report(report, label);
    let line = serde_json::to_string(&snap)?;
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&history_path)
        .map_err(|source| EngineError::Io {
            path: history_path.clone(),
            source,
        })?;
    writeln!(file, "{line}").map_err(|source| EngineError::Io {
        path: history_path.clone(),
        source,
    })?;
    Ok((history_path, snap))
}

/// Compute comprehensive metrics, open requirements list, language/tag breakdowns, and burn-down series.
// @req[impl RF-MET-001@v1]
pub fn compute_metrics(
    resolved: &ResolvedConfig,
    report: &ClosureReport,
) -> Result<MetricsReport, EngineError> {
    let current = snapshot_from_report(report, Some("current".to_string()));
    let history_path = resolved.resolve_path(&resolved.config.cache.history_file);
    let mut burndown = load_history(&history_path)?;
    // Always append current live point if history is empty or differs from last recorded point
    let needs_live = burndown.last().is_none_or(|last| {
        last.total != current.total
            || last.open != current.open
            || last.t4_proven != current.t4_proven
            || last.t3_witnessed != current.t3_witnessed
    });
    if needs_live {
        burndown.push(current.clone());
    }

    let mut open_requirements = Vec::new();
    let mut lang_acc: BTreeMap<String, (usize, usize, usize, usize, usize)> = BTreeMap::new();
    let mut tag_acc: BTreeMap<String, (usize, usize, usize, usize, usize)> = BTreeMap::new();

    for v in report.requirements.values() {
        let lang = infer_requirement_language(v);
        let is_closed = v.staleness.is_empty()
            && matches!(
                v.tier,
                ClosureTier::T3Witnessed | ClosureTier::T4Proven | ClosureTier::Waived
            );
        let is_t3_plus = matches!(v.tier, ClosureTier::T3Witnessed | ClosureTier::T4Proven);
        let is_waived = v.tier == ClosureTier::Waived;
        let is_stale = !v.staleness.is_empty();

        if !is_closed {
            open_requirements.push(OpenRequirementItem {
                id: v.id.clone(),
                title: v.title.clone(),
                tier: v.tier,
                required_tier: v.required_tier,
                language: lang.clone(),
                location: v.location.clone(),
                staleness: v.staleness.clone(),
                reasons: v.reasons.clone(),
            });
        }

        let le = lang_acc.entry(lang).or_insert((0, 0, 0, 0, 0));
        le.0 += 1;
        if !is_closed {
            le.1 += 1;
        }
        if is_t3_plus {
            le.2 += 1;
        }
        if is_waived {
            le.3 += 1;
        }
        if is_stale {
            le.4 += 1;
        }

        let tags: Vec<String> = if v.tags.is_empty() {
            vec!["untagged".to_string()]
        } else {
            v.tags.clone()
        };
        for t in tags {
            let te = tag_acc.entry(t).or_insert((0, 0, 0, 0, 0));
            te.0 += 1;
            if !is_closed {
                te.1 += 1;
            }
            if is_t3_plus {
                te.2 += 1;
            }
            if is_waived {
                te.3 += 1;
            }
            if is_stale {
                te.4 += 1;
            }
        }
    }

    let to_groups = |acc: BTreeMap<String, (usize, usize, usize, usize, usize)>| -> Vec<GroupMetric> {
        acc.into_iter()
            .map(|(name, (total, open, closed_t3_plus, waived, stale))| {
                let pct = if total == 0 {
                    100.0
                } else {
                    (((total - open) as f64 / total as f64) * 1000.0).round() / 10.0
                };
                GroupMetric {
                    name,
                    total,
                    open,
                    closed_t3_plus,
                    waived,
                    stale,
                    closure_pct: pct,
                }
            })
            .collect()
    };

    Ok(MetricsReport {
        schema_version: 1,
        project: report.project.clone(),
        project_version: report.project_version.clone(),
        current,
        open_requirements,
        by_language: to_groups(lang_acc),
        by_tag: to_groups(tag_acc),
        burndown,
    })
}

fn infer_requirement_language(v: &reqforge_core::RequirementVerdict) -> String {
    let first_file = v
        .impl_anchors
        .first()
        .map(|i| i.file.as_str())
        .or_else(|| v.formal_anchors.first().map(|f| f.file.as_str()))
        .or_else(|| v.verify_anchors.first().map(|t| t.file.as_str()));

    match first_file {
        Some(f) => {
            let ext = Path::new(f)
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("");
            Language::from_extension(ext).display_name().to_string()
        }
        None => {
            if v.waiver.is_some() || v.manual_verification {
                "manual".to_string()
            } else {
                "unassigned".to_string()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{evaluate, lock_specs};
    use tempfile::TempDir;

    // @req[verify RF-MET-001@v1]
    #[test]
    fn records_burndown_snapshots_and_computes_open_metrics() {
        let tmp = TempDir::new().unwrap();
        let root = tmp.path();
        std::fs::create_dir_all(root.join("requirements")).unwrap();
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(
            root.join("reqforge.toml"),
            "schema_version = 1\n[specs]\npaths = [\"requirements/*.md\"]\n[sources]\npaths = [\"src/*.rs\"]\n[policy]\ndefault_min_tier = \"T0\"\n",
        )
        .unwrap();
        std::fs::write(
            root.join("requirements/spec.md"),
            "### r[M-1@v1] First\nShall work.\n<!-- tags: core -->\n",
        )
        .unwrap();

        let resolved = ResolvedConfig::load(None, root).unwrap();
        lock_specs(&resolved).unwrap();
        let rep = evaluate(&resolved, None).unwrap();

        let (_, snap) = append_snapshot(&resolved, &rep, Some("sprint-1".to_string())).unwrap();
        assert_eq!(snap.total, 1);
        assert_eq!(snap.open, 1);

        let metrics = compute_metrics(&resolved, &rep).unwrap();
        assert_eq!(metrics.open_requirements.len(), 1);
        assert_eq!(metrics.burndown.len(), 1);
        assert_eq!(metrics.burndown[0].label.as_deref(), Some("sprint-1"));
        assert_eq!(metrics.by_tag[0].name, "core");
    }
}
