use reqforge_core::{CoverageScope, FileCoverage, TestCaseResult, TestOutcome, portable_path};
use std::collections::BTreeMap;

/// Parsed result of a bare-metal `defmt-test` / `probe-rs` / RTT / UART Hardware-in-the-Loop log.
#[derive(Debug, Clone, Default)]
pub struct DefmtParseResult {
    pub tests: Vec<TestCaseResult>,
    /// `(Some(test_name), FileCoverage)` for per-test attributed on-target trace lines,
    /// or `(None, FileCoverage)` for suite-wide runtime witnesses.
    pub coverage: Vec<(Option<String>, FileCoverage)>,
    /// Optional target hardware provenance metadata (`chip`, `probe`, `target`, `elf_sha256`, etc.).
    pub target_metadata: BTreeMap<String, String>,
}

/// Strip ANSI CSI color escape sequences (`\x1b[...m`) commonly emitted by `probe-rs` / `defmt-print`.
fn strip_ansi(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\x1b' && chars.peek() == Some(&'[') {
            chars.next();
            for nc in chars.by_ref() {
                if ('@'..='~').contains(&nc) {
                    break;
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

fn normalize_path(raw: &str, root_prefix: Option<&str>) -> String {
    let p = portable_path(raw.trim());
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

fn parse_file_line(spec: &str) -> Option<(String, usize)> {
    let trimmed = spec.trim().trim_end_matches([',', ')', ']']);
    // Handle `file.rs:line:col` or `file.rs:line` (also preserving Windows drive `C:\...`)
    let parts: Vec<&str> = trimmed.rsplitn(3, ':').collect();
    if parts.len() >= 2 {
        if let Ok(line_no) = parts[0].parse::<usize>() {
            let file = trimmed.strip_suffix(&format!(":{}", parts[0]))?;
            if !file.is_empty() && line_no > 0 {
                return Some((file.to_string(), line_no));
            }
        } else if parts.len() == 3
            && parts[0].parse::<usize>().is_ok()
            && let Ok(line_no) = parts[1].parse::<usize>()
        {
            let suffix = format!(":{}:{}", parts[1], parts[0]);
            let file = trimmed.strip_suffix(&suffix)?;
            if !file.is_empty() && line_no > 0 {
                return Some((file.to_string(), line_no));
            }
        }
    }
    None
}

fn parse_defmt_running_test(line: &str) -> Option<String> {
    // Matches `(1/4) running `test_watchdog_reset`...` or `(1/4) running 'test_foo'...`
    let after_running = line.split("running ").nth(1)?;
    let trimmed = after_running.trim();
    if let Some(rest) = trimmed.strip_prefix('`') {
        let name = rest.split('`').next()?.trim();
        if !name.is_empty() {
            return Some(name.to_string());
        }
    }
    if let Some(rest) = trimmed.strip_prefix('\'') {
        let name = rest.split('\'').next()?.trim();
        if !name.is_empty() {
            return Some(name.to_string());
        }
    }
    None
}

fn parse_reqforge_hil_test(line: &str) -> Option<(String, TestOutcome, Option<String>)> {
    // Matches `[REQFORGE:TEST PASS test_name]` / `[REQFORGE:TEST FAIL test_name optional reason]`
    let start = line.find("[REQFORGE:TEST ")?;
    let rest = &line[start + "[REQFORGE:TEST ".len()..];
    let end = rest.find(']')?;
    let inner = rest[..end].trim();
    let mut parts = inner.splitn(3, char::is_whitespace);
    let outcome_tok = parts.next()?.to_ascii_uppercase();
    let name = parts.next()?.trim().to_string();
    let msg = parts
        .next()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string);
    if name.is_empty() {
        return None;
    }
    let outcome = match outcome_tok.as_str() {
        "PASS" | "PASSED" | "OK" => TestOutcome::Passed,
        "FAIL" | "FAILED" | "ERROR" => TestOutcome::Failed,
        "SKIP" | "SKIPPED" | "IGNORED" => TestOutcome::Skipped,
        _ => return None,
    };
    Some((name, outcome, msg))
}

fn parse_reqforge_witness(line: &str) -> Option<(String, usize, Option<String>)> {
    // Matches `[REQFORGE:WITNESS src/watchdog.rs:42]` or `[REQFORGE:WITNESS src/watchdog.rs:42 test=test_wd]`
    let start = line.find("[REQFORGE:WITNESS ")?;
    let rest = &line[start + "[REQFORGE:WITNESS ".len()..];
    let end = rest.find(']')?;
    let inner = rest[..end].trim();
    let mut toks = inner.split_whitespace();
    let loc_tok = toks.next()?;
    let (file, line_no) = parse_file_line(loc_tok)?;
    let mut explicit_test = None;
    for tok in toks {
        if let Some(t) = tok.strip_prefix("test=") {
            explicit_test = Some(t.to_string());
        }
    }
    Some((file, line_no, explicit_test))
}

fn parse_probe_rs_location(line: &str) -> Option<(String, usize)> {
    // Matches `└─ firmware::watchdog::feed @ embedded/watchdog.rs:24`
    // or ASCII fallback `|- firmware::watchdog::feed @ embedded/watchdog.rs:24`
    let trimmed = line.trim();
    if !(trimmed.starts_with("└─") || trimmed.starts_with("|-") || trimmed.starts_with("-->")) {
        return None;
    }
    let loc_part = if let Some((_, rhs)) = trimmed.rsplit_once(" @ ") {
        rhs
    } else {
        trimmed.strip_prefix("-->")?
    };
    parse_file_line(loc_part)
}

/// Parse bare-metal `defmt-test` / `probe-rs` / RTT / UART Hardware-in-the-Loop logs into:
/// - `TestCaseResult` records (`T2_EXECUTED`)
/// - Per-test and suite-wide on-target runtime witness line hits (`T3_WITNESSED`, `CoverageScope::PerTest`)
/// - Hardware provenance metadata (`CHIP`, `PROBE`, `TARGET`, `ELF_SHA256`)
// @req[impl RF-EVID-004@v1]
pub fn parse_defmt_log(
    text: &str,
    artifact_path: &str,
    root_prefix: Option<&str>,
) -> DefmtParseResult {
    let mut out = DefmtParseResult::default();
    let mut active_test: Option<String> = None;
    let mut suite_hits: BTreeMap<String, BTreeMap<usize, u64>> = BTreeMap::new();
    let mut per_test_hits: BTreeMap<String, BTreeMap<String, BTreeMap<usize, u64>>> =
        BTreeMap::new();

    let push_test = |tests: &mut Vec<TestCaseResult>,
                     name: String,
                     outcome: TestOutcome,
                     message: Option<String>| {
        let full_name = format!("defmt::{name}");
        tests.push(TestCaseResult {
            suite: "defmt".to_string(),
            name,
            full_name,
            outcome,
            message,
            artifact: artifact_path.to_string(),
        });
    };

    for raw_line in text.lines() {
        let clean = strip_ansi(raw_line);
        let trimmed = clean.trim();
        if trimmed.is_empty() {
            continue;
        }

        // 1. Optional target hardware provenance headers
        for (prefix, key) in [
            ("CHIP:", "chip"),
            ("Chip:", "chip"),
            ("PROBE:", "probe"),
            ("Probe:", "probe"),
            ("TARGET:", "target"),
            ("Target:", "target"),
            ("ELF_SHA256:", "elf_sha256"),
            ("FIRMWARE:", "firmware"),
        ] {
            if let Some(val) = trimmed.strip_prefix(prefix) {
                let v = val.trim();
                if !v.is_empty() {
                    out.target_metadata.insert(key.to_string(), v.to_string());
                }
            }
        }

        // 2. Explicit structured HIL test marker `[REQFORGE:TEST PASS|FAIL|SKIP <name>]`
        if let Some((name, outcome, msg)) = parse_reqforge_hil_test(trimmed) {
            push_test(&mut out.tests, name, outcome, msg);
            continue;
        }

        // 3. Explicit structured HIL witness beacon `[REQFORGE:WITNESS <file>:<line> [test=<name>]]`
        if let Some((file, line_no, explicit_test)) = parse_reqforge_witness(trimmed) {
            let norm = normalize_path(&file, root_prefix);
            let test_owner = explicit_test.or_else(|| active_test.clone());
            if let Some(tn) = test_owner {
                *per_test_hits
                    .entry(tn)
                    .or_default()
                    .entry(norm)
                    .or_default()
                    .entry(line_no)
                    .or_insert(0) += 1;
            } else {
                *suite_hits
                    .entry(norm)
                    .or_default()
                    .entry(line_no)
                    .or_insert(0) += 1;
            }
            continue;
        }

        // 4. `defmt-test` test start: `(1/3) running `test_watchdog_reset`...`
        if let Some(next_test) = parse_defmt_running_test(trimmed) {
            if let Some(prev) = active_test.take() {
                push_test(&mut out.tests, prev, TestOutcome::Passed, None);
            }
            active_test = Some(next_test);
            continue;
        }

        // 5. `defmt-test` completion line: `all tests passed!`
        let lower = trimmed.to_ascii_lowercase();
        if lower.contains("all tests passed") || lower.contains("all tests finished") {
            if let Some(prev) = active_test.take() {
                push_test(&mut out.tests, prev, TestOutcome::Passed, None);
            }
            continue;
        }

        // 6. Panic / failure during active `defmt-test`
        if (lower.contains("panicked at")
            || lower.starts_with("error ")
            || lower.contains("assertion failed")
            || lower.contains("defmt_error"))
            && let Some(failed_test) = active_test.take()
        {
            push_test(
                &mut out.tests,
                failed_test,
                TestOutcome::Failed,
                Some(trimmed.to_string()),
            );
            continue;
        }

        // 7. Standard Rust/embedded inline line `test <name> ... ok|FAILED|ignored`
        if let Some(rest) = trimmed.strip_prefix("test ")
            && let Some((name_part, status_part)) = rest.rsplit_once(" ... ")
        {
            let name = name_part.trim().to_string();
            let status = status_part.trim();
            if !name.is_empty() {
                let outcome = if status.eq_ignore_ascii_case("ok") {
                    Some(TestOutcome::Passed)
                } else if status.eq_ignore_ascii_case("failed") {
                    Some(TestOutcome::Failed)
                } else if status.eq_ignore_ascii_case("ignored")
                    || status.eq_ignore_ascii_case("skipped")
                {
                    Some(TestOutcome::Skipped)
                } else {
                    None
                };
                if let Some(o) = outcome {
                    push_test(&mut out.tests, name, o, None);
                    continue;
                }
            }
        }

        // 8. `probe-rs` / `defmt` source-location footer `└─ module::sym @ path/file.rs:42`
        if let Some((file, line_no)) = parse_probe_rs_location(trimmed) {
            let norm = normalize_path(&file, root_prefix);
            if let Some(tn) = active_test.clone() {
                *per_test_hits
                    .entry(tn)
                    .or_default()
                    .entry(norm)
                    .or_default()
                    .entry(line_no)
                    .or_insert(0) += 1;
            } else {
                *suite_hits
                    .entry(norm)
                    .or_default()
                    .entry(line_no)
                    .or_insert(0) += 1;
            }
        }
    }

    // If log ended cleanly while a test was active with no panic, do NOT silently assume pass
    // unless `all tests passed!` or next test line closed it — prevents truncated-UART false passes!

    for (test_name, files) in per_test_hits {
        for (file, line_hits) in files {
            out.coverage.push((
                Some(test_name.clone()),
                FileCoverage {
                    file,
                    line_hits,
                    scope: CoverageScope::PerTest,
                    artifact: artifact_path.to_string(),
                },
            ));
        }
    }
    for (file, line_hits) in suite_hits {
        out.coverage.push((
            None,
            FileCoverage {
                file,
                line_hits,
                scope: CoverageScope::Suite,
                artifact: artifact_path.to_string(),
            },
        ));
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    // @req[verify RF-EVID-004@v1]
    #[test]
    fn parses_defmt_test_hil_logs_with_per_test_target_witnessing_and_panics() {
        let log = "\x1b[32mCHIP: STM32H743VIT6\x1b[0m
PROBE: ST-Link V3
ELF_SHA256: deadbeef01234567
(1/3) running `test_watchdog_kick`...
\x1b[36mINFO\x1b[0m  watchdog reloaded cleanly
└─ firmware::watchdog::kick_watchdog @ /workspace/embedded/watchdog.rs:14
(2/3) running `test_brownout_guard`...
ERROR panicked at 'assertion failed: mv >= 2700', embedded/power.rs:41:9
(3/3) running `test_crc_dma`...
[REQFORGE:WITNESS embedded/crc.rs:22]
all tests passed!
[REQFORGE:TEST PASS test_uart_hil_frame]
[REQFORGE:WITNESS embedded/uart.c:18 test=test_uart_hil_frame]
";
        let res = parse_defmt_log(log, "evidence/defmt/stm32_hil.log", Some("/workspace"));
        assert_eq!(res.target_metadata.get("chip").map(String::as_str), Some("STM32H743VIT6"));
        assert_eq!(res.target_metadata.get("probe").map(String::as_str), Some("ST-Link V3"));
        assert_eq!(res.tests.len(), 4);

        let by_name: BTreeMap<&str, TestOutcome> = res
            .tests
            .iter()
            .map(|t| (t.name.as_str(), t.outcome))
            .collect();
        assert_eq!(by_name.get("test_watchdog_kick"), Some(&TestOutcome::Passed));
        assert_eq!(by_name.get("test_brownout_guard"), Some(&TestOutcome::Failed));
        assert_eq!(by_name.get("test_crc_dma"), Some(&TestOutcome::Passed));
        assert_eq!(by_name.get("test_uart_hil_frame"), Some(&TestOutcome::Passed));

        // Verify per-test attributed on-target runtime witness lines!
        let wd = res
            .coverage
            .iter()
            .find(|(tn, cov)| tn.as_deref() == Some("test_watchdog_kick") && cov.file == "embedded/watchdog.rs")
            .expect("expected per-test witness for test_watchdog_kick");
        assert_eq!(wd.1.scope, CoverageScope::PerTest);
        assert_eq!(wd.1.line_hits.get(&14), Some(&1));

        let uart = res
            .coverage
            .iter()
            .find(|(tn, cov)| tn.as_deref() == Some("test_uart_hil_frame") && cov.file == "embedded/uart.c")
            .expect("expected explicit witness for test_uart_hil_frame");
        assert_eq!(uart.1.scope, CoverageScope::PerTest);
        assert_eq!(uart.1.line_hits.get(&18), Some(&1));

        // Truncated UART log without `all tests passed!` must NOT falsely mark active test passed
        let truncated = "(1/1) running `test_truncated`...\nINFO booting...\n";
        let trunc_res = parse_defmt_log(truncated, "trunc.log", None);
        assert!(trunc_res.tests.is_empty());

        // Bare `panicked at` without `ERROR ` prefix or `assertion failed` must still mark test Failed (kills M5)
        let bare_panic = "(1/1) running `test_bare_panic`...\npanicked at 'index out of bounds', src/drv.rs:9:5\n";
        let bp_res = parse_defmt_log(bare_panic, "bare.log", None);
        assert_eq!(bp_res.tests.len(), 1);
        assert_eq!(bp_res.tests[0].outcome, TestOutcome::Failed);
    }
}
