# AGENTS.md — ReqForge Operating Guide for AI Coding Agents

> **ReqForge** is *a requirements tracer for the agentic and human era*.
> Use the **`reqforge` CLI directly with `--format json`** — it is faster, costs zero schema context tokens, and exposes 100% of engine features.
>
> **Deprecation Notice:** `reqforge mcp` is **deprecated** and retained only for legacy shell-less clients. Prefer the direct CLI commands below.

---

## 1. Golden Rules & Separation of Powers

1. **Never edit human-owned governance files** unless a human explicitly instructs you to:
   - `.reqforge/spec.lock` (human-approved normative requirement hashes)
   - `.reqforge/waivers.toml` (hash-pinned manual review waivers)
2. **Never run `reqforge lock` or `reqforge seal`** on your own initiative to silence a failing check.
3. **Never write empty or assertion-free tests** (`REQ_EMPTY_VERIFY` automatically blocks promotion from `T1` → `T2`).
4. **Never edit normative spec statements** to make a test pass (triggers `REQ_SPEC_TAMPERED` and caps closure at `T0_UNTRACED`).
5. **Always check exit codes & accumulated diagnostics:** ReqForge follows a **panic-free Railway error policy** — it never stops on the first error and reports **all** typed errors together at the end:
   - Exit `0`: All policy gates passed with 0 blocking diagnostics.
   - Exit `1`: Content / traceability / closure policy failure (inspect `diagnostics[]` and `requirements{}`).
   - Exit `2`: Operational or configuration error (all typed errors printed to `stderr`).

---

## 2. Standard Agent Closure Loop

Run these exact commands from the project root (pass `--config <path>` when working inside a subdirectory or fixture):

### Step 1 — Discover Open Work & Gaps
```bash
# List all requirements below T3_WITNESSED with exact blocking reasons
reqforge gaps --min-tier T3 --format json

# Or filter by language, tag, tier, or staleness
reqforge list --lang rust --format json
reqforge list --stale --format json
reqforge metrics --format json
```

### Step 2 — Inspect a Requirement & Ask What Is Missing
```bash
# Full requirement record (statement, acceptance, anchors, doc_summary, coverage, tests, formal proofs)
reqforge get <REQ_ID> --format json

# Deterministic step-by-step promotion instructions for <REQ_ID>
reqforge explain <REQ_ID> --format json
```

### Step 3 — Implement & Annotate Code (Polyglot Tree-sitter AST Anchoring)
Place `@req[...]` comments **immediately above** the implementing symbol, test function, or formal property (attributes/decorators like `#[test]`, `@pytest.mark`, `[Fact]` between the comment and symbol are skipped automatically). Leading `///`, `//!`, `/** ... */`, and C# XML `<summary>` doc-comments are automatically extracted into `doc_summary`.

**Rust**
```rust
/// Computes packet CRC-8 using polynomial 0x07.
// @req[impl REQ-001@v1]
pub fn crc8(data: &[u8]) -> u8 { ... }

// @req[verify REQ-001@v1]
#[test]
fn test_crc8_vectors() {
    assert_eq!(crc8(b"123456789"), 0xF4);
}
```

**Python**
```python
# @req[impl REQ-002@v1]
def classify_packet(dscp: int) -> str: ...

# @req[verify REQ-002@v1]
def test_classify_packet():
    assert classify_packet(46) == "critical"
```

**C / C++**
```cpp
/// Enforces token-bucket ingress burst limits.
// @req[impl REQ-003@v1]
bool TokenBucket::try_consume(int cost) { ... }

// @req[verify REQ-003@v1]
TEST(TokenBucketSuite, RejectsWhenEmpty) {
    EXPECT_FALSE(bucket.try_consume(1));
}
```

**C# (.NET) — Supports `@req[...]`, XDoc XML Tags (`<req/>`, `<satisfies/>`, `<verifies/>`), and `[ReqImpl]`/`[ReqVerify]` Attributes**
```csharp
/// <summary>Parses and validates host:port endpoints.</summary>
/// <satisfies id="REQ-004@v1" />
public static (string Host, int Port) ParseEndpoint(string raw) { ... }

[ReqVerify("REQ-004@v1")]
[Fact]
public void ParseEndpoint_RejectsInvalidPort() {
    Assert.Throws<FormatException>(() => ParseEndpoint("gw:99999"));
}
```

