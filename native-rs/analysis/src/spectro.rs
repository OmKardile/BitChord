//! Ports of mel_spectrogram.cpp and vocal_spectrogram.cpp.

use crate::*;

// ---- constants (mel_spectrogram.h / vocal_spectrogram.h) ----
pub const K_BEAT_SPECTROGRAM_SAMPLE_RATE: f64 = 22050.0;
pub const K_BEAT_SPECTROGRAM_MELS: usize = 128;
pub const K_BEAT_SPECTROGRAM_FFT: usize = 1024;
pub const K_BEAT_SPECTROGRAM_HOP: usize = 441;

pub const K_VOCAL_SPECTROGRAM_SAMPLE_RATE: f64 = 44100.0;
pub const K_VOCAL_SPECTROGRAM_CHANNELS: usize = 2;
pub const K_VOCAL_SPECTROGRAM_FFT: usize = 4096;
pub const K_VOCAL_SPECTROGRAM_BINS: usize = K_VOCAL_SPECTROGRAM_FFT / 2 + 1;
pub const K_VOCAL_SPECTROGRAM_HOP: usize = 1024;

const K_MIN_HZ: f64 = 30.0;
const K_MAX_HZ: f64 = 11000.0;
// The model was trained on log1p(1000 * magnitude); the multiplier is part of
// the model contract rather than a taste setting.
const K_LOG_MULTIPLIER: f64 = 1000.0;
const K_AMPLITUDE_FLOOR: f64 = 1e-10;

// Periodic Hann, matching torch.hann_window(periodic=True): the divisor is
// the window length, not length - 1.
fn hann_window(size: usize) -> Vec<f64> {
    (0..size)
        .map(|index| 0.5 - 0.5 * (2.0 * K_PI * index as f64 / size as f64).cos())
        .collect()
}

// ln(6.4), exactly as C++'s std::log(6.4) evaluated at compile time.
// std::log(6.4)/27.0 evaluated at runtime, matching the C++ exactly (both
// call the platform libm for ln).
#[inline]
fn ln_6_4() -> f64 { 6.4f64.ln() }

// Slaney mel scale: linear below 1 kHz, logarithmic above. This is the
// variant torchaudio uses by default; not interchangeable with HTK.
fn hz_to_mel(hz: f64) -> f64 {
    const F_SP: f64 = 200.0 / 3.0;
    const MIN_LOG_HZ: f64 = 1000.0;
    const MIN_LOG_MEL: f64 = MIN_LOG_HZ / F_SP;
    let logstep = ln_6_4() / 27.0;
    if hz >= MIN_LOG_HZ {
        MIN_LOG_MEL + (hz / MIN_LOG_HZ).ln() / logstep
    } else {
        hz / F_SP
    }
}

fn mel_to_hz(mel: f64) -> f64 {
    const F_SP: f64 = 200.0 / 3.0;
    const MIN_LOG_HZ: f64 = 1000.0;
    const MIN_LOG_MEL: f64 = MIN_LOG_HZ / F_SP;
    let logstep = ln_6_4() / 27.0;
    if mel >= MIN_LOG_MEL {
        MIN_LOG_HZ * (logstep * (mel - MIN_LOG_MEL)).exp()
    } else {
        F_SP * mel
    }
}

// ---- BeatSpectrogram ----
#[derive(Clone, Debug, Default)]
pub struct BeatSpectrogram {
    pub frames: usize,
    pub values: Vec<f32>,
}

// One triangular mel filter, stored as the run of FFT bins it covers.
struct MelFilter {
    first_bin: usize,
    weights: Vec<f64>,
}

