use crate::export;
use notula_audio::{
    append_pcm16, inspect_audio_devices, wav_duration_ms, wav_envelope, ActiveRecorder,
    AudioDeviceInfo, AudioLevels,
};
use notula_llm::{build_emergency_copy_prompt, SummarizerClient};
use notula_store::{
    secrets, ActionItem, ApiEndpointConfig, AppSettings, Bookmark, BookmarkedMoment, Meeting,
    MeetingDetail, MeetingStatus, NewActionItem, NewTranscriptSegment, RecordingMode, SearchResult,
    Speaker, Store,
};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Emitter, Manager, State};

pub struct RecordingSession {
    pub meeting_id: String,
    pub mode: RecordingMode,
    pub recorder: ActiveRecorder,
}

pub struct AppState {
    pub store: Arc<Store>,
    pub data_dir: PathBuf,
    pub active_recording: Mutex<Option<RecordingSession>>,
    pub llm: SummarizerClient,
    pub processing: AtomicBool,
    pub cancel_processing: Arc<AtomicBool>,
    pub downloading: AtomicBool,
    pub cancel_download: AtomicBool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecordingStatusPayload {
    pub is_recording: bool,
    pub meeting_id: Option<String>,
    pub mode: Option<RecordingMode>,
    pub levels: Option<AudioLevels>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PipelineStatusEvent {
    pub meeting_id: String,
    pub stage: String,
    pub progress: Option<u8>,
    pub message: String,
}

pub fn err_str(e: impl std::fmt::Display) -> String {
    e.to_string()
}

#[tauri::command]
pub fn get_audio_devices() -> AudioDeviceInfo {
    inspect_audio_devices()
}

#[tauri::command]
pub fn list_meetings(state: State<'_, AppState>) -> Result<Vec<Meeting>, String> {
    state.store.list_meetings().map_err(err_str)
}

#[tauri::command]
pub fn get_meeting_detail(
    state: State<'_, AppState>,
    meeting_id: String,
) -> Result<Option<MeetingDetail>, String> {
    state.store.get_meeting_detail(&meeting_id).map_err(err_str)
}

#[tauri::command]
pub fn create_blank_meeting(
    state: State<'_, AppState>,
    title: Option<String>,
    mode: RecordingMode,
) -> Result<Meeting, String> {
    state
        .store
        .create_meeting(title.as_deref(), mode, MeetingStatus::Recorded)
        .map_err(err_str)
}

#[tauri::command]
pub fn update_meeting_title(
    state: State<'_, AppState>,
    meeting_id: String,
    title: String,
) -> Result<(), String> {
    state
        .store
        .update_meeting_title(&meeting_id, &title)
        .map_err(err_str)
}

#[tauri::command]
pub fn delete_meeting(state: State<'_, AppState>, meeting_id: String) -> Result<(), String> {
    let recording = state.active_recording.lock().unwrap();
    if recording.as_ref().is_some_and(|r| r.meeting_id == meeting_id) {
        return Err("Hentikan rekaman dulu sebelum menghapus rapat ini.".into());
    }
    drop(recording);
    if let Ok(Some(m)) = state.store.get_meeting(&meeting_id) {
        for path_opt in [m.audio_path, m.mic_wav_path, m.loopback_wav_path] {
            if let Some(p) = path_opt {
                let _ = std::fs::remove_file(p);
            }
        }
    }
    // An import that failed halfway leaves a file no meeting points to yet.
    let _ = std::fs::remove_file(imported_wav_path(&state, &meeting_id));
    state.store.delete_meeting(&meeting_id).map_err(err_str)
}

#[tauri::command]
pub fn search_meetings(
    state: State<'_, AppState>,
    query: String,
) -> Result<Vec<SearchResult>, String> {
    state.store.search_meetings(&query, 40).map_err(err_str)
}

#[tauri::command]
pub fn check_recoverable_meetings(state: State<'_, AppState>) -> Result<Vec<Meeting>, String> {
    state.store.find_recoverable_meetings().map_err(err_str)
}

#[tauri::command]
pub fn recover_meeting(state: State<'_, AppState>, meeting_id: String) -> Result<Meeting, String> {
    let audio_dir = state.data_dir.join("recordings");
    let mixed = audio_dir.join(format!("{}_mixed_16k.wav", meeting_id));
    let mic = audio_dir.join(format!("{}_mic_16k.wav", meeting_id));
    let lb = audio_dir.join(format!("{}_loopback_16k.wav", meeting_id));

    let duration_ms = wav_duration_ms(&mixed).unwrap_or(0);

    state
        .store
        .update_meeting_audio_paths(
            &meeting_id,
            mixed.exists().then(|| mixed.to_string_lossy().to_string()).as_deref(),
            mic.exists().then(|| mic.to_string_lossy().to_string()).as_deref(),
            lb.exists().then(|| lb.to_string_lossy().to_string()).as_deref(),
            duration_ms,
        )
        .map_err(err_str)?;
    state
        .store
        .update_meeting_status(&meeting_id, MeetingStatus::Recorded, Some(duration_ms))
        .map_err(err_str)?;

    state
        .store
        .get_meeting(&meeting_id)
        .map_err(err_str)?
        .ok_or_else(|| "Rapat tidak ditemukan".to_string())
}

#[tauri::command]
pub fn start_recording(
    app: AppHandle,
    state: State<'_, AppState>,
    title: Option<String>,
    mode: RecordingMode,
) -> Result<Meeting, String> {
    let mut guard = state.active_recording.lock().unwrap();
    if guard.is_some() {
        return Err("Perekaman sedang berlangsung.".to_string());
    }

    let meeting = state
        .store
        .create_meeting(title.as_deref(), mode, MeetingStatus::Recording)
        .map_err(err_str)?;

    let audio_dir = state.data_dir.join("recordings");
    let recorder = match ActiveRecorder::start(&audio_dir, &meeting.id, mode) {
        Ok(rec) => rec,
        Err(err) => {
            let _ = state.store.delete_meeting(&meeting.id);
            return Err(err.to_string());
        }
    };

    *guard = Some(RecordingSession {
        meeting_id: meeting.id.clone(),
        mode,
        recorder,
    });

    let _ = app.emit(
        "recording-state-changed",
        RecordingStatusPayload {
            is_recording: true,
            meeting_id: Some(meeting.id.clone()),
            mode: Some(mode),
            levels: None,
        },
    );

    Ok(meeting)
}

/// Close the audio files and save where they are. Returns `None` if nothing was recording.
pub fn finalize_recording(state: &AppState) -> Result<Option<String>, String> {
    let Some(session) = state.active_recording.lock().unwrap().take() else {
        return Ok(None);
    };
    let res = session.recorder.stop().map_err(err_str)?;
    let text = |p: &Path| p.to_string_lossy().into_owned();
    state
        .store
        .update_meeting_audio_paths(
            &session.meeting_id,
            Some(&text(&res.mixed_wav_path)),
            Some(&text(&res.mic_wav_path)),
            res.loopback_wav_path.as_deref().map(text).as_deref(),
            res.duration_ms,
        )
        .map_err(err_str)?;
    state
        .store
        .update_meeting_status(
            &session.meeting_id,
            MeetingStatus::Recorded,
            Some(res.duration_ms),
        )
        .map_err(err_str)?;
    Ok(Some(session.meeting_id))
}

#[tauri::command(async)]
pub fn stop_recording(app: AppHandle, state: State<'_, AppState>) -> Result<Meeting, String> {
    let meeting_id =
        finalize_recording(&state)?.ok_or_else(|| "Tidak ada perekaman aktif.".to_string())?;

    if let Some(floating) = app.get_webview_window("floating") {
        let _ = floating.hide();
    }
    if let Some(main_win) = app.get_webview_window("main") {
        let _ = main_win.unminimize();
        let _ = main_win.show();
        let _ = main_win.set_focus();
    }

    let _ = app.emit(
        "recording-state-changed",
        RecordingStatusPayload {
            is_recording: false,
            meeting_id: Some(meeting_id.clone()),
            mode: None,
            levels: None,
        },
    );

    state
        .store
        .get_meeting(&meeting_id)
        .map_err(err_str)?
        .ok_or_else(|| "Rapat tidak ditemukan setelah berhenti".to_string())
}

#[tauri::command]
pub fn get_recording_status(state: State<'_, AppState>) -> RecordingStatusPayload {
    let guard = state.active_recording.lock().unwrap();
    match guard.as_ref() {
        Some(sess) => RecordingStatusPayload {
            is_recording: true,
            meeting_id: Some(sess.meeting_id.clone()),
            mode: Some(sess.mode),
            levels: Some(sess.recorder.levels()),
        },
        None => RecordingStatusPayload {
            is_recording: false,
            meeting_id: None,
            mode: None,
            levels: None,
        },
    }
}

#[tauri::command]
pub fn add_bookmark_now(
    app: AppHandle,
    state: State<'_, AppState>,
    label: Option<String>,
) -> Result<Bookmark, String> {
    let (meeting_id, timestamp_ms) = {
        let guard = state.active_recording.lock().unwrap();
        let sess = guard
            .as_ref()
            .ok_or_else(|| "Tidak sedang merekam.".to_string())?;
        (sess.meeting_id.clone(), sess.recorder.elapsed_ms())
    };
    let bm = state
        .store
        .add_bookmark(&meeting_id, timestamp_ms, label.as_deref())
        .map_err(err_str)?;
    let _ = app.emit("bookmark-added", &bm);
    Ok(bm)
}

#[tauri::command]
pub fn save_manual_transcript(
    state: State<'_, AppState>,
    meeting_id: String,
    segments: Vec<NewTranscriptSegment>,
) -> Result<(), String> {
    state
        .store
        .save_transcript(&meeting_id, &segments)
        .map_err(err_str)
}

/// Correct one transcript line: who spoke, or what was said.
#[tauri::command]
pub fn update_segment(
    state: State<'_, AppState>,
    segment_id: i64,
    speaker: Speaker,
    text: String,
) -> Result<(), String> {
    state
        .store
        .update_segment(segment_id, speaker, &text)
        .map_err(err_str)
}

/// Raw WAV bytes for the player.
#[tauri::command(async)]
pub fn read_audio(
    state: State<'_, AppState>,
    meeting_id: String,
) -> Result<tauri::ipc::Response, String> {
    let path = state
        .store
        .get_meeting(&meeting_id)
        .map_err(err_str)?
        .and_then(|m| m.audio_path)
        .ok_or("Rapat ini tidak punya audio.")?;
    std::fs::read(path)
        .map(tauri::ipc::Response::new)
        .map_err(|e| format!("Audio tidak bisa dibuka: {e}"))
}

#[derive(Debug, Clone, Serialize)]
pub struct Waveform {
    /// Your mic, or the whole recording when there is only one channel.
    mic: Vec<f32>,
    loopback: Option<Vec<f32>>,
}

#[tauri::command(async)]
pub fn get_waveform(
    state: State<'_, AppState>,
    meeting_id: String,
    buckets: usize,
) -> Result<Option<Waveform>, String> {
    let Some(m) = state.store.get_meeting(&meeting_id).map_err(err_str)? else {
        return Ok(None);
    };
    let envelope = |p: Option<String>| p.and_then(|p| wav_envelope(Path::new(&p), buckets).ok());
    let loopback = envelope(m.loopback_wav_path);
    Ok(envelope(m.mic_wav_path.or(m.audio_path)).map(|mic| Waveform { mic, loopback }))
}

fn imported_wav_path(state: &AppState, meeting_id: &str) -> PathBuf {
    state
        .data_dir
        .join("recordings")
        .join(format!("{meeting_id}_mixed_16k.wav"))
}

/// Receives decoded 16 kHz mono PCM from the UI, a few MB at a time.
#[tauri::command(async)]
pub fn import_audio_chunk(
    state: State<'_, AppState>,
    request: tauri::ipc::Request<'_>,
) -> Result<(), String> {
    let id = request
        .headers()
        .get("meeting-id")
        .and_then(|v| v.to_str().ok())
        .ok_or("Impor tanpa id rapat.")?;
    // Looking the id up first also keeps arbitrary text out of the file path.
    let meeting = state
        .store
        .get_meeting(id)
        .map_err(err_str)?
        .ok_or("Rapat tidak ditemukan.")?;
    if meeting.audio_path.is_some() {
        return Err("Rapat ini sudah punya audio.".into());
    }
    let tauri::ipc::InvokeBody::Raw(pcm) = request.body() else {
        return Err("Data audio tidak dikenali.".into());
    };
    let path = imported_wav_path(&state, &meeting.id);
    std::fs::create_dir_all(state.data_dir.join("recordings")).map_err(err_str)?;
    append_pcm16(&path, pcm).map_err(err_str)
}

#[tauri::command(async)]
pub fn finish_audio_import(
    state: State<'_, AppState>,
    meeting_id: String,
) -> Result<Meeting, String> {
    let path = imported_wav_path(&state, &meeting_id);
    let duration = wav_duration_ms(&path).map_err(err_str)?;
    state
        .store
        .update_meeting_audio_paths(&meeting_id, path.to_str(), None, None, duration)
        .map_err(err_str)?;
    state
        .store
        .get_meeting(&meeting_id)
        .map_err(err_str)?
        .ok_or_else(|| "Rapat tidak ditemukan.".to_string())
}

#[tauri::command]
pub fn update_summary_content(
    state: State<'_, AppState>,
    meeting_id: String,
    brief: String,
    decisions: Vec<String>,
    moments: Vec<BookmarkedMoment>,
) -> Result<(), String> {
    state
        .store
        .update_summary_content(&meeting_id, &brief, &decisions, &moments)
        .map_err(err_str)
}

#[tauri::command]
pub fn add_action_item(
    state: State<'_, AppState>,
    meeting_id: String,
    item: NewActionItem,
) -> Result<ActionItem, String> {
    state
        .store
        .add_action_item(&meeting_id, &item)
        .map_err(err_str)
}

#[tauri::command]
pub fn update_action_item(
    state: State<'_, AppState>,
    action_id: i64,
    task: String,
    pic: Option<String>,
    due_date: Option<String>,
) -> Result<(), String> {
    state
        .store
        .update_action_item(action_id, &task, pic.as_deref(), due_date.as_deref())
        .map_err(err_str)
}

#[tauri::command]
pub fn toggle_action_item(
    state: State<'_, AppState>,
    action_id: i64,
    completed: bool,
) -> Result<(), String> {
    state
        .store
        .toggle_action_item(action_id, completed)
        .map_err(err_str)
}

#[tauri::command]
pub fn delete_action_item(state: State<'_, AppState>, action_id: i64) -> Result<(), String> {
    state.store.delete_action_item(action_id).map_err(err_str)
}

#[tauri::command]
pub fn get_settings(state: State<'_, AppState>) -> Result<AppSettings, String> {
    state.store.get_settings().map_err(err_str)
}

#[tauri::command]
pub fn save_settings(state: State<'_, AppState>, settings: AppSettings) -> Result<(), String> {
    state.store.save_settings(&settings).map_err(err_str)
}

#[tauri::command]
pub fn set_endpoint_api_key(endpoint_id: String, api_key: String) -> Result<(), String> {
    secrets::set_endpoint_api_key(&endpoint_id, &api_key).map_err(err_str)
}

#[tauri::command]
pub fn delete_endpoint_api_key(endpoint_id: String) -> Result<(), String> {
    secrets::delete_endpoint_api_key(&endpoint_id).map_err(err_str)
}

#[tauri::command]
pub fn set_stt_api_key(api_key: String) -> Result<(), String> {
    secrets::set_stt_api_key(&api_key).map_err(err_str)
}

#[tauri::command]
pub fn delete_stt_api_key() -> Result<(), String> {
    secrets::delete_stt_api_key().map_err(err_str)
}

#[tauri::command]
pub fn has_stt_api_key() -> bool {
    secrets::has_stt_api_key()
}

#[tauri::command]
pub fn get_api_key_statuses(
    state: State<'_, AppState>,
) -> Result<HashMap<String, bool>, String> {
    let settings = state.store.get_settings().map_err(err_str)?;
    let mut map = HashMap::new();
    for ep in settings.endpoints {
        map.insert(ep.id.clone(), secrets::has_endpoint_api_key(&ep.id));
    }
    Ok(map)
}

#[tauri::command]
pub async fn test_endpoint_connection(
    state: State<'_, AppState>,
    endpoint: ApiEndpointConfig,
) -> Result<String, String> {
    state.llm.test_endpoint(&endpoint).await.map_err(err_str)
}

#[tauri::command]
pub fn get_export_whatsapp(
    state: State<'_, AppState>,
    meeting_id: String,
) -> Result<String, String> {
    let detail = state
        .store
        .get_meeting_detail(&meeting_id)
        .map_err(err_str)?
        .ok_or_else(|| "Rapat tidak ditemukan.".to_string())?;
    Ok(export::format_whatsapp(&detail))
}

#[tauri::command]
pub fn get_export_markdown(
    state: State<'_, AppState>,
    meeting_id: String,
) -> Result<String, String> {
    let detail = state
        .store
        .get_meeting_detail(&meeting_id)
        .map_err(err_str)?
        .ok_or_else(|| "Rapat tidak ditemukan.".to_string())?;
    Ok(export::format_markdown(&detail))
}

#[tauri::command]
pub fn get_emergency_prompt(
    state: State<'_, AppState>,
    meeting_id: String,
) -> Result<String, String> {
    let detail = state
        .store
        .get_meeting_detail(&meeting_id)
        .map_err(err_str)?
        .ok_or_else(|| "Rapat tidak ditemukan.".to_string())?;
    let settings = state.store.get_settings().map_err(err_str)?;
    Ok(build_emergency_copy_prompt(
        &detail.meeting.title,
        &detail.segments,
        &detail.bookmarks,
        &settings.notes_language,
    ))
}

#[tauri::command]
pub fn export_meeting_file(
    state: State<'_, AppState>,
    meeting_id: String,
    format: String,
    dest_path: String,
) -> Result<(), String> {
    let detail = state
        .store
        .get_meeting_detail(&meeting_id)
        .map_err(err_str)?
        .ok_or_else(|| "Rapat tidak ditemukan.".to_string())?;

    match format.as_str() {
        "md" => {
            let md = export::format_markdown(&detail);
            std::fs::write(&dest_path, md).map_err(err_str)
        }
        "docx" => {
            let bytes = export::export_docx_bytes(&detail).map_err(err_str)?;
            std::fs::write(&dest_path, bytes).map_err(err_str)
        }
        other => Err(format!("Format ekspor tidak didukung: {}", other)),
    }
}

#[tauri::command]
pub fn toggle_floating_bar(app: AppHandle, show_floating: bool) -> Result<(), String> {
    let main_win = app.get_webview_window("main");
    let floating = app.get_webview_window("floating");

    if show_floating {
        if let Some(m) = main_win {
            let _ = m.minimize();
        }
        if let Some(f) = floating {
            let _ = f.show();
            let _ = f.set_focus();
        }
    } else {
        if let Some(f) = floating {
            let _ = f.hide();
        }
        if let Some(m) = main_win {
            let _ = m.unminimize();
            let _ = m.show();
            let _ = m.set_focus();
        }
    }
    Ok(())
}
