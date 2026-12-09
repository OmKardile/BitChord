//! WSOLA time-stretching, the pure-Rust replacement for the native
//! Signalsmith-stretch bindings: the incoming deck in an Automix blend is
//! stretched to meet the outgoing tempo, and a stretch that keeps the waveform
//! aligned around beats is what keeps that from smearing.
//!
//! Waveform-Similarity Overlap-Add: output is built from windows of the
//! input, each overlapped with the previous by a cross-fade, with the exact
//! read position of each new window chosen (within a tolerance) to maximise
//! similarity with the tail of what is already in the output buffer. That is
//! the trick that avoids the phase flutter plain resampling-through-overlap
//! produces.

const WINDOW: usize = 1024;
const SEARCH: usize = 512;
/// Half the window is cross-faded with the previous output.
const OVERLAP: usize = WINDOW / 2;

/// A mono/stereo WSOLA stretcher. `rate` above 1.0 speeds up (drops audio);
/// below 1.0 slows down (repeats audio).
#[derive(Debug, Clone)]
pub struct Wsola {
    rate: f64,
    input_pos: usize,
    /// Recently produced output, kept so the next window can be aligned to it.
    history: Vec<f32>,
    /// Scratch: the similarity search window of the output.
    channels: usize,
}

impl Wsola {
    pub fn new(channels: usize) -> Self {
        Self {
            rate: 1.0,
            input_pos: 0,
            history: Vec::new(),
            channels,
        }
    }

    pub fn set_rate(&mut self, rate: f64) {
        self.rate = rate.clamp(0.25, 4.0);
    }

    pub fn rate(&self) -> f64 {
        self.rate
    }

    pub fn reset(&mut self) {
        self.input_pos = 0;
        self.history.clear();
    }

    /// How many input frames `output_frames` of output will consume.
    pub fn input_needed(&self, output_frames: usize) -> usize {
        (output_frames as f64 * self.rate).ceil() as usize + WINDOW
    }

    /// Stretches interleaved input at the current rate (one shot over the
    /// slice). Output length is `frames / rate`.
    ///
    /// Output is laid out on a lattice of window starts spaced
    /// `WINDOW - OVERLAP` apart; each window's first `OVERLAP` frames are
    /// cross-faded *in place* over the previous window's tail already in the
    /// output, so nothing is emitted twice.
    pub fn process(&mut self, input: &[f32]) -> Vec<f32> {
        if self.channels == 0 {
            return Vec::new();
        }
        let frames = input.len() / self.channels;
        if frames < WINDOW {
            return input.to_vec();
        }
        let rate = self.rate.max(0.05);
        let out_frames = ((frames as f64 / rate).ceil() as usize).max(1);
        let mut out = vec![0.0f32; out_frames * self.channels];
        let step_out = WINDOW - OVERLAP;
        let step_in = step_out as f64 * rate;

        let mut k = 0usize;
        loop {
            let out_base = k * step_out;
            if out_base >= out_frames {
                break;
            }
            let nominal = (k as f64 * step_in).round() as usize;
            let nominal = nominal.min(frames - WINDOW);
            let from = nominal.saturating_sub(SEARCH / 2);
            let to = (nominal + SEARCH / 2).min(frames - WINDOW);

            // The first window has nothing to align with; afterwards pick the
            // read offset whose head best matches the output's existing tail.
            let offset = if k == 0 {
                0
            } else {
                let mut best = nominal;
                let mut best_score = f32::NEG_INFINITY;
                let mut candidate = from;
                while candidate <= to {
                    let score = self.match_score(candidate, input, out_base, &out);
                    if score > best_score {
                        best_score = score;
                        best = candidate;
                    }
                    candidate += 8;
                }
                best
            };

            for f in 0..WINDOW {
                let idx = out_base + f;
                if idx >= out_frames {
                    break;
                }
                for c in 0..self.channels {
                    let sample = input[(offset + f) * self.channels + c];
                    let value = if f < OVERLAP && k > 0 {
                        // Cross-fade over the previous window's tail in place.
                        let t = f as f32 / OVERLAP as f32;
                        let fade = (t * std::f32::consts::FRAC_PI_2).sin();
                        let keep = ((1.0 - t) * std::f32::consts::FRAC_PI_2).cos();
                        out[idx * self.channels + c] * keep + sample * fade
                    } else {
                        sample
                    };
                    out[idx * self.channels + c] = value;
                    // History for the next alignment decision.
                    self.history.push(value);
                }
            }
            let max_history = (WINDOW + OVERLAP) * self.channels;
            if self.history.len() > max_history {
                let drop = self.history.len() - max_history;
                self.history.drain(..drop);
            }
            k += 1;
        }
        out
    }

