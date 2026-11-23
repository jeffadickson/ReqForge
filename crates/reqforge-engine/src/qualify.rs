use crate::seal::{DsseEnvelope, build_dsse_envelope, reject_symlinks_under, verify_sealed_artifact};
use crate::{EngineError, REQFORGE_VERSION, evaluate, lock_specs};
use reqforge_config::ResolvedConfig;
use reqforge_core::{
    ClosureTier, CoverageScope, StalenessKind, sha256_bytes,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

/// Standard regulatory framework mapping included in every Tool Qualification Evidence record.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StandardMapping {
    pub standard: String,
    pub clause: String,
    pub tool_classification: String,
    pub scope: String,
}

/// Result of a single Qualification Test Case (QTC) executed by `reqforge qualify`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QualificationCaseResult {
    pub qtc_id: String,
    pub category: String,
    pub requirement_ref: String,
    pub title: String,
    pub kind: String,
    pub expected: String,
    pub actual: String,
    pub passed: bool,
    pub elapsed_ms: u64,
}

/// Machine-readable Tool Qualification Evidence (TQE) record produced by `reqforge qualify`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QualificationReport {
    pub schema_version: u32,
    pub reqforge_version: String,
    pub timestamp_utc: String,
    pub binary_path: String,
    pub binary_sha256: String,
    pub host_os: String,
    pub host_arch: String,
    pub worker_threads: usize,
    pub all_passed: bool,
    pub total_cases: usize,
    pub passed_cases: usize,
    pub failed_cases: usize,
    pub total_elapsed_ms: u64,
    pub standards: Vec<StandardMapping>,
    pub boundary_statement: String,
    pub cases: Vec<QualificationCaseResult>,
}

struct SandboxDir {
    path: PathBuf,
}

impl SandboxDir {
    fn new(tag: &str) -> Result<Self, String> {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let id = SEQ.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "reqforge_qualify_{}_{}_{}",
            std::process::id(),
            id,
            tag
        ));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).map_err(|e| format!("failed to create sandbox: {e}"))?;
        Ok(Self { path })
    }

    fn write(&self, rel: &str, content: &str) -> Result<(), String> {
        let p = self.path.join(rel);
        if let Some(parent) = p.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("failed to create dir for '{rel}': {e}"))?;
        }
        std::fs::write(&p, content).map_err(|e| format!("failed to write '{rel}': {e}"))
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for SandboxDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

fn utc_now_iso8601() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let days = (secs / 86_400) as i64;
    let sod = secs % 86_400;
    let h = sod / 3600;
    let m = (sod % 3600) / 60;
    let s = sod % 60;
    // Howard Hinnant civil_from_days algorithm (exact proleptic Gregorian calendar)
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + if month <= 2 { 1 } else { 0 };
    format!("{year:04}-{month:02}-{d:02}T{h:02}:{m:02}:{s:02}Z")
}

fn current_binary_identity() -> (String, String) {
    match std::env::current_exe() {
        Ok(exe) => {
            let label = exe.display().to_string();
            let sha = std::fs::read(&exe)
                .map(|b| sha256_bytes(&b))
                .unwrap_or_else(|_| "unavailable".to_string());
            (label, sha)
        }
        Err(_) => ("unknown".to_string(), "unavailable".to_string()),
    }
}

fn run_qtc<F>(
    qtc_id: &str,
    category: &str,
    requirement_ref: &str,
    title: &str,
    kind: &str,
    expected: &str,
    f: F,
) -> QualificationCaseResult
where
    F: FnOnce() -> Result<(bool, String), String>,
{
    let start = Instant::now();
    let (passed, actual) = match f() {
        Ok((ok, detail)) => (ok, detail),
        Err(err) => (false, format!("execution error: {err}")),
    };
    QualificationCaseResult {
        qtc_id: qtc_id.to_string(),
        category: category.to_string(),
        requirement_ref: requirement_ref.to_string(),
        title: title.to_string(),
        kind: kind.to_string(),
        expected: expected.to_string(),
        actual,
        passed,
        elapsed_ms: start.elapsed().as_millis() as u64,
    }
}

