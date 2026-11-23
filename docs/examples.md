# ReqForge Complete Examples Guide

> **A requirements tracer for the agentic and human era.**
>
> Copy-pasteable, verified examples for **every supported requirement specification format**, **every code/XDoc/Doxygen/attribute annotation syntax**, **governance manifests**, and **export/verification workflows**.

---

## 1. How Requirements Are Specified (All 3 Supported Spec Formats)

ReqForge ingests all three formats natively with **zero Python dependencies** and **LF-normalized SHA-256 hashing** (so Windows CRLF and Linux LF produce identical hashes). You can mix all three formats in the same repository.

### 1.1 Markdown (`*.md`) — `r[ID@vN]` (Tracey-Inspired)

Supports both heading form (`### r[ID@vN] Title`) and inline paragraph form (`r[ID@vN] Title`). Metadata lives in standard HTML comments so any Markdown viewer renders cleanly.

```markdown
# Gateway Requirements

### r[GW-SYS-001@v1] End-to-End Packet Integrity
The gateway shall protect every ingress packet against corruption and rate abuse.
<!-- tags: security, system -->
<!-- min_tier: T3 -->

### r[GW-CRC-001@v2] Packet CRC-8 Integrity
The Rust framing layer shall compute an 8-bit CRC (polynomial `0x07`) over every
non-empty packet payload and reject frames with mismatched checksums.
<!-- parent: GW-SYS-001 -->
<!-- acceptance: Unit tests verify standard test vectors and execute the crc8 AST span. -->
<!-- tags: rust, framing, security -->
<!-- min_tier: T3 -->

### r[GW-OPT-001@v1] Optional Debug Metrics Counter
The gateway may expose an optional debug packet counter when compiled with `debug_metrics`.
<!-- parent: GW-SYS-001 -->
<!-- optional: true -->

### r[GW-DER-001@v1] Internal Ring-Buffer Power-of-Two Sizing
Internal FIFO depth shall be a power of two to enable single-cycle pointer wraparound.
<!-- derived: true -->
<!-- tags: rtl, hardware -->

### r[GW-REV-001@v1] Board Reset Pulse Timing Margin
External hardware reset shall remain asserted for at least 4 clock cycles on power-on.
<!-- manual_verification: true -->
<!-- acceptance: Verified by oscilloscope capture and hash-pinned review waiver. -->
```

**Supported Markdown Metadata Comments:**
| Comment | Effect |
| --- | --- |
| `<!-- acceptance: ... -->` (or `verification:`) | Normative acceptance criterion (hashed in `spec.lock`) |
| `<!-- parent: <PARENT_ID> -->` | Hierarchical link for leaf-to-parent tier rollup & `SUSPECT_PARENT` |
| `<!-- tags: a, b, c -->` | Tags matched by `[[policy.rules]]`, `reqforge list --tag`, and metrics |
| `<!-- min_tier: T0\|T1\|T2\|T3\|T4 -->` | Per-requirement minimum closure tier override |
| `<!-- optional: true -->` | Excluded from blocking parent rollup tier |
| `<!-- derived: true -->` | Exempt from `require_parent = true` policy rules |
| `<!-- manual_verification: true -->` | Marks requirement as inspection/waiver-verified |

---

### 1.2 StrictDoc (`*.sdoc`) — Native Zero-Python Ingestion

Parses `[DOCUMENT]`, `[GRAMMAR]`, `[[SECTION]]`, `[REQUIREMENT]`, multiline `>>> ... <<<` blocks, and `RELATIONS:` directly (tested against real 125-requirement `.sdoc` corpora like `DocForge/requirements/docforge.sdoc`).

```sdoc
[DOCUMENT]
TITLE: Protocol Requirements

[[SECTION]]
TITLE: Framing Safety

[REQUIREMENT]
UID: PROTO-001
VERSION: v1
TITLE: Reject Empty Frame Payload
STATEMENT: >>>
The framing parser shall reject zero-length payloads and return a structured error
rather than panicking or computing a checksum over empty memory.
<<<
COMMENT: >>>
Acceptance: Unit test passes on empty input and coverage executes parse_frame.
<<<
TAGS: rust, safety, protocol
MIN_TIER: T3
RELATIONS:
- TYPE: Parent
  VALUE: GW-SYS-001

[[/SECTION]]
```

---

### 1.3 reStructuredText / Sphinx-Needs (`*.rst`)

Parses `.. req::`, `.. spec::`, and `.. requirement::` directives with Sphinx-Needs options.

