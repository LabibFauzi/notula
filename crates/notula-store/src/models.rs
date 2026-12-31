use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecordingMode {
    Online,
    InPerson,
}

impl RecordingMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            RecordingMode::Online => "online",
            RecordingMode::InPerson => "in_person",
        }
    }

    pub fn from_str(s: &str) -> Self {
        match s {
            "in_person" => RecordingMode::InPerson,
            _ => RecordingMode::Online,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MeetingStatus {
    Recording,
    Recorded,
    Transcribing,
    Transcribed,
    Summarizing,
    Completed,
    Failed,
}

impl MeetingStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            MeetingStatus::Recording => "recording",
            MeetingStatus::Recorded => "recorded",
            MeetingStatus::Transcribing => "transcribing",
            MeetingStatus::Transcribed => "transcribed",
            MeetingStatus::Summarizing => "summarizing",
            MeetingStatus::Completed => "completed",
            MeetingStatus::Failed => "failed",
        }
    }

    pub fn from_str(s: &str) -> Self {
        match s {
            "recording" => MeetingStatus::Recording,
            "recorded" => MeetingStatus::Recorded,
            "transcribing" => MeetingStatus::Transcribing,
            "transcribed" => MeetingStatus::Transcribed,
            "summarizing" => MeetingStatus::Summarizing,
            "completed" => MeetingStatus::Completed,
            "failed" => MeetingStatus::Failed,
            _ => MeetingStatus::Recorded,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Speaker {
    You,
    Other,
    Unknown,
}

impl Speaker {
    pub fn label_id(&self) -> &'static str {
        match self {
            Speaker::You => "Anda",
            Speaker::Other => "Peserta Lain",
            Speaker::Unknown => "Pembicara",
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Speaker::You => "you",
            Speaker::Other => "other",
            Speaker::Unknown => "unknown",
        }
    }

    pub fn from_str(s: &str) -> Self {
        match s {
            "you" | "Anda" => Speaker::You,
            "other" | "Peserta Lain" => Speaker::Other,
            _ => Speaker::Unknown,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Meeting {
    pub id: String,
    pub title: String,
    pub mode: RecordingMode,
    pub status: MeetingStatus,
    pub duration_ms: u64,
    pub audio_path: Option<String>,
    pub mic_wav_path: Option<String>,
    pub loopback_wav_path: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TranscriptSegment {
    pub id: i64,
    pub meeting_id: String,
    pub start_ms: u64,
    pub end_ms: u64,
    pub speaker: Speaker,
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NewTranscriptSegment {
    pub start_ms: u64,
    pub end_ms: u64,
    pub speaker: Speaker,
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Bookmark {
    pub id: i64,
    pub meeting_id: String,
    pub timestamp_ms: u64,
    pub label: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BookmarkedMoment {
    pub timestamp_ms: u64,
    pub quote: String,
    pub note: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MeetingSummary {
    pub meeting_id: String,
    pub brief: String,
    pub decisions: Vec<String>,
    pub moments: Vec<BookmarkedMoment>,
    pub provider_used: String,
    pub updated_at: String,
    /// Two-letter code. Older notes have none and are Indonesian.
    pub language: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ActionItem {
    pub id: i64,
    pub meeting_id: String,
    pub task: String,
    pub pic: Option<String>,
    pub due_date: Option<String>,
    pub completed: bool,
    pub sort_order: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NewActionItem {
    pub task: String,
    pub pic: Option<String>,
    pub due_date: Option<String>,
    pub completed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MeetingDetail {
    pub meeting: Meeting,
    pub summary: Option<MeetingSummary>,
    pub action_items: Vec<ActionItem>,
    pub segments: Vec<TranscriptSegment>,
    pub bookmarks: Vec<Bookmark>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchResult {
    pub meeting_id: String,
    pub title: String,
    pub created_at: String,
    pub duration_ms: u64,
    pub snippet: String,
}

/// Wire protocol format for any user-added API key endpoint.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApiFormat {
    /// Google Gemini REST API (`.../models/{model}:generateContent`). Supports direct audio WAV + text.
    Gemini,
    /// Standard OpenAI-compatible API (`.../chat/completions`). Works with Groq, OpenRouter, OpenAI, DeepSeek, custom proxies, etc.
    OpenaiCompatible,
}

/// A user-defined API connection. Nothing is hardcoded or pre-forced at startup.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApiEndpointConfig {
    pub id: String,
    pub name: String,
    pub format: ApiFormat,
    pub base_url: String,
    pub model: String,
    pub enabled: bool,
}

/// How recorded `.wav` audio is converted to text before being tidied up by ANY LLM.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SttMode {
    /// Transcribe via OpenAI-compatible `/audio/transcriptions` (e.g. Groq Whisper, OpenAI Whisper, custom proxy).
    WhisperApi,
    /// Transcribe 100% offline via local `whisper-cli` (whisper.cpp) + GGML model.
    WhisperLocal,
    /// Send `.wav` directly to a multimodal LLM (e.g. Gemini Native) without a separate STT step.
    DirectMultimodal,
}

impl Default for SttMode {
    fn default() -> Self {
        SttMode::WhisperLocal
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SttConfig {
    #[serde(default)]
    pub mode: SttMode,
    #[serde(default)]
    pub api_base_url: String,
    #[serde(default)]
    pub api_model: String,
    #[serde(default = "default_stt_lang")]
    pub language: String,
    #[serde(default)]
    pub local_model_path: Option<String>,
    #[serde(default)]
    pub local_cli_path: Option<String>,
    /// Names and terms the transcriber should spell correctly, comma separated.
    #[serde(default)]
    pub vocabulary: String,
    /// Reuse the key saved for this endpoint, so one key covers transcription and notes.
    #[serde(default)]
    pub key_id: Option<String>,
}

fn default_stt_lang() -> String {
    "id".to_string()
}

impl Default for SttConfig {
    fn default() -> Self {
        Self {
            mode: SttMode::WhisperLocal,
            api_base_url: String::new(),
            api_model: String::new(),
            language: "id".to_string(),
            local_model_path: None,
            local_cli_path: None,
            vocabulary: String::new(),
            key_id: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppSettings {
    /// Ordered list of user-configured API endpoints (used as an auto-fallback chain).
    /// Starts empty so the user freely chooses their own provider, base URL, model, and API key.
    #[serde(default)]
    pub endpoints: Vec<ApiEndpointConfig>,
    #[serde(default)]
    pub stt: SttConfig,
    #[serde(default)]
    pub auto_delete_wav: bool,
    /// Transcribe and write the notes as soon as a recording stops.
    #[serde(default)]
    pub auto_process: bool,
    #[serde(default = "default_theme")]
    pub theme: String,
    /// Two-letter code, or "same" for the language of the meeting.
    #[serde(default = "default_notes_lang")]
    pub notes_language: String,
}

fn default_notes_lang() -> String {
    "id".to_string()
}

fn default_theme() -> String {
    "system".to_string()
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            endpoints: Vec::new(),
            stt: SttConfig::default(),
            auto_delete_wav: false,
            auto_process: false,
            theme: "system".to_string(),
            notes_language: default_notes_lang(),
        }
    }
}