**SystemVerilog (IEEE 1800-2023) — Supports `@req[...]`, Doxygen `@satisfies`, and Synthesis-Safe `(* req_impl = "..." *)` Attributes**
```systemverilog
/// Synchronous FIFO write/read datapath.
// @req[impl REQ-005@v1]
always_ff @(posedge clk or negedge rst_n) begin ... end

// @req[formal REQ-005@v1 prop=p_no_overflow]
p_no_overflow: assert property (@(posedge clk) disable iff (!rst_n)
    full |=> $stable(wr_ptr));
```

*(Also supported: Doxygen `@satisfies` / `\verifies` / `@proves`, Rust `#[req_impl("...")]`, Python `@req_impl("...")` / `@req_verify("...")`, and C++20 `[[req::impl("...")]]`.)*

**Unmodified Third-Party / Vendor Code (Non-Invasive Anchoring)**
If you cannot insert comments into a file, declare symbol bindings in `.reqforge/external-links.toml`:
```toml
schema_version = 1

[[links]]
req_id = "REQ-006"
kind = "impl"
file = "vendor/crc.rs"
symbol = "vendor_crc"
req_version = "v1"
```

### Step 4 — Check Git-Diff Impact
```bash
# Map your working-tree (or --base <ref>) diff hunks to impacted requirements
reqforge impact --format json
reqforge impact --base main --format json
```

### Step 5 — Run Native Evidence Generators & Verify Closure
Run the project's native test, coverage, and formal verification suites (emitting JUnit XML / `.NET TRX` + LCOV / Cobertura + optional SymbiYosys SBY / Kani logs configured in `reqforge.toml`), then verify:

```bash
# Strict policy gate returning exit 0 (pass), 1 (closure/policy gap), or 2 (operational error)
reqforge check --min-tier T3 --strict --format json

# Non-failing full status snapshot
reqforge status --format json
```

---

## 3. Multithreading & Structured Debug Logging

`stdout` is **always kept pure** for `--format json` and `--format csv`. Structured logs go strictly to `stderr` (or `--log-file`):

```bash
# Control Rayon worker threads (-j / --jobs; 0 or omitted = auto CPU cores)
reqforge --jobs 4 check --format json

# Enable structured debug/trace logging on stderr without corrupting JSON stdout
reqforge -vv --log-format json check --format json > report.json 2> debug.jsonl

# Write debug logs to a file (ideal when running TUI or LSP)
reqforge --log-file .reqforge/debug.log --log-level debug tui
```

---

## 4. Complete Command Reference

