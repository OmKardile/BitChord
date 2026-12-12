//! Port of tempo_analysis.cpp (AnalyzeTempo) — onset envelopes, correlation,
//! metrical resolution, comb phase, PLL tracking, downbeat offset.

use crate::*;

// How much audio the onset envelope covers. The envelope feeds beat
// *tracking* as well as tempo estimation, so it has to reach the end of the
// track. The cap is a memory guard, not a tuning constant.
const K_MAX_ENVELOPE_SECONDS: f64 = 1200.0;
// How much of the envelope the autocorrelation tempo search reads.
const K_MAX_TEMPO_SEARCH_SECONDS: f64 = 180.0;
// Upper edge of the band used to find downbeats. Kick drums live here and
// snares essentially do not.
const K_LOW_BAND_HZ: f64 = 150.0;

pub(crate) struct OnsetEnvelopes {
    pub full: Vec<f64>,
    pub low: Vec<f64>,
}

// Normalizes an onset envelope in place: subtract a local mean to suppress
// steady-state energy, then peak-normalize and sqrt-expand what remains.
fn normalize_envelope(envelope: &mut [f64], frames_per_second: f64) {
    if envelope.is_empty() { return; }
    let radius = ((frames_per_second * 0.35) as usize).max(2);
    let mut prefix = vec![0.0f64; envelope.len() + 1];
    for index in 0..envelope.len() {
        prefix[index + 1] = prefix[index] + envelope[index];
    }
    for index in 0..envelope.len() {
        let left = if index > radius { index - radius } else { 0 };
        let right = envelope.len().min(index + radius + 1);
        let local_mean = (prefix[right] - prefix[left]) / (right - left).max(1) as f64;
        envelope[index] = (envelope[index] - local_mean * 1.08).max(0.0);
    }
    // std::max_element: FIRST max on ties (irrelevant here, value used not pos).
    let peak = envelope.iter().copied().fold(f64::MIN, f64::max);
    if peak > 0.0 {
        for value in envelope.iter_mut() {
            *value = (*value / peak).sqrt();
        }
    }
}

fn onset_envelope(samples: &[f32], sample_rate: f64, frame_size: usize, hop_size: usize) -> OnsetEnvelopes {
    let mut result = OnsetEnvelopes { full: Vec::new(), low: Vec::new() };
    let maximum_samples = samples.len().min((sample_rate * K_MAX_ENVELOPE_SECONDS) as usize);
    if maximum_samples < frame_size { return result; }

    let frame_count = 1 + (maximum_samples - frame_size) / hop_size;
    // Bins from DC up to kLowBandHz. At the normal 11,025 Hz rate with a
    // 512-sample frame each bin spans 21.5 Hz, so this is bins 1 through 7.
    let low_band_bins = (frame_size / 2).min(((K_LOW_BAND_HZ * frame_size as f64 / sample_rate) as usize).max(2));
    result.full = vec![0.0; frame_count];
    result.low = vec![0.0; frame_count];
    let mut previous = vec![0.0f64; frame_size / 2];
    let mut spectrum = vec![C64::default(); frame_size];
    let mut window = vec![0.0f64; frame_size];
    for index in 0..frame_size {
        window[index] = 0.5 - 0.5 * (2.0 * K_PI * index as f64 / (frame_size - 1) as f64).cos();
    }

    for frame in 0..frame_count {
        let start = frame * hop_size;
        for index in 0..frame_size {
            spectrum[index] = C64::new(samples[start + index] as f64 * window[index], 0.0);
        }
        fft(&mut spectrum);

        let mut flux = 0.0f64;
        let mut low_flux = 0.0f64;
        for bin in 1..frame_size / 2 {
            let magnitude = (1.0 + spectrum[bin].abs()).ln();
            let rise = (magnitude - previous[bin]).max(0.0);
            flux += rise;
            if bin < low_band_bins { low_flux += rise; }
            previous[bin] = magnitude;
        }
        result.full[frame] = flux;
        result.low[frame] = low_flux;
    }

    let frames_per_second = sample_rate / hop_size as f64;
    normalize_envelope(&mut result.full, frames_per_second);
    normalize_envelope(&mut result.low, frames_per_second);
    result
}

