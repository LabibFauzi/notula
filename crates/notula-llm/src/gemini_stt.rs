//! Google's transcription model speaks its own format instead of `/audio/transcriptions`.

use crate::languages::google_code;
use anyhow::{Context, Result};
use base64::Engine;
use notula_store::{NewTranscriptSegment, Speaker, SttConfig};
use serde_json::{json, Value};

/// Requests may be 20 MB including the base64 overhead: about 7 minutes of 16 kHz WAV.
pub const MAX_CHUNK_MS: u64 = 7 * 60 * 1000;
/// A pause this long starts a new line in the transcript.
const PAUSE_MS: u64 = 700;
const MAX_LINE_MS: u64 = 15_000;

pub fn is_google(base_url: &str) -> bool {
    base_url.contains("generativelanguage.googleapis.com") && !base_url.contains("/openai")
}

pub fn request_body(cfg: &SttConfig, wav: &[u8], with_vocabulary: bool) -> Value {
    // Empty means: detect it.
    let languages: Vec<&str> = google_code(&cfg.language).into_iter().collect();
    let mut transcription = json!({
        "language_codes": languages,
        "mode": { "type": "verbatim", "timestamp_granularities": ["word"] },
    });
    let vocabulary: Vec<&str> = cfg
        .vocabulary
        .split(',')
        .map(str::trim)
        .filter(|w| !w.is_empty())
        .collect();
    if with_vocabulary && !vocabulary.is_empty() {
        transcription["custom_vocabulary"] = json!(vocabulary);
    }
    json!({
        "model": cfg.api_model.trim(),
        "input": [{
            "type": "audio",
            "mime_type": "audio/wav",
            "data": base64::engine::general_purpose::STANDARD.encode(wav),
        }],
        "generation_config": { "transcription_config": transcription },
    })
}

struct Word {
    start_ms: u64,
    end_ms: u64,
    from: usize,
    to: usize,
}

/// `duration_ms` is used when the answer has no word times.
pub fn parse_response(raw: &str, duration_ms: u64) -> Result<Vec<NewTranscriptSegment>> {
    let v: Value = serde_json::from_str(raw).context("Respons transkripsi Google tidak bisa dibaca")?;
    let mut out = Vec::new();
    let blocks = v["steps"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|step| step["content"].as_array())
        .flatten();
    for block in blocks {
        let Some(text) = block["text"].as_str().filter(|t| !t.trim().is_empty()) else {
            continue;
        };
        let words: Vec<Word> = block["annotations"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(word)
            .collect();
        if words.is_empty() {
            out.push(segment(0, duration_ms.max(1_000), text));
        } else {
            out.extend(lines(text, &words));
        }
    }
    Ok(out)
}

fn word(a: &Value) -> Option<Word> {
    let ms = |v: &Value| {
        let secs: f64 = v.as_str()?.trim_end_matches('s').parse().ok()?;
        Some((secs.max(0.0) * 1000.0) as u64)
    };
    Some(Word {
        start_ms: ms(&a["start_offset"])?,
        end_ms: ms(&a["end_offset"])?,
        from: a["start_index"].as_u64().unwrap_or(0) as usize,
        to: a["end_index"].as_u64()? as usize,
    })
}

/// Join words into readable lines, broken at pauses and at the end of sentences.
fn lines(text: &str, words: &[Word]) -> Vec<NewTranscriptSegment> {
    let mut out = Vec::new();
    let mut first = 0;
    for i in 0..words.len() {
        let next = words.get(i + 1);
        // Up to the next word, so punctuation after this one is kept.
        let to = next.map_or(text.len(), |n| n.from.max(words[i].to));
        let tail = text.get(words[i].from..to).unwrap_or_default().trim_end();
        let long = words[i].end_ms.saturating_sub(words[first].start_ms);
        let ends = next.is_none_or(|n| n.start_ms.saturating_sub(words[i].end_ms) >= PAUSE_MS)
            || long >= MAX_LINE_MS
            || (long >= 2_000 && tail.ends_with(['.', '?', '!']));
        if !ends {
            continue;
        }
        if let Some(line) = text.get(words[first].from..to).filter(|l| !l.trim().is_empty()) {
            out.push(segment(words[first].start_ms, words[i].end_ms, line));
        }
        first = i + 1;
    }
    out
}

fn segment(start_ms: u64, end_ms: u64, text: &str) -> NewTranscriptSegment {
    NewTranscriptSegment {
        start_ms,
        end_ms: end_ms.max(start_ms + 300),
        speaker: Speaker::Unknown,
        text: text.split_whitespace().collect::<Vec<_>>().join(" "),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_become_lines_with_times_and_punctuation() {
        let text = "Halo semua. Kita mulai café, ya.";
        let mut from = 0;
        let mut annotations = Vec::new();
        for (word, start, end) in [
            ("Halo", 0.1, 0.4),
            ("semua", 0.5, 0.9),
            ("Kita", 2.0, 2.2),
            ("mulai", 2.3, 2.6),
            ("café", 2.7, 3.0),
            ("ya", 3.1, 3.3),
        ] {
            let at = from + text[from..].find(word).unwrap();
            from = at + word.len();
            annotations.push(json!({
                "type": "word_info", "text": word,
                "start_offset": format!("{start:.3}s"), "end_offset": format!("{end:.3}s"),
                "start_index": at, "end_index": from,
            }));
        }
        let raw = json!({ "steps": [{ "type": "model_output",
            "content": [{ "type": "text", "text": text, "annotations": annotations }] }] });
        let segs = parse_response(&raw.to_string(), 4_000).unwrap();
        let got: Vec<_> = segs.iter().map(|s| (s.start_ms, s.end_ms, s.text.as_str())).collect();
        assert_eq!(got, [(100, 900, "Halo semua."), (2000, 3300, "Kita mulai café, ya.")]);
    }

    #[test]
    fn text_without_word_times_is_kept() {
        let raw = r#"{"steps":[{"content":[{"type":"text","text":"Halo"}]}]}"#;
        let segs = parse_response(raw, 5_000).unwrap();
        assert_eq!((segs[0].end_ms, segs[0].text.as_str()), (5_000, "Halo"));
        assert!(parse_response(r#"{"steps":[]}"#, 5_000).unwrap().is_empty());
    }

    #[test]
    fn only_the_native_google_address_uses_this_format() {
        assert!(is_google("https://generativelanguage.googleapis.com/v1beta"));
        assert!(!is_google("https://generativelanguage.googleapis.com/v1beta/openai"));
        assert!(!is_google("https://api.groq.com/openai/v1"));
    }
}
