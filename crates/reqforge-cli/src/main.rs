use clap::{Parser, Subcommand, ValueEnum};
use reqforge_config::{ConfigError, ResolvedConfig};
use reqforge_core::{
    ClosureReport, ClosureTier, ErrorCategory, MetricsReport, Severity, TypedError, exit_code,
    sort_typed_errors,
};
use reqforge_engine::EngineError;
use reqforge_engine::impact::{compute_impact_from_diff, git_diff_text};
use reqforge_export::ExportError;
use reqforge_export::html::HtmlOptions;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use thiserror::Error;

/// Strongly-typed CLI error hierarchy — preserves all accumulated Railway errors instead of erasing to strings.
#[derive(Debug, Error)]
enum CliError {
    #[error(transparent)]
    Config(#[from] ConfigError),
    #[error(transparent)]
    Engine(#[from] EngineError),
    #[error(transparent)]
    Export(#[from] ExportError),
    #[error("IO error: {0}")]
    Io(#[from] std::io::Error),
    #[error("JSON serialization error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("operational error(s)")]
    Typed(Vec<TypedError>),
}

impl CliError {
    fn single(err: TypedError) -> Self {
        Self::Typed(vec![err])
    }

    fn to_typed_errors(&self) -> Vec<TypedError> {
        let mut errs = match self {
            Self::Config(e) => e.to_typed_errors(),
            Self::Engine(e) => e.to_typed_errors(),
            Self::Export(e) => vec![TypedError::error(
                "REQ_EXPORT_ERROR",
                ErrorCategory::Export,
                e.to_string(),
            )],
            Self::Io(e) => vec![TypedError::error(
                "REQ_IO_ERROR",
                ErrorCategory::Io,
                e.to_string(),
            )],
            Self::Json(e) => vec![TypedError::error(
                "REQ_JSON_ERROR",
                ErrorCategory::Export,
                e.to_string(),
            )],
            Self::Typed(list) => list.clone(),
        };
        sort_typed_errors(&mut errs);
        errs
    }
}

#[derive(Clone, Copy, ValueEnum)]
enum LogLevelArg {
    Error,
    Warn,
    Info,
    Debug,
    Trace,
}

impl LogLevelArg {
    fn to_tracing(self) -> tracing::Level {
        match self {
            Self::Error => tracing::Level::ERROR,
            Self::Warn => tracing::Level::WARN,
            Self::Info => tracing::Level::INFO,
            Self::Debug => tracing::Level::DEBUG,
            Self::Trace => tracing::Level::TRACE,
        }
    }
}

#[derive(Clone, Copy, ValueEnum)]
enum LogFormatArg {
    Compact,
    Json,
}

#[derive(Parser)]
#[command(
    name = "reqforge",
    version,
    about = "ReqForge — a requirements tracer for the agentic and human era (polyglot Requirements-as-Code & Closure Evidence engine)"
)]
struct Cli {
    /// Path to explicit reqforge.toml (or reqforge.json). Defaults to ./reqforge.toml without ancestor search.
    #[arg(long, global = true)]
    config: Option<PathBuf>,

    /// Number of worker threads for parallel discovery, AST parsing, evidence ingestion, and grading (0 = auto CPU cores).
    #[arg(short = 'j', long, global = true)]
    jobs: Option<usize>,

    /// Increase debug logging verbosity on stderr (-v info, -vv debug, -vvv trace).
    #[arg(short = 'v', long = "verbose", action = clap::ArgAction::Count, global = true)]
    verbose: u8,

    /// Explicit log level override (error, warn, info, debug, trace). Logs write to stderr so stdout stays pure.
    #[arg(long, value_enum, global = true)]
    log_level: Option<LogLevelArg>,

    /// Structured log format (compact or json).
    #[arg(long, value_enum, default_value_t = LogFormatArg::Compact, global = true)]
    log_format: LogFormatArg,

    /// Optional file path to write structured debug logs to (recommended with `tui`, `lsp`, or `mcp`).
    #[arg(long, global = true)]
    log_file: Option<PathBuf>,

    #[command(subcommand)]
    command: Commands,
}

#[derive(Clone, Copy, ValueEnum)]
enum OutputFormat {
    Human,
    Json,
}

#[derive(Clone, Copy, ValueEnum)]
enum MetricsOutputFormat {
    Human,
    Json,
    Csv,
}

#[derive(Clone, Copy, ValueEnum)]
enum ExportFormat {
    Bundle,
    Needs,
    Docforge,
    PrMd,
    Sarif,
    Html,
    MetricsJson,
    MetricsCsv,
}

#[derive(Subcommand)]
enum Commands {
    /// Initialize a starter reqforge.toml and requirements/spec.md (refuses to overwrite existing files).
    Init,
    /// Evaluate traceability & T0-T4 closure tiers incrementally and enforce policy gates.
    Check {
        /// Override policy default_min_tier (T0, T1, T2, T3, or T4).
        #[arg(long)]
        min_tier: Option<String>,
        /// Treat warnings as errors.
        #[arg(long)]
        strict: bool,
        #[arg(long, value_enum, default_value_t = OutputFormat::Human)]
        format: OutputFormat,
    },
    /// Display current closure status summary without failing on policy gaps.
    Status {
        #[arg(long, value_enum, default_value_t = OutputFormat::Human)]
        format: OutputFormat,
    },
    /// Inspect full details of a single requirement (statement, anchors, doc summaries, tests, coverage, formal proofs).
    Get {
        /// Requirement ID (e.g., REQ-001 or DEMO-SV-002).
        id: String,
        #[arg(long, value_enum, default_value_t = OutputFormat::Human)]
        format: OutputFormat,
    },
    /// List and filter requirements by tier, tag, language, or staleness.
    List {
        /// Filter to exact closure tier (T0, T1, T2, T3, T4, WAIVED).
        #[arg(long)]
        tier: Option<String>,
        /// Filter to requirements carrying this tag (case-insensitive).
        #[arg(long)]
        tag: Option<String>,
        /// Filter to requirements implemented in this language (rust, python, c, cpp, csharp, systemverilog).
        #[arg(long)]
        lang: Option<String>,
        /// Show only stale requirements.
        #[arg(long)]
        stale: bool,
        #[arg(long, value_enum, default_value_t = OutputFormat::Human)]
        format: OutputFormat,
    },
    /// List all open requirements failing to meet the target closure tier with blocking reasons.
    Gaps {
        /// Target minimum tier (defaults to T3).
        #[arg(long, default_value = "T3")]
        min_tier: String,
        #[arg(long, value_enum, default_value_t = OutputFormat::Human)]
        format: OutputFormat,
    },
    /// Explain why a requirement is at its current tier and list exact steps to promote it.
    Explain {
        /// Requirement ID to explain.
        id: String,
        #[arg(long, value_enum, default_value_t = OutputFormat::Human)]
        format: OutputFormat,
    },
    /// Compute open-requirements metrics, language/tag breakdowns, and burn-down history.
    Metrics {
        #[arg(long, value_enum, default_value_t = MetricsOutputFormat::Human)]
        format: MetricsOutputFormat,
    },
    /// Append a timestamped burn-down metrics snapshot to .reqforge/history.jsonl.
    Snapshot {
        /// Optional release, sprint, or commit label (e.g., sprint-14, v0.2.0).
        #[arg(long)]
        label: Option<String>,
    },
    /// Launch the interactive Ratatui terminal cockpit (TUI dashboard) with live burn-down & inspector.
    Tui {
        /// Automatically re-evaluate and refresh whenever spec, source, or evidence files change.
        #[arg(long)]
        watch: bool,
    },
    /// Map git diff hunks to impacted requirements.
    Impact {
        /// Git ref to diff against (defaults to working tree vs HEAD).
        #[arg(long)]
        base: Option<String>,
        #[arg(long, value_enum, default_value_t = OutputFormat::Human)]
        format: OutputFormat,
    },
    /// Automatically bump @vN -> @v(N+1) for requirements modified since .reqforge/spec.lock.
    Bump {
        /// Preview version bumps without modifying spec files.
        #[arg(long)]
        dry_run: bool,
    },
    /// Lock current normative requirement digests (and parent hashes) into .reqforge/spec.lock.
    Lock,
    /// Seal a tamper-evident closure-bundle.json (with symlink & TOCTOU verification, plus optional DSSE envelope).
    Seal {
        #[arg(long, default_value = "closure-bundle.json")]
        output: PathBuf,
        #[arg(long)]
        min_tier: Option<String>,
        /// Wrap sealed closure bundle in an in-toto Statement v1 DSSE envelope ready for signing.
        #[arg(long)]
        dsse: bool,
        /// Optional PEM private key (Ed25519, ECDSA, or RSA) to cryptographically sign the DSSE v1 PAE (implies --dsse).
        #[arg(long)]
        sign_key: Option<PathBuf>,
        /// Also append a burn-down snapshot to .reqforge/history.jsonl upon sealing.
        #[arg(long)]
        record_history: bool,
        /// Optional label to attach when --record-history is set.
        #[arg(long)]
        label: Option<String>,
    },
    /// Independently verify a sealed closure-bundle.json or in-toto DSSE attestation (and optionally re-hash artifacts on disk).
    VerifySeal {
        /// Path to closure-bundle.json or closure-attestation.dsse.json.
        file: PathBuf,
        /// Also verify every referenced artifact exists on disk (no symlinks) and matches its sealed SHA-256 digest.
        #[arg(long)]
        check_files: bool,
        /// Optional PEM public key (Ed25519, ECDSA, RSA, or cosign PEM) to verify the DSSE v1 cryptographic signature.
        #[arg(long)]
        public_key: Option<PathBuf>,
        /// Optional workspace root used when resolving relative artifact paths with --check-files (defaults to config root or cwd).
        #[arg(long)]
        root: Option<PathBuf>,
        #[arg(long, value_enum, default_value_t = OutputFormat::Human)]
        format: OutputFormat,
    },
    /// Export requirements & closure evidence for Detail HTML Dashboard, Metrics JSON/CSV, DocForge, Sphinx-Needs, PRs, or SARIF.
    Export {
        #[arg(long, value_enum)]
        format: ExportFormat,
        #[arg(long)]
        output: PathBuf,
        /// Optional repository blob URL prefix for Detail HTML source hot-links (overrides [project].repo_url).
        #[arg(long)]
        repo_url: Option<String>,
    },
    /// Serve the live interactive Detail HTML Closure Dashboard locally from the single reqforge binary.
    Web {
        #[arg(long, default_value = "127.0.0.1")]
        host: String,
        #[arg(long, default_value_t = 7878)]
        port: u16,
        /// Automatically reload the browser dashboard when workspace files change.
        #[arg(long)]
        watch: bool,
        /// Optional repository blob URL prefix for source hot-links (overrides [project].repo_url).
        #[arg(long)]
        repo_url: Option<String>,
    },
    /// Execute the built-in 12-case Regulatory Tool Qualification Suite (ISO 26262-8 / IEC 61508-3 / DO-330) on this exact binary.
    Qualify {
        /// Optional path to write the JSON Tool Qualification Evidence (or DSSE envelope when --dsse/--sign-key is set).
        #[arg(long)]
        output: Option<PathBuf>,
        /// Optional path to write an audit-ready, zero-CDN HTML Tool Qualification Dossier (print-to-PDF ready).
        #[arg(long)]
        html: Option<PathBuf>,
        /// Wrap the Tool Qualification Evidence in an in-toto Statement v1 DSSE envelope bound to this binary's SHA-256.
        #[arg(long)]
        dsse: bool,
        /// Optional PEM private key (Ed25519/ECDSA/RSA) to cryptographically sign the DSSE qualification attestation (implies --dsse).
        #[arg(long)]
        sign_key: Option<PathBuf>,
        #[arg(long, value_enum, default_value_t = OutputFormat::Human)]
        format: OutputFormat,
    },
    /// Run declared [collect] evidence generators and/or harvest [evidence] files into a deterministic evidence-manifest.json.
    Collect {
        /// Run only the named collector(s) (repeatable).
        #[arg(long)]
        only: Vec<String>,
        /// Skip executing collector shell commands; only harvest existing files & optional --qualify / --export-bundle.
        #[arg(long)]
        harvest_only: bool,
        /// Also execute the built-in 12-case qualification suite and archive qualification.json.
        #[arg(long)]
        qualify: bool,
        /// Also export closure-bundle.json and archive it into the manifest.
        #[arg(long)]
        export_bundle: bool,
        /// Optional prior DocForge evidence-ledger.json; sets REQFORGE_DELTA_REQS env var for executed collectors.
        #[arg(long)]
        delta_from: Option<PathBuf>,
        /// Override output manifest path (defaults to [collect].manifest).
        #[arg(long)]
        output: Option<PathBuf>,
        #[arg(long, value_enum, default_value_t = OutputFormat::Human)]
        format: OutputFormat,
    },
    /// Execute delta-scoped AST-span mutation witnessing (T3.5) strictly over changed or selected requirements.
    Mutate {
        /// Restrict mutation witnessing to specific requirement ID(s) (repeatable).
        #[arg(long)]
        req: Vec<String>,
        /// Baseline DocForge evidence-ledger.json; skips UNCHANGED_CARRYOVER requirements automatically.
        #[arg(long)]
        delta_from: Option<PathBuf>,
        /// Optional shell command template supporting {test} and {req} placeholders.
        #[arg(long)]
        test_cmd: Option<String>,
        /// Maximum number of surgical AST-span mutants per requirement.
        #[arg(long, default_value_t = 8)]
        max_mutants_per_req: usize,
        /// Plan mutants without modifying any files or running tests.
        #[arg(long)]
        dry_run: bool,
        /// Optional output path for mutants-kill-matrix.json.
        #[arg(long)]
        output: Option<PathBuf>,
        /// Optional evidence-manifest.json to register the kill matrix with pedigree=mutation-killed.
        #[arg(long)]
        manifest: Option<PathBuf>,
        /// Return exit code 1 if any mutant survives.
        #[arg(long)]
        strict: bool,
        #[arg(long, value_enum, default_value_t = OutputFormat::Human)]
        format: OutputFormat,
    },
    /// Suggest missing @req[verify] and @req[impl] anchors (with external-links.toml snippets).
    Map {
        /// Only suggest mappings for requirements missing verify/formal (or impl) anchors.
        #[arg(long)]
        untraced_only: bool,
        #[arg(long, value_enum, default_value_t = OutputFormat::Human)]
        format: OutputFormat,
    },
    /// [DEPRECATED] Read-only stdio JSON-RPC MCP adapter. Prefer direct CLI commands with --format json (see AGENTS.md).
    Mcp,
    /// Run the stdio Language Server Protocol (LSP) server for editors (hover, go-to-def, diagnostics, completion, rename).
    Lsp,
}

// @req[impl RF-RAIL-001@v1]
// @req[impl RF-CLI-001@v1]
fn main() -> ExitCode {
    let cli = Cli::parse();
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(cli)));
    let code = match outcome {
        Ok(Ok(c)) => c,
        Ok(Err(err)) => {
            print_typed_errors(&err.to_typed_errors());
            exit_code::OPERATIONAL_FAILURE
        }
        Err(payload) => {
            let msg = payload
                .downcast_ref::<&str>()
                .map(|s| (*s).to_string())
                .or_else(|| payload.downcast_ref::<String>().cloned())
                .unwrap_or_else(|| "unexpected internal fault".to_string());
            let err = TypedError::error(
                "REQ_INTERNAL_PANIC",
                ErrorCategory::Internal,
                format!("internal fault intercepted cleanly without crashing: {msg}"),
            )
            .with_remediation("please report this diagnostic with your command and input files");
            print_typed_errors(&[err]);
            exit_code::OPERATIONAL_FAILURE
        }
    };
    ExitCode::from(code as u8)
}

