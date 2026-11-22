#!/usr/bin/env bash
set -euo pipefail

# Runs live Rust, Python (pytest + coverage.py), and C++ (g++ + gcov) tests
# to refresh real evidence artifacts in fixtures/polyglot-demo/evidence/.
# Pass --live-rtl when Verilator, Cocotb, and SymbiYosys (sby) are installed.

DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
cd "$DIR"

echo "==> [1/3] Running live Rust tests..."
cargo test --manifest-path rust/Cargo.toml

echo "==> [2/3] Running live Python pytest + Cobertura XML coverage..."
PYTHONPATH="$DIR/python" pytest \
  --junitxml="$DIR/evidence/junit/python.xml" \
  "$DIR/python/test_router.py"
PYTHONPATH="$DIR/python" coverage run --source="$DIR/python" "$DIR/python/test_router.py"
coverage xml -o "$DIR/evidence/coverage/python_cobertura.xml"
rm -f "$DIR/.coverage"

echo "==> [3/3] Compiling & running live C++ test with g++ --coverage + gcov..."
mkdir -p cpp/build
g++ -std=c++20 --coverage -O0 -g \
  cpp/limiter.cpp cpp/test_limiter.cpp \
  -o cpp/build/test_limiter
./cpp/build/test_limiter "$DIR/evidence/junit/cpp.xml"
gcov cpp/build/test_limiter-limiter.gcno >/dev/null
rm -f ./*.gcov

if [[ "${1:-}" == "--live-rtl" ]]; then
  echo "==> [RTL] Running live SymbiYosys formal proof..."
  sby -f rtl/fifo.sby prove
  cp rtl/fifo_prove/logfile.txt evidence/sby/logfile.txt
fi

echo "Live polyglot evidence refreshed successfully."
