use reqforge_config::ResolvedConfig;
use reqforge_core::{ClosureTier, StalenessKind};
use std::path::PathBuf;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

#[test]
fn polyglot_fixture_end_to_end_t0_through_t4_staleness_and_docforge_export() {
    let fixture = repo_root().join("fixtures/polyglot-demo");
    let resolved = ResolvedConfig::load(None, &fixture).unwrap();

    // Ensure lockfile exists for the fixture
    let _ = reqforge_engine::lock_specs(&resolved).unwrap();

    let report = reqforge_engine::evaluate(&resolved, None).unwrap();

    // Verify all 11 requirements across Markdown + reST + StrictDoc loaded
    assert_eq!(report.summary.total, 11, "expected 11 polyglot requirements");

    // Rust T3 WITNESSED (Markdown + StrictDoc)
    assert_eq!(
        report.requirements["DEMO-RUST-001"].tier,
        ClosureTier::T3Witnessed
    );
    assert_eq!(
        report.requirements["DEMO-SDOC-001"].tier,
        ClosureTier::T3Witnessed
    );

    // Python T3 WITNESSED (Cobertura + pytest JUnit)
    assert_eq!(
        report.requirements["DEMO-PY-001"].tier,
        ClosureTier::T3Witnessed
    );

    // C++ T3 WITNESSED (LCOV + JUnit)
    assert_eq!(
        report.requirements["DEMO-CPP-001"].tier,
        ClosureTier::T3Witnessed
    );

    // C# T3 WITNESSED (.NET TRX + Cobertura + XML doc-comment summary)
    let cs = &report.requirements["DEMO-CS-001"];
    assert_eq!(cs.tier, ClosureTier::T3Witnessed);
    assert!(
        cs.impl_anchors
            .iter()
            .any(|i| i.doc_summary.as_deref().unwrap_or("").contains("TLS policy")),
        "expected C# XML <summary> doc_summary on DEMO-CS-001"
    );

    // SystemVerilog T3 WITNESSED (Cocotb JUnit + Verilator LCOV + /// doc-comment) & T4 PROVEN (SymbiYosys SBY)
    let sv1 = &report.requirements["DEMO-SV-001"];
    assert_eq!(sv1.tier, ClosureTier::T3Witnessed);
    assert!(
        sv1.impl_anchors
            .iter()
            .any(|i| i.doc_summary.as_deref().unwrap_or("").contains("FIFO")),
        "expected SystemVerilog /// doc_summary on DEMO-SV-001"
    );
    assert_eq!(
        report.requirements["DEMO-SV-002"].tier,
        ClosureTier::T4Proven
    );

    // Untraced gap -> T0
    assert_eq!(
        report.requirements["DEMO-GAP-001"].tier,
        ClosureTier::T0Untraced
    );

    // Anti-gaming: empty verify test blocked from T2
    assert_eq!(
        report.requirements["DEMO-FAKE-001"].tier,
        ClosureTier::T1Claimed
    );
    assert!(
        report.requirements["DEMO-FAKE-001"]
            .staleness
            .contains(&StalenessKind::EmptyVerify)
    );

    // Staleness: @v1 annotation vs @v2 spec cannot promote above T0
    assert_eq!(
        report.requirements["DEMO-STALE-001"].tier,
        ClosureTier::T0Untraced
    );
    assert!(
        report.requirements["DEMO-STALE-001"]
            .staleness
            .contains(&StalenessKind::StaleSpec)
    );

    // Hash-pinned manual inspection waiver -> WAIVED
    assert_eq!(
        report.requirements["DEMO-REV-001"].tier,
        ClosureTier::Waived
    );

    // Warm incremental check hits SQLite cache cleanly in <50ms
    let warm = reqforge_engine::evaluate(&resolved, None).unwrap();
    assert_eq!(warm.summary.cache_misses, 0);
    assert!(warm.summary.cache_hits >= 11);
    assert!(
        warm.summary.elapsed_ms < 50,
        "warm incremental check took {}ms (>= 50ms)",
        warm.summary.elapsed_ms
    );

    // Metrics & multi-sprint burn-down history
    let metrics = reqforge_engine::metrics::compute_metrics(&resolved, &warm).unwrap();
    assert!(
        metrics.burndown.len() >= 5,
        "expected >= 5 burn-down snapshots, got {}",
        metrics.burndown.len()
    );
    assert!(
        metrics.by_language.iter().any(|g| g.name == "csharp"),
        "expected csharp language breakdown in metrics"
    );

    // Verify DocForge zero-lock-in export bundle + self-contained interactive Detail HTML dashboard
    let out_dir = tempfile::TempDir::new().unwrap();
    reqforge_export::write_docforge_bundle(&warm, out_dir.path()).unwrap();
    assert!(out_dir.path().join("requirements.md").exists());
    assert!(out_dir.path().join("objects.inv").exists());
    assert!(out_dir.path().join("needs.json").exists());
    assert!(out_dir.path().join("closure-bundle.json").exists());

    let snippets = reqforge_engine::collect_source_snippets(&resolved, &warm).unwrap();
    assert!(
        snippets.keys().any(|k| k.starts_with("rtl/sync_fifo.sv:")),
        "expected SystemVerilog RTL source snippet with coverage hits"
    );
    assert!(
        snippets.keys().any(|k| k.starts_with("csharp/ConfigLoader.cs:")),
        "expected C# source snippet with coverage hits"
    );
    let opts = reqforge_export::html::HtmlOptions {
        live_mode: false,
        watch_mode: false,
        workspace_root: Some(fixture.to_string_lossy().replace('\\', "/")),
        repo_url: resolved.config.project.repo_url.clone(),
    };
    let html =
        reqforge_export::html::render_html_dashboard(&warm, &snippets, Some(&metrics), &opts)
            .unwrap();
    assert!(html.contains("agentic and human era"));
    assert!(html.contains("DEMO-SV-002"));
    assert!(html.contains("DEMO-CS-001"));
    assert!(html.contains("always_ff"));
    assert!(html.contains("sprint-1"));
}

