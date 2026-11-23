# Chapter 7: Regulatory Tool Qualification (`reqforge qualify`) {#ch-qualify}

Safety-critical standards—**ISO 26262-8:2018 Clause 11**, **IEC 61508-3:2010 Section 7.4.4**, and **RTCA DO-330 / EUROCAE ED-215 (TQL-5)**—require engineering organizations to justify confidence in every offline software tool whose malfunction could allow a verification error to go undetected.

Most tools either ignore tool qualification completely or sell a static PDF qualification report generated years ago on someone else's machine. ReqForge takes a fundamentally stronger approach: **every `reqforge` binary ships with a built-in, self-contained operational Tool Qualification Engine (`reqforge qualify`)**.

## 7.1 Operational Self-Qualification Bound to `binary_sha256` {#binary-bound-qualification}

When you run `reqforge qualify` on your exact CI runner, release server, or developer workstation, `crates/reqforge-engine/src/qualify.rs` (`RF-QUAL-001`) executes four steps in ~2 seconds:

1. **Executable Provenance Capture:** Hashes `std::env::current_exe()` on disk (`binary_sha256`), records `reqforge_version`, `host_os`, `host_arch`, `worker_threads`, and UTC ISO-8601 `timestamp_utc`.
2. **Ephemeral Sandbox Execution:** Creates isolated temporary workspaces cleaned up automatically via RAII (`SandboxDir`) and runs all **12 positive and negative fault-injection Qualification Test Cases (`QTC-001`..`QTC-012`)** directly against the live engine.
3. **Audit-Ready Evidence Emission:** Outputs:
   - Structured JSON (`--format json` / `--output qualification.json`)
   - Self-contained, zero-CDN, print-to-PDF HTML dossier (`--html qualification-report.html`)
   - Cryptographically signed **in-toto DSSE Qualification Attestation** (`--dsse --sign-key <priv.pem>`) whose `subject[0].digest.sha256` is bound directly to `binary_sha256`—and independently verifiable via `reqforge verify-seal --public-key <pub.pem>`!
4. **Strict Exit Code:** Exits `0` only if all 12/12 QTC cases pass (`all_passed == true`); exits `1` otherwise.

## 7.2 Complete Qualification Test Suite Catalog (`QTC-001`–`QTC-012`) {#qtc-catalog}

| QTC ID | Category | Req Ref | Kind | What It Proves on the Exact Target Binary |
| --- | --- | --- | --- | --- |
| **QTC-001** | Anti-Gaming | `RF-GUARD-001` | Negative | Tampering locked spec triggers `REQ_SPEC_TAMPERED` and drops to `T0_UNTRACED` |
| **QTC-002** | Anti-Gaming | `RF-GUARD-001` | Negative | Passing test without assertions triggers `REQ_EMPTY_VERIFY` and blocks `T2` |
| **QTC-003** | Drift Control | `RF-TIER-001` | Negative | Code pinned to `@v1` against `@v2` spec triggers `REQ_STALE_SPEC` (`T0`) |
| **QTC-004** | Test Execution | `RF-EVID-001` | Negative | Skipped and failed JUnit tests cannot promote past `T1_CLAIMED` |
| **QTC-005** | Coverage Witnessing | `RF-EVID-002` | Pos + Neg | Covered AST span reaches `T3_WITNESSED`; 0-hit span stays capped at `T2_EXECUTED` |
| **QTC-006** | SIL/ASIL/DAL Isolation | `RF-EVID-002` | Pos + Neg | `require_per_test_coverage` passes `PerTest` (`T3`), blocks `Suite`-only (`REQ_PER_TEST_COVERAGE_REQUIRED`) |
| **QTC-007** | Formal Verification | `RF-EVID-003` | Pos + Neg | SymbiYosys `PASS` promotes to `T4_PROVEN`; `FAIL` counterexample blocks `T4` |
| **QTC-008** | Bare-Metal HIL | `RF-EVID-004` | Pos + Neg | Passing `defmt-test` with `└─ ... @ file:line` reaches `T3_WITNESSED` (`PerTest`); panic fails `T2` |
| **QTC-009** | Waiver Governance | `RF-EVID-003` | Negative | Stale `req_sha256` triggers `REQ_WAIVER_EXPIRED` instead of granting `WAIVED` |
| **QTC-010** | Hierarchy & Links | `RF-HIER-001` | Pos + Neg | Parent inherits min non-optional child tier; parent edit flags `REQ_SUSPECT_PARENT` |
| **QTC-011** | Determinism | `RF-CLI-001` | Invariance | 1-thread vs 4-thread evaluation produces byte-identical verdicts and diagnostics |
| **QTC-012** | Supply-Chain Integrity | `RF-SEAL-002` | Pos + Neg | Valid DSSE passes `verify-seal`; tampered artifact triggers `REQ_VERIFY_SEAL_DIGEST_MISMATCH`; symlinks rejected |

## 7.3 Running & Verifying Qualification in CI {#qualify-ci}

```bash
# Execute 12-case qualification, render print-to-PDF HTML dossier, and sign DSSE attestation
reqforge qualify \
  --html build/qualification-report.html \
  --dsse --sign-key ci-signing.priv.pem \
  --output build/qualification-attestation.dsse.json

# Independently verify the qualification attestation signature & binary_sha256 binding
reqforge verify-seal build/qualification-attestation.dsse.json \
  --public-key ci-signing.pub.pem
```

Every ReqForge GitHub Actions CI run and every native Linux, macOS, and Windows release binary runs `reqforge qualify` automatically before artifacts are published.

## 7.4 Honest Competence Boundaries (`BOUNDARIES.md`) {#competence-boundaries}

Integrity matters as much in compliance documentation as in code. Every `QualificationReport` embeds an explicit `boundary_statement`:

- **What `reqforge qualify` proves:** Deterministic execution of ReqForge's positive and negative fault-injection test suite by the exact `binary_sha256` executable in your exact OS/CPU environment.
- **What remains the integrator's responsibility:** Semantic adequacy of your tests (edge cases / mutation testing), key custody in hardened CI runners, `CODEOWNERS` protection of `.reqforge/spec.lock` and `.reqforge/waivers.toml`, and final Tool Confidence Level (TCL / TQL) sign-off by your independent safety assessor.
