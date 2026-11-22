use crate::{EngineError, discover_files};
use regex::Regex;
use reqforge_config::ResolvedConfig;
use reqforge_core::SpecLockFile;
use reqforge_specs::parse_spec_file;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BumpedRequirement {
    pub id: String,
    pub file: String,
    pub old_version: String,
    pub new_version: String,
}

/// Inspect specs against `.reqforge/spec.lock`; for every requirement whose normative statement or
/// acceptance criteria changed without a version bump, increment `vN` -> `v(N+1)` in-place
/// (unless `dry_run` is true).
// @req[impl RF-BUMP-001@v1]
pub fn bump_modified_specs(
    resolved: &ResolvedConfig,
    dry_run: bool,
) -> Result<Vec<BumpedRequirement>, EngineError> {
    let lock_path = resolved.resolve_path(&resolved.config.specs.lock_file);
    if !lock_path.exists() {
        return Ok(Vec::new());
    }
    let lock_bytes = std::fs::read(&lock_path).map_err(|source| EngineError::Io {
        path: lock_path.clone(),
        source,
    })?;
    let lock: SpecLockFile = serde_json::from_slice(&lock_bytes)?;

    let spec_files = discover_files(
        &resolved.root_dir,
        &resolved.config.specs.paths,
        &resolved.config.sources.exclude,
    )?;

    let mut bumped = Vec::new();

    for f in spec_files {
        let original = std::fs::read_to_string(&f.abs_path).map_err(|source| EngineError::Io {
            path: f.abs_path.clone(),
            source,
        })?;
        let parsed = parse_spec_file(&f.rel_path, &original);
        let mut to_bump: BTreeMap<String, (String, String)> = BTreeMap::new();

        for req in parsed.requirements {
            let Some(locked) = lock.requirements.get(&req.id) else {
                continue;
            };
            let text_changed = locked.statement_sha256 != req.statement_sha256
                || locked.acceptance_sha256 != req.acceptance_sha256;
            if text_changed && locked.version == req.version {
                let next_ver = increment_version(&req.version);
                to_bump.insert(req.id.clone(), (req.version.clone(), next_ver.clone()));
                bumped.push(BumpedRequirement {
                    id: req.id,
                    file: f.rel_path.clone(),
                    old_version: req.version,
                    new_version: next_ver,
                });
            }
        }

        if to_bump.is_empty() || dry_run {
            continue;
        }

        let mut updated = original.clone();
        for (id, (old_v, new_v)) in &to_bump {
            // Markdown r[ID@vN] or r[ID]
            let md_pat = format!(
                r"r\[{}(?:@{})?\]",
                regex::escape(id),
                regex::escape(old_v)
            );
            if let Ok(re) = Regex::new(&md_pat) {
                updated = re
                    .replace_all(&updated, format!("r[{id}@{new_v}]"))
                    .into_owned();
            }
            // reST :version: N (only if preceded by :id: ID within nearby lines)
            let old_num = old_v.trim_start_matches('v');
            let new_num = new_v.trim_start_matches('v');
            let rst_pat = format!(
                r"(?m)(:id:\s*{}\r?\n(?:\s*:[^\n]+\r?\n)*?\s*:version:\s*){}\b",
                regex::escape(id),
                regex::escape(old_num)
            );
            if let Ok(re) = Regex::new(&rst_pat) {
                updated = re
                    .replace_all(&updated, format!("${{1}}{new_num}"))
                    .into_owned();
            }
        }

        if updated != original {
            std::fs::write(&f.abs_path, updated).map_err(|source| EngineError::Io {
                path: f.abs_path.clone(),
                source,
            })?;
        }
    }

    Ok(bumped)
}

fn increment_version(ver: &str) -> String {
    let digits = ver.trim_start_matches('v');
    let num: u32 = digits.parse().unwrap_or(1);
    format!("v{}", num + 1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lock_specs;
    use tempfile::TempDir;

    // @req[verify RF-BUMP-001@v1]
    #[test]
    fn bumps_modified_markdown_requirement_version() {
        let tmp = TempDir::new().unwrap();
        let root = tmp.path();
        std::fs::create_dir_all(root.join("requirements")).unwrap();
        std::fs::write(
            root.join("reqforge.toml"),
            "schema_version = 1\n[specs]\npaths = [\"requirements/*.md\"]\n",
        )
        .unwrap();
        std::fs::write(
            root.join("requirements/spec.md"),
            "### r[BUMP-1@v1] Original\nOriginal text.\n",
        )
        .unwrap();

        let resolved = ResolvedConfig::load(None, root).unwrap();
        lock_specs(&resolved).unwrap();

        std::fs::write(
            root.join("requirements/spec.md"),
            "### r[BUMP-1@v1] Original\nUpdated stricter text.\n",
        )
        .unwrap();

        let bumped = bump_modified_specs(&resolved, false).unwrap();
        assert_eq!(bumped.len(), 1);
        assert_eq!(bumped[0].old_version, "v1");
        assert_eq!(bumped[0].new_version, "v2");

        let after = std::fs::read_to_string(root.join("requirements/spec.md")).unwrap();
        assert!(after.contains("r[BUMP-1@v2]"));
    }
}
