//! The equalizer's audio processor, ported line-for-line from
//! `EqualizerProcessor.kt`: a state-variable filter cascade whose set of
//! running filters never changes shape, so switching tab or preset is a gain
//! change like any other and glides silently.

use bitchord_shared::playback::equalizer::{EqCurve, EqLayout, FilterKind};
use bitchord_shared::playback::limiter::PeakLimiter;

/// Frames between coefficient updates. ~1.5 ms at 44.1 kHz.
const GLIDE_FRAMES: usize = 64;
/// Per-sub-block glide fraction. ~18 ms time constant — a fast drag still tracks.
const GLIDE_RATE: f32 = 0.08;
/// Below this a band is doing nothing anyone can hear, so it counts as flat.
const SETTLED_DB: f32 = 0.01;
/// Same idea for the balance trim, where the scale is -1 to 1.
const SETTLED_BALANCE: f32 = 0.0005;
const MIN_Q: f32 = 0.05;
const MIN_HZ: f32 = 10.0;
/// Keeps `tan` away from its pole at Nyquist.
const MAX_FREQUENCY_FRACTION: f32 = 0.45;
/// Safe noise floor threshold to prevent floating point denormals.
const DENORMAL_FLOOR: f32 = 1e-12;

#[derive(Clone)]
struct Tuning {
    curve: EqCurve,
    balance: f32,
}

impl Tuning {
    fn off() -> Self {
        Self {
            curve: EqCurve::flat(),
            balance: 0.0,
        }
    }
}

/// The equalizer as an audio-thread processor over interleaved f32 blocks.
pub struct EqualizerProcessor {
    target: Tuning,
    channel_count: usize,
    sample_rate: u32,

    current_gain_db: Vec<f32>,
    current_q: Vec<f32>,
    current_preamp_db: f32,
    current_balance: f32,

    coeff_a1: Vec<f32>,
    coeff_a2: Vec<f32>,
    coeff_a3: Vec<f32>,
    mix_input: Vec<f32>,
    mix_band: Vec<f32>,
    mix_low: Vec<f32>,

    active_slots: Vec<usize>,
    running: Vec<bool>,

    /// Two integrator states per section, per channel.
    state: Vec<f32>,

    /// Output trim per channel: make-up attenuation, and balance where stereo.
    channel_gain: Vec<f32>,

    limiter: PeakLimiter,

    /// Whether the last float block came out altered.
    is_shaping: bool,
}

impl Default for EqualizerProcessor {
    fn default() -> Self {
        Self::new()
    }
}

impl EqualizerProcessor {
    pub fn new() -> Self {
        Self {
            target: Tuning::off(),
            channel_count: 0,
            sample_rate: 0,
            current_gain_db: vec![0.0; EqLayout::SLOTS],
            current_q: vec![0.707; EqLayout::SLOTS],
            current_preamp_db: 0.0,
            current_balance: 0.0,
            coeff_a1: vec![0.0; EqLayout::SLOTS],
            coeff_a2: vec![0.0; EqLayout::SLOTS],
            coeff_a3: vec![0.0; EqLayout::SLOTS],
            mix_input: vec![0.0; EqLayout::SLOTS],
            mix_band: vec![0.0; EqLayout::SLOTS],
            mix_low: vec![0.0; EqLayout::SLOTS],
            active_slots: Vec::with_capacity(EqLayout::SLOTS),
            running: vec![false; EqLayout::SLOTS],
            state: Vec::new(),
            channel_gain: Vec::new(),
            limiter: PeakLimiter::new(),
            is_shaping: false,
        }
    }

    /// Aims the equalizer. Called from whoever owns the settings, not from
    /// the audio thread; nothing here is read until the next sub-block
    /// boundary. `enabled = false` is a flat curve rather than a bypass flag,
    /// so switching the equalizer off glides down to nothing.
    pub fn set_tuning(&mut self, enabled: bool, curve: EqCurve, balance: f32) {
        self.target = if enabled {
            Tuning {
                curve,
                balance: balance.clamp(-1.0, 1.0),
            }
        } else {
            Tuning::off()
        };
    }

    pub fn is_enabled(&self) -> bool {
        !(self.target.balance.abs() < SETTLED_BALANCE
            && self.target.curve.preamp_db.abs() < SETTLED_DB
            && self
                .target
                .curve
                .gains_db
                .iter()
                .all(|g| g.abs() < SETTLED_DB))
    }

    pub fn is_shaping(&self) -> bool {
        self.is_shaping
    }

