use crate::resample::downmix_to_mono;
use crate::speech::wav_spec;
use anyhow::{Context, Result};
use hound::{SampleFormat, WavReader, WavWriter};
use std::path::Path;

/// Read a WAV file into normalized mono f32 samples and its sample rate.
pub fn read_wav_f32(path: &Path) -> Result<(Vec<f32>, u32)> {
    let mut reader =
        WavReader::open(path).with_context(|| format!("Gagal membuka WAV {:?}", path))?;
    let spec = reader.spec();
    let samples: Vec<f32> = match spec.sample_format {
        SampleFormat::Int => reader
            .samples::<i16>()
            .map(|s| s.map(|v| v as f32 / i16::MAX as f32))
            .collect::<std::result::Result<Vec<_>, _>>()?,
        SampleFormat::Float => reader
            .samples::<f32>()
            .collect::<std::result::Result<Vec<_>, _>>()?,
    };
    let mono = downmix_to_mono(&samples, spec.channels as usize);
    Ok((mono, spec.sample_rate))
}

/// Length in ms, read from the header only.
pub fn wav_duration_ms(path: &Path) -> Result<u64> {
    let reader = WavReader::open(path).with_context(|| format!("Gagal membuka WAV {:?}", path))?;
    Ok(reader.duration() as u64 * 1000 / reader.spec().sample_rate.max(1) as u64)
}

/// Append little-endian 16-bit mono 16 kHz PCM, creating the file on the first call.
pub fn append_pcm16(path: &Path, pcm: &[u8]) -> Result<()> {
    let mut w = if path.exists() {
        WavWriter::append(path)?
    } else {
        WavWriter::create(path, wav_spec())?
    };
    for b in pcm.chunks_exact(2) {
        w.write_sample(i16::from_le_bytes([b[0], b[1]]))?;
    }
    w.finalize()?;
    Ok(())
}

/// Loudness envelope (0..1) for drawing the timeline, streamed so long meetings stay cheap.
pub fn wav_envelope(path: &Path, buckets: usize) -> Result<Vec<f32>> {
    let mut reader =
        WavReader::open(path).with_context(|| format!("Gagal membuka WAV {:?}", path))?;
    let buckets = buckets.clamp(1, 4_000);
    let per_bucket = (reader.duration() as usize).div_ceil(buckets).max(1);
    let mut out = Vec::with_capacity(buckets);
    let (mut sum, mut n) = (0f64, 0usize);
    for s in reader.samples::<i16>() {
        let v = s? as f64 / 32_768.0;
        sum += v * v;
        n += 1;
        if n == per_bucket {
            out.push((sum / n as f64).sqrt() as f32);
            (sum, n) = (0.0, 0);
        }
    }
    if n > 0 {
        out.push((sum / n as f64).sqrt() as f32);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn imported_chunks_join_into_one_file() {
        let path = std::env::temp_dir().join(format!("notula-append-{}.wav", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let pcm: Vec<u8> = std::iter::repeat_n(16_384i16.to_le_bytes(), 16_000)
            .flatten()
            .collect();
        append_pcm16(&path, &pcm).unwrap();
        append_pcm16(&path, &pcm).unwrap();

        assert_eq!(wav_duration_ms(&path).unwrap(), 2_000);
        let env = wav_envelope(&path, 10).unwrap();
        assert_eq!(env.len(), 10);
        assert!((env[5] - 0.5).abs() < 0.001);
        std::fs::remove_file(&path).unwrap();
    }
}