// @req[impl RF-CLI-001@v1]
fn init_logging(
    verbose: u8,
    explicit_level: Option<LogLevelArg>,
    format: LogFormatArg,
    log_file: Option<&Path>,
) -> Result<(), CliError> {
    let level = match explicit_level {
        Some(l) => l.to_tracing(),
        None => match verbose {
            0 => tracing::Level::WARN,
            1 => tracing::Level::INFO,
            2 => tracing::Level::DEBUG,
            _ => tracing::Level::TRACE,
        },
    };
    // Avoid emitting stderr logs unless the user explicitly requested verbose/level/file
    let enabled = verbose > 0 || explicit_level.is_some() || log_file.is_some();
    if !enabled {
        return Ok(());
    }

    if let Some(path) = log_file {
        write_parent(path)?;
        let file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)?;
        let writer = std::sync::Mutex::new(file);
        match format {
            LogFormatArg::Json => {
                let _ = tracing_subscriber::fmt()
                    .with_max_level(level)
                    .with_ansi(false)
                    .json()
                    .with_writer(writer)
                    .try_init();
            }
            LogFormatArg::Compact => {
                let _ = tracing_subscriber::fmt()
                    .with_max_level(level)
                    .with_ansi(false)
                    .compact()
                    .with_writer(writer)
                    .try_init();
            }
        }
    } else {
        match format {
            LogFormatArg::Json => {
                let _ = tracing_subscriber::fmt()
                    .with_max_level(level)
                    .json()
                    .with_writer(std::io::stderr)
                    .try_init();
            }
            LogFormatArg::Compact => {
                let _ = tracing_subscriber::fmt()
                    .with_max_level(level)
                    .compact()
                    .with_writer(std::io::stderr)
                    .try_init();
            }
        }
    }
    Ok(())
}

