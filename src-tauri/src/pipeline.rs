use crate::commands::{err_str, AppState, PipelineStatusEvent};
use crate::whisper_models::locate;
use notula_audio::read_wav_f32;
use notula_llm::{is_local_url, resolve_notes_language, stt_model_problem, transcribe_via_whisper_api, GeneratedNotes};
use notula_store::{
    secrets, AppSettings, Meeting, MeetingDetail, MeetingStatus, MeetingSummary,
    NewTranscriptSegment, SttConfig, SttMode,
};
use notula_stt::{assign_speakers, clean_segments, transcribe_local, TranscribeRequest};
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use tauri::{AppHandle, Emitter, State};

/// The transcript is always worth showing, even when a later step failed.
#[derive(Debug, Clone, Serialize)]
pub struct ProcessOutcome {
    detail: MeetingDetail,
    /// What did not go as planned, in words the user can act on.
    warning: Option<String>,
}

const NO_SPEECH: &str =
    "Tidak ada suara orang di rekaman ini. Cek mikrofon yang dipilih di Setelan Suara Windows.";
const NO_ENDPOINT: &str =
    "Transkrip sudah siap. Untuk menyusun notulensi, tambahkan koneksi AI di Pengaturan.";

/// Allows one transcription or summary at a time, and releases the slot when dropped.
struct Job<'a>(&'a AppState);

impl<'a> Job<'a> {
    fn start(state: &'a AppState) -> Result<Self, String> {
        if state.processing.swap(true, Ordering::SeqCst) {
            return Err("Masih ada rapat lain yang sedang diproses.".into());
        }
        state.cancel_processing.store(false, Ordering::SeqCst);
        Ok(Self(state))
    }
}

impl Drop for Job<'_> {
    fn drop(&mut self) {
        self.0.processing.store(false, Ordering::SeqCst);
    }
}

#[tauri::command]
pub fn cancel_processing(state: State<'_, AppState>) {
    state.cancel_processing.store(true, Ordering::SeqCst);
}

/// Recording to transcript to notes. The transcript is saved before any summary is attempted.
#[tauri::command]
pub async fn process_recording_now(
    app: AppHandle,
    state: State<'_, AppState>,
    meeting_id: String,
) -> Result<ProcessOutcome, String> {
    let state = state.inner();
    let _job = Job::start(state)?;
    let detail = load(state, &meeting_id)?;
    let settings = state.store.get_settings().map_err(err_str)?;
    let wav = detail
        .meeting
        .audio_path
        .as_deref()
        .map(PathBuf::from)
        .filter(|p| p.exists())
        .ok_or("File audio rapat ini sudah tidak ada.")?;

    let mut notes_done = false;
    let mut warnings: Vec<String> = Vec::new();
    let result = transcribe(&app, state, &settings, &detail, &wav, &mut notes_done, &mut warnings);
    if let Err(e) = result.await {
        let _ = state
            .store
            .update_meeting_status(&meeting_id, detail.meeting.status, None);
        return Err(e);
    }
    maybe_cleanup_wav(state, &settings, &detail.meeting, &wav);

    if !notes_done {
        if settings.endpoints.iter().any(|e| e.enabled) {
            if let Err(e) = summarize(&app, state, &meeting_id).await {
                warnings.push(format!("Transkrip tersimpan, tetapi notulensi gagal. {e}"));
            }
        } else {
            warnings.push(NO_ENDPOINT.into());
        }
    }
    Ok(ProcessOutcome {
        detail: load(state, &meeting_id)?,
        warning: (!warnings.is_empty()).then(|| warnings.join(" ")),
    })
}

