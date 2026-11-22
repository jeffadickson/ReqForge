use crate::{Diagnostic, Severity, SourceLocation};
use serde::{Deserialize, Serialize};
use std::fmt;

/// Strongly-typed error domain classification so humans, CI, LSP, and AI agents can
/// route and summarize failures without regex-parsing error strings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCategory {
    Config,
    Spec,
    Source,
    Evidence,
    #[default]
    Policy,
    Security,
    Cache,
    Io,
    Export,
    Internal,
}

impl ErrorCategory {
    pub fn infer_from_code(code: &str) -> Self {
        let upper = code.to_ascii_uppercase();
        if upper.contains("CONF") || upper.contains("GLOB") || upper.contains("SCHEMA") {
            Self::Config
        } else if upper.contains("SPEC") || upper.contains("DUPLICATE") || upper.contains("SDOC") || upper.contains("RST") {
            Self::Spec
        } else if upper.contains("EXTERNAL") || upper.contains("UNKNOWN_ID") || upper.contains("SOURCE") || upper.contains("AST") {
            Self::Source
        } else if upper.contains("EVID") || upper.contains("WAIVER") || upper.contains("BUNDLE") {
            Self::Evidence
        } else if upper.contains("SYMLINK") || upper.contains("TOCTOU") || upper.contains("TAMPER") || upper.contains("SEAL") {
            Self::Security
        } else if upper.contains("CACHE") {
            Self::Cache
        } else if upper.contains("IO") {
            Self::Io
        } else if upper.contains("EXPORT") {
            Self::Export
        } else if upper.contains("INTERNAL") || upper.contains("PANIC") {
            Self::Internal
        } else {
            Self::Policy
        }
    }
}

impl fmt::Display for ErrorCategory {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let s = match self {
            Self::Config => "config",
            Self::Spec => "spec",
            Self::Source => "source",
            Self::Evidence => "evidence",
            Self::Policy => "policy",
            Self::Security => "security",
            Self::Cache => "cache",
            Self::Io => "io",
            Self::Export => "export",
            Self::Internal => "internal",
        };
        f.write_str(s)
    }
}

/// First-class typed error value used across ReqForge's Railway-Oriented pipelines.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TypedError {
    pub code: String,
    pub category: ErrorCategory,
    pub severity: Severity,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub location: Option<SourceLocation>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub req_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remediation: Option<String>,
}

impl TypedError {
    // @req[impl RF-RAIL-001@v1]
    pub fn error(
        code: impl Into<String>,
        category: ErrorCategory,
        message: impl Into<String>,
    ) -> Self {
        Self {
            code: code.into(),
            category,
            severity: Severity::Error,
            message: message.into(),
            location: None,
            req_id: None,
            remediation: None,
        }
    }

    pub fn warning(
        code: impl Into<String>,
        category: ErrorCategory,
        message: impl Into<String>,
    ) -> Self {
        Self {
            code: code.into(),
            category,
            severity: Severity::Warning,
            message: message.into(),
            location: None,
            req_id: None,
            remediation: None,
        }
    }

    pub fn with_location(mut self, loc: SourceLocation) -> Self {
        self.location = Some(loc);
        self
    }

    pub fn with_req_id(mut self, req_id: impl Into<String>) -> Self {
        self.req_id = Some(req_id.into());
        self
    }

    pub fn with_remediation(mut self, hint: impl Into<String>) -> Self {
        self.remediation = Some(hint.into());
        self
    }
}

impl fmt::Display for TypedError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let sev = match self.severity {
            Severity::Error => "ERROR",
            Severity::Warning => "WARN",
        };
        let loc = self
            .location
            .as_ref()
            .map(|l| format!(" ({}:{})", l.file, l.line))
            .unwrap_or_default();
        write!(f, "[{sev}/{}:{}]{loc}: {}", self.category, self.code, self.message)?;
        if let Some(rem) = &self.remediation {
            write!(f, " [hint: {rem}]")?;
        }
        Ok(())
    }
}

