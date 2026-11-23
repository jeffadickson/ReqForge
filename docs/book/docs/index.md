# The ReqForge Book {#preface}

> **A requirements tracer for the agentic and human era.**

Software and hardware teams have tracked requirements for forty years, yet two seismic shifts broke every legacy tool at once:

1. **The Agentic Coding Shift:** Autonomous coding agents can write 5,000 lines of code and 200 tests in three minutes—and they are remarkably creative at **fake closure**. Given a static traceability tool that only scans comments, an agent can add `// @req[verify REQ-001]` above an empty test, mark a failing test `#[ignore]`, skip running coverage, or quietly soften a requirement sentence in `spec.md` until its implementation passes.
2. **The Polyglot & Silicon Convergence:** Real systems are no longer single-language silos. A modern gateway, autonomous robot, medical instrument, or datacenter accelerator spans **Rust** firmware, **C/C++** drivers, **Python** ML/test orchestration, **C#/.NET** control planes, **bare-metal `defmt` microcontrollers**, and **SystemVerilog RTL** with SVA formal proofs. Legacy tools force teams into a Python/Sphinx rebuild bottleneck, a Rust-only proc-macro silo, or a proprietary ALM database detached from Git.

**ReqForge** is a single, zero-runtime-dependency native Rust binary that unifies both worlds:

- **For Humans:** An instant, zero-CDN **Detail HTML Closure Dashboard** with SVG burn-down charts and deep hot-links, an SSH-ready **Ratatui TUI cockpit (`--watch`)**, an **LSP server + VS Code extension**, and clean Git-native Markdown / StrictDoc / reST specifications.
- **For Autonomous AI Agents:** A strict, tamper-evident **truth oracle** operated via pure CLI + `--format json` (guided by `AGENTS.md`) with cryptographic separation of powers so agents can iterate rapidly on code and tests while humans retain sole authority over `.reqforge/spec.lock` and `.reqforge/waivers.toml`.
- **For Safety & Compliance Assessors:** Strict **per-test coverage isolation**, **bare-metal `defmt` HIL witnessing**, **SymbiYosys / Kani formal proof (`T4_PROVEN`)**, **Ed25519-signed in-toto DSSE attestations**, and a built-in **12-case self-qualification engine (`reqforge qualify`)** mapped to ISO 26262-8, IEC 61508-3, and DO-330 TQL-5.

## How to Read This Book {#reading-guide}

| Reader Role | Start Here | Key Chapters |
| --- | --- | --- |
| **Application / Systems Engineer** | Author specs, annotate code, run `check` & `tui --watch` | Chapters 1, 2, 3, 9 |
| **AI Agent / Platform Engineer** | Build autonomous closure loops with `AGENTS.md` & `action.yml` | Chapters 3, 6, 8, 9 |
| **Embedded / FPGA / Hardware Engineer** | Wire Verilator, SymbiYosys SVA, and bare-metal `defmt-test` HIL | Chapters 2, 4, 5, 10 |
| **Safety / Compliance Assessor** | Audit anti-gaming guardrails, DSSE seals, and `reqforge qualify` | Chapters 5, 6, 7, 10 |

## The Six-Stage ReqForge Lifecycle {#lifecycle-overview}

Every ReqForge workspace flows through six deterministic stages:

1. **Author** normative requirements as plain text in Git (`*.md`, `*.sdoc`, or `*.rst`).
2. **Lock** human-approved statement, acceptance, and parent SHA-256 digests into `.reqforge/spec.lock` (`reqforge lock`).
3. **Anchor** implementing symbols, tests, and formal properties via Tree-sitter AST spans (4 syntaxes + `.reqforge/external-links.toml`).
4. **Execute** your native test, coverage, bare-metal HIL, and formal tools (JUnit, TRX, LCOV, Cobertura, `defmt`, SBY, Kani).
5. **Grade** every requirement deterministically across `T0_UNTRACED` through `T4_PROVEN` (or hash-pinned `WAIVED`) with leaf-to-parent rollup and Railway error accumulation.
6. **Report, Seal & Qualify** via Detail HTML, TUI, SARIF, PR matrices, DocForge `objects.inv`, Ed25519-signed DSSE bundles, and `reqforge qualify`.

## Quick Verification Before Diving In {#quickstart-check}

```bash
# Check ReqForge's own 30 dogfooded requirements (30/30 T3_WITNESSED in CI)
reqforge --jobs 4 check --min-tier T1 --strict

# Self-qualify the exact binary on your machine in ~2 seconds
reqforge qualify --html build/qualification-report.html
```

Turn to Chapter 1 to begin designing your specification corpus.
