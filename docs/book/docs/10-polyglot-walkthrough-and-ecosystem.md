# Chapter 10: End-to-End Walkthrough & Ecosystem Comparison {#ch-walkthrough}

To see every piece of ReqForge working together—polyglot specs, six languages, four annotation syntaxes, `T0`–`T4` grading, burn-down history, DSSE signing, and self-qualification—let us walk through the repository's live `fixtures/polyglot-demo/` gateway system and then place ReqForge candidly alongside the wider Requirements-as-Code ecosystem.

## 10.1 The Polyglot Gateway Demo (`fixtures/polyglot-demo/`) {#polyglot-demo}

The demo models a realistic network security gateway spanning **three spec formats** and **five implementation languages** in a single `reqforge.toml`:

- **Markdown (`requirements/gateway.md`):** System parent `DEMO-SYS-001`, Rust CRC-8 `DEMO-RS-001`, Python DSCP classifier `DEMO-PY-001`, C++20 token-bucket rate limiter `DEMO-CPP-001`, C# endpoint config parser `DEMO-CS-001`, manual waiver `DEMO-REV-001`, plus intentional gaps (`DEMO-GAP-001`, `DEMO-STALE-001`).
- **StrictDoc (`requirements/protocol.sdoc`):** Protocol framing requirement parsed with zero Python.
- **reST / Sphinx-Needs (`requirements/hardware.rst`):** SystemVerilog synchronous FIFO datapath (`DEMO-SV-001` → `T3_WITNESSED` via Verilator LCOV + Cocotb JUnit) and FIFO non-overflow invariant (`DEMO-SV-002` → `T4_PROVEN` via SymbiYosys SBY).

### Running the Full Lifecycle Live

```bash
# 1. Execute native Rust, Python (pytest + coverage.py), and C++20 (g++ + gcov) evidence
./fixtures/polyglot-demo/run_live_evidence.sh

# 2. Evaluate all 11 requirements in parallel across 4 threads
reqforge --jobs 4 --config fixtures/polyglot-demo/reqforge.toml status

# 3. Inspect C# XDoc <satisfies> + XML <summary> + .NET TRX + Cobertura 100% witnessing
reqforge --config fixtures/polyglot-demo/reqforge.toml get DEMO-CS-001

# 4. Inspect open requirements queue & 5-sprint burn-down history
reqforge --config fixtures/polyglot-demo/reqforge.toml metrics

# 5. Export Detail HTML dashboard, PR matrix, and DocForge bundle
reqforge --config fixtures/polyglot-demo/reqforge.toml export --format html --output build/polyglot-dashboard.html
reqforge --config fixtures/polyglot-demo/reqforge.toml export --format pr-md --output build/polyglot-pr-matrix.md
reqforge --config fixtures/polyglot-demo/reqforge.toml export --format docforge --output build/polyglot-docforge

# 6. Seal and independently verify an Ed25519-signed DSSE closure attestation
openssl genpkey -algorithm ED25519 -out build/demo.priv.pem
openssl pkey -in build/demo.priv.pem -pubout -out build/demo.pub.pem
reqforge --config fixtures/polyglot-demo/reqforge.toml seal --dsse --sign-key build/demo.priv.pem \
  --output build/polyglot.dsse.json || true
reqforge --config fixtures/polyglot-demo/reqforge.toml verify-seal build/polyglot.dsse.json \
  --public-key build/demo.pub.pem --check-files
```

## 10.2 Self-Dogfooding: ReqForge Tracing Itself (`30/30 T3_WITNESSED`) {#self-dogfooding}

ReqForge enforces its own standards on itself on every push in `.github/workflows/ci.yml`:

1. `cargo clippy --workspace --all-targets -- -D warnings` (0 warnings across all 11 crates).
2. `cargo llvm-cov nextest --workspace --profile ci` generates both JUnit XML and LCOV coverage for all 38 tests.
3. `reqforge --jobs 4 check --min-tier T3 --strict` proves **30 / 30 `RF-*` requirements** achieve `T3_WITNESSED` with 0 diagnostics.
4. `reqforge seal --dsse --sign-key` + `verify-seal --public-key --check-files` signs and verifies the closure attestation.
5. `reqforge qualify --html ... --dsse --sign-key` + `verify-seal --public-key` proves all **12 / 12** qualification cases pass on the exact CI binary (`binary_sha256` verified).

## 10.3 Candid Ecosystem Comparison {#ecosystem-comparison}

ReqForge synthesizes the strongest ideas from the entire Requirements-as-Code landscape while filling the gap none of them cover alone:

| Capability | **ReqForge** | **Mantra** | **Tracey** | **StrictDoc** | **Doorstop** | **Sphinx-Needs** |
| --- | --- | --- | --- | --- | --- | --- |
| **Runtime & Speed** | Single Rust binary + SQLite WAL + Rayon | Rust + SQLite | Rust daemon | Python | Python | Python / Sphinx |
| **Spec Formats** | Markdown, StrictDoc `.sdoc`, reST `.. req::` | Markdown, JSON | Markdown, `.sdoc` | `.sdoc`, ReqIF | 1 YAML per req | reST, MyST |
| **Native Code AST** | **6 langs** (Rust, Py, C/C++, C# XDoc, SV) + external links | Rust proc-macros | Tree-sitter comments | Comments + external | File/line refs | Regex codelinks |
| **Dynamic Tests (`T2`)** | JUnit, `.NET TRX`, bare-metal `defmt`/HIL | JUnit, `embsinth`/`defmt` | No (`T1` max) | JUnit / Robot | No (`T1` max) | JUnit |
| **Coverage Witness (`T3`)** | Suite LCOV/Cobertura, **Per-Test**, Verilator, **`defmt` HIL** | Suite Cobertura | No | No | No | No |
| **Formal Proofs (`T4`)** | **SymbiYosys SBY & Kani** | No | No | No | No | No |
| **Anti-Gaming & Signing** | `spec.lock`, `REQ_EMPTY_VERIFY`, `symbol_sha256`, **Ed25519 DSSE** | Rollup + Review | Version bump | Grammar checks | Reviewed + suspect SHA | Schema rules |
| **Tool Qualification** | **Built-in 12-case `reqforge qualify` + signed DSSE** | Published SIL 2 usage | No | ReqIF/PDF export | No | No |
| **Cockpits & Agent DX** | Detail HTML (`--watch`), TUI (`--watch`), LSP/VS Code, `AGENTS.md`, GitHub Action | CLI + HTML | CLI, LSP, MCP, Web | CLI + Web editor | CLI | Sphinx HTML |

## 10.4 Where to Go Next {#next-steps}

- Copy-pasteable recipes for every spec format, annotation syntax, waiver, bare-metal `defmt` log, and CLI command live in `docs/examples.md`.
- Operational instructions for autonomous coding agents live in `AGENTS.md`.
- Formal competence boundaries for safety assessors live in `BOUNDARIES.md`.

Welcome to verifiable requirements engineering for both humans and autonomous agents.