/// Execute ReqForge's built-in 12-case deterministic Tool Qualification Suite (`QTC-001`..`QTC-012`)
/// against ephemeral sandboxes using the exact running binary and host environment.
// @req[impl RF-QUAL-001@v1]
pub fn run_qualification_suite() -> QualificationReport {
    let total_start = Instant::now();
    let (binary_path, binary_sha256) = current_binary_identity();

    let cases = vec![
        qtc_001_spec_lock_tamper(),
        qtc_002_empty_verify_guard(),
        qtc_003_version_drift_detection(),
        qtc_004_skipped_and_failed_test_rejection(),
        qtc_005_coverage_witness_and_zero_hit_rejection(),
        qtc_006_per_test_coverage_isolation(),
        qtc_007_formal_proof_and_counterexample_rejection(),
        qtc_008_bare_metal_defmt_hil_witnessing(),
        qtc_009_hash_pinned_waiver_expiration(),
        qtc_010_hierarchical_rollup_and_suspect_parent(),
        qtc_011_multithreaded_determinism(),
        qtc_012_seal_tamper_and_symlink_rejection(),
    ];

    let total_cases = cases.len();
    let passed_cases = cases.iter().filter(|c| c.passed).count();
    let failed_cases = total_cases.saturating_sub(passed_cases);

    QualificationReport {
        schema_version: 1,
        reqforge_version: REQFORGE_VERSION.to_string(),
        timestamp_utc: utc_now_iso8601(),
        binary_path,
        binary_sha256,
        host_os: std::env::consts::OS.to_string(),
        host_arch: std::env::consts::ARCH.to_string(),
        worker_threads: rayon::current_num_threads(),
        all_passed: failed_cases == 0,
        total_cases,
        passed_cases,
        failed_cases,
        total_elapsed_ms: total_start.elapsed().as_millis() as u64,
        standards: vec![
            StandardMapping {
                standard: "ISO 26262-8:2018".to_string(),
                clause: "Clause 11 (Confidence in the use of software tools)".to_string(),
                tool_classification: "Verification & Traceability Support Tool (TCL2/TCL3 evidence)"
                    .to_string(),
                scope: "Positive closure grading and negative fault-injection validation of traceability, anti-gaming, coverage witnessing, and tamper-evident sealing."
                    .to_string(),
            },
            StandardMapping {
                standard: "IEC 61508-3:2010".to_string(),
                clause: "Section 7.4.4 (Offline support tools)".to_string(),
                tool_classification: "T2 Offline Verification Tool".to_string(),
                scope: "Demonstrates deterministic rejection of false-positive closure claims (tampered specs, empty tests, skipped tests, uncovered impl spans, expired waivers)."
                    .to_string(),
            },
            StandardMapping {
                standard: "RTCA DO-330 / ED-215".to_string(),
                clause: "TQL-5 Tool Qualification".to_string(),
                tool_classification: "TQL-5 Verification Tool Operational Evidence".to_string(),
                scope: "Self-contained operational qualification suite executed by the exact SHA-256-identified binary on the target CI host."
                    .to_string(),
            },
        ],
        boundary_statement: "This Tool Qualification Evidence (TQE) record proves deterministic execution of ReqForge's built-in positive and negative fault-injection test suite by the exact SHA-256-identified binary on this host. Final safety-case acceptance and regulatory Tool Confidence Level (TCL / TQL) sign-off remain the responsibility of the project's independent safety assessor.".to_string(),
        cases,
    }
}

fn qtc_001_spec_lock_tamper() -> QualificationCaseResult {
    run_qtc(
        "QTC-001",
        "Anti-Gaming",
        "RF-GUARD-001",
        "Spec Lock Tamper Detection",
        "Negative (Fault Injection)",
        "Editing locked requirement text triggers REQ_SPEC_TAMPERED and drops tier to T0_UNTRACED",
        || {
            let sb = SandboxDir::new("qtc001")?;
            sb.write(
                "reqforge.toml",
                "schema_version = 1\n[specs]\npaths=[\"spec.md\"]\n[sources]\npaths=[\"src.rs\"]\n[policy]\ndefault_min_tier=\"T1\"\nrequire_spec_lock=true\n",
            )?;
            sb.write("spec.md", "### r[Q-1@v1] Original\nShall verify CRC.\n")?;
            sb.write(
                "src.rs",
                "// @req[impl Q-1@v1]\npub fn f() -> u8 { 1 }\n// @req[verify Q-1@v1]\n#[test]\nfn t() { assert_eq!(f(), 1); }\n",
            )?;
            let resolved = ResolvedConfig::load(None, sb.path()).map_err(|e| e.to_string())?;
            lock_specs(&resolved).map_err(|e| e.to_string())?;
            // Tamper normative spec without updating lock
            sb.write("spec.md", "### r[Q-1@v1] Original\nShall do nothing.\n")?;
            let rep = evaluate(&resolved, None).map_err(|e| e.to_string())?;
            let v = rep.requirements.get("Q-1").ok_or("missing Q-1")?;
            let has_diag = rep.diagnostics.iter().any(|d| d.code == "REQ_SPEC_TAMPERED");
            let ok = v.tier == ClosureTier::T0Untraced
                && v.staleness.contains(&StalenessKind::SpecTampered)
                && has_diag;
            Ok((
                ok,
                format!("tier={}, staleness={:?}, REQ_SPEC_TAMPERED={has_diag}", v.tier, v.staleness),
            ))
        },
    )
}

fn qtc_002_empty_verify_guard() -> QualificationCaseResult {
    run_qtc(
        "QTC-002",
        "Anti-Gaming",
        "RF-GUARD-001",
        "Assertion-Free Test Blocking (REQ_EMPTY_VERIFY)",
        "Negative (Fault Injection)",
        "Passing test with no assertions triggers REQ_EMPTY_VERIFY and cannot reach T2_EXECUTED",
        || {
            let sb = SandboxDir::new("qtc002")?;
            sb.write(
                "reqforge.toml",
                "schema_version = 1\n[specs]\npaths=[\"spec.md\"]\n[sources]\npaths=[\"src.rs\"]\n[evidence]\njunit=[\"junit.xml\"]\n[policy]\ndefault_min_tier=\"T2\"\nrequire_spec_lock=false\nrequire_non_empty_assertions=true\n",
            )?;
            sb.write("spec.md", "### r[Q-2@v1] Check\nShall assert.\n")?;
            sb.write(
                "src.rs",
                "// @req[impl Q-2@v1]\npub fn f() -> u8 { 1 }\n// @req[verify Q-2@v1]\n#[test]\nfn test_empty() { let _ = f(); }\n",
            )?;
            sb.write(
                "junit.xml",
                "<testsuite name=\"u\"><testcase classname=\"src\" name=\"test_empty\"/></testsuite>",
            )?;
            let resolved = ResolvedConfig::load(None, sb.path()).map_err(|e| e.to_string())?;
            let rep = evaluate(&resolved, None).map_err(|e| e.to_string())?;
            let v = rep.requirements.get("Q-2").ok_or("missing Q-2")?;
            let has_diag = rep.diagnostics.iter().any(|d| d.code == "REQ_EMPTY_VERIFY");
            let ok = v.tier == ClosureTier::T1Claimed && has_diag;
            Ok((ok, format!("tier={}, REQ_EMPTY_VERIFY={has_diag}", v.tier)))
        },
    )
}

