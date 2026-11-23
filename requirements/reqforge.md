# ReqForge v0.1 Requirements

Canonical specification for ReqForge's own dogfooded v0.1 engine.

## Configuration

### r[RF-CONF-001@v1] Strict Configuration Loading
ReqForge shall load explicit `--config` or `./reqforge.toml` without ancestor directory crawling or ambient environment overrides, requiring `schema_version = 1` and rejecting unknown keys.
<!-- acceptance: Unit tests confirm schema_version=1 validation, unknown-field rejection, and non-recursive config resolution. -->

## Specification Ingestion

### r[RF-SPEC-001@v1] Markdown Requirement Parsing
ReqForge shall parse Tracey-style Markdown requirements (`r[ID@vN]`) extracting unique identifiers, versions, titles, normative statements, and acceptance criteria with LF-normalized SHA-256 digests.
<!-- acceptance: Unit tests parse valid Markdown specs, detect duplicate IDs, and verify identical SHA-256 across LF and CRLF inputs. -->

### r[RF-SPEC-002@v1] StrictDoc `.sdoc` Ingestion
ReqForge shall parse StrictDoc `.sdoc` catalogues including `[GRAMMAR]`, `[[SECTION]]`, `[REQUIREMENT]`, multiline `>>>...<<<` fields, and `Parent` relations.
<!-- acceptance: Unit tests parse multiline StrictDoc requirements and parent relations without requiring Python or StrictDoc CLI. -->

### r[RF-SPEC-003@v1] reStructuredText / Sphinx-Needs Ingestion
ReqForge shall parse reStructuredText Sphinx-Needs directives (`.. req::`, `.. spec::`) with `:id:`, `:version:`, `:status:`, `:links:`, and `:verification:` options.
<!-- acceptance: Unit tests extract IDs, options, links, and indented statement bodies from .rst files. -->

## Polyglot AST Anchoring

### r[RF-AST-001@v1] Unified Annotation Extraction
ReqForge shall extract compiler- and synthesis-safe `@req[kind ID@vN ...]` annotations from comments across Rust, Python, C/C++, SystemVerilog, and fallback languages.
<!-- acceptance: Unit tests extract impl, verify, formal, and refines annotations with key=value attributes across all supported languages. -->

### r[RF-AST-002@v1] Tree-sitter AST Anchoring & Normalized Symbol Hashing
ReqForge shall bind code annotations to enclosing or following Tree-sitter AST symbols, capturing exact 1-based line spans and comment/whitespace-normalized `symbol_sha256` digests.
<!-- acceptance: Unit tests verify Rust, Python, C++, and SystemVerilog spans and confirm formatting/comment edits preserve symbol_sha256 while logic edits alter it. -->

## Verification Evidence Ingestion

### r[RF-EVID-001@v1] Polyglot Test Report Ingestion
ReqForge shall ingest JUnit XML and `.NET` TRX test reports with strict passed/failed/skipped/errored outcome tracking.
<!-- acceptance: Unit tests parse JUnit XML and TRX reports and preserve zero-skip and failure semantics. -->

### r[RF-EVID-002@v1] Polyglot Coverage Ingestion
ReqForge shall ingest LCOV and Cobertura XML coverage files to compute per-file executed line hits for software and Verilator RTL spans.
<!-- acceptance: Unit tests parse LCOV and Cobertura reports and compute accurate hit counts over AST line ranges. -->

### r[RF-EVID-003@v1] Formal Proof & Hash-Pinned Waiver Ingestion
ReqForge shall ingest SymbiYosys SBY formal status logs and `.reqforge/waivers.toml` manual review records pinned to `(req_sha256, symbol_sha256)`.
<!-- acceptance: Unit tests parse SBY PASS/FAIL logs and expire waivers when either requirement or symbol hash changes. -->

## Closure State Machine & Anti-Gaming

### r[RF-TIER-001@v1] Deterministic Five-Tier Closure Grading
ReqForge shall grade every requirement deterministically across `T0_UNTRACED`, `T1_CLAIMED`, `T2_EXECUTED`, `T3_WITNESSED`, and `T4_PROVEN` while flagging spec and symbol staleness explicitly.
<!-- acceptance: Integration tests verify progression from T0 through T4 and detect STALE_SPEC, STALE_IMPL, and STALE_TEST accurately. -->

### r[RF-GUARD-001@v1] Anti-Gaming & Spec Lock Guardrails
ReqForge shall detect normative spec tampering against `.reqforge/spec.lock`, reject skipped or assertion-free verify tests at `T2`, and require non-zero implementation span coverage at `T3`.
<!-- acceptance: Integration tests confirm tampered specs emit REQ_SPEC_TAMPERED, empty verify tests emit REQ_EMPTY_VERIFY, and uncovered impl spans remain capped at T2. -->

## Incremental Performance & Impact Analysis

### r[RF-CACHE-001@v1] Incremental SQLite Content-Hash Cache
ReqForge shall persist per-file parsed specs and AST anchors in a BLAKE3 content-addressed SQLite cache so warm incremental checks avoid reparsing unchanged files.
<!-- acceptance: Tests verify cache hits on unchanged files, surgical re-parse on dirty files, and sub-50ms warm check latency on the fixture workspace. -->

