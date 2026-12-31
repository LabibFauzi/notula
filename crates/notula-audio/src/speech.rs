use crate::resample::{f32_to_i16, TARGET_SAMPLE_RATE};
use crate::vad::{detect_speech_regions, SpeechRegion, VadConfig};
use anyhow::{Context, Result};
use hound::{SampleFormat, WavSpec, WavWriter};
use std::io::Cursor;
use std::path::Path;

/// Silence left between two joined speech regions so words do not run together.
const JOIN_GAP_MS: u64 = 300;

/// Mono 16 kHz, 16-bit: the only WAV layout this app writes.
pub fn wav_spec() -> WavSpec {
    WavSpec {
        channels: 1,
        sample_rate: TARGET_SAMPLE_RATE,
        bits_per_sample: 16,
        sample_format: SampleFormat::Int,
    }
}

#[derive(Debug, Clone)]
struct Splice {
    chunk_start_ms: u64,
    source_start_ms: u64,
    len_ms: u64,
}

/// Speech with the long silences cut out, plus the map back to the original recording.
#[derive(Debug, Clone)]
pub struct SpeechChunk {
    pub samples: Vec<f32>,
    splices: Vec<Splice>,
}

impl SpeechChunk {
    pub fn duration_ms(&self) -> u64 {
        self.samples.len() as u64 * 1000 / TARGET_SAMPLE_RATE as u64
    }

    /// Translate a time inside this chunk to a time in the original recording.
    pub fn to_source_ms(&self, chunk_ms: u64) -> u64 {
        let idx = self
            .splices
            .partition_point(|s| s.chunk_start_ms <= chunk_ms)
            .saturating_sub(1);
        self.splices.get(idx).map_or(chunk_ms, |s| {
            s.source_start_ms + (chunk_ms - s.chunk_start_ms.min(chunk_ms)).min(s.len_ms)
        })
    }

    /// Map a segment back. The end is resolved just before the boundary so that a segment
    /// finishing at a join is not stretched across the silence that was removed.
    pub fn to_source_range(&self, start_ms: u64, end_ms: u64) -> (u64, u64) {
        let start = self.to_source_ms(start_ms);
        let end = self.to_source_ms(end_ms.saturating_sub(1)) + 1;
        (start, end.max(start + 200))
    }

    pub fn wav_bytes(&self) -> Result<Vec<u8>> {
        let mut cursor = Cursor::new(Vec::with_capacity(44 + self.samples.len() * 2));
        let mut w = WavWriter::new(&mut cursor, wav_spec())?;
        for &s in &self.samples {
            w.write_sample(f32_to_i16(s))?;
        }
        w.finalize()?;
        Ok(cursor.into_inner())
    }

    pub fn write_wav(&self, path: &Path) -> Result<()> {
        std::fs::write(path, self.wav_bytes()?).with_context(|| format!("Gagal menulis {path:?}"))
    }
}

/// Find speech, drop long silences, and pack the rest into chunks of at most `max_chunk_ms`.
/// Chunks break in silence whenever possible. An empty result means nobody spoke.
pub fn speech_chunks(samples: &[f32], max_chunk_ms: u64) -> Vec<SpeechChunk> {
    let regions = detect_speech_regions(samples, &VadConfig::adaptive(samples));
    pack_regions(samples, &regions, max_chunk_ms)
}

fn pack_regions(samples: &[f32], regions: &[SpeechRegion], max_chunk_ms: u64) -> Vec<SpeechChunk> {
    let per_ms = (TARGET_SAMPLE_RATE / 1000) as usize;
    let mut chunks: Vec<SpeechChunk> = Vec::new();

    for region in regions {
        // Non-stop speech longer than a chunk has to be cut somewhere.
        let mut start_ms = region.start_ms;
        while start_ms < region.end_ms {
            let len_ms = (region.end_ms - start_ms).min(max_chunk_ms);
            let from = (start_ms as usize * per_ms).min(samples.len());
            let to = ((start_ms + len_ms) as usize * per_ms).min(samples.len());

            let fits = chunks
                .last()
                .is_some_and(|c| c.duration_ms() + JOIN_GAP_MS + len_ms <= max_chunk_ms);
            if fits {
                let c = chunks.last_mut().expect("checked above");
                c.samples
                    .extend(std::iter::repeat_n(0.0, JOIN_GAP_MS as usize * per_ms));
            } else {
                chunks.push(SpeechChunk {
                    samples: Vec::new(),
                    splices: Vec::new(),
                });
            }
            let c = chunks.last_mut().expect("just ensured");
            c.splices.push(Splice {
                chunk_start_ms: c.duration_ms(),
                source_start_ms: start_ms,
                len_ms,
            });
            c.samples.extend_from_slice(&samples[from..to]);
            start_ms += len_ms;
        }
    }
    chunks
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: usize = 16_000;

    fn region(start_ms: u64, end_ms: u64) -> SpeechRegion {
        SpeechRegion { start_ms, end_ms }
    }

    #[test]
    fn times_map_back_across_removed_silence() {
        let audio = vec![0.1; SR * 60];
        let chunks = pack_regions(&audio, &[region(1_000, 3_000), region(50_000, 52_000)], 600_000);
        assert_eq!(chunks.len(), 1);
        let c = &chunks[0];
        assert_eq!(c.duration_ms(), 4_300);
        assert_eq!(c.to_source_ms(500), 1_500);
        assert_eq!(c.to_source_ms(2_300), 50_000);
        // Ends exactly at the join: stays in the first region.
        assert_eq!(c.to_source_range(1_000, 2_000), (2_000, 3_000));
        // Falls inside the inserted gap: clamped, never beyond the first region.
        assert_eq!(c.to_source_range(1_000, 2_200).1, 3_001);
    }

    #[test]
    fn long_meetings_stay_under_the_upload_limit() {
        let audio = vec![0.1; SR * 60 * 25];
        let ten_min = 600_000;
        let chunks = pack_regions(&audio, &[region(0, 25 * 60_000)], ten_min);
        assert_eq!(chunks.len(), 3);
        for c in &chunks {
            assert!(c.duration_ms() <= ten_min);
            assert!(c.wav_bytes().unwrap().len() < 25_000_000);
        }
        assert_eq!(chunks[2].to_source_ms(0), 20 * 60_000);
    }

    #[test]
    fn silence_yields_no_chunks() {
        assert!(speech_chunks(&vec![0.0; SR * 5], 600_000).is_empty());
    }
}