// Triangular filters, deliberately *not* area-normalized: torchaudio's
// `norm=None` default leaves the triangles at unit peak.
fn mel_filterbank(sample_rate: f64) -> Vec<MelFilter> {
    let bins = K_BEAT_SPECTROGRAM_FFT / 2 + 1;
    let mel_min = hz_to_mel(K_MIN_HZ);
    let mel_max = hz_to_mel(K_MAX_HZ);

    let mut edges = vec![0.0f64; K_BEAT_SPECTROGRAM_MELS + 2];
    for (index, edge) in edges.iter_mut().enumerate() {
        *edge = mel_to_hz(mel_min + (mel_max - mel_min) * index as f64 / (K_BEAT_SPECTROGRAM_MELS + 1) as f64);
    }

    let mut filters = Vec::with_capacity(K_BEAT_SPECTROGRAM_MELS);
    for mel in 0..K_BEAT_SPECTROGRAM_MELS {
        let left = edges[mel];
        let centre = edges[mel + 1];
        let right = edges[mel + 2];
        let to_bin = |hz: f64| hz * K_BEAT_SPECTROGRAM_FFT as f64 / sample_rate;
        let first = to_bin(left).max(0.0).floor() as usize;
        let last = (bins - 1).min(to_bin(right).ceil() as usize);
        if last < first {
            filters.push(MelFilter { first_bin: 0, weights: Vec::new() });
            continue;
        }
        let mut weights = Vec::with_capacity(last - first + 1);
        for bin in first..=last {
            let hz = bin as f64 * sample_rate / K_BEAT_SPECTROGRAM_FFT as f64;
            let rising = if centre > left { (hz - left) / (centre - left) } else { 0.0 };
            let falling = if right > centre { (right - hz) / (right - centre) } else { 0.0 };
            weights.push(rising.min(falling).max(0.0));
        }
        filters.push(MelFilter { first_bin: first, weights });
    }
    filters
}

pub fn compute_beat_spectrogram(samples: &[f32], sample_rate: f64) -> BeatSpectrogram {
    let mut result = BeatSpectrogram::default();
    if (sample_rate - K_BEAT_SPECTROGRAM_SAMPLE_RATE).abs() > 1.0 { return result; }

    // torchaudio's stft(center=True, pad_mode="reflect") centres frame f on
    // sample f * hop.
    let pad = K_BEAT_SPECTROGRAM_FFT / 2;
    if samples.len() <= pad + 1 { return result; }

    let mut padded: Vec<f32> = Vec::with_capacity(samples.len() + 2 * pad);
    for index in (1..=pad).rev() { padded.push(samples[index]); }
    padded.extend_from_slice(samples);
    for index in 1..=pad {
        padded.push(samples[samples.len() - 1 - index]);
    }

    if padded.len() < K_BEAT_SPECTROGRAM_FFT { return result; }
    let frames = (padded.len() - K_BEAT_SPECTROGRAM_FFT) / K_BEAT_SPECTROGRAM_HOP + 1;

    let window = hann_window(K_BEAT_SPECTROGRAM_FFT);
    let filters = mel_filterbank(sample_rate);
    let bins = K_BEAT_SPECTROGRAM_FFT / 2 + 1;
    // torchaudio's `normalized=True` divides the transform by sqrt(win_length).
    let normalization = (K_BEAT_SPECTROGRAM_FFT as f64).sqrt();

    result.frames = frames;
    result.values = vec![0.0f32; frames * K_BEAT_SPECTROGRAM_MELS];

    let mut spectrum = vec![C64::default(); K_BEAT_SPECTROGRAM_FFT];
    let mut magnitude = vec![0.0f64; bins];

    for frame in 0..frames {
        let start = frame * K_BEAT_SPECTROGRAM_HOP;
        for index in 0..K_BEAT_SPECTROGRAM_FFT {
            spectrum[index] = C64::new(padded[start + index] as f64 * window[index], 0.0);
        }
        fft(&mut spectrum);
        for bin in 0..bins {
            magnitude[bin] = spectrum[bin].abs() / normalization;
        }
        let row = &mut result.values[frame * K_BEAT_SPECTROGRAM_MELS..(frame + 1) * K_BEAT_SPECTROGRAM_MELS];
        for (mel, out) in row.iter_mut().enumerate() {
            let filter = &filters[mel];
            let mut energy = 0.0f64;
            for (offset, weight) in filter.weights.iter().enumerate() {
                energy += magnitude[filter.first_bin + offset] * weight;
            }
            *out = (K_LOG_MULTIPLIER * energy.max(K_AMPLITUDE_FLOOR)).ln_1p() as f32;
        }
    }
    result
}