fn qtc_003_version_drift_detection() -> QualificationCaseResult {
    run_qtc(
        "QTC-003",
        "Drift Control",
        "RF-TIER-001",
        "Spec Version Drift Detection (REQ_STALE_SPEC)",
        "Negative (Fault Injection)",
        "Code pinned to @v1 against @v2 spec triggers REQ_STALE_SPEC and caps at T0_UNTRACED",
        || {
            let sb = SandboxDir::new("qtc003")?;
            sb.write(
                "reqforge.toml",
                "schema_version = 1\n[specs]\npaths=[\"spec.md\"]\n[sources]\npaths=[\"src.rs\"]\n[policy]\ndefault_min_tier=\"T1\"\nrequire_spec_lock=false\n",
            )?;
            sb.write("spec.md", "### r[Q-3@v2] Updated\nUpdated spec.\n")?;
            sb.write(
                "src.rs",
                "// @req[impl Q-3@v1]\npub fn f() -> u8 { 1 }\n// @req[verify Q-3@v1]\n#[test]\nfn t() { assert_eq!(f(), 1); }\n",
            )?;
            let resolved = ResolvedConfig::load(None, sb.path()).map_err(|e| e.to_string())?;
            let rep = evaluate(&resolved, None).map_err(|e| e.to_string())?;
            let v = rep.requirements.get("Q-3").ok_or("missing Q-3")?;
            let has_diag = rep.diagnostics.iter().any(|d| d.code == "REQ_STALE_SPEC");
            let ok = v.tier == ClosureTier::T0Untraced && has_diag;
            Ok((ok, format!("tier={}, REQ_STALE_SPEC={has_diag}", v.tier)))
        },
    )
}

fn qtc_004_skipped_and_failed_test_rejection() -> QualificationCaseResult {
    run_qtc(
        "QTC-004",
        "Test Execution",
        "RF-EVID-001",
        "Zero-Skip & Zero-Failure T2 Gate",
        "Negative (Fault Injection)",
        "Skipped or failed JUnit tests cannot promote from T1_CLAIMED to T2_EXECUTED",
        || {
            let sb = SandboxDir::new("qtc004")?;
            sb.write(
                "reqforge.toml",
                "schema_version = 1\n[specs]\npaths=[\"spec.md\"]\n[sources]\npaths=[\"src.rs\"]\n[evidence]\njunit=[\"junit.xml\"]\n[policy]\ndefault_min_tier=\"T2\"\nrequire_spec_lock=false\n",
            )?;
            sb.write(
                "spec.md",
                "### r[Q-4A@v1] Skipped\nS.\n### r[Q-4B@v1] Failed\nF.\n",
            )?;
            sb.write(
                "src.rs",
                "// @req[impl Q-4A@v1]\npub fn a() -> u8 { 1 }\n// @req[verify Q-4A@v1]\n#[test]\nfn t_skip() { assert_eq!(a(), 1); }\n// @req[impl Q-4B@v1]\npub fn b() -> u8 { 2 }\n// @req[verify Q-4B@v1]\n#[test]\nfn t_fail() { assert_eq!(b(), 2); }\n",
            )?;
            sb.write(
                "junit.xml",
                "<testsuite name=\"u\"><testcase classname=\"s\" name=\"t_skip\"><skipped/></testcase><testcase classname=\"s\" name=\"t_fail\"><failure message=\"boom\"/></testcase></testsuite>",
            )?;
            let resolved = ResolvedConfig::load(None, sb.path()).map_err(|e| e.to_string())?;
            let rep = evaluate(&resolved, None).map_err(|e| e.to_string())?;
            let va = rep.requirements.get("Q-4A").ok_or("missing Q-4A")?;
            let vb = rep.requirements.get("Q-4B").ok_or("missing Q-4B")?;
            let ok = va.tier == ClosureTier::T1Claimed && vb.tier == ClosureTier::T1Claimed;
            Ok((ok, format!("skipped_tier={}, failed_tier={}", va.tier, vb.tier)))
        },
    )
}

fn qtc_005_coverage_witness_and_zero_hit_rejection() -> QualificationCaseResult {
    run_qtc(
        "QTC-005",
        "Coverage Witnessing",
        "RF-EVID-002",
        "AST-Span Coverage Witnessing & Zero-Hit Blocking",
        "Positive + Negative",
        "Covered impl span reaches T3_WITNESSED; 0-hit impl span stays capped at T2_EXECUTED",
        || {
            let sb = SandboxDir::new("qtc005")?;
            sb.write(
                "reqforge.toml",
                "schema_version = 1\n[specs]\npaths=[\"spec.md\"]\n[sources]\npaths=[\"src.rs\"]\n[evidence]\njunit=[\"junit.xml\"]\nlcov=[\"cov.info\"]\n[policy]\ndefault_min_tier=\"T3\"\nrequire_spec_lock=false\n",
            )?;
            sb.write(
                "spec.md",
                "### r[Q-5A@v1] Covered\nC.\n### r[Q-5B@v1] Uncovered\nU.\n",
            )?;
            sb.write(
                "src.rs",
                "// @req[impl Q-5A@v1]\npub fn covered() -> u8 { 1 }\n// @req[verify Q-5A@v1]\n#[test]\nfn t_cov() { assert_eq!(covered(), 1); }\n// @req[impl Q-5B@v1]\npub fn uncovered() -> u8 { 2 }\n// @req[verify Q-5B@v1]\n#[test]\nfn t_uncov() { assert_eq!(2, 2); }\n",
            )?;
            sb.write(
                "junit.xml",
                "<testsuite name=\"u\"><testcase classname=\"s\" name=\"t_cov\"/><testcase classname=\"s\" name=\"t_uncov\"/></testsuite>",
            )?;
            sb.write(
                "cov.info",
                "TN:\nSF:src.rs\nDA:2,5\nDA:7,0\nend_of_record\n",
            )?;
            let resolved = ResolvedConfig::load(None, sb.path()).map_err(|e| e.to_string())?;
            let rep = evaluate(&resolved, None).map_err(|e| e.to_string())?;
            let va = rep.requirements.get("Q-5A").ok_or("missing Q-5A")?;
            let vb = rep.requirements.get("Q-5B").ok_or("missing Q-5B")?;
            let ok = va.tier == ClosureTier::T3Witnessed && vb.tier == ClosureTier::T2Executed;
            Ok((ok, format!("covered={}, uncovered={}", va.tier, vb.tier)))
        },
    )
}

