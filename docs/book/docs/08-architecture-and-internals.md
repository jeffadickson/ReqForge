# Chapter 8: Internals — 11 Crates, Railway Errors & Determinism {#ch-internals}

ReqForge is architected as an **11-crate Rust Edition 2024 workspace** with strict acyclic layering, zero runtime `.unwrap()` calls, zero `anyhow` error erasure, deterministic Rayon parallelism, and a panic-free Railway error policy.

## 8.1 The 11-Crate Layered Architecture {#crate-map}

| Crate | Core Responsibility |
| --- | --- |
| `reqforge-core` | Domain types (`Requirement`, `CodeAnnotation`, `ClosureReport`, `MetricsReport`), LF-normalized SHA-256, and Railway error types (`TypedError`, `ErrorCategory`, `Railway<T>`, `ErrorBag`) |
| `reqforge-config` | Strict `reqforge.toml`/`reqforge.json` loader (`schema_version = 1`, `deny_unknown_fields`, accumulating `validate_config_all`) |
| `reqforge-specs` | Zero-Python parsers for Markdown (`r[ID@vN]`), StrictDoc (`.sdoc`), and reST (`.. req::`) |
| `reqforge-ast` | Embedded Tree-sitter parsers (Rust, Python, C, C++, C#, SystemVerilog), 4 annotation syntaxes, doc-comment extraction, assertion detection, normalized `symbol_sha256` |
| `reqforge-evidence` | Parallel parsers for JUnit XML, `.NET TRX`, LCOV (including `TN:` per-test), Cobertura, bare-metal `defmt` HIL, SymbiYosys SBY, Kani, external links, and waivers |
| `reqforge-engine` | Incremental SQLite WAL + BLAKE3 cache, Rayon parallel pipeline, T0–T4 grading, rollup, `bump`, `impact`, `metrics`, `seal`/`verify-seal`, and `qualify` |
| `reqforge-export` | Detail HTML dashboard, `metrics-json`, `metrics-csv`, `closure-bundle.json`, `needs.json`, DocForge bundle (`requirements.md` + Sphinx v2 `objects.inv`), PR Markdown, SARIF 2.1.0 |
| `reqforge-tui` | Built-in `ratatui` + `crossterm` interactive terminal cockpit (`--watch`) with headless `TestBackend` verification |
| `reqforge-lsp` | Stdio LSP 3.17 server (live diagnostics, hover, go-to-definition, ID completion, cross-file rename) |
| `reqforge-mcp` | *[Deprecated]* Legacy read-only stdio JSON-RPC MCP adapter retained for shell-less clients |
| `reqforge-cli` | Strongly-typed `CliError` + `catch_unwind` safety boundary exposing all 19 commands with `-j/--jobs` and structured `tracing` logs |

## 8.2 Panic-Free Railway Error Accumulation (`RF-RAIL-001`) {#railway-errors}

Standard `Result<T, E>` pipelines fail fast on the very first error—forcing developers and AI agents through ten slow fix-and-rerun cycles when a workspace has ten broken items.

ReqForge models errors as **first-class typed values** in `crates/reqforge-core/src/railway.rs`:

- **`ErrorCategory`:** `config`, `spec`, `source`, `evidence`, `policy`, `security`, `cache`, `io`, `export`, `internal`.
- **`TypedError`:** Carries stable `code`, `category`, `severity`, `message`, optional `SourceLocation`, optional `req_id`, and actionable `remediation` hint.
- **`Railway<T>` & `ErrorBag`:** Accumulate errors across independent stages (`and_then_accumulate`, `combine`) and sort them deterministically (`sort_typed_errors`) before reporting **every single error together at the end**.
- **Graceful Degradation:** Even if `.reqforge/cache.db` is corrupt or read-only, ReqForge emits a `REQ_CACHE_DEGRADED` warning and continues uncached rather than crashing.
- **Process Safety Boundary:** `reqforge-cli` wraps `run(cli)` in `std::panic::catch_unwind` and maps exit codes cleanly:
  - Exit `0`: All policy gates passed with 0 blocking diagnostics.
  - Exit `1`: Content / traceability / closure policy failure.
  - Exit `2`: Operational or configuration error (all accumulated typed errors printed to `stderr`).

## 8.3 Multithreaded Determinism & Incremental SQLite Cache {#parallel-determinism}

ReqForge exploits multi-core CPUs across six stages using Rayon (`--jobs N`, `0` = auto cores):

1. **Concurrent File Discovery:** `rayon::join` walks specs and sources in parallel, then sorts discovered paths lexicographically.
2. **Two-Tier Incremental Cache (`cache.rs`):** SQLite WAL stores `(rel_path, mtime_ns, size, blake3, payload)`. Fast-path hits match `(mtime_ns, size)` without reading the file; secondary hits match `blake3` (catching `git checkout` mtime bumps without re-running Tree-sitter!).
3. **Parallel Spec & Tree-sitter Parsing:** Cache misses parse concurrently via `into_par_iter()`, collecting in deterministic input order.
4. **Parallel Evidence Ingestion:** Every JUnit, TRX, LCOV, Cobertura, `defmt`, SBY, and Kani artifact parses concurrently across worker threads.
5. **Parallel Grading & Snippet Extraction:** `req_map.par_iter()` grades every requirement independently, then merges into an ordered `BTreeMap<String, RequirementVerdict>` before fixed-point hierarchical rollup.

Because every reduction uses sorted inputs and `BTreeMap` / `sort_diagnostics`, **1-thread (`-j 1`) and N-thread (`-j 8`) evaluations are byte-for-byte identical**—verified continuously by both unit tests and `QTC-011`.

## 8.4 Pure Stdout & Structured Debug Logging (`tracing`) {#structured-logging}

Machine consumers (`jq`, CI scripts, LLM agents) require `stdout` to stay 100% uncorrupted JSON or CSV. ReqForge routes all structured `tracing` logs strictly to `stderr` (or `--log-file <path>`):

```bash
# Compact debug logs on stderr while stdout remains pure JSON
reqforge --jobs 4 -vv check --format json > report.json 2> debug.log

# Machine-parseable JSONL trace logs
reqforge --log-level trace --log-format json status --format json > status.json 2> trace.jsonl

# File logging (recommended for TUI and LSP sessions)
reqforge --log-file .reqforge/debug.log --log-level debug tui --watch
```
