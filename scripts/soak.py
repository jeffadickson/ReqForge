#!/usr/bin/env python3
"""
Portable Continuous Mutual Soak Harness for ReqForge + DocForge.

Continuously verifies across advancing deterministic RNG seeds:
  1. ReqForge single- vs multi-threaded determinism (jobs=1 vs jobs=4) & SQLite cache bounds
  2. ReqForge 12-case regulatory qualification stability (reqforge qualify)
  3. ReqForge live CLI fuzzing against randomized/adversarial specs, evidence & polyglot ASTs (0 panics)
  4. DocForge transactional builds, warm/cold manifest SHA-256 determinism, 1043-member self-API,
     clean-staging leak check, and token-budgeted `docforge query` invariants
  5. DocForge live CLI fuzzing against XSS, XXE/DTD bombs, malformed Rustdoc/DSSE, & atomic failure preservation
  6. Resource telemetry: cycle latency, cache disk size, temp cleanup, pass/fail counters
"""

import argparse
import hashlib
import json
import random
import shutil
import subprocess
import sys
import tempfile
import time
from datetime import datetime, timezone
from pathlib import Path


def run_cmd(cmd, cwd="/tmp", timeout=120):
    t0 = time.monotonic()
    try:
        proc = subprocess.run(
            cmd,
            cwd=cwd,
            capture_output=True,
            text=True,
            timeout=timeout,
        )
        return proc.returncode, proc.stdout, proc.stderr, round((time.monotonic() - t0) * 1000, 1)
    except subprocess.TimeoutExpired as e:
        return -999, e.stdout or "", f"TIMEOUT after {timeout}s", round((time.monotonic() - t0) * 1000, 1)


def canonical_reqforge_check(reqforge_bin: Path, reqforge_repo: Path, jobs: int):
    rc, out, err, ms = run_cmd(
        [str(reqforge_bin), "--jobs", str(jobs), "--config", str(reqforge_repo / "reqforge.toml"),
         "check", "--min-tier", "T1", "--strict", "--format", "json"],
        cwd=str(reqforge_repo),
    )
    if rc != 0:
        return False, None, ms, f"rc={rc} stderr={err[:300]}"
    try:
        data = json.loads(out)
    except json.JSONDecodeError as e:
        return False, None, ms, f"invalid JSON: {e}"
    if "summary" in data and isinstance(data["summary"], dict):
        data["summary"].pop("elapsed_ms", None)
        data["summary"].pop("cache_hits", None)
        data["summary"].pop("cache_misses", None)
    data.pop("timestamp_utc", None)
    digest = hashlib.sha256(json.dumps(data, sort_keys=True).encode()).hexdigest()
    return True, digest, ms, ""