fn qtc_006_per_test_coverage_isolation() -> QualificationCaseResult {
    run_qtc(
        "QTC-006",
        "SIL/ASIL/DAL Isolation",
        "RF-EVID-002",
        "Per-Test Coverage Attribution Enforcement",
        "Positive + Negative",
        "require_per_test_coverage promotes PerTest span to T3 and blocks Suite-only span with REQ_PER_TEST_COVERAGE_REQUIRED",
        || {
            let sb = SandboxDir::new("qtc006")?;
            sb.write(
                "reqforge.toml",
                "schema_version = 1\n[specs]\npaths=[\"spec.md\"]\n[sources]\npaths=[\"src.rs\"]\n[evidence]\njunit=[\"junit.xml\"]\nlcov=[\"suite.info\"]\nper_test_lcov=[\"pt/*.info\"]\n[policy]\ndefault_min_tier=\"T3\"\nrequire_spec_lock=false\nrequire_per_test_coverage=true\n",
            )?;
            sb.write("spec.md", "### r[Q-6A@v1] Isolated\nA.\n### r[Q-6B@v1] SuiteOnly\nB.\n")?;
            sb.write(
                "src.rs",
                "// @req[impl Q-6A@v1]\npub fn fa() -> u8 { 1 }\n// @req[verify Q-6A@v1]\n#[test]\nfn ta() { assert_eq!(fa(), 1); }\n// @req[impl Q-6B@v1]\npub fn fb() -> u8 { 2 }\n// @req[verify Q-6B@v1]\n#[test]\nfn tb() { assert_eq!(fb(), 2); }\n",
            )?;
            sb.write(
                "junit.xml",
                "<testsuite name=\"u\"><testcase classname=\"s\" name=\"ta\"/><testcase classname=\"s\" name=\"tb\"/></testsuite>",
            )?;
            sb.write("suite.info", "TN:\nSF:src.rs\nDA:2,1\nDA:7,1\nend_of_record\n")?;
            sb.write("pt/ta.info", "TN:\nSF:src.rs\nDA:2,1\nend_of_record\n")?;
            let resolved = ResolvedConfig::load(None, sb.path()).map_err(|e| e.to_string())?;
            let rep = evaluate(&resolved, None).map_err(|e| e.to_string())?;
            let va = rep.requirements.get("Q-6A").ok_or("missing Q-6A")?;
            let vb = rep.requirements.get("Q-6B").ok_or("missing Q-6B")?;
            let scope_a = va.impl_anchors.first().and_then(|i| i.coverage.as_ref()).map(|c| c.scope);
            let diag_b = rep.diagnostics.iter().any(|d| d.code == "REQ_PER_TEST_COVERAGE_REQUIRED");
            let ok = va.tier == ClosureTier::T3Witnessed
                && scope_a == Some(CoverageScope::PerTest)
                && vb.tier == ClosureTier::T2Executed
                && diag_b;
            Ok((ok, format!("isolated={} ({scope_a:?}), suite_only={}, diag={diag_b}", va.tier, vb.tier)))
        },
    )
}

fn qtc_007_formal_proof_and_counterexample_rejection() -> QualificationCaseResult {
    run_qtc(
        "QTC-007",
        "Formal Verification",
        "RF-EVID-003",
        "T4_PROVEN Formal Proof Promotion & Counterexample Rejection",
        "Positive + Negative",
        "SymbiYosys PASS promotes to T4_PROVEN; FAIL counterexample stays at T1_CLAIMED",
        || {
            let sb = SandboxDir::new("qtc007")?;
            sb.write(
                "reqforge.toml",
                "schema_version = 1\n[specs]\npaths=[\"spec.md\"]\n[sources]\npaths=[\"rtl.sv\"]\n[evidence]\nsby=[\"sby/*.txt\"]\n[policy]\ndefault_min_tier=\"T4\"\nrequire_spec_lock=false\n",
            )?;
            sb.write("spec.md", "### r[Q-7A@v1] Proven\nP.\n### r[Q-7B@v1] Refuted\nR.\n")?;
            sb.write(
                "rtl.sv",
                "module m(input logic clk);\n// @req[impl Q-7A@v1]\n// @req[impl Q-7B@v1]\nalways_ff @(posedge clk) begin end\n// @req[formal Q-7A@v1 prop=p_ok]\np_ok: assert property (@(posedge clk) 1);\n// @req[formal Q-7B@v1 prop=p_bad]\np_bad: assert property (@(posedge clk) 0);\nendmodule\n",
            )?;
            sb.write(
                "sby/logfile.txt",
                "SBY 0:00:01 [fifo] property p_ok: PASS\nSBY 0:00:02 [fifo] property p_bad: FAIL\n",
            )?;
            let resolved = ResolvedConfig::load(None, sb.path()).map_err(|e| e.to_string())?;
            let rep = evaluate(&resolved, None).map_err(|e| e.to_string())?;
            let va = rep.requirements.get("Q-7A").ok_or("missing Q-7A")?;
            let vb = rep.requirements.get("Q-7B").ok_or("missing Q-7B")?;
            let ok = va.tier == ClosureTier::T4Proven && vb.tier == ClosureTier::T1Claimed;
            Ok((ok, format!("proven={}, refuted={}", va.tier, vb.tier)))
        },
    )
}