// Energy-normalized autocorrelation.
fn correlation(values: &[f64], lag: i64, limit: usize) -> f64 {
    let length = limit.min(values.len());
    if lag <= 0 || lag as usize >= length { return 0.0; }
    let mut cross = 0.0f64;
    let mut left_energy = 0.0f64;
    let mut right_energy = 0.0f64;
    for index in (lag as usize)..length {
        let left = values[index];
        let right = values[index - lag as usize];
        cross += left * right;
        left_energy += left * left;
        right_energy += right * right;
    }
    cross / (left_energy * right_energy).max(1e-12).sqrt()
}

// Linear interpolation for sub-frame lag refinement.
fn sample_envelope(values: &[f64], position: f64) -> f64 {
    if position < 0.0 || position >= values.len() as f64 - 1.0 { return 0.0; }
    let left = position as usize;
    let fraction = position - left as f64;
    values[left] * (1.0 - fraction) + values[left + 1] * fraction
}

// Log-Gaussian preference for tempi near 120 BPM, used only to choose between
// metrical levels of the *same* reading.
fn metrical_prior(bpm: f64) -> f64 {
    if !(bpm > 0.0) { return 0.0; }
    let octaves = (bpm / 120.0).log2() / 0.7;
    (-0.5 * octaves * octaves).exp()
}

