# Chapter 1: Authoring Requirements as Code {#ch-specs}

Requirements belong in the same Git commits, branches, and pull requests as the code that implements and verifies them. ReqForge enforces **zero rip-and-replace**: instead of inventing a proprietary database or forcing you into a single DSL, `crates/reqforge-specs` natively parses **three industry-standard plain-text formats** with zero Python dependencies—and lets you freely mix all three in the same repository.

## 1.1 Cross-Platform Cryptographic Determinism {#lf-normalization}

Before a single requirement is graded, ReqForge normalizes line endings (`\r\n` → `\n`), trims insignificant surrounding whitespace, and computes two independent SHA-256 digests:

- **`statement_sha256`**: Hash of the normative requirement statement.
- **`acceptance_sha256`**: Hash of the acceptance / verification criterion (or empty string hash if omitted).

Because hashing is LF-normalized in `reqforge-core`, a Windows developer using CRLF and a Linux CI runner using LF produce **byte-for-byte identical hashes** in `.reqforge/spec.lock`, `.reqforge/waivers.toml`, and signed DSSE attestations.

## 1.2 Format 1: Markdown (`*.md`) — `r[ID@vN]` {#spec-markdown}

Markdown is the fastest format for modern engineering repos and renders natively on GitHub, GitLab, and DocForge. Metadata lives in standard HTML comments so documentation stays clean for human readers:

```markdown
# Gateway Specification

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
The gateway may expose an optional packet counter when compiled with `debug_metrics`.
<!-- parent: GW-SYS-001 -->
<!-- optional: true -->

### r[GW-DER-001@v1] Power-of-Two Ring Buffer Sizing
Internal FIFO depth shall be a power of two for single-cycle wraparound.
<!-- derived: true -->
<!-- tags: rtl, hardware -->

### r[GW-REV-001@v1] Board Reset Pulse Timing Margin
External hardware reset shall remain asserted for at least 4 clock cycles on power-on.
<!-- manual_verification: true -->
<!-- acceptance: Verified by oscilloscope capture and hash-pinned review waiver. -->
```

### Supported Markdown Metadata Comments

| Comment | Semantics |
| --- | --- |
| `<!-- acceptance: ... -->` / `<!-- verification: ... -->` | Normative acceptance criterion hashed into `acceptance_sha256` |
| `<!-- parent: <PARENT_ID> -->` | Parent link driving hierarchical tier rollup and `REQ_SUSPECT_PARENT` |
| `<!-- tags: a, b, c -->` | Case-insensitive tags matched by `[[policy.rules]]`, `list --tag`, and metrics |
| `<!-- min_tier: T0\|T1\|T2\|T3\|T4 -->` | Per-requirement closure tier floor |
| `<!-- optional: true -->` | Excludes child from blocking its parent's rolled-up tier |
| `<!-- derived: true -->` | DO-178C / ISO 26262 derived requirement exempt from `require_parent = true` |
| `<!-- manual_verification: true -->` | Signals inspection/review closure via hash-pinned waiver |

## 1.3 Format 2: StrictDoc (`*.sdoc`) {#spec-sdoc}

Aerospace, automotive, and medical teams often maintain strict formal requirement trees in [StrictDoc](https://strictdoc.readthedocs.io/) `.sdoc` grammar. ReqForge parses `[DOCUMENT]`, `[GRAMMAR]`, `[[SECTION]]`, and `[REQUIREMENT]` blocks—including multiline `>>> ... <<<` `STATEMENT` and `VERIFICATION` blocks, `RELATIONS` (`TYPE: Parent`), `TAGS`, `VERSION`, and `MIN_TIER`—directly in Rust without installing Python.

```text
[DOCUMENT]
TITLE: DocForge Requirements

[[SECTION]]
TITLE: API Extraction

[REQUIREMENT]
UID: DOC-098
VERSION: v1
TAGS: Refinement, M3
TITLE: Roslyn API metadata
RELATIONS:
- TYPE: Parent
  VALUE: DOC-019
STATEMENT: >>>
DocForge shall extract .NET source/API metadata with Roslyn and XML documentation
into the shared symbol model.
<<<
VERIFICATION: >>>
A C# fixture maps declared types/members and XML comments to semantic symbols.
<<<
```

ReqForge is battle-tested live against all **125 StrictDoc requirements** in `DocForge/requirements/docforge.sdoc`.

## 1.4 Format 3: reStructuredText / Sphinx-Needs (`*.rst`) {#spec-rst}

For organizations with existing Sphinx-Needs corpora, ReqForge ingests `.. req::`, `.. spec::`, and `.. requirement::` directives natively:

```rst
.. req:: Synchronous FIFO No-Overflow Invariant
   :id: DEMO-SV-002
   :version: v1
   :links: DEMO-SYS-001
   :tags: hardware, formal, systemverilog
   :min_tier: T4
   :acceptance: SymbiYosys BMC/k-induction proves p_no_overflow passes.

   The synchronous FIFO write pointer shall remain stable whenever `full`
   is asserted regardless of `wr_en`.
```

## 1.5 Structuring Requirement Trees for Scale {#spec-hierarchy}

A common anti-pattern is flattening 300 requirements into one giant list and forcing engineers to sprinkle `@req[impl]` on abstract system goals. Instead, model a clean **two- or three-tier hierarchy**:

1. **System / Capability Parents** (e.g., `GW-SYS-001`, `DOC-019`): Hold high-level intent and `min_tier`. They carry **zero** direct code annotations—their closure tier rolls up automatically from their non-optional children.
2. **Leaf Functional & Safety Requirements** (e.g., `GW-CRC-001`, `DOC-098`): Link via `parent:` to a system parent and anchor directly to implementing AST spans, tests, and/or formal properties.
3. **Derived Architectural Requirements** (`derived: true`): Capture low-level engineering constraints (buffer alignment, watchdog timing) that legitimately originate in design rather than a customer parent requirement.

## 1.6 Workspace Configuration (`reqforge.toml`) {#reqforge-toml}

ReqForge loads `./reqforge.toml` (or an explicit `--config <path>`) with strict `schema_version = 1` and `deny_unknown_fields`, refusing silent ancestor-directory search so builds remain hermetic:

```toml
schema_version = 1

[project]
name = "MySystem"
version = "1.0.0"
repo_url = "https://github.com/org/repo/blob/main"

[specs]
paths = ["requirements/**/*.md", "requirements/**/*.sdoc", "requirements/**/*.rst"]
lock_file = ".reqforge/spec.lock"

[sources]
paths = ["src/**/*.rs", "src/**/*.cs", "rtl/**/*.sv", "tests/**/*"]
exclude = ["target/**", "build/**"]
external_links = ".reqforge/external-links.toml"
```

Next, Chapter 2 shows how ReqForge binds these requirements to exact AST spans across six languages and four annotation syntaxes.
