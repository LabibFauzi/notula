use std::collections::VecDeque;

/// Mic is held back this long so loopback packets have time to arrive (100 ms at 16 kHz).
const JITTER_SAMPLES: usize = 1_600;

/// Keeps the mic and system-audio channels on one shared timeline.
///
/// WASAPI delivers the two streams in separate packets, and loopback delivers nothing at all while
/// the PC is silent. Padding whichever channel happens to be late stretches the recording and
/// chops both voices up. The mic runs continuously, so it is the clock: exactly one frame comes out
/// per mic sample, and loopback is fitted onto it through a small jitter buffer.
pub struct ChannelAligner {
    mic: VecDeque<f32>,
    loopback: Option<VecDeque<f32>>,
    loopback_primed: bool,
    mic_since_loopback: usize,
}

impl ChannelAligner {
    pub fn new(has_loopback: bool) -> Self {
        Self {
            mic: VecDeque::with_capacity(JITTER_SAMPLES * 4),
            loopback: has_loopback.then(|| VecDeque::with_capacity(JITTER_SAMPLES * 4)),
            loopback_primed: false,
            mic_since_loopback: 0,
        }
    }

    pub fn push_mic(&mut self, samples: &[f32]) {
        self.mic.extend(samples);
        self.mic_since_loopback += samples.len();
    }

    pub fn push_loopback(&mut self, samples: &[f32]) {
        if samples.is_empty() {
            return;
        }
        if let Some(lb) = &mut self.loopback {
            lb.extend(samples);
            self.mic_since_loopback = 0;
        }
    }

    /// Emit every frame that is ready as `(mic, loopback)`. Pass `flush` once at the end.
    pub fn drain(&mut self, flush: bool, out: &mut Vec<(f32, f32)>) {
        let hold = if flush || self.loopback.is_none() {
            0
        } else {
            JITTER_SAMPLES
        };
        while self.mic.len() > hold {
            let m = self.mic.pop_front().unwrap_or(0.0);
            let l = self.next_loopback(flush);
            out.push((m, l));
        }
    }

    fn next_loopback(&mut self, flush: bool) -> f32 {
        let Some(lb) = &mut self.loopback else {
            return 0.0;
        };
        if !self.loopback_primed {
            // Wait for a small cushion, unless this was a short sound and nothing more is coming.
            let settled = self.mic_since_loopback >= JITTER_SAMPLES;
            if lb.is_empty() || !(lb.len() >= JITTER_SAMPLES || settled || flush) {
                return 0.0;
            }
            self.loopback_primed = true;
        }
        match lb.pop_front() {
            Some(s) => s,
            None => {
                self.loopback_primed = false;
                0.0
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two live streams whose packets never land in the same poll.
    #[test]
    fn interleaved_packets_do_not_stretch_or_chop_the_recording() {
        let mut a = ChannelAligner::new(true);
        let mut out = Vec::new();
        for _ in 0..1_000 {
            a.push_mic(&[0.5; 160]);
            a.drain(false, &mut out);
            a.push_loopback(&[0.25; 160]);
            a.drain(false, &mut out);
        }
        a.drain(true, &mut out);

        assert_eq!(out.len(), 160_000, "10 s in must be 10 s out");
        assert!(out.iter().all(|f| f.0 == 0.5), "mic must have no gaps");
        let first = out.iter().position(|f| f.1 > 0.0).unwrap();
        assert!(first <= JITTER_SAMPLES);
        let tail = &out[first..out.len() - JITTER_SAMPLES];
        assert!(tail.iter().all(|f| f.1 == 0.25), "loopback must have no gaps");
    }

    #[test]
    fn silent_pc_keeps_the_mic_timeline_and_resumes_close_to_real_time() {
        let mut a = ChannelAligner::new(true);
        let mut out = Vec::new();
        for i in 0..300 {
            a.push_mic(&[0.5; 160]);
            // The PC only plays sound between 1 s and 2 s.
            if (100..200).contains(&i) {
                a.push_loopback(&[0.25; 160]);
            }
            a.drain(false, &mut out);
        }
        a.drain(true, &mut out);

        assert_eq!(out.len(), 48_000);
        let first = out.iter().position(|f| f.1 > 0.0).unwrap();
        assert!((14_400..=17_600).contains(&first), "started at {first}");
        assert_eq!(out.iter().filter(|f| f.1 > 0.0).count(), 16_000);
    }
}