```rst
Hardware RTL Requirements
=========================

.. req:: Synchronous FIFO Overflow Safety
   :id: HW-FIFO-002
   :version: v1
   :links: GW-SYS-001
   :tags: rtl, formal, safety
   :min_tier: T4
   :acceptance: SymbiYosys formal proof proves p_no_overflow and reaches c_fifo_full.

   When the synchronous FIFO asserts ``full``, the write pointer ``wr_ptr``
   shall remain stable on the next rising clock edge regardless of ``wr_en``.

.. spec:: Optional Debug Tap
   :id: HW-DBG-001
   :parent: HW-FIFO-002
   :optional: true

   An optional JTAG debug tap may mirror internal FIFO fill level.
```

---

## 2. How Code, Tests & Formal Proofs Are Annotated (All 4 Syntaxes)

ReqForge embeds Tree-sitter grammars for **Rust, Python, C, C++, C#, and SystemVerilog (IEEE 1800-2023)** and anchors **four first-class traceability syntaxes** to exact AST spans `[start_line..=end_line]` with comment/whitespace-normalized `symbol_sha256` hashes:

1. **Universal Comment Tag:** `@req[impl|verify|formal|refines <ID>[@vN] [key=val ...]]`
2. **C# / .NET XDoc XML Tags:** `<req kind="..." id="..." version="v1" />`, `<satisfies id="..." />`, `<verifies id="..." />`, `<proves id="..." />`
3. **Doxygen / Javadoc Tags:** `@satisfies <ID>[@vN]`, `\verifies <ID>[@vN]`, `@proves <ID>[@vN]`
4. **Native Language Attributes & Decorators (AST nodes):** `[ReqImpl("...")]`, `#[req_impl("...")]`, `@req_impl("...")`, `[[req::impl("...")]]`, `(* req_impl = "..." *)`

*(Prose examples wrapped in backticks inside doc-comments — such as `` `<satisfies id="..." />` `` — are automatically ignored so documentation comments never trigger false positives.)*

---

### 2.1 Rust (`.rs`)

Supports `// @req[...]`, `///` / `//!` doc-comment extraction (`doc_summary`), Doxygen tags, and Rust attributes `#[req_impl("...")]` / `#[req_verify("...")]` / `#[req(impl, "...")]`.

```rust
/// Computes an 8-bit CRC using polynomial 0x07.
// @req[impl GW-CRC-001@v2]
pub fn crc8(data: &[u8]) -> u8 {
    let mut crc = 0u8;
    for &byte in data {
        crc ^= byte;
        for _ in 0..8 {
            crc = if (crc & 0x80) != 0 { (crc << 1) ^ 0x07 } else { crc << 1 };
        }
    }
    crc
}

// @req[verify GW-CRC-001@v2]
#[test]
fn test_crc8_known_vectors() {
    assert_eq!(crc8(b"123456789"), 0xF4);
}

// Formal proof harness for Kani (T4_PROVEN):
// @req[formal GW-CRC-001@v2 prop=verify_crc8_no_panic]
#[cfg(kani)]
#[kani::proof]
fn verify_crc8_no_panic() {
    let input: [u8; 4] = kani::any();
    let _ = crc8(&input);
}
```

---

### 2.2 Python (`.py`)

Supports `# @req[...]`, function/class docstrings, and native Python decorators (`@req_impl("...")`, `@req_verify("...")`, `@req("impl", "...")`).

```python
# @req[impl GW-PY-001@v1]
def classify_packet(dscp: int) -> str:
    """Classify packet QoS priority from DSCP field."""
    if dscp >= 46:
        return "critical"
    if dscp >= 24:
        return "high"
    return "normal"

# Native decorator syntax also works (with optional pytest wildcard matching):
@req_verify("GW-PY-001@v1", test="test_router.py::test_classify_packet*")
def test_classify_packet():
    assert classify_packet(46) == "critical"
    assert classify_packet(24) == "high"
    assert classify_packet(0) == "normal"
```

---

### 2.3 C & C++20 (`.c`, `.h`, `.cpp`, `.hpp`)

Supports `// @req[...]`, `/* ... */`, Doxygen `@satisfies` / `\verifies`, C++20 `[[req::impl("...")]]` / `[[req::verify("...")]]`, and GoogleTest `TEST(Suite, Case)` / `TEST_F` / `TEST_P`.

```cpp
/// Enforces token-bucket ingress burst limits.
/// @satisfies GW-CPP-001@v1
bool TokenBucket::try_consume(int cost) {
    if (cost <= 0 || tokens_ < cost) {
        return false;
    }
    tokens_ -= cost;
    return true;
}

// @req[verify GW-CPP-001@v1]
TEST(TokenBucketSuite, RejectsWhenDepleted) {
    TokenBucket bucket(/*capacity=*/2);
    EXPECT_TRUE(bucket.try_consume(2));
    EXPECT_FALSE(bucket.try_consume(1));
}
```

