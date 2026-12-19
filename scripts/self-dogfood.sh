#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
REQFORGE_BIN="${REQFORGE_BIN:-$ROOT/target/debug/reqforge}"
DOCFORGE_DLL="${DOCFORGE_DLL:-$(cd "$ROOT/../DocForge" && pwd)/build/bin/DocForge.Cli/Release/net10.0/DocForge.Cli.dll}"
EVIDENCE_DIR="$ROOT/target/reqforge-evidence"

mkdir -p "$EVIDENCE_DIR"

echo "=== 1. Running ReqForge strict closure check on ReqForge (30/30) ==="
"$REQFORGE_BIN" --jobs 4 --config "$ROOT/reqforge.toml" check --min-tier T1 --strict --format json > "$EVIDENCE_DIR/reqforge-check.json"
jq '{project, summary}' "$EVIDENCE_DIR/reqforge-check.json"

echo "=== 2. Running Qualification, Harvesting Evidence Manifest & Exporting Bundle (reqforge collect) ==="
"$REQFORGE_BIN" --jobs 4 --config "$ROOT/reqforge.toml" collect --harvest-only --qualify --export-bundle --format json | jq '{manifest_path, artifacts: (.manifest.artifacts | length), failed_collectors}'
jq '{all_passed, passed_cases, total_cases, binary_sha256}' "$EVIDENCE_DIR/qualification.json"

echo "=== 3. Building & Auditing The ReqForge Book + Live 30-Requirement Register with DocForge (--strict) ==="
(cd /tmp && dotnet "$DOCFORGE_DLL" audit --config "$ROOT/docs/book/docforge-self-audit.json" --strict --diagnostics json --output "$EVIDENCE_DIR/docforge-audit.json")
jq '{project, passed, pages, symbols, chunks, graphNodes, graphEdges, estimatedAgentTokens, requirements}' "$EVIDENCE_DIR/docforge-audit.json"
test -f "$ROOT/target/docforge-site/_docforge/safety-case.html"

echo "=== 4. Verifying Zero-Server Agent Query on ReqForge's Knowledge Graph (RF-QUAL-001) ==="
(cd /tmp && dotnet "$DOCFORGE_DLL" query --config "$ROOT/docs/book/docforge-self-audit.json" --req "RF-QUAL-001" --max-tokens 1200 --diagnostics json) | jq '{outcome, message, relatedEdges: .details.relatedEdges}'

echo "=== 5. Independently Verifying Tamper-Evident Evidence Ledger (CLI + Zero-Dependency Python Verifier) ==="
VERIFIER="${DOCFORGE_VERIFIER:-$(cd "$ROOT/../DocForge" && pwd)/tools/external-audit-verifier.py}"
(cd /tmp && dotnet "$DOCFORGE_DLL" verify-ledger --ledger "$ROOT/target/docforge-site/_docforge/evidence-ledger.json" --diagnostics json) | jq '{outcome, valid: .details.valid, merkleRoot: .details.merkleRoot, checkedArtifacts: .details.checkedArtifacts, checkedRequirements: .details.checkedRequirements}'
python3 "$VERIFIER" "$ROOT/target/docforge-site/_docforge/evidence-ledger.json"

echo "=== ReqForge Self-Dogfooding PASSED ==="
