# Chapter 9: Human Cockpits, AI Agents & DocForge Integration {#ch-workflows}

A requirements tracer only succeeds when both **humans** and **autonomous AI coding agents** love using it every day. ReqForge exposes the exact same underlying engine across five complementary interfaces.

## 9.1 The Detail HTML Dashboard & Live Web Cockpit (`--watch`) {#html-cockpit}

Export a zero-CDN, single-file interactive HTML dashboard (`reqforge export --format html --output build/dashboard.html`) or serve it locally with live auto-reload (`reqforge web --watch --port 7878`):

- **Overview & Burn-Down Tab:** Interactive SVG Open-Requirements Burn-Down & `T3+`/`T4` Velocity chart powered by `.reqforge/history.jsonl`, per-language and per-tag progress bars, and a prioritized Open Requirements queue.
- **Detail Matrix & Hot-Links:** Instant full-text search, tier pills, shareable `#req=<ID>` URL hash permalinks, clickable Parent/Child relationship chips, and direct `vscode://file/...` + GitHub/GitLab `#Lstart-Lend` source links.
- **Evidence Inspector:** Displays `doc_summary`, matched tests, formal proofs, cryptographic SHA-256 digests, and embedded AST code snippets with **line-by-line coverage hit gutters**.
- **Zero-Dependency `--watch`:** Polls `/api/fingerprint` (a fast BLAKE3 metadata hash over specs, sources, and evidence) and automatically refreshes the browser the moment you save a file or re-run tests.

## 9.2 The Ratatui Terminal Cockpit (`reqforge tui --watch`) {#tui-cockpit}

For SSH sessions, tmux splits, and keyboard-driven engineers, `reqforge tui --watch` launches a native terminal cockpit featuring a Closure Progress Gauge, Open-Requirements Burn-Down Sparkline, filter cycling (`f`: `ALL` / `OPEN` / `STALE` / `T3+`), manual reload (`r`), automatic workspace change detection (`[WATCH #N]`), and a split-pane Evidence Inspector.

## 9.3 Editor Integration: LSP Server & VS Code Extension {#lsp-vscode}

`reqforge lsp` speaks standard stdio LSP 3.17 across Rust, Python, C, C++, C#, SystemVerilog, Markdown, StrictDoc, and reST—providing real-time diagnostics, hover cards (showing normative statement + live closure tier + coverage), go-to-definition from code annotations straight to spec lines, ID autocompletion, and cross-file rename.

The thin VS Code extension in `editors/vscode/` packages `reqforge lsp` with zero bloat (`reqforge.executablePath`, `reqforge.configPath`, `reqforge.logFile`).

## 9.4 The Autonomous AI Agent Closure Loop (`AGENTS.md`) {#agent-loop}

ReqForge deprecates `reqforge mcp` in favor of **direct CLI execution with `--format json`** documented in `AGENTS.md`—delivering faster execution, zero MCP schema-token overhead, and 100% feature parity across all 19 commands:

```bash
# 1. Discover every open requirement below T3 with exact blocking reasons
reqforge gaps --min-tier T3 --format json

# 2. Ask the engine what is missing for a specific requirement
reqforge get GW-CRC-001 --format json
reqforge explain GW-CRC-001 --format json

# 3. Implement code + tests with AST-anchored annotations, then check git-diff impact
reqforge impact --format json

# 4. Run native test & coverage suites, then enforce the strict closure gate
reqforge check --min-tier T3 --strict --format json
```

## 9.5 One-Line GitHub Action (`action.yml`) {#github-action}

Adopt ReqForge in any repository in five lines of YAML:

```yaml
- uses: jeffadickson/ReqForge@v0.1.0
  with:
    min-tier: T3
    strict: "true"
    post-pr-comment: "true"
```

The composite action downloads the platform-matched release binary, verifies its `.sha256` checksum, runs `reqforge check`, posts or updates a sticky PR closure matrix comment (`<!-- reqforge-closure-matrix -->`), and exports Detail HTML, SARIF 2.1.0, and optional signed DSSE attestations.

## 9.6 Closing the Documentation Loop with DocForge {#docforge-bridge}

ReqForge and **DocForge** integrate seamlessly in both directions:

1. **ReqForge → DocForge (`export --format docforge`):** Generates `requirements.md` (with explicit `{#req-<ID>}` anchors and live closure tables) alongside a zlib-compressed **Sphinx v2 `objects.inv`** registering every requirement under `req:item:<ID>`. DocForge resolves `[DOC-098](xref:req:item:@reqforge/DOC-098)` cleanly across books and portals.
2. **C# XDoc → DocForge + ReqForge:** When you write `/// <satisfies id="DOC-098@v1" />` in C#, DocForge's `ApiDocumentation.Render` renders a semantic HTML requirement badge (and `ApiPages.Create` links it via `ReferenceLinks`) while ReqForge's Tree-sitter C# parser simultaneously anchors the method span and grades it to `T3_WITNESSED` using `.NET TRX` + Coverlet Cobertura.
