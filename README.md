# ReqForge

> **A requirements tracer for the agentic and human era.**

**ReqForge** is a blazing-fast, polyglot **Requirements-as-Code & Closure Evidence** engine for **Rust, Python, C/C++, C#, and Verilog/SystemVerilog** (with a deterministic fallback for additional languages).

It closes the **"AI Agent Fake Closure"** gap for autonomous coding agents while giving human engineers a zero-friction **Detail HTML dashboard with hot-links**, a **Ratatui TUI terminal cockpit**, **open-requirements metrics & burn-down charts**, and **LSP/MCP** integration—all inside a single native Rust binary.

## Highlights

- **Zero Rip-and-Replace Spec Ingestion:** Reads Markdown (`r[REQ-001@v1]`), StrictDoc (`.sdoc`), and reStructuredText / Sphinx-Needs (`.. req::`, `.. spec::`) directly, with support for `optional`, `derived`, and `manual_verification` flags.
- **Polyglot Tree-sitter AST Anchoring, XDoc & Native Attributes:** Embedded `rust`, `python`, `c`, `cpp`, `c-sharp`, and `systemverilog` (IEEE 1800-2023) grammars anchor **4 first-class syntaxes** — universal `@req[...]` comments, **C# XDoc XML tags** (`/// <req kind="impl" id="..."/>`, `<satisfies id="..."/>`, `<verifies id="..."/>`), **Doxygen/Javadoc tags** (`@satisfies`, `\verifies`, `@proves`), and **native language attributes/decorators** (`[ReqImpl("...")]`, `#[req_impl("...")]`, `@req_impl("...")`, `[[req::impl("...")]]`, SystemVerilog `(* req_impl = "..." *)`) — to exact AST line spans with normalized `symbol_sha256` digests and automatic doc-comment extraction (`///`, XML `<summary>`, `/**`). Also supports **non-invasive `.reqforge/external-links.toml`** for unmodified third-party / vendor code.
- **5-Tier Closure Ladder + Hierarchy & Anti-Gaming:**
  - `T0_UNTRACED`: Missing `@req[impl]` or `@req[verify]`/`@req[formal]` (or blocked by `STALE_SPEC` / `SPEC_TAMPERED`).
  - `T1_CLAIMED`: Static AST-anchored annotations exist and `@vN` matches the locked spec version.
  - `T2_EXECUTED`: Linked tests passed (JUnit XML / `.NET TRX`) with 0 skips/failures and non-empty assertions (`REQ_EMPTY_VERIFY`).
  - `T3_WITNESSED`: Coverage (`LCOV` / `Cobertura`, including `verilator_coverage`) proves every `@req[impl]` AST span was executed.
  - `T4_PROVEN`: Formal proof passed (`SymbiYosys SBY` on annotated SVA properties or `Kani` on Rust proof harnesses) and sealed via symlink-safe, TOCTOU-verified `reqforge seal` (`closure-bundle.json` + optional `--dsse` in-toto Statement v1 envelope).
  - `WAIVED`: Hash-pinned manual inspection/review in human-owned `.reqforge/waivers.toml` bound to `(req_sha256, symbol_sha256)`.
  - **Hierarchy & Governance:** Automatic leaf-to-parent rollup (ignoring `optional` children), Doorstop-style `SUSPECT_PARENT` link detection, `TRANSITIVE_DEFECT` propagation, declarative `[[policy.rules]]`, and `reqforge bump`.
