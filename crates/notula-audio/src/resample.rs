/// Target sample rate required by Whisper (16 kHz mono).
pub const TARGET_SAMPLE_RATE: u32 = 16_000;

/// Downmix interleaved multi-channel PCM samples to mono f32.
pub fn downmix_to_mono(samples: &[f32], channels: usize) -> Vec<f32> {
    if channels <= 1 {
        return samples.to_vec();
    }
    let frames = samples.len() / channels;
    let mut out = Vec::with_capacity(frames);
    let inv = 1.0 / channels as f32;
    for chunk in samples.chunks_exact(channels) {
        let sum: f32 = chunk.iter().copied().sum();
        out.push(sum * inv);
    }
    out
}

/// Length of the low-pass filter. 63 taps is inaudible work for the CPU at 48 kHz.
const FIR_TAPS: usize = 63;

/// Streaming resampler: low-pass filter, then linear interpolation.
///
/// The filter matters for speech recognition. Without it, everything above 8 kHz (hiss, "s", fan
/// noise) folds back into the voice band when 48 kHz is reduced to 16 kHz.
pub struct StreamResampler {
    step: f64,
    /// Position of the next output sample, where 0 is the last filtered sample of the previous block.
    pos: f64,
    prev: f32,
    taps: Vec<f32>,
    history: Vec<f32>,
    passthrough: bool,
}

impl StreamResampler {
    pub fn new(in_rate: u32, out_rate: u32) -> Self {
        let (in_rate, out_rate) = (in_rate.max(1) as f64, out_rate.max(1) as f64);
        let taps = if in_rate > out_rate {
            low_pass(0.45 * out_rate / in_rate)
        } else {
            vec![1.0]
        };
        Self {
            step: in_rate / out_rate,
            pos: 1.0,
            prev: 0.0,
            history: vec![0.0; taps.len() - 1],
            taps,
            passthrough: (in_rate - out_rate).abs() < 1.0,
        }
    }

    pub fn process(&mut self, input: &[f32]) -> Vec<f32> {
        if input.is_empty() {
            return Vec::new();
        }
        if self.passthrough {
            return input.to_vec();
        }

        // `line[0]` is the previous block's last filtered sample, so blocks join without a click.
        self.history.extend_from_slice(input);
        let mut line = Vec::with_capacity(input.len() + 1);
        line.push(self.prev);
        line.extend(
            self.history
                .windows(self.taps.len())
                .map(|w| w.iter().zip(&self.taps).map(|(a, b)| a * b).sum::<f32>()),
        );
        self.history.drain(..input.len());

        let last = line.len() - 1;
        let mut out = Vec::with_capacity((input.len() as f64 / self.step) as usize + 2);
        while self.pos <= last as f64 {
            let i = self.pos as usize;
            let frac = (self.pos - i as f64) as f32;
            let next = line[(i + 1).min(last)];
            out.push(line[i] + (next - line[i]) * frac);
            self.pos += self.step;
        }
        self.pos -= last as f64;
        self.prev = line[last];
        out
    }
}

/// Hamming-windowed sinc. `cutoff` is a fraction of the input sample rate.
fn low_pass(cutoff: f64) -> Vec<f32> {
    use std::f64::consts::PI;
    let mid = (FIR_TAPS - 1) as f64 / 2.0;
    let raw: Vec<f64> = (0..FIR_TAPS)
        .map(|i| {
            let x = i as f64 - mid;
            let sinc = if x == 0.0 {
                2.0 * cutoff
            } else {
                (2.0 * PI * cutoff * x).sin() / (PI * x)
            };
            sinc * (0.54 - 0.46 * (2.0 * PI * i as f64 / (FIR_TAPS - 1) as f64).cos())
        })
        .collect();
    let sum: f64 = raw.iter().sum();
    raw.iter().map(|v| (v / sum) as f32).collect()
}

#[inline]
pub fn f32_to_i16(sample: f32) -> i16 {
    let clamped = sample.clamp(-1.0, 1.0);
    (clamped * i16::MAX as f32) as i16
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vad::compute_rms;

    fn tone(freq: f64, rate: u32, secs: f64) -> Vec<f32> {
        (0..(rate as f64 * secs) as usize)
            .map(|i| (2.0 * std::f64::consts::PI * freq * i as f64 / rate as f64).sin() as f32)
            .collect()
    }

    /// Feed 10 ms packets, as WASAPI does.
    fn resample(rate: u32, input: &[f32]) -> Vec<f32> {
        let mut r = StreamResampler::new(rate, 16_000);
        input
            .chunks(rate as usize / 100)
            .flat_map(|c| r.process(c))
            .collect()
    }

    #[test]
    fn length_is_exact_for_common_rates() {
        for rate in [44_100, 48_000, 96_000] {
            let out = resample(rate, &tone(440.0, rate, 5.0));
            assert!((out.len() as i64 - 80_000).abs() <= 2, "{rate}: {}", out.len());
        }
    }

    #[test]
    fn voice_passes_and_ultrasonic_noise_does_not_alias() {
        let voice = resample(48_000, &tone(1_000.0, 48_000, 1.0));
        let hiss = resample(48_000, &tone(12_000.0, 48_000, 1.0));
        assert!((compute_rms(&voice[200..]) - 0.707).abs() < 0.02);
        assert!(compute_rms(&hiss[200..]) < 0.005, "{}", compute_rms(&hiss[200..]));
    }

    #[test]
    fn packets_join_without_clicks() {
        let out = resample(44_100, &tone(200.0, 44_100, 1.0));
        let max_step = out[200..]
            .windows(2)
            .map(|w| (w[1] - w[0]).abs())
            .fold(0.0, f32::max);
        assert!(max_step < 0.09, "{max_step}");
    }
}
