pub mod bump;
pub mod cache;
pub mod collect;
pub mod impact;
pub mod map;
pub mod metrics;
pub mod mutate;
pub mod qualify;
pub mod seal;

use cache::{CachedEntry, CachedPayload, IncrementalCache};
use globset::{Glob, GlobSet, GlobSetBuilder};
use ignore::WalkBuilder;
use rayon::prelude::*;
use reqforge_ast::{extract_annotations, resolve_external_symbol};
use reqforge_config::ResolvedConfig;
use reqforge_core::{
    AnnotationKind, ArtifactDigest, ClosureReport, ClosureSummary, ClosureTier, CodeAnnotation,
    Diagnostic, ErrorCategory, FormalEvidence, FormalOutcome, FormalResult, ImplEvidence,
    LockedRequirement, MatchedTest, Requirement, RequirementVerdict, SourceLocation, SpecLockFile,
    StalenessKind, TestCaseResult, TestOutcome, TypedError, VerifyEvidence, WaiverRecord,
    blake3_bytes, portable_path, sha256_bytes, sort_diagnostics,
};
use reqforge_evidence::{
    EvidenceBundle, cobertura, defmt, external_links, junit, kani, lcov, sby, trx, waivers,
};
use reqforge_specs::parse_spec_file;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Instant, UNIX_EPOCH};
use thiserror::Error;
use tracing::{debug, info, trace, warn};

pub const REQFORGE_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Configure the global Rayon worker thread pool (`jobs = None` or `Some(0)` uses all available CPU cores).
/// Returns the active number of worker threads.
// @req[impl RF-CLI-001@v1]
pub fn configure_thread_pool(jobs: Option<usize>) -> Result<usize, EngineError> {
    if let Some(n) = jobs
        && n > 0
    {
        let _ = rayon::ThreadPoolBuilder::new().num_threads(n).build_global();
    }
    let active = rayon::current_num_threads();
    debug!(worker_threads = active, requested_jobs = ?jobs, "configured Rayon multithreaded pool");
    Ok(active)
}

/// Structured explanation of why a requirement is at its current closure tier and how to promote it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TierExplanation {
    pub id: String,
    pub title: String,
    pub current_tier: ClosureTier,
    pub required_tier: ClosureTier,
    pub staleness: Vec<StalenessKind>,
    pub missing_steps: Vec<String>,
}

/// Explain why a requirement achieved its current tier and list concrete steps to reach the next tier.
// @req[impl RF-CLI-001@v1]
pub fn explain_requirement(v: &RequirementVerdict) -> TierExplanation {
    let mut missing_steps = Vec::new();
    if v.impl_anchors.is_empty() {
        missing_steps.push(format!(
            "Add `// @req[impl {}@{}]` above the implementing function, method, or RTL block.",
            v.id, v.version
        ));
    }
    if v.verify_anchors.is_empty() && v.formal_anchors.is_empty() {
        missing_steps.push(format!(
            "Add `// @req[verify {}@{}]` above a test (or `@req[formal {}@{}]` above an SVA/Kani proof).",
            v.id, v.version, v.id, v.version
        ));
    }
    for r in &v.reasons {
        missing_steps.push(r.clone());
    }
    if missing_steps.is_empty() && v.tier != ClosureTier::T4Proven && v.tier != ClosureTier::Waived {
        match v.tier {
            ClosureTier::T3Witnessed => missing_steps.push(format!(
                "Already T3_WITNESSED; add `@req[formal {}@{}]` with passing SymbiYosys/Kani proof to reach T4_PROVEN.",
                v.id, v.version
            )),
            ClosureTier::T2Executed => missing_steps.push(
                "Generate LCOV or Cobertura coverage witnessing every @req[impl] AST span to reach T3_WITNESSED."
                    .to_string(),
            ),
            ClosureTier::T1Claimed => missing_steps.push(
                "Run tests emitting JUnit XML or .NET TRX matching all @req[verify] symbols to reach T2_EXECUTED."
                    .to_string(),
            ),
            _ => {}
        }
    }
    TierExplanation {
        id: v.id.clone(),
        title: v.title.clone(),
        current_tier: v.tier,
        required_tier: v.required_tier,
        staleness: v.staleness.clone(),
        missing_steps,
    }
}