async fn transcribe(
    app: &AppHandle,
    state: &AppState,
    settings: &AppSettings,
    detail: &MeetingDetail,
    wav: &Path,
    notes_done: &mut bool,
    warnings: &mut Vec<String>,
) -> Result<(), String> {
    let id = detail.meeting.id.as_str();
    let _ = state
        .store
        .update_meeting_status(id, MeetingStatus::Transcribing, None);
    let report = |pct: u8, msg: &str| emit(app, id, "transcribing", Some(pct), msg);

    let segments = match settings.stt.mode {
        SttMode::DirectMultimodal => {
            let mut output = state
                .llm
                .process_audio_recording(
                    &detail.meeting.title,
                    wav,
                    &detail.bookmarks,
                    &settings.endpoints,
                    &settings.notes_language,
                    |msg| emit(app, id, "summarizing", None, msg),
                )
                .await
                .map_err(err_str)?;
            refine_speakers(&mut output.segments, &detail.meeting);
            if !output.segments.is_empty() {
                state
                    .store
                    .save_transcript(id, &output.segments)
                    .map_err(err_str)?;
            }
            save_notes(state, settings, &detail.meeting, &output.notes)?;
            *notes_done = true;
            return Ok(());
        }
        SttMode::WhisperLocal => {
            run_local(app, state, settings, &detail.meeting, wav).await?
        }
        SttMode::WhisperApi => {
            let cancel = &state.cancel_processing;
            match transcribe_via_whisper_api(wav, &settings.stt, cancel, report).await {
                Ok(mut segs) => {
                    refine_speakers(&mut segs, &detail.meeting);
                    segs
                }
                Err(e) if cancel.load(Ordering::SeqCst) => return Err(err_str(e)),
                // Falling back from the cloud to this computer never exposes more data.
                Err(e) if locate(&state.data_dir, settings).ready() => {
                    warnings.push(format!("{e} Transkrip dibuat dengan Whisper lokal."));
                    run_local(app, state, settings, &detail.meeting, wav).await?
                }
                Err(e) => return Err(err_str(e)),
            }
        }
    };

    let segments = clean_segments(segments);
    if segments.is_empty() {
        return Err(NO_SPEECH.into());
    }
    state.store.save_transcript(id, &segments).map_err(err_str)
}

async fn run_local(
    app: &AppHandle,
    state: &AppState,
    settings: &AppSettings,
    meeting: &Meeting,
    wav: &Path,
) -> Result<Vec<NewTranscriptSegment>, String> {
    let found = locate(&state.data_dir, settings);
    let req = TranscribeRequest {
        mixed_wav_path: wav.to_path_buf(),
        mic_wav_path: meeting.mic_wav_path.as_deref().map(PathBuf::from),
        loopback_wav_path: meeting.loopback_wav_path.as_deref().map(PathBuf::from),
        model_path: found
            .model
            .ok_or("Belum ada model Whisper di komputer ini. Unduh satu di Pengaturan.")?,
        whisper_cli_path: found.cli,
        language: settings.stt.language.clone(),
        vocabulary: settings.stt.vocabulary.clone(),
        cancel: state.cancel_processing.clone(),
    };
    let (app, id) = (app.clone(), meeting.id.clone());
    tokio::task::spawn_blocking(move || {
        transcribe_local(&req, |pct, msg| emit(&app, &id, "transcribing", Some(pct), msg))
    })
    .await
    .map_err(err_str)?
    .map_err(err_str)
}

/// Write the notes again from the saved transcript.
#[tauri::command]
pub async fn summarize_meeting(
    app: AppHandle,
    state: State<'_, AppState>,
    meeting_id: String,
) -> Result<MeetingDetail, String> {
    let state = state.inner();
    let _job = Job::start(state)?;
    summarize(&app, state, &meeting_id).await?;
    load(state, &meeting_id)
}

async fn summarize(app: &AppHandle, state: &AppState, meeting_id: &str) -> Result<(), String> {
    let detail = load(state, meeting_id)?;
    if detail.segments.is_empty() {
        return Err("Belum ada transkrip untuk disusun.".into());
    }
    let settings = state.store.get_settings().map_err(err_str)?;
    let _ = state
        .store
        .update_meeting_status(meeting_id, MeetingStatus::Summarizing, None);

    let request = state.llm.summarize_with_fallback(
        &detail.meeting.title,
        &detail.segments,
        &detail.bookmarks,
        &settings.endpoints,
        &settings.notes_language,
        |msg| emit(app, meeting_id, "summarizing", None, msg),
    );
    let cancelled = async {
        while !state.cancel_processing.load(Ordering::Relaxed) {
            tokio::time::sleep(std::time::Duration::from_millis(150)).await;
        }
    };
    let result = tokio::select! {
        r = request => r.map_err(err_str),
        _ = cancelled => Err("Penyusunan notulensi dibatalkan.".to_string()),
    };
    match result {
        Ok(notes) => save_notes(state, &settings, &detail.meeting, &notes).map(|_| ()),
        Err(e) => {
            let status = if detail.summary.is_some() {
                MeetingStatus::Completed
            } else {
                MeetingStatus::Transcribed
            };
            let _ = state.store.update_meeting_status(meeting_id, status, None);
            Err(e)
        }
    }
}

fn save_notes(
    state: &AppState,
    settings: &AppSettings,
    meeting: &Meeting,
    notes: &GeneratedNotes,
) -> Result<MeetingSummary, String> {
    let language = resolve_notes_language(
        &settings.notes_language,
        notes.language.as_deref(),
        &settings.stt.language,
    );
    let summary = state
        .store
        .save_summary(
            &meeting.id,
            &notes.brief,
            &notes.decisions,
            &notes.moments,
            &notes.action_items,
            &notes.provider_used,
            Some(&language),
        )
        .map_err(err_str)?;
    if let Some(title) = notes.title.as_deref().filter(|_| is_default_title(&meeting.title)) {
        let title: String = title.chars().take(90).collect();
        let _ = state.store.update_meeting_title(&meeting.id, &title);
    }
    Ok(summary)
}

