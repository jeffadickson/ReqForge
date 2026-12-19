use reqforge_config::ResolvedConfig;
use reqforge_core::sha256_bytes;
use reqforge_engine::{
    collect::{CollectOptions, run_collect},
    map::suggest_mappings,
    mutate::{MutateOptions, run_mutate},
};
use serde_json::json;
use std::path::Path;
use tempfile::TempDir;

fn write(root: &Path, rel: &str, contents: &str) {
    let p = root.join(rel);
    if let Some(parent) = p.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(p, contents).unwrap();
}

#[test]
fn collect_runs_declared_collectors_captures_stdout_hashes_and_is_deterministic() {
    let dir = TempDir::new().unwrap();
    let root = dir.path();

    write(
        root,
        "reqforge.toml",
        r#"schema_version = 1

[project]
name = "CollectDemo"
version = "1.0.0"

[specs]
paths = ["requirements/**/*.md"]

[sources]
paths = ["src/**/*.rs"]

[policy]
default_min_tier = "T0"
require_spec_lock = false

[collect]
manifest = "artifacts/nested/evidence-manifest.json"
output_dir = "artifacts/collected"

[[collect.collectors]]
name = "echo-junit"
command = "printf '<testsuite tests=\"1\" failures=\"0\"/>'"
pedigree = "integration-real"
format = "junit"
capture_stdout = "evidence/junit.xml"
requirement_ids = ["DEMO-001"]

[[collect.collectors]]
name = "static-hil"
pedigree = "hil-target"
format = "defmt"
outputs = ["evidence/*.defmt"]
"#,
    );
    write(
        root,
        "requirements/spec.md",
        "### r[DEMO-001@v1] Sample\nThe system shall work.\n",
    );
    write(root, "src/lib.rs", "// @req[impl DEMO-001@v1]\npub fn ok() -> bool { true }\n");
    write(root, "evidence/board.defmt", "INFO boot complete\n");

    let resolved = ResolvedConfig::load(None, root).unwrap();
    let opts = CollectOptions::default();

    let first = run_collect(&resolved, &opts).unwrap();
    assert!(first.failed_collectors.is_empty());
    assert_eq!(first.manifest.artifacts.len(), 2);

    let manifest_dir = first.manifest_path.parent().unwrap();
    for art in &first.manifest.artifacts {
        assert!(
            art.path.starts_with("../../evidence/"),
            "expected path relative to manifest dir, got {}",
            art.path
        );
        let disk = manifest_dir.join(&art.path);
        let actual_sha = sha256_bytes(&std::fs::read(&disk).unwrap());
        assert_eq!(art.sha256, actual_sha);
    }

    let first_json = std::fs::read_to_string(&first.manifest_path).unwrap();
    let second = run_collect(&resolved, &opts).unwrap();
    let second_json = std::fs::read_to_string(&second.manifest_path).unwrap();
    assert_eq!(first_json, second_json, "manifest output must be deterministic");
}

#[test]
fn collect_harvest_only_and_qualify_and_bundle_export() {
    let dir = TempDir::new().unwrap();
    let root = dir.path();

    write(
        root,
        "reqforge.toml",
        r#"schema_version = 1

[project]
name = "HarvestDemo"
version = "0.2.0"

[specs]
paths = ["requirements/**/*.md"]

[sources]
paths = ["src/**/*.rs"]

[evidence]
junit = ["raw/junit.xml"]
lcov = ["raw/lcov.info"]

[policy]
default_min_tier = "T0"
require_spec_lock = false

[collect]
manifest = "out/evidence-manifest.json"
output_dir = "out"
"#,
    );
    write(root, "requirements/spec.md", "### r[H-001@v1] Harvest\nHarvests artifacts.\n");
    write(root, "src/lib.rs", "// @req[impl H-001@v1]\npub fn h() -> u32 { 1 }\n");
    write(root, "raw/junit.xml", "<testsuite tests=\"1\" failures=\"0\"/>\n");
    write(root, "raw/lcov.info", "TN:\nSF:src/lib.rs\nDA:2,1\nend_of_record\n");

    let resolved = ResolvedConfig::load(None, root).unwrap();
    let res = run_collect(
        &resolved,
        &CollectOptions {
            harvest_only: true,
            run_qualify: true,
            export_bundle: true,
            ..Default::default()
        },
    )
    .unwrap();

    assert!(res.failed_collectors.is_empty());
    let roles: Vec<&str> = res.manifest.artifacts.iter().map(|a| a.role.as_str()).collect();
    assert!(roles.contains(&"qualification"));
    assert!(roles.contains(&"closure-bundle"));
    assert_eq!(res.manifest.artifacts.len(), 4);
    assert!(root.join("out/qualification.json").is_file());
    assert!(root.join("out/closure-bundle.json").is_file());
}

