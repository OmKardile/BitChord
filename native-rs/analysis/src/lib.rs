//! Offline whole-track analysis (Rust port of native/analyzer/*, Orchard-derived, AGPLv3 s13 combined work).
//! Files ported: audio_analysis.cpp, tempo_analysis.cpp, resampler.cpp,
//! mel_spectrogram.cpp, vocal_spectrogram.cpp + the three JNI bridges.
//!
//! Porting rules that keep the numbers identical to the C++ build:
//! - std::max_element / argmax loops keep FIRST-maximum semantics.
//! - nth_element percentile, std::sort (both ported; sort is deterministic here
//!   because comparators are total orders on distinct values in practice).
//! - `%.6g` JSON number formatting is reimplemented exactly in jni_json.
//! - Accumulation order matches statement order; no fused-math reassociation
//!   beyond what each C++ loop already does.

pub mod analyze;
#[cfg(not(target_arch = "wasm32"))]
pub mod jni;
#[cfg(target_arch = "wasm32")]
pub mod wasm;
pub mod envelope;
pub mod jni_json;
pub mod key_timbre;
pub mod resample;
pub mod spectro;
pub mod structure;
pub mod tempo;

pub const K_PI: f64 = 3.14159265358979323846;

// ---------------------------------------------------------------------------
// shared helpers (audio_analysis.cpp namespace-level)

pub(crate) fn clamp(v: f64, lo: f64, hi: f64) -> f64 {
    // std::max(lo, std::min(hi, v)): min first, then max — exact C++ order.
    lo.max(hi.min(v))
}

#[allow(unused)]
pub(crate) fn to_db(v: f64) -> f64 {
    if v > 1e-9 { 20.0 * v.log10() } else { -70.0 }
}

/// Percentile over a copy, exactly as the C++: nth_element at
/// ratio*(len-1), then read that slot. nth_element's postcondition makes the
/// value deterministic regardless of algorithm details.
pub(crate) fn percentile(mut values: Vec<f64>, ratio: f64) -> f64 {
    if values.is_empty() {
        return 0.0;
    }
    let index = (clamp(ratio, 0.0, 1.0) * (values.len() - 1) as f64) as usize;
    let (lower, _, _) = values.select_nth_unstable_by(index, |a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let _ = lower;
    values[index]
}

pub(crate) fn average(values: &[f64], start: usize, end: usize) -> f64 {
    let start = start.min(values.len());
    let end = end.max(start).min(values.len());
    if start == end {
        return 0.0;
    }
    values[start..end].iter().sum::<f64>() / (end - start) as f64
}

// ---------------------------------------------------------------------------
// FFT (identical radix-2 to every C++ file's private copy)

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct C64 {
    pub re: f64,
    pub im: f64,
}

impl C64 {
    #[inline]
    pub fn new(re: f64, im: f64) -> C64 { C64 { re, im } }
    #[inline]
    pub fn abs(&self) -> f64 { (self.re * self.re + self.im * self.im).sqrt() }
}

impl std::ops::Mul for C64 {
    type Output = C64;
    #[inline]
    fn mul(self, o: C64) -> C64 {
        C64 { re: self.re * o.re - self.im * o.im, im: self.re * o.im + self.im * o.re }
    }
}

/// Unnormalized radix-2 Cooley-Tukey, in place, on a power-of-two non-empty frame.
pub(crate) fn fft(values: &mut [C64]) {
    let size = values.len();
    let mut swapped: usize = 0;
    for index in 1..size {
        let mut bit = size >> 1;
        while swapped & bit != 0 {
            swapped ^= bit;
            bit >>= 1;
            if bit == 0 { break; }
        }
        swapped ^= bit;
        if index < swapped {
            values.swap(index, swapped);
        }
    }
    let mut length = 2usize;
    while length <= size {
        let root = C64::new((-2.0 * K_PI / length as f64).cos(), (-2.0 * K_PI / length as f64).sin());
        let mut start = 0usize;
        while start < size {
            let mut weight = C64::new(1.0, 0.0);
            for offset in 0..length / 2 {
                let even = values[start + offset];
                let odd = values[start + offset + length / 2] * weight;
                values[start + offset] = C64::new(even.re + odd.re, even.im + odd.im);
                values[start + offset + length / 2] = C64::new(even.re - odd.re, even.im - odd.im);
                weight = weight * root;
            }
            start += length;
        }
        length <<= 1;
    }
}

// ---------------------------------------------------------------------------
// types (audio_analysis.h)

#[derive(Clone, Debug, Default)]
pub struct EnergyPoint {
    pub time: f64,
    pub energy: f64,
}

#[derive(Clone, Debug, Default)]
pub struct Phrase {
    pub start: f64,
    pub end: f64,
    pub r#type: String,
    pub confidence: f64,
}

#[derive(Clone, Debug, Default)]
pub struct MixCuePoint {
    pub time: f64,
    pub score: f64,
    pub r#type: String,
}

#[derive(Clone, Debug, Default)]
pub struct TempoResult {
    pub bpm: f64,
    pub beat_interval: f64,
    pub first_beat: f64,
    pub confidence: f64,
    pub beats: Vec<f64>,
    pub downbeats: Vec<f64>,
}

#[derive(Clone, Debug, Default)]
pub struct AnalysisResult {
    pub duration: f64,
    pub bpm: f64,
    pub beat_interval: f64,
    pub first_beat: f64,
    pub beat_confidence: f64,
    pub beats: Vec<f64>,
    pub downbeats: Vec<f64>,
    pub phrase_boundaries: Vec<f64>,
    pub phrases: Vec<Phrase>,
    pub key: String,
    pub key_confidence: f64,
    pub chroma: Vec<f64>,
    pub audible_start_time: f64,
    pub pickup_time: f64,
    pub pickup_confidence: f64,
    pub mix_in_time: f64,
    pub mix_in_confidence: f64,
    pub intro_end_time: f64,
    pub outro_start_time: f64,
    pub content_end_time: f64,
    pub mix_out_time: f64,
    pub loudness_lufs: f64,
    pub peak_dbfs: f64,
    pub dynamic_range_db: f64,
    pub energy_curve: Vec<EnergyPoint>,
    pub low_energy_curve: Vec<EnergyPoint>,
    pub mid_energy_curve: Vec<EnergyPoint>,
    pub high_energy_curve: Vec<EnergyPoint>,
    pub vocal_activity_mask: Vec<f64>,
    pub mix_in_candidates: Vec<MixCuePoint>,
    pub mix_out_candidates: Vec<MixCuePoint>,
    pub vocal_probability: f64,
}

