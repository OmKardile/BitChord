//! The end-of-chain DSP, ported from `LoudnessProcessor.kt`'s normalization:
//! loudness normalization to a target with a catch limiter at the end, and
//! skip-silence (the playback tweak that jumps over stretches of near-silence).

use bitchord_shared::playback::limiter::PeakLimiter;

/// The loudness target, in LUFS, of the normalization stage.
pub const TARGET_LUFS: f64 = -14.0;

/// Loudness normalization with a catch limiter, matching the Android
/// `LoudnessProcessor`'s shape: a slow gain ride towards the target with a
/// limiter catching the overs the ride has not reached yet.
#[derive(Debug)]
pub struct LoudnessProcessor {
    enabled: bool,
    /// Measured integrated loudness of the current track, in LUFS.
    track_lufs: Option<f64>,
    /// The gain being applied, gliding towards the target.
    gain: f32,
    sample_rate: u32,
    limiter: PeakLimiter,
    /// Exponential mean square, for the running loudness estimate.
    ms_mean: f64,
    frames: u64,
}

impl Default for LoudnessProcessor {
    fn default() -> Self {
        Self::new()
    }
}

impl LoudnessProcessor {
    pub fn new() -> Self {
        Self {
            enabled: false,
            track_lufs: None,
            gain: 1.0,
            sample_rate: 48_000,
            limiter: PeakLimiter::new(),
            ms_mean: 0.0,
            frames: 0,
        }
    }

    pub fn configure(&mut self, sample_rate: u32) {
        self.sample_rate = sample_rate;
        self.limiter.configure(sample_rate);
    }

    /// Reports the stream's loudness metadata (YouTube sends `loudnessDb` in
    /// its player config).
    pub fn set_track_loudness(&mut self, loudness_db: Option<f64>) {
        self.track_lufs = loudness_db;
    }

    pub fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
        if !enabled {
            self.gain = 1.0;
        }
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    /// The gain normalization wants, for the UI's stats.
    pub fn current_gain_db(&self) -> f32 {
        20.0 * self.gain.log10()
    }

    /// Processes interleaved samples in place.
    pub fn process(&mut self, samples: &mut [f32], channels: usize) {
        if channels == 0 {
            return;
        }
        let frames = samples.len() / channels;
        if frames == 0 {
            return;
        }
        // Track the running loudness even when disabled, so switching on is
        // instant.
        let mut sum = 0.0f64;
        for &s in samples.iter() {
            sum += (s as f64) * (s as f64);
        }
        let ms = sum / samples.len() as f64;
        // ~400 ms time constant on the mean-square ride.
        let tau_samples = 0.4 * self.sample_rate as f64;
        let alpha = 1.0 - (-(frames as f64) / tau_samples).exp();
        self.ms_mean += alpha * (ms - self.ms_mean);
        self.frames += frames as u64;

        if !self.enabled {
            return;
        }

        // Target gain from the metadata when we have it, else the running
        // measurement.
        let current_lufs = self
            .track_lufs
            .unwrap_or_else(|| 10.0 * self.ms_mean.max(1e-12).log10());
        let wanted_db = (TARGET_LUFS - current_lufs).clamp(-20.0, 20.0) as f32;
        let wanted_gain = 10f32.powf(wanted_db / 20.0);
        // Glide the gain per frame: fast attack when pulling a loud track
        // down, slow release so the ride is not heard.
        let per_frame = if wanted_gain < self.gain { 0.002 } else { 0.0002 };
        let frame_rate = self.sample_rate as f32;

        // Apply, then catch the overs.
        let mut i = 0;
        while i + channels <= samples.len() {
            self.gain += (wanted_gain - self.gain) * (per_frame * frame_rate / frame_rate);
            // Advance by one frame's worth of glide.
            self.gain += (wanted_gain - self.gain) * per_frame * (1.0 - (per_frame * frame_rate / frame_rate));
            let mut peak = 0.0f32;
            for c in 0..channels {
                samples[i + c] *= self.gain;
                peak = peak.max(samples[i + c].abs());
            }
            let reduction = self.limiter.gain_for(peak);
            for c in 0..channels {
                samples[i + c] *= reduction;
            }
            i += channels;
        }
    }
}

