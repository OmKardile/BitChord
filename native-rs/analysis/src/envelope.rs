//! Port of audio_analysis.cpp's envelope + mix-out + structure stages.
//! (EnvelopeResult, AnalyzeEnvelope, FindMixOutTime, HasMaterialRecovery,
//! HasQuietThenRecovery, NearestDownbeat, DownbeatAtOrBefore, BuildStructure,
//! AnalyzeKeyAndTimbre, VocalProbabilityFrom.)

use crate::*;

pub(crate) struct EnvelopeResult {
    pub window_seconds: f64,
    pub noise_floor: f64,
    pub reference: f64,
    pub threshold: f64,
    pub audible_start: f64,
    pub pickup_confidence: f64,
    pub content_end: f64,
    pub levels: Vec<f64>,
}

impl Default for EnvelopeResult {
    fn default() -> Self {
        EnvelopeResult {
            window_seconds: 0.25,
            noise_floor: 0.0,
            reference: 0.0,
            threshold: 0.0,
            audible_start: 0.0,
            pickup_confidence: 0.0,
            content_end: 0.0,
            levels: Vec::new(),
        }
    }
}

// Only a genuinely deep quiet passage followed by a sustained recovery is a
// comeback. Treating every later loud window as a ramp-up pushes ordinary,
// gently varying outros all the way to the file's end.
pub(crate) fn has_material_recovery(
    levels: &[f64],
    start: usize,
    sustain_windows: usize,
    reference: f64,
    quiet_level: f64,
) -> bool {
    if reference <= 0.0 || quiet_level >= reference * 0.38 { return false; }
    let threshold = (reference * 0.72).max(quiet_level * 1.8);
    for index in start..levels.len() {
        if index + sustain_windows > levels.len() { break; }
        if average(levels, index, index + sustain_windows) >= threshold { return true; }
    }
    false
}

pub(crate) fn has_quiet_then_recovery(levels: &[f64], start: usize, sustain_windows: usize, reference: f64) -> bool {
    if reference <= 0.0 { return false; }
    let mut found_quiet = false;
    for index in start..levels.len() {
        if index + sustain_windows > levels.len() { break; }
        let avg = average(levels, index, index + sustain_windows);
        if avg < reference * 0.38 { found_quiet = true; }
        else if found_quiet && avg >= reference * 0.72 { return true; }
    }
    false
}

// Builds nominal 250 ms RMS windows. Percentile-derived reference/noise levels
// adapt absolute gates to the track; sustained activity locates the pickup,
// while a separate quiet-tail pass distinguishes content end from file duration.
pub(crate) fn analyze_envelope(samples: &[f32], sample_rate: f64, duration: f64) -> EnvelopeResult {
    let mut result = EnvelopeResult::default();
    let window_size = ((sample_rate * result.window_seconds) as usize).max(1);
    let mut start = 0usize;
    while start < samples.len() {
        let end = (start + window_size).min(samples.len());
        // C++ multiplies float*float in f32, then widens for the accumulate.
        let mut sum = 0.0f64;
        for index in start..end {
            sum += (samples[index] * samples[index]) as f64;
        }
        result.levels.push((sum / (end - start).max(1) as f64).sqrt());
        start += window_size;
    }
    if result.levels.is_empty() { return result; }

    result.noise_floor = percentile(result.levels.clone(), 0.05);
    result.reference = percentile(result.levels.clone(), 0.85);
    result.threshold = [0.0025f64, (result.noise_floor * 2.6).min(result.reference * 0.28), result.reference * 0.1]
        .iter().copied().fold(f64::MIN, f64::max);
    let sustain = ((1.5 / result.window_seconds) as f64).round().max(4.0) as usize;
    for index in 0..result.levels.len() {
        if index + sustain > result.levels.len() { break; }
        let mut active = 0usize;
        let mut peak = 0.0f64;
        for cursor in index..index + sustain {
            if result.levels[cursor] >= result.threshold { active += 1; }
            peak = peak.max(result.levels[cursor]);
        }
        if active < sustain * 2 / 3 || peak < result.threshold * 1.45 { continue; }
        result.audible_start = (index as f64 * result.window_seconds - 0.1).max(0.0);
        let local = average(&result.levels, index, index + sustain);
        result.pickup_confidence = clamp(
            (local - result.noise_floor) / (result.reference - result.noise_floor).max(1e-6),
            0.0, 1.0,
        );
        break;
    }

    result.content_end = duration;
    let silence_threshold = 0.0015f64.max((result.threshold * 0.25).min(result.reference * 0.04));
    let mut quiet_start = result.levels.len();
    while quiet_start > 0 && result.levels[quiet_start - 1] < silence_threshold {
        quiet_start -= 1;
    }
    let trailing_silence = duration - quiet_start as f64 * result.window_seconds;
    if trailing_silence >= 0.35 {
        result.content_end = (quiet_start as f64 * result.window_seconds).max(0.0);
    } else {
        let mut end = result.levels.len();
        while end > sustain {
            let start_w = end - sustain;
            let mut active = 0usize;
            for cursor in start_w..end {
                if result.levels[cursor] >= result.threshold { active += 1; }
            }
            if active >= sustain / 2 && average(&result.levels, start_w, end) >= result.threshold * 0.85 {
                result.content_end = duration.min(end as f64 * result.window_seconds);
                break;
            }
            end -= 1;
        }
    }
    result
}