#[test]
fn mutate_skips_unchanged_carryover_and_kills_and_restores_source_atomically() {
    let dir = TempDir::new().unwrap();
    let root = dir.path();

    write(
        root,
        "reqforge.toml",
        r#"schema_version = 1

[project]
name = "MutateDemo"
version = "1.0.0"

[specs]
paths = ["requirements/**/*.md"]

[sources]
paths = ["src/**/*.rs"]

[policy]
default_min_tier = "T0"
require_spec_lock = false
"#,
    );
    write(
        root,
        "requirements/spec.md",
        r#"### r[M-001@v1] Unchanged Req
Must stay unchanged.

### r[M-002@v1] Changed Req
Must flip boundary.
"#,
    );
    let src_content = r#"// @req[impl M-001@v1]
pub fn unchanged_fn(x: i32) -> bool {
    x >= 0
}

// @req[impl M-002@v1]
pub fn changed_fn(x: i32) -> bool {
    x <= 10
}

// @req[verify M-002@v1]
#[test]
fn test_changed_fn() {
    assert!(changed_fn(10));
}
"#;
    write(root, "src/lib.rs", src_content);

    // Baseline ledger: M-001 matches current version/tier/normative digest; M-002 has an older version v0
    let resolved = ResolvedConfig::load(None, root).unwrap();
    let current = reqforge_engine::evaluate(&resolved, None).unwrap();
    let m1 = current.requirements.get("M-001").unwrap();
    let baseline = json!({
        "schemaVersion": 1,
        "requirements": [
            {
                "id": "M-001",
                "version": m1.version,
                "normativeSha256": m1.statement_sha256,
                "tier": m1.tier.short_label(),
                "anchors": m1.impl_anchors.iter().map(|a| json!({
                    "kind": "impl",
                    "file": a.file,
                    "symbol": a.symbol,
                    "symbolSha256": a.symbol_sha256
                })).collect::<Vec<_>>()
            },
            {
                "id": "M-002",
                "version": "v0",
                "normativeSha256": "deadbeef",
                "tier": "T1_CLAIMED",
                "anchors": []
            }
        ]
    });
    let baseline_path = root.join("baseline-ledger.json");
    std::fs::write(&baseline_path, serde_json::to_string_pretty(&baseline).unwrap()).unwrap();

    // First verify dry-run skips M-001 and plans M-002
    let dry = run_mutate(
        &resolved,
        &MutateOptions {
            delta_from: Some(baseline_path.clone()),
            dry_run: true,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(dry.skipped_carryover_reqs, vec!["M-001".to_string()]);
    assert_eq!(dry.requirements.len(), 1);
    assert_eq!(dry.requirements[0].id, "M-002");
    assert!(dry.total_mutants >= 1);
    assert_eq!(dry.requirements[0].mutants[0].status, "planned");

    // Execute with a test command that fails (kills mutant) when `x < 10` is present in src/lib.rs
    let matrix_path = root.join("out/mutants-kill-matrix.json");
    let manifest_path = root.join("out/evidence-manifest.json");
    let exec = run_mutate(
        &resolved,
        &MutateOptions {
            delta_from: Some(baseline_path.clone()),
            test_cmd: Some("! grep -q 'x < 10' src/lib.rs".to_string()),
            output: Some(matrix_path.clone()),
            manifest: Some(manifest_path.clone()),
            ..Default::default()
        },
    )
    .unwrap();

    assert_eq!(exec.killed, exec.total_mutants);
    assert_eq!(exec.survived, 0);
    assert_eq!(exec.requirements[0].tier_achieved, "T3.5_MUTATION_KILLED");
    assert_eq!(
        std::fs::read_to_string(root.join("src/lib.rs")).unwrap(),
        src_content,
        "source file must be restored byte-for-byte after mutation"
    );

    // Manifest must contain the registered mutation-killed artifact
    let manifest_val: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&manifest_path).unwrap()).unwrap();
    assert_eq!(manifest_val["artifacts"][0]["pedigree"], "mutation-killed");
    assert_eq!(manifest_val["artifacts"][0]["format"], "mutants");

    // Verify surviving mutant detection with an always-passing test command
    let surv = run_mutate(
        &resolved,
        &MutateOptions {
            delta_from: Some(baseline_path),
            test_cmd: Some("true".to_string()),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(surv.killed, 0);
    assert!(surv.survived >= 1);
    assert_eq!(surv.requirements[0].tier_achieved, "T3_WITNESSED");
    assert_eq!(
        std::fs::read_to_string(root.join("src/lib.rs")).unwrap(),
        src_content
    );
}

#[test]
fn map_suggests_unannotated_tests_calling_impl_symbols() {
    let dir = TempDir::new().unwrap();
    let root = dir.path();

    write(
        root,
        "reqforge.toml",
        r#"schema_version = 1

[project]
name = "MapDemo"
version = "1.0.0"

[specs]
paths = ["requirements/**/*.md"]

[sources]
paths = ["src/**/*.rs", "tests/**/*.rs"]

[policy]
default_min_tier = "T0"
require_spec_lock = false
"#,
    );
    write(
        root,
        "requirements/spec.md",
        "### r[MAP-001@v1] Compute CRC8 Checksum\nComputes deterministic CRC8.\n",
    );
    write(
        root,
        "src/crc.rs",
        "// @req[impl MAP-001@v1]\npub fn compute_crc8(data: &[u8]) -> u8 { data.iter().fold(0, |a, b| a ^ b) }\n",
    );
    write(
        root,
        "tests/crc_test.rs",
        "#[test]\nfn test_checksum_behavior() {\n    assert_eq!(compute_crc8(&[1, 2]), 3);\n}\n",
    );

    let resolved = ResolvedConfig::load(None, root).unwrap();
    let rep = suggest_mappings(&resolved, true).unwrap();
    assert!(!rep.suggestions.is_empty());
    let s = &rep.suggestions[0];
    assert_eq!(s.req_id, "MAP-001");
    assert_eq!(s.kind, "verify");
    assert_eq!(s.confidence, "high");
    assert_eq!(s.symbol, "test_checksum_behavior");
    assert!(s.annotation_snippet.contains("@req[verify MAP-001@v1]"));
    assert!(s.external_links_toml.contains("[[links]]"));
}