fn print_typed_errors(errors: &[TypedError]) {
    let err_count = errors
        .iter()
        .filter(|e| e.severity == Severity::Error)
        .count();
    let warn_count = errors
        .iter()
        .filter(|e| e.severity == Severity::Warning)
        .count();
    eprintln!(
        "ReqForge finished with {} error(s), {} warning(s):",
        err_count, warn_count
    );
    for err in errors {
        eprintln!("  {err}");
    }
}

fn run(cli: Cli) -> Result<i32, CliError> {
    init_logging(
        cli.verbose,
        cli.log_level,
        cli.log_format,
        cli.log_file.as_deref(),
    )?;
    let active_threads = reqforge_engine::configure_thread_pool(cli.jobs)?;
    tracing::debug!(threads = active_threads, "ReqForge CLI initialized");

    let cwd = std::env::current_dir()?;

    match cli.command {
        Commands::Init => init_project(&cwd),
        Commands::Check {
            min_tier,
            strict,
            format,
        } => {
            let resolved = ResolvedConfig::load(cli.config.as_deref(), &cwd)?;
            let parsed_tier = parse_optional_tier(min_tier.as_deref())?;
            let report = reqforge_engine::evaluate(&resolved, parsed_tier)?;
            print_report(&report, format)?;
            if report.passed(strict) {
                Ok(exit_code::SUCCESS)
            } else {
                Ok(exit_code::CONTENT_FAILURE)
            }
        }
        Commands::Status { format } => {
            let resolved = ResolvedConfig::load(cli.config.as_deref(), &cwd)?;
            let report = reqforge_engine::evaluate(&resolved, None)?;
            print_report(&report, format)?;
            Ok(exit_code::SUCCESS)
        }
        Commands::Get { id, format } => {
            let resolved = ResolvedConfig::load(cli.config.as_deref(), &cwd)?;
            let report = reqforge_engine::evaluate(&resolved, None)?;
            let Some(v) = report.requirements.get(&id) else {
                return Err(CliError::single(
                    TypedError::error(
                        "REQ_NOT_FOUND",
                        ErrorCategory::Spec,
                        format!("unknown requirement ID '{id}'"),
                    )
                    .with_remediation("run `reqforge list` to see available requirement IDs"),
                ));
            };
            match format {
                OutputFormat::Json => println!("{}", serde_json::to_string_pretty(v)?),
                OutputFormat::Human => print_single_verdict(v),
            }
            Ok(exit_code::SUCCESS)
        }
        Commands::List {
            tier,
            tag,
            lang,
            stale,
            format,
        } => {
            let resolved = ResolvedConfig::load(cli.config.as_deref(), &cwd)?;
            let report = reqforge_engine::evaluate(&resolved, None)?;
            let tier_filter = match tier.as_deref() {
                None => None,
                Some(raw) if raw.eq_ignore_ascii_case("waived") => Some(ClosureTier::Waived),
                Some(raw) => Some(
                    ClosureTier::parse_short(raw).ok_or_else(|| {
                        CliError::single(TypedError::error(
                            "REQ_CLI_INVALID_TIER",
                            ErrorCategory::Config,
                            format!("invalid tier '{raw}'; expected T0, T1, T2, T3, T4, or WAIVED"),
                        ))
                    })?,
                ),
            };
            let items: Vec<&reqforge_core::RequirementVerdict> = report
                .requirements
                .values()
                .filter(|v| tier_filter.is_none_or(|t| v.tier == t))
                .filter(|v| {
                    tag.as_deref()
                        .is_none_or(|t| v.tags.iter().any(|vt| vt.eq_ignore_ascii_case(t)))
                })
                .filter(|v| {
                    lang.as_deref().is_none_or(|l| {
                        v.impl_anchors.iter().any(|a| {
                            Path::new(&a.file)
                                .extension()
                                .and_then(|e| e.to_str())
                                .map(|ext| {
                                    reqforge_core::Language::from_extension(ext)
                                        .display_name()
                                        .eq_ignore_ascii_case(l)
                                })
                                .unwrap_or(false)
                        })
                    })
                })
                .filter(|v| !stale || !v.staleness.is_empty())
                .collect();

            match format {
                OutputFormat::Json => println!("{}", serde_json::to_string_pretty(&items)?),
                OutputFormat::Human => {
                    println!(
                        "Matched {} of {} requirement(s):",
                        items.len(),
                        report.requirements.len()
                    );
                    for v in items {
                        let st = if v.staleness.is_empty() {
                            String::new()
                        } else {
                            format!(" {:?}", v.staleness)
                        };
                        println!("  {:16} {:12}{} — {}", v.id, v.tier, st, v.title);
                    }
                }
            }
            Ok(exit_code::SUCCESS)
        }
        Commands::Gaps { min_tier, format } => {
            let resolved = ResolvedConfig::load(cli.config.as_deref(), &cwd)?;
            let target = ClosureTier::parse_short(&min_tier).ok_or_else(|| {
                CliError::single(TypedError::error(
                    "REQ_CLI_INVALID_TIER",
                    ErrorCategory::Config,
                    format!("invalid tier '{min_tier}'; expected T0, T1, T2, T3, or T4"),
                ))
            })?;
            let report = reqforge_engine::evaluate(&resolved, Some(target))?;
            let gaps: Vec<&reqforge_core::RequirementVerdict> = report
                .requirements
                .values()
                .filter(|v| {
                    !v.staleness.is_empty()
                        || (v.tier != ClosureTier::Waived && v.tier.rank() < target.rank())
                })
                .collect();
            match format {
                OutputFormat::Json => println!("{}", serde_json::to_string_pretty(&gaps)?),
                OutputFormat::Human => {
                    println!("Open Closure Gaps below {} ({}):", target, gaps.len());
                    for v in gaps {
                        let why = if v.reasons.is_empty() {
                            "below target tier".to_string()
                        } else {
                            v.reasons.join("; ")
                        };
                        println!("  {:16} {:12} | {} ({})", v.id, v.tier, v.title, why);
                    }
                }
            }
            Ok(exit_code::SUCCESS)
        }
        Commands::Explain { id, format } => {
            let resolved = ResolvedConfig::load(cli.config.as_deref(), &cwd)?;
            let report = reqforge_engine::evaluate(&resolved, None)?;
            let Some(v) = report.requirements.get(&id) else {
                return Err(CliError::single(
                    TypedError::error(
                        "REQ_NOT_FOUND",
                        ErrorCategory::Spec,
                        format!("unknown requirement ID '{id}'"),
                    )
                    .with_remediation("run `reqforge list` to see available requirement IDs"),
                ));
            };
            let explanation = reqforge_engine::explain_requirement(v);
            match format {
                OutputFormat::Json => println!("{}", serde_json::to_string_pretty(&explanation)?),
                OutputFormat::Human => {
                    println!(
                        "{} — {} | Current: {} (Required: {})",
                        explanation.id,
                        explanation.title,
                        explanation.current_tier,
                        explanation.required_tier
                    );
                    if !explanation.staleness.is_empty() {
                        println!("  Staleness: {:?}", explanation.staleness);
                    }
                    if explanation.missing_steps.is_empty() {
                        println!("  Status: Fully closed at maximum tier.");
                    } else {
                        println!("  Next Steps:");
                        for step in &explanation.missing_steps {
                            println!("    - {step}");
                        }
                    }
                }
            }
            Ok(exit_code::SUCCESS)
        }
        Commands::Metrics { format } => {
            let resolved = ResolvedConfig::load(cli.config.as_deref(), &cwd)?;
            let report = reqforge_engine::evaluate(&resolved, None)?;
            let metrics = reqforge_engine::metrics::compute_metrics(&resolved, &report)?;
            print_metrics(&metrics, format)?;
            Ok(exit_code::SUCCESS)
        }
        Commands::Snapshot { label } => {
            let resolved = ResolvedConfig::load(cli.config.as_deref(), &cwd)?;
            let report = reqforge_engine::evaluate(&resolved, None)?;
            let (path, snap) =
                reqforge_engine::metrics::append_snapshot(&resolved, &report, label)?;
            println!(
                "Recorded burn-down snapshot ({}) at {}: total={}, closed(T3+/W)={}, open={} ({:.1}% closure)",
                snap.label.as_deref().unwrap_or(&snap.timestamp_utc),
                path.display(),
                snap.total,
                snap.closed_t3_plus + snap.waived,
                snap.open,
                snap.closure_pct
            );
            Ok(exit_code::SUCCESS)
        }
        Commands::Tui { watch } => {
            let resolved = ResolvedConfig::load(cli.config.as_deref(), &cwd)?;
            reqforge_tui::run_tui_with_options(&resolved, watch)?;
            Ok(exit_code::SUCCESS)
        }
        Commands::Impact { base, format } => {
            let resolved = ResolvedConfig::load(cli.config.as_deref(), &cwd)?;
            let report = reqforge_engine::evaluate(&resolved, None)?;
            let (label, diff) = git_diff_text(&resolved.root_dir, base.as_deref()).map_err(|e| {
                CliError::single(TypedError::error(
                    "REQ_GIT_DIFF",
                    ErrorCategory::Io,
                    e,
                ))
            })?;
            let impact = compute_impact_from_diff(&report, &label, &diff);
            match format {
                OutputFormat::Json => println!("{}", serde_json::to_string_pretty(&impact)?),
                OutputFormat::Human => {
                    println!(
                        "Impact vs {} ({} changed files, {} impacted requirements):",
                        impact.base_ref,
                        impact.changed_files.len(),
                        impact.impacted.len()
                    );
                    for item in &impact.impacted {
                        println!(
                            "  - {} [{}] {} ({})",
                            item.id,
                            item.current_tier,
                            item.title,
                            item.reasons.join("; ")
                        );
                    }
                }
            }
            Ok(exit_code::SUCCESS)
        }
        Commands::Bump { dry_run } => {
            let resolved = ResolvedConfig::load(cli.config.as_deref(), &cwd)?;
            let bumped = reqforge_engine::bump::bump_modified_specs(&resolved, dry_run)?;
            if bumped.is_empty() {
                println!("No modified requirements require version bumping.");
            } else {
                for b in &bumped {
                    println!(
                        "{}{} ({}): {} -> {}",
                        if dry_run { "[dry-run] " } else { "" },
                        b.id,
                        b.file,
                        b.old_version,
                        b.new_version
                    );
                }
            }
            Ok(exit_code::SUCCESS)
        }
        Commands::Lock => {
            let resolved = ResolvedConfig::load(cli.config.as_deref(), &cwd)?;
            let (path, lock) = reqforge_engine::lock_specs(&resolved)?;
            println!(
                "Locked {} requirement(s) in {}",
                lock.requirements.len(),
                path.display()
            );
            Ok(exit_code::SUCCESS)
        }
        Commands::Seal {
            output,
            min_tier,
            dsse,
            sign_key,
            record_history,
            label,
        } => {
            let resolved = ResolvedConfig::load(cli.config.as_deref(), &cwd)?;
            let parsed_tier = parse_optional_tier(min_tier.as_deref())?;
            let report = reqforge_engine::evaluate(&resolved, parsed_tier)?;
            // DocForge-grade symlink rejection + post-eval TOCTOU verification on all artifacts
            let _ = reqforge_engine::seal::capture_artifact_digests(&resolved, &report)?;

            let emit_dsse = dsse || sign_key.is_some();
            let payload = if emit_dsse {
                let mut env = reqforge_engine::seal::build_dsse_envelope(&report)?;
                if let Some(key_path) = sign_key.as_deref() {
                    reqforge_engine::seal::sign_dsse_envelope(&mut env, key_path)?;
                }
                format!("{}\n", serde_json::to_string_pretty(&env)?)
            } else {
                reqforge_export::render_closure_bundle(&report)?
            };
            write_parent(&output)?;
            std::fs::write(&output, payload)?;
            if record_history {
                let _ = reqforge_engine::metrics::append_snapshot(&resolved, &report, label)?;
            }
            println!(
                "Sealed {} ({} requirements, {} artifacts) to {}",
                if sign_key.is_some() {
                    "cryptographically signed DSSE in-toto closure attestation"
                } else if emit_dsse {
                    "DSSE in-toto closure attestation"
                } else {
                    "closure bundle"
                },
                report.summary.total,
                report.artifacts.len(),
                output.display()
            );
            if report.passed(false) {
                Ok(exit_code::SUCCESS)
            } else {
                Ok(exit_code::CONTENT_FAILURE)
            }
        }
        Commands::VerifySeal {
            file,
            check_files,
            public_key,
            root,
            format,
        } => {
            let root_dir = if let Some(r) = root {
                r
            } else if let Some(cfg_path) = cli.config.as_deref() {
                ResolvedConfig::load(Some(cfg_path), &cwd)?.root_dir
            } else {
                cwd.clone()
            };
            let res = reqforge_engine::seal::verify_sealed_artifact_with_key(
                &file,
                Some(&root_dir),
                check_files,
                public_key.as_deref(),
            );
            match format {
                OutputFormat::Json => println!("{}", serde_json::to_string_pretty(&res)?),
                OutputFormat::Human => {
                    let sig_note = match res.signature_verified {
                        Some(true) => " | signature=VERIFIED",
                        Some(false) => " | signature=FAILED",
                        None => "",
                    };
                    println!(
                        "Seal Verification ({}): {} | project={} ({}) | reqs={} | artifacts_verified={}{}",
                        res.format,
                        if res.valid { "VALID" } else { "FAILED" },
                        res.project.as_deref().unwrap_or("unknown"),
                        res.project_version.as_deref().unwrap_or("?"),
                        res.requirements_total,
                        res.artifacts_verified,
                        sig_note
                    );
                    if !res.errors.is_empty() {
                        print_typed_errors(&res.errors);
                    }
                }
            }
            if res.valid {
                Ok(exit_code::SUCCESS)
            } else {
                Ok(exit_code::CONTENT_FAILURE)
            }
        }
        Commands::Export {
            format,
            output,
            repo_url,
        } => {
            let resolved = ResolvedConfig::load(cli.config.as_deref(), &cwd)?;
            let report = reqforge_engine::evaluate(&resolved, None)?;
            match format {
                ExportFormat::Bundle => {
                    write_parent(&output)?;
                    std::fs::write(&output, reqforge_export::render_closure_bundle(&report)?)?;
                }
                ExportFormat::Needs => {
                    write_parent(&output)?;
                    std::fs::write(
                        &output,
                        reqforge_export::render_sphinx_needs_json(&report)?,
                    )?;
                }
                ExportFormat::Docforge => {
                    reqforge_export::write_docforge_bundle(&report, &output)?;
                }
                ExportFormat::PrMd => {
                    write_parent(&output)?;
                    std::fs::write(&output, reqforge_export::render_pr_markdown(&report))?;
                }
                ExportFormat::Sarif => {
                    write_parent(&output)?;
                    std::fs::write(&output, reqforge_export::render_sarif(&report)?)?;
                }
                ExportFormat::Html => {
                    let snippets = reqforge_engine::collect_source_snippets(&resolved, &report)?;
                    let metrics = reqforge_engine::metrics::compute_metrics(&resolved, &report)?;
                    let opts = html_options(&resolved, false, false, repo_url);
                    let html = reqforge_export::html::render_html_dashboard(
                        &report,
                        &snippets,
                        Some(&metrics),
                        &opts,
                    )?;
                    write_parent(&output)?;
                    std::fs::write(&output, html)?;
                }
                ExportFormat::MetricsJson => {
                    let metrics = reqforge_engine::metrics::compute_metrics(&resolved, &report)?;
                    write_parent(&output)?;
                    std::fs::write(
                        &output,
                        reqforge_export::metrics::render_metrics_json(&metrics)?,
                    )?;
                }
                ExportFormat::MetricsCsv => {
                    let metrics = reqforge_engine::metrics::compute_metrics(&resolved, &report)?;
                    write_parent(&output)?;
                    std::fs::write(
                        &output,
                        reqforge_export::metrics::render_burndown_csv(&metrics),
                    )?;
                }
            }
            println!(
                "Exported {} to {}",
                format_label(format),
                output.display()
            );
            Ok(exit_code::SUCCESS)
        }
        Commands::Web {
            host,
            port,
            watch,
            repo_url,
        } => {
            let resolved = ResolvedConfig::load(cli.config.as_deref(), &cwd)?;
            run_web_server(&resolved, &host, port, watch, repo_url)?;
            Ok(exit_code::SUCCESS)
        }
        Commands::Qualify {
            output,
            html,
            dsse,
            sign_key,
            format,
        } => {
            let rep = reqforge_engine::qualify::run_qualification_suite();
            let emit_dsse = dsse || sign_key.is_some();

            if let Some(out_path) = output {
                let payload = if emit_dsse {
                    let mut env = reqforge_engine::qualify::build_qualification_dsse(&rep)?;
                    if let Some(key_path) = sign_key.as_deref() {
                        reqforge_engine::seal::sign_dsse_envelope(&mut env, key_path)?;
                    }
                    format!("{}\n", serde_json::to_string_pretty(&env)?)
                } else {
                    format!("{}\n", serde_json::to_string_pretty(&rep)?)
                };
                write_parent(&out_path)?;
                std::fs::write(&out_path, payload)?;
            }

            if let Some(html_path) = html {
                let doc = reqforge_engine::qualify::render_qualification_html(&rep);
                write_parent(&html_path)?;
                std::fs::write(&html_path, doc)?;
            }

            match format {
                OutputFormat::Json => println!("{}", serde_json::to_string_pretty(&rep)?),
                OutputFormat::Human => {
                    println!(
                        "ReqForge Tool Qualification Suite ({}) — {}/{} PASSED in {} ms | host={}/{} | binary_sha256={}",
                        rep.reqforge_version,
                        rep.passed_cases,
                        rep.total_cases,
                        rep.total_elapsed_ms,
                        rep.host_os,
                        rep.host_arch,
                        &rep.binary_sha256[..rep.binary_sha256.len().min(16)]
                    );
                    for c in &rep.cases {
                        println!(
                            "  [{}] {:7} {:22} ({}) — {} [{}]",
                            if c.passed { "PASS" } else { "FAIL" },
                            c.qtc_id,
                            c.category,
                            c.requirement_ref,
                            c.title,
                            c.actual
                        );
                    }
                }
            }

            if rep.all_passed {
                Ok(exit_code::SUCCESS)
            } else {
                Ok(exit_code::CONTENT_FAILURE)
            }
        }
        Commands::Collect {
            only,
            harvest_only,
            qualify,
            export_bundle,
            delta_from,
            output,
            format,
        } => {
            let resolved = ResolvedConfig::load(cli.config.as_deref(), &cwd)?;
            let opts = reqforge_engine::collect::CollectOptions {
                only,
                harvest_only,
                run_qualify: qualify,
                export_bundle,
                delta_from,
                output_override: output,
            };
            let res = reqforge_engine::collect::run_collect(&resolved, &opts)?;
            match format {
                OutputFormat::Json => println!("{}", serde_json::to_string_pretty(&res)?),
                OutputFormat::Human => {
                    println!(
                        "Collected {} artifact(s) ({} collector step(s), {} failed) -> {}",
                        res.manifest.artifacts.len(),
                        res.manifest.collectors.len(),
                        res.failed_collectors.len(),
                        res.manifest_path.display()
                    );
                    if !res.delta_requirements.is_empty() {
                        println!(
                            "  Delta scope ({} req(s)): {}",
                            res.delta_requirements.len(),
                            res.delta_requirements.join(", ")
                        );
                    }
                    for a in &res.manifest.artifacts {
                        println!(
                            "  [{:16}] {:14} {} ({} bytes)",
                            a.pedigree, a.format, a.path, a.bytes
                        );
                    }
                }
            }
            if res.failed_collectors.is_empty() {
                Ok(exit_code::SUCCESS)
            } else {
                Ok(exit_code::CONTENT_FAILURE)
            }
        }
        Commands::Mutate {
            req,
            delta_from,
            test_cmd,
            max_mutants_per_req,
            dry_run,
            output,
            manifest,
            strict,
            format,
        } => {
            let resolved = ResolvedConfig::load(cli.config.as_deref(), &cwd)?;
            let opts = reqforge_engine::mutate::MutateOptions {
                req_ids: req,
                delta_from,
                test_cmd,
                max_mutants_per_req,
                dry_run,
                output,
                manifest,
            };
            let rep = reqforge_engine::mutate::run_mutate(&resolved, &opts)?;
            match format {
                OutputFormat::Json => println!("{}", serde_json::to_string_pretty(&rep)?),
                OutputFormat::Human => {
                    println!(
                        "Mutation Witnessing ({}): {} mutants | killed={} survived={} ({:.1}%) | skipped_carryover={}",
                        if rep.dry_run { "dry-run" } else { "executed" },
                        rep.total_mutants,
                        rep.killed,
                        rep.survived,
                        rep.kill_rate_pct,
                        rep.skipped_carryover_reqs.len()
                    );
                    for r in &rep.requirements {
                        println!(
                            "  {:16} {:20} killed={}/{} survived={}",
                            r.id, r.tier_achieved, r.killed, r.total, r.survived
                        );
                    }
                }
            }
            if strict && !rep.dry_run && rep.survived > 0 {
                Ok(exit_code::CONTENT_FAILURE)
            } else {
                Ok(exit_code::SUCCESS)
            }
        }
        Commands::Map {
            untraced_only,
            format,
        } => {
            let resolved = ResolvedConfig::load(cli.config.as_deref(), &cwd)?;
            let rep = reqforge_engine::map::suggest_mappings(&resolved, untraced_only)?;
            match format {
                OutputFormat::Json => println!("{}", serde_json::to_string_pretty(&rep)?),
                OutputFormat::Human => {
                    println!(
                        "Mapping suggestions ({} file(s) scanned, {} suggestion(s)):",
                        rep.scanned_files,
                        rep.suggestions.len()
                    );
                    for s in &rep.suggestions {
                        println!(
                            "  [{:6}] {:14} {:6} -> {}:{} `{}` ({})",
                            s.confidence, s.req_id, s.kind, s.file, s.line, s.symbol, s.reason
                        );
                    }
                }
            }
            Ok(exit_code::SUCCESS)
        }
        Commands::Mcp => {
            tracing::warn!(
                code = "REQ_MCP_DEPRECATED",
                "reqforge mcp is deprecated; prefer direct CLI commands with --format json (see AGENTS.md)"
            );
            eprintln!(
                "warning [REQ_MCP_DEPRECATED]: `reqforge mcp` is deprecated and will be removed in a future release; prefer direct CLI commands with `--format json` (see AGENTS.md)."
            );
            let resolved = ResolvedConfig::load(cli.config.as_deref(), &cwd)?;
            let stdin = std::io::stdin();
            let stdout = std::io::stdout();
            #[allow(deprecated)]
            reqforge_mcp::run_stdio_server(&resolved, stdin.lock(), stdout.lock())?;
            Ok(exit_code::SUCCESS)
        }
        Commands::Lsp => {
            let resolved = ResolvedConfig::load(cli.config.as_deref(), &cwd)?;
            let stdin = std::io::stdin();
            let stdout = std::io::stdout();
            reqforge_lsp::run_stdio_lsp(&resolved, stdin.lock(), stdout.lock())?;
            Ok(exit_code::SUCCESS)
        }
    }
}

