pub mod client;
mod gemini_stt;
mod languages;
pub mod prompts;
pub mod stt_api;

pub use client::{
    extract_openai_content, is_local_url, parse_structured_notes, DirectAudioOutput, GeneratedNotes,
    ProviderError, SummarizerClient,
};
pub use languages::resolve_notes_language;
pub use prompts::{
    build_emergency_copy_prompt, chunk_transcript_lines, format_timestamp, format_transcript_lines,
};
pub use stt_api::{parse_whisper_api_response, stt_model_problem, transcribe_via_whisper_api};