// Finds a late internal silence bordered by resumed audio, then backtracks to
// its energy cliff. Terminal silence remains the envelope's content-end cue.
pub(crate) fn find_mix_out_time(samples: &[f32], sample_rate: f64, duration: f64, envelope: &EnvelopeResult) -> f64 {
    let window_seconds = 0.05f64;
    let window_size = ((sample_rate * window_seconds) as usize).max(1);
    let mut levels = Vec::new();
    let mut start = 0usize;
    while start < samples.len() {
        let end = (start + window_size).min(samples.len());
        let mut sum = 0.0f64;
        for index in start..end {
            sum += (samples[index] * samples[index]) as f64;
        }
        levels.push((sum / (end - start).max(1) as f64).sqrt());
        start += window_size;
    }
    if levels.is_empty() { return envelope.content_end; }

    let silence_threshold = 0.0015f64.max((envelope.threshold * 0.25).min(envelope.reference * 0.04));
    let search_start = levels.len().min((duration * 0.55 / window_seconds) as usize);
    let context_windows = (2.0 / window_seconds) as usize;
    let recovery_windows = ((3.0 / window_seconds) as f64).round().max(1.0) as usize;
    let mut best_index = 0usize;
    let mut best_duration = 0.0f64;

    let mut index = search_start;
    while index < levels.len() {
        if levels[index] >= silence_threshold {
            index += 1;
            continue;
        }
        let mut end = index + 1;
        while end < levels.len() && levels[end] < silence_threshold { end += 1; }
        let silence_duration = (end - index) as f64 * window_seconds;
        let silence_end = end as f64 * window_seconds;
        if silence_duration >= 0.3 && silence_end <= duration - 4.0 {
            let before_start = if index > context_windows { index - context_windows } else { 0 };
            let after_end = levels.len().min(end + context_windows);
            // std::max_element: FIRST maximum on ties.
            let before_peak = levels[before_start..index].iter().copied().fold(f64::MIN, |a, b| if b > a { b } else { a });
            let after_peak = levels[end..after_end].iter().copied().fold(f64::MIN, |a, b| if b > a { b } else { a });
            let quiet_level = average(&levels, index, end);
            // Late gaps often separate an outro/hidden track and remain useful mix
            // points. Earlier gaps are protected when the main arrangement returns.
            let early_gap = index as f64 * window_seconds < envelope.content_end * 0.8;
            if before_peak >= silence_threshold * 2.0
                && after_peak >= silence_threshold * 2.0
                && (!early_gap || !has_material_recovery(&levels, end, recovery_windows, envelope.reference, quiet_level))
                && silence_duration > best_duration
            {
                best_index = index;
                best_duration = silence_duration;
            }
        }
        index = end;
    }
    if best_index == 0 { return envelope.content_end; }

    let cliff_threshold = (silence_threshold * 2.0).max(envelope.reference * 0.65);
    let maximum_backtrack = (4.0 / window_seconds) as usize;
    let mut cliff_start = best_index;
    while cliff_start > search_start && best_index - cliff_start < maximum_backtrack && levels[cliff_start - 1] < cliff_threshold {
        cliff_start -= 1;
    }
    cliff_start as f64 * window_seconds
}

pub(crate) fn nearest_downbeat(downbeats: &[f64], target: f64, fallback: f64) -> f64 {
    if downbeats.is_empty() { return fallback; }
    // lower_bound: first element >= target
    let pos = downbeats.partition_point(|&d| d < target);
    if pos == 0 { return downbeats[0]; }
    if pos == downbeats.len() { return downbeats[downbeats.len() - 1]; }
    if target - downbeats[pos - 1] <= downbeats[pos] - target { downbeats[pos - 1] } else { downbeats[pos] }
}

pub(crate) fn downbeat_at_or_before(downbeats: &[f64], target: f64, fallback: f64) -> f64 {
    if downbeats.is_empty() { return fallback; }
    // upper_bound: first > target; take one before
    let pos = downbeats.partition_point(|&d| d <= target);
    if pos == 0 { downbeats[0] } else { downbeats[pos - 1] }
}