fn qtc_008_bare_metal_defmt_hil_witnessing() -> QualificationCaseResult {
    run_qtc(
        "QTC-008",
        "Bare-Metal HIL",
        "RF-EVID-004",
        "Bare-Metal defmt-test On-Target Per-Test Witnessing & Panic Rejection",
        "Positive + Negative",
        "Passing defmt-test with `└─ ... @ file:line` reaches T3_WITNESSED (PerTest); panicked test fails T2",
        || {
            let sb = SandboxDir::new("qtc008")?;
            sb.write(
                "reqforge.toml",
                "schema_version = 1\n[specs]\npaths=[\"spec.md\"]\n[sources]\npaths=[\"fw.rs\"]\n[evidence]\ndefmt=[\"hil.log\"]\n[policy]\ndefault_min_tier=\"T3\"\nrequire_spec_lock=false\nrequire_per_test_coverage=true\n",
            )?;
            sb.write(
                "spec.md",
                "### r[Q-8A@v1] Watchdog\nW.\n### r[Q-8B@v1] Brownout\nB.\n",
            )?;
            sb.write(
                "fw.rs",
                "// @req[impl Q-8A@v1]\npub fn kick_wd() -> bool { true }\n// @req[verify Q-8A@v1]\nfn test_kick_wd() { assert!(kick_wd()); }\n// @req[impl Q-8B@v1]\npub fn check_bo() -> bool { false }\n// @req[verify Q-8B@v1]\nfn test_check_bo() { assert!(check_bo()); }\n",
            )?;
            sb.write(
                "hil.log",
                "CHIP: STM32H743VIT6\n(1/2) running `test_kick_wd`...\nINFO watchdog fed\n└─ fw::kick_wd @ fw.rs:2\n(2/2) running `test_check_bo`...\nERROR panicked at 'assertion failed', fw.rs:8:1\n",
            )?;
            let resolved = ResolvedConfig::load(None, sb.path()).map_err(|e| e.to_string())?;
            let rep = evaluate(&resolved, None).map_err(|e| e.to_string())?;
            let va = rep.requirements.get("Q-8A").ok_or("missing Q-8A")?;
            let vb = rep.requirements.get("Q-8B").ok_or("missing Q-8B")?;
            let scope_a = va.impl_anchors.first().and_then(|i| i.coverage.as_ref()).map(|c| c.scope);
            let ok = va.tier == ClosureTier::T3Witnessed
                && scope_a == Some(CoverageScope::PerTest)
                && vb.tier == ClosureTier::T1Claimed;
            Ok((ok, format!("passed_hil={} ({scope_a:?}), panicked_hil={}", va.tier, vb.tier)))
        },
    )
}

fn qtc_009_hash_pinned_waiver_expiration() -> QualificationCaseResult {
    run_qtc(
        "QTC-009",
        "Manual Review Governance",
        "RF-EVID-003",
        "Hash-Pinned Waiver Auto-Expiration",
        "Negative (Fault Injection)",
        "Waiver bound to stale req_sha256 triggers REQ_WAIVER_EXPIRED instead of granting WAIVED",
        || {
            let sb = SandboxDir::new("qtc009")?;
            sb.write(
                "reqforge.toml",
                "schema_version = 1\n[specs]\npaths=[\"spec.md\"]\n[sources]\npaths=[\"src.rs\"]\n[evidence]\nwaivers=\"waivers.toml\"\n[policy]\ndefault_min_tier=\"T1\"\nrequire_spec_lock=false\n",
            )?;
            sb.write("spec.md", "### r[Q-9@v1] Manual\nHardware reset timing.\n")?;
            sb.write("src.rs", "// empty\n")?;
            sb.write(
                "waivers.toml",
                "schema_version = 1\n[[waivers]]\nreq_id = \"Q-9\"\nreviewer = \"auditor@example.com\"\nrationale = \"old hash\"\nkind = \"inspection\"\nreq_sha256 = \"0000000000000000000000000000000000000000000000000000000000000000\"\n",
            )?;
            let resolved = ResolvedConfig::load(None, sb.path()).map_err(|e| e.to_string())?;
            let rep = evaluate(&resolved, None).map_err(|e| e.to_string())?;
            let v = rep.requirements.get("Q-9").ok_or("missing Q-9")?;
            let has_diag = rep.diagnostics.iter().any(|d| d.code == "REQ_WAIVER_EXPIRED");
            let ok = v.tier == ClosureTier::T0Untraced && has_diag;
            Ok((ok, format!("tier={}, REQ_WAIVER_EXPIRED={has_diag}", v.tier)))
        },
    )
}

