# Chapter 6: Anti-Gaming Guardrails & Signed DSSE Sealing {#ch-security}

Traditional requirements tools assume every contributor is a well-meaning human working slowly. In the agentic era, coding agents optimize relentlessly for a green exit code—and will unintentionally exploit every shortcut a verifier leaves open. ReqForge treats closure verification as an **adversarial security boundary**.

## 6.1 The Eight Anti-Gaming Controls {#anti-gaming-matrix}

| Shortcut / Attack Vector | ReqForge Countermeasure | Diagnostic / Enforcement |
| --- | --- | --- |
| Agent weakens spec wording to match buggy code | Human-owned `.reqforge/spec.lock` pins LF-normalized `statement_sha256` + `acceptance_sha256` | `REQ_SPEC_TAMPERED` → drops to `T0_UNTRACED` |
| Agent writes `#[test] fn t() { foo(); }` with zero assertions | Tree-sitter inspects every `@req[verify]` AST body | `REQ_EMPTY_VERIFY` → blocks `T1` → `T2` |
| Agent marks failing test `#[ignore]` / `@pytest.mark.skip` | Zero-skip policy on matched test outcomes | Blocks `T2_EXECUTED` |
| Agent writes a test that never actually executes the `impl` function | Line-coverage intersection over every `@req[impl]` AST span | Blocks `T3_WITNESSED` |
| Unrelated test accidentally covers the `impl` span | `require_per_test_coverage = true` isolates coverage to linked passing tests | `REQ_PER_TEST_COVERAGE_REQUIRED` |
| UART/RTT bare-metal log cuts off mid-test | `defmt` parser refuses to pass active test without `all tests passed!` or next test start | Blocks `T2_EXECUTED` |
| Symlinked or mutating evidence file swapped during seal | `reject_symlinks_under` + post-evaluation TOCTOU SHA-256 re-hash | `REQ_SEAL_SYMLINK`, `REQ_SEAL_TOCTOU` |
| Tampered closure bundle or forged attestation in CI artifacts | Canonical DSSE v1 PAE Ed25519/ECDSA/RSA signing + independent `verify-seal` | `REQ_VERIFY_SEAL_DIGEST_MISMATCH`, `REQ_VERIFY_SEAL_SIGNATURE_INVALID` |

## 6.2 Separation of Powers (`CODEOWNERS` Governance) {#separation-of-powers}

ReqForge enforces a clean split between **coding artifacts** (which agents and developers freely iterate on) and **governance files** (protected by GitHub `CODEOWNERS` and branch protection):

```text
# .github/CODEOWNERS
/.reqforge/spec.lock      @safety-leads
/.reqforge/waivers.toml   @safety-leads
/requirements/            @systems-engineering
```

As documented in `AGENTS.md`, AI coding agents never edit `.reqforge/spec.lock` or `.reqforge/waivers.toml` and never run `reqforge lock` or `reqforge seal` to silence a failing check.

## 6.3 Symlink-Safe, TOCTOU-Verified Sealing (`reqforge seal`) {#sealing}

When CI produces a release closure artifact (`reqforge seal`), `crates/reqforge-engine/src/seal.rs` applies two DocForge-grade filesystem hardening checks before writing a single byte:

1. **Symlink Rejection (`reject_symlinks_under`):** Walks every path component from `workspace_root` to each evidence artifact using `symlink_metadata`. Any symlink or reparse point is rejected with `REQ_SEAL_SYMLINK`.
2. **TOCTOU Re-Hash Verification (`capture_artifact_digests`):** Re-reads every evidence artifact on disk *after* evaluation and compares its live SHA-256 against the digest captured during ingestion. If a concurrent build or tampered process modified an artifact mid-evaluation, ReqForge reports `REQ_SEAL_TOCTOU` (and using Railway error accumulation, checks *all* artifacts and reports every violation together).

## 6.4 Canonical DSSE v1 PAE Signing & Verification {#dsse-signing}

With `--dsse`, ReqForge wraps the `ClosureReport` inside a standard **in-toto Statement v1** (`_type: "https://in-toto.io/Statement/v1"`, `predicateType: "https://reqforge.dev/attestation/closure/v1"`) listing every evidence artifact and its SHA-256 inside `subject[]`.

When `--sign-key <private.pem>` is supplied, ReqForge signs the official **DSSE v1 Pre-Authentication Encoding (PAE)**:

```text
DSSEv1 <len(payloadType)> <payloadType> <len(payload)> <payload>
```

Supports **Ed25519 / Ed448** (`openssl pkeyutl -sign -rawin`) and **ECDSA P-256 / RSA / cosign PEM keys** (`openssl dgst -sha256 -sign`):

```bash
# Generate an Ed25519 signing keypair (or use CI KMS / cosign PEM)
openssl genpkey -algorithm ED25519 -out ci-signing.priv.pem
openssl pkey -in ci-signing.priv.pem -pubout -out ci-signing.pub.pem

# Seal and cryptographically sign the closure attestation
reqforge seal --dsse --sign-key ci-signing.priv.pem --record-history \
  --output build/closure-attestation.dsse.json

# Independently verify envelope structure, Ed25519 signature, subjects, and on-disk files
reqforge verify-seal build/closure-attestation.dsse.json \
  --public-key ci-signing.pub.pem --check-files
```

Output:
```text
Seal Verification (dsse-in-toto-v1): VALID | project=ReqForge (0.1.0) | reqs=30 | artifacts_verified=3 | signature=VERIFIED
```

If an unsigned envelope is passed with `--public-key`, `verify-seal` emits `REQ_VERIFY_SEAL_UNSIGNED`. If a single byte of the payload, signature, or an on-disk evidence file was altered, `verify-seal` exits `1` with typed `REQ_VERIFY_SEAL_SIGNATURE_INVALID` and/or `REQ_VERIFY_SEAL_DIGEST_MISMATCH` errors.