// @req[impl RF-UI-001@v1]
fn html_options(
    resolved: &ResolvedConfig,
    live_mode: bool,
    watch_mode: bool,
    repo_url_override: Option<String>,
) -> HtmlOptions {
    let workspace_root = std::fs::canonicalize(&resolved.root_dir)
        .unwrap_or_else(|_| resolved.root_dir.clone())
        .to_string_lossy()
        .replace('\\', "/");
    HtmlOptions {
        live_mode,
        watch_mode,
        workspace_root: Some(workspace_root),
        repo_url: repo_url_override.or_else(|| resolved.config.project.repo_url.clone()),
    }
}

fn run_web_server(
    resolved: &ResolvedConfig,
    host: &str,
    port: u16,
    watch: bool,
    repo_url_override: Option<String>,
) -> Result<(), CliError> {
    let addr = format!("{host}:{port}");
    let listener = TcpListener::bind(&addr)?;
    println!(
        "ReqForge live dashboard listening on http://{addr}/{} (Ctrl+C to stop)",
        if watch { " [watch mode enabled]" } else { "" }
    );

    for stream in listener.incoming() {
        let Ok(mut stream) = stream else {
            continue;
        };
        let mut reader = BufReader::new(&stream);
        let mut request_line = String::new();
        if reader.read_line(&mut request_line).is_err() {
            continue;
        }
        let path = request_line
            .split_whitespace()
            .nth(1)
            .unwrap_or("/");

        let (status, content_type, body) = if path.starts_with("/api/fingerprint") {
            let fp = reqforge_engine::workspace_fingerprint(resolved);
            (
                "200 OK",
                "application/json; charset=utf-8",
                format!(r#"{{"fingerprint":"{fp}"}}"#),
            )
        } else {
            match reqforge_engine::evaluate(resolved, None) {
                Ok(report) => {
                    let snippets = reqforge_engine::collect_source_snippets(resolved, &report)
                        .unwrap_or_default();
                    let metrics = reqforge_engine::metrics::compute_metrics(resolved, &report).ok();
                    let opts = html_options(resolved, true, watch, repo_url_override.clone());
                    if path.starts_with("/api/dashboard.json") {
                        match reqforge_export::html::render_dashboard_json(
                            &report,
                            &snippets,
                            metrics.as_ref(),
                            &opts,
                        ) {
                            Ok(val) => (
                                "200 OK",
                                "application/json; charset=utf-8",
                                serde_json::to_string(&val).unwrap_or_else(|_| "{}".to_string()),
                            ),
                            Err(e) => ("500 Internal Server Error", "text/plain", e.to_string()),
                        }
                    } else if path == "/" || path.starts_with("/index.html") {
                        match reqforge_export::html::render_html_dashboard(
                            &report,
                            &snippets,
                            metrics.as_ref(),
                            &opts,
                        ) {
                            Ok(html) => ("200 OK", "text/html; charset=utf-8", html),
                            Err(e) => ("500 Internal Server Error", "text/plain", e.to_string()),
                        }
                    } else {
                        ("404 Not Found", "text/plain", "Not Found".to_string())
                    }
                }
                Err(e) => ("500 Internal Server Error", "text/plain", e.to_string()),
            }
        };

        let _ = write!(
            stream,
            "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
            body.len()
        );
        let _ = stream.write_all(body.as_bytes());
        let _ = stream.flush();
    }
    Ok(())
}

fn format_label(f: ExportFormat) -> &'static str {
    match f {
        ExportFormat::Bundle => "closure-bundle.json",
        ExportFormat::Needs => "needs.json",
        ExportFormat::Docforge => "docforge bundle",
        ExportFormat::PrMd => "PR Markdown matrix",
        ExportFormat::Sarif => "SARIF 2.1.0",
        ExportFormat::Html => "Detail HTML dashboard",
        ExportFormat::MetricsJson => "metrics JSON report",
        ExportFormat::MetricsCsv => "burn-down CSV",
    }
}

