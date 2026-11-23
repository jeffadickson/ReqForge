use crate::EngineError;
use reqforge_config::ResolvedConfig;
use reqforge_core::{ClosureReport, sha256_bytes};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::Path;

/// Reject symlinks / reparse points along a path relative to `root` (DocForge-grade path safety).
// @req[impl RF-SEAL-001@v1]
pub fn reject_symlinks_under(root: &Path, target: &Path) -> Result<(), EngineError> {
    let rel = target.strip_prefix(root).unwrap_or(target);
    let mut cur = root.to_path_buf();
    for comp in rel.components() {
        cur.push(comp);
        if let Ok(meta) = std::fs::symlink_metadata(&cur)
            && meta.file_type().is_symlink() {
                return Err(EngineError::Evidence(format!(
                    "symlinked evidence or spec path is forbidden during seal: {}",
                    cur.display()
                )));
            }
    }
    Ok(())
}

/// Snapshot SHA-256 digests of all evidence artifacts and lockfile for TOCTOU verification.
/// Follows Railway error accumulation: inspects EVERY artifact and reports ALL symlink,
/// missing-file, and TOCTOU drift violations together rather than stopping at the first error.
// @req[impl RF-SEAL-001@v1]
// @req[impl RF-RAIL-001@v1]
pub fn capture_artifact_digests(
    resolved: &ResolvedConfig,
    report: &ClosureReport,
) -> Result<BTreeMap<String, String>, EngineError> {
    use reqforge_core::{ErrorBag, ErrorCategory, SourceLocation, TypedError};

    let mut map = BTreeMap::new();
    let mut bag = ErrorBag::new();

    for art in &report.artifacts {
        let p = resolved.resolve_path(&art.path);
        if let Err(e) = reject_symlinks_under(&resolved.root_dir, &p) {
            bag.push(
                TypedError::error("REQ_SEAL_SYMLINK", ErrorCategory::Security, e.to_string())
                    .with_location(SourceLocation::new(&art.path, 1, 1))
                    .with_remediation("replace symlinked evidence artifact with a regular file"),
            );
            continue;
        }
        let bytes = match std::fs::read(&p) {
            Ok(b) => b,
            Err(source) => {
                bag.push(
                    TypedError::error(
                        "REQ_SEAL_IO",
                        ErrorCategory::Io,
                        format!("failed to read artifact '{}' during seal: {source}", art.path),
                    )
                    .with_location(SourceLocation::new(&art.path, 1, 1)),
                );
                continue;
            }
        };
        let actual = sha256_bytes(&bytes);
        if actual != art.sha256 {
            bag.push(
                TypedError::error(
                    "REQ_SEAL_TOCTOU",
                    ErrorCategory::Security,
                    format!(
                        "TOCTOU drift detected: artifact '{}' changed during evaluation (expected {}, got {})",
                        art.path, art.sha256, actual
                    ),
                )
                .with_location(SourceLocation::new(&art.path, 1, 1))
                .with_remediation("ensure build/test processes are idle while running `reqforge seal`"),
            );
            continue;
        }
        map.insert(art.path.clone(), actual);
    }

    if bag.has_errors() {
        return Err(EngineError::Multiple(bag.into_vec()));
    }
    Ok(map)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DsseEnvelope {
    #[serde(rename = "payloadType")]
    pub payload_type: String,
    pub payload: String,
    pub signatures: Vec<Value>,
}

/// Wrap a sealed `ClosureReport` into an in-toto Statement v1 DSSE envelope ready for
/// Sigstore/cosign or KMS signing.
// @req[impl RF-SEAL-001@v1]
pub fn build_dsse_envelope(report: &ClosureReport) -> Result<DsseEnvelope, EngineError> {
    let subject: Vec<Value> = report
        .artifacts
        .iter()
        .map(|a| {
            json!({
                "name": a.path,
                "digest": { "sha256": a.sha256 }
            })
        })
        .collect();

    let statement = json!({
        "_type": "https://in-toto.io/Statement/v1",
        "subject": subject,
        "predicateType": "https://reqforge.dev/attestation/closure/v1",
        "predicate": report,
    });
    let bytes = serde_json::to_vec(&statement)?;
    Ok(DsseEnvelope {
        payload_type: "application/vnd.in-toto+json".to_string(),
        payload: base64_encode(&bytes),
        signatures: Vec::new(),
    })
}

fn base64_encode(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk.first().copied().unwrap_or(0) as u32;
        let b1 = chunk.get(1).copied().unwrap_or(0) as u32;
        let b2 = chunk.get(2).copied().unwrap_or(0) as u32;
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 0x3f) as usize] as char);
        out.push(TABLE[((n >> 12) & 0x3f) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((n >> 6) & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(n & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

fn base64_decode(input: &str) -> Result<Vec<u8>, String> {
    fn val(b: u8) -> Option<u32> {
        match b {
            b'A'..=b'Z' => Some((b - b'A') as u32),
            b'a'..=b'z' => Some((b - b'a' + 26) as u32),
            b'0'..=b'9' => Some((b - b'0' + 52) as u32),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    }
    let clean: Vec<u8> = input
        .bytes()
        .filter(|b| !b.is_ascii_whitespace())
        .collect();
    if !clean.len().is_multiple_of(4) {
        return Err("invalid base64 length".to_string());
    }
    let mut out = Vec::with_capacity((clean.len() / 4) * 3);
    for chunk in clean.chunks(4) {
        let b0 = chunk.first().copied().unwrap_or(b'=');
        let b1 = chunk.get(1).copied().unwrap_or(b'=');
        let b2 = chunk.get(2).copied().unwrap_or(b'=');
        let b3 = chunk.get(3).copied().unwrap_or(b'=');
        let v0 = val(b0).ok_or_else(|| "invalid base64 character".to_string())?;
        let v1 = val(b1).ok_or_else(|| "invalid base64 character".to_string())?;
        let pad2 = b2 == b'=';
        let pad3 = b3 == b'=';
        let v2 = if pad2 {
            0
        } else {
            val(b2).ok_or_else(|| "invalid base64 character".to_string())?
        };
        let v3 = if pad3 {
            0
        } else {
            val(b3).ok_or_else(|| "invalid base64 character".to_string())?
        };
        let n = (v0 << 18) | (v1 << 12) | (v2 << 6) | v3;
        out.push(((n >> 16) & 0xff) as u8);
        if !pad2 {
            out.push(((n >> 8) & 0xff) as u8);
        }
        if !pad3 {
            out.push((n & 0xff) as u8);
        }
    }
    Ok(out)
}

/// Canonical DSSE v1 Pre-Authentication Encoding:
/// `"DSSEv1 " + len(payloadType) + " " + payloadType + " " + len(payload) + " " + payload`.
// @req[impl RF-SEAL-001@v1]
pub fn dsse_pae(payload_type: &str, payload_bytes: &[u8]) -> Vec<u8> {
    let header = format!(
        "DSSEv1 {} {} {} ",
        payload_type.len(),
        payload_type,
        payload_bytes.len()
    );
    let mut out = Vec::with_capacity(header.len() + payload_bytes.len());
    out.extend_from_slice(header.as_bytes());
    out.extend_from_slice(payload_bytes);
    out
}

struct TempFileGuard(std::path::PathBuf);
impl Drop for TempFileGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn unique_temp_path(tag: &str) -> std::path::PathBuf {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!(
        "reqforge_dsse_{}_{}_{}.tmp",
        std::process::id(),
        seq,
        tag
    ))
}

/// Cryptographically sign a DSSE v1 envelope over its canonical PAE using a PEM private key
/// (supports Ed25519/Ed448 via `openssl pkeyutl -rawin` and ECDSA/RSA via `openssl dgst -sha256`).
// @req[impl RF-SEAL-001@v1]
pub fn sign_dsse_envelope(
    env: &mut DsseEnvelope,
    private_key_pem: &Path,
) -> Result<(), EngineError> {
    if !private_key_pem.is_file() {
        return Err(EngineError::Evidence(format!(
            "signing private key not found: {}",
            private_key_pem.display()
        )));
    }
    let payload_bytes = base64_decode(&env.payload)
        .map_err(|e| EngineError::Evidence(format!("invalid DSSE payload base64: {e}")))?;
    let pae = dsse_pae(&env.payload_type, &payload_bytes);

    let pae_guard = TempFileGuard(unique_temp_path("pae"));
    let sig_guard = TempFileGuard(unique_temp_path("sig"));
    std::fs::write(&pae_guard.0, &pae).map_err(|source| EngineError::Io {
        path: pae_guard.0.clone(),
        source,
    })?;

    // 1. Try Ed25519 / Ed448 raw signing first (`openssl pkeyutl -sign -rawin`)
    let raw_out = std::process::Command::new("openssl")
        .args(["pkeyutl", "-sign", "-inkey"])
        .arg(private_key_pem)
        .arg("-rawin")
        .arg("-in")
        .arg(&pae_guard.0)
        .arg("-out")
        .arg(&sig_guard.0)
        .output();

    let signed_ok = match raw_out {
        Ok(o) if o.status.success() => true,
        Ok(_) => {
            // 2. Fallback for ECDSA / RSA PEM keys (`openssl dgst -sha256 -sign`)
            let dgst_out = std::process::Command::new("openssl")
                .args(["dgst", "-sha256", "-sign"])
                .arg(private_key_pem)
                .arg("-out")
                .arg(&sig_guard.0)
                .arg(&pae_guard.0)
                .output();
            match dgst_out {
                Ok(o) if o.status.success() => true,
                Ok(o) => {
                    return Err(EngineError::Evidence(format!(
                        "openssl signing failed: {}",
                        String::from_utf8_lossy(&o.stderr).trim()
                    )));
                }
                Err(e) => {
                    return Err(EngineError::Evidence(format!(
                        "failed to execute openssl for DSSE signing: {e}"
                    )));
                }
            }
        }
        Err(e) => {
            return Err(EngineError::Evidence(format!(
                "failed to execute openssl for DSSE signing (ensure `openssl` is installed): {e}"
            )));
        }
    };

    if !signed_ok {
        return Err(EngineError::Evidence("DSSE signing failed".to_string()));
    }

    let sig_bytes = std::fs::read(&sig_guard.0).map_err(|source| EngineError::Io {
        path: sig_guard.0.clone(),
        source,
    })?;
    let keyid = std::process::Command::new("openssl")
        .args(["pkey", "-in"])
        .arg(private_key_pem)
        .arg("-pubout")
        .output()
        .ok()
        .filter(|o| o.status.success() && !o.stdout.is_empty())
        .map(|o| sha256_bytes(&o.stdout)[..16].to_string())
        .unwrap_or_else(|| "key".to_string());

    env.signatures.push(json!({
        "keyid": keyid,
        "sig": base64_encode(&sig_bytes),
    }));
    Ok(())
}

/// Verify at least one DSSE v1 PAE cryptographic signature in `env` against `public_key_pem`.
// @req[impl RF-SEAL-002@v1]
pub fn verify_dsse_signature(
    env: &DsseEnvelope,
    public_key_pem: &Path,
) -> Result<(), Box<reqforge_core::TypedError>> {
    use reqforge_core::{ErrorCategory, TypedError};

    if !public_key_pem.is_file() {
        return Err(Box::new(TypedError::error(
            "REQ_VERIFY_SEAL_KEY_IO",
            ErrorCategory::Io,
            format!("public key file not found: {}", public_key_pem.display()),
        )));
    }
    if env.signatures.is_empty() {
        return Err(Box::new(
            TypedError::error(
                "REQ_VERIFY_SEAL_UNSIGNED",
                ErrorCategory::Security,
                "DSSE envelope contains no signatures, but --public-key verification was requested",
            )
            .with_remediation(
                "sign the attestation with `reqforge seal --dsse --sign-key <private.pem>`",
            ),
        ));
    }

    let payload_bytes = base64_decode(&env.payload).map_err(|e| {
        Box::new(TypedError::error(
            "REQ_VERIFY_SEAL_BASE64",
            ErrorCategory::Security,
            format!("failed to decode DSSE payload base64: {e}"),
        ))
    })?;
    let pae = dsse_pae(&env.payload_type, &payload_bytes);
    let pae_guard = TempFileGuard(unique_temp_path("verify_pae"));
    if let Err(e) = std::fs::write(&pae_guard.0, &pae) {
        return Err(Box::new(TypedError::error(
            "REQ_VERIFY_SEAL_IO",
            ErrorCategory::Io,
            format!("failed to stage DSSE PAE bytes for verification: {e}"),
        )));
    }

    for entry in &env.signatures {
        let Some(sig_b64) = entry.get("sig").and_then(Value::as_str) else {
            continue;
        };
        let Ok(sig_bytes) = base64_decode(sig_b64) else {
            continue;
        };
        let sig_guard = TempFileGuard(unique_temp_path("verify_sig"));
        if std::fs::write(&sig_guard.0, &sig_bytes).is_err() {
            continue;
        }

        // 1. Try Ed25519 / Ed448 raw verification (`openssl pkeyutl -verify -pubin -rawin`)
        let raw_ok = std::process::Command::new("openssl")
            .args(["pkeyutl", "-verify", "-pubin", "-inkey"])
            .arg(public_key_pem)
            .arg("-rawin")
            .arg("-in")
            .arg(&pae_guard.0)
            .arg("-sigfile")
            .arg(&sig_guard.0)
            .output()
            .is_ok_and(|o| o.status.success());
        if raw_ok {
            return Ok(());
        }

        // 2. Fallback for ECDSA / RSA / cosign PEM public keys (`openssl dgst -sha256 -verify`)
        let dgst_ok = std::process::Command::new("openssl")
            .args(["dgst", "-sha256", "-verify"])
            .arg(public_key_pem)
            .arg("-signature")
            .arg(&sig_guard.0)
            .arg(&pae_guard.0)
            .output()
            .is_ok_and(|o| o.status.success());
        if dgst_ok {
            return Ok(());
        }
    }

    Err(Box::new(
        TypedError::error(
            "REQ_VERIFY_SEAL_SIGNATURE_INVALID",
            ErrorCategory::Security,
            format!(
                "no DSSE signature verified against public key '{}'",
                public_key_pem.display()
            ),
        )
        .with_remediation(
            "ensure the attestation was not tampered with and matches the expected signing key",
        ),
    ))
}

/// Structured verification report returned by `reqforge verify-seal`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SealVerificationReport {
    pub valid: bool,
    pub format: String,
    pub project: Option<String>,
    pub project_version: Option<String>,
    pub requirements_total: usize,
    pub artifacts_verified: usize,
    pub files_checked: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signature_verified: Option<bool>,
    pub errors: Vec<reqforge_core::TypedError>,
}

/// Independently verify a sealed `closure-bundle.json` or in-toto Statement v1 `.dsse.json`
/// envelope using Railway error accumulation (reporting all structural, digest, and symlink faults together).
// @req[impl RF-SEAL-002@v1]
// @req[impl RF-RAIL-001@v1]
pub fn verify_sealed_artifact(
    seal_path: &Path,
    workspace_root: Option<&Path>,
    check_files: bool,
) -> SealVerificationReport {
    verify_sealed_artifact_with_key(seal_path, workspace_root, check_files, None)
}

/// Independently verify a sealed artifact plus optional cryptographic DSSE signature verification
/// against a PEM `public_key` (Ed25519, ECDSA P-256, RSA, or cosign PEM).
// @req[impl RF-SEAL-002@v1]
// @req[impl RF-RAIL-001@v1]
pub fn verify_sealed_artifact_with_key(
    seal_path: &Path,
    workspace_root: Option<&Path>,
    check_files: bool,
    public_key: Option<&Path>,
) -> SealVerificationReport {
    use reqforge_core::{ErrorBag, ErrorCategory, SourceLocation, TypedError};

    let mut bag = ErrorBag::new();
    let seal_label = seal_path.display().to_string();

    let raw = match std::fs::read_to_string(seal_path) {
        Ok(r) => r,
        Err(source) => {
            bag.push(
                TypedError::error(
                    "REQ_VERIFY_SEAL_IO",
                    ErrorCategory::Io,
                    format!("failed to read sealed file '{seal_label}': {source}"),
                )
                .with_location(SourceLocation::new(&seal_label, 1, 1)),
            );
            return SealVerificationReport {
                valid: false,
                format: "unknown".to_string(),
                project: None,
                project_version: None,
                requirements_total: 0,
                artifacts_verified: 0,
                files_checked: check_files,
                signature_verified: public_key.map(|_| false),
                errors: bag.into_vec(),
            };
        }
    };

    let val: Value = match serde_json::from_str(&raw) {
        Ok(v) => v,
        Err(e) => {
            bag.push(
                TypedError::error(
                    "REQ_VERIFY_SEAL_JSON",
                    ErrorCategory::Security,
                    format!("sealed file '{seal_label}' is not valid JSON: {e}"),
                )
                .with_location(SourceLocation::new(&seal_label, 1, 1)),
            );
            return SealVerificationReport {
                valid: false,
                format: "unknown".to_string(),
                project: None,
                project_version: None,
                requirements_total: 0,
                artifacts_verified: 0,
                files_checked: check_files,
                signature_verified: public_key.map(|_| false),
                errors: bag.into_vec(),
            };
        }
    };

    let mut signature_verified: Option<bool> = None;

    let (format, report_opt, dsse_subjects) = if val.get("payloadType").is_some()
        && val.get("payload").is_some()
    {
        let format = "dsse-in-toto-v1".to_string();
        match serde_json::from_value::<DsseEnvelope>(val) {
            Ok(env) => {
                if let Some(pk) = public_key {
                    match verify_dsse_signature(&env, pk) {
                        Ok(()) => signature_verified = Some(true),
                        Err(err) => {
                            signature_verified = Some(false);
                            bag.push(*err);
                        }
                    }
                }
                if env.payload_type != "application/vnd.in-toto+json" {
                    bag.push(TypedError::error(
                        "REQ_VERIFY_SEAL_PAYLOAD_TYPE",
                        ErrorCategory::Security,
                        format!(
                            "unexpected DSSE payloadType '{}' (expected 'application/vnd.in-toto+json')",
                            env.payload_type
                        ),
                    ));
                }
                match base64_decode(&env.payload) {
                    Ok(decoded) => match serde_json::from_slice::<Value>(&decoded) {
                        Ok(stmt) => {
                            if stmt.get("_type").and_then(Value::as_str)
                                != Some("https://in-toto.io/Statement/v1")
                            {
                                bag.push(TypedError::error(
                                    "REQ_VERIFY_SEAL_STATEMENT_TYPE",
                                    ErrorCategory::Security,
                                    "in-toto Statement _type is not 'https://in-toto.io/Statement/v1'",
                                ));
                            }
                            let pred_type = stmt
                                .get("predicateType")
                                .and_then(Value::as_str)
                                .unwrap_or("");
                            let mut subjects: BTreeMap<String, String> = BTreeMap::new();
                            if let Some(arr) = stmt.get("subject").and_then(Value::as_array) {
                                for s in arr {
                                    if let (Some(name), Some(sha)) = (
                                        s.get("name").and_then(Value::as_str),
                                        s.get("digest")
                                            .and_then(|d| d.get("sha256"))
                                            .and_then(Value::as_str),
                                    ) {
                                        subjects.insert(name.to_string(), sha.to_string());
                                    }
                                }
                            }
                            if pred_type == "https://reqforge.dev/attestation/qualification/v1" {
                                let qual_format = "dsse-qualification-v1".to_string();
                                match stmt.get("predicate").and_then(|p| {
                                    serde_json::from_value::<crate::qualify::QualificationReport>(
                                        p.clone(),
                                    )
                                    .ok()
                                }) {
                                    Some(qrep) => {
                                        if !qrep.all_passed {
                                            bag.push(TypedError::error(
                                                "REQ_VERIFY_QUAL_FAILED",
                                                ErrorCategory::Security,
                                                format!(
                                                    "qualification attestation records {} failed QTC case(s)",
                                                    qrep.failed_cases
                                                ),
                                            ));
                                        }
                                        let sub_ok = subjects
                                            .values()
                                            .any(|sha| sha == &qrep.binary_sha256);
                                        if !sub_ok {
                                            bag.push(TypedError::error(
                                                "REQ_VERIFY_SEAL_SUBJECT_MISMATCH",
                                                ErrorCategory::Security,
                                                "qualification DSSE subject sha256 does not match predicate binary_sha256",
                                            ));
                                        }
                                        let errors = bag.into_vec();
                                        let valid = errors.is_empty();
                                        return SealVerificationReport {
                                            valid,
                                            format: qual_format,
                                            project: Some("ReqForge-Qualification".to_string()),
                                            project_version: Some(qrep.reqforge_version),
                                            requirements_total: qrep.total_cases,
                                            artifacts_verified: usize::from(sub_ok),
                                            files_checked: check_files,
                                            signature_verified,
                                            errors,
                                        };
                                    }
                                    None => {
                                        bag.push(TypedError::error(
                                            "REQ_VERIFY_SEAL_PREDICATE",
                                            ErrorCategory::Security,
                                            "failed to decode QualificationReport predicate",
                                        ));
                                        (qual_format, None, Some(subjects))
                                    }
                                }
                            } else {
                                if pred_type != "https://reqforge.dev/attestation/closure/v1" {
                                    bag.push(TypedError::error(
                                        "REQ_VERIFY_SEAL_PREDICATE_TYPE",
                                        ErrorCategory::Security,
                                        "in-toto predicateType is not 'https://reqforge.dev/attestation/closure/v1' or 'https://reqforge.dev/attestation/qualification/v1'",
                                    ));
                                }
                                let rep = match stmt.get("predicate") {
                                    Some(pred) => match serde_json::from_value::<ClosureReport>(
                                        pred.clone(),
                                    ) {
                                        Ok(r) => Some(r),
                                        Err(e) => {
                                            bag.push(TypedError::error(
                                                "REQ_VERIFY_SEAL_PREDICATE",
                                                ErrorCategory::Security,
                                                format!(
                                                    "failed to decode ClosureReport predicate: {e}"
                                                ),
                                            ));
                                            None
                                        }
                                    },
                                    None => {
                                        bag.push(TypedError::error(
                                            "REQ_VERIFY_SEAL_PREDICATE",
                                            ErrorCategory::Security,
                                            "in-toto Statement missing 'predicate' field",
                                        ));
                                        None
                                    }
                                };
                                (format, rep, Some(subjects))
                            }
                        }
                        Err(e) => {
                            bag.push(TypedError::error(
                                "REQ_VERIFY_SEAL_STATEMENT_JSON",
                                ErrorCategory::Security,
                                format!("DSSE decoded payload is not valid JSON: {e}"),
                            ));
                            (format, None, None)
                        }
                    },
                    Err(e) => {
                        bag.push(TypedError::error(
                            "REQ_VERIFY_SEAL_BASE64",
                            ErrorCategory::Security,
                            format!("failed to decode DSSE base64 payload: {e}"),
                        ));
                        (format, None, None)
                    }
                }
            }
            Err(e) => {
                bag.push(TypedError::error(
                    "REQ_VERIFY_SEAL_DSSE",
                    ErrorCategory::Security,
                    format!("malformed DSSE envelope: {e}"),
                ));
                (format, None, None)
            }
        }
    } else {
        let format = "closure-bundle-v1".to_string();
        match serde_json::from_value::<ClosureReport>(val) {
            Ok(r) => (format, Some(r), None),
            Err(e) => {
                bag.push(TypedError::error(
                    "REQ_VERIFY_SEAL_BUNDLE",
                    ErrorCategory::Security,
                    format!("failed to parse closure-bundle.json: {e}"),
                ));
                (format, None, None)
            }
        }
    };

    let mut artifacts_verified = 0usize;
    let mut project = None;
    let mut project_version = None;
    let mut requirements_total = 0usize;

    if let Some(rep) = &report_opt {
        project = Some(rep.project.clone());
        project_version = Some(rep.project_version.clone());
        requirements_total = rep.summary.total;

        // Cross-check DSSE subjects vs predicate artifacts
        if let Some(ref subjects) = dsse_subjects {
            for art in &rep.artifacts {
                match subjects.get(&art.path) {
                    Some(sub_sha) if sub_sha == &art.sha256 => {
                        artifacts_verified += 1;
                    }
                    Some(sub_sha) => {
                        bag.push(TypedError::error(
                            "REQ_VERIFY_SEAL_SUBJECT_MISMATCH",
                            ErrorCategory::Security,
                            format!(
                                "DSSE subject digest mismatch for '{}': subject={}, predicate={}",
                                art.path, sub_sha, art.sha256
                            ),
                        ));
                    }
                    None => {
                        bag.push(TypedError::error(
                            "REQ_VERIFY_SEAL_SUBJECT_MISSING",
                            ErrorCategory::Security,
                            format!(
                                "artifact '{}' present in predicate but missing from DSSE subject list",
                                art.path
                            ),
                        ));
                    }
                }
            }
        } else {
            artifacts_verified = rep.artifacts.len();
        }

        // Optional on-disk SHA-256 + symlink verification against workspace_root
        if check_files {
            let root = workspace_root.unwrap_or_else(|| Path::new("."));
            artifacts_verified = 0;
            for art in &rep.artifacts {
                let p = root.join(&art.path);
                if let Err(e) = reject_symlinks_under(root, &p) {
                    bag.push(
                        TypedError::error(
                            "REQ_VERIFY_SEAL_SYMLINK",
                            ErrorCategory::Security,
                            e.to_string(),
                        )
                        .with_location(SourceLocation::new(&art.path, 1, 1)),
                    );
                    continue;
                }
                match std::fs::read(&p) {
                    Ok(bytes) => {
                        let actual = sha256_bytes(&bytes);
                        if actual != art.sha256 {
                            bag.push(
                                TypedError::error(
                                    "REQ_VERIFY_SEAL_DIGEST_MISMATCH",
                                    ErrorCategory::Security,
                                    format!(
                                        "on-disk artifact '{}' digest mismatch: sealed={}, disk={}",
                                        art.path, art.sha256, actual
                                    ),
                                )
                                .with_location(SourceLocation::new(&art.path, 1, 1)),
                            );
                        } else {
                            artifacts_verified += 1;
                        }
                    }
                    Err(source) => {
                        bag.push(
                            TypedError::error(
                                "REQ_VERIFY_SEAL_FILE_MISSING",
                                ErrorCategory::Io,
                                format!("sealed artifact '{}' unreadable on disk: {source}", art.path),
                            )
                            .with_location(SourceLocation::new(&art.path, 1, 1)),
                        );
                    }
                }
            }
        }
    }

    if public_key.is_some() && signature_verified.is_none() {
        signature_verified = Some(false);
        bag.push(TypedError::error(
            "REQ_VERIFY_SEAL_UNSIGNED",
            ErrorCategory::Security,
            "plain closure-bundle.json does not carry a DSSE signature; pass a signed .dsse.json envelope",
        ));
    }

    let errors = bag.into_vec();
    let valid = errors.is_empty();
    SealVerificationReport {
        valid,
        format,
        project,
        project_version,
        requirements_total,
        artifacts_verified,
        files_checked: check_files,
        signature_verified,
        errors,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use reqforge_core::*;

    // @req[verify RF-SEAL-001@v1]
    // @req[verify RF-SEAL-002@v1]
    #[test]
    fn builds_valid_intoto_dsse_envelope_and_rejects_symlinks() {
        let tmp = tempfile::TempDir::new().unwrap();
        let junit_bytes = b"<testsuite name=\"t\"/>";
        std::fs::write(tmp.path().join("junit.xml"), junit_bytes).unwrap();
        let junit_sha = sha256_bytes(junit_bytes);

        let report = ClosureReport {
            schema_version: 1,
            reqforge_version: "0.1.0".to_string(),
            project: "seal-test".to_string(),
            project_version: "0.1.0".to_string(),
            git_sha: Some("deadbeef".to_string()),
            dirty_worktree: false,
            spec_lock_sha256: None,
            artifacts: vec![ArtifactDigest {
                kind: "junit".to_string(),
                path: "junit.xml".to_string(),
                sha256: junit_sha,
            }],
            summary: ClosureSummary {
                total: 0,
                t0_untraced: 0,
                t1_claimed: 0,
                t2_executed: 0,
                t3_witnessed: 0,
                t4_proven: 0,
                waived: 0,
                stale: 0,
                failing_policy: 0,
                elapsed_ms: 0,
                cache_hits: 0,
                cache_misses: 0,
            },
            requirements: BTreeMap::new(),
            diagnostics: vec![],
        };
        std::fs::write(tmp.path().join("reqforge.toml"), "schema_version = 1\n").unwrap();
        let resolved_tmp = reqforge_config::ResolvedConfig::load(None, tmp.path()).unwrap();
        let digests = capture_artifact_digests(&resolved_tmp, &report).unwrap();
        assert_eq!(digests.get("junit.xml").map(String::as_str), Some(report.artifacts[0].sha256.as_str()));

        let mut env = build_dsse_envelope(&report).unwrap();
        assert_eq!(env.payload_type, "application/vnd.in-toto+json");
        assert!(!env.payload.is_empty());

        // Write DSSE envelope and verify it cleanly (including on-disk artifact digest check!)
        let dsse_path = tmp.path().join("closure.dsse.json");
        std::fs::write(&dsse_path, serde_json::to_string_pretty(&env).unwrap()).unwrap();
        let ok_res = verify_sealed_artifact(&dsse_path, Some(tmp.path()), true);
        assert!(ok_res.valid, "expected valid DSSE seal: {:?}", ok_res.errors);
        assert_eq!(ok_res.artifacts_verified, 1);

        // Cryptographic Ed25519 DSSE signing & verification (when openssl is available)
        let priv_key = tmp.path().join("ed25519_priv.pem");
        let pub_key = tmp.path().join("ed25519_pub.pem");
        let gen_ok = std::process::Command::new("openssl")
            .args(["genpkey", "-algorithm", "ED25519", "-out"])
            .arg(&priv_key)
            .output()
            .is_ok_and(|o| o.status.success());
        if gen_ok {
            let pub_ok = std::process::Command::new("openssl")
                .args(["pkey", "-in"])
                .arg(&priv_key)
                .args(["-pubout", "-out"])
                .arg(&pub_key)
                .output()
                .is_ok_and(|o| o.status.success());
            assert!(pub_ok);

            // Unsigned envelope must fail when --public-key is supplied
            let unsigned = verify_sealed_artifact_with_key(
                &dsse_path,
                Some(tmp.path()),
                true,
                Some(&pub_key),
            );
            assert!(!unsigned.valid);
            assert_eq!(unsigned.signature_verified, Some(false));
            assert!(unsigned
                .errors
                .iter()
                .any(|e| e.code == "REQ_VERIFY_SEAL_UNSIGNED"));

            // Sign and verify with matching public key
            sign_dsse_envelope(&mut env, &priv_key).unwrap();
            assert_eq!(env.signatures.len(), 1);
            let signed_path = tmp.path().join("signed.dsse.json");
            std::fs::write(&signed_path, serde_json::to_string_pretty(&env).unwrap()).unwrap();
            let signed_ok = verify_sealed_artifact_with_key(
                &signed_path,
                Some(tmp.path()),
                true,
                Some(&pub_key),
            );
            assert!(
                signed_ok.valid,
                "expected valid Ed25519 DSSE signature: {:?}",
                signed_ok.errors
            );
            assert_eq!(signed_ok.signature_verified, Some(true));

            // Corrupt signature -> must fail with REQ_VERIFY_SEAL_SIGNATURE_INVALID
            let mut tampered = env.clone();
            tampered.signatures[0]["sig"] = json!(base64_encode(&[0u8; 64]));
            let tampered_path = tmp.path().join("tampered.dsse.json");
            std::fs::write(
                &tampered_path,
                serde_json::to_string_pretty(&tampered).unwrap(),
            )
            .unwrap();
            let bad_sig = verify_sealed_artifact_with_key(
                &tampered_path,
                Some(tmp.path()),
                false,
                Some(&pub_key),
            );
            assert!(!bad_sig.valid);
            assert_eq!(bad_sig.signature_verified, Some(false));
            assert!(bad_sig
                .errors
                .iter()
                .any(|e| e.code == "REQ_VERIFY_SEAL_SIGNATURE_INVALID"));
        }

        // Tamper with junit.xml on disk -> verify_sealed_artifact catches digest mismatch
        std::fs::write(tmp.path().join("junit.xml"), b"<testsuite name=\"tampered\"/>").unwrap();
        let bad_res = verify_sealed_artifact(&dsse_path, Some(tmp.path()), true);
        assert!(!bad_res.valid);
        assert!(bad_res
            .errors
            .iter()
            .any(|e| e.code == "REQ_VERIFY_SEAL_DIGEST_MISMATCH"));

        #[cfg(unix)]
        {
            let real = tmp.path().join("real.xml");
            let link = tmp.path().join("link.xml");
            std::fs::write(&real, "<testsuite/>").unwrap();
            std::os::unix::fs::symlink(&real, &link).unwrap();
            assert!(reject_symlinks_under(tmp.path(), &link).is_err());
            assert!(reject_symlinks_under(tmp.path(), &real).is_ok());
        }
    }
}

