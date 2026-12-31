pub mod align;
pub mod recorder;
pub mod resample;
pub mod speech;
pub mod vad;
pub mod wav;

pub use align::ChannelAligner;
pub use recorder::{
    inspect_audio_devices, ActiveRecorder, AudioDeviceInfo, AudioLevels, RecordingResult,
};
pub use resample::{downmix_to_mono, StreamResampler, TARGET_SAMPLE_RATE};
pub use speech::{speech_chunks, SpeechChunk};
pub use vad::{compute_rms, detect_speech_regions, window_rms, SpeechRegion, VadConfig};
pub use wav::{append_pcm16, read_wav_f32, wav_duration_ms, wav_envelope};