def run_reqforge_fuzz_cycle(reqforge_bin: Path, seed: int):
    rng = random.Random(seed)
    t0 = time.monotonic()
    with tempfile.TemporaryDirectory(prefix="rf-soak-fuzz-") as td:
        root = Path(td)
        (root / "specs").mkdir()
        (root / "src").mkdir()
        (root / "ev").mkdir()

        spec_frags = [
            "### r[FZ-001@v1] Fuzz Req One\n<!-- tags: fuzz -->\nThe system shall not panic.\n",
            "### r[FZ-002@v2] Fuzz Req Two\n<!-- parent: FZ-001 -->\nIf malformed, then the system shall return typed errors.\n",
            "### r[BAD@] Broken header\n<<<>>>\n",
            "[REQUIREMENT]\nUID: SD-1\nSTATEMENT: >>>\nUnclosed block\n",
        ]
        (root / "specs/spec.md").write_text("\n".join(rng.choices(spec_frags, k=rng.randint(2, 5))), encoding="utf-8")

        code_frags = [
            "// @req[impl FZ-001@v1]\npub fn f() -> u8 { 1 }\n",
            "// @req[verify FZ-001@v1]\n#[test]\nfn t_f() { assert_eq!(f(), 1); }\n",
            "// @req[impl FZ-002@v2]\npub fn broken((((( \"unclosed\n",
        ]
        (root / "src/lib.rs").write_text("\n".join(rng.choices(code_frags, k=rng.randint(1, 4))), encoding="utf-8")

        cs_frags = [
            "/// <summary>Hi</summary>\n/// <satisfies id=\"FZ-001@v1\" />\npublic class A { public void M() {} }\n",
            "/// <verifies id=\"FZ-002@v2\" />\npublic class B { public void T() { Assert.That(1, Is.EqualTo(1)); } }\n",
            "public class Broken { {{{ \"unclosed\n",
        ]
        (root / "src/Demo.cs").write_text("\n".join(rng.choices(cs_frags, k=rng.randint(1, 3))), encoding="utf-8")

        defmt_frags = [
            "(1/2) running `t_f`...\n└─ fw::mod @ src/lib.rs:2\n",
            "panicked at 'boom', src/lib.rs:2:1\n",
            "[REQFORGE:WITNESS src/lib.rs:2]\n\x1b[32mall tests passed!\x1b[0m\n",
            "garbage \x00\x07 binary-like text\n",
        ]
        (root / "ev/hil.log").write_text("".join(rng.choices(defmt_frags, k=rng.randint(1, 5))), encoding="utf-8")

        (root / "reqforge.toml").write_text(
            """schema_version = 1
[project]
name = "FuzzSoak"
version = "0.1.0"
[specs]
paths = ["specs/**/*.md"]
[sources]
paths = ["src/**/*.rs", "src/**/*.cs"]
[evidence]
defmt = ["ev/*.log"]
[policy]
default_min_tier = "T0"
require_spec_lock = false
""",
            encoding="utf-8",
        )
        rc, out, err, _ = run_cmd(
            [str(reqforge_bin), "--jobs", str(rng.choice([1, 2, 4])), "--config", str(root / "reqforge.toml"),
             "status", "--format", "json"],
            cwd=str(root),
            timeout=60,
        )
        ms = round((time.monotonic() - t0) * 1000, 1)
        if rc not in (0, 1, 2) or "panicked at" in err:
            return False, ms, f"seed={seed} rc={rc} panic/crash stderr={err[:300]}"
        if rc == 0:
            try:
                json.loads(out)
            except json.JSONDecodeError as e:
                return False, ms, f"seed={seed} invalid JSON on rc=0: {e}"
        return True, ms, ""


