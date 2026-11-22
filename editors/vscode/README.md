# ReqForge VS Code Extension

Thin VS Code LSP client packaging `reqforge lsp` for **Rust, Python, C/C++, C#, SystemVerilog, Markdown, StrictDoc (`.sdoc`), and reStructuredText (`.rst`)**.

## Features
- **Live Diagnostics** (`REQ_UNKNOWN_ID`, `REQ_STALE_SPEC`, `REQ_EMPTY_VERIFY`, `REQ_SPEC_TAMPERED`, `REQ_POLICY_TIER`)
- **Hover Cards** showing requirement statement, closure tier (`T0`–`T4`), linked tests, and coverage ratio
- **Go to Definition** from `@req[...]`, `<satisfies id="..."/>`, `@satisfies`, or `[ReqImpl("...")]` straight to the spec file
- **Autocomplete** for requirement IDs and `@vN` versions
- **Cross-File Rename** updating spec definitions and every polyglot code anchor atomically

## Build & Package
```bash
cd editors/vscode
npm install
npm run compile
npx @vscode/vsce package
```

## Settings
- `reqforge.executablePath` — path to the `reqforge` binary (default: `"reqforge"` on `PATH`)
- `reqforge.configPath` — optional `--config` path
- `reqforge.logFile` — optional `--log-file` path for LSP debug logging
