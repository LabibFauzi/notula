use crate::client::is_local_url;
use crate::gemini_stt;
use anyhow::{anyhow, Context, Result};
use notula_audio::{read_wav_f32, speech_chunks};
use notula_store::{secrets, NewTranscriptSegment, Speaker, SttConfig};
use reqwest::{multipart, Client, RequestBuilder, StatusCode};
use serde::Deserialize;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// 10 minutes of 16 kHz WAV is about 19 MB, under the 25 MB cap of Groq (free tier) and OpenAI.
const MAX_CHUNK_MS: u64 = 10 * 60 * 1000;

#[derive(Debug, Deserialize)]
struct WhisperVerboseResponse {
    #[serde(default)]
    text: String,
    #[serde(default)]
    segments: Vec<WhisperVerboseSegment>,
}

#[derive(Debug, Deserialize)]
struct WhisperVerboseSegment {
    #[serde(default)]
    start: f64,
    #[serde(default)]
    end: f64,
    #[serde(default)]
    text: String,
}

/// Why this model cannot transcribe audio, if its name gives that away.
pub fn stt_model_problem(model: &str) -> Option<String> {
    let m = model.to_lowercase();
    const SPEECH: &[&str] = &[
        "whisper", "transcri", "scribe", "voxtral", "parakeet", "canary", "asr", "speech", "stt",
        "nova", "audio",
    ];
    if m.trim().is_empty() || SPEECH.iter().any(|k| m.contains(k)) {
        return None;
    }
    Some(format!(
        "\"{}\" adalah model teks, bukan model transkripsi. Pakai misalnya whisper-large-v3-turbo.",
        model.trim()
    ))
}

/// Transcribe a recording with Google or any OpenAI-compatible `/audio/transcriptions` API.
/// Silence is removed and long meetings are sent in parts. Returns no segments if nobody spoke.
pub async fn transcribe_via_whisper_api<F>(
    wav_path: &Path,
    cfg: &SttConfig,
    cancel: &AtomicBool,
    mut on_progress: F,
) -> Result<Vec<NewTranscriptSegment>>
where
    F: FnMut(u8, &str),
{
    let base = cfg.api_base_url.trim().trim_end_matches('/');
    let model = cfg.api_model.trim();
    if base.is_empty() || model.is_empty() {
        return Err(anyhow!("Alamat API atau nama model transkripsi belum diisi di Pengaturan."));
    }
    if let Some(problem) = stt_model_problem(model) {
        return Err(anyhow!(problem));
    }

    let api_key = match cfg.key_id.as_deref() {
        Some(id) => secrets::get_endpoint_api_key(id)?,
        None => secrets::get_stt_api_key()?,
    }
    .unwrap_or_default();
    if api_key.is_empty() && !is_local_url(base) {
        return Err(anyhow!("API key transkripsi belum disimpan di Pengaturan."));
    }

    on_progress(0, "Mencari bagian yang berisi suara");
    let path = wav_path.to_path_buf();
    let google = gemini_stt::is_google(base);
    let max_chunk_ms = if google { gemini_stt::MAX_CHUNK_MS } else { MAX_CHUNK_MS };
    let chunks = tokio::task::spawn_blocking(move || -> Result<_> {
        let (samples, _) = read_wav_f32(&path)?;
        Ok(speech_chunks(&samples, max_chunk_ms))
    })
    .await??;

    let url = if google {
        format!("{base}/interactions")
    } else if base.ends_with("/audio/transcriptions") {
        base.to_string()
    } else {
        format!("{}/audio/transcriptions", base)
    };
    let client = Client::builder().timeout(Duration::from_secs(300)).build()?;
    let mut out = Vec::new();

    for (i, chunk) in chunks.iter().enumerate() {
        let pct = (i * 100 / chunks.len()).max(1) as u8;
        on_progress(
            pct,
            &format!("Mentranskripsi bagian {} dari {} lewat {}", i + 1, chunks.len(), model),
        );
        let wav = chunk.wav_bytes()?;
        let request = async {
            if google {
                send_to_google(&client, &url, &api_key, cfg, &wav).await
            } else {
                send_with_retry(&url, || upload(&client, &url, &api_key, cfg, &wav)).await
            }
        };
        let body = tokio::select! {
            r = request => r?,
            _ = cancelled(cancel) => return Err(anyhow!("Transkripsi dibatalkan.")),
        };
        let segments = if google {
            gemini_stt::parse_response(&body, chunk.duration_ms())?
        } else {
            parse_whisper_api_response(&body, chunk.duration_ms())?
        };
        for mut seg in segments {
            (seg.start_ms, seg.end_ms) = chunk.to_source_range(seg.start_ms, seg.end_ms);
            out.push(seg);
        }
    }
    Ok(out)
}

async fn cancelled(flag: &AtomicBool) {
    while !flag.load(Ordering::Relaxed) {
        tokio::time::sleep(Duration::from_millis(150)).await;
    }
}