    pub fn configure(&mut self, sample_rate: u32, channel_count: usize) {
        self.sample_rate = sample_rate;
        self.channel_count = channel_count;
        let required = channel_count * EqLayout::SLOTS * 2;
        if self.state.len() != required {
            self.state = vec![0.0; required];
        }
        if self.channel_gain.len() != channel_count {
            self.channel_gain = vec![1.0; channel_count];
        }
        for slot in self.running.iter_mut() {
            *slot = false;
        }
        self.limiter.configure(sample_rate);
        self.snap_to_target();
    }

    /// Processes interleaved Float32 samples in place. Preserves dynamic
    /// headroom without clamping to [-1.0, +1.0].
    pub fn process(&mut self, samples: &mut [f32]) {
        if samples.is_empty() || self.channel_count < 1 || self.sample_rate == 0 {
            return;
        }
        let frame_count = samples.len() / self.channel_count;
        let tuning = self.target.clone();
        if self.is_flat(&tuning) && self.is_settled(&tuning) {
            self.is_shaping = false;
            return;
        }
        self.is_shaping = true;

        let mut remaining = frame_count;
        let mut frame_offset = 0usize;
        while remaining > 0 {
            let sub_block = remaining.min(GLIDE_FRAMES);
            self.glide_towards(&tuning);
            let active = self.prepare_sections();
            self.prepare_channel_gains();

            let slots_now: Vec<usize> = self.active_slots[..active].to_vec();
            let gains_now: Vec<f32> = self.channel_gain.clone();
            for f in 0..sub_block {
                let base = (frame_offset + f) * self.channel_count;
                for channel in 0..self.channel_count {
                    let mut sample = samples[base + channel];
                    for &slot in &slots_now {
                        sample = self.section(slot, channel, sample);
                    }
                    samples[base + channel] = sample * gains_now[channel];
                }
            }
            self.flush_denormals(active);
            frame_offset += sub_block;
            remaining -= sub_block;
        }
    }

    /// Lets go at once, for a seek or a bypass.
    pub fn reset(&mut self) {
        self.state.iter_mut().for_each(|s| *s = 0.0);
        self.running.iter_mut().for_each(|r| *r = false);
        self.limiter.reset();
        self.snap_to_target();
    }

    // ---- Gliding ----------------------------------------------------------

    fn snap_to_target(&mut self) {
        let t = self.target.clone();
        self.current_gain_db = t.curve.gains_db.clone();
        self.current_q = t.curve.qs.clone();
        self.current_preamp_db = t.curve.preamp_db;
        self.current_balance = t.balance;
    }

    fn glide_towards(&mut self, tuning: &Tuning) {
        for slot in 0..EqLayout::SLOTS {
            self.current_gain_db[slot] =
                linear_glide(self.current_gain_db[slot], tuning.curve.gains_db[slot]);
            self.current_q[slot] =
                geometric_glide(self.current_q[slot], tuning.curve.qs[slot]);
        }
        self.current_preamp_db = linear_glide(self.current_preamp_db, tuning.curve.preamp_db);
        self.current_balance = linear_glide(self.current_balance, tuning.balance);
    }

    fn is_flat(&self, tuning: &Tuning) -> bool {
        tuning.balance.abs() < SETTLED_BALANCE
            && tuning.curve.preamp_db.abs() < SETTLED_DB
            && tuning
                .curve
                .gains_db
                .iter()
                .all(|g| g.abs() < SETTLED_DB)
    }

    fn is_settled(&self, tuning: &Tuning) -> bool {
        if (self.current_balance - tuning.balance).abs() >= SETTLED_BALANCE {
            return false;
        }
        if (self.current_preamp_db - tuning.curve.preamp_db).abs() >= SETTLED_DB {
            return false;
        }
        for slot in 0..EqLayout::SLOTS {
            if (self.current_gain_db[slot] - tuning.curve.gains_db[slot]).abs() >= SETTLED_DB {
                return false;
            }
        }
        true
    }

    // ---- Coefficients -----------------------------------------------------

    fn prepare_sections(&mut self) -> usize {
        let mut active = 0usize;
        self.active_slots.clear();
        for slot in 0..EqLayout::SLOTS {
            if self.current_gain_db[slot].abs() >= SETTLED_DB {
                self.update_coefficients(slot);
                self.active_slots.push(slot);
                self.running[slot] = true;
                active += 1;
            } else if self.running[slot] {
                self.clear_state(slot);
                self.running[slot] = false;
            }
        }
        active
    }