// ---- VocalSpectrogram ----
#[derive(Clone, Debug, Default)]
pub struct VocalSpectrogram {
    pub frames: usize,
    pub values: Vec<f32>,
}

pub fn compute_vocal_spectrogram(channels: &[Vec<f32>], sample_rate: f64) -> VocalSpectrogram {
    let mut result = VocalSpectrogram::default();
    if (sample_rate - K_VOCAL_SPECTROGRAM_SAMPLE_RATE).abs() > 1.0 { return result; }
    if channels.len() != K_VOCAL_SPECTROGRAM_CHANNELS { return result; }
    let input_length = channels[0].len();
    if channels[1].len() != input_length { return result; }

    let pad = K_VOCAL_SPECTROGRAM_FFT / 2;
    if input_length <= pad + 1 { return result; }

    let window = hann_window(K_VOCAL_SPECTROGRAM_FFT);
    let mut padded: Vec<Vec<f32>> = Vec::with_capacity(K_VOCAL_SPECTROGRAM_CHANNELS);
    for channel in 0..K_VOCAL_SPECTROGRAM_CHANNELS {
        let input = &channels[channel];
        let mut out = Vec::with_capacity(input_length + 2 * pad);
        for index in (1..=pad).rev() { out.push(input[index]); }
        out.extend_from_slice(input);
        for index in 1..=pad { out.push(input[input_length - 1 - index]); }
        padded.push(out);
    }

    let padded_length = padded[0].len();
    if padded_length < K_VOCAL_SPECTROGRAM_FFT { return result; }
    let frames = (padded_length - K_VOCAL_SPECTROGRAM_FFT) / K_VOCAL_SPECTROGRAM_HOP + 1;

    result.frames = frames;
    result.values = vec![0.0f32; K_VOCAL_SPECTROGRAM_CHANNELS * frames * K_VOCAL_SPECTROGRAM_BINS];

    let mut spectrum = vec![C64::default(); K_VOCAL_SPECTROGRAM_FFT];
    for channel in 0..K_VOCAL_SPECTROGRAM_CHANNELS {
        let source = &padded[channel];
        for frame in 0..frames {
            let start = frame * K_VOCAL_SPECTROGRAM_HOP;
            for index in 0..K_VOCAL_SPECTROGRAM_FFT {
                spectrum[index] = C64::new(source[start + index] as f64 * window[index], 0.0);
            }
            fft(&mut spectrum);

            // torch.stft normalized=False: raw DFT magnitude, no 1/sqrt(N).
            // Written bin-major to match [channel][bin][frame] layout.
            let channel_base = channel * K_VOCAL_SPECTROGRAM_BINS * frames;
            for bin in 0..K_VOCAL_SPECTROGRAM_BINS {
                result.values[channel_base + bin * frames + frame] = spectrum[bin].abs() as f32;
            }
        }
    }
    result
}


/// Parity probe: dump mel filterbank row m: (first_bin, weight_count, weights).
#[no_mangle]
pub extern "C" fn bitchord_analysis_test_melfilter(m: i32, out_first: *mut i32, out_count: *mut i32, out_weights: *mut f64, cap: i32) -> i32 {
    let filters = mel_filterbank(K_BEAT_SPECTROGRAM_SAMPLE_RATE);
    let f = &filters[m as usize];
    unsafe { *out_first = f.first_bin as i32; *out_count = f.weights.len() as i32; }
    let n = f.weights.len().min(cap as usize);
    for i in 0..n { unsafe { *out_weights.add(i) = f.weights[i]; } }
    n as i32
}