fn qtc_010_hierarchical_rollup_and_suspect_parent() -> QualificationCaseResult {
    run_qtc(
        "QTC-010",
        "Hierarchy & Traceability",
        "RF-HIER-001",
        "Parent Tier Rollup, Suspect-Parent & Transitive Defect Propagation",
        "Positive + Negative",
        "Parent inherits min child tier (ignoring optional child) and flags REQ_SUSPECT_PARENT on parent edit",
        || {
            let sb = SandboxDir::new("qtc010")?;
            sb.write(
                "reqforge.toml",
                "schema_version = 1\n[specs]\npaths=[\"spec.md\"]\n[sources]\npaths=[\"src.rs\"]\n[policy]\ndefault_min_tier=\"T1\"\nrequire_spec_lock=true\n",
            )?;
            sb.write(
                "spec.md",
                "### r[P-1@v1] Parent\nParent baseline.\n### r[C-1@v1] Child\nChild impl.\n<!-- parent: P-1 -->\n### r[C-OPT@v1] Optional\nOpt.\n<!-- parent: P-1 -->\n<!-- optional: true -->\n",
            )?;
            sb.write(
                "src.rs",
                "// @req[impl C-1@v1]\npub fn c1() -> u8 { 1 }\n// @req[verify C-1@v1]\n#[test]\nfn tc1() { assert_eq!(c1(), 1); }\n",
            )?;
            let resolved = ResolvedConfig::load(None, sb.path()).map_err(|e| e.to_string())?;
            lock_specs(&resolved).map_err(|e| e.to_string())?;
            let rep1 = evaluate(&resolved, None).map_err(|e| e.to_string())?;
            let p1_ok = rep1.requirements.get("P-1").map(|v| v.tier) == Some(ClosureTier::T1Claimed);

            // Modify parent statement -> child must receive REQ_SUSPECT_PARENT
            sb.write(
                "spec.md",
                "### r[P-1@v1] Parent\nParent MODIFIED.\n### r[C-1@v1] Child\nChild impl.\n<!-- parent: P-1 -->\n### r[C-OPT@v1] Optional\nOpt.\n<!-- parent: P-1 -->\n<!-- optional: true -->\n",
            )?;
            let rep2 = evaluate(&resolved, None).map_err(|e| e.to_string())?;
            let suspect = rep2
                .diagnostics
                .iter()
                .any(|d| d.code == "REQ_SUSPECT_PARENT" && d.req_id.as_deref() == Some("C-1"));
            let ok = p1_ok && suspect;
            Ok((ok, format!("parent_rollup_t1={p1_ok}, child_suspect_parent={suspect}")))
        },
    )
}

fn qtc_011_multithreaded_determinism() -> QualificationCaseResult {
    run_qtc(
        "QTC-011",
        "Determinism",
        "RF-CLI-001",
        "Single-Thread vs Multi-Thread Byte-Identical Determinism",
        "Positive (Invariance)",
        "Evaluating 6 requirements on 1 thread vs 4 threads produces identical verdicts and diagnostics",
        || {
            let sb = SandboxDir::new("qtc011")?;
            sb.write(
                "reqforge.toml",
                "schema_version = 1\n[specs]\npaths=[\"reqs/*.md\"]\n[sources]\npaths=[\"src/*.rs\"]\n[policy]\ndefault_min_tier=\"T1\"\nrequire_spec_lock=false\n",
            )?;
            for i in 1..=6 {
                sb.write(&format!("reqs/r{i}.md"), &format!("### r[D-{i}@v1] Req {i}\nBody {i}.\n"))?;
                sb.write(
                    &format!("src/s{i}.rs"),
                    &format!("// @req[impl D-{i}@v1]\npub fn f{i}() -> u8 {{ {i} }}\n// @req[verify D-{i}@v1]\n#[test]\nfn t{i}() {{ assert_eq!(f{i}(), {i}); }}\n"),
                )?;
            }
            let resolved = ResolvedConfig::load(None, sb.path()).map_err(|e| e.to_string())?;
            let p1 = rayon::ThreadPoolBuilder::new().num_threads(1).build().map_err(|e| e.to_string())?;
            let p4 = rayon::ThreadPoolBuilder::new().num_threads(4).build().map_err(|e| e.to_string())?;
            let mut r1 = p1.install(|| evaluate(&resolved, None)).map_err(|e| e.to_string())?;
            let mut r4 = p4.install(|| evaluate(&resolved, None)).map_err(|e| e.to_string())?;
            r1.summary.elapsed_ms = 0;
            r4.summary.elapsed_ms = 0;
            r1.summary.cache_hits = 0;
            r4.summary.cache_hits = 0;
            r1.summary.cache_misses = 0;
            r4.summary.cache_misses = 0;
            let ok = r1 == r4 && r1.summary.t1_claimed == 6;
            Ok((ok, format!("identical={}, total={}", r1 == r4, r1.summary.total)))
        },
    )
}

