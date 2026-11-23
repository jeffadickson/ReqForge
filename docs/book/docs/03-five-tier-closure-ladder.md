# Chapter 3: The T0–T4 Closure Ladder & Hierarchical Rollup {#ch-tiers}

A single boolean "covered / not covered" status hides the chasm between a developer writing a comment and a formal prover mathematically ruling out every counterexample. ReqForge replaces binary traceability with a **strict, monotonic five-tier closure ladder** (`T0` through `T4`), plus hash-pinned manual waivers (`WAIVED`).

## 3.1 The Five Closure Tiers {#closure-tiers}

| Tier | Name | Exact Machine-Verified Requirements | What It Proves |
| --- | --- | --- | --- |
| **T0** | `T0_UNTRACED` | Missing `@req[impl]`, missing `@req[verify]`/`@req[formal]`, OR blocked by `REQ_SPEC_TAMPERED` / `REQ_STALE_SPEC` | Requirement is open, unlinked, or invalidated by spec drift |
| **T1** | `T1_CLAIMED` | At least one `@req[impl]` AND at least one `@req[verify]` or `@req[formal]` bound to real AST spans, all `@vN` matching locked spec | Static traceability exists; no dynamic execution yet |
| **T2** | `T2_EXECUTED` | Every `@req[verify]` test contains real assertions (`!REQ_EMPTY_VERIFY`), matches an executed test in JUnit / TRX / `defmt`, and has **0 failures, 0 errors, and 0 skips** | Linked verification tests actually ran and passed |
| **T3** | `T3_WITNESSED` | `T2_EXECUTED` holds **and** coverage (LCOV, Cobertura, `verilator_coverage`, per-test coverage, or bare-metal `defmt` runtime witness) records executed lines inside **every** `@req[impl]` AST span `>= min_impl_line_coverage` | The passing test suite (or linked test in `per_test` mode) provably executed the claimed implementation |
| **T4** | `T4_PROVEN` | Every `@req[formal]` anchor matches a passing SymbiYosys SBY or Kani proof (and if `@req[verify]` anchors also exist, `T3_WITNESSED` holds too) | Exhaustive formal verification proved the invariant |
| **W** | `WAIVED` | Valid human-owned `.reqforge/waivers.toml` entry matching exact `req_sha256` (and optional `symbol_sha256`) | Human inspection/review signed off; auto-expires on any edit |

### Why "Every `impl` Anchor Must Be Witnessed" Matters

During ReqForge's own self-dogfooding push to `T3_WITNESSED` in CI, 27 of 28 requirements reached `T3_WITNESSED` immediately—and the 28th (`RF-MET-001`) stopped at `T2_EXECUTED` with:

```text
[ERROR/policy:REQ_POLICY_TIER] Requirement RF-MET-001 achieved T2_EXECUTED (required: T3_WITNESSED);
impl symbol 'render_metrics_json' (crates/reqforge-export/src/metrics.rs:6..=8) has 0/3 covered lines
```

Even though `RF-MET-001` had five other covered `impl` functions and passing unit tests, ReqForge caught that `render_metrics_json` had never been called in any test! This per-span rigor eliminates the classic "95% file coverage hiding an untested critical helper" blind spot.

## 3.2 Hierarchical Leaf-to-Parent Rollup {#hierarchical-rollup}

In real specifications, high-level system requirements decompose into lower-level software and hardware requirements via `parent: <PARENT_ID>`. ReqForge runs a bounded fixed-point rollup (`apply_hierarchical_rollup`) with three rules synthesized from **Mantra**, **Doorstop**, and **OpenFastTrace**:

1. **Minimum Non-Optional Child Tier Rollup:** A parent requirement with no direct code anchors automatically inherits `min(child.tier)` across all children where `optional == false`. Optional children (`<!-- optional: true -->`) are graded individually without holding back the parent.
2. **Doorstop Suspect-Parent Detection (`REQ_SUSPECT_PARENT`):** When `reqforge lock` runs, `.reqforge/spec.lock` records each child's `parent_sha256`. If the parent's normative text later changes, every child receives `StalenessKind::SuspectParent` (`REQ_SUSPECT_PARENT`) until reviewed and re-locked.
3. **OpenFastTrace Transitive Defect Propagation (`REQ_TRANSITIVE_DEFECT`):** If any non-optional child fails its required tier or carries a staleness flag, ReqForge propagates `StalenessKind::TransitiveDefect` upward to the parent so dashboards and executive rollups never report a green parent over a red child.

## 3.3 Declarative Policy Rules (`[[policy.rules]]`) {#policy-rules}

Different subsystems deserve different assurance bars. Rather than forcing an entire repo to `T4`, define tag-driven governance rules in `reqforge.toml`:

```toml
[policy]
default_min_tier = "T2"
require_spec_lock = true
require_non_empty_assertions = true
min_impl_line_coverage = 0.01

[[policy.rules]]
when_tag = "safety"
min_tier = "T3"
require_parent = true
require_per_test_coverage = true

[[policy.rules]]
when_tag = "formal"
min_tier = "T4"
```

When a requirement tagged `safety` lacks a parent (and is not marked `derived: true`), ReqForge emits `REQ_POLICY_PARENT_REQUIRED`. When it only has suite-wide coverage instead of per-test attribution, ReqForge emits `REQ_PER_TEST_COVERAGE_REQUIRED`.

## 3.4 Living Spec Evolution: `reqforge bump` & `reqforge impact` {#bump-and-impact}

Requirements evolve. ReqForge automates the two most tedious change-management loops:

- **`reqforge bump [--dry-run]`:** Compares current requirement hashes against `.reqforge/spec.lock` and automatically increments `@v1` → `@v2` on every modified requirement in Markdown specs. Immediately, every untouched code anchor referencing `@v1` lights up with `REQ_STALE_SPEC` so engineers know every single function and test requiring re-verification.
- **`reqforge impact [--base main]`:** Parses unified `git diff` hunks, intersects changed line ranges with every spec definition and AST span, and outputs the exact list of impacted requirements—letting CI or coding agents re-verify only what changed.

## 3.5 Deterministic Actionable Explanations (`reqforge explain`) {#explain}

Neither humans nor AI agents should have to guess why a requirement is stuck at `T1` or `T2`. Running `reqforge explain <REQ_ID> --format json` returns a structured `TierExplanation` listing the current tier, required tier, active staleness flags, and exact deterministic next steps to promote it.