---

### 2.4 C# / .NET (`.cs`) — XDoc XML Tags & Native `[Req*]` Attributes

C# supports **three** idiomatic styles — including **XDoc XML tags** that live cleanly inside standard `///` XML documentation alongside `<summary>` (so one doc block feeds both DocForge/Roslyn XML docs and ReqForge closure!).

```csharp
namespace Gateway.Config
{
    public sealed class ConfigLoader
    {
        /// <summary>
        /// Parses and validates gateway host:port endpoints, rejecting ports outside [1, 65535].
        /// </summary>
        /// <satisfies id="GW-CS-001@v1" />
        /// <req kind="impl" id="GW-CS-002" version="v1" />
        public static (string Host, int Port) ParseEndpoint(string raw)
        {
            var parts = raw.Split(':');
            if (parts.Length != 2 || !int.TryParse(parts[1], out var port) || port < 1 || port > 65535)
                throw new FormatException($"Invalid endpoint: {raw}");
            return (parts[0].Trim(), port);
        }

        // Native C# attribute syntax (also supports [ReqImpl("...")], [Requirement("...", Kind = "verify")]):
        [ReqVerify("GW-CS-001@v1")]
        [Fact]
        public void ParseEndpoint_ValidatesPortRange()
        {
            var (host, port) = ParseEndpoint("gw.internal:8443");
            Assert.Equal("gw.internal", host);
            Assert.Equal(8443, port);
        }
    }
}
```

---

### 2.5 SystemVerilog / Verilog (`.sv`, `.v`) — IEEE 1800-2023

Anchors `module`, `interface`, `package`, `class` (UVM), `always_ff` / `always_comb`, `function`, `task`, `property`, `sequence`, and SVA `assert property` / `cover property`. Supports `// @req[...]`, `///` doc-comments, Doxygen `@satisfies` / `\proves`, and synthesis-safe IEEE 1800 attributes `(* req_impl = "..." *)`.

```systemverilog
/// Parameterized single-clock synchronous FIFO.
(* req_impl = "HW-FIFO-001@v1" *)
module sync_fifo #(
    parameter int WIDTH = 8,
    parameter int DEPTH = 8
) (
    input  logic             clk,
    input  logic             rst_n,
    input  logic             wr_en,
    input  logic [WIDTH-1:0] wr_data,
    input  logic             rd_en,
    output logic [WIDTH-1:0] rd_data,
    output logic             full,
    output logic             empty
);
    /// Synchronous write/read pointer update with full/empty gating.
    // @req[impl HW-FIFO-001@v1]
    // @req[impl HW-FIFO-002@v1]
    always_ff @(posedge clk or negedge rst_n) begin
        // ...
    end

`ifdef FORMAL
    // @req[formal HW-FIFO-002@v1 prop=p_no_overflow]
    p_no_overflow: assert property (@(posedge clk) disable iff (!rst_n)
        full |=> $stable(wr_ptr));

    c_fifo_full: cover property (@(posedge clk) disable iff (!rst_n)
        full);
`endif
endmodule
```

---

### 2.6 Unmodified Third-Party / Vendor Code (`.reqforge/external-links.toml`)

When you cannot modify a vendor file to insert comments or attributes, bind requirements non-invasively by `(file, symbol)` — ReqForge still resolves the real Tree-sitter AST span and computes `symbol_sha256`!

```toml
schema_version = 1

[[links]]
req_id = "GW-CRC-001"
kind = "impl"
file = "vendor/crc32c.rs"
symbol = "vendor_crc"
req_version = "v2"
```

---

## 3. Configuration, Policy Rules & Governance Examples

### 3.1 `reqforge.toml`

```toml
schema_version = 1

[project]
name = "polyglot-gateway"
version = "1.0.0"
repo_url = "https://github.com/my-org/polyglot-gateway/blob/main"

[specs]
paths = [
    "requirements/**/*.md",
    "requirements/**/*.sdoc",
    "requirements/**/*.rst",
]
lock_file = ".reqforge/spec.lock"

[sources]
paths = [
    "rust/src/**/*.rs",
    "python/**/*.py",
    "cpp/**/*.{hpp,cpp}",
    "csharp/**/*.cs",
    "rtl/**/*.{sv,py}",
]
exclude = ["**/target/**", "**/build/**", "**/__pycache__/**"]
external_links = ".reqforge/external-links.toml"

[evidence]
junit = ["evidence/junit/*.xml"]
trx = ["evidence/trx/*.trx"]
lcov = ["evidence/coverage/*.info"]
cobertura = ["evidence/coverage/*.xml"]
sby = ["evidence/sby/logfile.txt"]
kani = ["evidence/kani/*.log"]
waivers = ".reqforge/waivers.toml"

[policy]
default_min_tier = "T2"
require_spec_lock = true
require_non_empty_assertions = true
min_impl_line_coverage = 0.01

[[policy.rules]]
when_tag = "safety"
min_tier = "T3"
require_parent = true
require_per_test_coverage = true   # requires per-test LCOV (`TN:` or `evidence.per_test_lcov`) / Cobertura

[[policy.rules]]
when_tag = "formal"
min_tier = "T4"

[cache]
path = ".reqforge/cache.db"
history_file = ".reqforge/history.jsonl"
```