fn print_metrics(metrics: &MetricsReport, format: MetricsOutputFormat) -> Result<(), CliError> {
    match format {
        MetricsOutputFormat::Json => {
            print!("{}", reqforge_export::metrics::render_metrics_json(metrics)?);
        }
        MetricsOutputFormat::Csv => {
            print!("{}", reqforge_export::metrics::render_burndown_csv(metrics));
        }
        MetricsOutputFormat::Human => {
            let cur = &metrics.current;
            println!(
                "ReqForge Metrics — {} ({}) | Closure: {:.1}% ({}/{} closed T3+/W, {} open, {} stale)",
                metrics.project,
                metrics.project_version,
                cur.closure_pct,
                cur.closed_t3_plus + cur.waived,
                cur.total,
                cur.open,
                cur.stale
            );
            println!(
                "  Tiers: T4={} T3={} T2={} T1={} T0={} Waived={}",
                cur.t4_proven,
                cur.t3_witnessed,
                cur.t2_executed,
                cur.t1_claimed,
                cur.t0_untraced,
                cur.waived
            );
            if !metrics.by_language.is_empty() {
                println!("\nBy Language:");
                for g in &metrics.by_language {
                    println!(
                        "  {:16} total={:3} closed={:3} open={:3} ({:5.1}%)",
                        g.name,
                        g.total,
                        g.closed_t3_plus + g.waived,
                        g.open,
                        g.closure_pct
                    );
                }
            }
            if !metrics.open_requirements.is_empty() {
                println!("\nOpen Requirements ({}):", metrics.open_requirements.len());
                for item in &metrics.open_requirements {
                    let why = if item.reasons.is_empty() {
                        "needs higher tier".to_string()
                    } else {
                        item.reasons.join("; ")
                    };
                    println!(
                        "  {:16} {:12} -> {:12} | {} ({})",
                        item.id, item.tier, item.required_tier, item.title, why
                    );
                }
            }
            println!("\nBurn-Down History ({} snapshots):", metrics.burndown.len());
            for snap in &metrics.burndown {
                let lbl = snap.label.as_deref().unwrap_or(&snap.timestamp_utc);
                println!(
                    "  {:22} total={:3} open={:3} closed={:3} T3+={:3} stale={:3} ({:5.1}%)",
                    lbl,
                    snap.total,
                    snap.open,
                    snap.closed_t3_plus + snap.waived,
                    snap.closed_t3_plus,
                    snap.stale,
                    snap.closure_pct
                );
            }
        }
    }
    Ok(())
}

