use reqforge_core::{ClosureTier, ErrorBag, ErrorCategory, TypedError};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum ConfigError {
    #[error("configuration file not found: {0}")]
    NotFound(PathBuf),
    #[error("failed to read configuration file {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("invalid TOML configuration in {path}: {source}")]
    Toml {
        path: PathBuf,
        #[source]
        source: toml::de::Error,
    },
    #[error("invalid JSON configuration in {path}: {source}")]
    Json {
        path: PathBuf,
        #[source]
        source: serde_json::Error,
    },
    #[error("unsupported schema_version {0}; expected 1")]
    UnsupportedSchemaVersion(u32),
    #[error("invalid configuration value: {0}")]
    Validation(String),
    #[error("{}", format_validation_batch(.0))]
    ValidationBatch(Vec<TypedError>),
}

fn format_validation_batch(errors: &[TypedError]) -> String {
    let mut out = format!("{} configuration validation error(s):", errors.len());
    for err in errors {
        out.push_str(&format!("\n  - {err}"));
    }
    out
}

impl ConfigError {
    /// Convert any `ConfigError` into structured `TypedError` items without losing multi-error batches.
    // @req[impl RF-RAIL-001@v1]
    pub fn to_typed_errors(&self) -> Vec<TypedError> {
        match self {
            Self::NotFound(p) => vec![TypedError::error(
                "REQ_CONF_NOT_FOUND",
                ErrorCategory::Config,
                format!("configuration file not found: {}", p.display()),
            )
            .with_remediation("run `reqforge init` or pass `--config <path>`")],
            Self::Io { path, source } => vec![TypedError::error(
                "REQ_CONF_IO",
                ErrorCategory::Io,
                format!("failed to read configuration file {}: {source}", path.display()),
            )],
            Self::Toml { path, source } => vec![TypedError::error(
                "REQ_CONF_TOML",
                ErrorCategory::Config,
                format!("invalid TOML configuration in {}: {source}", path.display()),
            )],
            Self::Json { path, source } => vec![TypedError::error(
                "REQ_CONF_JSON",
                ErrorCategory::Config,
                format!("invalid JSON configuration in {}: {source}", path.display()),
            )],
            Self::UnsupportedSchemaVersion(v) => vec![TypedError::error(
                "REQ_CONF_SCHEMA_VERSION",
                ErrorCategory::Config,
                format!("unsupported schema_version {v}; expected 1"),
            )
            .with_remediation("set `schema_version = 1` in reqforge.toml")],
            Self::Validation(msg) => vec![TypedError::error(
                "REQ_CONF_VALIDATION",
                ErrorCategory::Config,
                msg.clone(),
            )],
            Self::ValidationBatch(errs) => errs.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReqForgeConfig {
    pub schema_version: u32,
    #[serde(default)]
    pub project: ProjectConfig,
    #[serde(default)]
    pub specs: SpecsConfig,
    #[serde(default)]
    pub sources: SourcesConfig,
    #[serde(default)]
    pub evidence: EvidenceConfig,
    #[serde(default)]
    pub policy: PolicyConfig,
    #[serde(default)]
    pub cache: CacheConfig,
    #[serde(default)]
    pub collect: CollectConfig,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectConfig {
    #[serde(default = "default_project_name")]
    pub name: String,
    #[serde(default = "default_project_version")]
    pub version: String,
    /// Optional web repository prefix (e.g. `https://github.com/org/repo/blob/main`) for HTML source hot-links.
    #[serde(default)]
    pub repo_url: Option<String>,
}

impl Default for ProjectConfig {
    fn default() -> Self {
        Self {
            name: default_project_name(),
            version: default_project_version(),
            repo_url: None,
        }
    }
}

fn default_project_name() -> String {
    "local".to_string()
}

fn default_project_version() -> String {
    "0.1.0".to_string()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SpecsConfig {
    #[serde(default = "default_spec_paths")]
    pub paths: Vec<String>,
    #[serde(default = "default_lock_file")]
    pub lock_file: String,
}

impl Default for SpecsConfig {
    fn default() -> Self {
        Self {
            paths: default_spec_paths(),
            lock_file: default_lock_file(),
        }
    }
}

fn default_spec_paths() -> Vec<String> {
    vec![
        "requirements/**/*.md".to_string(),
        "requirements/**/*.sdoc".to_string(),
        "requirements/**/*.rst".to_string(),
    ]
}

fn default_lock_file() -> String {
    ".reqforge/spec.lock".to_string()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourcesConfig {
    #[serde(default = "default_source_paths")]
    pub paths: Vec<String>,
    #[serde(default = "default_exclude_paths")]
    pub exclude: Vec<String>,
    /// Optional non-invasive external symbol links manifest (for unmodified third-party/vendor code).
    #[serde(default)]
    pub external_links: Option<String>,
}

impl Default for SourcesConfig {
    fn default() -> Self {
        Self {
            paths: default_source_paths(),
            exclude: default_exclude_paths(),
            external_links: None,
        }
    }
}

fn default_source_paths() -> Vec<String> {
    vec![
        "src/**/*.rs".to_string(),
        "src/**/*.py".to_string(),
        "src/**/*.c".to_string(),
        "src/**/*.cpp".to_string(),
        "src/**/*.hpp".to_string(),
        "src/**/*.sv".to_string(),
        "src/**/*.v".to_string(),
        "src/**/*.cs".to_string(),
        "tests/**/*".to_string(),
    ]
}

fn default_exclude_paths() -> Vec<String> {
    vec![
        "target/**".to_string(),
        ".git/**".to_string(),
        ".reqforge/**".to_string(),
        "node_modules/**".to_string(),
        "__pycache__/**".to_string(),
    ]
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EvidenceConfig {
    #[serde(default)]
    pub junit: Vec<String>,
    #[serde(default)]
    pub trx: Vec<String>,
    #[serde(default)]
    pub lcov: Vec<String>,
    #[serde(default)]
    pub cobertura: Vec<String>,
    /// Optional per-test LCOV files (test name from `TN:` record or filename stem) for SIL/ASIL/DAL per-test witnessing.
    #[serde(default)]
    pub per_test_lcov: Vec<String>,
    /// Optional per-test Cobertura XML files (test name from filename stem) for SIL/ASIL/DAL per-test witnessing.
    #[serde(default)]
    pub per_test_cobertura: Vec<String>,
    /// Optional bare-metal `defmt-test` / `probe-rs` / RTT / UART Hardware-in-the-Loop log files.
    #[serde(default)]
    pub defmt: Vec<String>,
    #[serde(default)]
    pub sby: Vec<String>,
    #[serde(default)]
    pub kani: Vec<String>,
    #[serde(default)]
    pub waivers: Option<String>,
    #[serde(default)]
    pub previous_bundle: Option<String>,
}

/// Declarative TRLC-inspired governance rule evaluated against matching requirements.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PolicyRule {
    pub when_tag: String,
    #[serde(default)]
    pub min_tier: Option<String>,
    #[serde(default)]
    pub require_parent: bool,
    /// Require per-test coverage attribution (`CoverageScope::PerTest`) for `T3_WITNESSED`.
    #[serde(default)]
    pub require_per_test_coverage: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PolicyConfig {
    #[serde(default = "default_min_tier_str")]
    pub default_min_tier: String,
    #[serde(default = "default_true")]
    pub require_spec_lock: bool,
    #[serde(default = "default_true")]
    pub require_non_empty_assertions: bool,
    #[serde(default = "default_min_coverage")]
    pub min_impl_line_coverage: f64,
    /// When true, `T3_WITNESSED` requires `CoverageScope::PerTest` attribution from linked passing tests.
    #[serde(default)]
    pub require_per_test_coverage: bool,
    #[serde(default)]
    pub custom_assertion_patterns: Vec<String>,
    #[serde(default)]
    pub rules: Vec<PolicyRule>,
}

impl Default for PolicyConfig {
    fn default() -> Self {
        Self {
            default_min_tier: default_min_tier_str(),
            require_spec_lock: true,
            require_non_empty_assertions: true,
            min_impl_line_coverage: default_min_coverage(),
            require_per_test_coverage: false,
            custom_assertion_patterns: Vec::new(),
            rules: Vec::new(),
        }
    }
}

fn default_min_tier_str() -> String {
    "T1".to_string()
}

fn default_true() -> bool {
    true
}

fn default_min_coverage() -> f64 {
    0.01
}

impl PolicyConfig {
    pub fn parsed_default_min_tier(&self) -> Result<ClosureTier, ConfigError> {
        ClosureTier::parse_short(&self.default_min_tier).ok_or_else(|| {
            ConfigError::Validation(format!(
                "invalid default_min_tier '{}'; expected T0, T1, T2, T3, or T4",
                self.default_min_tier
            ))
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CacheConfig {
    #[serde(default = "default_cache_path")]
    pub path: String,
    #[serde(default = "default_history_path")]
    pub history_file: String,
}

impl Default for CacheConfig {
    fn default() -> Self {
        Self {
            path: default_cache_path(),
            history_file: default_history_path(),
        }
    }
}

fn default_cache_path() -> String {
    ".reqforge/cache.db".to_string()
}

fn default_history_path() -> String {
    ".reqforge/history.jsonl".to_string()
}

pub const VALID_PEDIGREES: &[&str] = &[
    "unit-mock",
    "integration-real",
    "fuzz-corpus",
    "mutation-killed",
    "hil-target",
    "formal-smt",
    "qualification",
    "coverage",
    "human-inspection",
    "generic",
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CollectConfig {
    #[serde(default = "default_collect_manifest")]
    pub manifest: String,
    #[serde(default = "default_collect_output_dir")]
    pub output_dir: String,
    #[serde(default)]
    pub collectors: Vec<CollectorStep>,
}

impl Default for CollectConfig {
    fn default() -> Self {
        Self {
            manifest: default_collect_manifest(),
            output_dir: default_collect_output_dir(),
            collectors: Vec::new(),
        }
    }
}

fn default_collect_manifest() -> String {
    ".reqforge/evidence-manifest.json".to_string()
}

fn default_collect_output_dir() -> String {
    ".reqforge/collected".to_string()
}

fn default_collector_pedigree() -> String {
    "integration-real".to_string()
}

fn default_collector_format() -> String {
    "generic".to_string()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CollectorStep {
    pub name: String,
    #[serde(default)]
    pub command: Option<String>,
    #[serde(default)]
    pub cwd: Option<String>,
    #[serde(default = "default_collector_pedigree")]
    pub pedigree: String,
    #[serde(default = "default_collector_format")]
    pub format: String,
    #[serde(default)]
    pub outputs: Vec<String>,
    #[serde(default)]
    pub capture_stdout: Option<String>,
    #[serde(default)]
    pub requirement_ids: Vec<String>,
    #[serde(default)]
    pub env_meta: BTreeMap<String, String>,
    #[serde(default)]
    pub allow_failure: bool,
}

#[derive(Debug, Clone)]
pub struct ResolvedConfig {
    pub config: ReqForgeConfig,
    pub config_path: PathBuf,
    /// Directory containing the configuration file; all relative paths resolve from here.
    pub root_dir: PathBuf,
}

impl ResolvedConfig {
    /// Resolve `--config` if supplied, otherwise `./reqforge.toml` (or `./reqforge.json`) in `cwd`
    /// without searching ancestor directories and without environment-variable overrides.
    // @req[impl RF-CONF-001@v1]
    pub fn load(explicit: Option<&Path>, cwd: &Path) -> Result<Self, ConfigError> {
        let config_path = match explicit {
            Some(path) => {
                if path.is_absolute() {
                    path.to_path_buf()
                } else {
                    cwd.join(path)
                }
            }
            None => {
                let toml_path = cwd.join("reqforge.toml");
                if toml_path.exists() {
                    toml_path
                } else {
                    let json_path = cwd.join("reqforge.json");
                    if json_path.exists() {
                        json_path
                    } else {
                        return Err(ConfigError::NotFound(toml_path));
                    }
                }
            }
        };

        if !config_path.exists() {
            return Err(ConfigError::NotFound(config_path));
        }

        let raw = std::fs::read_to_string(&config_path).map_err(|source| ConfigError::Io {
            path: config_path.clone(),
            source,
        })?;

        let is_json = config_path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("json"));

        let config: ReqForgeConfig = if is_json {
            serde_json::from_str(&raw).map_err(|source| ConfigError::Json {
                path: config_path.clone(),
                source,
            })?
        } else {
            toml::from_str(&raw).map_err(|source| ConfigError::Toml {
                path: config_path.clone(),
                source,
            })?
        };

        validate_config(&config)?;

        let canonical_file = config_path
            .canonicalize()
            .unwrap_or_else(|_| config_path.clone());
        let root_dir = canonical_file
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| cwd.to_path_buf());

        Ok(Self {
            config,
            config_path: canonical_file,
            root_dir,
        })
    }

    pub fn resolve_path(&self, rel: &str) -> PathBuf {
        let p = Path::new(rel);
        if p.is_absolute() {
            p.to_path_buf()
        } else {
            self.root_dir.join(p)
        }
    }
}

/// Collect ALL configuration validation errors without stopping on the first invalid field.
// @req[impl RF-CONF-001@v1]
// @req[impl RF-RAIL-001@v1]
pub fn validate_config_all(config: &ReqForgeConfig) -> Vec<TypedError> {
    let mut bag = ErrorBag::new();

    if config.schema_version != 1 {
        bag.push(
            TypedError::error(
                "REQ_CONF_SCHEMA_VERSION",
                ErrorCategory::Config,
                format!("unsupported schema_version {}; expected 1", config.schema_version),
            )
            .with_remediation("set `schema_version = 1` in reqforge.toml"),
        );
    }

    if ClosureTier::parse_short(&config.policy.default_min_tier).is_none() {
        bag.push(
            TypedError::error(
                "REQ_CONF_MIN_TIER",
                ErrorCategory::Config,
                format!(
                    "invalid policy.default_min_tier '{}'; expected T0, T1, T2, T3, or T4",
                    config.policy.default_min_tier
                ),
            )
            .with_remediation("use one of T0, T1, T2, T3, or T4"),
        );
    }

    if !(0.0..=1.0).contains(&config.policy.min_impl_line_coverage) {
        bag.push(
            TypedError::error(
                "REQ_CONF_COVERAGE_RANGE",
                ErrorCategory::Config,
                format!(
                    "policy.min_impl_line_coverage ({}) must be within 0.0..=1.0",
                    config.policy.min_impl_line_coverage
                ),
            )
            .with_remediation("set min_impl_line_coverage between 0.0 and 1.0"),
        );
    }

    if config.specs.paths.is_empty() {
        bag.push(
            TypedError::error(
                "REQ_CONF_SPECS_EMPTY",
                ErrorCategory::Config,
                "specs.paths must contain at least one glob pattern",
            )
            .with_remediation("add at least one spec glob such as `requirements/**/*.md`"),
        );
    }

    for (idx, rule) in config.policy.rules.iter().enumerate() {
        if rule.when_tag.trim().is_empty() {
            bag.push(TypedError::error(
                "REQ_CONF_RULE_TAG",
                ErrorCategory::Config,
                format!("policy.rules[{idx}].when_tag must not be empty"),
            ));
        }
        if let Some(t) = &rule.min_tier
            && ClosureTier::parse_short(t).is_none()
        {
            bag.push(TypedError::error(
                "REQ_CONF_RULE_TIER",
                ErrorCategory::Config,
                format!(
                    "policy.rules[{idx}].min_tier '{t}' is invalid; expected T0, T1, T2, T3, or T4"
                ),
            ));
        }
    }

    if let Some(url) = &config.project.repo_url
        && !url.starts_with("http://")
        && !url.starts_with("https://")
    {
        bag.push(
            TypedError::error(
                "REQ_CONF_REPO_URL",
                ErrorCategory::Config,
                format!("project.repo_url '{url}' must start with http:// or https://"),
            )
            .with_remediation("provide an https:// repository blob prefix"),
        );
    }

    let mut seen_collectors = std::collections::BTreeSet::new();
    for (idx, step) in config.collect.collectors.iter().enumerate() {
        let trimmed = step.name.trim();
        if trimmed.is_empty() {
            bag.push(TypedError::error(
                "REQ_CONF_COLLECTOR_NAME",
                ErrorCategory::Config,
                format!("collect.collectors[{idx}].name must not be empty"),
            ));
        } else if !seen_collectors.insert(trimmed.to_string()) {
            bag.push(TypedError::error(
                "REQ_CONF_COLLECTOR_DUP",
                ErrorCategory::Config,
                format!("duplicate collector name '{trimmed}' in collect.collectors"),
            ));
        }
        if !VALID_PEDIGREES.contains(&step.pedigree.as_str()) {
            bag.push(
                TypedError::error(
                    "REQ_CONF_COLLECTOR_PEDIGREE",
                    ErrorCategory::Config,
                    format!(
                        "collect.collectors[{idx}].pedigree '{}' is invalid",
                        step.pedigree
                    ),
                )
                .with_remediation(format!("use one of: {}", VALID_PEDIGREES.join(", "))),
            );
        }
        if step.outputs.is_empty() && step.capture_stdout.as_deref().is_none_or(|s| s.trim().is_empty()) {
            bag.push(TypedError::error(
                "REQ_CONF_COLLECTOR_OUTPUTS",
                ErrorCategory::Config,
                format!(
                    "collect.collectors[{idx}] ('{trimmed}') must declare at least one entry in `outputs` or `capture_stdout`"
                ),
            ));
        }
    }

    bag.into_vec()
}

// @req[impl RF-CONF-001@v1]
// @req[impl RF-RAIL-001@v1]
pub fn validate_config(config: &ReqForgeConfig) -> Result<(), ConfigError> {
    let errors = validate_config_all(config);
    if errors.is_empty() {
        return Ok(());
    }
    if errors.len() == 1 && errors[0].code == "REQ_CONF_SCHEMA_VERSION" {
        return Err(ConfigError::UnsupportedSchemaVersion(config.schema_version));
    }
    Err(ConfigError::ValidationBatch(errors))
}

#[cfg(test)]
mod tests {
    use super::*;

    // @req[verify RF-CONF-001@v1]
    #[test]
    fn rejects_unknown_keys_and_wrong_schema() {
        let dir = std::env::temp_dir().join(format!(
            "reqforge_conf_test_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("child")).unwrap();

        // Ancestor config must NOT be discovered when loading from child/
        std::fs::write(dir.join("reqforge.toml"), "schema_version = 1\n").unwrap();
        let err = ResolvedConfig::load(None, &dir.join("child")).unwrap_err();
        assert!(matches!(err, ConfigError::NotFound(_)));

        // Unknown key must fail
        let bad_key = dir.join("bad_key.toml");
        std::fs::write(&bad_key, "schema_version = 1\nunknown_field = true\n").unwrap();
        let err = ResolvedConfig::load(Some(&bad_key), &dir).unwrap_err();
        assert!(matches!(err, ConfigError::Toml { .. }));

        // Wrong schema version must fail
        let bad_ver = dir.join("bad_ver.toml");
        std::fs::write(&bad_ver, "schema_version = 2\n").unwrap();
        let err = ResolvedConfig::load(Some(&bad_ver), &dir).unwrap_err();
        assert!(matches!(err, ConfigError::UnsupportedSchemaVersion(2)));

        // Valid config loads cleanly
        let resolved = ResolvedConfig::load(None, &dir).unwrap();
        assert_eq!(resolved.config.schema_version, 1);

        let _ = std::fs::remove_dir_all(&dir);
    }

    // @req[verify RF-RAIL-001@v1]
    #[test]
    fn accumulates_all_config_validation_errors_without_stopping() {
        let dir = std::env::temp_dir().join(format!(
            "reqforge_conf_multi_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let multi_bad = dir.join("multi_bad.toml");
        std::fs::write(
            &multi_bad,
            r#"schema_version = 9
[project]
repo_url = "ftp://invalid.example/repo"
[specs]
paths = []
[policy]
default_min_tier = "T99"
min_impl_line_coverage = 2.5
[[policy.rules]]
when_tag = ""
min_tier = "BAD"
"#,
        )
        .unwrap();

        let err = ResolvedConfig::load(Some(&multi_bad), &dir).unwrap_err();
        let typed = err.to_typed_errors();
        let codes: Vec<&str> = typed.iter().map(|e| e.code.as_str()).collect();
        assert_eq!(typed.len(), 7, "expected all 7 config errors, got: {codes:?}");
        assert!(codes.contains(&"REQ_CONF_SCHEMA_VERSION"));
        assert!(codes.contains(&"REQ_CONF_MIN_TIER"));
        assert!(codes.contains(&"REQ_CONF_COVERAGE_RANGE"));
        assert!(codes.contains(&"REQ_CONF_SPECS_EMPTY"));
        assert!(codes.contains(&"REQ_CONF_RULE_TAG"));
        assert!(codes.contains(&"REQ_CONF_RULE_TIER"));
        assert!(codes.contains(&"REQ_CONF_REPO_URL"));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