| Command | Purpose | Machine Output |
| --- | --- | --- |
| `reqforge init` | Initialize starter `reqforge.toml` and `requirements/spec.md` | Exit code |
| `reqforge check [--min-tier T] [--strict]` | Enforce closure policy gates & print all accumulated diagnostics | `--format json` |
| `reqforge status` | Full closure report without failing exit code | `--format json` |
| `reqforge get <ID>` | Inspect one requirement (anchors, coverage, tests, proofs, docs) | `--format json` |
| `reqforge list [--tier] [--tag] [--lang] [--stale]` | Query & filter requirements | `--format json` |
| `reqforge gaps [--min-tier T3]` | List all open gaps below target tier with blocking reasons | `--format json` |
| `reqforge explain <ID>` | Explain current tier and list exact next steps to promote | `--format json` |
| `reqforge metrics` | Open requirements queue, language/tag breakdowns, burn-down | `--format json\|csv` |
| `reqforge snapshot [--label <tag>]` | Append a burn-down snapshot to `.reqforge/history.jsonl` | stdout summary |
| `reqforge impact [--base <ref>]` | Map git diff hunks to impacted requirements | `--format json` |
| `reqforge collect [--only <name>] [--harvest-only] [--qualify] [--export-bundle] [--delta-from <ledger>]` | Run `[collect]` generators & harvest `[evidence]` into deterministic `evidence-manifest.json` with typed pedigrees | `--format json` |
| `reqforge mutate [--req <ID>] [--delta-from <ledger>] [--dry-run] [--output <json>] [--manifest <json>] [--strict]` | Delta-scoped AST-span mutation witnessing (`T3.5_MUTATION_KILLED`) with RAII source restore | `--format json` |
| `reqforge map [--untraced-only]` | Auto-discover & suggest missing `@req[verify]`/`@req[impl]` anchors with `external-links.toml` snippets | `--format json` |
| `reqforge bump [--dry-run]` | Bump `@vN` → `@v(N+1)` on modified specs | stdout diff list |
| `reqforge lock` | *(Human/CI)* Lock normative digests in `.reqforge/spec.lock` | Exit code |
| `reqforge seal [--dsse] [--sign-key <pem>] [--record-history]` | *(Human/CI)* Symlink-safe, TOCTOU-verified closure bundle/signed DSSE | JSON file |
| `reqforge verify-seal <file> [--public-key <pem>] [--check-files]` | Verify closure or qualification DSSE attestation, signature & digests | `--format json` |
| `reqforge qualify [--output <json>] [--html <html|>] [--dsse --sign-key <pem>]` | Run built-in 12-case ISO 26262-8 / IEC 61508-3 / DO-330 tool qualification suite | `--format json` |
| `reqforge export --format <fmt> --output <path>` | Export `html`, `metrics-json`, `metrics-csv`, `bundle`, `needs`, `docforge`, `pr-md`, `sarif` | Output file |
| `reqforge tui [--watch]` | Interactive Ratatui terminal cockpit (gauge + burn-down sparkline + live watch) | TTY |
| `reqforge web [--watch] [--host] [--port]` | Live interactive Detail HTML cockpit server with auto-reload | HTTP |
| `reqforge lsp` | Editor Language Server (diagnostics, hover, definition, rename) | Stdio LSP |
| `reqforge mcp` | **[DEPRECATED]** Legacy read-only stdio MCP adapter | Stdio JSON-RPC |

---

## 5. Closure Tiers & Common Diagnostics Cheat Sheet

| Tier | Meaning | How to Reach It |
| --- | --- | --- |
| `T0_UNTRACED` | Missing impl/verify/formal, OR blocked by `REQ_STALE_SPEC` / `REQ_SPEC_TAMPERED` | Add `@req[impl]` + `@req[verify]`/`@req[formal]` with matching `@vN` |
| `T1_CLAIMED` | Static AST anchors match locked spec version | Run tests emitting JUnit XML / `.NET TRX` with real assertions |
| `T2_EXECUTED` | Linked tests passed (0 failures/skips) + non-empty assertions | Generate LCOV / Cobertura coverage covering every `@req[impl]` span |
| `T3_WITNESSED` | Coverage proves test suite executed every `@req[impl]` AST span | Add `@req[formal]` + passing SymbiYosys SBY or Kani proof |
| `T4_PROVEN` | Formal proof passed and witnessed | Sealed via `reqforge seal --dsse` in CI |
| `WAIVED` | Human-owned hash-pinned waiver in `.reqforge/waivers.toml` | Auto-expires if `req_sha256` or `symbol_sha256` changes |

Key diagnostic codes you may encounter:
- `REQ_EMPTY_VERIFY`: Add meaningful assertions inside the `@req[verify]` test body.
- `REQ_STALE_SPEC`: Update `@req[... ID@vN]` to match the current spec version after verifying compliance.
- `REQ_SPEC_TAMPERED`: Spec text changed relative to `.reqforge/spec.lock`; ask a human to review & run `reqforge lock`.
- `REQ_SUSPECT_PARENT` / `REQ_TRANSITIVE_DEFECT`: Parent or child requirement changed/failed; inspect with `reqforge get <ID>`.
- `REQ_POLICY_TIER`: Requirement achieved a lower tier than required; run `reqforge explain <ID> --format json`.
