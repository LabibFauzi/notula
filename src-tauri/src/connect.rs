//! One pasted key sets up both transcription and notes.

use crate::commands::{err_str, AppState};
use notula_store::{secrets, ApiEndpointConfig, ApiFormat, AppSettings, SttMode};
use std::time::Duration;
use tauri::State;

struct Provider {
    id: &'static str,
    name: &'static str,
    key_page: &'static str,
    format: ApiFormat,
    base_url: &'static str,
    notes_model: &'static str,
    speech_model: &'static str,
}

const PROVIDERS: &[Provider] = &[
    Provider {
        id: "google",
        name: "Google Gemini",
        key_page: "https://aistudio.google.com/apikey",
        format: ApiFormat::Gemini,
        base_url: "https://generativelanguage.googleapis.com/v1beta",
        notes_model: "gemini-3.8-flash",
        speech_model: "gemini-transcribe-1",
    },
    Provider {
        id: "groq",
        name: "Groq",
        key_page: "https://console.groq.com/keys",
        format: ApiFormat::OpenaiCompatible,
        base_url: "https://api.groq.com/openai/v1",
        notes_model: "openai/gpt-oss-120b",
        speech_model: "whisper-large-v3",
    },
];

fn provider(id: &str) -> Result<&'static Provider, String> {
    PROVIDERS
        .iter()
        .find(|p| p.id == id)
        .ok_or_else(|| "Penyedia tidak dikenal.".to_string())
}

/// Open the page where the key is made, in the user's own browser.
#[tauri::command]
pub fn open_key_page(provider_id: String) -> Result<(), String> {
    let page = provider(&provider_id)?.key_page;
    std::process::Command::new("explorer.exe")
        .arg(page)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("Browser tidak bisa dibuka ({e}). Buka {page} sendiri."))
}

/// Try the key first, and only change settings when it works.
#[tauri::command]
pub async fn connect_provider(
    state: State<'_, AppState>,
    provider_id: String,
    api_key: String,
) -> Result<AppSettings, String> {
    let p = provider(&provider_id)?;
    let key = api_key.trim();
    check_key(p, key).await?;

    secrets::set_endpoint_api_key(p.id, key).map_err(err_str)?;
    let mut settings = state.store.get_settings().map_err(err_str)?;
    apply(p, &mut settings);
    state.store.save_settings(&settings).map_err(err_str)?;
    Ok(settings)
}

async fn check_key(p: &Provider, key: &str) -> Result<(), String> {
    if key.is_empty() {
        return Err("Tempel key-nya dulu.".into());
    }
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(20))
        .build()
        .map_err(err_str)?;
    // Listing models is free and proves the key works.
    let url = format!("{}/models", p.base_url);
    let req = match p.format {
        ApiFormat::Gemini => client.get(&url).header("x-goog-api-key", key),
        ApiFormat::OpenaiCompatible => client.get(&url).bearer_auth(key),
    };
    let status = req
        .send()
        .await
        .map_err(|_| format!("Tidak bisa menghubungi {}. Cek koneksi internet.", p.name))?
        .status();
    match status.as_u16() {
        200..=299 => Ok(()),
        400 | 401 | 403 => Err(format!(
            "{} menolak key ini. Pastikan tersalin utuh. Key yang baru dibuat kadang butuh satu menit untuk aktif.",
            p.name
        )),
        code => Err(format!("{} sedang bermasalah (HTTP {code}). Coba lagi nanti.", p.name)),
    }
}

/// Existing connections stay, as backups behind the new one.
fn apply(p: &Provider, settings: &mut AppSettings) {
    settings.stt.mode = SttMode::WhisperApi;
    settings.stt.api_base_url = p.base_url.into();
    settings.stt.api_model = p.speech_model.into();
    settings.stt.key_id = Some(p.id.into());
    settings.endpoints.retain(|e| e.id != p.id);
    settings.endpoints.insert(
        0,
        ApiEndpointConfig {
            id: p.id.into(),
            name: p.name.into(),
            format: p.format,
            base_url: p.base_url.into(),
            model: p.notes_model.into(),
            enabled: true,
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn connecting_keeps_other_connections_as_backup() {
        let mut s = AppSettings::default();
        s.endpoints.push(ApiEndpointConfig {
            id: "ep-1".into(),
            name: "Router".into(),
            format: ApiFormat::OpenaiCompatible,
            base_url: "http://localhost:20128/v1".into(),
            model: "m".into(),
            enabled: true,
        });
        let ids = |s: &AppSettings| s.endpoints.iter().map(|e| e.id.clone()).collect::<Vec<_>>();
        apply(provider("google").unwrap(), &mut s);
        apply(provider("google").unwrap(), &mut s);
        assert_eq!(ids(&s), ["google", "ep-1"]);
        apply(provider("groq").unwrap(), &mut s);
        assert_eq!(ids(&s), ["groq", "google", "ep-1"]);
        assert_eq!(s.stt.key_id.as_deref(), Some("groq"));
        assert!(notula_llm::stt_model_problem(&s.stt.api_model).is_none());
    }
}
