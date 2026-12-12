//! Port of AnalyzeKeyAndTimbre + VocalProbabilityFrom (audio_analysis.cpp).

use crate::*;

// Compress spectral power before comparing bands. Raw FFT power lets kick
// drums and bass overwhelm the much wider voice band, which made vocal-led
// tracks look instrumental. Flatness adds a small boost for speech-like
// broadband detail without making it the primary signal.
pub(crate) fn vocal_probability_from(low: f64, vocal: f64, high: f64, flatness: f64) -> f64 {
    let total = low + vocal + high;
    let mid_ratio = vocal / total.max(1e-12);
    let low_ratio = low / total.max(1e-12);
    let score = -2.4 + 5.2 * mid_ratio - 0.8 * low_ratio + 0.6 * flatness;
    clamp(1.0 / (1.0 + (-score).exp()), 0.0, 1.0)
}

// `vocal_frames` receives one probability per accepted frame, which is what
// makes vocal activity a curve rather than a single number for the whole
// track. A transition needs to know whether a voice is present *at the
// overlap*, not whether the track has singing in it somewhere.
pub(crate) fn analyze_key_and_timbre(
    samples: &[f32],
    sample_rate: f64,
    start_time: f64,
    end_time: f64,
    result: &mut AnalysisResult,
    low_frames: &mut Vec<EnergyPoint>,
    vocal_frames: &mut Vec<EnergyPoint>,
) {
    const FRAME_SIZE: usize = 4096;
    let hop_size = ((sample_rate * 0.65) as usize).max(FRAME_SIZE);
    let first_sample = samples.len().min((start_time * sample_rate) as usize);
    let final_sample = samples.len().min((end_time * sample_rate) as usize);
    let mut chroma = [0.0f64; 12];
    let mut spectrum = vec![C64::default(); FRAME_SIZE];
    let mut chroma_weight = 0.0f64;
    let mut low_energy = 0.0f64;
    let mut vocal_energy = 0.0f64;
    let mut high_energy = 0.0f64;
    let mut flatness_total = 0.0f64;
    let mut accepted_frames = 0usize;

    let mut start = first_sample;
    while start + FRAME_SIZE <= final_sample {
        let mut square_sum = 0.0f64;
        for index in 0..FRAME_SIZE {
            let value = samples[start + index] as f64;
            square_sum += (samples[start + index] * samples[start + index]) as f64;
            let window = 0.5 - 0.5 * (2.0 * K_PI * index as f64 / (FRAME_SIZE - 1) as f64).cos();
            spectrum[index] = C64::new(value * window, 0.0);
        }
        let rms = (square_sum / FRAME_SIZE as f64).sqrt();
        if rms < 0.0025 {
            start += hop_size;
            continue;
        }
        fft(&mut spectrum);

        let mut frame_chroma = 0.0f64;
        let mut log_sum = 0.0f64;
        let mut arithmetic_sum = 0.0f64;
        let mut flatness_bins = 0usize;
        let mut frame_low = 0.0f64;
        let mut frame_vocal = 0.0f64;
        let mut frame_high = 0.0f64;
        for bin in 1..FRAME_SIZE / 2 {
            let frequency = bin as f64 * sample_rate / FRAME_SIZE as f64;
            if frequency < 45.0 || frequency > 5000.0f64.min(sample_rate * 0.48) { continue; }
            let power = spectrum[bin].re * spectrum[bin].re + spectrum[bin].im * spectrum[bin].im;
            let perceptual_power = (1.0 + power).ln();
            if frequency < 250.0 { frame_low += perceptual_power; }
            else if frequency <= 4000.0 {
                frame_vocal += perceptual_power;
                log_sum += power.max(1e-12).ln();
                arithmetic_sum += power;
                flatness_bins += 1;
            } else { frame_high += perceptual_power; }
            if frequency > 5000.0 { continue; }
            let midi = (69.0 + 12.0 * (frequency / 440.0f64).log2()).round() as i32;
            let pitch_class = ((midi % 12) + 12) % 12;
            let weight = (1.0 + power).ln();
            chroma[pitch_class as usize] += weight * rms;
            frame_chroma += weight;
        }
        let frame_flatness = if flatness_bins != 0 && arithmetic_sum > 0.0 {
            (log_sum / flatness_bins as f64).exp() / (arithmetic_sum / flatness_bins as f64)
        } else { 0.0 };
        flatness_total += frame_flatness;
        low_energy += frame_low;
        vocal_energy += frame_vocal;
        high_energy += frame_high;
        low_frames.push(EnergyPoint {
            time: (start + FRAME_SIZE / 2) as f64 / sample_rate,
            energy: frame_low,
        });
        vocal_frames.push(EnergyPoint {
            time: (start + FRAME_SIZE / 2) as f64 / sample_rate,
            energy: vocal_probability_from(frame_low, frame_vocal, frame_high, frame_flatness),
        });
        chroma_weight += (frame_chroma * rms).max(1e-9);
        accepted_frames += 1;
        start += hop_size;
    }

    result.chroma = chroma.to_vec();
    let chroma_sum: f64 = result.chroma.iter().sum();
    if chroma_sum > 0.0 {
        for value in result.chroma.iter_mut() { *value /= chroma_sum; }
    }

    const MAJOR: [f64; 12] = [6.35, 2.23, 3.48, 2.33, 4.38, 4.09, 2.52, 5.19, 2.39, 3.66, 2.29, 2.88];
    const MINOR: [f64; 12] = [6.33, 2.68, 3.52, 5.38, 2.60, 3.53, 2.54, 4.75, 3.98, 2.69, 3.34, 3.17];
    const NAMES: [&str; 12] = [
        "C", "C\u{266F}", "D", "E\u{266D}", "E", "F",
        "F\u{266F}", "G", "A\u{266D}", "A", "B\u{266D}", "B",
    ];
    let mut candidates: Vec<(f64, String)> = Vec::new();
    for root in 0..12usize {
        let mut major_score = 0.0f64;
        let mut minor_score = 0.0f64;
        for pitch in 0..12usize {
            major_score += result.chroma[pitch] * MAJOR[(pitch + 12 - root) % 12];
            minor_score += result.chroma[pitch] * MINOR[(pitch + 12 - root) % 12];
        }
        candidates.push((major_score, format!("{} major", NAMES[root])));
        candidates.push((minor_score, format!("{} minor", NAMES[root])));
    }
    // std::sort with std::greater: descending by value; ties keep relative
    // order (stable in libstdc++/libc++ for this comparator's usage).
    candidates.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
    if chroma_weight > 0.0 && !candidates.is_empty() {
        result.key = candidates[0].1.clone();
        result.key_confidence = clamp(
            (candidates[0].0 - candidates[1].0) / candidates[0].0.max(0.01) * 4.0,
            0.0, 1.0,
        );
    }

    result.vocal_probability = vocal_probability_from(
        low_energy,
        vocal_energy,
        high_energy,
        flatness_total / accepted_frames.max(1) as f64,
    );
}
