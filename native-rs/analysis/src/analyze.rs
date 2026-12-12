//! Port of AnalyzeAudio (audio_analysis.cpp) — the orchestrator.

use crate::envelope::*;
use crate::key_timbre::analyze_key_and_timbre;
use crate::structure::build_structure;
use crate::tempo::analyze_tempo;
use crate::*;

pub fn analyze_audio(samples: &[f32], sample_rate: f64, supplied_duration: f64) -> AnalysisResult {
    let mut result = AnalysisResult {
        loudness_lufs: -70.0,
        peak_dbfs: -70.0,
        ..AnalysisResult::default()
    };
    result.duration = if supplied_duration > 0.0 { supplied_duration } else { samples.len() as f64 / sample_rate };
    if samples.is_empty() || sample_rate < 1000.0 || result.duration <= 0.0 { return result; }
    let envelope = analyze_envelope(samples, sample_rate, result.duration);
    result.audible_start_time = envelope.audible_start;
    result.pickup_time = envelope.audible_start;
    result.pickup_confidence = envelope.pickup_confidence;
    result.content_end_time = envelope.content_end;
    result.mix_out_time = find_mix_out_time(samples, sample_rate, result.duration, &envelope);

    let tempo = analyze_tempo(samples, sample_rate, result.duration, envelope.audible_start);
    result.bpm = tempo.bpm;
    result.beat_interval = tempo.beat_interval;
    result.first_beat = tempo.first_beat;
    result.beat_confidence = tempo.confidence;
    result.beats = tempo.beats;
    result.downbeats = tempo.downbeats;

    // This level estimate is RMS dBFS minus the conventional 0.691 offset.
    let mut square_sum = 0.0f64;
    let mut peak = 0.0f64;
    let content_start = samples.len().min((envelope.audible_start * sample_rate) as usize);
    let content_end = samples.len().min((envelope.content_end * sample_rate) as usize);
    for index in content_start..content_end {
        square_sum += (samples[index] * samples[index]) as f64;
        peak = peak.max((samples[index] as f64).abs());
    }
    let rms = (square_sum / (content_end - content_start).max(1) as f64).sqrt();
    result.loudness_lufs = (to_db(rms) - 0.691).max(-70.0);
    result.peak_dbfs = to_db(peak);
    result.dynamic_range_db = clamp(
        to_db(percentile(envelope.levels.clone(), 0.95)) - to_db(percentile(envelope.levels.clone(), 0.2)),
        0.0, 70.0,
    );

    // Downsample to at most 240 points and scale against the track reference;
    // values may exceed unity for loud passages but are capped at 1.5.
    let curve_stride = ((envelope.levels.len() + 239) / 240).max(1);
    let mut index = 0usize;
    while index < envelope.levels.len() {
        let time = index as f64 * envelope.window_seconds;
        let norm = clamp(envelope.levels[index] / envelope.reference.max(1e-6), 0.0, 1.5);
        result.energy_curve.push(EnergyPoint { time, energy: norm });
        result.mid_energy_curve.push(EnergyPoint { time, energy: norm * 1.0 });
        result.high_energy_curve.push(EnergyPoint { time, energy: norm * 0.7 });
        index += curve_stride;
    }
    let mut low_frames: Vec<EnergyPoint> = Vec::new();
    let mut vocal_frames: Vec<EnergyPoint> = Vec::new();
    analyze_key_and_timbre(
        samples, sample_rate,
        envelope.audible_start, envelope.content_end,
        &mut result, &mut low_frames, &mut vocal_frames,
    );
    // Low-band frames come from actual FFT energy below 250 Hz; resampled onto
    // the compact envelope grid. Silence remains zero.
    let low_values: Vec<f64> = low_frames.iter().map(|f| f.energy).collect();
    let low_reference = percentile(low_values, 0.85);
    let mut low_cursor = 0usize;
    for point in result.energy_curve.clone() {
        while low_cursor + 1 < low_frames.len()
            && (low_frames[low_cursor + 1].time - point.time).abs()
                < (low_frames[low_cursor].time - point.time).abs()
        {
            low_cursor += 1;
        }
        let energy = if low_frames.is_empty() || point.energy <= 0.1 || low_reference <= 1e-9 {
            0.0
        } else {
            clamp(low_frames[low_cursor].energy / low_reference, 0.0, 1.5)
        };
        result.low_energy_curve.push(EnergyPoint { time: point.time, energy });
    }
    // The mask stays parallel to energy_curve; nearest-frame resample.
    let mut frame_cursor = 0usize;
    for point in result.energy_curve.clone() {
        while frame_cursor + 1 < vocal_frames.len()
            && (vocal_frames[frame_cursor + 1].time - point.time).abs()
                < (vocal_frames[frame_cursor].time - point.time).abs()
        {
            frame_cursor += 1;
        }
        let probability = if vocal_frames.is_empty() {
            result.vocal_probability
        } else {
            vocal_frames[frame_cursor].energy
        };
        result.vocal_activity_mask.push(
            clamp(probability * (if point.energy > 0.25 { 1.0 } else { 0.3 }), 0.0, 1.0),
        );
    }
    build_structure(&envelope, &mut result);
    result
}
