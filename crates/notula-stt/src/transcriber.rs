use crate::speaker::assign_speakers;
use anyhow::{anyhow, Context, Result};
use notula_audio::{read_wav_f32, TARGET_SAMPLE_RATE};
use notula_store::{NewTranscriptSegment, Speaker};
use serde::Deserialize;
#[cfg(feature = "whisper-native")]
use std::path::Path;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

#[cfg(not(feature = "whisper-native"))]
use notula_audio::{speech_chunks, SpeechChunk};
#[cfg(feature = "whisper-native")]
use notula_audio::{detect_speech_regions, SpeechRegion, VadConfig};

/// Error text used when the user stops a transcription.
const CANCELLED: &str = "Transkripsi dibatalkan.";

#[derive(Debug, Clone)]
pub struct TranscribeRequest {
    pub mixed_wav_path: PathBuf,
    pub mic_wav_path: Option<PathBuf>,
    pub loopback_wav_path: Option<PathBuf>,
    pub model_path: PathBuf,
    pub whisper_cli_path: Option<PathBuf>,
    /// ISO language code (`"id"`, `"en"`, or `"auto"` for Indoglish auto-detection).
    pub language: String,
    /// Names and terms to spell correctly, comma separated.
    pub vocabulary: String,
    pub cancel: Arc<AtomicBool>,
}

/// Transcribe a meeting offline and label who spoke. Returns no segments if nobody spoke.
/// Uses native `whisper-rs` when built with `--features whisper-native`, otherwise the
/// `whisper-cli` binary from whisper.cpp.
pub fn transcribe_local<F>(
    req: &TranscribeRequest,
    mut on_progress: F,
) -> Result<Vec<NewTranscriptSegment>>
where
    F: FnMut(u8, &str),
{
    if !req.model_path.exists() {
        return Err(anyhow!(
            "Model Whisper tidak ditemukan di {}. Unduh atau pilih model di Pengaturan.",
            req.model_path.display()
        ));
    }

    on_progress(0, "Mencari bagian yang berisi suara");
    let (samples, sample_rate) = read_wav_f32(&req.mixed_wav_path)?;
    if samples.is_empty() {
        return Err(anyhow!("File audio kosong, tidak ada suara yang direkam."));
    }
    if sample_rate != TARGET_SAMPLE_RATE {
        return Err(anyhow!("Rekaman harus 16 kHz, file ini {sample_rate} Hz."));
    }

    #[cfg(feature = "whisper-native")]
    let mut segments = {
        let regions = detect_speech_regions(&samples, &VadConfig::adaptive(&samples));
        transcribe_with_whisper_rs(
            &samples,
            sample_rate,
            &regions,
            &req.model_path,
            &req.language,
            &mut on_progress,
        )?
    };
    #[cfg(not(feature = "whisper-native"))]
    let mut segments = {
        // One chunk, so the model is loaded only once.
        const WHOLE_DAY_MS: u64 = 24 * 60 * 60 * 1000;
        let mut out = Vec::new();
        for chunk in speech_chunks(&samples, WHOLE_DAY_MS) {
            out.extend(transcribe_with_whisper_cli(req, &chunk, &mut on_progress)?);
        }
        out
    };
    drop(samples);

    let read = |p: &Option<PathBuf>| {
        p.as_deref()
            .and_then(|p| read_wav_f32(p).ok().map(|(s, _)| s))
    };
    let (mic, loopback) = (read(&req.mic_wav_path), read(&req.loopback_wav_path));
    assign_speakers(&mut segments, mic.as_deref(), loopback.as_deref(), sample_rate);
    Ok(segments)
}

