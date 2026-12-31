use serde::{Deserialize, Serialize};

/// Detected speech region in milliseconds within a 16kHz audio stream.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpeechRegion {
    pub start_ms: u64,
    pub end_ms: u64,
}

#[derive(Debug, Clone)]
pub struct VadConfig {
    pub sample_rate: u32,
    pub frame_ms: u32,
    /// RMS energy threshold (0.0..1.0) above which a frame counts as speech.
    pub energy_threshold: f32,
    /// Minimum duration of speech to keep a region (filters transient clicks).
    pub min_speech_ms: u64,
    /// Minimum continuous silence required to split two speech regions.
    pub min_silence_ms: u64,
    /// Extra padding kept before/after each speech region so words aren't clipped.
    pub padding_ms: u64,
}

impl Default for VadConfig {
    fn default() -> Self {
        Self {
            sample_rate: 16_000,
            frame_ms: 30,
            energy_threshold: 0.012,
            min_speech_ms: 250,
            min_silence_ms: 700,
            padding_ms: 180,
        }
    }
}

impl VadConfig {
    /// Fit the threshold to this recording. A fixed one misses quiet laptop mics entirely.
    pub fn adaptive(samples: &[f32]) -> Self {
        let cfg = Self::default();
        let frame_len = (cfg.sample_rate * cfg.frame_ms / 1000) as usize;
        let mut levels: Vec<f32> = samples.chunks(frame_len).map(compute_rms).collect();
        if levels.is_empty() {
            return cfg;
        }
        levels.sort_by(f32::total_cmp);
        let at = |p: f32| levels[((levels.len() - 1) as f32 * p) as usize];
        let (noise, loud) = (at(0.10), at(0.98));
        Self {
            energy_threshold: (noise * 3.0).max(loud * 0.08).clamp(0.0012, 0.012),
            ..cfg
        }
    }
}

/// Run energy-based Voice Activity Detection to remove long silences before Whisper.
pub fn detect_speech_regions(samples: &[f32], cfg: &VadConfig) -> Vec<SpeechRegion> {
    if samples.is_empty() {
        return Vec::new();
    }

    let frame_len = ((cfg.sample_rate as u64 * cfg.frame_ms as u64) / 1000).max(1) as usize;
    let total_ms = (samples.len() as u64 * 1000) / cfg.sample_rate.max(1) as u64;

    let mut raw_regions: Vec<SpeechRegion> = Vec::new();
    let mut in_speech = false;
    let mut region_start_ms = 0u64;
    let mut silence_acc_ms = 0u64;

    for (idx, frame) in samples.chunks(frame_len).enumerate() {
        let rms = compute_rms(frame);
        let frame_start_ms = (idx as u64 * cfg.frame_ms as u64).min(total_ms);
        let frame_end_ms = ((idx as u64 + 1) * cfg.frame_ms as u64).min(total_ms);

        if rms >= cfg.energy_threshold {
            if !in_speech {
                in_speech = true;
                region_start_ms = frame_start_ms;
            }
            silence_acc_ms = 0;
        } else if in_speech {
            silence_acc_ms += cfg.frame_ms as u64;
            if silence_acc_ms >= cfg.min_silence_ms {
                let end_ms = frame_end_ms.saturating_sub(silence_acc_ms);
                if end_ms.saturating_sub(region_start_ms) >= cfg.min_speech_ms {
                    raw_regions.push(SpeechRegion {
                        start_ms: region_start_ms.saturating_sub(cfg.padding_ms),
                        end_ms: (end_ms + cfg.padding_ms).min(total_ms),
                    });
                }
                in_speech = false;
                silence_acc_ms = 0;
            }
        }
    }

    if in_speech {
        let end_ms = total_ms.saturating_sub(silence_acc_ms);
        if end_ms.saturating_sub(region_start_ms) >= cfg.min_speech_ms {
            raw_regions.push(SpeechRegion {
                start_ms: region_start_ms.saturating_sub(cfg.padding_ms),
                end_ms: (end_ms + cfg.padding_ms).min(total_ms),
            });
        }
    }

    // Merge any regions whose padding overlaps.
    let mut merged: Vec<SpeechRegion> = Vec::new();
    for reg in raw_regions {
        if let Some(last) = merged.last_mut() {
            if reg.start_ms <= last.end_ms {
                last.end_ms = last.end_ms.max(reg.end_ms);
                continue;
            }
        }
        merged.push(reg);
    }

    merged
}

pub fn compute_rms(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    let sum_sq: f64 = samples.iter().map(|&s| (s as f64) * (s as f64)).sum();
    (sum_sq / samples.len() as f64).sqrt() as f32
}

/// Compute RMS energy of a specific `[start_ms, end_ms]` slice in a 16kHz audio buffer.
pub fn window_rms(samples: &[f32], sample_rate: u32, start_ms: u64, end_ms: u64) -> f32 {
    if samples.is_empty() || end_ms <= start_ms {
        return 0.0;
    }
    let start_idx = ((start_ms * sample_rate as u64) / 1000) as usize;
    let end_idx = (((end_ms * sample_rate as u64) / 1000) as usize).min(samples.len());
    if start_idx >= end_idx {
        return 0.0;
    }
    compute_rms(&samples[start_idx..end_idx])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_vad_trims_long_silence() {
        let sr = 16_000;
        let mut audio = vec![0.0_f32; sr * 6]; // 6 seconds
        // 1s..2s speech
        for s in &mut audio[sr..sr * 2] {
            *s = 0.25;
        }
        // 4s..5s speech (2s silence in between)
        for s in &mut audio[sr * 4..sr * 5] {
            *s = 0.25;
        }

        let regions = detect_speech_regions(&audio, &VadConfig::default());
        assert_eq!(regions.len(), 2);
        assert!(regions[0].start_ms <= 1000 && regions[0].end_ms >= 2000);
        assert!(regions[1].start_ms <= 4000 && regions[1].end_ms >= 5000);
    }
    #[test]
    fn adaptive_threshold_hears_a_quiet_mic() {
        let sr = 16_000;
        let mut audio = vec![0.0003_f32; sr * 6];
        for s in &mut audio[sr..sr * 2] {
            *s = 0.008; // below the fixed 0.012 threshold
        }
        assert!(detect_speech_regions(&audio, &VadConfig::default()).is_empty());
        let found = detect_speech_regions(&audio, &VadConfig::adaptive(&audio));
        assert_eq!(found.len(), 1);
        assert!(found[0].start_ms <= 1000 && found[0].end_ms >= 2000);
    }
}
