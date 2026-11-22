use reqforge_core::{CoverageScope, FileCoverage, portable_path};
use std::collections::BTreeMap;

/// Parse LCOV `.info` coverage files (llvm-cov, gcov/lcov, verilator_coverage --write-info).
// @req[impl RF-EVID-002@v1]
pub fn parse_lcov(text: &str, artifact_path: &str, root_prefix: Option<&str>) -> Vec<FileCoverage> {
    parse_lcov_attributed(text, artifact_path, root_prefix, None)
        .into_iter()
        .map(|(_, cov)| cov)
        .collect()
}

/// Parse LCOV `.info` records preserving per-test `TN:<test_name>` attribution (or `default_test_name`
/// when reading from `evidence.per_test_lcov`). Records with an attributed test name receive
/// `CoverageScope::PerTest`; unattributed records receive `CoverageScope::Suite`.
// @req[impl RF-EVID-002@v1]
pub fn parse_lcov_attributed(
    text: &str,
    artifact_path: &str,
    root_prefix: Option<&str>,
    default_test_name: Option<&str>,
) -> Vec<(Option<String>, FileCoverage)> {
    let mut records = Vec::new();
    let mut current_test: Option<String> = default_test_name
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string);
    let mut current_file: Option<String> = None;
    let mut line_hits: BTreeMap<usize, u64> = BTreeMap::new();

    for raw in text.lines() {
        let line = raw.trim();
        if let Some(tn) = line.strip_prefix("TN:") {
            let trimmed = tn.trim();
            if !trimmed.is_empty() {
                current_test = Some(trimmed.to_string());
            } else {
                current_test = default_test_name
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(ToString::to_string);
            }
        } else if let Some(sf) = line.strip_prefix("SF:") {
            let normalized = normalize_cov_path(sf.trim(), root_prefix);
            current_file = Some(normalized);
            line_hits.clear();
        } else if let Some(da) = line.strip_prefix("DA:") {
            let mut parts = da.split(',');
            if let (Some(ln), Some(hits)) = (parts.next(), parts.next())
                && let (Ok(line_no), Ok(count)) =
                    (ln.trim().parse::<usize>(), hits.trim().parse::<u64>())
            {
                *line_hits.entry(line_no).or_insert(0) += count;
            }
        } else if line == "end_of_record"
            && let Some(file) = current_file.take()
        {
            let scope = if current_test.is_some() {
                CoverageScope::PerTest
            } else {
                CoverageScope::Suite
            };
            records.push((
                current_test.clone(),
                FileCoverage {
                    file,
                    line_hits: std::mem::take(&mut line_hits),
                    scope,
                    artifact: artifact_path.to_string(),
                },
            ));
        }
    }

    if let Some(file) = current_file.take() {
        let scope = if current_test.is_some() {
            CoverageScope::PerTest
        } else {
            CoverageScope::Suite
        };
        records.push((
            current_test,
            FileCoverage {
                file,
                line_hits,
                scope,
                artifact: artifact_path.to_string(),
            },
        ));
    }

    records
}

fn normalize_cov_path(raw: &str, root_prefix: Option<&str>) -> String {
    let p = portable_path(raw);
    if let Some(prefix) = root_prefix {
        let norm_prefix = portable_path(prefix);
        let with_slash = if norm_prefix.ends_with('/') {
            norm_prefix
        } else {
            format!("{norm_prefix}/")
        };
        if let Some(stripped) = p.strip_prefix(&with_slash) {
            return stripped.to_string();
        }
    }
    p
}

#[cfg(test)]
mod tests {
    use super::*;

    // @req[verify RF-EVID-002@v1]
    #[test]
    fn parses_lcov_software_and_verilator_hits() {
        let lcov = r#"TN:
SF:/workspace/rtl/sync_fifo.sv
DA:10,42
DA:11,42
DA:12,0
DA:13,15
end_of_record
TN:test_crc8_vectors
SF:/workspace/src/crc.rs
DA:5,3
DA:6,3
end_of_record
"#;
        let suite_records = parse_lcov(lcov, "verilator.info", Some("/workspace"));
        assert_eq!(suite_records.len(), 2);

        let records = parse_lcov_attributed(lcov, "verilator.info", Some("/workspace"), None);
        assert_eq!(records.len(), 2);
        assert_eq!(records[0].0, None);
        assert_eq!(records[0].1.file, "rtl/sync_fifo.sv");
        assert_eq!(records[0].1.scope, CoverageScope::Suite);
        assert_eq!(records[0].1.line_hits.get(&10), Some(&42));
        assert_eq!(records[0].1.line_hits.get(&12), Some(&0));
        assert_eq!(records[0].1.line_hits.get(&13), Some(&15));

        assert_eq!(records[1].0.as_deref(), Some("test_crc8_vectors"));
        assert_eq!(records[1].1.file, "src/crc.rs");
        assert_eq!(records[1].1.scope, CoverageScope::PerTest);
        assert_eq!(records[1].1.line_hits.get(&5), Some(&3));
    }
}