- **Metrics, Open Requirements & Burn-Down Charts (`reqforge metrics`, `reqforge snapshot`):** Tracks append-only `.reqforge/history.jsonl` snapshots (or `seal --record-history`), computes open-requirements priority queues and per-language / per-tag closure breakdowns, and exports to terminal tables, `metrics-json`, `metrics-csv`, MCP, TUI sparklines, and Detail HTML SVG burn-down charts.
- **Detail HTML Dashboard with Hot-Links (`reqforge export --format html` & `reqforge web`):** Self-contained, zero-CDN interactive cockpit featuring an **Overview & Burn-Down** tab (SVG burn-down & T3+/T4 velocity chart, language breakdown bars, open requirements queue), **Detail Matrix** with shareable `#req=<ID>` URL hash hot-links, clickable Parent/Child chips, `vscode://file/...` + GitHub/GitLab `#Lstart-Lend` source hot-links, doc-comment summaries, and AST code snippets with **line-by-line coverage hit gutters**.
- **Interactive Terminal Cockpit (`reqforge tui`):** Built-in `ratatui` TUI dashboard with a Closure Progress Gauge, Open-Requirements Burn-Down Sparkline, filterable list (`ALL` / `OPEN` / `STALE` / `T3+`), live reload (`r`), and Detail Inspector.
- **Panic-Free Railway Error Policy & Typed Errors (`RF-RAIL-001`):** Zero `anyhow` erasure and zero runtime unwraps—errors are modeled as first-class types (`TypedError`, `ErrorCategory`, `Railway<T>`, `ErrorBag`) with remediation hints. ReqForge never stops on the first invalid config field, bad glob, unreadable file, corrupt cache/lockfile, broken XML/TOML artifact, or seal violation; it accumulates **all** errors across the entire pipeline and reports them deterministically at the end (wrapped in a `catch_unwind` boundary so it never crashes).
- **Multithreaded & Debuggable (`--jobs`, `-v/-vv/-vvv`, `--log-level`, `--log-format`, `--log-file`):** Parallel Rayon execution across file discovery, spec parsing, Tree-sitter AST indexing, evidence ingestion, requirement grading, and snippet extraction — byte-for-byte deterministic at any thread count (`-j 1` vs `-j N`), with structured debug/trace logs written to `stderr` or `--log-file` so `stdout` JSON/CSV stays pure.
- **Complete CLI-First Interface + `AGENTS.md` + LSP:** Every single function (`init`, `check`, `status`, `get`, `list`, `gaps`, `explain`, `metrics`, `snapshot`, `impact`, `bump`, `lock`, `seal`, `export`, `tui`, `web`) is exposed as a first-class CLI command with `--format human|json`.
  - [AGENTS.md](AGENTS.md): Dedicated operational guide teaching LLM coding agents how to run ReqForge directly via CLI + `--format json` (zero schema-token overhead).
  - `reqforge lsp`: Stdio LSP server providing live diagnostics, hover (requirement text + live closure tier), go-to-definition, ID completion, and cross-file rename.
  - `reqforge mcp` *(deprecated)*: Legacy read-only stdio JSON-RPC MCP adapter; prefer direct CLI commands + [AGENTS.md](AGENTS.md).
- **Examples, Tutorial & Boundaries:** Browse copy-pasteable examples for all spec formats & annotation syntaxes in [docs/examples.md](docs/examples.md), follow the end-to-end walkthrough in [docs/tutorial.md](docs/tutorial.md), and see [BOUNDARIES.md](BOUNDARIES.md) for competence boundaries.

## Quickstart

```bash
# Build & test the full 11-crate workspace
cargo test --workspace

# Lock & check ReqForge's own 26 dogfooded requirements (with optional debug logs & thread control)
cargo run -- lock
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

# Launch the interactive Ratatui TUI terminal cockpit or live web cockpit
cargo run -- --config fixtures/polyglot-demo/reqforge.toml --log-file .reqforge/debug.log -vv tui
cargo run -- --config fixtures/polyglot-demo/reqforge.toml web --port 7878

# Export canonical bundle / DSSE attestation / PR Markdown / SARIF / Sphinx-Needs / DocForge
cargo run -- --config fixtures/polyglot-demo/reqforge.toml seal --dsse --record-history --output build/closure.dsse.json
cargo run -- --config fixtures/polyglot-demo/reqforge.toml export --format pr-md --output build/pr-matrix.md
cargo run -- --config fixtures/polyglot-demo/reqforge.toml export --format sarif --output build/reqforge.sarif
cargo run -- --config fixtures/polyglot-demo/reqforge.toml export --format docforge --output build/docforge-export

# Bump modified requirement versions automatically or inspect git-diff impact
cargo run -- bump --dry-run
cargo run -- impact

# Start LSP (for editors); see AGENTS.md for LLM CLI usage (`reqforge mcp` is deprecated)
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