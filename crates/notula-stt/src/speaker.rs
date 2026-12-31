use notula_audio::window_rms;
use notula_store::{NewTranscriptSegment, Speaker};

/// Auto-label speaker (`Anda` vs `Peserta Lain`) by comparing RMS amplitude energy
/// between Channel A (Microphone) and Channel B (WASAPI Loopback) on each segment window.
pub fn assign_speakers(
    segments: &mut [NewTranscriptSegment],
    mic_samples: Option<&[f32]>,
    loopback_samples: Option<&[f32]>,
    sample_rate: u32,
) {
    for seg in segments.iter_mut() {
        seg.speaker = classify_segment_speaker(
            mic_samples,
            loopback_samples,
            sample_rate,
            seg.start_ms,
            seg.end_ms,
        );
    }
}

pub fn classify_segment_speaker(
    mic_samples: Option<&[f32]>,
    loopback_samples: Option<&[f32]>,
    sample_rate: u32,
    start_ms: u64,
    end_ms: u64,
) -> Speaker {
    let mic_rms = mic_samples
        .map(|s| window_rms(s, sample_rate, start_ms, end_ms))
        .unwrap_or(0.0);
    let lb_rms = loopback_samples
        .map(|s| window_rms(s, sample_rate, start_ms, end_ms))
        .unwrap_or(0.0);

    // One mic in a shared room (or an imported file) cannot tell people apart.
    // Say so, rather than crediting every sentence to the user.
    if loopback_samples.is_none() {
        return Speaker::Unknown;
    }

    const NOISE_FLOOR: f32 = 0.003;
    if mic_rms < NOISE_FLOOR && lb_rms < NOISE_FLOOR {
        return Speaker::Unknown;
    }

    // Channel A (Mic) vs Channel B (Loopback) comparison with slight hysteresis
    // to account for acoustic bleed from speakers into mic.
    if lb_rms > mic_rms * 1.10 {
        Speaker::Other
    } else if mic_rms >= lb_rms * 0.95 {
        Speaker::You
    } else {
        Speaker::Other
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_speaker_labeling_you_vs_other() {
        let sr = 16_000;
        let mut mic = vec![0.0_f32; sr * 4];
        let mut lb = vec![0.0_f32; sr * 4];

        // 0..2s: User speaks (mic loud)
        for s in &mut mic[0..sr * 2] {
            *s = 0.35;
        }
        // 2..4s: Remote participant speaks (loopback loud, small bleed on mic)
        for s in &mut lb[sr * 2..sr * 4] {
            *s = 0.30;
        }
        for s in &mut mic[sr * 2..sr * 4] {
            *s = 0.04;
        }

        let mut segs = vec![
            NewTranscriptSegment {
                start_ms: 0,
                end_ms: 2000,
                speaker: Speaker::Unknown,
                text: "Halo semuanya, kita mulai rapatnya.".into(),
            },
            NewTranscriptSegment {
                start_ms: 2000,
                end_ms: 4000,
                speaker: Speaker::Unknown,
                text: "Siap, suara jelas dari sini.".into(),
            },
        ];

        assign_speakers(&mut segs, Some(&mic), Some(&lb), sr as u32);
        assert_eq!(segs[0].speaker, Speaker::You);
        assert_eq!(segs[1].speaker, Speaker::Other);
    }

    #[test]
    fn single_mic_does_not_guess_the_speaker() {
        let mic = vec![0.3_f32; 16_000];
        assert_eq!(
            classify_segment_speaker(Some(&mic), None, 16_000, 0, 1_000),
            Speaker::Unknown
        );
    }
}
