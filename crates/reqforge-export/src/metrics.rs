use crate::ExportError;
use reqforge_core::MetricsReport;

/// Render full metrics + open requirements + burn-down series as pretty JSON.
// @req[impl RF-MET-001@v1]
pub fn render_metrics_json(metrics: &MetricsReport) -> Result<String, ExportError> {
    Ok(format!("{}\n", serde_json::to_string_pretty(metrics)?))
}

/// Render burn-down history snapshots as RFC 4180 CSV for spreadsheets, Jira, or BI tools.
// @req[impl RF-MET-001@v1]
pub fn render_burndown_csv(metrics: &MetricsReport) -> String {
    let mut out = String::from(
        "timestamp_utc,label,git_sha,total,open,closed_t3_plus,t4_proven,t3_witnessed,t2_executed,t1_claimed,t0_untraced,waived,stale,failing_policy,closure_pct\n",
    );
    for pt in &metrics.burndown {
        out.push_str(&format!(
            "{},{},{},{},{},{},{},{},{},{},{},{},{},{},{:.1}\n",
            csv_cell(&pt.timestamp_utc),
            csv_cell(pt.label.as_deref().unwrap_or("")),
            csv_cell(pt.git_sha.as_deref().unwrap_or("")),
            pt.total,
            pt.open,
            pt.closed_t3_plus,
            pt.t4_proven,
            pt.t3_witnessed,
            pt.t2_executed,
            pt.t1_claimed,
            pt.t0_untraced,
            pt.waived,
            pt.stale,
            pt.failing_policy,
            pt.closure_pct,
        ));
    }
    out
}

fn csv_cell(s: &str) -> String {
    if s.contains(',') || s.contains('"') || s.contains('\n') {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}