#[test]
fn parses_real_docforge_sdoc_corpus_if_present() {
    let docforge_sdoc = repo_root()
        .parent()
        .unwrap()
        .join("DocForge/requirements/docforge.sdoc");
    if !docforge_sdoc.exists() {
        return;
    }
    let text = std::fs::read_to_string(&docforge_sdoc).unwrap();
    let parsed = reqforge_specs::parse_spec_file("requirements/docforge.sdoc", &text);
    assert!(
        parsed.diagnostics.is_empty(),
        "unexpected diagnostics parsing DocForge .sdoc: {:?}",
        parsed.diagnostics
    );
    assert_eq!(
        parsed.requirements.len(),
        125,
        "expected all 125 requirements from DocForge/requirements/docforge.sdoc"
    );
    assert_eq!(parsed.requirements[0].id, "DOC-001");
}

// @req[verify RF-CLI-001@v1]
#[test]
fn cli_exposes_all_user_commands_with_jobs_and_stderr_debug_logging() {
    use std::process::Command;

    let bin = env!("CARGO_BIN_EXE_reqforge");
    let cfg = repo_root().join("fixtures/polyglot-demo/reqforge.toml");

    // 1. `get` with `--jobs 2 -vv` must keep stdout pure JSON and emit DEBUG logs on stderr
    let get_out = Command::new(bin)
        .args([
            "--config",
            cfg.to_str().unwrap(),
            "--jobs",
            "2",
            "-vv",
            "get",
            "DEMO-CS-001",
            "--format",
            "json",
        ])
        .output()
        .unwrap();
    assert!(
        get_out.status.success(),
        "get failed: {}",
        String::from_utf8_lossy(&get_out.stderr)
    );
    let get_json: serde_json::Value = serde_json::from_slice(&get_out.stdout)
        .expect("stdout must stay pure JSON even with -vv debug logging");
    assert_eq!(get_json["id"], "DEMO-CS-001");
    assert_eq!(get_json["tier"], "T3_WITNESSED");
    let stderr_str = String::from_utf8_lossy(&get_out.stderr);
    assert!(
        stderr_str.contains("DEBUG") || stderr_str.contains("INFO"),
        "expected structured debug/info logs on stderr, got: {stderr_str}"
    );

    // 2. `list --lang csharp`
    let list_out = Command::new(bin)
        .args([
            "--config",
            cfg.to_str().unwrap(),
            "list",
            "--lang",
            "csharp",
            "--format",
            "json",
        ])
        .output()
        .unwrap();
    assert!(list_out.status.success());
    let list_json: serde_json::Value = serde_json::from_slice(&list_out.stdout).unwrap();
    assert_eq!(list_json.as_array().unwrap().len(), 1);
    assert_eq!(list_json[0]["id"], "DEMO-CS-001");

    // 3. `gaps --min-tier T3`
    let gaps_out = Command::new(bin)
        .args([
            "--config",
            cfg.to_str().unwrap(),
            "gaps",
            "--min-tier",
            "T3",
            "--format",
            "json",
        ])
        .output()
        .unwrap();
    assert!(gaps_out.status.success());
    let gaps_json: serde_json::Value = serde_json::from_slice(&gaps_out.stdout).unwrap();
    assert_eq!(gaps_json.as_array().unwrap().len(), 3);

    // 4. `explain DEMO-GAP-001`
    let exp_out = Command::new(bin)
        .args([
            "--config",
            cfg.to_str().unwrap(),
            "explain",
            "DEMO-GAP-001",
            "--format",
            "json",
        ])
        .output()
        .unwrap();
    assert!(exp_out.status.success());
    let exp_json: serde_json::Value = serde_json::from_slice(&exp_out.stdout).unwrap();
    assert_eq!(exp_json["id"], "DEMO-GAP-001");
    assert!(!exp_json["missing_steps"].as_array().unwrap().is_empty());

    // 5. `export --format html` exercises html_options + Detail HTML generation end-to-end
    let tmp = tempfile::TempDir::new().unwrap();
    let html_out_path = tmp.path().join("dash.html");
    let export_out = Command::new(bin)
        .args([
            "--config",
            cfg.to_str().unwrap(),
            "export",
            "--format",
            "html",
            "--output",
            html_out_path.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(export_out.status.success());
    let rendered = std::fs::read_to_string(&html_out_path).unwrap();
    assert!(rendered.contains("agentic and human era"));
}