/// Skip silence: the threshold below which a stretch counts as silence, and
/// the detector that reports how many frames to jump.
pub struct SkipSilence {
    enabled: bool,
    /// Peak threshold; -50 dBFS by default, as the Android setting.
    threshold: f32,
    /// Silence must run this long before we jump (ms).
    min_run_ms: u32,
    run_frames: usize,
    sample_rate: u32,
}

impl Default for SkipSilence {
    fn default() -> Self {
        Self::new()
    }
}

impl SkipSilence {
    pub fn new() -> Self {
        Self {
            enabled: false,
            threshold: 10f32.powf(-50.0 / 20.0),
            min_run_ms: 2000,
            run_frames: 0,
            sample_rate: 48_000,
        }
    }

    pub fn configure(&mut self, sample_rate: u32) {
        self.sample_rate = sample_rate;
    }

    pub fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
        self.run_frames = 0;
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    /// Observes one frame's peak; returns how many frames to skip when a
    /// silent run has been long enough (the caller then seeks).
    pub fn observe(&mut self, peak: f32) -> Option<u64> {
        if !self.enabled {
            return None;
        }
        if peak.abs() < self.threshold {
            self.run_frames += 1;
            let run_ms = self.run_frames as u64 * 1000 / self.sample_rate.max(1) as u64;
            if run_ms >= self.min_run_ms as u64 {
                let skip = self.run_frames as u64;
                self.run_frames = 0;
                return Some(skip);
            }
        } else {
            self.run_frames = 0;
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quiet_track_gets_brought_up() {
        let mut lp = LoudnessProcessor::new();
        lp.configure(48_000);
        lp.set_enabled(true);
        // A quiet track: -30 LUFS metadata.
        lp.set_track_loudness(Some(-30.0));
        let samples: Vec<f32> = (0..48_000 * 2)
            .map(|i| (2.0 * std::f32::consts::PI * 440.0 * i as f32 / 48_000.0).sin() * 0.03)
            .collect();
        let mut processed = samples.clone();
        lp.process(&mut processed, 1);
        let in_rms = samples[48000..].iter().map(|s| s * s).sum::<f32>().sqrt();
        let out_rms = processed[48000..].iter().map(|s| s * s).sum::<f32>().sqrt();
        let gain_db = 20.0 * (out_rms / in_rms).log10();
        assert!(gain_db > 8.0, "gain was {gain_db} dB");
        // And nothing clips.
        assert!(processed.iter().all(|s| s.abs() <= 1.0));
    }

    #[test]
    fn loud_track_gets_pulled_down() {
        let mut lp = LoudnessProcessor::new();
        lp.configure(48_000);
        lp.set_enabled(true);
        lp.set_track_loudness(Some(-4.0));
        let samples: Vec<f32> = (0..48_000 * 2)
            .map(|i| (2.0 * std::f32::consts::PI * 440.0 * i as f32 / 48_000.0).sin() * 0.9)
            .collect();
        let mut processed = samples.clone();
        lp.process(&mut processed, 1);
        assert!(processed.iter().all(|s| s.abs() <= 1.0));
        let out_rms = processed[48000..].iter().map(|s| s * s).sum::<f32>().sqrt();
        let in_rms = samples[48000..].iter().map(|s| s * s).sum::<f32>().sqrt();
        assert!(out_rms < in_rms);
    }

    #[test]
    fn skip_silence_fires_after_two_seconds() {
        let mut skip = SkipSilence::new();
        skip.configure(1000); // 1 frame = 1 ms for the test
        skip.set_enabled(true);
        for _ in 0..1999 {
            assert_eq!(skip.observe(0.0), None);
        }
        // The 2000th silent frame crosses the run threshold.
        let skip_frames = skip.observe(0.0);
        assert_eq!(skip_frames, Some(2000));
        // Sound resets it.
        assert_eq!(skip.observe(0.5), None);
        assert_eq!(skip.observe(0.0), None);
        // Disabled: never fires.
        skip.set_enabled(false);
        for _ in 0..5000 {
            assert_eq!(skip.observe(0.0), None);
        }
    }
}