#[cfg(feature = "whisper-native")]
fn transcribe_with_whisper_rs<F>(
    samples: &[f32],
    sample_rate: u32,
    regions: &[SpeechRegion],
    model_path: &Path,
    language: &str,
    on_progress: &mut F,
) -> Result<Vec<NewTranscriptSegment>>
where
    F: FnMut(u8, &str),
{
    use whisper_rs::{FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters};

    if !model_path.exists() {
        return Err(anyhow!(
            "Model Whisper tidak ditemukan di {:?}. Unduh atau pilih model di Pengaturan.",
            model_path
        ));
    }

    let ctx = WhisperContext::new_with_params(
        model_path.to_string_lossy().as_ref(),
        WhisperContextParameters::default(),
    )
    .context("Gagal memuat model Whisper lokal")?;

    let mut state = ctx
        .create_state()
        .context("Gagal membuat Whisper inference state")?;

    let mut out = Vec::new();
    let total = regions.len().max(1);

    for (idx, region) in regions.iter().enumerate() {
        let pct = 20 + ((idx * 70) / total) as u8;
        on_progress(
            pct,
            &format!("Mentranskripsi lokal ({}%)...", pct),
        );

        let start_idx = ((region.start_ms * sample_rate as u64) / 1000) as usize;
        let end_idx = (((region.end_ms * sample_rate as u64) / 1000) as usize).min(samples.len());
        if start_idx >= end_idx {
            continue;
        }

        let mut params = FullParams::new(SamplingStrategy::Greedy { best_of: 1 });
        if language == "auto" {
            params.set_language(None);
        } else {
            params.set_language(Some(language));
        }
        params.set_print_special(false);
        params.set_print_progress(false);
        params.set_print_realtime(false);
        params.set_print_timestamps(false);

        state
            .full(params, &samples[start_idx..end_idx])
            .context("Whisper gagal memproses segmen audio")?;

        let num_segs = state.full_n_segments().unwrap_or(0);
        for i in 0..num_segs {
            if let Ok(text) = state.full_get_segment_text(i) {
                let cleaned = text.trim();
                if cleaned.is_empty() {
                    continue;
                }
                let t0_ms = (state.full_get_segment_t0(i).unwrap_or(0) as u64) * 10;
                let t1_ms = (state.full_get_segment_t1(i).unwrap_or(0) as u64) * 10;
                out.push(NewTranscriptSegment {
                    start_ms: region.start_ms + t0_ms,
                    end_ms: region.start_ms + t1_ms.max(t0_ms + 200),
                    speaker: Speaker::Unknown,
                    text: cleaned.to_string(),
                });
            }
        }
    }

    Ok(out)
}

/// More threads did not help when measured on a 2P+8E laptop CPU (41 s of speech: 7.3 s with 4
/// threads, 8.5 s with 10), and 4 leaves the PC usable meanwhile.
#[cfg(not(feature = "whisper-native"))]
const MAX_THREADS: usize = 4;