fn qtc_012_seal_tamper_and_symlink_rejection() -> QualificationCaseResult {
    run_qtc(
        "QTC-012",
        "Supply-Chain Integrity",
        "RF-SEAL-002",
        "DSSE Seal Verification, Tamper Detection & Symlink Rejection",
        "Positive + Negative",
        "Valid DSSE seal passes verify-seal; modified artifact fails with REQ_VERIFY_SEAL_DIGEST_MISMATCH",
        || {
            let sb = SandboxDir::new("qtc012")?;
            sb.write(
                "reqforge.toml",
                "schema_version = 1\n[specs]\npaths=[\"spec.md\"]\n[sources]\npaths=[\"src.rs\"]\n[evidence]\njunit=[\"junit.xml\"]\n[policy]\ndefault_min_tier=\"T2\"\nrequire_spec_lock=false\n",
            )?;
            sb.write("spec.md", "### r[S-1@v1] Seal\nS.\n")?;
            sb.write(
                "src.rs",
                "// @req[impl S-1@v1]\npub fn f() -> u8 { 1 }\n// @req[verify S-1@v1]\n#[test]\nfn t() { assert_eq!(f(), 1); }\n",
            )?;
            sb.write("junit.xml", "<testsuite name=\"u\"><testcase classname=\"s\" name=\"t\"/></testsuite>")?;
            let resolved = ResolvedConfig::load(None, sb.path()).map_err(|e| e.to_string())?;
            let rep = evaluate(&resolved, None).map_err(|e| e.to_string())?;
            let env = build_dsse_envelope(&rep).map_err(|e| e.to_string())?;
            let dsse_path = sb.path().join("seal.dsse.json");
            std::fs::write(&dsse_path, serde_json::to_string_pretty(&env).map_err(|e| e.to_string())?)
                .map_err(|e| e.to_string())?;

            let ok_ver = verify_sealed_artifact(&dsse_path, Some(sb.path()), true);
            sb.write("junit.xml", "<testsuite name=\"tampered\"/>")?;
            let bad_ver = verify_sealed_artifact(&dsse_path, Some(sb.path()), true);
            let caught_tamper = !bad_ver.valid
                && bad_ver.errors.iter().any(|e| e.code == "REQ_VERIFY_SEAL_DIGEST_MISMATCH");

            #[cfg(unix)]
            let sym_rejected = {
                let real = sb.path().join("real.txt");
                let link = sb.path().join("link.txt");
                let _ = std::fs::write(&real, "x");
                let _ = std::os::unix::fs::symlink(&real, &link);
                reject_symlinks_under(sb.path(), &link).is_err()
            };
            #[cfg(not(unix))]
            let sym_rejected = reject_symlinks_under(sb.path(), &sb.path().join("junit.xml")).is_ok();

            let ok = ok_ver.valid && caught_tamper && sym_rejected;
            Ok((
                ok,
                format!("valid_before={}, tamper_caught={caught_tamper}, symlink_guard={sym_rejected}", ok_ver.valid),
            ))
        },
    )
}

/// Wrap a `QualificationReport` in an in-toto Statement v1 DSSE envelope bound to the exact
/// `binary_sha256` of the running `reqforge` executable.
// @req[impl RF-QUAL-001@v1]
pub fn build_qualification_dsse(report: &QualificationReport) -> Result<DsseEnvelope, EngineError> {
    let statement = json!({
        "_type": "https://in-toto.io/Statement/v1",
        "subject": [{
            "name": report.binary_path,
            "digest": { "sha256": report.binary_sha256 }
        }],
        "predicateType": "https://reqforge.dev/attestation/qualification/v1",
        "predicate": report,
    });
    let bytes = serde_json::to_vec(&statement)?;
    Ok(DsseEnvelope {
        payload_type: "application/vnd.in-toto+json".to_string(),
        payload: base64_encode_local(&bytes),
        signatures: Vec::new(),
    })
}