fn write_parent(path: &Path) -> std::io::Result<()> {
    if let Some(p) = path.parent()
        && !p.as_os_str().is_empty()
    {
        std::fs::create_dir_all(p)?;
    }
    Ok(())
}

fn parse_optional_tier(raw: Option<&str>) -> Result<Option<ClosureTier>, CliError> {
    match raw {
        None => Ok(None),
        Some(s) => ClosureTier::parse_short(s).map(Some).ok_or_else(|| {
            CliError::single(
                TypedError::error(
                    "REQ_CLI_INVALID_TIER",
                    ErrorCategory::Config,
                    format!("invalid tier '{s}'; expected T0, T1, T2, T3, or T4"),
                )
                .with_remediation("pass --min-tier with one of T0, T1, T2, T3, or T4"),
            )
        }),
    }
}

fn init_project(cwd: &Path) -> Result<i32, CliError> {
    let conf = cwd.join("reqforge.toml");
    let spec = cwd.join("requirements/spec.md");
    if conf.exists() || spec.exists() {
        return Err(CliError::single(
            TypedError::error(
                "REQ_INIT_EXISTS",
                ErrorCategory::Config,
                "refusing to overwrite existing reqforge.toml or requirements/spec.md",
            )
            .with_remediation("remove existing files or run in a fresh project directory"),
        ));
    }
    std::fs::create_dir_all(cwd.join("requirements"))?;
    std::fs::create_dir_all(cwd.join(".reqforge"))?;
    std::fs::write(
        &conf,
        r#"schema_version = 1

[project]
name = "my-project"
version = "0.1.0"

[specs]
paths = ["requirements/**/*.md", "requirements/**/*.sdoc", "requirements/**/*.rst"]
lock_file = ".reqforge/spec.lock"

[sources]
paths = ["src/**/*.rs", "src/**/*.py", "src/**/*.c", "src/**/*.cpp", "src/**/*.cs", "src/**/*.sv", "tests/**/*"]

[evidence]
junit = []
trx = []
lcov = []
cobertura = []
sby = []
kani = []
waivers = ".reqforge/waivers.toml"

[policy]
default_min_tier = "T1"
require_spec_lock = true
require_non_empty_assertions = true
min_impl_line_coverage = 0.01
"#,
    )?;
    std::fs::write(
        &spec,
        "# Project Requirements\n\n### r[REQ-001@v1] Initial Requirement\nThe system shall satisfy REQ-001.\n<!-- acceptance: Automated test executes and witnesses the implementation span. -->\n",
    )?;
    std::fs::write(
        cwd.join(".reqforge/waivers.toml"),
        "schema_version = 1\nwaivers = []\n",
    )?;
    println!("Initialized reqforge.toml and requirements/spec.md");
    Ok(exit_code::SUCCESS)
}