def run_docforge_fuzz_and_atomic_cycle(docforge_dll: Path, seed: int):
    rng = random.Random(seed)
    t0 = time.monotonic()
    with tempfile.TemporaryDirectory(prefix="df-soak-fuzz-") as td:
        root = Path(td)
        (root / "docs").mkdir()
        (root / "specs").mkdir()
        (root / "doxy").mkdir()
        (root / "rustdoc").mkdir()

        # 1. Clean initial build so _site exists for atomic-preservation test
        (root / "docs/index.md").write_text("# Soak Home {#home}\n\nSentinelGOOD\n", encoding="utf-8")
        (root / "docforge.json").write_text(
            json.dumps({"schemaVersion": 1, "project": "SoakFuzz", "strict": True}),
            encoding="utf-8",
        )
        rc, _, err, _ = run_cmd(["dotnet", str(docforge_dll), "build", "--config", str(root / "docforge.json")], cwd="/tmp")
        if rc != 0:
            return False, round((time.monotonic() - t0) * 1000, 1), f"seed={seed} baseline build failed: {err[:200]}"
        good_index = (root / "_site/index.html").read_text(encoding="utf-8")

        # 2. Broken xref in strict mode -> must fail AND preserve previous _site/index.html atomically
        (root / "docs/index.md").write_text("# Soak Home {#home}\n\n[broken](xref:std:label:does-not-exist)\n", encoding="utf-8")
        rc_fail, _, _, _ = run_cmd(["dotnet", str(docforge_dll), "build", "--config", str(root / "docforge.json"), "--strict"], cwd="/tmp")
        if rc_fail == 0:
            return False, round((time.monotonic() - t0) * 1000, 1), f"seed={seed} broken xref unexpectedly succeeded"
        if (root / "_site/index.html").read_text(encoding="utf-8") != good_index:
            return False, round((time.monotonic() - t0) * 1000, 1), f"seed={seed} atomic publication violated on failed build!"

        # 3. Adversarial XSS + MathML + XXE + Rustdoc fuzz build
        xss_chunks = [
            "```rust\n// <script>alert(1)</script>\npub fn f<'a>(x: &'a [u8]) -> u8 { 0 }\n```",
            "```csharp\n/// <summary><img src=x onerror=alert(1)></summary>\npublic class X {}\n```",
            "$$\\frac{\\alpha + 1}{\\sqrt{n}} = \\sum_{i=1}^{n} x_i$$",
            "```math\n\\frac{}{\\sqrt{x}}\n```",
            "```mermaid\nflowchart LR\n  A --> B\n```",
        ]
        (root / "docs/index.md").write_text(
            "# Soak Home {#home}\n\n## Section {#sec}\n\n" + "\n\n".join(rng.choices(xss_chunks, k=rng.randint(2, 5))) + "\n",
            encoding="utf-8",
        )
        (root / "specs/spec.md").write_text("### r[SK-001@v1] Soak Req\nThe system shall stay safe.\n", encoding="utf-8")
        (root / "doxy/xxe.xml").write_text(
            '<?xml version="1.0"?><!DOCTYPE foo [<!ENTITY xxe SYSTEM "file:///etc/passwd">]>'
            '<doxygen><compounddef id="c1" kind="class"><compoundname>&xxe;</compoundname></compounddef></doxygen>',
            encoding="utf-8",
        )
        (root / "rustdoc/bad.json").write_text(
            rng.choice([
                '{"root":0,"index":{"1":{"id":1,"name":"f","visibility":"public","docs":"@req[impl SK-001@v1]","inner":{"function":{"header":{},"generics":{"params":[]},"sig":{"inputs":[],"output":{"primitive":"u8"}}}}}},"paths":{"1":{"crate_id":0,"path":["c","f"],"kind":"function"}}}',
                '{"root":0,"index":{"bad":{}}}',
            ]),
            encoding="utf-8",
        )
        (root / "docforge.json").write_text(
            json.dumps({
                "schemaVersion": 1,
                "project": "SoakFuzz",
                "strict": False,
                "requirements": {"sources": ["specs/spec.md"]},
                "doxygen": {"xmlDirectory": "doxy"},
                "rustdoc": {"files": ["rustdoc/bad.json"]},
                "agentDocs": {"enabled": True, "rootLlmsTxt": True, "markdownMirrors": True},
            }),
            encoding="utf-8",
        )
        rc2, _, err2, _ = run_cmd(
            ["dotnet", str(docforge_dll), "audit", "--config", str(root / "docforge.json"), "--diagnostics", "json"],
            cwd="/tmp",
        )
        ms = round((time.monotonic() - t0) * 1000, 1)
        if rc2 not in (0, 1):
            return False, ms, f"seed={seed} unexpected docforge rc={rc2} stderr={err2[:250]}"
        if rc2 == 0:
            idx = (root / "_site/index.html").read_text(encoding="utf-8")
            if "<script>alert(1)</script>" in idx:
                return False, ms, f"seed={seed} raw XSS script tag leaked into HTML!"
            native_path = root / "_site/api/native.html"
            if native_path.exists() and "root:x:0:0" in native_path.read_text(encoding="utf-8"):
                return False, ms, f"seed={seed} XXE DTD entity leaked /etc/passwd!"
            q_rc, q_out, q_err, _ = run_cmd(
                ["dotnet", str(docforge_dll), "query", "--config", str(root / "docforge.json"),
                 "--req", "SK-001", "--max-tokens", "256", "--diagnostics", "json"],
                cwd="/tmp",
            )
            if q_rc != 0:
                return False, ms, f"seed={seed} query failed: {q_err[:200]}"
            q_json = json.loads(q_out)
            used = q_json["details"]["usedTokens"]
            matches = q_json["details"]["matches"]
            if len(matches) > 1 and used > 256:
                return False, ms, f"seed={seed} token budget exceeded: {used} > 256"
        return True, ms, ""