/// "Rapat 05 Dec 2026, 18:56": the name given before anyone knew what the meeting was about.
fn is_default_title(title: &str) -> bool {
    title.strip_prefix("Rapat ").is_some_and(|date| {
        chrono::NaiveDateTime::parse_from_str(date.trim(), "%d %b %Y, %H:%M").is_ok()
    })
}

#[derive(Debug, Clone, Serialize)]
pub struct SttReadiness {
    ready: bool,
    message: Option<String>,
}

/// Checked before recording, so a wrong setting is found before the meeting and not after it.
#[tauri::command]
pub fn check_stt(state: State<'_, AppState>) -> Result<SttReadiness, String> {
    let settings = state.store.get_settings().map_err(err_str)?;
    let local = locate(&state.data_dir, &settings);
    let stt = &settings.stt;
    let problem = match stt.mode {
        SttMode::WhisperLocal => (!local.ready()).then(|| {
            if local.cli.is_none() {
                "Transkripsi belum dipasang. Unduh model ringan atau sambungkan API key di Pengaturan.".to_string()
            } else {
                "Belum ada model transkripsi di komputer ini.".to_string()
            }
        }),
        SttMode::WhisperApi => {
            if stt.api_base_url.trim().is_empty() || stt.api_model.trim().is_empty() {
                Some("API transkripsi belum diisi.".to_string())
            } else if !has_stt_key(stt) {
                Some("API key transkripsi belum dipasang.".to_string())
            } else {
                stt_model_problem(&stt.api_model)
            }
        }
        SttMode::DirectMultimodal => (!settings.endpoints.iter().any(|e| e.enabled))
            .then(|| "Belum ada koneksi AI yang aktif.".to_string()),
    };
    let covered = stt.mode == SttMode::WhisperApi && local.ready();
    Ok(SttReadiness {
        ready: problem.is_none() || covered,
        message: problem.map(|p| {
            if covered {
                format!("{p} Sementara ini dipakai Whisper lokal.")
            } else {
                p
            }
        }),
    })
}

fn has_stt_key(stt: &SttConfig) -> bool {
    let saved = match stt.key_id.as_deref() {
        Some(id) => secrets::has_endpoint_api_key(id),
        None => secrets::has_stt_api_key(),
    };
    saved || is_local_url(&stt.api_base_url)
}

fn emit(app: &AppHandle, meeting_id: &str, stage: &str, progress: Option<u8>, message: &str) {
    let _ = app.emit(
        "pipeline-status",
        PipelineStatusEvent {
            meeting_id: meeting_id.to_string(),
            stage: stage.to_string(),
            progress,
            message: message.to_string(),
        },
    );
}

fn load(state: &AppState, meeting_id: &str) -> Result<MeetingDetail, String> {
    state
        .store
        .get_meeting_detail(meeting_id)
        .map_err(err_str)?
        .ok_or_else(|| "Rapat tidak ditemukan.".to_string())
}

fn refine_speakers(segments: &mut [NewTranscriptSegment], meeting: &Meeting) {
    let read = |p: &Option<String>| {
        p.as_deref()
            .and_then(|p| read_wav_f32(Path::new(p)).ok().map(|(s, _)| s))
    };
    if let (Some(mic), Some(lb)) = (read(&meeting.mic_wav_path), read(&meeting.loopback_wav_path)) {
        assign_speakers(segments, Some(&mic), Some(&lb), 16_000);
    }
}

fn maybe_cleanup_wav(state: &AppState, settings: &AppSettings, meeting: &Meeting, wav: &Path) {
    if !settings.auto_delete_wav {
        return;
    }
    let _ = std::fs::remove_file(wav);
    for p in [&meeting.mic_wav_path, &meeting.loopback_wav_path].into_iter().flatten() {
        let _ = std::fs::remove_file(p);
    }
    let _ = state.store.clear_meeting_audio_paths(&meeting.id);
}

#[cfg(test)]
mod tests {
    use super::is_default_title;

    #[test]
    fn only_untouched_titles_are_replaced() {
        assert!(is_default_title("Rapat 05 Dec 2026, 18:56"));
        assert!(!is_default_title("Rapat anggaran"));
        assert!(!is_default_title("Rapat 05 Dec 2026, 18:56 dengan klien"));
    }
}