### 3.2 Hash-Pinned Manual Review Waivers (`.reqforge/waivers.toml`)

Waivers auto-expire (`REQ_WAIVER_EXPIRED`) the instant either the requirement text (`req_sha256`) or implementation AST (`symbol_sha256`) changes.

```toml
schema_version = 1

[[waivers]]
req_id = "GW-REV-001"
reviewer = "alice@example.com"
rationale = "Verified 4-cycle reset pulse margin on rev-B board scope capture #42."
req_sha256 = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
```

---

## 4. End-to-End Verification, Signing & Live Watch Examples

```bash
# 1. Human locks approved normative specs
reqforge lock

# 2. Check all requirements (multithreaded, debug logs on stderr, JSON on stdout)
reqforge --jobs 4 -vv check --min-tier T3 --strict --format json > report.json 2> debug.log

# 3. Query & inspect gaps or individual requirements
reqforge gaps --min-tier T3
reqforge get GW-CS-001
reqforge explain GW-CRC-001

# 4. Record burn-down snapshot & export metrics
reqforge snapshot --label sprint-12
reqforge metrics --format csv > burndown.csv

# 5. Export Detail HTML dashboard (with burn-down chart + #req= & vscode:// & GitHub hot-links)
reqforge export --format html --output build/dashboard.html

# 6. Export DocForge bundle (requirements.md + Sphinx v2 objects.inv + needs.json + closure-bundle.json)
reqforge export --format docforge --output build/docforge

# 7. Live auto-reloading dashboards while coding (--watch)
reqforge tui --watch
reqforge web --watch --port 7878

# 8. Cryptographically sign an in-toto DSSE attestation (Ed25519/ECDSA/RSA PEM) & independently verify it
openssl genpkey -algorithm ED25519 -out .reqforge/signing.priv.pem
openssl pkey -in .reqforge/signing.priv.pem -pubout -out .reqforge/signing.pub.pem
reqforge seal --dsse --sign-key .reqforge/signing.priv.pem --record-history --output build/closure.dsse.json
reqforge verify-seal build/closure.dsse.json --public-key .reqforge/signing.pub.pem --check-files

# 9. Run the built-in 12-case Regulatory Tool Qualification Suite (ISO 26262-8 / IEC 61508-3 / DO-330)
reqforge qualify --html build/qualification-report.html --dsse --sign-key .reqforge/signing.priv.pem --output build/qualification.dsse.json
reqforge verify-seal build/qualification.dsse.json --public-key .reqforge/signing.pub.pem
```

---

## 5. Bare-Metal Microcontroller & Hardware-in-the-Loop (`evidence.defmt`)

For resource-constrained microcontrollers (STM32, nRF52, RP2040, ESP32) running `defmt-test` via `probe-rs` over SWD/RTT or UART without an OS filesystem for JUnit XML or LLVM coverage:

```toml
[evidence]
defmt = ["evidence/hil/*.log"]

[policy]
require_per_test_coverage = true   # defmt `└─ ... @ file:line` frames inside a running test earn PerTest T3_WITNESSED!
```

Captured `probe-rs` / `defmt-test` (or C/UART `[REQFORGE:TEST ...]` / `[REQFORGE:WITNESS ...]`) log:
```text
CHIP: STM32H743VIT6
PROBE: ST-Link V3
ELF_SHA256: 8f9c2a...
(1/2) running `test_watchdog_kick`...
INFO  watchdog reloaded cleanly
└─ firmware::watchdog::kick_watchdog @ src/watchdog.rs:14
(2/2) running `test_crc_dma`...
[REQFORGE:WITNESS src/crc.rs:22]
all tests passed!
```

ReqForge strips ANSI escapes, rejects panicked or truncated UART streams, captures target provenance, and attributes every `└─ ... @ file:line` frame observed during a passing test directly to that test (`CoverageScope::PerTest`) for zero-flash-overhead **`T3_WITNESSED`** closure on target silicon.