fn print_report(report: &ClosureReport, format: OutputFormat) -> Result<(), CliError> {
    match format {
        OutputFormat::Json => {
            println!("{}", serde_json::to_string_pretty(report)?);
        }
        OutputFormat::Human => {
            let s = &report.summary;
            println!(
                "ReqForge {} — {} ({} ms, cache: {} hits / {} misses)",
                report.reqforge_version,
                report.project,
                s.elapsed_ms,
                s.cache_hits,
                s.cache_misses
            );
            println!(
                "Summary: total={} T4={} T3={} T2={} T1={} T0={} waived={} stale={} failing={}",
                s.total,
                s.t4_proven,
                s.t3_witnessed,
                s.t2_executed,
                s.t1_claimed,
                s.t0_untraced,
                s.waived,
                s.stale,
                s.failing_policy
            );
            for v in report.requirements.values() {
                let stale = if v.staleness.is_empty() {
                    String::new()
                } else {
                    format!(" {:?}", v.staleness)
                };
                println!(
                    "  {:16} {:12} (req: {:12}){} — {}",
                    v.id, v.tier, v.required_tier, stale, v.title
                );
            }
            if !report.diagnostics.is_empty() {
                let err_count = report
                    .diagnostics
                    .iter()
                    .filter(|d| d.severity == Severity::Error)
                    .count();
                let warn_count = report
                    .diagnostics
                    .iter()
                    .filter(|d| d.severity == Severity::Warning)
                    .count();
                println!(
                    "\nAccumulated Diagnostics ({} error(s), {} warning(s)):",
                    err_count, warn_count
                );
                for d in &report.diagnostics {
                    let sev = match d.severity {
                        Severity::Error => "ERROR",
                        Severity::Warning => "WARN",
                    };
                    let loc = d
                        .location
                        .as_ref()
                        .map(|l| format!(" ({}:{})", l.file, l.line))
                        .unwrap_or_default();
                    let hint = d
                        .remediation
                        .as_ref()
                        .map(|h| format!(" [hint: {h}]"))
                        .unwrap_or_default();
                    println!(
                        "  [{sev}/{}:{}]{loc}: {}{hint}",
                        d.category, d.code, d.message
                    );
                }
            }
        }
    }
    Ok(())
}

