# Chapter 4: Dynamic Evidence, Per-Test Coverage & Bare-Metal `defmt` {#ch-evidence}

ReqForge never forces you to abandon your native build or test runner. Instead, `crates/reqforge-evidence` ingests standard machine-readable artifacts produced by your existing toolchains—in parallel across the Rayon thread pool—and hashes every ingested artifact with SHA-256 for audit traceability.

## 4.1 Test Execution Evidence (`T2_EXECUTED`) {#test-evidence}

| Format | Config Key | Native Generators |
| --- | --- | --- |
| **JUnit XML** | `evidence.junit` | `cargo-nextest`, `pytest --junitxml`, GoogleTest `--gtest_output=xml`, Cocotb, VUnit, SVUnit |
| **.NET TRX** | `evidence.trx` | `dotnet test --logger "trx;LogFileName=results.trx"` (NUnit, xUnit, MSTest) |
| **Bare-Metal `defmt` / HIL** | `evidence.defmt` | `probe-rs run`, `defmt-test`, RTT, UART, Unity/Zephyr/FPGA HIL logs |

ReqForge matches `@req[verify]` AST symbols to executed test records using exact names, canonical qualified IDs (`module::test_name`, `Namespace.Class.Method`), or explicit `test=<id>` overrides. **Every** matched test must record `TestOutcome::Passed`; a single failure, error, or skipped/ignored test blocks `T2_EXECUTED`.

## 4.2 Coverage Witnessing (`T3_WITNESSED`) {#coverage-evidence}

| Format | Config Key | Native Generators |
| --- | --- | --- |
| **LCOV (`.info`)** | `evidence.lcov` | `cargo-llvm-cov --lcov`, `gcov`/`lcov`, `verilator_coverage --write-info` |
| **Cobertura XML** | `evidence.cobertura` | `coverage.py xml`, `dotnet test --collect:"XPlat Code Coverage"` (Coverlet), `cargo-tarpaulin` |
| **Per-Test LCOV** | `evidence.per_test_lcov` | Isolated per-test LCOV files or LCOV files containing `TN:<test_name>` sections |
| **Per-Test Cobertura** | `evidence.per_test_cobertura` | Isolated per-test Cobertura XML files (`<test_name>.cobertura.xml`) |

Absolute paths emitted by compilers are normalized against the workspace root (with suffix fallback), and ReqForge aggregates executable lines and hit counts exclusively within each `@req[impl]` anchor's `[start_line, end_line]` range.

## 4.3 Strict SIL / ASIL / DAL Per-Test Coverage Isolation {#per-test-coverage}

In standard suite-wide coverage (`CoverageScope::Suite`), passing test `B` might accidentally execute function `A` while `A`'s own linked test `test_a` forgot to call `A`. For high-integrity **IEC 61508 SIL 3–4, ISO 26262 ASIL C–D, and DO-178C DAL A–B** workflows, ReqForge supports strict **per-test coverage attribution (`CoverageScope::PerTest`)**:

1. **LCOV `TN:<test_name>` Records:** Standard LCOV files already support `TN:` test-name headers. Whenever `parse_lcov_attributed` encounters a non-empty `TN:<name>`, it attributes all subsequent `DA:` line hits specifically to `<name>` with `CoverageScope::PerTest`.
2. **Dedicated Per-Test Directories:** Point `evidence.per_test_lcov = ["evidence/per-test/*.info"]` or `evidence.per_test_cobertura = ["evidence/per-test/*.xml"]`; ReqForge automatically uses each file stem as the attributed test name.
3. **Policy Enforcement:** Enable `require_per_test_coverage = true` globally under `[policy]` or selectively inside a `[[policy.rules]]` entry (e.g., `when_tag = "safety"`). During grading, ReqForge checks `EvidenceBundle::span_coverage_for_tests` using **only the requirement's linked passing `@req[verify]` tests**. If only suite-wide coverage exists, ReqForge emits `REQ_PER_TEST_COVERAGE_REQUIRED` and refuses to promote past `T2_EXECUTED`.

## 4.4 Flagship Innovation: Bare-Metal `defmt` & HIL Per-Test Witnessing {#defmt-hil}

On a 32 KB Cortex-M0+ or STM32 microcontroller running `defmt-test` via `probe-rs` over SWD/RTT or UART, there is no OS filesystem for JUnit XML, and full LLVM coverage instrumentation often exceeds flash budgets.

`crates/reqforge-evidence/src/defmt.rs` (`RF-EVID-004`) solves this with **zero extra flash overhead**:

```toml
[evidence]
defmt = ["evidence/hil/*.log"]

[policy]
require_per_test_coverage = true
```

When `probe-rs` decodes `defmt` frames from the target MCU, it emits compact source locations on the host side (`└─ module::fn @ path/file.rs:line`):

```text
CHIP: STM32H743VIT6
PROBE: ST-Link V3
ELF_SHA256: 8f9c2a01...
(1/2) running `test_watchdog_kick`...
INFO  watchdog reloaded cleanly
└─ firmware::watchdog::kick_watchdog @ embedded/watchdog.rs:14
(2/2) running `test_crc_dma`...
[REQFORGE:WITNESS embedded/crc.rs:22]
all tests passed!
```

Here is what `parse_defmt_log` does automatically:

1. **ANSI Stripping & Provenance Extraction:** Strips terminal color codes (`\x1b[...m`) and logs target provenance (`CHIP`, `PROBE`, `TARGET`, `ELF_SHA256`).
2. **Strict Panic & Truncation Rejection:** Any `ERROR panicked at ...` or `assertion failed` marks the active test `Failed`. If a UART cable disconnects mid-run without `all tests passed!`, ReqForge **never** assumes the active test passed.
3. **Zero-Overhead Per-Test Runtime Witnessing:** Every `└─ ... @ <file>:<line>` location observed while `(i/n) running \`<test_name>\`...` is active is attributed directly to `<test_name>` as a **`CoverageScope::PerTest`** line hit! That means standard `defmt::info!` / `defmt::trace!` frames inside an `@req[impl]` function on real silicon earn genuine **per-test `T3_WITNESSED`** closure.
4. **Polyglot HIL Beacons:** For C/C++ Unity, Zephyr, FreeRTOS, or FPGA UART benches, emit `[REQFORGE:TEST PASS|FAIL|SKIP <name>]` and `[REQFORGE:WITNESS <file>:<line> test=<name>]` for identical per-test witnessing.

Chapter 5 extends the ladder one rung higher—to mathematical proof (`T4_PROVEN`) and hash-pinned human reviews.
