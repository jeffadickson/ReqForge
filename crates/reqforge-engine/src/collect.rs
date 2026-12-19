use crate::EngineError;
use globset::{Glob, GlobSetBuilder};
use ignore::WalkBuilder;
use reqforge_config::ResolvedConfig;
use reqforge_core::{portable_path, sha256_bytes};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, Path, PathBuf};
use std::process::Command;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ManifestEnvironment {
    pub os: String,
    pub arch: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub git_commit: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub tools: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CollectorRunRecord {
    pub name: String,
    pub pedigree: String,
    pub format: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    pub exit_code: i32,
    pub passed: bool,
    pub outputs: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ManifestArtifact {
    /// Portable forward-slash path relative to the directory containing this manifest.
    pub path: String,
    pub role: String,
    pub pedigree: String,
    pub format: String,
    pub generator: String,
    pub sha256: String,
    pub bytes: u64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub requirement_ids: Vec<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub env_meta: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EvidenceManifest {
    pub schema_version: u32,
    pub project: String,
    pub version: String,
    pub environment: ManifestEnvironment,
    #[serde(default)]
    pub collectors: Vec<CollectorRunRecord>,
    #[serde(default)]
    pub artifacts: Vec<ManifestArtifact>,
}

#[derive(Debug, Clone, Default)]
pub struct CollectOptions {
    pub only: Vec<String>,
    pub harvest_only: bool,
    pub run_qualify: bool,
    pub export_bundle: bool,
    pub delta_from: Option<PathBuf>,
    pub output_override: Option<PathBuf>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CollectResult {
    pub manifest_path: PathBuf,
    pub manifest: EvidenceManifest,
    #[serde(default)]
    pub delta_requirements: Vec<String>,
    #[serde(default)]
    pub failed_collectors: Vec<String>,
}

/// Minimal view of a DocForge `evidence-ledger.json` used for delta comparison.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct BaselineLedgerView {
    #[serde(default)]
    requirements: Vec<BaselineReqView>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct BaselineReqView {
    id: String,
    version: String,
    normative_sha256: String,
    tier: String,
    #[serde(default)]
    anchors: Vec<BaselineAnchorView>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct BaselineAnchorView {
    #[serde(default)]
    kind: String,
    #[serde(default)]
    file: String,
    #[serde(default)]
    symbol: String,
    #[serde(default)]
    symbol_sha256: Option<String>,
}

/// Compute a portable forward-slash path from `from_dir` to `to_file`.
pub fn relative_portable_path(from_dir: &Path, to_file: &Path) -> String {
    let from_abs = from_dir.canonicalize().unwrap_or_else(|_| from_dir.to_path_buf());
    let to_abs = to_file.canonicalize().unwrap_or_else(|_| to_file.to_path_buf());

    let from_comps: Vec<Component<'_>> = from_abs.components().collect();
    let to_comps: Vec<Component<'_>> = to_abs.components().collect();

    let mut common = 0usize;
    while common < from_comps.len()
        && common < to_comps.len()
        && from_comps[common] == to_comps[common]
    {
        common += 1;
    }

    let mut parts: Vec<String> = Vec::new();
    for c in &from_comps[common..] {
        if matches!(c, Component::Normal(_)) {
            parts.push("..".to_string());
        }
    }
    for c in &to_comps[common..] {
        match c {
            Component::Normal(os) => parts.push(os.to_string_lossy().to_string()),
            Component::RootDir => {}
            Component::CurDir => {}
            Component::ParentDir => parts.push("..".to_string()),
            Component::Prefix(p) => parts.push(p.as_os_str().to_string_lossy().to_string()),
        }
    }

    if parts.is_empty() {
        to_file
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default()
    } else {
        portable_path(&parts.join("/"))
    }
}

/// Capture deterministic environment pedigree (no wall-clock timestamps).
pub fn detect_environment(root_dir: &Path) -> ManifestEnvironment {
    let git_commit = run_probe(root_dir, "git", &["rev-parse", "HEAD"]);
    let mut tools = BTreeMap::new();
    for (name, args) in [
        ("rustc", &["--version"][..]),
        ("dotnet", &["--version"][..]),
        ("python3", &["--version"][..]),
    ] {
        if let Some(ver) = run_probe(root_dir, name, args) {
            tools.insert(name.to_string(), ver);
        }
    }
    ManifestEnvironment {
        os: std::env::consts::OS.to_string(),
        arch: std::env::consts::ARCH.to_string(),
        git_commit,
        tools,
    }
}

fn run_probe(cwd: &Path, program: &str, args: &[&str]) -> Option<String> {
    let out = Command::new(program)
        .args(args)
        .current_dir(cwd)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let line = text.lines().next()?.trim();
    if line.is_empty() {
        None
    } else {
        Some(line.to_string())
    }
}

/// Identify requirement IDs that changed (added, spec/version changed, tier changed, or anchor
/// `symbol_sha256` changed) relative to a prior DocForge `evidence-ledger.json`.
pub fn load_baseline_delta_ids(
    resolved: &ResolvedConfig,
    baseline_ledger: &Path,
) -> Result<Vec<String>, EngineError> {
    let raw = std::fs::read_to_string(baseline_ledger).map_err(|source| EngineError::Io {
        path: baseline_ledger.to_path_buf(),
        source,
    })?;
    let baseline: BaselineLedgerView = serde_json::from_str(&raw)?;
    let report = crate::evaluate(resolved, None)?;

    let base_map: BTreeMap<&str, &BaselineReqView> = baseline
        .requirements
        .iter()
        .map(|r| (r.id.as_str(), r))
        .collect();

    let mut delta_ids = BTreeSet::new();
    for (id, cur) in &report.requirements {
        let Some(base) = base_map.get(id.as_str()) else {
            delta_ids.insert(id.clone());
            continue;
        };
        if base.version != cur.version {
            delta_ids.insert(id.clone());
            continue;
        }
        if base.tier != cur.tier.short_label() {
            delta_ids.insert(id.clone());
            continue;
        }
        // Check anchor symbol_sha256 sets for direct impl/verify/formal code changes
        let mut base_anchors: Vec<(String, String, String, String)> = base
            .anchors
            .iter()
            .filter(|a| a.symbol_sha256.is_some())
            .map(|a| {
                (
                    a.kind.clone(),
                    portable_path(&a.file),
                    a.symbol.clone(),
                    a.symbol_sha256.clone().unwrap_or_default(),
                )
            })
            .collect();
        base_anchors.sort();

        let mut cur_anchors: Vec<(String, String, String, String)> = Vec::new();
        for a in &cur.impl_anchors {
            cur_anchors.push((
                "impl".to_string(),
                portable_path(&a.file),
                a.symbol.clone(),
                a.symbol_sha256.clone(),
            ));
        }
        for a in &cur.verify_anchors {
            cur_anchors.push((
                "verify".to_string(),
                portable_path(&a.file),
                a.symbol.clone(),
                a.symbol_sha256.clone(),
            ));
        }
        for a in &cur.formal_anchors {
            cur_anchors.push((
                "formal".to_string(),
                portable_path(&a.file),
                a.symbol.clone(),
                a.symbol_sha256.clone(),
            ));
        }
        cur_anchors.sort();

        if !base_anchors.is_empty() && base_anchors != cur_anchors {
            delta_ids.insert(id.clone());
            continue;
        }
        if base.normative_sha256 != cur.statement_sha256
            && base.normative_sha256 != cur.acceptance_sha256
        {
            // DocForge's fallback normative hash hashes id|version|title|statement|verification;
            // only compare exact digest when ReqForge statement_sha256 matches or differs from a
            // ReqForge-merged hash. Check if the baseline was built from this same requirement digest.
            let combined_hex = reqforge_core::sha256_lf_str(&format!(
                "{}|{}|{}|{}|{}",
                cur.id,
                cur.version,
                cur.title.trim(),
                cur.statement.trim(),
                cur.acceptance.trim()
            ));
            if base.normative_sha256 != combined_hex {
                // Compare conservatively against ReqForge statement digest when non-matching
                if base.normative_sha256 != cur.statement_sha256 {
                    delta_ids.insert(id.clone());
                }
            }
        }
    }

    Ok(delta_ids.into_iter().collect())
}

/// Run declared `[collect]` steps and/or harvest `[evidence]` artifacts into a deterministic
/// `evidence-manifest.json` with SHA-256 digests and typed pedigrees.
// @req[impl RF-CLI-001@v1]
pub fn run_collect(
    resolved: &ResolvedConfig,
    opts: &CollectOptions,
) -> Result<CollectResult, EngineError> {
    let cfg = &resolved.config;
    let manifest_path = match &opts.output_override {
        Some(p) if p.is_absolute() => p.clone(),
        Some(p) => resolved.root_dir.join(p),
        None => resolved.resolve_path(&cfg.collect.manifest),
    };
    let manifest_dir = manifest_path
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| resolved.root_dir.clone());
    std::fs::create_dir_all(&manifest_dir).map_err(|source| EngineError::Io {
        path: manifest_dir.clone(),
        source,
    })?;

    let output_dir = resolved.resolve_path(&cfg.collect.output_dir);
    let delta_requirements = match &opts.delta_from {
        Some(baseline) => load_baseline_delta_ids(resolved, baseline)?,
        None => Vec::new(),
    };
    let delta_env = delta_requirements.join(",");

    let only_filter: BTreeSet<&str> = opts.only.iter().map(|s| s.as_str()).collect();
    let mut collectors_log: Vec<CollectorRunRecord> = Vec::new();
    let mut failed_collectors: Vec<String> = Vec::new();
    let mut artifact_map: BTreeMap<PathBuf, ManifestArtifact> = BTreeMap::new();

    // 1. Run or harvest declared [collect.collectors]
    for step in &cfg.collect.collectors {
        if !only_filter.is_empty() && !only_filter.contains(step.name.as_str()) {
            continue;
        }
        let mut exit_code = 0i32;
        let mut passed = true;
        let mut step_files: Vec<PathBuf> = Vec::new();

        if !opts.harvest_only
            && let Some(cmd_str) = &step.command
            && !cmd_str.trim().is_empty()
        {
            let run_cwd = step
                .cwd
                .as_deref()
                .map(|c| resolved.resolve_path(c))
                .unwrap_or_else(|| resolved.root_dir.clone());
            let output = execute_shell(cmd_str, &run_cwd, &delta_env).map_err(|source| {
                EngineError::Io {
                    path: run_cwd.clone(),
                    source,
                }
            })?;
            exit_code = output.status.code().unwrap_or(-1);
            passed = output.status.success();
            if let Some(cap_rel) = &step.capture_stdout {
                let cap_path = resolved.resolve_path(cap_rel);
                if let Some(parent) = cap_path.parent() {
                    std::fs::create_dir_all(parent).map_err(|source| EngineError::Io {
                        path: parent.to_path_buf(),
                        source,
                    })?;
                }
                std::fs::write(&cap_path, &output.stdout).map_err(|source| EngineError::Io {
                    path: cap_path.clone(),
                    source,
                })?;
                step_files.push(cap_path);
            }
            if !passed && !step.allow_failure {
                failed_collectors.push(step.name.clone());
            }
        } else if let Some(cap_rel) = &step.capture_stdout {
            let cap_path = resolved.resolve_path(cap_rel);
            if cap_path.is_file() {
                step_files.push(cap_path);
            }
        }

        let matched = expand_globs(&resolved.root_dir, &step.outputs)?;
        step_files.extend(matched);

        let mut recorded_rels: Vec<String> = Vec::new();
        for file in step_files {
            let canonical = file.canonicalize().unwrap_or_else(|_| file.clone());
            let rel = relative_portable_path(&manifest_dir, &canonical);
            recorded_rels.push(rel.clone());
            if !artifact_map.contains_key(&canonical) {
                let rec = build_manifest_artifact(
                    &canonical,
                    &rel,
                    "evidence",
                    &step.pedigree,
                    &step.format,
                    &step.name,
                    step.requirement_ids.clone(),
                    step.env_meta.clone(),
                )?;
                artifact_map.insert(canonical, rec);
            }
        }
        recorded_rels.sort();
        recorded_rels.dedup();

        collectors_log.push(CollectorRunRecord {
            name: step.name.clone(),
            pedigree: step.pedigree.clone(),
            format: step.format.clone(),
            command: step.command.clone(),
            exit_code,
            passed,
            outputs: recorded_rels,
        });
    }

    // 2. Auto-harvest [evidence] globs when no collectors are declared or --harvest-only is used.
    if (cfg.collect.collectors.is_empty() || opts.harvest_only) && only_filter.is_empty() {
        let ev = &cfg.evidence;
        let groups: [(&[String], &str, &str, &str); 9] = [
            (&ev.junit, "integration-real", "junit", "auto-evidence-junit"),
            (&ev.trx, "integration-real", "trx", "auto-evidence-trx"),
            (&ev.lcov, "coverage", "lcov", "auto-evidence-lcov"),
            (&ev.per_test_lcov, "coverage", "lcov", "auto-evidence-per-test-lcov"),
            (&ev.cobertura, "coverage", "cobertura", "auto-evidence-cobertura"),
            (
                &ev.per_test_cobertura,
                "coverage",
                "cobertura",
                "auto-evidence-per-test-cobertura",
            ),
            (&ev.defmt, "hil-target", "defmt", "auto-evidence-defmt"),
            (&ev.sby, "formal-smt", "sby", "auto-evidence-sby"),
            (&ev.kani, "formal-smt", "kani", "auto-evidence-kani"),
        ];
        for (patterns, pedigree, format, generator) in groups {
            for file in expand_globs(&resolved.root_dir, patterns)? {
                let canonical = file.canonicalize().unwrap_or_else(|_| file.clone());
                if artifact_map.contains_key(&canonical) {
                    continue;
                }
                let rel = relative_portable_path(&manifest_dir, &canonical);
                let rec = build_manifest_artifact(
                    &canonical,
                    &rel,
                    "evidence",
                    pedigree,
                    format,
                    generator,
                    Vec::new(),
                    BTreeMap::new(),
                )?;
                artifact_map.insert(canonical, rec);
            }
        }
    }

    // 3. Optional built-in 12-case regulatory qualification suite
    if opts.run_qualify {
        std::fs::create_dir_all(&output_dir).map_err(|source| EngineError::Io {
            path: output_dir.clone(),
            source,
        })?;
        let qual = crate::qualify::run_qualification_suite();
        let qual_path = output_dir.join("qualification.json");
        let json = format!("{}\n", serde_json::to_string_pretty(&qual)?);
        std::fs::write(&qual_path, json).map_err(|source| EngineError::Io {
            path: qual_path.clone(),
            source,
        })?;
        let canonical = qual_path.canonicalize().unwrap_or_else(|_| qual_path.clone());
        let rel = relative_portable_path(&manifest_dir, &canonical);
        let rec = build_manifest_artifact(
            &canonical,
            &rel,
            "qualification",
            "qualification",
            "qualification",
            "reqforge-qualify",
            Vec::new(),
            BTreeMap::new(),
        )?;
        artifact_map.insert(canonical, rec);
    }

    // 4. Optional ReqForge closure bundle export
    if opts.export_bundle {
        std::fs::create_dir_all(&output_dir).map_err(|source| EngineError::Io {
            path: output_dir.clone(),
            source,
        })?;
        let report = crate::evaluate(resolved, None)?;
        let bundle_path = output_dir.join("closure-bundle.json");
        let json = format!("{}\n", serde_json::to_string_pretty(&report)?);
        std::fs::write(&bundle_path, json).map_err(|source| EngineError::Io {
            path: bundle_path.clone(),
            source,
        })?;
        let canonical = bundle_path
            .canonicalize()
            .unwrap_or_else(|_| bundle_path.clone());
        let rel = relative_portable_path(&manifest_dir, &canonical);
        let rec = build_manifest_artifact(
            &canonical,
            &rel,
            "closure-bundle",
            "integration-real",
            "closure-bundle",
            "reqforge-export-bundle",
            Vec::new(),
            BTreeMap::new(),
        )?;
        artifact_map.insert(canonical, rec);
    }

    let mut artifacts: Vec<ManifestArtifact> = artifact_map.into_values().collect();
    artifacts.sort_by(|a, b| a.path.cmp(&b.path).then_with(|| a.generator.cmp(&b.generator)));

    let manifest = EvidenceManifest {
        schema_version: 1,
        project: cfg.project.name.clone(),
        version: cfg.project.version.clone(),
        environment: detect_environment(&resolved.root_dir),
        collectors: collectors_log,
        artifacts,
    };

    let manifest_json = format!("{}\n", serde_json::to_string_pretty(&manifest)?);
    std::fs::write(&manifest_path, manifest_json).map_err(|source| EngineError::Io {
        path: manifest_path.clone(),
        source,
    })?;

    Ok(CollectResult {
        manifest_path,
        manifest,
        delta_requirements,
        failed_collectors,
    })
}

/// Insert or replace an artifact entry in an existing (or newly created) `evidence-manifest.json`.
#[allow(clippy::too_many_arguments)]
pub fn upsert_manifest_artifact(
    manifest_path: &Path,
    project: &str,
    version: &str,
    root_dir: &Path,
    artifact_abs_path: &Path,
    role: &str,
    pedigree: &str,
    format: &str,
    generator: &str,
    requirement_ids: Vec<String>,
) -> Result<(), EngineError> {
    let manifest_dir = manifest_path
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| root_dir.to_path_buf());
    std::fs::create_dir_all(&manifest_dir).map_err(|source| EngineError::Io {
        path: manifest_dir.clone(),
        source,
    })?;

    let mut manifest = if manifest_path.is_file() {
        let raw = std::fs::read_to_string(manifest_path).map_err(|source| EngineError::Io {
            path: manifest_path.to_path_buf(),
            source,
        })?;
        serde_json::from_str::<EvidenceManifest>(&raw)?
    } else {
        EvidenceManifest {
            schema_version: 1,
            project: project.to_string(),
            version: version.to_string(),
            environment: detect_environment(root_dir),
            collectors: Vec::new(),
            artifacts: Vec::new(),
        }
    };

    let canonical = artifact_abs_path
        .canonicalize()
        .unwrap_or_else(|_| artifact_abs_path.to_path_buf());
    let rel = relative_portable_path(&manifest_dir, &canonical);
    let rec = build_manifest_artifact(
        &canonical,
        &rel,
        role,
        pedigree,
        format,
        generator,
        requirement_ids,
        BTreeMap::new(),
    )?;

    manifest.artifacts.retain(|a| a.path != rel);
    manifest.artifacts.push(rec);
    manifest
        .artifacts
        .sort_by(|a, b| a.path.cmp(&b.path).then_with(|| a.generator.cmp(&b.generator)));

    let json = format!("{}\n", serde_json::to_string_pretty(&manifest)?);
    std::fs::write(manifest_path, json).map_err(|source| EngineError::Io {
        path: manifest_path.to_path_buf(),
        source,
    })?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn build_manifest_artifact(
    full_path: &Path,
    rel_path: &str,
    role: &str,
    pedigree: &str,
    format: &str,
    generator: &str,
    mut requirement_ids: Vec<String>,
    env_meta: BTreeMap<String, String>,
) -> Result<ManifestArtifact, EngineError> {
    let bytes = std::fs::read(full_path).map_err(|source| EngineError::Io {
        path: full_path.to_path_buf(),
        source,
    })?;
    let sha = sha256_bytes(&bytes);
    requirement_ids.sort();
    requirement_ids.dedup();
    Ok(ManifestArtifact {
        path: portable_path(rel_path),
        role: role.to_string(),
        pedigree: pedigree.to_string(),
        format: format.to_string(),
        generator: generator.to_string(),
        sha256: sha,
        bytes: bytes.len() as u64,
        requirement_ids,
        env_meta,
    })
}

fn execute_shell(cmd: &str, cwd: &Path, delta_reqs: &str) -> std::io::Result<std::process::Output> {
    if cfg!(windows) {
        Command::new("cmd")
            .args(["/C", cmd])
            .current_dir(cwd)
            .env("REQFORGE_DELTA_REQS", delta_reqs)
            .output()
    } else {
        Command::new("sh")
            .args(["-c", cmd])
            .current_dir(cwd)
            .env("REQFORGE_DELTA_REQS", delta_reqs)
            .output()
    }
}

fn expand_globs(root: &Path, patterns: &[String]) -> Result<Vec<PathBuf>, EngineError> {
    if patterns.is_empty() {
        return Ok(Vec::new());
    }
    let mut direct: BTreeSet<PathBuf> = BTreeSet::new();
    let mut builder = GlobSetBuilder::new();
    let mut has_wild = false;
    for pat in patterns {
        if pat.contains('*') || pat.contains('?') || pat.contains('[') {
            has_wild = true;
            builder.add(Glob::new(&portable_path(pat))?);
        } else {
            let p = Path::new(pat);
            let full = if p.is_absolute() {
                p.to_path_buf()
            } else {
                root.join(p)
            };
            if full.is_file() {
                direct.insert(full);
            }
        }
    }
    if has_wild {
        let globset = builder.build()?;
        let walker = WalkBuilder::new(root)
            .hidden(false)
            .git_ignore(false)
            .build();
        for entry in walker.flatten() {
            if entry.file_type().is_some_and(|ft| ft.is_file()) {
                let p = entry.path();
                if let Ok(rel) = p.strip_prefix(root) {
                    let rel_str = portable_path(&rel.to_string_lossy());
                    if globset.is_match(&rel_str) {
                        direct.insert(p.to_path_buf());
                    }
                }
            }
        }
    }
    Ok(direct.into_iter().collect())
}