fn print_single_verdict(v: &reqforge_core::RequirementVerdict) {
    println!(
        "{}@{} — {} [{}{}] (required: {})",
        v.id,
        v.version,
        v.title,
        v.tier,
        if v.staleness.is_empty() {
            String::new()
        } else {
            format!(", {:?}", v.staleness)
        },
        v.required_tier
    );
    println!("  Spec: {}:{}", v.location.file, v.location.line);
    if !v.tags.is_empty() {
        println!("  Tags: {}", v.tags.join(", "));
    }
    if let Some(parent) = &v.parent {
        println!("  Parent: {parent}");
    }
    if !v.children.is_empty() {
        println!("  Children: {}", v.children.join(", "));
    }
    println!("  Statement: {}", v.statement);
    if !v.acceptance.is_empty() {
        println!("  Acceptance: {}", v.acceptance);
    }
    if !v.impl_anchors.is_empty() {
        println!("  Implementations ({}):", v.impl_anchors.len());
        for imp in &v.impl_anchors {
            let cov_str = match &imp.coverage {
                Some(c) => format!(
                    "cov={}/{} ({:.0}%)",
                    c.lines_hit,
                    c.lines_executable,
                    c.ratio() * 100.0
                ),
                None => "cov=none".to_string(),
            };
            println!(
                "    - {} ({}:{}-{}, {})",
                imp.symbol, imp.file, imp.span[0], imp.span[1], cov_str
            );
            if let Some(doc) = &imp.doc_summary {
                println!("      Doc: {doc}");
            }
        }
    }
    if !v.verify_anchors.is_empty() {
        println!("  Verifications ({}):", v.verify_anchors.len());
        for ver in &v.verify_anchors {
            println!(
                "    - {} ({}:{}-{}, assertions={}, matched_tests={})",
                ver.symbol,
                ver.file,
                ver.span[0],
                ver.span[1],
                ver.has_assertions,
                ver.matched_tests.len()
            );
        }
    }
    if !v.formal_anchors.is_empty() {
        println!("  Formal Proofs ({}):", v.formal_anchors.len());
        for fm in &v.formal_anchors {
            println!(
                "    - {} ({}:{}-{}, matched_proofs={})",
                fm.symbol,
                fm.file,
                fm.span[0],
                fm.span[1],
                fm.matched_proofs.len()
            );
        }
    }
    if let Some(w) = &v.waiver {
        println!("  Waiver: reviewer={} rationale={}", w.reviewer, w.rationale);
    }
    if !v.reasons.is_empty() {
        println!("  Reasons:");
        for r in &v.reasons {
            println!("    - {r}");
        }
    }
}