impl From<TypedError> for Diagnostic {
    fn from(e: TypedError) -> Self {
        Self {
            code: e.code,
            category: e.category,
            severity: e.severity,
            message: e.message,
            location: e.location,
            req_id: e.req_id,
            remediation: e.remediation,
        }
    }
}

impl From<Diagnostic> for TypedError {
    fn from(d: Diagnostic) -> Self {
        Self {
            code: d.code,
            category: d.category,
            severity: d.severity,
            message: d.message,
            location: d.location,
            req_id: d.req_id,
            remediation: d.remediation,
        }
    }
}

/// Deterministic ordering for accumulated typed errors (by severity desc, category, file, line, code).
pub fn sort_typed_errors(errors: &mut [TypedError]) {
    errors.sort_by(|a, b| {
        let a_file = a.location.as_ref().map(|l| l.file.as_str()).unwrap_or("");
        let b_file = b.location.as_ref().map(|l| l.file.as_str()).unwrap_or("");
        let a_line = a.location.as_ref().map(|l| l.line).unwrap_or(0);
        let b_line = b.location.as_ref().map(|l| l.line).unwrap_or(0);
        b.severity
            .cmp(&a.severity)
            .then_with(|| a.category.cmp(&b.category))
            .then_with(|| a_file.cmp(b_file))
            .then_with(|| a_line.cmp(&b_line))
            .then_with(|| a.code.cmp(&b.code))
            .then_with(|| a.message.cmp(&b.message))
    });
}

/// Railway-Oriented Programming (ROP) accumulating outcome.
///
/// Unlike standard `Result<T, E>` (which short-circuits on the very first error), `Railway<T>`
/// supports BOTH:
/// - **Green track with partial issues**: keeps `Some(T)` alongside accumulated errors/warnings so
///   downstream stages continue executing and collect every remaining error in the workspace.
/// - **Applicative combination (`combine`)**: runs independent tracks and merges ALL errors from
///   both tracks before reporting them together at the end.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Railway<T> {
    pub value: Option<T>,
    pub errors: Vec<TypedError>,
}

impl<T> Railway<T> {
    pub fn ok(value: T) -> Self {
        Self {
            value: Some(value),
            errors: Vec::new(),
        }
    }

    pub fn with_issues(value: T, errors: Vec<TypedError>) -> Self {
        Self {
            value: Some(value),
            errors,
        }
    }

    pub fn fail(error: TypedError) -> Self {
        Self {
            value: None,
            errors: vec![error],
        }
    }

    pub fn fail_many(errors: Vec<TypedError>) -> Self {
        Self {
            value: None,
            errors,
        }
    }

    pub fn has_errors(&self) -> bool {
        self.errors.iter().any(|e| e.severity == Severity::Error)
    }

    pub fn error_count(&self) -> usize {
        self.errors
            .iter()
            .filter(|e| e.severity == Severity::Error)
            .count()
    }

    pub fn warning_count(&self) -> usize {
        self.errors
            .iter()
            .filter(|e| e.severity == Severity::Warning)
            .count()
    }

    pub fn map<U>(self, f: impl FnOnce(T) -> U) -> Railway<U> {
        Railway {
            value: self.value.map(f),
            errors: self.errors,
        }
    }

    /// Railway bind that runs the next stage whenever a value is available, merging ALL
    /// accumulated errors/warnings from both stages rather than discarding earlier diagnostics.
    // @req[impl RF-RAIL-001@v1]
    pub fn and_then_accumulate<U>(self, f: impl FnOnce(T) -> Railway<U>) -> Railway<U> {
        let mut all_errors = self.errors;
        match self.value {
            Some(v) => {
                let next = f(v);
                all_errors.extend(next.errors);
                Railway {
                    value: next.value,
                    errors: all_errors,
                }
            }
            None => Railway {
                value: None,
                errors: all_errors,
            },
        }
    }

    /// Applicative combination: merges errors from BOTH `self` and `other` without short-circuiting.
    pub fn combine<U, V>(self, other: Railway<U>, f: impl FnOnce(T, U) -> V) -> Railway<V> {
        let mut all_errors = self.errors;
        all_errors.extend(other.errors);
        let value = match (self.value, other.value) {
            (Some(a), Some(b)) => Some(f(a, b)),
            _ => None,
        };
        Railway {
            value,
            errors: all_errors,
        }
    }