// Searches 70-200 BPM; candidate = normalized correlation + 0.42*double-lag +
// prior; the winner is re-examined against half/double lag; parabolic refine;
// comb phase; two-pass PLL tracking; bass-band downbeat offset.
pub fn analyze_tempo(samples: &[f32], sample_rate: f64, duration: f64, audible_start: f64) -> TempoResult {
    let mut result = TempoResult::default();
    // At the normal 11,025 Hz analysis rate this is a 46 ms Hann window with an
    // 11.6 ms hop. Other accepted sample rates retain the same sample counts.
    const FRAME_SIZE: usize = 512;
    const HOP_SIZE: usize = 128;
    let envelopes = onset_envelope(samples, sample_rate, FRAME_SIZE, HOP_SIZE);
    let envelope = &envelopes.full;
    // Short or silent-enough inputs fail closed to the default zero tempo.
    if envelope.len() < 64 { return result; }

    let frames_per_second = sample_rate / HOP_SIZE as f64;
    let search_limit = envelope.len().min((frames_per_second * K_MAX_TEMPO_SEARCH_SECONDS) as usize);
    let minimum_lag = 2i64.max(((frames_per_second * 60.0 / 200.0).floor()) as i64);
    let maximum_lag = ((frames_per_second * 60.0 / 70.0).ceil()) as i64;
    let mut scores = vec![0.0f64; maximum_lag as usize + 1];
    let mut best_lag = minimum_lag;
    for lag in minimum_lag..=maximum_lag {
        let bpm = frames_per_second * 60.0 / lag as f64;
        let tempo_prior = (-((bpm - 118.0) / 75.0).powi(2)).exp();
        scores[lag as usize] = correlation(envelope, lag, search_limit)
            + 0.42 * correlation(envelope, lag * 2, search_limit)
            + 0.08 * tempo_prior;
        if scores[lag as usize] > scores[best_lag as usize] { best_lag = lag; }
    }

    // Resolve the metrical level (0.5/1.0/2.0 of the winning lag, raw
    // correlation * perceptual prior).
    {
        let mut best_metrical = -1.0f64;
        let mut metrical_lag = best_lag;
        for ratio in [0.5f64, 1.0, 2.0] {
            let candidate = (best_lag as f64 * ratio).round() as i64;
            if candidate < minimum_lag || candidate > maximum_lag { continue; }
            let bpm = frames_per_second * 60.0 / candidate as f64;
            let score = correlation(envelope, candidate, search_limit) * metrical_prior(bpm);
            if score > best_metrical {
                best_metrical = score;
                metrical_lag = candidate;
            }
        }
        best_lag = metrical_lag;
    }

    let mut refined_lag = best_lag as f64;
    if best_lag > minimum_lag && best_lag < maximum_lag {
        let left = correlation(envelope, best_lag - 1, search_limit);
        let center = correlation(envelope, best_lag, search_limit);
        let right = correlation(envelope, best_lag + 1, search_limit);
        let denominator = left - 2.0 * center + right;
        if denominator.abs() > 1e-9 {
            refined_lag += clamp(0.5 * (left - right) / denominator, -0.5, 0.5);
        }
    }

    // Comb phase estimate.
    let estimate_phase = |lag: f64, limit: usize| -> (i64, f64) {
        let phase_count = (lag.round() as usize).max(1);
        let end = (limit.min(envelope.len())) as f64;
        let mut best_score = -1.0f64;
        let mut best = 0usize;
        for phase in 0..phase_count {
            let mut score = 0.0f64;
            let mut count = 0i64;
            let mut position = phase as f64;
            while position < end {
                score += sample_envelope(envelope, position);
                count += 1;
                position += lag;
            }
            score /= count.max(1) as f64;
            if score > best_score {
                best_score = score;
                best = phase;
            }
        }
        (best as i64, best_score)
    };

    const K_PHASE_SEARCH_SECONDS: f64 = 30.0;
    let (mut best_phase, mut best_phase_score) =
        estimate_phase(refined_lag, (frames_per_second * K_PHASE_SEARCH_SECONDS) as usize);

    let anchor_first_beat = |result: &mut TempoResult, phase: i64, lag: f64| {
        let interval_seconds = lag / frames_per_second;
        let mut first = phase as f64 / frames_per_second;
        while first + interval_seconds < audible_start - 0.15 { first += interval_seconds; }
        while first > audible_start + interval_seconds { first -= interval_seconds; }
        result.first_beat = first.max(0.0);
    };
    anchor_first_beat(&mut result, best_phase, refined_lag);

    // Track the grid forward instead of extrapolating it: a phase-locked loop
    // over the onset envelope, run twice (learn interval, then lay grid).
    let envelope_end = envelope.len() as f64 - 1.0;
    let last_frame = duration * frames_per_second;

    struct TrackedGrid {
        beats: Vec<f64>,
        intervals: Vec<f64>,
    }

    let track = |result: &TempoResult, start_lag: f64| -> TrackedGrid {
        let mut grid = TrackedGrid { beats: Vec::new(), intervals: Vec::new() };
        // A quarter beat: wide enough for real tempo drift, narrow enough that
        // the adjacent beat is never a candidate.
        let search_radius = start_lag * 0.25;
        const K_PHASE_GAIN: f64 = 0.20;
        const K_INTERVAL_GAIN: f64 = 0.01;
        let max_interval_drift = start_lag * 0.03;

        let mut position = result.first_beat * frames_per_second;
        let mut interval = start_lag;

        while position <= last_frame + 1e-6 {
            grid.beats.push(position.max(0.0));
            let predicted = position + interval;
            if predicted > last_frame + 1e-6 { break; }

            if predicted + search_radius < envelope_end {
                // Strongest onset within the window; ties keep the FIRST max
                // (C++ `>` comparison).
                let mut best_value = -1.0f64;
                let mut best_offset = 0.0f64;
                let low_i = (predicted - search_radius).floor() as i64;
                let high_i = (predicted + search_radius).ceil() as i64;
                let mut frame = low_i.max(0);
                while frame <= high_i && frame < envelope.len() as i64 {
                    let v = envelope[frame as usize];
                    if v > best_value {
                        best_value = v;
                        best_offset = frame as f64;
                    }
                    frame += 1;
                }
                // Only a real onset may steer the loop.
                if best_value > 0.15 {
                    let index = best_offset as usize;
                    if index > 0 && index + 1 < envelope.len() {
                        let left = envelope[index - 1];
                        let center = envelope[index];
                        let right = envelope[index + 1];
                        let denominator = left - 2.0 * center + right;
                        if denominator.abs() > 1e-9 {
                            best_offset += clamp(0.5 * (left - right) / denominator, -0.5, 0.5);
                        }
                    }
                    let error = best_offset - predicted;
                    position = predicted + K_PHASE_GAIN * error;
                    interval = clamp(
                        interval + K_INTERVAL_GAIN * error,
                        start_lag - max_interval_drift,
                        start_lag + max_interval_drift,
                    );
                    grid.intervals.push(interval);
                    continue;
                }
            }
            position = predicted;
        }
        grid
    };

    let learning = track(&result, refined_lag);
    let mut grid = TrackedGrid { beats: learning.beats.clone(), intervals: learning.intervals.clone() };
    if learning.intervals.len() >= 8 {
        let mut sorted = learning.intervals.clone();
        let mid = sorted.len() / 2;
        sorted.select_nth_unstable_by(mid, |a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let locked = sorted[mid];
        if locked > 0.0 { refined_lag = locked; }
        // Re-take the phase against the locked interval before laying the final grid.
        let relocked = estimate_phase(refined_lag, envelope.len());
        best_phase = relocked.0;
        best_phase_score = relocked.1;
        anchor_first_beat(&mut result, best_phase, refined_lag);
        grid = track(&result, refined_lag);
    }
    result.beats = grid.beats.iter().map(|&f| f / frames_per_second).collect();
    result.bpm = frames_per_second * 60.0 / refined_lag;
    result.beat_interval = 60.0 / result.bpm;

    // Which of the four beats is beat one: bass-band onset strength answers it.
    let mut downbeat_offset = 0usize;
    let mut downbeat_score = -1.0f64;
    for offset in 0..4usize {
        let mut low_score = 0.0f64;
        let mut full_score = 0.0f64;
        let mut count = 0i64;
        let mut beat = offset;
        while beat < result.beats.len() && beat < 256 {
            let position_frames = result.beats[beat] * frames_per_second;
            low_score += sample_envelope(&envelopes.low, position_frames);
            full_score += sample_envelope(envelope, position_frames);
            count += 1;
            beat += 4;
        }
        let score = (low_score + 0.4 * full_score) / count.max(1) as f64;
        if score > downbeat_score {
            downbeat_score = score;
            downbeat_offset = offset;
        }
    }
    let mut beat = downbeat_offset;
    while beat < result.beats.len() {
        result.downbeats.push(result.beats[beat]);
        beat += 4;
    }

    // Everything above works in envelope-frame space; the flux belongs to the
    // whole 46 ms window, so report beat times at the window's centre.
    let frame_centre_seconds = FRAME_SIZE as f64 / (2.0 * sample_rate);
    result.first_beat += frame_centre_seconds;
    for beat in result.beats.iter_mut() { *beat += frame_centre_seconds; }
    for beat in result.downbeats.iter_mut() { *beat += frame_centre_seconds; }

    let mut runner_up = 0.0f64;
    for lag in minimum_lag..=maximum_lag {
        if (lag - best_lag).abs() > 2 { runner_up = runner_up.max(scores[lag as usize]); }
    }
    let separation = (scores[best_lag as usize] - runner_up) / scores[best_lag as usize].max(0.05);
    result.confidence = clamp(
        0.35 * scores[best_lag as usize] + 0.35 * best_phase_score + 0.3 * separation.max(0.0),
        0.0, 1.0,
    );
    if !result.bpm.is_finite() || result.bpm < 60.0 || result.bpm > 220.0 {
        return TempoResult::default();
    }
    result
}
