pub mod cobertura;
pub mod defmt;
pub mod external_links;
pub mod junit;
pub mod kani;
pub mod lcov;
pub mod sby;
pub mod trx;
pub mod waivers;

use reqforge_core::{
    ArtifactDigest, CoverageScope, FileCoverage, FormalResult, SpanCoverage, TestCaseResult,
    WaiverRecord, portable_path,
};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Default)]
pub struct EvidenceBundle {
    pub artifacts: Vec<ArtifactDigest>,
    pub tests: Vec<TestCaseResult>,
    /// Suite-wide coverage keyed by normalized relative path.
    pub coverage: BTreeMap<String, FileCoverage>,
    /// Per-test attributed coverage keyed by `test_name -> normalized relative path -> FileCoverage`.
    pub per_test_coverage: BTreeMap<String, BTreeMap<String, FileCoverage>>,
    pub formal: Vec<FormalResult>,
    pub waivers: Vec<WaiverRecord>,
}

impl EvidenceBundle {
    pub fn merge_coverage(&mut self, item: FileCoverage) {
        let key = portable_path(&item.file);
        match self.coverage.get_mut(&key) {
            Some(existing) => {
                for (line, hits) in item.line_hits {
                    *existing.line_hits.entry(line).or_insert(0) += hits;
                }
            }
            None => {
                let mut normalized = item;
                normalized.file = key.clone();
                normalized.scope = CoverageScope::Suite;
                self.coverage.insert(key, normalized);
            }
        }
    }

    /// Merge coverage attributed to a specific test (`CoverageScope::PerTest`).
    /// Also folds line hits into suite-wide coverage (as `Suite`) so source gutters remain complete.
    pub fn merge_per_test_coverage(&mut self, test_name: &str, item: FileCoverage) {
        let key = portable_path(&item.file);
        let suite_copy = FileCoverage {
            file: key.clone(),
            line_hits: item.line_hits.clone(),
            scope: CoverageScope::Suite,
            artifact: item.artifact.clone(),
        };
        self.merge_coverage(suite_copy);

        let by_file = self
            .per_test_coverage
            .entry(test_name.to_string())
            .or_default();
        match by_file.get_mut(&key) {
            Some(existing) => {
                for (line, hits) in item.line_hits {
                    *existing.line_hits.entry(line).or_insert(0) += hits;
                }
                existing.scope = CoverageScope::PerTest;
            }
            None => {
                let mut normalized = item;
                normalized.file = key.clone();
                normalized.scope = CoverageScope::PerTest;
                by_file.insert(key, normalized);
            }
        }
    }

    /// Compute per-test attributed coverage over `[start_line, end_line]` restricted ONLY to
    /// coverage records attributed to one of `linked_tests`.
    pub fn span_coverage_for_tests(
        &self,
        rel_path: &str,
        start_line: usize,
        end_line: usize,
        linked_tests: &[String],
    ) -> Option<SpanCoverage> {
        if linked_tests.is_empty() || self.per_test_coverage.is_empty() {
            return None;
        }
        let target = portable_path(rel_path);
        let mut combined_hits: BTreeMap<usize, u64> = BTreeMap::new();
        let mut artifact: Option<String> = None;

        for (cov_test, files) in &self.per_test_coverage {
            if !linked_tests.iter().any(|t| test_name_matches(cov_test, t)) {
                continue;
            }
            let Some(file_cov) = find_file_coverage(files, &target) else {
                continue;
            };
            if artifact.is_none() {
                artifact = Some(file_cov.artifact.clone());
            }
            for (&line, &hits) in file_cov.line_hits.range(start_line..=end_line) {
                *combined_hits.entry(line).or_insert(0) += hits;
            }
        }

        let artifact = artifact?;
        let mut lines_executable = 0usize;
        let mut lines_hit = 0usize;
        let mut total_hits = 0u64;
        for &hits in combined_hits.values() {
            lines_executable += 1;
            if hits > 0 {
                lines_hit += 1;
                total_hits += hits;
            }
        }

        Some(SpanCoverage {
            scope: CoverageScope::PerTest,
            lines_executable,
            lines_hit,
            total_hits,
            artifact,
        })
    }

    /// Compute coverage over an inclusive 1-based AST span `[start_line, end_line]`.
    pub fn span_coverage(
        &self,
        rel_path: &str,
        start_line: usize,
        end_line: usize,
    ) -> Option<SpanCoverage> {
        let target = portable_path(rel_path);
        let file_cov = find_file_coverage(&self.coverage, &target)?;

        let mut lines_executable = 0usize;
        let mut lines_hit = 0usize;
        let mut total_hits = 0u64;

        for (&line, &hits) in file_cov.line_hits.range(start_line..=end_line) {
            let _ = line;
            lines_executable += 1;
            if hits > 0 {
                lines_hit += 1;
                total_hits += hits;
            }
        }

        Some(SpanCoverage {
            scope: file_cov.scope,
            lines_executable,
            lines_hit,
            total_hits,
            artifact: file_cov.artifact.clone(),
        })
    }
}

fn find_file_coverage<'a>(
    map: &'a BTreeMap<String, FileCoverage>,
    target: &str,
) -> Option<&'a FileCoverage> {
    map.get(target).or_else(|| {
        map.iter().find_map(|(k, v)| {
            if k == target
                || k.ends_with(&format!("/{target}"))
                || target.ends_with(&format!("/{k}"))
            {
                Some(v)
            } else {
                None
            }
        })
    })
}

fn test_name_matches(cov_test: &str, linked_test: &str) -> bool {
    fn last_seg(s: &str) -> &str {
        s.rsplit([':', '.', '/']).next().unwrap_or(s).trim()
    }
    if cov_test == linked_test {
        return true;
    }
    let a = last_seg(cov_test);
    let b = last_seg(linked_test);
    !a.is_empty() && a == b
}
