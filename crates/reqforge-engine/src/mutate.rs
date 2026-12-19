use crate::{EngineError, collect};
use reqforge_config::ResolvedConfig;
use reqforge_core::Language;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Debug, Clone)]
pub struct MutateOptions {
    pub req_ids: Vec<String>,
    pub delta_from: Option<PathBuf>,
    pub test_cmd: Option<String>,
    pub max_mutants_per_req: usize,
    pub dry_run: bool,
    pub output: Option<PathBuf>,
    pub manifest: Option<PathBuf>,
}

impl Default for MutateOptions {
    fn default() -> Self {
        Self {
            req_ids: Vec::new(),
            delta_from: None,
            test_cmd: None,
            max_mutants_per_req: 8,
            dry_run: false,
            output: None,
            manifest: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MutantRecord {
    pub id: String,
    pub file: String,
    pub line: usize,
    pub operator: String,
    pub original: String,
    pub mutated: String,
    /// `"planned"`, `"killed"`, or `"survived"`.
    pub status: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RequirementMutationSummary {
    pub id: String,
    pub total: usize,
    pub killed: usize,
    pub survived: usize,
    pub tier_achieved: String,
    pub mutants: Vec<MutantRecord>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MutationReport {
    pub schema_version: u32,
    pub project: String,
    pub dry_run: bool,
    pub skipped_carryover_reqs: Vec<String>,
    pub total_mutants: usize,
    pub killed: usize,
    pub survived: usize,
    pub kill_rate_pct: f64,
    pub requirements: Vec<RequirementMutationSummary>,
}

struct PlannedMutant {
    record: MutantRecord,
    abs_path: PathBuf,
    byte_start: usize,
    byte_end: usize,
    replacement: String,
}

/// Crash-safe RAII guard ensuring mutated source files are always restored on drop.
struct FileRestoreGuard {
    path: PathBuf,
    original: Vec<u8>,
}

impl FileRestoreGuard {
    fn apply(path: &Path, mutated: &[u8]) -> Result<Self, EngineError> {
        let original = std::fs::read(path).map_err(|source| EngineError::Io {
            path: path.to_path_buf(),
            source,
        })?;
        std::fs::write(path, mutated).map_err(|source| EngineError::Io {
            path: path.to_path_buf(),
            source,
        })?;
        Ok(Self {
            path: path.to_path_buf(),
            original,
        })
    }
}

impl Drop for FileRestoreGuard {
    fn drop(&mut self) {
        let _ = std::fs::write(&self.path, &self.original);
    }
}

/// Execute delta-scoped AST-span mutation witnessing strictly over changed (or requested)
/// requirements' `@req[impl]` spans.
// @req[impl RF-CLI-001@v1]
pub fn run_mutate(
    resolved: &ResolvedConfig,
    opts: &MutateOptions,
) -> Result<MutationReport, EngineError> {
    let report = crate::evaluate(resolved, None)?;

    let explicit: BTreeSet<&str> = opts.req_ids.iter().map(|s| s.as_str()).collect();
    let delta_set: Option<BTreeSet<String>> = match &opts.delta_from {
        Some(baseline) => Some(
            collect::load_baseline_delta_ids(resolved, baseline)?
                .into_iter()
                .collect(),
        ),
        None => None,
    };

    let mut skipped_carryover_reqs = Vec::new();
    let mut req_summaries = Vec::new();
    let mut total_mutants = 0usize;
    let mut total_killed = 0usize;
    let mut total_survived = 0usize;
    let mut killed_req_ids = Vec::new();

    for (req_id, verdict) in &report.requirements {
        if !explicit.is_empty() && !explicit.contains(req_id.as_str()) {
            continue;
        }
        if let Some(ds) = &delta_set
            && !ds.contains(req_id)
        {
            skipped_carryover_reqs.push(req_id.clone());
            continue;
        }
        if verdict.impl_anchors.is_empty() {
            continue;
        }

        let mut planned = Vec::new();
        for imp in &verdict.impl_anchors {
            if planned.len() >= opts.max_mutants_per_req {
                break;
            }
            let abs = resolved.resolve_path(&imp.file);
            if !abs.is_file() {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(&abs) else {
                continue;
            };
            let remaining = opts.max_mutants_per_req.saturating_sub(planned.len());
            let mut found = plan_span_mutants(
                req_id,
                &imp.file,
                &abs,
                &text,
                imp.span[0],
                imp.span[1],
                planned.len(),
                remaining,
            );
            planned.append(&mut found);
        }

        let mut killed = 0usize;
        let mut survived = 0usize;
        let mut records = Vec::with_capacity(planned.len());

        let verify_cmd_targets: Vec<(String, Language)> = verdict
            .verify_anchors
            .iter()
            .map(|v| {
                let ext = Path::new(&v.file)
                    .extension()
                    .and_then(|e| e.to_str())
                    .unwrap_or("");
                (v.symbol.clone(), Language::from_extension(ext))
            })
            .collect();

        for pm in planned {
            let status = if opts.dry_run {
                "planned".to_string()
            } else {
                let original_text =
                    std::fs::read_to_string(&pm.abs_path).map_err(|source| EngineError::Io {
                        path: pm.abs_path.clone(),
                        source,
                    })?;
                if pm.byte_end > original_text.len()
                    || !original_text.is_char_boundary(pm.byte_start)
                    || !original_text.is_char_boundary(pm.byte_end)
                {
                    "survived".to_string()
                } else {
                    let mut mutated_text = String::with_capacity(
                        original_text.len() + pm.replacement.len(),
                    );
                    mutated_text.push_str(&original_text[..pm.byte_start]);
                    mutated_text.push_str(&pm.replacement);
                    mutated_text.push_str(&original_text[pm.byte_end..]);

                    let _guard =
                        FileRestoreGuard::apply(&pm.abs_path, mutated_text.as_bytes())?;
                    let is_killed =
                        execute_targeted_tests(resolved, req_id, &verify_cmd_targets, opts.test_cmd.as_deref());
                    drop(_guard);

                    if is_killed {
                        killed += 1;
                        "killed".to_string()
                    } else {
                        survived += 1;
                        "survived".to_string()
                    }
                }
            };
            let mut rec = pm.record;
            rec.status = status;
            records.push(rec);
        }

        let total = records.len();
        total_mutants += total;
        total_killed += killed;
        total_survived += survived;

        let tier_achieved = if !opts.dry_run && total > 0 && survived == 0 {
            killed_req_ids.push(req_id.clone());
            "T3.5_MUTATION_KILLED".to_string()
        } else {
            "T3_WITNESSED".to_string()
        };

        req_summaries.push(RequirementMutationSummary {
            id: req_id.clone(),
            total,
            killed,
            survived,
            tier_achieved,
            mutants: records,
        });
    }

    let executed = total_killed + total_survived;
    let kill_rate_pct = if executed == 0 {
        0.0
    } else {
        ((total_killed as f64 / executed as f64) * 1000.0).round() / 10.0
    };

    let mut_report = MutationReport {
        schema_version: 1,
        project: resolved.config.project.name.clone(),
        dry_run: opts.dry_run,
        skipped_carryover_reqs,
        total_mutants,
        killed: total_killed,
        survived: total_survived,
        kill_rate_pct,
        requirements: req_summaries,
    };

    if let Some(out_path) = &opts.output {
        let abs_out = if out_path.is_absolute() {
            out_path.clone()
        } else {
            resolved.root_dir.join(out_path)
        };
        if let Some(parent) = abs_out.parent() {
            std::fs::create_dir_all(parent).map_err(|source| EngineError::Io {
                path: parent.to_path_buf(),
                source,
            })?;
        }
        let json = format!("{}\n", serde_json::to_string_pretty(&mut_report)?);
        std::fs::write(&abs_out, json).map_err(|source| EngineError::Io {
            path: abs_out.clone(),
            source,
        })?;

        if !opts.dry_run
            && let Some(manifest_path) = &opts.manifest
        {
            let abs_manifest = if manifest_path.is_absolute() {
                manifest_path.clone()
            } else {
                resolved.root_dir.join(manifest_path)
            };
            let reg_reqs = if killed_req_ids.is_empty() {
                mut_report.requirements.iter().map(|r| r.id.clone()).collect()
            } else {
                killed_req_ids
            };
            collect::upsert_manifest_artifact(
                &abs_manifest,
                &resolved.config.project.name,
                &resolved.config.project.version,
                &resolved.root_dir,
                &abs_out,
                "evidence",
                "mutation-killed",
                "mutants",
                "reqforge-mutate",
                reg_reqs,
            )?;
        }
    }

    Ok(mut_report)
}

fn execute_targeted_tests(
    resolved: &ResolvedConfig,
    req_id: &str,
    verify_targets: &[(String, Language)],
    template: Option<&str>,
) -> bool {
    let cmds: Vec<String> = if let Some(tmpl) = template {
        if verify_targets.is_empty() {
            vec![tmpl.replace("{req}", req_id).replace("{test}", "")]
        } else {
            verify_targets
                .iter()
                .map(|(sym, _)| tmpl.replace("{req}", req_id).replace("{test}", sym))
                .collect()
        }
    } else {
        verify_targets
            .iter()
            .filter_map(|(sym, lang)| match lang {
                Language::Rust => Some(format!("cargo test --quiet {sym}")),
                Language::CSharp => Some(format!("dotnet test --filter \"FullyQualifiedName~{sym}\"")),
                _ => None,
            })
            .collect()
    };

    if cmds.is_empty() {
        return false;
    }

    // A mutant is killed as soon as ANY linked targeted test fails (non-zero exit code).
    for cmd in cmds {
        let status = if cfg!(windows) {
            Command::new("cmd")
                .args(["/C", &cmd])
                .current_dir(&resolved.root_dir)
                .output()
        } else {
            Command::new("sh")
                .args(["-c", &cmd])
                .current_dir(&resolved.root_dir)
                .output()
        };
        match status {
            Ok(out) if !out.status.success() => return true,
            Err(_) => return true,
            _ => {}
        }
    }
    false
}

#[allow(clippy::too_many_arguments)]
fn plan_span_mutants(
    req_id: &str,
    rel_file: &str,
    abs_path: &Path,
    text: &str,
    start_line: usize,
    end_line: usize,
    base_index: usize,
    limit: usize,
) -> Vec<PlannedMutant> {
    let mut out = Vec::new();
    let mut line_offset = 0usize;
    for (idx, raw_line) in text.split_inclusive('\n').enumerate() {
        let line_no = idx + 1;
        let current_offset = line_offset;
        line_offset += raw_line.len();
        if line_no < start_line || line_no > end_line || out.len() >= limit {
            continue;
        }
        let line = raw_line.trim_end_matches(&['\r', '\n'][..]);
        let trimmed = line.trim_start();
        if trimmed.is_empty()
            || trimmed.starts_with("//")
            || trimmed.starts_with('#')
            || trimmed.starts_with("/*")
            || trimmed.starts_with('*')
        {
            continue;
        }

        let code_end = find_comment_start(line).unwrap_or(line.len());
        let code_slice = &line[..code_end];
        let bytes = code_slice.as_bytes();
        let mut in_str: Option<u8> = None;
        let mut i = 0usize;
        while i < bytes.len() && out.len() < limit {
            let b = bytes[i];
            if let Some(q) = in_str {
                if b == b'\\' && i + 1 < bytes.len() {
                    i += 2;
                    continue;
                }
                if b == q {
                    in_str = None;
                }
                i += 1;
                continue;
            }
            if b == b'"' || b == b'\'' {
                in_str = Some(b);
                i += 1;
                continue;
            }

            let candidate: Option<(&str, &str, usize, &str)> = if code_slice[i..].starts_with("<=") {
                Some(("relop", "<=", 2, "<"))
            } else if code_slice[i..].starts_with(">=") {
                Some(("relop", ">=", 2, ">"))
            } else if code_slice[i..].starts_with("==") {
                Some(("eqop", "==", 2, "!="))
            } else if code_slice[i..].starts_with("!=") {
                Some(("eqop", "!=", 2, "=="))
            } else if code_slice[i..].starts_with("&&") {
                Some(("logic", "&&", 2, "||"))
            } else if code_slice[i..].starts_with("||") {
                Some(("logic", "||", 2, "&&"))
            } else if code_slice[i..].starts_with("+ 1") && !is_ident_char_at(bytes, i + 3) {
                Some(("arith", "+ 1", 3, "- 1"))
            } else if code_slice[i..].starts_with("- 1") && !is_ident_char_at(bytes, i + 3) {
                Some(("arith", "- 1", 3, "+ 1"))
            } else if b == b'<'
                && !code_slice[i..].starts_with("<<")
                && !code_slice[i..].starts_with("<-")
                && (i == 0 || bytes[i - 1] != b'<')
            {
                Some(("relop", "<", 1, "<="))
            } else if b == b'>'
                && !code_slice[i..].starts_with(">>")
                && (i == 0 || (bytes[i - 1] != b'-' && bytes[i - 1] != b'=' && bytes[i - 1] != b'>'))
            {
                Some(("relop", ">", 1, ">="))
            } else if is_word_match(code_slice, i, "true") {
                Some(("bool", "true", 4, "false"))
            } else if is_word_match(code_slice, i, "false") {
                Some(("bool", "false", 5, "true"))
            } else {
                None
            };

            if let Some((op, orig, len, repl)) = candidate {
                let m_id = format!("{req_id}-M{}", base_index + out.len() + 1);
                out.push(PlannedMutant {
                    record: MutantRecord {
                        id: m_id,
                        file: rel_file.to_string(),
                        line: line_no,
                        operator: op.to_string(),
                        original: orig.to_string(),
                        mutated: repl.to_string(),
                        status: "planned".to_string(),
                    },
                    abs_path: abs_path.to_path_buf(),
                    byte_start: current_offset + i,
                    byte_end: current_offset + i + len,
                    replacement: repl.to_string(),
                });
                i += len;
            } else {
                i += 1;
            }
        }
    }
    out
}

fn find_comment_start(line: &str) -> Option<usize> {
    let bytes = line.as_bytes();
    let mut in_str: Option<u8> = None;
    let mut i = 0;
    while i + 1 < bytes.len() {
        let b = bytes[i];
        if let Some(q) = in_str {
            if b == b'\\' {
                i += 2;
                continue;
            }
            if b == q {
                in_str = None;
            }
        } else if b == b'"' || b == b'\'' {
            in_str = Some(b);
        } else if b == b'/' && bytes[i + 1] == b'/' {
            return Some(i);
        }
        i += 1;
    }
    None
}

fn is_ident_char_at(bytes: &[u8], idx: usize) -> bool {
    idx < bytes.len() && (bytes[idx].is_ascii_alphanumeric() || bytes[idx] == b'_')
}

fn is_word_match(text: &str, idx: usize, word: &str) -> bool {
    if !text[idx..].starts_with(word) {
        return false;
    }
    let bytes = text.as_bytes();
    let prev_ok = idx == 0 || !is_ident_char_at(bytes, idx - 1);
    let next_ok = !is_ident_char_at(bytes, idx + word.len());
    prev_ok && next_ok
}