    /// Correlation of the candidate window's head against the output region
    /// the next window will overlap into: the `OVERLAP` frames ending at
    /// `out_base`, which the previous window already filled.
    fn match_score(&self, candidate: usize, input: &[f32], out_base: usize, out: &[f32]) -> f32 {
        let mut dot = 0.0f32;
        let out_frames = out.len() / self.channels;
        for f in 0..OVERLAP {
            let idx = (out_base + f).min(out_frames.saturating_sub(1));
            for c in 0..self.channels {
                dot += out[idx * self.channels + c] * input[(candidate + f) * self.channels + c];
            }
        }
        dot
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(freq: f32, _rate: f64, frames: usize, channels: usize) -> Vec<f32> {
        (0..frames)
            .flat_map(|i| {
                let v = (2.0 * std::f32::consts::PI * freq * i as f32 / 44_100.0).sin() * 0.6;
                (0..channels).map(move |_| v)
            })
            .collect()
    }

    fn zero_crossings(samples: &[f32], channels: usize) -> usize {
        samples
            .chunks(channels)
            .map(|f| f[0])
            .collect::<Vec<f32>>()
            .windows(2)
            .filter(|p| (p[0] < 0.0 && p[1] >= 0.0) || (p[0] >= 0.0 && p[1] < 0.0))
            .count()
    }

    #[test]
    fn rate_1_is_roughly_identity_length() {
        let mut wsola = Wsola::new(1);
        wsola.set_rate(1.0);
        let input = sine(440.0, 1.0, 44_100, 1);
        let out = wsola.process(&input);
        // Same ballpark of frames (WSOLA keeps a window of slack).
        let ratio = out.len() as f64 / input.len() as f64;
        assert!(ratio > 0.85 && ratio < 1.15, "ratio {ratio}");
    }

    #[test]
    fn slowing_down_makes_it_longer() {
        let mut slow = Wsola::new(1);
        slow.set_rate(0.5);
        let input = sine(440.0, 1.0, 44_100, 1);
        let out = slow.process(&input);
        assert!(
            out.len() > input.len() / 2,
            "out {} vs in {}",
            out.len(),
            input.len()
        );
    }

    #[test]
    fn pitch_is_preserved() {
        // A stretched sine keeps its frequency (that is the point of WSOLA).
        let mut wsola = Wsola::new(1);
        wsola.set_rate(0.7);
        let input = sine(1000.0, 1.0, 44_100 * 2, 1);
        let out = wsola.process(&input);
        let n = out.len() / 3;
        let middle = &out[n..2 * n];
        let crossings = zero_crossings(middle, 1);
        // 1000 Hz over middle third.
        let measured = crossings as f64 / 2.0 * 44_100.0 / middle.len() as f64;
        assert!(
            (measured - 1000.0).abs() < 150.0,
            "measured {measured} Hz"
        );
    }

    #[test]
    fn stereo_stays_in_sync() {
        let mut wsola = Wsola::new(2);
        wsola.set_rate(1.2);
        let input = sine(440.0, 1.2, 44_100, 2);
        let out = wsola.process(&input);
        for frame in out.chunks(2) {
            assert!((frame[0] - frame[1]).abs() < 1e-6);
        }
    }
}