    fn update_coefficients(&mut self, slot: usize) {
        if self.sample_rate == 0 {
            return;
        }
        let slots = EqLayout::slots();
        let spec = slots[slot];
        let a = 10f32.powf(self.current_gain_db[slot] / 40.0);
        let q = self.current_q[slot].max(MIN_Q);
        let base = (std::f32::consts::PI * self.usable_frequency(spec.frequency_hz)
            / self.sample_rate as f32)
            .tan();
        let (g, k, mix_input, mix_band, mix_low);
        match spec.kind {
            FilterKind::Bell => {
                g = base;
                k = 1.0 / (q * a);
                mix_input = 1.0;
                mix_band = k * (a * a - 1.0);
                mix_low = 0.0;
            }
            FilterKind::LowShelf => {
                g = base / a.sqrt();
                k = 1.0 / q;
                mix_input = 1.0;
                mix_band = k * (a - 1.0);
                mix_low = a * a - 1.0;
            }
            FilterKind::HighShelf => {
                g = base * a.sqrt();
                k = 1.0 / q;
                mix_input = a * a;
                mix_band = k * (1.0 - a) * a;
                mix_low = 1.0 - a * a;
            }
        }
        let d = 1.0 / (1.0 + g * (g + k));
        self.coeff_a1[slot] = d;
        self.coeff_a2[slot] = g * d;
        self.coeff_a3[slot] = g * (g * d);
        self.mix_input[slot] = mix_input;
        self.mix_band[slot] = mix_band;
        self.mix_low[slot] = mix_low;
    }

    fn usable_frequency(&self, hz: f32) -> f32 {
        hz.clamp(MIN_HZ, self.sample_rate as f32 * MAX_FREQUENCY_FRACTION)
    }

    fn prepare_channel_gains(&mut self) {
        let preamp = 10f32.powf(self.current_preamp_db / 20.0);
        if self.channel_count == 2 {
            self.channel_gain[0] = preamp * (1.0 - self.current_balance).min(1.0);
            self.channel_gain[1] = preamp * (1.0 + self.current_balance).min(1.0);
        } else {
            for g in self.channel_gain.iter_mut() {
                *g = preamp;
            }
        }
    }

    // ---- Filter -----------------------------------------------------------

    fn section(&mut self, slot: usize, channel: usize, input: f32) -> f32 {
        let i = (channel * EqLayout::SLOTS + slot) * 2;
        let ic1 = self.state[i];
        let ic2 = self.state[i + 1];
        let v3 = input - ic2;
        let v1 = self.coeff_a1[slot] * ic1 + self.coeff_a2[slot] * v3;
        let v2 = ic2 + self.coeff_a2[slot] * ic1 + self.coeff_a3[slot] * v3;
        self.state[i] = 2.0 * v1 - ic1;
        self.state[i + 1] = 2.0 * v2 - ic2;
        self.mix_input[slot] * input + self.mix_band[slot] * v1 + self.mix_low[slot] * v2
    }

    fn clear_state(&mut self, slot: usize) {
        for channel in 0..self.channel_count {
            let i = (channel * EqLayout::SLOTS + slot) * 2;
            self.state[i] = 0.0;
            self.state[i + 1] = 0.0;
        }
    }

    fn flush_denormals(&mut self, active: usize) {
        for index in 0..active {
            let slot = self.active_slots[index];
            for channel in 0..self.channel_count {
                let i = (channel * EqLayout::SLOTS + slot) * 2;
                if self.state[i].abs() < DENORMAL_FLOOR {
                    self.state[i] = 0.0;
                }
                if self.state[i + 1].abs() < DENORMAL_FLOOR {
                    self.state[i + 1] = 0.0;
                }
            }
        }
    }
}

fn linear_glide(current: f32, target: f32) -> f32 {
    current + (target - current) * GLIDE_RATE
}

fn geometric_glide(current: f32, target: f32) -> f32 {
    let from = current.max(MIN_Q).ln();
    let to = target.max(MIN_Q).ln();
    (from + (to - from) * GLIDE_RATE).exp()
}

#[cfg(test)]
mod tests {
    use super::*;
    use bitchord_shared::playback::equalizer::manual_curve;

    /// A 440 Hz sine at 48 kHz.
    fn sine(freq: f32, sample_rate: u32, frames: usize) -> Vec<f32> {
        (0..frames)
            .map(|i| {
                (2.0 * std::f32::consts::PI * freq * i as f32 / sample_rate as f32).sin() * 0.5
            })
            .collect()
    }

    fn dominant_freq(samples: &[f32], sample_rate: u32) -> f32 {
        // Zero-crossing count over the middle third.
        let n = samples.len() / 3;
        let slice = &samples[n..2 * n];
        let mut crossings = 0;
        for pair in slice.windows(2) {
            if (pair[0] < 0.0 && pair[1] >= 0.0) || (pair[0] >= 0.0 && pair[1] < 0.0) {
                crossings += 1;
            }
        }
        crossings as f32 * sample_rate as f32 / slice.len() as f32 / 2.0
    }