    pub fn into_sorted(mut self) -> Self {
        sort_typed_errors(&mut self.errors);
        self
    }

    /// Convert to a standard `Result`, succeeding only if a value is present and there are 0 errors.
    pub fn into_result(mut self) -> Result<(T, Vec<TypedError>), Vec<TypedError>> {
        sort_typed_errors(&mut self.errors);
        if self.has_errors() {
            return Err(self.errors);
        }
        match self.value {
            Some(v) => Ok((v, self.errors)),
            None => Err(self.errors),
        }
    }
}

/// Imperative accumulator bag for loops and multi-file sweeps that converts cleanly into `Railway<T>`.
#[derive(Debug, Clone, Default)]
pub struct ErrorBag {
    errors: Vec<TypedError>,
}

impl ErrorBag {
    pub fn new() -> Self {
        Self::default()
    }

    // @req[impl RF-RAIL-001@v1]
    pub fn push(&mut self, err: TypedError) {
        self.errors.push(err);
    }

    pub fn push_error(
        &mut self,
        code: impl Into<String>,
        category: ErrorCategory,
        message: impl Into<String>,
    ) {
        self.errors.push(TypedError::error(code, category, message));
    }

    pub fn push_warning(
        &mut self,
        code: impl Into<String>,
        category: ErrorCategory,
        message: impl Into<String>,
    ) {
        self.errors
            .push(TypedError::warning(code, category, message));
    }

    pub fn extend(&mut self, items: impl IntoIterator<Item = TypedError>) {
        self.errors.extend(items);
    }

    pub fn is_empty(&self) -> bool {
        self.errors.is_empty()
    }

    pub fn has_errors(&self) -> bool {
        self.errors.iter().any(|e| e.severity == Severity::Error)
    }

    pub fn finish<T>(self, value: T) -> Railway<T> {
        Railway::with_issues(value, self.errors).into_sorted()
    }

    pub fn into_vec(mut self) -> Vec<TypedError> {
        sort_typed_errors(&mut self.errors);
        self.errors
    }

    pub fn into_diagnostics(self) -> Vec<Diagnostic> {
        self.into_vec().into_iter().map(Diagnostic::from).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // @req[verify RF-RAIL-001@v1]
    #[test]
    fn railway_accumulates_all_errors_across_stages_without_short_circuiting() {
        let left: Railway<i32> = Railway::with_issues(
            10,
            vec![TypedError::error(
                "REQ_CONF_BAD_TIER",
                ErrorCategory::Config,
                "invalid tier T9",
            )],
        );
        let right: Railway<i32> = Railway::with_issues(
            20,
            vec![
                TypedError::error("REQ_EVID_JUNIT", ErrorCategory::Evidence, "broken xml"),
                TypedError::warning("REQ_CACHE_DEGRADED", ErrorCategory::Cache, "cache readonly"),
            ],
        );

        let combined = left
            .combine(right, |a, b| a + b)
            .and_then_accumulate(|sum| {
                Railway::with_issues(
                    sum * 2,
                    vec![TypedError::error(
                        "REQ_SEAL_SYMLINK",
                        ErrorCategory::Security,
                        "symlink detected",
                    )
                    .with_remediation("replace symlink with regular artifact file")],
                )
            })
            .into_sorted();

        assert_eq!(combined.value, Some(60));
        assert_eq!(combined.error_count(), 3);
        assert_eq!(combined.warning_count(), 1);
        assert!(combined.has_errors());
        assert_eq!(combined.errors[0].severity, Severity::Error);
        assert!(combined
            .errors
            .iter()
            .any(|e| e.code == "REQ_CONF_BAD_TIER"));
        assert!(combined.errors.iter().any(|e| e.code == "REQ_EVID_JUNIT"));
        assert!(combined.errors.iter().any(|e| e.code == "REQ_SEAL_SYMLINK"));
        assert!(combined
            .errors
            .iter()
            .any(|e| e.code == "REQ_CACHE_DEGRADED"));
    }
}