### r[RF-IMP-001@v1] Git-Diff Impact Analysis
ReqForge shall map changed files and diff line hunks to impacted AST spans and requirement IDs.
<!-- acceptance: Unit and integration tests map modified file hunks to the exact affected requirement IDs. -->

## Exporters & DocForge Bridge

### r[RF-EXP-001@v1] Canonical Bundle, Sphinx-Needs, PR Matrix & SARIF Export
ReqForge shall export deterministic `closure-bundle.json`, Sphinx-Needs `needs.json`, PR Markdown closure matrices, and SARIF 2.1.0 diagnostics.
<!-- acceptance: Unit tests validate valid JSON/Markdown schemas and deterministic ordering across all export formats. -->

### r[RF-EXP-002@v1] Zero-Lock-In DocForge Bridge Export
ReqForge shall export DocForge-compatible Markdown requirement pages with `{#req-ID}` anchors and zlib-compressed Sphinx v2 `objects.inv` inventories (`req:item:ID`).
<!-- acceptance: Tests verify emitted objects.inv decompresses cleanly to valid Sphinx v2 rows and Markdown anchors match requirement IDs. -->

## Agent-Native Control Plane & Interactive GUI

### r[RF-MCP-001@v1] [Deprecated] Non-Certifying Stdio MCP Adapter
ReqForge shall retain a deprecated, strictly read-only stdio JSON-RPC MCP adapter (`req_get`, `req_list_gaps`, `req_impact`, `req_validate_closure`, `req_metrics`, `req_explain_tier`) with no mutation or certification endpoints while directing coding agents to CLI `--format json` via `AGENTS.md`.
<!-- acceptance: Integration tests complete MCP initialize, tools/list, and tools/call round-trips and verify no locking or sealing tools are exposed. -->
<!-- tags: deprecated -->

### r[RF-LSP-001@v1] Stdio Language Server Protocol (LSP) Backend
ReqForge shall provide a stdio LSP server supporting live diagnostics, hover with requirement tier/text, go-to-definition from code annotations to spec locations, requirement ID completion, and cross-file rename refactoring.
<!-- acceptance: Integration tests complete LSP initialize, didOpen, hover, definition, completion, and cross-file rename round-trips. -->

### r[RF-UI-001@v1] Interactive HTML Closure Dashboard & Live Web Cockpit
ReqForge shall generate a self-contained zero-CDN interactive HTML closure dashboard (and serve it live via `reqforge web`) displaying `T0`–`T4` breakdowns, parent-child trees, diagnostics, and AST code spans with per-line coverage hit gutters.
<!-- acceptance: Unit and E2E tests generate valid offline HTML embedding report verdicts and line-coverage code snippets. -->

## Hierarchy, Spec Evolution & Hardened Sealing

### r[RF-HIER-001@v1] Hierarchical Rollup, Suspect-Parent & Policy Rules
ReqForge shall roll up leaf verification tiers to parent requirements (ignoring optional children), flag `SUSPECT_PARENT` when a parent statement changes since lock, propagate `TRANSITIVE_DEFECT`, resolve non-invasive external links, and enforce declarative `[[policy.rules]]`.
<!-- acceptance: Unit tests confirm leaf-to-parent tier rollup, suspect-parent flagging, transitive defect propagation, external-link AST resolution, and tag policy enforcement. -->

### r[RF-BUMP-001@v1] Automatic Spec Version Bumping
ReqForge shall provide `reqforge bump` to detect normative spec changes relative to `.reqforge/spec.lock` and increment `@vN` to `@v(N+1)` cleanly.
<!-- acceptance: Unit tests confirm modified Markdown requirements increment from @v1 to @v2 cleanly. -->

### r[RF-SEAL-001@v1] Hardened Symlink-Safe Sealing & DSSE Attestation
ReqForge shall reject symlinked evidence paths, perform TOCTOU digest re-verification during `reqforge seal`, and optionally wrap the sealed closure bundle in an in-toto Statement v1 DSSE envelope.
<!-- acceptance: Unit tests confirm symlink rejection and valid in-toto Statement v1 DSSE envelope generation. -->

## Polyglot Doc-Comments, Burn-Down Metrics & Terminal Cockpit

### r[RF-AST-003@v1] C# & SystemVerilog Structured Doc-Comment Anchoring
ReqForge shall parse C# (`tree-sitter-c-sharp`) and expanded SystemVerilog symbols (interfaces, packages, classes, properties, sequences), extract leading structured doc-comments (`///`, `/** ... */`, XML `<summary>`) into `doc_summary`, and detect C# test assertions.
<!-- acceptance: Unit tests verify C# method anchoring, XML summary extraction, C# assertion detection, and SystemVerilog doc-comment summaries. -->

