use crate::languages::writing_rule;
use crate::prompts::{
    chunk_transcript_lines, format_bookmarks_block, format_transcript_lines, map_chunk_prompt,
    reduce_prompt, single_pass_prompt, system_prompt_structured,
};
use anyhow::{anyhow, Context, Result};
use base64::Engine;
use notula_store::{
    secrets, ApiEndpointConfig, ApiFormat, Bookmark, BookmarkedMoment, NewActionItem,
    NewTranscriptSegment, Speaker, TranscriptSegment,
};
use reqwest::{Client, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::path::Path;
use std::time::Duration;
use thiserror::Error;

/// Threshold above which Map-Reduce chunking activates (~20+ minutes of transcript).
const CHUNK_CHAR_THRESHOLD: usize = 12_000;
const CHUNK_MAX_CHARS: usize = 9_500;
/// Gemini reads a million tokens at once, so a whole day of talking fits in one request.
const GEMINI_CHAR_THRESHOLD: usize = 600_000;

#[derive(Debug, Error)]
pub enum ProviderError {
    #[error("Rate limit / kuota habis (HTTP {0})")]
    RateLimited(u16),
    #[error("API key belum diatur untuk {0}")]
    MissingApiKey(String),
    #[error("Koneksi atau server gagal: {0}")]
    Transport(String),
    #[error("Respons tidak valid: {0}")]
    InvalidResponse(String),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GeneratedNotes {
    pub title: Option<String>,
    /// Two-letter code of the language the notes are in, as reported by the AI.
    pub language: Option<String>,
    pub brief: String,
    pub decisions: Vec<String>,
    pub action_items: Vec<NewActionItem>,
    pub moments: Vec<BookmarkedMoment>,
    pub provider_used: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DirectAudioOutput {
    pub segments: Vec<NewTranscriptSegment>,
    pub notes: GeneratedNotes,
}

#[derive(Debug, Deserialize)]
struct RawLlmSummary {
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    language: Option<String>,
    #[serde(default)]
    brief: String,
    #[serde(default)]
    decisions: Vec<String>,
    #[serde(default)]
    action_items: Vec<RawActionItem>,
    #[serde(default)]
    moments: Vec<RawMoment>,
    #[serde(default)]
    transcript: Vec<RawTranscriptItem>,
}

#[derive(Debug, Deserialize)]
struct RawTranscriptItem {
    #[serde(default)]
    start_ms: u64,
    #[serde(default)]
    end_ms: u64,
    #[serde(default)]
    speaker: String,
    #[serde(default)]
    text: String,
}

#[derive(Debug, Deserialize)]
struct RawActionItem {
    task: String,
    #[serde(default)]
    pic: Option<String>,
    #[serde(default)]
    due_date: Option<String>,
}

#[derive(Debug, Deserialize)]
struct RawMoment {
    #[serde(default)]
    timestamp_ms: u64,
    #[serde(default)]
    quote: String,
    #[serde(default)]
    note: String,
}

pub struct SummarizerClient {
    http: Client,
}

impl SummarizerClient {
    pub fn new() -> Result<Self> {
        let http = Client::builder()
            .timeout(Duration::from_secs(120))
            .build()?;
        Ok(Self { http })
    }

    /// Process a recorded WAV file directly via an audio-capable API endpoint (e.g. Gemini)
    /// to produce both a clean transcript and structured meeting notes in 1 click.
    pub async fn process_audio_recording<F>(
        &self,
        title: &str,
        wav_path: &Path,
        bookmarks: &[Bookmark],
        endpoints: &[ApiEndpointConfig],
        notes_language: &str,
        mut on_status: F,
    ) -> Result<DirectAudioOutput>
    where
        F: FnMut(&str),
    {
        let wav_bytes = std::fs::read(wav_path)
            .with_context(|| format!("Gagal membaca file rekaman {:?}", wav_path))?;
        if wav_bytes.len() <= 44 {
            return Err(anyhow!("File rekaman audio kosong."));
        }

        let audio_endpoints: Vec<&ApiEndpointConfig> =
            endpoints.iter().filter(|e| e.enabled).collect();

        if audio_endpoints.is_empty() {
            return Err(anyhow!(
                "Belum ada koneksi API yang aktif. Tambahkan API Key di tab Pengaturan AI."
            ));
        }

        let audio_b64 = base64::engine::general_purpose::STANDARD.encode(&wav_bytes);
        let mut errors = Vec::new();

        for (idx, ep) in audio_endpoints.iter().enumerate() {
            on_status(&format!(
                "Mengirim rekaman & merapikan notulensi via {}...",
                ep.name
            ));

            let api_key = match endpoint_key(ep) {
                Ok(k) => k,
                Err(e) => {
                    errors.push(e.to_string());
                    continue;
                }
            };

            let call_res = match ep.format {
                ApiFormat::Gemini => {
                    self.call_gemini_audio(ep, &api_key, title, &audio_b64, bookmarks, notes_language)
                        .await
                }
                ApiFormat::OpenaiCompatible => {
                    self.call_openai_compat_audio(ep, &api_key, title, &audio_b64, bookmarks, notes_language)
                        .await
                }
            };

            // An unreadable answer also moves on to the next endpoint.
            let parsed = call_res
                .map_err(anyhow::Error::from)
                .and_then(|raw| parse_direct_audio_output(&raw, &ep.name));
            match parsed {
                Ok(output) => return Ok(output),
                Err(err) => {
                    errors.push(format!("{}: {}", ep.name, err));
                    if let Some(next) = audio_endpoints.get(idx + 1) {
                        on_status(&format!(
                            "{} gagal ({}), beralih ke {}...",
                            ep.name, err, next.name
                        ));
                    }
                }
            }
        }

        Err(anyhow!(
            "Gagal merapikan rekaman audio ({}). Periksa API key / model di tab Pengaturan AI.",
            errors.join(" | ")
        ))
    }

    /// Summarize a meeting transcript using the user's configured API endpoints
    /// with Auto-Fallback Chain and Map-Reduce Chunking for long meetings.
    pub async fn summarize_with_fallback<F>(
        &self,
        title: &str,
        segments: &[TranscriptSegment],
        bookmarks: &[Bookmark],
        endpoints: &[ApiEndpointConfig],
        notes_language: &str,
        mut on_status: F,
    ) -> Result<GeneratedNotes>
    where
        F: FnMut(&str),
    {
        if segments.is_empty() {
            return Err(anyhow!(
                "Transkrip kosong. Rekam rapat atau tempel transkrip terlebih dahulu."
            ));
        }

        let enabled: Vec<&ApiEndpointConfig> = endpoints.iter().filter(|p| p.enabled).collect();
        if enabled.is_empty() {
            return Err(anyhow!(
                "Belum ada koneksi API yang aktif. Tambahkan API key Anda di tab Pengaturan AI, atau gunakan 'Salin Transkrip + Prompt'."
            ));
        }

        let mut errors: Vec<String> = Vec::new();

        for (idx, ep) in enabled.iter().enumerate() {
            on_status(&format!("Merapikan notulensi via {}...", ep.name));

            match self
                .summarize_with_endpoint(ep, title, segments, bookmarks, notes_language, &mut on_status)
                .await
            {
                Ok(notes) => return Ok(notes),
                Err(err) => {
                    let msg = format!("{}: {}", ep.name, err);
                    tracing::warn!("Endpoint failed: {}", msg);
                    errors.push(msg);

                    if let Some(next) = enabled.get(idx + 1) {
                        let reason = match err {
                            ProviderError::RateLimited(_) => "limit (429)",
                            ProviderError::MissingApiKey(_) => "belum ada API key",
                            _ => "gagal merespons",
                        };
                        on_status(&format!(
                            "{} {}, beralih ke {}...",
                            ep.name, reason, next.name
                        ));
                    }
                }
            }
        }

        Err(anyhow!(
            "Semua koneksi API gagal ({}). Gunakan tombol darurat 'Salin Transkrip + Prompt'.",
            errors.join(" | ")
        ))
    }

    /// Verify a configured endpoint + API key by sending a tiny test prompt.
    pub async fn test_endpoint(&self, ep: &ApiEndpointConfig) -> Result<String> {
        let api_key = endpoint_key(ep)?;

        let reply = self
            .call_once(
                ep,
                &api_key,
                "Jawab singkat saja.",
                "Balas dengan kata: OK",
                false,
            )
            .await
            .map_err(|e| anyhow!("{}", e))?;

        let trimmed: String = reply.trim().chars().take(60).collect();
        Ok(format!("Terhubung ke {} ({}): {}", ep.name, ep.model, trimmed))
    }

    async fn summarize_with_endpoint<F>(
        &self,
        ep: &ApiEndpointConfig,
        title: &str,
        segments: &[TranscriptSegment],
        bookmarks: &[Bookmark],
        notes_language: &str,
        on_status: &mut F,
    ) -> std::result::Result<GeneratedNotes, ProviderError>
    where
        F: FnMut(&str),
    {
        let api_key = endpoint_key(ep)?;

        let lines = format_transcript_lines(segments);
        let total_chars: usize = lines.iter().map(|l| l.len() + 1).sum();

        let threshold = match ep.format {
            ApiFormat::Gemini => GEMINI_CHAR_THRESHOLD,
            ApiFormat::OpenaiCompatible => CHUNK_CHAR_THRESHOLD,
        };
        let raw_json_text = if total_chars > threshold {
            let chunks = chunk_transcript_lines(&lines, CHUNK_MAX_CHARS);
            let mut partials = Vec::with_capacity(chunks.len());

            for (i, chunk) in chunks.iter().enumerate() {
                on_status(&format!(
                    "Merangkum bagian {}/{} via {}...",
                    i + 1,
                    chunks.len(),
                    ep.name
                ));
                let prompt = map_chunk_prompt(i, chunks.len(), chunk, notes_language);
                let partial = self
                    .call_with_backoff(
                        ep,
                        &api_key,
                        "Anda adalah asisten notulis rapat yang merangkum potongan transkrip secara ringkas dan akurat.",
                        &prompt,
                        false,
                    )
                    .await?;
                partials.push(partial);

                if i + 1 < chunks.len() {
                    tokio::time::sleep(Duration::from_millis(650)).await;
                }
            }

            on_status(&format!("Menyatukan notulensi akhir via {}...", ep.name));
            let final_prompt = reduce_prompt(title, &partials, bookmarks);
            self.call_with_backoff(
                ep,
                &api_key,
                &system_prompt_structured(notes_language),
                &final_prompt,
                true,
            )
            .await?
        } else {
            let prompt = single_pass_prompt(title, segments, bookmarks);
            self.call_with_backoff(ep, &api_key, &system_prompt_structured(notes_language), &prompt, true)
                .await?
        };

        parse_structured_notes(&raw_json_text, &ep.name)
    }

    async fn call_with_backoff(
        &self,
        ep: &ApiEndpointConfig,
        api_key: &str,
        system: &str,
        user_prompt: &str,
        expect_json: bool,
    ) -> std::result::Result<String, ProviderError> {
        let mut attempt = 0u32;
        loop {
            match self
                .call_once(ep, api_key, system, user_prompt, expect_json)
                .await
            {
                Ok(text) => return Ok(text),
                Err(ProviderError::RateLimited(code)) => {
                    return Err(ProviderError::RateLimited(code));
                }
                Err(_err) if attempt < 1 => {
                    attempt += 1;
                    tokio::time::sleep(Duration::from_millis(800 * (1u64 << attempt))).await;
                }
                Err(err) => return Err(err),
            }
        }
    }

    async fn call_once(
        &self,
        ep: &ApiEndpointConfig,
        api_key: &str,
        system: &str,
        user_prompt: &str,
        expect_json: bool,
    ) -> std::result::Result<String, ProviderError> {
        match ep.format {
            ApiFormat::Gemini => {
                self.call_gemini_text(ep, api_key, system, user_prompt, expect_json)
                    .await
            }
            ApiFormat::OpenaiCompatible => {
                self.call_openai_compat(ep, api_key, system, user_prompt, expect_json)
                    .await
            }
        }
    }

    async fn call_gemini_text(
        &self,
        ep: &ApiEndpointConfig,
        api_key: &str,
        system: &str,
        user_prompt: &str,
        expect_json: bool,
    ) -> std::result::Result<String, ProviderError> {
        let base = ep.base_url.trim().trim_end_matches('/');
        let url = format!("{}/models/{}:generateContent", base, ep.model.trim());

        let mut gen_cfg = json!({ "temperature": 0.2 });
        if expect_json {
            gen_cfg["responseMimeType"] = json!("application/json");
        }

        let body = json!({
            "systemInstruction": {
                "parts": [{ "text": system }]
            },
            "contents": [{
                "role": "user",
                "parts": [{ "text": user_prompt }]
            }],
            "generationConfig": gen_cfg
        });

        let resp = self
            .http
            .post(&url)
            .header("x-goog-api-key", api_key)
            .json(&body)
            .send()
            .await
            .map_err(|e| ProviderError::Transport(e.to_string()))?;

        let status = resp.status();
        let text = resp
            .text()
            .await
            .map_err(|e| ProviderError::Transport(e.to_string()))?;
        check_http_status(status, &text)?;

        let v: serde_json::Value = serde_json::from_str(&text)
            .map_err(|e| ProviderError::InvalidResponse(e.to_string()))?;
        let out = v["candidates"][0]["content"]["parts"][0]["text"]
            .as_str()
            .ok_or_else(|| {
                ProviderError::InvalidResponse("Respons Gemini tidak berisi teks".into())
            })?;
        Ok(out.to_string())
    }

    async fn call_gemini_audio(
        &self,
        ep: &ApiEndpointConfig,
        api_key: &str,
        title: &str,
        audio_b64: &str,
        bookmarks: &[Bookmark],
        notes_language: &str,
    ) -> std::result::Result<String, ProviderError> {
        let base = ep.base_url.trim().trim_end_matches('/');
        let url = format!("{}/models/{}:generateContent", base, ep.model.trim());

        let prompt = format!(
            r#"Judul Rapat: {}

Momen yang Ditandai Pengguna:
{}

Dengarkan rekaman audio rapat terlampir lalu hasilkan JSON valid dengan struktur berikut:
{{
  "transcript": [
    {{ "start_ms": 0, "end_ms": 5000, "speaker": "you" | "other", "text": "Transkrip rapi segmen ini" }}
  ],
  "language": "Kode dua huruf bahasa notulensi, misalnya id atau es",
  "title": "Judul rapat 3-7 kata sesuai isinya",
  "brief": "Ringkasan singkat 2-4 kalimat padat mengenai inti rapat.",
  "decisions": ["Keputusan utama 1", "Keputusan utama 2"],
  "action_items": [
    {{ "task": "Tugas spesifik", "pic": "Nama PIC atau null", "due_date": "Tenggat atau null" }}
  ],
  "moments": [
    {{ "timestamp_ms": 0, "quote": "Kutipan penting", "note": "Penjelasan singkat" }}
  ]
}}

ATURAN: Jawab HANYA JSON valid, rapi, faktual, dan langsung siap dibagikan. "transcript" dan "quote" tetap dalam bahasa aslinya. Untuk isi lainnya: {}"#,
            title,
            format_bookmarks_block(bookmarks),
            writing_rule(notes_language)
        );

        let body = json!({
            "contents": [{
                "role": "user",
                "parts": [
                    { "text": prompt },
                    {
                        "inline_data": {
                            "mime_type": "audio/wav",
                            "data": audio_b64
                        }
                    }
                ]
            }],
            "generationConfig": {
                "temperature": 0.2,
                "responseMimeType": "application/json"
            }
        });

        let resp = self
            .http
            .post(&url)
            .header("x-goog-api-key", api_key)
            .json(&body)
            .send()
            .await
            .map_err(|e| ProviderError::Transport(e.to_string()))?;

        let status = resp.status();
        let text = resp
            .text()
            .await
            .map_err(|e| ProviderError::Transport(e.to_string()))?;
        check_http_status(status, &text)?;

        let v: serde_json::Value = serde_json::from_str(&text)
            .map_err(|e| ProviderError::InvalidResponse(e.to_string()))?;
        let out = v["candidates"][0]["content"]["parts"][0]["text"]
            .as_str()
            .ok_or_else(|| {
                ProviderError::InvalidResponse("Respons audio Gemini tidak berisi teks".into())
            })?;
        Ok(out.to_string())
    }

    async fn call_openai_compat(
        &self,
        ep: &ApiEndpointConfig,
        api_key: &str,
        system: &str,
        user_prompt: &str,
        expect_json: bool,
    ) -> std::result::Result<String, ProviderError> {
        let base = ep.base_url.trim().trim_end_matches('/');
        let url = if base.ends_with("/chat/completions") {
            base.to_string()
        } else {
            format!("{}/chat/completions", base)
        };

        let mut body = json!({
            "model": ep.model.trim(),
            "stream": false,
            "temperature": 0.2,
            "messages": [
                { "role": "system", "content": system },
                { "role": "user", "content": user_prompt }
            ]
        });
        if expect_json {
            body["response_format"] = json!({ "type": "json_object" });
        }

        let resp = self
            .http
            .post(&url)
            .headers(auth_headers(api_key))
            .header("HTTP-Referer", "https://notula.local")
            .header("X-Title", "Notula")
            .json(&body)
            .send()
            .await
            .map_err(|e| ProviderError::Transport(e.to_string()))?;

        let status = resp.status();
        let text = resp
            .text()
            .await
            .map_err(|e| ProviderError::Transport(e.to_string()))?;
        check_http_status(status, &text)?;

        extract_openai_content(&text)
    }

    async fn call_openai_compat_audio(
        &self,
        ep: &ApiEndpointConfig,
        api_key: &str,
        title: &str,
        audio_b64: &str,
        bookmarks: &[Bookmark],
        notes_language: &str,
    ) -> std::result::Result<String, ProviderError> {
        let base = ep.base_url.trim().trim_end_matches('/');
        let url = if base.ends_with("/chat/completions") {
            base.to_string()
        } else {
            format!("{}/chat/completions", base)
        };

        let prompt = format!(
            r#"Judul Rapat: {}

Momen yang Ditandai Pengguna:
{}

Dengarkan rekaman audio rapat terlampir lalu hasilkan JSON valid:
{{
  "transcript": [
    {{ "start_ms": 0, "end_ms": 5000, "speaker": "you" | "other", "text": "Transkrip rapi" }}
  ],
  "language": "Kode dua huruf bahasa notulensi, misalnya id atau es",
  "title": "Judul rapat 3-7 kata sesuai isinya",
  "brief": "Ringkasan singkat 2-4 kalimat padat mengenai inti rapat.",
  "decisions": ["Keputusan utama 1"],
  "action_items": [
    {{ "task": "Tugas spesifik", "pic": "Nama PIC atau null", "due_date": "Tenggat atau null" }}
  ],
  "moments": [
    {{ "timestamp_ms": 0, "quote": "Kutipan penting", "note": "Penjelasan singkat" }}
  ]
}}

ATURAN: Jawab HANYA JSON valid. "transcript" dan "quote" tetap dalam bahasa aslinya. Untuk isi lainnya: {}"#,
            title,
            format_bookmarks_block(bookmarks),
            writing_rule(notes_language)
        );

        let body = json!({
            "model": ep.model.trim(),
            "stream": false,
            "temperature": 0.2,
            "response_format": { "type": "json_object" },
            "messages": [{
                "role": "user",
                "content": [
                    { "type": "text", "text": prompt },
                    {
                        "type": "input_audio",
                        "input_audio": {
                            "data": audio_b64,
                            "format": "wav"
                        }
                    }
                ]
            }]
        });

        let resp = self
            .http
            .post(&url)
            .headers(auth_headers(api_key))
            .header("HTTP-Referer", "https://notula.local")
            .header("X-Title", "Notula")
            .json(&body)
            .send()
            .await
            .map_err(|e| ProviderError::Transport(e.to_string()))?;

        let status = resp.status();
        let text = resp
            .text()
            .await
            .map_err(|e| ProviderError::Transport(e.to_string()))?;
        check_http_status(status, &text)?;

        extract_openai_content(&text)
    }
}

/// True for servers on this computer, such as Ollama. They usually need no API key.
pub fn is_local_url(url: &str) -> bool {
    let rest = url.trim().split_once("://").map_or(url.trim(), |(_, r)| r);
    let host = rest.split(['/', '?']).next().unwrap_or_default();
    host == "[::1]"
        || host.starts_with("[::1]:")
        || matches!(host.split(':').next(), Some("localhost" | "127.0.0.1"))
}

fn endpoint_key(ep: &ApiEndpointConfig) -> std::result::Result<String, ProviderError> {
    match secrets::get_endpoint_api_key(&ep.id) {
        Ok(Some(k)) => Ok(k),
        _ if is_local_url(&ep.base_url) => Ok(String::new()),
        _ => Err(ProviderError::MissingApiKey(ep.name.clone())),
    }
}

fn auth_headers(api_key: &str) -> reqwest::header::HeaderMap {
    let mut headers = reqwest::header::HeaderMap::new();
    if let Ok(mut v) = format!("Bearer {api_key}").parse::<reqwest::header::HeaderValue>() {
        if !api_key.is_empty() {
            v.set_sensitive(true);
            headers.insert(reqwest::header::AUTHORIZATION, v);
        }
    }
    headers
}

/// Models sometimes write the word "null" instead of a JSON null.
fn meaningful(value: Option<String>) -> Option<String> {
    value.map(|s| s.trim().to_string()).filter(|s| {
        !s.is_empty() && !matches!(s.to_lowercase().as_str(), "null" | "none" | "-" | "n/a")
    })
}

fn check_http_status(status: StatusCode, body: &str) -> std::result::Result<(), ProviderError> {
    if status.is_success() {
        return Ok(());
    }
    if status == StatusCode::TOO_MANY_REQUESTS || status == StatusCode::PAYMENT_REQUIRED {
        return Err(ProviderError::RateLimited(status.as_u16()));
    }
    let snippet: String = body.chars().take(220).collect();
    Err(ProviderError::Transport(format!(
        "HTTP {}: {}",
        status.as_u16(),
        snippet
    )))
}

/// Extract assistant text from either a standard OpenAI JSON response OR an SSE stream (`data: {...}`)
/// or NDJSON response (commonly returned by local routers/proxies like 9Router).
pub fn extract_openai_content(raw: &str) -> std::result::Result<String, ProviderError> {
    let trimmed = raw.trim();

    // 1. Standard single JSON object
    if let Ok(v) = serde_json::from_str::<serde_json::Value>(trimmed) {
        if let Some(s) = v["choices"][0]["message"]["content"]
            .as_str()
            .filter(|s| !s.trim().is_empty())
        {
            return Ok(s.to_string());
        }
        if let Some(s) = v["choices"][0]["message"]["reasoning_content"]
            .as_str()
            .filter(|s| !s.trim().is_empty())
        {
            return Ok(s.to_string());
        }
        if let Some(err_msg) = v["error"]["message"].as_str() {
            return Err(ProviderError::Transport(err_msg.to_string()));
        }
    }

    // 2. SSE (`data: {...}`) or NDJSON chunked stream
    let mut assembled = String::new();
    let mut reasoning_fallback = String::new();

    for line in trimmed.lines() {
        let l = line.trim();
        if l.is_empty() || l.starts_with(':') {
            continue;
        }
        let payload = l.strip_prefix("data:").map(str::trim).unwrap_or(l);
        if payload == "[DONE]" {
            continue;
        }
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(payload) {
            if let Some(c) = v["choices"][0]["delta"]["content"].as_str() {
                assembled.push_str(c);
            } else if let Some(c) = v["choices"][0]["message"]["content"].as_str() {
                assembled.push_str(c);
            }
            if let Some(r) = v["choices"][0]["delta"]["reasoning_content"].as_str() {
                reasoning_fallback.push_str(r);
            }
        }
    }

    if !assembled.trim().is_empty() {
        return Ok(assembled);
    }
    if !reasoning_fallback.trim().is_empty() {
        return Ok(reasoning_fallback);
    }

    // 3. Multiple concatenated JSON objects without newlines (serde_json StreamDeserializer)
    let stream = serde_json::Deserializer::from_str(trimmed).into_iter::<serde_json::Value>();
    for item in stream.flatten() {
        if let Some(c) = item["choices"][0]["delta"]["content"]
            .as_str()
            .or_else(|| item["choices"][0]["message"]["content"].as_str())
        {
            assembled.push_str(c);
        }
    }
    if !assembled.trim().is_empty() {
        return Ok(assembled);
    }

    let preview: String = trimmed.chars().take(160).collect();
    Err(ProviderError::InvalidResponse(format!(
        "Tidak dapat membaca teks respons API: {}",
        preview
    )))
}

pub fn parse_structured_notes(
    raw: &str,
    provider_name: &str,
) -> std::result::Result<GeneratedNotes, ProviderError> {
    let cleaned = extract_json_object(raw);
    let parsed: RawLlmSummary = serde_json::from_str(cleaned)
        .map_err(|e| ProviderError::InvalidResponse(format!("JSON notulensi tidak valid: {}", e)))?;

    Ok(GeneratedNotes {
        title: meaningful(parsed.title),
        language: meaningful(parsed.language),
        brief: parsed.brief.trim().to_string(),
        decisions: parsed
            .decisions
            .into_iter()
            .map(|d| d.trim().to_string())
            .filter(|d| !d.is_empty())
            .collect(),
        action_items: parsed
            .action_items
            .into_iter()
            .filter(|a| !a.task.trim().is_empty())
            .map(|a| NewActionItem {
                task: a.task.trim().to_string(),
                pic: meaningful(a.pic),
                due_date: meaningful(a.due_date),
                completed: false,
            })
            .collect(),
        moments: parsed
            .moments
            .into_iter()
            .filter(|m| !m.quote.trim().is_empty() || !m.note.trim().is_empty())
            .map(|m| BookmarkedMoment {
                timestamp_ms: m.timestamp_ms,
                quote: m.quote.trim().to_string(),
                note: m.note.trim().to_string(),
            })
            .collect(),
        provider_used: provider_name.to_string(),
    })
}

fn parse_direct_audio_output(raw: &str, provider_name: &str) -> Result<DirectAudioOutput> {
    let cleaned = extract_json_object(raw);
    let parsed: RawLlmSummary = serde_json::from_str(cleaned)
        .map_err(|e| anyhow!("JSON hasil audio tidak valid: {}", e))?;

    let segments = parsed
        .transcript
        .into_iter()
        .filter(|s| !s.text.trim().is_empty())
        .map(|s| NewTranscriptSegment {
            start_ms: s.start_ms,
            end_ms: s.end_ms.max(s.start_ms + 500),
            speaker: Speaker::from_str(&s.speaker),
            text: s.text.trim().to_string(),
        })
        .collect();

    let notes = GeneratedNotes {
        title: meaningful(parsed.title),
        language: meaningful(parsed.language),
        brief: parsed.brief.trim().to_string(),
        decisions: parsed
            .decisions
            .into_iter()
            .map(|d| d.trim().to_string())
            .filter(|d| !d.is_empty())
            .collect(),
        action_items: parsed
            .action_items
            .into_iter()
            .filter(|a| !a.task.trim().is_empty())
            .map(|a| NewActionItem {
                task: a.task.trim().to_string(),
                pic: meaningful(a.pic),
                due_date: meaningful(a.due_date),
                completed: false,
            })
            .collect(),
        moments: parsed
            .moments
            .into_iter()
            .filter(|m| !m.quote.trim().is_empty() || !m.note.trim().is_empty())
            .map(|m| BookmarkedMoment {
                timestamp_ms: m.timestamp_ms,
                quote: m.quote.trim().to_string(),
                note: m.note.trim().to_string(),
            })
            .collect(),
        provider_used: provider_name.to_string(),
    };

    Ok(DirectAudioOutput { segments, notes })
}

fn extract_json_object(raw: &str) -> &str {
    let trimmed = raw.trim();
    if let Some(start) = trimmed.find('{') {
        if let Some(end) = trimmed.rfind('}') {
            if end >= start {
                return &trimmed[start..=end];
            }
        }
    }
    trimmed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_structured_notes_strips_markdown_fences() {
        let raw = r#"```json
        {
          "brief": "Rapat membahas rilis v1.0 Notula minggu depan.",
          "decisions": ["Rilis beta internal hari Kamis"],
          "action_items": [
            { "task": "Finalisasi installer Windows", "pic": "Andi", "due_date": "Rabu" }
          ],
          "moments": [
            { "timestamp_ms": 65000, "quote": "Target RAM di bawah 45 MB", "note": "Target performa" }
          ]
        }
        ```"#;

        let parsed = parse_structured_notes(raw, "Gemini").unwrap();
        assert_eq!(parsed.provider_used, "Gemini");
        assert_eq!(parsed.decisions.len(), 1);
        assert_eq!(parsed.action_items[0].pic.as_deref(), Some("Andi"));
        assert_eq!(parsed.moments[0].timestamp_ms, 65000);
    }

    #[test]
    fn test_extract_openai_content_handles_sse_and_concat_json() {
        let sse = "data: {\"choices\":[{\"delta\":{\"content\":\"O\"}}]}\n\ndata: {\"choices\":[{\"delta\":{\"content\":\"K\"}}]}\n\ndata: [DONE]\n";
        assert_eq!(extract_openai_content(sse).unwrap(), "OK");

        let concat = "{\"choices\":[{\"delta\":{\"content\":\"Ha\"}}]} {\"choices\":[{\"delta\":{\"content\":\"lo\"}}]}";
        assert_eq!(extract_openai_content(concat).unwrap(), "Halo");
    }

    #[test]
    fn local_servers_need_no_key() {
        for url in ["http://localhost:11434/v1", "http://127.0.0.1:20128", "http://[::1]:80/v1"] {
            assert!(is_local_url(url), "{url}");
        }
        for url in ["https://api.groq.com/openai/v1", "https://localhost.evil.com/v1"] {
            assert!(!is_local_url(url), "{url}");
        }
    }

    #[test]
    fn the_word_null_is_not_a_person() {
        let raw = r#"{"title":"Rilis v1","brief":"b","action_items":[{"task":"t","pic":"null","due_date":"Jumat"}]}"#;
        let notes = parse_structured_notes(raw, "x").unwrap();
        assert_eq!(notes.title.as_deref(), Some("Rilis v1"));
        assert_eq!(notes.action_items[0].pic, None);
        assert_eq!(notes.action_items[0].due_date.as_deref(), Some("Jumat"));
    }
}
