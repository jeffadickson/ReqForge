use regex::Regex;
use reqforge_core::{FormalOutcome, FormalResult};
use std::sync::OnceLock;

fn prop_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)(?:assert|cover|property)\s+([A-Za-z_][A-Za-z0-9_.]*)\s*(?::\s*)?(PASS|FAIL|REACHED|UNREACHED)")
            .unwrap()
    })
}

fn status_line_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^(PASS|FAIL|ERROR|UNKNOWN)\b").unwrap())
}

/// Parse SymbiYosys (SBY) `status` or `logfile.txt` proof outputs.
// @req[impl RF-EVID-003@v1]
pub fn parse_sby_log(text: &str, task_name: &str, artifact_path: &str) -> Vec<FormalResult> {
    let mut overall_outcome = FormalOutcome::Unknown;
    let mut cover_hits = 0usize;
    let mut prop_results: Vec<FormalResult> = Vec::new();

    for line in text.lines() {
        let trimmed = line.trim();
        if let Some(caps) = status_line_re().captures(trimmed)
            && let Some(m) = caps.get(1)
        {
            match m.as_str() {
                "PASS" => overall_outcome = FormalOutcome::Passed,
                "FAIL" | "ERROR" => overall_outcome = FormalOutcome::Failed,
                _ => {}
            }
        }
        if (trimmed.contains("DONE (PASS") || trimmed.contains("SBY") && trimmed.contains("PASS"))
            && overall_outcome == FormalOutcome::Unknown
        {
            overall_outcome = FormalOutcome::Passed;
        }
        if trimmed.contains("DONE (FAIL") || trimmed.contains("Assert failed") {
            overall_outcome = FormalOutcome::Failed;
        }
        if trimmed.contains("Reached cover statement")
            || trimmed.contains("cover") && trimmed.contains("REACHED")
        {
            cover_hits += 1;
        }
        if let Some(caps) = prop_re().captures(trimmed)
            && let (Some(p), Some(v)) = (caps.get(1), caps.get(2))
        {
            let prop = p.as_str().to_string();
            let verdict = v.as_str().to_ascii_uppercase();
            let outcome = match verdict.as_str() {
                "PASS" | "REACHED" => FormalOutcome::Passed,
                "FAIL" | "UNREACHED" => FormalOutcome::Failed,
                _ => FormalOutcome::Unknown,
            };
            prop_results.push(FormalResult {
                tool: "symbiyosys".to_string(),
                task: task_name.to_string(),
                property: Some(prop),
                outcome,
                cover_hits: if verdict == "REACHED" { 1 } else { 0 },
                artifact: artifact_path.to_string(),
            });
        }
    }

    if prop_results.is_empty() && overall_outcome != FormalOutcome::Unknown {
        prop_results.push(FormalResult {
            tool: "symbiyosys".to_string(),
            task: task_name.to_string(),
            property: None,
            outcome: overall_outcome,
            cover_hits,
            artifact: artifact_path.to_string(),
        });
    }

    prop_results
}

#[cfg(test)]
mod tests {
    use super::*;

    // @req[verify RF-EVID-003@v1]
    #[test]
    fn parses_symbiyosys_pass_and_property_records() {
        let log = r#"
SBY 12:00:00 [fifo_prove] engine_0: smtbmc z3
SBY 12:00:01 [fifo_prove] property p_no_overflow: PASS
SBY 12:00:01 [fifo_prove] cover c_fifo_full: REACHED
SBY 12:00:01 [fifo_prove] DONE (PASS, rc=0)
"#;
        let res = parse_sby_log(log, "fifo_prove", "evidence/sby/logfile.txt");
        assert_eq!(res.len(), 2);
        assert_eq!(res[0].property.as_deref(), Some("p_no_overflow"));
        assert_eq!(res[0].outcome, FormalOutcome::Passed);
        assert_eq!(res[1].property.as_deref(), Some("c_fifo_full"));
        assert_eq!(res[1].cover_hits, 1);
    }
}