fn upload(
    client: &Client,
    url: &str,
    api_key: &str,
    cfg: &SttConfig,
    wav: &[u8],
) -> Result<RequestBuilder> {
    let file = multipart::Part::bytes(wav.to_vec())
        .file_name("recording.wav")
        .mime_str("audio/wav")?;
    let mut form = multipart::Form::new()
        .part("file", file)
        .text("model", cfg.api_model.trim().to_string())
        .text("response_format", "verbose_json");
    let lang = cfg.language.trim();
    if !lang.is_empty() && lang != "auto" {
        form = form.text("language", lang.to_string());
    }
    let vocabulary = cfg.vocabulary.trim();
    if !vocabulary.is_empty() {
        form = form.text("prompt", vocabulary.to_string());
    }
    let req = client.post(url).multipart(form);
    Ok(if api_key.is_empty() { req } else { req.bearer_auth(api_key) })
}

async fn send_to_google(
    client: &Client,
    url: &str,
    api_key: &str,
    cfg: &SttConfig,
    wav: &[u8],
) -> Result<String> {
    let send = |with_vocabulary: bool| {
        let body = gemini_stt::request_body(cfg, wav, with_vocabulary);
        send_with_retry(url, move || {
            Ok(client.post(url).header("x-goog-api-key", api_key).json(&body))
        })
    };
    let first = send(true).await;
    let rejected = matches!(&first, Err(e) if e.to_string().contains("(HTTP 400)"));
    // Some versions refuse custom words together with word times. The times matter more.
    if rejected && !cfg.vocabulary.trim().is_empty() {
        return send(false).await;
    }
    first
}

async fn send_with_retry(url: &str, build: impl Fn() -> Result<RequestBuilder>) -> Result<String> {
    let mut retried = false;
    loop {
        let resp = build()?
            .send()
            .await
            .with_context(|| format!("Tidak bisa menghubungi {}", url))?;

        let status = resp.status();
        let wait = resp
            .headers()
            .get("retry-after")
            .and_then(|v| v.to_str().ok()?.parse::<u64>().ok());
        let body = resp.text().await?;
        if status.is_success() {
            return Ok(body);
        }
        // Short per-minute limits clear on their own. Hourly ones do not, so let the caller move on.
        let brief = wait.is_none_or(|s| s <= 60);
        let transient = status == StatusCode::TOO_MANY_REQUESTS || status.is_server_error();
        if transient && brief && !retried {
            retried = true;
            tokio::time::sleep(Duration::from_secs(wait.unwrap_or(5))).await;
            continue;
        }
        if status == StatusCode::TOO_MANY_REQUESTS {
            return Err(anyhow!("Kuota API transkripsi sedang habis (HTTP 429)."));
        }
        let preview: String = body.chars().take(240).collect();
        return Err(anyhow!("API transkripsi menolak (HTTP {}): {}", status.as_u16(), preview));
    }
}

/// `duration_ms` is used when the server returns text without timestamps.
pub fn parse_whisper_api_response(raw: &str, duration_ms: u64) -> Result<Vec<NewTranscriptSegment>> {
    let parsed: WhisperVerboseResponse =
        serde_json::from_str(raw).context("Respons API transkripsi tidak bisa dibaca")?;

    if !parsed.segments.is_empty() {
        return Ok(parsed
            .segments
            .into_iter()
            .filter(|s| !s.text.trim().is_empty())
            .map(|s| {
                let start_ms = (s.start.max(0.0) * 1000.0) as u64;
                NewTranscriptSegment {
                    start_ms,
                    end_ms: ((s.end.max(s.start) * 1000.0) as u64).max(start_ms + 300),
                    speaker: Speaker::Unknown,
                    text: s.text.trim().to_string(),
                }
            })
            .collect());
    }

    let text = parsed.text.trim();
    if text.is_empty() {
        return Ok(Vec::new());
    }
    Ok(vec![NewTranscriptSegment {
        start_ms: 0,
        end_ms: duration_ms.max(1_000),
        speaker: Speaker::Unknown,
        text: text.to_string(),
    }])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_whisper_verbose_json() {
        let raw = r#"{
            "text": "Halo semua. Kita mulai rapat.",
            "segments": [
                { "start": 0.0, "end": 2.4, "text": " Halo semua." },
                { "start": 2.6, "end": 5.1, "text": " Kita mulai rapat." }
            ]
        }"#;
        let segs = parse_whisper_api_response(raw, 5_100).unwrap();
        assert_eq!(segs.len(), 2);
        assert_eq!(segs[0].start_ms, 0);
        assert_eq!(segs[0].end_ms, 2400);
        assert_eq!(segs[1].text, "Kita mulai rapat.");
    }

    #[test]
    fn chat_models_are_caught_before_uploading() {
        assert!(stt_model_problem("nvidia/nvidia/nemotron-3-ultra-550b-a55b").is_some());
        for ok in ["whisper-large-v3-turbo", "gpt-4o-mini-transcribe", "scribe_v2", ""] {
            assert!(stt_model_problem(ok).is_none(), "{ok}");
        }
    }
}
