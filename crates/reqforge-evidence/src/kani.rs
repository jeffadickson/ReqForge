use regex::Regex;
use reqforge_core::{FormalOutcome, FormalResult};
use std::sync::OnceLock;

fn harness_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"Checking harness\s+([A-Za-z0-9_:]+)").unwrap())
}

/// Parse Kani Rust formal model-checker logs (`Checking harness ...` + `VERIFICATION:- SUCCESSFUL/FAILED`).
// @req[impl RF-EVID-003@v1]
pub fn parse_kani_log(text: &str, artifact_path: &str) -> Vec<FormalResult> {
    let mut results = Vec::new();
    let mut current_harness: Option<String> = None;

    for line in text.lines() {
        let trimmed = line.trim();
        if let Some(caps) = harness_re().captures(trimmed)
            && let Some(m) = caps.get(1)
        {
            current_harness = Some(m.as_str().to_string());
        } else if trimmed.contains("VERIFICATION:- SUCCESSFUL") {
            let prop = current_harness.take();
            let task = prop.clone().unwrap_or_else(|| "kani".to_string());
            results.push(FormalResult {
                tool: "kani".to_string(),
                task,
                property: prop,
                outcome: FormalOutcome::Passed,
                cover_hits: 0,
                artifact: artifact_path.to_string(),
            });
        } else if trimmed.contains("VERIFICATION:- FAILED") {
            let prop = current_harness.take();
            let task = prop.clone().unwrap_or_else(|| "kani".to_string());
            results.push(FormalResult {
                tool: "kani".to_string(),
                task,
                property: prop,
                outcome: FormalOutcome::Failed,
                cover_hits: 0,
                artifact: artifact_path.to_string(),
            });
        }
    }

    results
}

#[cfg(test)]
mod tests {
    use super::*;

    // @req[verify RF-EVID-003@v1]
    #[test]
    fn parses_kani_formal_verification_output() {
        let log = r#"
Checking harness crc8_never_panics...
Complete - 1 successfully verified harnesses, 0 failures, 1 total.
VERIFICATION:- SUCCESSFUL
"#;
        let res = parse_kani_log(log, "evidence/kani.log");
        assert_eq!(res.len(), 1);
        assert_eq!(res[0].tool, "kani");
        assert_eq!(res[0].property.as_deref(), Some("crc8_never_panics"));
        assert_eq!(res[0].outcome, FormalOutcome::Passed);
    }
}