### r[RF-MET-001@v1] Open-Requirements Metrics & Burn-Down History
ReqForge shall compute open-requirements queues, per-language and per-tag closure breakdowns, and append-only `.reqforge/history.jsonl` burn-down snapshots exportable to human CLI tables, JSON, CSV, MCP (`req_metrics`), and Detail HTML SVG charts.
<!-- acceptance: Unit tests verify JSONL burn-down persistence, open requirement counts, and language breakdown computation. -->

### r[RF-TUI-001@v1] Interactive Ratatui Terminal Cockpit (TUI)
ReqForge shall provide `reqforge tui`, a Ratatui terminal dashboard displaying a closure progress gauge, open-requirements burn-down sparkline, filterable requirement list, live reload (`r`), and detail inspector with AST spans and doc-comment summaries.
<!-- acceptance: Headless Ratatui TestBackend unit tests verify full cockpit rendering without panics or missing panels. -->

### r[RF-RAIL-001@v1] Panic-Free Railway Error Accumulation & Typed Errors
ReqForge shall model errors as strongly-typed values (`TypedError`, `ErrorCategory`, `Railway<T>`, `ErrorBag`), never crash or panic on malformed inputs, and accumulate all configuration, spec, source, cache, lock, evidence, and seal errors across the full pipeline to report them all deterministically at the end.
<!-- acceptance: Unit tests verify multi-error accumulation across config validation, full evaluation pipelines, and Railway combinators without short-circuiting. -->

### r[RF-CLI-001@v1] Complete CLI Command Surface, Multithreading & Debug Logging
ReqForge shall expose every user function as a first-class CLI command (`init`, `check`, `status`, `get`, `list`, `gaps`, `explain`, `metrics`, `snapshot`, `impact`, `bump`, `lock`, `seal`, `verify-seal`, `export`, `tui`, `web`, `lsp`, and deprecated `mcp`), support deterministic multithreading configurable via `-j/--jobs`, and provide structured debug/trace logging on `stderr` or `--log-file` via `-v`/`--log-level`/`--log-format`.
<!-- acceptance: Unit and CLI integration tests verify byte-identical single- vs multi-threaded evaluation, all query commands, and stderr debug logging without polluting JSON stdout. -->

### r[RF-AST-004@v1] XDoc XML Tags, Doxygen Tags & Native Language Attributes
ReqForge shall extract requirement anchors not only from `@req[...]` comments, but also from C# XDoc XML tags (`<req .../>`, `<satisfies .../>`, `<verifies .../>`, `<proves .../>`), Doxygen/Javadoc tags (`@satisfies`, `@verifies`, `@proves`, `\satisfies`), and native AST attributes/decorators (`[ReqImpl("...")]`, `#[req_impl("...")]`, `@req_impl("...")`, `[[req::impl("...")]]`, and SystemVerilog `(* req_impl = "..." *)`).
<!-- acceptance: Unit tests verify Tree-sitter AST anchoring across C# XDoc, C# attributes, Python decorators, C++ Doxygen, and SystemVerilog synthesis-safe attributes. -->

### r[RF-SEAL-002@v1] Independent Sealed Bundle & DSSE Attestation Verification
ReqForge shall provide `reqforge verify-seal <file>` to independently validate `closure-bundle.json` and in-toto Statement v1 DSSE envelopes, cross-checking subject digests against embedded predicates and optionally re-hashing on-disk artifacts with symlink rejection via Railway error accumulation.
<!-- acceptance: Unit and CLI tests confirm valid DSSE envelopes pass verification while tampered artifacts fail with typed `REQ_VERIFY_SEAL_DIGEST_MISMATCH` errors. -->

### r[RF-EVID-004@v1] Bare-Metal `defmt` & Hardware-in-the-Loop (HIL) Trace Witnessing
ReqForge shall ingest bare-metal `defmt-test`, `probe-rs`, RTT, and UART Hardware-in-the-Loop logs (`evidence.defmt`), extracting executed on-target test pass/fail results (rejecting panics and truncated streams), target hardware provenance metadata, and per-test attributed runtime line witnesses (`└─ ... @ file:line` and `[REQFORGE:WITNESS ...]`) enabling zero-flash-overhead `T3_WITNESSED` (`CoverageScope::PerTest`) closure on target microcontrollers.
<!-- acceptance: Unit and qualification tests verify ANSI-colored defmt-test pass/panic handling, truncated stream rejection, and per-test on-target runtime witness promotion to T3_WITNESSED. -->

### r[RF-QUAL-001@v1] Self-Contained Regulatory Tool Qualification Engine (`reqforge qualify`)
ReqForge shall provide `reqforge qualify` to execute a built-in deterministic positive and negative fault-injection Qualification Test Suite (`QTC-001`..`QTC-012`) bound to the exact running binary's SHA-256 and host environment, emitting machine-readable JSON, audit-ready HTML dossiers, and optionally signed DSSE attestations mapped to ISO 26262-8, IEC 61508-3, and DO-330 TQL-5.
<!-- acceptance: Unit and CLI tests confirm all 12 built-in qualification test cases pass deterministically and produce valid JSON, HTML, and DSSE qualification evidence. -->






