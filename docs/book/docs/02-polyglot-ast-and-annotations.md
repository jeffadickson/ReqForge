# Chapter 2: Polyglot Tree-sitter AST Anchoring & 4 Syntaxes {#ch-ast}

Regex-only tracers break the moment code is reformatted, a doc-comment mentions an example ID in prose, or coverage must be checked on a specific function body rather than an entire 2,000-line file. `crates/reqforge-ast` embeds **six compiled Tree-sitter grammars** directly inside the `reqforge` binary:

- **Rust** (`tree-sitter-rust`)
- **Python** (`tree-sitter-python`)
- **C** (`tree-sitter-c`)
- **C++20** (`tree-sitter-cpp`)
- **C# (.NET)** (`tree-sitter-c-sharp`)
- **SystemVerilog (IEEE 1800-2023)** (`tree-sitter-systemverilog`)

*(Additional languages fall back cleanly to deterministic line-range anchoring.)*

## 2.1 How AST Binding Works {#ast-binding}

When ReqForge scans a source file, it walks the concrete syntax tree and binds every requirement marker to the **next target declaration node** immediately following it, automatically skipping intervening attributes/decorators (`#[test]`, `@pytest.mark.parametrize`, `[Fact]`, `[Test]`, `(* synthesis *)`) and sibling doc-comment lines:

1. **Exact Span `[start_line, end_line]`:** Records the precise 1-based inclusive line span of the function, method, struct/class, `always_ff` block, or SVA `assert property`. Coverage hits are evaluated *exclusively* inside this span.
2. **Normalized `symbol_sha256`:** Strips comments, collapses whitespace, and strips trailing commas across the AST node before SHA-256 hashing. Reformatting with `rustfmt` or `clang-format` produces **zero false drift**, while changing a single operator or branch immediately flips `symbol_sha256` (triggering `StaleImpl`, `StaleTest`, or `REQ_WAIVER_EXPIRED`).
3. **Structured Doc-Comment Extraction (`doc_summary`):** Automatically extracts leading `///`, `//!`, `/** ... */`, and C# XML `<summary>` documentation into the requirement verdict, CLI `get`, TUI inspector, and Detail HTML dashboard.
4. **Prose False-Positive Immunity:** Inline backtick code spans inside comments (e.g., ``/// Use `<satisfies id="ID@v1" />` in docs``) are stripped before comment parsing, attribute parsing runs *only* on real Tree-sitter attribute/decorator AST nodes, and IDs are validated (`[A-Za-z][A-Za-z0-9._-]*`).

## 2.2 The Four First-Class Annotation Syntaxes {#four-syntaxes}

Teams shouldn't have to fight their language's native documentation conventions. ReqForge supports four interoperable syntaxes that all resolve to the exact same internal `AnnotationKind` (`Impl`, `Verify`, `Formal`, `Refines`):

### Syntax 1: Universal `@req[...]` Comments (All Languages)

```rust
/// Computes packet CRC-8 using polynomial 0x07.
// @req[impl GW-CRC-001@v2]
pub fn crc8(data: &[u8]) -> u8 { /* ... */ }

// @req[verify GW-CRC-001@v2]
#[test]
fn test_crc8_vectors() {
    assert_eq!(crc8(b"123456789"), 0xF4);
}
```

Optional key-value attributes disambiguate parameterized tests or formal properties:
- `test=<canonical_name>` (e.g., `# @req[verify PY-001@v1 test=test_router.py::test_classify]`)
- `prop=<sva_property_name>` (e.g., `// @req[formal SV-002@v1 prop=p_no_overflow]`)

### Syntax 2: C# XDoc XML Tags (Native .NET / Roslyn / DocForge Integration)

```csharp
/// <summary>Renders C# XML documentation comments and ReqForge closure tags.</summary>
/// <satisfies id="DOC-098@v1" />
/// <satisfies id="DOC-101@v1" />
public static string Render(ApiMember member, DiagnosticBag diagnostics) { /* ... */ }

/// <summary>Verifies safe HTML rendering of ReqForge XDoc tags.</summary>
/// <verifies id="DOC-098@v1" />
[Test]
public void RendersReqForgeXDocClosureTagsSafely() {
    Assert.That(html, Does.Contain("data-req-id=\"DOC-098\""));
}
```

Supported XDoc tags: `<satisfies id="..."/>` (`impl`), `<verifies id="..."/>` (`verify`), `<proves id="..."/>` (`formal`), `<refines id="..."/>`, and generic `<req kind="impl|verify|formal|refines" id="..." version="v1" />`. Because DocForge also parses these tags in `ApiDocumentation.Render`, a single XML doc comment simultaneously drives **Roslyn docs**, **DocForge closure badges**, and **ReqForge T3 verification**.

### Syntax 3: Doxygen / Javadoc Tags (C, C++, SystemVerilog, Rust)

```cpp
/// Enforces token-bucket ingress burst limits.
/// @satisfies GW-RATE-001@v1
bool TokenBucket::try_consume(int cost) { /* ... */ }

/// \verifies GW-RATE-001@v1
TEST(TokenBucketSuite, RejectsWhenEmpty) {
    EXPECT_FALSE(bucket.try_consume(1));
}
```

Supports `@satisfies` / `\satisfies`, `@verifies` / `\verifies`, `@proves` / `\proves`, and `@refines` / `\refines`.

### Syntax 4: Native Language Attributes & Decorators (Parsed from Real AST Nodes)

| Language | Native Syntax |
| --- | --- |
| **C#** | `[ReqImpl("ID@v1")]`, `[ReqVerify("ID@v1")]`, `[ReqFormal("ID@v1")]`, `[Requirement("ID@v1", Kind = "impl")]` |
| **Rust** | `#[req_impl("ID@v1")]`, `#[req_verify("ID@v1")]`, `#[req_formal("ID@v1")]` |
| **Python** | `@req_impl("ID@v1")`, `@req_verify("ID@v1")`, `@req_formal("ID@v1")` |
| **C++20** | `[[req::impl("ID@v1")]]`, `[[req::verify("ID@v1")]]`, `[[req::formal("ID@v1")]]` |
| **SystemVerilog** | `(* req_impl = "ID@v1" *)`, `(* req_verify = "ID@v1" *)`, `(* req_formal = "ID@v1" *)` *(synthesis-safe IEEE 1800 attributes!)* |

## 2.3 SystemVerilog IEEE 1800-2023 Hardware Anchoring {#sv-anchoring}

Hardware engineers cannot wrap RTL blocks in Rust macros. ReqForge's embedded SystemVerilog grammar anchors directly to `module_declaration`, `interface_declaration`, `package_declaration`, `class_declaration`, `always_ff` / `always_comb` / `always_latch`, `function_declaration`, `task_declaration`, `property_declaration`, `sequence_declaration`, and concurrent `assert property` statements:

```systemverilog
/// Synchronous FIFO write/read datapath.
(* req_impl = "DEMO-SV-001@v1" *)
always_ff @(posedge clk or negedge rst_n) begin
    if (!rst_n) begin
        wr_ptr <= '0;
    end else if (wr_en && !full) begin
        mem[wr_ptr[ADDR_W-1:0]] <= wr_data;
        wr_ptr <= wr_ptr + 1'b1;
    end
end

// @req[formal DEMO-SV-002@v1 prop=p_no_overflow]
p_no_overflow: assert property (@(posedge clk) disable iff (!rst_n)
    full |=> $stable(wr_ptr));
```

## 2.4 Non-Invasive Vendor & Third-Party Tracing (`external-links.toml`) {#external-links}

Inspired by StrictDoc's external tracing pattern for unmodified C/RTOS/vendor libraries (such as U-Boot, CMSIS, or vendor IP), ReqForge supports `.reqforge/external-links.toml`:

```toml
schema_version = 1

[[links]]
req_id = "GW-CRC-002"
kind = "impl"
file = "vendor/crc32.c"
symbol = "vendor_crc32_update"
req_version = "v1"
```

ReqForge parses `vendor/crc32.c` with Tree-sitter, resolves `vendor_crc32_update` to its exact AST span and `symbol_sha256`, and witnesses coverage on it—**without modifying a single byte of the vendor file**. If the vendor upgrades and renames the symbol, ReqForge emits `REQ_EXTERNAL_SYMBOL_MISSING`.

## 2.5 Assertion Detection (`REQ_EMPTY_VERIFY`) {#assertion-detection}

For every `@req[verify]` symbol, `detect_assertions` inspects the test AST body for recognized assertions across all six languages (`assert!`, `assert_eq!`, `assert_ne!`, `debug_assert!`, `assert `, `pytest.raises`, `EXPECT_*`, `ASSERT_*`, `Assert.*`, `Should()`, `$error`, `$fatal`, etc.), plus any project-specific macros listed in `policy.custom_assertion_patterns`. An assertion-free test is rejected with `REQ_EMPTY_VERIFY` and permanently blocked from reaching `T2_EXECUTED`.