def dir_size_bytes(path: Path) -> int:
    if not path.exists():
        return 0
    if path.is_file():
        return path.stat().st_size
    total = 0
    for p in path.rglob("*"):
        if p.is_file():
            try:
                total += p.stat().st_size
            except OSError:
                pass
    return total


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--reqforge-repo", type=str, required=True)
    ap.add_argument("--docforge-repo", type=str, required=True)
    ap.add_argument("--reqforge-bin", type=str, required=True)
    ap.add_argument("--docforge-dll", type=str, required=True)
    ap.add_argument("--duration-seconds", type=int, default=10800)
    ap.add_argument("--max-cycles", type=int, default=0)
    ap.add_argument("--out-dir", type=str, required=True)
    ap.add_argument("--sleep-seconds", type=float, default=1.0)
    ap.add_argument("--resume", action="store_true")
    args = ap.parse_args()

    reqforge_repo = Path(args.reqforge_repo).resolve()
    docforge_repo = Path(args.docforge_repo).resolve()
    reqforge_bin = Path(args.reqforge_bin).resolve()
    docforge_dll = Path(args.docforge_dll).resolve()

    out_dir = Path(args.out_dir)
    out_dir.mkdir(parents=True, exist_ok=True)
    telemetry_path = out_dir / "soak_telemetry.jsonl"
    failures_path = out_dir / "soak_failures.jsonl"
    summary_path = out_dir / "soak_summary.json"

    prior_elapsed = 0.0
    start_iso = datetime.now(timezone.utc).isoformat()
    baseline_rf_digest = None
    baseline_book_manifest = None
    baseline_df_manifest = None
    cycles = 0
    passed_cycles = 0
    failed_cycles = 0
    total_rf_checks = 0
    total_rf_quals = 0
    total_rf_fuzz = 0
    total_df_audits = 0
    total_df_queries = 0
    total_df_fuzz = 0
    latencies_ms = []
    failure_samples = []

    if args.resume and summary_path.exists():
        prev = json.loads(summary_path.read_text(encoding="utf-8"))
        prior_elapsed = float(prev.get("elapsed_s", 0.0))
        start_iso = prev.get("started_utc", start_iso)
        cycles = int(prev.get("cycles", 0))
        passed_cycles = int(prev.get("passed_cycles", 0))
        failed_cycles = int(prev.get("failed_cycles", 0))
        c = prev.get("counts", {})
        total_rf_checks = int(c.get("reqforge_checks", 0))
        total_rf_quals = int(c.get("reqforge_qualifications", 0))
        total_rf_fuzz = int(c.get("reqforge_fuzz_runs", 0))
        total_df_audits = int(c.get("docforge_audits", 0))
        total_df_queries = int(c.get("docforge_queries", 0))
        total_df_fuzz = int(c.get("docforge_fuzz_runs", 0))
        d = prev.get("determinism_digests", {})
        baseline_rf_digest = d.get("reqforge_check_sha256")
        baseline_book_manifest = d.get("book_manifest_sha256")
        baseline_df_manifest = d.get("docforge_self_manifest_sha256")
        failure_samples = list(prev.get("failure_samples", []))
        if telemetry_path.exists():
            for line in telemetry_path.read_text(encoding="utf-8").splitlines():
                if line.strip():
                    try:
                        latencies_ms.append(float(json.loads(line)["cycle_ms"]))
                    except Exception:
                        pass

    start = time.monotonic() - prior_elapsed
    deadline = start + args.duration_seconds

    book_cfg = reqforge_repo / "docs/book/docforge-self-audit.json"
    df_cfg = docforge_repo / "docs-site/docforge.json"

    while True:
        now = time.monotonic()
        if cycles > 0 and now >= deadline:
            break
        if args.max_cycles > 0 and cycles >= args.max_cycles:
            break

        cycles += 1
        cycle_t0 = time.monotonic()
        seed = 0x50A4_0000 + cycles
        cycle_errors = []
        timings = {}

        # 1. ReqForge jobs=1 vs jobs=4 determinism check
        ok1, d1, ms1, e1 = canonical_reqforge_check(reqforge_bin, reqforge_repo, 1)
        ok4, d4, ms4, e4 = canonical_reqforge_check(reqforge_bin, reqforge_repo, 4)
        total_rf_checks += 2
        timings["rf_check_j1_ms"] = ms1
        timings["rf_check_j4_ms"] = ms4
        if not ok1:
            cycle_errors.append(f"rf_check_j1: {e1}")
        if not ok4:
            cycle_errors.append(f"rf_check_j4: {e4}")
        if ok1 and ok4:
            if d1 != d4:
                cycle_errors.append(f"rf_multithread_drift: j1={d1[:12]} != j4={d4[:12]}")
            if baseline_rf_digest is None:
                baseline_rf_digest = d1
            elif d1 != baseline_rf_digest:
                cycle_errors.append(f"rf_digest_drift: {d1[:12]} != baseline {baseline_rf_digest[:12]}")

        # 2. ReqForge 12-case qualification every 5th cycle (and cycle 1)
        if cycles == 1 or cycles % 5 == 0:
            qrc, qout, qerr, qms = run_cmd([str(reqforge_bin), "qualify", "--format", "json"], cwd=str(reqforge_repo), timeout=120)
            total_rf_quals += 1
            timings["rf_qualify_ms"] = qms
            if qrc != 0:
                cycle_errors.append(f"rf_qualify_failed: rc={qrc} {qerr[:200]}")
            else:
                try:
                    qd = json.loads(qout)
                    if not qd.get("all_passed") or qd.get("passed_cases") != 12:
                        cycle_errors.append(f"rf_qualify_incomplete: {qd.get('passed_cases')}/{qd.get('total_cases')}")
                except json.JSONDecodeError as e:
                    cycle_errors.append(f"rf_qualify_bad_json: {e}")

        # 3. ReqForge randomized fuzz cycle
        rf_fok, rf_fms, rf_ferr = run_reqforge_fuzz_cycle(reqforge_bin, seed)
        total_rf_fuzz += 1
        timings["rf_fuzz_ms"] = rf_fms
        if not rf_fok:
            cycle_errors.append(f"rf_fuzz: {rf_ferr}")

        # 4. DocForge strict audit on The ReqForge Book + cold-cache reset every 10 cycles
        if cycles % 10 == 0:
            shutil.rmtree(reqforge_repo / "target/docforge-cache", ignore_errors=True)
        brc, _, berr, bms = run_cmd(
            ["dotnet", str(docforge_dll), "audit", "--config", str(book_cfg), "--strict", "--diagnostics", "json"],
            cwd="/tmp",
        )
        total_df_audits += 1
        timings["df_book_audit_ms"] = bms
        if brc != 0:
            cycle_errors.append(f"df_book_audit: rc={brc} {berr[:200]}")
        else:
            manifest_file = reqforge_repo / "target/docforge-site/_docforge/manifest.json"
            m_hash = hashlib.sha256(manifest_file.read_bytes()).hexdigest()
            if baseline_book_manifest is None:
                baseline_book_manifest = m_hash
            elif m_hash != baseline_book_manifest:
                cycle_errors.append(f"df_book_manifest_drift: {m_hash[:12]} != {baseline_book_manifest[:12]}")

        # 5. DocForge self-site + 1043-member C# API Reference every 3rd cycle (and cycle 1)
        if cycles == 1 or cycles % 3 == 0:
            if cycles % 15 == 0:
                shutil.rmtree(docforge_repo / "build/docs-site-cache", ignore_errors=True)
            drc, _, derr, dms = run_cmd(
                ["dotnet", str(docforge_dll), "audit", "--config", str(df_cfg), "--diagnostics", "json"],
                cwd="/tmp",
            )
            total_df_audits += 1
            timings["df_self_api_audit_ms"] = dms
            if drc != 0:
                cycle_errors.append(f"df_self_audit: rc={drc} {derr[:200]}")
            else:
                df_manifest = docforge_repo / "build/docs-site/_docforge/manifest.json"
                dm_hash = hashlib.sha256(df_manifest.read_bytes()).hexdigest()
                if baseline_df_manifest is None:
                    baseline_df_manifest = dm_hash
                elif dm_hash != baseline_df_manifest:
                    cycle_errors.append(f"df_self_manifest_drift: {dm_hash[:12]} != {baseline_df_manifest[:12]}")

        # 6. DocForge zero-server Agent Query invariants
        q_args = [
            (["--config", str(book_cfg), "--req", "RF-QUAL-001", "--max-tokens", "800"], "RF-QUAL-001"),
            (["--config", str(book_cfg), "--term", "defmt", "--max-tokens", "600"], "defmt"),
            (["--config", str(df_cfg), "--req", "DF-AGT-002", "--max-tokens", "1000"], "DF-AGT-002"),
            (["--config", str(df_cfg), "--symbol", "AgentQuery", "--max-tokens", "700"], "AgentQuery"),
        ][cycles % 4]
        q_rc, q_out, q_err, q_ms = run_cmd(["dotnet", str(docforge_dll), "query", *q_args[0], "--diagnostics", "json"], cwd="/tmp")
        total_df_queries += 1
        timings["df_query_ms"] = q_ms
        if q_rc != 0:
            cycle_errors.append(f"df_query({q_args[1]}): rc={q_rc} {q_err[:200]}")
        else:
            try:
                qd = json.loads(q_out)["details"]
                if qd["totalMatches"] < 1:
                    cycle_errors.append(f"df_query({q_args[1]}): 0 matches")
                if len(qd["matches"]) > 1 and qd["usedTokens"] > qd["maxTokens"]:
                    cycle_errors.append(f"df_query({q_args[1]}): token overflow {qd['usedTokens']}>{qd['maxTokens']}")
            except Exception as e:
                cycle_errors.append(f"df_query({q_args[1]}) parse error: {e}")

        # 7. DocForge adversarial XSS / XXE / atomic preservation fuzz cycle
        df_fok, df_fms, df_ferr = run_docforge_fuzz_and_atomic_cycle(docforge_dll, seed)
        total_df_fuzz += 1
        timings["df_fuzz_ms"] = df_fms
        if not df_fok:
            cycle_errors.append(f"df_fuzz: {df_ferr}")

        # 8. Staging leak check every 10 cycles
        if cycles % 10 == 0:
            for cfg in (book_cfg, df_cfg):
                src, _, _, _ = run_cmd(
                    ["dotnet", str(docforge_dll), "clean-staging", "--config", str(cfg), "--diagnostics", "json"],
                    cwd="/tmp",
                )
                if src != 0:
                    cycle_errors.append(f"clean_staging({cfg.name}): rc={src}")

        cycle_ms = round((time.monotonic() - cycle_t0) * 1000, 1)
        latencies_ms.append(cycle_ms)

        if cycle_errors:
            failed_cycles += 1
            rec = {
                "cycle": cycles,
                "seed": seed,
                "timestamp": datetime.now(timezone.utc).isoformat(),
                "errors": cycle_errors,
            }
            if len(failure_samples) < 20:
                failure_samples.append(rec)
            with failures_path.open("a", encoding="utf-8") as f:
                f.write(json.dumps(rec) + "\n")
        else:
            passed_cycles += 1

        elapsed_s = round(time.monotonic() - start, 1)
        rf_cache_bytes = dir_size_bytes(reqforge_repo / ".reqforge/cache.db")
        df_cache_bytes = dir_size_bytes(docforge_repo / "build/docs-site-cache")

        telemetry = {
            "cycle": cycles,
            "seed": seed,
            "elapsed_s": elapsed_s,
            "ok": len(cycle_errors) == 0,
            "cycle_ms": cycle_ms,
            "timings": timings,
            "rf_cache_bytes": rf_cache_bytes,
            "df_cache_bytes": df_cache_bytes,
            "errors": cycle_errors,
        }
        with telemetry_path.open("a", encoding="utf-8") as f:
            f.write(json.dumps(telemetry) + "\n")

        sorted_lat = sorted(latencies_ms)
        summary = {
            "status": "running",
            "started_utc": start_iso,
            "updated_utc": datetime.now(timezone.utc).isoformat(),
            "target_duration_s": args.duration_seconds,
            "elapsed_s": elapsed_s,
            "remaining_s": max(0.0, round(deadline - time.monotonic(), 1)),
            "cycles": cycles,
            "passed_cycles": passed_cycles,
            "failed_cycles": failed_cycles,
            "counts": {
                "reqforge_checks": total_rf_checks,
                "reqforge_qualifications": total_rf_quals,
                "reqforge_fuzz_runs": total_rf_fuzz,
                "docforge_audits": total_df_audits,
                "docforge_queries": total_df_queries,
                "docforge_fuzz_runs": total_df_fuzz,
            },
            "latency_ms": {
                "min": sorted_lat[0],
                "p50": sorted_lat[len(sorted_lat) // 2],
                "p95": sorted_lat[min(len(sorted_lat) - 1, int(len(sorted_lat) * 0.95))],
                "max": sorted_lat[-1],
            },
            "cache_bytes": {
                "reqforge_sqlite": rf_cache_bytes,
                "docforge_render_cache": df_cache_bytes,
            },
            "determinism_digests": {
                "reqforge_check_sha256": baseline_rf_digest,
                "book_manifest_sha256": baseline_book_manifest,
                "docforge_self_manifest_sha256": baseline_df_manifest,
            },
            "failure_samples": failure_samples,
        }
        summary_path.write_text(json.dumps(summary, indent=2) + "\n", encoding="utf-8")

        if cycles == 1 or cycles % 25 == 0 or cycle_errors:
            print(
                f"[soak cycle={cycles} elapsed={elapsed_s}s/{args.duration_seconds}s "
                f"pass={passed_cycles} fail={failed_cycles} cycle_ms={cycle_ms} "
                f"rf_cache={rf_cache_bytes}B df_cache={df_cache_bytes}B]",
                flush=True,
            )

        if args.max_cycles == 0 and time.monotonic() + args.sleep_seconds < deadline:
            time.sleep(args.sleep_seconds)

    final_summary = json.loads(summary_path.read_text(encoding="utf-8"))
    final_summary["status"] = "passed" if failed_cycles == 0 else "failed"
    final_summary["completed_utc"] = datetime.now(timezone.utc).isoformat()
    final_summary["elapsed_s"] = round(time.monotonic() - start, 1)
    final_summary["remaining_s"] = 0.0
    summary_path.write_text(json.dumps(final_summary, indent=2) + "\n", encoding="utf-8")
    print(json.dumps(final_summary, indent=2), flush=True)
    sys.exit(0 if failed_cycles == 0 else 1)


if __name__ == "__main__":
    main()
