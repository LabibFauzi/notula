use anyhow::{Context, Result};
use keyring::Entry;

const SERVICE_NAME: &str = "com.notula.desktop";

fn entry_for(endpoint_id: &str) -> Result<Entry> {
    let account = format!("endpoint_key_{}", endpoint_id);
    Entry::new(SERVICE_NAME, &account).context("Failed to initialize Windows Credential Manager")
}

/// Store an endpoint API key securely in Windows Credential Manager (never plain text).
pub fn set_endpoint_api_key(endpoint_id: &str, api_key: &str) -> Result<()> {
    let trimmed = api_key.trim();
    if trimmed.is_empty() {
        return delete_endpoint_api_key(endpoint_id);
    }
    let entry = entry_for(endpoint_id)?;
    entry
        .set_password(trimmed)
        .with_context(|| format!("Gagal menyimpan API key untuk {}", endpoint_id))
}

/// Retrieve an endpoint API key from Windows Credential Manager.
pub fn get_endpoint_api_key(endpoint_id: &str) -> Result<Option<String>> {
    let entry = entry_for(endpoint_id)?;
    match entry.get_password() {
        Ok(secret) if !secret.trim().is_empty() => Ok(Some(secret)),
        Ok(_) => Ok(None),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(err) => Err(anyhow::anyhow!(
            "Gagal membaca API key untuk {}: {}",
            endpoint_id,
            err
        )),
    }
}

/// Delete an endpoint API key from Windows Credential Manager.
pub fn delete_endpoint_api_key(endpoint_id: &str) -> Result<()> {
    let entry = entry_for(endpoint_id)?;
    match entry.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(err) => Err(anyhow::anyhow!(
            "Gagal menghapus API key untuk {}: {}",
            endpoint_id,
            err
        )),
    }
}

/// Check whether an API key is stored for this endpoint without exposing its value.
pub fn has_endpoint_api_key(endpoint_id: &str) -> bool {
    get_endpoint_api_key(endpoint_id).ok().flatten().is_some()
}

const STT_KEY_ID: &str = "__stt_whisper_api__";

pub fn set_stt_api_key(api_key: &str) -> Result<()> {
    set_endpoint_api_key(STT_KEY_ID, api_key)
}

pub fn get_stt_api_key() -> Result<Option<String>> {
    get_endpoint_api_key(STT_KEY_ID)
}

pub fn delete_stt_api_key() -> Result<()> {
    delete_endpoint_api_key(STT_KEY_ID)
}

pub fn has_stt_api_key() -> bool {
    has_endpoint_api_key(STT_KEY_ID)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_windows_credential_manager_roundtrip() {
        let id = "test-notula-roundtrip-key";
        set_endpoint_api_key(id, "sk-test-secret-123").unwrap();
        assert!(has_endpoint_api_key(id));
        assert_eq!(
            get_endpoint_api_key(id).unwrap().as_deref(),
            Some("sk-test-secret-123")
        );
        delete_endpoint_api_key(id).unwrap();
        assert!(!has_endpoint_api_key(id));
    }
}
