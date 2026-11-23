# Chapter 5: Formal Verification (`T4_PROVEN`) & Hash-Pinned Waivers {#ch-formal-waivers}

Dynamic tests prove the presence of bugs on sampled inputs; formal verification proves the **absence** of bugs across every reachable state. Conversely, some real-world requirements—such as oscilloscope reset-pulse timing or mechanical enclosure clearances—cannot be unit-tested at all and require auditable human inspection. ReqForge handles both cleanly as first-class closure states.

## 5.1 Reaching `T4_PROVEN` with SystemVerilog SVA & SymbiYosys {#t4-sby}

In RTL hardware design, critical safety invariants (FIFO non-overflow, arbiter fairness, bus deadlock freedom, CDC handshake safety) are written as SystemVerilog Assertions (SVA) and proven via bounded model checking (BMC) or k-induction in SymbiYosys (`sby`).

Anchor both the RTL implementation and the SVA formal property:

```systemverilog
/// Synchronous FIFO write/read datapath.
// @req[impl DEMO-SV-002@v1]
always_ff @(posedge clk or negedge rst_n) begin
    if (!rst_n) wr_ptr <= '0;
    else if (wr_en && !full) wr_ptr <= wr_ptr + 1'b1;
end

// @req[formal DEMO-SV-002@v1 prop=p_no_overflow]
p_no_overflow: assert property (@(posedge clk) disable iff (!rst_n)
    full |=> $stable(wr_ptr));
```

Point `reqforge.toml` at SymbiYosys logs:

```toml
[evidence]
sby = ["evidence/sby/**/logfile.txt", "evidence/sby/**/status"]
```

`crates/reqforge-evidence/src/sby.rs` parses property-level verdicts (`property p_no_overflow: PASS` / `FAIL`) as well as cover reachability (`cover c_fifo_full: REACHED`). Only when **every** `@req[formal]` anchor matches a `FormalOutcome::Passed` proof—and if `@req[verify]` anchors are also present, `T3_WITNESSED` holds—does the requirement promote to **`T4_PROVEN`**. A counterexample (`FAIL`) blocks promotion immediately.

## 5.2 Reaching `T4_PROVEN` with Rust & Kani {#t4-kani}

For memory- and arithmetic-critical Rust kernels (parsers, cryptographic framing, fixed-point control loops), annotate Kani proof harnesses with `@req[formal]`:

```rust
// @req[impl FW-MATH-001@v1]
pub fn saturating_scale(v: u16, gain: u16) -> u16 {
    v.saturating_mul(gain)
}

// @req[formal FW-MATH-001@v1]
#[cfg(kani)]
#[kani::proof]
fn proof_saturating_scale_never_panics() {
    let v: u16 = kani::any();
    let g: u16 = kani::any();
    let out = saturating_scale(v, g);
    assert!(out >= v || g == 0);
}
```

Configure `evidence.kani = ["target/reqforge-evidence/kani.log"]`. `crates/reqforge-evidence/src/kani.rs` extracts per-harness verification summaries (`VERIFICATION:- SUCCESSFUL` vs `FAILED`) and promotes matching requirements to `T4_PROVEN`.

## 5.3 Hash-Pinned Manual Review Waivers (`.reqforge/waivers.toml`) {#waivers}

Most compliance tools treat manual waivers as permanent checkboxes that silently rot for years after the underlying specification or code has changed. ReqForge makes waivers **cryptographically self-expiring**.

Every entry in human-owned `.reqforge/waivers.toml` must pin `req_sha256` (the requirement's `combined_sha256` or `statement_sha256`) and optionally `symbol_sha256` (the normalized AST hash of the reviewed implementation):

```toml
schema_version = 1

[[waivers]]
req_id = "GW-REV-001"
reviewer = "alice@example.com"
rationale = "Verified 4-cycle reset pulse margin on rev-B board oscilloscope capture #42."
kind = "inspection"
req_sha256 = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
symbol_sha256 = "9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08"
```

### Automatic Expiration Guarantee

1. If the waiver's `req_sha256` matches the current spec AND (if present) `symbol_sha256` matches an implementing symbol's normalized AST hash, the requirement achieves `ClosureTier::Waived`.
2. The instant anyone edits the requirement statement, acceptance criterion, or implementing code logic, the hash check fails: ReqForge emits **`REQ_WAIVER_EXPIRED`**, refuses to grant `WAIVED`, and drops the requirement back to its unwaived tier until a human re-reviews and re-pins the new hash.
3. Because `symbol_sha256` is comment- and whitespace-normalized, routine code formatting never triggers spurious re-reviews.

Next, Chapter 6 details ReqForge's adversarial threat model against AI agent gaming and supply-chain tampering.
