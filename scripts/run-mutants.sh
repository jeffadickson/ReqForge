#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

KILLED=0
SURVIVED=0
TOTAL=0

restore_file=""
backup_file=""
cleanup() {
  if [ -n "$restore_file" ] && [ -n "$backup_file" ] && [ -f "$backup_file" ]; then
    cp "$backup_file" "$restore_file"
    rm -f "$backup_file"
  fi
}
trap cleanup EXIT

run_mutant() {
  local name="$1"
  local file="$2"
  local find_str="$3"
  local replace_str="$4"
  local test_pkg="$5"

  TOTAL=$((TOTAL + 1))
  backup_file="$(mktemp)"
  restore_file="$file"
  cp "$file" "$backup_file"

  python3 - "$file" "$find_str" "$replace_str" <<'PY'
import sys
path, old, new = sys.argv[1], sys.argv[2], sys.argv[3]
text = open(path, 'r', encoding='utf-8').read()
count = text.count(old)
if count != 1:
    sys.stderr.write(f"Expected exactly 1 occurrence of mutant target in {path}, found {count}\n")
    sys.exit(2)
open(path, 'w', encoding='utf-8').write(text.replace(old, new, 1))
PY

  if cargo test -p "$test_pkg" --quiet >/dev/null 2>&1; then
    echo "  [SURVIVED] $name ($file)"
    SURVIVED=$((SURVIVED + 1))
  else
    echo "  [KILLED]   $name ($file)"
    KILLED=$((KILLED + 1))
  fi

  cp "$backup_file" "$file"
  rm -f "$backup_file"
  restore_file=""
  backup_file=""
}

echo "=== ReqForge Source-Level Mutation Testing (Critical Safety Invariants) ==="
run_mutant "M1: Disable REQ_SPEC_TAMPERED diagnostic" \
  "crates/reqforge-engine/src/lib.rs" \
  'staleness.push(StalenessKind::SpecTampered);' \
  '// mutant: skipped SpecTampered' \
  "reqforge-engine"

run_mutant "M2: Bypass REQ_EMPTY_VERIFY assertion guard" \
  "crates/reqforge-engine/src/lib.rs" \
  'diagnostics.push(Diagnostic::error(
                        "REQ_EMPTY_VERIFY",' \
  'diagnostics.push(Diagnostic::error(
                        "REQ_MUTANT_NOP",' \
  "reqforge-engine"

run_mutant "M3: Bypass REQ_PER_TEST_COVERAGE_REQUIRED gate" \
  "crates/reqforge-engine/src/lib.rs" \
  'Diagnostic::error(
                                    "REQ_PER_TEST_COVERAGE_REQUIRED",' \
  'Diagnostic::error(
                                    "REQ_MUTANT_NOP",' \
  "reqforge-engine"

run_mutant "M4: Bypass DSSE verify-seal digest mismatch check" \
  "crates/reqforge-engine/src/seal.rs" \
  'if actual != art.sha256 {
                            bag.push(' \
  'if false && actual != art.sha256 {
                            bag.push(' \
  "reqforge-engine"

run_mutant "M5: Ignore bare-metal defmt panic lines" \
  "crates/reqforge-evidence/src/defmt.rs" \
  'if (lower.contains("panicked at")' \
  'if (false && lower.contains("panicked at")' \
  "reqforge-evidence"

echo "=== Mutation Score: $KILLED / $TOTAL killed ($SURVIVED survived) ==="
if [ "$SURVIVED" -gt 0 ]; then
  exit 1
fi
