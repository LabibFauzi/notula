use crate::align::ChannelAligner;
use crate::resample::{downmix_to_mono, f32_to_i16, StreamResampler, TARGET_SAMPLE_RATE};
use crate::speech::wav_spec;
use crate::vad::compute_rms;
use anyhow::{anyhow, Context, Result};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{SampleFormat, Stream, StreamConfig};
use hound::WavWriter;
use notula_store::RecordingMode;
use rtrb::{Consumer, Producer, RingBuffer};
use serde::{Deserialize, Serialize};
use std::fs::File;
use std::io::BufWriter;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

const RING_CAPACITY: usize = 16_000 * 10; // 10 seconds of 16kHz audio headroom (lock-free)
const FLUSH_INTERVAL: Duration = Duration::from_secs(5);
/// If the mic goes quiet this long (unplugged, muted in hardware), the clock takes over.
const MIC_STALL: Duration = Duration::from_millis(500);

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AudioLevels {
    pub mic_rms: f32,
    pub loopback_rms: f32,
    pub elapsed_ms: u64,
    pub dropped_frames: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecordingResult {
    pub mixed_wav_path: PathBuf,
    pub mic_wav_path: PathBuf,
    pub loopback_wav_path: Option<PathBuf>,
    pub duration_ms: u64,
    pub dropped_frames: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AudioDeviceInfo {
    pub default_mic: Option<String>,
    pub default_loopback: Option<String>,
}

pub fn inspect_audio_devices() -> AudioDeviceInfo {
    let host = cpal::default_host();
    let default_mic = host
        .default_input_device()
        .and_then(|d| d.name().ok());
    let default_loopback = host
        .default_output_device()
        .and_then(|d| d.name().ok());
    AudioDeviceInfo {
        default_mic,
        default_loopback,
    }
}

pub struct ActiveRecorder {
    stop_flag: Arc<AtomicBool>,
    mic_rms_bits: Arc<AtomicU32>,
    loopback_rms_bits: Arc<AtomicU32>,
    dropped_frames: Arc<AtomicU64>,
    started_at: Instant,
    capture_handle: Option<JoinHandle<Result<RecordingResult>>>,
}

impl ActiveRecorder {
    /// Start dual-channel (Mic + WASAPI Loopback) or single-channel (Mic only) streaming recording
    /// on a dedicated OS thread so `cpal::Stream` stays thread-local and `ActiveRecorder` is `Send + Sync`.
    pub fn start(output_dir: &Path, meeting_id: &str, mode: RecordingMode) -> Result<Self> {
        std::fs::create_dir_all(output_dir)
            .with_context(|| format!("Failed to create audio directory {:?}", output_dir))?;

        let mixed_wav_path = output_dir.join(format!("{}_mixed_16k.wav", meeting_id));
        let mic_wav_path = output_dir.join(format!("{}_mic_16k.wav", meeting_id));
        let loopback_wav_path = if mode == RecordingMode::Online {
            Some(output_dir.join(format!("{}_loopback_16k.wav", meeting_id)))
        } else {
            None
        };

        let stop_flag = Arc::new(AtomicBool::new(false));
        let mic_rms_bits = Arc::new(AtomicU32::new(0));
        let loopback_rms_bits = Arc::new(AtomicU32::new(0));
        let dropped_frames = Arc::new(AtomicU64::new(0));

        let (ready_tx, ready_rx) = std::sync::mpsc::sync_channel::<Result<()>>(1);

        let stop_clone = stop_flag.clone();
        let mic_rms_clone = mic_rms_bits.clone();
        let lb_rms_clone = loopback_rms_bits.clone();
        let dropped_clone = dropped_frames.clone();

        let capture_handle = thread::Builder::new()
            .name("notula-audio-capture".to_string())
            .spawn(move || {
                let host = cpal::default_host();
                let mut streams: Vec<Stream> = Vec::new();

                // Channel A: Microphone input
                let (mic_prod, mic_cons) = RingBuffer::<f32>::new(RING_CAPACITY);
                let mic_setup = (|| -> Result<Stream> {
                    let mic_device = host
                        .default_input_device()
                        .ok_or_else(|| anyhow!("Tidak menemukan mikrofon default di sistem."))?;
                    let mic_supported = mic_device
                        .default_input_config()
                        .context("Gagal membaca konfigurasi mikrofon")?;
                    let mic_sample_rate = mic_supported.sample_rate().0;
                    let mic_channels = mic_supported.channels() as usize;
                    let mic_stream = build_capture_stream(
                        &mic_device,
                        mic_supported.sample_format(),
                        mic_supported.into(),
                        mic_channels,
                        mic_sample_rate,
                        mic_prod,
                        dropped_clone.clone(),
                    )
                    .context("Gagal memulai stream mikrofon")?;
                    mic_stream
                        .play()
                        .context("Gagal menjalankan stream mikrofon")?;
                    Ok(mic_stream)
                })();

                match mic_setup {
                    Ok(s) => streams.push(s),
                    Err(e) => {
                        let _ = ready_tx.send(Err(anyhow!("{}", e)));
                        return Err(e);
                    }
                }

                // Channel B: WASAPI Loopback (System Audio) when in Online mode
                let loopback_cons = if mode == RecordingMode::Online {
                    if let Some(out_device) = host.default_output_device() {
                        match out_device.default_output_config() {
                            Ok(out_cfg) => {
                                let (lb_prod, lb_cons) = RingBuffer::<f32>::new(RING_CAPACITY);
                                let lb_rate = out_cfg.sample_rate().0;
                                let lb_channels = out_cfg.channels() as usize;
                                match build_capture_stream(
                                    &out_device,
                                    out_cfg.sample_format(),
                                    out_cfg.into(),
                                    lb_channels,
                                    lb_rate,
                                    lb_prod,
                                    dropped_clone.clone(),
                                ) {
                                    Ok(lb_stream) => {
                                        if let Err(err) = lb_stream.play() {
                                            tracing::warn!(
                                                "Gagal memulai WASAPI loopback stream: {}",
                                                err
                                            );
                                            None
                                        } else {
                                            streams.push(lb_stream);
                                            Some(lb_cons)
                                        }
                                    }
                                    Err(err) => {
                                        tracing::warn!(
                                            "WASAPI loopback tidak tersedia, lanjut dengan Mic saja: {}",
                                            err
                                        );
                                        None
                                    }
                                }
                            }
                            Err(err) => {
                                tracing::warn!(
                                    "Gagal membaca konfigurasi output untuk loopback: {}",
                                    err
                                );
                                None
                            }
                        }
                    } else {
                        tracing::warn!(
                            "Tidak ada perangkat output default untuk WASAPI loopback."
                        );
                        None
                    }
                } else {
                    None
                };

                let effective_loopback_path = if loopback_cons.is_some() {
                    loopback_wav_path
                } else {
                    None
                };

                let _ = ready_tx.send(Ok(()));

                let result = run_writer_loop(
                    mic_cons,
                    loopback_cons,
                    mixed_wav_path,
                    mic_wav_path,
                    effective_loopback_path,
                    stop_clone,
                    mic_rms_clone,
                    lb_rms_clone,
                    dropped_clone,
                );

                // Drop streams explicitly before returning
                drop(streams);
                result
            })
            .context("Gagal menjalankan thread perekaman audio")?;

        match ready_rx.recv() {
            Ok(Ok(())) => {}
            Ok(Err(e)) => {
                let _ = capture_handle.join();
                return Err(e);
            }
            Err(_) => {
                let _ = capture_handle.join();
                return Err(anyhow!("Thread perekaman audio berhenti saat inisialisasi"));
            }
        }

        Ok(Self {
            stop_flag,
            mic_rms_bits,
            loopback_rms_bits,
            dropped_frames,
            started_at: Instant::now(),
            capture_handle: Some(capture_handle),
        })
    }

    pub fn levels(&self) -> AudioLevels {
        AudioLevels {
            mic_rms: f32::from_bits(self.mic_rms_bits.load(Ordering::Relaxed)),
            loopback_rms: f32::from_bits(self.loopback_rms_bits.load(Ordering::Relaxed)),
            elapsed_ms: self.started_at.elapsed().as_millis() as u64,
            dropped_frames: self.dropped_frames.load(Ordering::Relaxed),
        }
    }

    pub fn elapsed_ms(&self) -> u64 {
        self.started_at.elapsed().as_millis() as u64
    }

    pub fn stop(mut self) -> Result<RecordingResult> {
        self.stop_flag.store(true, Ordering::SeqCst);
        if let Some(handle) = self.capture_handle.take() {
            handle
                .join()
                .map_err(|_| anyhow!("Thread perekaman audio panic saat berhenti"))?
        } else {
            Err(anyhow!("Recorder sudah dihentikan"))
        }
    }
}

fn build_capture_stream(
    device: &cpal::Device,
    sample_format: SampleFormat,
    config: StreamConfig,
    channels: usize,
    sample_rate: u32,
    mut producer: Producer<f32>,
    dropped_frames: Arc<AtomicU64>,
) -> Result<Stream> {
    let mut resampler = StreamResampler::new(sample_rate, TARGET_SAMPLE_RATE);
    let err_fn = |err| tracing::error!("Audio capture stream error: {}", err);

    let push_mono = move |mono: &[f32],
                          resampler: &mut StreamResampler,
                          producer: &mut Producer<f32>,
                          dropped: &AtomicU64| {
        let resampled = resampler.process(mono);
        for s in resampled {
            if producer.push(s).is_err() {
                dropped.fetch_add(1, Ordering::Relaxed);
            }
        }
    };

    let stream = match sample_format {
        SampleFormat::F32 => device.build_input_stream(
            &config,
            move |data: &[f32], _| {
                let mono = downmix_to_mono(data, channels);
                push_mono(&mono, &mut resampler, &mut producer, &dropped_frames);
            },
            err_fn,
            None,
        )?,
        SampleFormat::I16 => device.build_input_stream(
            &config,
            move |data: &[i16], _| {
                let floats: Vec<f32> = data.iter().map(|&s| s as f32 / i16::MAX as f32).collect();
                let mono = downmix_to_mono(&floats, channels);
                push_mono(&mono, &mut resampler, &mut producer, &dropped_frames);
            },
            err_fn,
            None,
        )?,
        SampleFormat::U16 => device.build_input_stream(
            &config,
            move |data: &[u16], _| {
                let floats: Vec<f32> = data
                    .iter()
                    .map(|&s| (s as f32 / u16::MAX as f32) * 2.0 - 1.0)
                    .collect();
                let mono = downmix_to_mono(&floats, channels);
                push_mono(&mono, &mut resampler, &mut producer, &dropped_frames);
            },
            err_fn,
            None,
        )?,
        other => return Err(anyhow!("Format audio tidak didukung: {:?}", other)),
    };

    Ok(stream)
}

#[allow(clippy::too_many_arguments)]
fn run_writer_loop(
    mut mic_cons: Consumer<f32>,
    mut lb_cons: Option<Consumer<f32>>,
    mixed_wav_path: PathBuf,
    mic_wav_path: PathBuf,
    loopback_wav_path: Option<PathBuf>,
    stop_flag: Arc<AtomicBool>,
    mic_rms_bits: Arc<AtomicU32>,
    lb_rms_bits: Arc<AtomicU32>,
    dropped_frames: Arc<AtomicU64>,
) -> Result<RecordingResult> {
    let spec = wav_spec();
    let mut mixed_writer = WavWriter::create(&mixed_wav_path, spec)
        .with_context(|| format!("Gagal membuat {:?}", mixed_wav_path))?;
    let mut mic_writer = WavWriter::create(&mic_wav_path, spec)
        .with_context(|| format!("Gagal membuat {:?}", mic_wav_path))?;
    let mut lb_writer: Option<WavWriter<BufWriter<File>>> = match &loopback_wav_path {
        Some(p) => Some(
            WavWriter::create(p, spec).with_context(|| format!("Gagal membuat {:?}", p))?,
        ),
        None => None,
    };

    let started = Instant::now();
    let mut last_flush = started;
    let mut last_mic = started;
    let mut mic_fed: u64 = 0;
    let mut total_samples: u64 = 0;
    let mut aligner = ChannelAligner::new(lb_cons.is_some());
    let mut buf: Vec<f32> = Vec::with_capacity(4096);
    let mut frames: Vec<(f32, f32)> = Vec::with_capacity(4096);

    loop {
        // Read the flag first so audio captured before "stop" is still drained below.
        let stopping = stop_flag.load(Ordering::SeqCst);

        pop_all(&mut mic_cons, &mut buf);
        if !buf.is_empty() {
            mic_rms_bits.store(compute_rms(&buf).to_bits(), Ordering::Relaxed);
            aligner.push_mic(&buf);
            mic_fed += buf.len() as u64;
            last_mic = Instant::now();
        } else if last_mic.elapsed() > MIC_STALL {
            mic_rms_bits.store(0f32.to_bits(), Ordering::Relaxed);
            let expected = started.elapsed().as_millis() as u64 * TARGET_SAMPLE_RATE as u64 / 1000;
            let missing = expected.saturating_sub(mic_fed);
            aligner.push_mic(&vec![0.0; missing as usize]);
            mic_fed += missing;
        }

        if let Some(lb) = &mut lb_cons {
            pop_all(lb, &mut buf);
            lb_rms_bits.store(compute_rms(&buf).to_bits(), Ordering::Relaxed);
            aligner.push_loopback(&buf);
        }

        frames.clear();
        aligner.drain(stopping, &mut frames);
        for &(m, l) in &frames {
            mixed_writer.write_sample(f32_to_i16(m + l))?;
            mic_writer.write_sample(f32_to_i16(m))?;
            if let Some(w) = &mut lb_writer {
                w.write_sample(f32_to_i16(l))?;
            }
        }
        total_samples += frames.len() as u64;

        if stopping {
            break;
        }
        thread::sleep(Duration::from_millis(20));

        // Auto-Recovery: flush WAV header & buffer every 5 seconds so audio survives power loss.
        if last_flush.elapsed() >= FLUSH_INTERVAL {
            let _ = mixed_writer.flush();
            let _ = mic_writer.flush();
            if let Some(ref mut w) = lb_writer {
                let _ = w.flush();
            }
            last_flush = Instant::now();
        }
    }

    mixed_writer.finalize()?;
    mic_writer.finalize()?;
    if let Some(w) = lb_writer {
        w.finalize()?;
    }

    let duration_ms = (total_samples * 1000) / TARGET_SAMPLE_RATE as u64;
    Ok(RecordingResult {
        mixed_wav_path,
        mic_wav_path,
        loopback_wav_path,
        duration_ms,
        dropped_frames: dropped_frames.load(Ordering::Relaxed),
    })
}

/// Move everything currently queued into `out`, replacing its contents.
fn pop_all(cons: &mut Consumer<f32>, out: &mut Vec<f32>) {
    out.clear();
    while let Ok(s) = cons.pop() {
        out.push(s);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Needs real speakers, so it only runs on request:
    /// `cargo test -p notula-audio -- --ignored`
    /// Plays a very quiet tone and checks that the PC-audio channel picks it up. The mic stays off.
    #[test]
    #[ignore = "plays a quiet tone on the default speakers"]
    fn pc_audio_channel_hears_the_speakers() {
        const TONE_HZ: f32 = 1_000.0;
        const LEVEL: f32 = 0.004;
        let device = cpal::default_host().default_output_device().unwrap();
        let supported = device.default_output_config().unwrap();
        assert_eq!(supported.sample_format(), SampleFormat::F32);
        let (rate, channels) = (supported.sample_rate().0, supported.channels() as usize);

        let (producer, mut consumer) = RingBuffer::<f32>::new(RING_CAPACITY);
        let capture = build_capture_stream(
            &device,
            supported.sample_format(),
            supported.config(),
            channels,
            rate,
            producer,
            Arc::new(AtomicU64::new(0)),
        )
        .unwrap();
        let mut n = 0u32;
        let playback = device
            .build_output_stream(
                &supported.config(),
                move |out: &mut [f32], _: &_| {
                    for frame in out.chunks_mut(channels) {
                        let t = n as f32 / rate as f32;
                        frame.fill(LEVEL * (std::f32::consts::TAU * TONE_HZ * t).sin());
                        n += 1;
                    }
                },
                |e| panic!("{e}"),
                None,
            )
            .unwrap();
        capture.play().unwrap();
        playback.play().unwrap();
        thread::sleep(Duration::from_millis(1_200));
        drop((playback, capture));

        let mut heard = Vec::new();
        pop_all(&mut consumer, &mut heard);
        assert!(heard.len() > 8_000, "hanya {} sampel", heard.len());
        // Strength of the tone alone, so other sounds on the PC do not matter.
        let middle = &heard[heard.len() / 4..heard.len() * 3 / 4];
        let (mut re, mut im) = (0.0f32, 0.0f32);
        for (i, s) in middle.iter().enumerate() {
            let phase = std::f32::consts::TAU * TONE_HZ * i as f32 / TARGET_SAMPLE_RATE as f32;
            re += s * phase.cos();
            im += s * phase.sin();
        }
        let level = 2.0 * (re * re + im * im).sqrt() / middle.len() as f32;
        println!("nada terdengar {level:.5} dari {LEVEL}, {} sampel", heard.len());
        assert!(level > LEVEL * 0.3, "nada hampir tidak terdengar: {level}");
    }
}