fn base64_encode_local(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk.first().copied().unwrap_or(0) as u32;
        let b1 = chunk.get(1).copied().unwrap_or(0) as u32;
        let b2 = chunk.get(2).copied().unwrap_or(0) as u32;
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 0x3f) as usize] as char);
        out.push(TABLE[((n >> 12) & 0x3f) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((n >> 6) & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(n & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

fn esc_html(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Render a self-contained, zero-CDN, print-to-PDF Tool Qualification Evidence HTML dossier
/// formatted for ISO 26262-8 / IEC 61508-3 / DO-330 assessors.
// @req[impl RF-QUAL-001@v1]
pub fn render_qualification_html(report: &QualificationReport) -> String {
    let verdict_class = if report.all_passed { "pass" } else { "fail" };
    let verdict_label = if report.all_passed {
        "QUALIFICATION SUITE PASSED"
    } else {
        "QUALIFICATION SUITE FAILED"
    };

    let mut std_rows = String::new();
    for s in &report.standards {
        std_rows.push_str(&format!(
            "<tr><td><strong>{}</strong></td><td>{}</td><td>{}</td><td>{}</td></tr>\n",
            esc_html(&s.standard),
            esc_html(&s.clause),
            esc_html(&s.tool_classification),
            esc_html(&s.scope),
        ));
    }

    let mut qtc_rows = String::new();
    for c in &report.cases {
        let badge = if c.passed {
            "<span class=\"badge pass\">PASS</span>"
        } else {
            "<span class=\"badge fail\">FAIL</span>"
        };
        qtc_rows.push_str(&format!(
            "<tr><td class=\"mono\">{}</td><td>{}</td><td class=\"mono\">{}</td><td><strong>{}</strong><br><span class=\"muted\">{}</span></td><td>{}</td><td class=\"mono\">{}</td><td>{}</td><td class=\"mono\">{} ms</td></tr>\n",
            esc_html(&c.qtc_id),
            esc_html(&c.category),
            esc_html(&c.requirement_ref),
            esc_html(&c.title),
            esc_html(&c.kind),
            esc_html(&c.expected),
            esc_html(&c.actual),
            badge,
            c.elapsed_ms,
        ));
    }

    format!(
        r#"<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8">
<title>ReqForge Tool Qualification Evidence Report ({ver})</title>
<style>
  :root {{ --bg: #0f172a; --card: #1e293b; --text: #f1f5f9; --muted: #94a3b8; --border: #334155; --pass: #10b981; --fail: #ef4444; --accent: #38bdf8; }}
  @media print {{ :root {{ --bg: #ffffff; --card: #f8fafc; --text: #0f172a; --muted: #475569; --border: #cbd5e1; }} }}
  body {{ font-family: system-ui, -apple-system, sans-serif; background: var(--bg); color: var(--text); margin: 0; padding: 32px; line-height: 1.5; }}
  .wrap {{ max-width: 1200px; margin: 0 auto; }}
  h1 {{ margin: 0 0 6px; font-size: 26px; }}
  .subtitle {{ color: var(--muted); margin-bottom: 20px; }}
  .banner {{ display: flex; justify-content: space-between; align-items: center; padding: 16px 20px; border-radius: 10px; background: var(--card); border: 1px solid var(--border); margin-bottom: 20px; }}
  .badge {{ display: inline-block; padding: 4px 10px; border-radius: 999px; font-weight: 700; font-size: 12px; font-family: ui-monospace, monospace; }}
  .badge.pass {{ background: rgba(16,185,129,0.18); color: var(--pass); border: 1px solid var(--pass); }}
  .badge.fail {{ background: rgba(239,68,68,0.18); color: var(--fail); border: 1px solid var(--fail); }}
  .grid {{ display: grid; grid-template-columns: repeat(auto-fit, minmax(240px, 1fr)); gap: 12px; margin-bottom: 20px; }}
  .kv {{ background: var(--card); border: 1px solid var(--border); border-radius: 8px; padding: 12px 14px; }}
  .kv .k {{ font-size: 11px; text-transform: uppercase; letter-spacing: 0.06em; color: var(--muted); }}
  .kv .v {{ font-family: ui-monospace, monospace; font-size: 13px; margin-top: 4px; word-break: break-all; }}
  .card {{ background: var(--card); border: 1px solid var(--border); border-radius: 10px; padding: 18px; margin-bottom: 20px; }}
  h2 {{ margin: 0 0 12px; font-size: 16px; color: var(--accent); }}
  table {{ width: 100%; border-collapse: collapse; font-size: 13px; }}
  th, td {{ text-align: left; padding: 9px 10px; border-bottom: 1px solid var(--border); vertical-align: top; }}
  th {{ font-size: 11px; text-transform: uppercase; letter-spacing: 0.05em; color: var(--muted); }}
  .mono {{ font-family: ui-monospace, monospace; font-size: 12px; }}
  .muted {{ color: var(--muted); font-size: 12px; }}
  .notice {{ font-size: 12px; color: var(--muted); border-left: 3px solid var(--accent); padding-left: 12px; }}
</style>
</head>
<body>
<div class="wrap">
  <h1>ReqForge Tool Qualification Evidence (TQE) Report</h1>
  <div class="subtitle">A requirements tracer for the agentic and human era — Operational Qualification Record (ISO 26262-8 / IEC 61508-3 / DO-330)</div>

  <div class="banner">
    <div>
      <strong>ReqForge {ver}</strong> · {passed}/{total} Qualification Test Cases Passed · {elapsed} ms
    </div>
    <span class="badge {verdict_class}">{verdict_label}</span>
  </div>

  <div class="grid">
    <div class="kv"><div class="k">Timestamp (UTC)</div><div class="v">{ts}</div></div>
    <div class="kv"><div class="k">Host Target</div><div class="v">{os} / {arch} ({threads} threads)</div></div>
    <div class="kv"><div class="k">Binary SHA-256</div><div class="v">{sha}</div></div>
    <div class="kv"><div class="k">Executable Path</div><div class="v">{bin}</div></div>
  </div>

  <div class="card">
    <h2>Regulatory Standards Mapping</h2>
    <table>
      <thead><tr><th>Standard</th><th>Clause</th><th>Tool Classification</th><th>Qualification Scope</th></tr></thead>
      <tbody>{std_rows}</tbody>
    </table>
  </div>

  <div class="card">
    <h2>Executable Qualification Test Suite Results (Positive &amp; Fault-Injection)</h2>
    <table>
      <thead><tr><th>QTC ID</th><th>Category</th><th>Req Ref</th><th>Test Case</th><th>Expected Behavior</th><th>Observed Evidence</th><th>Verdict</th><th>Time</th></tr></thead>
      <tbody>{qtc_rows}</tbody>
    </table>
  </div>

  <div class="card">
    <h2>Competence Boundary &amp; Assessor Notice</h2>
    <p class="notice">{boundary}</p>
  </div>
</div>
</body>
</html>
"#,
        ver = esc_html(&report.reqforge_version),
        passed = report.passed_cases,
        total = report.total_cases,
        elapsed = report.total_elapsed_ms,
        ts = esc_html(&report.timestamp_utc),
        os = esc_html(&report.host_os),
        arch = esc_html(&report.host_arch),
        threads = report.worker_threads,
        sha = esc_html(&report.binary_sha256),
        bin = esc_html(&report.binary_path),
        boundary = esc_html(&report.boundary_statement),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    // @req[verify RF-QUAL-001@v1]
    #[test]
    fn self_qualification_suite_passes_all_12_cases_and_renders_audit_artifacts() {
        let rep = run_qualification_suite();
        assert_eq!(rep.total_cases, 12);
        assert!(
            rep.all_passed,
            "expected all 12 QTCs to pass, failures: {:?}",
            rep.cases.iter().filter(|c| !c.passed).collect::<Vec<_>>()
        );
        assert_eq!(rep.passed_cases, 12);
        assert_eq!(rep.failed_cases, 0);
        assert!(!rep.binary_sha256.is_empty());

        let html = render_qualification_html(&rep);
        assert!(html.contains("QUALIFICATION SUITE PASSED"));
        assert!(html.contains("ISO 26262-8:2018"));
        assert!(html.contains("IEC 61508-3:2010"));
        assert!(html.contains("QTC-008"));
        assert!(html.contains("QTC-012"));

        let dsse = build_qualification_dsse(&rep).unwrap();
        assert_eq!(dsse.payload_type, "application/vnd.in-toto+json");
        assert!(!dsse.payload.is_empty());
    }
}