#[cfg(not(feature = "whisper-native"))]
fn transcribe_with_whisper_cli<F>(
    req: &TranscribeRequest,
    chunk: &SpeechChunk,
    on_progress: &mut F,
) -> Result<Vec<NewTranscriptSegment>>
where
    F: FnMut(u8, &str),
{
    use std::io::{BufRead, BufReader};
    use std::process::{Command, Stdio};

    let cli = req
        .whisper_cli_path
        .clone()
        .unwrap_or_else(|| PathBuf::from("whisper-cli"));
    let speech_wav = TempFile(req.mixed_wav_path.with_extension("speech.wav"));
    let out_prefix = req.mixed_wav_path.with_extension("whisper");
    let out_json = TempFile(PathBuf::from(format!("{}.json", out_prefix.display())));
    chunk.write_wav(&speech_wav.0)?;

    let mut cmd = Command::new(&cli);
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        const BELOW_NORMAL_PRIORITY_CLASS: u32 = 0x0000_4000;
        cmd.creation_flags(CREATE_NO_WINDOW | BELOW_NORMAL_PRIORITY_CLASS);
    }
    cmd.arg("-m").arg(&req.model_path);
    cmd.arg("-f").arg(&speech_wav.0);
    cmd.args(["-l", &req.language]);
    let threads = std::thread::available_parallelism().map_or(MAX_THREADS, |n| n.get().min(MAX_THREADS));
    cmd.args(["-t", &threads.to_string()]);
    cmd.args(["-sns", "-pp", "-oj"]).arg("-of").arg(&out_prefix);
    let vocabulary = req.vocabulary.trim();
    if !vocabulary.is_empty() {
        cmd.args(["--prompt", vocabulary, "--carry-initial-prompt"]);
    }

    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .with_context(|| {
            format!(
                "Tidak bisa menjalankan {}. Atur lokasi whisper-cli.exe di Pengaturan.",
                cli.display()
            )
        })?;
    let stderr = child.stderr.take().context("stderr whisper-cli")?;

    // whisper-cli can be silent for minutes, so a separate thread watches for "cancel".
    let finished = Arc::new(AtomicBool::new(false));
    let watcher = {
        let (finished, cancel) = (finished.clone(), req.cancel.clone());
        std::thread::spawn(move || loop {
            if cancel.load(Ordering::Relaxed) {
                let _ = child.kill();
            }
            match child.try_wait() {
                Ok(Some(status)) => return Ok(status),
                Err(e) => return Err(e),
                Ok(None) if finished.load(Ordering::Relaxed) => return child.wait(),
                Ok(None) => std::thread::sleep(std::time::Duration::from_millis(100)),
            }
        })
    };

    on_progress(1, "Memuat model Whisper");
    let mut last_line = String::new();
    for line in BufReader::new(stderr).split(b'\n').map_while(|l| l.ok()) {
        let line = String::from_utf8_lossy(&line);
        if let Some(pct) = parse_progress(&line) {
            on_progress(pct.clamp(1, 99), "Mentranskripsi di komputer ini");
        } else if !line.trim().is_empty() {
            last_line = line.trim().to_string();
        }
    }
    finished.store(true, Ordering::Relaxed);
    let status = watcher
        .join()
        .map_err(|_| anyhow!("Pengawas whisper-cli berhenti mendadak"))??;

    if req.cancel.load(Ordering::Relaxed) {
        return Err(anyhow!(CANCELLED));
    }
    if !status.success() {
        return Err(anyhow!("whisper-cli gagal ({status}): {last_line}"));
    }

    // Lossy: whisper.cpp can split a multi-byte character across two segments.
    let raw = std::fs::read(&out_json.0)
        .with_context(|| format!("whisper-cli tidak menghasilkan {}", out_json.0.display()))?;
    let mut segments = parse_whisper_cli_json(&String::from_utf8_lossy(&raw))?;
    for seg in &mut segments {
        (seg.start_ms, seg.end_ms) = chunk.to_source_range(seg.start_ms, seg.end_ms);
    }
    Ok(segments)
}

/// Deletes the file when dropped, including on errors and cancellation.
#[cfg(not(feature = "whisper-native"))]
struct TempFile(PathBuf);

#[cfg(not(feature = "whisper-native"))]
impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn parse_progress(line: &str) -> Option<u8> {
    let (_, rest) = line.split_once("progress =")?;
    rest.trim().trim_end_matches('%').trim().parse().ok()
}

#[derive(Debug, Deserialize)]
struct WhisperCliJson {
    transcription: Vec<WhisperCliItem>,
}

#[derive(Debug, Deserialize)]
struct WhisperCliItem {
    offsets: WhisperCliOffsets,
    text: String,
}

#[derive(Debug, Deserialize)]
struct WhisperCliOffsets {
    from: u64,
    to: u64,
}

pub fn parse_whisper_cli_json(raw: &str) -> Result<Vec<NewTranscriptSegment>> {
    let parsed: WhisperCliJson =
        serde_json::from_str(raw).context("Format JSON output whisper-cli tidak valid")?;
    let mut out = Vec::with_capacity(parsed.transcription.len());
    for item in parsed.transcription {
        let text = item.text.trim();
        if text.is_empty() {
            continue;
        }
        out.push(NewTranscriptSegment {
            start_ms: item.offsets.from,
            end_ms: item.offsets.to,
            speaker: Speaker::Unknown,
            text: text.to_string(),
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_whisper_cli_json() {
        let json = r#"{
            "transcription": [
                { "offsets": { "from": 0, "to": 3200 }, "text": " Selamat pagi semua." },
                { "offsets": { "from": 3400, "to": 6800 }, "text": " Kita review roadmap Q4." }
            ]
        }"#;
        let segs = parse_whisper_cli_json(json).unwrap();
        assert_eq!(segs.len(), 2);
        assert_eq!(segs[0].text, "Selamat pagi semua.");
        assert_eq!(segs[1].start_ms, 3400);
    }

    #[test]
    fn reads_whisper_progress_lines() {
        let line = "whisper_print_progress_callback: progress =  45%";
        assert_eq!(parse_progress(line), Some(45));
        assert_eq!(parse_progress("whisper_init_state: compute buffer"), None);
    }
}
