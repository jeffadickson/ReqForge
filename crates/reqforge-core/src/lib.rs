pub mod railway;
pub use railway::{ErrorBag, ErrorCategory, Railway, TypedError, sort_typed_errors};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fmt;

/// Exit codes aligned with DocForge conventions.
pub mod exit_code {
    pub const SUCCESS: i32 = 0;
    pub const CONTENT_FAILURE: i32 = 1;
    pub const OPERATIONAL_FAILURE: i32 = 2;
}

/// Normalize CRLF/CR to LF and compute lowercase hex SHA-256.
pub fn sha256_lf_str(text: &str) -> String {
    let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
    sha256_bytes(normalized.as_bytes())
}

/// Compute lowercase hex SHA-256 of raw bytes.
pub fn sha256_bytes(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    let digest = hasher.finalize();
    hex_lower(&digest)
}

/// Compute lowercase hex BLAKE3 of raw bytes (used for fast incremental cache keys).
pub fn blake3_bytes(bytes: &[u8]) -> String {
    blake3::hash(bytes).to_hex().to_string()
}

pub fn hex_lower(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

/// Normalize path separators to portable forward slashes and strip leading `./`.
pub fn portable_path(path: &str) -> String {
    let p = path.replace('\\', "/");
    p.strip_prefix("./").unwrap_or(&p).to_string()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SpecFormat {
    Markdown,
    StrictDoc,
    RstNeeds,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Language {
    Rust,
    Python,
    C,
    Cpp,
    SystemVerilog,
    CSharp,
    Unknown,
}

impl Language {
    pub fn from_extension(ext: &str) -> Self {
        match ext.to_ascii_lowercase().as_str() {
            "rs" => Self::Rust,
            "py" => Self::Python,
            "c" | "h" => Self::C,
            "cc" | "cpp" | "cxx" | "hpp" | "hh" | "hxx" => Self::Cpp,
            "sv" | "svh" | "v" | "vh" => Self::SystemVerilog,
            "cs" => Self::CSharp,
            _ => Self::Unknown,
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::Rust => "rust",
            Self::Python => "python",
            Self::C => "c",
            Self::Cpp => "cpp",
            Self::SystemVerilog => "systemverilog",
            Self::CSharp => "csharp",
            Self::Unknown => "other",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct SourceLocation {
    pub file: String,
    /// 1-based line number.
    pub line: usize,
    /// 1-based column number.
    pub column: usize,
}

impl SourceLocation {
    pub fn new(file: impl Into<String>, line: usize, column: usize) -> Self {
        Self {
            file: portable_path(&file.into()),
            line: line.max(1),
            column: column.max(1),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Requirement {
    pub id: String,
    /// Normalized version string such as "v1", "v2".
    pub version: String,
    pub title: String,
    pub statement: String,
    pub acceptance: String,
    pub statement_sha256: String,
    pub acceptance_sha256: String,
    pub parent: Option<String>,
    pub tags: Vec<String>,
    pub min_tier: Option<ClosureTier>,
    #[serde(default)]
    pub optional: bool,
    #[serde(default)]
    pub derived: bool,
    #[serde(default)]
    pub manual_verification: bool,
    pub format: SpecFormat,
    pub location: SourceLocation,
}

impl Requirement {
    pub fn combined_sha256(&self) -> String {
        let joined = format!(
            "{}\n{}\n{}\n{}",
            self.id, self.version, self.statement_sha256, self.acceptance_sha256
        );
        sha256_lf_str(&joined)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExternalLink {
    pub req_id: String,
    pub kind: AnnotationKind,
    pub file: String,
    pub symbol: String,
    #[serde(default)]
    pub req_version: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnnotationKind {
    Impl,
    Verify,
    Formal,
    Refines,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnchorQuality {
    Ast,
    Fallback,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CodeAnnotation {
    pub kind: AnnotationKind,
    pub req_id: String,
    /// Optional explicit version tag like "v1".
    pub req_version: Option<String>,
    pub attrs: BTreeMap<String, String>,
    pub language: Language,
    pub file: String,
    pub comment_line: usize,
    pub symbol: String,
    pub symbol_kind: String,
    /// 1-based inclusive line span [start_line, end_line] of the anchored AST symbol.
    pub start_line: usize,
    pub end_line: usize,
    /// SHA-256 of the comment/whitespace-normalized Tree-sitter token stream.
    pub symbol_sha256: String,
    pub anchor_quality: AnchorQuality,
    /// Optional structured doc-comment summary extracted from `///`, `//!`, or `/** ... */`.
    #[serde(default)]
    pub doc_summary: Option<String>,
    /// For `verify` annotations: canonical test identifier derived from language AST.
    pub canonical_test_id: Option<String>,
    /// For `verify` annotations: true if AST inspection detected at least one assertion/check.
    pub has_assertions: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum ClosureTier {
    #[serde(rename = "T0_UNTRACED")]
    T0Untraced,
    #[serde(rename = "T1_CLAIMED")]
    T1Claimed,
    #[serde(rename = "T2_EXECUTED")]
    T2Executed,
    #[serde(rename = "T3_WITNESSED")]
    T3Witnessed,
    #[serde(rename = "T4_PROVEN")]
    T4Proven,
    #[serde(rename = "WAIVED")]
    Waived,
}

impl ClosureTier {
    pub fn rank(self) -> u8 {
        match self {
            Self::T0Untraced => 0,
            Self::T1Claimed => 1,
            Self::T2Executed => 2,
            Self::T3Witnessed => 3,
            Self::T4Proven => 4,
            // Waived is handled explicitly against policy rather than pretending to be T2-T4.
            Self::Waived => 1,
        }
    }

    pub fn parse_short(s: &str) -> Option<Self> {
        match s.trim().to_ascii_uppercase().as_str() {
            "T0" | "T0_UNTRACED" => Some(Self::T0Untraced),
            "T1" | "T1_CLAIMED" => Some(Self::T1Claimed),
            "T2" | "T2_EXECUTED" => Some(Self::T2Executed),
            "T3" | "T3_WITNESSED" => Some(Self::T3Witnessed),
            "T4" | "T4_PROVEN" => Some(Self::T4Proven),
            "WAIVED" => Some(Self::Waived),
            _ => None,
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            Self::T0Untraced => "T0_UNTRACED",
            Self::T1Claimed => "T1_CLAIMED",
            Self::T2Executed => "T2_EXECUTED",
            Self::T3Witnessed => "T3_WITNESSED",
            Self::T4Proven => "T4_PROVEN",
            Self::Waived => "WAIVED",
        }
    }
}

impl fmt::Display for ClosureTier {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.short_label())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum StalenessKind {
    StaleSpec,
    StaleImpl,
    StaleTest,
    SpecTampered,
    EmptyVerify,
    WaiverExpired,
    SuspectParent,
    TransitiveDefect,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TestOutcome {
    Passed,
    Failed,
    Skipped,
    XFailed,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TestCaseResult {
    pub suite: String,
    pub name: String,
    pub full_name: String,
    pub outcome: TestOutcome,
    pub artifact: String,
    pub message: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CoverageScope {
    PerTest,
    Suite,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileCoverage {
    pub file: String,
    /// Map of 1-based line number -> execution hit count.
    pub line_hits: BTreeMap<usize, u64>,
    pub scope: CoverageScope,
    pub artifact: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpanCoverage {
    pub scope: CoverageScope,
    pub lines_executable: usize,
    pub lines_hit: usize,
    pub total_hits: u64,
    pub artifact: String,
}

impl SpanCoverage {
    pub fn ratio(&self) -> f64 {
        if self.lines_executable == 0 {
            0.0
        } else {
            self.lines_hit as f64 / self.lines_executable as f64
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FormalOutcome {
    Passed,
    Failed,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FormalResult {
    pub tool: String,
    pub task: String,
    pub property: Option<String>,
    pub outcome: FormalOutcome,
    pub cover_hits: usize,
    pub artifact: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WaiverRecord {
    pub req_id: String,
    pub req_sha256: String,
    pub symbol_sha256: Option<String>,
    pub reviewer: String,
    pub rationale: String,
    pub kind: String,
    pub expires_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtifactDigest {
    pub kind: String,
    pub path: String,
    pub sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImplEvidence {
    pub file: String,
    pub symbol: String,
    pub symbol_kind: String,
    pub span: [usize; 2],
    pub symbol_sha256: String,
    pub anchor_quality: AnchorQuality,
    #[serde(default)]
    pub doc_summary: Option<String>,
    pub coverage: Option<SpanCoverage>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MatchedTest {
    pub name: String,
    pub outcome: TestOutcome,
    pub artifact: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VerifyEvidence {
    pub file: String,
    pub symbol: String,
    pub span: [usize; 2],
    pub symbol_sha256: String,
    pub canonical_test_id: Option<String>,
    pub has_assertions: bool,
    pub matched_tests: Vec<MatchedTest>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FormalEvidence {
    pub file: String,
    pub symbol: String,
    pub span: [usize; 2],
    pub symbol_sha256: String,
    pub matched_proofs: Vec<FormalResult>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RequirementVerdict {
    pub id: String,
    pub version: String,
    pub title: String,
    pub statement: String,
    pub acceptance: String,
    pub statement_sha256: String,
    pub acceptance_sha256: String,
    pub parent: Option<String>,
    #[serde(default)]
    pub children: Vec<String>,
    #[serde(default)]
    pub optional: bool,
    #[serde(default)]
    pub derived: bool,
    #[serde(default)]
    pub manual_verification: bool,
    pub tags: Vec<String>,
    pub location: SourceLocation,
    pub required_tier: ClosureTier,
    pub tier: ClosureTier,
    pub staleness: Vec<StalenessKind>,
    pub reasons: Vec<String>,
    pub impl_anchors: Vec<ImplEvidence>,
    pub verify_anchors: Vec<VerifyEvidence>,
    pub formal_anchors: Vec<FormalEvidence>,
    pub waiver: Option<WaiverRecord>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    Warning,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Diagnostic {
    pub code: String,
    #[serde(default)]
    pub category: ErrorCategory,
    pub severity: Severity,
    pub message: String,
    pub location: Option<SourceLocation>,
    pub req_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remediation: Option<String>,
}

impl Diagnostic {
    pub fn error(
        code: impl Into<String>,
        message: impl Into<String>,
        location: Option<SourceLocation>,
        req_id: Option<String>,
    ) -> Self {
        let code_str = code.into();
        let category = ErrorCategory::infer_from_code(&code_str);
        Self {
            code: code_str,
            category,
            severity: Severity::Error,
            message: message.into(),
            location,
            req_id,
            remediation: None,
        }
    }

    pub fn warning(
        code: impl Into<String>,
        message: impl Into<String>,
        location: Option<SourceLocation>,
        req_id: Option<String>,
    ) -> Self {
        let code_str = code.into();
        let category = ErrorCategory::infer_from_code(&code_str);
        Self {
            code: code_str,
            category,
            severity: Severity::Warning,
            message: message.into(),
            location,
            req_id,
            remediation: None,
        }
    }

    pub fn with_category(mut self, category: ErrorCategory) -> Self {
        self.category = category;
        self
    }

    pub fn with_remediation(mut self, hint: impl Into<String>) -> Self {
        self.remediation = Some(hint.into());
        self
    }
}

pub fn sort_diagnostics(diags: &mut [Diagnostic]) {
    diags.sort_by(|a, b| {
        let a_file = a.location.as_ref().map(|l| l.file.as_str()).unwrap_or("");
        let b_file = b.location.as_ref().map(|l| l.file.as_str()).unwrap_or("");
        let a_line = a.location.as_ref().map(|l| l.line).unwrap_or(0);
        let b_line = b.location.as_ref().map(|l| l.line).unwrap_or(0);
        let a_col = a.location.as_ref().map(|l| l.column).unwrap_or(0);
        let b_col = b.location.as_ref().map(|l| l.column).unwrap_or(0);
        a_file
            .cmp(b_file)
            .then_with(|| a_line.cmp(&b_line))
            .then_with(|| a_col.cmp(&b_col))
            .then_with(|| a.code.cmp(&b.code))
            .then_with(|| a.message.cmp(&b.message))
    });
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClosureSummary {
    pub total: usize,
    pub t0_untraced: usize,
    pub t1_claimed: usize,
    pub t2_executed: usize,
    pub t3_witnessed: usize,
    pub t4_proven: usize,
    pub waived: usize,
    pub stale: usize,
    pub failing_policy: usize,
    pub elapsed_ms: u64,
    pub cache_hits: usize,
    pub cache_misses: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClosureReport {
    pub schema_version: u32,
    pub reqforge_version: String,
    pub project: String,
    pub project_version: String,
    pub git_sha: Option<String>,
    pub dirty_worktree: bool,
    pub spec_lock_sha256: Option<String>,
    pub artifacts: Vec<ArtifactDigest>,
    pub summary: ClosureSummary,
    pub requirements: BTreeMap<String, RequirementVerdict>,
    pub diagnostics: Vec<Diagnostic>,
}

impl ClosureReport {
    pub fn passed(&self, strict: bool) -> bool {
        if self.summary.failing_policy > 0 {
            return false;
        }
        !self
            .diagnostics
            .iter()
            .any(|d| d.severity == Severity::Error || strict)
    }
}

/// Human/CI-managed lockfile binding requirement IDs to approved normative digests.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpecLockFile {
    pub schema_version: u32,
    pub requirements: BTreeMap<String, LockedRequirement>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LockedRequirement {
    pub version: String,
    pub statement_sha256: String,
    pub acceptance_sha256: String,
    #[serde(default)]
    pub parent: Option<String>,
    #[serde(default)]
    pub parent_sha256: Option<String>,
    pub min_tier: Option<ClosureTier>,
}

/// Point-in-time burn-down snapshot stored in `.reqforge/history.jsonl`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HistorySnapshot {
    pub timestamp_utc: String,
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub git_sha: Option<String>,
    pub total: usize,
    /// Open requirements = not meeting target closure (T3+/T4/WAIVED) or having staleness flags.
    pub open: usize,
    pub closed_t3_plus: usize,
    pub t4_proven: usize,
    pub t3_witnessed: usize,
    pub t2_executed: usize,
    pub t1_claimed: usize,
    pub t0_untraced: usize,
    pub waived: usize,
    pub stale: usize,
    pub failing_policy: usize,
    pub closure_pct: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GroupMetric {
    pub name: String,
    pub total: usize,
    pub open: usize,
    pub closed_t3_plus: usize,
    pub waived: usize,
    pub stale: usize,
    pub closure_pct: f64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpenRequirementItem {
    pub id: String,
    pub title: String,
    pub tier: ClosureTier,
    pub required_tier: ClosureTier,
    pub language: String,
    pub location: SourceLocation,
    pub staleness: Vec<StalenessKind>,
    pub reasons: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MetricsReport {
    pub schema_version: u32,
    pub project: String,
    pub project_version: String,
    pub current: HistorySnapshot,
    pub open_requirements: Vec<OpenRequirementItem>,
    pub by_language: Vec<GroupMetric>,
    pub by_tag: Vec<GroupMetric>,
    pub burndown: Vec<HistorySnapshot>,
}