#[derive(Debug, Error)]
pub enum EngineError {
    #[error("configuration error: {0}")]
    Config(#[from] reqforge_config::ConfigError),
    #[error("cache error: {0}")]
    Cache(#[from] cache::CacheError),
    #[error("IO error at {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("glob pattern error: {0}")]
    Glob(#[from] globset::Error),
    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("TOML error: {0}")]
    Toml(#[from] toml::de::Error),
    #[error("evidence error: {0}")]
    Evidence(String),
    #[error("{}", format_engine_errors(.0))]
    Multiple(Vec<TypedError>),
}

fn format_engine_errors(errors: &[TypedError]) -> String {
    let mut out = format!("{} error(s) encountered:", errors.len());
    for err in errors {
        out.push_str(&format!("\n  - {err}"));
    }
    out
}

impl EngineError {
    /// Convert any `EngineError` into structured `TypedError` items without losing multi-error batches.
    // @req[impl RF-RAIL-001@v1]
    pub fn to_typed_errors(&self) -> Vec<TypedError> {
        match self {
            Self::Config(e) => e.to_typed_errors(),
            Self::Cache(e) => vec![TypedError::error(
                "REQ_CACHE_ERROR",
                ErrorCategory::Cache,
                e.to_string(),
            )],
            Self::Io { path, source } => vec![TypedError::error(
                "REQ_IO_ERROR",
                ErrorCategory::Io,
                format!("IO error at {}: {source}", path.display()),
            )],
            Self::Glob(e) => vec![TypedError::error(
                "REQ_GLOB_INVALID",
                ErrorCategory::Config,
                format!("glob pattern error: {e}"),
            )],
            Self::Json(e) => vec![TypedError::error(
                "REQ_JSON_ERROR",
                ErrorCategory::Spec,
                format!("JSON error: {e}"),
            )],
            Self::Toml(e) => vec![TypedError::error(
                "REQ_TOML_ERROR",
                ErrorCategory::Config,
                format!("TOML error: {e}"),
            )],
            Self::Evidence(msg) => vec![TypedError::error(
                "REQ_EVID_ERROR",
                ErrorCategory::Evidence,
                msg.clone(),
            )],
            Self::Multiple(errs) => errs.clone(),
        }
    }
}

struct DiscoveredFile {
    abs_path: PathBuf,
    rel_path: String,
    mtime_ns: i64,
    size: u64,
}

fn build_globset(patterns: &[String]) -> Result<GlobSet, EngineError> {
    let mut builder = GlobSetBuilder::new();
    for pat in patterns {
        builder.add(Glob::new(pat)?);
    }
    Ok(builder.build()?)
}

/// Build a `GlobSet` while accumulating invalid glob patterns as typed diagnostics instead of stopping.
// @req[impl RF-RAIL-001@v1]
fn build_globset_accumulating(
    patterns: &[String],
    scope: &str,
    diagnostics: &mut Vec<Diagnostic>,
) -> GlobSet {
    let mut builder = GlobSetBuilder::new();
    for pat in patterns {
        match Glob::new(pat) {
            Ok(g) => {
                builder.add(g);
            }
            Err(e) => {
                diagnostics.push(
                    Diagnostic::error(
                        "REQ_GLOB_INVALID",
                        format!("Invalid glob pattern '{pat}' in {scope}: {e}"),
                        None,
                        None,
                    )
                    .with_category(ErrorCategory::Config)
                    .with_remediation("fix the glob syntax in reqforge.toml"),
                );
            }
        }
    }
    builder.build().unwrap_or_else(|e| {
        diagnostics.push(
            Diagnostic::error(
                "REQ_GLOB_INVALID",
                format!("Failed to compile glob set for {scope}: {e}"),
                None,
                None,
            )
            .with_category(ErrorCategory::Config),
        );
        GlobSet::empty()
    })
}

fn discover_files(
    root: &Path,
    includes: &[String],
    excludes: &[String],
) -> Result<Vec<DiscoveredFile>, EngineError> {
    if includes.is_empty() {
        return Ok(Vec::new());
    }
    let inc = build_globset(includes)?;
    let exc = build_globset(excludes)?;
    Ok(walk_matching_files(root, &inc, &exc, None))
}

fn discover_files_accumulating(
    root: &Path,
    includes: &[String],
    excludes: &[String],
    scope: &str,
    diagnostics: &mut Vec<Diagnostic>,
) -> Vec<DiscoveredFile> {
    if includes.is_empty() {
        return Vec::new();
    }
    let inc = build_globset_accumulating(includes, scope, diagnostics);
    let exc = build_globset_accumulating(excludes, "sources.exclude", diagnostics);
    walk_matching_files(root, &inc, &exc, Some(diagnostics))
}

fn walk_matching_files(
    root: &Path,
    inc: &GlobSet,
    exc: &GlobSet,
    mut diagnostics: Option<&mut Vec<Diagnostic>>,
) -> Vec<DiscoveredFile> {
    let root_owned = root.to_path_buf();
    let exc_for_filter = exc.clone();
    let mut files = Vec::new();

    let walker = WalkBuilder::new(root)
        .hidden(false)
        .git_ignore(false)
        .git_global(false)
        .git_exclude(false)
        .filter_entry(move |entry| {
            if entry.depth() == 0 {
                return true;
            }
            if entry.file_type().is_some_and(|ft| ft.is_dir()) {
                if let Some(name) = entry.file_name().to_str()
                    && matches!(name, ".git" | "target" | "node_modules" | "__pycache__")
                {
                    return false;
                }
                if let Ok(rel) = entry.path().strip_prefix(&root_owned) {
                    let rel_dir = format!("{}/", portable_path(&rel.to_string_lossy()));
                    if exc_for_filter.is_match(&rel_dir) {
                        return false;
                    }
                }
            }
            true
        })
        .build();

    for entry_res in walker {
        let entry = match entry_res {
            Ok(e) => e,
            Err(e) => {
                if let Some(diags) = diagnostics.as_deref_mut() {
                    diags.push(
                        Diagnostic::warning(
                            "REQ_WALK_IO",
                            format!("Directory walk error (continuing): {e}"),
                            None,
                            None,
                        )
                        .with_category(ErrorCategory::Io),
                    );
                }
                continue;
            }
        };
        if !entry.file_type().is_some_and(|ft| ft.is_file()) {
            continue;
        }
        let abs = entry.path().to_path_buf();
        let Ok(rel) = abs.strip_prefix(root) else {
            continue;
        };
        let rel_str = portable_path(&rel.to_string_lossy());
        if rel_str.starts_with(".git/") {
            continue;
        }
        if exc.is_match(&rel_str) || !inc.is_match(&rel_str) {
            continue;
        }
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        let mtime_ns = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_nanos() as i64)
            .unwrap_or(0);
        files.push(DiscoveredFile {
            abs_path: abs,
            rel_path: rel_str,
            mtime_ns,
            size: meta.len(),
        });
    }

    files.sort_by(|a, b| a.rel_path.cmp(&b.rel_path));
    files
}

fn git_metadata(root: &Path) -> (Option<String>, bool) {
    let sha = Command::new("git")
        .current_dir(root)
        .args(["rev-parse", "HEAD"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .filter(|s| !s.is_empty());

    let dirty = Command::new("git")
        .current_dir(root)
        .args(["status", "--porcelain"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| !String::from_utf8_lossy(&o.stdout).trim().is_empty())
        .unwrap_or(false);

    (sha, dirty)
}

/// Execute full incremental indexing and deterministic `T0`–`T4` closure evaluation.
///
/// Follows Railway-Oriented Error Accumulation: never stops on a single broken spec,
/// unreadable source file, corrupt cache, corrupt `spec.lock`, bad glob, or malformed
/// evidence file — instead accumulates ALL typed diagnostics and reports them all at the end.
// @req[impl RF-TIER-001@v1]
// @req[impl RF-GUARD-001@v1]
// @req[impl RF-CACHE-001@v1]
// @req[impl RF-RAIL-001@v1]
pub fn evaluate(
    resolved: &ResolvedConfig,
    override_min_tier: Option<ClosureTier>,
) -> Result<ClosureReport, EngineError> {
    let start = Instant::now();
    let cfg = &resolved.config;
    let mut diagnostics: Vec<Diagnostic> = Vec::new();
    info!(
        project = %cfg.project.name,
        root = %resolved.root_dir.display(),
        threads = rayon::current_num_threads(),
        "starting ReqForge evaluation"
    );

    let default_min_tier = match override_min_tier {
        Some(t) => t,
        None => match cfg.policy.parsed_default_min_tier() {
            Ok(t) => t,
            Err(e) => {
                diagnostics.push(
                    Diagnostic::error("REQ_CONF_MIN_TIER", e.to_string(), None, None)
                        .with_category(ErrorCategory::Config),
                );
                ClosureTier::T1Claimed
            }
        },
    };

    // Open incremental SQLite cache gracefully; degrade to uncached mode rather than crashing.
    let cache_path = resolved.resolve_path(&cfg.cache.path);
    let (mut cache, cached_map) = match IncrementalCache::open(&cache_path) {
        Ok(c) => match c.load_all() {
            Ok(map) => {
                debug!(cached_entries = map.len(), path = %cache_path.display(), "loaded incremental SQLite cache");
                (Some(c), map)
            }
            Err(e) => {
                warn!(path = %cache_path.display(), error = %e, "cache read failed; continuing uncached");
                diagnostics.push(
                    Diagnostic::warning(
                        "REQ_CACHE_DEGRADED",
                        format!("Cache read failed at '{}' (continuing uncached): {e}", cfg.cache.path),
                        None,
                        None,
                    )
                    .with_category(ErrorCategory::Cache)
                    .with_remediation("delete .reqforge/cache.db if corruption persists"),
                );
                (Some(c), HashMap::new())
            }
        },
        Err(e) => {
            warn!(path = %cache_path.display(), error = %e, "cache open failed; continuing uncached");
            diagnostics.push(
                Diagnostic::warning(
                    "REQ_CACHE_DEGRADED",
                    format!("Failed to open cache '{}' (continuing uncached): {e}", cfg.cache.path),
                    None,
                    None,
                )
                .with_category(ErrorCategory::Cache)
                .with_remediation("check write permissions or remove corrupt .reqforge/cache.db"),
            );
            (None, HashMap::new())
        }
    };

    // 1. Discover spec & source files concurrently via rayon::join (accumulating any bad glob errors)
    let disc_start = Instant::now();
    let ((spec_files, spec_disc_diags), (source_files, src_disc_diags)) = rayon::join(
        || {
            let mut d = Vec::new();
            let f = discover_files_accumulating(
                &resolved.root_dir,
                &cfg.specs.paths,
                &cfg.sources.exclude,
                "specs.paths",
                &mut d,
            );
            (f, d)
        },
        || {
            let mut d = Vec::new();
            let f = discover_files_accumulating(
                &resolved.root_dir,
                &cfg.sources.paths,
                &cfg.sources.exclude,
                "sources.paths",
                &mut d,
            );
            (f, d)
        },
    );
    diagnostics.extend(spec_disc_diags);
    diagnostics.extend(src_disc_diags);
    debug!(
        spec_files = spec_files.len(),
        source_files = source_files.len(),
        elapsed_ms = disc_start.elapsed().as_millis() as u64,
        "completed concurrent file discovery"
    );

    let mut cache_hits = 0usize;
    let mut cache_misses = 0usize;
    let mut dirty_entries: Vec<CachedEntry> = Vec::new();

    // 2. Parse specs incrementally (accumulating per-file IO errors without stopping)
    let mut spec_reqs: Vec<Requirement> = Vec::new();
    let mut spec_to_parse: Vec<DiscoveredFile> = Vec::new();
    for f in spec_files {
        if let Some(hit) = cached_map.get(&f.rel_path)
            && hit.mtime_ns == f.mtime_ns
            && hit.size == f.size
            && let CachedPayload::Spec {
                requirements,
                diagnostics: d,
            } = &hit.payload
        {
            cache_hits += 1;
            spec_reqs.extend(requirements.clone());
            diagnostics.extend(d.clone());
            continue;
        }
        spec_to_parse.push(f);
    }

    enum FileParseOutcome {
        Parsed { entry: CachedEntry, hash_hit: bool },
        Failed(Diagnostic),
    }

    let parsed_specs: Vec<FileParseOutcome> = spec_to_parse
        .into_par_iter()
        .map(|f| {
            let bytes = match std::fs::read(&f.abs_path) {
                Ok(b) => b,
                Err(source) => {
                    return FileParseOutcome::Failed(
                        Diagnostic::error(
                            "REQ_SPEC_IO",
                            format!("Failed to read spec file '{}': {source}", f.rel_path),
                            Some(SourceLocation::new(&f.rel_path, 1, 1)),
                            None,
                        )
                        .with_category(ErrorCategory::Io),
                    );
                }
            };
            let hash = blake3_bytes(&bytes);
            if let Some(prev) = cached_map.get(&f.rel_path)
                && prev.blake3 == hash
                && let CachedPayload::Spec { .. } = prev.payload
            {
                return FileParseOutcome::Parsed {
                    entry: CachedEntry {
                        rel_path: f.rel_path,
                        mtime_ns: f.mtime_ns,
                        size: f.size,
                        blake3: hash,
                        payload: prev.payload.clone(),
                    },
                    hash_hit: true,
                };
            }
            let text = String::from_utf8_lossy(&bytes);
            let parsed = parse_spec_file(&f.rel_path, &text);
            FileParseOutcome::Parsed {
                entry: CachedEntry {
                    rel_path: f.rel_path,
                    mtime_ns: f.mtime_ns,
                    size: f.size,
                    blake3: hash,
                    payload: CachedPayload::Spec {
                        requirements: parsed.requirements,
                        diagnostics: parsed.diagnostics,
                    },
                },
                hash_hit: false,
            }
        })
        .collect();

    for outcome in parsed_specs {
        match outcome {
            FileParseOutcome::Failed(d) => diagnostics.push(d),
            FileParseOutcome::Parsed { entry, hash_hit } => {
                if hash_hit {
                    cache_hits += 1;
                } else {
                    cache_misses += 1;
                }
                if let CachedPayload::Spec {
                    requirements,
                    diagnostics: d,
                } = &entry.payload
                {
                    spec_reqs.extend(requirements.clone());
                    diagnostics.extend(d.clone());
                }
                dirty_entries.push(entry);
            }
        }
    }

    // 3. Parse source annotations incrementally in parallel (accumulating per-file IO errors)
    let mut annotations: Vec<CodeAnnotation> = Vec::new();
    let mut src_to_parse: Vec<DiscoveredFile> = Vec::new();

    for f in source_files {
        if let Some(hit) = cached_map.get(&f.rel_path)
            && hit.mtime_ns == f.mtime_ns
            && hit.size == f.size
            && let CachedPayload::Source { annotations: anns } = &hit.payload
        {
            cache_hits += 1;
            annotations.extend(anns.clone());
            continue;
        }
        src_to_parse.push(f);
    }

    let custom_pats = &cfg.policy.custom_assertion_patterns;
    let parsed_sources: Vec<FileParseOutcome> = src_to_parse
        .into_par_iter()
        .map(|f| {
            let bytes = match std::fs::read(&f.abs_path) {
                Ok(b) => b,
                Err(source) => {
                    return FileParseOutcome::Failed(
                        Diagnostic::error(
                            "REQ_SOURCE_IO",
                            format!("Failed to read source file '{}': {source}", f.rel_path),
                            Some(SourceLocation::new(&f.rel_path, 1, 1)),
                            None,
                        )
                        .with_category(ErrorCategory::Io),
                    );
                }
            };
            let hash = blake3_bytes(&bytes);
            if let Some(prev) = cached_map.get(&f.rel_path)
                && prev.blake3 == hash
                && let CachedPayload::Source { .. } = prev.payload
            {
                return FileParseOutcome::Parsed {
                    entry: CachedEntry {
                        rel_path: f.rel_path,
                        mtime_ns: f.mtime_ns,
                        size: f.size,
                        blake3: hash,
                        payload: prev.payload.clone(),
                    },
                    hash_hit: true,
                };
            }
            let text = String::from_utf8_lossy(&bytes);
            let anns = extract_annotations(&f.rel_path, &text, custom_pats);
            FileParseOutcome::Parsed {
                entry: CachedEntry {
                    rel_path: f.rel_path,
                    mtime_ns: f.mtime_ns,
                    size: f.size,
                    blake3: hash,
                    payload: CachedPayload::Source { annotations: anns },
                },
                hash_hit: false,
            }
        })
        .collect();

    for outcome in parsed_sources {
        match outcome {
            FileParseOutcome::Failed(d) => diagnostics.push(d),
            FileParseOutcome::Parsed { entry, hash_hit } => {
                if hash_hit {
                    cache_hits += 1;
                } else {
                    cache_misses += 1;
                }
                if let CachedPayload::Source { annotations: anns } = &entry.payload {
                    annotations.extend(anns.clone());
                }
                dirty_entries.push(entry);
            }
        }
    }

    if let Some(ref mut c) = cache
        && let Err(e) = c.upsert_batch(&dirty_entries)
    {
        diagnostics.push(
            Diagnostic::warning(
                "REQ_CACHE_DEGRADED",
                format!("Failed to persist cache updates (continuing): {e}"),
                None,
                None,
            )
            .with_category(ErrorCategory::Cache),
        );
    }

    // 4. Deduplicate & index requirements
    let mut req_map: BTreeMap<String, Requirement> = BTreeMap::new();
    for req in spec_reqs {
        if let Some(prev) = req_map.get(&req.id) {
            diagnostics.push(Diagnostic::error(
                "REQ_DUPLICATE_ID",
                format!(
                    "Duplicate requirement ID '{}' (previously defined at {}:{})",
                    req.id, prev.location.file, prev.location.line
                ),
                Some(req.location.clone()),
                Some(req.id.clone()),
            ));
        } else {
            req_map.insert(req.id.clone(), req);
        }
    }

    // 5. Load spec lockfile (anti-gaming protection — accumulate corruption errors instead of aborting)
    let lock_path = resolved.resolve_path(&cfg.specs.lock_file);
    let (spec_lock, spec_lock_sha256): (Option<SpecLockFile>, Option<String>) = if lock_path.exists()
    {
        match std::fs::read(&lock_path) {
            Ok(raw) => {
                let sha = sha256_bytes(&raw);
                match serde_json::from_slice::<SpecLockFile>(&raw) {
                    Ok(parsed) => (Some(parsed), Some(sha)),
                    Err(e) => {
                        diagnostics.push(
                            Diagnostic::error(
                                "REQ_SPEC_LOCK_INVALID",
                                format!(
                                    "Failed to parse spec lockfile '{}': {e}",
                                    cfg.specs.lock_file
                                ),
                                Some(SourceLocation::new(&cfg.specs.lock_file, 1, 1)),
                                None,
                            )
                            .with_category(ErrorCategory::Spec)
                            .with_remediation("run `reqforge lock` to regenerate a valid lockfile"),
                        );
                        (None, None)
                    }
                }
            }
            Err(source) => {
                diagnostics.push(
                    Diagnostic::error(
                        "REQ_SPEC_LOCK_IO",
                        format!(
                            "Failed to read spec lockfile '{}': {source}",
                            cfg.specs.lock_file
                        ),
                        Some(SourceLocation::new(&cfg.specs.lock_file, 1, 1)),
                        None,
                    )
                    .with_category(ErrorCategory::Io),
                );
                (None, None)
            }
        }
    } else {
        if cfg.policy.require_spec_lock {
            diagnostics.push(
                Diagnostic::warning(
                    "REQ_SPEC_LOCK_MISSING",
                    format!(
                        "Spec lockfile '{}' not found; run `reqforge lock` to lock normative requirement hashes.",
                        cfg.specs.lock_file
                    ),
                    None,
                    None,
                )
                .with_remediation("run `reqforge lock`"),
            );
        }
        (None, None)
    };

    // 6. Load optional previous sealed bundle for symbol-drift staleness comparison
    let prev_bundle: Option<ClosureReport> = match &cfg.evidence.previous_bundle {
        Some(rel) => {
            let p = resolved.resolve_path(rel);
            if p.exists() {
                match std::fs::read_to_string(&p) {
                    Ok(raw) => match serde_json::from_str::<ClosureReport>(&raw) {
                        Ok(b) => Some(b),
                        Err(e) => {
                            diagnostics.push(
                                Diagnostic::error(
                                    "REQ_PREV_BUNDLE_INVALID",
                                    format!("Failed to parse previous bundle '{rel}': {e}"),
                                    Some(SourceLocation::new(rel, 1, 1)),
                                    None,
                                )
                                .with_category(ErrorCategory::Evidence),
                            );
                            None
                        }
                    },
                    Err(source) => {
                        diagnostics.push(
                            Diagnostic::error(
                                "REQ_PREV_BUNDLE_IO",
                                format!("Failed to read previous bundle '{rel}': {source}"),
                                Some(SourceLocation::new(rel, 1, 1)),
                                None,
                            )
                            .with_category(ErrorCategory::Io),
                        );
                        None
                    }
                }
            } else {
                None
            }
        }
        None => None,
    };

    // 7. Ingest evidence artifacts (accumulating ALL IO, glob, and parse errors)
    let evidence = load_evidence(resolved, &mut diagnostics);

    // 7b. Resolve optional non-invasive external links (StrictDoc pattern for unmodified 3rd-party code)
    if let Some(ext_rel) = &cfg.sources.external_links {
        let ext_path = resolved.resolve_path(ext_rel);
        if ext_path.exists() {
            match std::fs::read_to_string(&ext_path) {
                Ok(raw) => match external_links::parse_external_links(&raw) {
                    Ok(links) => {
                        for link in links {
                            let target_path = resolved.resolve_path(&link.file);
                            match std::fs::read_to_string(&target_path) {
                                Ok(src) => {
                                    if let Some(ann) = resolve_external_symbol(
                                        &link,
                                        &src,
                                        &cfg.policy.custom_assertion_patterns,
                                    ) {
                                        annotations.push(ann);
                                    } else {
                                        diagnostics.push(Diagnostic::error(
                                            "REQ_EXTERNAL_SYMBOL_MISSING",
                                            format!(
                                                "External link symbol '{}' not found in '{}'",
                                                link.symbol, link.file
                                            ),
                                            Some(SourceLocation::new(&link.file, 1, 1)),
                                            Some(link.req_id.clone()),
                                        ));
                                    }
                                }
                                Err(_) => {
                                    diagnostics.push(Diagnostic::error(
                                        "REQ_EXTERNAL_FILE_MISSING",
                                        format!(
                                            "External link target file not found: '{}'",
                                            link.file
                                        ),
                                        None,
                                        Some(link.req_id.clone()),
                                    ));
                                }
                            }
                        }
                    }
                    Err(e) => diagnostics.push(Diagnostic::error(
                        "REQ_EXTERNAL_LINKS_SCHEMA",
                        format!("Failed to parse external links '{ext_rel}': {e}"),
                        Some(SourceLocation::new(ext_rel, 1, 1)),
                        None,
                    )),
                },
                Err(source) => diagnostics.push(
                    Diagnostic::error(
                        "REQ_EXTERNAL_LINKS_IO",
                        format!("Failed to read external links '{ext_rel}': {source}"),
                        Some(SourceLocation::new(ext_rel, 1, 1)),
                        None,
                    )
                    .with_category(ErrorCategory::Io),
                ),
            }
        }
    }

    // 8. Index annotations by requirement ID and flag unknown IDs
    let mut anns_by_req: HashMap<String, Vec<CodeAnnotation>> = HashMap::new();
    for ann in annotations {
        if !req_map.contains_key(&ann.req_id) {
            diagnostics.push(Diagnostic::error(
                "REQ_UNKNOWN_ID",
                format!(
                    "Code annotation references unknown requirement '{}'",
                    ann.req_id
                ),
                Some(SourceLocation::new(&ann.file, ann.comment_line, 1)),
                Some(ann.req_id.clone()),
            ));
            continue;
        }
        anns_by_req.entry(ann.req_id.clone()).or_default().push(ann);
    }

    let waivers_by_req: HashMap<String, WaiverRecord> = evidence
        .waivers
        .iter()
        .map(|w| (w.req_id.clone(), w.clone()))
        .collect();

    // Build parent -> children map
    let mut children_by_parent: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for req in req_map.values() {
        if let Some(parent_id) = &req.parent {
            children_by_parent
                .entry(parent_id.clone())
                .or_default()
                .push(req.id.clone());
        }
    }

    // 9. Deterministic multithreaded 5-tier grading for every requirement
    let grade_start = Instant::now();
    let graded: Vec<(String, RequirementVerdict, Vec<Diagnostic>)> = req_map
        .par_iter()
        .map(|(id, req)| {
            let mut local_diags = Vec::new();
            let req_anns = anns_by_req.get(id).map(Vec::as_slice).unwrap_or(&[]);

            // Apply declarative TRLC-inspired policy rules (tag-based min_tier, require_parent, require_per_test_coverage)
            let mut required_tier = req.min_tier.unwrap_or(default_min_tier);
            let mut rule_require_parent = false;
            let mut require_per_test_coverage = cfg.policy.require_per_test_coverage;
            for rule in &cfg.policy.rules {
                if req
                    .tags
                    .iter()
                    .any(|t| t.eq_ignore_ascii_case(&rule.when_tag))
                {
                    if let Some(tier_str) = &rule.min_tier
                        && let Some(parsed) = ClosureTier::parse_short(tier_str)
                        && parsed.rank() > required_tier.rank()
                    {
                        required_tier = parsed;
                    }
                    if rule.require_parent {
                        rule_require_parent = true;
                    }
                    if rule.require_per_test_coverage {
                        require_per_test_coverage = true;
                    }
                }
            }

            let mut verdict = grade_requirement(
                req,
                req_anns,
                &req_map,
                &evidence,
                spec_lock.as_ref(),
                prev_bundle.as_ref(),
                waivers_by_req.get(id),
                cfg.policy.require_non_empty_assertions,
                cfg.policy.min_impl_line_coverage,
                require_per_test_coverage,
                required_tier,
                &mut local_diags,
            );
            verdict.children = children_by_parent.get(id).cloned().unwrap_or_default();

            if rule_require_parent && req.parent.is_none() && !req.derived {
                verdict
                    .reasons
                    .push("policy rule requires parent link (or derived = true)".to_string());
                local_diags.push(Diagnostic::error(
                    "REQ_POLICY_PARENT_REQUIRED",
                    format!(
                        "Requirement {} matches policy rule requiring a parent link (or derived = true)",
                        req.id
                    ),
                    Some(req.location.clone()),
                    Some(req.id.clone()),
                ));
            }

            trace!(req_id = %id, tier = %verdict.tier, diags = local_diags.len(), "graded requirement");
            (id.clone(), verdict, local_diags)
        })
        .collect();

    let mut verdicts: BTreeMap<String, RequirementVerdict> = BTreeMap::new();
    for (id, verdict, local_diags) in graded {
        verdicts.insert(id, verdict);
        diagnostics.extend(local_diags);
    }
    debug!(
        requirements = verdicts.len(),
        elapsed_ms = grade_start.elapsed().as_millis() as u64,
        "completed parallel requirement grading"
    );

    // 9b. Hierarchical leaf-to-parent rollup (Mantra) & transitive defect propagation (OpenFastTrace)
    // @req[impl RF-HIER-001@v1]
    apply_hierarchical_rollup(&mut verdicts, &mut diagnostics);

    // 9c. Compute summary & policy gate diagnostics after rollup
    let mut summary = ClosureSummary {
        total: verdicts.len(),
        t0_untraced: 0,
        t1_claimed: 0,
        t2_executed: 0,
        t3_witnessed: 0,
        t4_proven: 0,
        waived: 0,
        stale: 0,
        failing_policy: 0,
        elapsed_ms: 0,
        cache_hits,
        cache_misses,
    };

    for verdict in verdicts.values() {
        match verdict.tier {
            ClosureTier::T0Untraced => summary.t0_untraced += 1,
            ClosureTier::T1Claimed => summary.t1_claimed += 1,
            ClosureTier::T2Executed => summary.t2_executed += 1,
            ClosureTier::T3Witnessed => summary.t3_witnessed += 1,
            ClosureTier::T4Proven => summary.t4_proven += 1,
            ClosureTier::Waived => summary.waived += 1,
        }
        if !verdict.staleness.is_empty() {
            summary.stale += 1;
        }
        let policy_ok = verdict.staleness.is_empty()
            && (verdict.tier == ClosureTier::Waived
                || verdict.tier.rank() >= verdict.required_tier.rank());
        if !policy_ok {
            summary.failing_policy += 1;
            diagnostics.push(Diagnostic::error(
                "REQ_POLICY_TIER",
                format!(
                    "Requirement {} achieved {} (required: {}); {}",
                    verdict.id,
                    verdict.tier,
                    verdict.required_tier,
                    if verdict.reasons.is_empty() {
                        "policy violation".to_string()
                    } else {
                        verdict.reasons.join("; ")
                    }
                ),
                Some(verdict.location.clone()),
                Some(verdict.id.clone()),
            ));
        }
    }

    sort_diagnostics(&mut diagnostics);
    summary.elapsed_ms = start.elapsed().as_millis() as u64;
    info!(
        total = summary.total,
        t4 = summary.t4_proven,
        t3 = summary.t3_witnessed,
        t2 = summary.t2_executed,
        t1 = summary.t1_claimed,
        t0 = summary.t0_untraced,
        waived = summary.waived,
        stale = summary.stale,
        diagnostics = diagnostics.len(),
        cache_hits = summary.cache_hits,
        cache_misses = summary.cache_misses,
        elapsed_ms = summary.elapsed_ms,
        "completed ReqForge evaluation"
    );

    let (git_sha, dirty_worktree) = git_metadata(&resolved.root_dir);

    Ok(ClosureReport {
        schema_version: 1,
        reqforge_version: REQFORGE_VERSION.to_string(),
        project: cfg.project.name.clone(),
        project_version: cfg.project.version.clone(),
        git_sha,
        dirty_worktree,
        spec_lock_sha256,
        artifacts: evidence.artifacts,
        summary,
        requirements: verdicts,
        diagnostics,
    })
}

/// Propagate verification tiers from leaf children up to parent capability requirements (Mantra)
/// and flag parents with `TransitiveDefect` if any non-optional child is defective (OpenFastTrace).
// @req[impl RF-HIER-001@v1]
fn apply_hierarchical_rollup(
    verdicts: &mut BTreeMap<String, RequirementVerdict>,
    diagnostics: &mut Vec<Diagnostic>,
) {
    let ids: Vec<String> = verdicts.keys().cloned().collect();
    // Run bounded fixed-point passes (handles multi-level requirement trees cleanly).
    for _ in 0..8 {
        let mut changed = false;
        for id in &ids {
            let (children, has_direct, is_spec_invalid, current_tier, has_trans_defect, loc) = {
                let v = &verdicts[id];
                let has_direct = !v.impl_anchors.is_empty()
                    || !v.verify_anchors.is_empty()
                    || !v.formal_anchors.is_empty()
                    || v.waiver.is_some();
                let is_spec_invalid = v.staleness.contains(&StalenessKind::SpecTampered)
                    || v.staleness.contains(&StalenessKind::StaleSpec);
                (
                    v.children.clone(),
                    has_direct,
                    is_spec_invalid,
                    v.tier,
                    v.staleness.contains(&StalenessKind::TransitiveDefect),
                    v.location.clone(),
                )
            };
            if children.is_empty() {
                continue;
            }

            let mut required_child_tiers: Vec<ClosureTier> = Vec::new();
            let mut defective_children: Vec<String> = Vec::new();

            for cid in &children {
                if let Some(cv) = verdicts.get(cid) {
                    if cv.optional {
                        continue;
                    }
                    required_child_tiers.push(cv.tier);
                    let child_bad = !cv.staleness.is_empty()
                        || (cv.tier != ClosureTier::Waived
                            && cv.tier.rank() < cv.required_tier.rank());
                    if child_bad {
                        defective_children.push(cid.clone());
                    }
                }
            }

            if !has_direct && !is_spec_invalid && !required_child_tiers.is_empty() {
                let min_tier = required_child_tiers
                    .iter()
                    .copied()
                    .min_by_key(|t| t.rank())
                    .unwrap_or(ClosureTier::T0Untraced);
                if min_tier != current_tier
                    && let Some(v) = verdicts.get_mut(id) {
                        v.tier = min_tier;
                        v.reasons.retain(|r| {
                            !r.starts_with("missing @req[impl]")
                                && !r.starts_with("missing @req[verify]")
                        });
                        changed = true;
                    }
            }

            if !defective_children.is_empty() && !has_trans_defect {
                if let Some(v) = verdicts.get_mut(id) {
                    v.staleness.push(StalenessKind::TransitiveDefect);
                    v.reasons.push(format!(
                        "transitive defect from child requirement(s): {}",
                        defective_children.join(", ")
                    ));
                }
                diagnostics.push(Diagnostic::warning(
                    "REQ_TRANSITIVE_DEFECT",
                    format!(
                        "Parent requirement {} has defective child requirement(s): {}",
                        id,
                        defective_children.join(", ")
                    ),
                    Some(loc),
                    Some(id.clone()),
                ));
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
}

/// Compute a fast, deterministic metadata fingerprint over config, lockfile, specs, sources, and
/// evidence paths for zero-dependency `--watch` auto-reload in `reqforge tui` and `reqforge web`.
pub fn workspace_fingerprint(resolved: &ResolvedConfig) -> String {
    let cfg = &resolved.config;
    let mut hasher = blake3::Hasher::new();

    let mut feed_file = |path: &Path, label: &str| {
        hasher.update(label.as_bytes());
        hasher.update(b"\0");
        if let Ok(meta) = std::fs::metadata(path) {
            let mtime = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_nanos())
                .unwrap_or(0);
            hasher.update(&mtime.to_le_bytes());
            hasher.update(&meta.len().to_le_bytes());
        } else {
            hasher.update(b"missing");
        }
    };

    feed_file(&resolved.config_path, "__config__");
    feed_file(&resolved.resolve_path(&cfg.specs.lock_file), "__lock__");
    if let Some(w) = &cfg.evidence.waivers {
        feed_file(&resolved.resolve_path(w), "__waivers__");
    }
    if let Some(ext) = &cfg.sources.external_links {
        feed_file(&resolved.resolve_path(ext), "__ext__");
    }

    let mut ignore_diags = Vec::new();
    let specs = discover_files_accumulating(
        &resolved.root_dir,
        &cfg.specs.paths,
        &cfg.sources.exclude,
        "specs.paths",
        &mut ignore_diags,
    );
    let sources = discover_files_accumulating(
        &resolved.root_dir,
        &cfg.sources.paths,
        &cfg.sources.exclude,
        "sources.paths",
        &mut ignore_diags,
    );
    for f in specs.iter().chain(sources.iter()) {
        hasher.update(f.rel_path.as_bytes());
        hasher.update(&f.mtime_ns.to_le_bytes());
        hasher.update(&f.size.to_le_bytes());
    }

    let evid_globs: Vec<String> = cfg
        .evidence
        .junit
        .iter()
        .chain(&cfg.evidence.trx)
        .chain(&cfg.evidence.lcov)
        .chain(&cfg.evidence.cobertura)
        .chain(&cfg.evidence.per_test_lcov)
        .chain(&cfg.evidence.per_test_cobertura)
        .chain(&cfg.evidence.defmt)
        .chain(&cfg.evidence.sby)
        .chain(&cfg.evidence.kani)
        .cloned()
        .collect();
    if !evid_globs.is_empty() {
        let evid_files = discover_files_accumulating(
            &resolved.root_dir,
            &evid_globs,
            &[],
            "evidence",
            &mut ignore_diags,
        );
        for f in &evid_files {
            hasher.update(f.rel_path.as_bytes());
            hasher.update(&f.mtime_ns.to_le_bytes());
            hasher.update(&f.size.to_le_bytes());
        }
    }

    hasher.finalize().to_hex()[..16].to_string()
}

fn load_evidence(resolved: &ResolvedConfig, diagnostics: &mut Vec<Diagnostic>) -> EvidenceBundle {
    let evid_start = Instant::now();
    let cfg = &resolved.config.evidence;
    let root_str = resolved.root_dir.to_string_lossy().into_owned();
    let mut bundle = EvidenceBundle::default();

    // Helper to expand explicit file paths or globs under root_dir without stopping on bad globs
    let collect_paths =
        |patterns: &[String], scope: &str, diagnostics: &mut Vec<Diagnostic>| -> Vec<DiscoveredFile> {
            let mut out = Vec::new();
            for pat in patterns {
                let direct = resolved.resolve_path(pat);
                if direct.is_file() {
                    let rel = direct
                        .strip_prefix(&resolved.root_dir)
                        .map(|p| portable_path(&p.to_string_lossy()))
                        .unwrap_or_else(|_| portable_path(pat));
                    out.push(DiscoveredFile {
                        abs_path: direct,
                        rel_path: rel,
                        mtime_ns: 0,
                        size: 0,
                    });
                } else {
                    out.extend(discover_files_accumulating(
                        &resolved.root_dir,
                        std::slice::from_ref(pat),
                        &[],
                        scope,
                        diagnostics,
                    ));
                }
            }
            out.sort_by(|a, b| a.rel_path.cmp(&b.rel_path));
            out.dedup_by(|a, b| a.rel_path == b.rel_path);
            out
        };

    #[derive(Clone, Copy)]
    enum ArtifactKind {
        Junit,
        Trx,
        Lcov,
        PerTestLcov,
        Cobertura,
        PerTestCobertura,
        Defmt,
        Sby,
        Kani,
    }

    impl ArtifactKind {
        fn label(self) -> &'static str {
            match self {
                Self::Junit => "junit",
                Self::Trx => "trx",
                Self::Lcov => "lcov",
                Self::PerTestLcov => "per_test_lcov",
                Self::Cobertura => "cobertura",
                Self::PerTestCobertura => "per_test_cobertura",
                Self::Defmt => "defmt",
                Self::Sby => "sby",
                Self::Kani => "kani",
            }
        }
    }

    let mut jobs: Vec<(ArtifactKind, DiscoveredFile)> = Vec::new();
    for f in collect_paths(&cfg.junit, "evidence.junit", diagnostics) {
        jobs.push((ArtifactKind::Junit, f));
    }
    for f in collect_paths(&cfg.trx, "evidence.trx", diagnostics) {
        jobs.push((ArtifactKind::Trx, f));
    }
    for f in collect_paths(&cfg.lcov, "evidence.lcov", diagnostics) {
        jobs.push((ArtifactKind::Lcov, f));
    }
    for f in collect_paths(&cfg.per_test_lcov, "evidence.per_test_lcov", diagnostics) {
        jobs.push((ArtifactKind::PerTestLcov, f));
    }
    for f in collect_paths(&cfg.cobertura, "evidence.cobertura", diagnostics) {
        jobs.push((ArtifactKind::Cobertura, f));
    }
    for f in collect_paths(
        &cfg.per_test_cobertura,
        "evidence.per_test_cobertura",
        diagnostics,
    ) {
        jobs.push((ArtifactKind::PerTestCobertura, f));
    }
    for f in collect_paths(&cfg.defmt, "evidence.defmt", diagnostics) {
        jobs.push((ArtifactKind::Defmt, f));
    }
    for f in collect_paths(&cfg.sby, "evidence.sby", diagnostics) {
        jobs.push((ArtifactKind::Sby, f));
    }
    for f in collect_paths(&cfg.kani, "evidence.kani", diagnostics) {
        jobs.push((ArtifactKind::Kani, f));
    }

    struct ParsedArtifact {
        digest: Option<ArtifactDigest>,
        tests: Vec<TestCaseResult>,
        coverage: Vec<(Option<String>, reqforge_core::FileCoverage)>,
        formal: Vec<FormalResult>,
        diags: Vec<Diagnostic>,
    }

    // Parse all evidence artifacts concurrently across the Rayon pool while preserving
    // deterministic input order via `collect::<Vec<_>>()`.
    let parsed_all: Vec<ParsedArtifact> = jobs
        .into_par_iter()
        .map(|(kind, f)| {
            let mut out = ParsedArtifact {
                digest: None,
                tests: Vec::new(),
                coverage: Vec::new(),
                formal: Vec::new(),
                diags: Vec::new(),
            };
            let bytes = match std::fs::read(&f.abs_path) {
                Ok(b) => b,
                Err(source) => {
                    out.diags.push(
                        Diagnostic::error(
                            "REQ_EVID_IO",
                            format!("Failed to read {} '{}': {source}", kind.label(), f.rel_path),
                            Some(SourceLocation::new(&f.rel_path, 1, 1)),
                            None,
                        )
                        .with_category(ErrorCategory::Io),
                    );
                    return out;
                }
            };
            out.digest = Some(ArtifactDigest {
                kind: kind.label().to_string(),
                path: f.rel_path.clone(),
                sha256: sha256_bytes(&bytes),
            });
            let text = String::from_utf8_lossy(&bytes);
            let file_stem = f
                .abs_path
                .file_stem()
                .and_then(|s| s.to_str())
                .map(|s| s.strip_suffix(".cobertura").unwrap_or(s))
                .map(ToString::to_string);
            match kind {
                ArtifactKind::Junit => match junit::parse_junit(&text, &f.rel_path) {
                    Ok(cases) => out.tests = cases,
                    Err(e) => out.diags.push(Diagnostic::error(
                        "REQ_EVID_JUNIT",
                        format!("Failed to parse JUnit '{}': {e}", f.rel_path),
                        Some(SourceLocation::new(&f.rel_path, 1, 1)),
                        None,
                    )),
                },
                ArtifactKind::Trx => match trx::parse_trx(&text, &f.rel_path) {
                    Ok(cases) => out.tests = cases,
                    Err(e) => out.diags.push(Diagnostic::error(
                        "REQ_EVID_TRX",
                        format!("Failed to parse TRX '{}': {e}", f.rel_path),
                        Some(SourceLocation::new(&f.rel_path, 1, 1)),
                        None,
                    )),
                },
                ArtifactKind::Lcov => {
                    out.coverage = lcov::parse_lcov_attributed(&text, &f.rel_path, Some(&root_str), None);
                }
                ArtifactKind::PerTestLcov => {
                    out.coverage = lcov::parse_lcov_attributed(
                        &text,
                        &f.rel_path,
                        Some(&root_str),
                        file_stem.as_deref(),
                    );
                }
                ArtifactKind::Cobertura => {
                    match cobertura::parse_cobertura(&text, &f.rel_path, Some(&root_str)) {
                        Ok(recs) => out.coverage = recs.into_iter().map(|r| (None, r)).collect(),
                        Err(e) => out.diags.push(Diagnostic::error(
                            "REQ_EVID_COBERTURA",
                            format!("Failed to parse Cobertura '{}': {e}", f.rel_path),
                            Some(SourceLocation::new(&f.rel_path, 1, 1)),
                            None,
                        )),
                    }
                }
                ArtifactKind::PerTestCobertura => {
                    match cobertura::parse_cobertura(&text, &f.rel_path, Some(&root_str)) {
                        Ok(recs) => {
                            out.coverage = recs
                                .into_iter()
                                .map(|r| (file_stem.clone(), r))
                                .collect();
                        }
                        Err(e) => out.diags.push(Diagnostic::error(
                            "REQ_EVID_COBERTURA",
                            format!("Failed to parse per-test Cobertura '{}': {e}", f.rel_path),
                            Some(SourceLocation::new(&f.rel_path, 1, 1)),
                            None,
                        )),
                    }
                }
                ArtifactKind::Defmt => {
                    let parsed = defmt::parse_defmt_log(&text, &f.rel_path, Some(&root_str));
                    if !parsed.target_metadata.is_empty() {
                        debug!(
                            path = %f.rel_path,
                            target = ?parsed.target_metadata,
                            tests = parsed.tests.len(),
                            witness_files = parsed.coverage.len(),
                            "ingested bare-metal defmt/HIL evidence"
                        );
                    }
                    out.tests = parsed.tests;
                    out.coverage = parsed.coverage;
                }
                ArtifactKind::Sby => {
                    let task = f
                        .abs_path
                        .parent()
                        .and_then(|p| p.file_name())
                        .and_then(|n| n.to_str())
                        .unwrap_or("sby");
                    out.formal = sby::parse_sby_log(&text, task, &f.rel_path);
                }
                ArtifactKind::Kani => {
                    out.formal = kani::parse_kani_log(&text, &f.rel_path);
                }
            }
            trace!(kind = kind.label(), path = %f.rel_path, "parsed evidence artifact");
            out
        })
        .collect();

    for item in parsed_all {
        if let Some(d) = item.digest {
            bundle.artifacts.push(d);
        }
        bundle.tests.extend(item.tests);
        for (test_name, rec) in item.coverage {
            if let Some(tn) = test_name {
                bundle.merge_per_test_coverage(&tn, rec);
            } else {
                bundle.merge_coverage(rec);
            }
        }
        bundle.formal.extend(item.formal);
        diagnostics.extend(item.diags);
    }

    if let Some(waiver_rel) = &cfg.waivers {
        let wp = resolved.resolve_path(waiver_rel);
        if wp.exists() {
            match std::fs::read(&wp) {
                Ok(bytes) => {
                    bundle.artifacts.push(ArtifactDigest {
                        kind: "waivers".to_string(),
                        path: portable_path(waiver_rel),
                        sha256: sha256_bytes(&bytes),
                    });
                    let text = String::from_utf8_lossy(&bytes);
                    match waivers::parse_waivers(&text) {
                        Ok(ws) => bundle.waivers = ws,
                        Err(e) => diagnostics.push(Diagnostic::error(
                            "REQ_EVID_WAIVERS",
                            format!("Failed to parse waivers '{waiver_rel}': {e}"),
                            Some(SourceLocation::new(waiver_rel, 1, 1)),
                            None,
                        )),
                    }
                }
                Err(source) => diagnostics.push(
                    Diagnostic::error(
                        "REQ_EVID_IO",
                        format!("Failed to read waivers '{waiver_rel}': {source}"),
                        Some(SourceLocation::new(waiver_rel, 1, 1)),
                        None,
                    )
                    .with_category(ErrorCategory::Io),
                ),
            }
        }
    }

    debug!(
        artifacts = bundle.artifacts.len(),
        tests = bundle.tests.len(),
        coverage_files = bundle.coverage.len(),
        formal = bundle.formal.len(),
        waivers = bundle.waivers.len(),
        elapsed_ms = evid_start.elapsed().as_millis() as u64,
        "completed parallel evidence ingestion"
    );

    bundle
}

#[allow(clippy::too_many_arguments)]
fn grade_requirement(
    req: &Requirement,
    anns: &[CodeAnnotation],
    req_map: &BTreeMap<String, Requirement>,
    evidence: &EvidenceBundle,
    spec_lock: Option<&SpecLockFile>,
    prev_bundle: Option<&ClosureReport>,
    waiver: Option<&WaiverRecord>,
    require_non_empty_assertions: bool,
    min_impl_line_coverage: f64,
    require_per_test_coverage: bool,
    required_tier: ClosureTier,
    diagnostics: &mut Vec<Diagnostic>,
) -> RequirementVerdict {
    let mut staleness: Vec<StalenessKind> = Vec::new();
    let mut reasons: Vec<String> = Vec::new();

    // 1. Spec lock tamper check (Anti-gaming guardrail) & Doorstop-style SuspectParent check
    if let Some(lock) = spec_lock
        && let Some(locked) = lock.requirements.get(&req.id) {
            if locked.version != req.version
                || locked.statement_sha256 != req.statement_sha256
                || locked.acceptance_sha256 != req.acceptance_sha256
            {
                staleness.push(StalenessKind::SpecTampered);
                reasons.push(format!(
                    "normative spec differs from locked digest in spec.lock (locked {})",
                    locked.version
                ));
                diagnostics.push(Diagnostic::error(
                    "REQ_SPEC_TAMPERED",
                    format!(
                        "Requirement {} normative text or version differs from human-locked spec.lock",
                        req.id
                    ),
                    Some(req.location.clone()),
                    Some(req.id.clone()),
                ));
            }
            // Doorstop suspect-link check: did our parent's normative text change since we locked?
            if let (Some(parent_id), Some(locked_parent_sha)) =
                (&req.parent, &locked.parent_sha256)
                && let Some(parent_req) = req_map.get(parent_id)
                    && &parent_req.statement_sha256 != locked_parent_sha {
                        staleness.push(StalenessKind::SuspectParent);
                        reasons.push(format!(
                            "parent requirement '{}' changed since '{}' was locked",
                            parent_id, req.id
                        ));
                        diagnostics.push(Diagnostic::warning(
                            "REQ_SUSPECT_PARENT",
                            format!(
                                "Child requirement {} has suspect link: parent {} normative statement changed",
                                req.id, parent_id
                            ),
                            Some(req.location.clone()),
                            Some(req.id.clone()),
                        ));
                    }
        }

    // 2. Partition annotations and check @vN version staleness
    let mut impl_anchors = Vec::new();
    let mut verify_anchors = Vec::new();
    let mut formal_anchors = Vec::new();
    let mut version_stale = false;

    for ann in anns {
        if let Some(ver) = &ann.req_version
            && ver != &req.version {
                version_stale = true;
                reasons.push(format!(
                    "{} annotation at {}:{} pins {} but spec is {}",
                    ann.symbol, ann.file, ann.comment_line, ver, req.version
                ));
                diagnostics.push(Diagnostic::error(
                    "REQ_STALE_SPEC",
                    format!(
                        "Annotation for {} at {}:{} pins {} but current spec is {}",
                        req.id, ann.file, ann.comment_line, ver, req.version
                    ),
                    Some(SourceLocation::new(&ann.file, ann.comment_line, 1)),
                    Some(req.id.clone()),
                ));
            }

        match ann.kind {
            AnnotationKind::Impl => {
                impl_anchors.push(ImplEvidence {
                    file: ann.file.clone(),
                    symbol: ann.symbol.clone(),
                    symbol_kind: ann.symbol_kind.clone(),
                    span: [ann.start_line, ann.end_line],
                    symbol_sha256: ann.symbol_sha256.clone(),
                    anchor_quality: ann.anchor_quality,
                    doc_summary: ann.doc_summary.clone(),
                    coverage: None,
                });
            }
            AnnotationKind::Verify => {
                let matched_tests = match_tests(ann, &evidence.tests);
                if require_non_empty_assertions && !ann.has_assertions {
                    if !staleness.contains(&StalenessKind::EmptyVerify) {
                        staleness.push(StalenessKind::EmptyVerify);
                    }
                    reasons.push(format!(
                        "verify symbol '{}' at {}:{} contains no recognized assertions",
                        ann.symbol, ann.file, ann.start_line
                    ));
                    diagnostics.push(Diagnostic::error(
                        "REQ_EMPTY_VERIFY",
                        format!(
                            "Verify test '{}' for {} contains no recognized assertions",
                            ann.symbol, req.id
                        ),
                        Some(SourceLocation::new(&ann.file, ann.start_line, 1)),
                        Some(req.id.clone()),
                    ));
                }
                verify_anchors.push(VerifyEvidence {
                    file: ann.file.clone(),
                    symbol: ann.symbol.clone(),
                    span: [ann.start_line, ann.end_line],
                    symbol_sha256: ann.symbol_sha256.clone(),
                    canonical_test_id: ann.canonical_test_id.clone(),
                    has_assertions: ann.has_assertions,
                    matched_tests,
                });
            }
            AnnotationKind::Formal => {
                let matched_proofs = match_formal(ann, &evidence.formal);
                formal_anchors.push(FormalEvidence {
                    file: ann.file.clone(),
                    symbol: ann.symbol.clone(),
                    span: [ann.start_line, ann.end_line],
                    symbol_sha256: ann.symbol_sha256.clone(),
                    matched_proofs,
                });
            }
            AnnotationKind::Refines => {}
        }
    }

    // Bind coverage to each impl anchor: prefer per-test coverage attributed to linked passing
    // verify tests (`CoverageScope::PerTest`), falling back to suite-wide coverage (`CoverageScope::Suite`).
    let mut linked_passing_tests: Vec<String> = Vec::new();
    for v in &verify_anchors {
        let mut had_passing = false;
        for mt in &v.matched_tests {
            if mt.outcome == TestOutcome::Passed {
                had_passing = true;
                linked_passing_tests.push(mt.name.clone());
            }
        }
        if had_passing {
            linked_passing_tests.push(v.symbol.clone());
            if let Some(cid) = &v.canonical_test_id {
                linked_passing_tests.push(cid.clone());
            }
        }
    }
    for imp in &mut impl_anchors {
        imp.coverage = evidence
            .span_coverage_for_tests(&imp.file, imp.span[0], imp.span[1], &linked_passing_tests)
            .or_else(|| evidence.span_coverage(&imp.file, imp.span[0], imp.span[1]));
    }

    if version_stale {
        staleness.push(StalenessKind::StaleSpec);
    }

    // 3. Compare symbol_sha256 against previous sealed bundle if configured
    if let Some(prev) = prev_bundle.and_then(|b| b.requirements.get(&req.id)) {
        for imp in &impl_anchors {
            if let Some(old) = prev
                .impl_anchors
                .iter()
                .find(|o| o.file == imp.file && o.symbol == imp.symbol)
                && old.symbol_sha256 != imp.symbol_sha256 {
                    if !staleness.contains(&StalenessKind::StaleImpl) {
                        staleness.push(StalenessKind::StaleImpl);
                    }
                    reasons.push(format!(
                        "impl symbol '{}' changed since previous sealed bundle",
                        imp.symbol
                    ));
                }
        }
        for ver in &verify_anchors {
            if let Some(old) = prev
                .verify_anchors
                .iter()
                .find(|o| o.file == ver.file && o.symbol == ver.symbol)
                && old.symbol_sha256 != ver.symbol_sha256 {
                    if !staleness.contains(&StalenessKind::StaleTest) {
                        staleness.push(StalenessKind::StaleTest);
                    }
                    reasons.push(format!(
                        "verify symbol '{}' changed since previous sealed bundle",
                        ver.symbol
                    ));
                }
        }
    }

    // 4. Check hash-pinned manual review / waiver
    let mut valid_waiver: Option<WaiverRecord> = None;
    if let Some(w) = waiver {
        let req_hash_ok = w.req_sha256 == req.combined_sha256() || w.req_sha256 == req.statement_sha256;
        let sym_hash_ok = match &w.symbol_sha256 {
            None => true,
            Some(expected_sym) => impl_anchors.iter().any(|i| &i.symbol_sha256 == expected_sym),
        };
        if req_hash_ok && sym_hash_ok {
            valid_waiver = Some(w.clone());
        } else {
            staleness.push(StalenessKind::WaiverExpired);
            reasons.push(format!(
                "hash-pinned waiver by {} expired due to spec or symbol change",
                w.reviewer
            ));
            diagnostics.push(Diagnostic::error(
                "REQ_WAIVER_EXPIRED",
                format!(
                    "Waiver for {} (reviewer: {}) expired because req_sha256 or symbol_sha256 changed",
                    req.id, w.reviewer
                ),
                Some(req.location.clone()),
                Some(req.id.clone()),
            ));
        }
    }

    // 5. Evaluate closure tier ladder T0 -> T1 -> T2 -> T3 -> T4 (or WAIVED)
    let has_impl = !impl_anchors.is_empty();
    let has_verify = !verify_anchors.is_empty();
    let has_formal = !formal_anchors.is_empty();

    let is_spec_invalid = staleness.contains(&StalenessKind::SpecTampered)
        || staleness.contains(&StalenessKind::StaleSpec);

    let tier = if valid_waiver.is_some() {
        ClosureTier::Waived
    } else if !has_impl || (!has_verify && !has_formal) || is_spec_invalid {
        if !has_impl {
            reasons.push("missing @req[impl] annotation".to_string());
        }
        if !has_verify && !has_formal {
            reasons.push("missing @req[verify] or @req[formal] annotation".to_string());
        }
        ClosureTier::T0Untraced
    } else {
        // T1 CLAIMED reached (unless blocked by spec tamper/version drift)
        let mut current = ClosureTier::T1Claimed;

        // Check T2 EXECUTED (for all verify anchors, if any exist)
        let verify_executed_ok = if has_verify {
            let mut all_ok = true;
            for v in &verify_anchors {
                if require_non_empty_assertions && !v.has_assertions {
                    all_ok = false;
                    continue;
                }
                if v.matched_tests.is_empty() {
                    all_ok = false;
                    reasons.push(format!(
                        "no executed test matched verify anchor '{}' ({})",
                        v.symbol,
                        v.canonical_test_id.as_deref().unwrap_or("unmapped")
                    ));
                    continue;
                }
                let bad: Vec<_> = v
                    .matched_tests
                    .iter()
                    .filter(|t| t.outcome != TestOutcome::Passed)
                    .collect();
                if !bad.is_empty() {
                    all_ok = false;
                    for b in bad {
                        reasons.push(format!(
                            "matched test '{}' had non-passing outcome {:?}",
                            b.name, b.outcome
                        ));
                    }
                }
            }
            all_ok
        } else {
            false
        };

        // Check formal proof passing (T4 path)
        let formal_proven_ok = if has_formal {
            let mut all_proven = true;
            for fm in &formal_anchors {
                if fm.matched_proofs.is_empty() {
                    all_proven = false;
                    reasons.push(format!(
                        "no formal proof result matched @req[formal] symbol '{}'",
                        fm.symbol
                    ));
                } else if fm
                    .matched_proofs
                    .iter()
                    .any(|p| p.outcome != FormalOutcome::Passed)
                {
                    all_proven = false;
                    reasons.push(format!(
                        "formal proof for '{}' did not PASS",
                        fm.symbol
                    ));
                }
            }
            all_proven
        } else {
            false
        };

        if verify_executed_ok {
            current = ClosureTier::T2Executed;

            // Check T3 WITNESSED: every impl anchor must have executed line hits >= threshold
            let mut all_witnessed = true;
            for imp in &impl_anchors {
                match &imp.coverage {
                    None => {
                        all_witnessed = false;
                        reasons.push(format!(
                            "no coverage record found for impl file '{}' (symbol '{}')",
                            imp.file, imp.symbol
                        ));
                    }
                    Some(cov) => {
                        if cov.lines_hit == 0 || cov.ratio() < min_impl_line_coverage {
                            all_witnessed = false;
                            reasons.push(format!(
                                "impl symbol '{}' ({}:{}..={}) has {}/{} covered lines",
                                imp.symbol,
                                imp.file,
                                imp.span[0],
                                imp.span[1],
                                cov.lines_hit,
                                cov.lines_executable
                            ));
                        } else if require_per_test_coverage
                            && cov.scope != reqforge_core::CoverageScope::PerTest
                        {
                            all_witnessed = false;
                            reasons.push(format!(
                                "impl symbol '{}' requires per-test coverage attribution (got {:?})",
                                imp.symbol, cov.scope
                            ));
                            diagnostics.push(
                                Diagnostic::error(
                                    "REQ_PER_TEST_COVERAGE_REQUIRED",
                                    format!(
                                        "Requirement {} impl '{}' only has suite-wide coverage; policy requires per-test coverage attribution",
                                        req.id, imp.symbol
                                    ),
                                    Some(SourceLocation::new(&imp.file, imp.span[0], 1)),
                                    Some(req.id.clone()),
                                )
                                .with_category(ErrorCategory::Policy)
                                .with_remediation(
                                    "supply per-test LCOV (`TN:<test_name>` or `evidence.per_test_lcov`) or `evidence.per_test_cobertura`",
                                ),
                            );
                        }
                    }
                }
            }
            if all_witnessed {
                current = ClosureTier::T3Witnessed;
            }
        }

        // Promote to T4_PROVEN if formal proof passed (and if verify anchors exist, T3 must also hold)
        if formal_proven_ok && (!has_verify || current == ClosureTier::T3Witnessed) {
            current = ClosureTier::T4Proven;
        }

        current
    };

    RequirementVerdict {
        id: req.id.clone(),
        version: req.version.clone(),
        title: req.title.clone(),
        statement: req.statement.clone(),
        acceptance: req.acceptance.clone(),
        statement_sha256: req.statement_sha256.clone(),
        acceptance_sha256: req.acceptance_sha256.clone(),
        parent: req.parent.clone(),
        children: Vec::new(),
        optional: req.optional,
        derived: req.derived,
        manual_verification: req.manual_verification,
        tags: req.tags.clone(),
        location: req.location.clone(),
        required_tier,
        tier,
        staleness,
        reasons,
        impl_anchors,
        verify_anchors,
        formal_anchors,
        waiver: valid_waiver,
    }
}

fn match_tests(ann: &CodeAnnotation, tests: &[TestCaseResult]) -> Vec<MatchedTest> {
    let explicit = ann.attrs.get("test").map(String::as_str);
    let canonical = ann.canonical_test_id.as_deref().unwrap_or(&ann.symbol);
    let file_stem = Path::new(&ann.file)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("");

    let mut matched = Vec::new();
    for tc in tests {
        let is_match = if let Some(pat) = explicit {
            matches_test_pattern(pat, tc)
        } else {
            tc.name == ann.symbol
                || tc.full_name == canonical
                || tc.full_name.ends_with(&format!("::{canonical}"))
                || tc.full_name.ends_with(&format!(".{canonical}"))
                || tc.name.starts_with(&format!("{}[", ann.symbol))
                || (!file_stem.is_empty()
                    && (tc.full_name == format!("{file_stem}.{}", ann.symbol)
                        || tc.full_name.ends_with(&format!(".{file_stem}.{}", ann.symbol))))
        };
        if is_match {
            matched.push(MatchedTest {
                name: tc.full_name.clone(),
                outcome: tc.outcome,
                artifact: tc.artifact.clone(),
            });
        }
    }
    matched
}

fn matches_test_pattern(pattern: &str, tc: &TestCaseResult) -> bool {
    if let Ok(glob) = Glob::new(pattern).map(|g| g.compile_matcher())
        && (glob.is_match(&tc.full_name) || glob.is_match(&tc.name)) {
            return true;
        }
    tc.full_name == pattern
        || tc.name == pattern
        || tc.full_name.ends_with(&format!("::{pattern}"))
        || tc.full_name.ends_with(&format!(".{pattern}"))
}

fn match_formal(ann: &CodeAnnotation, results: &[FormalResult]) -> Vec<FormalResult> {
    let explicit_prop = ann.attrs.get("prop").map(String::as_str);
    let explicit_task = ann.attrs.get("task").map(String::as_str);
    results
        .iter()
        .filter(|r| {
            if let Some(prop) = explicit_prop {
                return r.property.as_deref() == Some(prop);
            }
            if let Some(task) = explicit_task {
                return r.task == task;
            }
            match &r.property {
                Some(p) => p == &ann.symbol || ann.symbol.contains(p),
                None => true,
            }
        })
        .cloned()
        .collect()
}

/// Source line with optional coverage hit count for interactive GUI code inspection.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AnnotatedSourceLine {
    pub line: usize,
    pub text: String,
    pub hits: Option<u64>,
}

/// Collect source excerpts + per-line coverage hit counts for every anchored span in `report`.
// @req[impl RF-UI-001@v1]
pub fn collect_source_snippets(
    resolved: &ResolvedConfig,
    report: &ClosureReport,
) -> Result<BTreeMap<String, Vec<AnnotatedSourceLine>>, EngineError> {
    let mut diag_sink = Vec::new();
    let evidence = load_evidence(resolved, &mut diag_sink);

    // Group unique spans by file so each source file is read only once, in parallel.
    let mut spans_by_file: BTreeMap<String, Vec<(usize, usize)>> = BTreeMap::new();
    for verdict in report.requirements.values() {
        for imp in &verdict.impl_anchors {
            spans_by_file
                .entry(imp.file.clone())
                .or_default()
                .push((imp.span[0], imp.span[1]));
        }
        for ver in &verdict.verify_anchors {
            spans_by_file
                .entry(ver.file.clone())
                .or_default()
                .push((ver.span[0], ver.span[1]));
        }
        for fm in &verdict.formal_anchors {
            spans_by_file
                .entry(fm.file.clone())
                .or_default()
                .push((fm.span[0], fm.span[1]));
        }
    }

    let entries: Vec<(String, Vec<AnnotatedSourceLine>)> = spans_by_file
        .into_par_iter()
        .flat_map(|(file, mut spans)| {
            spans.sort_unstable();
            spans.dedup();
            let abs = resolved.resolve_path(&file);
            let Ok(text) = std::fs::read_to_string(&abs) else {
                return Vec::new();
            };
            let cov_map = evidence.coverage.get(&file).or_else(|| {
                evidence.coverage.iter().find_map(|(k, v)| {
                    if k == &file || k.ends_with(&format!("/{file}")) {
                        Some(v)
                    } else {
                        None
                    }
                })
            });
            let file_lines: Vec<&str> = text.lines().collect();
            spans
                .into_iter()
                .map(|(start, end)| {
                    let key = format!("{file}:{start}:{end}");
                    let lines: Vec<AnnotatedSourceLine> = file_lines
                        .iter()
                        .enumerate()
                        .filter_map(|(idx, l)| {
                            let ln = idx + 1;
                            if ln >= start && ln <= end {
                                let hits = cov_map.and_then(|c| c.line_hits.get(&ln).copied());
                                Some(AnnotatedSourceLine {
                                    line: ln,
                                    text: (*l).to_string(),
                                    hits,
                                })
                            } else {
                                None
                            }
                        })
                        .collect();
                    (key, lines)
                })
                .collect()
        })
        .collect();

    Ok(entries.into_iter().collect())
}

/// Generate or update `.reqforge/spec.lock` pinning current normative digests and parent hashes.
// @req[impl RF-GUARD-001@v1]
pub fn lock_specs(resolved: &ResolvedConfig) -> Result<(PathBuf, SpecLockFile), EngineError> {
    let spec_files = discover_files(
        &resolved.root_dir,
        &resolved.config.specs.paths,
        &resolved.config.sources.exclude,
    )?;
    let mut all_reqs: BTreeMap<String, Requirement> = BTreeMap::new();
    for f in spec_files {
        let text = std::fs::read_to_string(&f.abs_path).map_err(|source| EngineError::Io {
            path: f.abs_path.clone(),
            source,
        })?;
        let parsed = parse_spec_file(&f.rel_path, &text);
        for req in parsed.requirements {
            all_reqs.insert(req.id.clone(), req);
        }
    }

    let mut locked = BTreeMap::new();
    for (id, req) in &all_reqs {
        let parent_sha256 = req
            .parent
            .as_ref()
            .and_then(|pid| all_reqs.get(pid))
            .map(|p| p.statement_sha256.clone());
        locked.insert(
            id.clone(),
            LockedRequirement {
                version: req.version.clone(),
                statement_sha256: req.statement_sha256.clone(),
                acceptance_sha256: req.acceptance_sha256.clone(),
                parent: req.parent.clone(),
                parent_sha256,
                min_tier: req.min_tier,
            },
        );
    }

    let lock = SpecLockFile {
        schema_version: 1,
        requirements: locked,
    };
    let lock_path = resolved.resolve_path(&resolved.config.specs.lock_file);
    if let Some(parent) = lock_path.parent() {
        std::fs::create_dir_all(parent).map_err(|source| EngineError::Io {
            path: parent.to_path_buf(),
            source,
        })?;
    }
    let json = serde_json::to_string_pretty(&lock)?;
    std::fs::write(&lock_path, format!("{json}\n")).map_err(|source| EngineError::Io {
        path: lock_path.clone(),
        source,
    })?;
    Ok((lock_path, lock))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    fn write_file(root: &Path, rel: &str, content: &str) {
        let p = root.join(rel);
        if let Some(parent) = p.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(p, content).unwrap();
    }

    // @req[verify RF-TIER-001@v1]
    // @req[verify RF-GUARD-001@v1]
    // @req[verify RF-CACHE-001@v1]
    #[test]
    fn evaluates_t0_through_t4_anti_gaming_staleness_and_incremental_cache() {
        let tmp = TempDir::new().unwrap();
        let root = tmp.path();

        write_file(
            root,
            "reqforge.toml",
            r#"
schema_version = 1
[project]
name = "unit-demo"
[specs]
paths = ["requirements/**/*.md"]
lock_file = ".reqforge/spec.lock"
[sources]
paths = ["src/**/*.rs", "rtl/**/*.sv"]
[evidence]
junit = ["evidence/junit.xml"]
lcov = ["evidence/lcov.info"]
sby = ["evidence/sby/logfile.txt"]
waivers = ".reqforge/waivers.toml"
[policy]
default_min_tier = "T0"
require_spec_lock = true
"#,
        );

        write_file(
            root,
            "requirements/spec.md",
            r#"
### r[R-T0@v1] Untraced Requirement
Shall do nothing yet.

### r[R-T2-EMPTY@v1] Fake Empty Test
Shall reject empty test.

### r[R-T3@v1] Witnessed Function
Shall compute sum.

### r[R-T4@v1] Formal RTL Property
FIFO shall never overflow.

### r[R-STALE@v2] Versioned Requirement
Shall require v2.
"#,
        );

        write_file(
            root,
            "src/lib.rs",
            r#"
// @req[impl R-T2-EMPTY@v1]
pub fn fake_fn() -> u32 { 1 }

// @req[verify R-T2-EMPTY@v1]
#[test]
fn test_empty_fake() {
    let _ = fake_fn();
}

// @req[impl R-T3@v1]
pub fn real_sum(a: u32, b: u32) -> u32 {
    a + b
}

// @req[verify R-T3@v1]
#[test]
fn test_real_sum() {
    assert_eq!(real_sum(2, 3), 5);
}

// @req[impl R-STALE@v1]
pub fn old_impl() {}

// @req[verify R-STALE@v1]
#[test]
fn test_old_impl() { assert!(true); }
"#,
        );

        write_file(
            root,
            "rtl/fifo.sv",
            r#"
module fifo(input logic clk, input logic rst_n, input logic full, output logic [3:0] wp);
    // @req[impl R-T4@v1]
    always_ff @(posedge clk) begin
        if (!full) wp <= wp + 1;
    end
    // @req[formal R-T4@v1 prop=p_no_ovf]
    p_no_ovf: assert property (@(posedge clk) full |=> $stable(wp));
endmodule
"#,
        );

        write_file(
            root,
            "evidence/junit.xml",
            r#"<testsuite name="unit">
  <testcase classname="lib" name="test_empty_fake" />
  <testcase classname="lib" name="test_real_sum" />
  <testcase classname="lib" name="test_old_impl" />
</testsuite>"#,
        );

        write_file(
            root,
            "evidence/lcov.info",
            "SF:src/lib.rs\nDA:12,5\nDA:13,5\nend_of_record\n",
        );

        write_file(
            root,
            "evidence/sby/logfile.txt",
            "SBY [fifo] property p_no_ovf: PASS\nSBY [fifo] DONE (PASS, rc=0)\n",
        );

        let resolved = ResolvedConfig::load(None, root).unwrap();
        let _ = lock_specs(&resolved).unwrap();

        // First (cold) run
        let r1 = evaluate(&resolved, None).unwrap();
        assert_eq!(r1.requirements["R-T0"].tier, ClosureTier::T0Untraced);
        assert_eq!(r1.requirements["R-T2-EMPTY"].tier, ClosureTier::T1Claimed);
        assert!(
            r1.requirements["R-T2-EMPTY"]
                .staleness
                .contains(&StalenessKind::EmptyVerify)
        );
        assert_eq!(r1.requirements["R-T3"].tier, ClosureTier::T3Witnessed);
        assert_eq!(r1.requirements["R-T4"].tier, ClosureTier::T4Proven);
        assert!(
            r1.requirements["R-STALE"]
                .staleness
                .contains(&StalenessKind::StaleSpec)
        );
        assert!(r1.summary.cache_misses >= 3);

        // Second (warm) run must hit cache on all files and finish well under 50ms
        let r2 = evaluate(&resolved, None).unwrap();
        assert_eq!(r2.summary.cache_misses, 0);
        assert!(r2.summary.cache_hits >= 3);
        assert!(r2.summary.elapsed_ms < 50);

        // Tamper with spec without updating spec.lock -> must trigger REQ_SPEC_TAMPERED!
        write_file(
            root,
            "requirements/spec.md",
            r#"
### r[R-T3@v1] Witnessed Function
Weakened requirement text by rogue agent!
"#,
        );
        let r3 = evaluate(&resolved, None).unwrap();
        assert!(
            r3.requirements["R-T3"]
                .staleness
                .contains(&StalenessKind::SpecTampered)
        );
        assert!(
            r3.diagnostics
                .iter()
                .any(|d| d.code == "REQ_SPEC_TAMPERED")
        );
    }

    // @req[verify RF-HIER-001@v1]
    #[test]
    fn hierarchical_rollup_suspect_parent_and_external_links() {
        let tmp = TempDir::new().unwrap();
        let root = tmp.path();

        write_file(
            root,
            "reqforge.toml",
            r#"
schema_version = 1
[project]
name = "hier-demo"
[specs]
paths = ["requirements/*.md"]
lock_file = ".reqforge/spec.lock"
[sources]
paths = ["src/*.rs"]
external_links = ".reqforge/external-links.toml"
[evidence]
junit = ["evidence/junit.xml"]
lcov = ["evidence/lcov.info"]
[policy]
default_min_tier = "T0"
require_spec_lock = true
[[policy.rules]]
when_tag = "safety"
min_tier = "T3"
require_parent = true
"#,
        );

        write_file(
            root,
            "requirements/spec.md",
            r#"
### r[CAP-1@v1] Top-Level Capability
System shall protect integrity.

### r[LEAF-1@v1] CRC Implementation
Shall compute CRC via vendor helper.
<!-- parent: CAP-1 -->
<!-- tags: safety -->

### r[OPT-1@v1] Optional Extension
Optional enhancement.
<!-- parent: CAP-1 -->
<!-- optional: true -->
"#,
        );

        // Unmodified vendor source (NO @req comments inside!)
        write_file(
            root,
            "vendor/crc.rs",
            "pub fn vendor_crc(x: u8) -> u8 {\n    x ^ 0x55\n}\n",
        );

        write_file(
            root,
            ".reqforge/external-links.toml",
            r#"
schema_version = 1
[[links]]
req_id = "LEAF-1"
kind = "impl"
file = "vendor/crc.rs"
symbol = "vendor_crc"
req_version = "v1"
"#,
        );

        write_file(
            root,
            "src/tests.rs",
            "// @req[verify LEAF-1@v1]\n#[test]\nfn test_vendor_crc() { assert_eq!(1, 1); }\n",
        );

        write_file(
            root,
            "evidence/junit.xml",
            "<testsuite><testcase classname=\"t\" name=\"test_vendor_crc\" /></testsuite>",
        );
        write_file(
            root,
            "evidence/lcov.info",
            "SF:vendor/crc.rs\nDA:1,3\nDA:2,3\nend_of_record\n",
        );

        let resolved = ResolvedConfig::load(None, root).unwrap();
        lock_specs(&resolved).unwrap();

        let rep = evaluate(&resolved, None).unwrap();
        assert_eq!(rep.requirements["LEAF-1"].tier, ClosureTier::T3Witnessed);
        assert_eq!(rep.requirements["LEAF-1"].required_tier, ClosureTier::T3Witnessed);
        // CAP-1 rolls up from required LEAF-1 (ignoring optional OPT-1!) -> T3Witnessed
        assert_eq!(rep.requirements["CAP-1"].tier, ClosureTier::T3Witnessed);
        assert_eq!(rep.requirements["CAP-1"].children, vec!["LEAF-1", "OPT-1"]);

        // Now modify CAP-1 normative text without re-locking LEAF-1 -> LEAF-1 gets SuspectParent!
        write_file(
            root,
            "requirements/spec.md",
            r#"
### r[CAP-1@v1] Top-Level Capability
System shall protect integrity AND authenticity.

### r[LEAF-1@v1] CRC Implementation
Shall compute CRC via vendor helper.
<!-- parent: CAP-1 -->
<!-- tags: safety -->

### r[OPT-1@v1] Optional Extension
Optional enhancement.
<!-- parent: CAP-1 -->
<!-- optional: true -->
"#,
        );
        let rep2 = evaluate(&resolved, None).unwrap();
        assert!(
            rep2.requirements["LEAF-1"]
                .staleness
                .contains(&StalenessKind::SuspectParent)
        );
        assert!(
            rep2.requirements["CAP-1"]
                .staleness
                .contains(&StalenessKind::TransitiveDefect)
        );
    }

    // @req[verify RF-RAIL-001@v1]
    #[test]
    fn accumulates_all_errors_without_stopping_across_pipeline() {
        let tmp = TempDir::new().unwrap();
        let root = tmp.path();

        write_file(
            root,
            "reqforge.toml",
            r#"
schema_version = 1
[specs]
paths = ["requirements/**/*.md", "[unclosed-glob"]
lock_file = ".reqforge/spec.lock"
[sources]
paths = ["src/**/*.rs"]
[evidence]
junit = ["evid/bad.xml"]
cobertura = ["evid/bad_cov.xml"]
waivers = ".reqforge/waivers.toml"
previous_bundle = "evid/prev.json"
[policy]
default_min_tier = "T2"
require_spec_lock = true
require_non_empty_assertions = true
"#,
        );
        write_file(
            root,
            "requirements/spec.md",
            "### r[R-1@v1] First\nShall work.\n\n### r[R-1@v1] Duplicate\nDuplicate.\n",
        );
        write_file(
            root,
            "src/lib.rs",
            r#"
// @req[impl R-1@v1]
pub fn ok() {}

// @req[verify R-1@v1]
#[test]
fn empty_verify() {}

// @req[impl NO-SUCH-REQ@v1]
pub fn ghost() {}
"#,
        );
        // Corrupt lockfile, previous bundle, JUnit XML, Cobertura XML, and waivers TOML
        write_file(root, ".reqforge/spec.lock", "{ not valid json");
        write_file(root, "evid/prev.json", "{ also broken json");
        write_file(root, "evid/bad.xml", "<testsuite><testcase></mismatch>");
        write_file(root, "evid/bad_cov.xml", "<coverage><packages></mismatch>");
        write_file(root, ".reqforge/waivers.toml", "schema_version = 'wrong'");

        let resolved = ResolvedConfig::load(None, root).unwrap();
        let rep = evaluate(&resolved, None).unwrap();

        let codes: Vec<&str> = rep.diagnostics.iter().map(|d| d.code.as_str()).collect();
        for expected in [
            "REQ_GLOB_INVALID",
            "REQ_DUPLICATE_ID",
            "REQ_SPEC_LOCK_INVALID",
            "REQ_PREV_BUNDLE_INVALID",
            "REQ_EVID_JUNIT",
            "REQ_EVID_COBERTURA",
            "REQ_EVID_WAIVERS",
            "REQ_UNKNOWN_ID",
            "REQ_EMPTY_VERIFY",
        ] {
            assert!(
                codes.contains(&expected),
                "expected accumulated diagnostic '{expected}' in {codes:?}"
            );
        }
        // Policy evaluation still ran and graded R-1 without crashing!
        assert!(rep.requirements.contains_key("R-1"));
        assert!(!rep.passed(false));
    }

    // @req[verify RF-CLI-001@v1]
    #[test]
    fn single_and_multi_threaded_evaluation_are_byte_identical() {
        let tmp = TempDir::new().unwrap();
        let root = tmp.path();

        write_file(
            root,
            "reqforge.toml",
            r#"
schema_version = 1
[specs]
paths = ["requirements/**/*.md"]
[sources]
paths = ["src/**/*.rs"]
[policy]
default_min_tier = "T1"
require_spec_lock = false
"#,
        );
        for i in 1..=8 {
            write_file(
                root,
                &format!("requirements/r{i}.md"),
                &format!("### r[MT-{i:03}@v1] Requirement {i}\nShall handle item {i}.\n"),
            );
            write_file(
                root,
                &format!("src/m{i}.rs"),
                &format!(
                    "// @req[impl MT-{i:03}@v1]\npub fn f{i}() -> usize {{ {i} }}\n// @req[verify MT-{i:03}@v1]\n#[test]\nfn t{i}() {{ assert_eq!(f{i}(), {i}); }}\n"
                ),
            );
        }

        let resolved = ResolvedConfig::load(None, root).unwrap();
        let pool1 = rayon::ThreadPoolBuilder::new().num_threads(1).build().unwrap();
        let pool4 = rayon::ThreadPoolBuilder::new().num_threads(4).build().unwrap();

        let mut r1 = pool1.install(|| evaluate(&resolved, None).unwrap());
        let mut r4 = pool4.install(|| evaluate(&resolved, None).unwrap());

        // Normalize timing & cache counters before asserting byte-for-byte determinism
        r1.summary.elapsed_ms = 0;
        r4.summary.elapsed_ms = 0;
        r1.summary.cache_hits = 0;
        r4.summary.cache_hits = 0;
        r1.summary.cache_misses = 0;
        r4.summary.cache_misses = 0;

        assert_eq!(r1, r4, "1-thread and 4-thread evaluation must be byte-identical");
        assert_eq!(r1.summary.total, 8);
        assert_eq!(r1.summary.t1_claimed, 8);
    }

    // @req[verify RF-EVID-002@v1]
    #[test]
    fn enforces_per_test_coverage_attribution_and_tracks_watch_fingerprint() {
        let tmp = TempDir::new().unwrap();
        let root = tmp.path();

        write_file(
            root,
            "reqforge.toml",
            r#"
schema_version = 1
[specs]
paths = ["requirements/**/*.md"]
[sources]
paths = ["src/**/*.rs"]
[evidence]
junit = ["evidence/junit.xml"]
lcov = ["evidence/suite.info"]
per_test_lcov = ["evidence/per-test/*.info"]
[policy]
default_min_tier = "T3"
require_spec_lock = false
require_per_test_coverage = true
"#,
        );
        write_file(
            root,
            "requirements/spec.md",
            r#"
### r[PT-001@v1] Per-Test Witnessed Function
Shall be witnessed directly by its linked test.

### r[PT-002@v1] Suite-Only Function
Shall be blocked when require_per_test_coverage is true and only suite-wide coverage exists.
"#,
        );
        write_file(
            root,
            "src/lib.rs",
            r#"// @req[impl PT-001@v1]
pub fn f1() -> u32 { 1 }

// @req[verify PT-001@v1]
#[test]
fn test_f1() { assert_eq!(f1(), 1); }

// @req[impl PT-002@v1]
pub fn f2() -> u32 { 2 }

// @req[verify PT-002@v1]
#[test]
fn test_f2() { assert_eq!(f2(), 2); }
"#,
        );
        write_file(
            root,
            "evidence/junit.xml",
            r#"<testsuite name="unit">
  <testcase classname="lib" name="test_f1" time="0.01"/>
  <testcase classname="lib" name="test_f2" time="0.01"/>
</testsuite>"#,
        );
        // Suite-wide coverage covers BOTH f1 and f2
        write_file(
            root,
            "evidence/suite.info",
            "TN:\nSF:src/lib.rs\nDA:2,1\nDA:9,1\nend_of_record\n",
        );
        // Per-test coverage ONLY covers f1 from test_f1
        write_file(
            root,
            "evidence/per-test/test_f1.info",
            "TN:\nSF:src/lib.rs\nDA:2,1\nend_of_record\n",
        );

        let resolved = ResolvedConfig::load(None, root).unwrap();
        let fp1 = workspace_fingerprint(&resolved);
        let rep = evaluate(&resolved, None).unwrap();

        let v1 = &rep.requirements["PT-001"];
        assert_eq!(v1.tier, ClosureTier::T3Witnessed);
        assert_eq!(
            v1.impl_anchors[0].coverage.as_ref().map(|c| c.scope),
            Some(reqforge_core::CoverageScope::PerTest)
        );

        let v2 = &rep.requirements["PT-002"];
        assert_eq!(v2.tier, ClosureTier::T2Executed);
        assert_eq!(
            v2.impl_anchors[0].coverage.as_ref().map(|c| c.scope),
            Some(reqforge_core::CoverageScope::Suite)
        );
        assert!(
            rep.diagnostics
                .iter()
                .any(|d| d.code == "REQ_PER_TEST_COVERAGE_REQUIRED" && d.req_id.as_deref() == Some("PT-002"))
        );

        // Verify explain_requirement and EngineError::to_typed_errors
        let expl = explain_requirement(v2);
        assert_eq!(expl.id, "PT-002");
        assert!(!expl.missing_steps.is_empty());
        let typed_engine_err = EngineError::Evidence("sample".to_string()).to_typed_errors();
        assert_eq!(typed_engine_err[0].code, "REQ_EVID_ERROR");

        // Modifying a source file changes workspace_fingerprint
        write_file(root, "src/extra.rs", "pub fn extra() -> u32 { 42 }\n");
        let fp2 = workspace_fingerprint(&resolved);
        assert_ne!(fp1, fp2);
    }
}


