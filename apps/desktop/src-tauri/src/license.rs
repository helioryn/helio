//! Offline licence verification for the paid edition.
//!
//! A licence is a base64url-encoded JSON payload plus a base64url Ed25519
//! signature. The public key is compiled into the app; the private key is held
//! by the private licence service and is never in this repository.

use base64::Engine as _;
use ed25519_dalek::{Signature, Verifier, VerifyingKey};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Manager};

const PUBLIC_KEY_B64: &str = "lGihf62BT8Z4p8+I1POuCisEU5MkM+7C2nTe/A1nW1w=";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LicensePayload {
    pub v: u8,
    pub id: String,
    pub edition: String,
    #[serde(default)]
    pub entitlements: Vec<String>,
    pub issued_at_ms: i64,
    #[serde(default)]
    pub updates_until_ms: Option<i64>,
    #[serde(default)]
    pub expires_at_ms: Option<i64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct LicenseStatus {
    pub valid: bool,
    pub edition: String,
    pub id: Option<String>,
    pub entitlements: Vec<String>,
    pub updates_until_ms: Option<i64>,
    pub expires_at_ms: Option<i64>,
    pub error: Option<String>,
}

impl LicenseStatus {
    fn free(error: Option<String>) -> Self {
        Self {
            valid: false,
            edition: "free".into(),
            id: None,
            entitlements: Vec::new(),
            updates_until_ms: None,
            expires_at_ms: None,
            error,
        }
    }
}

pub fn verify_token(token: &str, now_ms: i64) -> Result<LicensePayload, String> {
    let public_bytes = base64::engine::general_purpose::STANDARD
        .decode(PUBLIC_KEY_B64)
        .map_err(|_| "the embedded licence public key is invalid".to_string())?;
    let public_bytes: [u8; 32] = public_bytes
        .try_into()
        .map_err(|_| "the embedded licence public key has the wrong length".to_string())?;
    let verifying_key = VerifyingKey::from_bytes(&public_bytes)
        .map_err(|_| "the embedded licence public key is invalid".to_string())?;
    verify_with_key(token, now_ms, &verifying_key)
}

fn verify_with_key(
    token: &str,
    now_ms: i64,
    verifying_key: &VerifyingKey,
) -> Result<LicensePayload, String> {
    let token = token.trim();
    if token.is_empty() {
        return Err("the licence is empty".into());
    }
    if token.len() > 32 * 1024 {
        return Err("the licence is too large".into());
    }
    let (payload_b64, sig_b64) = token
        .split_once('.')
        .ok_or_else(|| "the licence is not in payload.signature form".to_string())?;
    let payload_bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(payload_b64)
        .map_err(|_| "the licence payload is not valid base64url".to_string())?;
    let signature_bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(sig_b64)
        .map_err(|_| "the licence signature is not valid base64url".to_string())?;
    let signature = Signature::from_slice(&signature_bytes)
        .map_err(|_| "the licence signature has the wrong length".to_string())?;
    verifying_key
        .verify(&payload_bytes, &signature)
        .map_err(|_| "the licence signature is not valid".to_string())?;

    let payload: LicensePayload = serde_json::from_slice(&payload_bytes)
        .map_err(|_| "the licence payload is not valid JSON".to_string())?;
    if payload.v != 1 {
        return Err(format!("licence version {} is not supported", payload.v));
    }
    if payload.edition != "pro" {
        return Err(format!("unknown licence edition: {}", payload.edition));
    }
    if let Some(expires) = payload.expires_at_ms {
        if now_ms > expires {
            return Err("the licence has expired".into());
        }
    }
    Ok(payload)
}

fn status_from_token(token: &str, now_ms: i64) -> LicenseStatus {
    match verify_token(token, now_ms) {
        Ok(payload) => LicenseStatus {
            valid: true,
            edition: payload.edition,
            id: Some(payload.id),
            entitlements: payload.entitlements,
            updates_until_ms: payload.updates_until_ms,
            expires_at_ms: payload.expires_at_ms,
            error: None,
        },
        Err(error) => LicenseStatus::free(Some(error)),
    }
}

fn license_path(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = app
        .path()
        .app_config_dir()
        .map_err(|e| format!("no config dir: {e}"))?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir.join("helio-license.token"))
}

pub fn current_status(app: &AppHandle) -> LicenseStatus {
    let Ok(path) = license_path(app) else {
        return LicenseStatus::free(Some("could not open the licence store".into()));
    };
    let Ok(token) = std::fs::read_to_string(path) else {
        return LicenseStatus::free(None);
    };
    status_from_token(&token, now_ms())
}

pub fn activate(app: &AppHandle, token: &str) -> Result<LicenseStatus, String> {
    let payload = verify_token(token, now_ms())?;
    let path = license_path(app)?;
    std::fs::write(&path, token.trim()).map_err(|e| e.to_string())?;
    Ok(LicenseStatus {
        valid: true,
        edition: payload.edition,
        id: Some(payload.id),
        entitlements: payload.entitlements,
        updates_until_ms: payload.updates_until_ms,
        expires_at_ms: payload.expires_at_ms,
        error: None,
    })
}

pub fn deactivate(app: &AppHandle) -> Result<LicenseStatus, String> {
    let path = license_path(app)?;
    match std::fs::remove_file(path) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e.to_string()),
    }
    Ok(LicenseStatus::free(None))
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};

    fn test_verifier() -> SigningKey {
        SigningKey::from_bytes(&[7u8; 32])
    }

    fn token(payload: &LicensePayload, key: &SigningKey) -> String {
        let bytes = serde_json::to_vec(payload).unwrap();
        let sig = key.sign(&bytes);
        format!(
            "{}.{}",
            base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes),
            base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(sig.to_bytes())
        )
    }

    #[test]
    fn verifies_a_signed_licence_and_its_expiry() {
        let key = test_verifier();
        let payload = LicensePayload {
            v: 1,
            id: "lic_test".into(),
            edition: "pro".into(),
            entitlements: vec!["split".into(), "unlinked".into()],
            issued_at_ms: 1,
            updates_until_ms: None,
            expires_at_ms: Some(10),
        };
        let token = token(&payload, &key);
        let verified = verify_with_key(&token, 2, &key.verifying_key()).unwrap();
        assert_eq!(verified.id, "lic_test");
        assert!(verify_with_key(&token, 11, &key.verifying_key()).is_err());

        let mut tampered = token;
        tampered.push('x');
        assert!(verify_with_key(&tampered, 2, &key.verifying_key()).is_err());
    }

    #[test]
    fn rejects_unknown_versions_and_editions() {
        let key = test_verifier();
        let mut payload = LicensePayload {
            v: 2,
            id: "lic_test".into(),
            edition: "pro".into(),
            entitlements: vec![],
            issued_at_ms: 1,
            updates_until_ms: None,
            expires_at_ms: None,
        };
        assert!(verify_with_key(&token(&payload, &key), 2, &key.verifying_key()).is_err());
        payload.v = 1;
        payload.edition = "free".into();
        assert!(verify_with_key(&token(&payload, &key), 2, &key.verifying_key()).is_err());
    }
}
