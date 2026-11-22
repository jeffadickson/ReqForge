# ReqForge Competence Boundaries

Inspired by safety-critical SEooC (Safety Element out of Context) engineering manuals, this document explicitly states **what ReqForge deterministically verifies** versus **what remains the engineering team's responsibility**.

## What ReqForge Deterministically Establishes

1. **Normative Integrity (`spec.lock`):** Detects unauthorized or accidental edits to requirement statements or acceptance criteria (`REQ_SPEC_TAMPERED`) and parent-change drift on child links (`REQ_SUSPECT_PARENT`).
2. **AST-Anchored Traceability (`T1`):** Confirms every `@req[impl]`, `@req[verify]`, and `@req[formal]` comment (or `.reqforge/external-links.toml` target) resolves to a real Tree-sitter AST symbol with a comment/whitespace-normalized `symbol_sha256` and exact `[start_line..=end_line]` span.
3. **Executed Test Closure (`T2`):** Confirms every linked `@req[verify]` test matched an actual passing JUnit XML or `.NET TRX` record with zero failed/skipped/xfailed outcomes and non-empty assertion constructs (`REQ_EMPTY_VERIFY`).
4. **Coverage-Witnessed Execution (`T3`):** Confirms ingested `LCOV` or `Cobertura` coverage (including `verilator_coverage` RTL hits) recorded non-zero executed lines inside every `@req[impl]` AST span meeting `policy.min_impl_line_coverage`.
5. **Formal Proof Witnessing & Tamper-Evident Sealing (`T4`):** Matches `@req[formal]` anchors against passing SymbiYosys (SBY) or Kani proof logs and seals all artifact SHA-256 digests with symlink rejection and TOCTOU verification (`closure-bundle.json` / in-toto DSSE envelope).
6. **Separation of Powers:** AI coding agents operate via CLI + `--format json` as documented in [AGENTS.md](AGENTS.md) while `.reqforge/spec.lock` and `.reqforge/waivers.toml` remain human-owned. The legacy `reqforge mcp` adapter is **deprecated** and remains strictly read-only.
7. **Panic-Free Railway Error Accumulation & Multithreaded Determinism:** ReqForge accumulates all configuration, spec, source, cache, lock, evidence, and seal errors as first-class typed diagnostics and reports them all at the end, producing byte-identical reports regardless of worker thread count (`--jobs 1` vs `--jobs N`).

## What Remains the Integrator's Responsibility

1. **Test Semantic Adequacy:** ReqForge catches assertion-free tests and uncovered implementation spans, but human review (and/or mutation testing) must ensure assertions meaningfully test edge cases and adversarial inputs.
2. **Coverage Granularity:** Standard suite-level `LCOV`/`Cobertura` proves the passing test suite executed the `impl` span (`scope: "suite"`). Safety-critical SIL/ASIL/DAL targets requiring proof that *a specific test* exercised the span should generate per-test coverage runs (`scope: "per_test"`).
3. **CI Execution Authenticity:** ReqForge verifies artifact digests and TOCTOU stability at seal time, but trustworthy CI provenance requires running `reqforge seal --dsse` in a hardened CI runner and signing the DSSE envelope with Sigstore/cosign or an organizational KMS key.
4. **Human Ownership of Lockfiles & Waivers:** Protect `.reqforge/spec.lock` and `.reqforge/waivers.toml` via repository `CODEOWNERS` and branch protection so coding agents cannot approve their own spec edits or waivers.
