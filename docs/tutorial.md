# ReqForge — Living Instructional Tutorial & End-to-End Guide

> **A requirements tracer for the agentic and human era.**

This tutorial walks through a complete polyglot **Requirements-as-Code & Closure Evidence** lifecycle using the runnable fixture in [`fixtures/polyglot-demo/`](../fixtures/polyglot-demo/) (spanning **Rust, Python, C++20, C#, and SystemVerilog** across Markdown, StrictDoc `.sdoc`, and reStructuredText Sphinx-Needs specs).

> **Keep Up to Date:** Every command below runs directly against the current ReqForge workspace and is verified by `cargo test --workspace`.

---

## 1. Initialize & Lock Normative Requirements

Author requirements in whatever format your team already uses:

- **Markdown (`r[ID@vN]`):** [`fixtures/polyglot-demo/requirements/gateway.md`](../fixtures/polyglot-demo/requirements/gateway.md)
- **StrictDoc (`.sdoc`):** [`fixtures/polyglot-demo/requirements/protocol.sdoc`](../fixtures/polyglot-demo/requirements/protocol.sdoc)
- **reStructuredText / Sphinx-Needs (`.. req::`):** [`fixtures/polyglot-demo/requirements/hardware.rst`](../fixtures/polyglot-demo/requirements/hardware.rst)

Lock approved normative digests (and parent hashes for Doorstop-style `SUSPECT_PARENT` detection) into `.reqforge/spec.lock`:

```bash
cargo run -- --config fixtures/polyglot-demo/reqforge.toml lock
```

Protect `.reqforge/spec.lock` and `.reqforge/waivers.toml` via repository `CODEOWNERS` so coding agents cannot approve their own spec edits or waivers.

---

## 2. Anchor Code & Hardware with Compiler-/Synthesis-Safe Comments

Annotate implementations (`@req[impl]`), tests (`@req[verify]`), and formal proofs (`@req[formal]`):

```rust
// Rust — fixtures/polyglot-demo/rust/src/lib.rs
// @req[impl DEMO-RUST-001@v1]
pub fn crc8(data: &[u8]) -> u8 { ... }

// @req[verify DEMO-RUST-001@v1]
#[test]
fn test_crc8_known_vectors() {
    assert_eq!(crc8(b"123456789"), 0xF4);
}
```

```python
# Python — fixtures/polyglot-demo/python/router.py
# @req[impl DEMO-PY-001@v1]
def classify_packet(dscp: int) -> str: ...
```

```cpp
// C++20 — fixtures/polyglot-demo/cpp/limiter.cpp
// @req[impl DEMO-CPP-001@v1]
bool TokenBucket::try_consume(int cost) { ... }
```

```systemverilog
// SystemVerilog — fixtures/polyglot-demo/rtl/sync_fifo.sv
// @req[impl DEMO-SV-001@v1]
// @req[impl DEMO-SV-002@v1]
always_ff @(posedge clk or negedge rst_n) begin ... end

// @req[formal DEMO-SV-002@v1 prop=p_no_overflow]
p_no_overflow: assert property (@(posedge clk) disable iff (!rst_n)
    full |=> $stable(wr_ptr));
```

For **unmodified third-party or vendor code** (where you cannot insert comments), declare non-invasive symbol anchors in `.reqforge/external-links.toml`:

```toml
schema_version = 1

[[links]]
req_id = "LEAF-1"
kind = "impl"
file = "vendor/crc.rs"
symbol = "vendor_crc"
req_version = "v1"
```

---

## 3. Run Native Tests, Coverage & Formal Proofs (`T2` → `T3` → `T4`)

Run the live polyglot evidence script (executes Rust `cargo test`, Python `pytest` + `coverage xml`, and C++ `g++ --coverage` + `gcov`; pass `--live-rtl` when SymbiYosys is installed):

```bash
./fixtures/polyglot-demo/run_live_evidence.sh
```

Then run ReqForge:

```bash
cargo run -- --config fixtures/polyglot-demo/reqforge.toml status
```

Expected highlights:
- `DEMO-SV-002` → **`T4_PROVEN`** (SymbiYosys SBY induction proof + `c_fifo_full` cover property reached)
- `DEMO-RUST-001`, `DEMO-SDOC-001`, `DEMO-PY-001`, `DEMO-CPP-001`, `DEMO-SV-001` → **`T3_WITNESSED`** (tests passed AND coverage hit the exact AST span of each `@req[impl]`)
- `DEMO-REV-001` → **`WAIVED`** (hash-pinned manual inspection in `.reqforge/waivers.toml`)
- `DEMO-FAKE-001` → **`T1_CLAIMED [EmptyVerify]`** (anti-gaming rejected assertion-free test!)
- `DEMO-STALE-001` → **`T0_UNTRACED [StaleSpec]`** (annotation pinned `@v1` against `@v2` spec!)
- `DEMO-GAP-001` → **`T0_UNTRACED`** (missing implementation & verification)

---

## 4. Evolve Specs Without Repo-Wide Invalidation

When a requirement changes:

```bash
# Preview and bump @v1 -> @v2 on modified specs
cargo run -- bump --dry-run
cargo run -- bump

# See which requirements are impacted by your current git diff hunks
cargo run -- impact
```

Formatting or comment-only edits inside an anchored function do **not** change `symbol_sha256` (Tree-sitter token-stream normalization), while any logic token edit immediately flags drift.

---

## 5. Query Commands, Debug Logging, Multithreading, TUI & Detail HTML

```bash
# Query individual requirements, filter lists, find gaps, or explain next steps (human or JSON)
# Use --jobs N to control Rayon worker threads and -v/-vv/-vvv (or --log-level/--log-file) for debug logs on stderr
cargo run -- --config fixtures/polyglot-demo/reqforge.toml --jobs 4 -vv get DEMO-CS-001
cargo run -- --config fixtures/polyglot-demo/reqforge.toml list --lang csharp --format json
cargo run -- --config fixtures/polyglot-demo/reqforge.toml gaps --min-tier T3
cargo run -- --config fixtures/polyglot-demo/reqforge.toml explain DEMO-GAP-001

# View open-requirements queue, language breakdowns & burn-down history
cargo run -- --config fixtures/polyglot-demo/reqforge.toml metrics
cargo run -- --config fixtures/polyglot-demo/reqforge.toml snapshot --label sprint-6
cargo run -- --config fixtures/polyglot-demo/reqforge.toml export --format metrics-csv --output build/burndown.csv

# Launch the interactive Ratatui TUI terminal cockpit (filterable + burn-down sparkline)
cargo run -- --config fixtures/polyglot-demo/reqforge.toml --log-file .reqforge/debug.log -vv tui

# Generate the Detail HTML Closure Dashboard (SVG burn-down + #req= hot-links + vscode:// & GitHub links)
cargo run -- --config fixtures/polyglot-demo/reqforge.toml export --format html --output build/dashboard.html

# Or launch the live interactive web cockpit locally
cargo run -- --config fixtures/polyglot-demo/reqforge.toml web --port 7878

# Seal a symlink-safe, TOCTOU-verified in-toto DSSE attestation (and append burn-down history)
cargo run -- --config fixtures/polyglot-demo/reqforge.toml seal --dsse --record-history --output build/closure.dsse.json

# Export PR closure matrix, SARIF 2.1.0, Sphinx-Needs, or DocForge Markdown + objects.inv
cargo run -- --config fixtures/polyglot-demo/reqforge.toml export --format pr-md --output build/pr-matrix.md
cargo run -- --config fixtures/polyglot-demo/reqforge.toml export --format sarif --output build/reqforge.sarif
cargo run -- --config fixtures/polyglot-demo/reqforge.toml export --format docforge --output build/docforge-export

# Connect editors (LSP); for AI coding agents use CLI `--format json` per AGENTS.md (`reqforge mcp` is deprecated)
cargo run -- lsp
```