    #[test]
    fn flat_passes_through() {
        let mut eq = EqualizerProcessor::new();
        eq.configure(48_000, 2);
        let original = sine(440.0, 48_000, 4800);
        let mut stereo: Vec<f32> = Vec::with_capacity(original.len() * 2);
        for s in &original {
            stereo.push(*s);
            stereo.push(*s);
        }
        let mut processed = stereo.clone();
        eq.process(&mut processed);
        assert!(!eq.is_shaping());
        for (a, b) in stereo.iter().zip(processed.iter()) {
            assert!((a - b).abs() < 1e-9);
        }
    }

    #[test]
    fn bass_boost_matches_the_analog_prototype() {
        // The processor's contract (EqualizerProcessor.kt): the SVF cascade
        // realises the same magnitudes section_gain_db computes. The test
        // asserts that: measured gain == prototype + preamp at 60 Hz.
        use bitchord_shared::playback::equalizer::{section_gain_db, EqLayout};
        let curve = manual_curve(&[12.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]);
        let mut eq = EqualizerProcessor::new();
        eq.configure(48_000, 1);
        eq.set_tuning(true, curve.clone(), 0.0);
        let mut samples = sine(60.0, 48_000, 48_000 * 2);
        eq.process(&mut samples);
        assert!(eq.is_shaping());
        // Steady-state tail: last quarter, after the glide has settled.
        let tail = &samples[samples.len() / 4 * 3..];
        let out_peak = tail.iter().fold(0.0f32, |m, s| m.max(s.abs()));
        let in_peak = 0.5f32; // our sine amplitude
        let measured_db = 20.0 * (out_peak / in_peak).log10();
        let mut predicted = 0.0f32;
        for slot in 0..EqLayout::SLOTS {
            predicted += section_gain_db(
                EqLayout::slots()[slot],
                curve.gains_db[slot],
                curve.qs[slot],
                60.0,
            );
        }
        predicted += curve.preamp_db;
        assert!(
            (measured_db - predicted).abs() < 1.5,
            "measured {measured_db} dB vs predicted {predicted} dB"
        );
    }

    #[test]
    fn treble_boost_moves_bass_only_by_the_preamp() {
        // Boosting treble takes back half of the peak *everywhere* (the
        // make-up attenuation is flat), so the bass moves by exactly the
        // curve's preamp and nothing else.
        use bitchord_shared::playback::equalizer::{section_gain_db, EqLayout};
        let curve = manual_curve(&[0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 12.0]);
        let mut eq = EqualizerProcessor::new();
        eq.configure(48_000, 1);
        eq.set_tuning(true, curve.clone(), 0.0);
        let mut samples = sine(60.0, 48_000, 48_000 * 2);
        eq.process(&mut samples);
        let tail = &samples[samples.len() / 4 * 3..];
        let out_peak = tail.iter().fold(0.0f32, |m, s| m.max(s.abs()));
        let measured_db = 20.0 * (out_peak / 0.5f32).log10();
        let mut predicted = 0.0f32;
        for slot in 0..EqLayout::SLOTS {
            predicted += section_gain_db(
                EqLayout::slots()[slot],
                curve.gains_db[slot],
                curve.qs[slot],
                60.0,
            );
        }
        predicted += curve.preamp_db;
        assert!(
            (measured_db - predicted).abs() < 1.5,
            "measured {measured_db} dB vs predicted {predicted} dB (preamp {})",
            curve.preamp_db
        );
    }

    #[test]
    fn mid_boost_matches_the_analog_prototype() {
        // Same contract at 1 kHz with +12 dB on that band.
        use bitchord_shared::playback::equalizer::{section_gain_db, EqLayout};
        let curve = manual_curve(&[0.0, 0.0, 0.0, 12.0, 0.0, 0.0, 0.0]);
        let mut eq = EqualizerProcessor::new();
        eq.configure(48_000, 1);
        eq.set_tuning(true, curve.clone(), 0.0);
        let mut samples = sine(1000.0, 48_000, 48_000 * 2);
        eq.process(&mut samples);
        let tail = &samples[samples.len() / 4 * 3..];
        let out_peak = tail.iter().fold(0.0f32, |m, s| m.max(s.abs()));
        let measured_db = 20.0 * (out_peak / 0.5f32).log10();
        let mut predicted = 0.0f32;
        for slot in 0..EqLayout::SLOTS {
            predicted += section_gain_db(
                EqLayout::slots()[slot],
                curve.gains_db[slot],
                curve.qs[slot],
                1000.0,
            );
        }
        predicted += curve.preamp_db;
        assert!(
            (measured_db - predicted).abs() < 1.5,
            "measured {measured_db} dB vs predicted {predicted} dB"
        );
    }
}
