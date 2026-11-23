# ReqForge

[![ReqForge CI](https://github.com/jeffadickson/ReqForge/actions/workflows/ci.yml/badge.svg)](https://github.com/jeffadickson/ReqForge/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/jeffadickson/ReqForge?include_prereleases&label=release)](https://github.com/jeffadickson/ReqForge/releases)
[![License: MIT OR Apache-2.0](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue.svg)](Cargo.toml)

> **A requirements tracer for the agentic and human era.**

**ReqForge** is a blazing-fast, polyglot **Requirements-as-Code & Closure Evidence** engine for **Rust, Python, C/C++, C#, and Verilog/SystemVerilog** (with a deterministic fallback for additional languages).

It closes the **"AI Agent Fake Closure"** gap for autonomous coding agents while giving human engineers a zero-friction **Detail HTML dashboard with hot-links**, a **Ratatui TUI terminal cockpit (`--watch`)**, **open-requirements metrics & burn-down charts**, **cryptographically signed DSSE attestations**, and **LSP + VS Code** integration—all inside a single native Rust binary.

## 5-Line GitHub Action

Drop ReqForge into any repository to enforce `T0`–`T4` closure gates, post/update a sticky PR closure matrix comment, and export HTML / SARIF / signed DSSE attestations:

```yaml
- uses: jeffadickson/ReqForge@v0.1.0
  with:
    min-tier: T3
    strict: "true"
    post-pr-comment: "true"
```

## Highlights

- **Zero Rip-and-Replace Spec Ingestion:** Reads Markdown (`r[REQ-001@v1]`), StrictDoc (`.sdoc`), and reStructuredText / Sphinx-Needs (`.. req::`, `.. spec::`) directly, with support for `optional`, `derived`, and `manual_verification` flags.
- **Polyglot Tree-sitter AST Anchoring, XDoc & Native Attributes:** Embedded `rust`, `python`, `c`, `cpp`, `c-sharp`, and `systemverilog` (IEEE 1800-2023) grammars anchor **4 first-class syntaxes** — universal `@req[...]` comments, **C# XDoc XML tags** (`/// <req kind="impl" id="..."/>`, `<satisfies id="..."/>`, `<verifies id="..."/>`), **Doxygen/Javadoc tags** (`@satisfies`, `\verifies`, `@proves`), and **native language attributes/decorators** (`[ReqImpl("...")]`, `#[req_impl("...")]`, `@req_impl("...")`, `[[req::impl("...")]]`, SystemVerilog `(* req_impl = "..." *)`) — to exact AST line spans with normalized `symbol_sha256` digests and automatic doc-comment extraction (`///`, XML `<summary>`, `/**`). Also supports **non-invasive `.reqforge/external-links.toml`** for unmodified third-party / vendor code.
- **5-Tier Closure Ladder + Per-Test Coverage, Hierarchy & Anti-Gaming:**
  - `T0_UNTRACED`: Missing `@req[impl]` or `@req[verify]`/`@req[formal]` (or blocked by `STALE_SPEC` / `SPEC_TAMPERED`).
  - `T1_CLAIMED`: Static AST-anchored annotations exist and `@vN` matches the locked spec version.
  - `T2_EXECUTED`: Linked tests passed (JUnit XML / `.NET TRX` / bare-metal `defmt-test` HIL logs) with 0 skips/failures and non-empty assertions (`REQ_EMPTY_VERIFY`).
  - `T3_WITNESSED`: Coverage (`LCOV` / `Cobertura`, including `verilator_coverage`, optional SIL/ASIL/DAL **per-test coverage attribution** via `TN:` / `evidence.per_test_lcov` / `require_per_test_coverage = true`, and **zero-flash-overhead bare-metal `defmt` / `probe-rs` HIL `└─ ... @ file:line` per-test runtime witnessing**) proves every `@req[impl]` AST span was executed.
  - `T4_PROVEN`: Formal proof passed (`SymbiYosys SBY` on annotated SVA properties or `Kani` on Rust proof harnesses) and sealed via symlink-safe, TOCTOU-verified `reqforge seal --dsse --sign-key` + `reqforge verify-seal --public-key --check-files` (canonical DSSE v1 PAE signatures with Ed25519/ECDSA/RSA PEM keys).
  - `WAIVED`: Hash-pinned manual inspection/review in human-owned `.reqforge/waivers.toml` bound to `(req_sha256, symbol_sha256)`.
  - **Self-Contained Regulatory Tool Qualification (`reqforge qualify`):** Every `reqforge` binary ships with a built-in 12-case positive & negative fault-injection Qualification Test Suite (`QTC-001`..`QTC-012`) bound to the exact running executable's `binary_sha256` and host OS/arch, emitting machine-readable JSON, print-to-PDF HTML dossiers, and Ed25519-signed DSSE attestations mapped to **ISO 26262-8**, **IEC 61508-3**, and **DO-330 TQL-5**.
  - **Hierarchy & Governance:** Automatic leaf-to-parent rollup (ignoring `optional` children), Doorstop-style `SUSPECT_PARENT` link detection, `TRANSITIVE_DEFECT` propagation, declarative `[[policy.rules]]`, and `reqforge bump`.
- **Metrics, Open Requirements & Burn-Down Charts (`reqforge metrics`, `reqforge snapshot`):** Tracks append-only `.reqforge/history.jsonl` snapshots (or `seal --record-history`), computes open-requirements priority queues and per-language / per-tag closure breakdowns, and exports to terminal tables, `metrics-json`, `metrics-csv`, TUI sparklines, and Detail HTML SVG burn-down charts.
- **Detail HTML Dashboard with Hot-Links (`reqforge export --format html` & `reqforge web --watch`):** Self-contained, zero-CDN interactive cockpit featuring an **Overview & Burn-Down** tab (SVG burn-down & T3+/T4 velocity chart, language breakdown bars, open requirements queue), **Detail Matrix** with shareable `#req=<ID>` URL hash hot-links, clickable Parent/Child chips, `vscode://file/...` + GitHub/GitLab `#Lstart-Lend` source hot-links, doc-comment summaries, live `--watch` auto-reload, and AST code snippets with **line-by-line coverage hit gutters**.
- **Interactive Terminal Cockpit (`reqforge tui --watch`):** Built-in `ratatui` TUI dashboard with a Closure Progress Gauge, Open-Requirements Burn-Down Sparkline, filterable list (`ALL` / `OPEN` / `STALE` / `T3+`), automatic `--watch` reload, and Detail Inspector.
- **Panic-Free Railway Error Policy & Typed Errors (`RF-RAIL-001`):** Zero `anyhow` erasure and zero runtime unwraps—errors are modeled as first-class types (`TypedError`, `ErrorCategory`, `Railway<T>`, `ErrorBag`) with remediation hints. ReqForge never stops on the first invalid config field, bad glob, unreadable file, corrupt cache/lockfile, broken XML/TOML artifact, or seal violation; it accumulates **all** errors across the entire pipeline and reports them deterministically at the end (wrapped in a `catch_unwind` boundary so it never crashes).
- **Multithreaded & Debuggable (`--jobs`, `-v/-vv/-vvv`, `--log-level`, `--log-format`, `--log-file`):** Parallel Rayon execution across file discovery, spec parsing, Tree-sitter AST indexing, evidence ingestion, requirement grading, and snippet extraction — byte-for-byte deterministic at any thread count (`-j 1` vs `-j N`), with structured debug/trace logs written to `stderr` or `--log-file` so `stdout` JSON/CSV stays pure.
- **Complete CLI-First Interface + `AGENTS.md` + LSP + VS Code Extension:** Every single function (`init`, `check`, `status`, `get`, `list`, `gaps`, `explain`, `metrics`, `snapshot`, `impact`, `bump`, `lock`, `seal`, `verify-seal`, `export`, `tui`, `web`, `lsp`) is exposed as a first-class CLI command with `--format human|json`.
  - [AGENTS.md](AGENTS.md): Dedicated operational guide teaching LLM coding agents how to run ReqForge directly via CLI + `--format json` (zero schema-token overhead).
  - `reqforge lsp` + [editors/vscode/](editors/vscode/README.md): Stdio LSP server & ready-to-package VS Code extension providing live diagnostics, hover, go-to-definition, ID completion, and cross-file rename.
  - `reqforge mcp` *(deprecated)*: Legacy read-only stdio JSON-RPC MCP adapter; prefer direct CLI commands + [AGENTS.md](AGENTS.md).
- **The ReqForge Book, Examples, Tutorial & Boundaries:** Read the complete 10-chapter [ReqForge Book](docs/book/docs/index.md) (DocForge-buildable into multi-page HTML, Print HTML, and EPUB via [docs/book/docforge.json](docs/book/docforge.json)), browse copy-pasteable recipes in [docs/examples.md](docs/examples.md), follow [docs/tutorial.md](docs/tutorial.md), and see [BOUNDARIES.md](BOUNDARIES.md) for regulatory competence boundaries.

## Quickstart

```bash
# Build & test the full 11-crate workspace
cargo test --workspace

# Check ReqForge's own 28 dogfooded requirements (28/28 T3_WITNESSED in CI)
cargo run -- --jobs 4 -vv check --min-tier T1 --strict

# Query individual requirements, filter lists, find gaps, or explain next steps (human or JSON)
cargo run -- --config fixtures/polyglot-demo/reqforge.toml get DEMO-CS-001
cargo run -- --config fixtures/polyglot-demo/reqforge.toml list --lang csharp --format json
cargo run -- --config fixtures/polyglot-demo/reqforge.toml gaps --min-tier T3
cargo run -- --config fixtures/polyglot-demo/reqforge.toml explain DEMO-GAP-001

# Inspect metrics, record burn-down snapshots, and export CSV / JSON
cargo run -- --config fixtures/polyglot-demo/reqforge.toml metrics
cargo run -- --config fixtures/polyglot-demo/reqforge.toml snapshot --label sprint-6
cargo run -- --config fixtures/polyglot-demo/reqforge.toml export --format metrics-csv --output build/burndown.csv

# Export the Detail HTML Dashboard with burn-down chart & hot-links
cargo run -- --config fixtures/polyglot-demo/reqforge.toml export --format html --output build/dashboard.html

# Launch live auto-reloading TUI or Web cockpits (--watch)
cargo run -- --config fixtures/polyglot-demo/reqforge.toml --log-file .reqforge/debug.log -vv tui --watch
cargo run -- --config fixtures/polyglot-demo/reqforge.toml web --watch --port 7878

# Cryptographically sign & independently verify a DSSE in-toto closure attestation
openssl genpkey -algorithm ED25519 -out build/priv.pem
openssl pkey -in build/priv.pem -pubout -out build/pub.pem
cargo run -- --config fixtures/polyglot-demo/reqforge.toml seal --dsse --sign-key build/priv.pem --record-history --output build/closure.dsse.json
cargo run -- --config fixtures/polyglot-demo/reqforge.toml verify-seal build/closure.dsse.json --public-key build/pub.pem --check-files

# Export PR Markdown / SARIF / Sphinx-Needs / DocForge (requirements.md + objects.inv)
cargo run -- --config fixtures/polyglot-demo/reqforge.toml export --format pr-md --output build/pr-matrix.md
cargo run -- --config fixtures/polyglot-demo/reqforge.toml export --format sarif --output build/reqforge.sarif
cargo run -- --config fixtures/polyglot-demo/reqforge.toml export --format docforge --output build/docforge-export

# Bump modified requirement versions automatically or inspect git-diff impact
cargo run -- bump --dry-run
cargo run -- impact

# Start LSP (for editors / VS Code extension); see AGENTS.md for LLM CLI usage
cargo run -- lsp
```

## Workspace Architecture

| Crate | Responsibility |
| --- | --- |
| `reqforge-core` | Canonical domain types, Railway `TypedError`/`Railway<T>`/`ErrorBag`, LF-normalized SHA-256 hashing, `T0`–`T4` types, metrics/burn-down models |
| `reqforge-config` | Strict `reqforge.toml` / `reqforge.json` loader (`schema_version = 1`, `deny_unknown_fields`, accumulating validation, `repo_url`, `history_file`, `[[policy.rules]]`) |
| `reqforge-specs` | Markdown (`r[ID@vN]`), StrictDoc (`.sdoc`), and reST Sphinx-Needs (`.. req::`) parsers |
| `reqforge-ast` | Tree-sitter Rust, Python, C/C++, C#, SystemVerilog AST indexer, structured doc-comments (`///`, XML `<summary>`, `/**`), normalized `symbol_sha256`, external-link resolver |
| `reqforge-evidence` | JUnit XML, `.NET TRX`, LCOV, Cobertura XML, SymbiYosys SBY, Kani, external links, and hash-pinned waivers |
| `reqforge-engine` | SQLite + BLAKE3 cache, multithreaded Rayon pipeline, Railway error accumulation, `metrics`/burn-down, `explain`, `bump`, `impact`, TOCTOU/DSSE `seal` |
| `reqforge-export` | Detail HTML dashboard with hot-links & SVG burn-down, `metrics-json`/`metrics-csv`, `closure-bundle.json`, `needs.json`, DocForge MD + Sphinx v2 `objects.inv`, PR MD, SARIF |
| `reqforge-tui` | Ratatui + Crossterm interactive terminal cockpit (`reqforge tui`) with closure gauge, burn-down sparkline, filters, and live inspector |
| `reqforge-lsp` | Stdio LSP server (diagnostics, hover, go-to-definition, completion, cross-file rename) |
| `reqforge-mcp` | *[DEPRECATED]* Legacy read-only stdio JSON-RPC MCP adapter — prefer CLI `--format json` + [AGENTS.md](AGENTS.md) |
| `reqforge-cli` | Single `reqforge` binary (`init`, `check`, `status`, `get`, `list`, `gaps`, `explain`, `metrics`, `snapshot`, `tui`, `impact`, `bump`, `lock`, `seal`, `export`, `web`, `lsp`, deprecated `mcp`) with `--jobs` & structured debug logging |